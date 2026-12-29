//! The corner window over work apps: which display and corner it sits in and how large, what
//! backs its plates, and whether it shows while a game is in front. Each system implements
//! [`CornerWindow`]; the rules here are the same everywhere.

mod front;
mod geometry;
mod look;

pub use front::{GameFront, Presence};
pub use geometry::{Display, Placement, Point, Rect, Size, main_display, ring_square};
pub use look::{Backing, Look, PlateStyle, SystemLook};

/// A plate the system backs with glass: a rounded rectangle in content coordinates (logical px
/// at 100%, y going down from the window's top-left corner), its outer edge, rim included.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plate {
    /// The plate's outer edge.
    pub rect: Rect,
    /// Its corner radius.
    pub radius: f64,
}

/// The corner window on one system: a borderless window that floats over work apps, never
/// takes focus at rest, joins every Space or virtual desktop and is never closed. The app draws
/// into it; this trait places it, shows it and backs its plates.
pub trait CornerWindow {
    /// Sits the window in `placement`'s corner of the main display with room for `content`
    /// (logical px at 100% and without the couch scale), and keeps it there.
    fn set_layout(&mut self, placement: Placement, content: Size);

    /// Places the window again after the system said its displays changed: one was added,
    /// removed, rearranged or made the main display, or the Dock or taskbar moved.
    fn displays_changed(&mut self);

    /// Shows the window, steps it aside for a game's in-game HUD, or shows it over a game as
    /// the backup.
    fn set_presence(&mut self, presence: Presence);

    /// Lets clicks through to the apps below it, or catches them; returns whether clicks go
    /// through now. A window that cannot keep from taking focus lets them through for good.
    fn set_click_through(&mut self, through: bool) -> bool;

    /// Puts the system's glass behind `plates` under [`Backing::Glass`], or takes it away
    /// under [`Backing::Tone`].
    fn set_backing(&mut self, backing: Backing, plates: &[Plate]);

    /// Asks for one frame; the window draws only when something changed.
    fn request_redraw(&self);
}
