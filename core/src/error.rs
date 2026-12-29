use std::{io, path::PathBuf};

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
