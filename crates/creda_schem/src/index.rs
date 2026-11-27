//! A grid index: which things are in a rectangle, or near a point,
//! without visiting every thing.
//!
//! The sheet is cut into square cells. Each thing is listed in every cell
//! its bounds touch. A question looks only in the cells it touches.

use std::collections::HashMap;

use crate::view::Rect;

/// The side of a cell, in grid units.
const CELL: f64 = 8.0;

fn cell(value: f64) -> i64 {
    (value / CELL).floor() as i64
}

pub struct Index {
    bounds: Vec<Rect>,
    cells: HashMap<(i64, i64), Vec<u32>>,
}

impl Index {
    /// An index of things known by their numbers, 0 and up, given the
    /// bounds of each.
    pub fn new(bounds: Vec<Rect>) -> Index {
        let mut cells: HashMap<(i64, i64), Vec<u32>> = HashMap::new();
        for (number, rect) in bounds.iter().enumerate() {
            for x in cell(rect.x0)..=cell(rect.x1) {
                for y in cell(rect.y0)..=cell(rect.y1) {
                    cells.entry((x, y)).or_default().push(number as u32);
                }
            }
        }
        Index { bounds, cells }
    }

    pub fn len(&self) -> usize {
        self.bounds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bounds.is_empty()
    }

    pub fn bounds(&self, number: usize) -> &Rect {
        &self.bounds[number]
    }

    /// The numbers of the things whose bounds touch `rect`, in order.
    pub fn in_rect(&self, rect: &Rect) -> Vec<usize> {
        let (x0, x1, y0, y1) = (cell(rect.x0), cell(rect.x1), cell(rect.y0), cell(rect.y1));
        let asked = (x1 - x0 + 1).saturating_mul(y1 - y0 + 1);
        let touches = |number: &usize| self.bounds[*number].intersects(rect);
        // A question about most of the sheet is answered faster by
        // looking at every thing than at every cell.
        if asked < 0 || asked as u64 > self.bounds.len() as u64 {
            return (0..self.bounds.len()).filter(touches).collect();
        }
        let mut found: Vec<usize> = Vec::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                if let Some(numbers) = self.cells.get(&(x, y)) {
                    found.extend(numbers.iter().map(|&number| number as usize));
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        found.retain(touches);
        found
    }

    /// The numbers of the things whose bounds are within `radius` of
    /// `point`, in order.
    pub fn near(&self, point: (f64, f64), radius: f64) -> Vec<usize> {
        let square = Rect {
            x0: point.0 - radius,
            y0: point.1 - radius,
            x1: point.0 + radius,
            y1: point.1 + radius,
        };
        let mut found = self.in_rect(&square);
        found.retain(|&number| distance(point, &self.bounds[number]) <= radius);
        found
    }
}

/// How far a point is from a rectangle; zero inside it.
pub fn distance(point: (f64, f64), rect: &Rect) -> f64 {
    let dx = (rect.x0 - point.0).max(point.0 - rect.x1).max(0.0);
    let dy = (rect.y0 - point.1).max(point.1 - rect.y1).max(0.0);
    dx.hypot(dy)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SplitMix64.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        /// A number from `low` up to `high`, in quarters.
        fn between(&mut self, low: i64, high: i64) -> f64 {
            low as f64 + (self.next() % (4 * (high - low) as u64)) as f64 / 4.0
        }

        fn rect(&mut self, span: i64, size: i64) -> Rect {
            let (x, y) = (self.between(-span, span), self.between(-span, span));
            Rect {
                x0: x,
                y0: y,
                x1: x + self.between(0, size),
                y1: y + self.between(0, size),
            }
        }
    }

    #[test]
    fn answers_as_looking_at_everything_does() {
        let mut rng = Rng(7);
        for round in 0..40 {
            let count = [0, 1, 5, 60, 700][round % 5];
            let bounds: Vec<Rect> = (0..count)
                .map(|_| rng.rect(100, [1, 6, 40][round % 3]))
                .collect();
            let index = Index::new(bounds.clone());
            assert_eq!(index.len(), count);
            for question in 0..60 {
                // Small questions, large ones, and ones off the sheet.
                let rect = rng.rect([100, 300][question % 2], [2, 30, 400][question % 3]);
                let expected: Vec<usize> = (0..count)
                    .filter(|&n| bounds[n].intersects(&rect))
                    .collect();
                assert_eq!(index.in_rect(&rect), expected, "round {round}, {rect:?}");

                let point = (rect.x0, rect.y0);
                let radius = [0.0, 0.5, 3.0, 25.0][question % 4];
                let expected: Vec<usize> = (0..count)
                    .filter(|&n| distance(point, &bounds[n]) <= radius)
                    .collect();
                assert_eq!(
                    index.near(point, radius),
                    expected,
                    "round {round}, {point:?} {radius}"
                );
            }
        }
    }

    #[test]
    fn distance_to_a_rectangle() {
        let rect = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 4.0,
            y1: 2.0,
        };
        assert_eq!(distance((1.0, 1.0), &rect), 0.0);
        assert_eq!(distance((4.0, 2.0), &rect), 0.0);
        assert_eq!(distance((-3.0, 1.0), &rect), 3.0);
        assert_eq!(distance((7.0, 6.0), &rect), 5.0);
    }
}
