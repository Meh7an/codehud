use std::io;

/// Errors returned by `codehud-shared`.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Reading from or writing to the operating system failed.
    #[error(transparent)]
    Io(#[from] io::Error),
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
}
