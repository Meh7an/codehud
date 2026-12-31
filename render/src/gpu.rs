use std::{
    pin::pin,
    task::{Context, Poll, Waker},
};

use wgpu::util::DeviceExt;

use crate::{Error, Result};

/// The adapter, device and queue the renderer draws with.
pub struct Gpu {
    pub(crate) adapter: wgpu::Adapter,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    _instance: wgpu::Instance,
}

impl Gpu {
    /// An instance with the default backends, for creating a window surface before the device.
    #[must_use]
    pub fn instance() -> wgpu::Instance {
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle())
    }

    /// A device for offscreen drawing: a hardware adapter if there is one, else the system's
    /// software one (lavapipe, WARP), as golden images on CI need.
    ///
    /// # Errors
    /// Fails when no adapter exists or it refuses to create a device.
    pub fn headless() -> Result<Self> {
        Self::open(Self::instance(), None)
    }

    /// A device that can draw into `surface`, created on `instance`.
    ///
    /// # Errors
    /// Fails when no adapter can present to the surface or it refuses to create a device.
    pub fn for_surface(instance: wgpu::Instance, surface: &wgpu::Surface<'_>) -> Result<Self> {
        Self::open(instance, Some(surface))
    }

    /// A device on the GPU the game renders on, for the slots of a
    /// [`crate::SharedTarget`]: the adapter with the game's LUID on Windows or device UUID on
    /// Linux (any adapter on Linux when none matches, which then shares by a CPU copy), and the
    /// default Metal device on macOS, where games send no GPU id.
    ///
    /// # Errors
    /// Returns [`Error::NoGameAdapter`] on Windows when no adapter has the game's LUID, and the
    /// errors of [`Gpu::headless`] otherwise.
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    pub fn for_game(game: codehud_shared::surface::GpuId) -> Result<Self> {
        crate::shared_target::open_for_game(game)
    }

    pub(crate) fn request_adapter(
        instance: &wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<wgpu::Adapter> {
        [false, true]
            .into_iter()
            .find_map(|fallback| {
                block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    force_fallback_adapter: fallback,
                    compatible_surface: surface,
                    apply_limit_buckets: false,
                }))
                .ok()
            })
            .ok_or(Error::NoAdapter)
    }

    fn open(instance: wgpu::Instance, surface: Option<&wgpu::Surface<'_>>) -> Result<Self> {
        let adapter = Self::request_adapter(&instance, surface)?;
        Self::with_adapter(instance, adapter, wgpu::Features::empty())
    }

    /// A device on `adapter` with `features`, which the caller checked the adapter has.
    pub(crate) fn with_adapter(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        features: wgpu::Features,
    ) -> Result<Self> {
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("codehud render"),
            required_features: features,
            ..Default::default()
        }))?;
        Ok(Self {
            adapter,
            device,
            queue,
            _instance: instance,
        })
    }

    /// The adapter's name, backend and kind, for logs and test reports.
    #[must_use]
    pub fn describe(&self) -> String {
        let info = self.adapter.get_info();
        format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type)
    }
}

/// Runs a future to completion on this thread; wgpu's native adapter and device requests
/// resolve on their first poll.
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
    }
}

pub(crate) fn uniform_buffer(device: &wgpu::Device, bytes: &[u8]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("uniform"),
        contents: bytes,
        usage: wgpu::BufferUsages::UNIFORM,
    })
}

pub(crate) fn bind_group(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    entries: &[(u32, wgpu::BindingResource<'_>)],
) -> wgpu::BindGroup {
    let entries: Vec<wgpu::BindGroupEntry<'_>> = entries
        .iter()
        .map(|(binding, resource)| wgpu::BindGroupEntry {
            binding: *binding,
            resource: resource.clone(),
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    })
}

/// Runs `pipeline` once over all of `target`, cleared first, with a full-screen triangle.
pub(crate) fn full_pass(
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    group: &wgpu::BindGroup,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("full pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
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
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.draw(0..3, 0..1);
}
