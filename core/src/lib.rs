//! CodeHUD's core logic: sessions, answers, input and game policy, with no UI or platform code;
//! the engine that serves `codehud-hook` and streams sessions to the interface; and the files it
//! reads: the settings, the games list and the built-in anti-cheat list.

mod agents;
mod anti_cheat;
mod config;
mod controls;
#[cfg(unix)]
mod engine;
mod error;
mod games;
mod sessions;
mod settings;
#[cfg(test)]
mod test_support;

pub use agents::{AgentEntry, AgentStatus, parse_agents, parse_version};
pub use anti_cheat::{AntiCheatList, Product};
pub use config::{ConfigFile, Document, LoadNotice, Loaded, Migration, config_dir};
pub use controls::{KeyChord, PadBinding, PadButton};
#[cfg(unix)]
pub use engine::{
    COMMAND_TIMEOUT, Engine, EngineConfig, GONE_AFTER, PID_CHECK_EVERY, POLL_EVERY, Subscription,
    Wake,
};
pub use error::{Error, Result};
pub use games::{BackupKind, Choice, GameEntry, GameKey, GameSettings, GamesList};
pub use sessions::{Outcome, Registry};
pub use settings::{
    Accessibility, Binding, Controls, Corner, Density, GamesSettings, General, HudSize, Motion,
    Settings, Voice, VoicePack,
};
