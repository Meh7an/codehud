//! CodeHUD's Setup and Settings windows, drawn with the kit in ordinary desktop windows and
//! free of any system: a host (M4.4c on macOS, M6.1 on Windows, M7.1 on Linux) makes the
//! window, reads the system's theme, contrast and motion into a [`SystemLook`], feeds input
//! and AccessKit requests in, draws the scene, and saves the settings the window hands back.

mod look;
mod settings;
mod setup;

use codehud_render::{Color, Fill, Outline, Rect, Shape};

pub use look::SystemLook;
pub use settings::{Section, SettingsWindow};
pub use setup::SetupWindow;

/// `rect` filled with `color`, square.
fn plain(rect: Rect, color: Color) -> Shape {
    Shape::new(rect, Outline::Rounded { radius: 0.0 }).fill(Fill::Solid(color))
}
