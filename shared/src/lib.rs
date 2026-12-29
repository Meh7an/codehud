//! Types and protocols shared by the CodeHUD app, the `codehud-hook` binary, the launcher relay
//! and the in-game component.

mod error;
mod event;
mod fields;
mod game;
mod hook;
mod permission;
mod protocol;
mod session;
mod string_enum;
pub mod surface;
#[cfg(test)]
mod test_support;
pub mod transport;

pub use error::{Error, Result};
pub use event::{AnswerFailure, AnswerStatus, ConnectionStatus, Event};
pub use game::{ExcludedBy, GameIdentity, GamePolicy, NotInjectableReason, Store, StoreRef};
pub use hook::{
    HookDecision, HookEvent, HookInput, HookOutput, InterruptReason, InterruptSource, InterruptVia,
    NotificationType, PermissionDecision, SessionEndReason, SessionStartSource, ToolCall,
    ToolDecision,
};
pub use permission::{
    PermissionChange, PermissionDestination, PermissionRule, PermissionUpdate, RuleBehavior,
    RuleSet,
};
pub use protocol::{
    ErrorCode, MAX_FRAME_LEN, Message, PROTOCOL_VERSION, RELAY_ENV, RelayOutcome, RelayRefusal,
    decode_body, encode_frame, frame_len, read_frame, write_frame,
};
pub use session::{
    Answer, AnswerId, ChoiceOption, ChoiceQuestion, Question, QuestionId, QuestionKind, Session,
    SessionId, SessionState,
};
