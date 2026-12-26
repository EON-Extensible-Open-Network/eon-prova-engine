// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What has happened, in the one order that does not depend on how the simulation was run
//! (docs/architecture.md, section 6): by time, then by part, then levels before serial bytes before
//! diagnostics before views, then by the number of the pin, port or view.
//!
//! The hash of the trace is the 64-bit FNV-1a of all entries, each written as the time (u64, little
//! endian), one letter, the id of the part and a zero byte, and then
//! `L`: name of the pin, 0, level; `S`: port, byte;
//! `D`: code, 0, number of pins (u32), their names with a 0 each, number of values (u32), the values, and
//! if there is a pin of another part its id and its name with a 0 each;
//! `V`: number of the view, kind, bytes. Indices are never in it, so it survives a change of their meaning.

use crate::load::Names;
use crate::{Diagnostic, Level, ViewValue};
use eon_prova_time::SimTime;
use std::fmt::Write;

#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub at: SimTime,
    pub part: u32,
    pub what: What,
}

#[derive(Clone, Debug)]
pub(crate) enum What {
    Level {
        pin: u16,
        level: Level,
    },
    /// `began` is not in the trace: the levels on the net say it.
    Serial {
        port: u8,
        byte: u8,
        began: SimTime,
    },
    Diagnostic(Diagnostic),
    View {
        view: u8,
        value: ViewValue,
    },
    /// For the meters of the kernel that look at several groups: the share `place` of one of them. It is
    /// neither in the trace nor in what a host sees.
    Flow {
        meter: u32,
        place: u32,
        amps: f64,
    },
}

impl Entry {
    /// Entries with the same key come from one part and are kept in the order in which it made them.
    pub fn key(&self) -> (SimTime, u32, u8, u16) {
        let (kind, index) = match self.what {
            What::Level { pin, .. } => (0, pin),
            What::Serial { port, .. } => (1, port.into()),
            What::Diagnostic(_) => (2, 0),
            What::View { view, .. } => (3, view.into()),
            What::Flow { .. } => (4, 0),
        };
        (self.at, self.part, kind, index)
    }
}

/// What is done with the trace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TraceMode {
    /// Nothing. The fastest, for a window.
    #[default]
    Off,
    /// Only its hash is kept.
    Hash,
    /// The hash and the text, for finding the first difference.
    Keep,
}

#[derive(Clone, Debug)]
pub(crate) struct Trace {
    pub mode: TraceMode,
    pub hash: Fnv,
    pub lines: Vec<String>,
    pub most_lines: usize,
}

impl Trace {
    pub fn add(&mut self, entry: &Entry, names: &Names) {
        if self.mode == TraceMode::Off || matches!(entry.what, What::Flow { .. }) {
            return;
        }
        self.hash.entry(entry, names);
        if self.mode == TraceMode::Keep && self.lines.len() < self.most_lines {
            self.lines.push(line(entry, names));
        }
    }
}

fn line(entry: &Entry, names: &Names) -> String {
    let part = names.part(entry.part);
    let mut line = format!("{} {part}", entry.at);
    // Writing into a String cannot fail.
    let _ = match &entry.what {
        What::Level { pin, level } => {
            write!(line, ":{} {level:?}", names.pin(entry.part, *pin))
        }
        What::Serial { port, byte, .. } => write!(line, " serial {port}: {byte:#04x}"),
        What::Diagnostic(d) => {
            let pins: Vec<&str> = d.pins.iter().map(|&p| names.pin(entry.part, p)).collect();
            let _ = write!(line, " {:?} {} {pins:?} {:?}", d.severity, d.code, d.values);
            d.other.map_or(Ok(()), |(part, pin)| {
                write!(line, " {}:{}", names.part(part.0), names.pin(part.0, pin))
            })
        }
        What::View { view, value } => write!(line, " view {view}: {value:?}"),
        What::Flow { .. } => Ok(()),
    };
    line
}

/// FNV-1a with 64 bits.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fnv(pub u64);

impl Default for Fnv {
    fn default() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }

    fn name(&mut self, name: &str) {
        self.bytes(name.as_bytes());
        self.bytes(&[0]);
    }

    fn entry(&mut self, entry: &Entry, names: &Names) {
        self.bytes(&entry.at.ps().to_le_bytes());
        let letter = match entry.what {
            What::Level { .. } => b'L',
            What::Serial { .. } => b'S',
            What::Diagnostic(_) => b'D',
            What::View { .. } => b'V',
            What::Flow { .. } => return,
        };
        self.bytes(&[letter]);
        self.name(names.part(entry.part));
        match &entry.what {
            What::Level { pin, level } => {
                self.name(names.pin(entry.part, *pin));
                self.bytes(&[u8::from(level.is_high())]);
            }
            What::Serial { port, byte, .. } => self.bytes(&[*port, *byte]),
            What::Diagnostic(d) => {
                self.name(d.code);
                self.bytes(&(d.pins.len() as u32).to_le_bytes());
                for &pin in &d.pins {
                    self.name(names.pin(entry.part, pin));
                }
                self.bytes(&(d.values.len() as u32).to_le_bytes());
                for value in &d.values {
                    self.bytes(&value.to_le_bytes());
                }
                if let Some((part, pin)) = d.other {
                    self.name(names.part(part.0));
                    self.name(names.pin(part.0, pin));
                }
            }
            What::View { view, value } => {
                let (kind, bytes, length) = value.encode();
                self.bytes(&[*view, kind]);
                self.bytes(&bytes[..length]);
            }
            What::Flow { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_1a_of_the_published_test_strings() {
        for (text, hash) in [
            ("", 0xcbf2_9ce4_8422_2325),
            ("a", 0xaf63_dc4c_8601_ec8c),
            ("foobar", 0x8594_4171_f739_67e8),
        ] {
            let mut fnv = Fnv::default();
            fnv.bytes(text.as_bytes());
            assert_eq!(fnv.0, hash, "{text}");
        }
    }
}
