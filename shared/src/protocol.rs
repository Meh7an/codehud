use std::{
    io::{self, Read, Write},
    path::PathBuf,
};

use serde::{Deserialize, Serialize};

use crate::{
    Error, Result,
    hook::{HookInput, HookOutput},
    string_enum::string_enum,
};

/// The app socket protocol version every frame carries in `v`.
pub const PROTOCOL_VERSION: u32 = 1;

/// The longest frame body allowed: 16 MiB, enough for a large Write permission or a long reply.
pub const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

const PREFIX_LEN: usize = 4;

/// The environment variable a `codehud claude` relay sets for the Claude Code it starts, holding
/// the relay's process id. Claude Code passes it on to its hooks, so `codehud-hook` can tell the
/// app which relay a chat runs in.
pub const RELAY_ENV: &str = "CODEHUD_RELAY";

string_enum! {
    /// Why the relay did not type a reply or send Esc.
    pub enum RelayRefusal {
        /// Something was typed in the terminal since the last Enter, Ctrl-C or Ctrl-U, or while
        /// the reply was being typed, so the input box may hold the user's own text.
        Typing => "typing",
        /// The relay is still handling an earlier request.
        Busy => "busy",
        /// The relayed Claude Code has exited.
        Exited => "exited",
    }
}

/// What the relay did with a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
#[non_exhaustive]
pub enum RelayOutcome {
    /// The text was typed and submitted, or Esc was sent.
    Sent,
    /// Nothing was sent.
    Refused {
        /// Why.
        reason: RelayRefusal,
    },
}

string_enum! {
    /// Why a peer could not use a frame.
    pub enum ErrorCode {
        /// The frame's protocol version is not this build's.
        UnsupportedVersion => "unsupported_version",
        /// The message type is unknown.
        UnknownMessage => "unknown_message",
        /// The frame is not a valid message.
        Malformed => "malformed",
        /// The frame is over the size limit; the connection closes.
        TooLarge => "too_large",
        /// The message is known but not allowed here, such as a relay message from a peer that
        /// has not said hello, or a second hello.
        Refused => "refused",
    }
}

/// One message on the app socket, between the app and the hook or the launcher relay.
///
/// On the wire each message is one frame: a 4-byte big-endian body length, then a JSON object
/// with the protocol version in `v` and the message type in `type`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Message {
    /// Hook to app: one Claude Code hook event. The app answers every event with a
    /// [`Message::HookReply`] once it has applied it, and the hook stays connected until then, so
    /// events are applied in the order Claude Code ran them.
    HookEvent {
        /// The hook input, as Claude Code wrote it.
        input: Box<HookInput>,
        /// How long the hook waits for a decision, for a blocking event; none for an event whose
        /// reply only says it was applied.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wait_ms: Option<u64>,
        /// The process id of the `codehud claude` relay the chat runs in, from [`RELAY_ENV`];
        /// none for a chat started without one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        relay: Option<u32>,
    },
    /// App to hook: the answer to an event; no output means the hook prints nothing and Claude
    /// Code carries on as if CodeHUD were not there, which is every non-blocking event's reply.
    HookReply {
        /// What the hook prints.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<HookOutput>,
    },
    /// Relay to app: a `codehud claude` relay announces itself, once, on a connection it keeps
    /// open while it runs; the app then sends it requests on that connection, one at a time.
    RelayHello {
        /// The relay's process.
        relay_pid: u32,
        /// The Claude Code process it runs.
        child_pid: u32,
        /// Claude Code's working folder.
        cwd: PathBuf,
    },
    /// App to relay: type this text as the next prompt.
    RelaySend {
        /// The text, typed as one bracketed paste.
        text: String,
    },
    /// App to relay: send Esc.
    RelayInterrupt,
    /// Relay to app: what happened to the last request.
    RelayResult {
        /// The outcome.
        outcome: RelayOutcome,
    },
    /// Either way: the peer could not use a frame.
    Error {
        /// Why.
        code: ErrorCode,
        /// A readable description.
        message: String,
    },
}

impl Message {
    /// Every message type this build knows, as `type` names them.
    pub const KINDS: &'static [&'static str] = &[
        "hook_event",
        "hook_reply",
        "relay_hello",
        "relay_send",
        "relay_interrupt",
        "relay_result",
        "error",
    ];

    /// The error frame that answers a frame which failed to decode with `error`; none for
    /// errors that are not the peer's doing, such as a broken connection.
    pub fn from_error(error: &Error) -> Option<Self> {
        let code = match error {
            Error::UnsupportedVersion { .. } => ErrorCode::UnsupportedVersion,
            Error::UnknownMessage { .. } => ErrorCode::UnknownMessage,
            Error::Json(_) => ErrorCode::Malformed,
            Error::FrameTooLarge { .. } => ErrorCode::TooLarge,
            _ => return None,
        };
        Some(Self::Error {
            code,
            message: error.to_string(),
        })
    }
}

#[derive(Serialize)]
struct Outgoing<'a> {
    v: u32,
    #[serde(flatten)]
    message: &'a Message,
}

#[derive(Deserialize)]
struct Header {
    v: u32,
    #[serde(rename = "type")]
    kind: String,
}

/// Encodes a message as one frame.
///
/// # Errors
/// Returns [`Error::Json`] when the message cannot be written as JSON, such as a path that is not
/// UTF-8, and [`Error::FrameTooLarge`] when the body is over [`MAX_FRAME_LEN`].
pub fn encode_frame(message: &Message) -> Result<Vec<u8>> {
    let mut frame = vec![0; PREFIX_LEN];
    serde_json::to_writer(
        &mut frame,
        &Outgoing {
            v: PROTOCOL_VERSION,
            message,
        },
    )?;
    let len = frame.len() - PREFIX_LEN;
    let too_large = Error::FrameTooLarge {
        len,
        max: MAX_FRAME_LEN,
    };
    if len > MAX_FRAME_LEN {
        return Err(too_large);
    }
    let prefix = u32::try_from(len).map_err(|_| too_large)?;
    frame[..PREFIX_LEN].copy_from_slice(&prefix.to_be_bytes());
    Ok(frame)
}

/// Reads a frame's body length from its 4-byte prefix.
///
/// # Errors
/// Returns [`Error::FrameTooLarge`] when the length is over [`MAX_FRAME_LEN`]; the body has not
/// been read, so the connection must close.
pub fn frame_len(prefix: [u8; PREFIX_LEN]) -> Result<usize> {
    let len = u32::from_be_bytes(prefix);
    let too_large = || Error::FrameTooLarge {
        len: usize::try_from(len).unwrap_or(usize::MAX),
        max: MAX_FRAME_LEN,
    };
    let len = usize::try_from(len).map_err(|_| too_large())?;
    if len > MAX_FRAME_LEN {
        return Err(too_large());
    }
    Ok(len)
}

/// Decodes a frame's body into a message.
///
/// # Errors
/// Returns [`Error::UnsupportedVersion`] for another protocol version,
/// [`Error::UnknownMessage`] for a message type this build does not know and [`Error::Json`]
/// for a body that is not a valid message. The body has been read in each case, so the
/// connection can answer with [`Message::from_error`] and go on.
pub fn decode_body(body: &[u8]) -> Result<Message> {
    let header: Header = serde_json::from_slice(body)?;
    if header.v != PROTOCOL_VERSION {
        return Err(Error::UnsupportedVersion {
            found: header.v,
            supported: PROTOCOL_VERSION,
        });
    }
    if !Message::KINDS.contains(&header.kind.as_str()) {
        return Err(Error::UnknownMessage { kind: header.kind });
    }
    Ok(serde_json::from_slice(body)?)
}

/// Fills `buf` from `reader`; `false` when the stream ended before its first byte.
pub(crate) fn read_exact_or_eof<R: Read + ?Sized>(
    reader: &mut R,
    buf: &mut [u8],
) -> io::Result<bool> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) if filled == 0 => return Ok(false),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}

/// Reads the next frame; `None` when the peer closed the stream between frames.
///
/// # Errors
/// Returns [`Error::Io`] when reading fails or the stream ends inside a frame, and the errors of
/// [`frame_len`] and [`decode_body`].
pub fn read_frame<R: Read + ?Sized>(reader: &mut R) -> Result<Option<Message>> {
    let mut prefix = [0; PREFIX_LEN];
    if !read_exact_or_eof(reader, &mut prefix)? {
        return Ok(None);
    }
    let mut body = vec![0; frame_len(prefix)?];
    reader.read_exact(&mut body)?;
    decode_body(&body).map(Some)
}

/// Writes one message as a frame and flushes it.
///
/// # Errors
/// Returns the errors of [`encode_frame`], and [`Error::Io`] when writing fails.
pub fn write_frame<W: Write + ?Sized>(writer: &mut W, message: &Message) -> Result<()> {
    writer.write_all(&encode_frame(message)?)?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use serde_json::json;

    use super::*;
    use crate::test_support::fixture;

    fn every_message() -> Vec<Message> {
        let input = serde_json::from_value(fixture("permission-request-write.json"))
            .expect("fixture parses");
        let output =
            serde_json::from_value(fixture("answer-permission-deny.json")).expect("answer parses");
        vec![
            Message::HookEvent {
                input,
                wait_ms: Some(590_000),
                relay: Some(4242),
            },
            Message::HookReply {
                output: Some(output),
            },
            Message::HookReply { output: None },
            Message::RelayHello {
                relay_pid: 10,
                child_pid: 11,
                cwd: PathBuf::from("/Users/dev/scratch"),
            },
            Message::RelaySend {
                text: "first line\nsecond line".to_owned(),
            },
            Message::RelayInterrupt,
            Message::RelayResult {
                outcome: RelayOutcome::Sent,
            },
            Message::RelayResult {
                outcome: RelayOutcome::Refused {
                    reason: RelayRefusal::Typing,
                },
            },
            Message::Error {
                code: ErrorCode::Malformed,
                message: "bad".to_owned(),
            },
        ]
    }

    fn raw_frame(body: &serde_json::Value) -> Vec<u8> {
        let body = serde_json::to_vec(body).expect("serializes");
        let mut frame = u32::try_from(body.len())
            .expect("small")
            .to_be_bytes()
            .to_vec();
        frame.extend(body);
        frame
    }

    #[test]
    fn test_message_every_variant_round_trips_through_a_frame() {
        let mut stream = Vec::new();
        for message in every_message() {
            write_frame(&mut stream, &message).expect("writes");
        }

        let mut reader = Cursor::new(stream);
        for message in every_message() {
            let read = read_frame(&mut reader).expect("reads").expect("a frame");
            assert_eq!(read, message);
        }
        assert!(read_frame(&mut reader).expect("clean end").is_none());
    }

    #[test]
    fn test_message_kinds_lists_every_variant_once() {
        let kinds: Vec<String> = every_message()
            .iter()
            .map(|message| {
                let value = serde_json::to_value(message).expect("serializes");
                value["type"].as_str().expect("has a type").to_owned()
            })
            .collect();

        for kind in &kinds {
            assert!(Message::KINDS.contains(&kind.as_str()), "{kind} missing");
        }
        for kind in Message::KINDS {
            assert!(
                kinds.iter().any(|seen| seen == kind),
                "{kind} has no example"
            );
        }
    }

    #[test]
    fn test_frame_carries_version_and_big_endian_length() {
        let frame = encode_frame(&Message::RelayInterrupt).expect("encodes");

        let len = u32::from_be_bytes(frame[..4].try_into().expect("prefix"));
        let body: serde_json::Value = serde_json::from_slice(&frame[4..]).expect("json body");
        assert_eq!(len as usize, frame.len() - 4);
        assert_eq!(body, json!({"v": 1, "type": "relay_interrupt"}));
    }

    #[test]
    fn test_read_frame_other_version_is_refused_and_stream_goes_on() {
        let mut stream = raw_frame(&json!({"v": 2, "type": "relay_interrupt"}));
        write_frame(&mut stream, &Message::RelayInterrupt).expect("writes");
        let mut reader = Cursor::new(stream);

        let error = read_frame(&mut reader).expect_err("version 2 is refused");

        assert!(matches!(
            error,
            Error::UnsupportedVersion {
                found: 2,
                supported: 1
            }
        ));
        assert!(matches!(
            Message::from_error(&error),
            Some(Message::Error {
                code: ErrorCode::UnsupportedVersion,
                ..
            })
        ));
        let next = read_frame(&mut reader).expect("next frame reads");
        assert_eq!(next, Some(Message::RelayInterrupt));
    }

    #[test]
    fn test_read_frame_unknown_type_names_it() {
        let mut reader = Cursor::new(raw_frame(&json!({"v": 1, "type": "game_hello"})));

        let error = read_frame(&mut reader).expect_err("unknown type");

        assert!(matches!(&error, Error::UnknownMessage { kind } if kind == "game_hello"));
        assert!(matches!(
            Message::from_error(&error),
            Some(Message::Error {
                code: ErrorCode::UnknownMessage,
                ..
            })
        ));
    }

    #[test]
    fn test_read_frame_known_type_with_extra_fields_parses() {
        let body = json!({"v": 1, "type": "relay_send", "text": "hi", "paste_ms": 300});

        let message = read_frame(&mut Cursor::new(raw_frame(&body))).expect("reads");

        assert_eq!(
            message,
            Some(Message::RelaySend {
                text: "hi".to_owned()
            })
        );
    }

    #[test]
    fn test_hook_event_from_a_hook_without_relay_field_has_none() {
        let body = json!({
            "v": 1,
            "type": "hook_event",
            "input": fixture("stop.json"),
        });

        let message = read_frame(&mut Cursor::new(raw_frame(&body))).expect("reads");

        assert!(matches!(
            message,
            Some(Message::HookEvent {
                wait_ms: None,
                relay: None,
                ..
            })
        ));
    }

    #[test]
    fn test_read_frame_malformed_body_is_a_json_error() {
        let mut frame = 5u32.to_be_bytes().to_vec();
        frame.extend(b"{oops");

        let error = read_frame(&mut Cursor::new(frame)).expect_err("malformed");

        assert!(matches!(error, Error::Json(_)));
        assert!(matches!(
            Message::from_error(&error),
            Some(Message::Error {
                code: ErrorCode::Malformed,
                ..
            })
        ));
    }

    #[test]
    fn test_read_frame_over_limit_is_refused_before_reading_the_body() {
        let len = u32::try_from(MAX_FRAME_LEN + 1).expect("fits");
        let mut reader = Cursor::new(len.to_be_bytes().to_vec());

        let error = read_frame(&mut reader).expect_err("too large");

        assert!(matches!(error, Error::FrameTooLarge { max, .. } if max == MAX_FRAME_LEN));
        assert_eq!(reader.position(), 4);
    }

    #[test]
    fn test_encode_frame_over_limit_is_refused() {
        let message = Message::RelaySend {
            text: "x".repeat(MAX_FRAME_LEN),
        };

        assert!(matches!(
            encode_frame(&message),
            Err(Error::FrameTooLarge { .. })
        ));
    }

    #[test]
    fn test_read_frame_stream_ending_inside_a_frame_is_an_error() {
        let frame = encode_frame(&Message::RelayInterrupt).expect("encodes");

        let short_prefix = read_frame(&mut Cursor::new(frame[..2].to_vec()));
        let short_body = read_frame(&mut Cursor::new(frame[..frame.len() - 1].to_vec()));

        assert!(matches!(short_prefix, Err(Error::Io(_))));
        assert!(matches!(short_body, Err(Error::Io(_))));
    }

    #[test]
    fn test_message_from_io_error_has_no_reply() {
        let error = Error::from(io::Error::other("reset"));

        assert_eq!(Message::from_error(&error), None);
    }
}
