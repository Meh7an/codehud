use std::{io, path::PathBuf};

/// Errors returned by `codehud-shared`.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Reading from or writing to the operating system failed.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// A message or hook payload is not the JSON it should be.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// A frame is longer than the protocol allows; the connection must close.
    #[error("frame of {len} bytes is over the {max}-byte limit")]
    FrameTooLarge {
        /// The frame's length in bytes.
        len: usize,
        /// The largest length allowed.
        max: usize,
    },
    /// The peer speaks a protocol version this build does not.
    #[error("protocol version {found} is not supported; this build speaks {supported}")]
    UnsupportedVersion {
        /// The version the peer sent.
        found: u32,
        /// The version this build speaks.
        supported: u32,
    },
    /// The peer sent a message type this build does not know.
    #[error("unknown message type `{kind}`")]
    UnknownMessage {
        /// The message type as sent.
        kind: String,
    },
    /// A surface protocol frame could not be read.
    #[error("invalid surface frame: {reason}")]
    InvalidSurfaceFrame {
        /// What was wrong with it.
        reason: &'static str,
    },
    /// The socket folder exists but is not a folder owned by this user with mode 0700.
    #[error("socket folder {} is not private to this user", .path.display())]
    UnsafeSocketDir {
        /// The folder.
        path: PathBuf,
    },
    /// Something other than a socket sits where the socket should be.
    #[error("{} is not a socket", .path.display())]
    NotASocket {
        /// The path.
        path: PathBuf,
    },
    /// Another process already serves this socket.
    #[error("another process already serves {}", .path.display())]
    EndpointInUse {
        /// The socket's path.
        path: PathBuf,
    },
    /// A Mach call failed on macOS.
    #[error("{call} failed with Mach error {code:#x}")]
    Mach {
        /// The call.
        call: &'static str,
        /// The `kern_return_t` it gave.
        code: i32,
    },
    /// The plate's Mach service answered with a message that is not a slot reply.
    #[error("the plate's Mach service sent an unexpected reply (id {id:#x})")]
    UnexpectedMachReply {
        /// The message id received.
        id: i32,
    },
}

/// Result type returned by `codehud-shared`.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_from_io_keeps_source_message() {
        let error = Error::from(io::Error::other("socket closed"));

        assert!(matches!(error, Error::Io(_)));
        assert_eq!(error.to_string(), "socket closed");
    }

    #[test]
    fn test_error_from_json_keeps_source_message() {
        let source = serde_json::from_str::<u32>("x").expect_err("not a number");
        let message = source.to_string();

        let error = Error::from(source);

        assert!(matches!(error, Error::Json(_)));
        assert_eq!(error.to_string(), message);
    }
}
