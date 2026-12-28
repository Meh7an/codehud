use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::string_enum::string_enum;

string_enum! {
    /// The store a game was installed from.
    pub enum Store {
        /// Steam.
        Steam => "steam",
        /// The Epic Games Store.
        Epic => "epic",
        /// GOG.
        Gog => "gog",
        /// Ubisoft Connect.
        Ubisoft => "ubisoft",
        /// The Microsoft Store.
        MicrosoftStore => "microsoft_store",
    }
}

/// A game's id in the store it came from, such as a Steam app id.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StoreRef {
    /// The store.
    pub store: Store,
    /// The game's id there, as the store writes it.
    pub id: String,
}

/// Which game a process is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GameIdentity {
    /// The game's executable.
    pub executable: PathBuf,
    /// The name the Games list shows.
    pub name: String,
    /// The game's store id, when a store installed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<StoreRef>,
}

/// Who kept CodeHUD outside a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ExcludedBy {
    /// The user excluded this game.
    User,
    /// Show CodeHUD inside games is off, so CodeHUD stays outside every game.
    OptInOff,
}

string_enum! {
    /// Why CodeHUD cannot draw inside a game; each has its line in the Games list.
    pub enum NotInjectableReason {
        /// macOS: the game blocks added libraries, so dyld would skip CodeHUD silently.
        Hardened => "hardened",
        /// macOS: the game was started from a script, which drops CodeHUD's library.
        Script => "script",
        /// Windows: the game runs as administrator.
        Admin => "admin",
        /// The game closed while CodeHUD was inside it.
        Crashed => "crashed",
    }
}

/// Whether CodeHUD draws inside a game, and if not, why. Every game it stays outside gets the
/// backup mode.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "policy", rename_all = "snake_case")]
#[non_exhaustive]
pub enum GamePolicy {
    /// CodeHUD draws inside the game.
    Included,
    /// CodeHUD stays outside the game.
    Excluded {
        /// Who excluded it.
        by: ExcludedBy,
    },
    /// The game uses anti-cheat; CodeHUD stays outside until the user includes it after the
    /// warning.
    AntiCheat {
        /// The anti-cheat products found, such as `Easy Anti-Cheat`.
        products: Vec<String>,
    },
    /// CodeHUD cannot draw inside the game.
    NotInjectable {
        /// Why.
        reason: NotInjectableReason,
    },
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::test_support::round_trip;

    #[test]
    fn test_game_identity_with_and_without_store_round_trips() {
        round_trip(&GameIdentity {
            executable: PathBuf::from("/Games/Rocket League/RocketLeague.exe"),
            name: "Rocket League".to_owned(),
            store: Some(StoreRef {
                store: Store::Epic,
                id: "Sugar".to_owned(),
            }),
        });
        round_trip(&GameIdentity {
            executable: PathBuf::from("/Applications/Geometry Dash.app"),
            name: "Geometry Dash".to_owned(),
            store: None,
        });
    }

    #[test]
    fn test_game_policy_every_variant_round_trips() {
        let policies = [
            GamePolicy::Included,
            GamePolicy::Excluded {
                by: ExcludedBy::User,
            },
            GamePolicy::Excluded {
                by: ExcludedBy::OptInOff,
            },
            GamePolicy::AntiCheat {
                products: vec!["Easy Anti-Cheat".to_owned(), "BattlEye".to_owned()],
            },
            GamePolicy::NotInjectable {
                reason: NotInjectableReason::Hardened,
            },
            GamePolicy::NotInjectable {
                reason: NotInjectableReason::Crashed,
            },
        ];

        for policy in &policies {
            round_trip(policy);
        }
    }

    #[test]
    fn test_game_policy_wire_shape_names_the_policy() {
        let policy = GamePolicy::NotInjectable {
            reason: NotInjectableReason::Admin,
        };

        assert_eq!(
            serde_json::to_value(policy).expect("serializes"),
            json!({"policy": "not_injectable", "reason": "admin"})
        );
    }

    #[test]
    fn test_not_injectable_reason_unknown_value_is_kept() {
        let policy: GamePolicy =
            serde_json::from_value(json!({"policy": "not_injectable", "reason": "sandboxed"}))
                .expect("parses");

        assert_eq!(
            policy,
            GamePolicy::NotInjectable {
                reason: NotInjectableReason::Unknown("sandboxed".to_owned())
            }
        );
    }
}
