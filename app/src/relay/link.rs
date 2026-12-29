//! The relay's link to the app: says hello on the app socket, then does what the app asks, one
//! request at a time. When the app is not running, or stops, the relay keeps working as a plain
//! terminal and connects again every few seconds.

use std::{os::unix::net::UnixStream, path::Path, thread, time::Duration};

use codehud_shared::{
    ErrorCode, Message,
    transport::{Connection, Transport, unix::UnixTransport},
};

use super::Terminal;

/// How often the relay tries to reach the app while it has no connection.
const RETRY: Duration = Duration::from_secs(2);

/// Keeps the relay linked to the app at `socket`, or the standard app socket, until Claude Code
/// exits.
pub(super) fn run(terminal: &Terminal, hello: &Message, socket: Option<&Path>) {
    while !terminal.has_exited() {
        if let Some(mut stream) = connect(socket)
            && stream.send(hello).is_ok()
        {
            serve(&mut stream, terminal);
        }
        thread::sleep(RETRY);
    }
}

fn connect(socket: Option<&Path>) -> Option<UnixStream> {
    let transport = match socket {
        Some(path) => UnixTransport::new(path),
        None => UnixTransport::app().ok()?,
    };
    transport.connect().ok()
}

/// Does the app's requests until the connection closes or the app refuses the relay.
fn serve(stream: &mut UnixStream, terminal: &Terminal) {
    loop {
        let outcome = match stream.receive() {
            Ok(Some(Message::RelaySend { text })) => terminal.type_reply(&text),
            Ok(Some(Message::RelayInterrupt)) => terminal.interrupt(),
            Ok(Some(Message::Error {
                code: ErrorCode::Refused,
                ..
            })) => return,
            Ok(Some(_))
            | Err(
                codehud_shared::Error::UnknownMessage { .. }
                | codehud_shared::Error::UnsupportedVersion { .. }
                | codehud_shared::Error::Json(_),
            ) => continue,
            Ok(None) | Err(_) => return,
        };
        if stream.send(&Message::RelayResult { outcome }).is_err() {
            return;
        }
    }
}
