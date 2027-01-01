//! CodeHUD's settings, kept in `settings.toml`. Only what the user set is stored; each getter
//! falls back to the design's default, so a default changed later reaches everyone who never
//! picked their own.

use codehud_theme::{DESIGNS, DesignId, Theme, groups::ScaleHudSize, tokens};
use serde::{Deserialize, Serialize};

use crate::{
    config::{Document, is_default},
    controls::{Action, KeyChord, PadBinding, PadButton},
    keys::{Key, Modifiers},
};

/// The settings as the user set them; read them through the getters on each group.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// Settings, General.
    #[serde(default, skip_serializing_if = "is_default")]
    pub general: General,
    /// Settings, Accessibility.
    #[serde(default, skip_serializing_if = "is_default")]
    pub accessibility: Accessibility,
    /// Settings, Controls.
    #[serde(default, skip_serializing_if = "is_default")]
    pub controls: Controls,
    /// Settings, Voice.
    #[serde(default, skip_serializing_if = "is_default")]
    pub voice: Voice,
    /// Settings, Games: the switches over every game.
    #[serde(default, skip_serializing_if = "is_default")]
    pub games: GamesSettings,
}

impl Document for Settings {
    const FILE_NAME: &'static str = "settings.toml";
    const SCHEMA: u32 = 1;
}

/// A corner of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Corner {
    /// Top left.
    TopLeft,
    /// Top right.
    TopRight,
    /// Bottom left.
    BottomLeft,
    /// Bottom right.
    BottomRight,
}

/// How much room the HUD takes (D054).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Density {
    /// Card padding 16, ring radius 180, slots 48.
    Comfortable,
    /// Card padding 12, ring radius 150, slots 40.
    Compact,
}

/// How much the interface moves (D057).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Motion {
    /// Springs and signature moves.
    Full,
    /// Every move becomes a short fade.
    Reduced,
    /// No motion.
    Off,
}

/// The HUD size in percent, in whole steps of 10, as the size slider moves from
/// [`HudSize::min`] to [`HudSize::max`] (D114).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct HudSize(u16);

impl HudSize {
    /// The slider's step, in percent (`scale.hud-size.step`, D114).
    pub const STEP: u16 = 10;
    /// 100%, as the General and size slider frames show it.
    pub const DEFAULT: Self = Self(100);

    /// The smallest size the slider offers (`scale.hud-size.min`).
    pub fn min() -> Self {
        Self(hud_size_scale().min as u16)
    }

    /// The largest size the slider offers (`scale.hud-size.max`).
    pub fn max() -> Self {
        Self(hud_size_scale().max as u16)
    }

    /// This size inside the slider's range: one stored outside it reads as the nearest end,
    /// and the file keeps it.
    pub fn within_range(self) -> Self {
        Self(self.0.clamp(Self::min().0, Self::max().0))
    }

    /// `percent` as a size; `None` unless it is a positive multiple of [`HudSize::STEP`].
    pub const fn new(percent: u16) -> Option<Self> {
        if percent > 0 && percent.is_multiple_of(Self::STEP) {
            Some(Self(percent))
        } else {
            None
        }
    }

    /// The size in percent.
    pub const fn percent(self) -> u16 {
        self.0
    }
}

impl TryFrom<u16> for HudSize {
    type Error = String;

    fn try_from(percent: u16) -> Result<Self, String> {
        Self::new(percent).ok_or_else(|| {
            format!(
                "HUD size {percent}% is not a positive multiple of {}%",
                Self::STEP
            )
        })
    }
}

impl From<HudSize> for u16 {
    fn from(size: HudSize) -> Self {
        size.0
    }
}

/// The size slider's range and step, the same in every theme and design.
fn hud_size_scale() -> &'static ScaleHudSize {
    &tokens(Theme::Dark, DesignId::DEFAULT).scale.hud_size
}

/// Settings, General.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct General {
    /// The design, stored by the `id` in its file.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "design_key")]
    pub design: Option<DesignId>,
    /// The corner the HUD sits in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner: Option<Corner>,
    /// The HUD size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<HudSize>,
    /// The density.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<Density>,
    /// Couch size: every HUD size times the couch scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub couch_size: Option<bool>,
    /// Quiet mode in full screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_mode: Option<bool>,
}

impl General {
    /// The design; by default the one its file marks as the default, Jelly orbit (D012).
    pub fn design(&self) -> DesignId {
        self.design.unwrap_or(DesignId::DEFAULT)
    }

    /// The corner; bottom right by default (a DESIGN.md assumption, not yet confirmed).
    pub fn corner(&self) -> Corner {
        self.corner.unwrap_or(Corner::BottomRight)
    }

    /// The HUD size inside the slider's range; [`HudSize::DEFAULT`] by default.
    pub fn size(&self) -> HudSize {
        self.size.unwrap_or(HudSize::DEFAULT).within_range()
    }

    /// The density; Comfortable by default (D054).
    pub fn density(&self) -> Density {
        self.density.unwrap_or(Density::Comfortable)
    }

    /// Couch size; off by default (General frame).
    pub fn couch_size(&self) -> bool {
        self.couch_size.unwrap_or(false)
    }

    /// Quiet mode in full screen; on by default (General frame).
    pub fn quiet_mode(&self) -> bool {
        self.quiet_mode.unwrap_or(true)
    }
}

/// Settings, Accessibility.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Accessibility {
    /// Motion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<Motion>,
    /// Solid panels: glass becomes the solid tone recipe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solid_panels: Option<bool>,
    /// High contrast.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high_contrast: Option<bool>,
}

impl Accessibility {
    /// Motion; full by default (Accessibility frame).
    pub fn motion(&self) -> Motion {
        self.motion.unwrap_or(Motion::Full)
    }

    /// Solid panels; off by default (Accessibility frame). The system's reduce-transparency
    /// setting also keeps panels solid.
    pub fn solid_panels(&self) -> bool {
        self.solid_panels.unwrap_or(false)
    }

    /// High contrast; off by default (Accessibility frame).
    pub fn high_contrast(&self) -> bool {
        self.high_contrast.unwrap_or(false)
    }
}

/// The bindings of one action.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    /// The keyboard chord.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyboard: Option<KeyChord>,
    /// The controller binding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controller: Option<PadBinding>,
}

/// Settings, Controls: rumble and the two actions the design lets the user remap.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Controls {
    /// Rumble.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rumble: Option<bool>,
    /// Open the HUD.
    #[serde(default, skip_serializing_if = "is_default")]
    pub summon: Binding,
    /// Open Settings.
    #[serde(default, skip_serializing_if = "is_default")]
    pub settings: Binding,
}

impl Controls {
    /// Rumble; on by default (settings ring frame).
    pub fn rumble(&self) -> bool {
        self.rumble.unwrap_or(true)
    }

    /// Open the HUD on a controller; holding the right-stick button by default (D008, kept in
    /// M0.5).
    pub fn summon_controller(&self) -> PadBinding {
        self.summon
            .controller
            .unwrap_or(PadBinding::hold(PadButton::RightStick))
    }

    /// Open the HUD on the keyboard; Control+Shift+Space by default on every system (D069).
    pub fn summon_keyboard(&self) -> KeyChord {
        self.summon.keyboard.unwrap_or(KeyChord::new(
            Key::Space,
            Modifiers {
                ctrl: true,
                shift: true,
                ..Modifiers::NONE
            },
        ))
    }

    /// Open Settings on a controller; the top face button by default (D047).
    pub fn settings_controller(&self) -> PadBinding {
        self.settings
            .controller
            .unwrap_or(PadBinding::press(PadButton::FaceTop))
    }

    /// Open Settings on the keyboard; Command+comma on macOS and Control+comma elsewhere by
    /// default (D047).
    pub fn settings_keyboard(&self) -> KeyChord {
        let on_mac = cfg!(target_os = "macos");
        self.settings.keyboard.unwrap_or(KeyChord::new(
            Key::Comma,
            Modifiers {
                ctrl: !on_mac,
                meta: on_mac,
                ..Modifiers::NONE
            },
        ))
    }

    /// `action`'s controller binding, the default when the user set none.
    pub fn controller(&self, action: Action) -> PadBinding {
        match action {
            Action::Summon => self.summon_controller(),
            Action::Settings => self.settings_controller(),
        }
    }

    /// `action`'s keyboard chord, the default when the user set none.
    pub fn keyboard(&self, action: Action) -> KeyChord {
        match action {
            Action::Summon => self.summon_keyboard(),
            Action::Settings => self.settings_keyboard(),
        }
    }

    /// Binds `action` to `binding` on the controller.
    pub fn set_controller(&mut self, action: Action, binding: PadBinding) {
        self.binding_mut(action).controller = Some(binding);
    }

    /// Binds `action` to `chord` on the keyboard.
    pub fn set_keyboard(&mut self, action: Action, chord: KeyChord) {
        self.binding_mut(action).keyboard = Some(chord);
    }

    /// The other action already on `button`, which binding `action` to it would clash with
    /// (`settings.controls.conflict`).
    pub fn controller_clash(&self, action: Action, button: PadButton) -> Option<Action> {
        let other = action.other();
        (self.controller(other).button == button).then_some(other)
    }

    /// The other action already on `chord`, which binding `action` to it would clash with.
    pub fn keyboard_clash(&self, action: Action, chord: KeyChord) -> Option<Action> {
        let other = action.other();
        (self.keyboard(other) == chord).then_some(other)
    }

    /// Swaps the two actions' controller buttons; each keeps whether it is held.
    pub fn swap_controller(&mut self) {
        let summon = self.summon_controller();
        let settings = self.settings_controller();
        self.set_controller(
            Action::Summon,
            PadBinding {
                button: settings.button,
                ..summon
            },
        );
        self.set_controller(
            Action::Settings,
            PadBinding {
                button: summon.button,
                ..settings
            },
        );
    }

    /// Swaps the two actions' keyboard chords.
    pub fn swap_keyboard(&mut self) {
        let summon = self.summon_keyboard();
        let settings = self.settings_keyboard();
        self.set_keyboard(Action::Summon, settings);
        self.set_keyboard(Action::Settings, summon);
    }

    fn binding_mut(&mut self, action: Action) -> &mut Binding {
        match action {
            Action::Summon => &mut self.summon,
            Action::Settings => &mut self.settings,
        }
    }
}

/// A tinyasr language pack (M0.7); one language per reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum VoicePack {
    /// English, in the pack it shares with Russian and Ukrainian.
    #[serde(rename = "en-ru-uk")]
    EnRuUk,
    /// Persian.
    #[serde(rename = "fa")]
    Fa,
}

/// Settings, Voice.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Voice {
    /// The language pack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack: Option<VoicePack>,
}

impl Voice {
    /// The language pack; English `en-ru-uk` by default (Mehran, M1.3).
    pub fn pack(&self) -> VoicePack {
        self.pack.unwrap_or(VoicePack::EnRuUk)
    }
}

/// Settings, Games: the switches over every game.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GamesSettings {
    /// Show CodeHUD inside games; unset until the user answers in Setup or Settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inside_games: Option<bool>,
    /// Always speak questions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always_speak: Option<bool>,
    /// Use a second display.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_display: Option<bool>,
}

impl GamesSettings {
    /// Show CodeHUD inside games; off until the user says yes (D045).
    pub fn inside_games(&self) -> bool {
        self.inside_games.unwrap_or(false)
    }

    /// Whether the user has answered Show CodeHUD inside games, in Setup or in Settings.
    pub fn inside_games_answered(&self) -> bool {
        self.inside_games.is_some()
    }

    /// Always speak questions; off by default (Games frame; D046 speaks only when nothing can be
    /// drawn).
    pub fn always_speak(&self) -> bool {
        self.always_speak.unwrap_or(false)
    }

    /// Use a second display; on by default (Games frame).
    pub fn second_display(&self) -> bool {
        self.second_display.unwrap_or(true)
    }
}

mod design_key {
    use codehud_theme::DesignId;
    use serde::{Deserialize, Deserializer, Serializer, de::Error as _};

    use super::DESIGNS;

    pub(super) fn serialize<S: Serializer>(
        design: &Option<DesignId>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match design {
            Some(design) => serializer.serialize_str(design.design().key),
            None => serializer.serialize_none(),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<DesignId>, D::Error> {
        let key = String::deserialize(deserializer)?;
        DESIGNS
            .iter()
            .find(|design| design.key == key)
            .map(|design| Some(design.id))
            .ok_or_else(|| D::Error::custom(format!("`{key}` is not a design")))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{
        config::{ConfigFile, LoadNotice},
        test_support::TempDir,
    };

    fn every_value_set() -> Settings {
        Settings {
            general: General {
                design: Some(DesignId::ALL[2]),
                corner: Some(Corner::TopLeft),
                size: HudSize::new(120),
                density: Some(Density::Compact),
                couch_size: Some(true),
                quiet_mode: Some(false),
            },
            accessibility: Accessibility {
                motion: Some(Motion::Reduced),
                solid_panels: Some(true),
                high_contrast: Some(true),
            },
            controls: Controls {
                rumble: Some(false),
                summon: Binding {
                    keyboard: KeyChord::parse("ctrl+shift+space").ok(),
                    controller: Some(PadBinding::hold(PadButton::View)),
                },
                settings: Binding {
                    keyboard: KeyChord::parse("meta+k").ok(),
                    controller: Some(PadBinding::press(PadButton::FaceLeft)),
                },
            },
            voice: Voice {
                pack: Some(VoicePack::Fa),
            },
            games: GamesSettings {
                inside_games: Some(true),
                always_speak: Some(true),
                second_display: Some(false),
            },
        }
    }

    fn load_text(text: &str) -> (Settings, Option<LoadNotice>) {
        let dir = TempDir::new();
        fs::write(dir.path().join(Settings::FILE_NAME), text).expect("writes");
        let loaded = ConfigFile::<Settings>::in_dir(dir.path())
            .load()
            .expect("loads");
        (loaded.value, loaded.notice)
    }

    #[test]
    fn test_settings_defaults_come_from_the_design() {
        let settings = Settings::default();

        assert_eq!(settings.general.design(), DesignId::DEFAULT);
        assert!(settings.general.design().design().is_default);
        assert_eq!(settings.general.corner(), Corner::BottomRight);
        assert_eq!(settings.general.size().percent(), 100);
        assert_eq!(settings.general.density(), Density::Comfortable);
        assert!(!settings.general.couch_size());
        assert!(settings.general.quiet_mode());
        assert_eq!(settings.accessibility.motion(), Motion::Full);
        assert!(!settings.accessibility.solid_panels());
        assert!(!settings.accessibility.high_contrast());
        assert!(settings.controls.rumble());
        assert_eq!(
            settings.controls.summon_controller(),
            PadBinding::hold(PadButton::RightStick)
        );
        assert_eq!(
            settings.controls.summon_keyboard().to_string(),
            "ctrl+shift+space"
        );
        assert_eq!(
            settings.controls.settings_controller(),
            PadBinding::press(PadButton::FaceTop)
        );
        let settings_key = if cfg!(target_os = "macos") {
            "meta+comma"
        } else {
            "ctrl+comma"
        };
        assert_eq!(
            settings.controls.settings_keyboard().to_string(),
            settings_key
        );
        assert_eq!(settings.voice.pack(), VoicePack::EnRuUk);
        assert!(!settings.games.inside_games());
        assert!(!settings.games.inside_games_answered());
        assert!(!settings.games.always_speak());
        assert!(settings.games.second_display());
    }

    #[test]
    fn test_settings_defaults_write_no_values() {
        assert_eq!(
            toml::to_string(&Settings::default()).expect("serializes"),
            ""
        );
    }

    #[test]
    fn test_settings_every_value_round_trips_through_the_file() {
        let dir = TempDir::new();
        let settings = every_value_set();
        let mut file = ConfigFile::<Settings>::in_dir(dir.path());

        file.save(&settings).expect("saves");
        let loaded = file.load().expect("loads");

        assert_eq!(loaded.value, settings);
        assert_eq!(loaded.notice, None);
        let text = fs::read_to_string(file.path()).expect("reads");
        let key = DesignId::ALL[2].design().key;
        for line in [
            format!("design = \"{key}\""),
            "corner = \"top_left\"".to_owned(),
            "size = 120".to_owned(),
            "keyboard = \"ctrl+shift+space\"".to_owned(),
            "pack = \"fa\"".to_owned(),
        ] {
            assert!(text.contains(&line), "lacks {line}:\n{text}");
        }
    }

    #[test]
    fn test_settings_value_equal_to_default_stays_set() {
        let (settings, notice) = load_text("schema = 1\n[games]\ninside_games = false\n");

        assert_eq!(notice, None);
        assert!(settings.games.inside_games_answered());
        assert!(!settings.games.inside_games());
    }

    #[test]
    fn test_hud_size_reads_inside_the_tokens_range_and_keeps_what_was_stored() {
        let scale = hud_size_scale();
        let (settings, notice) = load_text("schema = 1\n[general]\nsize = 200\n");

        assert_eq!(notice, None);
        assert_eq!(f32::from(HudSize::STEP), scale.step);
        assert_eq!(HudSize::min().percent(), 100);
        assert_eq!(HudSize::max().percent(), 150);
        assert_eq!(settings.general.size, HudSize::new(200));
        assert_eq!(settings.general.size(), HudSize::max());
        let small = General {
            size: HudSize::new(50),
            ..General::default()
        };
        assert_eq!(small.size(), HudSize::min());
    }

    #[test]
    fn test_settings_bad_values_move_the_file_aside() {
        for text in [
            "schema = 1\n[general]\ndesign = \"no-such-design\"\n",
            "schema = 1\n[general]\nsize = 105\n",
            "schema = 1\n[general]\nsize = 0\n",
            "schema = 1\n[general]\ncorner = \"middle\"\n",
            "schema = 1\n[controls.summon]\nkeyboard = \"hyper+space\"\n",
            "schema = 1\n[voice]\npack = \"de\"\n",
            "schema = 1\n[general]\ncorner = \"top_left\"\ncolour = \"red\"\n",
        ] {
            let (settings, notice) = load_text(text);

            assert_eq!(settings, Settings::default(), "{text}");
            assert!(
                matches!(notice, Some(LoadNotice::MovedAside { .. })),
                "{text}: {notice:?}"
            );
        }
    }

    #[test]
    fn test_controls_clash_names_the_other_action() {
        let controls = Controls::default();
        let summon = controls.summon_keyboard();

        assert_eq!(
            controls.controller_clash(Action::Summon, PadButton::FaceTop),
            Some(Action::Settings)
        );
        assert_eq!(
            controls.controller_clash(Action::Settings, PadButton::RightStick),
            Some(Action::Summon)
        );
        assert_eq!(
            controls.controller_clash(Action::Summon, PadButton::View),
            None
        );
        assert_eq!(
            controls.keyboard_clash(Action::Settings, summon),
            Some(Action::Summon)
        );
        assert_eq!(controls.keyboard_clash(Action::Summon, summon), None);
    }

    #[test]
    fn test_controls_swap_trades_buttons_and_keeps_holds() {
        let mut controls = Controls::default();
        let summon = controls.summon_keyboard();
        let settings = controls.settings_keyboard();

        controls.swap_controller();
        controls.swap_keyboard();

        assert_eq!(
            controls.summon_controller(),
            PadBinding::hold(PadButton::FaceTop)
        );
        assert_eq!(
            controls.settings_controller(),
            PadBinding::press(PadButton::RightStick)
        );
        assert_eq!(controls.summon_keyboard(), settings);
        assert_eq!(controls.settings_keyboard(), summon);
    }

    #[test]
    fn test_settings_migrations_cover_every_older_schema() {
        assert_eq!(
            Settings::MIGRATIONS.len(),
            usize::try_from(Settings::SCHEMA - 1).expect("fits")
        );
    }
}
