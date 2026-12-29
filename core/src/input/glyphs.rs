//! Controller families and the button glyphs that follow the device in use (D048).

use crate::controls::PadButton;

const MICROSOFT: u16 = 0x045e;
const SONY: u16 = 0x054c;
const NINTENDO: u16 = 0x057e;

/// Type instead: the left face button on every controller, by position (D048).
pub const TYPE_INSTEAD: PadButton = PadButton::FaceLeft;

/// Who made a controller, which decides its button labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ControllerFamily {
    /// Microsoft's controllers.
    Xbox,
    /// Sony's controllers.
    PlayStation,
    /// Nintendo's controllers.
    Nintendo,
    /// Every other maker, Valve's Steam Deck among them.
    Other,
}

impl ControllerFamily {
    /// The family from a USB or Bluetooth vendor id (the ids gilrs's SDL controller database
    /// gives Microsoft, Sony and Nintendo); any other vendor is [`ControllerFamily::Other`].
    pub const fn from_vendor(vendor_id: u16) -> Self {
        match vendor_id {
            MICROSOFT => Self::Xbox,
            SONY => Self::PlayStation,
            NINTENDO => Self::Nintendo,
            _ => Self::Other,
        }
    }

    /// The glyphs to draw; other makers get Xbox labels (D048).
    pub const fn glyphs(self) -> GlyphSet {
        match self {
            Self::Xbox | Self::Other => GlyphSet::Xbox,
            Self::PlayStation => GlyphSet::PlayStation,
            Self::Nintendo => GlyphSet::Nintendo,
        }
    }

    /// The button that confirms, by its label: the bottom face button, except on Nintendo,
    /// whose A sits on the right (D048).
    pub const fn confirm(self) -> PadButton {
        match self {
            Self::Nintendo => PadButton::FaceRight,
            Self::Xbox | Self::PlayStation | Self::Other => PadButton::FaceBottom,
        }
    }

    /// The button that goes back, by its label: the right face button, except on Nintendo,
    /// whose B sits at the bottom (D048).
    pub const fn back(self) -> PadButton {
        match self {
            Self::Nintendo => PadButton::FaceBottom,
            Self::Xbox | Self::PlayStation | Self::Other => PadButton::FaceRight,
        }
    }
}

/// The button glyphs the HUD draws, following the device last touched (D048).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum GlyphSet {
    /// Keys.
    #[default]
    Keyboard,
    /// Xbox labels, also for other makers.
    Xbox,
    /// PlayStation symbols.
    PlayStation,
    /// Nintendo labels.
    Nintendo,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_family_from_vendor_and_fallback_labels() {
        assert_eq!(
            ControllerFamily::from_vendor(0x045e),
            ControllerFamily::Xbox
        );
        assert_eq!(
            ControllerFamily::from_vendor(0x054c),
            ControllerFamily::PlayStation
        );
        assert_eq!(
            ControllerFamily::from_vendor(0x057e),
            ControllerFamily::Nintendo
        );
        assert_eq!(
            ControllerFamily::from_vendor(0x28de),
            ControllerFamily::Other
        );
        assert_eq!(ControllerFamily::Other.glyphs(), GlyphSet::Xbox);
    }

    #[test]
    fn test_confirm_and_back_follow_the_labels() {
        assert_eq!(ControllerFamily::Xbox.confirm(), PadButton::FaceBottom);
        assert_eq!(ControllerFamily::Xbox.back(), PadButton::FaceRight);
        assert_eq!(
            ControllerFamily::PlayStation.confirm(),
            PadButton::FaceBottom
        );
        assert_eq!(ControllerFamily::Nintendo.confirm(), PadButton::FaceRight);
        assert_eq!(ControllerFamily::Nintendo.back(), PadButton::FaceBottom);
    }
}
