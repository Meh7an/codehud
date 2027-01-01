use std::time::Instant;

use codehud_core::{InputEvent, theme::text};
use codehud_kit::{
    Button, Control, Event, Id, Kit, Look, PointerEvent, SetupSteps, Text, TextKind,
    accesskit::{ActionRequest, TreeUpdate},
};
use codehud_render::{Color, MeasureText, Rect, Scene, Size};

use crate::plain;

/// The Setup window's frame (D112): the four steps along the top, the step's title, its body
/// and its buttons at the bottom right, `size.window.setup-width` by `size.window.height` on
/// every step. M5.6 fills the steps; the frame lays them out and hands back what happened.
#[derive(Debug)]
pub struct SetupWindow {
    kit: Kit,
    size: Size,
    steps: Id,
    title: Id,
    body: Vec<Id>,
    actions: Vec<Id>,
}

impl SetupWindow {
    /// The frame on its first step, titled with that step's name, drawn with `look`. Give it
    /// its size with [`Self::resize`] before drawing.
    #[must_use]
    pub fn new(look: Look) -> Self {
        let mut kit = Kit::new(look);
        let names = [
            text::setup_step_find(),
            text::setup_step_connect(),
            text::setup_step_try(),
            text::setup_step_games(),
        ];
        let steps = kit.add(SetupSteps::new(names.map(str::to_owned).to_vec()));
        let title = kit.add(Text::new(TextKind::Title, text::setup_step_find()));
        Self {
            kit,
            size: Size::default(),
            steps,
            title,
            body: Vec::new(),
            actions: Vec::new(),
        }
    }

    /// The size it keeps on every step (D112).
    #[must_use]
    pub fn size(&self) -> Size {
        let window = &self.kit.look().tokens.size.window;
        Size::new(window.setup_width, window.height)
    }

    /// The window's controls.
    #[must_use]
    pub fn kit(&self) -> &Kit {
        &self.kit
    }

    /// The window's controls, to change a body part or a button.
    pub fn kit_mut(&mut self) -> &mut Kit {
        &mut self.kit
    }

    /// Makes step `index` current under `title`; lay it out again after.
    pub fn set_step(&mut self, index: usize, title: impl Into<String>) {
        if let Some(steps) = self.kit.control_mut::<SetupSteps>(self.steps) {
            steps.set_current(index);
        }
        if let Some(block) = self.kit.control_mut::<Text>(self.title) {
            block.set_text(title);
        }
    }

    /// Adds `control` under the title, after the body's other parts; lay it out again after.
    pub fn add_body(&mut self, control: impl Control) -> Id {
        let id = self.kit.add(control);
        self.body.push(id);
        id
    }

    /// Adds `button` to the right of the others at the bottom right; lay it out again after.
    pub fn add_action(&mut self, button: Button) -> Id {
        let id = self.kit.add(button);
        self.actions.push(id);
        id
    }

    /// Lays the window out at `size`, in logical px, as the windows page's `.win-body`.
    pub fn resize(&mut self, size: Size, text: &mut dyn MeasureText) {
        self.size = size;
        self.layout(text);
    }

    /// Draws with `look` from now on: the system's theme, contrast or motion changed.
    pub fn set_look(&mut self, look: Look, text: &mut dyn MeasureText, now: Instant) {
        self.kit.set_look(look, text, now);
        self.layout(text);
    }

    /// Handles a key, typed text or a controller event.
    pub fn input(
        &mut self,
        event: &InputEvent,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Vec<Event> {
        self.kit.input(event, text, now)
    }

    /// Handles pointer input.
    pub fn pointer(&mut self, event: PointerEvent, now: Instant) -> Vec<Event> {
        self.kit.pointer(event, now)
    }

    /// Acts on an AccessKit request.
    pub fn action(
        &mut self,
        request: &ActionRequest,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Vec<Event> {
        self.kit.action(request, text, now)
    }

    /// Runs what is due by `now`.
    pub fn tick(&mut self, now: Instant) -> Vec<Event> {
        self.kit.tick(now)
    }

    /// When [`Self::tick`] next has something to do.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        self.kit.next_deadline()
    }

    /// Whether a frame drawn at `now` differs from the last one.
    #[must_use]
    pub fn animating(&self, now: Instant) -> bool {
        self.kit.animating(now)
    }

    /// Where the input method shows its candidates, if a field wants typing.
    #[must_use]
    pub fn text_input(&self) -> Option<Rect> {
        self.kit.text_input()
    }

    /// The window's AccessKit tree; `scale` maps logical px to the window's physical px.
    #[must_use]
    pub fn accessibility(&self, scale: f64) -> TreeUpdate {
        self.kit.accessibility(scale)
    }

    /// Draws the window's background and its controls at `now`.
    pub fn paint(&self, scene: &mut Scene, now: Instant) {
        let colors = &self.kit.look().tokens.color;
        scene.push(plain(
            Rect::new(0.0, 0.0, self.size.width, self.size.height),
            Color::token(colors.bg.default),
        ));
        self.kit.paint(scene, now);
    }

    fn layout(&mut self, text: &mut dyn MeasureText) {
        let tokens = self.kit.look().tokens;
        let margin = tokens.space.layout.window_margin;
        let gap = tokens.space.stack.md;
        let width = (self.size.width - 2.0 * margin).max(0.0);
        let mut top = margin;
        let steps = self.kit.measure(self.steps, text);
        self.kit.place(
            self.steps,
            Rect::new(margin, top, steps.width, steps.height),
            text,
        );
        top += steps.height;
        for id in std::iter::once(self.title).chain(self.body.clone()) {
            top += gap;
            let height = match self.kit.control::<Text>(id) {
                Some(block) => block.height_for(width, self.kit.look(), text),
                None => self.kit.measure(id, text).height,
            };
            self.kit
                .place(id, Rect::new(margin, top, width, height), text);
            top += height;
        }
        let mut right = self.size.width - margin;
        let bottom = self.size.height - margin;
        let between = tokens.space.inline.sm;
        for id in self.actions.clone().into_iter().rev() {
            let size = self.kit.measure(id, text);
            right -= size.width;
            let rect = Rect::new(right, bottom - size.height, size.width, size.height);
            self.kit.place(id, rect, text);
            right -= between;
        }
    }
}

#[cfg(test)]
mod tests {
    use codehud_core::theme::{DesignId, Theme, tokens};
    use codehud_kit::ButtonKind;
    use codehud_render::{Motion, TextMeasure, TextOptions};

    use super::*;

    #[test]
    fn test_the_frame_keeps_its_size_and_pins_its_buttons_bottom_right() {
        let tokens = tokens(Theme::Light, DesignId::DEFAULT);
        let mut text = TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false));
        let mut window = SetupWindow::new(Look::new(tokens, Motion::Full));
        let back = window.add_action(Button::new(text::setup_back(), ButtonKind::Secondary));
        let next = window.add_action(Button::new(text::setup_continue(), ButtonKind::Primary));
        let size = window.size();

        window.resize(size, &mut text);

        let margin = tokens.space.layout.window_margin;
        let rect = |id| window.kit().control::<Button>(id).expect("button").rect();
        assert_eq!(size, Size::new(560.0, 600.0));
        assert_eq!(rect(next).x + rect(next).width, 560.0 - margin);
        assert_eq!(rect(next).y + rect(next).height, 600.0 - margin);
        let between = tokens.space.inline.sm;
        assert_eq!(rect(back).x + rect(back).width + between, rect(next).x);
    }

    #[test]
    fn test_a_new_step_moves_the_steps_and_retitles_the_window() {
        let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
        let mut window = SetupWindow::new(Look::new(tokens, Motion::Full));

        window.set_step(3, text::setup_games_title());

        let kit = window.kit();
        let steps = kit.control::<SetupSteps>(window.steps).expect("steps");
        let title = kit.control::<Text>(window.title).expect("title");
        assert_eq!(steps.current(), 3);
        assert_eq!(title.text(), text::setup_games_title());
    }
}
