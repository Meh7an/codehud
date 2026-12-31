use std::sync::Arc;

use glyphon::fontdb::{Database, Source};

/// One bundled face from `design/assets/fonts/` (D076), compiled into the binary.
struct Face {
    family: &'static str,
    data: &'static [u8],
}

macro_rules! face {
    ($family:literal, $path:literal) => {
        Face {
            family: $family,
            data: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../design/assets/fonts/",
                $path
            )),
        }
    };
}

const FACES: [Face; 8] = [
    face!("Outfit", "outfit/Outfit[wght].ttf"),
    face!("Sono", "sono/Sono[MONO,wght].ttf"),
    face!("Noto Sans", "notosans/NotoSans[wdth,wght].ttf"),
    face!(
        "Noto Sans Arabic",
        "notosansarabic/NotoSansArabic[wdth,wght].ttf"
    ),
    face!(
        "Noto Sans Hebrew",
        "notosanshebrew/NotoSansHebrew[wdth,wght].ttf"
    ),
    face!(
        "Noto Sans Devanagari",
        "notosansdevanagari/NotoSansDevanagari[wdth,wght].ttf"
    ),
    face!("Noto Sans Thai", "notosansthai/NotoSansThai[wdth,wght].ttf"),
    face!("Noto Sans Mono", "notosansmono/NotoSansMono[wdth,wght].ttf"),
];

/// Registers the bundled faces whose family `wanted` names: only the active design's faces
/// load (DESIGN.md, Type). A system face with a bundled face's family name is removed first, so
/// the bundled file always wins.
pub(crate) fn load(db: &mut Database, wanted: &[&str]) {
    let bundled: Vec<&Face> = FACES
        .iter()
        .filter(|face| wanted.contains(&face.family))
        .collect();
    let shadowed: Vec<_> = db
        .faces()
        .filter(|info| {
            info.families
                .iter()
                .any(|(name, _)| bundled.iter().any(|face| face.family == name))
        })
        .map(|info| info.id)
        .collect();
    for id in shadowed {
        db.remove_face(id);
    }
    for face in bundled {
        db.load_font_source(Source::Binary(Arc::new(face.data)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_load_registers_only_the_wanted_families() {
        let mut db = Database::new();

        load(&mut db, &["Outfit", "Noto Sans Arabic"]);

        let mut families: Vec<String> = db
            .faces()
            .flat_map(|info| info.families.iter().map(|(name, _)| name.clone()))
            .collect();
        families.sort();
        families.dedup();
        assert_eq!(families, ["Noto Sans Arabic", "Outfit"]);
    }
}
