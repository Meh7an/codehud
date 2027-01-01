use std::any::Any;

use accesskit::{Action, Invalid, Node, NodeId, Role};
use codehud_core::theme::Tokens;
use codehud_render::{
    Align, BoxShadow, Color, Fill, Icon, Layer, MeasureText, Outline, Point, Rect, Scene, Shape,
    Size, TextBlock, Transform,
};

use super::{cursor_outline, icon, line, measure_line, spinner};
use crate::{
    control::{Control, Outcome, Paint, access_rect, outline_reach, scaled},
    look::Look,
    state::Status,
};

/// A design gallery tile: its owner's live preview of one design over the design's name.
/// Working, the preview shows the spinner; failed, the preview stays empty and the note says
/// why; done (the design in use), the note reads with a check in the done color.
#[derive(Debug, Clone, PartialEq)]
pub struct DesignTile {
    name: String,
    preview: Scene,
    status: Status,
    note: Option<String>,
    rect: Rect,
    frame: Rect,
    name_height: f32,
}

impl DesignTile {
    /// The tile for the design `name`.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            preview: Scene::new(),
            status: Status::Ready,
            note: None,
            rect: Rect::default(),
            frame: Rect::default(),
            name_height: 0.0,
        }
    }

    /// The size of the preview, which its owner draws from (0, 0).
    #[must_use]
    pub fn preview_size(tokens: &Tokens) -> Size {
        Size::new(
            tokens.size.tile.width - 2.0 * tokens.dimension._4,
            tokens.size.tile.preview_height,
        )
    }

    /// Sets the preview, drawn in its own logical px from its top-left corner and clipped to
    /// [`Self::preview_size`].
    pub fn set_preview(&mut self, preview: Scene) {
        self.preview = preview;
    }

    /// Sets the line under the name: "In use", or why the preview failed.
    pub fn set_note(&mut self, note: Option<String>) {
        self.note = note;
    }

    fn shows_note(&self) -> bool {
        self.note.is_some() && matches!(self.status, Status::Error | Status::Done)
    }

    fn note_indent(&self, look: &Look) -> f32 {
        if self.status == Status::Done {
            look.tokens.icon.size.sm + look.tokens.space.inline.xs
        } else {
            0.0
        }
    }

    fn note_block(&self, look: &Look, origin: Point, width: f32) -> Option<TextBlock> {
        let note = self.note.as_deref().filter(|_| self.shows_note())?;
        let colors = &look.tokens.color;
        let color = if self.status == Status::Done {
            colors.status.done.fg
        } else {
            colors.status.danger.fg
        };
        Some(TextBlock {
            text: note.to_owned(),
            style: look.tokens.type_.caption.md,
            color: Color::token(color),
            origin,
            width: Some(width),
            align: Align::Start,
        })
    }

    fn inner_width(look: &Look) -> f32 {
        Self::preview_size(look.tokens).width
    }
}

impl Control for DesignTile {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        let inner = Self::inner_width(look);
        let name = measure_line(text, &self.name, tokens.type_.caption.md).height;
        let mut height = 2.0 * tokens.dimension._4
            + tokens.size.tile.preview_height
            + tokens.space.stack.xs
            + name;
        let indent = self.note_indent(look);
        if let Some(block) = self.note_block(look, Point::default(), inner - indent) {
            height += tokens.space.stack.xs + text.measure_text(&block, 1.0).height;
        }
        Size::new(tokens.size.tile.width, height)
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        let tokens = look.tokens;
        self.rect = rect;
        let pad = tokens.dimension._4;
        let size = Self::preview_size(tokens);
        self.frame = Rect::new(rect.x + pad, rect.y + pad, size.width, size.height);
        self.name_height = measure_line(text, &self.name, tokens.type_.caption.md).height;
    }

    fn rect(&self) -> Rect {
        self.rect
    }

    fn status(&self) -> Status {
        self.status
    }

    fn set_status(&mut self, status: Status) {
        self.status = status;
    }

    fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    fn activate(&mut self, _part: usize) -> Outcome {
        Outcome::Acted
    }

    fn scales_when_pressed(&self) -> bool {
        true
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let colors = &tokens.color;
        let visual = paint.visual(0);
        let rect = self.rect;
        let radius = tokens.radius.surface;
        let ring = if self.status == Status::Error {
            (colors.status.danger.mark, tokens.border.width.focus)
        } else if visual.pointer_over {
            (colors.border.default, tokens.border.width.focus)
        } else {
            (colors.border.subtle, tokens.border.width.thin)
        };
        let frame = self.frame;
        let name_top = frame.y + frame.height + tokens.space.stack.xs;
        scaled(scene, rect, outline_reach(look), paint.scale(0), |scene| {
            scene.push(
                Shape::new(rect, Outline::Rounded { radius })
                    .fill(Fill::Solid(Color::token(colors.surface.default)))
                    .shadow(BoxShadow::ring(Color::token(ring.0), ring.1)),
            );
            scene.push(
                Shape::new(
                    frame,
                    Outline::Rounded {
                        radius: tokens.radius.sm,
                    },
                )
                .fill(Fill::Solid(Color::token(colors.neutral._900))),
            );
            match self.status {
                Status::Working => {
                    let size = tokens.icon.size.md;
                    let at = Rect::new(
                        frame.x + (frame.width - size) / 2.0,
                        frame.y + (frame.height - size) / 2.0,
                        size,
                        size,
                    );
                    spinner(scene, at, Color::token(colors.neutral._100), paint.spin());
                }
                Status::Error => {}
                _ => scene.push(Layer {
                    bounds: Rect::new(0.0, 0.0, frame.width, frame.height),
                    scene: self.preview.clone(),
                    transform: Transform {
                        translate: Point::new(frame.x, frame.y),
                        ..Transform::IDENTITY
                    },
                    opacity: 1.0,
                    raster_scale: 1.0,
                }),
            }
            scene.push(line(
                &self.name,
                tokens.type_.caption.md,
                Color::token(colors.fg.default),
                Point::new(frame.x, name_top),
            ));
            let below = Point::new(
                frame.x + self.note_indent(look),
                name_top + self.name_height + tokens.space.stack.xs,
            );
            if let Some(block) = self.note_block(look, below, frame.width - self.note_indent(look))
            {
                if self.status == Status::Done {
                    let size = tokens.icon.size.sm;
                    scene.push(icon(
                        Icon::CheckCircle,
                        Point::new(frame.x, below.y),
                        size,
                        block.color,
                    ));
                }
                scene.push(block);
            }
            cursor_outline(scene, rect, radius, visual, look);
        });
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = Node::new(Role::Button);
        node.set_label(self.name.as_str());
        node.set_bounds(access_rect(self.rect));
        if let Some(note) = self.note.as_deref().filter(|_| self.shows_note()) {
            node.set_description(note);
        }
        match self.status {
            Status::Disabled => node.set_disabled(),
            Status::Working => node.set_busy(),
            Status::Error => node.set_invalid(Invalid::True),
            Status::Done => node.set_selected(true),
            Status::Ready => {}
        }
        if self.status.takes_input() {
            node.add_action(Action::Click);
        }
        node.add_action(Action::Focus);
        vec![(id, node)]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
