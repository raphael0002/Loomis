//! The tiles of a call on their way to their places: they grow in, glide, and fade out.
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use crate::motion::{ease_standard, lerp};

/// Left, top, width and height.
pub(super) type Place = [f32; 4];

const GO: Duration = Duration::from_millis(200);
const OUT: Duration = Duration::from_millis(130);
/// How much of its size a tile has when it starts to grow in.
const SMALL: f32 = 0.88;

struct Tile<T> {
    what: T,
    from: Place,
    to: Place,
    since: Option<Instant>,
    came: bool,
    left: bool,
}

pub(super) struct Shown<T> {
    pub(super) what: T,
    pub(super) place: Place,
    /// 1 when all of it is seen.
    pub(super) seen: f32,
    pub(super) left: bool,
}

pub(super) struct Glide<K, T> {
    tiles: BTreeMap<K, Tile<T>>,
}

impl<K, T> Default for Glide<K, T> {
    fn default() -> Self {
        Self {
            tiles: BTreeMap::new(),
        }
    }
}

impl<T> Tile<T> {
    fn share(&self, now: Instant) -> f32 {
        let whole = if self.left { OUT } else { GO };
        let gone = |since| now.saturating_duration_since(since);
        self.since.map_or(1., |since| {
            (gone(since).as_secs_f32() / whole.as_secs_f32()).min(1.)
        })
    }

    fn place(&self, now: Instant) -> Place {
        let share = ease_standard(self.share(now));
        std::array::from_fn(|at| lerp(self.from[at], self.to[at], share))
    }
}

fn same(one: Place, other: Place) -> bool {
    let mut sides = one.iter().zip(other);
    sides.all(|(one, other)| (one - other).abs() < 0.01)
}

impl<K: Ord + Copy, T: Clone> Glide<K, T> {
    /// Sends every tile to its place in `wanted`; at once when `still`.
    pub(super) fn go(
        &mut self,
        wanted: impl IntoIterator<Item = (K, T, Place)>,
        now: Instant,
        still: bool,
    ) {
        let since = (!still && !self.tiles.is_empty()).then_some(now);
        let mut before = std::mem::take(&mut self.tiles);
        for (key, what, to) in wanted {
            let tile = match before.remove(&key).filter(|tile| !tile.left) {
                Some(tile) if same(tile.to, to) && !still => Tile { what, ..tile },
                Some(tile) => Tile {
                    from: tile.place(now),
                    came: false,
                    what,
                    to,
                    since,
                    left: false,
                },
                None => Tile {
                    from: smaller(to),
                    came: true,
                    what,
                    to,
                    since,
                    left: false,
                },
            };
            self.tiles.insert(key, tile);
        }
        for (key, tile) in before {
            if since.is_none() || (tile.left && tile.share(now) >= 1.) {
                continue;
            }
            let place = tile.place(now);
            let tile = if tile.left {
                tile
            } else {
                Tile {
                    from: place,
                    to: smaller(place),
                    since,
                    left: true,
                    ..tile
                }
            };
            self.tiles.insert(key, tile);
        }
    }

    /// The tiles as they are drawn now, each over those before it: on the way the larger one is on
    /// top, so that nobody shows through whoever fills the room.
    pub(super) fn shown(&self, now: Instant) -> Vec<Shown<T>> {
        let tiles = self.tiles.values();
        let mut shown: Vec<_> = tiles
            .map(|tile| Shown {
                what: tile.what.clone(),
                place: tile.place(now),
                seen: match (tile.left, tile.came) {
                    (true, _) => 1. - tile.share(now),
                    (false, true) => tile.share(now),
                    (false, false) => 1.,
                },
                left: tile.left,
            })
            .collect();
        if self.moves(now) {
            let area = |tile: &Shown<T>| tile.place[2] * tile.place[3];
            shown.sort_by(|one, other| area(one).total_cmp(&area(other)));
        }
        shown
    }

    pub(super) fn moves(&self, now: Instant) -> bool {
        self.tiles.values().any(|tile| tile.share(now) < 1.)
    }
}

/// `place` drawn in towards its middle.
fn smaller([left, top, width, height]: Place) -> Place {
    let rest = (1. - SMALL) / 2.;
    [
        width.mul_add(rest, left),
        height.mul_add(rest, top),
        width * SMALL,
        height * SMALL,
    ]
}

#[cfg(test)]
mod tests;
