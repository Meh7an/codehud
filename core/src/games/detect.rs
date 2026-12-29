//! The platform trait behind game detection: each system's detector reports programs starting
//! and exiting, the graphics API they use and what CodeHUD's library inside them says, and joins
//! or leaves games when the watcher asks. Windows, Linux and macOS each bring their own (M6.2,
//! M7.2, M7.4); tests use a fake.

use std::path::PathBuf;

use codehud_shared::{NotInjectableReason, surface::GraphicsApi};

use super::stores::StoreFolders;

/// What a system can do with a game that is already running. Where it cannot, an include or an
/// exclude takes effect at the game's next start (D047).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// CodeHUD can join a game that started while it was outside (Windows); macOS and Linux load
    /// CodeHUD's library only when a game starts.
    pub join_running: bool,
    /// CodeHUD can leave a running game safely when it is excluded.
    pub leave_running: bool,
}

/// How a detector knows a game's graphics API. Loaded libraries are only a hint: a game can load
/// one API's library and draw with another (INJ-20).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum GraphicsSeen {
    /// The game loaded the API's libraries.
    Loaded,
    /// CodeHUD's library saw the game present frames through it.
    Presenting,
}

/// How a program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Exit {
    /// It quit, or the system cannot tell.
    Normal,
    /// It crashed: a Windows error status, a Unix signal such as SIGSEGV, or CodeHUD's library
    /// going away without saying goodbye.
    Crashed,
}

/// A program that started, with what the system knows about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessStart {
    /// Its process id.
    pub pid: u32,
    /// Its executable, as the system names it; under Wine and Proton, the Windows program's own
    /// executable as a host path, never Wine's loader (WINE-05).
    pub executable: PathBuf,
    /// The Steam app id from the environment Steam started it with (`SteamAppId`), where the
    /// system lets CodeHUD read it.
    pub steam_app: Option<String>,
    /// The system itself lists the program as a game, as Windows Game Bar does.
    pub system_game: bool,
    /// Why CodeHUD cannot draw inside it, found before joining: hardened, script or admin.
    pub barrier: Option<NotInjectableReason>,
    /// Whether CodeHUD's library can join it: false for a macOS game started without the launch
    /// wrapper, or a Linux game started without the layer.
    pub joinable: bool,
    /// Anti-cheat services and kernel drivers the system ties to this program.
    pub services: Vec<String>,
}

/// Something a detector saw. `Started` comes first for each process, and nothing comes for it
/// after `Exited`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Detection {
    /// A program started.
    Started(ProcessStart),
    /// A program uses a graphics API.
    Graphics {
        /// The process.
        pid: u32,
        /// The API.
        api: GraphicsApi,
        /// How the detector knows.
        seen: GraphicsSeen,
    },
    /// CodeHUD's library in the program said hello and can draw.
    Attached {
        /// The process.
        pid: u32,
    },
    /// CodeHUD's library stopped drawing in the program and left, or unloaded.
    Detached {
        /// The process.
        pid: u32,
    },
    /// CodeHUD could not join the program.
    Refused {
        /// The process.
        pid: u32,
        /// Why.
        reason: NotInjectableReason,
    },
    /// A program exited.
    Exited {
        /// The process.
        pid: u32,
        /// How it ended.
        exit: Exit,
    },
}

/// A system's game detector.
pub trait GameDetector {
    /// What this system can do with running games.
    fn capabilities(&self) -> Capabilities;

    /// Where this system keeps the stores' files.
    fn store_folders(&self) -> StoreFolders;

    /// What it saw since the last call, oldest first.
    fn poll(&mut self) -> Vec<Detection>;

    /// Joins the program: loads or wakes CodeHUD's library in it. `Attached` or `Refused`
    /// follows.
    fn join(&mut self, pid: u32);

    /// Leaves the program: CodeHUD's library stops drawing and holding input at once, and
    /// unloads where that is safe. `Detached` follows.
    fn leave(&mut self, pid: u32);
}
