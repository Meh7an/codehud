use std::{io, path::PathBuf};

use crate::{
    answers::AnswerProblem,
    installer::{Block, Malformed},
};

/// Errors returned by `codehud-core`.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Reading from or writing to the operating system failed.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// The system gives no home folder, so CodeHUD has no config folder.
    #[error("the system gives no home folder, so CodeHUD has no config folder")]
    NoHomeDir,
    /// The file came from a newer CodeHUD, so this one never saves over it.
    #[error(
        "{} comes from a newer CodeHUD (schema {schema}), so this one does not save over it",
        .path.display()
    )]
    ReadOnly {
        /// The file.
        path: PathBuf,
        /// The file's schema.
        schema: u32,
    },
    /// This build has no migration step from a file's schema.
    #[error("{file} has schema {from}, and this build has no step from it")]
    MissingMigration {
        /// The file's name.
        file: &'static str,
        /// The schema with no step.
        from: u32,
    },
    /// A value could not be written as TOML.
    #[error(transparent)]
    Serialize(#[from] toml::ser::Error),
    /// The built-in anti-cheat list is not valid.
    #[error("the anti-cheat list is not valid: {reason}")]
    AntiCheatList {
        /// What is wrong with it.
        reason: String,
    },
    /// The built-in list of programs that are never games is not valid.
    #[error("the not-a-game list is not valid: {reason}")]
    NotGamesList {
        /// What is wrong with it.
        reason: String,
    },
    /// The games list has no such game.
    #[error("the games list has no game {key}")]
    UnknownGame {
        /// The game's key, as `steam:1145360` or its executable.
        key: String,
    },
    /// The game uses anti-cheat the user has not accepted in the warning, so it stays outside.
    #[error("the warning for {} was not accepted", .products.join(", "))]
    AntiCheatNotAccepted {
        /// The products not accepted.
        products: Vec<String>,
    },
    /// Claude Code's output is not the JSON it should be.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// `claude agents --json` or `claude --version` gave an answer CodeHUD cannot read.
    #[error("Claude Code's answer cannot be read: {reason}")]
    AgentsList {
        /// What is wrong with it.
        reason: String,
    },
    /// `claude` could not be run, failed or took too long.
    #[error("`claude {args}` failed: {reason}")]
    Claude {
        /// The arguments it ran with.
        args: String,
        /// What went wrong.
        reason: String,
    },
    /// The app socket could not be served.
    #[error(transparent)]
    Socket(#[from] codehud_shared::Error),
    /// No hook waits on the question any more, so CodeHUD cannot answer it.
    #[error("no hook waits on question {question}")]
    NotWaiting {
        /// The question's id.
        question: u64,
    },
    /// The answer does not fit the question or the chat, so nothing was sent.
    #[error("the answer cannot be sent: {problem}")]
    Unanswerable {
        /// What keeps it from being sent.
        problem: AnswerProblem,
    },
    /// The answer already went, so Undo cannot take it back.
    #[error("answer {answer} already went")]
    UndoTooLate {
        /// The answer's id.
        answer: u64,
    },
    /// No answer has this id.
    #[error("no answer {answer}")]
    UnknownAnswer {
        /// The answer's id.
        answer: u64,
    },
    /// No app runs the chat's Claude Code, so there is no terminal to bring forward.
    #[error("no terminal app runs this chat")]
    TerminalNotFound,
    /// This system cannot bring a chat's terminal forward yet.
    #[error("bringing a terminal forward is not available on this system yet")]
    TerminalUnavailable,
    /// Claude Code's settings file changed after the change was worked out, so nothing was
    /// written; work it out again and show the new one.
    #[error("{} changed after the change was shown, so nothing was written", .path.display())]
    SettingsChanged {
        /// The settings file.
        path: PathBuf,
    },
    /// Claude Code's settings file cannot be read as its settings, so CodeHUD does not change it.
    #[error("{} cannot be changed: {problem}", .path.display())]
    SettingsMalformed {
        /// The settings file.
        path: PathBuf,
        /// What is wrong with it.
        problem: Malformed,
    },
    /// Claude Code would not run CodeHUD's hooks, so connecting would change nothing.
    #[error("hooks cannot run: {block}")]
    HooksBlocked {
        /// What stops them.
        block: Block,
    },
    /// The hook binary's path cannot go into the settings file.
    #[error("the hook path {} {reason}", .path.display())]
    HookPath {
        /// The path.
        path: PathBuf,
        /// What is wrong with it.
        reason: &'static str,
    },
    /// The copy of the settings file read back differently from what was written.
    #[error("the copy at {} does not match the settings file", .path.display())]
    BackupMismatch {
        /// The copy.
        path: PathBuf,
    },
    /// A ring holds the fan of 8 and the outer ring of 8, and no more (D047).
    #[error("a ring holds at most {capacity} items, not {items}")]
    RingFull {
        /// The items given.
        items: usize,
        /// The most a ring holds.
        capacity: usize,
    },
}

/// Result type returned by `codehud-core`.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_from_io_keeps_source_message() {
        let error = Error::from(io::Error::other("connection reset"));

        assert!(matches!(error, Error::Io(_)));
        assert_eq!(error.to_string(), "connection reset");
    }
}
