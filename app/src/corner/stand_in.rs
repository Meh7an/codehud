use std::{
    pin::pin,
    ptr::NonNull,
    task::{Context, Poll, Waker},
};

use anyhow::{Context as _, Result, bail};
use codehud_core::{corner::PlateStyle, theme::Rgba};
use objc2::rc::Retained;
use objc2_app_kit::NSView;
use raw_window_handle::{
    AppKitDisplayHandle, AppKitWindowHandle, RawDisplayHandle, RawWindowHandle,
};
use winit::dpi::PhysicalSize;

const UNIFORM_FLOATS: usize = 20;

/// Draws one plate filling the window, the stand-in for the HUD until M4.1's renderer: wgpu on
/// Metal into the panel's plate view, with an alpha mode Core Animation composites.
pub(crate) struct StandIn {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    report: String,
    _view: Retained<NSView>,
}

/// What one frame did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Frame {
    /// The plate was drawn and presented.
    Drawn,
    /// The window is not visible; it draws once it is.
    Occluded,
    /// The surface was out of date and is configured again; the next frame can draw.
    Outdated,
    /// No drawable came in time.
    TimedOut,
}

impl StandIn {
    /// A Metal surface on `view`, `size` pixels, Bgra8Unorm with post-multiplied alpha (M0.4:
    /// Metal offers no pre-multiplied mode, and Core Animation then reads premultiplied colors).
    ///
    /// # Errors
    /// Fails when no adapter, device or compositing alpha mode is available.
    pub(crate) fn new(view: Retained<NSView>, size: PhysicalSize<u32>) -> Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(RawDisplayHandle::AppKit(AppKitDisplayHandle::new())),
            raw_window_handle: RawWindowHandle::AppKit(AppKitWindowHandle::new(
                NonNull::from(&*view).cast(),
            )),
        };
        // SAFETY: the surface draws into `view`, which this type keeps alive and drops last.
        let surface =
            unsafe { instance.create_surface_unsafe(target) }.context("creating the surface")?;
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            apply_limit_buckets: false,
        }))
        .context("requesting an adapter")?;
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("corner stand-in"),
            ..Default::default()
        }))
        .context("requesting a device")?;

        let caps = surface.get_capabilities(&adapter);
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
            .context("the surface offers no format")?;
        let alpha_mode = [
            wgpu::CompositeAlphaMode::PostMultiplied,
            wgpu::CompositeAlphaMode::PreMultiplied,
        ]
        .into_iter()
        .find(|mode| caps.alpha_modes.contains(mode));
        let Some(alpha_mode) = alpha_mode else {
            bail!("no compositing alpha mode among {:?}", caps.alpha_modes);
        };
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
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
        };
        surface.configure(&device, &config);
        let info = adapter.get_info();
        let report = format!(
            "adapter {} ({:?}); {format:?}, {alpha_mode:?}, {color_space:?}, Fifo",
            info.name, info.backend
        );

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("stand-in plate"),
            source: wgpu::ShaderSource::Wgsl(include_str!("stand_in.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("stand-in plate"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("stand-in plate"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("stand-in plate"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("stand-in plate"),
            size: (UNIFORM_FLOATS * size_of::<f32>()) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stand-in plate"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });

        Ok(Self {
            surface,
            device,
            queue,
            config,
            pipeline,
            uniforms,
            bind_group,
            report,
            _view: view,
        })
    }

    /// The adapter and surface setup chosen, for the dev command's log.
    pub(crate) fn report(&self) -> &str {
        &self.report
    }

    /// Fits the surface to the window's new size in pixels.
    pub(crate) fn resize(&mut self, size: PhysicalSize<u32>) {
        let width = size.width.max(1);
        let height = size.height.max(1);
        if (width, height) != (self.config.width, self.config.height) {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Draws `plate` filling the surface, every size times `scale` (the placement's scale times
    /// the display's backing scale), and presents it.
    ///
    /// # Errors
    /// Fails on a surface validation error.
    pub(crate) fn draw(&mut self, plate: &PlateStyle, scale: f64) -> Result<Frame> {
        let texture = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture)
            | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            wgpu::CurrentSurfaceTexture::Timeout => return Ok(Frame::TimedOut),
            wgpu::CurrentSurfaceTexture::Occluded => return Ok(Frame::Occluded),
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return Ok(Frame::Outdated);
            }
            wgpu::CurrentSurfaceTexture::Validation => bail!("surface validation error"),
        };
        self.queue
            .write_buffer(&self.uniforms, 0, &self.uniform_bytes(plate, scale));
        let view = texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("stand-in plate"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("stand-in plate"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
        self.queue.present(texture);
        Ok(Frame::Drawn)
    }

    fn uniform_bytes(&self, plate: &PlateStyle, scale: f64) -> Vec<u8> {
        let px = |length: f64| (length * scale) as f32;
        let width = self.config.width as f32;
        let height = self.config.height as f32;
        let rim = px(plate.rim_width);
        let [plate_r, plate_g, plate_b, _] = channels(plate.color);
        let [ring_r, ring_g, ring_b, ring_a] = channels(plate.ring);
        let [rim_r, rim_g, rim_b, rim_a] = channels(plate.rim);
        let floats: [f32; UNIFORM_FLOATS] = [
            width,
            height,
            width / 2.0 - rim,
            height / 2.0 - rim,
            px(plate.radius),
            rim,
            px(plate.ring_width),
            plate.opacity * plate.color.a,
            plate_r,
            plate_g,
            plate_b,
            0.0,
            ring_r,
            ring_g,
            ring_b,
            ring_a,
            rim_r,
            rim_g,
            rim_b,
            rim_a,
        ];
        floats
            .iter()
            .flat_map(|value| value.to_ne_bytes())
            .collect()
    }
}

/// `color` as sRGB-encoded components from 0 to 1, with its opacity.
fn channels(color: Rgba) -> [f32; 4] {
    [
        f32::from(color.r) / 255.0,
        f32::from(color.g) / 255.0,
        f32::from(color.b) / 255.0,
        color.a,
    ]
}

/// Runs a future to completion on this thread; wgpu's Metal adapter and device requests resolve
/// on their first poll.
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
    }
}
