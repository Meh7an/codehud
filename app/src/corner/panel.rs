use std::{ffi::c_void, ptr};

use anyhow::{Context, Result, bail, ensure};
use codehud_core::corner::{Display, Rect};
use objc2::{
    ClassType, MainThreadMarker, MainThreadOnly, Message, define_class, ffi, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool},
    sel,
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSAutoresizingMaskOptions,
    NSFloatingWindowLevel, NSPanel, NSResponder, NSScreen, NSView, NSWindow,
    NSWindowCollectionBehavior, NSWindowOcclusionState, NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_foundation::{NSObject, NSPoint, NSRect, NSSize, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

const APPEARANCE_KEY_PATH: &str = "effectiveAppearance";
/// `NSKeyValueObservingOptionNew | NSKeyValueObservingOptionOld`, as winit registers it.
const KVO_NEW_AND_OLD: usize = 0x01 | 0x02;

define_class!(
    // SAFETY: NSPanel has no subclassing requirements, and this class adds no instance
    // variables and no Drop, so `Panel::adopt` can move a live winit window into it.
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CodeHudCornerPanel"]
    struct CornerPanel;

    impl CornerPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            false
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> bool {
            false
        }
    }
);

define_class!(
    // SAFETY: as `CornerPanel`: no instance variables and no Drop, so `Panel::adopt_for_typing`
    // can move a live winit window into it.
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CodeHudTypingPanel"]
    struct TypingPanel;

    impl TypingPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            true
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> bool {
            false
        }
    }
);

define_class!(
    // SAFETY: NSView has no subclassing requirements; this class adds no instance variables
    // and no Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CodeHudPlateView"]
    struct PlateView;

    impl PlateView {
        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> *mut NSView {
            ptr::null_mut()
        }
    }
);

/// winit's window moved into a non-activating panel on every Space, with the view wgpu draws
/// into above any glass.
#[derive(Debug)]
pub(crate) struct Panel {
    panel: Retained<NSPanel>,
    content: Retained<NSView>,
    plate: Retained<NSView>,
}

impl Panel {
    /// Moves winit's window into `CornerPanel` and sets it up as M0.4 found it must be: a
    /// non-activating floating panel that becomes key only if needed, stays on deactivation,
    /// has no shadow, joins every Space and full-screen Space, stays put in Mission Control,
    /// is left out of window cycling, and is always dark.
    ///
    /// winit observes the window's `effectiveAppearance`, so the instance is really a
    /// key-value-observing subclass; that observer comes off before the swap and goes back on
    /// after it. Observers AppKit registered before the swap stay orphaned, and `NSWindow`'s
    /// dealloc throws when it removes them, so the panel must never be deallocated.
    ///
    /// # Errors
    /// Fails when the window is not an AppKit window, has no delegate, or the panel class
    /// needs more memory than winit's instance has.
    pub(super) fn adopt(window: &Window, mtm: MainThreadMarker) -> Result<Self> {
        Self::adopt_as(window, CornerPanel::class(), mtm)
    }

    /// As [`Self::adopt`], into a panel that becomes key when clicked or told to, so a text
    /// field in it takes typing and input methods while another app stays in front (the
    /// composer, M4.3d).
    ///
    /// # Errors
    /// As [`Self::adopt`].
    pub(crate) fn adopt_for_typing(window: &Window, mtm: MainThreadMarker) -> Result<Self> {
        Self::adopt_as(window, TypingPanel::class(), mtm)
    }

    fn adopt_as(window: &Window, to: &AnyClass, mtm: MainThreadMarker) -> Result<Self> {
        let content = content_view(window)?;
        let ns_window = content.window().context("the winit view has no window")?;
        // SAFETY: `delegate` is a plain NSWindow getter.
        let delegate: Option<Retained<AnyObject>> = unsafe { msg_send![&ns_window, delegate] };
        let delegate = delegate.context("the winit window has no delegate")?;
        let key_path = NSString::from_str(APPEARANCE_KEY_PATH);
        // SAFETY: removes the one observation winit registered in `WindowDelegate::new`.
        let _: () =
            unsafe { msg_send![&ns_window, removeObserver: &*delegate, forKeyPath: &*key_path] };
        let base = AnyObject::class(&ns_window);
        ensure!(
            to.instance_size() <= base.instance_size(),
            "{} instances need {} bytes, {} has {}",
            class_name(to),
            to.instance_size(),
            class_name(base),
            base.instance_size()
        );
        // SAFETY: both panel classes descend from NSWindow like winit's class, override only
        // methods and fit in the existing instance (checked above); no observer is registered
        // now.
        let panel = unsafe {
            ffi::object_setClass(Retained::as_ptr(&ns_window).cast_mut().cast(), to);
            Retained::cast_unchecked::<NSPanel>(ns_window)
        };
        // SAFETY: registers winit's observation again with its original options (new and old)
        // and null context; winit removes it in `WindowDelegate::drop`.
        let _: () = unsafe {
            msg_send![
                &panel,
                addObserver: &*delegate,
                forKeyPath: &*key_path,
                options: KVO_NEW_AND_OLD,
                context: ptr::null_mut::<c_void>()
            ]
        };
        panel.setStyleMask(panel.styleMask() | NSWindowStyleMask::NonactivatingPanel);
        panel.setFloatingPanel(true);
        panel.setLevel(NSFloatingWindowLevel);
        panel.setBecomesKeyOnlyIfNeeded(true);
        panel.setHidesOnDeactivate(false);
        panel.setHasShadow(false);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        // SAFETY: an AppKit string constant, valid for the life of the process.
        let dark = NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua });
        panel.setAppearance(dark.as_deref());
        let plate = add_plate_view(&content, mtm);
        Ok(Self {
            panel,
            content,
            plate,
        })
    }

    /// Puts the panel on screen without activating CodeHUD.
    pub(crate) fn show(&self) {
        self.panel.orderFrontRegardless();
    }

    /// Whether the panel takes the keyboard now.
    pub(crate) fn is_key(&self) -> bool {
        self.panel.isKeyWindow()
    }

    /// Takes the panel off screen; it is never closed.
    pub(super) fn hide(&self) {
        self.panel.orderOut(None);
    }

    /// Moves the panel to `frame`, in the system's coordinates with y going down.
    pub(super) fn set_frame(&self, frame: Rect, mtm: MainThreadMarker) {
        self.panel
            .setFrame_display(to_appkit(frame, primary_height(mtm)), true);
    }

    /// Lets clicks through to the apps below, or catches them.
    pub(super) fn set_ignores_mouse(&self, ignores: bool) {
        self.panel.setIgnoresMouseEvents(ignores);
    }

    /// Sets AppKit's private prevents-activation flag and returns whether it reads true now.
    /// AppKit sets it only when an NSPanel is created non-activating, which the class swap
    /// skips, and changing the style mask later leaves it alone; without it, every click on
    /// the panel activates CodeHUD (M0.4).
    pub(crate) fn prevent_activation(&self) -> bool {
        // SAFETY: `respondsToSelector:` is safe on any NSObject; the setter takes a BOOL and the
        // getter returns one, and each is sent only when the window answers it.
        unsafe {
            let settable: bool =
                msg_send![&self.panel, respondsToSelector: sel!(_setPreventsActivation:)];
            if settable {
                let _: () = msg_send![&self.panel, _setPreventsActivation: Bool::YES];
            }
            let readable: bool =
                msg_send![&self.panel, respondsToSelector: sel!(_preventsActivation)];
            readable && {
                let value: Bool = msg_send![&self.panel, _preventsActivation];
                value.as_bool()
            }
        }
    }

    /// winit's content view, which holds the glass views and the plate view.
    pub(super) fn content(&self) -> &NSView {
        &self.content
    }

    /// The view wgpu draws into, above every other subview.
    pub(super) fn plate(&self) -> &NSView {
        &self.plate
    }

    /// The plate view, retained, for the surface that draws into it.
    pub(crate) fn retained_plate(&self) -> Retained<NSView> {
        self.plate.clone()
    }

    /// The panel's state, for the dev command's `info`.
    pub(crate) fn describe(&self) -> String {
        let frame = self.panel.frame();
        let screen = self.panel.screen().map_or_else(
            || "no screen".to_owned(),
            |screen| {
                format!(
                    "{} at {:.1}x",
                    screen.localizedName(),
                    screen.backingScaleFactor()
                )
            },
        );
        let visible = self
            .panel
            .occlusionState()
            .contains(NSWindowOcclusionState::Visible);
        format!(
            "class {}; AppKit frame ({:.0}, {:.0}) {:.0}x{:.0} on {screen}; level {}; \
             collection {:#x}; style {:#x}; key {}; on screen {}; occlusion visible {visible}; \
             ignores clicks {}",
            class_name(AnyObject::class(&self.panel)),
            frame.origin.x,
            frame.origin.y,
            frame.size.width,
            frame.size.height,
            self.panel.level(),
            self.panel.collectionBehavior().0,
            self.panel.styleMask().0,
            self.panel.isKeyWindow(),
            self.panel.isVisible(),
            self.panel.ignoresMouseEvents(),
        )
    }
}

/// Every display, in the system's coordinates with y going down from the main display's top
/// edge; the first screen AppKit lists is the main display, the one with the menu bar.
pub(super) fn displays(mtm: MainThreadMarker) -> Vec<Display> {
    let screens = NSScreen::screens(mtm);
    let height = primary_height(mtm);
    screens
        .iter()
        .enumerate()
        .map(|(index, screen)| Display {
            frame: from_appkit(screen.frame(), height),
            visible: from_appkit(screen.visibleFrame(), height),
            main: index == 0,
        })
        .collect()
}

/// The main display's height: AppKit's y goes up from that display's bottom edge.
fn primary_height(mtm: MainThreadMarker) -> f64 {
    NSScreen::screens(mtm)
        .iter()
        .next()
        .map_or(0.0, |screen| screen.frame().size.height)
}

fn from_appkit(rect: NSRect, height: f64) -> Rect {
    Rect::new(
        rect.origin.x,
        height - (rect.origin.y + rect.size.height),
        rect.size.width,
        rect.size.height,
    )
}

fn to_appkit(rect: Rect, height: f64) -> NSRect {
    NSRect::new(
        NSPoint::new(rect.origin.x, height - (rect.origin.y + rect.size.height)),
        NSSize::new(rect.size.width, rect.size.height),
    )
}

/// Adds a view above every other subview of `content` for wgpu to draw into, so glass views
/// added below stay behind the plate; it lets every click through to winit's view.
fn add_plate_view(content: &NSView, mtm: MainThreadMarker) -> Retained<NSView> {
    // SAFETY: `initWithFrame:` is NSView's designated initializer.
    let view: Retained<PlateView> =
        unsafe { msg_send![mtm.alloc::<PlateView>(), initWithFrame: content.bounds()] };
    view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    view.setWantsLayer(true);
    content.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Above, None);
    Retained::into_super(view)
}

/// winit's content view, retained.
///
/// # Errors
/// Fails when the window is not an AppKit window.
pub(crate) fn content_view(window: &Window) -> Result<Retained<NSView>> {
    let RawWindowHandle::AppKit(handle) = window.window_handle()?.as_raw() else {
        bail!("not an AppKit window");
    };
    // SAFETY: winit's AppKit handle points at its live content view, an NSView, for as long as
    // the window lives.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    Ok(view.retain())
}

fn class_name(class: &AnyClass) -> String {
    class.name().to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_appkit_rects_flip_and_come_back_unchanged() {
        let height = 1117.0;
        let appkit = NSRect::new(NSPoint::new(-1440.0, 200.0), NSSize::new(1440.0, 900.0));

        let flipped = from_appkit(appkit, height);
        let back = to_appkit(flipped, height);

        assert_eq!(flipped, Rect::new(-1440.0, 17.0, 1440.0, 900.0));
        assert_eq!(back, appkit);
    }
}
