use bytemuck::{Pod, Zeroable};
use codehud_theme::ShadowLayer;

use crate::{
    color::Color,
    gpu::uniform_buffer,
    scene::{Point, Rect, Space},
};

/// The outline of a shape.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Outline {
    /// A rectangle with round corners of `radius` logical px (0 for square corners).
    Rounded {
        /// The corner radius.
        radius: f32,
    },
    /// A rectangle with its corners cut at 45 degrees, `cut` logical px along each side.
    Chamfered {
        /// How far each cut reaches along a side.
        cut: f32,
    },
    /// The largest circle centered in the shape's box.
    Circle,
}

/// Three stops of a radial gradient: highlight at its center, mid at `mid_at`, shade at its
/// edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stops {
    /// The color at the center.
    pub highlight: Color,
    /// The color at `mid_at`.
    pub mid: Color,
    /// The color at the farthest corner.
    pub shade: Color,
    /// Where the mid stop sits, 0 to 1.
    pub mid_at: f32,
}

/// What fills a shape.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Fill {
    /// Nothing: only the shape's shadows and gloss draw.
    None,
    /// One color.
    Solid(Color),
    /// A circular gradient centered at `center` (shares of the shape's box) that reaches the
    /// box's farthest corner, as CSS `radial-gradient(circle at x y, ...)` draws it.
    Radial {
        /// The center, as shares of the box's width and height.
        center: Point,
        /// The stops.
        stops: Stops,
    },
}

/// A shadow as CSS `box-shadow` draws it: an outer one only outside the shape, an inset one
/// only inside it, blurred with a standard deviation of half the blur radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxShadow {
    /// The shadow's color.
    pub color: Color,
    /// The offset, in logical px.
    pub offset: Point,
    /// The blur radius, in logical px.
    pub blur: f32,
    /// How far the shadow grows (or, inset, shrinks the lit area), in logical px.
    pub spread: f32,
    /// Whether the shadow is cast inside the shape.
    pub inset: bool,
    /// Dashes along the outline, for an inset ring with no blur (`border.dash`, D100).
    pub dash: Option<Dash>,
}

/// A dashed outline: dashes `length` long with gaps near `gap`, in logical px. The gaps are
/// fitted so each quarter of the outline holds a whole number of dashes, one centered on the
/// middle of each side, as a browser fits `dashed` to a box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dash {
    /// The dash length.
    pub length: f32,
    /// The gap the fitting starts from.
    pub gap: f32,
}

impl BoxShadow {
    /// One layer of a shadow token.
    #[must_use]
    pub fn token(layer: &ShadowLayer) -> Self {
        Self {
            color: Color::token(layer.color),
            offset: Point::new(layer.offset_x, layer.offset_y),
            blur: layer.blur,
            spread: layer.spread,
            inset: layer.inset,
            dash: None,
        }
    }

    /// A hard band `width` logical px wide outside the shape, as the rims draw.
    #[must_use]
    pub fn rim(color: Color, width: f32) -> Self {
        Self {
            color,
            offset: Point::default(),
            blur: 0.0,
            spread: width,
            inset: false,
            dash: None,
        }
    }

    /// A hard band `width` logical px wide inside the shape's edge, as the inset rings draw.
    #[must_use]
    pub fn ring(color: Color, width: f32) -> Self {
        Self {
            color,
            offset: Point::default(),
            blur: 0.0,
            spread: width,
            inset: true,
            dash: None,
        }
    }

    /// A dashed band `width` logical px wide inside the shape's edge, as CSS `outline: dashed`
    /// with an offset of minus its width draws it.
    #[must_use]
    pub fn dashed_ring(color: Color, width: f32, dash: Dash) -> Self {
        Self {
            dash: Some(dash),
            ..Self::ring(color, width)
        }
    }
}

/// A highlight ellipse over a shape (`hud.jelly.gloss`): its box as shares of the shape's box,
/// filled with a radial fade from `color` at (50%, `center_y`) to transparent at `fade`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gloss {
    /// The color at the center.
    pub color: Color,
    /// The box's left edge, as a share of the shape's width.
    pub x: f32,
    /// The box's top edge, as a share of the shape's height.
    pub y: f32,
    /// The box's width, as a share of the shape's width.
    pub width: f32,
    /// The box's height, as a share of the shape's height.
    pub height: f32,
    /// The fade's center, as a share of the box's height.
    pub center_y: f32,
    /// Where the fade reaches transparent, as a share of the ellipse's radius.
    pub fade: f32,
}

/// One shape: an outline, a fill, CSS box shadows and an optional gloss, in logical px.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    /// The shape's box.
    pub rect: Rect,
    /// Its outline.
    pub outline: Outline,
    /// Its fill.
    pub fill: Fill,
    /// Its shadows, the first drawn on top, as in CSS.
    pub shadows: Vec<BoxShadow>,
    /// A highlight drawn over everything else.
    pub gloss: Option<Gloss>,
    /// The opacity of the whole shape.
    pub opacity: f32,
    /// Whether what lies behind the box is blurred, as glass: by the system on the desktop, by
    /// the in-game component through the slot's mask inside a game (D078).
    pub glass: bool,
}

impl Shape {
    /// An unfilled shape with `outline` in `rect`.
    #[must_use]
    pub fn new(rect: Rect, outline: Outline) -> Self {
        Self {
            rect,
            outline,
            fill: Fill::None,
            shadows: Vec::new(),
            gloss: None,
            opacity: 1.0,
            glass: false,
        }
    }

    /// This shape as glass.
    #[must_use]
    pub fn glass(mut self) -> Self {
        self.glass = true;
        self
    }

    /// This shape filled with `fill`.
    #[must_use]
    pub fn fill(mut self, fill: Fill) -> Self {
        self.fill = fill;
        self
    }

    /// This shape with `shadow` added under the ones it has.
    #[must_use]
    pub fn shadow(mut self, shadow: BoxShadow) -> Self {
        self.shadows.push(shadow);
        self
    }

    /// This shape with `gloss` over it.
    #[must_use]
    pub fn gloss(mut self, gloss: Gloss) -> Self {
        self.gloss = Some(gloss);
        self
    }

    /// This shape drawn at `opacity`.
    #[must_use]
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }
}

const MODE_SOLID: f32 = 0.0;
const MODE_RADIAL: f32 = 1.0;
const MODE_OUTER: f32 = 2.0;
const MODE_INSET: f32 = 3.0;
const MODE_GLOSS: f32 = 4.0;

const KIND_ROUNDED: f32 = 0.0;
const KIND_CHAMFERED: f32 = 1.0;
const KIND_CIRCLE: f32 = 2.0;

/// One quad of the shape pipeline, in physical px; `shape.wgsl` reads the fields by mode.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct Instance {
    quad: [f32; 4],
    rect: [f32; 4],
    shape: [f32; 4],
    params: [f32; 4],
    color0: [f32; 4],
    color1: [f32; 4],
    color2: [f32; 4],
    gradient: [f32; 4],
    gloss: [f32; 4],
}

impl Instance {
    pub(crate) const ATTRIBUTES: [wgpu::VertexAttribute; 9] = wgpu::vertex_attr_array![
        0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4,
        5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4
    ];
}

/// The quads that draw `shape` placed by `space`, bottom first: outer shadows, the fill, inset
/// shadows, the gloss.
pub(crate) fn instances(shape: &Shape, space: Space, out: &mut Vec<Instance>) {
    let scale = space.scale;
    let rect = space.rect(shape.rect);
    let (kind, size) = match shape.outline {
        Outline::Rounded { radius } => (KIND_ROUNDED, radius * scale),
        Outline::Chamfered { cut } => (KIND_CHAMFERED, cut * scale),
        Outline::Circle => (KIND_CIRCLE, 0.0),
    };
    let base = Instance {
        quad: rect.grow(1.0).array(),
        rect: rect.array(),
        shape: [kind, size, 0.0, 0.0],
        params: [MODE_SOLID, shape.opacity, 0.0, 0.0],
        color0: [0.0; 4],
        color1: [0.0; 4],
        color2: [0.0; 4],
        gradient: [0.0; 4],
        gloss: [0.0; 4],
    };
    let shadow = |shadow: &BoxShadow, mode: f32| {
        let offset = Point::new(shadow.offset.x * scale, shadow.offset.y * scale);
        let spread = shadow.spread * scale;
        let sigma = shadow.blur * scale * 0.5;
        let quad = if mode == MODE_OUTER {
            rect.offset(offset)
                .grow(spread.max(0.0) + sigma * 3.0 + 1.0)
        } else {
            rect.grow(1.0)
        };
        let dash = shadow
            .dash
            .filter(|_| mode == MODE_INSET)
            .map_or([0.0; 4], |dash| {
                [dash.length * scale, dash.gap * scale, 0.0, 0.0]
            });
        Instance {
            quad: quad.array(),
            shape: [kind, size, spread, sigma],
            params: [mode, shape.opacity, offset.x, offset.y],
            color0: shadow.color.array(),
            gradient: dash,
            ..base
        }
    };
    for outer in shape.shadows.iter().rev().filter(|shadow| !shadow.inset) {
        out.push(shadow(outer, MODE_OUTER));
    }
    match shape.fill {
        Fill::None => {}
        Fill::Solid(color) => out.push(Instance {
            color0: color.array(),
            ..base
        }),
        Fill::Radial { center, stops } => out.push(Instance {
            params: [MODE_RADIAL, shape.opacity, 0.0, 0.0],
            color0: stops.highlight.array(),
            color1: stops.mid.array(),
            color2: stops.shade.array(),
            gradient: [center.x, center.y, stops.mid_at, 0.0],
            ..base
        }),
    }
    for inset in shape.shadows.iter().rev().filter(|shadow| shadow.inset) {
        out.push(shadow(inset, MODE_INSET));
    }
    if let Some(gloss) = shape.gloss {
        out.push(Instance {
            params: [MODE_GLOSS, shape.opacity, 0.0, 0.0],
            color0: gloss.color.array(),
            gradient: [gloss.center_y, gloss.fade, 0.0, 0.0],
            gloss: [gloss.x, gloss.y, gloss.width, gloss.height],
            ..base
        });
    }
}

/// The quad that draws how much of each px `shape`'s box covers, at its opacity, into a glass
/// mask.
pub(crate) fn mask_instance(shape: &Shape, space: Space) -> Instance {
    let mut out = Vec::with_capacity(1);
    instances(
        &Shape::new(shape.rect, shape.outline)
            .fill(Fill::Solid(Color::WHITE))
            .opacity(shape.opacity),
        space,
        &mut out,
    );
    out[0]
}

/// The pipeline that draws [`Instance`]s with premultiplied blending.
pub(crate) struct ShapePipeline {
    pipeline: wgpu::RenderPipeline,
}

impl ShapePipeline {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shapes"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shape.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shapes"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &Instance::ATTRIBUTES,
                })],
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
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline }
    }

    /// The bind group for a target of `size` physical px.
    pub(crate) fn viewport(&self, device: &wgpu::Device, size: (u32, u32)) -> wgpu::BindGroup {
        let uniform = [size.0 as f32, size.1 as f32, 0.0, 0.0];
        let buffer = uniform_buffer(device, bytemuck::cast_slice(&uniform));
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shapes viewport"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        })
    }

    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        viewport: &wgpu::BindGroup,
        instances: &wgpu::Buffer,
        count: u32,
    ) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, viewport, &[]);
        pass.set_vertex_buffer(0, instances.slice(..));
        pass.draw(0..6, 0..count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plate() -> Shape {
        Shape::new(
            Rect::new(10.0, 10.0, 100.0, 50.0),
            Outline::Rounded { radius: 20.0 },
        )
        .fill(Fill::Solid(Color::token(codehud_theme::Rgba {
            r: 16,
            g: 18,
            b: 24,
            a: 1.0,
        })))
    }

    #[test]
    fn test_instances_draw_outer_shadows_first_and_inset_ones_over_the_fill() {
        let shape = plate()
            .shadow(BoxShadow::ring(Color::TRANSPARENT, 1.0))
            .shadow(BoxShadow::rim(Color::TRANSPARENT, 2.0));
        let mut out = Vec::new();

        instances(
            &shape,
            Space {
                scale: 2.0,
                offset: Point::default(),
            },
            &mut out,
        );

        let modes: Vec<f32> = out.iter().map(|instance| instance.params[0]).collect();
        assert_eq!(modes, [MODE_OUTER, MODE_SOLID, MODE_INSET]);
        assert_eq!(out[0].shape[2], 4.0, "the rim's spread is in physical px");
    }

    #[test]
    fn test_mask_instance_covers_the_box_in_white_at_its_opacity() {
        let shape = plate()
            .shadow(BoxShadow::rim(Color::TRANSPARENT, 2.0))
            .opacity(0.5)
            .glass();

        let instance = mask_instance(
            &shape,
            Space {
                scale: 2.0,
                offset: Point::default(),
            },
        );

        assert_eq!(instance.params[..2], [MODE_SOLID, 0.5]);
        assert_eq!(instance.color0, [1.0; 4]);
        assert_eq!(instance.rect, [20.0, 20.0, 200.0, 100.0]);
    }

    #[test]
    fn test_outer_shadow_quads_reach_three_sigma_past_their_offset() {
        let shape = plate().shadow(BoxShadow {
            color: Color::TRANSPARENT,
            offset: Point::new(0.0, 16.0),
            blur: 36.0,
            spread: 0.0,
            inset: false,
            dash: None,
        });
        let mut out = Vec::new();

        instances(
            &shape,
            Space {
                scale: 1.0,
                offset: Point::default(),
            },
            &mut out,
        );

        let [_, y, _, height] = out[0].quad;
        assert!(y + height >= 10.0 + 50.0 + 16.0 + 54.0);
    }

    #[test]
    fn test_a_dashed_ring_carries_its_dashes_in_physical_px() {
        let dash = Dash {
            length: 3.0,
            gap: 2.0,
        };
        let shape = plate().shadow(BoxShadow::dashed_ring(Color::WHITE, 1.0, dash));
        let mut out = Vec::new();

        instances(
            &shape,
            Space {
                scale: 2.0,
                offset: Point::default(),
            },
            &mut out,
        );

        let ring = out
            .iter()
            .find(|instance| instance.params[0] == MODE_INSET)
            .expect("the ring's quad");
        assert_eq!(ring.gradient, [6.0, 4.0, 0.0, 0.0]);
    }
}
