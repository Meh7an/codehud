//! The overlay policy: whether CodeHUD may draw inside a game, and if not, why.

use codehud_shared::{ExcludedBy, GamePolicy, NotInjectableReason};

use super::Choice;

/// What the policy weighs for one game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolicyInput<'a> {
    /// Show CodeHUD inside games is on; off until the user says yes (D045).
    pub inside_games: bool,
    /// The user's choice for the game.
    pub choice: Option<Choice>,
    /// The game closed while CodeHUD was inside it, and the user has not included it since.
    pub crashed: bool,
    /// The anti-cheat products found in the game.
    pub anti_cheat: &'a [String],
    /// The products the user accepted in the anti-cheat warning (D051).
    pub accepted: &'a [String],
    /// Why CodeHUD cannot draw inside this run of the game.
    pub barrier: Option<&'a NotInjectableReason>,
}

/// The game's policy; the first rule that applies decides. With Show CodeHUD inside games off,
/// CodeHUD stays outside every game. A game the user excluded is never touched. A game with
/// anti-cheat stays outside until the user accepts every product found in it. A game that crashed
/// with CodeHUD inside, or that CodeHUD cannot join, is not injectable. Every other game is
/// included.
pub fn game_policy(input: &PolicyInput<'_>) -> GamePolicy {
    if !input.inside_games {
        return GamePolicy::Excluded {
            by: ExcludedBy::OptInOff,
        };
    }
    if input.choice == Some(Choice::Exclude) {
        return GamePolicy::Excluded {
            by: ExcludedBy::User,
        };
    }
    if input
        .anti_cheat
        .iter()
        .any(|product| !input.accepted.contains(product))
    {
        return GamePolicy::AntiCheat {
            products: input.anti_cheat.to_vec(),
        };
    }
    if input.crashed {
        return GamePolicy::NotInjectable {
            reason: NotInjectableReason::Crashed,
        };
    }
    match input.barrier {
        Some(reason) => GamePolicy::NotInjectable {
            reason: reason.clone(),
        },
        None => GamePolicy::Included,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EAC: &str = "Easy Anti-Cheat";
    const BATTLEYE: &str = "BattlEye";

    fn names(products: &[&str]) -> Vec<String> {
        products.iter().map(|&product| product.to_owned()).collect()
    }

    fn open() -> PolicyInput<'static> {
        PolicyInput {
            inside_games: true,
            choice: None,
            crashed: false,
            anti_cheat: &[],
            accepted: &[],
            barrier: None,
        }
    }

    fn anti_cheat(products: &[&str]) -> GamePolicy {
        GamePolicy::AntiCheat {
            products: names(products),
        }
    }

    #[test]
    fn test_policy_with_nothing_against_it_includes_the_game() {
        assert_eq!(game_policy(&open()), GamePolicy::Included);
        assert_eq!(
            game_policy(&PolicyInput {
                choice: Some(Choice::Include),
                ..open()
            }),
            GamePolicy::Included
        );
    }

    #[test]
    fn test_policy_with_opt_in_off_keeps_every_game_outside() {
        let found = names(&[EAC]);
        let input = PolicyInput {
            inside_games: false,
            choice: Some(Choice::Include),
            crashed: true,
            anti_cheat: &found,
            accepted: &found,
            barrier: Some(&NotInjectableReason::Admin),
        };

        assert_eq!(
            game_policy(&input),
            GamePolicy::Excluded {
                by: ExcludedBy::OptInOff
            }
        );
        assert_eq!(
            game_policy(&PolicyInput {
                inside_games: false,
                ..open()
            }),
            GamePolicy::Excluded {
                by: ExcludedBy::OptInOff
            }
        );
    }

    #[test]
    fn test_policy_never_touches_an_excluded_game() {
        let found = names(&[EAC]);
        let input = PolicyInput {
            choice: Some(Choice::Exclude),
            crashed: true,
            anti_cheat: &found,
            ..open()
        };

        assert_eq!(
            game_policy(&input),
            GamePolicy::Excluded {
                by: ExcludedBy::User
            }
        );
    }

    #[test]
    fn test_policy_keeps_anti_cheat_games_outside_until_every_product_is_accepted() {
        let found = names(&[EAC, BATTLEYE]);
        let partly = names(&[EAC]);
        let input = |accepted| PolicyInput {
            choice: Some(Choice::Include),
            anti_cheat: &found,
            accepted,
            ..open()
        };

        assert_eq!(game_policy(&input(&[])), anti_cheat(&[EAC, BATTLEYE]));
        assert_eq!(game_policy(&input(&partly)), anti_cheat(&[EAC, BATTLEYE]));
        assert_eq!(game_policy(&input(&found)), GamePolicy::Included);
    }

    #[test]
    fn test_policy_marks_a_crashed_game_not_injectable() {
        let input = PolicyInput {
            choice: Some(Choice::Include),
            crashed: true,
            barrier: Some(&NotInjectableReason::Admin),
            ..open()
        };

        assert_eq!(
            game_policy(&input),
            GamePolicy::NotInjectable {
                reason: NotInjectableReason::Crashed
            }
        );
    }

    #[test]
    fn test_policy_marks_a_game_it_cannot_join_not_injectable_with_the_reason() {
        for reason in [
            NotInjectableReason::Hardened,
            NotInjectableReason::Script,
            NotInjectableReason::Admin,
        ] {
            let input = PolicyInput {
                barrier: Some(&reason),
                ..open()
            };

            assert_eq!(
                game_policy(&input),
                GamePolicy::NotInjectable {
                    reason: reason.clone()
                }
            );
        }
    }

    #[test]
    fn test_policy_names_anti_cheat_before_a_barrier() {
        let found = names(&[EAC]);
        let input = PolicyInput {
            anti_cheat: &found,
            barrier: Some(&NotInjectableReason::Admin),
            ..open()
        };

        assert_eq!(game_policy(&input), anti_cheat(&[EAC]));
    }
}
