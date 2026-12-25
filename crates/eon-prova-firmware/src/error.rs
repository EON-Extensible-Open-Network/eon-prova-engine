// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What can be wrong with a firmware file.

use std::fmt;

/// Where in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// A line of a HEX file, from 1.
    Line(usize),
    /// A byte offset in a binary file.
    Offset(usize),
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Place::Line(line) => write!(f, "line {line}"),
            Place::Offset(offset) => write!(f, "offset {offset:#x}"),
        }
    }
}

/// What is wrong with a line of Intel HEX.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HexProblem {
    /// Not `:` followed by pairs of hexadecimal digits.
    Syntax,
    /// The length byte does not match the length of the line.
    Length,
    /// The checksum does not add up.
    Checksum,
    /// A record type above 05.
    RecordType(u8),
    /// A record of this type with the wrong number of data bytes.
    RecordSize(u8),
    /// Data beyond the end of a 64 KiB segment or of the address space.
    AddressWrap,
    /// Something follows the end-of-file record.
    AfterEnd,
    /// The file ends without an end-of-file record.
    NoEnd,
}

/// What is wrong with an ELF file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElfProblem {
    /// No ELF magic number.
    NotElf,
    /// Not 32-bit little endian.
    Class,
    /// Not an executable (an object file, for instance).
    NotExecutable,
    /// Built for another machine (the number from the header).
    Machine(u16),
    /// The file is shorter than it says.
    Truncated,
    /// Program headers of an impossible size.
    HeaderSize,
    /// A segment runs past the end of the 32-bit address space.
    AddressWrap,
    /// The segments hold more than the file could honestly need.
    TooMuchData,
}

/// Why a file could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Error {
    /// The file is larger than [`crate::Limits::input`].
    InputTooLarge { size: usize, limit: usize },
    /// A HEX file, at a line.
    Hex { line: usize, problem: HexProblem },
    /// An ELF file, at a byte offset.
    Elf { offset: usize, problem: ElfProblem },
    /// Two parts of the file want the same address.
    Overlap { at: Place, address: u32 },
    /// Data past the end of flash.
    OutOfFlash { at: Place, address: u32, limit: u32 },
    /// Data past the end of EEPROM.
    OutOfEeprom { at: Place, address: u32, limit: u32 },
    /// Nothing to put in flash.
    Empty,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Error::InputTooLarge { size, limit } => {
                write!(f, "the file has {size} bytes; the limit is {limit}")
            }
            Error::Hex { line, problem } => write!(f, "HEX line {line}: {problem}"),
            Error::Elf { offset, problem } => write!(f, "ELF offset {offset:#x}: {problem}"),
            Error::Overlap { at, address } => {
                write!(f, "{at}: address {address:#x} is given twice")
            }
            Error::OutOfFlash { at, address, limit } => write!(
                f,
                "{at}: data at {address:#x} does not fit in {limit} bytes of flash"
            ),
            Error::OutOfEeprom { at, address, limit } => write!(
                f,
                "{at}: data at {address:#x} does not fit in {limit} bytes of EEPROM"
            ),
            Error::Empty => f.write_str("the file has nothing to put in flash"),
        }
    }
}

impl fmt::Display for HexProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HexProblem::Syntax => f.write_str("not a HEX record"),
            HexProblem::Length => f.write_str("the record's length is wrong"),
            HexProblem::Checksum => f.write_str("wrong checksum"),
            HexProblem::RecordType(t) => write!(f, "unknown record type {t:02X}"),
            HexProblem::RecordSize(t) => write!(f, "wrong size for a record of type {t:02X}"),
            HexProblem::AddressWrap => f.write_str("the data runs past the end of its segment"),
            HexProblem::AfterEnd => f.write_str("data after the end-of-file record"),
            HexProblem::NoEnd => f.write_str("the end-of-file record is missing"),
        }
    }
}

impl fmt::Display for ElfProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ElfProblem::NotElf => f.write_str("not an ELF file"),
            ElfProblem::Class => f.write_str("not a 32-bit little-endian file"),
            ElfProblem::NotExecutable => f.write_str("not an executable"),
            ElfProblem::Machine(m) => write!(f, "built for machine {m}, not for AVR"),
            ElfProblem::Truncated => f.write_str("the file is cut short"),
            ElfProblem::HeaderSize => f.write_str("program headers of the wrong size"),
            ElfProblem::AddressWrap => f.write_str("a segment runs past the last address"),
            ElfProblem::TooMuchData => f.write_str("the segments hold too much data"),
        }
    }
}

impl std::error::Error for Error {}
