//! CodeHUD's Setup and Settings windows and the HUD at rest, drawn with the kit and free of any
//! system. For the windows a host (M4.4c on macOS, M6.1 on Windows, M7.1 on Linux) makes the
//! window, reads the system's theme, contrast and motion into a [`SystemLook`], feeds input
//! and AccessKit requests in, draws the scene, and saves the settings the window hands back.
//! For the HUD at rest ([`RestHud`]) the corner window's host feeds the engine's events in and
//! backs the plates it gives with the system's glass.

mod look;
mod rest;
mod settings;
mod setup;

use codehud_render::{Color, Fill, Outline, Rect, Shape};

pub use look::SystemLook;
pub use rest::RestHud;
pub use settings::{Section, SettingsWindow};
pub use setup::SetupWindow;

/// `rect` filled with `color`, square.
fn plain(rect: Rect, color: Color) -> Shape {
    Shape::new(rect, Outline::Rounded { radius: 0.0 }).fill(Fill::Solid(color))
}
