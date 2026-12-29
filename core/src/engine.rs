//! The engine: serves the app socket for `codehud-hook`, keeps the sessions registry, asks
//! `claude agents --json` who is running, checks that each chat's process is alive, and streams
//! every change to the interface. It runs on the caller's tokio runtime; the registry itself is
//! plain code under one lock that is never held across an await.

use std::{
    collections::HashMap,
    fmt, io,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use codehud_shared::{
    ConnectionStatus, ErrorCode, Event, HookInput, HookOutput, Message, QuestionId, Session,
    decode_body, encode_frame, frame_len,
    transport::{
        Transport,
        unix::{UnixEndpoint, UnixTransport, current_uid},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{
        UnixListener, UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    process::Command,
    sync::{mpsc, oneshot},
    task::JoinSet,
    time::{self, MissedTickBehavior},
};

use crate::{
    Error, Result,
    agents::{AgentEntry, parse_agents, parse_version},
    sessions::{Outcome, Registry},
};

/// How often `claude agents --json` runs.
pub const POLL_EVERY: Duration = Duration::from_secs(30);
/// How often each known chat's process is checked.
pub const PID_CHECK_EVERY: Duration = Duration::from_secs(2);
/// How long a chat missing from `claude agents --json` may stay silent before it is gone.
pub const GONE_AFTER: Duration = Duration::from_secs(10);
/// How long one `claude` command may take.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);

const WAIT_GRACE: Duration = Duration::from_secs(5);
const ACCEPT_RETRY: Duration = Duration::from_millis(100);

/// Called after new events reach a subscription, so a UI loop outside tokio can wake up. It runs
/// under the engine's lock, so it must only signal, such as sending to winit's event loop proxy.
pub type Wake = Box<dyn Fn() + Send + Sync>;

/// Where the engine serves and what it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineConfig {
    /// The app socket's path; its folder must be private to the user.
    pub socket: PathBuf,
    /// The `claude` executable.
    pub claude: PathBuf,
    /// How often `claude agents --json` runs; the first run is at start.
    pub poll_every: Duration,
    /// How often each known chat's process is checked.
    pub pid_check_every: Duration,
    /// How long a chat missing from `claude agents --json` may stay silent before it is gone.
    pub gone_after: Duration,
    /// How long one `claude` command may take.
    pub command_timeout: Duration,
}

impl EngineConfig {
    /// The app socket in CodeHUD's private folder, the given `claude`, and the standard timings.
    ///
    /// # Errors
    /// Returns [`Error::Socket`] when the socket folder cannot be found.
    pub fn new(claude: impl Into<PathBuf>) -> Result<Self> {
        Ok(Self {
            socket: UnixTransport::app()?.path().to_owned(),
            claude: claude.into(),
            poll_every: POLL_EVERY,
            pid_check_every: PID_CHECK_EVERY,
            gone_after: GONE_AFTER,
            command_timeout: COMMAND_TIMEOUT,
        })
    }
}

/// The events of one subscriber: first every current chat, then each change.
#[derive(Debug)]
pub struct Subscription {
    receiver: mpsc::UnboundedReceiver<Event>,
}

impl Subscription {
    /// The next event if one is ready, without waiting; for a UI loop.
    pub fn try_recv(&mut self) -> Option<Event> {
        self.receiver.try_recv().ok()
    }

    /// Waits for the next event; `None` once the engine has stopped.
    pub async fn recv(&mut self) -> Option<Event> {
        self.receiver.recv().await
    }
}

struct Subscriber {
    sender: mpsc::UnboundedSender<Event>,
    wake: Option<Wake>,
}

impl fmt::Debug for Subscriber {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Subscriber")
            .field("wake", &self.wake.is_some())
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct State {
    registry: Registry,
    waiters: HashMap<QuestionId, oneshot::Sender<Option<HookOutput>>>,
    subscribers: Vec<Subscriber>,
    connection: Option<ConnectionStatus>,
}

impl State {
    fn publish(&mut self, outcome: Outcome) {
        for question in outcome.closed {
            if let Some(waiter) = self.waiters.remove(&question) {
                let _ = waiter.send(None);
            }
        }
        let events: Vec<Event> = outcome
            .changed
            .into_iter()
            .map(|session| Event::SessionChanged { session })
            .chain(
                outcome
                    .removed
                    .into_iter()
                    .map(|id| Event::SessionRemoved { id }),
            )
            .collect();
        self.broadcast(events);
    }

    fn set_connection(&mut self, status: ConnectionStatus) {
        if self.connection.as_ref() != Some(&status) {
            self.connection = Some(status.clone());
            self.broadcast(vec![Event::Connection { status }]);
        }
    }

    fn broadcast(&mut self, events: Vec<Event>) {
        if events.is_empty() {
            return;
        }
        self.subscribers.retain(|subscriber| {
            let open = events
                .iter()
                .all(|event| subscriber.sender.send(event.clone()).is_ok());
            if open && let Some(wake) = &subscriber.wake {
                wake();
            }
            open
        });
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The running engine. Dropping it stops every task and removes the app socket.
#[derive(Debug)]
pub struct Engine {
    state: Arc<Mutex<State>>,
    tasks: JoinSet<()>,
    _endpoint: UnixEndpoint,
}

impl Engine {
    /// Serves the app socket and starts polling `claude` and checking pids, on the current tokio
    /// runtime.
    ///
    /// # Errors
    /// Returns [`Error::Socket`] when the socket folder is not private to the user, another
    /// process serves the socket or a file that is not a socket sits there, and [`Error::Io`]
    /// when the listener cannot join the runtime.
    pub async fn start(config: EngineConfig) -> Result<Self> {
        let endpoint = UnixTransport::new(&config.socket).listen()?;
        let listener = endpoint.listener().try_clone()?;
        listener.set_nonblocking(true)?;
        let listener = UnixListener::from_std(listener)?;
        let state = Arc::new(Mutex::new(State {
            registry: Registry::new(config.gone_after),
            waiters: HashMap::new(),
            subscribers: Vec::new(),
            connection: None,
        }));
        let config = Arc::new(config);
        let mut tasks = JoinSet::new();
        tasks.spawn(accept(listener, Arc::clone(&state)));
        tasks.spawn(poll_claude(Arc::clone(&state), Arc::clone(&config)));
        tasks.spawn(check_pids(Arc::clone(&state), config.pid_check_every));
        Ok(Self {
            state,
            tasks,
            _endpoint: endpoint,
        })
    }

    /// Subscribes to the event stream: the connection status when known and every current chat,
    /// then each change. `wake` runs after each batch of events.
    pub fn subscribe(&self, wake: Option<Wake>) -> Subscription {
        let (sender, receiver) = mpsc::unbounded_channel();
        let mut state = lock(&self.state);
        let snapshot = state
            .connection
            .clone()
            .map(|status| Event::Connection { status })
            .into_iter()
            .chain(
                state
                    .registry
                    .sessions()
                    .into_iter()
                    .map(|session| Event::SessionChanged { session }),
            );
        for event in snapshot {
            let _ = sender.send(event);
        }
        if let Some(wake) = &wake {
            wake();
        }
        state.subscribers.push(Subscriber { sender, wake });
        Subscription { receiver }
    }

    /// Every chat as it is now.
    pub fn sessions(&self) -> Vec<Session> {
        lock(&self.state).registry.sessions()
    }

    /// Whether CodeHUD reaches Claude Code; none before the first `claude` run ends.
    pub fn connection(&self) -> Option<ConnectionStatus> {
        lock(&self.state).connection.clone()
    }

    /// Sends `output` to the hook waiting on `question`, which then prints it; no output lets
    /// Claude Code carry on as if CodeHUD were not there. The question closes.
    ///
    /// # Errors
    /// Returns [`Error::NotWaiting`] when no hook waits on the question any more.
    pub fn reply(&self, question: QuestionId, output: Option<HookOutput>) -> Result<()> {
        let mut state = lock(&self.state);
        let not_waiting = || Error::NotWaiting {
            question: question.get(),
        };
        let waiter = state.waiters.remove(&question).ok_or_else(not_waiting)?;
        waiter.send(output).map_err(|_| not_waiting())?;
        let outcome = state.registry.answered(question);
        state.publish(outcome);
        Ok(())
    }

    /// Stops every task and waits for them to end, then removes the app socket.
    pub async fn shutdown(mut self) {
        self.tasks.shutdown().await;
    }
}

async fn accept(listener: UnixListener, state: Arc<Mutex<State>>) {
    let mut connections = JoinSet::new();
    let uid = current_uid();
    loop {
        while connections.try_join_next().is_some() {}
        match listener.accept().await {
            Ok((stream, _)) => {
                let same_user = stream.peer_cred().is_ok_and(|peer| peer.uid() == uid);
                if same_user {
                    connections.spawn(serve(stream, Arc::clone(&state)));
                }
            }
            Err(_) => time::sleep(ACCEPT_RETRY).await,
        }
    }
}

async fn read_message(reader: &mut OwnedReadHalf) -> codehud_shared::Result<Option<Message>> {
    let mut prefix = [0; 4];
    match reader.read_exact(&mut prefix).await {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let mut body = vec![0; frame_len(prefix)?];
    reader.read_exact(&mut body).await?;
    decode_body(&body).map(Some)
}

async fn write_message(writer: &mut OwnedWriteHalf, message: &Message) -> bool {
    match encode_frame(message) {
        Ok(frame) => writer.write_all(&frame).await.is_ok(),
        Err(_) => false,
    }
}

/// What a connection does after a hook event.
enum AfterEvent {
    /// Send this answer to the hook; no output for an event that needs no decision.
    Reply(Option<HookOutput>),
    /// The hook went away before an answer came.
    Gone,
}

async fn serve(stream: UnixStream, state: Arc<Mutex<State>>) {
    let (mut reader, mut writer) = stream.into_split();
    loop {
        let message = match read_message(&mut reader).await {
            Ok(Some(message)) => message,
            Ok(None) => return,
            Err(error) => {
                let goes_on = matches!(
                    error,
                    codehud_shared::Error::UnsupportedVersion { .. }
                        | codehud_shared::Error::UnknownMessage { .. }
                        | codehud_shared::Error::Json(_)
                );
                let answered = match Message::from_error(&error) {
                    Some(reply) => write_message(&mut writer, &reply).await,
                    None => false,
                };
                if goes_on && answered {
                    continue;
                }
                return;
            }
        };
        let reply = match message {
            Message::HookEvent { input, wait_ms } => {
                match on_hook_event(&state, &input, wait_ms, &mut reader).await {
                    AfterEvent::Reply(output) => Message::HookReply { output },
                    AfterEvent::Gone => return,
                }
            }
            _ => Message::Error {
                code: ErrorCode::UnknownMessage,
                message: "the app socket takes only hook events".to_owned(),
            },
        };
        if !write_message(&mut writer, &reply).await {
            return;
        }
    }
}

/// Applies a hook event, and for a blocking event waits for its answer; any other event is
/// answered at once with no output, which tells the hook it was applied.
async fn on_hook_event(
    state: &Mutex<State>,
    input: &HookInput,
    wait_ms: Option<u64>,
    reader: &mut OwnedReadHalf,
) -> AfterEvent {
    let pending = {
        let mut state = lock(state);
        let outcome = state.registry.apply(input, Instant::now());
        let pending = match (wait_ms, outcome.asked) {
            (Some(_), Some(question)) => {
                let (sender, receiver) = oneshot::channel();
                state.waiters.insert(question, sender);
                Some((question, receiver))
            }
            _ => None,
        };
        state.publish(outcome);
        pending
    };
    let (Some(wait_ms), Some((question, receiver))) = (wait_ms, pending) else {
        return AfterEvent::Reply(None);
    };
    let deadline = Duration::from_millis(wait_ms) + WAIT_GRACE;
    tokio::select! {
        answer = receiver => AfterEvent::Reply(answer.unwrap_or(None)),
        () = hook_closed(reader) => {
            hook_gone(state, question);
            AfterEvent::Gone
        }
        () = time::sleep(deadline) => {
            hook_gone(state, question);
            AfterEvent::Gone
        }
    }
}

async fn hook_closed(reader: &mut OwnedReadHalf) {
    let mut buf = [0; 64];
    while let Ok(read) = reader.read(&mut buf).await {
        if read == 0 {
            return;
        }
    }
}

fn hook_gone(state: &Mutex<State>, question: QuestionId) {
    let mut state = lock(state);
    if state.waiters.remove(&question).is_some() {
        let outcome = state.registry.hook_gone(question);
        state.publish(outcome);
    }
}

async fn run_claude(config: &EngineConfig, args: &[&str]) -> Result<Vec<u8>> {
    let failed = |reason: String| Error::Claude {
        args: args.join(" "),
        reason,
    };
    let child = Command::new(&config.claude)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| failed(error.to_string()))?;
    let output = time::timeout(config.command_timeout, child.wait_with_output())
        .await
        .map_err(|_| failed("it took too long".to_owned()))?
        .map_err(|error| failed(error.to_string()))?;
    if !output.status.success() {
        return Err(failed(format!("it exited with {}", output.status)));
    }
    Ok(output.stdout)
}

async fn poll_once(
    config: &EngineConfig,
    known: Option<String>,
) -> Result<(String, Vec<AgentEntry>)> {
    let version = match known {
        Some(version) => version,
        None => parse_version(&run_claude(config, &["--version"]).await?)?,
    };
    let agents = parse_agents(&run_claude(config, &["agents", "--json"]).await?)?;
    Ok((version, agents))
}

async fn poll_claude(state: Arc<Mutex<State>>, config: Arc<EngineConfig>) {
    let mut version = None;
    let mut ticks = time::interval(config.poll_every);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        let polled = poll_once(&config, version.take()).await;
        let mut state = lock(&state);
        match polled {
            Ok((known, agents)) => {
                version = Some(known.clone());
                let outcome = state.registry.reconcile(&agents, Instant::now());
                state.publish(outcome);
                state.set_connection(ConnectionStatus::Connected { version: known });
            }
            Err(_) => state.set_connection(ConnectionStatus::Lost),
        }
    }
}

async fn check_pids(state: Arc<Mutex<State>>, every: Duration) {
    let mut ticks = time::interval(every);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        let mut state = lock(&state);
        let outcome = state.registry.prune(process_exists, Instant::now());
        state.publish(outcome);
    }
}

/// Whether a process with this id exists; a process of another user counts.
fn process_exists(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if pid <= 0 {
        return false;
    }
    // SAFETY: signal 0 sends nothing; kill only checks that the process exists.
    let result = unsafe { libc::kill(pid, 0) };
    result == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}
