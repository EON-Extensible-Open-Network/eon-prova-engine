// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Clocks are exact: for any frequency, any edge and any instant.

#![allow(
    clippy::disallowed_types,
    reason = "prop_oneof! of proptest puts its strategies into an Arc"
)]

use eon_prova_time::{Clock, Freq, SimTime, Span};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

const PS_PER_SECOND: u128 = 1_000_000_000_000;

fn freq() -> impl Strategy<Value = Freq> {
    prop_oneof![
        // what boards really have
        prop_oneof![
            Just(16_000_000),
            Just(8_000_000),
            Just(11_059_200),
            Just(32_768),
            Just(133_000_000)
        ]
        .prop_filter_map("a frequency", Freq::hz),
        (1..=Freq::MAX_NUM, 1..=Freq::MAX_DEN)
            .prop_filter_map("a frequency", |(n, d)| Freq::new(n, d)),
    ]
}

/// Small numbers as often as large ones.
fn any_size() -> impl Strategy<Value = u64> {
    (any::<u64>(), 0..64u32).prop_map(|(n, shift)| n >> shift)
}

/// The last edge a simulation can reach, by the definition and not by the code under test.
fn last_edge(freq: Freq) -> u64 {
    let edges = u128::from(u64::MAX - 1) * u128::from(freq.num());
    u64::try_from(edges / (u128::from(freq.den()) * PS_PER_SECOND)).unwrap_or(u64::MAX)
}

/// A frequency and two edges whose sum is still within the range of time.
fn freq_and_edges() -> impl Strategy<Value = (Freq, u64, u64)> {
    (freq(), any_size(), any_size()).prop_map(|(freq, a, b)| {
        let half = last_edge(freq) / 2 + 1;
        (freq, a % half, b % half)
    })
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 4096,
        // Next to this file; proptest cannot find that by itself for an integration test.
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/properties.regressions"
        )))),
        ..ProptestConfig::default()
    })]

    /// Edge n is the last whole picosecond that is not after n periods.
    #[test]
    fn an_edge_is_less_than_a_picosecond_early((freq, a, b) in freq_and_edges()) {
        let n = a + b;
        let at = Clock::new(SimTime::ZERO, freq).at(n);
        let exact = u128::from(n) * u128::from(freq.den()) * PS_PER_SECOND;
        let (ps, num) = (u128::from(at.ps()), u128::from(freq.num()));
        prop_assert!(ps * num <= exact && exact < (ps + 1) * num);
    }

    /// The error of a long run is not larger than the error of a short one.
    #[test]
    fn nothing_adds_up((freq, a, b) in freq_and_edges()) {
        let clock = Clock::new(SimTime::ZERO, freq);
        let whole = clock.at(a + b);
        let parts = clock.at(a).ps() + clock.at(b).ps();
        prop_assert!(whole.ps() == parts || whole.ps() == parts + 1);
    }

    /// Edges past the end of time are `NEVER`, and none before it is.
    #[test]
    fn time_ends_at_never(freq in freq(), further in any_size()) {
        let clock = Clock::new(SimTime::ZERO, freq);
        let last = last_edge(freq);
        prop_assert!(clock.at(last) < SimTime::NEVER);
        if let Some(past) = last.checked_add(2).and_then(|n| n.checked_add(further)) {
            prop_assert_eq!(clock.at(past), SimTime::NEVER);
        }
    }

    #[test]
    fn edge_at_or_after_is_the_exact_inverse(freq in freq(), origin in any_size(), t in any_size()) {
        let clock = Clock::new(SimTime::from_ps(origin), freq);
        let t = SimTime::from_ps(t);
        let n = clock.edge_at_or_after(t);
        prop_assert!(clock.at(n) >= t);
        prop_assert!(n == 0 || clock.at(n - 1) < t);
    }

    /// Changing the frequency moves no edge that has been, and loses less than a picosecond.
    #[test]
    fn retuning_keeps_the_edge(from in freq(), to in freq(), n in any_size(), m in any_size()) {
        let mut clock = Clock::new(SimTime::ZERO, from);
        let edge = clock.at(n);
        clock.retune(n, to);
        prop_assert_eq!(clock.at(0), edge);
        let on_its_own = Clock::new(SimTime::ZERO, to).at(m);
        prop_assert_eq!(clock.at(m), edge.after(Span::from_ps(on_its_own.ps())));
    }

    #[test]
    fn no_number_panics(num in any::<u64>(), den in any::<u32>(), ppm in any::<i32>(), n in any::<u64>()) {
        if let Some(freq) = Freq::new(num, den).and_then(|f| f.off_by_ppm(ppm)) {
            let mut clock = Clock::new(SimTime::from_ps(n), freq);
            clock.retune(n, freq);
            let _ = (clock.at(n), clock.edge_at_or_after(SimTime::NEVER));
        }
    }
}

#[test]
fn known_clocks() {
    let edge = |freq: Option<Freq>, n| Clock::new(SimTime::ZERO, freq.unwrap()).at(n).ps();
    assert_eq!(edge(Freq::hz(16_000_000), 1), 62_500);
    assert_eq!(
        edge(Freq::hz(133_000_000), 133_000_000 * 3600),
        3600 * 1_000_000_000_000
    );
    assert_eq!(
        edge(Freq::hz(11_059_200), 11_059_200 * 86_400),
        86_400 * 1_000_000_000_000
    );
    // A crystal 23 ppm fast, and the PLL of an RP2040.
    let fast = Freq::hz(16_000_000).unwrap().off_by_ppm(23).unwrap();
    assert_eq!((fast.num(), fast.den()), (16_000_368, 1));
    let pll = Freq::hz(12_000_000).unwrap().scaled(133, 12).unwrap();
    assert_eq!((pll.num(), pll.den()), (133_000_000, 1));
}

#[test]
fn frequencies_that_do_not_exist() {
    assert_eq!(Freq::hz(0), None);
    assert_eq!(Freq::new(1, 0), None);
    assert_eq!(Freq::hz(Freq::MAX_NUM + 1), None);
    assert_eq!(Freq::hz(16_000_000).unwrap().off_by_ppm(-1_000_000), None);
}
