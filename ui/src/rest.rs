use std::time::Instant;

use codehud_core::{
    Corner, Settings,
    corner::{self, Plate},
    rest::{BadgeCounts, TickerLine, TickerQueue},
    shared::{Event, Session},
};
use codehud_kit::{Badge, EmptyCard, HudPlate, Id, Kit, Look, Ticker, accesskit::TreeUpdate};
use codehud_render::{MeasureText, Rect, Scene, Size};

/// The HUD at rest (D119-D126), the same on every system: the badge in the HUD's corner, the
/// ticker beside it and the empty card above or below it, laid out in a content area whose
/// size a host gives its corner window. The host feeds the engine's events, quiet mode and the
/// HUD opening in, draws the scene, backs the plates [`Self::plates`] gives with the system's
/// glass, and serves the AccessKit tree.
pub struct RestHud {
    kit: Kit,
    queue: TickerQueue,
    ticker: Id,
    badge: Id,
    card: Id,
    corner: Corner,
    sessions: Vec<Session>,
    summoned: bool,
    size: Size,
    spots: Spots,
}

/// Where each part goes in the content area.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Spots {
    badge: Rect,
    ticker: Rect,
    card: Rect,
}

impl RestHud {
    /// The HUD at rest with no chats, drawn with `look` (the HUD's theme, the active design's
    /// tokens and the motion in force) on `plate`, in the corner and density of `settings`.
    #[must_use]
    pub fn new(
        look: Look,
        plate: HudPlate,
        settings: &Settings,
        text: &mut dyn MeasureText,
    ) -> Self {
        let now = Instant::now();
        let mut kit = Kit::new(look);
        let corner = settings.general.corner();
        let mut ticker = Ticker::new(plate);
        ticker.set_corner(corner);
        let ticker = kit.add(ticker);
        let badge = kit.add(Badge::new(plate));
        let card = kit.add(EmptyCard::new(plate, settings.general.density()));
        let mut hud = Self {
            kit,
            queue: TickerQueue::new(look.tokens.timing.ticker_fold),
            ticker,
            badge,
            card,
            corner,
            sessions: Vec::new(),
            summoned: false,
            size: Size::new(0.0, 0.0),
            spots: Spots::default(),
        };
        hud.refresh(text, now);
        hud
    }

    /// The content area's size in logical px at 100%, rims included: room for the badge, the
    /// widest ticker beside it and the empty card.
    #[must_use]
    pub fn size(&self) -> Size {
        self.size
    }

    /// The HUD's controls.
    #[must_use]
    pub fn kit(&self) -> &Kit {
        &self.kit
    }

    /// The ticker's line on screen, coming, shown or folding.
    #[must_use]
    pub fn ticker_line(&self) -> Option<&TickerLine> {
        self.kit
            .control::<Ticker>(self.ticker)
            .and_then(Ticker::line)
    }

    /// The badge's counts.
    #[must_use]
    pub fn counts(&self) -> BadgeCounts {
        BadgeCounts::of(&self.sessions)
    }

    /// Whether the badge carries the offline mark.
    #[must_use]
    pub fn lost(&self) -> bool {
        self.queue.lost()
    }

    /// Whether anything shows: nothing while the HUD is open over chats, whose ring takes the
    /// corner.
    #[must_use]
    pub fn showing(&self) -> bool {
        [self.badge, self.ticker, self.card]
            .into_iter()
            .any(|id| self.kit.is_shown(id))
    }

    /// Takes the engine's event: a chat that appeared, changed or ended, or the connection.
    pub fn event(&mut self, event: &Event, text: &mut dyn MeasureText, now: Instant) {
        match event {
            Event::SessionChanged { session } => {
                match self
                    .sessions
                    .iter_mut()
                    .find(|known| known.id == session.id)
                {
                    Some(known) => known.clone_from(session),
                    None => self.sessions.push(session.clone()),
                }
                self.queue.session_changed(session, now);
            }
            Event::SessionRemoved { id } => {
                self.sessions.retain(|session| &session.id != id);
                self.queue.session_removed(id, now);
            }
            Event::Connection { status } => self.queue.connection(status, now),
            _ => return,
        }
        self.refresh(text, now);
    }

    /// Turns quiet mode on or off (see [`codehud_core::rest::quiet_now`]).
    pub fn set_quiet(&mut self, quiet: bool, text: &mut dyn MeasureText, now: Instant) {
        self.queue.set_quiet(quiet, now);
        self.refresh(text, now);
    }

    /// Tells it the HUD was summoned or closed: open with no chats, the badge shows with the
    /// empty card; open over chats, nothing shows; the ticker stays away while it is open.
    pub fn set_summoned(&mut self, summoned: bool, text: &mut dyn MeasureText, now: Instant) {
        self.summoned = summoned;
        self.queue.set_hud_open(summoned, now);
        self.refresh(text, now);
    }

    /// Takes a new corner or density from `settings`.
    pub fn set_settings(&mut self, settings: &Settings, text: &mut dyn MeasureText, now: Instant) {
        self.corner = settings.general.corner();
        if let Some(ticker) = self.kit.control_mut::<Ticker>(self.ticker) {
            ticker.set_corner(self.corner);
        }
        if let Some(card) = self.kit.control_mut::<EmptyCard>(self.card) {
            card.set_density(settings.general.density());
        }
        self.refresh(text, now);
    }

    /// Draws with `look` on `plate` from now on: the HUD's theme, the design or the motion
    /// changed, or glass came or went.
    pub fn set_look(
        &mut self,
        look: Look,
        plate: HudPlate,
        text: &mut dyn MeasureText,
        now: Instant,
    ) {
        self.kit.set_look(look, text, now);
        if let Some(ticker) = self.kit.control_mut::<Ticker>(self.ticker) {
            ticker.set_plate(plate);
        }
        if let Some(badge) = self.kit.control_mut::<Badge>(self.badge) {
            badge.set_plate(plate);
        }
        if let Some(card) = self.kit.control_mut::<EmptyCard>(self.card) {
            card.set_plate(plate);
        }
        self.refresh(text, now);
    }

    /// Runs what is due by `now`: a line's fold, the next line, the end of a slide.
    pub fn tick(&mut self, text: &mut dyn MeasureText, now: Instant) {
        self.queue.tick(now);
        self.kit.tick(now);
        self.sync_ticker(text, now);
    }

    /// When [`Self::tick`] next has something to do.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        [self.queue.next_deadline(), self.kit.next_deadline()]
            .into_iter()
            .flatten()
            .min()
    }

    /// Whether a frame drawn at `now` differs from the last one.
    #[must_use]
    pub fn animating(&self, now: Instant) -> bool {
        self.kit.animating(now)
    }

    /// The plates shown at `now`, in content coordinates, rims included: what the host backs
    /// with the system's glass. The ticker's follows its slide.
    #[must_use]
    pub fn plates(&self, now: Instant) -> Vec<Plate> {
        let tokens = self.kit.look().tokens;
        let rim = tokens.hud.mark.rim;
        let mut plates = Vec::new();
        if let Some(ticker) = self.kit.control::<Ticker>(self.ticker)
            && self.kit.is_shown(self.ticker)
            && ticker.opacity(now) > 0.0
        {
            let mut rect = self.spots.ticker;
            rect.x += ticker.offset(now);
            plates.push(plate(rect, rect.height / 2.0, rim));
        }
        if self.kit.is_shown(self.badge) {
            let rect = self.spots.badge;
            plates.push(plate(rect, rect.height / 2.0, rim));
        }
        if self.kit.is_shown(self.card) {
            plates.push(plate(self.spots.card, tokens.radius.container, rim));
        }
        plates
    }

    /// The AccessKit tree; `scale` maps logical px to the window's physical px.
    #[must_use]
    pub fn accessibility(&self, scale: f64) -> TreeUpdate {
        self.kit.accessibility(scale)
    }

    /// Draws what shows at `now`; the ticker under the badge it slides out of.
    pub fn paint(&self, scene: &mut Scene, now: Instant) {
        self.kit.paint(scene, now);
    }

    fn refresh(&mut self, text: &mut dyn MeasureText, now: Instant) {
        let lost = self.queue.lost();
        let counts = BadgeCounts::of(&self.sessions);
        if let Some(badge) = self.kit.control_mut::<Badge>(self.badge) {
            badge.set_counts(counts);
            badge.set_lost(lost);
        }
        let chats = !self.sessions.is_empty();
        self.kit
            .set_shown(self.badge, !(self.summoned && chats), now);
        self.kit.set_shown(self.card, self.summoned && !chats, now);
        self.layout(text);
        self.sync_ticker(text, now);
    }

    /// Slides the queue's line out, folds the one on screen, or waits for a fold to end
    /// before the next line comes.
    fn sync_ticker(&mut self, text: &mut dyn MeasureText, now: Instant) {
        let look = *self.kit.look();
        let want = if self.summoned {
            None
        } else {
            self.queue.current().cloned()
        };
        let Some(ticker) = self.kit.control_mut::<Ticker>(self.ticker) else {
            return;
        };
        let showing = if ticker.is_leaving() {
            None
        } else {
            ticker.line().cloned()
        };
        let mut shown_new = false;
        if want != showing {
            match want {
                Some(line) if ticker.is_idle(now) => {
                    ticker.show(line, &look, now);
                    shown_new = true;
                }
                _ => ticker.fold(&look, now),
            }
        }
        let idle = ticker.is_idle(now);
        self.kit.set_shown(self.ticker, !idle, now);
        if shown_new {
            self.layout(text);
        }
    }

    fn layout(&mut self, text: &mut dyn MeasureText) {
        let tokens = self.kit.look().tokens;
        let margin = tokens.hud.mark.rim;
        let gap = tokens.space.layout.badge_gap;
        let badge = self.kit.measure(self.badge, text);
        let ticker = self.kit.measure(self.ticker, text);
        let card = self.kit.measure(self.card, text);
        let widest = card
            .width
            .max(badge.width + gap + tokens.size.ticker.max_width);
        self.size = Size::new(
            2.0 * margin + widest,
            2.0 * margin + badge.height + gap + card.height,
        );
        let spots = arrange(self.corner, self.size, margin, gap, [badge, ticker, card]);
        self.kit.place(self.badge, spots.badge, text);
        self.kit.place(self.ticker, spots.ticker, text);
        self.kit.place(self.card, spots.card, text);
        self.spots = spots;
    }
}

impl std::fmt::Debug for RestHud {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RestHud")
            .field("corner", &self.corner)
            .field("chats", &self.sessions.len())
            .field("summoned", &self.summoned)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// The parts of `sizes` (badge, ticker, card) laid out in `area` for `corner` (D121): the
/// badge `margin` from the corner's edges, the ticker `gap` beside it toward the middle and
/// centered on it, the card `gap` above it in a bottom corner or below it in a top one, its
/// outer edge in line with the badge's.
fn arrange(corner: Corner, area: Size, margin: f32, gap: f32, sizes: [Size; 3]) -> Spots {
    let [badge, ticker, card] = sizes;
    let right = matches!(corner, Corner::TopRight | Corner::BottomRight);
    let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
    let badge_x = if right {
        area.width - margin - badge.width
    } else {
        margin
    };
    let badge_y = if bottom {
        area.height - margin - badge.height
    } else {
        margin
    };
    let ticker_x = if right {
        badge_x - gap - ticker.width
    } else {
        badge_x + badge.width + gap
    };
    let card_x = if right {
        badge_x + badge.width - card.width
    } else {
        badge_x
    };
    let card_y = if bottom {
        badge_y - gap - card.height
    } else {
        badge_y + badge.height + gap
    };
    Spots {
        badge: Rect::new(badge_x, badge_y, badge.width, badge.height),
        ticker: Rect::new(
            ticker_x,
            badge_y + (badge.height - ticker.height) / 2.0,
            ticker.width,
            ticker.height,
        ),
        card: Rect::new(card_x, card_y, card.width, card.height),
    }
}

/// The plate of a part drawn in `rect` with `radius`, its rim included.
fn plate(rect: Rect, radius: f32, rim: f32) -> Plate {
    Plate {
        rect: corner::Rect::new(
            f64::from(rect.x - rim),
            f64::from(rect.y - rim),
            f64::from(rect.width + 2.0 * rim),
            f64::from(rect.height + 2.0 * rim),
        ),
        radius: f64::from(radius + rim),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use codehud_core::{
        shared::{
            ChoiceOption, ChoiceQuestion, Question, QuestionId, QuestionKind, SessionId,
            SessionState,
        },
        theme::{DesignId, Theme, tokens},
    };
    use codehud_render::{Motion, TextMeasure, TextOptions};

    use super::*;

    fn hud() -> (RestHud, TextMeasure) {
        let tokens = tokens(Theme::Dark, DesignId::DEFAULT);
        let mut measure =
            TextMeasure::new(tokens, &TextOptions::for_tokens(tokens, "en-US", false));
        let hud = RestHud::new(
            Look::new(tokens, Motion::Full),
            HudPlate::new(DesignId::DEFAULT, true),
            &Settings::default(),
            &mut measure,
        );
        (hud, measure)
    }

    fn asking(id: &str) -> Event {
        Event::SessionChanged {
            session: Session {
                id: SessionId::new(id),
                cwd: PathBuf::from("/Users/sam/work/api-server"),
                name: None,
                pid: None,
                relayed: false,
                state: SessionState::NeedsAnswer,
                questions: vec![Question {
                    id: QuestionId::new(1),
                    agent_type: None,
                    kind: QuestionKind::Choice {
                        questions: vec![ChoiceQuestion {
                            question: "Which store should the rate limiter use?".to_owned(),
                            header: "Store".to_owned(),
                            options: vec![ChoiceOption {
                                label: "Redis".to_owned(),
                                description: String::new(),
                            }],
                            multi_select: false,
                        }],
                    },
                }],
            },
        }
    }

    fn ticker_line(hud: &RestHud) -> Option<String> {
        hud.kit
            .control::<Ticker>(hud.ticker)
            .and_then(Ticker::line)
            .map(|line| line.text.clone())
    }

    #[test]
    fn test_a_question_slides_the_ticker_out_until_its_fold_ends() {
        let (mut hud, mut measure) = hud();
        let start = Instant::now();
        let look = *hud.kit.look();

        hud.event(&asking("a"), &mut measure, start);
        let shown = (hud.kit.is_shown(hud.ticker), ticker_line(&hud));
        let fold = start + look.tokens.timing.ticker_fold;
        hud.tick(&mut measure, fold);
        let folding = hud.kit.is_shown(hud.ticker);
        let gone = fold + look.effects.duration();
        hud.tick(&mut measure, gone);

        assert_eq!(
            shown,
            (
                true,
                Some("api-server needs you: Which store should the rate limiter use?".to_owned())
            )
        );
        assert!(folding);
        assert!(!hud.kit.is_shown(hud.ticker));
        assert_eq!(hud.plates(gone).len(), 1, "the badge alone");
    }

    #[test]
    fn test_summoned_with_no_chats_shows_the_card_and_over_chats_nothing() {
        let (mut hud, mut measure) = hud();
        let start = Instant::now();

        hud.set_summoned(true, &mut measure, start);
        let empty = (hud.kit.is_shown(hud.badge), hud.kit.is_shown(hud.card));
        hud.event(&asking("a"), &mut measure, start);
        let over_chats = hud.showing();
        hud.set_summoned(false, &mut measure, start);

        assert_eq!(empty, (true, true));
        assert!(!over_chats);
        assert!(hud.kit.is_shown(hud.badge));
        assert!(!hud.kit.is_shown(hud.card));
        assert!(!hud.kit.is_shown(hud.ticker), "its line came while open");
    }

    const AREA: Size = Size::new(700.0, 200.0);
    const SIZES: [Size; 3] = [
        Size::new(140.0, 40.0),
        Size::new(300.0, 30.0),
        Size::new(340.0, 90.0),
    ];

    #[test]
    fn test_bottom_right_puts_the_ticker_left_and_the_card_above() {
        let spots = arrange(Corner::BottomRight, AREA, 2.0, 16.0, SIZES);

        assert_eq!(spots.badge, Rect::new(558.0, 158.0, 140.0, 40.0));
        assert_eq!(spots.ticker, Rect::new(242.0, 163.0, 300.0, 30.0));
        assert_eq!(spots.card, Rect::new(358.0, 52.0, 340.0, 90.0));
    }

    #[test]
    fn test_top_left_mirrors_it() {
        let spots = arrange(Corner::TopLeft, AREA, 2.0, 16.0, SIZES);

        assert_eq!(spots.badge, Rect::new(2.0, 2.0, 140.0, 40.0));
        assert_eq!(spots.ticker, Rect::new(158.0, 7.0, 300.0, 30.0));
        assert_eq!(spots.card, Rect::new(2.0, 58.0, 340.0, 90.0));
    }
}
