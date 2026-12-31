use bytemuck::{Pod, Zeroable};

use crate::{
    gpu::{Gpu, bind_group, full_pass, uniform_buffer},
    scene::Rect,
    target::{FRAME_FORMAT, OffscreenTarget},
};

const BLUR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct BlurUniform {
    direction: [f32; 2],
    sigma: f32,
    pad: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct PlaceUniform {
    quad: [f32; 4],
    frame: [f32; 4],
}

/// What CodeHUD's in-game component does with a slot inside a game's frame (D078), the exact
/// way: the game's frame blurred by a Gaussian, edges repeated, and the plate drawn over it at
/// its place, the game showing through glass blurred as the slot's mask says. The in-game
/// components port `game_composite.wgsl` and are held to it; the app never runs it, since the
/// renderer stays out of games.
pub struct GameCompositor {
    blur: wgpu::RenderPipeline,
    plate: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
}

impl GameCompositor {
    /// The pipelines on `gpu`.
    #[must_use]
    pub fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("game composite"),
            source: wgpu::ShaderSource::Wgsl(include_str!("game_composite.wgsl").into()),
        });
        let pipeline = |entry: &str, vertex: &str, format, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            blur: pipeline("fs_blur", "vs_full", BLUR_FORMAT, None),
            plate: pipeline(
                "fs_plate",
                "vs_plate",
                FRAME_FORMAT,
                Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            ),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("game composite"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
        }
    }

    /// `game` with the plate in `slot` drawn over it at `place` (frame px), its glass blurring
    /// the game by `blur` slot px: a frame's `Command::Ready` blur. Waits for nothing; read the
    /// result back with [`OffscreenTarget::read`].
    #[must_use]
    pub fn composite(
        &self,
        gpu: &Gpu,
        game: &OffscreenTarget,
        slot: &OffscreenTarget,
        blur: u32,
        place: Rect,
    ) -> OffscreenTarget {
        let device = &gpu.device;
        let (width, height) = game.size();
        let out = OffscreenTarget::new(gpu, width, height);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("game composite"),
        });
        encoder.copy_texture_to_texture(
            game.texture().as_image_copy(),
            out.texture().as_image_copy(),
            game.texture().size(),
        );
        let sigma = blur as f32 * place.width / slot.size().0 as f32;
        let across = blur_target(device, width, height);
        let blurred = blur_target(device, width, height);
        self.blur_pass(
            device,
            &mut encoder,
            &game.view(),
            &across,
            [1.0, 0.0],
            sigma,
        );
        self.blur_pass(device, &mut encoder, &across, &blurred, [0.0, 1.0], sigma);

        let share = if slot.mask() { 0.5 } else { 1.0 };
        let uniform = PlaceUniform {
            quad: place.array(),
            frame: [
                width as f32,
                height as f32,
                share,
                if slot.mask() { 1.0 } else { 0.0 },
            ],
        };
        let buffer = uniform_buffer(device, bytemuck::bytes_of(&uniform));
        let slot_view = slot.view();
        let group = bind_group(
            device,
            &self.plate,
            &[
                (2, wgpu::BindingResource::TextureView(&slot_view)),
                (3, wgpu::BindingResource::TextureView(&blurred)),
                (4, wgpu::BindingResource::Sampler(&self.sampler)),
                (5, buffer.as_entire_binding()),
            ],
        );
        {
            let out_view = out.view();
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("game composite plate"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.plate);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..6, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
        out
    }

    fn blur_pass(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        target: &wgpu::TextureView,
        direction: [f32; 2],
        sigma: f32,
    ) {
        let uniform = BlurUniform {
            direction,
            sigma,
            pad: 0.0,
        };
        let buffer = uniform_buffer(device, bytemuck::bytes_of(&uniform));
        let group = bind_group(
            device,
            &self.blur,
            &[
                (0, wgpu::BindingResource::TextureView(source)),
                (1, buffer.as_entire_binding()),
            ],
        );
        full_pass(encoder, target, &self.blur, &group);
    }
}

fn blur_target(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("game blur"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: BLUR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}
