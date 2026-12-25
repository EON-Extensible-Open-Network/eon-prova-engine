// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: 2020 Uri Shaked
// SPDX-FileCopyrightText: 2012 Michael Conrad Tadpol Tilstra

//! avr8js' `assembler.spec.ts`, one test for each of its tests. The comment above each
//! is the original name.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use eon_prova_avrasm::{assemble, Assembled, Line};

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn check(source: &str, hex: &str) {
    assert_eq!(assemble(source).unwrap().bytes, bytes(hex));
}

/// should assemble ADD instruction
#[test]
fn should_assemble_add_instruction() {
    let line = Line {
        byte_offset: 0,
        words: vec![0x0d0b],
        line: 1,
        text: "ADD r16, r11".into(),
    };
    let expected = Assembled {
        bytes: bytes("0b0d"),
        words: vec![0x0d0b],
        lines: vec![line],
        labels: BTreeMap::new(),
    };
    assert_eq!(assemble("ADD r16, r11"), Ok(expected));
}

/// should support labels
#[test]
fn should_support_labels() {
    check("loop: JMP loop", "0c940000");
}

/// should support mutli-line programs
#[test]
fn should_support_mutli_line_programs() {
    let input = "\n      start: \n      LDI r16, 15\n      EOR r16, r0\n      BREQ start\n    ";
    check(input, "0fe00025e9f3");
}

/// should successfully assemble an empty program
#[test]
fn should_successfully_assemble_an_empty_program() {
    assert_eq!(assemble(""), Ok(Assembled::default()));
}

/// should return an empty byte array in case of program error
#[test]
fn should_return_an_empty_byte_array_in_case_of_program_error() {
    let errors = assemble("LDI r15, 20").unwrap_err();
    let texts: Vec<String> = errors.iter().map(ToString::to_string).collect();
    assert_eq!(texts, ["Line 0: Rd out of range: 16<>31"]);
}

/// should correctly assemble `ADC r0, r1`
#[test]
fn should_correctly_assemble_adc_r0_r1() {
    check("ADC r0, r1", "011c");
}

/// should correctly assemble `BCLR 2`
#[test]
fn should_correctly_assemble_bclr_2() {
    check("BCLR 2", "a894");
}

/// should correctly assemble `BLD r4, 7`
#[test]
fn should_correctly_assemble_bld_r4_7() {
    check("BLD r4, 7", "47f8");
}

/// should correctly assemble `BRBC 0, +8`
#[test]
fn should_correctly_assemble_brbc_0_plus_8() {
    check("BRBC 0, +8", "20f4");
}

/// should correctly assemble `BRBS 3, 92`
#[test]
fn should_correctly_assemble_brbs_3_92() {
    check("BRBS 3, 92", "73f1");
}

/// should correctly assemble `BRBS 3, -4`
#[test]
fn should_correctly_assemble_brbs_3_minus_4() {
    check("BRBS 3, -4", "f3f3");
}

/// should correctly assemble BREQ with forward label target
#[test]
fn should_correctly_assemble_breq_with_forward_label_target() {
    check("BREQ next \n next:", "01f0");
}

/// should correctly assemble BRNE with forward label target
#[test]
fn should_correctly_assemble_brne_with_forward_label_target() {
    check("BRNE next \n next:", "01f4");
}

/// should correctly assemble `CBI 0xc, 5`
#[test]
fn should_correctly_assemble_cbi_0xc_5() {
    check("CBI 0xc, 5", "6598");
}

/// should correctly assemble `CALL 0xb8`
#[test]
fn should_correctly_assemble_call_0xb8() {
    check("CALL 0xb8", "0e945c00");
}

/// should correctly assemble `CPC r27, r18`
#[test]
fn should_correctly_assemble_cpc_r27_r18() {
    check("CPC r27, r18", "b207");
}

/// should correctly assemble `CPC r24, r1`
#[test]
fn should_correctly_assemble_cpc_r24_r1() {
    check("CPC r24, r1", "8105");
}

/// should correctly assemble `CPI r26, 0x9`
#[test]
fn should_correctly_assemble_cpi_r26_0x9() {
    check("CPI r26, 0x9", "a930");
}

/// should correctly assemble `CPSE r2, r3`
#[test]
fn should_correctly_assemble_cpse_r2_r3() {
    check("CPSE r2, r3`", "2310");
}

/// should correctly assemble `ICALL`
#[test]
fn should_correctly_assemble_icall() {
    check("ICALL", "0995");
}

/// should correctly assemble `IJMP`
#[test]
fn should_correctly_assemble_ijmp() {
    check("IJMP", "0994");
}

/// should correctly assemble `IN r5, 0xb`
#[test]
fn should_correctly_assemble_in_r5_0xb() {
    check("IN r5, 0xb", "5bb0");
}

/// should correctly assemble `INC r5`
#[test]
fn should_correctly_assemble_inc_r5() {
    check("INC r5", "5394");
}

/// should correctly assemble `JMP 0xb8`
#[test]
fn should_correctly_assemble_jmp_0xb8() {
    check("JMP 0xb8", "0c945c00");
}

/// should correctly assemble `LAC r19`
#[test]
fn should_correctly_assemble_lac_r19() {
    check("LAC Z, r19", "3693");
}

/// should correctly assemble `LAS Z, r17`
#[test]
fn should_correctly_assemble_las_z_r17() {
    check("LAS Z, r17", "1593");
}

/// should correctly assemble `LAT Z, r0`
#[test]
fn should_correctly_assemble_lat_z_r0() {
    check("LAT Z, r0", "0792");
}

/// should correctly assemble `LDI r28, 0xff`
#[test]
fn should_correctly_assemble_ldi_r28_0xff() {
    check("LDI r28, 0xff", "cfef");
}

/// should correctly assemble `LDS r5, 0x150`
#[test]
fn should_correctly_assemble_lds_r5_0x150() {
    check("LDS r5, 0x150", "50905001");
}

/// should correctly assemble `LD r1, X`
#[test]
fn should_correctly_assemble_ld_r1_x() {
    check("LD r1, X", "1c90");
}

/// should correctly assemble `LD r17, X+`
#[test]
fn should_correctly_assemble_ld_r17_x_plus() {
    check("LD r17, X+", "1d91");
}

/// should correctly assemble `LD r1, -X`
#[test]
fn should_correctly_assemble_ld_r1_minus_x() {
    check("LD r1, -X", "1e90");
}

/// should correctly assemble `LD r8, Y`
#[test]
fn should_correctly_assemble_ld_r8_y() {
    check("LD r8, Y", "8880");
}

/// should correctly assemble `LD r3, Y+`
#[test]
fn should_correctly_assemble_ld_r3_y_plus() {
    check("LD r3, Y+", "3990");
}

/// should correctly assemble `LD r0, -Y`
#[test]
fn should_correctly_assemble_ld_r0_minus_y() {
    check("LD r0, -Y", "0a90");
}

/// should correctly assemble `LDD r4, Y+2`
#[test]
fn should_correctly_assemble_ldd_r4_y_plus_2() {
    check("LDD r4, Y+2", "4a80");
}

/// should correctly assemble `LD r5, Z`
#[test]
fn should_correctly_assemble_ld_r5_z() {
    check("LD r5, Z", "5080");
}

/// should correctly assemble `LD r7, Z+`
#[test]
fn should_correctly_assemble_ld_r7_z_plus() {
    check("LD r7, Z+", "7190");
}

/// should correctly assemble `LD r0, -Z`
#[test]
fn should_correctly_assemble_ld_r0_minus_z() {
    check("LD r0, -Z", "0290");
}

/// should correctly assemble `LDD r15, Z+31`
#[test]
fn should_correctly_assemble_ldd_r15_z_plus_31() {
    check("LDD r15, Z+31", "f78c");
}

/// should correctly assemble `LPM`
#[test]
fn should_correctly_assemble_lpm() {
    check("LPM", "c895");
}

/// should correctly assemble `LPM r2, Z`
#[test]
fn should_correctly_assemble_lpm_r2_z() {
    check("LPM r2, Z", "2490");
}

/// should correctly assemble `LPM r1, Z+`
#[test]
fn should_correctly_assemble_lpm_r1_z_plus() {
    check("LPM r1, Z+", "1590");
}

/// should correctly assemble `LSR r7`
#[test]
fn should_correctly_assemble_lsr_r7() {
    check("LSR r7", "7694");
}

/// should correctly assemble `MOV r7, r8`
#[test]
fn should_correctly_assemble_mov_r7_r8() {
    check("MOV r7, r8", "782c");
}

/// should correctly assemble `MOVW r26, r22`
#[test]
fn should_correctly_assemble_movw_r26_r22() {
    check("MOVW r26, r22", "db01");
}

/// should correctly assemble `MUL r5, r6`
#[test]
fn should_correctly_assemble_mul_r5_r6() {
    check("MUL r5, r6", "569c");
}

/// should correctly assemble `MULS r18, r19`
#[test]
fn should_correctly_assemble_muls_r18_r19() {
    check("MULS r18, r19", "2302");
}

/// should correctly assemble `MULSU r16, r17`
#[test]
fn should_correctly_assemble_mulsu_r16_r17() {
    check("MULSU r16, r17", "0103");
}

/// should correctly assemble `NEG r20`
#[test]
fn should_correctly_assemble_neg_r20() {
    check("NEG r20", "4195");
}

/// should correctly assemble `NOP`
#[test]
fn should_correctly_assemble_nop() {
    check("NOP", "0000");
}

/// should correctly assemble `OR r5, r2`
#[test]
fn should_correctly_assemble_or_r5_r2() {
    check("OR r5, r2", "5228");
}

/// should correctly assemble `ORI r22, 0x81`
#[test]
fn should_correctly_assemble_ori_r22_0x81() {
    check("ORI r22, 0x81", "6168");
}

/// should correctly assemble `OUT 0x3f, r1`
#[test]
fn should_correctly_assemble_out_0x3f_r1() {
    check("OUT 0x3f, r1", "1fbe");
}

/// should correctly assemble `POP r26`
#[test]
fn should_correctly_assemble_pop_r26() {
    check("POP r26", "af91");
}

/// should correctly assemble `PUSH r11`
#[test]
fn should_correctly_assemble_push_r11() {
    check("PUSH r11", "bf92");
}

/// should correctly assemble `RCALL +6`
#[test]
fn should_correctly_assemble_rcall_plus_6() {
    check("RCALL +6", "03d0");
}

/// should correctly assemble `RCALL -4`
#[test]
fn should_correctly_assemble_rcall_minus_4() {
    check("RCALL -4", "fedf");
}

/// should correctly assemble `RET`
#[test]
fn should_correctly_assemble_ret() {
    check("RET", "0895");
}

/// should correctly assemble `RETI`
#[test]
fn should_correctly_assemble_reti() {
    check("RETI", "1895");
}

/// should correctly assemble `RJMP 2`
#[test]
fn should_correctly_assemble_rjmp_2() {
    check("RJMP 2", "01c0");
}

/// should correctly assemble `ROR r0`
#[test]
fn should_correctly_assemble_ror_r0() {
    check("ROR r0", "0794");
}

/// should correctly assemble `SBCI r23, 3`
#[test]
fn should_correctly_assemble_sbci_r23_3() {
    check("SBCI r23, 3", "7340");
}

/// should correctly assemble `SBI 0x0c, 5`
#[test]
fn should_correctly_assemble_sbi_0x0c_5() {
    check("SBI 0x0c, 5", "659a");
}

/// should correctly assemble `SBIS 0x0c, 5`
#[test]
fn should_correctly_assemble_sbis_0x0c_5() {
    check("SBIS 0x0c, 5", "659b");
}

/// should correctly assemble `SBIW r28, 2`
#[test]
fn should_correctly_assemble_sbiw_r28_2() {
    check("SBIW r28, 2", "2297");
}

/// should correctly assemble `SLEEP`
#[test]
fn should_correctly_assemble_sleep() {
    check("SLEEP", "8895");
}

/// should correctly assemble `SPM`
#[test]
fn should_correctly_assemble_spm() {
    check("SPM", "e895");
}

/// should correctly assemble `SPM Z+`
#[test]
fn should_correctly_assemble_spm_z_plus() {
    check("SPM Z+", "f895");
}

/// should correctly assemble `STS 0x151, r31`
#[test]
fn should_correctly_assemble_sts_0x151_r31() {
    check("STS 0x151, r31", "f0935101");
}

/// should correctly assemble `ST X, r1`
#[test]
fn should_correctly_assemble_st_x_r1() {
    check("ST X, r1", "1c92");
}

/// should correctly assemble `ST X+, r1`
#[test]
fn should_correctly_assemble_st_x_plus_r1() {
    check("ST X+, r1", "1d92");
}

/// should correctly assemble `ST -X, r17`
#[test]
fn should_correctly_assemble_st_minus_x_r17() {
    check("ST -X, r17", "1e93");
}

/// should correctly assemble `ST Y, r2`
#[test]
fn should_correctly_assemble_st_y_r2() {
    check("ST Y, r2", "2882");
}

/// should correctly assemble `ST Y+, r1`
#[test]
fn should_correctly_assemble_st_y_plus_r1() {
    check("ST Y+, r1", "1992");
}

/// should correctly assemble `ST -Y, r1`
#[test]
fn should_correctly_assemble_st_minus_y_r1() {
    check("ST -Y, r1", "1a92");
}

/// should correctly assemble `STD Y+17, r0`
#[test]
fn should_correctly_assemble_std_y_plus_17_r0() {
    check("STD Y+17, r0", "098a");
}

/// should correctly assemble `ST Z, r16`
#[test]
fn should_correctly_assemble_st_z_r16() {
    check("ST Z, r16", "0083");
}

/// should correctly assemble `ST Z+, r0`
#[test]
fn should_correctly_assemble_st_z_plus_r0() {
    check("ST Z+, r0", "0192");
}

/// should correctly assemble `ST -Z, r16`
#[test]
fn should_correctly_assemble_st_minus_z_r16() {
    check("ST -Z, r16", "0293");
}

/// should correctly assemble `STD Z+1, r0`
#[test]
fn should_correctly_assemble_std_z_plus_1_r0() {
    check("STD Z+1, r0", "0182");
}

/// should correctly assemble `SWAP r1`
#[test]
fn should_correctly_assemble_swap_r1() {
    check("SWAP r1", "1294");
}

/// should correctly assemble `XCH Z, r21`
#[test]
fn should_correctly_assemble_xch_z_r21() {
    check("XCH Z, r21", "5493");
}
