//! CodeHUD's component kit: the controls of the Setup and Settings windows, drawn with
//! `codehud-render` from the design's tokens. Each control has the design's nine states
//! (D036): five come from input (pointer over, aimed, focused, pressed, and default) and four
//! from its owner ([`Status`]). A [`Kit`] holds the controls of one window: their focus order,
//! the one cursor that shows as aimed after a controller and as focused after a key, hit
//! testing, the pointer, keys and controller input, scrolling panes, hidden controls, a look
//! that can change while it runs, and the AccessKit tree. A [`TextEdit`]
//! holds an editable field's text, selection, input method composition and undo history.

mod control;
mod controls;
mod editing;
mod input;
mod keymap;
mod kit;
mod look;
mod pane;
mod state;

pub use accesskit;
pub use control::{Control, Editing, Nudge, Outcome, Paint};
pub use controls::{
    Badge, BindingPart, Button, ButtonKind, Captured, ChangePreview, Chip, Composer, CopyField,
    DesignTile, DiffKind, DiffLine, Divider, EmptyCard, Format, GameChip, GameIcon, GameIconView,
    GameRow, GameState, HudPlate, Mic, RemapField, Segmented, Select, SetupSteps, SidebarItem,
    Slider, StatusBanner, StepCheck, Switch, Text, TextField, TextKind, Ticker,
};
pub use editing::{Clipboard, Lines, MemoryClipboard, Movement, Reach, TextEdit};
pub use input::{Click, Device, Direction, PointerEvent};
pub use keymap::Keymap;
pub use kit::{Event, Id, Kit, PaneId};
pub use look::Look;
pub use state::{State, Status, Visual};
