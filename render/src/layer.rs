use bytemuck::{Pod, Zeroable};

use crate::{gpu::uniform_buffer, scene::Rect};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct CompositeUniform {
    quad: [f32; 4],
    target: [f32; 4],
    turn: [f32; 4],
}

/// A turn of a placed image about a pivot, physical px and radians clockwise on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Turn {
    pub(crate) pivot: (f32, f32),
    pub(crate) radians: f32,
}

impl Turn {
    /// No turn.
    pub(crate) const NONE: Self = Self {
        pivot: (0.0, 0.0),
        radians: 0.0,
    };
}

/// Places a texture in the target, scaled, moved and faded, with premultiplied blending; one
/// pipeline per target format.
pub(crate) struct Compositor {
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
}

impl Compositor {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat, blend: bool) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("composite"),
            source: wgpu::ShaderSource::Wgsl(include_str!("layer.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("composite"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: blend.then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("composite"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self { pipeline, sampler }
    }

    /// The bind group that places `image` over `quad` (physical px) in a target of `size`, then
    /// turns it by `turn`.
    pub(crate) fn bind(
        &self,
        device: &wgpu::Device,
        image: &wgpu::TextureView,
        quad: Rect,
        size: (u32, u32),
        opacity: f32,
        turn: Turn,
    ) -> wgpu::BindGroup {
        let uniform = CompositeUniform {
            quad: quad.array(),
            target: [size.0 as f32, size.1 as f32, opacity, 0.0],
            turn: [turn.pivot.0, turn.pivot.1, turn.radians, 0.0],
        };
        let buffer = uniform_buffer(device, bytemuck::bytes_of(&uniform));
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("composite"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(image),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: buffer.as_entire_binding(),
                },
            ],
        })
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, group: &wgpu::BindGroup) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..6, 0..1);
    }
}
