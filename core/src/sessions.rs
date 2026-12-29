//! The sessions registry: every Claude Code chat CodeHUD knows, driven by hook events and checked
//! against `claude agents --json`. It holds no sockets, threads or clocks of its own: the engine
//! feeds it events and the current time, and acts on the [`Outcome`] of each step.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    time::{Duration, Instant},
};

use codehud_shared::{
    ChoiceQuestion, HookEvent, HookInput, NotificationType, PermissionUpdate, Question, QuestionId,
    QuestionKind, Session, SessionId, SessionStartSource, SessionState, ToolCall,
};
use serde_json::Value;

use crate::agents::{AgentEntry, AgentStatus};

const ASK_USER_QUESTION: &str = "AskUserQuestion";

/// What one step changed, for the engine to publish and act on.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Outcome {
    /// Chats that appeared or changed, as they are now, once each.
    pub changed: Vec<Session>,
    /// Chats that are gone.
    pub removed: Vec<SessionId>,
    /// Questions that closed; a hook still waiting on one is released with no decision.
    pub closed: Vec<QuestionId>,
    /// The question a PermissionRequest opened, which its hook waits on.
    pub asked: Option<QuestionId>,
}

impl Outcome {
    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty()
            && self.removed.is_empty()
            && self.closed.is_empty()
            && self.asked.is_none()
    }
}

/// The tool call a question asked about, to recognize the PostToolUse that settles it.
#[derive(Debug, Clone, PartialEq)]
struct Asker {
    agent_id: Option<String>,
    tool_name: String,
    tool_input: Value,
}

impl Asker {
    /// Whether `tool`, run by `agent_id`, is the call asked about. Every field of the asked input
    /// must be in the input that ran; Claude Code adds fields, such as AskUserQuestion's
    /// `answers`.
    fn asked_for(&self, agent_id: Option<&str>, tool: &ToolCall) -> bool {
        if self.agent_id.as_deref() != agent_id || self.tool_name != tool.tool_name {
            return false;
        }
        match (self.tool_input.as_object(), tool.tool_input.as_object()) {
            (Some(asked), Some(ran)) => {
                asked.iter().all(|(key, value)| ran.get(key) == Some(value))
            }
            _ => self.tool_input == tool.tool_input,
        }
    }
}

#[derive(Debug, Clone)]
struct Open {
    question: Question,
    asker: Option<Asker>,
}

impl Open {
    fn waits_for_user(&self) -> bool {
        !matches!(self.question.kind, QuestionKind::EndOfTurn { .. })
    }

    /// A Terminal question from `claude agents` or a Notification, standing in for a question
    /// CodeHUD never saw; any sign that the chat moved on clears it.
    fn is_placeholder(&self) -> bool {
        self.asker.is_none() && matches!(self.question.kind, QuestionKind::Terminal { .. })
    }
}

#[derive(Debug, Clone)]
struct Tracked {
    cwd: PathBuf,
    name: Option<String>,
    pid: Option<u32>,
    relay: Option<u32>,
    open: Vec<Open>,
    hooked: bool,
    last_heard: Instant,
}

impl Tracked {
    fn new(cwd: PathBuf, now: Instant) -> Self {
        Self {
            cwd,
            name: None,
            pid: None,
            relay: None,
            open: Vec::new(),
            hooked: false,
            last_heard: now,
        }
    }

    fn state(&self) -> SessionState {
        if self.open.iter().any(Open::waits_for_user) {
            SessionState::NeedsAnswer
        } else if self.open.is_empty() {
            SessionState::Running
        } else {
            SessionState::Done
        }
    }

    fn snapshot(&self, id: &SessionId, relayed: bool) -> Session {
        Session {
            id: id.clone(),
            cwd: self.cwd.clone(),
            name: self.name.clone(),
            pid: self.pid,
            relayed,
            state: self.state(),
            questions: self.open.iter().map(|open| open.question.clone()).collect(),
        }
    }

    /// The connected relay this chat runs in: the one its hook events named, else the one whose
    /// child is the chat's Claude Code process.
    fn relay_in(&self, relays: &BTreeMap<u32, u32>) -> Option<u32> {
        self.relay
            .filter(|relay| relays.contains_key(relay))
            .or_else(|| {
                let pid = self.pid?;
                relays
                    .iter()
                    .find_map(|(relay, child)| (*child == pid).then_some(*relay))
            })
    }

    fn close_all(&mut self, closed: &mut Vec<QuestionId>) {
        closed.extend(self.open.drain(..).map(|open| open.question.id));
    }

    /// Drops the end of turn and placeholders: the chat is working again.
    fn clear_idle_marks(&mut self, closed: &mut Vec<QuestionId>) {
        self.open.retain(|open| {
            let idle_mark = matches!(open.question.kind, QuestionKind::EndOfTurn { .. })
                || open.is_placeholder();
            if idle_mark {
                closed.push(open.question.id);
            }
            !idle_mark
        });
    }
}

/// Every Claude Code chat CodeHUD knows, and the questions open in each.
#[derive(Debug)]
pub struct Registry {
    sessions: BTreeMap<SessionId, Tracked>,
    removed: BTreeMap<SessionId, Instant>,
    relays: BTreeMap<u32, u32>,
    next_question: u64,
    gone_after: Duration,
}

impl Registry {
    /// An empty registry. A chat missing from `claude agents --json` is gone once no hook event
    /// has come from it for `gone_after`; a removed chat's late events are ignored for as long.
    pub fn new(gone_after: Duration) -> Self {
        Self {
            sessions: BTreeMap::new(),
            removed: BTreeMap::new(),
            relays: BTreeMap::new(),
            next_question: 1,
            gone_after,
        }
    }

    /// Every chat as it is now.
    pub fn sessions(&self) -> Vec<Session> {
        self.sessions
            .iter()
            .map(|(id, tracked)| self.snapshot(id, tracked))
            .collect()
    }

    /// One chat as it is now.
    pub fn session(&self, id: &SessionId) -> Option<Session> {
        self.sessions
            .get(id)
            .map(|tracked| self.snapshot(id, tracked))
    }

    fn snapshot(&self, id: &SessionId, tracked: &Tracked) -> Session {
        tracked.snapshot(id, tracked.relay_in(&self.relays).is_some())
    }

    /// The process id of the connected `codehud claude` relay the chat runs in.
    pub fn relay_of(&self, id: &SessionId) -> Option<u32> {
        self.sessions.get(id)?.relay_in(&self.relays)
    }

    /// The chat's Claude Code process: from `claude agents --json`, else its relay's child.
    pub fn claude_pid(&self, id: &SessionId) -> Option<u32> {
        let tracked = self.sessions.get(id)?;
        tracked
            .pid
            .or_else(|| self.relays.get(&tracked.relay?).copied())
    }

    /// The tool input a permission or choice question asked with, which a choice's answer is
    /// built from.
    pub fn tool_input(&self, question: QuestionId) -> Option<&Value> {
        let (id, index) = self.find(question)?;
        let asker = self.sessions.get(&id)?.open.get(index)?.asker.as_ref()?;
        Some(&asker.tool_input)
    }

    /// A relay connected to the app, running Claude Code as `child_pid`; the chats in it become
    /// relayed.
    pub fn relay_connected(&mut self, relay_pid: u32, child_pid: u32) -> Outcome {
        self.change_relays(|relays| {
            relays.insert(relay_pid, child_pid);
        })
    }

    /// A relay's connection closed; the chats in it are no longer relayed.
    pub fn relay_disconnected(&mut self, relay_pid: u32) -> Outcome {
        self.change_relays(|relays| {
            relays.remove(&relay_pid);
        })
    }

    fn change_relays(&mut self, change: impl FnOnce(&mut BTreeMap<u32, u32>)) -> Outcome {
        let before = self.sessions();
        change(&mut self.relays);
        Outcome {
            changed: self
                .sessions()
                .into_iter()
                .filter(|session| !before.contains(session))
                .collect(),
            ..Outcome::default()
        }
    }

    /// The pids of the chats whose Claude Code process is known.
    pub fn pids(&self) -> Vec<u32> {
        self.sessions
            .values()
            .filter_map(|tracked| tracked.pid)
            .collect()
    }

    /// Applies one hook event.
    pub fn apply(&mut self, input: &HookInput, now: Instant) -> Outcome {
        self.apply_from(input, None, now)
    }

    /// Applies one hook event that came from a chat running in the relay `relay`, when the hook
    /// named one; the chat keeps the relay it was last named with.
    pub fn apply_from(&mut self, input: &HookInput, relay: Option<u32>, now: Instant) -> Outcome {
        let mut outcome = Outcome::default();
        let id = &input.session_id;
        self.forget_old_removals(now);
        if input.is_internal_agent() {
            if let Some(tracked) = self.sessions.get_mut(id) {
                tracked.last_heard = now;
            }
            return outcome;
        }
        let starts = matches!(input.event, HookEvent::SessionStart { .. });
        if self.removed.contains_key(id) && !starts {
            return outcome;
        }
        if let HookEvent::SessionEnd { .. } = input.event {
            self.remove(id, now, &mut outcome);
            return outcome;
        }
        self.removed.remove(id);

        let before = self.session(id);
        let next_question = &mut self.next_question;
        let tracked = self
            .sessions
            .entry(id.clone())
            .or_insert_with(|| Tracked::new(PathBuf::from(&input.cwd), now));
        tracked.cwd = PathBuf::from(&input.cwd);
        tracked.hooked = true;
        tracked.last_heard = now;
        if relay.is_some() {
            tracked.relay = relay;
        }
        let agent_id = input.agent_id.as_deref();
        let closed = &mut outcome.closed;
        match &input.event {
            HookEvent::SessionStart { source } => {
                if *source != Some(SessionStartSource::Compact) {
                    tracked.close_all(closed);
                    tracked.open.push(end_of_turn(next_question, None));
                }
            }
            HookEvent::UserPromptSubmit { .. } => tracked.close_all(closed),
            HookEvent::PermissionRequest {
                tool,
                permission_suggestions,
            } => {
                tracked.clear_idle_marks(closed);
                let question = Question {
                    id: take_id(next_question),
                    agent_type: input.agent_type.clone(),
                    kind: ask_kind(tool, permission_suggestions.as_deref()),
                };
                outcome.asked = Some(question.id);
                tracked.open.push(Open {
                    question,
                    asker: Some(Asker {
                        agent_id: input.agent_id.clone(),
                        tool_name: tool.tool_name.clone(),
                        tool_input: tool.tool_input.clone(),
                    }),
                });
            }
            HookEvent::PreToolUse { .. } => tracked.clear_idle_marks(closed),
            HookEvent::PostToolUse { tool } | HookEvent::PostToolUseFailure { tool, .. } => {
                let settled = tracked.open.iter().position(|open| {
                    open.asker
                        .as_ref()
                        .is_some_and(|asker| asker.asked_for(agent_id, tool))
                });
                if let Some(index) = settled {
                    closed.push(tracked.open.remove(index).question.id);
                }
                tracked.clear_idle_marks(closed);
            }
            HookEvent::Stop {
                last_assistant_message,
            } => {
                tracked.close_all(closed);
                tracked
                    .open
                    .push(end_of_turn(next_question, last_assistant_message.clone()));
            }
            HookEvent::Interrupt { .. } => {
                tracked.close_all(closed);
                tracked.open.push(end_of_turn(next_question, None));
            }
            HookEvent::Notification {
                notification_type:
                    NotificationType::PermissionPrompt | NotificationType::ElicitationDialog,
                message,
            } if !tracked.open.iter().any(Open::waits_for_user) => {
                tracked.clear_idle_marks(closed);
                tracked.open.push(terminal(next_question, message.clone()));
            }
            HookEvent::Notification {
                notification_type: NotificationType::IdlePrompt,
                ..
            } if tracked.open.is_empty() => {
                tracked.open.push(end_of_turn(next_question, None));
            }
            _ => {}
        }
        self.report(id, before, &mut outcome);
        outcome
    }

    /// CodeHUD answered `question` itself; it closes.
    pub fn answered(&mut self, question: QuestionId) -> Outcome {
        let mut outcome = Outcome::default();
        let Some((id, index)) = self.find(question) else {
            return outcome;
        };
        let before = self.session(&id);
        if let Some(tracked) = self.sessions.get_mut(&id) {
            tracked.open.remove(index);
            outcome.closed.push(question);
        }
        self.report(&id, before, &mut outcome);
        outcome
    }

    /// The hook that asked `question` has gone without an answer, so only the terminal can answer
    /// it now: it becomes a Terminal question with the same id.
    pub fn hook_gone(&mut self, question: QuestionId) -> Outcome {
        let mut outcome = Outcome::default();
        let Some((id, index)) = self.find(question) else {
            return outcome;
        };
        let before = self.session(&id);
        if let Some(open) = self
            .sessions
            .get_mut(&id)
            .and_then(|tracked| tracked.open.get_mut(index))
            && matches!(
                open.question.kind,
                QuestionKind::Permission { .. } | QuestionKind::Choice { .. }
            )
        {
            open.question.kind = QuestionKind::Terminal { waiting_for: None };
        }
        self.report(&id, before, &mut outcome);
        outcome
    }

    /// Checks the registry against a successful `claude agents --json`: listed chats get their
    /// pid and name, and those that never sent a hook event follow the listed status; a chat
    /// missing from the list and silent for `gone_after` is gone.
    pub fn reconcile(&mut self, agents: &[AgentEntry], now: Instant) -> Outcome {
        let mut outcome = Outcome::default();
        self.forget_old_removals(now);
        let mut listed = BTreeSet::new();
        for entry in agents {
            let id = &entry.session_id;
            if self.removed.contains_key(id) {
                continue;
            }
            listed.insert(id.clone());
            let before = self.session(id);
            let next_question = &mut self.next_question;
            let tracked = self
                .sessions
                .entry(id.clone())
                .or_insert_with(|| Tracked::new(entry.cwd.clone(), now));
            tracked.pid = Some(entry.pid);
            tracked.name = entry.name.clone().filter(|name| !name.is_empty());
            tracked.last_heard = now;
            if !tracked.hooked {
                tracked.cwd = entry.cwd.clone();
                follow_status(tracked, entry, next_question, &mut outcome.closed);
            }
            self.report(id, before, &mut outcome);
        }
        let silent: Vec<SessionId> = self
            .sessions
            .iter()
            .filter(|(id, tracked)| {
                !listed.contains(*id) && now.duration_since(tracked.last_heard) >= self.gone_after
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in &silent {
            self.remove(id, now, &mut outcome);
        }
        outcome
    }

    /// Removes the chats whose Claude Code process `alive` says is gone.
    pub fn prune(&mut self, alive: impl Fn(u32) -> bool, now: Instant) -> Outcome {
        let mut outcome = Outcome::default();
        let dead: Vec<SessionId> = self
            .sessions
            .iter()
            .filter(|(_, tracked)| tracked.pid.is_some_and(|pid| !alive(pid)))
            .map(|(id, _)| id.clone())
            .collect();
        for id in &dead {
            self.remove(id, now, &mut outcome);
        }
        outcome
    }

    fn find(&self, question: QuestionId) -> Option<(SessionId, usize)> {
        self.sessions.iter().find_map(|(id, tracked)| {
            tracked
                .open
                .iter()
                .position(|open| open.question.id == question)
                .map(|index| (id.clone(), index))
        })
    }

    fn remove(&mut self, id: &SessionId, now: Instant, outcome: &mut Outcome) {
        if let Some(mut tracked) = self.sessions.remove(id) {
            tracked.close_all(&mut outcome.closed);
            outcome.removed.push(id.clone());
        }
        self.removed.insert(id.clone(), now);
    }

    fn report(&self, id: &SessionId, before: Option<Session>, outcome: &mut Outcome) {
        let now = self.session(id);
        if now != before
            && let Some(session) = now
        {
            outcome.changed.push(session);
        }
    }

    fn forget_old_removals(&mut self, now: Instant) {
        let keep_for = self.gone_after;
        self.removed
            .retain(|_, removed_at| now.duration_since(*removed_at) < keep_for);
    }
}

fn take_id(next: &mut u64) -> QuestionId {
    let id = QuestionId::new(*next);
    *next += 1;
    id
}

fn end_of_turn(next: &mut u64, result: Option<String>) -> Open {
    Open {
        question: Question {
            id: take_id(next),
            agent_type: None,
            kind: QuestionKind::EndOfTurn { result },
        },
        asker: None,
    }
}

fn terminal(next: &mut u64, waiting_for: Option<String>) -> Open {
    Open {
        question: Question {
            id: take_id(next),
            agent_type: None,
            kind: QuestionKind::Terminal { waiting_for },
        },
        asker: None,
    }
}

/// A PermissionRequest's question: a choice for AskUserQuestion whose questions can be read, else
/// a permission.
fn ask_kind(tool: &ToolCall, suggestions: Option<&[PermissionUpdate]>) -> QuestionKind {
    if tool.tool_name == ASK_USER_QUESTION
        && let Ok(questions) = ChoiceQuestion::from_tool_input(&tool.tool_input)
    {
        return QuestionKind::Choice { questions };
    }
    QuestionKind::Permission {
        tool_name: tool.tool_name.clone(),
        tool_input: tool.tool_input.clone(),
        suggestions: suggestions.map(<[_]>::to_vec).unwrap_or_default(),
    }
}

/// Sets the questions of a chat CodeHUD only knows from `claude agents --json`.
fn follow_status(
    tracked: &mut Tracked,
    entry: &AgentEntry,
    next_question: &mut u64,
    closed: &mut Vec<QuestionId>,
) {
    match entry.status {
        AgentStatus::Idle => {
            if tracked.state() != SessionState::Done {
                tracked.close_all(closed);
                tracked.open.push(end_of_turn(next_question, None));
            }
        }
        AgentStatus::Busy => tracked.close_all(closed),
        AgentStatus::Waiting => {
            let same = matches!(
                tracked.open.as_slice(),
                [Open { question: Question { kind: QuestionKind::Terminal { waiting_for }, .. }, .. }]
                    if *waiting_for == entry.waiting_for
            );
            if !same {
                tracked.close_all(closed);
                tracked
                    .open
                    .push(terminal(next_question, entry.waiting_for.clone()));
            }
        }
        AgentStatus::Unknown => {}
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::test_support::{fixture, hook_input};

    const CHAT: &str = "00000000-0000-4000-8000-0000000000c1";
    const GONE: Duration = Duration::from_secs(10);

    fn id() -> SessionId {
        SessionId::new(CHAT)
    }

    fn play(registry: &mut Registry, names: &[&str], now: Instant) -> Outcome {
        let mut last = Outcome::default();
        for name in names {
            last = registry.apply(&hook_input(name, CHAT), now);
        }
        last
    }

    fn input_from(value: Value) -> HookInput {
        serde_json::from_value(value).expect("a hook input")
    }

    fn session(registry: &Registry) -> Session {
        registry.session(&id()).expect("the chat is tracked")
    }

    fn only_question(registry: &Registry) -> Question {
        let session = session(registry);
        assert_eq!(session.questions.len(), 1, "{:?}", session.questions);
        session.questions[0].clone()
    }

    fn post_tool_use(tool_name: &str, tool_input: Value, agent_id: Option<&str>) -> HookInput {
        let mut value = fixture("post-tool-use-write.json");
        value["session_id"] = json!(CHAT);
        value["tool_name"] = json!(tool_name);
        value["tool_input"] = tool_input;
        if let Some(agent_id) = agent_id {
            value["agent_id"] = json!(agent_id);
            value["agent_type"] = json!("web-fetch");
        }
        input_from(value)
    }

    fn entry(session: &str, pid: u32, status: AgentStatus) -> AgentEntry {
        AgentEntry {
            pid,
            cwd: PathBuf::from("/Users/dev/api-server"),
            session_id: SessionId::new(session),
            name: Some(format!("chat {pid}")),
            status,
            waiting_for: (status == AgentStatus::Waiting).then(|| "permission prompt".to_owned()),
        }
    }

    #[test]
    fn test_registry_session_start_opens_a_fresh_done_chat() {
        let mut registry = Registry::new(GONE);

        let outcome = play(&mut registry, &["session-start.json"], Instant::now());

        let session = session(&registry);
        assert_eq!(outcome.changed, vec![session.clone()]);
        assert_eq!(session.state, SessionState::Done);
        assert_eq!(session.cwd, PathBuf::from("/Users/dev/scratch"));
        assert_eq!(session.pid, None);
        assert_eq!(
            only_question(&registry).kind,
            QuestionKind::EndOfTurn { result: None }
        );
    }

    #[test]
    fn test_registry_turn_runs_asks_and_ends_from_fixtures() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();

        play(
            &mut registry,
            &["session-start.json", "user-prompt-submit.json"],
            now,
        );
        assert_eq!(session(&registry).state, SessionState::Running);
        assert!(session(&registry).questions.is_empty());

        let asked = play(&mut registry, &["permission-request-write.json"], now);
        let question = only_question(&registry);
        assert_eq!(asked.asked, Some(question.id));
        assert_eq!(session(&registry).state, SessionState::NeedsAnswer);
        assert!(matches!(
            question.kind,
            QuestionKind::Permission { ref tool_name, .. } if tool_name == "Write"
        ));

        let stopped = play(&mut registry, &["stop.json"], now);
        assert!(stopped.closed.contains(&question.id));
        assert_eq!(session(&registry).state, SessionState::Done);
        assert_eq!(
            only_question(&registry).kind,
            QuestionKind::EndOfTurn {
                result: Some("Ready. What should I run?".to_owned())
            }
        );
    }

    #[test]
    fn test_registry_ask_user_question_is_a_choice_closed_by_its_post_tool_use() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();
        let request = fixture("permission-request-ask-user-question.json");

        play(
            &mut registry,
            &["permission-request-ask-user-question.json"],
            now,
        );
        let question = only_question(&registry);
        let QuestionKind::Choice { questions } = &question.kind else {
            panic!("expected a choice, got {:?}", question.kind);
        };
        assert_eq!(questions[0].header, "Color");

        let mut answered_input = request["tool_input"].clone();
        answered_input["answers"] = json!({"Which color do you prefer?": "Green"});
        let outcome = registry.apply(&post_tool_use("AskUserQuestion", answered_input, None), now);

        assert_eq!(outcome.closed, vec![question.id]);
        assert_eq!(session(&registry).state, SessionState::Running);
    }

    #[test]
    fn test_registry_post_tool_use_closes_only_the_same_agent_and_input() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();
        let request = fixture("permission-request-webfetch-subagent.json");
        let tool_input = request["tool_input"].clone();
        play(
            &mut registry,
            &["permission-request-webfetch-subagent.json"],
            now,
        );
        let question = only_question(&registry);
        assert_eq!(question.agent_type.as_deref(), Some("web-fetch"));

        let main_agent = post_tool_use("WebFetch", tool_input.clone(), None);
        let other_url = post_tool_use(
            "WebFetch",
            json!({"prompt": "x", "url": "https://example.org"}),
            Some("a0000000000000002"),
        );
        assert!(registry.apply(&main_agent, now).closed.is_empty());
        assert!(registry.apply(&other_url, now).closed.is_empty());
        assert_eq!(session(&registry).state, SessionState::NeedsAnswer);

        let same = post_tool_use("WebFetch", tool_input, Some("a0000000000000002"));
        assert_eq!(registry.apply(&same, now).closed, vec![question.id]);
        assert_eq!(session(&registry).state, SessionState::Running);
    }

    #[test]
    fn test_registry_interrupt_closes_questions_and_leaves_no_result() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();
        play(&mut registry, &["permission-request-write.json"], now);
        let question = only_question(&registry);

        let outcome = play(&mut registry, &["interrupt-permission-denied.json"], now);

        assert!(outcome.closed.contains(&question.id));
        assert_eq!(session(&registry).state, SessionState::Done);
        assert_eq!(
            only_question(&registry).kind,
            QuestionKind::EndOfTurn { result: None }
        );
    }

    #[test]
    fn test_registry_permission_prompt_with_nothing_open_waits_in_terminal() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();
        play(
            &mut registry,
            &[
                "user-prompt-submit.json",
                "notification-permission-prompt.json",
            ],
            now,
        );

        assert_eq!(session(&registry).state, SessionState::NeedsAnswer);
        assert_eq!(
            only_question(&registry).kind,
            QuestionKind::Terminal {
                waiting_for: Some("Claude needs your permission".to_owned())
            }
        );

        let outcome = registry.apply(
            &post_tool_use("Read", json!({"file_path": "/a"}), None),
            now,
        );
        assert_eq!(outcome.changed.len(), 1);
        assert_eq!(session(&registry).state, SessionState::Running);
    }

    #[test]
    fn test_registry_permission_prompt_beside_an_open_question_changes_nothing() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();
        play(&mut registry, &["permission-request-write.json"], now);

        let outcome = play(&mut registry, &["notification-permission-prompt.json"], now);

        assert!(outcome.is_empty());
        assert!(matches!(
            only_question(&registry).kind,
            QuestionKind::Permission { .. }
        ));
    }

    #[test]
    fn test_registry_idle_prompt_marks_a_running_chat_done_once() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();
        play(&mut registry, &["user-prompt-submit.json"], now);

        let first = play(&mut registry, &["notification-idle-prompt.json"], now);
        let second = play(&mut registry, &["notification-idle-prompt.json"], now);

        assert_eq!(first.changed.len(), 1);
        assert_eq!(session(&registry).state, SessionState::Done);
        assert!(second.is_empty());
    }

    #[test]
    fn test_registry_session_end_removes_the_chat_and_ignores_late_events() {
        let mut registry = Registry::new(GONE);
        let start = Instant::now();
        play(
            &mut registry,
            &["session-start.json", "permission-request-write.json"],
            start,
        );
        let question = session(&registry).questions[0].id;

        let ended = play(&mut registry, &["session-end.json"], start);
        assert_eq!(ended.removed, vec![id()]);
        assert!(ended.closed.contains(&question));
        assert!(registry.sessions().is_empty());

        assert!(play(&mut registry, &["stop.json"], start).is_empty());
        assert!(registry.sessions().is_empty());

        let later = start + GONE;
        assert_eq!(
            play(&mut registry, &["stop.json"], later).changed.len(),
            1,
            "a removal is forgotten after the grace"
        );
    }

    #[test]
    fn test_registry_session_start_after_removal_brings_the_chat_back() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();
        play(
            &mut registry,
            &["session-start.json", "session-end.json"],
            now,
        );

        let outcome = play(&mut registry, &["session-start.json"], now);

        assert_eq!(outcome.changed.len(), 1);
        assert_eq!(session(&registry).state, SessionState::Done);
    }

    #[test]
    fn test_registry_compact_start_keeps_the_running_turn() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();
        play(&mut registry, &["user-prompt-submit.json"], now);
        let mut compact = fixture("session-start.json");
        compact["session_id"] = json!(CHAT);
        compact["source"] = json!("compact");

        let outcome = registry.apply(&input_from(compact), now);

        assert!(outcome.is_empty());
        assert_eq!(session(&registry).state, SessionState::Running);
    }

    #[test]
    fn test_registry_internal_agent_events_change_nothing() {
        let mut registry = Registry::new(GONE);

        let outcome = play(
            &mut registry,
            &["subagent-stop-internal.json"],
            Instant::now(),
        );

        assert!(outcome.is_empty());
        assert!(registry.sessions().is_empty());
    }

    #[test]
    fn test_registry_answered_closes_the_question() {
        let mut registry = Registry::new(GONE);
        play(
            &mut registry,
            &["user-prompt-submit.json", "permission-request-write.json"],
            Instant::now(),
        );
        let question = only_question(&registry).id;

        let outcome = registry.answered(question);

        assert_eq!(outcome.closed, vec![question]);
        assert_eq!(session(&registry).state, SessionState::Running);
        assert!(registry.answered(question).is_empty());
    }

    #[test]
    fn test_registry_hook_gone_turns_the_question_into_terminal_until_its_tool_runs() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();
        let request = fixture("permission-request-write.json");
        play(&mut registry, &["permission-request-write.json"], now);
        let question = only_question(&registry).id;

        let outcome = registry.hook_gone(question);

        assert_eq!(outcome.changed.len(), 1);
        assert_eq!(
            only_question(&registry),
            Question {
                id: question,
                agent_type: None,
                kind: QuestionKind::Terminal { waiting_for: None },
            }
        );
        assert_eq!(session(&registry).state, SessionState::NeedsAnswer);
        let ran = post_tool_use("Write", request["tool_input"].clone(), None);
        assert_eq!(registry.apply(&ran, now).closed, vec![question]);
    }

    #[test]
    fn test_registry_reconcile_follows_the_status_of_chats_without_hooks() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();
        let mut agents = vec![
            entry("idle", 11, AgentStatus::Idle),
            entry("busy", 12, AgentStatus::Busy),
            entry("waiting", 13, AgentStatus::Waiting),
        ];

        let outcome = registry.reconcile(&agents, now);

        assert_eq!(outcome.changed.len(), 3);
        let states: Vec<SessionState> = registry.sessions().iter().map(|s| s.state).collect();
        assert_eq!(
            states,
            [
                SessionState::Running,
                SessionState::Done,
                SessionState::NeedsAnswer
            ]
        );
        let waiting = registry
            .session(&SessionId::new("waiting"))
            .expect("tracked");
        assert_eq!(waiting.pid, Some(13));
        assert_eq!(waiting.name.as_deref(), Some("chat 13"));
        assert_eq!(
            waiting.questions[0].kind,
            QuestionKind::Terminal {
                waiting_for: Some("permission prompt".to_owned())
            }
        );
        assert!(registry.reconcile(&agents, now).is_empty());

        agents[1].status = AgentStatus::Idle;
        assert_eq!(registry.reconcile(&agents, now).changed.len(), 1);
    }

    #[test]
    fn test_registry_reconcile_never_overrides_hook_state() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();
        play(&mut registry, &["permission-request-write.json"], now);

        let outcome = registry.reconcile(&[entry(CHAT, 77, AgentStatus::Idle)], now);

        let session = session(&registry);
        assert_eq!(outcome.changed, vec![session.clone()]);
        assert_eq!(session.state, SessionState::NeedsAnswer);
        assert_eq!(session.pid, Some(77));
        assert_eq!(session.cwd, PathBuf::from("/Users/dev/scratch"));
    }

    #[test]
    fn test_registry_reconcile_removes_missing_chats_only_after_the_grace() {
        let mut registry = Registry::new(GONE);
        let start = Instant::now();
        play(&mut registry, &["session-start.json"], start);

        let early = registry.reconcile(&[], start + Duration::from_secs(5));
        let late = registry.reconcile(&[], start + GONE);

        assert!(early.is_empty());
        assert_eq!(late.removed, vec![id()]);
        assert!(registry.sessions().is_empty());
    }

    #[test]
    fn test_registry_prune_removes_chats_whose_process_is_gone() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();
        registry.reconcile(
            &[
                entry("alive", 41, AgentStatus::Idle),
                entry("dead", 42, AgentStatus::Busy),
            ],
            now,
        );

        let outcome = registry.prune(|pid| pid != 42, now);

        assert_eq!(outcome.removed, vec![SessionId::new("dead")]);
        assert_eq!(registry.pids(), vec![41]);
    }

    #[test]
    fn test_registry_chat_named_by_its_hooks_is_relayed_while_the_relay_is_connected() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();
        registry.apply_from(&hook_input("session-start.json", CHAT), Some(77), now);
        assert!(!session(&registry).relayed, "no relay connected yet");

        let connected = registry.relay_connected(77, 500);
        assert_eq!(connected.changed, vec![session(&registry)]);
        assert!(session(&registry).relayed);
        assert_eq!(registry.relay_of(&id()), Some(77));

        registry.apply(&hook_input("stop.json", CHAT), now);
        assert_eq!(
            registry.relay_of(&id()),
            Some(77),
            "an event without a relay keeps it"
        );

        let gone = registry.relay_disconnected(77);
        assert_eq!(gone.changed.len(), 1);
        assert!(!session(&registry).relayed);
        assert_eq!(registry.relay_of(&id()), None);
    }

    #[test]
    fn test_registry_relay_whose_child_is_a_listed_chat_relays_it() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();
        registry.reconcile(&[entry(CHAT, 500, AgentStatus::Idle)], now);

        let other = registry.relay_connected(88, 501);
        let same = registry.relay_connected(89, 500);

        assert!(other.is_empty());
        assert_eq!(same.changed.len(), 1);
        assert_eq!(registry.relay_of(&id()), Some(89));
    }

    #[test]
    fn test_registry_tool_input_is_the_asked_input() {
        let mut registry = Registry::new(GONE);
        let request = fixture("permission-request-ask-user-question.json");
        play(
            &mut registry,
            &["permission-request-ask-user-question.json"],
            Instant::now(),
        );
        let question = only_question(&registry).id;

        assert_eq!(registry.tool_input(question), Some(&request["tool_input"]));
        assert_eq!(registry.tool_input(QuestionId::new(999)), None);
    }

    #[test]
    fn test_registry_question_ids_are_unique_and_increasing() {
        let mut registry = Registry::new(GONE);
        let now = Instant::now();
        let mut ids = Vec::new();
        for _ in 0..3 {
            play(&mut registry, &["permission-request-write.json"], now);
            ids.push(session(&registry).questions.last().expect("asked").id);
        }

        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]), "{ids:?}");
        assert_eq!(session(&registry).questions.len(), 3);
    }
}
