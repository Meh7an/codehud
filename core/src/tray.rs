//! The tray icon and its menu, the same on every system: the icon and its accessible name follow
//! whether a chat needs you (D061, D070), and the menu holds Open Settings, Quiet mode, a section
//! for the game in front and Quit (D047, D060). Each system's tray draws what this gives.

use codehud_shared::{GamePolicy, Session, SessionState};

use crate::theme::text;

/// Which of the design's tray templates shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIcon {
    /// No chat needs you: one circle (`tray-idle.svg`).
    Idle,
    /// A chat needs you: hub, bridge and drop (`tray-needs-you.svg`).
    NeedsYou,
}

/// What the tray icon shows: its template and its accessible name, which is also its tooltip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayStatus {
    /// The template.
    pub icon: TrayIcon,
    /// The accessible name and tooltip.
    pub name: String,
}

impl TrayStatus {
    /// The status for `sessions`: needs you while any chat needs an answer, with their number in
    /// the name.
    pub fn of<'a>(sessions: impl IntoIterator<Item = &'a Session>) -> Self {
        let needs = sessions
            .into_iter()
            .filter(|session| session.state == SessionState::NeedsAnswer)
            .count();
        if needs == 0 {
            Self {
                icon: TrayIcon::Idle,
                name: text::tray_name().to_owned(),
            }
        } else {
            Self {
                icon: TrayIcon::NeedsYou,
                name: text::tray_needs_you(u64::try_from(needs).unwrap_or(u64::MAX)),
            }
        }
    }
}

/// The game in front, as the menu needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontGame {
    /// Its name.
    pub name: String,
    /// Whether CodeHUD may draw inside it.
    pub policy: GamePolicy,
}

/// What picking a menu item asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrayAction {
    /// Open the Settings window.
    OpenSettings,
    /// Turn quiet mode on or off.
    QuietMode,
    /// Include the game in front, or exclude it.
    ShowInside,
    /// Open the Settings window at the game in front.
    GameSettings,
    /// Quit CodeHUD.
    Quit,
}

/// One line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayItem {
    /// An item that acts when picked.
    Action {
        /// What it asks for.
        action: TrayAction,
        /// Its label.
        label: String,
    },
    /// A check item; picking it asks for the opposite of `checked`.
    Check {
        /// What it asks for.
        action: TrayAction,
        /// Its label.
        label: String,
        /// Whether it shows checked.
        checked: bool,
    },
    /// A greyed line that says why something can't be picked.
    Note {
        /// Its text.
        label: String,
    },
    /// A line between groups.
    Separator,
}

/// The menu with quiet mode at `quiet_mode` and `game` in front, if any. An anti-cheat game
/// shows the reason in place of the check item (D047).
pub fn menu(quiet_mode: bool, game: Option<&FrontGame>) -> Vec<TrayItem> {
    let mut items = vec![
        TrayItem::Action {
            action: TrayAction::OpenSettings,
            label: text::tray_open_settings().to_owned(),
        },
        TrayItem::Check {
            action: TrayAction::QuietMode,
            label: text::tray_quiet().to_owned(),
            checked: quiet_mode,
        },
    ];
    if let Some(game) = game {
        items.push(TrayItem::Separator);
        items.push(match game.policy {
            GamePolicy::AntiCheat { .. } => TrayItem::Note {
                label: text::tray_anti_cheat(&game.name),
            },
            _ => TrayItem::Check {
                action: TrayAction::ShowInside,
                label: text::tray_show_inside(&game.name),
                checked: game.policy == GamePolicy::Included,
            },
        });
        items.push(TrayItem::Action {
            action: TrayAction::GameSettings,
            label: text::tray_game_settings(&game.name),
        });
    }
    items.push(TrayItem::Separator);
    items.push(TrayItem::Action {
        action: TrayAction::Quit,
        label: text::tray_quit().to_owned(),
    });
    items
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use codehud_shared::{ExcludedBy, SessionId};

    use super::*;

    fn session(id: &str, state: SessionState) -> Session {
        Session {
            id: SessionId::new(id),
            cwd: PathBuf::from("/tmp/project"),
            name: None,
            pid: None,
            relayed: false,
            state,
            questions: Vec::new(),
        }
    }

    fn game(policy: GamePolicy) -> FrontGame {
        FrontGame {
            name: "Hades".to_owned(),
            policy,
        }
    }

    fn labels(items: &[TrayItem]) -> Vec<String> {
        items
            .iter()
            .map(|item| match item {
                TrayItem::Action { label, .. } | TrayItem::Note { label } => label.clone(),
                TrayItem::Check { label, checked, .. } => format!("{label} [{checked}]"),
                TrayItem::Separator => "-".to_owned(),
            })
            .collect()
    }

    #[test]
    fn test_tray_status_counts_the_chats_that_need_you() {
        let quiet = [
            session("a", SessionState::Running),
            session("b", SessionState::Done),
        ];
        let needs = [
            session("a", SessionState::NeedsAnswer),
            session("b", SessionState::Running),
            session("c", SessionState::NeedsAnswer),
        ];

        assert_eq!(
            TrayStatus::of(&quiet),
            TrayStatus {
                icon: TrayIcon::Idle,
                name: text::tray_name().to_owned()
            }
        );
        assert_eq!(
            TrayStatus::of(&needs),
            TrayStatus {
                icon: TrayIcon::NeedsYou,
                name: text::tray_needs_you(2)
            }
        );
        assert_eq!(TrayStatus::of(&needs[..1]).name, text::tray_needs_you(1));
    }

    #[test]
    fn test_tray_menu_without_a_game() {
        assert_eq!(
            labels(&menu(true, None)),
            vec![
                text::tray_open_settings().to_owned(),
                format!("{} [true]", text::tray_quiet()),
                "-".to_owned(),
                text::tray_quit().to_owned(),
            ]
        );
    }

    #[test]
    fn test_tray_menu_checks_show_inside_only_for_an_included_game() {
        let included = menu(false, Some(&game(GamePolicy::Included)));
        let excluded = menu(
            false,
            Some(&game(GamePolicy::Excluded {
                by: ExcludedBy::User,
            })),
        );

        assert_eq!(
            labels(&included),
            vec![
                text::tray_open_settings().to_owned(),
                format!("{} [false]", text::tray_quiet()),
                "-".to_owned(),
                format!("{} [true]", text::tray_show_inside("Hades")),
                text::tray_game_settings("Hades"),
                "-".to_owned(),
                text::tray_quit().to_owned(),
            ]
        );
        assert_eq!(
            labels(&excluded)[3],
            format!("{} [false]", text::tray_show_inside("Hades"))
        );
    }

    #[test]
    fn test_tray_menu_gives_an_anti_cheat_game_its_reason() {
        let items = menu(
            true,
            Some(&game(GamePolicy::AntiCheat {
                products: vec!["Easy Anti-Cheat".to_owned()],
            })),
        );

        assert_eq!(
            items[3],
            TrayItem::Note {
                label: text::tray_anti_cheat("Hades")
            }
        );
        assert!(
            !items
                .iter()
                .any(|item| matches!(item, TrayItem::Check { action, .. } if *action == TrayAction::ShowInside))
        );
    }
}
