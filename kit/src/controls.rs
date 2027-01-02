//! The window controls, each drawn as the component sheet draws it.

mod badge;
mod banner;
mod button;
mod check;
mod chip;
mod composer;
mod copy;
mod divider;
mod empty_card;
mod field;
mod game;
mod hud_plate;
mod preview;
mod remap;
mod scroll_bar;
mod segmented;
mod select;
mod sidebar_item;
mod slider;
mod steps;
mod switch;
mod text;
mod ticker;
mod tile;

use codehud_core::theme::{IconWeight, TypeStyle};
use codehud_render::{
    Align, Color, Icon, IconRun, Layer, MeasureText, Point, Rect, Scene, Size, TextBlock, Transform,
};

pub use badge::Badge;
pub use banner::StatusBanner;
pub use button::{Button, ButtonKind};
pub use check::StepCheck;
pub use chip::Chip;
pub use composer::{Composer, Mic};
pub use copy::CopyField;
pub use divider::Divider;
pub use empty_card::EmptyCard;
pub use field::TextField;
pub use game::{GameChip, GameIcon, GameIconView, GameRow, GameState};
pub use hud_plate::HudPlate;
pub use preview::{ChangePreview, DiffKind, DiffLine};
pub use remap::{BindingPart, Captured, RemapField};
pub(crate) use scroll_bar::ScrollBar;
pub use segmented::Segmented;
pub use select::Select;
pub use sidebar_item::SidebarItem;
pub use slider::{Format, Slider};
pub use steps::SetupSteps;
pub use switch::Switch;
pub use text::{Text, TextKind};
pub use ticker::Ticker;
pub use tile::DesignTile;

use crate::{control::outline, look::Look, state::Visual};

/// The icon weight of every window (D091).
const WINDOW_ICONS: IconWeight = IconWeight::Fill;

/// One line of `text` in `style` and `color`, its top-left corner at `origin`.
fn line(text: &str, style: TypeStyle, color: Color, origin: Point) -> TextBlock {
    TextBlock {
        text: text.to_owned(),
        style,
        color,
        origin,
        width: None,
        align: Align::Start,
    }
}

/// The size one line of `text` in `style` takes in a window.
fn measure_line(text: &mut dyn MeasureText, value: &str, style: TypeStyle) -> Size {
    text.measure_text(
        &line(value, style, Color::TRANSPARENT, Point::default()),
        1.0,
    )
}

/// A window icon (D091) in a square of `size` at `origin`.
fn icon(icon: Icon, origin: Point, size: f32, color: Color) -> IconRun {
    IconRun {
        icon,
        weight: WINDOW_ICONS,
        rect: Rect::new(origin.x, origin.y, size, size),
        color,
    }
}

/// The working spinner (circle-notch) in `rect`, turned by `radians`.
fn spinner(scene: &mut Scene, rect: Rect, color: Color, radians: f32) {
    let mut inner = Scene::new();
    inner.push(icon(
        Icon::CircleNotch,
        Point::new(rect.x, rect.y),
        rect.width,
        color,
    ));
    scene.push(Layer {
        bounds: rect,
        scene: inner,
        transform: Transform {
            rotation: radians,
            origin: rect.center(),
            ..Transform::IDENTITY
        },
        opacity: 1.0,
        raster_scale: 1.0,
    });
}

/// The outline of an aimed part (`border.width.focus` in `color.fg.default` at `dimension.2`)
/// or a focused one (`focus.ring`), if either.
fn cursor_outline(scene: &mut Scene, rect: Rect, radius: f32, visual: Visual, look: &Look) {
    let tokens = look.tokens;
    if visual.aimed {
        scene.push(outline(
            rect,
            radius,
            tokens.border.width.focus,
            tokens.dimension._2,
            Color::token(tokens.color.fg.default),
        ));
    } else if visual.focused {
        scene.push(outline(
            rect,
            radius,
            tokens.focus.ring.width,
            tokens.focus.ring.offset,
            Color::token(tokens.focus.ring.color),
        ));
    }
}

/// The top of a line `height` tall centered in `rect`.
fn centered_top(rect: Rect, height: f32) -> f32 {
    rect.y + (rect.height - height) / 2.0
}
