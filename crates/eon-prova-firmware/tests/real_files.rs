// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Files built by a real toolchain (`arduino-cli`), from the folder named by
//! `EON_PROVA_FIRMWARE_DIR` and its subfolders:
//! `cargo test -p eon-prova-firmware --test real_files -- --ignored`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use eon_prova_firmware::{read, Format, Image, Limits, Target};

fn find(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            find(&path, found);
        } else {
            found.push(path);
        }
    }
}

fn load(path: &Path, format: Format) -> Image {
    let file = std::fs::read(path).unwrap();
    read(&file, format, Target::Avr, Limits::default())
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[test]
#[ignore = "needs EON_PROVA_FIRMWARE_DIR"]
fn hex_and_elf_of_a_sketch_give_the_same_flash() {
    let folder = std::env::var("EON_PROVA_FIRMWARE_DIR").expect("EON_PROVA_FIRMWARE_DIR");
    let mut files = Vec::new();
    find(Path::new(&folder), &mut files);
    let mut pairs = 0;
    for path in &files {
        match path.extension().and_then(|e| e.to_str()) {
            // With the bootloader the HEX holds more than the ELF: only read it.
            Some("hex") if path.to_string_lossy().contains("with_bootloader") => {
                load(path, Format::IntelHex);
            }
            Some("hex") => {
                let hex = load(path, Format::IntelHex);
                let elf = path.with_extension("elf");
                if elf.exists() {
                    assert_eq!(
                        hex.flash(),
                        load(&elf, Format::Elf).flash(),
                        "{}",
                        elf.display()
                    );
                    pairs += 1;
                }
            }
            Some("elf") => {
                load(path, Format::Elf);
            }
            _ => {}
        }
    }
    println!("{pairs} pairs compared");
    assert!(pairs > 0, "no .hex with an .elf beside it in {folder}");
}
