use std::{any::Any, time::Instant};

use accesskit::{Node, NodeId};
use codehud_render::{
    BoxShadow, Color, Fill, Layer, MeasureText, Outline, Point, Rect, Scene, Shape, Size, Transform,
};

use crate::{
    look::Look,
    state::{Status, Visual},
};

/// One control of the kit. Its owner sets its [`Status`]; the [`Kit`](crate::Kit) holding it
/// tracks the pointer, the cursor and presses, and asks it to place, draw and describe itself.
pub trait Control: Any {
    /// The size it takes at rest, from its content.
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size;

    /// Lays it out in `rect`, in logical px of the window's content.
    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText);

    /// Where it was placed.
    fn rect(&self) -> Rect;

    /// The areas the pointer and the cursor tell apart: one for most controls, one per segment
    /// of a segmented control. Each is a part's index.
    fn parts(&self) -> Vec<Rect> {
        vec![self.rect()]
    }

    /// The part the cursor lands on when it arrives: the selected segment, else the first.
    fn entry_part(&self) -> usize {
        0
    }

    /// What its owner says about it.
    fn status(&self) -> Status;

    /// Sets what its owner says about it.
    fn set_status(&mut self, status: Status);

    /// The line its owner shows with it, such as why it is disabled or what failed; read as
    /// its description.
    fn note(&self) -> Option<&str> {
        None
    }

    /// Acts on `part` (a click, Return, Space or the confirm button).
    fn activate(&mut self, part: usize) -> Outcome;

    /// Whether a press shrinks it (`motion.control.press-scale`): buttons, tiles and cards;
    /// the others mark a press by color or shape.
    fn scales_when_pressed(&self) -> bool {
        false
    }

    /// Draws it, in the state `paint` gives each part.
    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>);

    /// Its AccessKit nodes: its own first, with `id`, then one per part when parts are told
    /// apart, with the ids `children` gives in order.
    fn nodes(&self, id: NodeId, children: &[NodeId], paint: &Paint<'_>) -> Vec<(NodeId, Node)>;

    /// For downcasting to the control's own type.
    fn as_any(&self) -> &dyn Any;

    /// For downcasting to the control's own type.
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// What using a control did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Outcome {
    /// It acted: a button pressed, a sidebar item picked.
    Acted,
    /// Its value changed: a switch turned, another segment picked.
    Changed,
    /// Nothing: the segment picked was already selected.
    Unchanged,
}

/// What a control draws with in one frame: the look, the time, and each part's state and
/// scale.
#[derive(Debug, Clone, Copy)]
pub struct Paint<'a> {
    /// The window's look.
    pub look: &'a Look,
    /// The frame's time, for the working spinner.
    pub now: Instant,
    pub(crate) visuals: &'a [Visual],
    pub(crate) scales: &'a [f32],
    pub(crate) working_since: Instant,
}

impl Paint<'_> {
    /// The state of `part`.
    #[must_use]
    pub fn visual(&self, part: usize) -> Visual {
        self.visuals.get(part).copied().unwrap_or_default()
    }

    /// The scale `part` is drawn at now: aimed or pressed, on its way there or at rest.
    #[must_use]
    pub fn scale(&self, part: usize) -> f32 {
        self.scales.get(part).copied().unwrap_or(1.0)
    }

    /// The working spinner's turn now, in radians, counted from when the control started
    /// working; 0 when motion is reduced or off.
    #[must_use]
    pub fn spin(&self) -> f32 {
        let turn = self.look.spin.as_secs_f32();
        if turn <= 0.0 {
            return 0.0;
        }
        let elapsed = self
            .now
            .saturating_duration_since(self.working_since)
            .as_secs_f32();
        (elapsed / turn).fract() * std::f32::consts::TAU
    }
}

/// The outline an aimed or focused part draws: `width` wide, `offset` outside `rect`, following
/// its corner radius as CSS `outline` does.
pub(crate) fn outline(rect: Rect, radius: f32, width: f32, offset: f32, color: Color) -> Shape {
    Shape::new(
        rect.grow(offset + width),
        Outline::Rounded {
            radius: radius + offset + width,
        },
    )
    .fill(Fill::None)
    .shadow(BoxShadow::ring(color, width))
}

/// How far an aimed or focused part draws past its rectangle.
pub(crate) fn outline_reach(look: &Look) -> f32 {
    let tokens = look.tokens;
    (tokens.border.width.focus + tokens.dimension._2)
        .max(tokens.focus.ring.width + tokens.focus.ring.offset)
}

/// Draws what `draw` adds into `scene`, scaled by `scale` about the center of `rect` when it is
/// not 1, through a layer that holds `rect` grown by `reach`.
pub(crate) fn scaled(
    scene: &mut Scene,
    rect: Rect,
    reach: f32,
    scale: f32,
    draw: impl FnOnce(&mut Scene),
) {
    if (scale - 1.0).abs() < 1e-4 {
        draw(scene);
        return;
    }
    let mut inner = Scene::new();
    draw(&mut inner);
    scene.push(Layer {
        bounds: rect.grow(reach),
        scene: inner,
        transform: Transform {
            scale,
            origin: rect.center(),
            ..Transform::IDENTITY
        },
        opacity: 1.0,
        raster_scale: scale.max(1.0),
    });
}

/// The AccessKit rectangle of `rect`, in logical px; the window's root node scales them.
pub(crate) fn access_rect(rect: Rect) -> accesskit::Rect {
    accesskit::Rect {
        x0: f64::from(rect.x),
        y0: f64::from(rect.y),
        x1: f64::from(rect.x + rect.width),
        y1: f64::from(rect.y + rect.height),
    }
}

/// Whether `point` lies in `rect`.
pub(crate) fn contains(rect: Rect, point: Point) -> bool {
    point.x >= rect.x
        && point.y >= rect.y
        && point.x < rect.x + rect.width
        && point.y < rect.y + rect.height
}
