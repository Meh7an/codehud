//! The engine: serves the app socket for `codehud-hook` and `codehud claude` relays, keeps the
//! sessions registry, asks `claude agents --json` who is running, checks that each chat's process
//! is alive, sends each answer once its undo window has passed, and streams every change to the
//! interface. It runs on the caller's tokio runtime; the registry itself is plain code under one
//! lock that is never held across an await.

use std::{
    collections::HashMap,
    fmt, io,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use codehud_shared::{
    Answer, AnswerFailure, AnswerId, AnswerStatus, ConnectionStatus, ErrorCode, Event, HookInput,
    HookOutput, Message, QuestionId, QuestionKind, RelayOutcome, Session, SessionId, SessionState,
    decode_body, encode_frame, frame_len,
    transport::{
        Transport,
        unix::{UnixEndpoint, UnixTransport, current_uid},
    },
};
use codehud_theme::{DesignId, Theme};
use serde_json::Value;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{
        UnixListener, UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    process::Command,
    sync::{Notify, mpsc, oneshot},
    task::JoinSet,
    time::{self, MissedTickBehavior},
};

use crate::{
    Error, Result,
    agents::{AgentEntry, parse_agents, parse_version},
    answers::{AnswerProblem, UndoQueue, hook_output},
    sessions::{Outcome, Registry},
    terminal::{Forwarded, bring_forward},
};

/// How often `claude agents --json` runs.
pub const POLL_EVERY: Duration = Duration::from_secs(30);
/// How often each known chat's process is checked.
pub const PID_CHECK_EVERY: Duration = Duration::from_secs(2);
/// How long a chat missing from `claude agents --json` may stay silent before it is gone.
pub const GONE_AFTER: Duration = Duration::from_secs(10);
/// How long one `claude` command may take.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a relay may take to type a reply or send Esc before its connection is dropped.
pub const RELAY_TIMEOUT: Duration = Duration::from_secs(10);

const WAIT_GRACE: Duration = Duration::from_secs(5);
const ACCEPT_RETRY: Duration = Duration::from_millis(100);

/// How long a sent answer waits before it goes, so Undo can take it back: the design's
/// `timing.undo-window`.
pub fn undo_window() -> Duration {
    codehud_theme::tokens(Theme::Dark, DesignId::DEFAULT)
        .timing
        .undo_window
}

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
    /// How long a sent answer waits before it goes.
    pub undo_window: Duration,
    /// How long a relay may take to type a reply or send Esc.
    pub relay_timeout: Duration,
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
            undo_window: undo_window(),
            relay_timeout: RELAY_TIMEOUT,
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

/// A hook waiting on a question, and when it stops waiting.
#[derive(Debug)]
struct Waiter {
    sender: oneshot::Sender<Option<HookOutput>>,
    deadline: Instant,
}

/// One request for a relay, and where its result goes; none when the relay went away.
#[derive(Debug)]
struct RelayJob {
    request: Message,
    done: oneshot::Sender<Option<RelayOutcome>>,
}

/// A connected relay.
#[derive(Debug)]
struct RelayLink {
    connection: u64,
    jobs: mpsc::UnboundedSender<RelayJob>,
}

/// Where an answer goes once its undo window has passed.
#[derive(Debug)]
enum Delivery {
    Hook {
        question: QuestionId,
        output: HookOutput,
    },
    Reply {
        relay: u32,
        text: String,
    },
    Interrupt {
        relay: u32,
    },
}

#[derive(Debug)]
struct Outgoing {
    session: SessionId,
    delivery: Delivery,
}

/// A relay's result to wait for, after its request went.
type RelayWait = (AnswerId, SessionId, oneshot::Receiver<Option<RelayOutcome>>);

/// One frame from a relay, or the error frame to answer a frame it sent wrong.
type RelayFrame = std::result::Result<Message, Message>;

#[derive(Debug)]
struct State {
    registry: Registry,
    waiters: HashMap<QuestionId, Waiter>,
    subscribers: Vec<Subscriber>,
    connection: Option<ConnectionStatus>,
    relays: HashMap<u32, RelayLink>,
    outbox: UndoQueue<Outgoing>,
    next_answer: u64,
    next_connection: u64,
}

fn answer_event(id: AnswerId, session: &SessionId, status: AnswerStatus) -> Event {
    Event::Answer {
        id,
        session: session.clone(),
        status,
    }
}

fn failures(dropped: Vec<(AnswerId, Outgoing)>, reason: &AnswerFailure) -> Vec<Event> {
    dropped
        .into_iter()
        .map(|(id, outgoing)| {
            answer_event(
                id,
                &outgoing.session,
                AnswerStatus::Failed {
                    reason: reason.clone(),
                },
            )
        })
        .collect()
}

fn unanswerable(problem: AnswerProblem) -> Error {
    Error::Unanswerable { problem }
}

fn is_hook_answer_to(outgoing: &Outgoing, question: QuestionId) -> bool {
    matches!(outgoing.delivery, Delivery::Hook { question: asked, .. } if asked == question)
}

impl State {
    fn publish(&mut self, outcome: Outcome) {
        let mut events: Vec<Event> = outcome
            .changed
            .into_iter()
            .map(|session| Event::SessionChanged { session })
            .chain(
                outcome
                    .removed
                    .iter()
                    .map(|id| Event::SessionRemoved { id: id.clone() }),
            )
            .collect();
        for question in outcome.closed {
            if let Some(waiter) = self.waiters.remove(&question) {
                let _ = waiter.sender.send(None);
            }
            let dropped = self
                .outbox
                .take_where(|outgoing| is_hook_answer_to(outgoing, question));
            events.extend(failures(dropped, &AnswerFailure::QuestionClosed));
        }
        for id in &outcome.removed {
            let dropped = self.outbox.take_where(|outgoing| &outgoing.session == id);
            events.extend(failures(dropped, &AnswerFailure::ChatGone));
        }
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

    /// Works out where `answer` goes, refusing one that does not fit; with the asking hook's
    /// deadline for an answer to a hook.
    fn prepare(
        &self,
        id: &SessionId,
        question: Option<QuestionId>,
        answer: Answer,
    ) -> Result<(Outgoing, Option<Instant>)> {
        let session = self
            .registry
            .session(id)
            .ok_or_else(|| unanswerable(AnswerProblem::UnknownChat))?;
        let delivery = match answer {
            Answer::Reply { text } => {
                let text = text.replace('\x1b', "");
                if text.trim().is_empty() {
                    return Err(unanswerable(AnswerProblem::EmptyText));
                }
                let relay = self.ready_relay(
                    &session,
                    question,
                    SessionState::Done,
                    AnswerProblem::NotAtPrompt,
                )?;
                Delivery::Reply { relay, text }
            }
            Answer::Interrupt => Delivery::Interrupt {
                relay: self.ready_relay(
                    &session,
                    question,
                    SessionState::Running,
                    AnswerProblem::NotRunning,
                )?,
            },
            answer => {
                let question =
                    question.ok_or_else(|| unanswerable(AnswerProblem::UnknownQuestion))?;
                let asked = session
                    .questions
                    .iter()
                    .find(|open| open.id == question)
                    .ok_or_else(|| unanswerable(AnswerProblem::UnknownQuestion))?;
                let tool_input = self
                    .registry
                    .tool_input(question)
                    .cloned()
                    .unwrap_or(Value::Null);
                let output =
                    hook_output(&asked.kind, &tool_input, &answer).map_err(unanswerable)?;
                let waiter = self.waiters.get(&question).ok_or(Error::NotWaiting {
                    question: question.get(),
                })?;
                if self
                    .outbox
                    .any(|outgoing| is_hook_answer_to(outgoing, question))
                {
                    return Err(unanswerable(AnswerProblem::AlreadyPending));
                }
                let outgoing = Outgoing {
                    session: id.clone(),
                    delivery: Delivery::Hook { question, output },
                };
                return Ok((outgoing, Some(waiter.deadline)));
            }
        };
        let outgoing = Outgoing {
            session: id.clone(),
            delivery,
        };
        Ok((outgoing, None))
    }

    /// The relay a reply or interrupt goes through, when the chat has one and is `ready`.
    fn ready_relay(
        &self,
        session: &Session,
        question: Option<QuestionId>,
        ready: SessionState,
        not_ready: AnswerProblem,
    ) -> Result<u32> {
        let relay = self
            .registry
            .relay_of(&session.id)
            .ok_or_else(|| unanswerable(AnswerProblem::NotRelayed))?;
        if session.state != ready {
            return Err(unanswerable(not_ready));
        }
        let end_of_turn = |id: QuestionId| {
            session
                .questions
                .iter()
                .any(|open| open.id == id && matches!(open.kind, QuestionKind::EndOfTurn { .. }))
        };
        if question.is_some_and(|id| !end_of_turn(id)) {
            return Err(unanswerable(AnswerProblem::UnknownQuestion));
        }
        let pending = self.outbox.any(|outgoing| {
            outgoing.session == session.id && !matches!(outgoing.delivery, Delivery::Hook { .. })
        });
        if pending {
            return Err(unanswerable(AnswerProblem::AlreadyPending));
        }
        Ok(relay)
    }

    /// Sends an answer whose undo window has passed; a relay's result is left to wait for.
    fn deliver(&mut self, id: AnswerId, outgoing: Outgoing) -> Option<RelayWait> {
        let Outgoing { session, delivery } = outgoing;
        let sent = match delivery {
            Delivery::Hook { question, output } => {
                self.deliver_to_hook(question, output).map(|()| None)
            }
            Delivery::Reply { relay, text } => self
                .deliver_to_relay(
                    &session,
                    relay,
                    SessionState::Done,
                    Message::RelaySend { text },
                )
                .map(Some),
            Delivery::Interrupt { relay } => self
                .deliver_to_relay(
                    &session,
                    relay,
                    SessionState::Running,
                    Message::RelayInterrupt,
                )
                .map(Some),
        };
        match sent {
            Ok(Some(receiver)) => Some((id, session, receiver)),
            Ok(None) => {
                self.broadcast(vec![answer_event(id, &session, AnswerStatus::Sent)]);
                None
            }
            Err(reason) => {
                let status = AnswerStatus::Failed { reason };
                self.broadcast(vec![answer_event(id, &session, status)]);
                None
            }
        }
    }

    fn deliver_to_hook(
        &mut self,
        question: QuestionId,
        output: HookOutput,
    ) -> std::result::Result<(), AnswerFailure> {
        let Some(waiter) = self.waiters.remove(&question) else {
            let still_open = self.registry.tool_input(question).is_some();
            return Err(if still_open {
                AnswerFailure::HookGone
            } else {
                AnswerFailure::QuestionClosed
            });
        };
        if waiter.sender.send(Some(output)).is_err() {
            return Err(AnswerFailure::HookGone);
        }
        let outcome = self.registry.answered(question);
        self.publish(outcome);
        Ok(())
    }

    fn deliver_to_relay(
        &mut self,
        session: &SessionId,
        relay: u32,
        ready: SessionState,
        request: Message,
    ) -> std::result::Result<oneshot::Receiver<Option<RelayOutcome>>, AnswerFailure> {
        let current = self
            .registry
            .session(session)
            .ok_or(AnswerFailure::ChatGone)?;
        if self.registry.relay_of(session) != Some(relay) {
            return Err(AnswerFailure::RelayGone);
        }
        if current.state != ready {
            return Err(AnswerFailure::NotReady);
        }
        let link = self.relays.get(&relay).ok_or(AnswerFailure::RelayGone)?;
        let (done, receiver) = oneshot::channel();
        link.jobs
            .send(RelayJob { request, done })
            .map_err(|_| AnswerFailure::RelayGone)?;
        Ok(receiver)
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The running engine. Dropping it stops every task and removes the app socket.
#[derive(Debug)]
pub struct Engine {
    state: Arc<Mutex<State>>,
    commits: Arc<Notify>,
    config: Arc<EngineConfig>,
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
            relays: HashMap::new(),
            outbox: UndoQueue::new(config.undo_window),
            next_answer: 1,
            next_connection: 1,
        }));
        let config = Arc::new(config);
        let commits = Arc::new(Notify::new());
        let mut tasks = JoinSet::new();
        tasks.spawn(accept(listener, Arc::clone(&state), config.relay_timeout));
        tasks.spawn(poll_claude(Arc::clone(&state), Arc::clone(&config)));
        tasks.spawn(check_pids(Arc::clone(&state), config.pid_check_every));
        tasks.spawn(commit_answers(Arc::clone(&state), Arc::clone(&commits)));
        Ok(Self {
            state,
            commits,
            config,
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

    /// Sends `output` to the hook waiting on `question` at once, with no undo window; no output
    /// lets Claude Code carry on as if CodeHUD were not there. The question closes.
    ///
    /// # Errors
    /// Returns [`Error::NotWaiting`] when no hook waits on the question any more.
    pub fn reply(&self, question: QuestionId, output: Option<HookOutput>) -> Result<()> {
        let mut state = lock(&self.state);
        let not_waiting = || Error::NotWaiting {
            question: question.get(),
        };
        let waiter = state.waiters.remove(&question).ok_or_else(not_waiting)?;
        waiter.sender.send(output).map_err(|_| not_waiting())?;
        let outcome = state.registry.answered(question);
        state.publish(outcome);
        Ok(())
    }

    /// Sends `answer` to the chat once the undo window has passed: a permission or choice
    /// answer to the hook waiting on `question`, a reply or interrupt through the chat's relay.
    /// The answer's progress comes as [`Event::Answer`] events, the first of them pending.
    ///
    /// # Errors
    /// Returns [`Error::Unanswerable`] when the answer does not fit the question or the chat,
    /// such as a reply to a chat outside a relay or to one that is not at its prompt, and
    /// [`Error::NotWaiting`] when no hook waits on the question any more.
    pub fn answer(
        &self,
        session: &SessionId,
        question: Option<QuestionId>,
        answer: Answer,
    ) -> Result<AnswerId> {
        let now = Instant::now();
        let mut state = lock(&self.state);
        let (outgoing, deadline) = state.prepare(session, question, answer)?;
        let id = AnswerId::new(state.next_answer);
        state.next_answer += 1;
        let goes_at = state.outbox.hold(id, outgoing, now, deadline);
        let undo_ms =
            u64::try_from(goes_at.saturating_duration_since(now).as_millis()).unwrap_or(u64::MAX);
        let pending = answer_event(id, session, AnswerStatus::Pending { undo_ms });
        state.broadcast(vec![pending]);
        drop(state);
        self.commits.notify_one();
        Ok(id)
    }

    /// Takes back an answer that still waits out its undo window; its question stays open.
    ///
    /// # Errors
    /// Returns [`Error::UndoTooLate`] when the answer already went (or failed, or was taken back)
    /// and [`Error::UnknownAnswer`] for an id the engine never gave.
    pub fn undo(&self, answer: AnswerId) -> Result<()> {
        let mut state = lock(&self.state);
        match state.outbox.undo(answer, Instant::now()) {
            Some(outgoing) => {
                let undone = answer_event(answer, &outgoing.session, AnswerStatus::Undone);
                state.broadcast(vec![undone]);
                Ok(())
            }
            None if answer.get() < state.next_answer => Err(Error::UndoTooLate {
                answer: answer.get(),
            }),
            None => Err(Error::UnknownAnswer {
                answer: answer.get(),
            }),
        }
    }

    /// Brings the chat's terminal forward: its window and tab where the terminal allows it, else
    /// the app it runs in. A chat whose process is not known yet is looked up with
    /// `claude agents --json` first.
    ///
    /// # Errors
    /// Returns [`Error::TerminalNotFound`] when no app runs the chat, [`Error::Claude`] when the
    /// lookup fails, and [`Error::TerminalUnavailable`] on systems that cannot do this yet.
    pub async fn open_terminal(&self, session: &SessionId) -> Result<Forwarded> {
        let known = lock(&self.state).registry.claude_pid(session);
        let pid = match known {
            Some(pid) => pid,
            None => {
                let agents = parse_agents(&run_claude(&self.config, &["agents", "--json"]).await?)?;
                let mut state = lock(&self.state);
                let outcome = state.registry.reconcile(&agents, Instant::now());
                state.publish(outcome);
                state
                    .registry
                    .claude_pid(session)
                    .ok_or(Error::TerminalNotFound)?
            }
        };
        bring_forward(pid).await
    }

    /// Stops every task and waits for them to end, then removes the app socket.
    pub async fn shutdown(mut self) {
        self.tasks.shutdown().await;
    }
}

async fn accept(listener: UnixListener, state: Arc<Mutex<State>>, relay_timeout: Duration) {
    let mut connections = JoinSet::new();
    let uid = current_uid();
    loop {
        while connections.try_join_next().is_some() {}
        match listener.accept().await {
            Ok((stream, _)) => {
                let Ok(peer) = stream.peer_cred() else {
                    continue;
                };
                if peer.uid() == uid {
                    let peer_pid = peer.pid().and_then(|pid| u32::try_from(pid).ok());
                    let state = Arc::clone(&state);
                    connections.spawn(serve(stream, state, peer_pid, relay_timeout));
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

/// The error frame for a frame the peer sent wrong, when the connection can go on.
fn recoverable(error: &codehud_shared::Error) -> Option<Message> {
    let goes_on = matches!(
        error,
        codehud_shared::Error::UnsupportedVersion { .. }
            | codehud_shared::Error::UnknownMessage { .. }
            | codehud_shared::Error::Json(_)
    );
    if goes_on {
        Message::from_error(error)
    } else {
        None
    }
}

fn refused(message: &str) -> Message {
    Message::Error {
        code: ErrorCode::Refused,
        message: message.to_owned(),
    }
}

/// What a connection does after a hook event.
enum AfterEvent {
    /// Send this answer to the hook; no output for an event that needs no decision.
    Reply(Option<HookOutput>),
    /// The hook went away before an answer came.
    Gone,
}

async fn serve(
    stream: UnixStream,
    state: Arc<Mutex<State>>,
    peer_pid: Option<u32>,
    relay_timeout: Duration,
) {
    let (mut reader, mut writer) = stream.into_split();
    loop {
        let message = match read_message(&mut reader).await {
            Ok(Some(message)) => message,
            Ok(None) => return,
            Err(error) => {
                if let Some(reply) = recoverable(&error) {
                    if write_message(&mut writer, &reply).await {
                        continue;
                    }
                    return;
                }
                if let Some(reply) = Message::from_error(&error) {
                    let _ = write_message(&mut writer, &reply).await;
                }
                return;
            }
        };
        let reply = match message {
            Message::HookEvent {
                input,
                wait_ms,
                relay,
            } => match on_hook_event(&state, &input, wait_ms, relay, &mut reader).await {
                AfterEvent::Reply(output) => Message::HookReply { output },
                AfterEvent::Gone => return,
            },
            Message::RelayHello {
                relay_pid,
                child_pid,
                ..
            } if peer_pid == Some(relay_pid) => {
                let relay = Relay {
                    pid: relay_pid,
                    child_pid,
                    timeout: relay_timeout,
                };
                serve_relay(reader, writer, state, relay).await;
                return;
            }
            Message::RelayHello { .. } => refused("relay_pid is not the process that connected"),
            Message::Error { .. } => continue,
            _ => refused("this message needs a relay hello first"),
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
    relay: Option<u32>,
    reader: &mut OwnedReadHalf,
) -> AfterEvent {
    let pending = {
        let mut state = lock(state);
        let now = Instant::now();
        let outcome = state.registry.apply_from(input, relay, now);
        let pending = match (wait_ms, outcome.asked) {
            (Some(wait_ms), Some(question)) => {
                let (sender, receiver) = oneshot::channel();
                let deadline = now + Duration::from_millis(wait_ms);
                state.waiters.insert(question, Waiter { sender, deadline });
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
        let dropped = state
            .outbox
            .take_where(|outgoing| is_hook_answer_to(outgoing, question));
        let failed = failures(dropped, &AnswerFailure::HookGone);
        let outcome = state.registry.hook_gone(question);
        state.publish(outcome);
        state.broadcast(failed);
    }
}

/// A relay that said hello on a connection.
#[derive(Debug, Clone, Copy)]
struct Relay {
    pid: u32,
    child_pid: u32,
    timeout: Duration,
}

/// Serves a relay's connection: registers the relay, passes it one request at a time and
/// unregisters it when the connection closes.
async fn serve_relay(
    reader: OwnedReadHalf,
    mut writer: OwnedWriteHalf,
    state: Arc<Mutex<State>>,
    relay: Relay,
) {
    let (jobs_sender, mut jobs) = mpsc::unbounded_channel();
    let connection = {
        let mut state = lock(&state);
        let connection = state.next_connection;
        state.next_connection += 1;
        let link = RelayLink {
            connection,
            jobs: jobs_sender,
        };
        state.relays.insert(relay.pid, link);
        let outcome = state.registry.relay_connected(relay.pid, relay.child_pid);
        state.publish(outcome);
        connection
    };
    let (frames_sender, mut frames) = mpsc::unbounded_channel();
    let reading = tokio::spawn(read_frames(reader, frames_sender));
    loop {
        tokio::select! {
            job = jobs.recv() => {
                let Some(job) = job else {
                    break;
                };
                let outcome = run_job(&mut writer, &mut frames, &job.request, relay.timeout).await;
                let lost = outcome.is_none();
                let _ = job.done.send(outcome);
                if lost {
                    break;
                }
            }
            frame = frames.recv() => {
                let reply = match frame {
                    Some(Ok(Message::Error { .. })) => continue,
                    Some(Ok(_)) => refused("a relay only answers the app's requests"),
                    Some(Err(reply)) => reply,
                    None => break,
                };
                if !write_message(&mut writer, &reply).await {
                    break;
                }
            }
        }
    }
    reading.abort();
    let mut state = lock(&state);
    let ours = state
        .relays
        .get(&relay.pid)
        .is_some_and(|link| link.connection == connection);
    if ours {
        state.relays.remove(&relay.pid);
        let outcome = state.registry.relay_disconnected(relay.pid);
        state.publish(outcome);
    }
}

/// Reads a relay's frames into `sender` until the connection closes.
async fn read_frames(mut reader: OwnedReadHalf, sender: mpsc::UnboundedSender<RelayFrame>) {
    loop {
        let frame = match read_message(&mut reader).await {
            Ok(Some(message)) => Ok(message),
            Ok(None) => return,
            Err(error) => match recoverable(&error) {
                Some(reply) => Err(reply),
                None => {
                    if let Some(reply) = Message::from_error(&error) {
                        let _ = sender.send(Err(reply));
                    }
                    return;
                }
            },
        };
        if sender.send(frame).is_err() {
            return;
        }
    }
}

/// Sends one request and waits for the relay's result; none when the relay is gone or too slow.
async fn run_job(
    writer: &mut OwnedWriteHalf,
    frames: &mut mpsc::UnboundedReceiver<RelayFrame>,
    request: &Message,
    timeout: Duration,
) -> Option<RelayOutcome> {
    if !write_message(writer, request).await {
        return None;
    }
    let result = async {
        while let Some(frame) = frames.recv().await {
            let reply = match frame {
                Ok(Message::RelayResult { outcome }) => return Some(outcome),
                Ok(Message::Error { .. }) => continue,
                Ok(_) => refused("a relay only answers the app's requests"),
                Err(reply) => reply,
            };
            if !write_message(writer, &reply).await {
                return None;
            }
        }
        None
    };
    time::timeout(timeout, result).await.ok().flatten()
}

/// Sends each answer when its undo window has passed.
async fn commit_answers(state: Arc<Mutex<State>>, commits: Arc<Notify>) {
    let mut waits = JoinSet::new();
    loop {
        while waits.try_join_next().is_some() {}
        let next = {
            let mut guard = lock(&state);
            for (id, outgoing) in guard.outbox.take_due(Instant::now()) {
                if let Some(wait) = guard.deliver(id, outgoing) {
                    waits.spawn(relay_result(Arc::clone(&state), wait));
                }
            }
            guard.outbox.next_due()
        };
        match next {
            Some(at) => {
                tokio::select! {
                    () = time::sleep_until(time::Instant::from_std(at)) => {}
                    () = commits.notified() => {}
                }
            }
            None => commits.notified().await,
        }
    }
}

/// Reports what a relay did with a reply or interrupt.
async fn relay_result(state: Arc<Mutex<State>>, (id, session, receiver): RelayWait) {
    let status = match receiver.await {
        Ok(Some(RelayOutcome::Sent)) => AnswerStatus::Sent,
        Ok(Some(RelayOutcome::Refused { reason })) => AnswerStatus::Failed {
            reason: AnswerFailure::Refused { refusal: reason },
        },
        _ => AnswerStatus::Failed {
            reason: AnswerFailure::RelayGone,
        },
    };
    lock(&state).broadcast(vec![answer_event(id, &session, status)]);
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
