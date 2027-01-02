//! CodeHUD's core logic: sessions, answers, input and game policy, with no UI code; the engine
//! that serves `codehud-hook` and the `codehud claude` relays, sends answers once their undo
//! window has passed and streams sessions to the interface; bringing a chat's terminal forward;
//! the installer that connects it to Claude Code; game detection behind a platform trait, with
//! the overlay policy applied to every running game; the corner window's platform trait and its
//! rules, in [`corner`]; the tray's icon and menu, in [`tray`]; the HUD at rest's badge counts
//! and ticker schedule, in [`rest`]; and the files it reads: the settings, the games list, the
//! stores' files and the built-in anti-cheat and not-a-game lists.

mod agents;
mod answers;
mod anti_cheat;
mod config;
mod controls;
pub mod corner;
#[cfg(unix)]
mod engine;
mod error;
mod finder;
mod games;
mod input;
mod installer;
mod keys;
pub mod rest;
mod sessions;
mod settings;
mod terminal;
#[cfg(test)]
mod test_support;
pub mod tray;

pub use agents::{AgentEntry, AgentStatus, parse_agents, parse_version};
pub use answers::{AnswerProblem, DEADLINE_MARGIN, UndoQueue, hook_output};
pub use anti_cheat::{AntiCheatList, Product};
pub use codehud_shared as shared;
pub use codehud_theme as theme;
pub use config::{ConfigFile, Document, LoadNotice, Loaded, Migration, config_dir};
pub use controls::{Action, KeyChord, PadBinding, PadButton};
#[cfg(unix)]
pub use engine::{
    COMMAND_TIMEOUT, Engine, EngineConfig, GONE_AFTER, PID_CHECK_EVERY, POLL_EVERY, RELAY_TIMEOUT,
    Subscription, Wake, undo_window,
};
pub use error::{Error, Result};
pub use finder::{ClaudeCode, Finder, SHELL_TIMEOUT, VERSION_TIMEOUT};
pub use games::{
    BackupKind, Capabilities, Choice, Detection, Exit, GameAction, GameDetector, GameEntry,
    GameKey, GameOutcome, GameService, GameSettings, GameWatcher, GamesList, GraphicsSeen, NotGame,
    NotGames, PathRule, PolicyInput, ProcessStart, Recognized, RunningGame, StoreEntry,
    StoreFolders, StoreIndex, game_folder, game_policy,
};
pub use input::{
    Bindings, ControllerFamily, Depth, DeviceId, FAN_CAPACITY, GlyphSet, InputConfig, InputEvent,
    InputModel, Intent, KeyInput, RING_CAPACITY, ReportReader, Ring, RingItem, Slot, StickPosition,
    StickThresholds, TYPE_INSTEAD, Tilt,
};
pub use installer::{
    Block, Change, ChangeKind, DiffLine, EVENT_TIMEOUT_SECS, HOOK_EVENTS, Hunk, InstallPaths,
    Installer, LineKind, Malformed, PERMISSION_TIMEOUT_SECS, Plan, PolicySource, State,
    default_hook_path, display_path,
};
pub use keys::{Key, Modifiers};
pub use sessions::{Outcome, Registry};
pub use settings::{
    Accessibility, Binding, Controls, Corner, Density, GamesSettings, General, HudSize, Motion,
    Settings, Voice, VoicePack,
};
pub use terminal::{Forwarded, bring_forward};
