use std::time::Instant;

use codehud_core::{
    Corner, Density, HudSize, InputEvent, Motion as MotionSetting, Settings, theme::text,
};
use codehud_kit::{
    Control, Divider, Event, Id, Kit, PaneId, PointerEvent, Segmented, Select, SidebarItem, Slider,
    Status, Switch, Text, TextKind,
    accesskit::{ActionRequest, TreeUpdate},
};
use codehud_render::{Color, Icon, MeasureText, Rect, Scene, Size};

use crate::{look::SystemLook, plain};

/// A section of the Settings window, in the sidebar's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Section {
    /// Quiet mode, corner, density, HUD size and couch size.
    General,
    /// The design gallery (M5.7).
    Design,
    /// Remapping (M5.7).
    Controls,
    /// Inside games, and each game (M5.7).
    Games,
    /// The voice pack (M5.7).
    Voice,
    /// Claude Code's connection (M5.7).
    Connection,
    /// Motion, solid panels and high contrast.
    Accessibility,
    /// About CodeHUD (M5.7).
    About,
}

impl Section {
    /// Every section, in the sidebar's order.
    pub const ALL: [Self; 8] = [
        Self::General,
        Self::Design,
        Self::Controls,
        Self::Games,
        Self::Voice,
        Self::Connection,
        Self::Accessibility,
        Self::About,
    ];

    /// Its name, in the sidebar and as its title.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::General => text::settings_nav_general(),
            Self::Design => text::settings_nav_design(),
            Self::Controls => text::settings_nav_controls(),
            Self::Games => text::settings_nav_games(),
            Self::Voice => text::settings_nav_voice(),
            Self::Connection => text::settings_nav_connection(),
            Self::Accessibility => text::settings_nav_accessibility(),
            Self::About => text::settings_nav_about(),
        }
    }

    /// Its sidebar icon, as the windows page draws it.
    fn icon(self) -> Icon {
        match self {
            Self::General => Icon::Gear,
            Self::Design | Self::Accessibility => Icon::Eye,
            Self::Controls => Icon::Keyboard,
            Self::Games => Icon::GameController,
            Self::Voice => Icon::Microphone,
            Self::Connection => Icon::Plugs,
            Self::About => Icon::Article,
        }
    }

    fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|section| *section == self)
            .unwrap_or(0)
    }
}

/// The corner select's options, in its order.
const CORNERS: [Corner; 4] = [
    Corner::TopLeft,
    Corner::TopRight,
    Corner::BottomLeft,
    Corner::BottomRight,
];
/// The density segments, in their order.
const DENSITIES: [Density; 2] = [Density::Comfortable, Density::Compact];
/// The motion segments, in their order.
const MOTIONS: [MotionSetting; 3] = [
    MotionSetting::Full,
    MotionSetting::Reduced,
    MotionSetting::Off,
];

/// A setting's row: its name, the hint under it, its control and the line under the row.
#[derive(Debug, Clone, Copy)]
struct Row {
    name: Id,
    hint: Option<Id>,
    control: Id,
    divider: Id,
}

/// A section's page: its scrolling pane, its title and its rows.
#[derive(Debug, Clone)]
struct Page {
    pane: PaneId,
    title: Id,
    rows: Vec<Row>,
}

impl Page {
    fn ids(&self) -> Vec<Id> {
        let mut ids = vec![self.title];
        for row in &self.rows {
            ids.push(row.name);
            ids.extend(row.hint);
            ids.push(row.control);
            ids.push(row.divider);
        }
        ids
    }
}

/// The controls wired to settings.
#[derive(Debug, Clone, Copy)]
struct Wired {
    quiet: Id,
    corner: Id,
    density: Id,
    size: Id,
    couch: Id,
    motion: Id,
    solid: Id,
    contrast: Id,
}

/// The Settings window's content: the sidebar of sections and the section picked, each a page
/// that scrolls beside the sidebar (D113). General and Accessibility change settings the
/// moment a control changes; the others show their title until M5.7 fills them. It draws in
/// the system's theme and contrast (D116) and hands back the settings to save.
#[derive(Debug)]
pub struct SettingsWindow {
    kit: Kit,
    system: SystemLook,
    settings: Settings,
    section: Section,
    size: Size,
    items: Vec<Id>,
    pages: Vec<Page>,
    wired: Wired,
}

impl SettingsWindow {
    /// The window showing `settings`, General first, drawn as `system` says. Give it its size
    /// with [`Self::resize`] before drawing.
    #[must_use]
    pub fn new(settings: &Settings, system: SystemLook) -> Self {
        let now = Instant::now();
        let mut kit = Kit::new(system.look(settings.accessibility.motion()));
        let items = Section::ALL
            .iter()
            .map(|section| kit.add(SidebarItem::new(section.name(), section.icon())))
            .collect();
        let mut pages: Vec<Page> = Section::ALL
            .iter()
            .map(|section| {
                let pane = kit.add_pane();
                let title = kit.add_in(pane, Text::new(TextKind::Title, section.name()));
                Page {
                    pane,
                    title,
                    rows: Vec::new(),
                }
            })
            .collect();
        let general = &mut pages[Section::General.index()];
        let (rows, (quiet, corner, density, size, couch)) =
            general_rows(&mut kit, general.pane, settings);
        general.rows = rows;
        let access = &mut pages[Section::Accessibility.index()];
        let (rows, (motion, solid, contrast)) = accessibility_rows(&mut kit, access.pane, settings);
        access.rows = rows;
        let mut window = Self {
            kit,
            system,
            settings: settings.clone(),
            section: Section::General,
            size: Size::default(),
            items,
            pages,
            wired: Wired {
                quiet,
                corner,
                density,
                size,
                couch,
                motion,
                solid,
                contrast,
            },
        };
        window.show(Section::General, now);
        window
    }

    /// The size the window opens at: `size.window.settings-min-width` by
    /// `size.window.height` (D112).
    #[must_use]
    pub fn open_size(&self) -> Size {
        let window = &self.kit.look().tokens.size.window;
        Size::new(window.settings_min_width, window.height)
    }

    /// The smallest size it resizes down to (D112).
    #[must_use]
    pub fn min_size(&self) -> Size {
        let window = &self.kit.look().tokens.size.window;
        Size::new(window.settings_min_width, window.settings_min_height)
    }

    /// The section shown.
    #[must_use]
    pub fn section(&self) -> Section {
        self.section
    }

    /// The settings as the window last changed or was given them.
    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The window's controls.
    #[must_use]
    pub fn kit(&self) -> &Kit {
        &self.kit
    }

    /// Lays the window out at `size`, in logical px.
    pub fn resize(&mut self, size: Size, text: &mut dyn MeasureText) {
        self.size = size;
        self.layout(text);
    }

    /// Shows `section`, as picking it in the sidebar does; each section keeps its scroll.
    pub fn show(&mut self, section: Section, now: Instant) {
        self.section = section;
        for (index, page) in self.pages.iter().enumerate() {
            for id in page.ids() {
                self.kit.set_shown(id, index == section.index(), now);
            }
        }
        for (index, item) in self.items.iter().enumerate() {
            let status = if index == section.index() {
                Status::Done
            } else {
                Status::Ready
            };
            self.kit.set_status(*item, status, now);
        }
    }

    /// Draws as `system` now says: the system's theme, contrast or reduce motion changed.
    pub fn set_system(&mut self, system: SystemLook, text: &mut dyn MeasureText, now: Instant) {
        self.system = system;
        self.refresh_look(text, now);
    }

    /// Shows `settings`, changed elsewhere (the HUD's settings ring, the file).
    pub fn set_settings(&mut self, settings: &Settings, text: &mut dyn MeasureText, now: Instant) {
        self.settings = settings.clone();
        let general = &settings.general;
        let access = &settings.accessibility;
        let w = self.wired;
        set_switch(&mut self.kit, w.quiet, general.quiet_mode());
        set_switch(&mut self.kit, w.couch, general.couch_size());
        set_switch(&mut self.kit, w.solid, access.solid_panels());
        set_switch(&mut self.kit, w.contrast, access.high_contrast());
        if let Some(select) = self.kit.control_mut::<Select>(w.corner) {
            select.set_selected(index_of(&CORNERS, general.corner()));
        }
        if let Some(segments) = self.kit.control_mut::<Segmented>(w.density) {
            segments.set_selected(index_of(&DENSITIES, general.density()));
        }
        if let Some(segments) = self.kit.control_mut::<Segmented>(w.motion) {
            segments.set_selected(index_of(&MOTIONS, access.motion()));
        }
        if let Some(slider) = self.kit.control_mut::<Slider>(w.size) {
            slider.set_value(i32::from(general.size().percent()));
        }
        self.refresh_look(text, now);
    }

    /// Handles a key, typed text or a controller event; the settings to save when one changed.
    pub fn input(
        &mut self,
        event: &InputEvent,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Option<Settings> {
        let events = self.kit.input(event, text, now);
        self.react(events, text, now)
    }

    /// Handles pointer input; the settings to save when one changed.
    pub fn pointer(
        &mut self,
        event: PointerEvent,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Option<Settings> {
        let events = self.kit.pointer(event, now);
        self.react(events, text, now)
    }

    /// Acts on an AccessKit request; the settings to save when one changed.
    pub fn action(
        &mut self,
        request: &ActionRequest,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Option<Settings> {
        let events = self.kit.action(request, text, now);
        self.react(events, text, now)
    }

    /// Runs what is due by `now` (a held D-pad stepping the slider); the settings to save
    /// when one changed.
    pub fn tick(&mut self, text: &mut dyn MeasureText, now: Instant) -> Option<Settings> {
        let events = self.kit.tick(now);
        self.react(events, text, now)
    }

    /// When [`Self::tick`] next has something to do.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        self.kit.next_deadline()
    }

    /// Whether a frame drawn at `now` differs from the last one.
    #[must_use]
    pub fn animating(&self, now: Instant) -> bool {
        self.kit.animating(now)
    }

    /// Where the input method shows its candidates, if a field wants typing.
    #[must_use]
    pub fn text_input(&self) -> Option<Rect> {
        self.kit.text_input()
    }

    /// The window's AccessKit tree; `scale` maps logical px to the window's physical px.
    #[must_use]
    pub fn accessibility(&self, scale: f64) -> TreeUpdate {
        self.kit.accessibility(scale)
    }

    /// Draws the window at `now`: its background, the sidebar's sunken surface with the line
    /// at its edge, and the controls.
    pub fn paint(&self, scene: &mut Scene, now: Instant) {
        let tokens = self.kit.look().tokens;
        let colors = &tokens.color;
        let sidebar = tokens.space.layout.sidebar_width;
        let thin = tokens.border.width.thin;
        let (width, height) = (self.size.width, self.size.height);
        scene.push(plain(
            Rect::new(0.0, 0.0, width, height),
            Color::token(colors.bg.default),
        ));
        scene.push(plain(
            Rect::new(0.0, 0.0, sidebar, height),
            Color::token(colors.surface.sunken),
        ));
        scene.push(plain(
            Rect::new(sidebar - thin, 0.0, thin, height),
            Color::token(colors.border.subtle),
        ));
        self.kit.paint(scene, now);
    }

    fn react(
        &mut self,
        events: Vec<Event>,
        text: &mut dyn MeasureText,
        now: Instant,
    ) -> Option<Settings> {
        let mut changed = false;
        for event in events {
            match event {
                Event::Activated(id) => {
                    if let Some(index) = self.items.iter().position(|item| *item == id) {
                        self.show(Section::ALL[index], now);
                    }
                }
                Event::Changed(id) => changed |= self.take(id, text, now),
                _ => {}
            }
        }
        changed.then(|| self.settings.clone())
    }

    /// Writes control `id`'s new value into the settings; whether it is a setting.
    fn take(&mut self, id: Id, text: &mut dyn MeasureText, now: Instant) -> bool {
        let w = self.wired;
        let kit = &self.kit;
        let general = &mut self.settings.general;
        let access = &mut self.settings.accessibility;
        if id == w.quiet {
            general.quiet_mode = switch_on(kit, id);
        } else if id == w.couch {
            general.couch_size = switch_on(kit, id);
        } else if id == w.corner {
            let index = kit.control::<Select>(id).map(Select::selected);
            general.corner = index.and_then(|index| CORNERS.get(index)).copied();
        } else if id == w.density {
            general.density = segment(kit, id, &DENSITIES);
        } else if id == w.size {
            let value = kit.control::<Slider>(id).map(Slider::value);
            general.size = value
                .and_then(|value| u16::try_from(value).ok())
                .and_then(HudSize::new);
        } else if id == w.solid {
            access.solid_panels = switch_on(kit, id);
        } else if id == w.contrast {
            access.high_contrast = switch_on(kit, id);
        } else if id == w.motion {
            access.motion = segment(kit, id, &MOTIONS);
            self.refresh_look(text, now);
        } else {
            return false;
        }
        true
    }

    fn refresh_look(&mut self, text: &mut dyn MeasureText, now: Instant) {
        let look = self.system.look(self.settings.accessibility.motion());
        self.kit.set_look(look, text, now);
        self.layout(text);
    }

    fn layout(&mut self, text: &mut dyn MeasureText) {
        let tokens = self.kit.look().tokens;
        let sidebar = tokens.space.layout.sidebar_width;
        let inset = tokens.space.inset.sm;
        let item_height = tokens.size.control.default;
        let item_gap = tokens.dimension._2;
        for (index, item) in self.items.clone().into_iter().enumerate() {
            let top = inset + index as f32 * (item_height + item_gap);
            let rect = Rect::new(inset, top, sidebar - 2.0 * inset, item_height);
            self.kit.place(item, rect, text);
        }
        let view = Rect::new(
            sidebar,
            0.0,
            (self.size.width - sidebar).max(0.0),
            self.size.height,
        );
        for page in self.pages.clone() {
            let content = self.lay_out_page(&page, view, text);
            self.kit.place_pane(page.pane, view, content);
        }
    }

    /// Lays `page` out in `view` as the windows page's `.win-body`; the content's height.
    fn lay_out_page(&mut self, page: &Page, view: Rect, text: &mut dyn MeasureText) -> f32 {
        let tokens = self.kit.look().tokens;
        let margin = tokens.space.layout.window_margin;
        let gap = tokens.space.stack.md;
        let left = view.x + margin;
        let width = (view.width - 2.0 * margin).max(0.0);
        let mut top = view.y + margin;
        let title = self.text_height(page.title, width, text);
        self.kit
            .place(page.title, Rect::new(left, top, width, title), text);
        top += title;
        for row in &page.rows {
            top += gap;
            top += self.lay_out_row(*row, RowStart { left, top }, width, text);
        }
        top + margin - view.y
    }

    /// Lays `row` out as the page's `.set-row`: the name and its hint on the left, the control
    /// on the right, both centered, the line along the bottom; the row's height.
    fn lay_out_row(
        &mut self,
        row: Row,
        at: RowStart,
        width: f32,
        text: &mut dyn MeasureText,
    ) -> f32 {
        let tokens = self.kit.look().tokens;
        let pad = tokens.space.inset.xs;
        let between = tokens.space.stack.xs;
        let control = self.kit.measure(row.control, text);
        let words = (width - control.width - tokens.space.inline.lg).max(0.0);
        let name = self.kit.measure(row.name, text);
        let hint = row
            .hint
            .map(|hint| (hint, self.text_height(hint, words, text)));
        let stack = name.height + hint.map_or(0.0, |(_, height)| between + height);
        let inner = stack.max(control.height);
        let content_top = at.top + pad;
        let stack_top = content_top + (inner - stack) / 2.0;
        let name_rect = Rect::new(at.left, stack_top, name.width.max(words), name.height);
        self.kit.place(row.name, name_rect, text);
        if let Some((id, height)) = hint {
            let hint_top = stack_top + name.height + between;
            self.kit
                .place(id, Rect::new(at.left, hint_top, words, height), text);
        }
        let control_rect = Rect::new(
            at.left + width - control.width,
            content_top + (inner - control.height) / 2.0,
            control.width,
            control.height,
        );
        self.kit.place(row.control, control_rect, text);
        let height = 2.0 * pad + inner + tokens.border.width.thin;
        self.kit
            .place(row.divider, Rect::new(at.left, at.top, width, height), text);
        height
    }

    fn text_height(&self, id: Id, width: f32, text: &mut dyn MeasureText) -> f32 {
        self.kit
            .control::<Text>(id)
            .map_or(0.0, |block| block.height_for(width, self.kit.look(), text))
    }
}

/// Where a row starts: the content's left edge and the row's top.
#[derive(Debug, Clone, Copy)]
struct RowStart {
    left: f32,
    top: f32,
}

/// Adds a row to `pane`: `name`, the `hint` under it (read as the control's description) and
/// `control`.
fn row(kit: &mut Kit, pane: PaneId, name: &str, hint: Option<&str>, control: impl Control) -> Row {
    let name = kit.add_in(pane, Text::new(TextKind::Name, name));
    let hint_id = hint.map(|hint| kit.add_in(pane, Text::new(TextKind::Hint, hint)));
    let control = kit.add_in(pane, control);
    kit.set_description(control, hint.map(str::to_owned));
    let divider = kit.add_in(pane, Divider::new());
    Row {
        name,
        hint: hint_id,
        control,
        divider,
    }
}

/// General's rows, as the windows page draws them; their rows and the quiet mode, corner,
/// density, size and couch controls.
fn general_rows(kit: &mut Kit, pane: PaneId, settings: &Settings) -> (Vec<Row>, GeneralIds) {
    let general = &settings.general;
    let quiet = row(
        kit,
        pane,
        text::settings_quiet_label(),
        Some(text::settings_quiet_hint()),
        Switch::unlabeled(text::settings_quiet_label(), general.quiet_mode()),
    );
    let corners = [
        text::settings_corner_top_left(),
        text::settings_corner_top_right(),
        text::settings_corner_bottom_left(),
        text::settings_corner_bottom_right(),
    ];
    let corner = row(
        kit,
        pane,
        text::settings_corner_label(),
        None,
        Select::new(
            text::settings_corner_label(),
            corners.map(str::to_owned).to_vec(),
            index_of(&CORNERS, general.corner()),
        ),
    );
    let density = row(
        kit,
        pane,
        text::settings_density_label(),
        None,
        Segmented::new(
            text::settings_density_label(),
            vec![
                text::settings_density_comfortable().to_owned(),
                text::settings_density_compact().to_owned(),
            ],
            index_of(&DENSITIES, general.density()),
        ),
    );
    let size = row(
        kit,
        pane,
        text::settings_size_label(),
        None,
        Slider::new(
            text::settings_size_label(),
            i32::from(HudSize::min().percent()),
            i32::from(HudSize::max().percent()),
            i32::from(HudSize::STEP),
            i32::from(general.size().percent()),
            percent,
        ),
    );
    let couch = row(
        kit,
        pane,
        text::settings_couch_label(),
        Some(text::settings_couch_hint()),
        Switch::unlabeled(text::settings_couch_label(), general.couch_size()),
    );
    let ids = (
        quiet.control,
        corner.control,
        density.control,
        size.control,
        couch.control,
    );
    (vec![quiet, corner, density, size, couch], ids)
}

/// The quiet mode, corner, density, size and couch controls.
type GeneralIds = (Id, Id, Id, Id, Id);

/// Accessibility's rows, as the windows page draws them; their rows and the motion, solid
/// panels and high contrast controls.
fn accessibility_rows(
    kit: &mut Kit,
    pane: PaneId,
    settings: &Settings,
) -> (Vec<Row>, (Id, Id, Id)) {
    let access = &settings.accessibility;
    let motion = row(
        kit,
        pane,
        text::settings_motion_label(),
        None,
        Segmented::new(
            text::settings_motion_label(),
            vec![
                text::settings_motion_full().to_owned(),
                text::settings_motion_reduced().to_owned(),
                text::settings_motion_off().to_owned(),
            ],
            index_of(&MOTIONS, access.motion()),
        ),
    );
    let solid = row(
        kit,
        pane,
        text::settings_solid_label(),
        Some(text::settings_solid_hint()),
        Switch::unlabeled(text::settings_solid_label(), access.solid_panels()),
    );
    let contrast = row(
        kit,
        pane,
        text::settings_contrast_label(),
        Some(text::settings_contrast_hint()),
        Switch::unlabeled(text::settings_contrast_label(), access.high_contrast()),
    );
    let ids = (motion.control, solid.control, contrast.control);
    (vec![motion, solid, contrast], ids)
}

/// The size slider's value as the page writes it, in plain digits (M4.4a's note).
fn percent(value: i32) -> String {
    text::settings_size_value(&value.to_string())
}

fn index_of<T: PartialEq>(options: &[T], value: T) -> usize {
    options
        .iter()
        .position(|option| *option == value)
        .unwrap_or(0)
}

fn switch_on(kit: &Kit, id: Id) -> Option<bool> {
    kit.control::<Switch>(id).map(Switch::is_on)
}

fn segment<T: Copy>(kit: &Kit, id: Id, options: &[T]) -> Option<T> {
    let index = kit.control::<Segmented>(id).map(Segmented::selected)?;
    options.get(index).copied()
}

fn set_switch(kit: &mut Kit, id: Id, on: bool) {
    if let Some(switch) = kit.control_mut::<Switch>(id) {
        switch.set_on(on);
    }
}

#[cfg(test)]
mod tests {
    use codehud_core::{
        Key, KeyInput, Modifiers,
        theme::{DesignId, Theme, tokens},
    };
    use codehud_kit::accesskit::Role;
    use codehud_render::{Motion, TextMeasure, TextOptions};

    use super::*;

    fn measure() -> TextMeasure {
        let tokens = tokens(Theme::Light, DesignId::DEFAULT);
        TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false))
    }

    fn opened(text: &mut TextMeasure) -> SettingsWindow {
        let mut window = SettingsWindow::new(&Settings::default(), SystemLook::default());
        let size = window.open_size();
        window.resize(size, text);
        window
    }

    /// Presses and releases `key`; the settings either hands back.
    fn press(
        window: &mut SettingsWindow,
        key: Key,
        text: &mut TextMeasure,
        now: Instant,
    ) -> Option<Settings> {
        let event = |down| {
            InputEvent::Key(KeyInput {
                key: Some(key),
                down,
                repeat: false,
                modifiers: Modifiers::default(),
                text: None,
            })
        };
        let pressed = window.input(&event(true), text, now);
        let released = window.input(&event(false), text, now);
        pressed.or(released)
    }

    fn tabs(window: &mut SettingsWindow, count: usize, text: &mut TextMeasure, now: Instant) {
        for _ in 0..count {
            press(window, Key::Tab, text, now);
        }
    }

    #[test]
    fn test_it_opens_on_general_with_every_section_in_the_sidebar() {
        let mut text = measure();
        let window = opened(&mut text);
        let kit = window.kit();

        assert_eq!(window.section(), Section::General);
        assert_eq!(window.open_size(), Size::new(720.0, 600.0));
        assert_eq!(window.min_size(), Size::new(720.0, 340.0));
        let current: Vec<bool> = window
            .items
            .iter()
            .map(|item| {
                kit.control::<SidebarItem>(*item)
                    .is_some_and(SidebarItem::is_current)
            })
            .collect();
        assert_eq!(
            current,
            [true, false, false, false, false, false, false, false]
        );
        assert!(kit.is_shown(window.wired.quiet));
        assert!(!kit.is_shown(window.wired.motion));
        let quiet = kit.control::<Switch>(window.wired.quiet).expect("switch");
        let margin = kit.look().tokens.space.layout.window_margin;
        assert_eq!(quiet.rect().x + quiet.rect().width, 720.0 - margin);
    }

    #[test]
    fn test_picking_accessibility_in_the_sidebar_shows_its_rows() {
        let mut text = measure();
        let mut window = opened(&mut text);
        let now = Instant::now();

        tabs(&mut window, 7, &mut text, now);
        press(&mut window, Key::Enter, &mut text, now);

        assert_eq!(window.section(), Section::Accessibility);
        let kit = window.kit();
        assert!(!kit.is_shown(window.wired.quiet));
        assert!(kit.is_shown(window.wired.motion));
        assert!(kit.is_shown(window.wired.contrast));
        let item = window.items[Section::Accessibility.index()];
        assert!(
            kit.control::<SidebarItem>(item)
                .is_some_and(SidebarItem::is_current)
        );
    }

    #[test]
    fn test_turning_a_switch_hands_back_the_settings_to_save() {
        let mut text = measure();
        let mut window = opened(&mut text);
        let now = Instant::now();

        tabs(&mut window, 9, &mut text, now);
        let saved = press(&mut window, Key::Enter, &mut text, now).expect("a change");

        assert_eq!(saved.general.quiet_mode, Some(false));
        assert_eq!(window.settings(), &saved);
    }

    #[test]
    fn test_the_size_slider_runs_from_100_to_150_in_tens() {
        let mut text = measure();
        let mut window = opened(&mut text);
        let now = Instant::now();

        tabs(&mut window, 12, &mut text, now);
        let saved = press(&mut window, Key::Right, &mut text, now).expect("a change");
        assert_eq!(saved.general.size, HudSize::new(110));
        press(&mut window, Key::End, &mut text, now);
        press(&mut window, Key::Right, &mut text, now);

        assert_eq!(window.settings().general.size(), HudSize::max());
        assert_eq!(HudSize::max().percent(), 150);
    }

    #[test]
    fn test_picking_reduced_motion_slows_the_window_too() {
        let mut text = measure();
        let mut window = opened(&mut text);
        let now = Instant::now();
        tabs(&mut window, 7, &mut text, now);
        press(&mut window, Key::Enter, &mut text, now);
        tabs(&mut window, 2, &mut text, now);

        press(&mut window, Key::Right, &mut text, now);
        let saved = press(&mut window, Key::Enter, &mut text, now).expect("a change");

        assert_eq!(saved.accessibility.motion, Some(MotionSetting::Reduced));
        assert_eq!(window.kit().look().motion, Motion::Reduced);
    }

    #[test]
    fn test_a_system_change_redraws_in_its_theme_and_contrast() {
        let mut text = measure();
        let mut window = opened(&mut text);
        let system = SystemLook {
            dark: true,
            increase_contrast: true,
            reduce_motion: true,
        };

        window.set_system(system, &mut text, Instant::now());

        let look = window.kit().look();
        assert!(std::ptr::eq(
            look.tokens,
            tokens(Theme::HighContrastDark, DesignId::DEFAULT)
        ));
        assert_eq!(look.motion, Motion::Reduced);
    }

    #[test]
    fn test_settings_changed_elsewhere_show_in_the_controls() {
        let mut text = measure();
        let mut window = opened(&mut text);
        let mut settings = Settings::default();
        settings.general.corner = Some(Corner::TopLeft);
        settings.general.couch_size = Some(true);
        settings.general.size = HudSize::new(130);
        settings.accessibility.motion = Some(MotionSetting::Off);

        window.set_settings(&settings, &mut text, Instant::now());

        let kit = window.kit();
        let w = window.wired;
        assert_eq!(
            kit.control::<Select>(w.corner).map(Select::selected),
            Some(0)
        );
        assert_eq!(switch_on(kit, w.couch), Some(true));
        assert_eq!(kit.control::<Slider>(w.size).map(Slider::value), Some(130));
        assert_eq!(kit.look().motion, Motion::Off);
    }

    #[test]
    fn test_a_row_reads_its_hint_and_the_section_title_is_a_heading() {
        let mut text = measure();
        let window = opened(&mut text);

        let tree = window.accessibility(1.0);

        let quiet = tree
            .nodes
            .iter()
            .map(|(_, node)| node)
            .find(|node| {
                node.role() == Role::Switch && node.label() == Some(text::settings_quiet_label())
            })
            .expect("the quiet mode switch");
        assert_eq!(quiet.description(), Some(text::settings_quiet_hint()));
        assert!(tree.nodes.iter().any(|(_, node)| {
            node.role() == Role::Heading && node.label() == Some(text::settings_nav_general())
        }));
        assert!(!tree.nodes.iter().any(|(_, node)| {
            node.role() == Role::Heading && node.label() == Some(text::settings_nav_about())
        }));
    }
}
