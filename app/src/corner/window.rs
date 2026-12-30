use anyhow::{Context, Result};
use codehud_core::corner::{
    Backing, CornerWindow, Placement, Plate, Presence, Rect, Size, main_display,
};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::NSView;
use winit::{
    dpi::LogicalSize,
    event_loop::ActiveEventLoop,
    platform::macos::WindowAttributesExtMacOS,
    window::{Window, WindowLevel},
};

use super::{
    glass::Glass,
    panel::{self, Panel},
};

/// Whether the panel keeps from activating CodeHUD, known after its first show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Activation {
    /// Not shown yet.
    Unknown,
    /// AppKit's prevents-activation flag took: clicks may land on the panel.
    Prevented,
    /// The flag did not take, so clicks go through for good (Mehran, M0.4).
    ClickThroughForGood,
}

/// The corner window on macOS: winit's window as a non-activating panel (M0.4), glass views
/// behind its plates and a view on top for wgpu, placed on the main display.
#[derive(Debug)]
pub(crate) struct MacCornerWindow {
    window: Window,
    panel: Panel,
    glass: Glass,
    mtm: MainThreadMarker,
    placement: Placement,
    content: Size,
    frame: Option<Rect>,
    presence: Option<Presence>,
    activation: Activation,
    click_through: bool,
    backing: Backing,
    plates: Vec<Plate>,
}

impl MacCornerWindow {
    /// Creates the window hidden and inactive, moves it into the panel class and places it.
    /// It shows at the first [`CornerWindow::set_presence`] that asks for it.
    ///
    /// # Errors
    /// Fails off the main thread, when winit cannot create the window, or when the panel
    /// cannot adopt it.
    pub(crate) fn open(
        event_loop: &ActiveEventLoop,
        placement: Placement,
        content: Size,
    ) -> Result<Self> {
        let mtm = MainThreadMarker::new().context("the corner window opens off the main thread")?;
        let attributes = Window::default_attributes()
            .with_title("")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_visible(false)
            .with_active(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_inner_size(LogicalSize::new(
                content.width * placement.scale,
                content.height * placement.scale,
            ))
            .with_has_shadow(false);
        let window = event_loop.create_window(attributes)?;
        let panel = Panel::adopt(&window, mtm)?;
        let mut corner = Self {
            window,
            panel,
            glass: Glass::new(),
            mtm,
            placement,
            content,
            frame: None,
            presence: None,
            activation: Activation::Unknown,
            click_through: false,
            backing: Backing::Tone,
            plates: Vec::new(),
        };
        corner.place();
        Ok(corner)
    }

    /// The winit window, for its id, size and scale factor.
    pub(crate) fn window(&self) -> &Window {
        &self.window
    }

    /// The view the stand-in plate draws into.
    pub(crate) fn plate_view(&self) -> Retained<NSView> {
        self.panel.retained_plate()
    }

    /// Whether this macOS has the glass.
    pub(crate) fn has_glass(&self) -> bool {
        self.glass.is_available()
    }

    /// The presence last asked for.
    pub(crate) fn presence(&self) -> Option<Presence> {
        self.presence
    }

    /// The window's state, for the dev command's `info`.
    pub(crate) fn describe(&self) -> String {
        let frame = self.frame.map_or_else(
            || "not placed (no display)".to_owned(),
            |frame| {
                format!(
                    "({:.0}, {:.0}) {:.0}x{:.0}",
                    frame.origin.x, frame.origin.y, frame.size.width, frame.size.height
                )
            },
        );
        format!(
            "frame {frame} (y down from the main display's top); {:?}, scale {:.2}, edge {:.0}; \
             presence {:?}; activation {:?}; click-through {}; backing {:?} with {} glass \
             view(s); glass on this macOS {}\n  panel: {}",
            self.placement.corner,
            self.placement.scale,
            self.placement.edge,
            self.presence,
            self.activation,
            self.click_through,
            self.backing,
            self.glass.count(),
            self.glass.is_available(),
            self.panel.describe(),
        )
    }

    /// Every display's frame and visible frame, the main one marked, for the dev command.
    pub(crate) fn describe_displays(&self) -> String {
        let rect = |rect: Rect| {
            format!(
                "({:.0}, {:.0}) {:.0}x{:.0}",
                rect.origin.x, rect.origin.y, rect.size.width, rect.size.height
            )
        };
        let displays: Vec<String> = panel::displays(self.mtm)
            .iter()
            .map(|display| {
                format!(
                    "{}{}, visible {}",
                    if display.main { "main " } else { "" },
                    rect(display.frame),
                    rect(display.visible)
                )
            })
            .collect();
        if displays.is_empty() {
            "none".to_owned()
        } else {
            displays.join("; ")
        }
    }

    fn place(&mut self) {
        let displays = panel::displays(self.mtm);
        let Some(display) = main_display(&displays) else {
            return;
        };
        let frame = self.placement.frame(display.visible, self.content);
        self.panel.set_frame(frame, self.mtm);
        self.frame = Some(frame);
    }

    fn apply_glass(&mut self) {
        if self.backing != Backing::Glass {
            self.glass.clear();
            return;
        }
        let plates: Vec<(Rect, f64)> = self
            .plates
            .iter()
            .map(|plate| {
                (
                    self.placement.scaled(plate.rect),
                    plate.radius * self.placement.scale,
                )
            })
            .collect();
        self.glass.set(&self.panel, &plates, self.mtm);
    }

    fn show(&mut self) {
        self.panel.show();
        if self.activation == Activation::Unknown {
            self.activation = if self.panel.prevent_activation() {
                Activation::Prevented
            } else {
                self.panel.set_ignores_mouse(true);
                self.click_through = true;
                Activation::ClickThroughForGood
            };
        }
    }
}

impl CornerWindow for MacCornerWindow {
    fn set_layout(&mut self, placement: Placement, content: Size) {
        if (placement, content) == (self.placement, self.content) {
            return;
        }
        self.placement = placement;
        self.content = content;
        self.place();
        self.apply_glass();
        self.request_redraw();
    }

    fn displays_changed(&mut self) {
        self.place();
        self.request_redraw();
    }

    fn set_presence(&mut self, presence: Presence) {
        if self.presence == Some(presence) {
            return;
        }
        self.presence = Some(presence);
        if presence.is_shown() {
            self.show();
            self.request_redraw();
        } else {
            self.panel.hide();
        }
    }

    fn set_click_through(&mut self, through: bool) -> bool {
        if self.activation != Activation::ClickThroughForGood {
            self.panel.set_ignores_mouse(through);
            self.click_through = through;
        }
        self.click_through
    }

    fn set_backing(&mut self, backing: Backing, plates: &[Plate]) {
        self.backing = backing;
        self.plates = plates.to_vec();
        self.apply_glass();
        self.request_redraw();
    }

    fn request_redraw(&self) {
        self.window.request_redraw();
    }
}
