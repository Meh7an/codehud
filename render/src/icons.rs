use std::collections::HashMap;

use codehud_theme::IconWeight;
use glyphon::{ContentType, RasterizeCustomGlyphRequest, RasterizedCustomGlyph};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{Options, Resolvers, Tree},
};

/// Phosphor's 256-unit canvas.
const CANVAS: f32 = 256.0;

macro_rules! icons {
    ($($variant:ident => $name:literal),* $(,)?) => {
        /// The Phosphor icons the specs use (D076), from `design/assets/icons/phosphor/`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum Icon {
            $(
                #[doc = concat!("`", $name, "`.")]
                $variant,
            )*
        }

        impl Icon {
            /// Every icon, in file name order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// Phosphor's name for it.
            #[must_use]
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            fn svg(self, weight: Weight) -> &'static str {
                match (self, weight) {
                    $(
                        (Self::$variant, Weight::Thin) => include_str!(concat!(
                            env!("CARGO_MANIFEST_DIR"),
                            "/../design/assets/icons/phosphor/thin/", $name, "-thin.svg"
                        )),
                        (Self::$variant, Weight::Regular) => include_str!(concat!(
                            env!("CARGO_MANIFEST_DIR"),
                            "/../design/assets/icons/phosphor/regular/", $name, ".svg"
                        )),
                        (Self::$variant, Weight::Bold) => include_str!(concat!(
                            env!("CARGO_MANIFEST_DIR"),
                            "/../design/assets/icons/phosphor/bold/", $name, "-bold.svg"
                        )),
                        (Self::$variant, Weight::Fill) => include_str!(concat!(
                            env!("CARGO_MANIFEST_DIR"),
                            "/../design/assets/icons/phosphor/fill/", $name, "-fill.svg"
                        )),
                        (Self::$variant, Weight::Duotone) => include_str!(concat!(
                            env!("CARGO_MANIFEST_DIR"),
                            "/../design/assets/icons/phosphor/duotone/", $name, "-duotone.svg"
                        )),
                    )*
                }
            }
        }
    };
}

icons! {
    ArrowCircleRight => "arrow-circle-right",
    ArrowCounterClockwise => "arrow-counter-clockwise",
    Article => "article",
    BellRinging => "bell-ringing",
    CaretDown => "caret-down",
    CheckCircle => "check-circle",
    CircleNotch => "circle-notch",
    Clock => "clock",
    Copy => "copy",
    DotsThree => "dots-three",
    Eye => "eye",
    GameController => "game-controller",
    Gear => "gear",
    Keyboard => "keyboard",
    Microphone => "microphone",
    Monitor => "monitor",
    PictureInPicture => "picture-in-picture",
    Plugs => "plugs",
    Prohibit => "prohibit",
    ShieldWarning => "shield-warning",
    SpeakerHigh => "speaker-high",
    StopCircle => "stop-circle",
    TerminalWindow => "terminal-window",
    WarningCircle => "warning-circle",
}

/// The five weights the designs use (D020), as a crate-local enum the glyph ids encode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Weight {
    Thin,
    Regular,
    Bold,
    Fill,
    Duotone,
}

impl Weight {
    const ALL: [Self; 5] = [
        Self::Thin,
        Self::Regular,
        Self::Bold,
        Self::Fill,
        Self::Duotone,
    ];

    fn of(weight: IconWeight) -> Self {
        match weight {
            IconWeight::Thin => Self::Thin,
            IconWeight::Bold => Self::Bold,
            IconWeight::Fill => Self::Fill,
            IconWeight::Duotone => Self::Duotone,
            _ => Self::Regular,
        }
    }
}

/// The glyphon custom glyph id of `icon` in `weight`.
pub(crate) fn glyph_id(icon: Icon, weight: IconWeight) -> u16 {
    let index = Icon::ALL
        .iter()
        .position(|candidate| *candidate == icon)
        .unwrap_or_default();
    let weight = Weight::ALL
        .iter()
        .position(|candidate| *candidate == Weight::of(weight))
        .unwrap_or_default();
    (index * Weight::ALL.len() + weight) as u16
}

/// Parsed icons, kept for the renderer's life, rasterized into glyphon's atlas on request.
#[derive(Default)]
pub(crate) struct Icons {
    trees: HashMap<u16, Option<Tree>>,
}

impl Icons {
    /// The alpha mask of the icon `request` names at its size; Phosphor draws in currentColor,
    /// and duotone's lighter half is its 20% opacity, so the mask carries both.
    pub(crate) fn rasterize(
        &mut self,
        request: RasterizeCustomGlyphRequest,
    ) -> Option<RasterizedCustomGlyph> {
        let count = Weight::ALL.len();
        let icon = *Icon::ALL.get(usize::from(request.id) / count)?;
        let weight = *Weight::ALL.get(usize::from(request.id) % count)?;
        let tree = self
            .trees
            .entry(request.id)
            .or_insert_with(|| parse(icon.svg(weight)))
            .as_ref()?;
        let mut pixmap = Pixmap::new(u32::from(request.width), u32::from(request.height))?;
        let transform = Transform::from_scale(
            f32::from(request.width) / CANVAS,
            f32::from(request.height) / CANVAS,
        );
        resvg::render(tree, transform, &mut pixmap.as_mut());
        Some(RasterizedCustomGlyph {
            data: pixmap
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| pixel[3])
                .collect(),
            content_type: ContentType::Mask,
        })
    }
}

fn parse(svg: &str) -> Option<Tree> {
    Tree::from_str(svg, &Options::default(), &Resolvers::default()).ok()
}

#[cfg(test)]
mod tests {
    use glyphon::cosmic_text::SubpixelBin;

    use super::*;

    fn request(icon: Icon, weight: IconWeight, size: u16) -> RasterizeCustomGlyphRequest {
        RasterizeCustomGlyphRequest {
            id: glyph_id(icon, weight),
            width: size,
            height: size,
            x_bin: SubpixelBin::Zero,
            y_bin: SubpixelBin::Zero,
            scale: 1.0,
        }
    }

    #[test]
    fn test_every_icon_parses_in_every_weight() {
        for icon in Icon::ALL {
            for weight in Weight::ALL {
                assert!(
                    parse(icon.svg(weight)).is_some(),
                    "{} {weight:?}",
                    icon.name()
                );
            }
        }
    }

    #[test]
    fn test_rasterize_gives_a_mask_of_the_requested_size() {
        let mut icons = Icons::default();

        let glyph = icons
            .rasterize(request(Icon::CheckCircle, IconWeight::Fill, 24))
            .expect("the icon rasterizes");

        assert_eq!(glyph.content_type, ContentType::Mask);
        assert_eq!(glyph.data.len(), 24 * 24);
        assert_eq!(
            glyph.data[12 * 24 + 4],
            255,
            "the filled circle covers its left side"
        );
    }

    #[test]
    fn test_duotone_draws_its_lighter_half_at_a_fifth() {
        let mut icons = Icons::default();

        let glyph = icons
            .rasterize(request(Icon::CheckCircle, IconWeight::Duotone, 64))
            .expect("the icon rasterizes");

        let center = glyph.data[24 * 64 + 20];
        assert!((45..=57).contains(&center), "lighter half {center}");
    }

    #[test]
    fn test_glyph_ids_are_distinct() {
        let mut ids: Vec<u16> = Icon::ALL
            .iter()
            .flat_map(|icon| {
                [
                    IconWeight::Thin,
                    IconWeight::Regular,
                    IconWeight::Bold,
                    IconWeight::Fill,
                    IconWeight::Duotone,
                ]
                .map(|weight| glyph_id(*icon, weight))
            })
            .collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), Icon::ALL.len() * 5);
    }
}
