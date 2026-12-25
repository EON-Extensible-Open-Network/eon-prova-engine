// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Writes HEX and ELF files for the tests.

#![allow(dead_code)]

use std::fmt::Write;

/// One HEX line with its checksum.
pub fn record(address: u16, kind: u8, data: &[u8]) -> String {
    let mut bytes = vec![data.len() as u8];
    bytes.extend(address.to_be_bytes());
    bytes.push(kind);
    bytes.extend(data);
    let sum = bytes.iter().fold(0u8, |s, b| s.wrapping_add(*b));
    bytes.push(sum.wrapping_neg());
    let mut line = String::from(":");
    for byte in bytes {
        let _ = write!(line, "{byte:02X}");
    }
    line.push('\n');
    line
}

pub const END: &str = ":00000001FF\n";

/// An AVR executable with one `PT_LOAD` header per `(virtual, physical, bytes)`.
pub fn elf(segments: &[(u32, u32, &[u8])]) -> Vec<u8> {
    let mut file = b"\x7fELF\x01\x01\x01".to_vec();
    file.resize(16, 0);
    for half in [2u16, 83] {
        file.extend(half.to_le_bytes());
    }
    for word in [1u32, 0, 52, 0, 0] {
        file.extend(word.to_le_bytes());
    }
    for half in [52, 32, segments.len() as u16, 40, 0, 0] {
        file.extend(u16::to_le_bytes(half));
    }
    let mut offset = 52 + 32 * segments.len() as u32;
    for &(virtual_address, physical, data) in segments {
        let length = data.len() as u32;
        for word in [1, offset, virtual_address, physical, length, length, 5, 1] {
            file.extend(u32::to_le_bytes(word));
        }
        offset += length;
    }
    for (_, _, data) in segments {
        file.extend_from_slice(data);
    }
    file
}
