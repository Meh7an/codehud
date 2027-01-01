use std::mem;

use codehud_theme::Tokens;
use glyphon::{Buffer, Cache, ColorMode, Metrics, Resolution, TextAtlas, TextRenderer, Viewport};
use wgpu::util::DeviceExt;

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
use crate::shared_target::SharedTarget;
use crate::{
    Error, Result,
    color::Color,
    gpu::Gpu,
    icons::Icons,
    jelly::{BLUR_FORMAT, Jelly, JellyPipelines},
    layer::{Compositor, Turn},
    scene::{Item, Layer, Point, Rect, Scene, Size, Space},
    shape::{self, Instance, ShapePipeline},
    target::{FRAME_FORMAT, FrameStatus, OffscreenTarget, WindowTarget},
    text::{IconRun, Key, MeasureText, Sizing, TextBlock, TextEngine, TextOptions},
    text_layout::TextLayout,
};

/// How one frame maps the scene onto its target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// Physical px per logical px: the display's backing scale times the HUD's size and couch
    /// scale.
    pub scale: f32,
    /// The HUD's size and couch scale alone, against which the x-height floor holds (D016).
    pub content_scale: f32,
    /// What the target is cleared to first.
    pub clear: Color,
}

/// Draws scenes with one set of pipelines, a glyph atlas and the active design's faces.
pub struct Renderer {
    shapes: ShapePipeline,
    jelly: JellyPipelines,
    layers: Compositor,
    blits: Vec<(wgpu::TextureFormat, Compositor)>,
    text: TextEngine,
    sizing: Sizing,
    icons: Icons,
    glyph_cache: Cache,
    atlas: TextAtlas,
    viewports: Vec<Viewport>,
    text_renderers: Vec<TextRenderer>,
    empty: Buffer,
    pool: Pool,
    used_viewports: usize,
    used_text_renderers: usize,
    glass_blur: f32,
}

/// What a pass over a scene draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pass {
    /// Everything, in color.
    Color,
    /// Only how much of each px glass covers, in every channel.
    Mask,
}

/// One draw of a scene's main pass, in order.
enum Step {
    Shapes { instances: wgpu::Buffer, count: u32 },
    Text { renderer: usize },
    Jelly(wgpu::BindGroup),
    Layer(wgpu::BindGroup),
}

/// What a scene has gathered since its last flush.
#[derive(Default)]
struct Batch {
    instances: Vec<Instance>,
    texts: Vec<(Key, Point, Color)>,
    icons: Vec<IconRun>,
}

impl Renderer {
    /// A renderer for `tokens` (the HUD's theme and the active design) whose text uses
    /// `options`.
    #[must_use]
    pub fn new(gpu: &Gpu, tokens: &Tokens, options: &TextOptions) -> Self {
        let device = &gpu.device;
        let glyph_cache = Cache::new(device);
        let atlas = TextAtlas::with_color_mode(
            device,
            &gpu.queue,
            &glyph_cache,
            FRAME_FORMAT,
            ColorMode::Web,
        );
        Self {
            shapes: ShapePipeline::new(device, FRAME_FORMAT),
            jelly: JellyPipelines::new(device, FRAME_FORMAT),
            layers: Compositor::new(device, FRAME_FORMAT, true),
            blits: Vec::new(),
            text: TextEngine::new(options, tokens),
            sizing: Sizing::new(tokens),
            icons: Icons::default(),
            glyph_cache,
            atlas,
            viewports: Vec::new(),
            text_renderers: Vec::new(),
            empty: Buffer::new_empty(Metrics::new(1.0, 1.0)),
            pool: Pool::default(),
            used_viewports: 0,
            used_text_renderers: 0,
            glass_blur: tokens.hud.glass.blur,
        }
    }

    /// Draws `scene` into `target`, and its glass mask when the target has one, and waits for
    /// nothing; read it back with [`OffscreenTarget::read`].
    ///
    /// # Errors
    /// Fails when glyphon cannot prepare or draw the text.
    pub fn draw_offscreen(
        &mut self,
        gpu: &Gpu,
        target: &OffscreenTarget,
        scene: &Scene,
        frame: &Frame,
    ) -> Result<()> {
        self.begin_frame();
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        if target.mask() {
            self.draw_into(
                gpu,
                &mut encoder,
                scene,
                frame,
                &target.view(),
                FRAME_FORMAT,
                target.size(),
                true,
            )?;
        } else {
            let space = Space {
                scale: frame.scale,
                offset: Point::default(),
            };
            self.render_scene(
                gpu,
                &mut encoder,
                &target.view(),
                target.size(),
                scene,
                space,
                frame,
                frame.clear,
                Pass::Color,
            )?;
        }
        gpu.queue.submit([encoder.finish()]);
        self.end_frame();
        Ok(())
    }

    /// The standard deviation of the blur behind glass in `frame`, in its physical px: what a
    /// frame with glass sends as `Command::Ready`'s `blur`.
    #[must_use]
    pub fn glass_blur(&self, frame: &Frame) -> u32 {
        (self.glass_blur * frame.scale).round() as u32
    }

    /// Draws `scene` into the window's next drawable and presents it.
    ///
    /// # Errors
    /// Fails on a surface validation error or when glyphon cannot prepare or draw the text.
    pub fn draw_window(
        &mut self,
        gpu: &Gpu,
        target: &mut WindowTarget,
        scene: &Scene,
        frame: &Frame,
    ) -> Result<FrameStatus> {
        let drawable = match target.acquire(gpu)? {
            Ok(drawable) => drawable,
            Err(status) => return Ok(status),
        };
        self.begin_frame();
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        let surface_view = drawable
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.draw_into(
            gpu,
            &mut encoder,
            scene,
            frame,
            &surface_view,
            target.format(),
            target.size(),
            false,
        )?;
        gpu.queue.submit([encoder.finish()]);
        gpu.queue.present(drawable);
        self.end_frame();
        Ok(FrameStatus::Drawn)
    }

    /// Draws `scene` into the next free slot of `target` and returns that frame's number, or
    /// `None` while the game still holds every slot (draw again after
    /// [`SharedTarget::release`]). Tell the game once [`SharedTarget::poll_ready`] gives the
    /// frame. Glass plates need a target with the mask; without one the game shows unblurred
    /// behind them.
    ///
    /// # Errors
    /// Fails when glyphon cannot prepare or draw the text, or the system refuses to take the
    /// slot back from the game or hand it over.
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    pub fn draw_shared(
        &mut self,
        gpu: &Gpu,
        target: &mut SharedTarget,
        scene: &Scene,
        frame: &Frame,
    ) -> Result<Option<u64>> {
        let Some(number) = target.next_frame() else {
            return Ok(None);
        };
        self.begin_frame();
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        let slot_view = target.view(number);
        let mask = target.mask();
        self.draw_into(
            gpu,
            &mut encoder,
            scene,
            frame,
            &slot_view,
            target.format(),
            target.size(),
            mask,
        )?;
        target.record(&mut encoder, number);
        target.begin(gpu, number)?;
        gpu.queue.submit([encoder.finish()]);
        let blur = if mask && scene.has_glass() {
            self.glass_blur(frame)
        } else {
            0
        };
        target.finish(gpu, number, blur)?;
        self.end_frame();
        Ok(Some(number))
    }

    /// Draws `scene` into a pooled frame and copies it into `view`, a target of `format` whose
    /// top `size` physical px take it; with `mask`, the glass mask is drawn too and copied into
    /// as many rows again under it.
    #[allow(clippy::too_many_arguments)]
    fn draw_into(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        scene: &Scene,
        frame: &Frame,
        view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        mask: bool,
    ) -> Result<()> {
        let passes: &[Pass] = if mask {
            &[Pass::Color, Pass::Mask]
        } else {
            &[Pass::Color]
        };
        let space = Space {
            scale: frame.scale,
            offset: Point::default(),
        };
        let mut views = Vec::with_capacity(passes.len());
        for pass in passes {
            let pass_view = self.view(&gpu.device, FRAME_FORMAT, size);
            let clear = match pass {
                Pass::Color => frame.clear,
                Pass::Mask => Color::TRANSPARENT,
            };
            self.render_scene(
                gpu, encoder, &pass_view, size, scene, space, frame, clear, *pass,
            )?;
            views.push(pass_view);
        }
        let blit = self.blit(gpu, format);
        let canvas = (size.0, size.1 * passes.len() as u32);
        let groups: Vec<wgpu::BindGroup> = views
            .iter()
            .enumerate()
            .map(|(row, pass_view)| {
                let top = (size.1 as usize * row) as f32;
                let quad = Rect::new(0.0, top, size.0 as f32, size.1 as f32);
                self.blits[blit]
                    .1
                    .bind(&gpu.device, pass_view, quad, canvas, 1.0, Turn::NONE)
            })
            .collect();
        let mut pass = begin_pass(encoder, view, Color::TRANSPARENT, "present");
        for group in &groups {
            self.blits[blit].1.draw(&mut pass, group);
        }
        Ok(())
    }

    fn begin_frame(&mut self) {
        self.used_viewports = 0;
        self.used_text_renderers = 0;
        self.pool.recycle();
    }

    fn end_frame(&mut self) {
        self.atlas.trim();
        self.text.trim();
    }

    fn blit(&mut self, gpu: &Gpu, format: wgpu::TextureFormat) -> usize {
        if let Some(index) = self
            .blits
            .iter()
            .position(|(candidate, _)| *candidate == format)
        {
            return index;
        }
        self.blits
            .push((format, Compositor::new(&gpu.device, format, false)));
        self.blits.len() - 1
    }

    #[allow(clippy::too_many_arguments)]
    fn render_scene(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        size: (u32, u32),
        scene: &Scene,
        space: Space,
        frame: &Frame,
        clear: Color,
        pass: Pass,
    ) -> Result<()> {
        let viewport = self.take_viewport(gpu, size);
        let shape_viewport = self.shapes.viewport(&gpu.device, size);
        let mut steps = Vec::new();
        let mut batch = Batch::default();
        for item in scene.items() {
            match (pass, item) {
                (Pass::Mask, Item::Shape(shape)) if shape.glass => {
                    batch.instances.push(shape::mask_instance(shape, space));
                }
                (Pass::Mask, Item::Layer(layer)) if layer.scene.has_glass() => {
                    flush_shapes(gpu, &mut batch, &mut steps);
                    let group =
                        self.prepare_layer(gpu, encoder, layer, space, size, frame, pass)?;
                    steps.push(Step::Layer(group));
                }
                (Pass::Mask, _) => {}
                (Pass::Color, Item::Shape(shape)) => {
                    self.flush_text(gpu, viewport, &mut batch, space, &mut steps)?;
                    shape::instances(shape, space, &mut batch.instances);
                }
                (Pass::Color, Item::Text(block)) => {
                    flush_shapes(gpu, &mut batch, &mut steps);
                    let key = self.text.key(block, &self.sizing, frame.content_scale);
                    batch.texts.push((key, block.origin, block.color));
                }
                (Pass::Color, Item::Icon(icon)) => {
                    flush_shapes(gpu, &mut batch, &mut steps);
                    batch.icons.push(*icon);
                }
                (Pass::Color, Item::Jelly(jelly)) => {
                    self.flush(gpu, viewport, &mut batch, space, &mut steps)?;
                    let group = self.prepare_jelly(gpu, encoder, jelly, space, size);
                    steps.push(Step::Jelly(group));
                }
                (Pass::Color, Item::Layer(layer)) => {
                    self.flush(gpu, viewport, &mut batch, space, &mut steps)?;
                    let group =
                        self.prepare_layer(gpu, encoder, layer, space, size, frame, pass)?;
                    steps.push(Step::Layer(group));
                }
            }
        }
        self.flush(gpu, viewport, &mut batch, space, &mut steps)?;

        let mut pass = begin_pass(encoder, view, clear, "scene");
        for step in &steps {
            match step {
                Step::Shapes { instances, count } => {
                    self.shapes
                        .draw(&mut pass, &shape_viewport, instances, *count);
                }
                Step::Text { renderer } => self.text_renderers[*renderer]
                    .render(&self.atlas, &self.viewports[viewport], &mut pass)
                    .map_err(|error| Error::Text(error.to_string()))?,
                Step::Jelly(group) => self.jelly.place(&mut pass, group),
                Step::Layer(group) => self.layers.draw(&mut pass, group),
            }
        }
        Ok(())
    }

    fn flush(
        &mut self,
        gpu: &Gpu,
        viewport: usize,
        batch: &mut Batch,
        space: Space,
        steps: &mut Vec<Step>,
    ) -> Result<()> {
        flush_shapes(gpu, batch, steps);
        self.flush_text(gpu, viewport, batch, space, steps)
    }

    fn flush_text(
        &mut self,
        gpu: &Gpu,
        viewport: usize,
        batch: &mut Batch,
        space: Space,
        steps: &mut Vec<Step>,
    ) -> Result<()> {
        if batch.texts.is_empty() && batch.icons.is_empty() {
            return Ok(());
        }
        let renderer = self.take_text_renderer(gpu);
        self.text.prepare(
            &mut self.text_renderers[renderer],
            gpu,
            &mut self.atlas,
            &self.viewports[viewport],
            &batch.texts,
            &batch.icons,
            space,
            &mut self.icons,
            &self.empty,
        )?;
        batch.texts.clear();
        batch.icons.clear();
        steps.push(Step::Text { renderer });
        Ok(())
    }

    fn take_viewport(&mut self, gpu: &Gpu, size: (u32, u32)) -> usize {
        if self.used_viewports == self.viewports.len() {
            self.viewports
                .push(Viewport::new(&gpu.device, &self.glyph_cache));
        }
        let index = self.used_viewports;
        self.used_viewports += 1;
        self.viewports[index].update(
            &gpu.queue,
            Resolution {
                width: size.0,
                height: size.1,
            },
        );
        index
    }

    fn take_text_renderer(&mut self, gpu: &Gpu) -> usize {
        if self.used_text_renderers == self.text_renderers.len() {
            self.text_renderers.push(TextRenderer::new(
                &mut self.atlas,
                &gpu.device,
                wgpu::MultisampleState::default(),
                None,
            ));
        }
        self.used_text_renderers += 1;
        self.used_text_renderers - 1
    }

    /// Draws `layer`'s scene into its own texture with `pass` and gives the bind group that
    /// places it.
    #[allow(clippy::too_many_arguments)]
    fn prepare_layer(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        layer: &Layer,
        space: Space,
        size: (u32, u32),
        frame: &Frame,
        pass: Pass,
    ) -> Result<wgpu::BindGroup> {
        let scale = space.scale * layer.raster_scale;
        let texture_size = pixels(gpu, layer.bounds.width * scale, layer.bounds.height * scale);
        let texture = self.pool.take(&gpu.device, FRAME_FORMAT, texture_size);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let inner = Space {
            scale,
            offset: Point::new(layer.bounds.x, layer.bounds.y),
        };
        self.render_scene(
            gpu,
            encoder,
            &view,
            texture_size,
            &layer.scene,
            inner,
            frame,
            Color::TRANSPARENT,
            pass,
        )?;
        let corner = layer
            .transform
            .apply(Point::new(layer.bounds.x, layer.bounds.y));
        let (x, y) = space.point(corner);
        let grown = layer.transform.scale * space.scale;
        let quad = Rect::new(
            x,
            y,
            layer.bounds.width * grown,
            layer.bounds.height * grown,
        );
        let turn = Turn {
            pivot: space.point(layer.transform.pivot()),
            radians: layer.transform.rotation,
        };
        Ok(self
            .layers
            .bind(&gpu.device, &view, quad, size, layer.opacity, turn))
    }

    /// Runs the jelly's blob, blur, goo and shadow passes and gives the bind group that places
    /// the result.
    fn prepare_jelly(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        jelly: &Jelly,
        space: Space,
        size: (u32, u32),
    ) -> wgpu::BindGroup {
        let device = &gpu.device;
        let reach = space.rect(jelly.reach());
        let left = reach.x.floor();
        let top = reach.y.floor();
        let region_size = pixels(
            gpu,
            (reach.x + reach.width).ceil() - left,
            (reach.y + reach.height).ceil() - top,
        );
        let region = Rect::new(left, top, region_size.0 as f32, region_size.1 as f32);
        let local = Space {
            scale: space.scale,
            offset: Point::new(
                space.offset.x + left / space.scale,
                space.offset.y + top / space.scale,
            ),
        };

        let mut instances = Vec::new();
        for blob in jelly.shapes() {
            shape::instances(&blob, local, &mut instances);
        }
        let blobs = self.view(device, FRAME_FORMAT, region_size);
        {
            let viewport = self.shapes.viewport(device, region_size);
            let buffer = instance_buffer(device, &instances);
            let mut pass = begin_pass(encoder, &blobs, Color::TRANSPARENT, "jelly blobs");
            self.shapes
                .draw(&mut pass, &viewport, &buffer, instances.len() as u32);
        }
        let style = &jelly.style;
        let across = self.view(device, BLUR_FORMAT, region_size);
        let blurred = self.view(device, BLUR_FORMAT, region_size);
        let goo_sigma = style.blur * space.scale;
        self.jelly.blur(
            device,
            encoder,
            &blobs,
            &across,
            [1.0, 0.0],
            goo_sigma,
            true,
        );
        self.jelly.blur(
            device,
            encoder,
            &across,
            &blurred,
            [0.0, 1.0],
            goo_sigma,
            false,
        );
        let body = self.view(device, FRAME_FORMAT, region_size);
        self.jelly
            .goo(device, encoder, &blobs, &blurred, &body, style, space.scale);
        let shadow_across = self.view(device, BLUR_FORMAT, region_size);
        let shadow = self.view(device, BLUR_FORMAT, region_size);
        let shadow_sigma = style.shadow_blur * 0.5 * space.scale;
        self.jelly.blur(
            device,
            encoder,
            &body,
            &shadow_across,
            [1.0, 0.0],
            shadow_sigma,
            false,
        );
        self.jelly.blur(
            device,
            encoder,
            &shadow_across,
            &shadow,
            [0.0, 1.0],
            shadow_sigma,
            false,
        );
        self.jelly
            .placement(device, &body, &shadow, region, size, style, space.scale)
    }

    fn view(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: (u32, u32),
    ) -> wgpu::TextureView {
        self.pool
            .take(device, format, size)
            .create_view(&wgpu::TextureViewDescriptor::default())
    }
}

impl MeasureText for Renderer {
    /// The size the renderer lays `block` out at; the next frame draws that layout.
    fn measure_text(&mut self, block: &TextBlock, content_scale: f32) -> Size {
        self.text.measure(block, &self.sizing, content_scale)
    }

    /// The layout the renderer draws `block` with in the next frame.
    fn text_layout(&mut self, block: &TextBlock, content_scale: f32) -> TextLayout {
        self.text.layout(block, &self.sizing, content_scale)
    }
}

fn flush_shapes(gpu: &Gpu, batch: &mut Batch, steps: &mut Vec<Step>) {
    if batch.instances.is_empty() {
        return;
    }
    let instances = mem::take(&mut batch.instances);
    steps.push(Step::Shapes {
        instances: instance_buffer(&gpu.device, &instances),
        count: instances.len() as u32,
    });
}

fn instance_buffer(device: &wgpu::Device, instances: &[Instance]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("shape instances"),
        contents: bytemuck::cast_slice(instances),
        usage: wgpu::BufferUsages::VERTEX,
    })
}

/// A texture size of at least one px, within the device's limit.
fn pixels(gpu: &Gpu, width: f32, height: f32) -> (u32, u32) {
    let limit = gpu.device.limits().max_texture_dimension_2d;
    let fit = |length: f32| (length.ceil().max(1.0) as u32).min(limit);
    (fit(width), fit(height))
}

fn begin_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    clear: Color,
    label: &str,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(clear.wgpu()),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

/// Textures kept from one frame to the next: a frame takes what the last one used before it
/// makes new ones, and drops what it did not take.
#[derive(Default)]
struct Pool {
    free: Vec<Pooled>,
    used: Vec<Pooled>,
}

struct Pooled {
    format: wgpu::TextureFormat,
    size: (u32, u32),
    texture: wgpu::Texture,
}

impl Pool {
    fn take(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: (u32, u32),
    ) -> wgpu::Texture {
        let pooled = match self
            .free
            .iter()
            .position(|pooled| pooled.format == format && pooled.size == size)
        {
            Some(index) => self.free.swap_remove(index),
            None => Pooled {
                format,
                size,
                texture: device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("pooled"),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                }),
            },
        };
        let texture = pooled.texture.clone();
        self.used.push(pooled);
        texture
    }

    fn recycle(&mut self) {
        self.free = mem::take(&mut self.used);
    }
}
