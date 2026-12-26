// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The one electrical model (docs/architecture.md, section 2.1): a pin acts on its net as a source behind
//! a conductance, and reads it with two thresholds.

/// What a pin does to its net: a source behind a conductance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drive {
    pub source: Source,
    /// 0: high impedance.
    pub siemens: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// The part's own ground pin.
    Low,
    /// The part's own supply pin.
    High,
    /// Volts above the part's own ground pin.
    Volts(f64),
}

impl Drive {
    /// Not connected to anything inside the part.
    pub const OPEN: Drive = Drive {
        source: Source::Low,
        siemens: 0.0,
    };

    pub const fn low(siemens: f64) -> Drive {
        Drive {
            source: Source::Low,
            siemens,
        }
    }

    pub const fn high(siemens: f64) -> Drive {
        Drive {
            source: Source::High,
            siemens,
        }
    }
}

/// When a pin reads high or low. Between the two it keeps its last level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sense {
    /// Low at this and below.
    pub fall: f64,
    /// High at this and above. Not below `fall`.
    pub rise: f64,
    pub of: Of,
}

/// What the numbers of a [`Sense`] mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    /// Fractions of the way from the part's ground pin to its supply pin.
    Supply,
    /// Volts above the part's ground pin.
    Volts,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Level {
    #[default]
    Low,
    High,
}

impl Level {
    pub const fn is_high(self) -> bool {
        matches!(self, Level::High)
    }
}

impl From<bool> for Level {
    fn from(high: bool) -> Level {
        if high {
            Level::High
        } else {
            Level::Low
        }
    }
}

impl std::ops::Not for Level {
    type Output = Level;

    fn not(self) -> Level {
        Level::from(!self.is_high())
    }
}

/// Between them nothing overflows, however many pins a net has.
const MAX_SIEMENS: f64 = 1e9;
/// The range that islands are tested for, so that a net keeps its voltage when a resistor joins it.
pub(crate) const MAX_VOLTS: f64 = eon_prova_analog::MOST_VOLTS;
/// A path of more than 10^15 ohms is none: it would be insulation, not a part.
const MIN_SIEMENS: f64 = 1e-15;

/// What a part's own pins make of the words `Low` and `High`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rails {
    pub ground: f64,
    /// `None`: this part has no supply pin.
    pub supply: Option<f64>,
    /// False: it should have power and has none, so nothing in it conducts or reads.
    pub powered: bool,
}

/// A drive in volts of the whole circuit. This is what a net adds up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Branch {
    pub volts: f64,
    pub siemens: f64,
}

impl Rails {
    /// Any drive becomes a finite one: parts compute theirs from attributes that come from a file.
    pub fn branch(&self, drive: Drive) -> Branch {
        let volts = match drive.source {
            Source::Low => self.ground,
            Source::High => match self.supply {
                Some(volts) => volts,
                None => return Branch::default(),
            },
            Source::Volts(v) if v.is_nan() => return Branch::default(),
            Source::Volts(v) => (self.ground + v).clamp(-MAX_VOLTS, MAX_VOLTS),
        };
        // Also false for NaN.
        if self.powered && drive.siemens >= MIN_SIEMENS {
            let siemens = drive.siemens.min(MAX_SIEMENS);
            Branch { volts, siemens }
        } else {
            Branch::default()
        }
    }

    /// The thresholds in volts of the whole circuit; `None` if the part cannot read.
    pub fn thresholds(&self, sense: Sense) -> Option<Thresholds> {
        let scale = match sense.of {
            Of::Volts => 1.0,
            Of::Supply => self.supply? - self.ground,
        };
        self.powered.then_some(Thresholds {
            fall: self.ground + sense.fall * scale,
            rise: self.ground + sense.rise * scale,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Thresholds {
    fall: f64,
    rise: f64,
}

impl Thresholds {
    pub fn read(&self, volts: f64, last: Level) -> Level {
        if volts >= self.rise {
            Level::High
        } else if volts <= self.fall {
            Level::Low
        } else {
            last
        }
    }
}

/// The voltage of a net with nothing but pins: the mean of the sources, weighted by their conductances.
/// `None`: no conducting path to any source, it floats. The order of `branches` decides the last bits, so
/// it has to be the canonical one.
///
/// The mean is taken of the differences to the first source. So outputs that agree give exactly their
/// voltage, which the plain sum of products does not.
///
/// The second number is a bound: no more amperes than that flow from pins of the net into others of it.
pub(crate) fn solve(branches: impl Iterator<Item = Branch>) -> Option<(f64, f64)> {
    let mut conducting = branches.filter(|b| b.siemens > 0.0);
    let first = conducting.next()?;
    let (mut amps, mut siemens, mut most) = (0.0_f64, first.siemens, 0.0);
    for branch in conducting {
        let to_first = branch.siemens * (branch.volts - first.volts);
        amps += to_first;
        most += to_first.abs();
        siemens += branch.siemens;
    }
    Some((first.volts + amps / siemens, most))
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "the exact bits are the promise")]
mod tests {
    use super::*;

    const AT_5_V: Rails = Rails {
        ground: 0.0,
        supply: Some(5.0),
        powered: true,
    };
    const OUTPUT: f64 = 1.0 / 25.0;
    const PULL_UP: f64 = 1.0 / 35_000.0;

    fn volts(drives: &[Drive]) -> Option<f64> {
        solve(drives.iter().map(|&d| AT_5_V.branch(d))).map(|solved| solved.0)
    }

    #[test]
    fn one_output_gives_its_own_voltage() {
        assert_eq!(volts(&[Drive::high(OUTPUT)]), Some(5.0));
        assert_eq!(volts(&[Drive::low(OUTPUT), Drive::OPEN]), Some(0.0));
        let dac = |v| Drive {
            source: Source::Volts(v),
            siemens: 1e-3,
        };
        assert_eq!(volts(&[dac(1.234)]), Some(1.234));
    }

    #[test]
    fn outputs_that_agree_give_exactly_their_voltage() {
        let rails = Rails {
            supply: Some(3.3),
            ..AT_5_V
        };
        let drives = [OUTPUT, PULL_UP, 0.1, 1.0 / 3.0].map(|g| rails.branch(Drive::high(g)));
        assert_eq!(solve(drives.into_iter()), Some((3.3, 0.0)));
    }

    #[test]
    fn a_conflict_has_a_voltage_and_a_current() {
        let v = volts(&[Drive::high(OUTPUT), Drive::low(OUTPUT)]).unwrap();
        assert_eq!(v, 2.5);
        // 5 V across 2 * 25 ohms
        assert!(((5.0 - v) * OUTPUT - 0.1).abs() < 1e-15);
        // a pull-up loses against an open drain, by the divider of the two
        let v = volts(&[Drive::high(PULL_UP), Drive::low(OUTPUT)]).unwrap();
        assert!((v - 5.0 * 25.0 / 35_025.0).abs() < 1e-15);
    }

    #[test]
    fn a_net_without_a_conducting_path_floats() {
        assert_eq!(volts(&[]), None);
        assert_eq!(volts(&[Drive::OPEN, Drive::high(0.0)]), None);
    }

    #[test]
    fn the_level_is_kept_between_the_thresholds() {
        let sense = Sense {
            fall: 0.3,
            rise: 0.6,
            of: Of::Supply,
        };
        let avr = AT_5_V.thresholds(sense).unwrap();
        for last in [Level::Low, Level::High] {
            assert_eq!(avr.read(1.5, last), Level::Low);
            assert_eq!(avr.read(1.500_001, last), last);
            assert_eq!(avr.read(2.999_999, last), last);
            assert_eq!(avr.read(3.0, last), Level::High);
        }
        let ttl = Sense {
            fall: 0.8,
            rise: 2.0,
            of: Of::Volts,
        };
        let ttl = AT_5_V.thresholds(ttl).unwrap();
        assert_eq!(ttl.read(2.0, Level::Low), Level::High);
        assert_eq!(ttl.read(0.8, Level::High), Level::Low);
    }

    #[test]
    fn everything_is_measured_from_the_ground_of_the_part() {
        let lifted = Rails {
            ground: 2.0,
            supply: Some(5.0),
            powered: true,
        };
        let one = Drive {
            source: Source::Volts(1.0),
            siemens: 1.0,
        };
        assert_eq!(lifted.branch(one).volts, 3.0);
        assert_eq!(lifted.branch(Drive::low(1.0)).volts, 2.0);
        let half = Sense {
            fall: 0.5,
            rise: 0.5,
            of: Of::Supply,
        };
        let half = lifted.thresholds(half).unwrap();
        assert_eq!(half.read(3.4, Level::High), Level::Low);
        assert_eq!(half.read(3.5, Level::Low), Level::High);
    }

    #[test]
    fn without_power_nothing_conducts_and_nothing_is_read() {
        let off = Rails {
            powered: false,
            ..AT_5_V
        };
        assert_eq!(off.branch(Drive::high(OUTPUT)), Branch::default());
        assert_eq!(off.branch(Drive::low(OUTPUT)), Branch::default());
        let sense = Sense {
            fall: 1.0,
            rise: 2.0,
            of: Of::Volts,
        };
        assert_eq!(off.thresholds(sense), None);
    }

    #[test]
    fn whatever_a_part_computes_the_voltage_is_finite() {
        let bad = [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MAX,
            -1.0,
            f64::MIN_POSITIVE,
        ];
        for siemens in bad {
            for v in bad {
                let odd = Drive {
                    source: Source::Volts(v),
                    siemens,
                };
                for drives in [vec![odd; 3], vec![odd, Drive::high(OUTPUT)]] {
                    if let Some(v) = volts(&drives) {
                        assert!(v.is_finite(), "{odd:?}");
                    }
                }
            }
        }
    }
}
