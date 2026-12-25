// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Behaviour of the original that looks wrong and is kept, and what has no test there.

#![allow(clippy::unwrap_used)]

use eon_prova_avrasm::assemble;

fn words(source: &str) -> Vec<u16> {
    assemble(source).unwrap().words
}

fn errors(source: &str) -> Vec<String> {
    let list = assemble(source).unwrap_err();
    list.iter().map(ToString::to_string).collect()
}

#[test]
fn iw_reserves_a_word_and_writes_nothing() {
    assert_eq!(words("_IW 0x1234\nSEI"), [0, 0x9478]);
    assert_eq!(words("SEI\n_IW 5").len(), 1);
}

#[test]
fn the_size_is_that_of_the_last_instruction() {
    assert_eq!(words("_LOC 4\nSEI\n_LOC 0\nCLI"), [0x94f8]);
}

#[test]
fn a_displacement_of_64_encodes_as_zero() {
    assert_eq!(words("LDD r0, Y+64"), words("LDD r0, Y+0"));
}

#[test]
fn errors_count_from_0_in_the_first_pass_and_from_1_in_the_second() {
    assert_eq!(errors("NOP\nFOO"), ["Line 1: No such instruction: FOO"]);
    assert_eq!(
        errors("NOP\nRJMP nowhere"),
        ["Line: 2: unknown return type from optable."]
    );
    assert_eq!(errors("JMP nowhere"), ["Line: 1: Not an array of strings."]);
}

#[test]
fn a_missing_operand_reports_the_javascript_type_error() {
    assert_eq!(
        errors("INC"),
        ["Line 0: TypeError: Cannot read properties of undefined (reading 'match')"]
    );
}

#[test]
fn huge_and_negative_locations_are_errors_not_allocations() {
    for source in [
        "_LOC 999999999998\nNOP",
        "_LOC -8\nNOP",
        "_LOC 1000000000000000000000000000000000000000\nNOP",
    ] {
        assert!(errors(source)[0].starts_with("RangeError"), "{source}");
    }
}

#[test]
fn replacements_and_labels_resolve() {
    let out = assemble("_REPLACE led, 5\nloop: SBI 4, led\nRJMP loop").unwrap();
    assert_eq!(out.words, [0x9a25, 0xcffe]);
    assert_eq!(out.labels.get("loop"), Some(&0));
}
