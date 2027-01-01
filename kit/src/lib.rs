//! CodeHUD's component kit: the controls of the Setup and Settings windows, drawn with
//! `codehud-render` from the design's tokens. Each control has the design's nine states
//! (D036): five come from input (pointer over, aimed, focused, pressed, and default) and four
//! from its owner ([`Status`]). A [`Kit`] holds the controls of one window: their focus order,
//! the one cursor that shows as aimed after a controller and as focused after a key, hit
//! testing, the pointer, keys and controller input, and the AccessKit tree. A [`TextEdit`]
//! holds an editable field's text, selection, input method composition and undo history.

mod control;
mod controls;
mod editing;
mod input;
mod keymap;
mod kit;
mod look;
mod state;

pub use control::{Control, Editing, Nudge, Outcome, Paint};
pub use controls::{
    BindingPart, Button, ButtonKind, Captured, ChangePreview, Chip, Composer, CopyField,
    DesignTile, DiffKind, DiffLine, Format, GameChip, GameIcon, GameIconView, GameRow, GameState,
    Mic, RemapField, Segmented, Select, SetupSteps, SidebarItem, Slider, StatusBanner, StepCheck,
    Switch, TextField,
};
pub use editing::{Clipboard, Lines, MemoryClipboard, Movement, Reach, TextEdit};
pub use input::{Click, Device, Direction, PointerEvent};
pub use keymap::Keymap;
pub use kit::{Event, Id, Kit};
pub use look::Look;
pub use state::{State, Status, Visual};
