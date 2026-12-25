// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: 2020 Uri Shaked
// SPDX-FileCopyrightText: 2012 Michael Conrad Tadpol Tilstra

//! A small AVR assembler, **used by tests, not by the simulator**.
//!
//! A port of `src/utils/assembler.ts` of avr8js (MIT, see `NOTICE`), which is based on
//! tadpol/Avrian-Jump. It behaves like the original, also where the original is odd;
//! numbers follow JavaScript's `parseInt`, operands its regular expressions, and error
//! messages are the original's (including the text of V8's `TypeError`).

mod js;
mod optable;

use std::collections::BTreeMap;
use std::fmt;

use optable::{encode, Code};

/// Largest image produced. Far above any AVR; it stops `_LOC` from asking for gigabytes.
const MAX_BYTES: f64 = 8.0 * 1024.0 * 1024.0;

/// An assembled program.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Assembled {
    /// The image, little endian, from address 0.
    pub bytes: Vec<u8>,
    /// The same image as program words.
    pub words: Vec<u16>,
    /// Label name to byte address.
    pub labels: BTreeMap<String, i64>,
    /// One entry per instruction, in source order.
    pub lines: Vec<Line>,
}

/// One instruction of the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Line number, from 1.
    pub line: usize,
    /// Address of the first byte.
    pub byte_offset: i64,
    /// The instruction words.
    pub words: Vec<u16>,
    /// The source line, trimmed, with its comment.
    pub text: String,
}

/// An error in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsmError {
    /// Line number, from 1; 0 where the original throws instead of listing an error.
    pub line: usize,
    /// What is wrong.
    pub message: String,
    /// Found while resolving forward references.
    pub second_pass: bool,
}

/// The original's text: the first pass counts lines from 0, the second from 1.
impl fmt::Display for AsmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            f.write_str(&self.message)
        } else if self.second_pass {
            write!(f, "Line: {}: {}", self.line, self.message)
        } else {
            write!(f, "Line {}: {}", self.line - 1, self.message)
        }
    }
}

impl std::error::Error for AsmError {}

/// An instruction after the first pass.
struct Entry {
    line: usize,
    text: String,
    byte_offset: f64,
    code: Code,
    /// What is needed to encode it again once every label is known.
    mnemonic: String,
    a: Option<String>,
    b: Option<String>,
}

/// The operands of a source line, as the original's `codeReg` splits them.
struct Parsed<'a> {
    mnemonic: &'a str,
    a: Option<&'a str>,
    b: Option<&'a str>,
}

/// `^\s*(\w+)(?:\s+([^,]+)(?:,\s*(\S+))?)?\s*$` for a trimmed, non-empty line.
fn split_code(code: &str) -> Option<Parsed<'_>> {
    let end = code.find(|c| !js::is_word(c)).unwrap_or(code.len());
    let (mnemonic, rest) = code.split_at(end);
    if mnemonic.is_empty() {
        return None;
    }
    let mut parsed = Parsed {
        mnemonic,
        a: None,
        b: None,
    };
    if rest.is_empty() {
        return Some(parsed);
    }
    let operands = js::trim_start(rest);
    let space = &rest[..rest.len() - operands.len()];
    let last_space = space.chars().next_back()?;
    let start = if operands.starts_with(',') {
        // `\s+` gives its last character to `[^,]+`, if it has one to spare.
        if space.chars().count() < 2 {
            return None;
        }
        rest.len() - operands.len() - last_space.len_utf8()
    } else {
        rest.len() - operands.len()
    };
    let operands = &rest[start..];
    match operands.split_once(',') {
        None => parsed.a = Some(operands),
        Some((a, b)) => {
            let b = js::trim(b);
            if b.is_empty() || b.contains(js::is_space) {
                return None;
            }
            parsed.a = Some(a);
            parsed.b = Some(b);
        }
    }
    Some(parsed)
}

#[derive(Default)]
struct PassOne {
    byte_offset: f64,
    labels: BTreeMap<String, f64>,
    /// `_REPLACE`; a missing operand has the key `undefined`, as in JavaScript.
    replacements: BTreeMap<String, Option<String>>,
    entries: Vec<Entry>,
}

impl PassOne {
    fn replace(&self, operand: Option<&str>) -> Option<String> {
        match self.replacements.get(operand.unwrap_or("undefined")) {
            Some(value) => value.clone(),
            None => operand.map(str::to_owned),
        }
    }

    fn line(&mut self, line: usize, text: &str) -> Result<(), String> {
        let mut code = js::trim(js::strip_comment(text));
        // `^(\w+):`
        let end = code.find(|c| !js::is_word(c)).unwrap_or(code.len());
        if end > 0 && code[end..].starts_with(':') {
            // Assigning `__proto__` does nothing in JavaScript.
            if &code[..end] != "__proto__" {
                self.labels.insert(code[..end].to_owned(), self.byte_offset);
            }
            code = js::trim(&code[end + 1..]);
        }
        if code.is_empty() {
            return Ok(());
        }
        let parsed = split_code(code).ok_or("doesn't match as code!")?;
        let mnemonic = parsed.mnemonic.to_ascii_uppercase();
        match mnemonic.as_str() {
            "_REPLACE" => {
                let key = parsed.a.unwrap_or("undefined");
                if key != "__proto__" {
                    self.replacements
                        .insert(key.to_owned(), parsed.b.map(str::to_owned));
                }
            }
            "_LOC" => {
                let num = js::parse_int(parsed.a);
                if num.is_nan() {
                    return Err("Location is not a number.".into());
                }
                if js::to_int32(num) & 1 != 0 {
                    return Err("Location is odd".into());
                }
                self.byte_offset = num;
            }
            // Reserves a word and, as in the original, never writes it.
            "_IW" => {
                if js::parse_int(parsed.a).is_nan() {
                    return Err("Immeadiate Word is not a number.".into());
                }
                self.byte_offset += 2.0;
            }
            _ => {
                let a = self.replace(parsed.a);
                let b = self.replace(parsed.b);
                let code = encode(
                    &mnemonic,
                    a.as_deref(),
                    b.as_deref(),
                    self.byte_offset,
                    &self.labels,
                )?;
                let size = code.len() * 2;
                self.entries.push(Entry {
                    line,
                    text: text.to_owned(),
                    byte_offset: self.byte_offset,
                    code,
                    mnemonic,
                    a,
                    b,
                });
                self.byte_offset += size as f64;
            }
        }
        Ok(())
    }
}

/// Assembles a program.
///
/// # Errors
/// All errors of the first pass, or, if it had none, all errors of the second.
pub fn assemble(source: &str) -> Result<Assembled, Vec<AsmError>> {
    let mut pass = PassOne::default();
    let mut errors = Vec::new();
    for (index, raw) in source.split('\n').enumerate() {
        let text = js::trim(raw);
        if let Err(message) = pass.line(index + 1, text) {
            errors.push(AsmError {
                line: index + 1,
                message,
                second_pass: false,
            });
        }
    }
    if errors.is_empty() {
        pass_two(pass)
    } else {
        Err(errors)
    }
}

fn pass_two(pass: PassOne) -> Result<Assembled, Vec<AsmError>> {
    // The size comes from the last instruction, not the highest one: `_LOC` can move back.
    let size = pass
        .entries
        .last()
        .map_or(0.0, |last| last.byte_offset + (last.code.len() * 2) as f64);
    if !(0.0..=MAX_BYTES).contains(&size) {
        return Err(vec![AsmError {
            line: 0,
            message: format!("RangeError: Invalid typed array length: {size}"),
            second_pass: true,
        }]);
    }
    let mut bytes = vec![0u8; size as usize];
    let mut lines = Vec::with_capacity(pass.entries.len());
    let mut errors = Vec::new();
    for entry in pass.entries {
        let code = match entry.code {
            Code::Words(words) => Ok(Code::Words(words)),
            Code::Unresolved(_) => encode(
                &entry.mnemonic,
                entry.a.as_deref(),
                entry.b.as_deref(),
                entry.byte_offset,
                &pass.labels,
            ),
        };
        let words = match code {
            Ok(Code::Words(words)) => words,
            Ok(Code::Unresolved(length)) => {
                errors.push(AsmError {
                    line: entry.line,
                    message: if length == 1 {
                        "unknown return type from optable.".into()
                    } else {
                        "Not an array of strings.".into()
                    },
                    second_pass: true,
                });
                continue;
            }
            Err(message) => {
                errors.push(AsmError {
                    line: entry.line,
                    message,
                    second_pass: true,
                });
                continue;
            }
        };
        for (index, byte) in words.iter().flat_map(|w| w.to_le_bytes()).enumerate() {
            // Writes outside the array are ignored, as by a `Uint8Array`.
            let at = entry.byte_offset + index as f64;
            if at >= 0.0 && at < size {
                if let Some(slot) = bytes.get_mut(at as usize) {
                    *slot = byte;
                }
            }
        }
        lines.push(Line {
            line: entry.line,
            byte_offset: entry.byte_offset as i64,
            words,
            text: entry.text,
        });
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let words = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|w| u16::from_le_bytes(*w))
        .collect();
    let labels = pass
        .labels
        .into_iter()
        .map(|(name, address)| (name, address as i64))
        .collect();
    Ok(Assembled {
        bytes,
        words,
        labels,
        lines,
    })
}
