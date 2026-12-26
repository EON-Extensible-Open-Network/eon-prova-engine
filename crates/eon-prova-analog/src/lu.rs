// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Sparse elimination: a search for the order of the pivots that records what it does, and the replay of
//! that record on other values (docs/architecture.md, section 3.4).

/// A pivot is at least this part of its column, or a new order is needed.
const THRESHOLD: f64 = 1e-3;
/// The search is stricter, so that its order survives small changes.
const STRICT: f64 = 1e-2;
/// Two numbers of 32 bits each. A dense circuit of 360 unknowns needs as many.
const MOST_OPERATIONS: usize = 1 << 24;

struct Pivot {
    slot: u32,
    row: u32,
    column: u32,
    /// Ends in `lower` and `upper`; they start where those of the pivot before end.
    lower: u32,
    upper: u32,
}

/// A place under a pivot, and the end of its part of `operations`.
struct Lower {
    slot: u32,
    row: u32,
    operations: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoOrder {
    Singular,
    /// Whatever the values are, there is too much to eliminate.
    TooDense,
}

/// The record. Slots are places in the flat array of values; those of the matrix come first.
pub(crate) struct Order {
    pivots: Vec<Pivot>,
    lower: Vec<Lower>,
    /// Slot and column.
    upper: Vec<(u32, u32)>,
    /// Target and source of `target -= multiplier * source`.
    operations: Vec<(u32, u32)>,
    values: Vec<f64>,
    y: Vec<f64>,
}

impl Order {
    /// `places` are row and column of each value: sorted, none twice.
    pub fn find(
        size: usize,
        places: &[(u32, u32)],
        matrix: &[f64],
        work: &mut u64,
    ) -> Result<Order, NoOrder> {
        let mut rows: Vec<Vec<(u32, u32)>> = vec![Vec::new(); size];
        for (slot, &(row, column)) in places.iter().enumerate() {
            rows[row as usize].push((column, slot as u32));
        }
        let mut values = matrix.to_vec();
        let mut order = Order {
            pivots: Vec::with_capacity(size),
            lower: Vec::new(),
            upper: Vec::new(),
            operations: Vec::new(),
            values: Vec::new(),
            y: vec![0.0; size],
        };
        let mut left: Vec<u32> = (0..size as u32).collect();
        let mut columns = vec![(0.0_f64, 0_u32); size];
        let mut merged = Vec::new();
        while !left.is_empty() {
            let place =
                choose(&left, &rows, &values, &mut columns, work).ok_or(NoOrder::Singular)?;
            let (row, column, pivot) = place;
            left.retain(|&r| r != row);
            let source = std::mem::take(&mut rows[row as usize]);
            let source: Vec<_> = source.into_iter().filter(|e| e.0 != column).collect();
            for &r in &left {
                let target = &mut rows[r as usize];
                let Ok(at) = target.binary_search_by_key(&column, |e| e.0) else {
                    continue;
                };
                let slot = target.remove(at).1;
                let multiplier = values[slot as usize] / values[pivot as usize];
                if order.operations.len() + source.len() > MOST_OPERATIONS {
                    return Err(NoOrder::TooDense);
                }
                merged.clear();
                let mut old = target.iter().copied().peekable();
                for &(c, from) in &source {
                    while let Some(e) = old.next_if(|e| e.0 < c) {
                        merged.push(e);
                    }
                    let to = old.next_if(|e| e.0 == c).map_or_else(
                        || {
                            values.push(0.0);
                            values.len() as u32 - 1
                        },
                        |e| e.1,
                    );
                    merged.push((c, to));
                    values[to as usize] -= multiplier * values[from as usize];
                    order.operations.push((to, from));
                }
                merged.extend(old);
                *work += merged.len() as u64;
                std::mem::swap(target, &mut merged);
                order.lower.push(Lower {
                    slot,
                    row: r,
                    operations: order.operations.len() as u32,
                });
            }
            order
                .upper
                .extend(source.iter().map(|&(c, slot)| (slot, c)));
            order.pivots.push(Pivot {
                slot: pivot,
                row,
                column,
                lower: order.lower.len() as u32,
                upper: order.upper.len() as u32,
            });
        }
        order.values = values;
        Ok(order)
    }

    /// Eliminates other values in the same order. False: a pivot is too small for its column.
    pub fn factor(&mut self, matrix: &[f64], work: &mut u64) -> bool {
        *work += (self.operations.len() + self.values.len()) as u64;
        self.values.fill(0.0);
        self.values[..matrix.len()].copy_from_slice(matrix);
        let v = &mut self.values;
        let (mut from, mut operation, mut largest) = (0, 0, 0.0_f64);
        for pivot in &self.pivots {
            let value = v[pivot.slot as usize];
            if value.abs() <= 0.0 || !value.is_finite() {
                return false;
            }
            for lower in &self.lower[from as usize..pivot.lower as usize] {
                let multiplier = v[lower.slot as usize] / value;
                v[lower.slot as usize] = multiplier;
                largest = largest.max(multiplier.abs());
                for &(to, from) in &self.operations[operation as usize..lower.operations as usize] {
                    v[to as usize] -= multiplier * v[from as usize];
                }
                operation = lower.operations;
            }
            from = pivot.lower;
        }
        largest <= 1.0 / THRESHOLD
    }

    /// The solution of the system that was factored last, in place of its right side.
    pub fn solve(&mut self, b: &mut [f64]) {
        let mut from = 0;
        for pivot in &self.pivots {
            let above = b[pivot.row as usize];
            for lower in &self.lower[from as usize..pivot.lower as usize] {
                b[lower.row as usize] -= self.values[lower.slot as usize] * above;
            }
            from = pivot.lower;
        }
        for (i, pivot) in self.pivots.iter().enumerate().rev() {
            let from = i.checked_sub(1).map_or(0, |i| self.pivots[i].upper);
            let mut sum = b[pivot.row as usize];
            for &(slot, column) in &self.upper[from as usize..pivot.upper as usize] {
                sum -= self.values[slot as usize] * self.y[column as usize];
            }
            self.y[pivot.column as usize] = sum / self.values[pivot.slot as usize];
        }
        b.copy_from_slice(&self.y);
    }
}

/// Row, column and slot of the next pivot: the least fill (Markowitz), then the largest for its column,
/// then the first.
fn choose(
    left: &[u32],
    rows: &[Vec<(u32, u32)>],
    values: &[f64],
    columns: &mut [(f64, u32)],
    work: &mut u64,
) -> Option<(u32, u32, u32)> {
    columns.fill((0.0, 0));
    *work += columns.len() as u64;
    for &row in left {
        let entries = &rows[row as usize];
        *work += 2 * entries.len() as u64;
        for &(column, slot) in entries {
            let c = &mut columns[column as usize];
            *c = (c.0.max(values[slot as usize].abs()), c.1 + 1);
        }
    }
    let mut best = None;
    let (mut least, mut largest) = (u64::MAX, 0.0);
    for &row in left {
        let entries = &rows[row as usize];
        for &(column, slot) in entries {
            let (most, count) = columns[column as usize];
            let value = values[slot as usize].abs();
            // Also skips a value that is not a number.
            let fits = value > 0.0 && most.is_finite() && value >= most * STRICT;
            let fill = (entries.len() as u64 - 1) * u64::from(count - 1);
            if fits && (fill < least || (fill == least && value / most > largest)) {
                (least, largest) = (fill, value / most);
                best = Some((row, column, slot));
            }
        }
    }
    best
}
