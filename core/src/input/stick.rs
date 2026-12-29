//! The right stick: where it leans and which ring that reaches (D067).

/// A stick's position as the controller reports it: `x` to the right and `y` up, each from -1 to
/// 1 (some controllers report a little past 1).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StickPosition {
    /// To the right, from -1 to 1.
    pub x: f32,
    /// Up, from -1 to 1.
    pub y: f32,
}

impl StickPosition {
    /// The stick at rest.
    pub const CENTER: Self = Self { x: 0.0, y: 0.0 };

    /// The stick at `x` to the right and `y` up.
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Where the stick leans, with the magnitude clamped to 1 (M0.5 saw readings up to 1.25).
    /// A reading that is not a number counts as centered.
    pub fn tilt(self) -> Tilt {
        let x = finite_or_zero(self.x);
        let y = finite_or_zero(self.y);
        Tilt {
            angle: x.atan2(y).to_degrees().rem_euclid(360.0),
            magnitude: x.hypot(y).min(1.0),
        }
    }
}

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

/// Which way and how far a stick leans.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Tilt {
    /// Degrees clockwise from up, from 0 to under 360.
    pub angle: f32,
    /// From 0 at rest to 1 at full tilt.
    pub magnitude: f32,
}

/// Which ring a tilt reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum Depth {
    /// Inside the dead zone: nothing is aimed.
    #[default]
    Centered,
    /// The fan, items 1 to 8.
    Fan,
    /// The outer ring, items 9 to 16 (full tilt, D047).
    Outer,
}

/// The stick's thresholds as shares of full tilt (D067).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StickThresholds {
    /// Below this the stick counts as centered (`stick.dead-zone`).
    pub dead_zone: f32,
    /// At or above this the aim moves to the outer ring (`stick.outer-ring`).
    pub outer_ring: f32,
    /// Below this an aim on the outer ring falls back to the fan (`stick.outer-ring-exit`).
    pub outer_ring_exit: f32,
}

impl StickThresholds {
    /// The ring `magnitude` reaches. An aim already on the outer ring stays there down to
    /// `outer_ring_exit`, so a stick resting near the line does not flicker between two items.
    pub fn depth(&self, magnitude: f32, before: Depth) -> Depth {
        let stays_outer = before == Depth::Outer && magnitude >= self.outer_ring_exit;
        if magnitude < self.dead_zone {
            Depth::Centered
        } else if magnitude >= self.outer_ring || stays_outer {
            Depth::Outer
        } else {
            Depth::Fan
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::InputConfig;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn test_tilt_angle_runs_clockwise_from_up() {
        for (x, y, angle) in [
            (0.0, 1.0, 0.0),
            (1.0, 0.0, 90.0),
            (0.0, -1.0, 180.0),
            (-1.0, 0.0, 270.0),
            (0.5, 0.5, 45.0),
        ] {
            let tilt = StickPosition::new(x, y).tilt();

            assert!(close(tilt.angle, angle), "({x}, {y}) gave {}", tilt.angle);
        }
    }

    #[test]
    fn test_tilt_magnitude_clamps_to_one() {
        assert!(close(StickPosition::new(0.0, 1.25).tilt().magnitude, 1.0));
        assert!(close(StickPosition::new(0.3, 0.4).tilt().magnitude, 0.5));
        assert_eq!(
            StickPosition::new(f32::NAN, f32::INFINITY).tilt(),
            Tilt::default()
        );
    }

    #[test]
    fn test_depth_follows_the_thresholds_with_a_fall_back_band() {
        let thresholds = InputConfig::default().stick;
        let between = (thresholds.outer_ring_exit + thresholds.outer_ring) / 2.0;

        assert_eq!(
            thresholds.depth(thresholds.dead_zone / 2.0, Depth::Fan),
            Depth::Centered
        );
        assert_eq!(
            thresholds.depth(thresholds.dead_zone, Depth::Centered),
            Depth::Fan
        );
        assert_eq!(thresholds.depth(between, Depth::Fan), Depth::Fan);
        assert_eq!(
            thresholds.depth(thresholds.outer_ring, Depth::Fan),
            Depth::Outer
        );
        assert_eq!(thresholds.depth(between, Depth::Outer), Depth::Outer);
        assert_eq!(
            thresholds.depth(thresholds.outer_ring_exit - 0.01, Depth::Outer),
            Depth::Fan
        );
    }
}
