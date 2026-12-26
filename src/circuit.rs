// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What a host asks for (docs/architecture.md, sections 9, 10 and 16), and why it cannot have it.

use eon_prova_firmware::Image;
use eon_prova_kernel::PinRef;
use std::fmt;

/// A project as the engine sees it. The order of the lists means nothing.
#[derive(Clone, Debug, Default)]
pub struct Circuit {
    /// For noise. No part has any yet.
    pub seed: u64,
    pub parts: Vec<PartSpec>,
    pub connections: Vec<(PinRef, PinRef)>,
    /// At most one for each part, by its id.
    pub programs: Vec<(String, Image)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PartSpec {
    /// 1 to 64 of `A-Z a-z 0-9 _ -`.
    pub id: String,
    /// The name of a type in the [`crate::PartLibrary`], for example `arduino-uno-r3`.
    pub kind: String,
    /// Those that are not given have the value of the type.
    pub attrs: Vec<(String, AttrValue)>,
}

impl PartSpec {
    pub fn new(id: &str, kind: &str) -> PartSpec {
        PartSpec {
            id: id.into(),
            kind: kind.into(),
            attrs: Vec::new(),
        }
    }

    #[must_use]
    pub fn with(mut self, name: &str, value: impl Into<AttrValue>) -> PartSpec {
        self.attrs.push((name.into(), value.into()));
        self
    }
}

/// Numbers are in SI units.
#[derive(Clone, Debug, PartialEq)]
pub enum AttrValue {
    Number(f64),
    Text(String),
}

impl From<f64> for AttrValue {
    fn from(number: f64) -> AttrValue {
        AttrValue::Number(number)
    }
}

impl From<&str> for AttrValue {
    fn from(text: &str) -> AttrValue {
        AttrValue::Text(text.into())
    }
}

/// Something odd in a circuit that can be simulated all the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// The type of the part does not know this attribute.
    UnknownAttribute { part: String, name: String },
    /// A part of type `unsupported`: its wires stay, and nothing else of it is there.
    Unsupported { part: String },
    /// An LED of a colour that has no junction of its own, simulated as `used`. `given` is the text of the
    /// project, at most 64 characters of it, control characters replaced by U+FFFD.
    UnknownColor {
        part: String,
        given: String,
        used: &'static str,
    },
}

/// Why a circuit cannot be simulated, and where.
#[derive(Clone, Debug, PartialEq)]
pub enum LoadError {
    /// Pins, wires, ids and limits. The number of a wire is the one in [`Circuit::connections`].
    Circuit(eon_prova_kernel::LoadError),
    /// Not 1 to 64 of `A-Z a-z 0-9 _ -`.
    PartId(String),
    UnknownType {
        part: String,
        kind: String,
    },
    /// Given twice, not a value of its kind, or out of its range.
    Attribute {
        part: String,
        name: String,
    },
    Program {
        part: String,
        problem: ProgramProblem,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramProblem {
    /// There is no such part, or it takes no program.
    NoChip,
    /// The part has two.
    Two,
    /// It is not for this kind of chip.
    Target,
    /// Behind the end of the memory.
    Size,
}

impl From<eon_prova_kernel::LoadError> for LoadError {
    fn from(error: eon_prova_kernel::LoadError) -> LoadError {
        LoadError::Circuit(error)
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Circuit(error) => error.fmt(f),
            LoadError::PartId(id) => write!(f, "not a part id: {id:?}"),
            LoadError::UnknownType { part, kind } => write!(f, "{part}: no part type {kind:?}"),
            LoadError::Attribute { part, name } => write!(f, "{part}: a wrong {name:?}"),
            LoadError::Program { part, problem } => {
                let problem = match problem {
                    ProgramProblem::NoChip => "nothing here takes a program",
                    ProgramProblem::Two => "two programs",
                    ProgramProblem::Target => "a program for another kind of chip",
                    ProgramProblem::Size => "the program does not fit",
                };
                write!(f, "{part}: {problem}")
            }
        }
    }
}

impl std::error::Error for LoadError {}
