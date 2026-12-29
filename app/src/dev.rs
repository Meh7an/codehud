//! `codehud dev`: a console for answering chats before the HUD exists, for development and
//! manual tests. It starts the engine with the `claude` the finder finds, prints every chat,
//! question and answer as they change, and reads one command per line (`help` lists them).

use std::{
    collections::{BTreeMap, HashMap},
    io::{self, BufRead},
    process::ExitCode,
    thread,
};

use anyhow::Context;
use codehud_core::{
    Change, ChangeKind, Engine, EngineConfig, Finder, Forwarded, InstallPaths, Installer, LineKind,
    Plan, State, default_hook_path, display_path,
};
use codehud_shared::{
    Answer, AnswerFailure, AnswerId, AnswerStatus, ChoiceQuestion, ConnectionStatus, Event,
    PermissionChange, PermissionUpdate, QuestionId, QuestionKind, RuleBehavior, RuleSet, Session,
    SessionId, SessionState,
};
use tokio::sync::mpsc;

const HELP: &str = "\
Commands:
  allow <question>            allow once
  always <question>           allow and apply the changes the request suggests
  deny <question> [message]   refuse, with an optional reason for Claude
  stop <question>             refuse and stop Claude's turn
  pick <question> <picks>     answer a choice: option numbers per question, ',' between
                              picks, ';' between questions, '=text' for your own text
  reply <chat> <text>         type a reply through the chat's relay
  interrupt <chat>            send Esc through the chat's relay
  undo [<answer>]             take back an answer still waiting to go (the last one by default)
  open <chat>                 bring the chat's terminal forward
  list                        print every chat
  connect                     show the change that adds CodeHUD's hooks to Claude Code's settings
  disconnect                  show the change that takes them out again
  yes                         make the change just shown (any other line drops it)
  help                        print this list
  quit                        stop";

const PREVIEW_CHARS: usize = 300;

/// An answer with the chat and the question it goes to.
type Addressed = (SessionId, Option<QuestionId>, Answer);

/// One pick for one question of a choice.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Pick {
    /// An option, by its number from 1.
    Option(usize),
    /// The user's own text.
    Text(String),
}

/// One line the console understood.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Command {
    Allow(u64),
    Always(u64),
    Deny {
        question: u64,
        message: Option<String>,
        interrupt: bool,
    },
    Pick {
        question: u64,
        picks: Vec<Vec<Pick>>,
    },
    Reply {
        chat: usize,
        text: String,
    },
    Interrupt(usize),
    Undo(Option<u64>),
    Open(usize),
    List,
    Connect,
    Disconnect,
    Yes,
    Help,
    Quit,
}

fn number<T: std::str::FromStr>(word: Option<&str>, what: &str) -> Result<T, String> {
    word.and_then(|word| word.parse().ok())
        .ok_or_else(|| format!("give the {what}'s number"))
}

fn rest(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Reads `1,3;=extra large`: option numbers or `=text` per question.
fn parse_picks(text: &str) -> Result<Vec<Vec<Pick>>, String> {
    text.split(';')
        .map(|question| {
            let question = question.trim();
            if let Some(own) = question.strip_prefix('=') {
                return Ok(vec![Pick::Text(own.trim().to_owned())]);
            }
            question
                .split(',')
                .map(|pick| {
                    pick.trim()
                        .parse()
                        .map(Pick::Option)
                        .map_err(|_| format!("\"{}\" is not an option number", pick.trim()))
                })
                .collect()
        })
        .collect()
}

fn parse(line: &str) -> Result<Command, String> {
    let line = line.trim();
    let (word, tail) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let (first, after_first) = {
        let tail = tail.trim_start();
        tail.split_once(char::is_whitespace).unwrap_or((tail, ""))
    };
    let first = (!first.is_empty()).then_some(first);
    match word {
        "allow" => Ok(Command::Allow(number(first, "question")?)),
        "always" => Ok(Command::Always(number(first, "question")?)),
        "deny" => Ok(Command::Deny {
            question: number(first, "question")?,
            message: rest(after_first),
            interrupt: false,
        }),
        "stop" => Ok(Command::Deny {
            question: number(first, "question")?,
            message: None,
            interrupt: true,
        }),
        "pick" => Ok(Command::Pick {
            question: number(first, "question")?,
            picks: parse_picks(after_first)?,
        }),
        "reply" => Ok(Command::Reply {
            chat: number(first, "chat")?,
            text: rest(after_first).ok_or("give the reply's text")?,
        }),
        "interrupt" => Ok(Command::Interrupt(number(first, "chat")?)),
        "undo" => Ok(Command::Undo(match first {
            Some(_) => Some(number(first, "answer")?),
            None => None,
        })),
        "open" => Ok(Command::Open(number(first, "chat")?)),
        "list" => Ok(Command::List),
        "connect" => Ok(Command::Connect),
        "disconnect" => Ok(Command::Disconnect),
        "yes" => Ok(Command::Yes),
        "help" => Ok(Command::Help),
        "quit" | "exit" => Ok(Command::Quit),
        "" => Err(String::new()),
        other => Err(format!("unknown command \"{other}\"; type help")),
    }
}

/// The labels a choice's picks name, per question text.
fn choice_answers(
    questions: &[ChoiceQuestion],
    picks: &[Vec<Pick>],
) -> Result<BTreeMap<String, Vec<String>>, String> {
    if picks.len() != questions.len() {
        return Err(format!(
            "this choice asks {} questions; separate their picks with ';'",
            questions.len()
        ));
    }
    questions
        .iter()
        .zip(picks)
        .map(|(question, picks)| {
            let labels = picks
                .iter()
                .map(|pick| match pick {
                    Pick::Text(text) => Ok(text.clone()),
                    Pick::Option(number) => number
                        .checked_sub(1)
                        .and_then(|index| question.options.get(index))
                        .map(|option| option.label.clone())
                        .ok_or_else(|| format!("\"{}\" has no option {number}", question.question)),
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok((question.question.clone(), labels))
        })
        .collect()
}

fn preview(text: &str) -> String {
    let mut shown: String = text.chars().take(PREVIEW_CHARS).collect();
    if shown.len() < text.len() {
        shown.push_str("...");
    }
    shown.replace('\n', " ")
}

fn state_name(state: SessionState) -> &'static str {
    match state {
        SessionState::Running => "running",
        SessionState::NeedsAnswer => "needs an answer",
        SessionState::Done => "done",
        _ => "ended",
    }
}

fn failure_name(reason: &AnswerFailure) -> String {
    match reason {
        AnswerFailure::QuestionClosed => "the question closed before it went".to_owned(),
        AnswerFailure::HookGone => "the hook stopped waiting; answer in the terminal".to_owned(),
        AnswerFailure::ChatGone => "the chat ended".to_owned(),
        AnswerFailure::RelayGone => "the relay went away".to_owned(),
        AnswerFailure::NotReady => "the chat is not at its prompt or not working".to_owned(),
        AnswerFailure::Refused { refusal } => format!("the relay refused: {}", refusal.as_str()),
        other => format!("{other:?}"),
    }
}

fn state_line(state: &State) -> String {
    match state {
        State::NotConnected => "not connected".to_owned(),
        State::Connected => "connected".to_owned(),
        State::Outdated => "connected by another CodeHUD hook path".to_owned(),
        State::Blocked(block) => format!("blocked: {block}"),
        State::Malformed(problem) => format!("cannot be read: {problem}"),
        other => format!("{other:?}"),
    }
}

/// Prints a change as the Setup window's change box shows it.
fn print_change(change: &Change) {
    let verb = match change.kind() {
        ChangeKind::Connect => "adds CodeHUD's hooks to",
        ChangeKind::Update => "replaces CodeHUD's hooks in",
        _ => "takes CodeHUD's hooks out of",
    };
    println!("This change {verb} {}:", display_path(change.path()));
    for hunk in change.hunks() {
        println!("@@ line {} @@", hunk.old_start);
        for line in &hunk.lines {
            let prefix = match line.kind {
                LineKind::Added => '+',
                LineKind::Removed => '-',
                _ => ' ',
            };
            println!("{prefix}{}", line.text);
        }
    }
    println!("Type yes to make this change; any other line leaves the file as it is.");
}

/// The chats the console has seen, numbered in the order they appeared, and a settings change
/// shown and waiting for a yes.
#[derive(Debug)]
struct Console {
    installer: Installer,
    shown: Option<Change>,
    order: Vec<SessionId>,
    sessions: HashMap<SessionId, Session>,
    last_answer: Option<AnswerId>,
}

impl Console {
    fn new(installer: Installer) -> Self {
        Self {
            installer,
            shown: None,
            order: Vec::new(),
            sessions: HashMap::new(),
            last_answer: None,
        }
    }

    fn show_plan(&mut self, plan: codehud_core::Result<Plan>) {
        match plan {
            Ok(Plan::Change(change)) => {
                print_change(&change);
                self.shown = Some(change);
            }
            Ok(_) => println!("Nothing to change: the settings are already that way."),
            Err(error) => println!("No change: {error}"),
        }
    }

    fn make_shown_change(&mut self, shown: Option<Change>) {
        let Some(change) = shown else {
            println!("No change waits for a yes; run connect or disconnect first.");
            return;
        };
        match self.installer.apply(&change) {
            Ok(()) => println!(
                "Done. Claude Code's settings are now {}.",
                self.installer
                    .state()
                    .map_or_else(|error| error.to_string(), |state| state_line(&state))
            ),
            Err(error) => println!("Not changed: {error}"),
        }
    }

    fn number_of(&mut self, id: &SessionId) -> usize {
        if let Some(index) = self.order.iter().position(|known| known == id) {
            return index + 1;
        }
        self.order.push(id.clone());
        self.order.len()
    }

    fn chat(&self, number: usize) -> Result<&Session, String> {
        number
            .checked_sub(1)
            .and_then(|index| self.order.get(index))
            .and_then(|id| self.sessions.get(id))
            .ok_or_else(|| format!("no chat {number}"))
    }

    fn question(&self, number: u64) -> Result<(&Session, &QuestionKind), String> {
        let id = QuestionId::new(number);
        self.sessions
            .values()
            .find_map(|session| {
                let question = session.questions.iter().find(|open| open.id == id)?;
                Some((session, &question.kind))
            })
            .ok_or_else(|| format!("no open question {number}"))
    }

    fn show(&mut self, event: Event) {
        match event {
            Event::Connection { status } => match status {
                ConnectionStatus::Connected { version } => {
                    println!("connected to Claude Code {version}");
                }
                _ => println!("can't reach Claude Code; still trying"),
            },
            Event::SessionChanged { session } => {
                let number = self.number_of(&session.id);
                print_session(number, &session);
                self.sessions.insert(session.id.clone(), session);
            }
            Event::SessionRemoved { id } => {
                let number = self.number_of(&id);
                self.sessions.remove(&id);
                println!("chat {number} ended");
            }
            Event::Answer {
                id,
                session,
                status,
            } => {
                let number = self.number_of(&session);
                let line = match status {
                    AnswerStatus::Pending { undo_ms } => {
                        format!("goes in {undo_ms} ms; \"undo {}\" takes it back", id.get())
                    }
                    AnswerStatus::Undone => "taken back; the question is open again".to_owned(),
                    AnswerStatus::Sent => "sent".to_owned(),
                    AnswerStatus::Failed { reason } => {
                        format!("not sent: {}", failure_name(&reason))
                    }
                    other => format!("{other:?}"),
                };
                println!("answer {} to chat {number}: {line}", id.get());
            }
            _ => {}
        }
    }

    fn list(&mut self) {
        let sessions: Vec<Session> = self.sessions.values().cloned().collect();
        if sessions.is_empty() {
            println!("no chats right now");
        }
        for session in sessions {
            let number = self.number_of(&session.id);
            print_session(number, &session);
        }
    }

    async fn execute(&mut self, engine: &Engine, command: Command) {
        let shown = self.shown.take();
        match command {
            Command::Help | Command::Quit => println!("{HELP}"),
            Command::List => self.list(),
            Command::Connect => self.show_plan(self.installer.plan_connect()),
            Command::Disconnect => self.show_plan(self.installer.plan_disconnect()),
            Command::Yes => self.make_shown_change(shown),
            Command::Open(chat) => match self.chat(chat) {
                Ok(session) => match engine.open_terminal(&session.id).await {
                    Ok(Forwarded::Tab) => println!("chat {chat}: its tab is in front"),
                    Ok(_) => println!("chat {chat}: its app is in front"),
                    Err(error) => println!("chat {chat}: {error}"),
                },
                Err(message) => println!("{message}"),
            },
            Command::Undo(answer) => {
                let Some(answer) = answer.map(AnswerId::new).or(self.last_answer) else {
                    println!("no answer to take back");
                    return;
                };
                if let Err(error) = engine.undo(answer) {
                    println!("{error}");
                }
            }
            command => match self.answer_for(command) {
                Ok((session, question, answer)) => {
                    match engine.answer(&session, question, answer) {
                        Ok(id) => self.last_answer = Some(id),
                        Err(error) => println!("not sent: {error}"),
                    }
                }
                Err(message) => println!("{message}"),
            },
        }
    }

    /// The chat, question and answer a command sends.
    fn answer_for(&self, command: Command) -> Result<Addressed, String> {
        let to_question = |number: u64, answer: Answer| -> Result<Addressed, String> {
            let (session, _) = self.question(number)?;
            Ok((session.id.clone(), Some(QuestionId::new(number)), answer))
        };
        match command {
            Command::Allow(question) => to_question(question, Answer::Allow),
            Command::Always(question) => match self.question(question)? {
                (_, QuestionKind::Permission { suggestions, .. }) => to_question(
                    question,
                    Answer::AllowAlways {
                        updates: suggestions.clone(),
                    },
                ),
                _ => Err(format!("question {question} is not a permission")),
            },
            Command::Deny {
                question,
                message,
                interrupt,
            } => to_question(question, Answer::Deny { message, interrupt }),
            Command::Pick { question, picks } => match self.question(question)? {
                (_, QuestionKind::Choice { questions }) => {
                    let answers = choice_answers(questions, &picks)?;
                    to_question(question, Answer::Choose { answers })
                }
                _ => Err(format!("question {question} is not a choice")),
            },
            Command::Reply { chat, text } => {
                Ok((self.chat(chat)?.id.clone(), None, Answer::Reply { text }))
            }
            Command::Interrupt(chat) => Ok((self.chat(chat)?.id.clone(), None, Answer::Interrupt)),
            other => Err(format!("{other:?} sends no answer")),
        }
    }
}

fn describe_rules(verb: &str, set: &RuleSet) -> String {
    let rules: Vec<String> = set
        .rules
        .iter()
        .map(|rule| match &rule.rule_content {
            Some(content) => format!("{}({content})", rule.tool_name),
            None => rule.tool_name.clone(),
        })
        .collect();
    let behavior = set.behavior.as_ref().map_or("", RuleBehavior::as_str);
    format!("{verb} {behavior} rules {}", rules.join(", "))
}

/// What one permission change does, in words, with where it is kept.
fn describe_update(update: &PermissionUpdate) -> String {
    let change = match &update.change {
        PermissionChange::AddRules(set) => describe_rules("add", set),
        PermissionChange::ReplaceRules(set) => describe_rules("replace with", set),
        PermissionChange::RemoveRules(set) => describe_rules("remove", set),
        PermissionChange::SetMode(mode) => format!("switch the mode to {mode}"),
        PermissionChange::AddDirectories(folders) => format!("add folders {}", folders.join(", ")),
        PermissionChange::RemoveDirectories(folders) => {
            format!("remove folders {}", folders.join(", "))
        }
        PermissionChange::Unknown(kind) => format!("apply a {kind} change"),
        other => format!("apply {other:?}"),
    };
    match &update.destination {
        Some(destination) => format!("{change} (kept in {})", destination.as_str()),
        None => change,
    }
}

fn print_session(number: usize, session: &Session) {
    let project = session.cwd.file_name().map_or_else(
        || session.cwd.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let relayed = if session.relayed { ", relayed" } else { "" };
    println!(
        "chat {number} | {project} | {}{relayed}",
        state_name(session.state)
    );
    for question in &session.questions {
        let id = question.id.get();
        let agent = question
            .agent_type
            .as_deref()
            .map(|agent| format!(" (from {agent})"))
            .unwrap_or_default();
        match &question.kind {
            QuestionKind::Permission {
                tool_name,
                tool_input,
                suggestions,
            } => {
                println!(
                    "  question {id}{agent}: allow {tool_name}? {}",
                    preview(&tool_input.to_string())
                );
                for update in suggestions {
                    println!("    always would {}", describe_update(update));
                }
            }
            QuestionKind::Choice { questions } => {
                println!("  question {id}{agent}: a choice");
                for choice in questions {
                    let picks = if choice.multi_select {
                        "any number of picks"
                    } else {
                        "one pick"
                    };
                    println!("    \"{}\" ({picks})", choice.question);
                    for (index, option) in choice.options.iter().enumerate() {
                        println!(
                            "      {}. {} - {}",
                            index + 1,
                            option.label,
                            option.description
                        );
                    }
                }
            }
            QuestionKind::EndOfTurn { result } => match result {
                Some(result) => println!("  question {id}: done: {}", preview(result)),
                None => println!("  question {id}: at its prompt"),
            },
            QuestionKind::Terminal { waiting_for } => println!(
                "  question {id}: waiting in the terminal ({})",
                waiting_for.as_deref().unwrap_or("no details")
            ),
            other => println!("  question {id}: {other:?}"),
        }
    }
}

async fn console() -> anyhow::Result<ExitCode> {
    let finder = Finder::standard()?;
    let claude = finder
        .find()
        .await
        .context("Claude Code was not found on this computer")?;
    println!(
        "Claude Code {} at {}",
        claude.version,
        claude.path.display()
    );
    let paths = InstallPaths::standard(finder.claude_config_dir().await)?;
    let installer = Installer::new(paths, default_hook_path()?);
    let state = installer
        .state()
        .map_or_else(|error| error.to_string(), |state| state_line(&state));
    println!(
        "Its settings ({}) are {state}.",
        display_path(&installer.paths().settings)
    );
    let engine = Engine::start(EngineConfig::new(&claude.path)?).await?;
    let mut events = engine.subscribe(None);
    let (sender, mut lines) = mpsc::unbounded_channel();
    thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let Ok(line) = line else {
                break;
            };
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    println!("{HELP}");
    let mut console = Console::new(installer);
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Some(event) => console.show(event),
                None => break,
            },
            line = lines.recv() => match line.as_deref().map(parse) {
                None | Some(Ok(Command::Quit)) => break,
                Some(Ok(command)) => console.execute(&engine, command).await,
                Some(Err(message)) if message.is_empty() => {}
                Some(Err(message)) => println!("{message}"),
            },
        }
    }
    engine.shutdown().await;
    Ok(ExitCode::SUCCESS)
}

/// Runs the console until `quit` or the end of its input.
///
/// # Errors
/// Returns an error when Claude Code is not found or the engine cannot serve the app socket,
/// such as when the app already runs.
pub fn run() -> anyhow::Result<ExitCode> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(console())
}

#[cfg(test)]
mod tests {
    use codehud_shared::ChoiceOption;

    use super::*;

    fn choice(question: &str, labels: &[&str], multi_select: bool) -> ChoiceQuestion {
        ChoiceQuestion {
            question: question.to_owned(),
            header: String::new(),
            options: labels
                .iter()
                .map(|label| ChoiceOption {
                    label: (*label).to_owned(),
                    description: String::new(),
                })
                .collect(),
            multi_select,
        }
    }

    #[test]
    fn test_parse_reads_every_command() {
        assert_eq!(parse("allow 7"), Ok(Command::Allow(7)));
        assert_eq!(parse(" always  7 "), Ok(Command::Always(7)));
        assert_eq!(
            parse("deny 7 Not now, thanks"),
            Ok(Command::Deny {
                question: 7,
                message: Some("Not now, thanks".to_owned()),
                interrupt: false
            })
        );
        assert_eq!(
            parse("stop 7"),
            Ok(Command::Deny {
                question: 7,
                message: None,
                interrupt: true
            })
        );
        assert_eq!(
            parse("reply 2 Use the Write tool.\tPlease."),
            Ok(Command::Reply {
                chat: 2,
                text: "Use the Write tool.\tPlease.".to_owned()
            })
        );
        assert_eq!(parse("interrupt 2"), Ok(Command::Interrupt(2)));
        assert_eq!(parse("undo"), Ok(Command::Undo(None)));
        assert_eq!(parse("undo 4"), Ok(Command::Undo(Some(4))));
        assert_eq!(parse("open 1"), Ok(Command::Open(1)));
        assert_eq!(parse("connect"), Ok(Command::Connect));
        assert_eq!(parse("disconnect"), Ok(Command::Disconnect));
        assert_eq!(parse("yes"), Ok(Command::Yes));
        assert_eq!(parse("quit"), Ok(Command::Quit));
    }

    #[test]
    fn test_parse_refuses_missing_numbers_and_text() {
        assert!(parse("allow").is_err());
        assert!(parse("allow x").is_err());
        assert!(parse("reply 2").is_err());
        assert!(parse("dance").is_err());
        assert_eq!(parse("   "), Err(String::new()));
    }

    #[test]
    fn test_parse_picks_reads_numbers_and_own_text_per_question() {
        assert_eq!(
            parse("pick 9 1,3;=extra large"),
            Ok(Command::Pick {
                question: 9,
                picks: vec![
                    vec![Pick::Option(1), Pick::Option(3)],
                    vec![Pick::Text("extra large".to_owned())]
                ],
            })
        );
        assert!(parse("pick 9 one").is_err());
    }

    #[test]
    fn test_choice_answers_maps_picks_to_labels() {
        let questions = [
            choice("Which toppings?", &["Cheese", "Olives", "Mushrooms"], true),
            choice("Which size?", &["Small", "Large"], false),
        ];
        let picks = vec![
            vec![Pick::Option(1), Pick::Option(3)],
            vec![Pick::Text("extra large".to_owned())],
        ];

        let answers = choice_answers(&questions, &picks).expect("picks fit");

        assert_eq!(
            answers,
            BTreeMap::from([
                (
                    "Which toppings?".to_owned(),
                    vec!["Cheese".to_owned(), "Mushrooms".to_owned()]
                ),
                ("Which size?".to_owned(), vec!["extra large".to_owned()]),
            ])
        );
    }

    #[test]
    fn test_choice_answers_refuses_wrong_counts_and_options() {
        let questions = [choice("Which color?", &["Red", "Green"], false)];

        assert!(choice_answers(&questions, &[]).is_err());
        assert!(choice_answers(&questions, &[vec![Pick::Option(3)]]).is_err());
        assert!(choice_answers(&questions, &[vec![Pick::Option(0)]]).is_err());
    }
}
