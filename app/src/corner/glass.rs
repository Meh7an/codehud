use codehud_core::corner::Rect;
use objc2::{MainThreadMarker, rc::Retained, runtime::AnyClass};
use objc2_app_kit::{NSGlassEffectView, NSGlassEffectViewStyle, NSWindowOrderingMode};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use super::panel::Panel;

/// The system's glass behind the plates: one NSGlassEffectView, style Clear (Mehran, M0.4),
/// per plate, below the plate view.
#[derive(Debug)]
pub(super) struct Glass {
    available: bool,
    views: Vec<Retained<NSGlassEffectView>>,
}

impl Glass {
    /// No glass yet; notes whether this macOS has NSGlassEffectView (macOS 26 or newer).
    pub(super) fn new() -> Self {
        Self {
            available: AnyClass::get(c"NSGlassEffectView").is_some(),
            views: Vec::new(),
        }
    }

    /// Whether this macOS has the glass.
    pub(super) fn is_available(&self) -> bool {
        self.available
    }

    /// Puts one glass view behind each of `plates`: its frame in the window's content view
    /// (logical px, y going down, as winit's flipped view counts) and its corner radius. Views
    /// left over are removed; without the glass on this macOS, every view is.
    pub(super) fn set(&mut self, panel: &Panel, plates: &[(Rect, f64)], mtm: MainThreadMarker) {
        if !self.available {
            self.clear();
            return;
        }
        while self.views.len() > plates.len() {
            if let Some(view) = self.views.pop() {
                view.removeFromSuperview();
            }
        }
        while self.views.len() < plates.len() {
            let view = NSGlassEffectView::initWithFrame(mtm.alloc(), NSRect::ZERO);
            view.setStyle(NSGlassEffectViewStyle::Clear);
            panel.content().addSubview_positioned_relativeTo(
                &view,
                NSWindowOrderingMode::Below,
                Some(panel.plate()),
            );
            self.views.push(view);
        }
        for (view, (rect, radius)) in self.views.iter().zip(plates) {
            view.setFrame(NSRect::new(
                NSPoint::new(rect.origin.x, rect.origin.y),
                NSSize::new(rect.size.width, rect.size.height),
            ));
            view.setCornerRadius(*radius);
        }
    }

    /// Takes every glass view away.
    pub(super) fn clear(&mut self) {
        for view in self.views.drain(..) {
            view.removeFromSuperview();
        }
    }

    /// How many glass views are up.
    pub(super) fn count(&self) -> usize {
        self.views.len()
    }
}
