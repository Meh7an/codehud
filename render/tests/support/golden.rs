//! The golden-image check shared by codehud-render's and codehud-kit's golden tests, which
//! include it with `#[path]`: a frame is compared with its reference in the including crate's
//! `tests/golden/`. Set `CODEHUD_UPDATE_GOLDENS=1` to write the references again; a failing
//! frame writes its image and a diff next to the test binary's temporary folder.

use std::{env, fs, io::Cursor, path::PathBuf};

/// A channel may differ by this much (of 255, premultiplied) between adapters.
const CHANNEL_TOLERANCE: u8 = 6;
/// The share of pixels allowed past the channel tolerance.
const PIXEL_SHARE: f64 = 0.002;
/// No pixel may differ by more than this.
const WORST: u8 = 48;

/// Compares a premultiplied frame of `size` drawn on `adapter` with the reference `name`.
pub fn check(name: &str, size: (u32, u32), premultiplied: &[u8], adapter: &str) {
    let actual = straight(premultiplied);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{name}.png"));
    if env::var_os("CODEHUD_UPDATE_GOLDENS").is_some() {
        fs::create_dir_all(path.parent().expect("a folder")).expect("the golden folder");
        write_png(&path, size, &actual);
        return;
    }
    let (reference_size, reference) = read_png(&path).unwrap_or_else(|| {
        panic!(
            "{} is missing; run with CODEHUD_UPDATE_GOLDENS=1",
            path.display()
        )
    });
    assert_eq!(reference_size, size, "{name}: size");

    let mut over = 0usize;
    let mut worst = 0u8;
    let mut diff = vec![0u8; actual.len()];
    for (index, (a, r)) in actual
        .as_chunks::<4>()
        .0
        .iter()
        .zip(reference.as_chunks::<4>().0)
        .enumerate()
    {
        let distance = premultiply(a)
            .iter()
            .zip(premultiply(r))
            .map(|(x, y)| x.abs_diff(y))
            .max()
            .unwrap_or_default();
        worst = worst.max(distance);
        if distance > CHANNEL_TOLERANCE {
            over += 1;
            diff[index * 4..index * 4 + 4].copy_from_slice(&[255, 0, 0, 255]);
        }
    }
    let share = over as f64 / (size.0 * size.1) as f64;
    if share > PIXEL_SHARE || worst > WORST {
        let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("golden");
        fs::create_dir_all(&out).expect("the output folder");
        write_png(&out.join(format!("{name}.actual.png")), size, &actual);
        write_png(&out.join(format!("{name}.diff.png")), size, &diff);
        panic!(
            "{name} on {adapter}: {over} px ({:.3}%) past {CHANNEL_TOLERANCE}, worst {worst}; \
             images in {}",
            share * 100.0,
            out.display()
        );
    }
}

fn straight(premultiplied: &[u8]) -> Vec<u8> {
    premultiplied
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| {
            let a = u32::from(pixel[3]);
            let channel = |value: u8| {
                ((u32::from(value) * 255 + a / 2).checked_div(a))
                    .unwrap_or_default()
                    .min(255) as u8
            };
            [
                channel(pixel[0]),
                channel(pixel[1]),
                channel(pixel[2]),
                pixel[3],
            ]
        })
        .collect()
}

fn premultiply(pixel: &[u8]) -> [u8; 4] {
    let a = u32::from(pixel[3]);
    let channel = |value: u8| ((u32::from(value) * a + 127) / 255) as u8;
    [
        channel(pixel[0]),
        channel(pixel[1]),
        channel(pixel[2]),
        pixel[3],
    ]
}

fn write_png(path: &PathBuf, size: (u32, u32), rgba: &[u8]) {
    let file = fs::File::create(path).expect("the image file");
    let mut encoder = png::Encoder::new(file, size.0, size.1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("the image header");
    writer.write_image_data(rgba).expect("the image data");
}

fn read_png(path: &PathBuf) -> Option<((u32, u32), Vec<u8>)> {
    let bytes = fs::read(path).ok()?;
    let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    buffer.truncate(info.buffer_size());
    Some(((info.width, info.height), buffer))
}
