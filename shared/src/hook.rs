use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    fields::{Fields, put_optional},
    permission::PermissionUpdate,
    session::SessionId,
    string_enum::string_enum,
};

string_enum! {
    /// Why a chat started (`SessionStart.source`).
    pub enum SessionStartSource {
        /// A new chat.
        Startup => "startup",
        /// A chat resumed from its transcript.
        Resume => "resume",
        /// The chat was cleared with `/clear`.
        Clear => "clear",
        /// The chat was compacted.
        Compact => "compact",
    }
}

string_enum! {
    /// Why a chat ended (`SessionEnd.reason`).
    pub enum SessionEndReason {
        /// The chat was cleared.
        Clear => "clear",
        /// The user logged out.
        Logout => "logout",
        /// The user left the prompt, with `/exit` or Ctrl-C twice.
        PromptInputExit => "prompt_input_exit",
        /// Any other reason.
        Other => "other",
    }
}

string_enum! {
    /// What a Notification is about (`notification_type`).
    pub enum NotificationType {
        /// A permission dialog has waited about 6 seconds.
        PermissionPrompt => "permission_prompt",
        /// Claude finished about 60 seconds ago and waits for input.
        IdlePrompt => "idle_prompt",
        /// The user logged in.
        AuthSuccess => "auth_success",
        /// A dialog asks the user for input.
        ElicitationDialog => "elicitation_dialog",
        /// An agent needs input.
        AgentNeedsInput => "agent_needs_input",
        /// An agent finished.
        AgentCompleted => "agent_completed",
    }
}

string_enum! {
    /// Who interrupted the turn (`Interrupt.source`).
    pub enum InterruptSource {
        /// The user, with Esc.
        User => "user",
        /// The chat itself.
        Session => "session",
        /// Claude Code.
        System => "system",
    }
}

string_enum! {
    /// Why the turn was interrupted (`Interrupt.reason`).
    pub enum InterruptReason {
        /// Esc while Claude was working.
        Stop => "stop",
        /// Esc on a permission dialog or a question.
        PermissionDenied => "permission_denied",
        /// The chat was rewound.
        Rewind => "rewind",
        /// Any other reason.
        Other => "other",
    }
}

string_enum! {
    /// Where the interrupt came from (`Interrupt.via`).
    pub enum InterruptVia {
        /// The terminal.
        Terminal => "terminal",
        /// A client of Claude Code.
        Client => "client",
    }
}

/// A tool use as hooks report it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    /// The tool's name, such as `Write` or `AskUserQuestion`.
    pub tool_name: String,
    /// The tool's input, whose shape depends on the tool.
    pub tool_input: Value,
    /// Claude Code's id for the tool use; PermissionRequest carries none.
    pub tool_use_id: Option<String>,
}

impl ToolCall {
    fn take(fields: &mut Fields) -> Result<Self, serde_json::Error> {
        Ok(Self {
            tool_name: fields.required("tool_name")?,
            tool_input: fields.required("tool_input")?,
            tool_use_id: fields.optional("tool_use_id")?,
        })
    }

    fn put(self, map: &mut Map<String, Value>) {
        map.insert("tool_name".to_owned(), Value::String(self.tool_name));
        map.insert("tool_input".to_owned(), self.tool_input);
        put_optional(map, "tool_use_id", self.tool_use_id);
    }
}

/// The event a hook input reports, with the fields CodeHUD reads.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum HookEvent {
    /// A chat started.
    SessionStart {
        /// Why it started.
        source: Option<SessionStartSource>,
    },
    /// A chat ended.
    SessionEnd {
        /// Why it ended.
        reason: Option<SessionEndReason>,
    },
    /// The user sent a prompt.
    UserPromptSubmit {
        /// The prompt's text.
        prompt: Option<String>,
    },
    /// Claude Code shows a notification.
    Notification {
        /// What it is about.
        notification_type: NotificationType,
        /// Its text.
        message: Option<String>,
    },
    /// The turn ended.
    Stop {
        /// The text of Claude's final reply, without thinking.
        last_assistant_message: Option<String>,
    },
    /// A subagent finished; an empty `agent_type` marks Claude Code's own internal agents.
    SubagentStop {
        /// The text of the subagent's final reply.
        last_assistant_message: Option<String>,
    },
    /// The turn was interrupted; no Stop follows.
    Interrupt {
        /// Who interrupted it.
        source: Option<InterruptSource>,
        /// Why.
        reason: Option<InterruptReason>,
        /// Where from.
        via: Option<InterruptVia>,
    },
    /// Claude asks to use a tool; the terminal shows its dialog at the same time.
    PermissionRequest {
        /// The tool use.
        tool: ToolCall,
        /// The changes "always" would make.
        permission_suggestions: Option<Vec<PermissionUpdate>>,
    },
    /// A tool is about to run.
    PreToolUse {
        /// The tool use.
        tool: ToolCall,
    },
    /// A tool ran.
    PostToolUse {
        /// The tool use; its result stays in the input's extra fields.
        tool: ToolCall,
    },
    /// A tool failed or was interrupted.
    PostToolUseFailure {
        /// The tool use.
        tool: ToolCall,
        /// The error's text.
        error: Option<String>,
        /// Whether the user interrupted it.
        is_interrupt: Option<bool>,
    },
    /// An event this version does not know; its fields stay in the input's extra fields.
    Unknown {
        /// The event's name, as `hook_event_name` gave it.
        name: String,
    },
}

impl HookEvent {
    /// The event's name, as `hook_event_name` gives it.
    pub fn name(&self) -> &str {
        match self {
            Self::SessionStart { .. } => "SessionStart",
            Self::SessionEnd { .. } => "SessionEnd",
            Self::UserPromptSubmit { .. } => "UserPromptSubmit",
            Self::Notification { .. } => "Notification",
            Self::Stop { .. } => "Stop",
            Self::SubagentStop { .. } => "SubagentStop",
            Self::Interrupt { .. } => "Interrupt",
            Self::PermissionRequest { .. } => "PermissionRequest",
            Self::PreToolUse { .. } => "PreToolUse",
            Self::PostToolUse { .. } => "PostToolUse",
            Self::PostToolUseFailure { .. } => "PostToolUseFailure",
            Self::Unknown { name } => name,
        }
    }

    fn take(name: String, fields: &mut Fields) -> Result<Self, serde_json::Error> {
        Ok(match name.as_str() {
            "SessionStart" => Self::SessionStart {
                source: fields.optional("source")?,
            },
            "SessionEnd" => Self::SessionEnd {
                reason: fields.optional("reason")?,
            },
            "UserPromptSubmit" => Self::UserPromptSubmit {
                prompt: fields.optional("prompt")?,
            },
            "Notification" => Self::Notification {
                notification_type: fields.required("notification_type")?,
                message: fields.optional("message")?,
            },
            "Stop" => Self::Stop {
                last_assistant_message: fields.optional("last_assistant_message")?,
            },
            "SubagentStop" => Self::SubagentStop {
                last_assistant_message: fields.optional("last_assistant_message")?,
            },
            "Interrupt" => Self::Interrupt {
                source: fields.optional("source")?,
                reason: fields.optional("reason")?,
                via: fields.optional("via")?,
            },
            "PermissionRequest" => Self::PermissionRequest {
                tool: ToolCall::take(fields)?,
                permission_suggestions: fields.optional("permission_suggestions")?,
            },
            "PreToolUse" => Self::PreToolUse {
                tool: ToolCall::take(fields)?,
            },
            "PostToolUse" => Self::PostToolUse {
                tool: ToolCall::take(fields)?,
            },
            "PostToolUseFailure" => Self::PostToolUseFailure {
                tool: ToolCall::take(fields)?,
                error: fields.optional("error")?,
                is_interrupt: fields.optional("is_interrupt")?,
            },
            _ => Self::Unknown { name },
        })
    }

    fn put(self, map: &mut Map<String, Value>) {
        map.insert(
            "hook_event_name".to_owned(),
            Value::String(self.name().to_owned()),
        );
        match self {
            Self::SessionStart { source } => put_optional(map, "source", source),
            Self::SessionEnd { reason } => put_optional(map, "reason", reason),
            Self::UserPromptSubmit { prompt } => put_optional(map, "prompt", prompt),
            Self::Notification {
                notification_type,
                message,
            } => {
                map.insert("notification_type".to_owned(), notification_type.into());
                put_optional(map, "message", message);
            }
            Self::Stop {
                last_assistant_message,
            }
            | Self::SubagentStop {
                last_assistant_message,
            } => put_optional(map, "last_assistant_message", last_assistant_message),
            Self::Interrupt {
                source,
                reason,
                via,
            } => {
                put_optional(map, "source", source);
                put_optional(map, "reason", reason);
                put_optional(map, "via", via);
            }
            Self::PermissionRequest {
                tool,
                permission_suggestions,
            } => {
                tool.put(map);
                let suggestions = permission_suggestions.map(|updates| {
                    Value::Array(
                        updates
                            .into_iter()
                            .map(|update| Value::Object(update.into()))
                            .collect(),
                    )
                });
                put_optional(map, "permission_suggestions", suggestions);
            }
            Self::PreToolUse { tool } | Self::PostToolUse { tool } => tool.put(map),
            Self::PostToolUseFailure {
                tool,
                error,
                is_interrupt,
            } => {
                tool.put(map);
                put_optional(map, "error", error);
                put_optional(map, "is_interrupt", is_interrupt);
            }
            Self::Unknown { .. } => {}
        }
    }
}

/// One hook input from Claude Code, as `codehud-hook` reads it on stdin.
///
/// The fields CodeHUD reads are typed; every other field stays in `extra`, so the input
/// serializes back to the same JSON object. Claude Code adds fields from one version to the next.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Map<String, Value>", into = "Map<String, Value>")]
pub struct HookInput {
    /// The chat the event belongs to.
    pub session_id: SessionId,
    /// The chat's working folder.
    pub cwd: String,
    /// The chat's transcript file.
    pub transcript_path: Option<String>,
    /// The subagent the event comes from, when it comes from one.
    pub agent_id: Option<String>,
    /// The subagent's type; empty for Claude Code's own internal agents.
    pub agent_type: Option<String>,
    /// The event and its own fields.
    pub event: HookEvent,
    /// Every other field, as sent.
    pub extra: Map<String, Value>,
}

impl HookInput {
    /// Whether this is an internal agent's event, which CodeHUD does not show.
    pub fn is_internal_agent(&self) -> bool {
        self.agent_type.as_deref() == Some("")
    }
}

impl TryFrom<Map<String, Value>> for HookInput {
    type Error = serde_json::Error;

    fn try_from(map: Map<String, Value>) -> Result<Self, Self::Error> {
        let mut fields = Fields::new(map);
        let name = fields.required("hook_event_name")?;
        let event = HookEvent::take(name, &mut fields)?;
        Ok(Self {
            session_id: fields.required("session_id")?,
            cwd: fields.required("cwd")?,
            transcript_path: fields.optional("transcript_path")?,
            agent_id: fields.optional("agent_id")?,
            agent_type: fields.optional("agent_type")?,
            event,
            extra: fields.into_extra(),
        })
    }
}

impl From<HookInput> for Map<String, Value> {
    fn from(input: HookInput) -> Self {
        let mut map = input.extra;
        map.insert(
            "session_id".to_owned(),
            Value::String(input.session_id.into_string()),
        );
        map.insert("cwd".to_owned(), Value::String(input.cwd));
        put_optional(&mut map, "transcript_path", input.transcript_path);
        put_optional(&mut map, "agent_id", input.agent_id);
        put_optional(&mut map, "agent_type", input.agent_type);
        input.event.put(&mut map);
        map
    }
}

/// What `codehud-hook` prints on stdout to answer a blocking event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookOutput {
    /// The decision for the event.
    #[serde(rename = "hookSpecificOutput")]
    pub decision: HookDecision,
}

/// A decision for one blocking hook event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "hookEventName")]
#[non_exhaustive]
pub enum HookDecision {
    /// Answers a PermissionRequest; the terminal's dialog closes by itself.
    PermissionRequest {
        /// Allow or deny.
        decision: PermissionDecision,
    },
    /// Answers a PreToolUse; CodeHUD uses it for AskUserQuestion.
    #[serde(rename_all = "camelCase")]
    PreToolUse {
        /// Allow, deny or ask.
        permission_decision: ToolDecision,
        /// Why, shown to Claude.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        permission_decision_reason: Option<String>,
        /// The tool input to use instead; it replaces the whole input.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        updated_input: Option<Map<String, Value>>,
    },
}

/// A PermissionRequest decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "behavior", rename_all = "lowercase")]
#[non_exhaustive]
pub enum PermissionDecision {
    /// Let the tool run.
    #[serde(rename_all = "camelCase")]
    Allow {
        /// The tool input to use instead, such as AskUserQuestion's answers.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        updated_input: Option<Map<String, Value>>,
        /// The permission changes to apply ("always").
        #[serde(default, skip_serializing_if = "Option::is_none")]
        updated_permissions: Option<Vec<PermissionUpdate>>,
    },
    /// Refuse the tool use.
    Deny {
        /// Shown to Claude as the reason.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        /// Whether to stop the turn as well.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interrupt: Option<bool>,
    },
}

/// A PreToolUse decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ToolDecision {
    /// Let the tool run without the permission dialog.
    Allow,
    /// Refuse the tool use.
    Deny,
    /// Show the permission dialog.
    Ask,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        permission::{PermissionChange, PermissionDestination},
        test_support::{fixture, fixture_names},
    };

    fn input(name: &str) -> HookInput {
        serde_json::from_value(fixture(name)).expect("fixture parses as a hook input")
    }

    #[test]
    fn test_hook_input_every_event_fixture_round_trips_unchanged() {
        let names: Vec<String> = fixture_names()
            .into_iter()
            .filter(|name| !name.starts_with("answer-"))
            .collect();

        for name in &names {
            let value = fixture(name);
            let parsed: HookInput = serde_json::from_value(value.clone())
                .unwrap_or_else(|error| panic!("{name} does not parse: {error}"));
            let back = serde_json::to_value(parsed).expect("serializes");
            assert_eq!(back, value, "{name} changed in a round trip");
        }
        assert_eq!(names.len(), 19);
    }

    #[test]
    fn test_hook_input_fixtures_read_their_events() {
        let start = input("session-start.json");
        assert!(matches!(
            start.event,
            HookEvent::SessionStart {
                source: Some(SessionStartSource::Startup)
            }
        ));
        assert_eq!(
            start.session_id.as_str(),
            "00000000-0000-4000-8000-000000000009"
        );
        assert_eq!(start.cwd, "/Users/dev/scratch");

        assert!(matches!(
            input("session-end.json").event,
            HookEvent::SessionEnd {
                reason: Some(SessionEndReason::PromptInputExit)
            }
        ));
        assert!(matches!(
            input("notification-idle-prompt.json").event,
            HookEvent::Notification {
                notification_type: NotificationType::IdlePrompt,
                ..
            }
        ));
        assert!(matches!(
            input("interrupt-permission-denied.json").event,
            HookEvent::Interrupt {
                source: Some(InterruptSource::User),
                reason: Some(InterruptReason::PermissionDenied),
                via: Some(InterruptVia::Terminal),
            }
        ));

        let HookEvent::Stop {
            last_assistant_message,
        } = input("stop.json").event
        else {
            panic!("stop.json is not a Stop");
        };
        assert_eq!(
            last_assistant_message.as_deref(),
            Some("Ready. What should I run?")
        );

        let HookEvent::PreToolUse { tool } = input("pre-tool-use-ask-user-question.json").event
        else {
            panic!("expected a PreToolUse");
        };
        assert_eq!(tool.tool_name, "AskUserQuestion");
        assert_eq!(
            tool.tool_use_id.as_deref(),
            Some("toolu_000000000000000000000004")
        );

        let failure = input("post-tool-use-failure-interrupted-agent.json");
        assert!(matches!(
            failure.event,
            HookEvent::PostToolUseFailure {
                is_interrupt: Some(true),
                ..
            }
        ));
    }

    #[test]
    fn test_hook_input_permission_request_reads_suggestions_and_agent() {
        let request = input("permission-request-webfetch-subagent.json");

        assert_eq!(request.agent_type.as_deref(), Some("web-fetch"));
        assert!(!request.is_internal_agent());
        let HookEvent::PermissionRequest {
            tool,
            permission_suggestions,
        } = request.event
        else {
            panic!("expected a PermissionRequest");
        };
        assert_eq!(tool.tool_name, "WebFetch");
        assert_eq!(tool.tool_use_id, None);
        let suggestions = permission_suggestions.expect("suggestions present");
        assert!(matches!(
            suggestions[0].change,
            PermissionChange::AddRules(_)
        ));
        assert_eq!(
            suggestions[0].destination,
            Some(PermissionDestination::LocalSettings)
        );

        let HookEvent::PermissionRequest {
            permission_suggestions,
            ..
        } = input("permission-request-bash-session-suggestions.json").event
        else {
            panic!("expected a PermissionRequest");
        };
        let suggestions = permission_suggestions.expect("suggestions present");
        assert!(
            matches!(&suggestions[0].change, PermissionChange::AddDirectories(dirs)
            if dirs == &["/Users/dev/scratch".to_owned()])
        );
        assert!(
            matches!(&suggestions[1].change, PermissionChange::SetMode(mode)
            if mode == "acceptEdits")
        );
    }

    #[test]
    fn test_hook_input_internal_agent_has_empty_agent_type() {
        let stop = input("subagent-stop-internal.json");

        assert!(stop.is_internal_agent());
        assert!(matches!(stop.event, HookEvent::SubagentStop { .. }));
    }

    #[test]
    fn test_hook_input_unknown_event_keeps_every_field() {
        let value = json!({
            "hook_event_name": "PreModelSwitch",
            "session_id": "s1",
            "cwd": "/w",
            "from": "a",
            "to": {"model": "b"}
        });

        let parsed: HookInput = serde_json::from_value(value.clone()).expect("parses");

        assert_eq!(parsed.event.name(), "PreModelSwitch");
        assert!(matches!(parsed.event, HookEvent::Unknown { .. }));
        assert_eq!(serde_json::to_value(parsed).expect("serializes"), value);
    }

    #[test]
    fn test_hook_input_unknown_notification_type_is_kept() {
        let value = json!({
            "hook_event_name": "Notification",
            "session_id": "s1",
            "cwd": "/w",
            "notification_type": "budget_warning"
        });

        let parsed: HookInput = serde_json::from_value(value.clone()).expect("parses");

        assert!(matches!(&parsed.event, HookEvent::Notification {
            notification_type: NotificationType::Unknown(kind), ..
        } if kind == "budget_warning"));
        assert_eq!(serde_json::to_value(parsed).expect("serializes"), value);
    }

    #[test]
    fn test_hook_input_without_session_id_is_an_error() {
        let value = json!({"hook_event_name": "Stop", "cwd": "/w"});

        assert!(serde_json::from_value::<HookInput>(value).is_err());
    }

    #[test]
    fn test_hook_output_every_answer_fixture_round_trips_unchanged() {
        let names: Vec<String> = fixture_names()
            .into_iter()
            .filter(|name| name.starts_with("answer-"))
            .collect();

        for name in &names {
            let value = fixture(name);
            let parsed: HookOutput = serde_json::from_value(value.clone())
                .unwrap_or_else(|error| panic!("{name} does not parse: {error}"));
            let back = serde_json::to_value(parsed).expect("serializes");
            assert_eq!(back, value, "{name} changed in a round trip");
        }
        assert_eq!(names.len(), 6);
    }

    #[test]
    fn test_hook_output_answer_fixtures_read_their_decisions() {
        let read = |name: &str| -> HookDecision {
            serde_json::from_value::<HookOutput>(fixture(name))
                .expect("answer parses")
                .decision
        };

        assert!(matches!(
            read("answer-permission-deny.json"),
            HookDecision::PermissionRequest {
                decision: PermissionDecision::Deny {
                    message: Some(ref message),
                    interrupt: None,
                }
            } if message == "Not now"
        ));
        assert!(matches!(
            read("answer-permission-always-session.json"),
            HookDecision::PermissionRequest {
                decision: PermissionDecision::Allow {
                    updated_permissions: Some(ref updates),
                    ..
                }
            } if updates.len() == 2
        ));
        assert!(matches!(
            read("answer-ask-user-question.json"),
            HookDecision::PreToolUse {
                permission_decision: ToolDecision::Allow,
                updated_input: Some(_),
                ..
            }
        ));
    }
}
