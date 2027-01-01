use codehud_kit::Clipboard;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;

/// The system clipboard's plain text: the general pasteboard.
#[derive(Debug, Default)]
pub(super) struct Pasteboard;

impl Clipboard for Pasteboard {
    fn read_text(&mut self) -> Option<String> {
        let board = NSPasteboard::generalPasteboard();
        // SAFETY: an AppKit string constant, valid for the life of the process.
        let kind = unsafe { NSPasteboardTypeString };
        board.stringForType(kind).map(|text| text.to_string())
    }

    fn write_text(&mut self, text: &str) {
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        // SAFETY: as above.
        let kind = unsafe { NSPasteboardTypeString };
        board.setString_forType(&NSString::from_str(text), kind);
    }
}
