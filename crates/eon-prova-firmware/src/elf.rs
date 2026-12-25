// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The loadable segments of an ELF32 executable for AVR. Sections are not read.

use std::borrow::Cow;

use crate::{Chunk, ElfProblem, Error, Limits, Place};

pub(crate) const MAGIC: &[u8] = b"\x7fELF";
const EM_AVR: u16 = 83;
const ET_EXEC: u16 = 2;
const PT_LOAD: u32 = 1;
const PROGRAM_HEADER: usize = 32;

fn fail(offset: usize, problem: ElfProblem) -> Error {
    Error::Elf { offset, problem }
}

fn bytes<const N: usize>(file: &[u8], offset: usize) -> Result<[u8; N], Error> {
    file.get(offset..)
        .and_then(|rest| rest.first_chunk())
        .copied()
        .ok_or_else(|| fail(offset, ElfProblem::Truncated))
}

fn half(file: &[u8], offset: usize) -> Result<u16, Error> {
    bytes(file, offset).map(u16::from_le_bytes)
}

fn word(file: &[u8], offset: usize) -> Result<u32, Error> {
    bytes(file, offset).map(u32::from_le_bytes)
}

/// The file contents of every `PT_LOAD` segment, at its physical address. Nothing is
/// copied here.
pub(crate) fn chunks(file: &[u8], limits: Limits) -> Result<Vec<Chunk<'_>>, Error> {
    if !file.starts_with(MAGIC) {
        return Err(fail(0, ElfProblem::NotElf));
    }
    if bytes::<2>(file, 4)? != [1, 1] {
        return Err(fail(4, ElfProblem::Class));
    }
    if half(file, 16)? != ET_EXEC {
        return Err(fail(16, ElfProblem::NotExecutable));
    }
    let machine = half(file, 18)?;
    if machine != EM_AVR {
        return Err(fail(18, ElfProblem::Machine(machine)));
    }
    let table = word(file, 28)? as usize;
    let size = usize::from(half(file, 42)?);
    let count = usize::from(half(file, 44)?);
    if count > 0 && size < PROGRAM_HEADER {
        return Err(fail(42, ElfProblem::HeaderSize));
    }
    // Segments may name the same bytes again and again: bound what would be copied.
    let mut room = limits.input;
    let mut chunks = Vec::new();
    for index in 0..count {
        let header = table.saturating_add(index * size);
        let field = |at: usize| word(file, header.saturating_add(at));
        if field(0)? != PT_LOAD {
            continue;
        }
        let offset = field(4)? as usize;
        let address = field(12)?;
        let length = field(16)?;
        let data = file
            .get(offset..)
            .and_then(|rest| rest.get(..length as usize))
            .ok_or_else(|| fail(header, ElfProblem::Truncated))?;
        if address.checked_add(length).is_none() {
            return Err(fail(header, ElfProblem::AddressWrap));
        }
        room = room
            .checked_sub(data.len())
            .ok_or_else(|| fail(header, ElfProblem::TooMuchData))?;
        chunks.push(Chunk {
            address,
            bytes: Cow::Borrowed(data),
            at: Place::Offset(header),
        });
    }
    Ok(chunks)
}
