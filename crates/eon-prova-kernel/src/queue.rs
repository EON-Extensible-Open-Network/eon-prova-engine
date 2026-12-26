// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What happens when (docs/architecture.md, section 1.2).

use eon_prova_time::{SimTime, Span};

/// How long a part takes to answer: 1 ns or more, because nothing answers in no time. That rule makes
/// the order of the parts within an instant meaningless and a loop of gates an oscillator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Delay(Span);

impl Delay {
    pub const MIN: Delay = Delay(Span::from_ns(1));

    /// Less than [`Delay::MIN`] becomes that.
    pub const fn new(span: Span) -> Delay {
        if span.ps() < Delay::MIN.0.ps() {
            Delay::MIN
        } else {
            Delay(span)
        }
    }

    pub const fn span(self) -> Span {
        self.0
    }
}

const NOWHERE: u32 = u32::MAX;

/// A binary heap of (time, slot). A slot is something that can happen: this pin changes, that timer of
/// that part is due. It is in the heap at most once, and the slots are numbered when the circuit is
/// loaded, by kind, then target, then tag. So the heap cannot grow beyond the circuit, two entries never
/// compare equal, and nothing depends on the order of insertion.
#[derive(Clone, Debug, Default)]
pub(crate) struct Queue {
    heap: Vec<(SimTime, u32)>,
    /// Where in the heap a slot is, or `NOWHERE`.
    position: Vec<u32>,
}

impl Queue {
    pub fn new(slots: usize) -> Queue {
        Queue {
            heap: Vec::new(),
            position: vec![NOWHERE; slots],
        }
    }

    /// The time of the next thing; [`SimTime::NEVER`] if there is none.
    #[inline]
    pub fn next(&self) -> SimTime {
        self.heap.first().map_or(SimTime::NEVER, |e| e.0)
    }

    /// From now on the slot is due at `at` and at no other time. At [`SimTime::NEVER`] it is not due.
    pub fn set(&mut self, slot: u32, at: SimTime) {
        if at == SimTime::NEVER {
            return self.clear(slot);
        }
        let place = self.position[slot as usize];
        let place = if place == NOWHERE {
            self.heap.push((at, slot));
            self.heap.len() - 1
        } else {
            self.heap[place as usize].0 = at;
            place as usize
        };
        self.settle(place);
    }

    pub fn clear(&mut self, slot: u32) {
        let place = self.position[slot as usize];
        if place != NOWHERE {
            self.remove(place as usize);
        }
    }

    /// Takes one slot that is due at `at`, the time of [`Queue::next`].
    pub fn take(&mut self, at: SimTime) -> Option<u32> {
        let &(due, slot) = self.heap.first()?;
        (due <= at).then(|| {
            self.remove(0);
            slot
        })
    }

    fn remove(&mut self, place: usize) {
        let (_, slot) = self.heap.swap_remove(place);
        self.position[slot as usize] = NOWHERE;
        if place < self.heap.len() {
            self.settle(place);
        }
    }

    /// Moves the entry at `place`, the only one that may be wrong there, to where it belongs.
    fn settle(&mut self, mut place: usize) {
        let entry = self.heap[place];
        while place > 0 {
            let above = (place - 1) / 2;
            if self.heap[above] <= entry {
                break;
            }
            self.put(place, self.heap[above]);
            place = above;
        }
        loop {
            let left = 2 * place + 1;
            let Some(&first) = self.heap.get(left) else {
                break;
            };
            let (below, least) = match self.heap.get(left + 1) {
                Some(&second) if second < first => (left + 1, second),
                _ => (left, first),
            };
            if entry <= least {
                break;
            }
            self.put(place, least);
            place = below;
        }
        self.put(place, entry);
    }

    fn put(&mut self, place: usize, entry: (SimTime, u32)) {
        self.heap[place] = entry;
        self.position[entry.1 as usize] = place as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn no_delay_is_shorter_than_a_nanosecond() {
        assert_eq!(Delay::new(Span::ZERO), Delay::MIN);
        assert_eq!(Delay::new(Span::from_ps(999)).span(), Span::from_ns(1));
        assert_eq!(Delay::new(Span::from_ps(1_001)).span().ps(), 1_001);
    }

    #[test]
    fn the_queue_does_what_a_sorted_table_does() {
        const SLOTS: u32 = 40;
        let mut queue = Queue::new(SLOTS as usize);
        let mut table: BTreeMap<u32, SimTime> = BTreeMap::new();
        let mut random = 1_u64;
        let mut next = |below: u64| {
            random = random
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (random >> 33) % below
        };
        for _ in 0..50_000 {
            let slot = next(u64::from(SLOTS)) as u32;
            // few different times, so that many are equal
            let at = SimTime::from_ps(next(12));
            match next(4) {
                0 | 1 => {
                    queue.set(slot, at);
                    table.insert(slot, at);
                }
                2 => {
                    queue.clear(slot);
                    table.remove(&slot);
                }
                _ => {
                    let first = table.iter().map(|(&slot, &at)| (at, slot)).min();
                    assert_eq!(queue.next(), first.map_or(SimTime::NEVER, |f| f.0));
                    assert_eq!(queue.take(queue.next()), first.map(|f| f.1));
                    first.map(|f| table.remove(&f.1));
                }
            }
            assert_eq!(queue.heap.len(), table.len());
        }
    }

    #[test]
    fn never_is_not_in_the_queue() {
        let mut queue = Queue::new(2);
        queue.set(1, SimTime::from_ps(5));
        assert_eq!(queue.take(SimTime::from_ps(4)), None);
        queue.set(1, SimTime::NEVER);
        assert_eq!(queue.next(), SimTime::NEVER);
        assert_eq!(queue.take(SimTime::NEVER), None);
    }
}
