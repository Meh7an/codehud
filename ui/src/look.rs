use codehud_core::{
    Motion as MotionSetting,
    theme::{DesignId, Theme, tokens},
};
use codehud_kit::Look;
use codehud_render::Motion;

/// What the system says about how windows look, as the host reads it: light or dark,
/// increased contrast and reduced motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SystemLook {
    /// The system is in dark mode.
    pub dark: bool,
    /// The system asks for more contrast.
    pub increase_contrast: bool,
    /// The system asks for less motion.
    pub reduce_motion: bool,
}

impl SystemLook {
    /// The window theme: the system's light or dark, high contrast while the system asks for
    /// more contrast (D116).
    #[must_use]
    pub fn theme(self) -> Theme {
        match (self.dark, self.increase_contrast) {
            (false, false) => Theme::Light,
            (true, false) => Theme::Dark,
            (false, true) => Theme::HighContrastLight,
            (true, true) => Theme::HighContrastDark,
        }
    }

    /// How windows move: the Motion setting, at least Reduced while the system asks for less
    /// motion (D117).
    #[must_use]
    pub fn motion(self, setting: MotionSetting) -> Motion {
        match setting {
            MotionSetting::Off => Motion::Off,
            MotionSetting::Reduced => Motion::Reduced,
            _ if self.reduce_motion => Motion::Reduced,
            _ => Motion::Full,
        }
    }

    /// The windows' look: Jelly orbit's tokens, whatever the design (D115), in the system's
    /// theme, moving as [`Self::motion`] says.
    #[must_use]
    pub fn look(self, setting: MotionSetting) -> Look {
        Look::new(
            tokens(self.theme(), DesignId::DEFAULT),
            self.motion(setting),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_the_theme_follows_light_dark_and_contrast() {
        let system = |dark, increase_contrast| SystemLook {
            dark,
            increase_contrast,
            reduce_motion: false,
        };

        assert_eq!(system(false, false).theme(), Theme::Light);
        assert_eq!(system(true, false).theme(), Theme::Dark);
        assert_eq!(system(false, true).theme(), Theme::HighContrastLight);
        assert_eq!(system(true, true).theme(), Theme::HighContrastDark);
    }

    #[test]
    fn test_the_systems_reduce_motion_counts_as_at_least_reduced() {
        let calm = SystemLook {
            reduce_motion: true,
            ..SystemLook::default()
        };
        let lively = SystemLook::default();

        assert_eq!(calm.motion(MotionSetting::Full), Motion::Reduced);
        assert_eq!(calm.motion(MotionSetting::Reduced), Motion::Reduced);
        assert_eq!(calm.motion(MotionSetting::Off), Motion::Off);
        assert_eq!(lively.motion(MotionSetting::Full), Motion::Full);
        assert_eq!(lively.motion(MotionSetting::Off), Motion::Off);
    }

    #[test]
    fn test_the_look_takes_jelly_orbits_tokens_in_the_systems_theme() {
        let system = SystemLook {
            dark: true,
            ..SystemLook::default()
        };

        let look = system.look(MotionSetting::Full);

        assert!(std::ptr::eq(
            look.tokens,
            tokens(Theme::Dark, DesignId::DEFAULT)
        ));
        assert_eq!(look.motion, Motion::Full);
    }
}
