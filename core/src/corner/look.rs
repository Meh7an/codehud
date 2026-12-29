use codehud_theme::{DepthRecipe, Rgba, Theme, Tokens};

use crate::settings::Settings;

/// What the system says about transparency and contrast, and whether it has the glass the
/// corner window uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SystemLook {
    /// The system's reduce-transparency setting is on.
    pub reduce_transparency: bool,
    /// The system's increase-contrast setting is on.
    pub increase_contrast: bool,
    /// The system has the glass (on macOS, NSGlassEffectView, from macOS 26).
    pub glass: bool,
}

/// What backs the plates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Backing {
    /// The system's glass behind each plate, under the glass recipe (D055).
    Glass,
    /// No system blur: the tone recipe, as the solid fallback and for designs without glass.
    Tone,
}

/// How a plate is drawn: the colors and sizes `.plate` and `.solid` in `design/screens/hud.html`
/// use, in logical px at 100%.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlateStyle {
    /// `hud.plate.color`.
    pub color: Rgba,
    /// The plate color's opacity: `hud.glass.opacity` over glass, `hud.tone.opacity` without.
    pub opacity: f32,
    /// The inset ring: `hud.glass.ring` or `hud.tone.ring`.
    pub ring: Rgba,
    /// The ring's width, `border.width.thin`.
    pub ring_width: f64,
    /// The rim outside the plate, `hud.mark.rim-color`.
    pub rim: Rgba,
    /// The rim's width, `hud.mark.rim`.
    pub rim_width: f64,
    /// The corner radius, `radius.container`.
    pub radius: f64,
}

/// How the corner window looks for the settings and the system.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// The theme: the HUD is always dark, and high contrast when the setting or the system asks.
    pub theme: Theme,
    /// What backs the plates.
    pub backing: Backing,
    /// How a plate is drawn.
    pub plate: PlateStyle,
}

impl Look {
    /// The look `settings` and `system` ask for. Glass needs a design whose depth recipe is
    /// glass and a system that has it; reduce transparency, high contrast (the setting or the
    /// system's increase contrast) and the Solid panels setting fall back to the tone recipe.
    pub fn new(settings: &Settings, system: SystemLook) -> Self {
        let high_contrast = settings.accessibility.high_contrast() || system.increase_contrast;
        let theme = if high_contrast {
            Theme::HighContrastDark
        } else {
            Theme::Dark
        };
        let design = settings.general.design();
        let glass = design.design().depth_recipe == DepthRecipe::Glass
            && system.glass
            && !system.reduce_transparency
            && !high_contrast
            && !settings.accessibility.solid_panels();
        let backing = if glass { Backing::Glass } else { Backing::Tone };
        Self {
            theme,
            backing,
            plate: PlateStyle::new(codehud_theme::tokens(theme, design), backing),
        }
    }
}

impl PlateStyle {
    /// The style `tokens` give under `backing`.
    pub fn new(tokens: &Tokens, backing: Backing) -> Self {
        let hud = &tokens.hud;
        let (opacity, ring) = match backing {
            Backing::Glass => (hud.glass.opacity, hud.glass.ring),
            Backing::Tone => (hud.tone.opacity, hud.tone.ring),
        };
        Self {
            color: hud.plate.color,
            opacity,
            ring,
            ring_width: f64::from(tokens.border.width.thin),
            rim: hud.mark.rim_color,
            rim_width: f64::from(hud.mark.rim),
            radius: f64::from(tokens.radius.container),
        }
    }
}

#[cfg(test)]
mod tests {
    use codehud_theme::{DESIGNS, DesignId};

    use super::*;

    const GLASS_SYSTEM: SystemLook = SystemLook {
        reduce_transparency: false,
        increase_contrast: false,
        glass: true,
    };

    fn glass_design() -> DesignId {
        DesignId::DEFAULT
    }

    fn with(edit: impl FnOnce(&mut Settings)) -> Settings {
        let mut settings = Settings::default();
        edit(&mut settings);
        settings
    }

    #[test]
    fn test_look_uses_glass_for_a_glass_design_on_a_system_with_glass() {
        assert_eq!(
            glass_design().design().depth_recipe,
            DepthRecipe::Glass,
            "the default design is a glass design"
        );

        let look = Look::new(&Settings::default(), GLASS_SYSTEM);

        assert_eq!(look.backing, Backing::Glass);
        assert_eq!(look.theme, Theme::Dark);
    }

    #[test]
    fn test_look_falls_back_to_tone_for_every_reason_the_design_names() {
        let cases = [
            (
                "no system glass",
                Settings::default(),
                SystemLook {
                    glass: false,
                    ..GLASS_SYSTEM
                },
            ),
            (
                "reduce transparency",
                Settings::default(),
                SystemLook {
                    reduce_transparency: true,
                    ..GLASS_SYSTEM
                },
            ),
            (
                "increase contrast",
                Settings::default(),
                SystemLook {
                    increase_contrast: true,
                    ..GLASS_SYSTEM
                },
            ),
            (
                "high contrast setting",
                with(|settings| settings.accessibility.high_contrast = Some(true)),
                GLASS_SYSTEM,
            ),
            (
                "solid panels",
                with(|settings| settings.accessibility.solid_panels = Some(true)),
                GLASS_SYSTEM,
            ),
        ];

        for (reason, settings, system) in cases {
            assert_eq!(
                Look::new(&settings, system).backing,
                Backing::Tone,
                "{reason}"
            );
        }
    }

    #[test]
    fn test_look_uses_glass_only_for_designs_whose_recipe_is_glass() {
        for design in &DESIGNS {
            let settings = with(|settings| settings.general.design = Some(design.id));

            let look = Look::new(&settings, GLASS_SYSTEM);

            let expected = if design.depth_recipe == DepthRecipe::Glass {
                Backing::Glass
            } else {
                Backing::Tone
            };
            assert_eq!(look.backing, expected, "{}", design.name);
        }
    }

    #[test]
    fn test_look_takes_the_high_contrast_theme_from_the_setting_or_the_system() {
        let by_setting = with(|settings| settings.accessibility.high_contrast = Some(true));
        let by_system = SystemLook {
            increase_contrast: true,
            ..GLASS_SYSTEM
        };

        assert_eq!(
            Look::new(&by_setting, GLASS_SYSTEM).theme,
            Theme::HighContrastDark
        );
        assert_eq!(
            Look::new(&Settings::default(), by_system).theme,
            Theme::HighContrastDark
        );
    }

    #[test]
    fn test_plate_style_reads_the_recipe_tokens() {
        let tokens = codehud_theme::tokens(Theme::Dark, glass_design());
        let hud = &tokens.hud;

        let glass = PlateStyle::new(tokens, Backing::Glass);
        let tone = PlateStyle::new(tokens, Backing::Tone);

        assert_eq!(
            (glass.opacity, glass.ring),
            (hud.glass.opacity, hud.glass.ring)
        );
        assert_eq!((tone.opacity, tone.ring), (hud.tone.opacity, hud.tone.ring));
        for style in [glass, tone] {
            assert_eq!(style.color, hud.plate.color);
            assert_eq!(style.rim, hud.mark.rim_color);
            assert_eq!(style.rim_width, f64::from(hud.mark.rim));
            assert_eq!(style.ring_width, f64::from(tokens.border.width.thin));
            assert_eq!(style.radius, f64::from(tokens.radius.container));
        }
    }

    #[test]
    fn test_look_takes_the_plate_from_the_chosen_theme_and_design() {
        let settings = with(|settings| settings.accessibility.high_contrast = Some(true));

        let look = Look::new(&settings, GLASS_SYSTEM);

        let tokens = codehud_theme::tokens(Theme::HighContrastDark, glass_design());
        assert_eq!(look.plate, PlateStyle::new(tokens, Backing::Tone));
    }
}
