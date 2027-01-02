use codehud_core::corner::SystemLook;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel,
};
use objc2_app_kit::{
    NSApplicationDidChangeScreenParametersNotification, NSRunningApplication, NSWorkspace,
    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
    NSWorkspaceActiveSpaceDidChangeNotification, NSWorkspaceDidActivateApplicationNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObject};

/// Where the watcher sends each [`Signal`].
type Sink = Box<dyn Fn(Signal)>;

/// Something the system said changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Signal {
    /// AppKit's screen parameters changed: a display was added, removed, rearranged or made
    /// the main display, or its resolution changed.
    Displays,
    /// Reduce transparency or increase contrast changed.
    SystemLook,
    /// Another app came to the front.
    Front,
    /// Another Space became active, such as an app's full-screen Space.
    Space,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CodeHudCornerWatcher"]
    #[ivars = Sink]
    pub(crate) struct Watcher;

    impl Watcher {
        #[unsafe(method(screensChanged:))]
        fn screens_changed(&self, _notification: &NSNotification) {
            self.send(Signal::Displays);
        }

        #[unsafe(method(displayOptionsChanged:))]
        fn display_options_changed(&self, _notification: &NSNotification) {
            self.send(Signal::SystemLook);
        }

        #[unsafe(method(appActivated:))]
        fn app_activated(&self, _notification: &NSNotification) {
            self.send(Signal::Front);
        }

        #[unsafe(method(spaceChanged:))]
        fn space_changed(&self, _notification: &NSNotification) {
            self.send(Signal::Space);
        }
    }
);

impl Watcher {
    /// Starts watching AppKit's display changes and NSWorkspace's accessibility, app activation
    /// and Space notifications, each given to `send` as a [`Signal`]. The watcher must live as
    /// long as the event loop.
    pub(crate) fn start(send: impl Fn(Signal) + 'static, mtm: MainThreadMarker) -> Retained<Self> {
        let send: Sink = Box::new(send);
        let this = mtm.alloc::<Self>().set_ivars(send);
        // SAFETY: NSObject's `init` on a freshly allocated instance with its ivars set.
        let watcher: Retained<Self> = unsafe { msg_send![super(this), init] };
        let center = NSNotificationCenter::defaultCenter();
        let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
        // SAFETY: the watcher answers each selector with one NSNotification argument, the names
        // are AppKit constants valid for the life of the process, and the watcher outlives the
        // registrations (it lives as long as the app, which is never deallocated).
        unsafe {
            center.addObserver_selector_name_object(
                &watcher,
                sel!(screensChanged:),
                Some(NSApplicationDidChangeScreenParametersNotification),
                None,
            );
            workspace.addObserver_selector_name_object(
                &watcher,
                sel!(displayOptionsChanged:),
                Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                None,
            );
            workspace.addObserver_selector_name_object(
                &watcher,
                sel!(appActivated:),
                Some(NSWorkspaceDidActivateApplicationNotification),
                None,
            );
            workspace.addObserver_selector_name_object(
                &watcher,
                sel!(spaceChanged:),
                Some(NSWorkspaceActiveSpaceDidChangeNotification),
                None,
            );
        }
        watcher
    }

    fn send(&self, signal: Signal) {
        (self.ivars())(signal);
    }
}

/// The system's transparency and contrast settings; `glass` says whether this macOS has the
/// glass.
pub(crate) fn system_look(glass: bool) -> SystemLook {
    let workspace = NSWorkspace::sharedWorkspace();
    SystemLook {
        reduce_transparency: workspace.accessibilityDisplayShouldReduceTransparency(),
        increase_contrast: workspace.accessibilityDisplayShouldIncreaseContrast(),
        glass,
    }
}

/// What the system says about how windows look: `dark` as winit reads the app's appearance,
/// and the increase contrast and reduce motion settings.
pub(crate) fn window_look(dark: bool) -> codehud_ui::SystemLook {
    let workspace = NSWorkspace::sharedWorkspace();
    codehud_ui::SystemLook {
        dark,
        increase_contrast: workspace.accessibilityDisplayShouldIncreaseContrast(),
        reduce_motion: workspace.accessibilityDisplayShouldReduceMotion(),
    }
}

/// The frontmost app's process and name.
pub(crate) fn frontmost() -> Option<(u32, String)> {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|app| describe(&app))
}

/// The running app named `name`, ignoring letter case.
pub(super) fn running_app(name: &str) -> Option<(u32, String)> {
    NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter_map(|app| describe(&app))
        .find(|(_, app_name)| app_name.eq_ignore_ascii_case(name))
}

fn describe(app: &NSRunningApplication) -> Option<(u32, String)> {
    let pid = u32::try_from(app.processIdentifier()).ok()?;
    let name = app
        .localizedName()
        .map_or_else(String::new, |name| name.to_string());
    Some((pid, name))
}
