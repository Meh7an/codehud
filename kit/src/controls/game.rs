use std::any::Any;

use accesskit::{Action, Node, NodeId, Role};
use codehud_core::theme::{TypeStyle, text};
use codehud_render::{
    Align, BoxShadow, Color, Dash, Fill, Icon, MeasureText, Outline, Point, Rect, Scene, Shape,
    Size, TextBlock,
};

use super::{centered_top, cursor_outline, icon, line, measure_line};
use crate::{
    control::{Control, Outcome, Paint, access_rect, outline_reach, scaled},
    look::Look,
    state::Status,
};

/// A game's icon, `icon.size.lg` square (D056).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum GameIcon {
    /// No icon was found: a controller in a thin ring.
    #[default]
    Controller,
    /// The sheet's stand-in for the game's own picture, which arrives with M5.7.
    Sample,
}

/// Where a game stands, as its chip reads (D059): an icon and a word in every chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GameState {
    /// CodeHUD draws inside it.
    Inside,
    /// It uses the backup.
    Backup,
    /// It has anti-cheat, the one state in the danger color.
    AntiCheat,
    /// CodeHUD can't draw inside it.
    CantDraw,
    /// It needs a step first, in a dashed outline (D100).
    NeedsStep,
}

impl GameState {
    fn label(self) -> &'static str {
        match self {
            Self::Inside => text::games_state_inside(),
            Self::Backup => text::games_state_backup(),
            Self::AntiCheat => text::games_state_anti_cheat(),
            Self::CantDraw => text::games_state_cant_draw(),
            Self::NeedsStep => text::games_state_needs_step(),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Inside => Icon::CheckCircle,
            Self::Backup => Icon::PictureInPicture,
            Self::AntiCheat => Icon::ShieldWarning,
            Self::CantDraw => Icon::Prohibit,
            Self::NeedsStep => Icon::ArrowCircleRight,
        }
    }
}

/// The size of `state`'s chip.
fn chip_size(look: &Look, text: &mut dyn MeasureText, state: GameState) -> Size {
    let tokens = look.tokens;
    let label = measure_line(text, state.label(), tokens.type_.label.md);
    Size::new(
        2.0 * tokens.space.inset.xs + tokens.icon.size.sm + tokens.space.inline.xs + label.width,
        tokens.size.target.min,
    )
}

/// Draws `state`'s chip in `rect`; `label_height` is its word's line height.
fn paint_chip(scene: &mut Scene, look: &Look, state: GameState, rect: Rect, label_height: f32) {
    let tokens = look.tokens;
    let colors = &tokens.color;
    let pill = Outline::Rounded {
        radius: tokens.radius.pill,
    };
    let thin = tokens.border.width.thin;
    let (shape, ink) = match state {
        GameState::AntiCheat => (
            Shape::new(rect, pill)
                .shadow(BoxShadow::ring(Color::token(colors.status.danger.fg), thin)),
            colors.status.danger.fg,
        ),
        GameState::NeedsStep => (
            Shape::new(rect, pill).shadow(BoxShadow::dashed_ring(
                Color::token(colors.border.default),
                thin,
                Dash {
                    length: tokens.border.dash.length,
                    gap: tokens.border.dash.gap,
                },
            )),
            colors.fg.default,
        ),
        GameState::CantDraw => (
            Shape::new(rect, pill).fill(Fill::Solid(Color::token(colors.surface.control))),
            colors.fg.muted,
        ),
        GameState::Inside | GameState::Backup => (
            Shape::new(rect, pill).fill(Fill::Solid(Color::token(colors.surface.control))),
            colors.fg.default,
        ),
    };
    let ink = Color::token(ink);
    let size = tokens.icon.size.sm;
    let left = rect.x + tokens.space.inset.xs;
    scene.push(shape);
    scene.push(icon(
        state.icon(),
        Point::new(left, centered_top(rect, size)),
        size,
        ink,
    ));
    scene.push(line(
        state.label(),
        tokens.type_.label.md,
        ink,
        Point::new(
            left + size + tokens.space.inline.xs,
            centered_top(rect, label_height),
        ),
    ));
}

/// Draws `game_icon` in the `icon.size.lg` square at `origin`.
fn paint_icon(scene: &mut Scene, look: &Look, game_icon: GameIcon, origin: Point) {
    let tokens = look.tokens;
    let colors = &tokens.color;
    let side = tokens.icon.size.lg;
    let rect = Rect::new(origin.x, origin.y, side, side);
    let outline = Outline::Rounded {
        radius: tokens.radius.sm,
    };
    match game_icon {
        GameIcon::Sample => scene
            .push(Shape::new(rect, outline).fill(Fill::Solid(Color::token(colors.neutral._600)))),
        GameIcon::Controller => {
            scene.push(Shape::new(rect, outline).shadow(BoxShadow::ring(
                Color::token(colors.border.subtle),
                tokens.border.width.thin,
            )));
            let size = tokens.icon.size.sm;
            scene.push(icon(
                Icon::GameController,
                Point::new(rect.x + (side - size) / 2.0, rect.y + (side - size) / 2.0),
                size,
                Color::token(colors.fg.muted),
            ));
        }
    }
}

/// A game state chip on its own, as the sheet's chip row shows them: a state, not a target.
#[derive(Debug, Clone, PartialEq)]
pub struct GameChip {
    state: GameState,
    rect: Rect,
    label_height: f32,
}

impl GameChip {
    /// The chip for `state`.
    #[must_use]
    pub fn new(state: GameState) -> Self {
        Self {
            state,
            rect: Rect::default(),
            label_height: 0.0,
        }
    }
}

impl Control for GameChip {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        chip_size(look, text, self.state)
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        self.rect = rect;
        self.label_height =
            measure_line(text, self.state.label(), look.tokens.type_.label.md).height;
    }

    fn rect(&self) -> Rect {
        self.rect
    }

    fn status(&self) -> Status {
        Status::Ready
    }

    fn set_status(&mut self, _status: Status) {}

    fn activate(&mut self, _part: usize) -> Outcome {
        Outcome::Unchanged
    }

    fn takes_aim(&self) -> bool {
        false
    }

    fn takes_focus(&self) -> bool {
        false
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        paint_chip(scene, paint.look, self.state, self.rect, self.label_height);
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = Node::new(Role::Label);
        node.set_value(self.state.label());
        node.set_bounds(access_rect(self.rect));
        vec![(id, node)]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// A game's icon on its own: an image, not a target.
#[derive(Debug, Clone, PartialEq)]
pub struct GameIconView {
    icon: GameIcon,
    rect: Rect,
}

impl GameIconView {
    /// A view of `icon`.
    #[must_use]
    pub fn new(icon: GameIcon) -> Self {
        Self {
            icon,
            rect: Rect::default(),
        }
    }
}

impl Control for GameIconView {
    fn measure(&self, look: &Look, _text: &mut dyn MeasureText) -> Size {
        let side = look.tokens.icon.size.lg;
        Size::new(side, side)
    }

    fn place(&mut self, rect: Rect, _look: &Look, _text: &mut dyn MeasureText) {
        self.rect = rect;
    }

    fn rect(&self) -> Rect {
        self.rect
    }

    fn status(&self) -> Status {
        Status::Ready
    }

    fn set_status(&mut self, _status: Status) {}

    fn activate(&mut self, _part: usize) -> Outcome {
        Outcome::Unchanged
    }

    fn takes_aim(&self) -> bool {
        false
    }

    fn takes_focus(&self) -> bool {
        false
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        paint_icon(
            scene,
            paint.look,
            self.icon,
            Point::new(self.rect.x, self.rect.y),
        );
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = Node::new(Role::Image);
        node.set_bounds(access_rect(self.rect));
        vec![(id, node)]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// A row of the Games list (D051, D052): the game's icon, name and where it stands, its chip,
/// and room at the end for its owner's switch. Used, it asks its owner to open it; open, it
/// draws the panel its owner fills (a step, or the game's own settings) under it.
#[derive(Debug, Clone, PartialEq)]
pub struct GameRow {
    name: String,
    detail: String,
    icon: GameIcon,
    state: GameState,
    action: Option<Size>,
    panel: Option<f32>,
    status: Status,
    rect: Rect,
    row: Rect,
    name_height: f32,
    detail_height: f32,
    chip_label_height: f32,
    chip: Rect,
    action_at: Option<Rect>,
}

impl GameRow {
    /// The row for the game `name`, `detail` under it (its store, or why CodeHUD can't draw
    /// inside it), in `state`.
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        detail: impl Into<String>,
        icon: GameIcon,
        state: GameState,
    ) -> Self {
        Self {
            name: name.into(),
            detail: detail.into(),
            icon,
            state,
            action: None,
            panel: None,
            status: Status::Ready,
            rect: Rect::default(),
            row: Rect::default(),
            name_height: 0.0,
            detail_height: 0.0,
            chip_label_height: 0.0,
            chip: Rect::default(),
            action_at: None,
        }
    }

    /// Leaves room at the row's end for a control of `size`, such as the game's switch.
    pub fn set_action(&mut self, size: Option<Size>) {
        self.action = size;
    }

    /// Where its owner places the control it left room for.
    #[must_use]
    pub fn action_rect(&self) -> Option<Rect> {
        self.action_at
    }

    /// Opens it with a panel `height` tall under the row, or closes it; place it again after.
    pub fn set_panel(&mut self, height: Option<f32>) {
        self.panel = height;
    }

    /// Whether it is open.
    #[must_use]
    pub fn is_expanded(&self) -> bool {
        self.panel.is_some()
    }

    /// Where its owner lays out the open panel's contents, inside its padding.
    #[must_use]
    pub fn panel_content(&self, look: &Look) -> Option<Rect> {
        let pad = look.tokens.space.inset.sm;
        self.panel_rect(look).map(|panel| {
            Rect::new(
                panel.x + pad,
                panel.y + pad,
                panel.width - 2.0 * pad,
                panel.height - 2.0 * pad,
            )
        })
    }

    fn panel_rect(&self, look: &Look) -> Option<Rect> {
        self.panel.map(|height| {
            Rect::new(
                self.row.x,
                self.row.y + self.row.height + look.tokens.space.stack.xs,
                self.row.width,
                height,
            )
        })
    }

    fn name_style(look: &Look) -> TypeStyle {
        let tokens = look.tokens;
        TypeStyle {
            weight: tokens.font.weight.semibold,
            ..tokens.type_.body.md
        }
    }

    /// The width the name and detail take, in a row `width` wide.
    fn text_width(&self, look: &Look, text: &mut dyn MeasureText, width: f32) -> f32 {
        let tokens = look.tokens;
        let gap = tokens.space.inline.sm;
        let action = self.action.map_or(0.0, |size| size.width + gap);
        let chip = chip_size(look, text, self.state).width;
        (width - 2.0 * tokens.space.inset.sm - tokens.icon.size.lg - gap - gap - chip - action)
            .max(1.0)
    }

    fn detail_block(&self, look: &Look, origin: Point, width: f32) -> TextBlock {
        TextBlock {
            text: self.detail.clone(),
            style: look.tokens.type_.caption.md,
            color: Color::token(look.tokens.color.fg.muted),
            origin,
            width: Some(width),
            align: Align::Start,
        }
    }

    fn row_height(&self, look: &Look, text: &mut dyn MeasureText, width: f32) -> f32 {
        let tokens = look.tokens;
        let text_width = self.text_width(look, text, width);
        let name = measure_line(text, &self.name, Self::name_style(look)).height;
        let detail = text
            .measure_text(&self.detail_block(look, Point::default(), text_width), 1.0)
            .height;
        (2.0 * tokens.space.inset.xs + name + detail).max(tokens.size.game_row.min_height)
    }
}

impl Control for GameRow {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        let width = tokens.size.game_row.width;
        let panel = self
            .panel
            .map_or(0.0, |height| tokens.space.stack.xs + height);
        Size::new(width, self.row_height(look, text, width) + panel)
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        let tokens = look.tokens;
        self.rect = rect;
        let height = self.row_height(look, text, rect.width);
        self.row = Rect::new(rect.x, rect.y, rect.width, height);
        let text_width = self.text_width(look, text, rect.width);
        self.name_height = measure_line(text, &self.name, Self::name_style(look)).height;
        self.detail_height = text
            .measure_text(&self.detail_block(look, Point::default(), text_width), 1.0)
            .height;
        self.chip_label_height =
            measure_line(text, self.state.label(), tokens.type_.label.md).height;
        let gap = tokens.space.inline.sm;
        let mut right = self.row.x + self.row.width - tokens.space.inset.sm;
        self.action_at = self.action.map(|size| {
            right -= size.width;
            let at = Rect::new(
                right,
                centered_top(self.row, size.height),
                size.width,
                size.height,
            );
            right -= gap;
            at
        });
        let chip = chip_size(look, text, self.state);
        self.chip = Rect::new(
            right - chip.width,
            centered_top(self.row, chip.height),
            chip.width,
            chip.height,
        );
    }

    fn rect(&self) -> Rect {
        self.rect
    }

    fn parts(&self) -> Vec<Rect> {
        vec![self.row]
    }

    fn status(&self) -> Status {
        self.status
    }

    fn set_status(&mut self, status: Status) {
        self.status = status;
    }

    fn activate(&mut self, _part: usize) -> Outcome {
        Outcome::Acted
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let look = paint.look;
        let tokens = look.tokens;
        let colors = &tokens.color;
        let visual = paint.visual(0);
        let radius = tokens.radius.surface;
        let row = self.row;
        let fill = if visual.pressed {
            colors.surface.control
        } else {
            colors.surface.default
        };
        let ring = if visual.pointer_over {
            (colors.border.default, tokens.border.width.focus)
        } else {
            (colors.border.subtle, tokens.border.width.thin)
        };
        let left = row.x + tokens.space.inset.sm;
        let side = tokens.icon.size.lg;
        let text_left = left + side + tokens.space.inline.sm;
        let text_top = centered_top(row, self.name_height + self.detail_height);
        scaled(scene, row, outline_reach(look), paint.scale(0), |scene| {
            scene.push(
                Shape::new(row, Outline::Rounded { radius })
                    .fill(Fill::Solid(Color::token(fill)))
                    .shadow(BoxShadow::ring(Color::token(ring.0), ring.1)),
            );
            paint_icon(
                scene,
                look,
                self.icon,
                Point::new(left, centered_top(row, side)),
            );
            scene.push(line(
                &self.name,
                Self::name_style(look),
                Color::token(colors.fg.default),
                Point::new(text_left, text_top),
            ));
            scene.push(self.detail_block(
                look,
                Point::new(text_left, text_top + self.name_height),
                (self.chip.x - tokens.space.inline.sm - text_left).max(1.0),
            ));
            paint_chip(scene, look, self.state, self.chip, self.chip_label_height);
            cursor_outline(scene, row, radius, visual, look);
        });
        if let Some(panel) = self.panel_rect(look) {
            scene.push(
                Shape::new(panel, Outline::Rounded { radius })
                    .fill(Fill::Solid(Color::token(colors.surface.sunken))),
            );
        }
    }

    fn nodes(&self, id: NodeId, _children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let mut node = Node::new(Role::Button);
        node.set_label(self.name.as_str());
        node.set_description(self.detail.as_str());
        node.set_value(self.state.label());
        node.set_bounds(access_rect(self.row));
        node.set_expanded(self.panel.is_some());
        if self.status == Status::Disabled {
            node.set_disabled();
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
