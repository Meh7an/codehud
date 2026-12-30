use std::{cell::RefCell, collections::HashSet, env, mem, path::PathBuf, ptr::NonNull, rc::Rc};

use block2::RcBlock;
use codehud_core::{Capabilities, Detection, Exit, GameDetector, ProcessStart, StoreFolders};
use objc2::{
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{
    NSRunningApplication, NSWorkspace, NSWorkspaceApplicationKey,
    NSWorkspaceDidLaunchApplicationNotification, NSWorkspaceDidTerminateApplicationNotification,
};
use objc2_foundation::{NSNotification, NSOperationQueue};

type Observer = Retained<ProtocolObject<dyn NSObjectProtocol>>;

const STEAM: &str = "Library/Application Support/Steam";
const EPIC_MANIFESTS: &str = "Library/Application Support/Epic/EpicGamesLauncher/Data/Manifests";

/// What the detector has seen and not yet given out.
#[derive(Debug, Default)]
struct Seen {
    detections: Vec<Detection>,
    started: HashSet<u32>,
}

impl Seen {
    fn launched(&mut self, app: &NSRunningApplication) -> bool {
        let Some(start) = start_of(app) else {
            return false;
        };
        if !self.started.insert(start.pid) {
            return false;
        }
        self.detections.push(Detection::Started(start));
        true
    }

    fn terminated(&mut self, app: &NSRunningApplication) -> bool {
        let Ok(pid) = u32::try_from(app.processIdentifier()) else {
            return false;
        };
        if !self.started.remove(&pid) {
            return false;
        }
        self.detections.push(Detection::Exited {
            pid,
            exit: Exit::Normal,
        });
        true
    }
}

/// macOS's game detector until the in-game HUD (M7.4): NSWorkspace reports every app that
/// starts and quits, and the game service recognizes the games among them from the stores and
/// the games list. CodeHUD's library is loaded only through the launch wrapper, which M7.4
/// brings, so no game is joinable yet, and every game gets the corner window as its backup.
pub(crate) struct MacGames {
    seen: Rc<RefCell<Seen>>,
    _observers: Vec<Observer>,
}

impl MacGames {
    /// Starts with every app already running and watches for more; `changed` runs on the main
    /// queue whenever there is something to poll.
    pub(crate) fn start(changed: impl Fn() + 'static) -> Self {
        let seen = Rc::new(RefCell::new(Seen::default()));
        let changed = Rc::new(changed);
        let workspace = NSWorkspace::sharedWorkspace();
        for app in &workspace.runningApplications() {
            seen.borrow_mut().launched(&app);
        }
        let on_launch = {
            let (seen, changed) = (Rc::clone(&seen), Rc::clone(&changed));
            RcBlock::new(move |note: NonNull<NSNotification>| {
                if let Some(app) = app_of(note)
                    && seen.borrow_mut().launched(&app)
                {
                    changed();
                }
            })
        };
        let on_terminate = {
            let (seen, changed) = (Rc::clone(&seen), Rc::clone(&changed));
            RcBlock::new(move |note: NonNull<NSNotification>| {
                if let Some(app) = app_of(note)
                    && seen.borrow_mut().terminated(&app)
                {
                    changed();
                }
            })
        };
        let center = workspace.notificationCenter();
        let queue = NSOperationQueue::mainQueue();
        // SAFETY: the names are AppKit's constants, the blocks take the notification they are
        // given, and the observers live as long as the detector, which lives as long as the app.
        let observers = unsafe {
            vec![
                center.addObserverForName_object_queue_usingBlock(
                    Some(NSWorkspaceDidLaunchApplicationNotification),
                    None,
                    Some(&queue),
                    &on_launch,
                ),
                center.addObserverForName_object_queue_usingBlock(
                    Some(NSWorkspaceDidTerminateApplicationNotification),
                    None,
                    Some(&queue),
                    &on_terminate,
                ),
            ]
        };
        Self {
            seen,
            _observers: observers,
        }
    }
}

impl GameDetector for MacGames {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    fn store_folders(&self) -> StoreFolders {
        let home = env::home_dir().unwrap_or_default();
        StoreFolders {
            steam: vec![home.join(STEAM)],
            epic_manifests: vec![home.join(EPIC_MANIFESTS)],
        }
    }

    fn poll(&mut self) -> Vec<Detection> {
        mem::take(&mut self.seen.borrow_mut().detections)
    }

    fn join(&mut self, _pid: u32) {}

    fn leave(&mut self, _pid: u32) {}
}

fn app_of(note: NonNull<NSNotification>) -> Option<Retained<NSRunningApplication>> {
    // SAFETY: NSWorkspace passes a live notification whose user info names the app.
    let note = unsafe { note.as_ref() };
    let info = note.userInfo()?;
    // SAFETY: NSWorkspaceApplicationKey is AppKit's constant.
    let app = info.objectForKey(unsafe { NSWorkspaceApplicationKey })?;
    app.downcast::<NSRunningApplication>().ok()
}

fn start_of(app: &NSRunningApplication) -> Option<ProcessStart> {
    let pid = u32::try_from(app.processIdentifier()).ok()?;
    let executable = app.executableURL()?.path()?.to_string();
    Some(ProcessStart {
        pid,
        executable: PathBuf::from(executable),
        steam_app: None,
        system_game: false,
        barrier: None,
        joinable: false,
        services: Vec::new(),
    })
}
