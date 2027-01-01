use std::time::{Duration, Instant};

use codehud_render::{Color, Fill, Layer, Outline, Rect, Scene, Shape, Transform, Transition};

use crate::look::Look;

/// The thin bar of a box that scrolls (`size.scrollbar.*`, D095): shown while the box is
/// pointed at, focused or scrolling, then faded out `timing.scrollbar-linger` after the last
/// scroll.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ScrollBar {
    width: f32,
    inset: f32,
    min_length: f32,
    linger: Duration,
    linger_until: Option<Instant>,
    fade: Transition,
}

impl ScrollBar {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            width: 0.0,
            inset: 0.0,
            min_length: 0.0,
            linger: Duration::ZERO,
            linger_until: None,
            fade: Transition::at_rest(0.0, now),
        }
    }

    /// Takes its sizes and linger from `look`.
    pub(crate) fn set_look(&mut self, look: &Look) {
        let tokens = look.tokens;
        self.width = tokens.size.scrollbar.width;
        self.inset = tokens.size.scrollbar.inset;
        self.min_length = tokens.size.scrollbar.min_length;
        self.linger = tokens.timing.scrollbar_linger;
    }

    /// The box scrolled at `now`: the bar stays shown a while.
    pub(crate) fn scrolled(&mut self, now: Instant) {
        self.linger_until = Some(now + self.linger);
    }

    /// Fades toward shown or hidden; `wanted` is whether the box asks for it besides a recent
    /// scroll.
    pub(crate) fn sync(&mut self, look: &Look, scrolls: bool, wanted: bool, now: Instant) {
        if self.linger_until.is_some_and(|until| now >= until) {
            self.linger_until = None;
        }
        let shown = scrolls && (wanted || self.linger_until.is_some());
        let target = if shown { 1.0 } else { 0.0 };
        if (self.fade.target() - target).abs() > f32::EPSILON {
            self.fade = self.fade.retarget(target, look.effects, now);
        }
    }

    /// When it next needs a sync.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.linger_until
    }

    /// Whether it is fading at `now`.
    pub(crate) fn animating(&self, now: Instant) -> bool {
        !self.fade.is_done(now)
    }

    /// The track and thumb for a view `view_height` tall at `top`, showing `content_height` of
    /// content scrolled down by `scroll` of `max_scroll`, against the inside of `right`.
    pub(crate) fn rects(
        &self,
        right: f32,
        top: f32,
        view_height: f32,
        content_height: f32,
        scroll: f32,
        max_scroll: f32,
    ) -> Option<(Rect, Rect)> {
        if max_scroll <= 0.0 {
            return None;
        }
        let track = Rect::new(
            right - self.inset - self.width,
            top + self.inset,
            self.width,
            (view_height - 2.0 * self.inset).max(0.0),
        );
        let length = (track.height * view_height / content_height)
            .max(self.min_length)
            .min(track.height);
        let travel = track.height - length;
        let thumb_top = track.y + travel * scroll / max_scroll;
        Some((track, Rect::new(track.x, thumb_top, track.width, length)))
    }

    /// Where a drag holds `thumb` when the pointer goes down at `y`: the pressed spot on the
    /// thumb, else its middle (the thumb jumps there).
    pub(crate) fn hold(thumb: Rect, y: f32) -> f32 {
        if y >= thumb.y && y < thumb.y + thumb.height {
            y - thumb.y
        } else {
            thumb.height / 2.0
        }
    }

    /// The scroll, out of `max_scroll`, that puts `thumb` held `hold` from its top under `y`.
    pub(crate) fn dragged(track: Rect, thumb: Rect, hold: f32, y: f32, max_scroll: f32) -> f32 {
        let travel = (track.height - thumb.height).max(1.0);
        ((y - hold - track.y) / travel).clamp(0.0, 1.0) * max_scroll
    }

    /// Draws the thumb at its fade's opacity at `now`.
    pub(crate) fn paint(
        &self,
        scene: &mut Scene,
        rects: Option<(Rect, Rect)>,
        look: &Look,
        now: Instant,
    ) {
        let opacity = self.fade.value(now).clamp(0.0, 1.0);
        let Some((track, thumb)) = rects.filter(|_| opacity > 0.001) else {
            return;
        };
        let tokens = look.tokens;
        let mut bar = Scene::new();
        bar.push(
            Shape::new(
                thumb,
                Outline::Rounded {
                    radius: tokens.radius.full,
                },
            )
            .fill(Fill::Solid(Color::token(tokens.color.fg.subtle))),
        );
        scene.push(Layer {
            bounds: track,
            scene: bar,
            transform: Transform::IDENTITY,
            opacity,
            raster_scale: 1.0,
        });
    }
}
