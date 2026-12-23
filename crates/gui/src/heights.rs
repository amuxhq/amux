//! How tall the rows of a list are, and how much any stretch of them comes to
//! without going through it: a chat's rows run to tens of thousands, and every
//! key asks how far it is to both ends.

use std::ops::Range;

#[derive(Clone, Debug, Default)]
pub(crate) struct Heights {
    tall: Vec<i32>,
    /// A Fenwick tree: each holds what so many rows up to its own come to, as
    /// many as the lowest bit of its place, counted from one, is worth.
    sums: Vec<i64>,
    #[cfg(test)]
    pub read: std::cell::Cell<usize>,
}

/// The place that holds what comes before the rows this one does.
fn before(place: usize) -> usize {
    place & (place - 1)
}

impl Heights {
    pub fn len(&self) -> usize {
        self.tall.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tall.is_empty()
    }

    pub fn at(&self, row: usize) -> i32 {
        self.tall[row]
    }

    pub fn get(&self, row: usize) -> Option<i32> {
        self.tall.get(row).copied()
    }

    /// What all the rows before this one come to.
    pub fn above(&self, row: usize) -> i64 {
        let mut place = row;
        let mut sum = 0;
        while place > 0 {
            #[cfg(test)]
            self.read.set(self.read.get() + 1);
            sum += self.sums[place - 1];
            place = before(place);
        }
        sum
    }

    /// The row that is so far down them all; the last, for what is past it.
    pub fn row_at(&self, down: i64) -> usize {
        let (mut row, mut left) = (0, down);
        let mut step = self.sums.len().checked_ilog2().map_or(0, |it| 1 << it);
        while step > 0 {
            if let Some(sum) = self.sums.get(row + step - 1)
                && *sum <= left
            {
                (row, left) = (row + step, left - sum);
            }
            step /= 2;
        }
        row.min(self.sums.len().saturating_sub(1))
    }

    pub fn set(&mut self, row: usize, tall: i32) {
        let more = i64::from(tall - std::mem::replace(&mut self.tall[row], tall));
        let mut place = row + 1;
        while more != 0 && place <= self.sums.len() {
            self.sums[place - 1] += more;
            place += place.isolate_lowest_one();
        }
    }

    pub fn splice(&mut self, rows: Range<usize>, with: Vec<i32>) {
        let from = rows.start;
        self.tall.splice(rows, with);
        self.sum_from(from);
    }

    pub fn change_all(&mut self, change: impl FnMut(&mut i32)) {
        self.tall.iter_mut().for_each(change);
        self.sum_from(0);
    }

    fn sum_from(&mut self, row: usize) {
        self.sums.truncate(row);
        for row in row..self.tall.len() {
            #[cfg(test)]
            self.read.set(self.read.get() + 1);
            let mut sum = i64::from(self.tall[row]);
            let mut place = row;
            while place > before(row + 1) {
                sum += self.sums[place - 1];
                place = before(place);
            }
            self.sums.push(sum);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_rows_come_to_is_level_with_them_however_they_change() {
        let mut heights = Heights::default();
        let mut plain: Vec<i32> = Vec::new();
        let mut dice = 7_usize;
        for step in 0..400 {
            dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);
            let at = dice % (plain.len() + 1);
            let tall = (dice >> 8) as i32 % 90;
            match step % 4 {
                0 | 1 => {
                    let to = (at + dice % 3).min(plain.len());
                    let with = vec![tall; dice % 11];
                    plain.splice(at..to, with.clone());
                    heights.splice(at..to, with);
                }
                2 if at < plain.len() => {
                    plain[at] = tall;
                    heights.set(at, tall);
                }
                _ => {
                    plain.iter_mut().for_each(|it| *it += 1);
                    heights.change_all(|it| *it += 1);
                }
            }
            for row in 0..=plain.len() {
                let sum: i32 = plain[..row].iter().sum();
                assert_eq!(heights.above(row), i64::from(sum), "step {step}, row {row}");
            }
            let down = (dice >> 4) as i64 % (heights.above(plain.len()) + 50);
            let row = (1..plain.len()).find(|row| heights.above(*row) > down);
            let row = row.map_or(plain.len().saturating_sub(1), |row| row - 1);
            assert_eq!(heights.row_at(down), row, "step {step}, {down} down");
        }
    }
}
