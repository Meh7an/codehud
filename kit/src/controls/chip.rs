use std::any::Any;

use accesskit::{Action, Node, NodeId, Role};
use codehud_core::theme::IconWeight;
use codehud_render::{
    BoxShadow, Color, Fill, Icon, IconRun, MeasureText, Outline, Point, Rect, Scene, Shape, Size,
};

use super::{centered_top, cursor_outline, line, measure_line};
use crate::{
    control::{Control, Outcome, Paint, access_rect, outline, outline_reach, scaled},
    look::Look,
    state::{State, Status, Visual},
};

/// A HUD chip (the sheet's `.chip`): a short label, after an icon if it has one, on a rounded
/// `hud.chip.color` plate `density.comfortable.answer-height` tall, such as the composer's
/// Say it. A primary chip (`.chip-primary`), such as Send reply, is the plate's text color
/// with the plate's color on it. A listening chip (`.listening`) is the microphone taking
/// speech; it still takes presses, to stop.
#[derive(Debug, Clone, PartialEq)]
pub struct Chip {
    label: String,
    icon: Option<(Icon, IconWeight)>,
    primary: bool,
    listening: bool,
    status: Status,
    rect: Rect,
    label_height: f32,
}

impl Chip {
    /// A chip reading `label`.
    #[must_use]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            primary: false,
            listening: false,
            status: Status::Ready,
            rect: Rect::default(),
            label_height: 0.0,
        }
    }

    /// Puts `icon` before the label, in `weight` (the active design's).
    #[must_use]
    pub fn icon(mut self, icon: Icon, weight: IconWeight) -> Self {
        self.icon = Some((icon, weight));
        self
    }

    /// Makes it the primary chip.
    #[must_use]
    pub fn primary(mut self) -> Self {
        self.primary = true;
        self
    }

    /// Changes what it reads (Say it, Listening); place it again after.
    pub fn set_label(&mut self, label: impl Into<String>) {
        self.label = label.into();
    }

    /// What it reads.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Draws it as the microphone listening, or not.
    pub fn set_listening(&mut self, listening: bool) {
        self.listening = listening;
    }

    fn icon_room(&self, look: &Look) -> f32 {
        let tokens = look.tokens;
        self.icon
            .map_or(0.0, |_| tokens.icon.size.sm + tokens.space.inline.xs)
    }
}

impl Control for Chip {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        let label = measure_line(text, &self.label, tokens.type_.label.md).width;
        Size::new(
            2.0 * tokens.space.inset.sm + self.icon_room(look) + label,
            tokens.density.comfortable.answer_height,
        )
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        self.rect = rect;
        self.label_height = measure_line(text, &self.label, look.tokens.type_.label.md).height;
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
        Outcome::Acted
    }

    fn scales_when_pressed(&self) -> bool {
        true
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let hud = &tokens.hud;
        let visual = paint.visual(0);
        let state = visual.state();
        let radius = tokens.radius.control;
        let rect = self.rect;
        let listening = self.listening && state != State::Disabled;
        let (fill, ink) = match state {
            State::Disabled => (None, tokens.color.fg.disabled),
            _ if listening => (Some(hud.chip.hover), hud.plate.text),
            _ if self.primary => (Some(hud.plate.text), hud.plate.color),
            State::Aimed => (Some(hud.plate.text), hud.plate.color),
            State::Pressed | State::PointerOver => (Some(hud.chip.hover), hud.plate.text),
            _ => (Some(hud.chip.color), hud.plate.text),
        };
        let mut plate = Shape::new(rect, Outline::Rounded { radius })
            .fill(fill.map_or(Fill::None, |fill| Fill::Solid(Color::token(fill))));
        if state == State::Disabled {
            plate = plate.shadow(BoxShadow::ring(
                Color::token(tokens.color.border.subtle),
                tokens.border.width.thin,
            ));
        } else if listening {
            plate = plate.shadow(BoxShadow::ring(
                Color::token(hud.plate.text),
                tokens.border.width.focus,
            ));
        }
        let ink = Color::token(ink);
        let mut left = rect.x + tokens.space.inset.sm;
        let glyph = self.icon.map(|(icon, weight)| {
            let size = tokens.icon.size.sm;
            let run = IconRun {
                icon,
                weight,
                rect: Rect::new(left, centered_top(rect, size), size, size),
                color: ink,
            };
            left += self.icon_room(look);
            run
        });
        let label = line(
            &self.label,
            tokens.type_.label.md,
            ink,
            Point::new(left, centered_top(rect, self.label_height)),
        );
        scaled(scene, rect, outline_reach(look), paint.scale(0), |scene| {
            if state == State::Aimed {
                scene.push(outline(
                    rect,
                    radius,
                    hud.mark.rim,
                    0.0,
                    Color::token(hud.mark.rim_color),
                ));
            }
            scene.push(plate);
            if let Some(glyph) = glyph {
                scene.push(glyph);
            }
            scene.push(label);
            let ring = Visual {
                aimed: false,
                ..visual
            };
            cursor_outline(scene, rect, radius, ring, look);
        });
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = Node::new(Role::Button);
        node.set_label(self.label.as_str());
        node.set_bounds(access_rect(self.rect));
        if self.status == Status::Disabled {
            node.set_disabled();
        }
        if self.status.takes_input() {
            node.add_action(Action::Click);
        }
        node.add_action(Action::Focus);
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
    use std::time::Instant;

    use codehud_core::theme::{DESIGNS, DesignId, Theme, text, tokens};
    use codehud_render::{Motion, TextMeasure, TextOptions};

    use super::*;
    use crate::{Click, Event, Kit, PointerEvent};

    fn pressed(listening: bool, status: Status) -> Vec<Event> {
        let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
        let mut measure =
            TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false));
        let mut kit = Kit::new(Look::new(tokens, Motion::Full));
        let weight = DESIGNS[DesignId::DEFAULT as usize].icon_weight;
        let mut chip = Chip::new(text::composer_say_it()).icon(Icon::Microphone, weight);
        chip.set_listening(listening);
        let id = kit.add(chip);
        let now = Instant::now();
        kit.set_status(id, status, now);
        let size = kit.measure(id, &mut measure);
        let rect = Rect::new(0.0, 0.0, size.width, size.height);
        kit.place(id, rect, &mut measure);
        kit.pointer(PointerEvent::Down(Click::single(rect.center())), now);
        kit.pointer(PointerEvent::Up(rect.center()), now)
    }

    #[test]
    fn test_a_listening_chip_still_takes_a_press_to_stop() {
        let listening = pressed(true, Status::Ready);
        let disabled = pressed(false, Status::Disabled);

        assert_eq!(listening.len(), 1);
        assert!(matches!(listening[0], Event::Activated(_)));
        assert_eq!(disabled, Vec::new());
    }

    #[test]
    fn test_a_chip_is_as_tall_as_an_answer_and_fits_its_label() {
        let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
        let look = Look::new(tokens, Motion::Full);
        let mut measure =
            TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false));
        let weight = DESIGNS[DesignId::DEFAULT as usize].icon_weight;

        let plain = Chip::new(text::composer_say_it()).measure(&look, &mut measure);
        let with_icon = Chip::new(text::composer_say_it())
            .icon(Icon::Microphone, weight)
            .measure(&look, &mut measure);

        assert_eq!(plain.height, tokens.density.comfortable.answer_height);
        assert!(
            (with_icon.width - plain.width - tokens.icon.size.sm - tokens.space.inline.xs).abs()
                < 0.01
        );
    }
}
