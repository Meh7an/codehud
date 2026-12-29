//! CodeHUD's core logic: sessions, answers, input and game policy, with no UI or platform code;
//! the engine that serves `codehud-hook` and streams sessions to the interface; the installer
//! that connects it to Claude Code; and the files it reads: the settings, the games list and the
//! built-in anti-cheat list.

mod agents;
mod anti_cheat;
mod config;
mod controls;
#[cfg(unix)]
mod engine;
mod error;
mod finder;
mod games;
mod installer;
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
pub use finder::{ClaudeCode, Finder, SHELL_TIMEOUT, VERSION_TIMEOUT};
pub use games::{BackupKind, Choice, GameEntry, GameKey, GameSettings, GamesList};
pub use installer::{
    Block, Change, ChangeKind, DiffLine, EVENT_TIMEOUT_SECS, HOOK_EVENTS, Hunk, InstallPaths,
    Installer, LineKind, Malformed, PERMISSION_TIMEOUT_SECS, Plan, State, default_hook_path,
    display_path,
};
pub use sessions::{Outcome, Registry};
pub use settings::{
    Accessibility, Binding, Controls, Corner, Density, GamesSettings, General, HudSize, Motion,
    Settings, Voice, VoicePack,
};
