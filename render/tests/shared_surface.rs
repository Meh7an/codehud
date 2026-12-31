//! Another process reads the shared slots: the test draws two scenes into a [`SharedTarget`]
//! whose slots hold the glass mask, runs its own executable as the game, which opens the slots
//! the way an in-game component does and writes back what it reads, plate and mask, and compares
//! that with the same scenes drawn offscreen. It has its own `main`, since the game's stdout
//! carries pixels.

#[cfg(target_os = "linux")]
#[path = "shared_surface/linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "shared_surface/macos.rs"]
mod system;
#[cfg(windows)]
#[path = "shared_surface/windows.rs"]
mod system;

use std::{
    env,
    fmt::{Debug, Display},
    io::Read,
    process::{self, Child, ChildStdout, Command, ExitCode, Stdio},
    thread,
    time::{Duration, Instant},
};

use codehud_render::{
    Color, Frame, Gpu, OffscreenTarget, Plate, PlateRecipe, Point, Rect, Renderer, Scene,
    SharedTarget, TextBlock, TextOptions,
};
use codehud_shared::surface::{
    self, BackBuffer, GpuId, GraphicsApi, Hello, ImportCaps, Report, SURFACE_PROTOCOL_VERSION, Size,
};
use codehud_theme::{DESIGNS, Design, DesignId, Theme, Tokens, tokens};

/// The argument that makes this executable the game.
const GAME: &str = "--game";
const DEADLINE: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(10);
/// Physical px per logical px.
const SCALE: f32 = 2.0;
const WIDTH: f32 = 160.0;
const HEIGHT: f32 = 96.0;
/// A channel may differ by this much (of 255, premultiplied) after the copy into a slot.
const CHANNEL_TOLERANCE: u8 = 2;

type Outcome = Result<(), String>;
type Case = (&'static str, fn() -> Outcome);

fn context<E: Display>(what: &'static str) -> impl FnOnce(E) -> String {
    move |error| format!("{what}: {error}")
}

fn expect_eq<T: PartialEq + Debug>(what: &str, got: T, want: T) -> Outcome {
    if got == want {
        Ok(())
    } else {
        Err(format!("{what}: got {got:?}, want {want:?}"))
    }
}

/// The plate's size in physical px.
fn plate_size() -> (u32, u32) {
    ((WIDTH * SCALE) as u32, (HEIGHT * SCALE) as u32)
}

/// Each slot's bytes: the plate's rows, then the mask's.
fn slot_bytes() -> usize {
    let (width, height) = plate_size();
    (width * height * 2 * 4) as usize
}

fn hud() -> &'static Tokens {
    tokens(Theme::Dark, DesignId::DEFAULT)
}

fn design(key: &str) -> &'static Design {
    DESIGNS
        .iter()
        .find(|design| design.key == key)
        .unwrap_or_else(|| panic!("no design {key}"))
}

/// A plate of `key`'s design with one line of text on it, glass where the design is.
fn scene(key: &str, text: &str, left: f32) -> Scene {
    let design = design(key);
    let tokens = tokens(Theme::Dark, design.id);
    let plate = Plate {
        rect: Rect::new(left, 12.0, 96.0, 72.0),
        recipe: PlateRecipe::for_design(design, true),
    };
    let mut scene = Scene::new();
    scene.push(plate.shape(tokens, design));
    scene.push(TextBlock {
        text: text.to_owned(),
        style: hud().type_.title.md,
        color: Color::token(hud().hud.plate.text),
        origin: Point::new(left + 12.0, 24.0),
        width: None,
        align: codehud_render::Align::Start,
    });
    scene
}

/// The two frames the plate draws, in order.
fn scenes() -> [Scene; 2] {
    [
        scene("e-jelly-orbit", "Allow?", 12.0),
        scene("e5-bezel", "Sent", 52.0),
    ]
}

fn frame() -> Frame {
    Frame {
        scale: SCALE,
        content_scale: 1.0,
        clear: Color::TRANSPARENT,
    }
}

/// The plate's side of a run: a device on the game's GPU, a renderer and the shared slots.
struct PlateSide {
    gpu: Gpu,
    renderer: Renderer,
    target: SharedTarget,
}

impl PlateSide {
    fn new(hello: &Hello) -> Result<Self, String> {
        let gpu = Gpu::for_game(hello.gpu).map_err(context("opening the game's GPU"))?;
        let options = TextOptions::for_tokens(hud(), "en-US", false);
        let renderer = Renderer::new(&gpu, hud(), &options);
        let (width, height) = plate_size();
        let target = SharedTarget::new(&gpu, width, height, hello.caps, true)
            .map_err(context("creating the shared slots"))?;
        Ok(Self {
            gpu,
            renderer,
            target,
        })
    }

    /// Draws both scenes into frames 1 and 2, each finished on the GPU before the next, and
    /// gives their `Command::Ready`: frame 1's glass blurs, frame 2 has no glass.
    fn draw_scenes(&mut self) -> Result<Vec<surface::Command>, String> {
        let mut readies = Vec::new();
        for (index, scene) in scenes().iter().enumerate() {
            let number = index as u64 + 1;
            let drawn = self
                .renderer
                .draw_shared(&self.gpu, &mut self.target, scene, &frame())
                .map_err(context("drawing into a slot"))?;
            expect_eq("frame drawn", drawn, Some(number))?;
            readies.push(self.wait_ready(number)?);
        }
        expect_eq(
            "ready frames",
            readies.clone(),
            vec![
                surface::Command::Ready {
                    frame: 1,
                    blur: self.renderer.glass_blur(&frame()),
                },
                surface::Command::Ready { frame: 2, blur: 0 },
            ],
        )?;
        Ok(readies)
    }

    fn wait_ready(&mut self, frame: u64) -> Result<surface::Command, String> {
        let started = Instant::now();
        while started.elapsed() < DEADLINE {
            match self.target.poll_ready(&self.gpu) {
                Some(ready @ surface::Command::Ready { frame: done, .. }) if done >= frame => {
                    return Ok(ready);
                }
                _ => thread::sleep(POLL),
            }
        }
        Err(format!("frame {frame} never finished on the GPU"))
    }

    /// The scenes drawn offscreen on the same GPU, plate and mask, as the game should read them.
    fn references(&mut self) -> Result<Vec<Vec<u8>>, String> {
        let (width, height) = plate_size();
        scenes()
            .iter()
            .map(|scene| {
                let target = OffscreenTarget::with_mask(&self.gpu, width, height);
                self.renderer
                    .draw_offscreen(&self.gpu, &target, scene, &frame())
                    .map_err(context("drawing offscreen"))?;
                target.read(&self.gpu).map_err(context("reading back"))
            })
            .collect()
    }

    /// Checks what the game read, then that the slots it released take frames 3 to 5 while
    /// frame 6 waits for frame 3's slot.
    fn check(&mut self, read: &[Vec<u8>], released: Option<u64>) -> Outcome {
        for (index, (got, want)) in read.iter().zip(self.references()?).enumerate() {
            compare(&format!("frame {}", index + 1), got, &want)?;
            let glass = want[want.len() / 2..]
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] > 0);
            expect_eq(
                &format!("frame {} has glass in its mask", index + 1),
                glass,
                index == 0,
            )?;
        }
        if let Some(frame) = released {
            self.target.release(frame);
        }
        let scene = Scene::new();
        let mut drawn = Vec::new();
        for _ in 0..4 {
            drawn.push(
                self.renderer
                    .draw_shared(&self.gpu, &mut self.target, &scene, &frame())
                    .map_err(context("drawing after the release"))?,
            );
        }
        expect_eq(
            "frames after the release",
            drawn,
            vec![Some(3), Some(4), Some(5), None],
        )?;
        self.wait_ready(5).map(drop)
    }
}

fn compare(what: &str, got: &[u8], want: &[u8]) -> Outcome {
    expect_eq(&format!("{what}: bytes"), got.len(), want.len())?;
    let worst = got
        .iter()
        .zip(want)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or_default();
    let painted = want
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] > 0)
        .count();
    if painted == 0 {
        return Err(format!("{what}: the reference is empty"));
    }
    if worst > CHANNEL_TOLERANCE {
        return Err(format!(
            "{what}: a channel differs by {worst} (tolerance {CHANNEL_TOLERANCE})"
        ));
    }
    Ok(())
}

/// The game process: this executable with [`GAME`] first.
struct Game {
    child: Child,
}

impl Game {
    fn spawn(args: &[&str]) -> Result<Self, String> {
        let exe = env::current_exe().map_err(context("finding the test executable"))?;
        let child = Command::new(exe)
            .arg(GAME)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(context("starting the game"))?;
        Ok(Self { child })
    }

    #[cfg(windows)]
    fn id(&self) -> u32 {
        self.child.id()
    }

    fn stdout(&mut self) -> Result<ChildStdout, String> {
        self.child
            .stdout
            .take()
            .ok_or_else(|| "the game has no stdout".to_owned())
    }

    fn finish(mut self) -> Outcome {
        let started = Instant::now();
        while started.elapsed() < DEADLINE {
            match self.child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => return Err(format!("the game failed: {status}")),
                Ok(None) => thread::sleep(POLL),
                Err(error) => return Err(format!("waiting for the game: {error}")),
            }
        }
        Err("the game did not exit in time".to_owned())
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn expect_hello(reader: &mut impl Read) -> Result<Hello, String> {
    match Report::read_from(reader).map_err(context("reading the game's hello"))? {
        Some(Report::Hello(hello)) => Ok(hello),
        other => Err(format!("expected a hello, got {other:?}")),
    }
}

/// The game's hello for `api`, with its GPU and import ways.
fn hello(api: GraphicsApi, gpu: GpuId, caps: ImportCaps) -> Report {
    Report::Hello(Hello {
        version: SURFACE_PROTOCOL_VERSION,
        pid: process::id(),
        api,
        back_buffer: BackBuffer::default(),
        window: Size::default(),
        gpu,
        caps,
    })
}

/// Runs a future to completion on this thread; wgpu's native requests resolve at once.
#[cfg(any(target_os = "linux", windows))]
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
    }
}

/// The game's own device on the default adapter of `backends`, the way a game picks one.
#[cfg(any(target_os = "linux", windows))]
struct GameDevice {
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    _instance: wgpu::Instance,
}

#[cfg(any(target_os = "linux", windows))]
impl GameDevice {
    fn new(backends: wgpu::Backends, features: wgpu::Features) -> Result<Self, String> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = backends;
        let instance = wgpu::Instance::new(descriptor);
        let adapter = [false, true]
            .into_iter()
            .find_map(|fallback| {
                block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    force_fallback_adapter: fallback,
                    ..Default::default()
                }))
                .ok()
            })
            .ok_or("the game finds no adapter")?;
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("game"),
            required_features: adapter.features() & features,
            ..Default::default()
        }))
        .map_err(context("creating the game's device"))?;
        Ok(Self {
            adapter,
            device,
            queue,
            _instance: instance,
        })
    }

    /// `texture`'s pixels as rows of RGBA, top first.
    fn read(&self, texture: &wgpu::Texture) -> Result<Vec<u8>, String> {
        let (width, height) = (texture.width(), texture.height());
        let row = width * 4;
        let padded =
            row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("game readback"),
            size: u64::from(padded) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = sender.send(result);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(context("waiting for the readback"))?;
        receiver
            .recv()
            .map_err(context("waiting for the readback"))?
            .map_err(context("mapping the readback"))?;
        let view = buffer
            .get_mapped_range(..)
            .map_err(context("reading the readback"))?;
        Ok(view
            .chunks_exact(padded as usize)
            .flat_map(|line| &line[..row as usize])
            .copied()
            .collect())
    }
}

/// Reads the two frames' pixels the game wrote to `stdout`: rows of premultiplied RGBA, top
/// first, the plate's and then the mask's.
fn read_pixels(stdout: &mut impl Read) -> Result<Vec<Vec<u8>>, String> {
    (0..2)
        .map(|_| {
            let mut pixels = vec![0; slot_bytes()];
            stdout
                .read_exact(&mut pixels)
                .map_err(context("reading the game's pixels"))?;
            Ok(pixels)
        })
        .collect()
}

fn run_cases(args: &[String]) -> ExitCode {
    let filters: Vec<&str> = args
        .iter()
        .filter(|arg| !arg.starts_with('-'))
        .map(String::as_str)
        .collect();
    let selected: Vec<Case> = system::CASES
        .iter()
        .copied()
        .filter(|(name, _)| filters.is_empty() || filters.iter().any(|f| name.contains(f)))
        .collect();

    println!("\nrunning {} tests", selected.len());
    let mut failures = Vec::new();
    for (name, case) in &selected {
        match case() {
            Ok(()) => println!("test {name} ... ok"),
            Err(message) => {
                println!("test {name} ... FAILED");
                failures.push((name, message));
            }
        }
    }
    for (name, message) in &failures {
        println!("\n---- {name} ----\n{message}");
    }
    let status = if failures.is_empty() { "ok" } else { "FAILED" };
    println!(
        "\ntest result: {status}. {} passed; {} failed\n",
        selected.len() - failures.len(),
        failures.len()
    );
    if failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some(GAME) {
        return run_cases(&args);
    }
    match system::game(&args[1..]) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("game failed: {message}");
            ExitCode::FAILURE
        }
    }
}
