// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Intel HEX, record types 00 to 05.

use std::borrow::Cow;

use crate::{Chunk, Error, HexProblem, Place};

fn digit(c: u8) -> Option<u8> {
    char::from(c).to_digit(16).map(|d| d as u8)
}

/// One line without its newline: length, address, type, data.
fn record(line: &[u8]) -> Result<(u16, u8, Vec<u8>), HexProblem> {
    let digits = line.strip_prefix(b":").ok_or(HexProblem::Syntax)?;
    // 255 data bytes and five of framing: refused before anything is allocated.
    if digits.len() > 520 {
        return Err(HexProblem::Length);
    }
    let (pairs, odd) = digits.as_chunks::<2>();
    if !odd.is_empty() {
        return Err(HexProblem::Syntax);
    }
    let bytes = pairs
        .iter()
        .map(|&[high, low]| Some(digit(high)? << 4 | digit(low)?))
        .collect::<Option<Vec<u8>>>()
        .ok_or(HexProblem::Syntax)?;
    let [count, high, low, kind, ref rest @ ..] = bytes[..] else {
        return Err(HexProblem::Length);
    };
    let Some((_, data)) = rest.split_last() else {
        return Err(HexProblem::Length);
    };
    if data.len() != usize::from(count) {
        return Err(HexProblem::Length);
    }
    if bytes.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)) != 0 {
        return Err(HexProblem::Checksum);
    }
    Ok((u16::from_be_bytes([high, low]), kind, data.to_vec()))
}

/// The data records of a file, with their full addresses. What they hold is at most half
/// the file, whose size the caller has checked.
pub(crate) fn chunks(file: &[u8]) -> Result<Vec<Chunk<'static>>, Error> {
    let mut chunks = Vec::new();
    let mut base = 0u32;
    let mut segmented = false;
    let mut ended = false;
    let mut number = 0;
    for line in file.split(|&b| b == b'\n') {
        number += 1;
        let line = line.trim_ascii();
        if line.is_empty() {
            continue;
        }
        let fail = |problem| Error::Hex {
            line: number,
            problem,
        };
        if ended {
            return Err(fail(HexProblem::AfterEnd));
        }
        let (offset, kind, data) = record(line).map_err(fail)?;
        let pair = <[u8; 2]>::try_from(data.as_slice()).map(u16::from_be_bytes);
        match (kind, data.len(), pair) {
            (0, length, _) => {
                let end = u32::from(offset) + length as u32;
                let address = base.checked_add(u32::from(offset));
                let wraps = segmented && end > 0x1_0000;
                let address = address.filter(|a| !wraps && a.checked_add(length as u32).is_some());
                chunks.push(Chunk {
                    address: address.ok_or_else(|| fail(HexProblem::AddressWrap))?,
                    bytes: Cow::Owned(data),
                    at: Place::Line(number),
                });
            }
            (1, 0, _) => ended = true,
            (2, _, Ok(segment)) => (base, segmented) = (u32::from(segment) << 4, true),
            (4, _, Ok(upper)) => (base, segmented) = (u32::from(upper) << 16, false),
            // Start addresses: execution begins at the reset vector.
            (3 | 5, 4, _) => {}
            (1..=5, ..) => return Err(fail(HexProblem::RecordSize(kind))),
            _ => return Err(fail(HexProblem::RecordType(kind))),
        }
    }
    if ended {
        Ok(chunks)
    } else {
        Err(Error::Hex {
            line: number,
            problem: HexProblem::NoEnd,
        })
    }
}
