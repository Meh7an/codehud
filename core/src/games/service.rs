//! The game service: drives a system's [`GameDetector`] through the [`GameWatcher`], reading the
//! stores' files and searching each game's folder for anti-cheat on the way, and passes the
//! watcher's joins and leaves back to the detector.

use std::time::{SystemTime, UNIX_EPOCH};

use super::{
    GameKey, GamesList,
    detect::{Detection, GameDetector, ProcessStart},
    not_games::NotGames,
    paths::{PathRule, game_folder},
    stores::{StoreFolders, StoreIndex},
    watcher::{GameAction, GameOutcome, GameWatcher},
};
use crate::{Result, anti_cheat::AntiCheatList};

/// Game detection and the overlay policy, over one system's detector.
#[derive(Debug)]
pub struct GameService<D> {
    detector: D,
    watcher: GameWatcher,
    anti_cheat: AntiCheatList,
    folders: StoreFolders,
    stores: StoreIndex,
}

impl<D: GameDetector> GameService<D> {
    /// A service over `detector` and `games`, with Show CodeHUD inside games set to
    /// `inside_games`, using the built-in anti-cheat and not-a-game lists.
    ///
    /// # Errors
    /// Returns [`crate::Error::AntiCheatList`] or [`crate::Error::NotGamesList`] if a built-in
    /// list is not valid, which their tests rule out.
    pub fn new(detector: D, games: GamesList, inside_games: bool) -> Result<Self> {
        let folders = detector.store_folders();
        let watcher = GameWatcher::new(
            games,
            inside_games,
            detector.capabilities(),
            NotGames::builtin()?,
        );
        Ok(Self {
            stores: StoreIndex::load(&folders, PathRule::NATIVE),
            anti_cheat: AntiCheatList::builtin()?,
            detector,
            watcher,
            folders,
        })
    }

    /// The watcher, for the games list and the running games.
    pub fn watcher(&self) -> &GameWatcher {
        &self.watcher
    }

    /// The detector.
    pub fn detector(&self) -> &D {
        &self.detector
    }

    /// The detector, to change.
    pub fn detector_mut(&mut self) -> &mut D {
        &mut self.detector
    }

    /// Applies everything the detector saw since the last call, at `now`.
    pub fn pump(&mut self, now: SystemTime) -> GameOutcome {
        let now = unix_seconds(now);
        let mut outcome = GameOutcome::default();
        for detection in self.detector.poll() {
            let step = match detection {
                Detection::Started(start) => self.start(start, now),
                Detection::Graphics { pid, api, seen } => {
                    self.watcher.graphics(pid, api, seen);
                    GameOutcome::default()
                }
                Detection::Attached { pid } => self.watcher.attached(pid),
                Detection::Detached { pid } => self.watcher.detached(pid),
                Detection::Refused { pid, reason } => self.watcher.refused(pid, reason),
                Detection::Exited { pid, exit } => self.watcher.exited(pid, exit, now),
            };
            outcome.merge(self.act(step));
        }
        outcome
    }

    /// Turns Show CodeHUD inside games on or off.
    pub fn set_inside_games(&mut self, on: bool) -> GameOutcome {
        let outcome = self.watcher.set_inside_games(on);
        self.act(outcome)
    }

    /// Excludes a game in the list.
    ///
    /// # Errors
    /// See [`GameWatcher::exclude`].
    pub fn exclude(&mut self, key: &GameKey) -> Result<GameOutcome> {
        let outcome = self.watcher.exclude(key)?;
        Ok(self.act(outcome))
    }

    /// Includes a game in the list, with the anti-cheat products the user accepted.
    ///
    /// # Errors
    /// See [`GameWatcher::include`].
    pub fn include(&mut self, key: &GameKey, accepted: &[String]) -> Result<GameOutcome> {
        let outcome = self.watcher.include(key, accepted)?;
        Ok(self.act(outcome))
    }

    /// Recognizes a starting program, reading the stores' files again when it lies in a Steam
    /// library no manifest names yet, as a game installed since does.
    fn start(&mut self, start: ProcessStart, now: u64) -> GameOutcome {
        let mut game = self.watcher.recognize(&start, &self.stores);
        if game.as_ref().is_none_or(|game| game.store_folder.is_none())
            && self.stores.identify(&start.executable).is_none()
            && !self.stores.is_tool(&start.executable)
            && self.stores.in_library(&start.executable)
        {
            self.stores = StoreIndex::load(&self.folders, PathRule::NATIVE);
            game = self.watcher.recognize(&start, &self.stores);
        }
        let Some(game) = game else {
            return GameOutcome::default();
        };
        let folder = game_folder(&start.executable, game.store_folder.as_deref());
        let anti_cheat = self.anti_cheat.find(folder.as_deref(), &start.services);
        self.watcher.started(start, game, anti_cheat, now)
    }

    fn act(&mut self, outcome: GameOutcome) -> GameOutcome {
        for action in &outcome.actions {
            match *action {
                GameAction::Join { pid } => self.detector.join(pid),
                GameAction::Leave { pid } => self.detector.leave(pid),
            }
        }
        outcome
    }
}

fn unix_seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
        time::Duration,
    };

    use codehud_shared::{Event, GamePolicy, NotInjectableReason};

    use super::*;
    use crate::{
        games::detect::{Capabilities, Exit},
        test_support::TempDir,
    };

    const PID: u32 = 900;

    /// A detector that reports what the test queued and records what the service asked of it.
    #[derive(Debug, Default)]
    struct FakeDetector {
        capabilities: Capabilities,
        folders: StoreFolders,
        queued: Vec<Detection>,
        joined: Vec<u32>,
        left: Vec<u32>,
    }

    impl GameDetector for FakeDetector {
        fn capabilities(&self) -> Capabilities {
            self.capabilities
        }

        fn store_folders(&self) -> StoreFolders {
            self.folders.clone()
        }

        fn poll(&mut self) -> Vec<Detection> {
            std::mem::take(&mut self.queued)
        }

        fn join(&mut self, pid: u32) {
            self.joined.push(pid);
        }

        fn leave(&mut self, pid: u32) {
            self.left.push(pid);
        }
    }

    /// A Steam folder of the test's own, with games installed through [`Library::install`].
    struct Library {
        dir: TempDir,
    }

    impl Library {
        fn new() -> Self {
            let dir = TempDir::new();
            fs::create_dir_all(dir.path().join("steamapps").join("common")).expect("creates");
            Self { dir }
        }

        fn folders(&self) -> StoreFolders {
            StoreFolders {
                steam: vec![self.dir.path().to_path_buf()],
                epic_manifests: Vec::new(),
            }
        }

        fn install(&self, id: &str, name: &str) -> PathBuf {
            let apps = self.dir.path().join("steamapps");
            let manifest = format!(
                "\"AppState\" {{ \"appid\" \"{id}\" \"name\" \"{name}\" \"installdir\" \
                 \"{name}\" }}"
            );
            fs::write(apps.join(format!("appmanifest_{id}.acf")), manifest).expect("writes");
            let folder = apps.join("common").join(name);
            fs::create_dir_all(&folder).expect("creates");
            folder
        }
    }

    fn service(library: &Library) -> GameService<FakeDetector> {
        let detector = FakeDetector {
            capabilities: Capabilities {
                join_running: true,
                leave_running: true,
            },
            folders: library.folders(),
            ..FakeDetector::default()
        };
        GameService::new(detector, GamesList::default(), true)
            .unwrap_or_else(|error| panic!("{error}"))
    }

    fn started(executable: &Path) -> Detection {
        Detection::Started(ProcessStart {
            pid: PID,
            executable: executable.to_path_buf(),
            steam_app: None,
            system_game: false,
            barrier: None,
            joinable: true,
            services: Vec::new(),
        })
    }

    fn pump(service: &mut GameService<FakeDetector>, detections: Vec<Detection>) -> GameOutcome {
        service.detector_mut().queued = detections;
        service.pump(UNIX_EPOCH + Duration::from_secs(1_798_500_000))
    }

    fn policy_of(outcome: &GameOutcome) -> Option<&GamePolicy> {
        outcome.events.iter().find_map(|event| match event {
            Event::GameStarted { policy, .. } => Some(policy),
            _ => None,
        })
    }

    #[test]
    fn test_service_joins_a_store_game_and_reports_it_inside() {
        let library = Library::new();
        let game = library.install("1145360", "Hades").join("Hades.exe");
        let mut service = service(&library);

        let first = pump(&mut service, vec![started(&game)]);
        let second = pump(&mut service, vec![Detection::Attached { pid: PID }]);

        assert_eq!(policy_of(&first), Some(&GamePolicy::Included));
        assert_eq!(service.detector().joined, [PID]);
        assert_eq!(
            second.events,
            [Event::GamePolicyChanged {
                pid: PID,
                policy: GamePolicy::Included,
                inside: true,
            }]
        );
        let running = service.watcher().running();
        assert_eq!(running[0].identity.name, "Hades");
        assert_eq!(service.watcher().games().iter().count(), 1);
        assert_eq!(
            service
                .watcher()
                .games()
                .iter()
                .next()
                .map(|entry| entry.last_seen),
            Some(1_798_500_000)
        );
    }

    #[test]
    fn test_service_keeps_a_game_with_anti_cheat_files_outside() {
        let library = Library::new();
        let folder = library.install("252950", "rocketleague");
        let engine = folder.join("Binaries").join("Win64");
        fs::create_dir_all(engine.join("EasyAntiCheat")).expect("creates");
        let mut service = service(&library);

        let outcome = pump(
            &mut service,
            vec![started(&engine.join("RocketLeague.exe"))],
        );

        assert_eq!(
            policy_of(&outcome),
            Some(&GamePolicy::AntiCheat {
                products: vec!["Easy Anti-Cheat".to_owned()]
            })
        );
        assert!(service.detector().joined.is_empty());
    }

    #[test]
    fn test_service_reads_the_stores_again_for_a_game_installed_since() {
        let library = Library::new();
        let mut service = service(&library);
        let game = library.install("1145360", "Hades").join("Hades.exe");

        let outcome = pump(&mut service, vec![started(&game)]);

        assert_eq!(policy_of(&outcome), Some(&GamePolicy::Included));
        assert_eq!(service.watcher().running()[0].identity.name, "Hades");
    }

    #[test]
    fn test_service_ignores_programs_that_are_not_games() {
        let library = Library::new();
        let mut service = service(&library);
        let elsewhere = library.dir.path().join("Tools").join("editor.exe");

        let outcome = pump(&mut service, vec![started(&elsewhere)]);

        assert!(outcome.is_empty());
        assert!(service.watcher().running().is_empty());
    }

    #[test]
    fn test_service_auto_excludes_a_game_that_crashed_with_codehud_inside() {
        let library = Library::new();
        let game = library.install("1145360", "Hades").join("Hades.exe");
        let mut service = service(&library);
        pump(
            &mut service,
            vec![started(&game), Detection::Attached { pid: PID }],
        );

        let ended = pump(
            &mut service,
            vec![Detection::Exited {
                pid: PID,
                exit: Exit::Crashed,
            }],
        );
        let relaunched = pump(&mut service, vec![started(&game)]);

        let crashed = GamePolicy::NotInjectable {
            reason: NotInjectableReason::Crashed,
        };
        assert!(ended.games_changed);
        assert_eq!(ended.events.last(), Some(&Event::GameEnded { pid: PID }));
        assert_eq!(policy_of(&relaunched), Some(&crashed));
        assert_eq!(service.detector().joined, [PID]);
    }

    #[test]
    fn test_service_passes_leaves_to_the_detector() {
        let library = Library::new();
        let game = library.install("1145360", "Hades").join("Hades.exe");
        let mut service = service(&library);
        pump(
            &mut service,
            vec![started(&game), Detection::Attached { pid: PID }],
        );

        let outcome = service.set_inside_games(false);

        assert_eq!(outcome.actions, [GameAction::Leave { pid: PID }]);
        assert_eq!(service.detector().left, [PID]);
    }
}
