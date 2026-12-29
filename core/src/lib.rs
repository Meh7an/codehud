//! CodeHUD's core logic: sessions, answers, input and game policy, with no UI or platform code;
//! and the files it reads: the settings, the games list and the built-in anti-cheat list.

mod anti_cheat;
mod config;
mod controls;
mod error;
mod games;
mod settings;
#[cfg(test)]
mod test_support;

pub use anti_cheat::{AntiCheatList, Product};
pub use config::{ConfigFile, Document, LoadNotice, Loaded, Migration, config_dir};
pub use controls::{KeyChord, PadBinding, PadButton};
pub use error::{Error, Result};
pub use games::{BackupKind, Choice, GameEntry, GameKey, GameSettings, GamesList};
pub use settings::{
    Accessibility, Binding, Controls, Corner, Density, GamesSettings, General, HudSize, Motion,
    Settings, Voice, VoicePack,
};
