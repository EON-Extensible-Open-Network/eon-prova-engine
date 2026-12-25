// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Reads the firmware a person can hand over: Intel HEX, ELF and raw binaries.
//!
//! The bytes are untrusted: whatever they are, the result is an [`Image`] or an
//! [`Error`], and nothing larger than [`Limits`] allows is allocated for the image.
//!
//! For AVR, addresses follow the GNU toolchain: flash below `0x80_0000`, EEPROM from
//! `0x81_0000` to `0x81_ffff`. Data space (`0x80_0000`), fuses, lock bits and signature
//! cannot be loaded and are listed in [`Image::ignored`]. An ELF file's segments are
//! placed by their physical address, which puts the initial values of `.data` in flash.

mod elf;
mod error;
mod hex;

use std::borrow::Cow;

pub use error::{ElfProblem, Error, HexProblem, Place};

/// The chip family the caller loads the image into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// 8-bit AVR.
    Avr,
}

/// The kind of file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Intel HEX.
    IntelHex,
    /// ELF32, little endian.
    Elf,
    /// Flash contents from address 0.
    Binary,
}

impl Format {
    /// Recognises ELF and HEX. A raw binary has no mark: the caller has to say so.
    pub fn guess(file: &[u8]) -> Option<Format> {
        if file.starts_with(elf::MAGIC) {
            Some(Format::Elf)
        } else if file.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b':') {
            Some(Format::IntelHex)
        } else {
            None
        }
    }
}

/// Upper bounds, checked before memory is allocated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Size of the file.
    pub input: usize,
    /// Flash size in bytes; at most `0x80_0000`.
    pub flash: u32,
    /// EEPROM size in bytes; at most `0x1_0000`.
    pub eeprom: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            input: 16 << 20,
            flash: FLASH_END,
            eeprom: EEPROM_SPAN,
        }
    }
}

/// A run of flash bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// Byte address of the first one.
    pub address: u32,
    /// The bytes; never empty.
    pub bytes: Vec<u8>,
}

/// Something in the file that was not loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ignored {
    /// Address as the file gives it.
    pub address: u32,
    /// Number of bytes.
    pub length: usize,
}

/// A firmware image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// What the caller asked for.
    pub target: Target,
    /// Flash contents: in address order, neither overlapping nor touching.
    pub segments: Vec<Segment>,
    /// EEPROM contents from address 0, gaps filled with `0xff`.
    pub eeprom: Option<Vec<u8>>,
    /// Data space, fuses, lock bits and signature, if the file had any.
    pub ignored: Vec<Ignored>,
}

impl Image {
    /// Flash from address 0 to the last byte used, gaps filled with `0xff` (erased flash).
    pub fn flash(&self) -> Vec<u8> {
        let mut flash = Vec::new();
        for segment in &self.segments {
            flash.resize(segment.address as usize, 0xff);
            flash.extend_from_slice(&segment.bytes);
        }
        flash
    }
}

const FLASH_END: u32 = 0x80_0000;
const EEPROM_START: u32 = 0x81_0000;
const EEPROM_SPAN: u32 = 0x1_0000;

/// Bytes a file wants somewhere.
struct Chunk<'a> {
    address: u32,
    bytes: Cow<'a, [u8]>,
    at: Place,
}

/// Reads `file` as `format`.
///
/// # Errors
/// The first thing found wrong with the file, or a limit it exceeds.
pub fn read(file: &[u8], format: Format, target: Target, limits: Limits) -> Result<Image, Error> {
    if file.len() > limits.input {
        return Err(Error::InputTooLarge {
            size: file.len(),
            limit: limits.input,
        });
    }
    let chunks = match format {
        Format::IntelHex => hex::chunks(file)?,
        Format::Elf => elf::chunks(file, limits)?,
        Format::Binary => vec![Chunk {
            address: 0,
            bytes: Cow::Borrowed(file),
            at: Place::Offset(0),
        }],
    };
    lay_out(chunks, target, limits)
}

/// Sorts the chunks into the address spaces and refuses overlaps.
fn lay_out(mut chunks: Vec<Chunk>, target: Target, limits: Limits) -> Result<Image, Error> {
    chunks.retain(|c| !c.bytes.is_empty());
    chunks.sort_by_key(|c| c.address);
    let mut image = Image {
        target,
        segments: Vec::new(),
        eeprom: None,
        ignored: Vec::new(),
    };
    let flash_limit = u64::from(limits.flash.min(FLASH_END));
    let eeprom_limit = u64::from(limits.eeprom.min(EEPROM_SPAN));
    // End and place of the chunk before, to find overlaps.
    let mut before: Option<(u64, Place)> = None;
    for chunk in chunks {
        let (address, at) = (chunk.address, chunk.at);
        let start = u64::from(address);
        let end = start + chunk.bytes.len() as u64;
        let eeprom = (EEPROM_START..EEPROM_START + EEPROM_SPAN).contains(&address);
        if address >= FLASH_END && !eeprom {
            image.ignored.push(Ignored {
                address,
                length: chunk.bytes.len(),
            });
            continue;
        }
        if let Some((last_end, last_at)) = before {
            if start < last_end {
                return Err(Error::Overlap {
                    at: at.max(last_at),
                    address,
                });
            }
        }
        before = Some((end, at));
        if eeprom {
            let offset = start - u64::from(EEPROM_START);
            if end - u64::from(EEPROM_START) > eeprom_limit {
                return Err(Error::OutOfEeprom {
                    at,
                    address,
                    limit: eeprom_limit as u32,
                });
            }
            let data = image.eeprom.get_or_insert_with(Vec::new);
            data.resize(offset as usize, 0xff);
            data.extend_from_slice(&chunk.bytes);
        } else {
            if end > flash_limit {
                return Err(Error::OutOfFlash {
                    at,
                    address,
                    limit: flash_limit as u32,
                });
            }
            match image.segments.last_mut() {
                Some(s) if u64::from(s.address) + s.bytes.len() as u64 == start => {
                    s.bytes.extend_from_slice(&chunk.bytes);
                }
                _ => image.segments.push(Segment {
                    address,
                    bytes: chunk.bytes.into_owned(),
                }),
            }
        }
    }
    if image.segments.is_empty() {
        return Err(Error::Empty);
    }
    Ok(image)
}
