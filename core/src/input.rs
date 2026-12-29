//! The input model: controller, keyboard and in-game input as one stream of HUD intents,
//! whether the HUD is in the corner window, inside a game or on the backup. It is pure logic fed
//! the time, so every backend and every test drives it the same way.

mod event;
mod glyphs;
mod model;
mod ring;
mod stick;

use std::time::Duration;

use codehud_theme::{DesignId, Theme, Tokens};

pub use event::{DeviceId, InputEvent, KeyInput, ReportReader};
pub use glyphs::{ControllerFamily, GlyphSet, TYPE_INSTEAD};
pub use model::{Bindings, InputModel, Intent};
pub use ring::{FAN_CAPACITY, RING_CAPACITY, Ring, RingItem, Slot};
pub use stick::{Depth, StickPosition, StickThresholds, Tilt};

/// The model's timings and stick thresholds, all from the design tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InputConfig {
    /// A ring draws this long after it opens; a pick before then is a flick
    /// (`timing.ring-draw-delay`, D053).
    pub ring_delay: Duration,
    /// How long Always allow, Interrupt and Archive must be held (`timing.hold-to-confirm`).
    pub hold_to_confirm: Duration,
    /// How long after the stick reaches center a release still counts as aimed
    /// (`timing.release-grace`, D067).
    pub release_grace: Duration,
    /// The stick's dead zone and outer-ring tilts (`stick.*`, D067).
    pub stick: StickThresholds,
}

impl InputConfig {
    /// The values in `tokens`.
    pub fn from_tokens(tokens: &Tokens) -> Self {
        Self {
            ring_delay: tokens.timing.ring_draw_delay,
            hold_to_confirm: tokens.timing.hold_to_confirm,
            release_grace: tokens.timing.release_grace,
            stick: StickThresholds {
                dead_zone: tokens.stick.dead_zone,
                outer_ring: tokens.stick.outer_ring,
                outer_ring_exit: tokens.stick.outer_ring_exit,
            },
        }
    }
}

impl Default for InputConfig {
    /// The default design's values; the timings and thresholds are the same in every design.
    fn default() -> Self {
        Self::from_tokens(codehud_theme::tokens(Theme::Dark, DesignId::DEFAULT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_input_config_reads_every_value_from_the_tokens() {
        let tokens = codehud_theme::tokens(Theme::Dark, DesignId::DEFAULT);
        let config = InputConfig::default();

        assert_eq!(config.ring_delay, tokens.timing.ring_draw_delay);
        assert_eq!(config.hold_to_confirm, tokens.timing.hold_to_confirm);
        assert_eq!(config.release_grace, tokens.timing.release_grace);
        assert_eq!(config.stick.dead_zone, tokens.stick.dead_zone);
        assert_eq!(config.stick.outer_ring, tokens.stick.outer_ring);
        assert_eq!(config.stick.outer_ring_exit, tokens.stick.outer_ring_exit);
        assert!(config.stick.dead_zone < config.stick.outer_ring_exit);
        assert!(config.stick.outer_ring_exit < config.stick.outer_ring);
    }

    #[test]
    fn test_input_config_is_the_same_in_every_design() {
        for design in DesignId::ALL {
            let config = InputConfig::from_tokens(codehud_theme::tokens(Theme::Dark, design));

            assert_eq!(config, InputConfig::default(), "{design:?}");
        }
    }
}
