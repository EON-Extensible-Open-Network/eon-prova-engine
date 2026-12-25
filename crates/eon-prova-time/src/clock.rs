// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

use crate::{SimTime, Span};

const PS_PER_SECOND: u64 = 1_000_000_000_000;

/// An exact frequency: a fraction of hertz in lowest terms, at most 10^12 / 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Freq {
    num: u64,
    den: u32,
}

impl Freq {
    pub const MAX_NUM: u64 = 1_000_000_000_000;
    pub const MAX_DEN: u32 = 1_000_000;

    /// `num / den` hertz. `None` for zero and for a fraction outside the limits above.
    pub const fn new(num: u64, den: u32) -> Option<Freq> {
        Freq::reduced(num as u128, den as u128)
    }

    /// A whole number of hertz.
    pub const fn hz(hz: u64) -> Option<Freq> {
        Freq::new(hz, 1)
    }

    /// The frequency of an oscillator that is `ppm` millionths faster (or slower) than this one.
    pub const fn off_by_ppm(self, ppm: i32) -> Option<Freq> {
        let millionths = 1_000_000 + ppm as i64;
        if millionths <= 0 {
            return None;
        }
        Freq::reduced(
            self.num as u128 * millionths as u128,
            self.den as u128 * 1_000_000,
        )
    }

    /// `times / by` of this frequency, as a PLL or a divider makes it.
    pub const fn scaled(self, times: u32, by: u32) -> Option<Freq> {
        Freq::reduced(
            self.num as u128 * times as u128,
            self.den as u128 * by as u128,
        )
    }

    pub const fn num(self) -> u64 {
        self.num
    }

    pub const fn den(self) -> u32 {
        self.den
    }

    const fn reduced(num: u128, den: u128) -> Option<Freq> {
        if num == 0 || den == 0 {
            return None;
        }
        let (mut a, mut b) = (num, den);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let (num, den) = (num / a, den / a);
        if num > Freq::MAX_NUM as u128 || den > Freq::MAX_DEN as u128 {
            return None;
        }
        Some(Freq {
            num: num as u64,
            den: den as u32,
        })
    }
}

/// The edges of an oscillator. The instant of edge `n` is always computed from `n`, so an edge is less
/// than 1 ps early and the error never adds up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Clock {
    origin: SimTime,
    freq: Freq,
    /// The period, if it is a whole number of picoseconds, else 0. Saves the division.
    whole: u64,
}

impl Clock {
    /// Edge 0 is at `origin`.
    pub const fn new(origin: SimTime, freq: Freq) -> Clock {
        let ps = freq.den as u128 * PS_PER_SECOND as u128;
        let whole = if ps.is_multiple_of(freq.num as u128) {
            // At most 10^18, for a millionth of a hertz.
            (ps / freq.num as u128) as u64
        } else {
            0
        };
        Clock {
            origin,
            freq,
            whole,
        }
    }

    pub const fn freq(&self) -> Freq {
        self.freq
    }

    /// The instant of edge `n`; [`SimTime::NEVER`] when that is past the range.
    #[inline]
    pub const fn at(&self, n: u64) -> SimTime {
        let ps = if self.whole != 0 {
            n.saturating_mul(self.whole)
        } else {
            // n < 2^64, den < 2^20 and 10^12 < 2^40: the product fits.
            let ps = n as u128 * self.freq.den as u128 * PS_PER_SECOND as u128;
            let ps = ps / self.freq.num as u128;
            if ps > u64::MAX as u128 {
                u64::MAX
            } else {
                ps as u64
            }
        };
        self.origin.after(Span::from_ps(ps))
    }

    /// The first edge at `t` or later.
    #[inline]
    pub const fn edge_at_or_after(&self, t: SimTime) -> u64 {
        let ps = t.since(self.origin).ps();
        if self.whole != 0 {
            return ps.div_ceil(self.whole);
        }
        // floor(n * p) >= ps exactly when n * p >= ps, because ps is whole. num <= 10^12, so the result
        // is not larger than ps.
        let per = self.freq.den as u128 * PS_PER_SECOND as u128;
        (ps as u128 * self.freq.num as u128).div_ceil(per) as u64
    }

    /// From edge `n` on the oscillator runs at `freq`. Edge `n` stays where it is and becomes edge 0.
    pub const fn retune(&mut self, n: u64, freq: Freq) {
        *self = Clock::new(self.at(n), freq);
    }
}
