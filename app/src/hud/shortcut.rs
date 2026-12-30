use std::str::FromStr;

use anyhow::{Context, Result};
use codehud_core::{InputEvent, KeyChord, KeyInput, Modifiers};
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers as HotKeyModifiers},
};

/// The keyboard summon as a global shortcut: the system gives CodeHUD the chord while any app is
/// in front, and it reaches the input model as the chord's key going down and up. Pressing it
/// again closes the HUD (M3.2, Mehran's pick).
pub(crate) struct Shortcut {
    manager: GlobalHotKeyManager,
    registered: Option<(HotKey, KeyChord)>,
}

impl Shortcut {
    /// Starts listening; every press and release of a registered chord goes to `send`.
    ///
    /// # Errors
    /// Fails when the system refuses a shortcut manager.
    pub(crate) fn start(send: impl Fn(GlobalHotKeyEvent) + Send + Sync + 'static) -> Result<Self> {
        let manager = GlobalHotKeyManager::new().context("starting the global shortcut")?;
        GlobalHotKeyEvent::set_event_handler(Some(send));
        Ok(Self {
            manager,
            registered: None,
        })
    }

    /// Listens for `chord` instead of the chord registered before, as when Controls remaps it.
    ///
    /// # Errors
    /// Fails when the chord's key has no shortcut code or the system refuses the chord, such as
    /// when another app holds it.
    pub(crate) fn set(&mut self, chord: KeyChord) -> Result<()> {
        if self
            .registered
            .is_some_and(|(_, registered)| registered == chord)
        {
            return Ok(());
        }
        if let Some((hotkey, _)) = self.registered.take() {
            let _ = self.manager.unregister(hotkey);
        }
        let hotkey = hotkey_for(chord)?;
        self.manager
            .register(hotkey)
            .with_context(|| format!("registering {chord}"))?;
        self.registered = Some((hotkey, chord));
        Ok(())
    }

    /// The input event `event` means, if it is the registered chord.
    pub(crate) fn input(&self, event: &GlobalHotKeyEvent) -> Option<InputEvent> {
        let (hotkey, chord) = self.registered?;
        (event.id() == hotkey.id()).then(|| {
            InputEvent::Key(KeyInput {
                key: Some(chord.key()),
                down: event.state() == HotKeyState::Pressed,
                repeat: false,
                modifiers: chord.modifiers(),
                text: None,
            })
        })
    }
}

/// The shortcut for `chord`: its key by W3C code, Meta as Command.
fn hotkey_for(chord: KeyChord) -> Result<HotKey> {
    let key = chord.key();
    let code = Code::from_str(key.code())
        .ok()
        .with_context(|| format!("{} has no shortcut code", key.name()))?;
    Ok(HotKey::new(Some(modifiers_for(chord.modifiers())), code))
}

fn modifiers_for(modifiers: Modifiers) -> HotKeyModifiers {
    [
        (modifiers.ctrl, HotKeyModifiers::CONTROL),
        (modifiers.alt, HotKeyModifiers::ALT),
        (modifiers.shift, HotKeyModifiers::SHIFT),
        (modifiers.meta, HotKeyModifiers::META),
    ]
    .into_iter()
    .filter(|(held, _)| *held)
    .fold(HotKeyModifiers::empty(), |all, (_, flag)| all | flag)
}

#[cfg(test)]
mod tests {
    use codehud_core::{Key, Settings};

    use super::*;

    #[test]
    fn test_hotkey_for_the_default_summon() {
        let chord = Settings::default().controls.summon_keyboard();

        assert_eq!(
            hotkey_for(chord).expect("maps"),
            HotKey::new(
                Some(HotKeyModifiers::CONTROL | HotKeyModifiers::SHIFT),
                Code::Space
            )
        );
    }

    #[test]
    fn test_every_key_has_a_shortcut_code() {
        for key in Key::ALL {
            assert!(Code::from_str(key.code()).is_ok(), "{}", key.code());
        }
    }

    #[test]
    fn test_meta_is_command() {
        let chord = KeyChord::parse("meta+alt+k").expect("parses");

        assert_eq!(
            hotkey_for(chord).expect("maps"),
            HotKey::new(
                Some(HotKeyModifiers::META | HotKeyModifiers::ALT),
                Code::KeyK
            )
        );
    }
}
