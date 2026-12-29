//! Ring hit-testing: which item a tilt aims at, on the fan of 8 and the outer ring of items 9 to
//! 16 (D047). The nearest item by angle on the reached ring wins, as in the design's prototype;
//! each design supplies the angles it draws its items at.

use crate::{
    error::{Error, Result},
    input::Depth,
};

/// Items on the fan; the rest go on the outer ring (D047).
pub const FAN_CAPACITY: usize = 8;

/// Items on a ring: the fan and the outer ring (D047).
pub const RING_CAPACITY: usize = 16;

/// An item's place in its ring, counted from 0: the fan first, then the outer ring. Number key
/// `n` aims slot `n - 1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Slot(usize);

impl Slot {
    /// The item at `index` in the ring's order.
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    /// The item's index in the ring's order.
    pub const fn index(self) -> usize {
        self.0
    }
}

/// One item, as the stick sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RingItem {
    /// The direction it is drawn in from the hub, in degrees clockwise from up.
    pub angle: f32,
    /// Whether picking it needs a hold to confirm: Always allow, Interrupt and Archive (D043).
    pub hold: bool,
}

impl RingItem {
    /// An item picked at once, drawn at `angle`.
    pub const fn new(angle: f32) -> Self {
        Self { angle, hold: false }
    }

    /// An item that needs a hold to confirm, drawn at `angle`.
    pub const fn held(angle: f32) -> Self {
        Self { angle, hold: true }
    }
}

/// The items the stick can aim at, in the ring's order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ring {
    items: Vec<RingItem>,
}

impl Ring {
    /// A ring of `items`: the first 8 on the fan, the rest on the outer ring.
    ///
    /// # Errors
    /// Returns [`Error::RingFull`] for more than 16 items.
    pub fn new(items: Vec<RingItem>) -> Result<Self> {
        if items.len() > RING_CAPACITY {
            return Err(Error::RingFull {
                items: items.len(),
                capacity: RING_CAPACITY,
            });
        }
        Ok(Self { items })
    }

    /// The number of items.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether the ring has no items.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The item in `slot`.
    pub fn item(&self, slot: Slot) -> Option<&RingItem> {
        self.items.get(slot.index())
    }

    /// The item a tilt at `angle` aims at on the ring `depth` reaches: the nearest by angle, the
    /// earlier one on a tie. Full tilt aims at the fan when there is no outer ring.
    pub fn hit(&self, angle: f32, depth: Depth) -> Option<Slot> {
        let fan_end = self.items.len().min(FAN_CAPACITY);
        let range = match depth {
            Depth::Centered => return None,
            Depth::Outer if self.items.len() > FAN_CAPACITY => FAN_CAPACITY..self.items.len(),
            Depth::Fan | Depth::Outer => 0..fan_end,
        };
        range
            .min_by(|a, b| {
                let to_a = angular_distance(self.items[*a].angle, angle);
                let to_b = angular_distance(self.items[*b].angle, angle);
                to_a.total_cmp(&to_b)
            })
            .map(Slot)
    }

    /// `count` angles spread evenly from `from` to `to` degrees clockwise, as a design lays out
    /// a fan; a single item sits halfway.
    pub fn spread(count: usize, from: f32, to: f32) -> Vec<f32> {
        match count {
            0 => Vec::new(),
            1 => vec![((from + to) / 2.0).rem_euclid(360.0)],
            _ => {
                let step = (to - from) / (count - 1) as f32;
                (0..count)
                    .map(|index| (from + step * index as f32).rem_euclid(360.0))
                    .collect()
            }
        }
    }
}

fn angular_distance(a: f32, b: f32) -> f32 {
    let turn = (a - b).rem_euclid(360.0);
    turn.min(360.0 - turn)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring_at(angles: &[f32]) -> Ring {
        Ring::new(angles.iter().copied().map(RingItem::new).collect()).expect("fits")
    }

    #[test]
    fn test_ring_hit_picks_the_nearest_item_on_the_fan() {
        let ring = ring_at(&Ring::spread(8, 270.0, 360.0));

        assert_eq!(ring.hit(270.0, Depth::Fan), Some(Slot::new(0)));
        assert_eq!(ring.hit(359.0, Depth::Fan), Some(Slot::new(7)));
        assert_eq!(ring.hit(318.0, Depth::Fan), Some(Slot::new(4)));
        assert_eq!(ring.hit(200.0, Depth::Fan), Some(Slot::new(0)));
        assert_eq!(ring.hit(90.0, Depth::Fan), Some(Slot::new(7)));
        assert_eq!(ring.hit(300.0, Depth::Centered), None);
    }

    #[test]
    fn test_ring_hit_wraps_around_up() {
        let ring = ring_at(&[350.0, 10.0, 180.0]);

        assert_eq!(ring.hit(5.0, Depth::Fan), Some(Slot::new(1)));
        assert_eq!(ring.hit(355.0, Depth::Fan), Some(Slot::new(0)));
        assert_eq!(ring.hit(0.0, Depth::Fan), Some(Slot::new(0)));
    }

    #[test]
    fn test_ring_hit_full_tilt_reaches_items_9_to_16() {
        let mut angles = Ring::spread(8, 0.0, 315.0);
        angles.extend(Ring::spread(3, 0.0, 90.0));
        let ring = ring_at(&angles);

        assert_eq!(ring.hit(0.0, Depth::Fan), Some(Slot::new(0)));
        assert_eq!(ring.hit(0.0, Depth::Outer), Some(Slot::new(8)));
        assert_eq!(ring.hit(90.0, Depth::Outer), Some(Slot::new(10)));
        assert_eq!(ring.hit(270.0, Depth::Outer), Some(Slot::new(8)));
    }

    #[test]
    fn test_ring_hit_full_tilt_without_an_outer_ring_aims_the_fan() {
        let ring = ring_at(&[0.0, 90.0, 180.0]);

        assert_eq!(ring.hit(85.0, Depth::Outer), Some(Slot::new(1)));
        assert_eq!(Ring::default().hit(85.0, Depth::Fan), None);
    }

    #[test]
    fn test_ring_new_refuses_more_than_16_items() {
        let items = vec![RingItem::new(0.0); RING_CAPACITY + 1];

        assert!(matches!(
            Ring::new(items),
            Err(Error::RingFull { items: 17, .. })
        ));
    }

    #[test]
    fn test_ring_spread_matches_the_arc() {
        assert_eq!(Ring::spread(3, 270.0, 360.0), vec![270.0, 315.0, 0.0]);
        assert_eq!(Ring::spread(1, 270.0, 360.0), vec![315.0]);
        assert!(Ring::spread(0, 0.0, 90.0).is_empty());
    }
}
