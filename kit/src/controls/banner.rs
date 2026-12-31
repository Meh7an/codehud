use std::any::Any;

use accesskit::{Action, Live, Node, NodeId, Role};
use codehud_render::{
    Align, BoxShadow, Color, Fill, Icon, MeasureText, Outline, Point, Rect, Scene, Shape, Size,
    TextBlock,
};

use super::{cursor_outline, icon, measure_line, spinner};
use crate::{
    control::{Control, Outcome, Paint, access_rect},
    look::Look,
    state::Status,
};

/// A status banner: an icon and a message on `color.surface.sunken`, growing with its text
/// up to `size.banner.max-width`. Working it shows the spinner, done it reads in the done
/// color with a check, an error reads in the danger color in a danger ring. It takes the
/// keyboard's focus only (D097); a banner with an action leaves room at its end for its
/// owner's button.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusBanner {
    message: String,
    icon: Icon,
    status: Status,
    action: Option<Size>,
    rect: Rect,
    text: Rect,
    icon_at: Point,
    action_at: Option<Rect>,
}

impl StatusBanner {
    /// A banner reading `message` beside `icon` (shown while ready or failed).
    #[must_use]
    pub fn new(message: impl Into<String>, icon: Icon) -> Self {
        Self {
            message: message.into(),
            icon,
            status: Status::Ready,
            action: None,
            rect: Rect::default(),
            text: Rect::default(),
            icon_at: Point::default(),
            action_at: None,
        }
    }

    /// Changes the message and icon; place it again after.
    pub fn set_message(&mut self, message: impl Into<String>, icon: Icon) {
        self.message = message.into();
        self.icon = icon;
    }

    /// Leaves room for a button of `size` at its end, such as Allow input capture (D052).
    pub fn set_action(&mut self, size: Option<Size>) {
        self.action = size;
    }

    /// Where its owner places the button it left room for.
    #[must_use]
    pub fn action_rect(&self) -> Option<Rect> {
        self.action_at
    }

    /// The width the message may take, inside `outer` wide.
    fn text_room(&self, look: &Look, outer: f32) -> f32 {
        let tokens = look.tokens;
        let action = self
            .action
            .map_or(0.0, |size| size.width + tokens.space.inline.sm);
        (outer
            - 2.0 * tokens.space.inset.sm
            - tokens.icon.size.sm
            - tokens.space.inline.sm
            - action)
            .max(1.0)
    }

    fn message_size(&self, look: &Look, text: &mut dyn MeasureText, room: f32) -> Size {
        let tokens = look.tokens;
        let single = measure_line(text, &self.message, tokens.type_.caption.md);
        if single.width <= room {
            return single;
        }
        text.measure_text(
            &self.block(look, Point::default(), room, Color::TRANSPARENT),
            1.0,
        )
    }

    fn block(&self, look: &Look, origin: Point, width: f32, color: Color) -> TextBlock {
        TextBlock {
            text: self.message.clone(),
            style: look.tokens.type_.caption.md,
            color,
            origin,
            width: Some(width),
            align: Align::Start,
        }
    }

    fn outer(&self, look: &Look, text_width: f32) -> f32 {
        let tokens = look.tokens;
        let action = self
            .action
            .map_or(0.0, |size| size.width + tokens.space.inline.sm);
        2.0 * tokens.space.inset.sm
            + tokens.icon.size.sm
            + tokens.space.inline.sm
            + text_width
            + action
    }
}

impl Control for StatusBanner {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        let room = self.text_room(look, tokens.size.banner.max_width);
        let message = self.message_size(look, text, room);
        let inner = message
            .height
            .max(tokens.icon.size.sm)
            .max(self.action.map_or(0.0, |size| size.height));
        Size::new(
            self.outer(look, message.width),
            inner + 2.0 * tokens.space.inset.xs,
        )
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        let tokens = look.tokens;
        self.rect = rect;
        let room = self.text_room(look, rect.width);
        let message = self.message_size(look, text, room);
        let middle = rect.y + rect.height / 2.0;
        let icon_size = tokens.icon.size.sm;
        let left = rect.x + tokens.space.inset.sm;
        self.icon_at = Point::new(left, middle - icon_size / 2.0);
        let text_left = left + icon_size + tokens.space.inline.sm;
        self.text = Rect::new(
            text_left,
            middle - message.height / 2.0,
            room,
            message.height,
        );
        self.action_at = self.action.map(|size| {
            Rect::new(
                rect.x + rect.width - tokens.space.inset.sm - size.width,
                middle - size.height / 2.0,
                size.width,
                size.height,
            )
        });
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

    fn activate(&mut self, _part: usize) -> Outcome {
        Outcome::Unchanged
    }

    fn takes_aim(&self) -> bool {
        false
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let colors = &tokens.color;
        let radius = tokens.radius.control;
        let ink = Color::token(match self.status {
            Status::Error => colors.status.danger.fg,
            Status::Done => colors.status.done.fg,
            _ => colors.fg.default,
        });
        let mut shape = Shape::new(self.rect, Outline::Rounded { radius })
            .fill(Fill::Solid(Color::token(colors.surface.sunken)));
        if self.status == Status::Error {
            shape = shape.shadow(BoxShadow::ring(
                Color::token(colors.status.danger.mark),
                tokens.border.width.thin,
            ));
        }
        scene.push(shape);
        let size = tokens.icon.size.sm;
        match self.status {
            Status::Working => spinner(
                scene,
                Rect::new(self.icon_at.x, self.icon_at.y, size, size),
                ink,
                paint.spin(),
            ),
            Status::Done => scene.push(icon(Icon::CheckCircle, self.icon_at, size, ink)),
            _ => scene.push(icon(self.icon, self.icon_at, size, ink)),
        }
        scene.push(self.block(
            look,
            Point::new(self.text.x, self.text.y),
            self.text.width,
            ink,
        ));
        cursor_outline(scene, self.rect, radius, paint.visual(0), look);
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let role = if self.status == Status::Error {
            Role::Alert
        } else {
            Role::Status
        };
        let mut node = Node::new(role);
        node.set_label(self.message.as_str());
        node.set_bounds(access_rect(self.rect));
        node.set_live(Live::Polite);
        if self.status == Status::Working {
            node.set_busy();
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
