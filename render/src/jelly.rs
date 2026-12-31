use bytemuck::{Pod, Zeroable};
use codehud_theme::Tokens;

use crate::{
    color::Color,
    gpu::uniform_buffer,
    scene::{Point, Rect},
    shape::{Fill, Gloss, Outline, Shape, Stops},
};

/// Which of Jelly orbit's fills a blob takes (`hud.jelly.*`, D074).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum JellyTone {
    /// A chat that needs you.
    Needs,
    /// A running chat.
    Running,
    /// A chat that is done.
    Done,
    /// An answer drop that is not aimed.
    Option,
    /// The hub.
    Hub,
}

impl JellyTone {
    /// The tone's gradient stops.
    #[must_use]
    pub fn stops(self, tokens: &Tokens) -> Stops {
        let jelly = &tokens.hud.jelly;
        let (highlight, mid, shade, mid_at) = match self {
            Self::Needs => (
                jelly.needs.highlight,
                jelly.needs.mid,
                jelly.needs.shade,
                jelly.needs.stop,
            ),
            Self::Running => (
                jelly.running.highlight,
                jelly.running.mid,
                jelly.running.shade,
                jelly.running.stop,
            ),
            Self::Done => (
                jelly.done.highlight,
                jelly.done.mid,
                jelly.done.shade,
                jelly.done.stop,
            ),
            Self::Option => (
                jelly.option.highlight,
                jelly.option.mid,
                jelly.option.shade,
                jelly.option.stop,
            ),
            Self::Hub => (
                jelly.hub.highlight,
                jelly.hub.mid,
                jelly.hub.shade,
                jelly.hub.stop,
            ),
        };
        Stops {
            highlight: Color::token(highlight),
            mid: Color::token(mid),
            shade: Color::token(shade),
            mid_at,
        }
    }
}

impl Gloss {
    /// The highlight on every drop and the hub (`hud.jelly.gloss`).
    #[must_use]
    pub fn jelly(tokens: &Tokens) -> Self {
        let gloss = &tokens.hud.jelly.gloss;
        Self {
            color: Color::token(gloss.color),
            x: gloss.x,
            y: gloss.y,
            width: gloss.width,
            height: gloss.height,
            center_y: gloss.center_y,
            fade: gloss.fade,
        }
    }
}

/// One round piece of the jelly: the hub, a drop or a nub of the bridge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blob {
    /// Its center, in logical px.
    pub center: Point,
    /// Its radius, in logical px.
    pub radius: f32,
    /// Its gradient (`hud.jelly.gradient` centers it).
    pub stops: Stops,
}

/// How the blobs merge, in logical px: `hud.jelly.goo`, `.shadow` and the rim, for one slot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JellyStyle {
    /// Where every gradient is centered, as shares of a blob's box.
    pub gradient: Point,
    /// The goo blur's standard deviation.
    pub blur: f32,
    /// The goo's alpha slope.
    pub slope: f32,
    /// The goo's alpha offset.
    pub offset: f32,
    /// The rim on the merged outline.
    pub rim: Color,
    /// The rim's width.
    pub rim_width: f32,
    /// The shadow's color.
    pub shadow: Color,
    /// How far the shadow falls.
    pub shadow_offset: f32,
    /// The shadow's CSS blur radius.
    pub shadow_blur: f32,
}

impl JellyStyle {
    /// The style for a slot of `slot` logical px (the density's slot times the couch scale).
    #[must_use]
    pub fn new(tokens: &Tokens, slot: f32) -> Self {
        let jelly = &tokens.hud.jelly;
        Self {
            gradient: Point::new(jelly.gradient.center_x, jelly.gradient.center_y),
            blur: jelly.goo.blur * slot,
            slope: jelly.goo.slope,
            offset: jelly.goo.offset,
            rim: Color::token(tokens.hud.mark.rim_color),
            rim_width: tokens.hud.mark.rim,
            shadow: Color::token(jelly.shadow.color),
            shadow_offset: jelly.shadow.offset_y * slot,
            shadow_blur: jelly.shadow.blur * slot,
        }
    }
}

/// Jelly orbit's hub, bridge and drops, merged as the prototype's goo filter merges them, with
/// one rim on the merged outline and one shadow under it (D075).
#[derive(Debug, Clone, PartialEq)]
pub struct Jelly {
    /// The pieces, bottom first.
    pub blobs: Vec<Blob>,
    /// How they merge.
    pub style: JellyStyle,
}

impl Jelly {
    /// The three nubs of the bridge from `hub` to the aimed `target` (`hud.jelly.nub`): on the
    /// line between their edges, the near and middle ones in `near` stops, the far one in the
    /// target's. Empty when the two touch.
    #[must_use]
    pub fn bridge(tokens: &Tokens, slot: f32, hub: &Blob, target: &Blob, near: Stops) -> Vec<Blob> {
        let nub = &tokens.hud.jelly.nub;
        let dx = target.center.x - hub.center.x;
        let dy = target.center.y - hub.center.y;
        let distance = dx.hypot(dy);
        let gap = distance - hub.radius - target.radius;
        if gap <= 0.0 || distance <= 0.0 {
            return Vec::new();
        }
        [
            (nub.near.place, nub.near.size, near),
            (nub.middle.place, nub.middle.size, near),
            (nub.far.place, nub.far.size, target.stops),
        ]
        .into_iter()
        .map(|(place, size, stops)| {
            let along = hub.radius + gap * place;
            Blob {
                center: Point::new(
                    hub.center.x + dx / distance * along,
                    hub.center.y + dy / distance * along,
                ),
                radius: (gap * size).clamp(nub.min * slot, nub.max * slot),
                stops,
            }
        })
        .collect()
    }

    /// The area the jelly, its rim and its shadow can touch, in logical px.
    pub(crate) fn reach(&self) -> Rect {
        let style = &self.style;
        let margin = style.blur * 3.0 + style.rim_width + 2.0;
        let shadow = style.shadow_offset.abs() + style.shadow_blur * 1.5;
        self.blobs
            .iter()
            .map(|blob| Rect::centered(blob.center, blob.radius * 2.0))
            .reduce(|a, b| a.union(b))
            .unwrap_or_default()
            .grow(margin + shadow)
    }

    /// Each blob as a circle filled with its gradient.
    pub(crate) fn shapes(&self) -> impl Iterator<Item = Shape> + '_ {
        self.blobs.iter().map(|blob| {
            Shape::new(
                Rect::centered(blob.center, blob.radius * 2.0),
                Outline::Circle,
            )
            .fill(Fill::Radial {
                center: self.style.gradient,
                stops: blob.stops,
            })
        })
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct BlurUniform {
    direction: [f32; 2],
    sigma: f32,
    linearize: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct GooUniform {
    rim: [f32; 4],
    params: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct FinalUniform {
    region: [f32; 4],
    offset: [f32; 4],
    shadow: [f32; 4],
}

/// The blur, goo and placing passes of `jelly.wgsl`.
pub(crate) struct JellyPipelines {
    blur: wgpu::RenderPipeline,
    goo: wgpu::RenderPipeline,
    place: wgpu::RenderPipeline,
}

/// The format of the blurred intermediates: linear light needs more than 8 bits.
pub(crate) const BLUR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[allow(clippy::too_many_arguments)]
impl JellyPipelines {
    pub(crate) fn new(device: &wgpu::Device, frame: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("jelly"),
            source: wgpu::ShaderSource::Wgsl(include_str!("jelly.wgsl").into()),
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
            goo: pipeline("fs_goo", "vs_full", frame, None),
            place: pipeline(
                "fs_final",
                "vs_final",
                frame,
                Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            ),
        }
    }

    /// Blurs `source` into `target` along `direction` (1, 0 or 0, 1) with `sigma` physical px;
    /// `linearize` blurs an sRGB-encoded source in linear light.
    pub(crate) fn blur(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        target: &wgpu::TextureView,
        direction: [f32; 2],
        sigma: f32,
        linearize: bool,
    ) {
        let uniform = BlurUniform {
            direction,
            sigma,
            linearize: if linearize { 1.0 } else { 0.0 },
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

    /// Merges the blobs with their blur into `target`, with the rim, `scale` physical px per
    /// logical px.
    pub(crate) fn goo(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        blobs: &wgpu::TextureView,
        blurred: &wgpu::TextureView,
        target: &wgpu::TextureView,
        style: &JellyStyle,
        scale: f32,
    ) {
        let uniform = GooUniform {
            rim: style.rim.array(),
            params: [style.slope, style.offset, style.rim_width * scale, 0.0],
        };
        let buffer = uniform_buffer(device, bytemuck::bytes_of(&uniform));
        let group = bind_group(
            device,
            &self.goo,
            &[
                (2, wgpu::BindingResource::TextureView(blobs)),
                (3, wgpu::BindingResource::TextureView(blurred)),
                (4, buffer.as_entire_binding()),
            ],
        );
        full_pass(encoder, target, &self.goo, &group);
    }

    /// The bind group that places a merged jelly at `region` (physical px) in a target of
    /// `size`, over its shadow.
    pub(crate) fn placement(
        &self,
        device: &wgpu::Device,
        body: &wgpu::TextureView,
        shadow: &wgpu::TextureView,
        region: Rect,
        size: (u32, u32),
        style: &JellyStyle,
        scale: f32,
    ) -> wgpu::BindGroup {
        let uniform = FinalUniform {
            region: region.array(),
            offset: [
                0.0,
                style.shadow_offset * scale,
                size.0 as f32,
                size.1 as f32,
            ],
            shadow: style.shadow.array(),
        };
        let buffer = uniform_buffer(device, bytemuck::bytes_of(&uniform));
        bind_group(
            device,
            &self.place,
            &[
                (5, wgpu::BindingResource::TextureView(body)),
                (6, wgpu::BindingResource::TextureView(shadow)),
                (7, buffer.as_entire_binding()),
            ],
        )
    }

    pub(crate) fn place(&self, pass: &mut wgpu::RenderPass<'_>, group: &wgpu::BindGroup) {
        pass.set_pipeline(&self.place);
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..6, 0..1);
    }
}

fn bind_group(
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

fn full_pass(
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    group: &wgpu::BindGroup,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("jelly"),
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

#[cfg(test)]
mod tests {
    use codehud_theme::{DesignId, Theme, tokens};

    use super::*;

    fn hud() -> &'static Tokens {
        tokens(Theme::Dark, DesignId::DEFAULT)
    }

    fn blob(x: f32, radius: f32, tone: JellyTone) -> Blob {
        Blob {
            center: Point::new(x, 0.0),
            radius,
            stops: tone.stops(hud()),
        }
    }

    #[test]
    fn test_bridge_places_its_nubs_along_the_gap_between_the_edges() {
        let slot = 48.0;
        let hub = blob(0.0, 36.0, JellyTone::Hub);
        let target = blob(200.0, 31.2, JellyTone::Needs);

        let nubs = Jelly::bridge(hud(), slot, &hub, &target, hub.stops);

        let gap = 200.0 - 36.0 - 31.2;
        assert_eq!(nubs.len(), 3);
        assert!((nubs[0].center.x - (36.0 + gap * 0.18)).abs() < 1e-3);
        assert!((nubs[1].center.x - (36.0 + gap * 0.52)).abs() < 1e-3);
        assert_eq!(
            nubs[2].stops, target.stops,
            "the far nub takes the aimed drop's colors"
        );
        assert!((nubs[0].radius - (gap * 0.2).clamp(0.1538 * slot, 0.4615 * slot)).abs() < 1e-3);
    }

    #[test]
    fn test_bridge_is_empty_when_the_hub_touches_the_target() {
        let hub = blob(0.0, 36.0, JellyTone::Hub);
        let target = blob(60.0, 31.2, JellyTone::Needs);

        assert!(Jelly::bridge(hud(), 48.0, &hub, &target, hub.stops).is_empty());
    }

    #[test]
    fn test_style_measures_in_slots() {
        let style = JellyStyle::new(hud(), 48.0);

        assert!((style.blur - 0.1731 * 48.0).abs() < 1e-4);
        assert!((style.shadow_offset - 0.2308 * 48.0).abs() < 1e-4);
        assert_eq!(style.rim_width, hud().hud.mark.rim);
    }
}
