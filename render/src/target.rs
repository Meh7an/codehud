use std::sync::mpsc;

use crate::{Error, Result, gpu::Gpu};

/// The format every scene is drawn in before it reaches its target: 8-bit, sRGB-encoded values
/// in a linear texture, so blending stays in sRGB as browsers do.
pub(crate) const FRAME_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// What one frame did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FrameStatus {
    /// The frame was drawn and presented.
    Drawn,
    /// The window is not visible; it draws once it is.
    Occluded,
    /// The surface was out of date and is configured again; the next frame can draw.
    Outdated,
    /// No drawable came in time.
    TimedOut,
}

/// A window's surface: Bgra8Unorm (or another non-sRGB format) with an alpha mode the system
/// compositor blends, given premultiplied colors (M0.4: Metal offers no pre-multiplied mode).
pub struct WindowTarget {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    report: String,
}

impl WindowTarget {
    /// Configures `surface` at `width` by `height` physical px.
    ///
    /// # Errors
    /// Fails when the surface offers no non-sRGB format or no compositing alpha mode.
    pub fn new(
        gpu: &Gpu,
        surface: wgpu::Surface<'static>,
        width: u32,
        height: u32,
    ) -> Result<Self> {
        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|format| *format == wgpu::TextureFormat::Bgra8Unorm)
            .or_else(|| {
                caps.formats
                    .iter()
                    .copied()
                    .find(|format| !format.is_srgb())
            })
            .ok_or(Error::Surface("format"))?;
        let alpha_mode = [
            wgpu::CompositeAlphaMode::PostMultiplied,
            wgpu::CompositeAlphaMode::PreMultiplied,
        ]
        .into_iter()
        .find(|mode| caps.alpha_modes.contains(mode))
        .ok_or(Error::Surface("alpha mode"))?;
        let srgb = caps.format_capabilities.iter().any(|entry| {
            entry.format == format && entry.color_spaces.contains(wgpu::SurfaceColorSpaces::SRGB)
        });
        let color_space = if srgb {
            wgpu::SurfaceColorSpace::Srgb
        } else {
            wgpu::SurfaceColorSpace::Auto
        };
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space,
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
        };
        surface.configure(&gpu.device, &config);
        let report = format!(
            "adapter {}; {format:?}, {alpha_mode:?}, {color_space:?}, Fifo",
            gpu.describe()
        );
        Ok(Self {
            surface,
            config,
            report,
        })
    }

    /// The adapter and surface setup chosen, for logs.
    #[must_use]
    pub fn report(&self) -> &str {
        &self.report
    }

    /// The surface's size in physical px.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Fits the surface to the window's new size in physical px.
    pub fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) {
        let size = (width.max(1), height.max(1));
        if size != self.size() {
            self.config.width = size.0;
            self.config.height = size.1;
            self.surface.configure(&gpu.device, &self.config);
        }
    }

    pub(crate) fn format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    /// The next drawable, or why there is none.
    pub(crate) fn acquire(
        &mut self,
        gpu: &Gpu,
    ) -> Result<std::result::Result<wgpu::SurfaceTexture, FrameStatus>> {
        Ok(match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => Ok(texture),
            wgpu::CurrentSurfaceTexture::Timeout => Err(FrameStatus::TimedOut),
            wgpu::CurrentSurfaceTexture::Occluded => Err(FrameStatus::Occluded),
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&gpu.device, &self.config);
                Err(FrameStatus::Outdated)
            }
            wgpu::CurrentSurfaceTexture::Validation => return Err(Error::Validation),
        })
    }
}

/// An offscreen texture to draw into and read back: golden images, and slots laid out as the
/// shared ones, glass mask included, for tests.
pub struct OffscreenTarget {
    texture: wgpu::Texture,
    width: u32,
    height: u32,
    mask: bool,
}

impl OffscreenTarget {
    /// A transparent target of `width` by `height` physical px.
    #[must_use]
    pub fn new(gpu: &Gpu, width: u32, height: u32) -> Self {
        Self::make(gpu, width, height, false)
    }

    /// A target laid out as a shared slot with the glass mask: `width` by `height` physical px
    /// for the scene, as many rows again under it for the mask.
    #[must_use]
    pub fn with_mask(gpu: &Gpu, width: u32, height: u32) -> Self {
        Self::make(gpu, width, height, true)
    }

    fn make(gpu: &Gpu, width: u32, height: u32, mask: bool) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen"),
            size: wgpu::Extent3d {
                width,
                height: height * if mask { 2 } else { 1 },
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FRAME_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            texture,
            width,
            height,
            mask,
        }
    }

    /// The scene's size in physical px.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Whether the glass mask's rows follow the scene's.
    #[must_use]
    pub fn mask(&self) -> bool {
        self.mask
    }

    pub(crate) fn view(&self) -> wgpu::TextureView {
        self.texture
            .create_view(&wgpu::TextureViewDescriptor::default())
    }

    pub(crate) fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    /// The pixels as premultiplied, sRGB-encoded RGBA, 4 bytes each, rows top first: the scene's,
    /// then the mask's.
    ///
    /// # Errors
    /// Fails when the copy cannot be mapped.
    pub fn read(&self, gpu: &Gpu) -> Result<Vec<u8>> {
        let rows = self.texture.height();
        let readback = Readback::new(gpu, self.width, rows);
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("readback"),
            });
        readback.record(&mut encoder, &self.texture);
        gpu.queue.submit([encoder.finish()]);
        let mut pixels = Vec::with_capacity((self.width * rows * 4) as usize);
        readback.read_rows(gpu, |_, row| pixels.extend_from_slice(row))?;
        Ok(pixels)
    }
}

/// A buffer an RGBA texture of one size is copied into and read from on the CPU.
pub(crate) struct Readback {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    padded_row: u32,
}

impl Readback {
    pub(crate) fn new(gpu: &Gpu, width: u32, height: u32) -> Self {
        let padded_row = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(padded_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            buffer,
            width,
            height,
            padded_row,
        }
    }

    /// Records the copy of `texture`, which has this size, into the buffer.
    pub(crate) fn record(&self, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture) {
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Waits for the submitted copy and hands each row, top first, to `row` with its index.
    pub(crate) fn read_rows(&self, gpu: &Gpu, mut row: impl FnMut(usize, &[u8])) -> Result<()> {
        let (sender, receiver) = mpsc::channel();
        self.buffer
            .map_async(wgpu::MapMode::Read, .., move |result| {
                let _ = sender.send(result);
            });
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| Error::Readback(error.to_string()))?;
        receiver
            .recv()
            .map_err(|error| Error::Readback(error.to_string()))?
            .map_err(|error| Error::Readback(error.to_string()))?;
        {
            let view = self
                .buffer
                .get_mapped_range(..)
                .map_err(|error| Error::Readback(error.to_string()))?;
            let width = (self.width * 4) as usize;
            for (index, line) in view.chunks_exact(self.padded_row as usize).enumerate() {
                row(index, &line[..width]);
            }
        }
        self.buffer.unmap();
        Ok(())
    }
}
