use codehud_core::theme::{DESIGNS, Design, DesignId, IconWeight, Tokens};
use codehud_render::{Outline, Plate, PlateRecipe, Rect, Shape};

/// How a HUD part's plate is drawn: the active design's recipe, glass only where a blur backs
/// it (D078), with the design's corners or as a pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HudPlate {
    /// The active design.
    pub design: DesignId,
    /// The recipe its plates draw with.
    pub recipe: PlateRecipe,
}

impl HudPlate {
    /// The plate of `design`, glass when `blur` backs it.
    #[must_use]
    pub fn new(design: DesignId, blur: bool) -> Self {
        Self {
            design,
            recipe: PlateRecipe::for_design(info(design), blur),
        }
    }

    /// The icon weight of the design (D020).
    #[must_use]
    pub fn icon_weight(&self) -> IconWeight {
        info(self.design).icon_weight
    }

    /// The plate in `rect` (rim outside it), a pill (`radius.pill`) or in the design's corners.
    pub(crate) fn shape(&self, rect: Rect, tokens: &Tokens, pill: bool) -> Shape {
        let mut shape = Plate {
            rect,
            recipe: self.recipe,
        }
        .shape(tokens, info(self.design));
        if pill {
            shape.outline = Outline::Rounded {
                radius: tokens.radius.pill,
            };
        }
        shape
    }

    /// How far the plate draws past its box: its rim.
    pub(crate) fn reach(tokens: &Tokens) -> f32 {
        tokens.hud.mark.rim
    }
}

fn info(design: DesignId) -> &'static Design {
    &DESIGNS[design as usize]
}
