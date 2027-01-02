use std::any::Any;

use accesskit::{Live, Node, NodeId, Role};
use codehud_core::{Density, theme::text};
use codehud_render::{Align, Color, MeasureText, Point, Rect, Scene, Size, TextBlock};

use super::HudPlate;
use crate::{
    control::{Control, Outcome, Paint, access_rect},
    look::Look,
    state::Status,
};

/// The card that says how to start while the HUD is summoned with no chats (D119, D126):
/// `empty.noChats` in `type.body.md`, wrapped inside the density's card padding on a plate
/// `size.empty-card.width` wide, in the design's corners. Read aloud as a polite live region,
/// but no target.
#[derive(Debug, Clone, PartialEq)]
pub struct EmptyCard {
    plate: HudPlate,
    density: Density,
    status: Status,
    rect: Rect,
}

impl EmptyCard {
    /// The card on `plate` at `density`.
    #[must_use]
    pub fn new(plate: HudPlate, density: Density) -> Self {
        Self {
            plate,
            density,
            status: Status::Ready,
            rect: Rect::default(),
        }
    }

    /// Draws it on `plate` from now on.
    pub fn set_plate(&mut self, plate: HudPlate) {
        self.plate = plate;
    }

    /// Pads it for `density`; measure and place it again after.
    pub fn set_density(&mut self, density: Density) {
        self.density = density;
    }

    fn padding(&self, look: &Look) -> f32 {
        let densities = &look.tokens.density;
        match self.density {
            Density::Compact => densities.compact.card_padding,
            _ => densities.comfortable.card_padding,
        }
    }

    fn block(&self, look: &Look, origin: Point, width: f32) -> TextBlock {
        let tokens = look.tokens;
        TextBlock {
            text: text::empty_no_chats().to_owned(),
            style: tokens.type_.body.md,
            color: Color::token(tokens.hud.plate.text),
            origin,
            width: Some(width),
            align: Align::Start,
        }
    }
}

impl Control for EmptyCard {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let width = look.tokens.size.empty_card.width;
        let padding = self.padding(look);
        let wrap = (width - 2.0 * padding).max(1.0);
        let words = text.measure_text(&self.block(look, Point::default(), wrap), 1.0);
        Size::new(width, 2.0 * padding + words.height)
    }

    fn place(&mut self, rect: Rect, _look: &Look, _text: &mut dyn MeasureText) {
        self.rect = rect;
    }

    fn rect(&self) -> Rect {
        self.rect
    }

    fn status(&self) -> Status {
        self.status
    }

    fn set_status(&mut self, status: Status) {
        self.status = status;
    }

    fn activate(&mut self, _part: usize) -> Outcome {
        Outcome::Unchanged
    }

    fn takes_aim(&self) -> bool {
        false
    }

    fn takes_focus(&self) -> bool {
        false
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let padding = self.padding(look);
        let rect = self.rect;
        scene.push(self.plate.shape(rect, look.tokens, false));
        scene.push(self.block(
            look,
            Point::new(rect.x + padding, rect.y + padding),
            (rect.width - 2.0 * padding).max(1.0),
        ));
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = Node::new(Role::Label);
        node.set_value(text::empty_no_chats());
        node.set_live(Live::Polite);
        node.set_bounds(access_rect(self.rect));
        vec![(id, node)]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use codehud_core::theme::{DesignId, Theme, tokens};
    use codehud_render::{Motion, TextMeasure, TextOptions};

    use super::*;

    #[test]
    fn test_the_card_is_the_token_width_and_pads_by_density() {
        let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
        let look = Look::new(tokens, Motion::Full);
        let mut measure =
            TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false));
        let plate = HudPlate::new(DesignId::DEFAULT, true);

        let comfortable = EmptyCard::new(plate, Density::Comfortable).measure(&look, &mut measure);
        let compact = EmptyCard::new(plate, Density::Compact).measure(&look, &mut measure);

        assert_eq!(comfortable.width, tokens.size.empty_card.width);
        assert_eq!(compact.width, tokens.size.empty_card.width);
        assert!(comfortable.height > compact.height);
    }
}
