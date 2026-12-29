//! Telling the user's typing apart from what the terminal reports, in the bytes the relay passes
//! from the terminal to Claude Code. The relay may type a reply only while the input box holds
//! nothing the user typed: anything typed since the last Enter, Ctrl-C or Ctrl-U counts. Each
//! escape sequence is judged on its own, aware of the kitty keyboard protocol and
//! modifyOtherKeys that Claude Code turns on in iTerm2 and Ghostty, and of the reports
//! terminals send back (mouse, focus, cursor position, device attributes, colors, sizes).

const PASTE_START: &[u8] = b"200";
const PASTE_END: &[u8] = b"\x1b[201~";
const PENDING_LIMIT: usize = 4096;
const ENTER: u32 = 13;
const ESCAPE: u32 = 27;
const CTRL: u32 = 4;
const RELEASE: u32 = 3;
const CTRL_C: u32 = 99;
const CTRL_U: u32 = 117;

/// What one key or report does to the input box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Effect {
    Nothing,
    Typed,
    Cleared,
}

/// Follows the bytes typed into the terminal and tells whether the input box may hold the user's
/// text.
#[derive(Debug, Default)]
pub struct Detector {
    pending: Vec<u8>,
    in_paste: bool,
}

impl Detector {
    /// Reads the next bytes from the terminal; `Some(true)` when they leave typed text in the
    /// box, `Some(false)` when they clear it, none when they change nothing. A sequence cut
    /// between reads waits for the rest.
    pub fn feed(&mut self, chunk: &[u8]) -> Option<bool> {
        let mut bytes = std::mem::take(&mut self.pending);
        bytes.extend_from_slice(chunk);
        let mut typed = None;
        let mut start = 0;
        while start < bytes.len() {
            let Some((length, effect)) = self.token(&bytes[start..]) else {
                self.pending = bytes[start..].to_vec();
                break;
            };
            match effect {
                Effect::Typed => typed = Some(true),
                Effect::Cleared => typed = Some(false),
                Effect::Nothing => {}
            }
            start += length;
        }
        if self.pending.len() > PENDING_LIMIT {
            self.pending.clear();
            typed = Some(true);
        }
        typed
    }

    fn token(&mut self, bytes: &[u8]) -> Option<(usize, Effect)> {
        if self.in_paste {
            return self.pasted(bytes);
        }
        match bytes[0] {
            0x1b => self.escape(bytes),
            b'\r' | 0x03 | 0x15 => Some((1, Effect::Cleared)),
            _ => Some((1, Effect::Typed)),
        }
    }

    fn pasted(&mut self, bytes: &[u8]) -> Option<(usize, Effect)> {
        if let Some(index) = find(bytes, PASTE_END) {
            self.in_paste = false;
            return Some((index + PASTE_END.len(), Effect::Typed));
        }
        let kept = (1..PASTE_END.len())
            .rev()
            .find(|&length| bytes.ends_with(&PASTE_END[..length]))
            .unwrap_or(0);
        let consumed = bytes.len() - kept;
        (consumed > 0).then_some((consumed, Effect::Typed))
    }

    fn escape(&mut self, bytes: &[u8]) -> Option<(usize, Effect)> {
        match bytes.get(1) {
            None | Some(0x1b) => Some((1, Effect::Nothing)),
            Some(b'[') => self.csi(bytes),
            Some(b']' | b'P' | b'_' | b'^' | b'X') => {
                string_end(bytes).map(|length| (length, Effect::Nothing))
            }
            Some(b'O') => (bytes.len() > 2).then_some((3, Effect::Typed)),
            Some(_) => Some((2, Effect::Typed)),
        }
    }

    fn csi(&mut self, bytes: &[u8]) -> Option<(usize, Effect)> {
        let end = 2 + bytes[2..]
            .iter()
            .position(|byte| !(0x20..=0x3f).contains(byte))?;
        if !(0x40..=0x7e).contains(&bytes[end]) {
            return Some((end, Effect::Typed));
        }
        Some((end + 1, self.csi_effect(&bytes[2..end], bytes[end])))
    }

    fn csi_effect(&mut self, params: &[u8], last: u8) -> Effect {
        if matches!(params.first(), Some(b'<' | b'?' | b'>' | b'=')) {
            return Effect::Nothing;
        }
        match (params, last) {
            (b"", b'I' | b'O') | (_, b'R' | b't' | b'n' | b'y') => Effect::Nothing,
            (PASTE_START, b'~') => {
                self.in_paste = true;
                Effect::Typed
            }
            (_, b'u') => kitty_key(params),
            (_, b'~') if params.starts_with(b"27;") => modified_key(params),
            _ => Effect::Typed,
        }
    }
}

/// A key in the kitty keyboard protocol: `CSI code[:alternates];modifiers[:event] u`.
fn kitty_key(params: &[u8]) -> Effect {
    let text = std::str::from_utf8(params).unwrap_or_default();
    let mut fields = text.split(';');
    let code = number(fields.next());
    let modifiers = fields.next();
    let event = modifiers
        .and_then(|field| field.split(':').nth(1))
        .and_then(|value| value.parse().ok());
    if event == Some(RELEASE) {
        return Effect::Nothing;
    }
    key_effect(code, number(modifiers).unwrap_or(1))
}

/// A key in xterm's modifyOtherKeys form: `CSI 27;modifiers;code ~`.
fn modified_key(params: &[u8]) -> Effect {
    let text = std::str::from_utf8(params).unwrap_or_default();
    let mut fields = text.split(';').skip(1);
    let modifiers = number(fields.next()).unwrap_or(1);
    key_effect(number(fields.next()), modifiers)
}

fn key_effect(code: Option<u32>, modifiers: u32) -> Effect {
    let ctrl = modifiers.saturating_sub(1) & CTRL != 0;
    match code {
        Some(ENTER) if modifiers == 1 => Effect::Cleared,
        Some(ESCAPE) => Effect::Nothing,
        Some(CTRL_C | CTRL_U) if ctrl => Effect::Cleared,
        _ => Effect::Typed,
    }
}

fn number(field: Option<&str>) -> Option<u32> {
    field?.split(':').next()?.parse().ok()
}

/// The length of an OSC, DCS, APC, PM or SOS string up to its terminator, when it has arrived.
fn string_end(bytes: &[u8]) -> Option<usize> {
    let osc = bytes[1] == b']';
    bytes
        .iter()
        .enumerate()
        .skip(2)
        .find_map(|(index, &byte)| match byte {
            0x07 if osc => Some(index + 1),
            0x1b if bytes.get(index + 1) == Some(&b'\\') => Some(index + 2),
            _ => None,
        })
}

fn find(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    bytes
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed_all(chunks: &[&[u8]]) -> Vec<Option<bool>> {
        let mut detector = Detector::default();
        chunks.iter().map(|chunk| detector.feed(chunk)).collect()
    }

    #[test]
    fn test_feed_plain_text_marks_typed() {
        assert_eq!(feed_all(&[b"abc"]), [Some(true)]);
    }

    #[test]
    fn test_feed_enter_after_text_clears() {
        assert_eq!(feed_all(&[b"abc\r"]), [Some(false)]);
    }

    #[test]
    fn test_feed_legacy_ctrl_u_and_ctrl_c_clear() {
        assert_eq!(
            feed_all(&[b"abc", b"\x15", b"def", b"\x03"]),
            [Some(true), Some(false), Some(true), Some(false)]
        );
    }

    #[test]
    fn test_feed_terminal_reports_leave_state() {
        let reports: &[u8] = b"\x1b[I\x1b[<35;10;5M\x1b[?62;22c\x1b[?12;1R\x1bP>|ghostty 1.4.0\x1b\\\
            \x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\\x1b]10;rgb:ffff/ffff/ffff\x07\x1b[?997;1n\x1b[?5u\x1b[O";
        assert_eq!(feed_all(&[reports]), [None]);
    }

    #[test]
    fn test_feed_ghostty_startup_replies_leave_state() {
        assert_eq!(
            feed_all(&[
                b"\x1b[I",
                b"\x1bP>|ghostty 1.4.0\x1b\\",
                b"\x1b[?5u\x1b[?62;22;52c",
                b"\x1b[?2026;2$y",
                b"\x1b_Gi=31;OK\x1b\\\x1b[6;34;16t\x1b[?1016;2$y\x1b[?62;22;52c",
                b"\x1b[0n\x1b[4;2$y",
            ]),
            [None, None, None, None, None, None]
        );
    }

    #[test]
    fn test_feed_kitty_ctrl_u_clears() {
        assert_eq!(
            feed_all(&[b"abc", b"\x1b[117;5u"]),
            [Some(true), Some(false)]
        );
    }

    #[test]
    fn test_feed_kitty_ctrl_c_with_alternate_key_clears() {
        assert_eq!(
            feed_all(&[b"abc", b"\x1b[99:67;5u"]),
            [Some(true), Some(false)]
        );
    }

    #[test]
    fn test_feed_kitty_escape_leaves_state() {
        assert_eq!(feed_all(&[b"\x1b[27u"]), [None]);
    }

    #[test]
    fn test_feed_kitty_release_leaves_state() {
        assert_eq!(feed_all(&[b"\x1b[97;1:3u"]), [None]);
    }

    #[test]
    fn test_feed_kitty_shift_enter_marks_typed() {
        assert_eq!(feed_all(&[b"\x1b[13;2u"]), [Some(true)]);
    }

    #[test]
    fn test_feed_modify_other_keys_ctrl_u_clears() {
        assert_eq!(
            feed_all(&[b"abc", b"\x1b[27;5;117~"]),
            [Some(true), Some(false)]
        );
    }

    #[test]
    fn test_feed_paste_with_carriage_return_stays_typed() {
        assert_eq!(feed_all(&[b"\x1b[200~one\rtwo\x1b[201~"]), [Some(true)]);
    }

    #[test]
    fn test_feed_paste_end_split_across_reads_closes_paste() {
        assert_eq!(
            feed_all(&[b"\x1b[200~text\x1b[20", b"1~", b"\r"]),
            [Some(true), Some(true), Some(false)]
        );
    }

    #[test]
    fn test_feed_split_report_waits_for_rest() {
        assert_eq!(feed_all(&[b"\x1b[<35;1", b"0;5M"]), [None, None]);
    }

    #[test]
    fn test_feed_lone_escape_leaves_state() {
        assert_eq!(feed_all(&[b"\x1b"]), [None]);
    }

    #[test]
    fn test_feed_arrow_key_marks_typed() {
        assert_eq!(feed_all(&[b"\x1b[A"]), [Some(true)]);
    }
}
