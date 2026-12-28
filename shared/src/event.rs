use serde::{Deserialize, Serialize};

use crate::{
    game::{GameIdentity, GamePolicy},
    session::{Session, SessionId},
};

/// A change the core reports to the interface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Event {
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
    /// A game started.
    GameStarted {
        /// The game's process.
        pid: u32,
        /// Which game it is.
        game: GameIdentity,
        /// Whether CodeHUD draws inside it.
        policy: GamePolicy,
    },
    /// A running game's policy changed.
    GamePolicyChanged {
        /// The game's process.
        pid: u32,
        /// The new policy.
        policy: GamePolicy,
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
            Event::SessionChanged { session },
            Event::SessionRemoved {
                id: SessionId::new("s1"),
            },
            Event::GameStarted {
                pid: 77,
                game,
                policy: GamePolicy::Included,
            },
            Event::GamePolicyChanged {
                pid: 77,
                policy: GamePolicy::Excluded {
                    by: ExcludedBy::User,
                },
            },
            Event::GameEnded { pid: 77 },
        ];

        for event in &events {
            round_trip(event);
        }
    }
}
