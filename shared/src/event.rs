use serde::{Deserialize, Serialize};

use crate::{
    game::{GameIdentity, GamePolicy},
    protocol::RelayRefusal,
    session::{AnswerId, Session, SessionId},
};

/// Why a sent answer did not reach Claude Code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum AnswerFailure {
    /// The question was answered in the terminal, or the chat moved on, before the answer went.
    QuestionClosed,
    /// The hook that asked stopped waiting, so only the terminal can answer now.
    HookGone,
    /// The chat ended.
    ChatGone,
    /// The chat's `codehud claude` relay went away.
    RelayGone,
    /// The chat is no longer at its prompt (a reply) or no longer working (an interrupt).
    NotReady,
    /// The relay did not type the reply or send Esc.
    Refused {
        /// Why.
        refusal: RelayRefusal,
    },
}

/// What happened to a sent answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
#[non_exhaustive]
pub enum AnswerStatus {
    /// The answer waits out the undo window and goes after `undo_ms`; Undo takes it back until
    /// then.
    Pending {
        /// How long Undo stays available, from when this event was sent.
        undo_ms: u64,
    },
    /// Undo took the answer back before it went; the question is open again.
    Undone,
    /// The answer reached the hook, or the relay typed the reply or sent Esc.
    Sent,
    /// The answer did not reach Claude Code.
    Failed {
        /// Why.
        reason: AnswerFailure,
    },
}

/// Whether CodeHUD reaches Claude Code, as the Connection settings and the offline ticker show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ConnectionStatus {
    /// `claude` answers.
    Connected {
        /// The version `claude --version` gives, such as `2.1.345`.
        version: String,
    },
    /// `claude` cannot be run or gives no answer CodeHUD can read; CodeHUD keeps trying.
    Lost,
}

/// A change the core reports to the interface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Event {
    /// CodeHUD started or stopped reaching Claude Code.
    Connection {
        /// The new status.
        status: ConnectionStatus,
    },
    /// A chat appeared or changed.
    SessionChanged {
        /// The chat as it is now.
        session: Session,
    },
    /// A chat is gone.
    SessionRemoved {
        /// Its id.
        id: SessionId,
    },
    /// A sent answer moved on: it waits out the undo window, was taken back, went or failed.
    Answer {
        /// The answer.
        id: AnswerId,
        /// The chat it was sent to.
        session: SessionId,
        /// What happened to it.
        status: AnswerStatus,
    },
    /// A game started.
    GameStarted {
        /// The game's process.
        pid: u32,
        /// Which game it is.
        game: GameIdentity,
        /// Whether CodeHUD may draw inside it.
        policy: GamePolicy,
        /// Whether CodeHUD draws inside it now; otherwise the backup answers.
        #[serde(default)]
        inside: bool,
    },
    /// A running game's policy changed, or CodeHUD joined or left it. A policy that says
    /// included while CodeHUD stays outside takes effect at the game's next start, and so does
    /// one that says outside while CodeHUD stays inside.
    GamePolicyChanged {
        /// The game's process.
        pid: u32,
        /// The new policy.
        policy: GamePolicy,
        /// Whether CodeHUD draws inside it now; otherwise the backup answers.
        #[serde(default)]
        inside: bool,
    },
    /// A game exited.
    GameEnded {
        /// The game's process.
        pid: u32,
    },
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::{
        game::ExcludedBy,
        session::{Question, QuestionId, QuestionKind, SessionState},
        test_support::round_trip,
    };

    #[test]
    fn test_event_every_variant_round_trips() {
        let session = Session {
            id: SessionId::new("s1"),
            cwd: PathBuf::from("/Users/dev/web-app"),
            name: None,
            pid: None,
            relayed: false,
            state: SessionState::Done,
            questions: vec![Question {
                id: QuestionId::new(9),
                agent_type: None,
                kind: QuestionKind::EndOfTurn { result: None },
            }],
        };
        let game = GameIdentity {
            executable: PathBuf::from("/Games/Hades/Hades"),
            name: "Hades".to_owned(),
            store: None,
        };
        let events = [
            Event::Connection {
                status: ConnectionStatus::Connected {
                    version: "2.1.345".to_owned(),
                },
            },
            Event::Connection {
                status: ConnectionStatus::Lost,
            },
            Event::SessionChanged { session },
            Event::SessionRemoved {
                id: SessionId::new("s1"),
            },
            Event::Answer {
                id: AnswerId::new(3),
                session: SessionId::new("s1"),
                status: AnswerStatus::Pending { undo_ms: 2000 },
            },
            Event::Answer {
                id: AnswerId::new(3),
                session: SessionId::new("s1"),
                status: AnswerStatus::Failed {
                    reason: AnswerFailure::Refused {
                        refusal: RelayRefusal::Typing,
                    },
                },
            },
            Event::GameStarted {
                pid: 77,
                game,
                policy: GamePolicy::Included,
                inside: false,
            },
            Event::GamePolicyChanged {
                pid: 77,
                policy: GamePolicy::Excluded {
                    by: ExcludedBy::User,
                },
                inside: true,
            },
            Event::GameEnded { pid: 77 },
        ];

        for event in &events {
            round_trip(event);
        }
    }

    #[test]
    fn test_game_policy_changed_without_inside_reads_as_outside() {
        let event: Event = serde_json::from_value(serde_json::json!({
            "type": "game_policy_changed",
            "pid": 77,
            "policy": {"policy": "included"},
        }))
        .expect("parses");

        assert_eq!(
            event,
            Event::GamePolicyChanged {
                pid: 77,
                policy: GamePolicy::Included,
                inside: false,
            }
        );
    }
}
