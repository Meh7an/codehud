//! The games list, kept in `games.toml`: every game CodeHUD has seen, the policy last decided for
//! it, the user's include or exclude choice and the game's own settings.

use std::{fmt, path::PathBuf};

use codehud_shared::{GameIdentity, GamePolicy, StoreRef};
use serde::{Deserialize, Serialize};

use crate::{
    config::{Document, is_default},
    controls::PadBinding,
    settings::{Corner, HudSize, Settings},
};

/// What a game is known by: its store id when a store installed it, else its executable, so a
/// store game keeps its choice and settings when it moves to another library.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum GameKey {
    /// A store id, such as Steam app 1145360.
    Store(StoreRef),
    /// The executable of a game no store installed.
    Executable(PathBuf),
}

impl GameKey {
    /// The key of `identity`.
    pub fn of(identity: &GameIdentity) -> Self {
        match &identity.store {
            Some(store) => Self::Store(store.clone()),
            None => Self::Executable(identity.executable.clone()),
        }
    }
}

impl fmt::Display for GameKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(store) => write!(formatter, "{}:{}", store.store, store.id),
            Self::Executable(path) => write!(formatter, "{}", path.display()),
        }
    }
}

/// The user's choice for one game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Choice {
    /// Show CodeHUD inside the game; for an anti-cheat game, chosen after the warning.
    Include,
    /// Keep CodeHUD outside the game.
    Exclude,
}

/// Which backup a game uses where CodeHUD stays outside it (D052).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum BackupKind {
    /// The best one that shows, in the design's order; the default (game row frame).
    #[default]
    Automatic,
    /// The corner window.
    CornerWindow,
    /// The Xbox Game Bar widget.
    GameBar,
    /// The HUD on a second display.
    SecondDisplay,
    /// Speech and rumble only.
    Speech,
}

/// A game's own settings; each one left unset follows the defaults (D051).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameSettings {
    /// The corner in this game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner: Option<Corner>,
    /// The HUD size in this game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<HudSize>,
    /// The opener in this game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opener: Option<PadBinding>,
    /// Quiet mode in this game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_mode: Option<bool>,
    /// The backup this game uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_kind: Option<BackupKind>,
}

impl GameSettings {
    /// The corner in this game; the desktop corner unless the game has its own (D052).
    pub fn corner(&self, settings: &Settings) -> Corner {
        self.corner.unwrap_or_else(|| settings.general.corner())
    }

    /// The HUD size in this game; the desktop size unless the game has its own (D052).
    pub fn size(&self, settings: &Settings) -> HudSize {
        self.size.unwrap_or_else(|| settings.general.size())
    }

    /// Quiet mode in this game; the desktop value unless the game has its own.
    pub fn quiet_mode(&self, settings: &Settings) -> bool {
        self.quiet_mode
            .unwrap_or_else(|| settings.general.quiet_mode())
    }

    /// The backup this game uses; [`BackupKind::Automatic`] unless the game has its own.
    pub fn backup_kind(&self) -> BackupKind {
        self.backup_kind.unwrap_or_default()
    }
}

/// One game in the list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameEntry {
    /// The user's choice, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<Choice>,
    /// When CodeHUD last saw the game running, in seconds since 1970 (UTC), for the list's
    /// most-recent-first order (D051).
    pub last_seen: u64,
    /// Which game it is.
    pub identity: GameIdentity,
    /// The policy last decided for it.
    pub policy: GamePolicy,
    /// Its own settings.
    #[serde(default, skip_serializing_if = "is_default")]
    pub settings: GameSettings,
}

impl GameEntry {
    /// The game's key.
    pub fn key(&self) -> GameKey {
        GameKey::of(&self.identity)
    }
}

/// Every game CodeHUD has seen, at most one entry per [`GameKey`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GamesList {
    #[serde(default, rename = "game", skip_serializing_if = "Vec::is_empty")]
    games: Vec<GameEntry>,
}

impl GamesList {
    /// The entry for `key`.
    pub fn get(&self, key: &GameKey) -> Option<&GameEntry> {
        self.games.iter().find(|entry| entry.key() == *key)
    }

    /// The entry for `key`, to change.
    pub fn get_mut(&mut self, key: &GameKey) -> Option<&mut GameEntry> {
        self.games.iter_mut().find(|entry| entry.key() == *key)
    }

    /// Adds `entry`, or replaces the entry with its key and returns the old one.
    pub fn insert(&mut self, entry: GameEntry) -> Option<GameEntry> {
        let key = entry.key();
        match self.get_mut(&key) {
            Some(existing) => Some(std::mem::replace(existing, entry)),
            None => {
                self.games.push(entry);
                None
            }
        }
    }

    /// Removes the entry for `key` and returns it.
    pub fn remove(&mut self, key: &GameKey) -> Option<GameEntry> {
        let index = self.games.iter().position(|entry| entry.key() == *key)?;
        Some(self.games.remove(index))
    }

    /// Every entry, in the order they were added.
    pub fn iter(&self) -> impl Iterator<Item = &GameEntry> {
        self.games.iter()
    }

    /// How many games the list holds.
    pub fn len(&self) -> usize {
        self.games.len()
    }

    /// Whether the list is empty.
    pub fn is_empty(&self) -> bool {
        self.games.is_empty()
    }
}

impl Document for GamesList {
    const FILE_NAME: &'static str = "games.toml";
    const SCHEMA: u32 = 1;

    fn validate(&self) -> Result<(), String> {
        for (index, entry) in self.games.iter().enumerate() {
            let key = entry.key();
            if self.games[..index].iter().any(|other| other.key() == key) {
                return Err(format!("lists {key} twice"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use codehud_shared::{ExcludedBy, NotInjectableReason, Store};

    use super::*;
    use crate::{
        config::{ConfigFile, LoadNotice},
        controls::PadButton,
        test_support::TempDir,
    };

    fn steam_game() -> GameEntry {
        GameEntry {
            choice: Some(Choice::Include),
            last_seen: 1_798_000_000,
            identity: GameIdentity {
                executable: PathBuf::from("/Games/Hades/Hades.app"),
                name: "Hades".to_owned(),
                store: Some(StoreRef {
                    store: Store::Steam,
                    id: "1145360".to_owned(),
                }),
            },
            policy: GamePolicy::Included,
            settings: GameSettings {
                corner: Some(Corner::TopLeft),
                size: HudSize::new(120),
                opener: Some(PadBinding::hold(PadButton::View)),
                quiet_mode: Some(false),
                backup_kind: Some(BackupKind::Speech),
            },
        }
    }

    fn sample_list() -> GamesList {
        let mut list = GamesList::default();
        list.insert(steam_game());
        list.insert(GameEntry {
            choice: None,
            last_seen: 1_797_000_000,
            identity: GameIdentity {
                executable: PathBuf::from("/Games/Rocket League/RocketLeague.exe"),
                name: "Rocket League".to_owned(),
                store: Some(StoreRef {
                    store: Store::Epic,
                    id: "Sugar".to_owned(),
                }),
            },
            policy: GamePolicy::AntiCheat {
                products: vec!["Easy Anti-Cheat".to_owned()],
            },
            settings: GameSettings::default(),
        });
        list.insert(GameEntry {
            choice: Some(Choice::Exclude),
            last_seen: 1_796_000_000,
            identity: GameIdentity {
                executable: PathBuf::from("/Applications/Moonlight.app"),
                name: "Moonlight".to_owned(),
                store: None,
            },
            policy: GamePolicy::NotInjectable {
                reason: NotInjectableReason::Hardened,
            },
            settings: GameSettings::default(),
        });
        list
    }

    #[test]
    fn test_game_key_prefers_the_store_id() {
        let steam = steam_game();
        let mut moved = steam.identity.clone();
        moved.executable = PathBuf::from("/Other Library/Hades/Hades.app");

        assert_eq!(GameKey::of(&moved), steam.key());
        assert_eq!(steam.key().to_string(), "steam:1145360");
        let path_only = GameIdentity {
            store: None,
            ..moved
        };
        assert_eq!(
            GameKey::of(&path_only),
            GameKey::Executable(PathBuf::from("/Other Library/Hades/Hades.app"))
        );
    }

    #[test]
    fn test_games_list_round_trips_through_the_file() {
        let dir = TempDir::new();
        let list = sample_list();
        let mut file = ConfigFile::<GamesList>::in_dir(dir.path());

        file.save(&list).expect("saves");
        let loaded = file.load().expect("loads");

        assert_eq!(loaded.value, list);
        assert_eq!(loaded.notice, None);
        let text = fs::read_to_string(file.path()).expect("reads");
        assert_eq!(text.matches("[[game]]").count(), 3, "{text}");
    }

    #[test]
    fn test_games_list_empty_writes_no_values() {
        assert_eq!(
            toml::to_string(&GamesList::default()).expect("serializes"),
            ""
        );
    }

    #[test]
    fn test_games_list_insert_replaces_the_entry_with_its_key() {
        let mut list = sample_list();
        let mut changed = steam_game();
        changed.policy = GamePolicy::Excluded {
            by: ExcludedBy::User,
        };

        let old = list.insert(changed.clone());

        assert_eq!(old, Some(steam_game()));
        assert_eq!(list.len(), 3);
        assert_eq!(list.get(&changed.key()), Some(&changed));
        assert_eq!(list.remove(&changed.key()), Some(changed));
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn test_games_list_with_one_key_twice_moves_aside() {
        let dir = TempDir::new();
        let entry = toml::to_string(&sample_list()).expect("serializes");
        let first_game = entry
            .split("[[game]]")
            .nth(1)
            .expect("has a first game")
            .to_owned();
        let text = format!("schema = 1\n\n[[game]]{first_game}[[game]]{first_game}");
        fs::write(dir.path().join(GamesList::FILE_NAME), text).expect("writes");

        let loaded = ConfigFile::<GamesList>::in_dir(dir.path())
            .load()
            .expect("loads");

        assert!(loaded.value.is_empty());
        assert!(matches!(
            loaded.notice,
            Some(LoadNotice::MovedAside { problem, .. }) if problem.contains("steam:1145360")
        ));
    }

    #[test]
    fn test_game_settings_fall_back_to_the_defaults() {
        let mut settings = Settings::default();
        settings.general.corner = Some(Corner::TopRight);
        let unset = GameSettings::default();
        let own = steam_game().settings;

        assert_eq!(unset.corner(&settings), Corner::TopRight);
        assert_eq!(unset.size(&settings), HudSize::DEFAULT);
        assert!(unset.quiet_mode(&settings));
        assert_eq!(unset.backup_kind(), BackupKind::Automatic);
        assert_eq!(own.corner(&settings), Corner::TopLeft);
        assert_eq!(own.size(&settings).percent(), 120);
        assert!(!own.quiet_mode(&settings));
        assert_eq!(own.backup_kind(), BackupKind::Speech);
    }

    #[test]
    fn test_games_list_migrations_cover_every_older_schema() {
        assert_eq!(
            GamesList::MIGRATIONS.len(),
            usize::try_from(GamesList::SCHEMA - 1).expect("fits")
        );
    }
}
