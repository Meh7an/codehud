use std::time::Duration;

use codehud_core::theme::Tokens;
use codehud_render::{Curve, Motion};

/// A window theme's tokens with the motion setting applied: what every control draws with.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    /// The window theme's tokens (light, dark or high contrast; D029).
    pub tokens: &'static Tokens,
    /// The motion setting.
    pub motion: Motion,
    /// The scale of an aimed control (`motion.control.aim-scale`, 1 without motion).
    pub aim_scale: f32,
    /// The scale of a pressed button (`motion.control.press-scale`, 1 without motion).
    pub press_scale: f32,
    /// The scale of the slider's pressed thumb (`motion.control.thumb-press-scale`).
    pub thumb_press_scale: f32,
    /// One turn of the working spinner; zero holds it still (`motion.spin`).
    pub spin: Duration,
    /// The curve scale changes follow (`motion.spring.spatial`).
    pub spatial: Curve,
    /// The curve color and opacity changes follow (`motion.spring.effects`).
    pub effects: Curve,
    /// How long a held D-pad or stick waits before it steps again (`timing.repeat-delay`).
    pub repeat_delay: Duration,
    /// How often a held D-pad or stick steps after the delay (`timing.repeat-interval`).
    pub repeat_interval: Duration,
}

impl Look {
    /// The look of `tokens` under `motion`.
    #[must_use]
    pub fn new(tokens: &'static Tokens, motion: Motion) -> Self {
        let full = &tokens.motion.control;
        let reduced = &tokens.motion.reduced.control;
        let off = &tokens.motion.off.control;
        let (aim_scale, press_scale, thumb_press_scale, spin) = match motion {
            Motion::Reduced => (
                reduced.aim_scale,
                reduced.press_scale,
                reduced.thumb_press_scale,
                tokens.motion.reduced.spin,
            ),
            Motion::Off => (
                off.aim_scale,
                off.press_scale,
                off.thumb_press_scale,
                tokens.motion.off.spin,
            ),
            _ => (
                full.aim_scale,
                full.press_scale,
                full.thumb_press_scale,
                tokens.motion.spin,
            ),
        };
        Self {
            tokens,
            motion,
            aim_scale,
            press_scale,
            thumb_press_scale,
            spin,
            spatial: Curve::spatial(tokens, motion),
            effects: Curve::effects(tokens, motion),
            repeat_delay: tokens.timing.repeat_delay,
            repeat_interval: tokens.timing.repeat_interval,
        }
    }
}

#[cfg(test)]
mod tests {
    use codehud_core::theme::{DesignId, Theme, tokens};

    use super::*;

    #[test]
    fn test_reduced_motion_keeps_sizes_and_stops_the_spinner() {
        let tokens = tokens(Theme::Light, DesignId::DEFAULT);

        let full = Look::new(tokens, Motion::Full);
        let reduced = Look::new(tokens, Motion::Reduced);
        let off = Look::new(tokens, Motion::Off);

        assert_eq!(full.aim_scale, 1.04);
        assert_eq!(full.press_scale, 0.96);
        assert_eq!(full.spin, Duration::from_millis(1000));
        assert_eq!((reduced.aim_scale, reduced.press_scale), (1.0, 1.0));
        assert_eq!(reduced.spin, Duration::ZERO);
        assert_eq!((off.thumb_press_scale, off.spin), (1.0, Duration::ZERO));
        assert_eq!(full.repeat_delay, Duration::from_millis(400));
        assert_eq!(full.repeat_interval, Duration::from_millis(120));
    }
}
