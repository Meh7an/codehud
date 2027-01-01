//! Golden images of the Settings and Setup windows in the light and dark themes, as
//! `design/screens/windows.html` draws them: General and Accessibility at the size Settings
//! opens at, General at Settings' smallest height scrolled to its end with its bar showing, and
//! Setup's first step. The references are this renderer's images, checked side by side with
//! the windows page.

#[path = "../../render/tests/support/golden.rs"]
mod support;

use std::{
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use codehud_core::{
    Settings,
    theme::{DesignId, Theme, text, tokens},
};
use codehud_kit::{Button, ButtonKind, Look, PointerEvent, Status, Text, TextKind};
use codehud_render::{
    Color, Frame, Gpu, Icon, Motion, OffscreenTarget, Point, Renderer, Scene, Size, TextOptions,
};
use codehud_ui::{Section, SettingsWindow, SetupWindow, SystemLook};
use support::check;

/// Physical px per logical px: a Retina display.
const SCALE: f32 = 2.0;
/// When windows are drawn: after every spring has settled.
const AFTER: Duration = Duration::from_secs(1);
/// The sample Claude Code the windows page's first step found.
const SAMPLE_VERSION: &str = "2.4.1";
const SAMPLE_PATH: &str = "/usr/local/bin/claude";

/// One window's device at a time, as the kit's golden sheets draw.
static GPU_TURN: Mutex<()> = Mutex::new(());

/// A headless device and a renderer for `theme`.
struct Canvas {
    gpu: Gpu,
    renderer: Renderer,
}

impl Canvas {
    fn new(theme: Theme) -> Self {
        let tokens = tokens(theme, DesignId::DEFAULT);
        let gpu = Gpu::headless().expect("an adapter, hardware or software");
        let options = TextOptions::for_tokens(tokens, "en-US", false);
        let renderer = Renderer::new(&gpu, tokens, &options);
        Self { gpu, renderer }
    }

    fn draw(&mut self, name: &str, size: Size, scene: &Scene) {
        let pixels_size = ((size.width * SCALE) as u32, (size.height * SCALE) as u32);
        let target = OffscreenTarget::new(&self.gpu, pixels_size.0, pixels_size.1);
        let frame = Frame {
            scale: SCALE,
            content_scale: 1.0,
            clear: Color::TRANSPARENT,
        };
        self.renderer
            .draw_offscreen(&self.gpu, &target, scene, &frame)
            .expect("the scene draws");
        let pixels = target.read(&self.gpu).expect("the frame reads back");
        check(name, pixels_size, &pixels, &self.gpu.describe());
    }
}

fn system(theme: Theme) -> SystemLook {
    SystemLook {
        dark: theme == Theme::Dark,
        ..SystemLook::default()
    }
}

fn theme_name(theme: Theme) -> &'static str {
    if theme == Theme::Dark {
        "dark"
    } else {
        "light"
    }
}

/// Settings showing `section` at the size it opens at.
fn settings_section(theme: Theme, section: Section, name: &str) {
    let _turn = GPU_TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let mut canvas = Canvas::new(theme);
    let start = Instant::now();
    let mut window = SettingsWindow::new(&Settings::default(), system(theme));
    let size = window.open_size();
    window.resize(size, &mut canvas.renderer);
    window.show(section, start);
    let mut scene = Scene::new();
    window.paint(&mut scene, start + AFTER);
    canvas.draw(&format!("{name}-{}", theme_name(theme)), size, &scene);
}

/// General at Settings' smallest size, scrolled to its end by the wheel, the pointer resting
/// in the section's margin so the bar shows.
fn settings_short(theme: Theme) {
    let _turn = GPU_TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let mut canvas = Canvas::new(theme);
    let start = Instant::now();
    let mut window = SettingsWindow::new(&Settings::default(), system(theme));
    let size = window.min_size();
    window.resize(size, &mut canvas.renderer);
    let tokens = window.kit().look().tokens;
    let margin_x = tokens.space.layout.sidebar_width + tokens.space.layout.window_margin / 2.0;
    let rest = Point::new(margin_x, size.height / 2.0);
    let wheel = PointerEvent::Wheel {
        at: rest,
        dx: 0.0,
        dy: size.height,
    };
    window.pointer(wheel, &mut canvas.renderer, start);
    window.pointer(PointerEvent::Moved(rest), &mut canvas.renderer, start);
    let mut scene = Scene::new();
    window.paint(&mut scene, start + AFTER);
    canvas.draw(
        &format!("settings-short-{}", theme_name(theme)),
        size,
        &scene,
    );
}

/// Setup's first step as the windows page draws it: Claude Code found, Continue.
fn setup_found(theme: Theme) {
    let _turn = GPU_TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let mut canvas = Canvas::new(theme);
    let start = Instant::now();
    let tokens = tokens(theme, DesignId::DEFAULT);
    let mut window = SetupWindow::new(Look::new(tokens, Motion::Full));
    let found = window.add_body(
        Text::new(
            TextKind::Body,
            text::setup_found(SAMPLE_VERSION, SAMPLE_PATH),
        )
        .with_icon(Icon::CheckCircle),
    );
    window.kit_mut().set_status(found, Status::Done, start);
    window.add_action(Button::new(text::setup_continue(), ButtonKind::Primary));
    let size = window.size();
    window.resize(size, &mut canvas.renderer);
    let mut scene = Scene::new();
    window.paint(&mut scene, start + AFTER);
    canvas.draw(&format!("setup-{}", theme_name(theme)), size, &scene);
}

#[test]
fn test_settings_general_matches_its_golden_images() {
    for theme in [Theme::Light, Theme::Dark] {
        settings_section(theme, Section::General, "settings-general");
    }
}

#[test]
fn test_settings_accessibility_matches_its_golden_images() {
    for theme in [Theme::Light, Theme::Dark] {
        settings_section(theme, Section::Accessibility, "settings-accessibility");
    }
}

#[test]
fn test_settings_at_its_smallest_scrolls_with_its_bar() {
    for theme in [Theme::Light, Theme::Dark] {
        settings_short(theme);
    }
}

#[test]
fn test_setup_matches_its_golden_images() {
    for theme in [Theme::Light, Theme::Dark] {
        setup_found(theme);
    }
}
