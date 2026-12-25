// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! No bytes make the readers panic or return more than the limits allow. Built with
//! overflow checks, as every debug test is.

// The macros of proptest name `Arc` in the code they write here.
#![allow(clippy::disallowed_types)]
#![allow(clippy::unwrap_used)]

mod common;

use common::{elf, record, END};
use eon_prova_firmware::{read, Format, Limits, Target};
use proptest::prelude::*;

const LIMITS: Limits = Limits {
    input: 4096,
    flash: 2048,
    eeprom: 64,
};

fn try_all(file: &[u8]) {
    for format in [Format::IntelHex, Format::Elf, Format::Binary] {
        if let Ok(image) = read(file, format, Target::Avr, LIMITS) {
            assert!(image.flash().len() <= 2048);
            assert!(image.eeprom.is_none_or(|e| e.len() <= 64));
        }
    }
    let _ = Format::guess(file);
}

/// Overwrites bytes and cuts the file short.
fn damage(mut file: Vec<u8>, changes: &[(prop::sample::Index, u8)], cut: Option<usize>) -> Vec<u8> {
    for (index, value) in changes {
        let at = index.index(file.len());
        file[at] = *value;
    }
    file.truncate(cut.unwrap_or(file.len()));
    file
}

fn changes() -> impl Strategy<Value = Vec<(prop::sample::Index, u8)>> {
    prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..8)
}

/// A HEX file whose records have correct checksums but any type and contents.
fn hex_file() -> impl Strategy<Value = Vec<u8>> {
    let data = prop::collection::vec(any::<u8>(), 0..20);
    let kind = prop_oneof![4 => Just(0u8), 1 => 0u8..8];
    let line = (any::<u16>(), kind, data).prop_map(|(a, k, d)| record(a, k, &d));
    prop::collection::vec(line, 0..12).prop_map(|lines| (lines.concat() + END).into_bytes())
}

fn elf_file() -> impl Strategy<Value = Vec<u8>> {
    let address = prop_oneof![0u32..3000, 0x80_0000u32..0x83_0000, any::<u32>()];
    let segment = (address, prop::collection::vec(any::<u8>(), 0..40));
    prop::collection::vec(segment, 0..6).prop_map(|segments| {
        let segments: Vec<_> = segments.iter().map(|(a, d)| (*a, *a, &d[..])).collect();
        elf(&segments)
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    #[test]
    fn arbitrary_bytes(file in prop::collection::vec(any::<u8>(), 0..5000)) {
        try_all(&file);
    }

    #[test]
    fn arbitrary_elf_body(body in prop::collection::vec(any::<u8>(), 0..300)) {
        let mut file = elf(&[]);
        file.truncate(28);
        file.extend(body);
        try_all(&file);
    }

    #[test]
    fn damaged_hex(file in hex_file(), changes in changes(), cut in prop::option::of(0usize..400)) {
        try_all(&damage(file, &changes, cut));
    }

    #[test]
    fn damaged_elf(file in elf_file(), changes in changes(), cut in prop::option::of(0usize..400)) {
        try_all(&damage(file, &changes, cut));
    }
}
