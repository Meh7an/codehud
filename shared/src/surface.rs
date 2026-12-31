//! The surface protocol between the app and the in-game component.
//!
//! The in-game component opens one endpoint per game process and the app connects to it once the
//! game has presented a frame. Every message is a fixed [`FRAME_LEN`]-byte frame: a little-endian
//! `u32` tag, then little-endian fields, then zeros. Frames never allocate, so the game's present
//! hook can send them with one non-blocking write.
//!
//! The plate renders into [`SLOT_COUNT`] shared slots; frame `n` uses slot `n % SLOT_COUNT`. The
//! app sends [`Command::Ready`] when its GPU finished a frame, and the game answers
//! [`Report::Released`] once its GPU finished reading it and every older frame. The OS handles
//! that [`SurfaceMemory`] describes travel beside the frame: as `SCM_RIGHTS` on Linux, through the
//! plate's Mach bootstrap service on macOS, and duplicated into the game process on Windows.
//!
//! Glass designs keep their glass inside games (D078): a slot with [`SurfaceDesc::mask`] holds,
//! under the plate, how much of each pixel's backdrop is glass. The game blurs its own frame there
//! by the [`Command::Ready`] frame's `blur`, then draws the plate over it:
//! `plate + (1 - plate.alpha) * mix(game, blurred game, mask)`.
//!
//! Provisional until M0.9's runs on a real Windows PC: [`SurfaceMemory::DxgiShared`],
//! [`Command::Fences`] and the Direct3D 9, OpenGL and Vulkan paths on Windows. Provisional until
//! M6.9: [`InputReport`].

use std::io::{Read, Write};

use crate::{Error, Result, protocol::read_exact_or_eof};

/// The surface protocol version, sent in [`Hello`].
pub const SURFACE_PROTOCOL_VERSION: u32 = 2;
/// Every frame's length in bytes.
pub const FRAME_LEN: usize = 64;
/// How many slots the plate renders into in turn.
pub const SLOT_COUNT: usize = 3;
/// The most UTF-8 bytes one [`TextChunk`] holds.
pub const TEXT_CAPACITY: usize = 56;
/// The `VkFormat` of the Linux slots: `VK_FORMAT_R8G8B8A8_UNORM`.
pub const VULKAN_SLOT_FORMAT: i32 = 37;
/// The `VkImageUsageFlags` of the Linux slots: color attachment, sampled and transfer source.
pub const VULKAN_SLOT_USAGE: u32 = 0x10 | 0x04 | 0x01;

/// The macOS bootstrap service name through which the plate `plate_pid` hands out its
/// IOSurfaces.
pub fn plate_service_name(plate_pid: u32) -> String {
    format!("dev.codehud.plate.{plate_pid}")
}

const TAG_HELLO: u32 = 1;
const TAG_RESIZED: u32 = 2;
const TAG_RELEASED: u32 = 3;
const TAG_STATS: u32 = 4;
const TAG_SURFACE: u32 = 10;
const TAG_FENCES: u32 = 11;
const TAG_READY: u32 = 12;
const TAG_VISIBLE: u32 = 13;
const TAG_INPUT_CAPTURE: u32 = 14;
const TAG_PLACE: u32 = 15;
const TAG_DETACH: u32 = 16;
const TAG_INPUT_KEY: u32 = 20;
const TAG_INPUT_TEXT: u32 = 21;
const TAG_INPUT_POINTER: u32 = 22;
const TAG_INPUT_PAD: u32 = 23;

/// Declares a `u32` code enum that keeps codes it does not know.
macro_rules! code_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $( $(#[$variant_meta:meta])* $variant:ident = $code:literal, )+
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum $name {
            $( $(#[$variant_meta])* $variant, )+
            /// A code this version does not know, kept as sent.
            Unknown(u32),
        }

        impl $name {
            /// The code on the wire.
            pub fn code(self) -> u32 {
                match self {
                    $( Self::$variant => $code, )+
                    Self::Unknown(code) => code,
                }
            }

            /// The value for a code on the wire.
            pub fn from_code(code: u32) -> Self {
                match code {
                    $( $code => Self::$variant, )+
                    other => Self::Unknown(other),
                }
            }
        }
    };
}

/// Declares a set of `u32` bit flags that keeps bits it does not know.
macro_rules! bit_set {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            $( $(#[$flag_meta:meta])* const $flag:ident = $bit:literal; )+
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
        pub struct $name(u32);

        impl $name {
            $( $(#[$flag_meta])* pub const $flag: Self = Self($bit); )+

            /// The set from its bits on the wire.
            pub const fn from_bits(bits: u32) -> Self {
                Self(bits)
            }

            /// The bits on the wire.
            pub const fn bits(self) -> u32 {
                self.0
            }

            /// Whether every flag of `other` is set.
            pub const fn contains(self, other: Self) -> bool {
                self.0 & other.0 == other.0
            }
        }

        impl ::core::ops::BitOr for $name {
            type Output = Self;

            fn bitor(self, other: Self) -> Self {
                Self(self.0 | other.0)
            }
        }
    };
}

code_enum! {
    /// The graphics API a game presents with.
    pub enum GraphicsApi {
        /// Direct3D 9.
        Direct3D9 = 9,
        /// Direct3D 9Ex.
        Direct3D9Ex = 90,
        /// Direct3D 10.
        Direct3D10 = 10,
        /// Direct3D 11.
        Direct3D11 = 11,
        /// Direct3D 12.
        Direct3D12 = 12,
        /// Desktop OpenGL.
        OpenGl = 100,
        /// OpenGL ES.
        OpenGlEs = 101,
        /// Vulkan.
        Vulkan = 200,
        /// Metal.
        Metal = 300,
    }
}

code_enum! {
    /// The pixel format of the plate's slots. Colors are premultiplied by alpha and
    /// sRGB-encoded.
    pub enum SlotFormat {
        /// 8-bit RGBA, as on Windows and Linux.
        Rgba8Unorm = 1,
        /// 8-bit BGRA, as IOSurface on macOS.
        Bgra8Unorm = 2,
    }
}

bit_set! {
    /// The ways the in-game component can import the plate's slots.
    pub struct ImportCaps {
        /// Windows shared NT handles to Direct3D textures.
        const DXGI_SHARED = 1;
        /// Linux Vulkan opaque fds (Vulkan, or OpenGL with `GL_EXT_memory_object_fd`).
        const OPAQUE_FD = 2;
        /// Linux shared memory copied into the game's own texture.
        const MEMFD = 4;
        /// macOS IOSurfaces.
        const IOSURFACE = 8;
    }
}

bit_set! {
    /// Modifier keys held during a key report.
    pub struct Modifiers {
        /// Shift.
        const SHIFT = 1;
        /// Control.
        const CONTROL = 2;
        /// Alt or Option.
        const ALT = 4;
        /// Windows or Command.
        const META = 8;
    }
}

/// A size in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Size {
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
}

/// A rectangle in the game's back buffer, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rect {
    /// The left edge.
    pub x: i32,
    /// The top edge.
    pub y: i32,
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
}

/// The game's back buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct BackBuffer {
    /// Its size.
    pub size: Size,
    /// Its format in the API's own codes: `DXGI_FORMAT`, `D3DFORMAT`, `VkFormat`,
    /// `MTLPixelFormat` or a GL internal format.
    pub format: u32,
}

/// The GPU a game renders on, so the plate renders on the same one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum GpuId {
    /// Not known, as on macOS.
    #[default]
    Unknown,
    /// A Windows adapter LUID.
    Luid {
        /// `LowPart`.
        low: u32,
        /// `HighPart`.
        high: i32,
    },
    /// A Vulkan `deviceUUID` or OpenGL `GL_DEVICE_UUID_EXT`.
    Uuid([u8; 16]),
}

/// The first report from a game: what it presents with and what it can import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Hello {
    /// The surface protocol version the component speaks.
    pub version: u32,
    /// The game's process.
    pub pid: u32,
    /// The graphics API the game presents with.
    pub api: GraphicsApi,
    /// The game's back buffer.
    pub back_buffer: BackBuffer,
    /// The game window's client area on the display; zero when unknown. The HUD's size follows
    /// the display, not the game's render size.
    pub window: Size,
    /// The GPU the game renders on.
    pub gpu: GpuId,
    /// The ways it can import the plate's slots.
    pub caps: ImportCaps,
}

/// Frame counts and timings from inside the game, for diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Stats {
    /// Frames presented.
    pub frames: u32,
    /// Frames presented while the HUD was visible.
    pub shown: u32,
    /// Frames the HUD was drawn into.
    pub drawn: u32,
    /// Median present interval, in microseconds.
    pub interval_p50_us: u32,
    /// 95th percentile present interval, in microseconds.
    pub interval_p95_us: u32,
    /// 99th percentile present interval, in microseconds.
    pub interval_p99_us: u32,
    /// Mean time spent in the present hook, in microseconds.
    pub hook_mean_us: u32,
    /// 95th percentile time spent in the present hook, in microseconds.
    pub hook_p95_us: u32,
    /// Inputs held back from the game.
    pub blocked_inputs: u32,
}

/// Up to [`TEXT_CAPACITY`] bytes of typed text.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TextChunk(String);

impl TextChunk {
    /// The chunk for `text`; none when it is longer than [`TEXT_CAPACITY`] bytes.
    pub fn new(text: &str) -> Option<Self> {
        (text.len() <= TEXT_CAPACITY).then(|| Self(text.to_owned()))
    }

    /// Splits `text` into chunks at character boundaries.
    pub fn split(text: &str) -> Vec<Self> {
        let mut chunks = Vec::new();
        let mut current = String::new();
        for character in text.chars() {
            if current.len() + character.len_utf8() > TEXT_CAPACITY {
                chunks.push(Self(std::mem::take(&mut current)));
            }
            current.push(character);
        }
        if !current.is_empty() {
            chunks.push(Self(current));
        }
        chunks
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Input the game would have received while the HUD held it, passed on to the app.
/// Provisional until M6.9.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum InputReport {
    /// A key went down or up.
    Key {
        /// The system's key code: a Windows virtual key, a Linux evdev code or a macOS key code.
        code: u32,
        /// The hardware scan code, when known.
        scan: u32,
        /// Whether it went down.
        down: bool,
        /// The modifiers held.
        modifiers: Modifiers,
    },
    /// Typed text, after the input method.
    Text(TextChunk),
    /// The pointer moved, a button changed or the wheel turned, in window pixels.
    Pointer {
        /// The left position.
        x: i32,
        /// The top position.
        y: i32,
        /// The buttons held, one bit each from the primary button.
        buttons: u32,
        /// Horizontal wheel movement.
        wheel_x: i32,
        /// Vertical wheel movement.
        wheel_y: i32,
    },
    /// A controller's state, in XInput's layout.
    Pad {
        /// The buttons held, as XInput's `wButtons`.
        buttons: u32,
        /// The left stick's horizontal position.
        left_x: i16,
        /// The left stick's vertical position.
        left_y: i16,
        /// The right stick's horizontal position.
        right_x: i16,
        /// The right stick's vertical position.
        right_y: i16,
        /// The left trigger.
        left_trigger: u16,
        /// The right trigger.
        right_trigger: u16,
    },
}

/// A message from the game to the app.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Report {
    /// The game presented its first frame through the component.
    Hello(Hello),
    /// The back buffer or the window changed size or format.
    Resized {
        /// The back buffer now.
        back_buffer: BackBuffer,
        /// The window's client area now.
        window: Size,
    },
    /// The game's GPU finished reading this frame and every older one.
    Released {
        /// The frame.
        frame: u64,
    },
    /// Counts and timings.
    Stats(Stats),
    /// Input held back from the game.
    Input(InputReport),
}

/// How the plate's slots are shared, per system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SurfaceMemory {
    /// Windows: shared NT handles to the three slot textures, already duplicated into the game
    /// process. Provisional until M0.9.
    DxgiShared {
        /// The handles, in slot order.
        textures: [u64; SLOT_COUNT],
        /// Each slot's allocation size, which OpenGL and Vulkan need to import it.
        slot_bytes: u64,
    },
    /// Linux: three Vulkan opaque fds beside this frame, in slot order. The importer creates its
    /// images exactly as the plate did: 2D, [`VULKAN_SLOT_FORMAT`], the slot's
    /// [`SurfaceDesc::slot_size`], one mip level and layer, optimal tiling, [`VULKAN_SLOT_USAGE`],
    /// exclusive sharing and a dedicated allocation. The plate hands each slot over in
    /// `VK_IMAGE_LAYOUT_GENERAL`, released to `VK_QUEUE_FAMILY_EXTERNAL`.
    OpaqueFd {
        /// Each slot's allocation size.
        slot_bytes: u64,
    },
    /// Linux: one memfd beside this frame, holding the three slots back to back, tightly packed.
    MemFd {
        /// Each slot's size: its [`SurfaceDesc::slot_size`] width times height times 4.
        slot_bytes: u64,
    },
    /// macOS: three IOSurfaces, whose Mach ports the plate's bootstrap service hands out.
    IoSurface,
}

/// The plate's slots, sent whenever they are created or recreated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SurfaceDesc {
    /// The process that renders the slots; on macOS its pid names the bootstrap service.
    pub plate_pid: u32,
    /// The plate's size: the slot's top rows.
    pub size: Size,
    /// The slots' pixel format.
    pub format: SlotFormat,
    /// Counts up each time the slots are recreated, so stale frames are not drawn.
    pub generation: u32,
    /// Whether each slot holds the glass mask under the plate: as many rows again, giving in
    /// every channel how much of the backdrop is glass, 0 to 1.
    pub mask: bool,
    /// How the slots are shared.
    pub memory: SurfaceMemory,
}

impl SurfaceDesc {
    /// Each slot texture's size: the plate's, twice as tall with the mask under it.
    pub fn slot_size(&self) -> Size {
        slot_size(self.size, self.mask)
    }
}

/// The size of a slot texture for a plate of `plate`, twice as tall with the mask under it.
pub fn slot_size(plate: Size, mask: bool) -> Size {
    Size {
        width: plate.width,
        height: plate.height * if mask { 2 } else { 1 },
    }
}

/// A message from the app to the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Command {
    /// Use these slots from now on.
    Surface(SurfaceDesc),
    /// Windows Direct3D 11 and 12: the plate's ready and release fences, as shared NT handles
    /// duplicated into the game process. Provisional until M0.9.
    Fences {
        /// Signaled by the plate when a frame is ready.
        ready: u64,
        /// Signaled by the game when it finished reading a frame.
        release: u64,
    },
    /// The plate's GPU finished this frame.
    Ready {
        /// The frame; its slot is `frame % SLOT_COUNT`.
        frame: u64,
        /// The standard deviation of the blur behind its glass, as CSS `blur()` takes it, in
        /// slot px; 0 when nothing in the frame is glass, so the game blurs nothing.
        blur: u32,
    },
    /// Draw the HUD or stop drawing it. Input still reaches the game.
    Visible(bool),
    /// Hold the game's input and pass it to the app, or give it back.
    InputCapture(bool),
    /// Where to draw the HUD in the back buffer.
    Place(Rect),
    /// Stop drawing, give input back and leave the game where that is safe.
    Detach,
}

struct Writer {
    buf: [u8; FRAME_LEN],
    pos: usize,
}

impl Writer {
    fn new(tag: u32) -> Self {
        let mut writer = Self {
            buf: [0; FRAME_LEN],
            pos: 0,
        };
        writer.u32(tag);
        writer
    }

    fn bytes(&mut self, value: &[u8]) -> &mut Self {
        self.buf[self.pos..self.pos + value.len()].copy_from_slice(value);
        self.pos += value.len();
        self
    }

    fn u32(&mut self, value: u32) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn i32(&mut self, value: i32) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn u64(&mut self, value: u64) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn i16(&mut self, value: i16) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn u16(&mut self, value: u16) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn bool(&mut self, value: bool) -> &mut Self {
        self.u32(u32::from(value))
    }

    fn size(&mut self, size: Size) -> &mut Self {
        self.u32(size.width).u32(size.height)
    }

    fn back_buffer(&mut self, back_buffer: BackBuffer) -> &mut Self {
        self.size(back_buffer.size).u32(back_buffer.format)
    }
}

struct Reader<'a> {
    buf: &'a [u8; FRAME_LEN],
    pos: usize,
}

impl Reader<'_> {
    fn array<const N: usize>(&mut self) -> [u8; N] {
        let mut bytes = [0; N];
        bytes.copy_from_slice(&self.buf[self.pos..self.pos + N]);
        self.pos += N;
        bytes
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.array())
    }

    fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.array())
    }

    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.array())
    }

    fn i16(&mut self) -> i16 {
        i16::from_le_bytes(self.array())
    }

    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.array())
    }

    fn bool(&mut self) -> bool {
        self.u32() != 0
    }

    fn size(&mut self) -> Size {
        Size {
            width: self.u32(),
            height: self.u32(),
        }
    }

    fn back_buffer(&mut self) -> BackBuffer {
        BackBuffer {
            size: self.size(),
            format: self.u32(),
        }
    }
}

const GPU_UNKNOWN: u32 = 0;
const GPU_LUID: u32 = 1;
const GPU_UUID: u32 = 2;

const MEMORY_DXGI_SHARED: u32 = 1;
const MEMORY_OPAQUE_FD: u32 = 2;
const MEMORY_MEMFD: u32 = 3;
const MEMORY_IOSURFACE: u32 = 4;

fn invalid(reason: &'static str) -> Error {
    Error::InvalidSurfaceFrame { reason }
}

impl Report {
    /// Encodes the report as one frame.
    pub fn encode(&self) -> [u8; FRAME_LEN] {
        match self {
            Self::Hello(hello) => {
                let mut w = Writer::new(TAG_HELLO);
                w.u32(hello.version).u32(hello.pid).u32(hello.api.code());
                w.back_buffer(hello.back_buffer).size(hello.window);
                w.u32(hello.caps.bits());
                match hello.gpu {
                    GpuId::Unknown => w.u32(GPU_UNKNOWN),
                    GpuId::Luid { low, high } => w.u32(GPU_LUID).u32(low).i32(high),
                    GpuId::Uuid(uuid) => w.u32(GPU_UUID).bytes(&uuid),
                };
                w.buf
            }
            Self::Resized {
                back_buffer,
                window,
            } => {
                let mut w = Writer::new(TAG_RESIZED);
                w.back_buffer(*back_buffer).size(*window);
                w.buf
            }
            Self::Released { frame } => {
                let mut w = Writer::new(TAG_RELEASED);
                w.u64(*frame);
                w.buf
            }
            Self::Stats(stats) => {
                let mut w = Writer::new(TAG_STATS);
                w.u32(stats.frames).u32(stats.shown).u32(stats.drawn);
                w.u32(stats.interval_p50_us).u32(stats.interval_p95_us);
                w.u32(stats.interval_p99_us).u32(stats.hook_mean_us);
                w.u32(stats.hook_p95_us).u32(stats.blocked_inputs);
                w.buf
            }
            Self::Input(input) => encode_input(input),
        }
    }

    /// Decodes a frame from the game.
    ///
    /// # Errors
    /// Returns [`Error::InvalidSurfaceFrame`] for an unknown tag or a field that cannot be
    /// read.
    pub fn decode(buf: &[u8; FRAME_LEN]) -> Result<Self> {
        let mut r = Reader { buf, pos: 0 };
        Ok(match r.u32() {
            TAG_HELLO => {
                let version = r.u32();
                let pid = r.u32();
                let api = GraphicsApi::from_code(r.u32());
                let back_buffer = r.back_buffer();
                let window = r.size();
                let caps = ImportCaps::from_bits(r.u32());
                let gpu = match r.u32() {
                    GPU_UNKNOWN => GpuId::Unknown,
                    GPU_LUID => GpuId::Luid {
                        low: r.u32(),
                        high: r.i32(),
                    },
                    GPU_UUID => GpuId::Uuid(r.array()),
                    _ => return Err(invalid("unknown GPU id kind")),
                };
                Self::Hello(Hello {
                    version,
                    pid,
                    api,
                    back_buffer,
                    window,
                    gpu,
                    caps,
                })
            }
            TAG_RESIZED => Self::Resized {
                back_buffer: r.back_buffer(),
                window: r.size(),
            },
            TAG_RELEASED => Self::Released { frame: r.u64() },
            TAG_STATS => Self::Stats(Stats {
                frames: r.u32(),
                shown: r.u32(),
                drawn: r.u32(),
                interval_p50_us: r.u32(),
                interval_p95_us: r.u32(),
                interval_p99_us: r.u32(),
                hook_mean_us: r.u32(),
                hook_p95_us: r.u32(),
                blocked_inputs: r.u32(),
            }),
            TAG_INPUT_KEY => Self::Input(InputReport::Key {
                code: r.u32(),
                scan: r.u32(),
                down: r.bool(),
                modifiers: Modifiers::from_bits(r.u32()),
            }),
            TAG_INPUT_TEXT => {
                let len = usize::try_from(r.u32()).unwrap_or(usize::MAX);
                if len > TEXT_CAPACITY {
                    return Err(invalid("text longer than a chunk"));
                }
                let bytes: [u8; TEXT_CAPACITY] = r.array();
                let text =
                    std::str::from_utf8(&bytes[..len]).map_err(|_| invalid("text is not UTF-8"))?;
                Self::Input(InputReport::Text(TextChunk(text.to_owned())))
            }
            TAG_INPUT_POINTER => Self::Input(InputReport::Pointer {
                x: r.i32(),
                y: r.i32(),
                buttons: r.u32(),
                wheel_x: r.i32(),
                wheel_y: r.i32(),
            }),
            TAG_INPUT_PAD => Self::Input(InputReport::Pad {
                buttons: r.u32(),
                left_x: r.i16(),
                left_y: r.i16(),
                right_x: r.i16(),
                right_y: r.i16(),
                left_trigger: r.u16(),
                right_trigger: r.u16(),
            }),
            _ => return Err(invalid("unknown report tag")),
        })
    }

    /// Reads the next report; `None` when the game closed the stream between frames.
    ///
    /// # Errors
    /// Returns [`Error::Io`] when reading fails or the stream ends inside a frame, and the errors
    /// of [`Report::decode`].
    pub fn read_from<R: Read + ?Sized>(reader: &mut R) -> Result<Option<Self>> {
        read_raw(reader)?.map(|buf| Self::decode(&buf)).transpose()
    }

    /// Writes the report as one frame.
    ///
    /// # Errors
    /// Returns [`Error::Io`] when writing fails.
    pub fn write_to<W: Write + ?Sized>(&self, writer: &mut W) -> Result<()> {
        Ok(writer.write_all(&self.encode())?)
    }
}

fn encode_input(input: &InputReport) -> [u8; FRAME_LEN] {
    match input {
        InputReport::Key {
            code,
            scan,
            down,
            modifiers,
        } => {
            let mut w = Writer::new(TAG_INPUT_KEY);
            w.u32(*code).u32(*scan).bool(*down).u32(modifiers.bits());
            w.buf
        }
        InputReport::Text(chunk) => {
            let mut w = Writer::new(TAG_INPUT_TEXT);
            let bytes = chunk.as_str().as_bytes();
            w.u32(u32::try_from(bytes.len()).unwrap_or(u32::MAX))
                .bytes(bytes);
            w.buf
        }
        InputReport::Pointer {
            x,
            y,
            buttons,
            wheel_x,
            wheel_y,
        } => {
            let mut w = Writer::new(TAG_INPUT_POINTER);
            w.i32(*x).i32(*y).u32(*buttons).i32(*wheel_x).i32(*wheel_y);
            w.buf
        }
        InputReport::Pad {
            buttons,
            left_x,
            left_y,
            right_x,
            right_y,
            left_trigger,
            right_trigger,
        } => {
            let mut w = Writer::new(TAG_INPUT_PAD);
            w.u32(*buttons)
                .i16(*left_x)
                .i16(*left_y)
                .i16(*right_x)
                .i16(*right_y);
            w.u16(*left_trigger).u16(*right_trigger);
            w.buf
        }
    }
}

impl Command {
    /// Encodes the command as one frame.
    pub fn encode(&self) -> [u8; FRAME_LEN] {
        match self {
            Self::Surface(desc) => {
                let mut w = Writer::new(TAG_SURFACE);
                w.u32(desc.plate_pid)
                    .size(desc.size)
                    .u32(desc.format.code());
                w.u32(desc.generation).bool(desc.mask);
                match desc.memory {
                    SurfaceMemory::DxgiShared {
                        textures,
                        slot_bytes,
                    } => {
                        w.u32(MEMORY_DXGI_SHARED);
                        for texture in textures {
                            w.u64(texture);
                        }
                        w.u64(slot_bytes)
                    }
                    SurfaceMemory::OpaqueFd { slot_bytes } => {
                        w.u32(MEMORY_OPAQUE_FD).u64(slot_bytes)
                    }
                    SurfaceMemory::MemFd { slot_bytes } => w.u32(MEMORY_MEMFD).u64(slot_bytes),
                    SurfaceMemory::IoSurface => w.u32(MEMORY_IOSURFACE),
                };
                w.buf
            }
            Self::Fences { ready, release } => {
                let mut w = Writer::new(TAG_FENCES);
                w.u64(*ready).u64(*release);
                w.buf
            }
            Self::Ready { frame, blur } => {
                let mut w = Writer::new(TAG_READY);
                w.u64(*frame).u32(*blur);
                w.buf
            }
            Self::Visible(visible) => {
                let mut w = Writer::new(TAG_VISIBLE);
                w.bool(*visible);
                w.buf
            }
            Self::InputCapture(captured) => {
                let mut w = Writer::new(TAG_INPUT_CAPTURE);
                w.bool(*captured);
                w.buf
            }
            Self::Place(rect) => {
                let mut w = Writer::new(TAG_PLACE);
                w.i32(rect.x).i32(rect.y).u32(rect.width).u32(rect.height);
                w.buf
            }
            Self::Detach => Writer::new(TAG_DETACH).buf,
        }
    }

    /// Decodes a frame from the app.
    ///
    /// # Errors
    /// Returns [`Error::InvalidSurfaceFrame`] for an unknown tag or memory kind.
    pub fn decode(buf: &[u8; FRAME_LEN]) -> Result<Self> {
        let mut r = Reader { buf, pos: 0 };
        Ok(match r.u32() {
            TAG_SURFACE => {
                let plate_pid = r.u32();
                let size = r.size();
                let format = SlotFormat::from_code(r.u32());
                let generation = r.u32();
                let mask = r.bool();
                let memory = match r.u32() {
                    MEMORY_DXGI_SHARED => SurfaceMemory::DxgiShared {
                        textures: [r.u64(), r.u64(), r.u64()],
                        slot_bytes: r.u64(),
                    },
                    MEMORY_OPAQUE_FD => SurfaceMemory::OpaqueFd {
                        slot_bytes: r.u64(),
                    },
                    MEMORY_MEMFD => SurfaceMemory::MemFd {
                        slot_bytes: r.u64(),
                    },
                    MEMORY_IOSURFACE => SurfaceMemory::IoSurface,
                    _ => return Err(invalid("unknown surface memory kind")),
                };
                Self::Surface(SurfaceDesc {
                    plate_pid,
                    size,
                    format,
                    generation,
                    mask,
                    memory,
                })
            }
            TAG_FENCES => Self::Fences {
                ready: r.u64(),
                release: r.u64(),
            },
            TAG_READY => Self::Ready {
                frame: r.u64(),
                blur: r.u32(),
            },
            TAG_VISIBLE => Self::Visible(r.bool()),
            TAG_INPUT_CAPTURE => Self::InputCapture(r.bool()),
            TAG_PLACE => Self::Place(Rect {
                x: r.i32(),
                y: r.i32(),
                width: r.u32(),
                height: r.u32(),
            }),
            TAG_DETACH => Self::Detach,
            _ => return Err(invalid("unknown command tag")),
        })
    }

    /// Reads the next command; `None` when the app closed the stream between frames.
    ///
    /// # Errors
    /// Returns [`Error::Io`] when reading fails or the stream ends inside a frame, and the errors
    /// of [`Command::decode`].
    pub fn read_from<R: Read + ?Sized>(reader: &mut R) -> Result<Option<Self>> {
        read_raw(reader)?.map(|buf| Self::decode(&buf)).transpose()
    }

    /// Writes the command as one frame.
    ///
    /// # Errors
    /// Returns [`Error::Io`] when writing fails.
    pub fn write_to<W: Write + ?Sized>(&self, writer: &mut W) -> Result<()> {
        Ok(writer.write_all(&self.encode())?)
    }
}

fn read_raw<R: Read + ?Sized>(reader: &mut R) -> Result<Option<[u8; FRAME_LEN]>> {
    let mut buf = [0; FRAME_LEN];
    Ok(read_exact_or_eof(reader, &mut buf)?.then_some(buf))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn every_report() -> Vec<Report> {
        let mut uuid = [0; 16];
        uuid[0] = 0xab;
        uuid[15] = 0xff;
        let back_buffer = BackBuffer {
            size: Size {
                width: 3456,
                height: 2234,
            },
            format: 80,
        };
        vec![
            Report::Hello(Hello {
                version: SURFACE_PROTOCOL_VERSION,
                pid: 4321,
                api: GraphicsApi::Vulkan,
                back_buffer,
                window: Size {
                    width: 1728,
                    height: 1117,
                },
                gpu: GpuId::Uuid(uuid),
                caps: ImportCaps::OPAQUE_FD | ImportCaps::MEMFD,
            }),
            Report::Hello(Hello {
                version: SURFACE_PROTOCOL_VERSION,
                pid: 1,
                api: GraphicsApi::Direct3D12,
                back_buffer,
                window: Size::default(),
                gpu: GpuId::Luid {
                    low: 0x1234,
                    high: -2,
                },
                caps: ImportCaps::DXGI_SHARED,
            }),
            Report::Hello(Hello {
                version: SURFACE_PROTOCOL_VERSION,
                pid: 2,
                api: GraphicsApi::Unknown(777),
                back_buffer,
                window: Size::default(),
                gpu: GpuId::Unknown,
                caps: ImportCaps::from_bits(0x8000_0008),
            }),
            Report::Resized {
                back_buffer,
                window: Size {
                    width: 800,
                    height: 600,
                },
            },
            Report::Released {
                frame: u64::MAX - 1,
            },
            Report::Stats(Stats {
                frames: 1,
                shown: 2,
                drawn: 3,
                interval_p50_us: 4,
                interval_p95_us: 5,
                interval_p99_us: 6,
                hook_mean_us: 7,
                hook_p95_us: 8,
                blocked_inputs: 9,
            }),
            Report::Input(InputReport::Key {
                code: 0x41,
                scan: 0x1e,
                down: true,
                modifiers: Modifiers::SHIFT | Modifiers::META,
            }),
            Report::Input(InputReport::Text(
                TextChunk::new("سلام, hi").expect("fits a chunk"),
            )),
            Report::Input(InputReport::Pointer {
                x: -5,
                y: 10,
                buttons: 0b101,
                wheel_x: 0,
                wheel_y: -120,
            }),
            Report::Input(InputReport::Pad {
                buttons: 0x4000,
                left_x: i16::MIN,
                left_y: i16::MAX,
                right_x: -1,
                right_y: 1,
                left_trigger: 0,
                right_trigger: 255,
            }),
        ]
    }

    fn every_command() -> Vec<Command> {
        let size = Size {
            width: 408,
            height: 408,
        };
        let desc = |format, memory| {
            Command::Surface(SurfaceDesc {
                plate_pid: 99,
                size,
                format,
                generation: 3,
                mask: format == SlotFormat::Rgba8Unorm,
                memory,
            })
        };
        vec![
            desc(
                SlotFormat::Rgba8Unorm,
                SurfaceMemory::DxgiShared {
                    textures: [0x10, 0x20, u64::MAX],
                    slot_bytes: 1 << 20,
                },
            ),
            desc(
                SlotFormat::Rgba8Unorm,
                SurfaceMemory::OpaqueFd {
                    slot_bytes: 700_000,
                },
            ),
            desc(
                SlotFormat::Rgba8Unorm,
                SurfaceMemory::MemFd {
                    slot_bytes: 665_856,
                },
            ),
            desc(SlotFormat::Bgra8Unorm, SurfaceMemory::IoSurface),
            desc(SlotFormat::Unknown(9), SurfaceMemory::IoSurface),
            Command::Fences {
                ready: 0x44,
                release: 0x48,
            },
            Command::Ready {
                frame: 41,
                blur: 32,
            },
            Command::Ready { frame: 42, blur: 0 },
            Command::Visible(true),
            Command::Visible(false),
            Command::InputCapture(true),
            Command::Place(Rect {
                x: -24,
                y: 24,
                width: 408,
                height: 408,
            }),
            Command::Detach,
        ]
    }

    #[test]
    fn test_report_every_variant_round_trips() {
        for report in every_report() {
            assert_eq!(Report::decode(&report.encode()).expect("decodes"), report);
        }
    }

    #[test]
    fn test_command_every_variant_round_trips() {
        for command in every_command() {
            assert_eq!(
                Command::decode(&command.encode()).expect("decodes"),
                command
            );
        }
    }

    #[test]
    fn test_reports_and_commands_round_trip_through_a_stream() {
        let mut stream = Vec::new();
        for report in every_report() {
            report.write_to(&mut stream).expect("writes");
        }
        for command in every_command() {
            command.write_to(&mut stream).expect("writes");
        }
        assert_eq!(stream.len() % FRAME_LEN, 0);

        let mut reader = Cursor::new(stream);
        for report in every_report() {
            assert_eq!(Report::read_from(&mut reader).expect("reads"), Some(report));
        }
        for command in every_command() {
            assert_eq!(
                Command::read_from(&mut reader).expect("reads"),
                Some(command)
            );
        }
        assert_eq!(Command::read_from(&mut reader).expect("clean end"), None);
    }

    #[test]
    fn test_frame_layout_is_little_endian_tag_then_fields() {
        let frame = Command::Ready {
            frame: 0x0102,
            blur: 32,
        }
        .encode();

        assert_eq!(&frame[..4], &TAG_READY.to_le_bytes());
        assert_eq!(&frame[4..12], &0x0102u64.to_le_bytes());
        assert_eq!(&frame[12..16], &32u32.to_le_bytes());
        assert!(frame[16..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn test_slot_size_doubles_the_height_with_the_mask() {
        let mut desc = SurfaceDesc {
            plate_pid: 1,
            size: Size {
                width: 320,
                height: 192,
            },
            format: SlotFormat::Rgba8Unorm,
            generation: 1,
            mask: false,
            memory: SurfaceMemory::IoSurface,
        };
        assert_eq!(desc.slot_size(), desc.size);

        desc.mask = true;

        assert_eq!(
            desc.slot_size(),
            Size {
                width: 320,
                height: 384
            }
        );
    }

    #[test]
    fn test_unknown_tags_are_refused() {
        let mut frame = [0; FRAME_LEN];
        frame[..4].copy_from_slice(&999u32.to_le_bytes());

        assert!(matches!(
            Report::decode(&frame),
            Err(Error::InvalidSurfaceFrame { .. })
        ));
        assert!(matches!(
            Command::decode(&frame),
            Err(Error::InvalidSurfaceFrame { .. })
        ));
        assert!(Report::decode(&Command::Detach.encode()).is_err());
    }

    #[test]
    fn test_unknown_memory_kind_is_refused() {
        let mut frame = every_command()[3].encode();
        frame[28..32].copy_from_slice(&77u32.to_le_bytes());

        assert!(matches!(
            Command::decode(&frame),
            Err(Error::InvalidSurfaceFrame { .. })
        ));
    }

    #[test]
    fn test_text_frame_with_bad_length_or_bytes_is_refused() {
        let chunk = TextChunk::new("abc").expect("fits");
        let mut too_long = Report::Input(InputReport::Text(chunk.clone())).encode();
        too_long[4..8].copy_from_slice(&57u32.to_le_bytes());
        let mut not_utf8 = Report::Input(InputReport::Text(chunk)).encode();
        not_utf8[8] = 0xff;

        assert!(Report::decode(&too_long).is_err());
        assert!(Report::decode(&not_utf8).is_err());
    }

    #[test]
    fn test_text_chunk_split_keeps_characters_whole() {
        let text = "سلام دنیا ".repeat(12);

        let chunks = TextChunk::split(&text);

        assert!(chunks.len() > 1);
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.as_str().len() <= TEXT_CAPACITY)
        );
        let joined: String = chunks.iter().map(TextChunk::as_str).collect();
        assert_eq!(joined, text);
        assert!(TextChunk::split("").is_empty());
    }

    #[test]
    fn test_text_chunk_new_refuses_text_over_capacity() {
        assert!(TextChunk::new(&"a".repeat(TEXT_CAPACITY)).is_some());
        assert!(TextChunk::new(&"a".repeat(TEXT_CAPACITY + 1)).is_none());
    }

    #[test]
    fn test_read_from_stream_ending_inside_a_frame_is_an_error() {
        let frame = Command::Detach.encode();

        let result = Command::read_from(&mut Cursor::new(frame[..10].to_vec()));

        assert!(matches!(result, Err(Error::Io(_))));
    }
}
