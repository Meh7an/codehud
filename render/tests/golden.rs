//! Golden images: each scene is drawn offscreen and compared with its reference in
//! `tests/golden/`. Set `CODEHUD_UPDATE_GOLDENS=1` to write the references again; a failing
//! scene writes its image and a diff next to the test binary's temporary folder.

use std::{env, fs, io::Cursor, path::PathBuf};

use codehud_render::{
    Align, Blob, BoxShadow, Color, Fill, Frame, GameCompositor, Gloss, Gpu, Icon, IconRun, Jelly,
    JellyStyle, JellyTone, Layer, OffscreenTarget, Outline, Plate, PlateRecipe, Point, Rect,
    Renderer, Scene, Shape, TextBlock, TextOptions, Transform,
};
use codehud_theme::{DESIGNS, Design, DesignId, IconWeight, Theme, Tokens, TypeStyle, tokens};

/// Physical px per logical px: a Retina display.
const SCALE: f32 = 2.0;
/// A channel may differ by this much (of 255, premultiplied) between adapters.
const CHANNEL_TOLERANCE: u8 = 6;
/// The share of pixels allowed past the channel tolerance.
const PIXEL_SHARE: f64 = 0.002;
/// No pixel may differ by more than this.
const WORST: u8 = 48;

fn hud() -> &'static Tokens {
    tokens(Theme::Dark, DesignId::DEFAULT)
}

fn design(key: &str) -> &'static Design {
    DESIGNS
        .iter()
        .find(|design| design.key == key)
        .unwrap_or_else(|| panic!("no design {key}"))
}

fn draw(name: &str, width: f32, height: f32, scene: &Scene) {
    let gpu = Gpu::headless().expect("an adapter, hardware or software");
    let options = TextOptions::for_tokens(hud(), "en-US", false);
    let mut renderer = Renderer::new(&gpu, hud(), &options);
    let size = ((width * SCALE) as u32, (height * SCALE) as u32);
    let target = OffscreenTarget::new(&gpu, size.0, size.1);
    let frame = Frame {
        scale: SCALE,
        content_scale: 1.0,
        clear: Color::TRANSPARENT,
    };
    renderer
        .draw_offscreen(&gpu, &target, scene, &frame)
        .expect("the scene draws");
    let pixels = target.read(&gpu).expect("the frame reads back");
    check(name, size, &pixels, &gpu.describe());
}

fn check(name: &str, size: (u32, u32), premultiplied: &[u8], adapter: &str) {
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

fn label(style: TypeStyle, text: &str, origin: Point, color: Color) -> TextBlock {
    TextBlock {
        text: text.to_owned(),
        style,
        color,
        origin,
        width: None,
        align: Align::Start,
    }
}

#[test]
fn test_golden_recipes() {
    let plates = [
        ("e-jelly-orbit", Theme::Dark, Some(true)),
        ("e-jelly-orbit", Theme::Dark, Some(false)),
        ("e5-bezel", Theme::Dark, None),
        ("b-console-panel", Theme::Dark, None),
        ("e3-hive", Theme::Dark, None),
        ("e6-radar-lock", Theme::Dark, None),
        ("e-jelly-orbit", Theme::HighContrastDark, Some(false)),
    ];
    let mut scene = Scene::new();
    for (index, (key, theme, blur)) in plates.into_iter().enumerate() {
        let design = design(key);
        let tokens = tokens(theme, design.id);
        let recipe = PlateRecipe::for_design(design, blur.unwrap_or(true));
        let plate = Plate {
            rect: Rect::new(24.0 + index as f32 * 96.0, 24.0, 80.0, 120.0),
            recipe,
        };
        scene.push(plate.shape(tokens, design));
    }
    draw("recipes", 704.0, 240.0, &scene);
}

#[test]
fn test_golden_marks_and_rings() {
    let status = &hud().color.status;
    let rim = Color::token(hud().hud.mark.rim_color);
    let rim_width = hud().hud.mark.rim;
    let mut scene = Scene::new();
    let marks = [
        status.needs.mark,
        status.running.mark,
        status.done.mark,
        status.danger.mark,
    ];
    for (index, mark) in marks.into_iter().enumerate() {
        let center = Point::new(32.0 + index as f32 * 48.0, 40.0);
        scene.push(
            Shape::new(Rect::centered(center, 24.0), Outline::Circle)
                .fill(Fill::Solid(Color::token(mark)))
                .shadow(BoxShadow::rim(rim, rim_width)),
        );
    }
    let focus = Color::token(hud().color.border.focus);
    let aimed = Point::new(240.0, 40.0);
    scene.push(
        Shape::new(
            Rect::centered(aimed, hud().density.comfortable.slot),
            Outline::Circle,
        )
        .fill(Fill::Solid(Color::token(hud().hud.plate.color)))
        .shadow(BoxShadow::ring(
            Color::token(status.needs.mark),
            hud().border.width.focus,
        ))
        .shadow(BoxShadow::rim(rim, rim_width)),
    );
    let drop = Point::new(320.0, 40.0);
    scene.push(
        Shape::new(
            Rect::centered(drop, hud().density.comfortable.slot),
            Outline::Circle,
        )
        .fill(Fill::Radial {
            center: Point::new(
                hud().hud.jelly.gradient.center_x,
                hud().hud.jelly.gradient.center_y,
            ),
            stops: JellyTone::Done.stops(hud()),
        })
        .shadow(BoxShadow::rim(rim, rim_width))
        .shadow(BoxShadow::rim(focus, rim_width + hud().border.width.focus))
        .gloss(Gloss::jelly(hud())),
    );
    let chamfer = Rect::new(380.0, 16.0, 96.0, 48.0);
    scene.push(
        Shape::new(chamfer, Outline::Chamfered { cut: 12.0 })
            .fill(Fill::Solid(Color::token(hud().hud.plate.color)))
            .shadow(BoxShadow::ring(
                Color::token(hud().hud.tone.ring),
                hud().border.width.thin,
            ))
            .shadow(BoxShadow::rim(rim, rim_width)),
    );
    draw("marks", 500.0, 88.0, &scene);
}

#[test]
fn test_golden_jelly() {
    let tokens = hud();
    let slot = tokens.density.comfortable.slot;
    let ring = tokens.density.comfortable.ring_radius;
    let hub_center = Point::new(380.0, 320.0);
    let hub = Blob {
        center: hub_center,
        radius: slot * tokens.hud.jelly.hub_size / 2.0,
        stops: JellyTone::Hub.stops(tokens),
    };
    let count = 5;
    let mut drops = Vec::new();
    for index in 0..count {
        let degrees = 186.0 + index as f32 * 78.0 / (count - 1) as f32;
        let aimed = index == 0;
        let reach = if aimed {
            tokens.hud.jelly.reach.answer * slot
        } else {
            0.0
        };
        let radians = degrees.to_radians();
        let distance = ring + reach;
        let scale = if aimed { tokens.motion.aim_scale } else { 1.0 };
        drops.push(Blob {
            center: Point::new(
                hub_center.x + distance * radians.cos(),
                hub_center.y + distance * radians.sin(),
            ),
            radius: slot / 2.0 * scale,
            stops: if aimed {
                JellyTone::Needs.stops(tokens)
            } else {
                JellyTone::Option.stops(tokens)
            },
        });
    }
    let mut blobs = vec![hub];
    blobs.extend(Jelly::bridge(tokens, slot, &hub, &drops[0], hub.stops));
    blobs.extend(drops.iter().copied());
    let mut scene = Scene::new();
    scene.push(Jelly {
        blobs,
        style: JellyStyle::new(tokens, slot),
    });
    let label_style = tokens.type_.label.md;
    for (index, drop) in drops.iter().enumerate() {
        scene.push(
            Shape::new(
                Rect::centered(drop.center, drop.radius * 2.0),
                Outline::Circle,
            )
            .gloss(Gloss::jelly(tokens)),
        );
        let ink = if index == 0 {
            tokens.hud.jelly.needs.ink
        } else {
            tokens.hud.jelly.option.ink
        };
        scene.push(label(
            label_style,
            &(index + 1).to_string(),
            Point::new(drop.center.x - 4.0, drop.center.y - 10.0),
            Color::token(ink),
        ));
    }
    scene.push(IconRun {
        icon: Icon::BellRinging,
        weight: IconWeight::Fill,
        rect: Rect::centered(hub_center, tokens.icon.size.lg),
        color: Color::token(tokens.color.status.needs.fg),
    });
    draw("jelly", 440.0, 380.0, &scene);
}

#[test]
fn test_golden_text() {
    let tokens = hud();
    let text = Color::token(tokens.hud.plate.text);
    let muted = Color::token(tokens.hud.plate.text_muted);
    let types = &tokens.type_;
    let lines: [(TypeStyle, &str, Color); 14] = [
        (types.display.md, "Answer from anywhere", text),
        (types.headline.md, "Which store should it use?", text),
        (types.title.md, "Allow Bash to run pnpm add jose?", text),
        (types.body.md, "Sent to api-server.", text),
        (types.label.md, "Needs an answer", muted),
        (types.caption.md, "End of result", muted),
        (types.code.md, "limiter.ts:42  store: redis", text),
        (types.body.md, "سلام دنیا، پاسخ آماده است", text),
        (types.body.md, "Run داشتن now", text),
        (types.body.md, "مرحبا بالعالم", text),
        (types.body.md, "שלום עולם", text),
        (types.body.md, "नमस्ते दुनिया", text),
        (types.body.md, "สวัสดีชาวโลก", text),
        (types.body.md, "Γειά σου κόσμε · Привет, мир", text),
    ];
    let mut scene = Scene::new();
    let mut y = 16.0;
    for (style, line, color) in lines {
        scene.push(label(style, line, Point::new(16.0, y), color));
        y += style.size * 0.5 / style.x_height * style.line_height + 6.0;
    }
    draw("text", 520.0, y + 16.0, &scene);
}

#[test]
fn test_golden_icons() {
    let tokens = hud();
    let size = tokens.icon.size.lg;
    let color = Color::token(tokens.hud.plate.text);
    let weights = [
        IconWeight::Thin,
        IconWeight::Regular,
        IconWeight::Bold,
        IconWeight::Fill,
        IconWeight::Duotone,
    ];
    let mut scene = Scene::new();
    for (row, weight) in weights.into_iter().enumerate() {
        for (column, icon) in Icon::ALL.iter().enumerate() {
            scene.push(IconRun {
                icon: *icon,
                weight,
                rect: Rect::new(
                    12.0 + column as f32 * (size + 8.0),
                    12.0 + row as f32 * (size + 8.0),
                    size,
                    size,
                ),
                color,
            });
        }
    }
    let width = 24.0 + Icon::ALL.len() as f32 * (size + 8.0);
    draw(
        "icons",
        width,
        24.0 + weights.len() as f32 * (size + 8.0),
        &scene,
    );
}

#[test]
fn test_golden_layer() {
    let tokens = hud();
    let jelly = design("e-jelly-orbit");
    let base = Plate {
        rect: Rect::new(16.0, 16.0, 268.0, 168.0),
        recipe: PlateRecipe::Tone,
    };
    let mut scene = Scene::new();
    scene.push(base.shape(tokens, jelly));
    let card = Rect::new(80.0, 70.0, 140.0, 60.0);
    let mut group = Scene::new();
    group.push(
        Plate {
            rect: card,
            recipe: PlateRecipe::Glass,
        }
        .shape(tokens, jelly),
    );
    group.push(label(
        tokens.type_.label.md,
        "Redis",
        Point::new(card.x + 16.0, card.y + 18.0),
        Color::token(tokens.hud.plate.text),
    ));
    scene.push(Layer {
        bounds: card.grow(4.0),
        scene: group,
        transform: Transform {
            scale: tokens.motion.aim_scale,
            origin: card.center(),
            translate: Point::default(),
        },
        opacity: 0.6,
        raster_scale: 1.0,
    });
    draw("layer", 300.0, 200.0, &scene);
}

/// Physical px for `length` logical px.
fn px(length: f32) -> u32 {
    (length * SCALE) as u32
}

/// The spread of channel 0 along row `y` from `left` to `right`, in physical px.
fn spread(pixels: &[u8], width: u32, y: u32, left: u32, right: u32) -> u8 {
    let reds = (left..right).map(|x| pixels[((y * width + x) * 4) as usize]);
    reds.clone().max().unwrap_or_default() - reds.min().unwrap_or_default()
}

#[test]
fn test_golden_glass_in_a_game() {
    let gpu = Gpu::headless().expect("an adapter, hardware or software");
    let tokens = hud();
    let options = TextOptions::for_tokens(tokens, "en-US", false);
    let mut renderer = Renderer::new(&gpu, tokens, &options);
    let frame = Frame {
        scale: SCALE,
        content_scale: 1.0,
        clear: Color::TRANSPARENT,
    };
    let status = &tokens.color.status;
    let stripes = [status.needs.mark, status.done.mark, status.running.mark];
    let (game_width, game_height) = (360.0, 200.0);
    let mut game_scene = Scene::new();
    for index in 0..(game_width / 12.0) as usize {
        let stripe = Rect::new(index as f32 * 12.0, 0.0, 12.0, game_height);
        game_scene.push(
            Shape::new(stripe, Outline::Rounded { radius: 0.0 })
                .fill(Fill::Solid(Color::token(stripes[index % stripes.len()]))),
        );
    }
    let game = OffscreenTarget::new(&gpu, px(game_width), px(game_height));
    renderer
        .draw_offscreen(&gpu, &game, &game_scene, &frame)
        .expect("the game draws");

    let jelly = design("e-jelly-orbit");
    let glass = Rect::new(8.0, 8.0, 140.0, 104.0);
    let tone = Rect::new(160.0, 8.0, 72.0, 48.0);
    let card = Rect::new(160.0, 64.0, 72.0, 48.0);
    let plate = |rect, recipe| Plate { rect, recipe }.shape(tokens, jelly);
    let mut slot_scene = Scene::new();
    slot_scene.push(plate(glass, PlateRecipe::Glass));
    slot_scene.push(label(
        tokens.type_.title.md,
        "Allow?",
        Point::new(20.0, 20.0),
        Color::token(tokens.hud.plate.text),
    ));
    slot_scene.push(plate(tone, PlateRecipe::Tone));
    let mut group = Scene::new();
    group.push(plate(card, PlateRecipe::Glass));
    slot_scene.push(Layer {
        bounds: card.grow(4.0),
        scene: group,
        transform: Transform::IDENTITY,
        opacity: 0.6,
        raster_scale: 1.0,
    });
    let (plate_width, plate_height) = (240.0, 120.0);
    let slot = OffscreenTarget::with_mask(&gpu, px(plate_width), px(plate_height));
    renderer
        .draw_offscreen(&gpu, &slot, &slot_scene, &frame)
        .expect("the slot draws");

    let slot_pixels = slot.read(&gpu).expect("the slot reads back");
    let (slot_width, slot_height) = slot.size();
    let mask_at = |point: Point| {
        let (x, y) = (px(point.x), slot_height + px(point.y));
        slot_pixels[((y * slot_width + x) * 4 + 3) as usize]
    };
    assert_eq!(mask_at(glass.center()), 255, "glass is in the mask");
    assert_eq!(mask_at(tone.center()), 0, "tone is not glass");
    assert_eq!(
        mask_at(Point::new(4.0, 4.0)),
        0,
        "nothing outside the plates"
    );
    assert!(
        mask_at(card.center()).abs_diff(153) <= 2,
        "a layer's glass fades with it"
    );

    let place = Rect::new(
        60.0 * SCALE,
        40.0 * SCALE,
        plate_width * SCALE,
        plate_height * SCALE,
    );
    let compositor = GameCompositor::new(&gpu);
    let blur = renderer.glass_blur(&frame);
    let blurred = compositor.composite(&gpu, &game, &slot, blur, place);
    let pixels = blurred.read(&gpu).expect("the composite reads back");
    let sharp = compositor
        .composite(&gpu, &game, &slot, 0, place)
        .read(&gpu)
        .expect("the sharp composite reads back");
    let width = blurred.size().0;
    let (row, left, right) = (px(40.0 + 95.0), px(60.0 + 16.0), px(60.0 + 140.0));
    let (soft, hard) = (
        spread(&pixels, width, row, left, right),
        spread(&sharp, width, row, left, right),
    );
    assert!(
        u32::from(soft) * 4 < u32::from(hard),
        "the game behind glass is blurred: spread {soft} against {hard}"
    );
    check("glass", blurred.size(), &pixels, &gpu.describe());
}
