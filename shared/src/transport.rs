//! How CodeHUD's processes reach each other. A transport opens connections to one endpoint
//! (the app socket, or one game's surface endpoint) and serves it.
//!
//! The Unix socket transport lives in [`unix`]; the Windows named pipe transport comes in M6.1.

use std::{
    io::{Read, Write},
    time::Duration,
};

use crate::{
    Result,
    protocol::{Message, read_frame, write_frame},
};

#[cfg(unix)]
pub mod unix;

/// One open connection that carries frames both ways.
pub trait Connection: Read + Write {
    /// Sets how long a read may wait before it fails; `None` waits for ever.
    ///
    /// # Errors
    /// Returns [`crate::Error::Io`] when the system refuses the timeout, such as a zero
    /// duration.
    fn set_read_timeout(&self, timeout: Option<Duration>) -> Result<()>;

    /// Sends one message on the app socket protocol.
    ///
    /// # Errors
    /// Returns the errors of [`write_frame`].
    fn send(&mut self, message: &Message) -> Result<()> {
        write_frame(self, message)
    }

    /// Receives the next message on the app socket protocol; `None` when the peer closed the
    /// connection between frames.
    ///
    /// # Errors
    /// Returns the errors of [`read_frame`].
    fn receive(&mut self) -> Result<Option<Message>> {
        read_frame(self)
    }
}

/// A served endpoint that hands out incoming connections.
pub trait Listener {
    /// The connections it hands out.
    type Connection: Connection;

    /// Waits for the next incoming connection.
    ///
    /// # Errors
    /// Returns [`crate::Error::Io`] when accepting fails.
    fn accept(&self) -> Result<Self::Connection>;
}

/// A way to reach one endpoint and to serve it.
pub trait Transport {
    /// The connections it opens.
    type Connection: Connection;
    /// The listener that serves the endpoint.
    type Listener: Listener<Connection = Self::Connection>;

    /// Connects to the endpoint.
    ///
    /// # Errors
    /// Returns an error when the endpoint is unsafe to use or nobody serves it.
    fn connect(&self) -> Result<Self::Connection>;

    /// Serves the endpoint.
    ///
    /// # Errors
    /// Returns an error when the endpoint is unsafe to use or another process serves it.
    fn listen(&self) -> Result<Self::Listener>;
}
