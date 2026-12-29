use std::collections::HashMap;

use codehud_shared::Event;

/// What the corner window does about the app in front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Presence {
    /// Over work apps: the window shows.
    Shown,
    /// A game CodeHUD draws inside is in front: the window steps aside for the in-game HUD.
    SteppedAside,
    /// A game CodeHUD stays out of is in front: the window shows over it as the backup (D046,
    /// D052).
    Backup,
}

impl Presence {
    /// Whether the window is on screen.
    pub fn is_shown(self) -> bool {
        self != Self::SteppedAside
    }
}

/// The running games and whether CodeHUD draws inside each, kept from the game events, to tell
/// the corner window's [`Presence`] for the process in front.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameFront {
    inside: HashMap<u32, bool>,
}

impl GameFront {
    /// An empty tracker: no game is running.
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes in `event`; returns whether it changed what the tracker knows. Events about
    /// anything but games change nothing.
    pub fn apply(&mut self, event: &Event) -> bool {
        match event {
            Event::GameStarted { pid, inside, .. }
            | Event::GamePolicyChanged { pid, inside, .. } => {
                self.inside.insert(*pid, *inside) != Some(*inside)
            }
            Event::GameEnded { pid } => self.inside.remove(pid).is_some(),
            _ => false,
        }
    }

    /// The presence while the process `front` is in front; `None` when no app is.
    pub fn presence(&self, front: Option<u32>) -> Presence {
        match front.and_then(|pid| self.inside.get(&pid)) {
            Some(true) => Presence::SteppedAside,
            Some(false) => Presence::Backup,
            None => Presence::Shown,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use codehud_shared::{GameIdentity, GamePolicy, SessionId};

    use super::*;

    fn started(pid: u32, inside: bool) -> Event {
        Event::GameStarted {
            pid,
            game: GameIdentity {
                executable: PathBuf::from("/Games/Hades/Hades"),
                name: "Hades".to_owned(),
                store: None,
            },
            policy: GamePolicy::Included,
            inside,
        }
    }

    #[test]
    fn test_presence_without_games_is_shown() {
        let front = GameFront::new();

        assert_eq!(front.presence(Some(10)), Presence::Shown);
        assert_eq!(front.presence(None), Presence::Shown);
    }

    #[test]
    fn test_presence_steps_aside_only_while_a_game_drawn_inside_is_in_front() {
        let mut front = GameFront::new();

        assert!(front.apply(&started(77, true)));

        assert_eq!(front.presence(Some(77)), Presence::SteppedAside);
        assert_eq!(front.presence(Some(12)), Presence::Shown);
        assert!(!front.presence(Some(77)).is_shown());
    }

    #[test]
    fn test_presence_is_backup_while_a_game_outside_is_in_front() {
        let mut front = GameFront::new();

        front.apply(&started(77, false));

        assert_eq!(front.presence(Some(77)), Presence::Backup);
        assert!(front.presence(Some(77)).is_shown());
    }

    #[test]
    fn test_policy_change_moves_a_game_between_inside_and_backup() {
        let mut front = GameFront::new();
        front.apply(&started(77, true));

        let left = front.apply(&Event::GamePolicyChanged {
            pid: 77,
            policy: GamePolicy::Included,
            inside: false,
        });
        let again = front.apply(&Event::GamePolicyChanged {
            pid: 77,
            policy: GamePolicy::Included,
            inside: false,
        });

        assert!(left);
        assert!(!again);
        assert_eq!(front.presence(Some(77)), Presence::Backup);
    }

    #[test]
    fn test_game_end_shows_the_window_again() {
        let mut front = GameFront::new();
        front.apply(&started(77, true));

        assert!(front.apply(&Event::GameEnded { pid: 77 }));
        assert!(!front.apply(&Event::GameEnded { pid: 77 }));

        assert_eq!(front.presence(Some(77)), Presence::Shown);
    }

    #[test]
    fn test_other_events_change_nothing() {
        let mut front = GameFront::new();

        let changed = front.apply(&Event::SessionRemoved {
            id: SessionId::new("chat"),
        });

        assert!(!changed);
        assert_eq!(front, GameFront::new());
    }
}
