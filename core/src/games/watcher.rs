//! The game watcher: every running game, the policy decided for it, and whether CodeHUD is inside
//! it. Like the sessions registry it holds no threads, clocks or files of its own: the game
//! service feeds it what the detector saw and the time, and acts on each [`GameOutcome`].

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use codehud_shared::{
    Event, GameIdentity, GamePolicy, NotInjectableReason, Store, StoreRef, surface::GraphicsApi,
};

use super::{
    Choice, GameEntry, GameKey, GamesList,
    detect::{Capabilities, Exit, GraphicsSeen, ProcessStart},
    not_games::NotGames,
    paths::outermost_bundle,
    policy::{PolicyInput, game_policy},
    stores::StoreIndex,
};
use crate::{Error, Result};

/// Something the watcher asks the system to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GameAction {
    /// Join the game: load or wake CodeHUD's library in it.
    Join {
        /// The game's process.
        pid: u32,
    },
    /// Leave the game: CodeHUD's library stops drawing and holding input at once, and unloads
    /// where that is safe.
    Leave {
        /// The game's process.
        pid: u32,
    },
}

/// What one step changed, for the service to publish and act on.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct GameOutcome {
    /// Events for the interface, in order.
    pub events: Vec<Event>,
    /// What the system must do, in order.
    pub actions: Vec<GameAction>,
    /// Whether the games list changed and should be saved.
    pub games_changed: bool,
}

impl GameOutcome {
    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        self.events.is_empty() && self.actions.is_empty() && !self.games_changed
    }

    pub(super) fn merge(&mut self, other: Self) {
        self.events.extend(other.events);
        self.actions.extend(other.actions);
        self.games_changed |= other.games_changed;
    }
}

/// A starting program the watcher recognized as a game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recognized {
    /// Which game it is.
    pub identity: GameIdentity,
    /// The folder its store installed it in.
    pub store_folder: Option<PathBuf>,
}

/// A running game, as the watcher knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningGame {
    /// The game's process.
    pub pid: u32,
    /// Which game it is.
    pub identity: GameIdentity,
    /// Whether CodeHUD may draw inside it.
    pub policy: GamePolicy,
    /// Whether CodeHUD draws inside it now.
    pub inside: bool,
    /// The graphics API it presents with, or else the one it loaded.
    pub graphics: Option<GraphicsApi>,
}

/// Where CodeHUD's library stands in a running game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presence {
    /// Not in the game, or not drawing.
    Outside,
    /// Asked to join; no hello yet.
    Joining,
    /// In the game and drawing.
    Inside,
    /// Asked to leave: no longer drawing, still loaded.
    Leaving,
}

#[derive(Debug, Clone)]
struct Running {
    key: GameKey,
    identity: GameIdentity,
    anti_cheat: Vec<String>,
    barrier: Option<NotInjectableReason>,
    joinable: bool,
    graphics: Option<(GraphicsApi, GraphicsSeen)>,
    policy: GamePolicy,
    presence: Presence,
    announced: (GamePolicy, bool),
}

impl Running {
    fn inside(&self) -> bool {
        self.presence == Presence::Inside
    }

    /// Whether CodeHUD's library is loaded in the game, so a crash may be CodeHUD's.
    fn attached(&self) -> bool {
        matches!(self.presence, Presence::Inside | Presence::Leaving)
    }
}

/// Every running game and the games list, with the overlay policy applied to them.
#[derive(Debug, Clone)]
pub struct GameWatcher {
    games: GamesList,
    inside_games: bool,
    capabilities: Capabilities,
    not_games: NotGames,
    running: BTreeMap<u32, Running>,
}

impl GameWatcher {
    /// A watcher over `games`, with Show CodeHUD inside games set to `inside_games`, for a
    /// system that can do what `capabilities` say.
    pub fn new(
        games: GamesList,
        inside_games: bool,
        capabilities: Capabilities,
        not_games: NotGames,
    ) -> Self {
        Self {
            games,
            inside_games,
            capabilities,
            not_games,
            running: BTreeMap::new(),
        }
    }

    /// The games list, to save when an outcome says it changed.
    pub fn games(&self) -> &GamesList {
        &self.games
    }

    /// Whether Show CodeHUD inside games is on.
    pub fn inside_games(&self) -> bool {
        self.inside_games
    }

    /// Every running game, by process id.
    pub fn running(&self) -> Vec<RunningGame> {
        self.running
            .iter()
            .map(|(&pid, running)| RunningGame {
                pid,
                identity: running.identity.clone(),
                policy: running.policy.clone(),
                inside: running.inside(),
                graphics: running.graphics.map(|(api, _)| api),
            })
            .collect()
    }

    /// The policy a game in the list has now: a running game's own, else the one its last run
    /// and the user's choices give.
    pub fn policy_for(&self, key: &GameKey) -> Option<GamePolicy> {
        if let Some(running) = self.running.values().find(|running| running.key == *key) {
            return Some(running.policy.clone());
        }
        self.games.get(key).map(|entry| self.stored_policy(entry))
    }

    /// Which game a starting program is, or `None` for a program that is not a game: one on the
    /// not-a-game list or a Steam tool. A game is a program a store lists, one Steam started, one
    /// the system lists as a game, or one the games list already holds.
    pub fn recognize(&self, start: &ProcessStart, stores: &StoreIndex) -> Option<Recognized> {
        if self.not_games.program_for_file(&start.executable).is_some()
            || stores.is_tool(&start.executable)
        {
            return None;
        }
        let launched = start
            .steam_app
            .as_deref()
            .filter(|id| is_steam_app_id(id))
            .map(|id| StoreRef {
                store: Store::Steam,
                id: id.to_owned(),
            });
        let listed = stores
            .identify(&start.executable)
            .or_else(|| launched.as_ref().and_then(|store| stores.get(store)));
        let store = listed.map(|entry| entry.store.clone()).or(launched);
        if store.as_ref().is_some_and(|store| {
            store.store == Store::Steam && self.not_games.program_for_steam_app(&store.id).is_some()
        }) {
            return None;
        }
        let mut identity = GameIdentity {
            executable: start.executable.clone(),
            name: String::new(),
            store,
        };
        let known = self.games.get(&GameKey::of(&identity));
        if identity.store.is_none() && !start.system_game && known.is_none() {
            return None;
        }
        identity.name = listed
            .map(|entry| entry.name.clone())
            .filter(|name| !name.is_empty())
            .or_else(|| known.map(|entry| entry.identity.name.clone()))
            .unwrap_or_else(|| default_name(&start.executable));
        Some(Recognized {
            identity,
            store_folder: listed.map(|entry| entry.folder.clone()),
        })
    }

    /// A recognized game started, with the anti-cheat products found in it, at `now` (seconds
    /// since 1970).
    pub fn started(
        &mut self,
        start: ProcessStart,
        game: Recognized,
        anti_cheat: Vec<String>,
        now: u64,
    ) -> GameOutcome {
        let mut outcome = GameOutcome::default();
        if self.running.contains_key(&start.pid) {
            outcome.merge(self.exited(start.pid, Exit::Normal, now));
        }
        let key = GameKey::of(&game.identity);
        let mut entry =
            self.games.get(&key).cloned().unwrap_or_else(|| {
                GameEntry::new(game.identity.clone(), GamePolicy::Included, now)
            });
        entry.identity = game.identity.clone();
        entry.last_seen = now;
        entry.anti_cheat = anti_cheat.clone();
        let policy = game_policy(&PolicyInput {
            inside_games: self.inside_games,
            choice: entry.choice,
            crashed: entry.crashed,
            anti_cheat: &entry.anti_cheat,
            accepted: &entry.anti_cheat_accepted,
            barrier: start.barrier.as_ref(),
        });
        entry.policy = policy.clone();
        self.games.insert(entry);
        outcome.games_changed = true;
        outcome.events.push(Event::GameStarted {
            pid: start.pid,
            game: game.identity.clone(),
            policy: policy.clone(),
            inside: false,
        });
        let mut running = Running {
            key,
            identity: game.identity,
            anti_cheat,
            barrier: start.barrier,
            joinable: start.joinable,
            graphics: None,
            policy: policy.clone(),
            presence: Presence::Outside,
            announced: (policy, false),
        };
        if running.policy == GamePolicy::Included && running.joinable {
            running.presence = Presence::Joining;
            outcome.actions.push(GameAction::Join { pid: start.pid });
        }
        self.running.insert(start.pid, running);
        outcome
    }

    /// A running game uses `api`; what CodeHUD saw it present with outranks what it loaded.
    pub fn graphics(&mut self, pid: u32, api: GraphicsApi, seen: GraphicsSeen) {
        if let Some(running) = self.running.get_mut(&pid)
            && running.graphics.is_none_or(|(_, known)| seen >= known)
        {
            running.graphics = Some((api, seen));
        }
    }

    /// CodeHUD's library in a running game said hello. In a game it may not draw in, it is told
    /// to leave at once.
    pub fn attached(&mut self, pid: u32) -> GameOutcome {
        let mut outcome = GameOutcome::default();
        let Some(running) = self.running.get_mut(&pid) else {
            return outcome;
        };
        if running.policy == GamePolicy::Included {
            running.presence = Presence::Inside;
        } else {
            running.presence = Presence::Leaving;
            outcome.actions.push(GameAction::Leave { pid });
        }
        self.announce(pid, &mut outcome);
        outcome
    }

    /// CodeHUD's library left a running game. If the game was included again meanwhile, CodeHUD
    /// joins it again where the system allows.
    pub fn detached(&mut self, pid: u32) -> GameOutcome {
        let mut outcome = GameOutcome::default();
        let join_running = self.capabilities.join_running;
        let Some(running) = self.running.get_mut(&pid) else {
            return outcome;
        };
        running.presence = Presence::Outside;
        if running.policy == GamePolicy::Included && running.joinable && join_running {
            running.presence = Presence::Joining;
            outcome.actions.push(GameAction::Join { pid });
        }
        self.announce(pid, &mut outcome);
        outcome
    }

    /// CodeHUD could not join a running game. A refusal for a crash marks the game like a crash
    /// with CodeHUD inside; any other reason holds for this run only.
    pub fn refused(&mut self, pid: u32, reason: NotInjectableReason) -> GameOutcome {
        let mut outcome = GameOutcome::default();
        let Some(running) = self.running.get_mut(&pid) else {
            return outcome;
        };
        running.presence = Presence::Outside;
        if reason == NotInjectableReason::Crashed {
            let key = running.key.clone();
            if let Some(entry) = self.games.get_mut(&key) {
                entry.crashed = true;
            }
        } else {
            running.barrier = Some(reason);
        }
        outcome.merge(self.redecide(pid));
        outcome.games_changed = true;
        outcome
    }

    /// A running game exited at `now`. A crash while CodeHUD's library was in it keeps CodeHUD
    /// outside the game until the user includes it again.
    pub fn exited(&mut self, pid: u32, exit: Exit, now: u64) -> GameOutcome {
        let mut outcome = GameOutcome::default();
        let Some(running) = self.running.remove(&pid) else {
            return outcome;
        };
        let crashed = exit == Exit::Crashed && running.attached();
        let inside_games = self.inside_games;
        if let Some(entry) = self.games.get_mut(&running.key) {
            entry.last_seen = now;
            if crashed {
                entry.crashed = true;
                entry.policy = game_policy(&PolicyInput {
                    inside_games,
                    choice: entry.choice,
                    crashed: true,
                    anti_cheat: &entry.anti_cheat,
                    accepted: &entry.anti_cheat_accepted,
                    barrier: running.barrier.as_ref(),
                });
                if entry.policy != running.announced.0 {
                    outcome.events.push(Event::GamePolicyChanged {
                        pid,
                        policy: entry.policy.clone(),
                        inside: false,
                    });
                }
            }
            outcome.games_changed = true;
        }
        outcome.events.push(Event::GameEnded { pid });
        outcome
    }

    /// Turns Show CodeHUD inside games on or off, for every game.
    pub fn set_inside_games(&mut self, on: bool) -> GameOutcome {
        let mut outcome = GameOutcome::default();
        if self.inside_games == on {
            return outcome;
        }
        self.inside_games = on;
        outcome.merge(self.refresh_stored(|_| true));
        outcome.merge(self.redecide_all(|_| true));
        outcome
    }

    /// Excludes a game in the list: CodeHUD never touches it again, and leaves it now where the
    /// system can do so safely.
    ///
    /// # Errors
    /// Returns [`Error::UnknownGame`] when the list has no such game.
    pub fn exclude(&mut self, key: &GameKey) -> Result<GameOutcome> {
        let entry = self.games.get_mut(key).ok_or_else(|| unknown(key))?;
        entry.choice = Some(Choice::Exclude);
        Ok(self.changed_choice(key))
    }

    /// Includes a game in the list and clears its crash mark. A game with anti-cheat is included
    /// only when `accepted` holds every product found in it, as the user accepted them in the
    /// warning.
    ///
    /// # Errors
    /// Returns [`Error::UnknownGame`] when the list has no such game, and
    /// [`Error::AntiCheatNotAccepted`] with the products not in `accepted`.
    pub fn include(&mut self, key: &GameKey, accepted: &[String]) -> Result<GameOutcome> {
        let entry = self.games.get_mut(key).ok_or_else(|| unknown(key))?;
        let missing: Vec<String> = entry
            .anti_cheat
            .iter()
            .filter(|product| !accepted.contains(product))
            .cloned()
            .collect();
        if !missing.is_empty() {
            return Err(Error::AntiCheatNotAccepted { products: missing });
        }
        entry.choice = Some(Choice::Include);
        entry.crashed = false;
        entry.anti_cheat_accepted = entry.anti_cheat.clone();
        Ok(self.changed_choice(key))
    }

    fn changed_choice(&mut self, key: &GameKey) -> GameOutcome {
        let mut outcome = self.refresh_stored(|entry_key| entry_key == key);
        outcome.merge(self.redecide_all(|running_key| running_key == key));
        outcome.games_changed = true;
        outcome
    }

    /// Decides again the stored policy of every game in the list that `selected` picks and that
    /// is not running.
    fn refresh_stored(&mut self, selected: impl Fn(&GameKey) -> bool) -> GameOutcome {
        let mut outcome = GameOutcome::default();
        let keys: Vec<GameKey> = self
            .games
            .iter()
            .map(GameEntry::key)
            .filter(|key| selected(key))
            .filter(|key| !self.running.values().any(|running| running.key == *key))
            .collect();
        for key in keys {
            let Some(policy) = self.games.get(&key).map(|entry| self.stored_policy(entry)) else {
                continue;
            };
            if let Some(entry) = self.games.get_mut(&key)
                && entry.policy != policy
            {
                entry.policy = policy;
                outcome.games_changed = true;
            }
        }
        outcome
    }

    fn redecide_all(&mut self, selected: impl Fn(&GameKey) -> bool) -> GameOutcome {
        let mut outcome = GameOutcome::default();
        let pids: Vec<u32> = self
            .running
            .iter()
            .filter(|(_, running)| selected(&running.key))
            .map(|(&pid, _)| pid)
            .collect();
        for pid in pids {
            outcome.merge(self.redecide(pid));
        }
        outcome
    }

    /// Decides a running game's policy again, then joins or leaves it where the system can.
    fn redecide(&mut self, pid: u32) -> GameOutcome {
        let mut outcome = GameOutcome::default();
        let inside_games = self.inside_games;
        let capabilities = self.capabilities;
        let Some(running) = self.running.get_mut(&pid) else {
            return outcome;
        };
        let entry = self.games.get_mut(&running.key);
        let policy = game_policy(&PolicyInput {
            inside_games,
            choice: entry.as_ref().and_then(|entry| entry.choice),
            crashed: entry.as_ref().is_some_and(|entry| entry.crashed),
            anti_cheat: &running.anti_cheat,
            accepted: entry
                .as_ref()
                .map(|entry| entry.anti_cheat_accepted.as_slice())
                .unwrap_or_default(),
            barrier: running.barrier.as_ref(),
        });
        if let Some(entry) = entry
            && entry.policy != policy
        {
            entry.policy = policy.clone();
            outcome.games_changed = true;
        }
        let included = policy == GamePolicy::Included;
        running.policy = policy;
        match running.presence {
            Presence::Outside if included && running.joinable && capabilities.join_running => {
                running.presence = Presence::Joining;
                outcome.actions.push(GameAction::Join { pid });
            }
            Presence::Inside if !included && capabilities.leave_running => {
                running.presence = Presence::Leaving;
                outcome.actions.push(GameAction::Leave { pid });
            }
            _ => {}
        }
        self.announce(pid, &mut outcome);
        outcome
    }

    /// Adds a policy event when a running game's policy or presence differs from what the
    /// interface last heard.
    fn announce(&mut self, pid: u32, outcome: &mut GameOutcome) {
        let Some(running) = self.running.get_mut(&pid) else {
            return;
        };
        let now = (running.policy.clone(), running.inside());
        if now != running.announced {
            outcome.events.push(Event::GamePolicyChanged {
                pid,
                policy: now.0.clone(),
                inside: now.1,
            });
            running.announced = now;
        }
    }

    /// The policy of a game that is not running, from its last run and the user's choices. A
    /// barrier from its last run still counts, as it would at its next start.
    fn stored_policy(&self, entry: &GameEntry) -> GamePolicy {
        let barrier = match &entry.policy {
            GamePolicy::NotInjectable { reason } if *reason != NotInjectableReason::Crashed => {
                Some(reason)
            }
            _ => None,
        };
        game_policy(&PolicyInput {
            inside_games: self.inside_games,
            choice: entry.choice,
            crashed: entry.crashed,
            anti_cheat: &entry.anti_cheat,
            accepted: &entry.anti_cheat_accepted,
            barrier,
        })
    }
}

fn unknown(key: &GameKey) -> Error {
    Error::UnknownGame {
        key: key.to_string(),
    }
}

/// Whether `id` can be a Steam app id: a number above 0.
fn is_steam_app_id(id: &str) -> bool {
    !id.is_empty()
        && id.bytes().all(|byte| byte.is_ascii_digit())
        && id.bytes().any(|byte| byte != b'0')
}

/// The name of a game no store names: its app bundle's name on macOS, else its executable's,
/// without `.exe`.
fn default_name(executable: &Path) -> String {
    outermost_bundle(executable)
        .unwrap_or(executable)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use codehud_shared::ExcludedBy;

    use super::*;
    use crate::games::{paths::PathRule, stores::StoreEntry};

    const NOW: u64 = 1_798_500_000;
    const PID: u32 = 4242;
    const EAC: &str = "Easy Anti-Cheat";
    const BATTLEYE: &str = "BattlEye";
    const HADES_FOLDER: &str = "/Steam/steamapps/common/Hades";

    fn windows() -> Capabilities {
        Capabilities {
            join_running: true,
            leave_running: true,
        }
    }

    fn mac() -> Capabilities {
        Capabilities::default()
    }

    fn watcher(inside_games: bool, capabilities: Capabilities) -> GameWatcher {
        let not_games = NotGames::builtin().unwrap_or_else(|error| panic!("{error}"));
        GameWatcher::new(GamesList::default(), inside_games, capabilities, not_games)
    }

    fn names(products: &[&str]) -> Vec<String> {
        products.iter().map(|&product| product.to_owned()).collect()
    }

    fn hades() -> GameIdentity {
        GameIdentity {
            executable: PathBuf::from(HADES_FOLDER).join("Hades"),
            name: "Hades".to_owned(),
            store: Some(StoreRef {
                store: Store::Steam,
                id: "1145360".to_owned(),
            }),
        }
    }

    fn key() -> GameKey {
        GameKey::of(&hades())
    }

    fn start_of(executable: &str) -> ProcessStart {
        ProcessStart {
            pid: PID,
            executable: PathBuf::from(executable),
            steam_app: None,
            system_game: false,
            barrier: None,
            joinable: true,
            services: Vec::new(),
        }
    }

    fn start() -> ProcessStart {
        ProcessStart {
            executable: hades().executable,
            ..start_of("")
        }
    }

    fn recognized() -> Recognized {
        Recognized {
            identity: hades(),
            store_folder: Some(PathBuf::from(HADES_FOLDER)),
        }
    }

    fn launch(watcher: &mut GameWatcher, anti_cheat: &[&str]) -> GameOutcome {
        watcher.started(start(), recognized(), names(anti_cheat), NOW)
    }

    fn launch_with(watcher: &mut GameWatcher, start: ProcessStart) -> GameOutcome {
        watcher.started(start, recognized(), Vec::new(), NOW)
    }

    fn game_started(policy: GamePolicy) -> Event {
        Event::GameStarted {
            pid: PID,
            game: hades(),
            policy,
            inside: false,
        }
    }

    fn changed(policy: GamePolicy, inside: bool) -> Event {
        Event::GamePolicyChanged {
            pid: PID,
            policy,
            inside,
        }
    }

    fn join() -> Vec<GameAction> {
        vec![GameAction::Join { pid: PID }]
    }

    fn leave() -> Vec<GameAction> {
        vec![GameAction::Leave { pid: PID }]
    }

    fn opt_in_off() -> GamePolicy {
        GamePolicy::Excluded {
            by: ExcludedBy::OptInOff,
        }
    }

    fn excluded() -> GamePolicy {
        GamePolicy::Excluded {
            by: ExcludedBy::User,
        }
    }

    fn crashed() -> GamePolicy {
        GamePolicy::NotInjectable {
            reason: NotInjectableReason::Crashed,
        }
    }

    fn entry(watcher: &GameWatcher) -> &GameEntry {
        watcher.games().get(&key()).expect("the game is listed")
    }

    #[test]
    fn test_watcher_with_opt_in_off_starts_every_game_outside() {
        let mut watcher = watcher(false, windows());

        let outcome = launch(&mut watcher, &[]);

        assert_eq!(outcome.events, [game_started(opt_in_off())]);
        assert!(outcome.actions.is_empty());
        assert!(outcome.games_changed);
        assert_eq!(entry(&watcher).last_seen, NOW);
        assert_eq!(entry(&watcher).policy, opt_in_off());
    }

    #[test]
    fn test_watcher_joins_an_included_game_and_reports_it_inside_once_attached() {
        let mut watcher = watcher(true, windows());

        let started = launch(&mut watcher, &[]);
        let attached = watcher.attached(PID);

        assert_eq!(started.events, [game_started(GamePolicy::Included)]);
        assert_eq!(started.actions, join());
        assert_eq!(attached.events, [changed(GamePolicy::Included, true)]);
        assert!(watcher.running()[0].inside);
    }

    #[test]
    fn test_watcher_never_touches_an_excluded_game() {
        let mut watcher = watcher(true, windows());
        launch(&mut watcher, &[]);
        watcher.exited(PID, Exit::Normal, NOW);
        watcher.exclude(&key()).expect("the game is listed");

        let started = launch(&mut watcher, &[]);
        let attached = watcher.attached(PID);

        assert_eq!(started.events, [game_started(excluded())]);
        assert!(started.actions.is_empty());
        assert_eq!(attached.actions, leave());
        assert!(attached.events.is_empty());
        assert!(!watcher.running()[0].inside);
    }

    #[test]
    fn test_watcher_keeps_an_anti_cheat_game_outside_until_the_warning_is_accepted() {
        let mut watcher = watcher(true, windows());

        let started = launch(&mut watcher, &[EAC]);
        let refused = watcher.include(&key(), &[]);
        let included = watcher.include(&key(), &names(&[EAC])).expect("accepted");

        assert_eq!(
            started.events,
            [game_started(GamePolicy::AntiCheat {
                products: names(&[EAC])
            })]
        );
        assert!(started.actions.is_empty());
        assert!(matches!(
            refused,
            Err(Error::AntiCheatNotAccepted { products }) if products == names(&[EAC])
        ));
        assert_eq!(included.events, [changed(GamePolicy::Included, false)]);
        assert_eq!(included.actions, join());
        assert_eq!(entry(&watcher).anti_cheat_accepted, names(&[EAC]));
    }

    #[test]
    fn test_watcher_brings_the_warning_back_for_a_new_anti_cheat_product() {
        let mut watcher = watcher(true, windows());
        launch(&mut watcher, &[EAC]);
        watcher.include(&key(), &names(&[EAC])).expect("accepted");
        watcher.exited(PID, Exit::Normal, NOW);

        let started = launch(&mut watcher, &[EAC, BATTLEYE]);

        assert_eq!(
            started.events,
            [game_started(GamePolicy::AntiCheat {
                products: names(&[EAC, BATTLEYE])
            })]
        );
        assert!(started.actions.is_empty());
    }

    #[test]
    fn test_watcher_auto_excludes_a_game_that_crashes_with_codehud_inside() {
        let mut watcher = watcher(true, windows());
        launch(&mut watcher, &[]);
        watcher.attached(PID);

        let ended = watcher.exited(PID, Exit::Crashed, NOW + 60);
        let relaunched = launch(&mut watcher, &[]);

        assert_eq!(
            ended.events,
            [changed(crashed(), false), Event::GameEnded { pid: PID }]
        );
        assert!(ended.games_changed);
        assert_eq!(relaunched.events, [game_started(crashed())]);
        assert!(relaunched.actions.is_empty());
        assert!(entry(&watcher).crashed);
        assert_eq!(watcher.policy_for(&key()), Some(crashed()));
    }

    #[test]
    fn test_watcher_including_a_crashed_game_again_tries_once_more() {
        let mut watcher = watcher(true, windows());
        launch(&mut watcher, &[]);
        watcher.attached(PID);
        watcher.exited(PID, Exit::Crashed, NOW);
        launch(&mut watcher, &[]);

        let included = watcher.include(&key(), &[]).expect("included");
        watcher.exited(PID, Exit::Normal, NOW);
        let relaunched = launch(&mut watcher, &[]);

        assert_eq!(included.events, [changed(GamePolicy::Included, false)]);
        assert_eq!(included.actions, join());
        assert!(!entry(&watcher).crashed);
        assert_eq!(relaunched.events, [game_started(GamePolicy::Included)]);
        assert_eq!(relaunched.actions, join());
    }

    #[test]
    fn test_watcher_ignores_crashes_before_joining_and_normal_exits() {
        let mut watcher = watcher(true, windows());
        launch(&mut watcher, &[]);

        let before_joining = watcher.exited(PID, Exit::Crashed, NOW);
        launch(&mut watcher, &[]);
        watcher.attached(PID);
        let quit = watcher.exited(PID, Exit::Normal, NOW);

        assert_eq!(before_joining.events, [Event::GameEnded { pid: PID }]);
        assert_eq!(quit.events, [Event::GameEnded { pid: PID }]);
        assert!(!entry(&watcher).crashed);
        assert_eq!(watcher.policy_for(&key()), Some(GamePolicy::Included));
    }

    #[test]
    fn test_watcher_marks_a_refused_game_not_injectable_for_that_run_only() {
        let mut watcher = watcher(true, windows());
        launch(&mut watcher, &[]);

        let refused = watcher.refused(PID, NotInjectableReason::Admin);
        watcher.exited(PID, Exit::Normal, NOW);
        let relaunched = launch(&mut watcher, &[]);

        assert_eq!(
            refused.events,
            [changed(
                GamePolicy::NotInjectable {
                    reason: NotInjectableReason::Admin
                },
                false
            )]
        );
        assert!(!entry(&watcher).crashed);
        assert_eq!(relaunched.actions, join());
    }

    #[test]
    fn test_watcher_counts_a_refusal_for_a_crash_as_a_crash() {
        let mut watcher = watcher(true, windows());
        launch(&mut watcher, &[]);

        let refused = watcher.refused(PID, NotInjectableReason::Crashed);

        assert_eq!(refused.events, [changed(crashed(), false)]);
        assert!(entry(&watcher).crashed);
    }

    #[test]
    fn test_watcher_leaves_a_game_it_cannot_join_alone() {
        let mut watcher = watcher(true, windows());
        let hardened = ProcessStart {
            barrier: Some(NotInjectableReason::Hardened),
            ..start()
        };

        let outcome = launch_with(&mut watcher, hardened);

        assert_eq!(
            outcome.events,
            [game_started(GamePolicy::NotInjectable {
                reason: NotInjectableReason::Hardened
            })]
        );
        assert!(outcome.actions.is_empty());
    }

    #[test]
    fn test_watcher_does_not_join_a_game_started_without_codehud() {
        let mut watcher = watcher(true, mac());
        let without_wrapper = ProcessStart {
            joinable: false,
            ..start()
        };

        let outcome = launch_with(&mut watcher, without_wrapper);

        assert_eq!(outcome.events, [game_started(GamePolicy::Included)]);
        assert!(outcome.actions.is_empty());
    }

    #[test]
    fn test_watcher_turning_opt_in_off_leaves_running_games_where_it_can() {
        let mut leaves = watcher(true, windows());
        let mut stays = watcher(true, mac());
        for watcher in [&mut leaves, &mut stays] {
            launch(watcher, &[]);
            watcher.attached(PID);
        }

        let left = leaves.set_inside_games(false);
        let detached = leaves.detached(PID);
        let stayed = stays.set_inside_games(false);

        assert_eq!(left.actions, leave());
        assert_eq!(left.events, [changed(opt_in_off(), false)]);
        assert!(detached.is_empty());
        assert!(stayed.actions.is_empty());
        assert_eq!(stayed.events, [changed(opt_in_off(), true)]);
    }

    #[test]
    fn test_watcher_turning_opt_in_on_joins_running_games_where_it_can() {
        let mut joins = watcher(false, windows());
        let mut waits = watcher(false, mac());
        for watcher in [&mut joins, &mut waits] {
            launch(watcher, &[]);
        }

        let joined = joins.set_inside_games(true);
        let attached = joins.attached(PID);
        let waited = waits.set_inside_games(true);

        assert_eq!(joined.actions, join());
        assert_eq!(joined.events, [changed(GamePolicy::Included, false)]);
        assert_eq!(attached.events, [changed(GamePolicy::Included, true)]);
        assert!(waited.actions.is_empty());
        assert_eq!(waited.events, [changed(GamePolicy::Included, false)]);
    }

    #[test]
    fn test_watcher_excluding_a_running_game_leaves_it() {
        let mut watcher = watcher(true, windows());
        launch(&mut watcher, &[]);
        watcher.attached(PID);

        let outcome = watcher.exclude(&key()).expect("the game is listed");

        assert_eq!(outcome.actions, leave());
        assert_eq!(outcome.events, [changed(excluded(), false)]);
        assert_eq!(entry(&watcher).choice, Some(Choice::Exclude));
        assert_eq!(entry(&watcher).policy, excluded());
    }

    #[test]
    fn test_watcher_excluding_while_joining_leaves_once_attached() {
        let mut watcher = watcher(true, windows());
        launch(&mut watcher, &[]);

        let excluded_now = watcher.exclude(&key()).expect("the game is listed");
        let attached = watcher.attached(PID);

        assert!(excluded_now.actions.is_empty());
        assert_eq!(excluded_now.events, [changed(excluded(), false)]);
        assert_eq!(attached.actions, leave());
        assert!(attached.events.is_empty());
    }

    #[test]
    fn test_watcher_joins_again_once_a_game_included_while_leaving_is_left() {
        let mut watcher = watcher(true, windows());
        launch(&mut watcher, &[]);
        watcher.attached(PID);
        watcher.exclude(&key()).expect("the game is listed");

        let included = watcher.include(&key(), &[]).expect("included");
        let detached = watcher.detached(PID);

        assert!(included.actions.is_empty());
        assert_eq!(included.events, [changed(GamePolicy::Included, false)]);
        assert_eq!(detached.actions, join());
    }

    #[test]
    fn test_watcher_refuses_choices_for_games_it_does_not_list() {
        let mut watcher = watcher(true, windows());

        assert!(matches!(
            watcher.exclude(&key()),
            Err(Error::UnknownGame { key }) if key == "steam:1145360"
        ));
        assert!(matches!(
            watcher.include(&key(), &[]),
            Err(Error::UnknownGame { .. })
        ));
    }

    #[test]
    fn test_watcher_policy_of_a_game_not_running_follows_opt_in_and_choices() {
        let mut watcher = watcher(true, windows());
        launch(&mut watcher, &[EAC]);
        watcher.exited(PID, Exit::Normal, NOW);

        let off = watcher.set_inside_games(false);
        let while_off = watcher.policy_for(&key());
        watcher.set_inside_games(true);
        let while_on = watcher.policy_for(&key());
        watcher.include(&key(), &names(&[EAC])).expect("accepted");

        assert!(off.games_changed);
        assert!(off.events.is_empty());
        assert_eq!(while_off, Some(opt_in_off()));
        assert_eq!(entry(&watcher).policy, GamePolicy::Included);
        assert_eq!(
            while_on,
            Some(GamePolicy::AntiCheat {
                products: names(&[EAC])
            })
        );
    }

    #[test]
    fn test_watcher_prefers_the_api_a_game_presents_with_over_what_it_loaded() {
        let mut watcher = watcher(true, windows());
        launch(&mut watcher, &[]);

        watcher.graphics(PID, GraphicsApi::OpenGl, GraphicsSeen::Loaded);
        watcher.graphics(PID, GraphicsApi::Direct3D12, GraphicsSeen::Presenting);
        watcher.graphics(PID, GraphicsApi::Vulkan, GraphicsSeen::Loaded);

        assert_eq!(watcher.running()[0].graphics, Some(GraphicsApi::Direct3D12));
    }

    fn stores() -> StoreIndex {
        let entry = |id: &str, name: &str, folder: &str| StoreEntry {
            store: StoreRef {
                store: Store::Steam,
                id: id.to_owned(),
            },
            name: name.to_owned(),
            folder: PathBuf::from(folder),
        };
        StoreIndex::new(
            vec![
                entry("1145360", "Hades", HADES_FOLDER),
                entry(
                    "228980",
                    "Steamworks Common Redistributables",
                    "/Steam/steamapps/common/Steamworks Shared",
                ),
            ],
            PathRule::NATIVE,
        )
    }

    #[test]
    fn test_recognize_names_a_store_game_from_its_store() {
        let watcher = watcher(true, windows());

        let found = watcher.recognize(&start(), &stores());

        assert_eq!(found, Some(recognized()));
    }

    #[test]
    fn test_recognize_skips_programs_that_are_never_games() {
        let watcher = watcher(true, windows());
        let helper = start_of("/Steam/steamapps/common/Hades/steamwebhelper.exe");
        let redistributable =
            start_of("/Steam/steamapps/common/Steamworks Shared/_CommonRedist/setup.exe");

        assert_eq!(watcher.recognize(&helper, &stores()), None);
        assert_eq!(watcher.recognize(&redistributable, &stores()), None);
    }

    #[test]
    fn test_recognize_needs_a_store_a_steam_launch_the_system_or_the_list() {
        let mut watcher = watcher(true, windows());
        let plain = start_of("/Games/Hex/hex");
        let name = |start: &ProcessStart, watcher: &GameWatcher| {
            watcher
                .recognize(start, &stores())
                .map(|found| (found.identity.name, found.identity.store))
        };
        let steam = |id: &str| ProcessStart {
            steam_app: Some(id.to_owned()),
            ..plain.clone()
        };

        assert_eq!(name(&plain, &watcher), None);
        assert_eq!(name(&steam("0"), &watcher), None);
        assert_eq!(
            name(
                &ProcessStart {
                    system_game: true,
                    ..plain.clone()
                },
                &watcher
            ),
            Some(("hex".to_owned(), None))
        );
        assert_eq!(
            name(&steam("1145360"), &watcher),
            Some((
                "Hades".to_owned(),
                Some(hades().store.expect("has a store"))
            ))
        );
        watcher.games.insert(GameEntry::new(
            GameIdentity {
                executable: plain.executable.clone(),
                name: "Super Hexagon".to_owned(),
                store: None,
            },
            GamePolicy::Included,
            NOW,
        ));
        assert_eq!(
            name(&plain, &watcher),
            Some(("Super Hexagon".to_owned(), None))
        );
    }

    #[test]
    fn test_recognize_names_a_mac_game_by_its_app_bundle() {
        let watcher = watcher(true, mac());
        let start = ProcessStart {
            system_game: true,
            ..start_of("/Applications/Super Hexagon.app/Contents/MacOS/SuperHexagon")
        };

        let found = watcher.recognize(&start, &stores());

        assert_eq!(
            found.map(|found| found.identity.name),
            Some("Super Hexagon".to_owned())
        );
    }
}
