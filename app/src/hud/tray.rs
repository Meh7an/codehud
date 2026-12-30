use std::sync::Arc;

use anyhow::{Context, Result};
use codehud_core::tray::{TrayAction, TrayIcon, TrayItem, TrayStatus};
use objc2::MainThreadMarker;
use objc2_app_kit::NSAccessibility;
use objc2_foundation::NSString;
use resvg::{tiny_skia, usvg};
use tray_icon::{
    Icon, TrayIconBuilder,
    menu::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
};

const IDLE_SVG: &[u8] = include_bytes!("../../../design/assets/app-icon/tray-idle.svg");
const NEEDS_YOU_SVG: &[u8] = include_bytes!("../../../design/assets/app-icon/tray-needs-you.svg");

/// Pixels per point the templates are drawn at; AppKit scales them down on a 1x display.
const PIXELS_PER_POINT: f32 = 2.0;

/// The menu bar icon: the design's two templates (D061), its accessible name and tooltip
/// (D070) and the menu (D047).
pub(crate) struct Tray {
    tray: tray_icon::TrayIcon,
    idle: Icon,
    needs_you: Icon,
    status: Option<TrayStatus>,
    items: Vec<TrayItem>,
}

impl Tray {
    /// Puts the icon in the menu bar, idle, with `items`; every pick goes to `send`. It must be
    /// made on the main thread once the event loop runs.
    ///
    /// # Errors
    /// Fails when a template cannot be drawn or AppKit refuses the status item.
    pub(crate) fn new(
        items: Vec<TrayItem>,
        send: impl Fn(TrayAction) + Send + Sync + 'static,
    ) -> Result<Self> {
        let idle = template(IDLE_SVG).context("drawing tray-idle.svg")?;
        let needs_you = template(NEEDS_YOU_SVG).context("drawing tray-needs-you.svg")?;
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if let Some(action) = action_of(event.id()) {
                send(action);
            }
        })));
        let tray = TrayIconBuilder::new()
            .with_icon_templated(idle.clone())
            .with_menu(Box::new(menu(&items)?))
            .build()
            .context("adding the tray icon")?;
        let mut this = Self {
            tray,
            idle,
            needs_you,
            status: None,
            items,
        };
        this.set_status(TrayStatus::of([]));
        Ok(this)
    }

    /// Shows `status`: the template, the tooltip and the accessible name.
    pub(crate) fn set_status(&mut self, status: TrayStatus) {
        if self.status.as_ref() == Some(&status) {
            return;
        }
        let icon = match status.icon {
            TrayIcon::Idle => self.idle.clone(),
            TrayIcon::NeedsYou => self.needs_you.clone(),
        };
        let _ = self.tray.set_icon_templated(Some(icon));
        let _ = self.tray.set_tooltip(Some(&status.name));
        if let (Some(item), Some(mtm)) = (self.tray.ns_status_item(), MainThreadMarker::new())
            && let Some(button) = item.button(mtm)
        {
            button.setAccessibilityLabel(Some(&NSString::from_str(&status.name)));
        }
        self.status = Some(status);
    }

    /// Shows `items` as the menu.
    ///
    /// # Errors
    /// Fails when the menu cannot be built.
    pub(crate) fn set_items(&mut self, items: Vec<TrayItem>) -> Result<()> {
        if items == self.items {
            return Ok(());
        }
        self.tray.set_menu(Some(Box::new(menu(&items)?)));
        self.items = items;
        Ok(())
    }
}

/// Draws an SVG from the design as a black template at [`PIXELS_PER_POINT`].
fn template(svg: &[u8]) -> Result<Icon> {
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default(), &usvg::Resolvers::default())?;
    let size = tree
        .size()
        .to_int_size()
        .scale_by(PIXELS_PER_POINT)
        .context("no size")?;
    let mut pixmap = tiny_skia::Pixmap::new(size.width(), size.height()).context("no pixels")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(PIXELS_PER_POINT, PIXELS_PER_POINT),
        &mut pixmap.as_mut(),
    );
    let rgba = pixmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue(), color.alpha()]
        })
        .collect();
    Ok(Icon::from_rgba_with_scale(
        rgba,
        size.width(),
        size.height(),
        f64::from(PIXELS_PER_POINT),
    )?)
}

const ACTIONS: [(TrayAction, &str); 5] = [
    (TrayAction::OpenSettings, "open-settings"),
    (TrayAction::QuietMode, "quiet-mode"),
    (TrayAction::ShowInside, "show-inside"),
    (TrayAction::GameSettings, "game-settings"),
    (TrayAction::Quit, "quit"),
];

fn id_of(action: TrayAction) -> MenuId {
    let name = ACTIONS
        .iter()
        .find(|(known, _)| *known == action)
        .map_or("unknown", |(_, name)| name);
    MenuId::new(name)
}

fn action_of(id: &MenuId) -> Option<TrayAction> {
    ACTIONS
        .iter()
        .find(|(_, name)| id.as_ref() == *name)
        .map(|(action, _)| *action)
}

fn menu(items: &[TrayItem]) -> Result<Menu> {
    let menu = Menu::new();
    for item in items {
        let entry: Box<dyn IsMenuItem> = match item {
            TrayItem::Action { action, label } => {
                Box::new(MenuItem::with_id(id_of(*action), label, true, None))
            }
            TrayItem::Check {
                action,
                label,
                checked,
            } => Box::new(CheckMenuItem::with_id(
                id_of(*action),
                label,
                true,
                *checked,
                None,
            )),
            TrayItem::Note { label } => Box::new(MenuItem::new(label, false, None)),
            TrayItem::Separator => Box::new(PredefinedMenuItem::separator()),
        };
        menu.append(entry.as_ref())?;
    }
    Ok(menu)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_both_templates_draw() {
        for svg in [IDLE_SVG, NEEDS_YOU_SVG] {
            assert!(template(svg).is_ok());
        }
    }

    #[test]
    fn test_every_action_has_its_own_menu_id() {
        for (action, _) in ACTIONS {
            assert_eq!(action_of(&id_of(action)), Some(action));
        }
    }
}
