//! CodeHUD's component kit: the controls of the Setup and Settings windows, drawn with
//! `codehud-render` from the design's tokens. Each control has the design's nine states
//! (D036): five come from input (pointer over, aimed, focused, pressed, and default) and four
//! from its owner ([`Status`]). A [`Kit`] holds the controls of one window: their focus order,
//! the one cursor that shows as aimed after a controller and as focused after a key, hit
//! testing, the pointer, keys and controller input, and the AccessKit tree.

mod control;
mod controls;
mod input;
mod kit;
mod look;
mod state;

pub use control::{Control, Nudge, Outcome, Paint};
pub use controls::{
    BindingPart, Button, ButtonKind, Captured, ChangePreview, CopyField, DesignTile, DiffKind,
    DiffLine, Format, GameChip, GameIcon, GameIconView, GameRow, GameState, RemapField, Segmented,
    Select, SetupSteps, SidebarItem, Slider, StatusBanner, StepCheck, Switch,
};
pub use input::{Device, Direction, PointerEvent};
pub use kit::{Event, Id, Kit};
pub use look::Look;
pub use state::{State, Status, Visual};
