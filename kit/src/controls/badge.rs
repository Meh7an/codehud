use std::any::Any;

use accesskit::{Node, NodeId, Role};
use codehud_core::{
    rest::BadgeCounts,
    theme::{Tokens, text},
};
use codehud_render::{Color, Icon, IconRun, MeasureText, Point, Rect, Scene, Size};

use super::{HudPlate, centered_top, line, measure_line};
use crate::{
    control::{Control, Outcome, Paint, access_rect},
    look::Look,
    state::Status,
};

/// The badge's rows in drawn order: the offline mark, then needs you, running and done.
const ROWS: usize = 4;

/// The badge at rest (D119): a pill plate `size.badge.height` tall in the HUD's corner with a
/// status icon and a count in `type.count.md` for each status, and the plugs mark first while
/// Claude Code cannot be reached. Drawn and read aloud, but no target: its rows are read as
/// the `badge.*` sentences and the offline line.
#[derive(Debug, Clone, PartialEq)]
pub struct Badge {
    counts: BadgeCounts,
    lost: bool,
    plate: HudPlate,
    status: Status,
    rect: Rect,
    rows: [Rect; ROWS],
    count_height: f32,
}

impl Badge {
    /// A badge with no chats, drawn on `plate`.
    #[must_use]
    pub fn new(plate: HudPlate) -> Self {
        Self {
            counts: BadgeCounts::default(),
            lost: false,
            plate,
            status: Status::Ready,
            rect: Rect::default(),
            rows: [Rect::default(); ROWS],
            count_height: 0.0,
        }
    }

    /// Shows `counts`; place it again after.
    pub fn set_counts(&mut self, counts: BadgeCounts) {
        self.counts = counts;
    }

    /// Shows the offline mark, or not; place it again after.
    pub fn set_lost(&mut self, lost: bool) {
        self.lost = lost;
    }

    /// Draws it on `plate` from now on.
    pub fn set_plate(&mut self, plate: HudPlate) {
        self.plate = plate;
    }

    /// The counts it shows.
    #[must_use]
    pub fn counts(&self) -> BadgeCounts {
        self.counts
    }

    /// Whether it shows the offline mark.
    #[must_use]
    pub fn lost(&self) -> bool {
        self.lost
    }

    /// Each row's icon and color, and its count (none for the offline mark), in drawn order;
    /// `None` for the offline mark while connected.
    fn row_content(&self, tokens: &Tokens) -> [Option<(Icon, Color, Option<usize>)>; ROWS] {
        let status = &tokens.color.status;
        [
            self.lost
                .then(|| (Icon::Plugs, Color::token(status.danger.fg), None)),
            Some((
                Icon::BellRinging,
                Color::token(status.needs.fg),
                Some(self.counts.needs),
            )),
            Some((
                Icon::CircleNotch,
                Color::token(status.running.fg),
                Some(self.counts.running),
            )),
            Some((
                Icon::CheckCircle,
                Color::token(status.done.fg),
                Some(self.counts.done),
            )),
        ]
    }

    /// The width of each row: its icon, then the gap and its count.
    fn row_widths(&self, look: &Look, text: &mut dyn MeasureText) -> [f32; ROWS] {
        let tokens = look.tokens;
        self.row_content(tokens).map(|row| match row {
            None => 0.0,
            Some((_, _, None)) => tokens.icon.size.sm,
            Some((_, _, Some(count))) => {
                let digits = measure_line(text, &count.to_string(), tokens.type_.count.md);
                tokens.icon.size.sm + tokens.space.inline.xs + digits.width
            }
        })
    }
}

impl Control for Badge {
    fn measure(&self, look: &Look, text: &mut dyn MeasureText) -> Size {
        let tokens = look.tokens;
        let widths = self.row_widths(look, text);
        let shown = widths.iter().filter(|width| **width > 0.0).count();
        let gaps = tokens.space.inline.md * shown.saturating_sub(1) as f32;
        Size::new(
            2.0 * tokens.space.inset.md + widths.iter().sum::<f32>() + gaps,
            tokens.size.badge.height,
        )
    }

    fn place(&mut self, rect: Rect, look: &Look, text: &mut dyn MeasureText) {
        let tokens = look.tokens;
        self.rect = rect;
        self.count_height = measure_line(text, "0", tokens.type_.count.md).height;
        let mut left = rect.x + tokens.space.inset.md;
        for (row, width) in self.row_widths(look, text).into_iter().enumerate() {
            self.rows[row] = Rect::new(left, rect.y, width, rect.height);
            if width > 0.0 {
                left += width + tokens.space.inline.md;
            }
        }
    }

    fn rect(&self) -> Rect {
        self.rect
    }

    fn parts(&self) -> Vec<Rect> {
        self.rows.to_vec()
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

    fn takes_focus(&self) -> bool {
        false
    }

    fn paint(&self, scene: &mut Scene, paint: &Paint<'_>) {
        let tokens = paint.look.tokens;
        let size = tokens.icon.size.sm;
        scene.push(self.plate.shape(self.rect, tokens, true));
        for (row, content) in self.row_content(tokens).into_iter().enumerate() {
            let Some((icon, color, count)) = content else {
                continue;
            };
            let rect = self.rows[row];
            scene.push(IconRun {
                icon,
                weight: self.plate.icon_weight(),
                rect: Rect::new(rect.x, centered_top(rect, size), size, size),
                color,
            });
            if let Some(count) = count {
                scene.push(line(
                    &count.to_string(),
                    tokens.type_.count.md,
                    color,
                    Point::new(
                        rect.x + size + tokens.space.inline.xs,
                        centered_top(rect, self.count_height),
                    ),
                ));
            }
        }
    }

    fn nodes(&self, id: NodeId, children: &[NodeId], _paint: &Paint<'_>) -> Vec<(NodeId, Node)> {
        let count = |value: usize| u64::try_from(value).unwrap_or(u64::MAX);
        let sentences = [
            self.lost.then(|| text::ticker_offline().to_owned()),
            Some(text::badge_needs(count(self.counts.needs))),
            Some(text::badge_running(count(self.counts.running))),
            Some(text::badge_done(count(self.counts.done))),
        ];
        let mut group = Node::new(Role::Group);
        group.set_bounds(access_rect(self.rect));
        let mut nodes = Vec::new();
        let mut shown = Vec::new();
        for ((sentence, child), rect) in sentences.into_iter().zip(children).zip(self.rows) {
            let Some(sentence) = sentence else {
                continue;
            };
            let mut node = Node::new(Role::Label);
            node.set_value(sentence);
            node.set_bounds(access_rect(rect));
            shown.push(*child);
            nodes.push((*child, node));
        }
        group.set_children(shown);
        let mut all = vec![(id, group)];
        all.extend(nodes);
        all
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use codehud_core::theme::{DesignId, Theme, tokens};
    use codehud_render::{Motion, TextMeasure, TextOptions};

    use super::*;

    fn measured(badge: &Badge) -> Size {
        let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
        let look = Look::new(tokens, Motion::Full);
        let mut measure =
            TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false));
        badge.measure(&look, &mut measure)
    }

    #[test]
    fn test_the_badge_is_the_token_height_and_widens_for_the_offline_mark() {
        let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
        let mut badge = Badge::new(HudPlate::new(DesignId::DEFAULT, true));
        let connected = measured(&badge);
        badge.set_lost(true);
        let lost = measured(&badge);

        assert_eq!(connected.height, tokens.size.badge.height);
        assert!(
            (lost.width - connected.width - tokens.icon.size.sm - tokens.space.inline.md).abs()
                < 0.01
        );
    }

    #[test]
    fn test_the_badge_reads_a_sentence_per_row_and_the_offline_line_while_lost() {
        let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
        let look = Look::new(tokens, Motion::Full);
        let mut badge = Badge::new(HudPlate::new(DesignId::DEFAULT, true));
        badge.set_counts(BadgeCounts {
            needs: 1,
            running: 2,
            done: 0,
        });
        badge.set_lost(true);
        let paint = Paint {
            look: &look,
            now: std::time::Instant::now(),
            visuals: &[],
            scales: &[],
            working_since: std::time::Instant::now(),
        };
        let children: Vec<NodeId> = (1..=4).map(NodeId).collect();

        let nodes = badge.nodes(NodeId(0), &children, &paint);

        let values: Vec<String> = nodes
            .iter()
            .filter_map(|(_, node)| node.value().map(str::to_owned))
            .collect();
        assert_eq!(
            values,
            vec![
                text::ticker_offline().to_owned(),
                "1 chat needs you".to_owned(),
                "2 chats running".to_owned(),
                "0 chats done".to_owned(),
            ]
        );
        assert_eq!(nodes[0].1.children().len(), 4);
    }
}
