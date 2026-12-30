use std::thread::{self, JoinHandle};

use anyhow::Context;
use codehud_core::{
    Engine, EngineConfig, Finder, Forwarded, InstallPaths, Installer, State, default_hook_path,
    display_path,
};
use codehud_shared::{Event, SessionId};
use tokio::sync::mpsc;

/// What the app asks of the engine.
#[derive(Debug)]
pub(crate) enum Request {
    /// Bring a chat's terminal forward.
    OpenTerminal(SessionId),
    /// Stop serving and end the thread.
    Shutdown,
}

/// What the engine thread tells the app.
#[derive(Debug)]
pub(crate) enum Report {
    /// An event from the engine.
    Event(Event),
    /// A line for the log.
    Log(String),
}

/// The sessions engine on its own thread with a tokio runtime, so the app's event loop keeps
/// the main thread. Every event and log line goes to `report`.
pub(crate) struct EngineThread {
    requests: mpsc::UnboundedSender<Request>,
    thread: Option<JoinHandle<()>>,
}

impl EngineThread {
    /// Finds Claude Code, reads how its settings stand with CodeHUD, and starts the engine.
    /// When any step fails the thread says why and ends; the app runs on without chats.
    pub(crate) fn start(report: impl Fn(Report) + Send + 'static) -> Self {
        let (requests, receiver) = mpsc::unbounded_channel();
        let thread = thread::Builder::new()
            .name("codehud-engine".to_owned())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        report(Report::Log(format!("engine runtime failed: {error}")));
                        return;
                    }
                };
                if let Err(error) = runtime.block_on(serve(&report, receiver)) {
                    report(Report::Log(format!("engine stopped: {error:#}")));
                }
            })
            .ok();
        Self { requests, thread }
    }

    /// Sends `request` to the engine; nothing happens when it has stopped.
    pub(crate) fn send(&self, request: Request) {
        let _ = self.requests.send(request);
    }

    /// Stops the engine and waits for its thread.
    pub(crate) fn stop(&mut self) {
        self.send(Request::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

async fn serve(
    report: &impl Fn(Report),
    mut requests: mpsc::UnboundedReceiver<Request>,
) -> anyhow::Result<()> {
    let finder = Finder::standard()?;
    let claude = finder
        .find()
        .await
        .context("Claude Code was not found on this computer")?;
    report(Report::Log(format!(
        "Claude Code {} at {}",
        claude.version,
        claude.path.display()
    )));
    let paths = InstallPaths::standard(finder.claude_config_dir().await)?;
    let installer = Installer::new(paths, default_hook_path()?);
    let state = installer
        .state()
        .map_or_else(|error| error.to_string(), |state| describe(&state));
    report(Report::Log(format!(
        "its settings ({}) are {state}",
        display_path(&installer.paths().settings)
    )));
    let engine = Engine::start(EngineConfig::new(&claude.path)?)
        .await
        .context("serving the app socket (is another CodeHUD or codehud dev running?)")?;
    let mut events = engine.subscribe(None);
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Some(event) => report(Report::Event(event)),
                None => break,
            },
            request = requests.recv() => match request {
                Some(Request::OpenTerminal(session)) => {
                    let line = match engine.open_terminal(&session).await {
                        Ok(Forwarded::Tab) => "its tab is in front".to_owned(),
                        Ok(forwarded) => format!("{forwarded:?} in front"),
                        Err(error) => error.to_string(),
                    };
                    report(Report::Log(format!("open in terminal: {line}")));
                }
                Some(Request::Shutdown) | None => break,
            },
        }
    }
    engine.shutdown().await;
    Ok(())
}

fn describe(state: &State) -> String {
    match state {
        State::Blocked(block) => format!("blocked: {block}"),
        other => format!("{other:?}"),
    }
}
