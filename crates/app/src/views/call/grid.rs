//! Where the tiles of a call go: as large as the room allows, near a square to 16:9, the last row
//! in the middle. Below a useful size the grid grows downwards and scrolls.

pub(super) const GAP: f32 = 12.;
/// Wider than 16:9 or higher than wide looks wrong around one round picture.
const WIDEST: f32 = 16. / 9.;
/// A name and the signs beside it still fit.
pub(super) const LEAST: (f32, f32) = (150., 100.);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Grid {
    pub(super) columns: usize,
    pub(super) rows: usize,
    pub(super) tile: (f32, f32),
}

impl Grid {
    /// For `people` in a room of `width` and `height`.
    pub(super) fn new(people: usize, width: f32, height: f32) -> Self {
        let people = people.max(1);
        (1..=people)
            .map(|columns| Self::whole(people, columns, width, height))
            .filter(|grid| grid.tile.0 >= LEAST.0 && grid.tile.1 >= LEAST.1)
            .max_by(|a, b| a.area().total_cmp(&b.area()))
            .unwrap_or_else(|| Self::scrolled(people, width))
    }

    fn whole(people: usize, columns: usize, width: f32, height: f32) -> Self {
        let rows = people.div_ceil(columns);
        let (w, h) = (share(width, columns), share(height, rows));
        Self {
            columns,
            rows,
            tile: (w.min(h * WIDEST), h.min(w)),
        }
    }

    fn scrolled(people: usize, width: f32) -> Self {
        let fits = |columns: &usize| share(width, *columns) >= LEAST.0;
        let columns = (1..=people).take_while(fits).last().unwrap_or(1);
        let w = share(width, columns);
        Self {
            columns,
            rows: people.div_ceil(columns),
            tile: (w, (w / WIDEST).max(LEAST.1)),
        }
    }

    fn area(&self) -> f32 {
        self.tile.0 * self.tile.1
    }

    /// The left upper corner of tile `index` of `people`, in a room of `width` and `height`.
    pub(super) fn place(&self, index: usize, people: usize, width: f32, height: f32) -> (f32, f32) {
        let (row, column) = (index / self.columns, index % self.columns);
        let in_row = (people - row * self.columns).min(self.columns);
        let left = (width - span(self.tile.0, in_row)) / 2.;
        let top = ((height - span(self.tile.1, self.rows)) / 2.).max(0.);
        (
            left + step(self.tile.0, column),
            top + step(self.tile.1, row),
        )
    }

    /// How high all rows are together.
    pub(super) fn height(&self) -> f32 {
        span(self.tile.1, self.rows)
    }
}

/// One of `parts` equal shares of `whole`, with a gap between them.
fn share(whole: f32, parts: usize) -> f32 {
    (whole - GAP * count(parts.saturating_sub(1))) / count(parts)
}

fn span(size: f32, parts: usize) -> f32 {
    step(size, parts) - GAP
}

fn step(size: f32, parts: usize) -> f32 {
    (size + GAP) * count(parts)
}

/// A call holds 25 people.
#[allow(clippy::cast_precision_loss, reason = "a handful of tiles")]
fn count(parts: usize) -> f32 {
    parts as f32
}

#[cfg(test)]
mod tests;
