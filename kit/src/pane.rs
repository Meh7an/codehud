use std::time::Instant;

use codehud_render::{Point, Rect, Scene};

use crate::{control::contains, controls::ScrollBar, look::Look};

/// A scrolling area of a window (D113). Its controls are placed as if it were not scrolled;
/// they are drawn, hit and read moved up by its scroll, inside its view, with the thin bar
/// (D095) at its right edge.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pane {
    view: Rect,
    content_height: f32,
    scroll: f32,
    bar: ScrollBar,
    hold: Option<f32>,
}

impl Pane {
    pub(crate) fn new(look: &Look, now: Instant) -> Self {
        let mut bar = ScrollBar::new(now);
        bar.set_look(look);
        Self {
            view: Rect::default(),
            content_height: 0.0,
            scroll: 0.0,
            bar,
            hold: None,
        }
    }

    pub(crate) fn set_look(&mut self, look: &Look) {
        self.bar.set_look(look);
    }

    /// Shows `view` of content `content_height` tall, keeping the scroll inside it.
    pub(crate) fn place(&mut self, view: Rect, content_height: f32) {
        self.view = view;
        self.content_height = content_height;
        self.scroll = self.scroll.min(self.max_scroll());
    }

    pub(crate) fn view(&self) -> Rect {
        self.view
    }

    pub(crate) fn scroll(&self) -> f32 {
        self.scroll
    }

    pub(crate) fn max_scroll(&self) -> f32 {
        (self.content_height - self.view.height).max(0.0)
    }

    /// The content in view, where its controls were placed.
    pub(crate) fn shown(&self) -> Rect {
        self.view.offset(Point::new(0.0, self.scroll))
    }

    /// `point` in the window as a point where the controls were placed.
    pub(crate) fn content_point(&self, point: Point) -> Point {
        Point::new(point.x, point.y + self.scroll)
    }

    /// `rect` where the controls were placed as a rectangle in the window.
    pub(crate) fn window_rect(&self, rect: Rect) -> Rect {
        rect.offset(Point::new(0.0, -self.scroll))
    }

    /// Scrolls to `to`, in whole px inside the content; whether it moved.
    pub(crate) fn scroll_to(&mut self, to: f32, now: Instant) -> bool {
        let to = to.clamp(0.0, self.max_scroll()).round();
        if (to - self.scroll).abs() < f32::EPSILON {
            return false;
        }
        self.scroll = to;
        self.bar.scrolled(now);
        true
    }

    /// Scrolls by `by`; whether it moved.
    pub(crate) fn scroll_by(&mut self, by: f32, now: Instant) -> bool {
        self.scroll_to(self.scroll + by, now)
    }

    /// A page: the view less `margin`, so a line of the last page stays in view.
    pub(crate) fn page(&self, margin: f32) -> f32 {
        (self.view.height - margin).max(margin)
    }

    /// Scrolls the least that shows `rect` with `margin` around it, its top first when it is
    /// taller than the view; whether it moved.
    pub(crate) fn reveal(&mut self, rect: Rect, margin: f32, now: Instant) -> bool {
        let top = rect.y - margin - self.view.y;
        let bottom = rect.y + rect.height + margin - self.view.y - self.view.height;
        if top < self.scroll {
            self.scroll_to(top, now)
        } else if bottom > self.scroll {
            self.scroll_to(bottom.min(top), now)
        } else {
            false
        }
    }

    fn bar_rects(&self) -> Option<(Rect, Rect)> {
        self.bar.rects(
            self.view.x + self.view.width,
            self.view.y,
            self.view.height,
            self.content_height,
            self.scroll,
            self.max_scroll(),
        )
    }

    /// Takes a press at `point` on the strip the bar lies in, holding the thumb for the drag
    /// that follows (D095); whether it took it.
    pub(crate) fn grab(&mut self, point: Point, now: Instant) -> bool {
        let Some((track, thumb)) = self.bar_rects() else {
            return false;
        };
        let right = self.view.x + self.view.width;
        let left = track.x - (right - track.x - track.width);
        let strip = Rect::new(left, self.view.y, right - left, self.view.height);
        if !contains(strip, point) {
            return false;
        }
        self.hold = Some(ScrollBar::hold(thumb, point.y));
        self.drag(point, now);
        true
    }

    pub(crate) fn drag(&mut self, point: Point, now: Instant) {
        let (Some(hold), Some((track, thumb))) = (self.hold, self.bar_rects()) else {
            return;
        };
        let to = ScrollBar::dragged(track, thumb, hold, point.y, self.max_scroll());
        self.scroll_to(to, now);
    }

    pub(crate) fn release(&mut self) {
        self.hold = None;
    }

    /// Fades the bar toward shown while `pointer_over` the pane, held or lately scrolled.
    pub(crate) fn sync(&mut self, look: &Look, pointer_over: bool, now: Instant) {
        let wanted = pointer_over || self.hold.is_some();
        self.bar.sync(look, self.max_scroll() > 0.0, wanted, now);
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.bar.deadline()
    }

    pub(crate) fn animating(&self, now: Instant) -> bool {
        self.bar.animating(now)
    }

    pub(crate) fn paint_bar(&self, scene: &mut Scene, look: &Look, now: Instant) {
        self.bar.paint(scene, self.bar_rects(), look, now);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use codehud_core::theme::{DesignId, Theme, tokens};
    use codehud_render::Motion;

    use super::*;

    fn pane(now: Instant) -> Pane {
        let look = Look::new(tokens(Theme::Light, DesignId::DEFAULT), Motion::Full);
        let mut pane = Pane::new(&look, now);
        pane.place(Rect::new(200.0, 0.0, 520.0, 300.0), 1000.0);
        pane
    }

    #[test]
    fn test_scrolling_stays_inside_the_content_in_whole_px() {
        let now = Instant::now();
        let mut pane = pane(now);

        assert!(pane.scroll_to(40.4, now));
        assert_eq!(pane.scroll(), 40.0);
        assert!(pane.scroll_by(5000.0, now));
        assert_eq!(pane.scroll(), 700.0);
        assert!(!pane.scroll_by(10.0, now));
        assert!(pane.scroll_to(-3.0, now));
        assert_eq!(pane.scroll(), 0.0);
        pane.place(Rect::new(200.0, 0.0, 520.0, 300.0), 200.0);
        assert_eq!(pane.max_scroll(), 0.0);
    }

    #[test]
    fn test_reveal_scrolls_the_least_that_shows_the_rect_with_its_margin() {
        let now = Instant::now();
        let mut pane = pane(now);

        assert!(!pane.reveal(Rect::new(240.0, 100.0, 200.0, 40.0), 32.0, now));
        assert!(pane.reveal(Rect::new(240.0, 500.0, 200.0, 40.0), 32.0, now));
        assert_eq!(pane.scroll(), 272.0);
        assert!(pane.reveal(Rect::new(240.0, 100.0, 200.0, 40.0), 32.0, now));
        assert_eq!(pane.scroll(), 68.0);
        assert!(pane.reveal(Rect::new(240.0, 600.0, 200.0, 400.0), 32.0, now));
        assert_eq!(pane.scroll(), 568.0);
    }

    #[test]
    fn test_the_bar_strip_takes_a_press_and_a_drag_moves_the_scroll() {
        let now = Instant::now();
        let mut pane = pane(now);
        let right = pane.view().x + pane.view().width;

        assert!(!pane.grab(Point::new(right - 40.0, 100.0), now));
        assert!(pane.grab(Point::new(right - 3.0, 299.0), now));
        assert_eq!(pane.scroll(), 700.0);
        pane.drag(
            Point::new(right - 3.0, -50.0),
            now + Duration::from_millis(16),
        );
        assert_eq!(pane.scroll(), 0.0);
        pane.release();
        pane.drag(Point::new(right - 3.0, 299.0), now);
        assert_eq!(pane.scroll(), 0.0);
    }
}
