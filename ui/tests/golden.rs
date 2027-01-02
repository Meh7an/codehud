//! Golden images of the Settings and Setup windows in the light and dark themes, as
//! `design/screens/windows.html` draws them: General and Accessibility at the size Settings
//! opens at, General at Settings' smallest height scrolled to its end with its bar showing, and
//! Setup's first step; and the HUD at rest in the dark HUD theme as `design/screens/hud.html`
//! draws it: a chat that needs you, summoned with no chats, and the connection lost in the
//! top-left corner. The references are this renderer's images, checked side by side with the
//! windows and HUD pages.

#[path = "../../render/tests/support/golden.rs"]
mod support;

use std::{
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use codehud_core::{
    Corner, Settings,
    shared::{
        ChoiceOption, ChoiceQuestion, ConnectionStatus, Event, Question, QuestionId, QuestionKind,
        Session, SessionId, SessionState,
    },
    theme::{DesignId, Theme, text, tokens},
};
use codehud_kit::{Button, ButtonKind, HudPlate, Look, PointerEvent, Status, Text, TextKind};
use codehud_render::{
    Color, Fill, Frame, Gpu, Icon, Motion, OffscreenTarget, Outline, Point, Rect, Renderer, Scene,
    Shape, Size, TextOptions,
};
use codehud_ui::{RestHud, Section, SettingsWindow, SetupWindow, SystemLook};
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

/// A sample chat in `folder`, as hud.html's frames name them.
fn chat(folder: &str, state: SessionState, questions: Vec<Question>) -> Event {
    Event::SessionChanged {
        session: Session {
            id: SessionId::new(folder),
            cwd: format!("/Users/sam/work/{folder}").into(),
            name: None,
            pid: None,
            relayed: false,
            state,
            questions,
        },
    }
}

/// hud.html's sample question, asked as a choice.
fn store_question() -> Question {
    Question {
        id: QuestionId::new(1),
        agent_type: None,
        kind: QuestionKind::Choice {
            questions: vec![ChoiceQuestion {
                question: text::card_question().to_owned(),
                header: "Store".to_owned(),
                options: vec![ChoiceOption {
                    label: "Redis".to_owned(),
                    description: String::new(),
                }],
                multi_select: false,
            }],
        },
    }
}

/// The HUD at rest in `corner` over the spec pages' dark game cell (`color.neutral.875`),
/// after `events` and the HUD summoned or not, drawn once the ticker has slid out.
fn rest(name: &str, corner: Corner, summoned: bool, events: &[Event]) {
    let _turn = GPU_TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let mut canvas = Canvas::new(Theme::Dark);
    let start = Instant::now();
    let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
    let mut settings = Settings::default();
    settings.general.corner = Some(corner);
    let mut hud = RestHud::new(
        Look::new(tokens, Motion::Full),
        HudPlate::new(DesignId::DEFAULT, true),
        &settings,
        &mut canvas.renderer,
    );
    for event in events {
        hud.event(event, &mut canvas.renderer, start);
    }
    hud.set_summoned(summoned, &mut canvas.renderer, start);
    hud.tick(&mut canvas.renderer, start + AFTER);
    let size = hud.size();
    let mut scene = Scene::new();
    scene.push(
        Shape::new(
            Rect::new(0.0, 0.0, size.width, size.height),
            Outline::Rounded { radius: 0.0 },
        )
        .fill(Fill::Solid(Color::token(tokens.color.neutral._875))),
    );
    hud.paint(&mut scene, start + AFTER);
    canvas.draw(name, size, &scene);
}

#[test]
fn test_rest_with_a_chat_that_needs_you_matches_its_golden_image() {
    let events = [
        chat(
            "api-server",
            SessionState::NeedsAnswer,
            vec![store_question()],
        ),
        chat("web-app", SessionState::Running, Vec::new()),
        chat("cli", SessionState::Running, Vec::new()),
        chat(
            "docs",
            SessionState::Done,
            vec![Question {
                id: QuestionId::new(2),
                agent_type: None,
                kind: QuestionKind::EndOfTurn {
                    result: Some("Updated the guide.".to_owned()),
                },
            }],
        ),
    ];
    rest("rest-needs-dark", Corner::BottomRight, false, &events);
}

#[test]
fn test_rest_summoned_with_no_chats_matches_its_golden_image() {
    rest("rest-empty-dark", Corner::BottomRight, true, &[]);
}

#[test]
fn test_rest_with_the_connection_lost_in_the_top_left_matches_its_golden_image() {
    let events = [
        Event::Connection {
            status: ConnectionStatus::Lost,
        },
        chat(
            "api-server",
            SessionState::NeedsAnswer,
            vec![store_question()],
        ),
        chat("web-app", SessionState::Running, Vec::new()),
        chat("cli", SessionState::Running, Vec::new()),
    ];
    rest(
        "rest-offline-top-left-dark",
        Corner::TopLeft,
        false,
        &events,
    );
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
