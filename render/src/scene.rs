use crate::{
    jelly::Jelly,
    shape::Shape,
    text::{IconRun, TextBlock},
};

/// A point in logical px, y down.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    /// Distance from the left.
    pub x: f32,
    /// Distance from the top.
    pub y: f32,
}

impl Point {
    /// The point at `x`, `y`.
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// A size in logical px.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    /// The width.
    pub width: f32,
    /// The height.
    pub height: f32,
}

impl Size {
    /// The size `width` by `height`.
    #[must_use]
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

/// A rectangle in logical px, y down.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    /// The left edge.
    pub x: f32,
    /// The top edge.
    pub y: f32,
    /// The width.
    pub width: f32,
    /// The height.
    pub height: f32,
}

impl Rect {
    /// The rectangle at `x`, `y` with the given size.
    #[must_use]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The square of side `size` centered on `center`.
    #[must_use]
    pub fn centered(center: Point, size: f32) -> Self {
        Self::new(center.x - size / 2.0, center.y - size / 2.0, size, size)
    }

    /// The rectangle's center.
    #[must_use]
    pub fn center(&self) -> Point {
        Point::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// This rectangle grown by `by` on every side.
    #[must_use]
    pub fn grow(&self, by: f32) -> Self {
        Self::new(
            self.x - by,
            self.y - by,
            self.width + 2.0 * by,
            self.height + 2.0 * by,
        )
    }

    /// This rectangle moved by `by`.
    #[must_use]
    pub fn offset(&self, by: Point) -> Self {
        Self::new(self.x + by.x, self.y + by.y, self.width, self.height)
    }

    /// The smallest rectangle holding both.
    #[must_use]
    pub fn union(&self, other: Self) -> Self {
        let left = self.x.min(other.x);
        let top = self.y.min(other.y);
        let right = (self.x + self.width).max(other.x + other.width);
        let bottom = (self.y + self.height).max(other.y + other.height);
        Self::new(left, top, right - left, bottom - top)
    }

    pub(crate) fn array(&self) -> [f32; 4] {
        [self.x, self.y, self.width, self.height]
    }
}

/// How a layer is placed when it is composited: scaled by `scale` and turned by `rotation`
/// about `origin`, then moved by `translate`, all in logical px. Only transform and opacity
/// animate (D035).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    /// The scale.
    pub scale: f32,
    /// The turn in radians, clockwise on screen: the working spinner's.
    pub rotation: f32,
    /// The point the scale and the turn keep in place.
    pub origin: Point,
    /// The move after scaling and turning.
    pub translate: Point,
}

impl Transform {
    /// No change.
    pub const IDENTITY: Self = Self {
        scale: 1.0,
        rotation: 0.0,
        origin: Point::new(0.0, 0.0),
        translate: Point::new(0.0, 0.0),
    };

    /// Where the turn's pivot lands: `origin` after the move.
    pub(crate) fn pivot(&self) -> Point {
        Point::new(
            self.origin.x + self.translate.x,
            self.origin.y + self.translate.y,
        )
    }

    /// `point` scaled and moved, before the turn about [`Self::pivot`].
    pub(crate) fn apply(&self, point: Point) -> Point {
        Point::new(
            self.origin.x + (point.x - self.origin.x) * self.scale + self.translate.x,
            self.origin.y + (point.y - self.origin.y) * self.scale + self.translate.y,
        )
    }
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// A group drawn once into its own texture and composited with a transform and an opacity, so
/// a fading or moving group never shows its parts through each other.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    /// The area the group draws in, in logical px.
    pub bounds: Rect,
    /// What the group holds, in the same coordinates as the scene around it.
    pub scene: Scene,
    /// Where it is composited.
    pub transform: Transform,
    /// Its opacity.
    pub opacity: f32,
    /// The scale the group is drawn at before the transform: its scale at rest, so it is sharp
    /// once the spring settles.
    pub raster_scale: f32,
}

/// How logical px map onto a texture: `(point - offset) * scale` physical px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Space {
    pub(crate) scale: f32,
    pub(crate) offset: Point,
}

impl Space {
    pub(crate) fn point(&self, point: Point) -> (f32, f32) {
        (
            (point.x - self.offset.x) * self.scale,
            (point.y - self.offset.y) * self.scale,
        )
    }

    pub(crate) fn rect(&self, rect: Rect) -> Rect {
        let (x, y) = self.point(Point::new(rect.x, rect.y));
        Rect::new(x, y, rect.width * self.scale, rect.height * self.scale)
    }
}

/// One thing a scene draws.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Item {
    /// A shape.
    Shape(Shape),
    /// A block of text.
    Text(TextBlock),
    /// A Phosphor icon.
    Icon(IconRun),
    /// Jelly orbit's merged hub, bridge and drops.
    Jelly(Jelly),
    /// A group composited as one.
    Layer(Layer),
}

impl From<Shape> for Item {
    fn from(shape: Shape) -> Self {
        Self::Shape(shape)
    }
}

impl From<TextBlock> for Item {
    fn from(text: TextBlock) -> Self {
        Self::Text(text)
    }
}

impl From<IconRun> for Item {
    fn from(icon: IconRun) -> Self {
        Self::Icon(icon)
    }
}

impl From<Jelly> for Item {
    fn from(jelly: Jelly) -> Self {
        Self::Jelly(jelly)
    }
}

impl From<Layer> for Item {
    fn from(layer: Layer) -> Self {
        Self::Layer(layer)
    }
}

/// What to draw, bottom first, in logical px.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Scene {
    items: Vec<Item>,
}

impl Scene {
    /// An empty scene.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `item` on top of what the scene holds.
    pub fn push(&mut self, item: impl Into<Item>) {
        self.items.push(item.into());
    }

    /// The items, bottom first.
    #[must_use]
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Whether any shape, in any layer, is glass.
    #[must_use]
    pub fn has_glass(&self) -> bool {
        self.items.iter().any(|item| match item {
            Item::Shape(shape) => shape.glass,
            Item::Layer(layer) => layer.scene.has_glass(),
            _ => false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::Outline;

    #[test]
    fn test_transform_scales_about_its_origin_then_moves() {
        let transform = Transform {
            scale: 2.0,
            origin: Point::new(10.0, 10.0),
            translate: Point::new(1.0, 0.0),
            ..Transform::IDENTITY
        };

        assert_eq!(
            transform.apply(Point::new(20.0, 10.0)),
            Point::new(31.0, 10.0)
        );
        assert_eq!(transform.pivot(), Point::new(11.0, 10.0));
    }

    #[test]
    fn test_has_glass_looks_inside_layers() {
        let plate = || Shape::new(Rect::new(0.0, 0.0, 10.0, 10.0), Outline::Circle);
        let mut inner = Scene::new();
        inner.push(plate().glass());
        let mut scene = Scene::new();
        scene.push(plate());
        assert!(!scene.has_glass());

        scene.push(Layer {
            bounds: Rect::new(0.0, 0.0, 10.0, 10.0),
            scene: inner,
            transform: Transform::IDENTITY,
            opacity: 1.0,
            raster_scale: 1.0,
        });

        assert!(scene.has_glass());
    }

    #[test]
    fn test_union_holds_both_rectangles() {
        let union = Rect::new(0.0, 0.0, 10.0, 10.0).union(Rect::new(5.0, -5.0, 10.0, 10.0));

        assert_eq!(union, Rect::new(0.0, -5.0, 15.0, 15.0));
    }
}
