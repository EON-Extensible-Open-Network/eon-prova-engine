// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! What is read from good files, and each error from a bad one.

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::{elf, record, END};
use eon_prova_firmware::{
    read, ElfProblem, Error, Format, HexProblem, Ignored, Image, Limits, Place, Segment, Target,
};

fn hex(text: &str) -> Result<Image, Error> {
    read(
        text.as_bytes(),
        Format::IntelHex,
        Target::Avr,
        Limits::default(),
    )
}

fn load(file: &[u8]) -> Result<Image, Error> {
    read(file, Format::Elf, Target::Avr, Limits::default())
}

fn segment(address: u32, bytes: &[u8]) -> Segment {
    Segment {
        address,
        bytes: bytes.to_vec(),
    }
}

#[test]
fn hex_joins_records_in_any_order_with_either_newline() {
    let text = record(2, 0, &[3, 4]) + &record(0, 0, &[1, 2]) + &record(8, 0, &[9]) + END;
    for text in [
        text.replace('\n', "\r\n"),
        format!("\n{}\n\n", text.to_lowercase()),
    ] {
        let image = hex(&text).unwrap();
        assert_eq!(
            image.segments,
            [segment(0, &[1, 2, 3, 4]), segment(8, &[9])]
        );
        assert_eq!(image.flash(), [1, 2, 3, 4, 0xff, 0xff, 0xff, 0xff, 9]);
        assert_eq!(image.eeprom, None);
    }
}

#[test]
fn hex_extended_addresses_and_start_records() {
    let text = record(0, 2, &[0x10, 0x00])
        + &record(4, 0, &[1])
        + &record(0, 4, &[0x00, 0x02])
        + &record(4, 0, &[2])
        + &record(0, 3, &[0; 4])
        + &record(0, 5, &[0; 4])
        + END;
    let image = hex(&text).unwrap();
    assert_eq!(
        image.segments,
        [segment(0x1_0004, &[1]), segment(0x2_0004, &[2])]
    );
}

#[test]
fn hex_eeprom_and_what_cannot_be_loaded() {
    let text = record(0, 0, &[1])
        + &record(0, 4, &[0, 0x81])
        + &record(2, 0, &[7])
        + &record(0, 4, &[0, 0x82])
        + &record(0, 0, &[0xff, 0xda])
        + END;
    let image = hex(&text).unwrap();
    assert_eq!(image.eeprom, Some(vec![0xff, 0xff, 7]));
    let fuses = Ignored {
        address: 0x82_0000,
        length: 2,
    };
    assert_eq!(image.ignored, [fuses]);
}

#[test]
fn each_hex_error_names_its_line() {
    let good = record(0, 0, &[1, 2]);
    let cases = [
        ("00000001FF", HexProblem::Syntax),
        (":0000000z00", HexProblem::Syntax),
        (":000000010", HexProblem::Syntax),
        (":00000001", HexProblem::Length),
        (":01000000FF", HexProblem::Length),
        (":0100000000FE", HexProblem::Checksum),
        (":00000006FA", HexProblem::RecordType(6)),
        (":0100000100FE", HexProblem::RecordSize(1)),
        (":0100000200FD", HexProblem::RecordSize(2)),
        (":0100000300FC", HexProblem::RecordSize(3)),
        (":0100000400FB", HexProblem::RecordSize(4)),
        (":0100000500FA", HexProblem::RecordSize(5)),
    ];
    for (bad, problem) in cases {
        let error = hex(&format!("{good}{bad}\n{END}")).unwrap_err();
        assert_eq!(error, Error::Hex { line: 2, problem }, "{bad}");
    }
    let long = format!(":{}", "00".repeat(300));
    let problem = HexProblem::Length;
    assert_eq!(hex(&long), Err(Error::Hex { line: 1, problem }));
}

#[test]
fn hex_end_record() {
    let data = record(0, 0, &[1]);
    let after = hex(&format!("{data}{END}{data}")).unwrap_err();
    let problem = HexProblem::AfterEnd;
    assert_eq!(after, Error::Hex { line: 3, problem });
    let problem = HexProblem::NoEnd;
    assert_eq!(hex(&data), Err(Error::Hex { line: 2, problem }));
    assert_eq!(hex(END), Err(Error::Empty));
}

#[test]
fn hex_addresses_do_not_wrap() {
    for (kind, upper) in [(2, [0, 0]), (4, [0xff, 0xff])] {
        let text = record(0, kind, &upper) + &record(0xffff, 0, &[1, 2]) + END;
        let problem = HexProblem::AddressWrap;
        assert_eq!(hex(&text), Err(Error::Hex { line: 2, problem }));
    }
}

#[test]
fn overlapping_data_is_refused() {
    let text = record(0, 0, &[1, 2]) + &record(1, 0, &[3]) + END;
    let at = Place::Line(2);
    assert_eq!(hex(&text), Err(Error::Overlap { at, address: 1 }));
    let file = elf(&[(0, 0, &[1, 2]), (0, 0, &[1, 2])]);
    let at = Place::Offset(84);
    assert_eq!(load(&file), Err(Error::Overlap { at, address: 0 }));
}

#[test]
fn limits_are_kept() {
    let limits = Limits {
        input: 100,
        flash: 4,
        eeprom: 2,
    };
    let binary = |file: &[u8]| read(file, Format::Binary, Target::Avr, limits);
    assert_eq!(binary(&[1; 4]).unwrap().segments, [segment(0, &[1; 4])]);
    let at = Place::Offset(0);
    let out = Error::OutOfFlash {
        at,
        address: 0,
        limit: 4,
    };
    assert_eq!(binary(&[1; 5]), Err(out));
    let large = Error::InputTooLarge {
        size: 101,
        limit: 100,
    };
    assert_eq!(binary(&[1; 101]), Err(large));
    assert_eq!(binary(&[]), Err(Error::Empty));

    let text = record(0, 4, &[0, 0x81]) + &record(1, 0, &[1, 2]) + END;
    let result = read(text.as_bytes(), Format::IntelHex, Target::Avr, limits);
    let out = Error::OutOfEeprom {
        at: Place::Line(2),
        address: 0x81_0001,
        limit: 2,
    };
    assert_eq!(result, Err(out));
}

#[test]
fn elf_puts_initial_data_in_flash_by_its_physical_address() {
    let file = elf(&[
        (0, 0, &[1, 2]),
        (0x80_0100, 2, &[3, 4]),
        (0x81_0000, 0x81_0000, &[5]),
        (0x82_0000, 0x82_0000, &[6]),
        (0x80_0200, 0x80_0200, &[]),
    ]);
    let image = load(&file).unwrap();
    assert_eq!(image.segments, [segment(0, &[1, 2, 3, 4])]);
    assert_eq!(image.eeprom, Some(vec![5]));
    assert_eq!(image.ignored.len(), 1);
}

#[test]
fn each_elf_error_names_its_offset() {
    let good = elf(&[(0, 0, &[1, 2])]);
    let patched = |at: usize, value: &[u8]| {
        let mut file = good.clone();
        file[at..at + value.len()].copy_from_slice(value);
        load(&file).unwrap_err()
    };
    let error = |offset, problem| Error::Elf { offset, problem };
    assert_eq!(patched(0, b"x"), error(0, ElfProblem::NotElf));
    assert_eq!(patched(4, &[2]), error(4, ElfProblem::Class));
    assert_eq!(patched(5, &[2]), error(4, ElfProblem::Class));
    assert_eq!(patched(16, &[1]), error(16, ElfProblem::NotExecutable));
    assert_eq!(patched(18, &[40]), error(18, ElfProblem::Machine(40)));
    assert_eq!(patched(42, &[8]), error(42, ElfProblem::HeaderSize));
    let far = [0xf0, 0xff, 0xff, 0xff];
    assert_eq!(patched(28, &far), error(0xffff_fff0, ElfProblem::Truncated));
    assert_eq!(patched(56, &far), error(52, ElfProblem::Truncated));
    assert_eq!(patched(68, &far), error(52, ElfProblem::Truncated));
    assert_eq!(patched(64, &[0xff; 4]), error(52, ElfProblem::AddressWrap));
    assert_eq!(load(&good[..10]), Err(error(16, ElfProblem::Truncated)));
}

#[test]
fn elf_segments_that_repeat_the_same_bytes_are_bounded() {
    let file = elf(&[(0, 0, &[0; 100]), (0, 200, &[0; 100])]);
    let limits = Limits {
        input: file.len(),
        ..Limits::default()
    };
    let mut greedy = file;
    // Both headers now name the whole file.
    for header in [52, 84] {
        greedy[header + 4..header + 8].copy_from_slice(&0u32.to_le_bytes());
        let length = (limits.input as u32).to_le_bytes();
        greedy[header + 16..header + 20].copy_from_slice(&length);
    }
    let error = read(&greedy, Format::Elf, Target::Avr, limits).unwrap_err();
    let problem = ElfProblem::TooMuchData;
    assert_eq!(
        error,
        Error::Elf {
            offset: 84,
            problem
        }
    );
}

#[test]
fn formats_are_guessed_and_errors_read_as_sentences() {
    assert_eq!(Format::guess(&elf(&[])), Some(Format::Elf));
    assert_eq!(Format::guess(b"\n:00000001FF"), Some(Format::IntelHex));
    assert_eq!(Format::guess(&[0x0c, 0x94]), None);
    let error = hex(":00000006FA").unwrap_err();
    assert_eq!(error.to_string(), "HEX line 1: unknown record type 06");
    let error = load(b"nonsense").unwrap_err();
    assert_eq!(error.to_string(), "ELF offset 0x0: not an ELF file");
}
