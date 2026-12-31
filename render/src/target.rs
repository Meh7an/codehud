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

/// An offscreen texture to draw into and read back: golden images now, the shared surfaces
/// that games composite later.
pub struct OffscreenTarget {
    texture: wgpu::Texture,
    width: u32,
    height: u32,
}

impl OffscreenTarget {
    /// A transparent target of `width` by `height` physical px.
    #[must_use]
    pub fn new(gpu: &Gpu, width: u32, height: u32) -> Self {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FRAME_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            texture,
            width: width.max(1),
            height: height.max(1),
        }
    }

    /// The target's size in physical px.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub(crate) fn view(&self) -> wgpu::TextureView {
        self.texture
            .create_view(&wgpu::TextureViewDescriptor::default())
    }

    /// The pixels as premultiplied, sRGB-encoded RGBA, 4 bytes each, rows top first.
    ///
    /// # Errors
    /// Fails when the copy cannot be mapped.
    pub fn read(&self, gpu: &Gpu) -> Result<Vec<u8>> {
        let row = self.width * 4;
        let padded =
            row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(padded) * u64::from(self.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("readback"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit([encoder.finish()]);
        let (sender, receiver) = mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = sender.send(result);
        });
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| Error::Readback(error.to_string()))?;
        receiver
            .recv()
            .map_err(|error| Error::Readback(error.to_string()))?
            .map_err(|error| Error::Readback(error.to_string()))?;
        let view = buffer
            .get_mapped_range(..)
            .map_err(|error| Error::Readback(error.to_string()))?;
        let mut pixels = Vec::with_capacity((row * self.height) as usize);
        for line in view.chunks_exact(padded as usize) {
            pixels.extend_from_slice(&line[..row as usize]);
        }
        Ok(pixels)
    }
}
