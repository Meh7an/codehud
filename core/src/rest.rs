//! The HUD at rest, the same on every system (D119-D126): the badge's counts, the ticker's
//! lines and when each line shows. The owner feeds chats, the connection, quiet mode and the
//! HUD opening in with the time, and draws what [`TickerQueue::current`] gives.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::Path,
    time::{Duration, Instant},
};

use codehud_shared::{
    ConnectionStatus, Question, QuestionId, QuestionKind, Session, SessionId, SessionState,
};
use serde_json::Value;

use crate::{games::GameSettings, settings::Settings, theme::text};

/// How many chats the badge counts in each status; ended chats are left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BadgeCounts {
    /// Chats that need an answer.
    pub needs: usize,
    /// Chats Claude is working in.
    pub running: usize,
    /// Chats done with a result.
    pub done: usize,
}

impl BadgeCounts {
    /// The counts of `sessions`.
    pub fn of<'a>(sessions: impl IntoIterator<Item = &'a Session>) -> Self {
        sessions
            .into_iter()
            .fold(Self::default(), |mut counts, session| {
                match session.state {
                    SessionState::NeedsAnswer => counts.needs += 1,
                    SessionState::Running => counts.running += 1,
                    SessionState::Done => counts.done += 1,
                    _ => {}
                }
                counts
            })
    }
}

/// What a ticker line is about, which gives its icon and color and tells when it stops being
/// true.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LineKind {
    /// A question of a chat, answerable from the HUD or waiting in its terminal.
    Needs {
        /// The chat.
        session: SessionId,
        /// The question.
        question: QuestionId,
    },
    /// A chat's turn ended with a result to read.
    Done {
        /// The chat.
        session: SessionId,
    },
    /// CodeHUD cannot reach Claude Code.
    Offline,
}

impl LineKind {
    /// Its place in the queue: the offline line first, then needs-you lines, then done lines.
    fn rank(&self) -> u8 {
        match self {
            Self::Offline => 0,
            Self::Needs { .. } => 1,
            Self::Done { .. } => 2,
        }
    }
}

/// One line of the ticker: what it is about and what it reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TickerLine {
    /// What it is about.
    pub kind: LineKind,
    /// What it reads, from the strings file.
    pub text: String,
}

/// The line showing and when it folds.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    line: TickerLine,
    until: Instant,
}

/// What the queue remembers of a chat.
#[derive(Debug, Clone, Default)]
struct Chat {
    state: Option<SessionState>,
    open: HashSet<QuestionId>,
    seen: HashSet<QuestionId>,
}

/// The ticker's schedule (D126): a line for each question CodeHUD has not seen before, for a
/// turn that ended with a result, and for each loss of the connection. Lines wait their turn,
/// the offline line first, then needs-you lines, then done lines, oldest first within each,
/// and each shows for `timing.ticker-fold`. A line no longer true when its turn comes is
/// dropped, and one that stops being true while it shows folds at once. Quiet mode and an
/// open HUD clear the ticker and drop the lines that come meanwhile.
#[derive(Debug, Clone)]
pub struct TickerQueue {
    fold: Duration,
    chats: HashMap<SessionId, Chat>,
    queue: VecDeque<TickerLine>,
    current: Option<Shown>,
    lost: bool,
    quiet: bool,
    hud_open: bool,
}

impl TickerQueue {
    /// An empty queue whose lines each show for `fold` (`timing.ticker-fold`).
    #[must_use]
    pub fn new(fold: Duration) -> Self {
        Self {
            fold,
            chats: HashMap::new(),
            queue: VecDeque::new(),
            current: None,
            lost: false,
            quiet: false,
            hud_open: false,
        }
    }

    /// The line showing, if any.
    #[must_use]
    pub fn current(&self) -> Option<&TickerLine> {
        self.current.as_ref().map(|shown| &shown.line)
    }

    /// Whether CodeHUD cannot reach Claude Code, so the badge carries the offline mark.
    #[must_use]
    pub fn lost(&self) -> bool {
        self.lost
    }

    /// When [`Self::tick`] next has something to do: the showing line's fold.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        self.current.as_ref().map(|shown| shown.until)
    }

    /// Takes a chat as it is now: its new questions make lines, and a turn that ended with a
    /// result makes a done line.
    pub fn session_changed(&mut self, session: &Session, now: Instant) {
        let chat = self.chats.entry(session.id.clone()).or_default();
        let before = chat.state.replace(session.state);
        chat.open = session
            .questions
            .iter()
            .map(|question| question.id)
            .collect();
        let mut lines = Vec::new();
        for question in &session.questions {
            if !chat.seen.insert(question.id) {
                continue;
            }
            if let Some(text) = needs_text(session, question) {
                lines.push(TickerLine {
                    kind: LineKind::Needs {
                        session: session.id.clone(),
                        question: question.id,
                    },
                    text,
                });
            }
        }
        let turn_ended = matches!(
            before,
            Some(SessionState::Running | SessionState::NeedsAnswer)
        ) && session.state == SessionState::Done;
        if turn_ended && has_result(session) {
            lines.push(TickerLine {
                kind: LineKind::Done {
                    session: session.id.clone(),
                },
                text: text::ticker_done(&project(&session.cwd)),
            });
        }
        for line in lines {
            self.enqueue(line);
        }
        self.advance(now);
    }

    /// Forgets a chat that ended; its lines are no longer true.
    pub fn session_removed(&mut self, id: &SessionId, now: Instant) {
        self.chats.remove(id);
        self.advance(now);
    }

    /// Takes the connection's status: a loss makes the offline line and puts the mark on the
    /// badge until Claude Code answers again.
    pub fn connection(&mut self, status: &ConnectionStatus, now: Instant) {
        match status {
            ConnectionStatus::Lost if !self.lost => {
                self.lost = true;
                self.enqueue(TickerLine {
                    kind: LineKind::Offline,
                    text: text::ticker_offline().to_owned(),
                });
            }
            ConnectionStatus::Connected { .. } => self.lost = false,
            _ => {}
        }
        self.advance(now);
    }

    /// Turns quiet mode on or off; on, it clears the ticker and drops the lines that come.
    pub fn set_quiet(&mut self, quiet: bool, now: Instant) {
        self.quiet = quiet;
        self.advance(now);
    }

    /// Tells the queue the HUD opened or closed; open, the ticker is cleared and the lines
    /// that come are dropped, since the open HUD shows every chat.
    pub fn set_hud_open(&mut self, open: bool, now: Instant) {
        self.hud_open = open;
        self.advance(now);
    }

    /// Folds the showing line once its time is up and shows the next.
    pub fn tick(&mut self, now: Instant) {
        self.advance(now);
    }

    fn silenced(&self) -> bool {
        self.quiet || self.hud_open
    }

    fn enqueue(&mut self, line: TickerLine) {
        if self.silenced() {
            return;
        }
        let at = self
            .queue
            .iter()
            .position(|queued| queued.kind.rank() > line.kind.rank())
            .unwrap_or(self.queue.len());
        self.queue.insert(at, line);
    }

    fn is_true(&self, kind: &LineKind) -> bool {
        match kind {
            LineKind::Needs { session, question } => self
                .chats
                .get(session)
                .is_some_and(|chat| chat.open.contains(question)),
            LineKind::Done { session } => self
                .chats
                .get(session)
                .is_some_and(|chat| chat.state == Some(SessionState::Done)),
            LineKind::Offline => self.lost,
        }
    }

    fn advance(&mut self, now: Instant) {
        if self.silenced() {
            self.current = None;
            self.queue.clear();
            return;
        }
        if let Some(shown) = &self.current
            && (now >= shown.until || !self.is_true(&shown.line.kind))
        {
            self.current = None;
        }
        while self.current.is_none() {
            let Some(line) = self.queue.pop_front() else {
                break;
            };
            if self.is_true(&line.kind) {
                self.current = Some(Shown {
                    line,
                    until: now + self.fold,
                });
            }
        }
    }
}

/// The text of a question's needs-you line: `ticker.needs` with the question, or
/// `ticker.terminal` for one waiting in the terminal; `None` for the end of a turn.
fn needs_text(session: &Session, question: &Question) -> Option<String> {
    let project = project(&session.cwd);
    match &question.kind {
        QuestionKind::Terminal { .. } => Some(text::ticker_terminal(&project)),
        QuestionKind::EndOfTurn { .. } => None,
        _ => question_text(question).map(|asked| text::ticker_needs(&project, &asked)),
    }
}

/// Whether the chat's turn left a result to read.
fn has_result(session: &Session) -> bool {
    session.questions.iter().any(|question| {
        matches!(
            &question.kind,
            QuestionKind::EndOfTurn { result: Some(result) } if !result.is_empty()
        )
    })
}

/// The project a chat works in: the last part of its folder (D124's `{project}`).
#[must_use]
pub fn project(cwd: &Path) -> String {
    cwd.file_name().map_or_else(
        || cwd.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// What a question asks, in the HUD's words (D124): a permission names the command, file,
/// site, query or tool, and a choice gives Claude's own first question. `None` for a question
/// that asks nothing the HUD can show: the end of a turn, or one waiting in the terminal.
#[must_use]
pub fn question_text(question: &Question) -> Option<String> {
    match &question.kind {
        QuestionKind::Permission {
            tool_name,
            tool_input,
            ..
        } => Some(permission_text(tool_name, tool_input)),
        QuestionKind::Choice { questions } => Some(
            questions
                .first()
                .map(|first| {
                    if first.question.is_empty() {
                        first.header.clone()
                    } else {
                        first.question.clone()
                    }
                })
                .filter(|asked| !asked.is_empty())
                .unwrap_or_else(|| text::status_needs().to_owned()),
        ),
        _ => None,
    }
}

/// A permission question for `tool` asked with `input`, falling back to the tool's name when
/// the input lacks what the question names.
fn permission_text(tool: &str, input: &Value) -> String {
    let field = |key: &str| {
        input
            .get(key)
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
    };
    let named = match tool {
        "Bash" => field("command").map(text::permission_question),
        "Edit" | "MultiEdit" => field("file_path").map(|path| text::permission_edit(&file(path))),
        "NotebookEdit" => field("notebook_path").map(|path| text::permission_edit(&file(path))),
        "Write" => field("file_path").map(|path| text::permission_write(&file(path))),
        "Read" => field("file_path").map(|path| text::permission_read(&file(path))),
        "WebFetch" => field("url").map(|url| text::permission_fetch(host(url))),
        "WebSearch" => field("query").map(text::permission_search),
        _ => mcp_tool(tool).map(|(server, name)| text::permission_mcp(name, server)),
    };
    named.unwrap_or_else(|| text::permission_other(tool))
}

/// The last part of `path`, the file's name.
fn file(path: &str) -> String {
    project(Path::new(path))
}

/// The host of `url`: after the scheme, without a user, a port, a path, a query or a
/// fragment; the whole of `url` when none is left.
fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = match authority.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next().unwrap_or(bracketed),
        None => authority.split(':').next().unwrap_or(authority),
    };
    if host.is_empty() { url } else { host }
}

/// The server and the tool of an MCP tool named `mcp__<server>__<tool>`.
fn mcp_tool(name: &str) -> Option<(&str, &str)> {
    let (server, tool) = name.strip_prefix("mcp__")?.split_once("__")?;
    (!server.is_empty() && !tool.is_empty()).then_some((server, tool))
}

/// Whether quiet mode holds now (D126): the app or game in front is full screen, and quiet
/// mode is on for that game, or globally when no game is in front.
#[must_use]
pub fn quiet_now(settings: &Settings, game: Option<&GameSettings>, full_screen: bool) -> bool {
    full_screen
        && game.map_or_else(
            || settings.general.quiet_mode(),
            |game| game.quiet_mode(settings),
        )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use codehud_shared::{ChoiceOption, ChoiceQuestion};
    use serde_json::json;

    use super::*;

    const FOLD: Duration = Duration::from_secs(6);

    fn session(id: &str, folder: &str, state: SessionState, questions: Vec<Question>) -> Session {
        Session {
            id: SessionId::new(id),
            cwd: PathBuf::from(format!("/Users/sam/work/{folder}")),
            name: None,
            pid: None,
            relayed: false,
            state,
            questions,
        }
    }

    fn question(id: u64, kind: QuestionKind) -> Question {
        Question {
            id: QuestionId::new(id),
            agent_type: None,
            kind,
        }
    }

    fn permission(id: u64, tool: &str, input: Value) -> Question {
        question(
            id,
            QuestionKind::Permission {
                tool_name: tool.to_owned(),
                tool_input: input,
                suggestions: Vec::new(),
            },
        )
    }

    fn bash(id: u64, command: &str) -> Question {
        permission(id, "Bash", json!({ "command": command }))
    }

    fn end_of_turn(id: u64, result: Option<&str>) -> Question {
        question(
            id,
            QuestionKind::EndOfTurn {
                result: result.map(str::to_owned),
            },
        )
    }

    fn needs(id: &str, folder: &str, questions: Vec<Question>) -> Session {
        session(id, folder, SessionState::NeedsAnswer, questions)
    }

    fn texts(queue: &TickerQueue) -> Option<&str> {
        queue.current().map(|line| line.text.as_str())
    }

    #[test]
    fn test_badge_counts_each_status_and_leaves_out_ended_chats() {
        let sessions = [
            needs("a", "api", vec![bash(1, "ls")]),
            session("b", "web", SessionState::Running, Vec::new()),
            session("c", "cli", SessionState::Running, Vec::new()),
            session("d", "docs", SessionState::Done, Vec::new()),
            session("e", "old", SessionState::Ended, Vec::new()),
        ];

        let counts = BadgeCounts::of(&sessions);

        assert_eq!(
            counts,
            BadgeCounts {
                needs: 1,
                running: 2,
                done: 1
            }
        );
    }

    #[test]
    fn test_question_text_names_the_command_file_site_query_or_tool() {
        let cases = [
            (bash(1, "pnpm add jose"), "Allow Bash to run pnpm add jose?"),
            (
                permission(2, "Edit", json!({ "file_path": "/w/api/src/limiter.ts" })),
                "Allow Claude to edit limiter.ts?",
            ),
            (
                permission(
                    3,
                    "NotebookEdit",
                    json!({ "notebook_path": "/w/nb/plot.ipynb" }),
                ),
                "Allow Claude to edit plot.ipynb?",
            ),
            (
                permission(4, "Write", json!({ "file_path": "/w/api/README.md" })),
                "Allow Claude to write README.md?",
            ),
            (
                permission(5, "Read", json!({ "file_path": "/etc/hosts" })),
                "Allow Claude to read hosts?",
            ),
            (
                permission(
                    6,
                    "WebFetch",
                    json!({ "url": "https://sam@docs.rs:443/tokio?x#y" }),
                ),
                "Allow Claude to open docs.rs?",
            ),
            (
                permission(7, "WebSearch", json!({ "query": "redis rate limit" })),
                "Allow Claude to search the web for redis rate limit?",
            ),
            (
                permission(8, "mcp__plugin_allot_allot__acquire_lease", json!({})),
                "Allow Claude to use acquire_lease from plugin_allot_allot?",
            ),
            (
                permission(9, "ExitPlanMode", json!({ "plan": "..." })),
                "Allow Claude to use ExitPlanMode?",
            ),
            (
                permission(10, "Edit", json!({})),
                "Allow Claude to use Edit?",
            ),
        ];

        for (asked, expected) in cases {
            assert_eq!(question_text(&asked).as_deref(), Some(expected));
        }
    }

    #[test]
    fn test_question_text_gives_a_choice_its_first_question() {
        let option = |label: &str| ChoiceOption {
            label: label.to_owned(),
            description: String::new(),
        };
        let choice = question(
            1,
            QuestionKind::Choice {
                questions: vec![
                    ChoiceQuestion {
                        question: "Which store should the rate limiter use?".to_owned(),
                        header: "Store".to_owned(),
                        options: vec![option("Redis"), option("Postgres")],
                        multi_select: false,
                    },
                    ChoiceQuestion {
                        question: "Which port?".to_owned(),
                        header: "Port".to_owned(),
                        options: vec![option("6379")],
                        multi_select: false,
                    },
                ],
            },
        );
        let waiting = question(
            2,
            QuestionKind::Terminal {
                waiting_for: Some("permission prompt".to_owned()),
            },
        );

        assert_eq!(
            question_text(&choice).as_deref(),
            Some("Which store should the rate limiter use?")
        );
        assert_eq!(question_text(&waiting), None);
        assert_eq!(question_text(&end_of_turn(3, Some("Done."))), None);
    }

    #[test]
    fn test_host_keeps_bracketed_addresses_and_falls_back_to_the_url() {
        assert_eq!(host("http://[::1]:8080/x"), "::1");
        assert_eq!(host("localhost:3000"), "localhost");
        assert_eq!(host("://"), "://");
    }

    #[test]
    fn test_a_new_question_shows_for_the_fold_then_folds() {
        let start = Instant::now();
        let mut queue = TickerQueue::new(FOLD);

        queue.session_changed(&needs("a", "api", vec![bash(1, "ls")]), start);

        assert_eq!(texts(&queue), Some("api needs you: Allow Bash to run ls?"));
        assert_eq!(queue.next_deadline(), Some(start + FOLD));
        queue.tick(start + FOLD - Duration::from_millis(1));
        assert!(queue.current().is_some());
        queue.tick(start + FOLD);
        assert_eq!(queue.current(), None);
        assert_eq!(queue.next_deadline(), None);
    }

    #[test]
    fn test_a_question_already_seen_makes_no_second_line() {
        let start = Instant::now();
        let mut queue = TickerQueue::new(FOLD);
        let chat = needs("a", "api", vec![bash(1, "ls")]);

        queue.session_changed(&chat, start);
        queue.tick(start + FOLD);
        queue.session_changed(&chat, start + FOLD);

        assert_eq!(queue.current(), None);
    }

    #[test]
    fn test_needs_lines_go_before_done_lines_oldest_first() {
        let start = Instant::now();
        let mut queue = TickerQueue::new(FOLD);
        queue.session_changed(&session("d", "docs", SessionState::Running, vec![]), start);
        queue.session_changed(&needs("a", "api", vec![bash(1, "ls")]), start);
        queue.session_changed(
            &session(
                "d",
                "docs",
                SessionState::Done,
                vec![end_of_turn(2, Some("Updated the guide."))],
            ),
            start,
        );
        queue.session_changed(&needs("b", "web", vec![bash(3, "pwd")]), start);

        let mut shown = Vec::new();
        for turn in 0..4 {
            let at = start + FOLD * turn;
            queue.tick(at);
            shown.push(texts(&queue).map(str::to_owned));
        }

        assert_eq!(
            shown,
            vec![
                Some("api needs you: Allow Bash to run ls?".to_owned()),
                Some("web needs you: Allow Bash to run pwd?".to_owned()),
                Some("docs is done. Read the result when you have a moment.".to_owned()),
                None,
            ]
        );
    }

    #[test]
    fn test_a_line_no_longer_true_at_its_turn_is_dropped() {
        let start = Instant::now();
        let mut queue = TickerQueue::new(FOLD);
        queue.session_changed(&needs("a", "api", vec![bash(1, "ls")]), start);
        queue.session_changed(&needs("b", "web", vec![bash(2, "pwd")]), start);
        queue.session_changed(&needs("c", "cli", vec![bash(3, "date")]), start);

        queue.session_changed(&session("b", "web", SessionState::Running, vec![]), start);
        queue.session_removed(&SessionId::new("c"), start);
        queue.tick(start + FOLD);

        assert_eq!(queue.current(), None);
    }

    #[test]
    fn test_a_showing_line_that_stops_being_true_folds_at_once() {
        let start = Instant::now();
        let mut queue = TickerQueue::new(FOLD);
        queue.session_changed(&needs("a", "api", vec![bash(1, "ls")]), start);
        queue.session_changed(&needs("b", "web", vec![bash(2, "pwd")]), start);
        let answered = start + Duration::from_secs(2);

        queue.session_changed(
            &session("a", "api", SessionState::Running, vec![]),
            answered,
        );

        assert_eq!(texts(&queue), Some("web needs you: Allow Bash to run pwd?"));
        assert_eq!(queue.next_deadline(), Some(answered + FOLD));
    }

    #[test]
    fn test_done_line_only_when_a_turn_ends_with_a_result() {
        let start = Instant::now();
        let mut queue = TickerQueue::new(FOLD);
        let done = |id: &str, result: Option<&str>| {
            session(id, id, SessionState::Done, vec![end_of_turn(9, result)])
        };

        queue.session_changed(&done("fresh", None), start);
        queue.session_changed(&session("esc", "esc", SessionState::Running, vec![]), start);
        queue.session_changed(&done("esc", None), start);
        let shown_before = queue.current().cloned();
        queue.session_changed(&session("api", "api", SessionState::Running, vec![]), start);
        queue.session_changed(&done("api", Some("Switched the limiter to Redis.")), start);

        assert_eq!(shown_before, None);
        assert_eq!(
            texts(&queue),
            Some("api is done. Read the result when you have a moment.")
        );
    }

    #[test]
    fn test_questions_open_at_first_sight_make_lines_and_a_done_chat_does_not() {
        let start = Instant::now();
        let mut queue = TickerQueue::new(FOLD);
        let waiting = question(
            4,
            QuestionKind::Terminal {
                waiting_for: Some("permission prompt".to_owned()),
            },
        );

        queue.session_changed(
            &session(
                "d",
                "docs",
                SessionState::Done,
                vec![end_of_turn(1, Some("Done."))],
            ),
            start,
        );
        queue.session_changed(&needs("a", "api", vec![waiting]), start);

        assert_eq!(texts(&queue), Some("api needs you in the terminal."));
        queue.tick(start + FOLD);
        assert_eq!(queue.current(), None);
    }

    #[test]
    fn test_offline_line_shows_once_per_loss_and_the_mark_stays_until_connected() {
        let start = Instant::now();
        let mut queue = TickerQueue::new(FOLD);
        let connected = ConnectionStatus::Connected {
            version: "2.1.345".to_owned(),
        };
        queue.session_changed(&needs("a", "api", vec![bash(1, "ls")]), start);

        queue.connection(&ConnectionStatus::Lost, start);
        queue.connection(&ConnectionStatus::Lost, start);
        let while_needs = texts(&queue).map(str::to_owned);
        queue.tick(start + FOLD);
        let offline = texts(&queue).map(str::to_owned);
        queue.tick(start + FOLD * 2);
        let lost_after_fold = queue.lost();
        queue.connection(&connected, start + FOLD * 2);

        assert_eq!(
            while_needs.as_deref(),
            Some("api needs you: Allow Bash to run ls?")
        );
        assert_eq!(
            offline.as_deref(),
            Some("Can't reach Claude Code. Check that it's running; CodeHUD keeps trying.")
        );
        assert_eq!(queue.current(), None);
        assert!(lost_after_fold);
        assert!(!queue.lost());
    }

    #[test]
    fn test_the_offline_line_goes_first_and_drops_once_connected() {
        let start = Instant::now();
        let mut queue = TickerQueue::new(FOLD);
        queue.session_changed(&needs("a", "api", vec![bash(1, "ls")]), start);
        queue.session_changed(&needs("b", "web", vec![bash(2, "pwd")]), start);

        queue.connection(&ConnectionStatus::Lost, start);
        queue.tick(start + FOLD);
        let after_first = texts(&queue).map(str::to_owned);
        queue.connection(
            &ConnectionStatus::Connected {
                version: "2.1.345".to_owned(),
            },
            start + FOLD,
        );

        assert!(
            after_first
                .as_deref()
                .is_some_and(|line| line.starts_with("Can't reach Claude Code"))
        );
        assert_eq!(texts(&queue), Some("web needs you: Allow Bash to run pwd?"));
    }

    #[test]
    fn test_quiet_mode_clears_the_ticker_and_drops_lines_that_come() {
        let start = Instant::now();
        let mut queue = TickerQueue::new(FOLD);
        queue.session_changed(&needs("a", "api", vec![bash(1, "ls")]), start);
        queue.session_changed(&needs("b", "web", vec![bash(2, "pwd")]), start);

        queue.set_quiet(true, start);
        let during = queue.current().cloned();
        queue.session_changed(&needs("c", "cli", vec![bash(3, "date")]), start);
        queue.set_quiet(false, start);

        assert_eq!(during, None);
        assert_eq!(queue.current(), None);
        assert_eq!(queue.next_deadline(), None);
    }

    #[test]
    fn test_opening_the_hud_clears_the_ticker_and_nothing_replays_after() {
        let start = Instant::now();
        let mut queue = TickerQueue::new(FOLD);
        queue.session_changed(&needs("a", "api", vec![bash(1, "ls")]), start);
        queue.session_changed(&needs("b", "web", vec![bash(2, "pwd")]), start);

        queue.set_hud_open(true, start);
        queue.session_changed(&needs("c", "cli", vec![bash(3, "date")]), start);
        queue.set_hud_open(false, start + FOLD);
        queue.session_changed(&needs("d", "docs", vec![bash(4, "whoami")]), start + FOLD);

        assert_eq!(
            texts(&queue),
            Some("docs needs you: Allow Bash to run whoami?")
        );
    }

    #[test]
    fn test_quiet_now_needs_full_screen_and_takes_the_game_first() {
        let mut settings = Settings::default();
        settings.general.quiet_mode = Some(true);
        let loud_game = GameSettings {
            quiet_mode: Some(false),
            ..GameSettings::default()
        };
        let plain_game = GameSettings::default();

        assert!(!quiet_now(&settings, None, false));
        assert!(quiet_now(&settings, None, true));
        assert!(!quiet_now(&settings, Some(&loud_game), true));
        assert!(quiet_now(&settings, Some(&plain_game), true));
    }
}
