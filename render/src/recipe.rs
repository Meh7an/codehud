use codehud_theme::{CornerShape, DepthRecipe, Design, PlateTokens, Tokens};

use crate::{
    color::Color,
    scene::Rect,
    shape::{BoxShadow, Fill, Outline, Shape},
};

/// Which recipe a plate is drawn with (D019, D073, D078).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlateRecipe {
    /// `hud.glass`: the plate color at the glass opacity over a blur, a glass ring and the rim
    /// (`.plate` in the spec pages).
    Glass,
    /// `hud.tone`: the plate color at the tone opacity, a tone ring and the rim (`.tone`).
    Tone,
    /// `hud.plate`: the opaque plate color under the design's shadow tokens and the rim.
    Shadowed,
}

impl PlateRecipe {
    /// The recipe `design` draws with. A glass design draws glass only where `blur` backs it:
    /// the system blur on the desktop, and inside a game the in-game component's blur of the
    /// game's frame, through slots with the mask (D078). With no blur behind it, or with reduce
    /// transparency, high contrast or Solid panels (`hud.glass.fallback`), it draws the tone
    /// recipe.
    #[must_use]
    pub fn for_design(design: &Design, blur: bool) -> Self {
        match (design.depth_recipe, design.plate_tokens) {
            (DepthRecipe::Glass, _) if blur => Self::Glass,
            (DepthRecipe::Glass, _) => Self::Tone,
            (_, PlateTokens::Plate) => Self::Shadowed,
            _ => Self::Tone,
        }
    }
}

/// A plate of the active design.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plate {
    /// The plate's box, rim outside it, in logical px.
    pub rect: Rect,
    /// How it is drawn.
    pub recipe: PlateRecipe,
}

impl Plate {
    /// The shape that draws this plate with `tokens` (the HUD's theme and the active design)
    /// and `design`'s corner shape and shadow tokens.
    #[must_use]
    pub fn shape(&self, tokens: &Tokens, design: &Design) -> Shape {
        let hud = &tokens.hud;
        let outline = outline(tokens, design);
        let rim = BoxShadow::rim(Color::token(hud.mark.rim_color), hud.mark.rim);
        let plate = Color::token(hud.plate.color);
        let thin = tokens.border.width.thin;
        let base = Shape::new(self.rect, outline);
        match self.recipe {
            PlateRecipe::Glass => base
                .fill(Fill::Solid(plate.times(hud.glass.opacity)))
                .shadow(BoxShadow::ring(Color::token(hud.glass.ring), thin))
                .shadow(rim)
                .glass(),
            PlateRecipe::Tone => base
                .fill(Fill::Solid(plate.times(hud.tone.opacity)))
                .shadow(BoxShadow::ring(Color::token(hud.tone.ring), thin))
                .shadow(rim),
            PlateRecipe::Shadowed => {
                let mut shape = base.fill(Fill::Solid(plate)).shadow(rim);
                for token in design.shadow_tokens {
                    for layer in tokens.shadow_token(*token) {
                        shape = shape.shadow(BoxShadow::token(layer));
                    }
                }
                shape
            }
        }
    }
}

/// The plate outline `design` asks for, sized by `radius.container`.
pub(crate) fn outline(tokens: &Tokens, design: &Design) -> Outline {
    let size = tokens.radius.container;
    match design.corner_shape {
        CornerShape::Chamfered => Outline::Chamfered { cut: size },
        _ => Outline::Rounded { radius: size },
    }
}

#[cfg(test)]
mod tests {
    use codehud_theme::{DESIGNS, DesignId, Theme, tokens};

    use super::*;

    fn design(key: &str) -> &'static Design {
        DESIGNS
            .iter()
            .find(|design| design.key == key)
            .unwrap_or_else(|| panic!("no design {key}"))
    }

    #[test]
    fn test_glass_designs_draw_tone_without_a_blur() {
        let jelly = &DESIGNS[DesignId::DEFAULT as usize];

        assert_eq!(PlateRecipe::for_design(jelly, true), PlateRecipe::Glass);
        assert_eq!(PlateRecipe::for_design(jelly, false), PlateRecipe::Tone);
    }

    #[test]
    fn test_only_glass_plates_are_glass() {
        let jelly = &DESIGNS[DesignId::DEFAULT as usize];
        let tokens = tokens(Theme::Dark, jelly.id);
        let plate = |recipe| {
            Plate {
                rect: Rect::new(0.0, 0.0, 100.0, 40.0),
                recipe,
            }
            .shape(tokens, jelly)
        };

        assert!(plate(PlateRecipe::Glass).glass);
        assert!(!plate(PlateRecipe::Tone).glass);
    }

    #[test]
    fn test_soft_shadow_designs_draw_their_shadow_tokens_under_the_rim() {
        let bezel = design("e5-bezel");
        let recipe = PlateRecipe::for_design(bezel, true);
        let tokens = tokens(Theme::Dark, bezel.id);

        let shape = Plate {
            rect: Rect::new(0.0, 0.0, 100.0, 100.0),
            recipe,
        }
        .shape(tokens, bezel);

        assert_eq!(recipe, PlateRecipe::Shadowed);
        let layers = tokens.shadow.soft.len() + tokens.shadow.bevel.len();
        assert_eq!(shape.shadows.len(), 1 + layers);
        assert!(
            shape.shadows.iter().any(|shadow| shadow.inset),
            "the bevel is inset"
        );
    }

    #[test]
    fn test_chamfered_designs_cut_their_corners_by_the_container_radius() {
        let hive = design("e3-hive");
        let tokens = tokens(Theme::Dark, hive.id);

        assert_eq!(
            outline(tokens, hive),
            Outline::Chamfered {
                cut: tokens.radius.container
            }
        );
    }
}
