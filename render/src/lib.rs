//! CodeHUD's renderer: signed-distance shapes, the depth recipes, Jelly orbit's merged jelly,
//! text and Phosphor icons, drawn with wgpu into a window or an offscreen texture. Every value
//! comes from `codehud_theme`; the caller builds a [`Scene`] in logical px and the renderer
//! draws it at the target's scale. Colors stay sRGB-encoded and premultiplied throughout, so
//! blending matches the browser renders of the design's spec pages.

mod color;
mod fonts;
mod game_composite;
mod gpu;
mod icons;
mod jelly;
mod layer;
mod recipe;
mod renderer;
mod scene;
mod shape;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod shared_target;
mod spring;
mod target;
mod text;
mod text_layout;

pub use color::Color;
pub use game_composite::GameCompositor;
pub use gpu::Gpu;
pub use icons::Icon;
pub use jelly::{Blob, Jelly, JellyStyle, JellyTone};
pub use recipe::{Plate, PlateRecipe};
pub use renderer::{Frame, Renderer};
pub use scene::{Item, Layer, Point, Rect, Scene, Size, Transform};
pub use shape::{BoxShadow, Dash, Fill, Gloss, Outline, Shape, Stops};
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub use shared_target::SharedTarget;
pub use spring::{Curve, Motion, Transition};
pub use target::{FrameStatus, OffscreenTarget, WindowTarget};
pub use text::{Align, IconRun, MeasureText, TextBlock, TextMeasure, TextOptions};
pub use text_layout::{Affinity, Caret, CaretSpot, Cell, LayoutLine, Side, TextLayout};

/// What can go wrong while setting up or drawing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// No adapter matched the request: no GPU and no software fallback on this system.
    #[error("no graphics adapter is available")]
    NoAdapter,
    /// The adapter refused to create a device.
    #[error("the graphics device could not be created: {0}")]
    Device(#[from] wgpu::RequestDeviceError),
    /// The window surface offers no format or alpha mode the renderer can draw.
    #[error("the window surface offers no usable {0}")]
    Surface(&'static str),
    /// Reading a frame back from the GPU failed.
    #[error("reading the frame back failed: {0}")]
    Readback(String),
    /// glyphon could not prepare or draw the text.
    #[error("drawing text failed: {0}")]
    Text(String),
    /// A surface reported a validation error.
    #[error("the window surface reported a validation error")]
    Validation,
    /// No adapter is the GPU the game renders on.
    #[error("no graphics adapter matches the game's GPU")]
    NoGameAdapter,
    /// The game can open none of the slots this GPU can share.
    #[error("the game cannot open any shared slot this GPU can make")]
    NoSharedMemory,
    /// A system graphics call for the shared slots failed.
    #[error("the shared slots failed: {0}")]
    Share(String),
    /// Handing the slots' handles to the game failed.
    #[error(transparent)]
    Transport(#[from] codehud_shared::Error),
}

/// The renderer's result type.
pub type Result<T> = std::result::Result<T, Error>;
