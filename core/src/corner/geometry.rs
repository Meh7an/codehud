use codehud_theme::Tokens;

use crate::settings::{Corner, Density, General};

/// A point in logical px, y going down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Distance from the left.
    pub x: f64,
    /// Distance from the top.
    pub y: f64,
}

/// A size in logical px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    /// The width.
    pub width: f64,
    /// The height.
    pub height: f64,
}

/// A rectangle in logical px, y going down, so `origin` is its top-left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// The top-left corner.
    pub origin: Point,
    /// The size.
    pub size: Size,
}

impl Rect {
    /// The rectangle at `x`, `y` with `width` and `height`.
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            origin: Point { x, y },
            size: Size { width, height },
        }
    }

    /// The left edge.
    pub const fn left(&self) -> f64 {
        self.origin.x
    }

    /// The top edge.
    pub const fn top(&self) -> f64 {
        self.origin.y
    }

    /// The right edge.
    pub fn right(&self) -> f64 {
        self.origin.x + self.size.width
    }

    /// The bottom edge.
    pub fn bottom(&self) -> f64 {
        self.origin.y + self.size.height
    }
}

/// A display as the system reports it, in the system's logical coordinates with y going down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Display {
    /// The whole display.
    pub frame: Rect,
    /// The part windows may use: without the menu bar, the Dock or the taskbar.
    pub visible: Rect,
    /// Whether this is the main display, the one with the menu bar or the taskbar.
    pub main: bool,
}

/// The display the corner window sits on: the main display (Mehran, M3.1), else the first one
/// the system lists; `None` when there is no display.
pub fn main_display(displays: &[Display]) -> Option<&Display> {
    displays
        .iter()
        .find(|display| display.main)
        .or_else(|| displays.first())
}

/// The side of the square the open ring needs at `density`, in logical px at 100%: twice the
/// ring radius plus half a slot (M0.4's plate).
pub fn ring_square(density: Density, tokens: &Tokens) -> f64 {
    let (radius, slot) = match density {
        Density::Comfortable => (
            tokens.density.comfortable.ring_radius,
            tokens.density.comfortable.slot,
        ),
        Density::Compact => (
            tokens.density.compact.ring_radius,
            tokens.density.compact.slot,
        ),
    };
    2.0 * (f64::from(radius) + f64::from(slot) / 2.0)
}

/// Where the corner window sits and how much its content is scaled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// The corner.
    pub corner: Corner,
    /// What every HUD size is multiplied by: the HUD size times the couch scale.
    pub scale: f64,
    /// The distance from the visible frame's edges, in logical px.
    pub edge: f64,
}

impl Placement {
    /// The placement the settings ask for. The edge is `space.layout.screen-edge`, which grows
    /// with the couch scale but not with the HUD size (Mehran, M3.1).
    pub fn new(general: &General, tokens: &Tokens) -> Self {
        let couch = if general.couch_size() {
            f64::from(tokens.scale.couch)
        } else {
            1.0
        };
        Self {
            corner: general.corner(),
            scale: f64::from(general.size().percent()) / 100.0 * couch,
            edge: f64::from(tokens.space.layout.screen_edge) * couch,
        }
    }

    /// The window's frame for `content` (logical px at 100% and without the couch scale) in
    /// the placement's corner of `area`, `edge` inside it, on whole logical px. A window larger
    /// than the room inside the edges is cut to it, keeping its corner.
    pub fn frame(&self, area: Rect, content: Size) -> Rect {
        let room = self.room(area);
        let width = (content.width * self.scale).ceil().min(room.width);
        let height = (content.height * self.scale).ceil().min(room.height);
        let left = (area.left() + self.edge).round();
        let top = (area.top() + self.edge).round();
        let right = (area.right() - self.edge).round() - width;
        let bottom = (area.bottom() - self.edge).round() - height;
        let (x, y) = match self.corner {
            Corner::TopLeft => (left, top),
            Corner::TopRight => (right, top),
            Corner::BottomLeft => (left, bottom),
            Corner::BottomRight => (right, bottom),
        };
        Rect::new(x, y, width, height)
    }

    /// The room inside the edges of `area`, in logical px on screen.
    pub fn room(&self, area: Rect) -> Size {
        Size {
            width: (area.size.width - 2.0 * self.edge).floor().max(0.0),
            height: (area.size.height - 2.0 * self.edge).floor().max(0.0),
        }
    }

    /// `rect` in content coordinates (logical px at 100%) as it lands in the window.
    pub fn scaled(&self, rect: Rect) -> Rect {
        Rect::new(
            rect.origin.x * self.scale,
            rect.origin.y * self.scale,
            rect.size.width * self.scale,
            rect.size.height * self.scale,
        )
    }
}

#[cfg(test)]
mod tests {
    use codehud_theme::{DesignId, Theme};

    use super::*;
    use crate::settings::HudSize;

    const AREA: Rect = Rect::new(0.0, 25.0, 1728.0, 1092.0);
    const CONTENT: Size = Size {
        width: 408.0,
        height: 408.0,
    };

    fn tokens() -> &'static Tokens {
        codehud_theme::tokens(Theme::Dark, DesignId::DEFAULT)
    }

    fn placement(corner: Corner) -> Placement {
        Placement {
            corner,
            scale: 1.0,
            edge: 24.0,
        }
    }

    fn display(x: f64, main: bool) -> Display {
        let frame = Rect::new(x, 0.0, 1920.0, 1080.0);
        Display {
            frame,
            visible: frame,
            main,
        }
    }

    #[test]
    fn test_frame_puts_each_corner_edge_inside_the_area() {
        let cases = [
            (Corner::TopLeft, Rect::new(24.0, 49.0, 408.0, 408.0)),
            (Corner::TopRight, Rect::new(1296.0, 49.0, 408.0, 408.0)),
            (Corner::BottomLeft, Rect::new(24.0, 685.0, 408.0, 408.0)),
            (Corner::BottomRight, Rect::new(1296.0, 685.0, 408.0, 408.0)),
        ];

        for (corner, expected) in cases {
            assert_eq!(
                placement(corner).frame(AREA, CONTENT),
                expected,
                "{corner:?}"
            );
        }
    }

    #[test]
    fn test_frame_scales_content_and_rounds_up_to_whole_px() {
        let placement = Placement {
            scale: 1.1,
            ..placement(Corner::BottomRight)
        };

        let frame = placement.frame(AREA, CONTENT);

        assert_eq!(frame.size.width, 449.0);
        assert_eq!(frame.right(), AREA.right() - 24.0);
        assert_eq!(frame.bottom(), AREA.bottom() - 24.0);
    }

    #[test]
    fn test_frame_cuts_content_larger_than_the_room_and_keeps_its_corner() {
        let small = Rect::new(100.0, 100.0, 300.0, 200.0);

        let frame = placement(Corner::TopRight).frame(small, CONTENT);

        assert_eq!(frame, Rect::new(124.0, 124.0, 252.0, 152.0));
    }

    #[test]
    fn test_frame_lands_on_whole_px_in_a_fractional_area() {
        let area = Rect::new(-1440.5, 12.25, 1440.0, 875.5);

        let frame = placement(Corner::BottomLeft).frame(area, CONTENT);

        assert_eq!(frame.left(), frame.left().round());
        assert_eq!(frame.top(), frame.top().round());
        assert!(frame.left() >= area.left() + 23.5);
        assert!(frame.bottom() <= area.bottom() - 23.5);
    }

    #[test]
    fn test_placement_reads_the_edge_and_scale_from_settings_and_tokens() {
        let tokens = tokens();
        let edge = f64::from(tokens.space.layout.screen_edge);
        let couch = f64::from(tokens.scale.couch);
        let mut general = General::default();

        let plain = Placement::new(&general, tokens);
        general.corner = Some(Corner::TopLeft);
        general.size = HudSize::new(120);
        let larger = Placement::new(&general, tokens);
        general.couch_size = Some(true);
        let couch_placement = Placement::new(&general, tokens);

        assert_eq!(plain.corner, Corner::BottomRight);
        assert_eq!((plain.scale, plain.edge), (1.0, edge));
        assert_eq!(larger.corner, Corner::TopLeft);
        assert!((larger.scale - 1.2).abs() < 1e-9);
        assert_eq!(larger.edge, edge);
        assert!((couch_placement.scale - 1.2 * couch).abs() < 1e-9);
        assert_eq!(couch_placement.edge, edge * couch);
    }

    #[test]
    fn test_scaled_multiplies_every_side() {
        let placement = Placement {
            scale: 1.5,
            ..placement(Corner::TopLeft)
        };

        let rect = placement.scaled(Rect::new(2.0, 4.0, 408.0, 100.0));

        assert_eq!(rect, Rect::new(3.0, 6.0, 612.0, 150.0));
    }

    #[test]
    fn test_main_display_prefers_the_main_one_then_the_first() {
        let left = display(-1920.0, false);
        let main = display(0.0, true);

        assert_eq!(main_display(&[left, main]), Some(&main));
        assert_eq!(main_display(&[left]), Some(&left));
        assert_eq!(main_display(&[]), None);
    }

    #[test]
    fn test_ring_square_is_twice_the_radius_plus_half_a_slot() {
        let tokens = tokens();
        let comfortable = &tokens.density.comfortable;
        let compact = &tokens.density.compact;

        assert_eq!(
            ring_square(Density::Comfortable, tokens),
            2.0 * (f64::from(comfortable.ring_radius) + f64::from(comfortable.slot) / 2.0)
        );
        assert_eq!(
            ring_square(Density::Compact, tokens),
            2.0 * (f64::from(compact.ring_radius) + f64::from(compact.slot) / 2.0)
        );
        assert_eq!(ring_square(Density::Comfortable, tokens), 408.0);
    }
}
