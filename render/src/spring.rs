use std::time::{Duration, Instant};

use codehud_theme::{CubicBezier, Spring, Tokens};

/// How motion runs: the Motion setting and the system's reduced-motion setting (D035, D073).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Motion {
    /// Springs.
    Full,
    /// Every move becomes a short fade (`motion.duration.reduced` along `easing.standard`, as
    /// the spec pages' transitions run under reduced motion).
    Reduced,
    /// Nothing moves; changes take effect at once.
    Off,
}

/// The path a [`Transition`] follows.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Curve {
    /// A physical spring that comes to rest exactly at its token's settle time.
    Spring(Spring),
    /// An eased change over `duration`.
    Eased {
        /// How long it takes.
        duration: Duration,
        /// Its easing.
        easing: CubicBezier,
    },
    /// The end value at once.
    Instant,
}

impl Curve {
    /// The curve for position and scale under `motion` (`motion.spring.spatial`).
    #[must_use]
    pub fn spatial(tokens: &Tokens, motion: Motion) -> Self {
        Self::for_motion(tokens, motion, tokens.motion.spring.spatial)
    }

    /// The curve for color and opacity under `motion` (`motion.spring.effects`).
    #[must_use]
    pub fn effects(tokens: &Tokens, motion: Motion) -> Self {
        Self::for_motion(tokens, motion, tokens.motion.spring.effects)
    }

    fn for_motion(tokens: &Tokens, motion: Motion, spring: Spring) -> Self {
        match motion {
            Motion::Full => Self::Spring(spring),
            Motion::Reduced => Self::Eased {
                duration: tokens.motion.duration.reduced,
                easing: tokens.easing.standard,
            },
            Motion::Off => Self::Instant,
        }
    }

    /// How long the curve runs.
    #[must_use]
    pub fn duration(&self) -> Duration {
        match self {
            Self::Spring(spring) => spring.settle,
            Self::Eased { duration, .. } => *duration,
            Self::Instant => Duration::ZERO,
        }
    }
}

/// One value moving from `from` to `to` along a [`Curve`], with the velocity it started with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transition {
    from: f32,
    to: f32,
    velocity: f32,
    curve: Curve,
    start: Instant,
}

impl Transition {
    /// A value moving from `from` to `to` from `start`, at rest when it starts.
    #[must_use]
    pub fn new(from: f32, to: f32, curve: Curve, start: Instant) -> Self {
        Self {
            from,
            to,
            velocity: 0.0,
            curve,
            start,
        }
    }

    /// A value already at `value`.
    #[must_use]
    pub fn at_rest(value: f32, start: Instant) -> Self {
        Self::new(value, value, Curve::Instant, start)
    }

    /// The value it heads for.
    #[must_use]
    pub fn target(&self) -> f32 {
        self.to
    }

    /// The value at `now`.
    #[must_use]
    pub fn value(&self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.start);
        if t >= self.curve.duration() {
            return self.to;
        }
        let seconds = t.as_secs_f64();
        match self.curve {
            Curve::Spring(spring) => {
                let (offset, _) = oscillate(
                    spring,
                    f64::from(self.from - self.to),
                    f64::from(self.velocity),
                    seconds,
                );
                self.to + offset as f32
            }
            Curve::Eased { duration, easing } => {
                let progress = ease(easing, seconds / duration.as_secs_f64());
                self.from + (self.to - self.from) * progress as f32
            }
            Curve::Instant => self.to,
        }
    }

    /// The rate of change at `now`, in units per second.
    #[must_use]
    pub fn velocity(&self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.start).as_secs_f64();
        if t >= self.curve.duration().as_secs_f64() {
            return 0.0;
        }
        match self.curve {
            Curve::Spring(spring) => {
                let from = f64::from(self.from - self.to);
                oscillate(spring, from, f64::from(self.velocity), t).1 as f32
            }
            Curve::Eased { duration, easing } => {
                let step = 1e-4;
                let total = duration.as_secs_f64();
                let before = ease(easing, ((t - step) / total).max(0.0));
                let after = ease(easing, (t + step) / total);
                ((after - before) / (2.0 * step)) as f32 * (self.to - self.from)
            }
            Curve::Instant => 0.0,
        }
    }

    /// Whether it has come to rest by `now`.
    #[must_use]
    pub fn is_done(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= self.curve.duration()
    }

    /// When it comes to rest.
    #[must_use]
    pub fn end(&self) -> Instant {
        self.start + self.curve.duration()
    }

    /// The same value heading for `to` along `curve` from `now`, keeping its value and, for a
    /// spring, its velocity.
    #[must_use]
    pub fn retarget(&self, to: f32, curve: Curve, now: Instant) -> Self {
        let velocity = match curve {
            Curve::Spring(_) => self.velocity(now),
            Curve::Eased { .. } | Curve::Instant => 0.0,
        };
        Self {
            from: self.value(now),
            to,
            velocity,
            curve,
            start: now,
        }
    }
}

/// How far a spring released at `from` (relative to its target) with `velocity` is from its
/// target after `seconds`, and how fast it moves then, from the closed-form solution of a
/// damped oscillator.
fn oscillate(spring: Spring, from: f64, velocity: f64, seconds: f64) -> (f64, f64) {
    let omega = (f64::from(spring.stiffness) / f64::from(spring.mass)).sqrt();
    let zeta = f64::from(spring.damping_ratio);
    if (zeta - 1.0).abs() < 1e-6 {
        let rate = velocity + omega * from;
        let decay = (-omega * seconds).exp();
        let offset = (from + rate * seconds) * decay;
        return (offset, (rate - omega * (from + rate * seconds)) * decay);
    }
    if zeta < 1.0 {
        let damped = omega * (1.0 - zeta * zeta).sqrt();
        let lean = zeta * omega;
        let decay = (-lean * seconds).exp();
        let sine = (velocity + lean * from) / damped;
        let (sin, cos) = (damped * seconds).sin_cos();
        let offset = decay * (from * cos + sine * sin);
        let speed =
            decay * ((damped * sine - lean * from) * cos - (lean * sine + damped * from) * sin);
        return (offset, speed);
    }
    let root = (zeta * zeta - 1.0).sqrt();
    let fast = -omega * (zeta + root);
    let slow = -omega * (zeta - root);
    let a = (velocity - fast * from) / (slow - fast);
    let b = from - a;
    let offset = a * (slow * seconds).exp() + b * (fast * seconds).exp();
    let speed = a * slow * (slow * seconds).exp() + b * fast * (fast * seconds).exp();
    (offset, speed)
}

#[cfg(test)]
fn displacement(spring: Spring, from: f64, velocity: f64, seconds: f64) -> f64 {
    oscillate(spring, from, velocity, seconds).0
}

/// The eased progress at `x` (0 to 1) along a CSS cubic Bezier.
fn ease(curve: CubicBezier, x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    let (x1, y1, x2, y2) = (
        f64::from(curve.x1),
        f64::from(curve.y1),
        f64::from(curve.x2),
        f64::from(curve.y2),
    );
    let bezier = |s: f64, p1: f64, p2: f64| {
        let u = 1.0 - s;
        3.0 * u * u * s * p1 + 3.0 * u * s * s * p2 + s * s * s
    };
    let mut low = 0.0;
    let mut high = 1.0;
    let mut s = x;
    for _ in 0..48 {
        let at = bezier(s, x1, x2);
        if (at - x).abs() < 1e-9 {
            break;
        }
        if at < x {
            low = s;
        } else {
            high = s;
        }
        s = (low + high) / 2.0;
    }
    bezier(s, y1, y2)
}

#[cfg(test)]
mod tests {
    use codehud_theme::{DesignId, Theme, tokens};

    use super::*;

    fn hud() -> &'static Tokens {
        tokens(Theme::Dark, DesignId::DEFAULT)
    }

    /// The last time, sampling every 0.1 ms, that a spring from 0 to 1 is farther than
    /// `tolerance` from 1.
    fn last_outside(spring: Spring, tolerance: f64) -> Duration {
        let mut last = Duration::ZERO;
        for step in 0..20_000u64 {
            let seconds = step as f64 * 1e-4;
            if displacement(spring, -1.0, 0.0, seconds).abs() > tolerance {
                last = Duration::from_secs_f64(seconds);
            }
        }
        last
    }

    #[test]
    fn test_spatial_spring_settles_in_382_ms() {
        let spring = hud().motion.spring.spatial;
        assert_eq!(spring.settle, Duration::from_millis(382));

        let last = last_outside(spring, 0.001);

        assert!(
            last > Duration::from_millis(381) && last <= Duration::from_millis(382),
            "within 0.1% of its target from {last:?}"
        );
    }

    #[test]
    fn test_effects_spring_settles_in_279_ms() {
        let spring = hud().motion.spring.effects;
        assert_eq!(spring.settle, Duration::from_millis(279));

        let last = last_outside(spring, 0.02);

        assert!(
            last > Duration::from_millis(278) && last <= Duration::from_millis(279),
            "within 2% of its target from {last:?}"
        );
    }

    #[test]
    fn test_transition_comes_to_rest_exactly_at_the_settle_time() {
        let start = Instant::now();
        let spatial = Transition::new(0.0, 1.0, Curve::spatial(hud(), Motion::Full), start);
        let effects = Transition::new(0.0, 1.0, Curve::effects(hud(), Motion::Full), start);

        let just_before = |ms: u64| start + Duration::from_millis(ms) - Duration::from_micros(1);

        assert!(!spatial.is_done(just_before(382)));
        assert!((spatial.value(just_before(382)) - 1.0).abs() <= 0.001);
        assert_eq!(spatial.value(start + Duration::from_millis(382)), 1.0);
        assert!(!effects.is_done(just_before(279)));
        assert!((effects.value(just_before(279)) - 1.0).abs() <= 0.02);
        assert!(effects.is_done(start + Duration::from_millis(279)));
    }

    #[test]
    fn test_spatial_spring_overshoots_as_its_token_says() {
        let spring = hud().motion.spring.spatial;

        let peak = (0..4_000u64)
            .map(|step| 1.0 + displacement(spring, -1.0, 0.0, step as f64 * 1e-4))
            .fold(f64::MIN, f64::max);

        assert!(
            (peak - 1.0 - f64::from(spring.overshoot)).abs() < 0.0005,
            "peak {peak}"
        );
    }

    #[test]
    fn test_reduced_motion_turns_both_springs_into_the_short_fade() {
        let start = Instant::now();
        let curve = Curve::spatial(hud(), Motion::Reduced);
        assert_eq!(curve, Curve::effects(hud(), Motion::Reduced));
        assert_eq!(curve.duration(), Duration::from_millis(160));

        let fade = Transition::new(0.0, 1.0, curve, start);
        let half = fade.value(start + Duration::from_millis(80));

        assert!((f64::from(half) - ease(hud().easing.standard, 0.5)).abs() < 1e-6);
        assert_eq!(fade.value(start + Duration::from_millis(160)), 1.0);
    }

    #[test]
    fn test_motion_off_takes_the_end_value_at_once() {
        let start = Instant::now();
        let off = Transition::new(0.0, 1.0, Curve::spatial(hud(), Motion::Off), start);

        assert_eq!(off.value(start), 1.0);
        assert!(off.is_done(start));
    }

    #[test]
    fn test_retarget_keeps_the_value_and_the_velocity() {
        let start = Instant::now();
        let curve = Curve::spatial(hud(), Motion::Full);
        let moving = Transition::new(0.0, 100.0, curve, start);
        let now = start + Duration::from_millis(60);

        let turned = moving.retarget(-50.0, curve, now);

        assert!((turned.value(now) - moving.value(now)).abs() < 1e-3);
        assert!((turned.velocity(now) - moving.velocity(now)).abs() < 1.0);
        assert_eq!(turned.target(), -50.0);
    }

    #[test]
    fn test_velocity_is_the_rate_of_change_of_the_value() {
        for spring in [hud().motion.spring.spatial, hud().motion.spring.effects] {
            let at = 0.1;
            let step = 1e-6;
            let (_, speed) = oscillate(spring, -100.0, 30.0, at);
            let before = displacement(spring, -100.0, 30.0, at - step);
            let after = displacement(spring, -100.0, 30.0, at + step);

            assert!((speed - (after - before) / (2.0 * step)).abs() < 1e-3);
        }
    }
}
