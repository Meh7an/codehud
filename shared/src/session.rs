use std::{collections::BTreeMap, fmt, path::PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Result, permission::PermissionUpdate};

/// Claude Code's id for one chat, as hooks report it in `session_id`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SessionId(String);

impl SessionId {
    /// Wraps Claude Code's id.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The id as Claude Code wrote it.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Gives back the id's text.
    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// What a chat is doing, as the badge counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SessionState {
    /// Claude is working and nothing waits on the user.
    Running,
    /// A permission or choice question is open.
    NeedsAnswer,
    /// The turn ended, or the chat has not had one yet; its open question is the end of turn.
    Done,
    /// The chat's Claude Code process is gone.
    Ended,
}

/// CodeHUD's own id for one open question, unique while the app runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct QuestionId(u64);

impl QuestionId {
    /// Wraps a number the core hands out.
    pub fn new(id: u64) -> Self {
        Self(id)
    }

    /// The number.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// CodeHUD's own id for one sent answer, which Undo names while it waits out the undo window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AnswerId(u64);

impl AnswerId {
    /// Wraps a number the core hands out.
    pub fn new(id: u64) -> Self {
        Self(id)
    }

    /// The number.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// One option of an AskUserQuestion question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChoiceOption {
    /// The label Claude Code expects back as the answer.
    pub label: String,
    /// The text under the label.
    #[serde(default)]
    pub description: String,
}

/// One AskUserQuestion question, read from the tool input for display. Answers are built from
/// the original tool input, so nothing this type leaves out is lost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChoiceQuestion {
    /// The question's text, which is also its key in the answers.
    pub question: String,
    /// A short title.
    #[serde(default)]
    pub header: String,
    /// The options.
    pub options: Vec<ChoiceOption>,
    /// Whether several options may be picked.
    #[serde(default)]
    pub multi_select: bool,
}

impl ChoiceQuestion {
    /// Reads the questions from an AskUserQuestion tool input.
    ///
    /// # Errors
    /// Returns [`crate::Error::Json`] when `questions` is missing or malformed.
    pub fn from_tool_input(tool_input: &Value) -> Result<Vec<Self>> {
        let questions = tool_input.get("questions").unwrap_or(&Value::Null);
        Ok(Vec::<Self>::deserialize(questions)?)
    }
}

/// What a question asks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum QuestionKind {
    /// Claude asks to use a tool (PermissionRequest).
    Permission {
        /// The tool's name.
        tool_name: String,
        /// The tool's input.
        tool_input: Value,
        /// The changes "always" would make, to show before it is chosen.
        #[serde(default)]
        suggestions: Vec<PermissionUpdate>,
    },
    /// Claude asks the user to choose (AskUserQuestion).
    Choice {
        /// The questions, in order.
        questions: Vec<ChoiceQuestion>,
    },
    /// The turn ended and Claude waits for the next prompt (Stop); the reply is free text.
    EndOfTurn {
        /// Claude's final reply; none for a chat that has not had a turn or was stopped with Esc.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<String>,
    },
    /// The chat waits for an answer in its terminal that CodeHUD cannot give: CodeHUD started
    /// after it asked, its hooks are not installed, or the asking hook has gone.
    Terminal {
        /// What it waits for, in Claude Code's own words, when Claude Code says.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        waiting_for: Option<String>,
    },
}

/// One open question of a chat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Question {
    /// The question's id.
    pub id: QuestionId,
    /// The subagent that asked, such as `web-fetch`, when a subagent asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
    /// What it asks.
    pub kind: QuestionKind,
}

/// One Claude Code chat as CodeHUD shows it.
///
/// `state` follows `questions`: NeedsAnswer while a permission, choice or terminal question is
/// open, Done while the only open question is the end of turn, Running while none is open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// Claude Code's id.
    pub id: SessionId,
    /// The working folder; its last part names the chat's project.
    pub cwd: PathBuf,
    /// The chat's name, from `claude agents --json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Claude Code's process, from `claude agents --json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// Whether it runs inside `codehud claude`, so free text and Esc can reach it.
    pub relayed: bool,
    /// What it is doing.
    pub state: SessionState,
    /// Its open questions, oldest first; subagents can ask at the same time.
    pub questions: Vec<Question>,
}

/// The user's answer to a question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Answer {
    /// Allow the tool use once.
    Allow,
    /// Allow it and apply these permission changes.
    AllowAlways {
        /// The changes, taken from the question's suggestions.
        updates: Vec<PermissionUpdate>,
    },
    /// Refuse the tool use.
    Deny {
        /// Shown to Claude as the reason.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        /// Whether to stop the turn as well.
        #[serde(default)]
        interrupt: bool,
    },
    /// Pick options: each question's text maps to the labels picked or the text typed.
    Choose {
        /// The picks per question.
        answers: BTreeMap<String, Vec<String>>,
    },
    /// Send free text as the next prompt, through the relay.
    Reply {
        /// The text.
        text: String,
    },
    /// Stop Claude's turn, with Esc through the relay.
    Interrupt,
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;
    use crate::test_support::{fixture, round_trip};

    fn sample_session() -> Session {
        Session {
            id: SessionId::new("00000000-0000-4000-8000-000000000002"),
            cwd: Path::new("/Users/dev/api-server").to_path_buf(),
            name: Some("api-server".to_owned()),
            pid: Some(4242),
            relayed: true,
            state: SessionState::NeedsAnswer,
            questions: vec![
                Question {
                    id: QuestionId::new(1),
                    agent_type: None,
                    kind: QuestionKind::Permission {
                        tool_name: "Bash".to_owned(),
                        tool_input: json!({"command": "pnpm add jose"}),
                        suggestions: Vec::new(),
                    },
                },
                Question {
                    id: QuestionId::new(2),
                    agent_type: Some("web-fetch".to_owned()),
                    kind: QuestionKind::Choice {
                        questions: vec![ChoiceQuestion {
                            question: "Which color do you prefer?".to_owned(),
                            header: "Color".to_owned(),
                            options: vec![ChoiceOption {
                                label: "Green".to_owned(),
                                description: "You prefer green.".to_owned(),
                            }],
                            multi_select: false,
                        }],
                    },
                },
                Question {
                    id: QuestionId::new(3),
                    agent_type: None,
                    kind: QuestionKind::EndOfTurn {
                        result: Some("Done.".to_owned()),
                    },
                },
                Question {
                    id: QuestionId::new(4),
                    agent_type: None,
                    kind: QuestionKind::Terminal {
                        waiting_for: Some("permission prompt".to_owned()),
                    },
                },
            ],
        }
    }

    #[test]
    fn test_session_with_every_question_kind_round_trips() {
        round_trip(&sample_session());
    }

    #[test]
    fn test_session_state_every_value_round_trips() {
        for state in [
            SessionState::Running,
            SessionState::NeedsAnswer,
            SessionState::Done,
            SessionState::Ended,
        ] {
            round_trip(&state);
        }
        assert_eq!(
            serde_json::to_value(SessionState::NeedsAnswer).expect("serializes"),
            json!("needs_answer")
        );
    }

    #[test]
    fn test_answer_every_variant_round_trips() {
        let update = serde_json::from_value(json!({
            "type": "setMode", "mode": "acceptEdits", "destination": "session"
        }))
        .expect("update parses");
        let answers = [
            Answer::Allow,
            Answer::AllowAlways {
                updates: vec![update],
            },
            Answer::Deny {
                message: Some("Not now".to_owned()),
                interrupt: true,
            },
            Answer::Choose {
                answers: BTreeMap::from([(
                    "Which toppings would you like?".to_owned(),
                    vec!["Cheese".to_owned(), "Mushrooms".to_owned()],
                )]),
            },
            Answer::Reply {
                text: "Use the Write tool.".to_owned(),
            },
            Answer::Interrupt,
        ];

        for answer in &answers {
            round_trip(answer);
        }
    }

    #[test]
    fn test_choice_question_reads_ask_user_question_fixture() {
        let input = fixture("pre-tool-use-ask-user-question.json");

        let questions =
            ChoiceQuestion::from_tool_input(&input["tool_input"]).expect("questions parse");

        assert_eq!(questions.len(), 2);
        assert_eq!(questions[0].header, "Toppings");
        assert!(questions[0].multi_select);
        assert_eq!(questions[0].options[2].label, "Mushrooms");
        assert!(!questions[1].multi_select);
    }

    #[test]
    fn test_choice_question_without_questions_is_an_error() {
        let result = ChoiceQuestion::from_tool_input(&json!({"command": "ls"}));

        assert!(matches!(result, Err(crate::Error::Json(_))));
    }

    #[test]
    fn test_terminal_question_wire_form() {
        let kind = QuestionKind::Terminal { waiting_for: None };

        assert_eq!(
            serde_json::to_value(&kind).expect("serializes"),
            json!({"type": "terminal"})
        );
        round_trip(&kind);
    }

    #[test]
    fn test_session_id_is_a_plain_string_on_the_wire() {
        let id = SessionId::new("abc");

        assert_eq!(serde_json::to_value(&id).expect("serializes"), json!("abc"));
        assert_eq!(id.to_string(), "abc");
    }
}
