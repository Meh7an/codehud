//! Answers: what the asking hook prints for an answer to a permission or a choice, and the undo
//! window every sent answer waits out before it goes. Both are plain code fed the current time,
//! like the sessions registry; the engine delivers what comes due.

use std::{
    collections::BTreeMap,
    fmt,
    time::{Duration, Instant},
};

use codehud_shared::{
    Answer, AnswerId, ChoiceQuestion, HookDecision, HookOutput, PermissionDecision, QuestionKind,
};
use serde_json::{Map, Value};

/// An answer whose undo window would end later than this before the asking hook stops waiting
/// goes this long before the hook's deadline instead, so it still reaches the hook.
pub const DEADLINE_MARGIN: Duration = Duration::from_secs(1);

/// How Claude Code joins the labels of a multi-select answer (M0.2).
const PICK_SEPARATOR: &str = ", ";

/// Why an answer cannot be sent; nothing was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnswerProblem {
    /// No chat has this id.
    UnknownChat,
    /// The question is not open in this chat.
    UnknownQuestion,
    /// Only the terminal can answer this question.
    OnlyInTerminal,
    /// The answer does not fit the question, such as a pick for a permission.
    WrongAnswer,
    /// Always was chosen for a request that suggests no permission changes.
    NoSuggestions,
    /// Always carried changes other than the request's own suggestions.
    NotSuggested,
    /// A pick names a question the request does not ask.
    UnknownChoice {
        /// The question's text.
        question: String,
    },
    /// A question of the request has no pick, or an empty one.
    MissingChoice {
        /// The question's text.
        question: String,
    },
    /// A question that takes one pick has several.
    SeveralChoices {
        /// The question's text.
        question: String,
    },
    /// The reply is empty.
    EmptyText,
    /// The chat does not run in a `codehud claude` relay, so free text and Esc cannot reach it.
    NotRelayed,
    /// The chat is not at its prompt, so a reply cannot be typed.
    NotAtPrompt,
    /// Claude is not working, so there is nothing to interrupt.
    NotRunning,
    /// An answer to this question or chat already waits out its undo window.
    AlreadyPending,
}

impl fmt::Display for AnswerProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownChat => formatter.write_str("no chat has this id"),
            Self::UnknownQuestion => formatter.write_str("the question is not open in this chat"),
            Self::OnlyInTerminal => formatter.write_str("only the terminal can answer it"),
            Self::WrongAnswer => formatter.write_str("the answer does not fit the question"),
            Self::NoSuggestions => {
                formatter.write_str("the request suggests no changes for always")
            }
            Self::NotSuggested => {
                formatter.write_str("always carried changes the request did not suggest")
            }
            Self::UnknownChoice { question } => write!(formatter, "no question \"{question}\""),
            Self::MissingChoice { question } => write!(formatter, "\"{question}\" has no pick"),
            Self::SeveralChoices { question } => {
                write!(formatter, "\"{question}\" takes one pick")
            }
            Self::EmptyText => formatter.write_str("the reply is empty"),
            Self::NotRelayed => formatter.write_str("the chat does not run in `codehud claude`"),
            Self::NotAtPrompt => formatter.write_str("the chat is not at its prompt"),
            Self::NotRunning => formatter.write_str("Claude is not working"),
            Self::AlreadyPending => formatter.write_str("an answer already waits to go"),
        }
    }
}

/// What the asking hook prints for `answer` to a question of `kind`, asked with `tool_input`.
///
/// Always sends exactly the request's own suggestions. A choice's answer is the original tool
/// input with `answers` added, since Claude Code replaces the whole input with it.
///
/// # Errors
/// Returns the [`AnswerProblem`] that keeps the answer from fitting the question.
pub fn hook_output(
    kind: &QuestionKind,
    tool_input: &Value,
    answer: &Answer,
) -> Result<HookOutput, AnswerProblem> {
    let decision = match (kind, answer) {
        (QuestionKind::Terminal { .. }, _) => return Err(AnswerProblem::OnlyInTerminal),
        (
            QuestionKind::Permission { .. } | QuestionKind::Choice { .. },
            Answer::Deny { message, interrupt },
        ) => PermissionDecision::Deny {
            message: message.clone(),
            interrupt: interrupt.then_some(true),
        },
        (QuestionKind::Permission { .. }, Answer::Allow) => PermissionDecision::Allow {
            updated_input: None,
            updated_permissions: None,
        },
        (QuestionKind::Permission { suggestions, .. }, Answer::AllowAlways { updates }) => {
            if suggestions.is_empty() {
                return Err(AnswerProblem::NoSuggestions);
            }
            if updates != suggestions {
                return Err(AnswerProblem::NotSuggested);
            }
            PermissionDecision::Allow {
                updated_input: None,
                updated_permissions: Some(updates.clone()),
            }
        }
        (QuestionKind::Choice { questions }, Answer::Choose { answers }) => {
            PermissionDecision::Allow {
                updated_input: Some(choice_input(questions, tool_input, answers)?),
                updated_permissions: None,
            }
        }
        _ => return Err(AnswerProblem::WrongAnswer),
    };
    Ok(HookOutput {
        decision: HookDecision::PermissionRequest { decision },
    })
}

/// The AskUserQuestion input with every question's picks in `answers`, after checking that each
/// question has its picks and nothing else is picked.
fn choice_input(
    questions: &[ChoiceQuestion],
    tool_input: &Value,
    picks: &BTreeMap<String, Vec<String>>,
) -> Result<Map<String, Value>, AnswerProblem> {
    let mut input = tool_input
        .as_object()
        .cloned()
        .ok_or(AnswerProblem::WrongAnswer)?;
    if let Some(unknown) = picks
        .keys()
        .find(|text| !questions.iter().any(|question| &question.question == *text))
    {
        return Err(AnswerProblem::UnknownChoice {
            question: unknown.clone(),
        });
    }
    let mut answers = Map::new();
    for question in questions {
        let text = &question.question;
        let chosen = picks.get(text).map(Vec::as_slice).unwrap_or_default();
        if chosen.is_empty() || chosen.iter().any(|pick| pick.trim().is_empty()) {
            return Err(AnswerProblem::MissingChoice {
                question: text.clone(),
            });
        }
        if !question.multi_select && chosen.len() > 1 {
            return Err(AnswerProblem::SeveralChoices {
                question: text.clone(),
            });
        }
        answers.insert(text.clone(), Value::String(chosen.join(PICK_SEPARATOR)));
    }
    input.insert("answers".to_owned(), Value::Object(answers));
    Ok(input)
}

#[derive(Debug)]
struct Held<T> {
    id: AnswerId,
    goes_at: Instant,
    item: T,
}

/// Sent answers waiting out the undo window, each with the time it goes.
#[derive(Debug)]
pub struct UndoQueue<T> {
    window: Duration,
    held: Vec<Held<T>>,
}

impl<T> UndoQueue<T> {
    /// An empty queue whose answers wait `window` before they go.
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            held: Vec::new(),
        }
    }

    /// Holds `item` until the undo window has passed, or until [`DEADLINE_MARGIN`] before
    /// `deadline` when that comes first, and gives the time it goes; an item whose deadline is
    /// nearer than the margin goes at once.
    pub fn hold(
        &mut self,
        id: AnswerId,
        item: T,
        now: Instant,
        deadline: Option<Instant>,
    ) -> Instant {
        let mut goes_at = now + self.window;
        if let Some(deadline) = deadline {
            goes_at = goes_at.min(deadline.checked_sub(DEADLINE_MARGIN).unwrap_or(now));
        }
        let goes_at = goes_at.max(now);
        self.held.push(Held { id, goes_at, item });
        goes_at
    }

    /// Takes the item back while it still waits; none once its time has come or for an id never
    /// held.
    pub fn undo(&mut self, id: AnswerId, now: Instant) -> Option<T> {
        let index = self
            .held
            .iter()
            .position(|held| held.id == id && now < held.goes_at)?;
        Some(self.held.remove(index).item)
    }

    /// Takes every item whose time has come, earliest first.
    pub fn take_due(&mut self, now: Instant) -> Vec<(AnswerId, T)> {
        let (mut due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held)
            .into_iter()
            .partition(|held| held.goes_at <= now);
        self.held = waiting;
        due.sort_by_key(|held| held.goes_at);
        due.into_iter().map(|held| (held.id, held.item)).collect()
    }

    /// When the next item goes.
    pub fn next_due(&self) -> Option<Instant> {
        self.held.iter().map(|held| held.goes_at).min()
    }

    /// Whether a waiting item matches.
    pub fn any(&self, matches: impl Fn(&T) -> bool) -> bool {
        self.held.iter().any(|held| matches(&held.item))
    }

    /// Takes every waiting item that matches, such as the answers to a question that closed.
    pub fn take_where(&mut self, matches: impl Fn(&T) -> bool) -> Vec<(AnswerId, T)> {
        let (taken, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held)
            .into_iter()
            .partition(|held| matches(&held.item));
        self.held = kept;
        taken.into_iter().map(|held| (held.id, held.item)).collect()
    }
}

#[cfg(test)]
mod tests {
    use codehud_shared::PermissionUpdate;
    use serde_json::json;

    use super::*;
    use crate::test_support::fixture;

    const WINDOW: Duration = Duration::from_secs(2);

    fn ms(count: u64) -> Duration {
        Duration::from_millis(count)
    }

    /// The question and tool input a recorded PermissionRequest asks, as the registry keeps them.
    fn asked(name: &str) -> (QuestionKind, Value) {
        let request = fixture(name);
        let tool_name = request["tool_name"].as_str().expect("a tool").to_owned();
        let tool_input = request["tool_input"].clone();
        let kind = if tool_name == "AskUserQuestion" {
            QuestionKind::Choice {
                questions: ChoiceQuestion::from_tool_input(&tool_input).expect("questions parse"),
            }
        } else {
            let suggestions = request
                .get("permission_suggestions")
                .map(|value| {
                    serde_json::from_value::<Vec<PermissionUpdate>>(value.clone())
                        .expect("suggestions parse")
                })
                .unwrap_or_default();
            QuestionKind::Permission {
                tool_name,
                tool_input: tool_input.clone(),
                suggestions,
            }
        };
        (kind, tool_input)
    }

    fn output_json(name: &str, answer: &Answer) -> Value {
        let (kind, tool_input) = asked(name);
        let output = hook_output(&kind, &tool_input, answer).expect("the answer fits");
        serde_json::to_value(output).expect("serializes")
    }

    fn problem(name: &str, answer: &Answer) -> AnswerProblem {
        let (kind, tool_input) = asked(name);
        hook_output(&kind, &tool_input, answer).expect_err("the answer does not fit")
    }

    fn suggestions(name: &str) -> Vec<PermissionUpdate> {
        match asked(name).0 {
            QuestionKind::Permission { suggestions, .. } => suggestions,
            other => panic!("expected a permission, got {other:?}"),
        }
    }

    fn picks(entries: &[(&str, &[&str])]) -> Answer {
        Answer::Choose {
            answers: entries
                .iter()
                .map(|(question, labels)| {
                    let labels = labels.iter().map(|label| (*label).to_owned()).collect();
                    ((*question).to_owned(), labels)
                })
                .collect(),
        }
    }

    #[test]
    fn test_hook_output_allow_once_matches_the_recorded_answer() {
        assert_eq!(
            output_json("permission-request-write.json", &Answer::Allow),
            fixture("answer-permission-allow.json")
        );
    }

    #[test]
    fn test_hook_output_always_sends_the_session_suggestions_as_recorded() {
        let name = "permission-request-bash-session-suggestions.json";
        let always = Answer::AllowAlways {
            updates: suggestions(name),
        };

        assert_eq!(
            output_json(name, &always),
            fixture("answer-permission-always-session.json")
        );
    }

    #[test]
    fn test_hook_output_always_sends_the_rule_suggestion_as_recorded() {
        let name = "permission-request-webfetch-subagent.json";
        let always = Answer::AllowAlways {
            updates: suggestions(name),
        };

        assert_eq!(
            output_json(name, &always),
            fixture("answer-permission-always-rule.json")
        );
    }

    #[test]
    fn test_hook_output_always_refuses_other_changes_and_missing_suggestions() {
        let bash = "permission-request-bash-session-suggestions.json";
        let mut fewer = suggestions(bash);
        fewer.pop();
        let rule = suggestions("permission-request-webfetch-subagent.json");

        assert_eq!(
            problem(bash, &Answer::AllowAlways { updates: fewer }),
            AnswerProblem::NotSuggested
        );
        assert_eq!(
            problem(bash, &Answer::AllowAlways { updates: rule }),
            AnswerProblem::NotSuggested
        );
        assert_eq!(
            problem(
                "permission-request-write.json",
                &Answer::AllowAlways {
                    updates: Vec::new()
                }
            ),
            AnswerProblem::NoSuggestions
        );
    }

    #[test]
    fn test_hook_output_deny_with_message_matches_the_recorded_answer() {
        let deny = Answer::Deny {
            message: Some("Not now".to_owned()),
            interrupt: false,
        };

        assert_eq!(
            output_json("permission-request-write.json", &deny),
            fixture("answer-permission-deny.json")
        );
    }

    #[test]
    fn test_hook_output_deny_with_interrupt_sets_it() {
        let deny = Answer::Deny {
            message: None,
            interrupt: true,
        };

        let output = output_json("permission-request-ask-user-question.json", &deny);

        assert_eq!(
            output["hookSpecificOutput"]["decision"],
            json!({"behavior": "deny", "interrupt": true})
        );
    }

    #[test]
    fn test_hook_output_choice_is_the_request_input_with_answers_added() {
        let name = "permission-request-ask-user-question.json";
        let green = picks(&[("Which color do you prefer?", &["Green"])]);
        let mut expected = fixture("answer-permission-ask-user-question.json");
        expected["hookSpecificOutput"]["decision"]["updatedInput"]["questions"] =
            fixture(name)["tool_input"]["questions"].clone();

        assert_eq!(output_json(name, &green), expected);
    }

    #[test]
    fn test_hook_output_choice_joins_multi_select_and_keeps_typed_text() {
        let name = "pre-tool-use-ask-user-question.json";
        let answer = picks(&[
            ("Which toppings would you like?", &["Cheese", "Mushrooms"]),
            ("Which size would you like?", &["extra large"]),
        ]);

        let output = output_json(name, &answer);

        let decision = &output["hookSpecificOutput"]["decision"];
        let recorded = fixture("post-tool-use-ask-user-question.json");
        assert_eq!(decision["behavior"], "allow");
        assert_eq!(
            decision["updatedInput"]["answers"],
            recorded["tool_input"]["answers"]
        );
        assert_eq!(
            decision["updatedInput"]["questions"],
            fixture(name)["tool_input"]["questions"]
        );
    }

    #[test]
    fn test_hook_output_choice_refuses_missing_extra_and_several_picks() {
        let name = "pre-tool-use-ask-user-question.json";
        let toppings = "Which toppings would you like?";
        let size = "Which size would you like?";

        assert_eq!(
            problem(name, &picks(&[(toppings, &["Cheese"])])),
            AnswerProblem::MissingChoice {
                question: size.to_owned()
            }
        );
        assert_eq!(
            problem(name, &picks(&[(toppings, &["Cheese"]), (size, &[" "])])),
            AnswerProblem::MissingChoice {
                question: size.to_owned()
            }
        );
        assert_eq!(
            problem(
                name,
                &picks(&[(toppings, &["Cheese"]), (size, &["Small", "Large"])])
            ),
            AnswerProblem::SeveralChoices {
                question: size.to_owned()
            }
        );
        assert_eq!(
            problem(
                name,
                &picks(&[
                    (toppings, &["Cheese"]),
                    (size, &["Small"]),
                    ("Why?", &["No"])
                ])
            ),
            AnswerProblem::UnknownChoice {
                question: "Why?".to_owned()
            }
        );
    }

    #[test]
    fn test_hook_output_refuses_answers_of_the_wrong_kind() {
        let choice = "permission-request-ask-user-question.json";
        let permission = "permission-request-write.json";
        let terminal = QuestionKind::Terminal { waiting_for: None };

        assert_eq!(problem(choice, &Answer::Allow), AnswerProblem::WrongAnswer);
        assert_eq!(
            problem(
                permission,
                &picks(&[("Which color do you prefer?", &["Red"])])
            ),
            AnswerProblem::WrongAnswer
        );
        assert_eq!(
            problem(
                permission,
                &Answer::Reply {
                    text: "hi".to_owned()
                }
            ),
            AnswerProblem::WrongAnswer
        );
        assert_eq!(
            hook_output(&terminal, &json!({}), &Answer::Allow),
            Err(AnswerProblem::OnlyInTerminal)
        );
    }

    #[test]
    fn test_undo_queue_item_waits_out_the_window() {
        let mut queue = UndoQueue::new(WINDOW);
        let start = Instant::now();

        let goes_at = queue.hold(AnswerId::new(1), "allow", start, None);

        assert_eq!(goes_at, start + WINDOW);
        assert_eq!(queue.next_due(), Some(start + WINDOW));
        assert!(queue.take_due(start + ms(1999)).is_empty());
        assert_eq!(
            queue.take_due(start + WINDOW),
            vec![(AnswerId::new(1), "allow")]
        );
        assert_eq!(queue.next_due(), None);
    }

    #[test]
    fn test_undo_queue_undo_works_only_before_the_item_goes() {
        let mut queue = UndoQueue::new(WINDOW);
        let start = Instant::now();
        queue.hold(AnswerId::new(1), "first", start, None);
        queue.hold(AnswerId::new(2), "second", start, None);

        assert_eq!(
            queue.undo(AnswerId::new(1), start + ms(1999)),
            Some("first")
        );
        assert_eq!(queue.undo(AnswerId::new(1), start + ms(1999)), None);
        assert_eq!(queue.undo(AnswerId::new(2), start + WINDOW), None);
        assert_eq!(queue.undo(AnswerId::new(9), start), None);
        assert_eq!(
            queue.take_due(start + WINDOW),
            vec![(AnswerId::new(2), "second")]
        );
    }

    #[test]
    fn test_undo_queue_near_deadline_goes_a_margin_before_it() {
        let mut queue = UndoQueue::new(WINDOW);
        let start = Instant::now();

        let shortened = queue.hold(AnswerId::new(1), "near", start, Some(start + ms(2500)));
        let far = queue.hold(AnswerId::new(2), "far", start, Some(start + ms(3000)));

        assert_eq!(shortened, start + ms(1500));
        assert_eq!(far, start + WINDOW);
        assert_eq!(queue.next_due(), Some(start + ms(1500)));
    }

    #[test]
    fn test_undo_queue_deadline_inside_the_margin_goes_at_once() {
        let mut queue = UndoQueue::new(WINDOW);
        let start = Instant::now();

        let goes_at = queue.hold(AnswerId::new(1), "now", start, Some(start + ms(500)));

        assert_eq!(goes_at, start);
        assert_eq!(queue.undo(AnswerId::new(1), start), None);
        assert_eq!(queue.take_due(start), vec![(AnswerId::new(1), "now")]);
    }

    #[test]
    fn test_undo_queue_takes_due_items_earliest_first() {
        let mut queue = UndoQueue::new(WINDOW);
        let start = Instant::now();
        queue.hold(AnswerId::new(1), "late", start, None);
        queue.hold(AnswerId::new(2), "early", start, Some(start + ms(1200)));

        assert_eq!(
            queue.take_due(start + WINDOW),
            vec![(AnswerId::new(2), "early"), (AnswerId::new(1), "late")]
        );
    }

    #[test]
    fn test_undo_queue_take_where_removes_only_matching_items() {
        let mut queue = UndoQueue::new(WINDOW);
        let start = Instant::now();
        queue.hold(AnswerId::new(1), 10, start, None);
        queue.hold(AnswerId::new(2), 20, start, None);

        assert!(queue.any(|item| *item == 20));
        assert_eq!(
            queue.take_where(|item| *item == 20),
            vec![(AnswerId::new(2), 20)]
        );
        assert!(!queue.any(|item| *item == 20));
        assert_eq!(queue.take_due(start + WINDOW), vec![(AnswerId::new(1), 10)]);
    }
}
