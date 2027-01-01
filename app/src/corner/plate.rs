use std::ptr::NonNull;

use anyhow::{Context as _, Result};
use codehud_core::{
    corner::{Backing, Look, Size},
    theme::{self, DESIGNS, DesignId, IconWeight, Theme, Tokens, text},
};
use codehud_render::{
    Align, Blob, Color, Frame, FrameStatus, Gloss, Gpu, Icon, IconRun, Jelly, JellyStyle,
    JellyTone, Outline, Plate, PlateRecipe, Point, Rect, Renderer, Scene, Shape, TextBlock,
    TextOptions, WindowTarget,
};
use objc2::rc::Retained;
use objc2_app_kit::NSView;
use objc2_foundation::NSLocale;
use raw_window_handle::{
    AppKitDisplayHandle, AppKitWindowHandle, RawDisplayHandle, RawWindowHandle,
};
use winit::dpi::PhysicalSize;

/// Draws the corner window's scene with codehud-render into the panel's plate view: wgpu on
/// Metal, with an alpha mode Core Animation composites.
pub(crate) struct PlateView {
    renderer: Renderer,
    target: WindowTarget,
    gpu: Gpu,
    faces: (Theme, DesignId),
    _view: Retained<NSView>,
}

impl PlateView {
    /// A renderer drawing into `view`, `size` pixels, with the faces of `theme` and `design`.
    ///
    /// # Errors
    /// Fails when no adapter, device, surface format or compositing alpha mode is available.
    pub(crate) fn new(
        view: Retained<NSView>,
        size: PhysicalSize<u32>,
        theme: Theme,
        design: DesignId,
    ) -> Result<Self> {
        let instance = Gpu::instance();
        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(RawDisplayHandle::AppKit(AppKitDisplayHandle::new())),
            raw_window_handle: RawWindowHandle::AppKit(AppKitWindowHandle::new(
                NonNull::from(&*view).cast(),
            )),
        };
        // SAFETY: the surface draws into `view`, which this type keeps alive and drops last.
        let surface =
            unsafe { instance.create_surface_unsafe(target) }.context("creating the surface")?;
        let gpu = Gpu::for_surface(instance, &surface).context("opening the GPU")?;
        let target = WindowTarget::new(&gpu, surface, size.width, size.height)
            .context("configuring the surface")?;
        let faces = (theme, design);
        let renderer = renderer(&gpu, faces);
        Ok(Self {
            renderer,
            target,
            gpu,
            faces,
            _view: view,
        })
    }

    /// The adapter and surface setup chosen, for the log.
    pub(crate) fn report(&self) -> &str {
        self.target.report()
    }

    /// Fits the surface to the window's new size in pixels.
    pub(crate) fn resize(&mut self, size: PhysicalSize<u32>) {
        self.target.resize(&self.gpu, size.width, size.height);
    }

    /// The renderer, which lays text out as its next frame draws it.
    pub(crate) fn text(&mut self) -> &mut Renderer {
        &mut self.renderer
    }

    /// Draws `scene`, built for `theme` and `design`, every size times `content_scale` (the
    /// HUD size times the couch scale) and the display's `backing_scale`, and presents it.
    ///
    /// # Errors
    /// Fails on a surface validation error or when the text cannot be drawn.
    pub(crate) fn draw(
        &mut self,
        scene: &Scene,
        theme: Theme,
        design: DesignId,
        content_scale: f64,
        backing_scale: f64,
    ) -> Result<FrameStatus> {
        if self.faces != (theme, design) {
            self.faces = (theme, design);
            self.renderer = renderer(&self.gpu, self.faces);
        }
        let frame = Frame {
            scale: (content_scale * backing_scale) as f32,
            content_scale: content_scale as f32,
            clear: Color::TRANSPARENT,
        };
        Ok(self
            .renderer
            .draw_window(&self.gpu, &mut self.target, scene, &frame)?)
    }
}

fn renderer(gpu: &Gpu, (theme, design): (Theme, DesignId)) -> Renderer {
    let tokens = theme::tokens(theme, design);
    let options = TextOptions::for_tokens(tokens, &preferred_locale(), true);
    Renderer::new(gpu, tokens, &options)
}

/// The first of the system's preferred languages, which picks Chinese or Japanese forms for Han
/// text.
fn preferred_locale() -> String {
    NSLocale::preferredLanguages()
        .firstObject()
        .map_or_else(|| "en-US".to_owned(), |language| language.to_string())
}

/// The plate filling `content` (the window in logical px at 100%, rim included) in `design`'s
/// recipe: glass where the system's glass backs it, else the design's own.
pub(crate) fn plate_scene(look: &Look, design: DesignId, content: Size) -> Scene {
    let tokens = theme::tokens(look.theme, design);
    let info = &DESIGNS[design as usize];
    let rim = look.plate.rim_width;
    let rect = Rect::new(
        rim as f32,
        rim as f32,
        (content.width - 2.0 * rim) as f32,
        (content.height - 2.0 * rim) as f32,
    );
    let recipe = PlateRecipe::for_design(info, look.backing == Backing::Glass);
    let mut scene = Scene::new();
    scene.push(Plate { rect, recipe }.shape(tokens, info));
    scene
}

/// A sample of the renderer on the plate for `codehud corner`: Jelly orbit's hub, five answer
/// drops on the fan with the first aimed, the bridge, and a status line. Sample layout only;
/// each design places its ring in M5.1.
pub(crate) fn add_sample(scene: &mut Scene, look: &Look, design: DesignId, content: Size) {
    let tokens = theme::tokens(look.theme, design);
    let slot = tokens.density.comfortable.slot;
    let ring = tokens.density.comfortable.ring_radius;
    let center = Point::new(content.width as f32 - slot, content.height as f32 - slot);
    let hub = Blob {
        center,
        radius: slot * tokens.hud.jelly.hub_size / 2.0,
        stops: JellyTone::Hub.stops(tokens),
    };
    let drops = fan(tokens, center, slot, ring);
    let mut blobs = vec![hub];
    blobs.extend(Jelly::bridge(tokens, slot, &hub, &drops[0], hub.stops));
    blobs.extend(drops.iter().copied());
    scene.push(Jelly {
        blobs,
        style: JellyStyle::new(tokens, slot),
    });
    let label = tokens.type_.label.md;
    let line = label.size * tokens.font.xheight.reference / label.x_height * label.line_height;
    for (index, drop) in drops.iter().enumerate() {
        scene.push(
            Shape::new(
                Rect::centered(drop.center, drop.radius * 2.0),
                Outline::Circle,
            )
            .gloss(Gloss::jelly(tokens)),
        );
        let ink = if index == 0 {
            tokens.hud.jelly.needs.ink
        } else {
            tokens.hud.jelly.option.ink
        };
        scene.push(TextBlock {
            text: (index + 1).to_string(),
            style: label,
            color: Color::token(ink),
            origin: Point::new(drop.center.x - slot / 2.0, drop.center.y - line / 2.0),
            width: Some(slot),
            align: Align::Center,
        });
    }
    scene.push(IconRun {
        icon: Icon::BellRinging,
        weight: DESIGNS[design as usize].icon_weight,
        rect: Rect::centered(center, tokens.icon.size.lg),
        color: Color::token(tokens.color.status.needs.fg),
    });
    let padding = tokens.density.comfortable.card_padding;
    scene.push(IconRun {
        icon: Icon::BellRinging,
        weight: IconWeight::Fill,
        rect: Rect::new(padding, padding, tokens.icon.size.sm, tokens.icon.size.sm),
        color: Color::token(tokens.color.status.needs.fg),
    });
    scene.push(TextBlock {
        text: text::status_needs().to_owned(),
        style: label,
        color: Color::token(tokens.color.status.needs.fg),
        origin: Point::new(
            padding + tokens.icon.size.sm + tokens.space.inline.xs,
            padding,
        ),
        width: None,
        align: Align::Start,
    });
}

/// Five answer drops on the prototype's fan (186 to 264 degrees), the first aimed: scaled by
/// `motion.aim-scale`, stepped out by `hud.jelly.reach.answer`, in the needs colors.
fn fan(tokens: &Tokens, center: Point, slot: f32, ring: f32) -> Vec<Blob> {
    let count = 5;
    (0..count)
        .map(|index| {
            let aimed = index == 0;
            let degrees = 186.0 + index as f32 * 78.0 / (count - 1) as f32;
            let reach = if aimed {
                tokens.hud.jelly.reach.answer * slot
            } else {
                0.0
            };
            let scale = if aimed { tokens.motion.aim_scale } else { 1.0 };
            let radians = degrees.to_radians();
            Blob {
                center: Point::new(
                    center.x + (ring + reach) * radians.cos(),
                    center.y + (ring + reach) * radians.sin(),
                ),
                radius: slot / 2.0 * scale,
                stops: if aimed {
                    JellyTone::Needs.stops(tokens)
                } else {
                    JellyTone::Option.stops(tokens)
                },
            }
        })
        .collect()
}
