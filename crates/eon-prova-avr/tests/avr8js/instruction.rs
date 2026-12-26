// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! avr8js' `cpu/instruction.spec.ts`. The comment above each test is the original name.

use eon_prova_avr::{Avr, Watchdog, WATCHDOG};

use crate::support::{program, set_word, word, SP, SREG};

const R0: usize = 0;
const R1: usize = 1;
const R2: usize = 2;
const R3: usize = 3;
const R4: usize = 4;
const R5: usize = 5;
const R6: usize = 6;
const R7: usize = 7;
const R8: usize = 8;
const R16: usize = 16;
const R17: usize = 17;
const R18: usize = 18;
const R19: usize = 19;
const R20: usize = 20;
const R21: usize = 21;
const R22: usize = 22;
const R23: usize = 23;
const R24: usize = 24;
const R26: usize = 26;
const R27: usize = 27;
const R31: usize = 31;
const X: usize = 26;
const Y: usize = 28;
const Z: usize = 30;
const RAMPZ: usize = 0x5b;
const EIND: usize = 0x5c;
const SPH: usize = 94;

// SREG bits: I-HSVNZC
const SREG_C: u8 = 0b0000_0001;
const SREG_Z: u8 = 0b0000_0010;
const SREG_N: u8 = 0b0000_0100;
const SREG_V: u8 = 0b0000_1000;
const SREG_S: u8 = 0b0001_0000;
const SREG_H: u8 = 0b0010_0000;
const SREG_I: u8 = 0b1000_0000;

fn load_into(words: usize, source: &str) -> Avr {
    let mut avr = Avr::new(&vec![0; words], 8192);
    avr.cpu.write_flash(0, &program(source).words);
    avr
}

fn load(source: &str) -> Avr {
    load_into(0x8000, source)
}

/// With a program counter of 22 bits.
fn load_big(source: &str) -> Avr {
    load_into(0x20000, source)
}

fn set_flash_byte(avr: &mut Avr, address: usize, value: u8) {
    let mut bytes = avr.cpu.flash()[address / 2].to_le_bytes();
    bytes[address % 2] = value;
    let word = u16::from_le_bytes(bytes);
    avr.cpu.write_flash(address / 2, &[word]);
}

/// should execute `ADC r0, r1` instruction when carry is on
#[test]
fn should_execute_adc_r0_r1_instruction_when_carry_is_on() {
    let mut avr = load("ADC r0, r1");
    avr.cpu.data[R0] = 10;
    avr.cpu.data[R1] = 20;
    avr.cpu.data[SREG] = SREG_C;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R0], 31);
    assert_eq!(avr.cpu.data[SREG], 0);
}

/// should execute `ADC r0, r1` instruction when carry is on and the result overflows
#[test]
fn should_execute_adc_r0_r1_instruction_when_carry_is_on_and_the_result_overflows() {
    let mut avr = load("ADC r0, r1");
    avr.cpu.data[R0] = 10;
    avr.cpu.data[R1] = 245;
    avr.cpu.data[SREG] = SREG_C;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R0], 0);
    assert_eq!(avr.cpu.data[SREG], SREG_H | SREG_Z | SREG_C);
}

/// should execute `ADD r0, r1` instruction when result overflows
#[test]
fn should_execute_add_r0_r1_instruction_when_result_overflows() {
    let mut avr = load("ADD r0, r1");
    avr.cpu.data[R0] = 11;
    avr.cpu.data[R1] = 245;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R0], 0);
    assert_eq!(avr.cpu.data[SREG], SREG_H | SREG_Z | SREG_C);
}

/// should execute `ADD r0, r1` instruction when carry is on
#[test]
fn should_execute_add_r0_r1_instruction_when_carry_is_on() {
    let mut avr = load("ADD r0, r1");
    avr.cpu.data[R0] = 11;
    avr.cpu.data[R1] = 244;
    avr.cpu.data[SREG] = SREG_C;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R0], 255);
    assert_eq!(avr.cpu.data[SREG], SREG_S | SREG_N);
}

/// should execute `ADD r0, r1` instruction when carry is on and the result overflows
#[test]
fn should_execute_add_r0_r1_instruction_when_carry_is_on_and_the_result_overflows() {
    let mut avr = load("ADD r0, r1");
    avr.cpu.data[R0] = 11;
    avr.cpu.data[R1] = 245;
    avr.cpu.data[SREG] = SREG_C;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R0], 0);
    assert_eq!(avr.cpu.data[SREG], SREG_H | SREG_Z | SREG_C);
}

/// should execute `BCLR 2` instruction
#[test]
fn should_execute_bclr_2_instruction() {
    let mut avr = load("BCLR 2");
    avr.cpu.data[SREG] = 0xff;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[SREG], 0xfb);
}

/// should execute `BLD r4, 7` instruction
#[test]
fn should_execute_bld_r4_7_instruction() {
    let mut avr = load("BLD r4, 7");
    avr.cpu.data[R4] = 0x15;
    avr.cpu.data[SREG] = 0x40;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R4], 0x95);
    assert_eq!(avr.cpu.data[SREG], 0x40);
}

/// should execute `BRBC 0, +8` instruction when SREG.C is clear
#[test]
fn should_execute_brbc_0_8_instruction_when_sreg_c_is_clear() {
    let mut avr = load("BRBC 0, +8");
    avr.cpu.data[SREG] = SREG_V;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1 + 8 / 2);
    assert_eq!(avr.cpu.cycles, 2);
}

/// should execute `BRBC 0, +8` instruction when SREG.C is set
#[test]
fn should_execute_brbc_0_8_instruction_when_sreg_c_is_set() {
    let mut avr = load("BRBC 0, +8");
    avr.cpu.data[SREG] = SREG_C;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
}

/// should execute `BRBS 3, 92` instruction when SREG.V is set
#[test]
fn should_execute_brbs_3_92_instruction_when_sreg_v_is_set() {
    let mut avr = load("BRBS 3, 92");
    avr.cpu.data[SREG] = SREG_V;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1 + 92 / 2);
    assert_eq!(avr.cpu.cycles, 2);
}

/// should execute `BRBS 3, -4` instruction when SREG.V is set
#[test]
fn should_execute_brbs_3_4_instruction_when_sreg_v_is_set() {
    let mut avr = load("BRBS 3, -4");
    avr.cpu.data[SREG] = SREG_V;
    avr.instruction();
    avr.instruction();
    assert_eq!(avr.cpu.pc, 0);
    assert_eq!(avr.cpu.cycles, 3); // 1 for NOP, 2 for BRBS
}

/// should execute `BRBS 3, -4` instruction when SREG.V is clear
#[test]
fn should_execute_brbs_3_4_instruction_when_sreg_v_is_clear() {
    let mut avr = load("BRBS 3, -4");
    avr.cpu.data[SREG] = 0x0;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
}

/// should execute `CALL` instruction
#[test]
fn should_execute_call_instruction() {
    let mut avr = load("CALL 0xb8");
    avr.cpu.data[SPH] = 0;
    avr.cpu.data[SP] = 150;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 0x5c);
    assert_eq!(avr.cpu.cycles, 4);
    assert_eq!(avr.cpu.data[150], 2); // return addr
    assert_eq!(avr.cpu.data[SP], 148); // SP should be decremented
}

/// should push 3-byte return address when executing `CALL` instruction on device with >128k flash
#[test]
fn should_push_3_byte_return_address_when_executing_call_instruction_on_device_with_128k_flash() {
    let mut avr = load_big("CALL 0xb8");
    avr.cpu.data[SPH] = 0;
    avr.cpu.data[SP] = 150;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 0x5c);
    assert_eq!(avr.cpu.cycles, 5);
    assert_eq!(avr.cpu.data[150], 2); // return addr
    assert_eq!(avr.cpu.data[SP], 147); // SP should be decremented by 3
}

/// should execute `CBI 0x0c, 5`
#[test]
fn should_execute_cbi_0x0c_5() {
    let mut avr = load("CBI 0x0c, 5");
    avr.cpu.data[0x2c] = 0b1111_1111;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[0x2c], 0b1101_1111);
}

/// should execute `CPC r27, r18` instruction
#[test]
fn should_execute_cpc_r27_r18_instruction() {
    let mut avr = load("CPC r27, r18");
    avr.cpu.data[R18] = 0x1;
    avr.cpu.data[R27] = 0x1;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[SREG], 0);
}

/// should execute `CPC r24, r1` instruction and set
#[test]
fn should_execute_cpc_r24_r1_instruction_and_set() {
    let mut avr = load("CPC r24, r1");
    avr.cpu.data[R1] = 0;
    avr.cpu.data[R24] = 0;
    avr.cpu.data[SREG] = SREG_I | SREG_C;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(
        avr.cpu.data[SREG],
        SREG_I | SREG_H | SREG_S | SREG_N | SREG_C
    );
}

/// should execute `CPI r26, 0x9` instruction
#[test]
fn should_execute_cpi_r26_0x9_instruction() {
    let mut avr = load("CPI r26, 0x9");
    avr.cpu.data[R26] = 0x8;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[SREG], SREG_H | SREG_S | SREG_N | SREG_C);
}

/// should execute `CPSE r2, r3` when r2 != r3
#[test]
fn should_execute_cpse_r2_r3_when_r2_r3() {
    let mut avr = load("CPSE r2, r3");
    avr.cpu.data[R2] = 10;
    avr.cpu.data[R3] = 11;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
}

/// should execute `CPSE r2, r3` when r2 == r3
#[test]
fn should_execute_cpse_r2_r3_when_r2_r3_2() {
    let mut avr = load("CPSE r2, r3");
    avr.cpu.data[R2] = 10;
    avr.cpu.data[R3] = 10;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 2);
    assert_eq!(avr.cpu.cycles, 2);
}

/// should execute `CPSE r2, r3` when r2 == r3 and followed by 2-word instruction
#[test]
fn should_execute_cpse_r2_r3_when_r2_r3_and_followed_by_2_word_instruction() {
    let mut avr = load("CPSE r2, r3\nCALL 8");
    avr.cpu.data[R2] = 10;
    avr.cpu.data[R3] = 10;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 3);
    assert_eq!(avr.cpu.cycles, 3);
}

/// should execute `EICALL` instruction
#[test]
fn should_execute_eicall_instruction() {
    let mut avr = load_big("EICALL");
    avr.cpu.data[SPH] = 0;
    avr.cpu.data[SP] = 0x80;
    avr.cpu.data[EIND] = 1;
    set_word(&mut avr, Z, 0x1234);
    avr.instruction();
    assert_eq!(avr.cpu.pc, 0x11234);
    assert_eq!(avr.cpu.cycles, 4);
    assert_eq!(avr.cpu.data[SP], 0x80 - 3); // according to datasheet: SP ← SP - 3
    assert_eq!(avr.cpu.data[0x80], 1); // Return address
}

/// should execute `EIJMP` instruction
#[test]
fn should_execute_eijmp_instruction() {
    let mut avr = load_big("EIJMP");
    avr.cpu.data[EIND] = 1;
    set_word(&mut avr, Z, 0x1040);
    avr.instruction();
    assert_eq!(avr.cpu.pc, 0x11040);
    assert_eq!(avr.cpu.cycles, 2);
}

/// should execute `ELPM` instruction
#[test]
fn should_execute_elpm_instruction() {
    let mut avr = load_big("ELPM");
    avr.cpu.data[Z] = 0x50;
    avr.cpu.data[RAMPZ] = 0x2;
    set_flash_byte(&mut avr, 0x20050, 0x62); // value to be loaded
    avr.instruction();
    assert_eq!(avr.cpu.data[R0], 0x62); // check that value was loaded to r0
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 3);
}

/// should execute `ELPM r5, Z` instruction
#[test]
fn should_execute_elpm_r5_z_instruction() {
    let mut avr = load_big("ELPM r5, Z");
    avr.cpu.data[Z] = 0x11;
    avr.cpu.data[RAMPZ] = 0x1;
    set_flash_byte(&mut avr, 0x10011, 0x99); // value to be loaded
    avr.instruction();
    assert_eq!(avr.cpu.data[R5], 0x99); // check that value was loaded to r5
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 3);
}

/// should execute `ELPM r6, Z+` instruction
#[test]
fn should_execute_elpm_r6_z_inc_instruction() {
    let mut avr = load_big("ELPM r6, Z+");
    set_word(&mut avr, Z, 0xffff);
    avr.cpu.data[RAMPZ] = 0x2;
    set_flash_byte(&mut avr, 0x2ffff, 0x22); // value to be loaded
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 3);
    assert_eq!(avr.cpu.data[R6], 0x22); // check that value was loaded to r6
    assert_eq!(word(&avr, Z), 0x0); // verify that Z was incremented
    assert_eq!(avr.cpu.data[RAMPZ], 3); // verify that RAMPZ was incremented
}

/// should clamp RAMPZ when executing `ELPM r6, Z+` instruction
#[test]
fn should_clamp_rampz_when_executing_elpm_r6_z_inc_instruction() {
    let mut avr = load_big("ELPM r6, Z+");
    set_word(&mut avr, Z, 0xffff);
    avr.cpu.data[RAMPZ] = 0x3;
    avr.instruction();
    assert_eq!(avr.cpu.data[RAMPZ], 0x0); // verify that RAMPZ was reset to zero
}

/// should execute `ICALL` instruction
#[test]
fn should_execute_icall_instruction() {
    let mut avr = load("ICALL");
    avr.cpu.data[SPH] = 0;
    avr.cpu.data[SP] = 0x80;
    set_word(&mut avr, Z, 0x2020);
    avr.instruction();
    assert_eq!(avr.cpu.cycles, 3);
    assert_eq!(avr.cpu.pc, 0x2020);
    assert_eq!(avr.cpu.data[0x80], 1); // Return address
    assert_eq!(avr.cpu.data[SP], 0x7e); // SP Should decrement by 2
}

/// should push 3-byte return address when executing `ICALL` instruction on device with >128k flash
#[test]
fn should_push_3_byte_return_address_when_executing_icall_instruction_on_device_with_128k_flash() {
    let mut avr = load_big("ICALL");
    avr.cpu.data[SPH] = 0;
    avr.cpu.data[SP] = 0x80;
    set_word(&mut avr, Z, 0x2020);
    avr.instruction();
    assert_eq!(avr.cpu.cycles, 4);
    assert_eq!(avr.cpu.pc, 0x2020);
    assert_eq!(avr.cpu.data[0x80], 1); // Return address
    assert_eq!(avr.cpu.data[SP], 0x7d); // SP Should decrement by 3
}

/// should execute `IJMP` instruction
#[test]
fn should_execute_ijmp_instruction() {
    let mut avr = load("IJMP");
    set_word(&mut avr, Z, 0x1040);
    avr.instruction();
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.pc, 0x1040);
}

/// should execute `IN r5, 0xb` instruction
#[test]
fn should_execute_in_r5_0xb_instruction() {
    let mut avr = load("IN r5, 0xb");
    avr.cpu.data[0x2b] = 0xaf;
    avr.instruction();
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.data[R5], 0xaf);
}

/// should execute `INC r5` instruction
#[test]
fn should_execute_inc_r5_instruction() {
    let mut avr = load("INC r5");
    avr.cpu.data[R5] = 0x7f;
    avr.instruction();
    assert_eq!(avr.cpu.data[R5], 0x80);
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[SREG], SREG_N | SREG_V);
}

/// should execute `INC r5` instruction when r5 == 0xff
#[test]
fn should_execute_inc_r5_instruction_when_r5_0xff() {
    let mut avr = load("INC r5");
    avr.cpu.data[R5] = 0xff;
    avr.instruction();
    assert_eq!(avr.cpu.data[R5], 0);
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[SREG], SREG_Z);
}

/// should execute `JMP 0xb8` instruction
#[test]
fn should_execute_jmp_0xb8_instruction() {
    let mut avr = load("JMP 0xb8");
    avr.instruction();
    assert_eq!(avr.cpu.pc, 0x5c);
    assert_eq!(avr.cpu.cycles, 3);
}

/// should execute `LAC Z, r19` instruction
#[test]
fn should_execute_lac_z_r19_instruction() {
    let mut avr = load("LAC Z, r19");
    avr.cpu.data[R19] = 0x02;
    set_word(&mut avr, Z, 0x100);
    avr.cpu.data[0x100] = 0x96;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R19], 0x96);
    assert_eq!(word(&avr, Z), 0x100);
    assert_eq!(avr.cpu.data[0x100], 0x94);
}

/// should execute `LAS Z, r17` instruction
#[test]
fn should_execute_las_z_r17_instruction() {
    let mut avr = load("LAS Z, r17");
    avr.cpu.data[R17] = 0x11;
    avr.cpu.data[Z] = 0x80;
    avr.cpu.data[0x80] = 0x44;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R17], 0x44);
    assert_eq!(avr.cpu.data[Z], 0x80);
    assert_eq!(avr.cpu.data[0x80], 0x55);
}

/// should execute `LAT Z, r0` instruction
#[test]
fn should_execute_lat_z_r0_instruction() {
    let mut avr = load("LAT Z, r0");
    avr.cpu.data[R0] = 0x33;
    avr.cpu.data[Z] = 0x80;
    avr.cpu.data[0x80] = 0x66;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R0], 0x66);
    assert_eq!(avr.cpu.data[Z], 0x80);
    assert_eq!(avr.cpu.data[0x80], 0x55);
}

/// should execute `LD r1, X` instruction
#[test]
fn should_execute_ld_r1_x_instruction() {
    let mut avr = load("LD r1, X");
    avr.cpu.data[0xc0] = 0x15;
    avr.cpu.data[X] = 0xc0;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[R1], 0x15);
    assert_eq!(avr.cpu.data[X], 0xc0); // verify that X was unchanged
}

/// should execute `LD r17, X+` instruction
#[test]
fn should_execute_ld_r17_x_inc_instruction() {
    let mut avr = load("LD r17, X+");
    avr.cpu.data[0xc0] = 0x15;
    avr.cpu.data[X] = 0xc0;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[R17], 0x15);
    assert_eq!(avr.cpu.data[X], 0xc1); // verify that X was incremented
}

/// should execute `LD r1, -X` instruction
#[test]
fn should_execute_ld_r1_dec_x_instruction() {
    let mut avr = load("LD r1, -X");
    avr.cpu.data[0x98] = 0x22;
    avr.cpu.data[X] = 0x99;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[R1], 0x22);
    assert_eq!(avr.cpu.data[X], 0x98); // verify that X was decremented
}

/// should execute `LD r8, Y` instruction
#[test]
fn should_execute_ld_r8_y_instruction() {
    let mut avr = load("LD r8, Y");
    avr.cpu.data[0xc0] = 0x15;
    avr.cpu.data[Y] = 0xc0;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[8], 0x15);
    assert_eq!(avr.cpu.data[Y], 0xc0); // verify that Y was unchanged
}

/// should execute `LD r3, Y+` instruction
#[test]
fn should_execute_ld_r3_y_inc_instruction() {
    let mut avr = load("LD r3, Y+");
    avr.cpu.data[0xc0] = 0x15;
    avr.cpu.data[Y] = 0xc0;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[R3], 0x15);
    assert_eq!(avr.cpu.data[Y], 0xc1); // verify that Y was incremented
}

/// should execute `LD r0, -Y` instruction
#[test]
fn should_execute_ld_r0_dec_y_instruction() {
    let mut avr = load("LD r0, -Y");
    avr.cpu.data[0x98] = 0x22;
    avr.cpu.data[Y] = 0x99;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[R0], 0x22);
    assert_eq!(avr.cpu.data[Y], 0x98); // verify that Y was decremented
}

/// should execute `LDD r4, Y+2` instruction
#[test]
fn should_execute_ldd_r4_y_inc2_instruction() {
    let mut avr = load("LDD r4, Y+2");
    avr.cpu.data[0x82] = 0x33;
    avr.cpu.data[Y] = 0x80;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[R4], 0x33);
    assert_eq!(avr.cpu.data[Y], 0x80); // verify that Y was unchanged
}

/// should execute `LD r5, Z` instruction
#[test]
fn should_execute_ld_r5_z_instruction() {
    let mut avr = load("LD r5, Z");
    avr.cpu.data[0xcc] = 0xf5;
    avr.cpu.data[Z] = 0xcc;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[R5], 0xf5);
    assert_eq!(avr.cpu.data[Z], 0xcc); // verify that Z was unchanged
}

/// should execute `LD r7, Z+` instruction
#[test]
fn should_execute_ld_r7_z_inc_instruction() {
    let mut avr = load("LD r7, Z+");
    avr.cpu.data[0xc0] = 0x25;
    avr.cpu.data[Z] = 0xc0;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[R7], 0x25);
    assert_eq!(avr.cpu.data[Z], 0xc1); // verify that Y was incremented
}

/// should execute `LD r0, -Z` instruction
#[test]
fn should_execute_ld_r0_dec_z_instruction() {
    let mut avr = load("LD r0, -Z");
    avr.cpu.data[0x9e] = 0x66;
    avr.cpu.data[Z] = 0x9f;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[R0], 0x66);
    assert_eq!(avr.cpu.data[Z], 0x9e); // verify that Y was decremented
}

/// should execute `LDD r15, Z+31` instruction
#[test]
fn should_execute_ldd_r15_z_inc31_instruction() {
    let mut avr = load("LDD r15, Z+31");
    avr.cpu.data[0x9f] = 0x33;
    avr.cpu.data[Z] = 0x80;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[15], 0x33);
    assert_eq!(avr.cpu.data[Z], 0x80); // verify that Z was unchanged
}

/// should execute `LDI r28, 0xff` instruction
#[test]
fn should_execute_ldi_r28_0xff_instruction() {
    let mut avr = load("LDI r28, 0xff");
    avr.instruction();
    assert_eq!(avr.cpu.pc, 0x1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[Y], 0xff);
}

/// should execute `LDS r5, 0x150` instruction
#[test]
fn should_execute_lds_r5_0x150_instruction() {
    let mut avr = load("LDS r5, 0x150");
    avr.cpu.data[0x150] = 0x7a;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 0x2);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[R5], 0x7a);
}

/// should execute `LPM` instruction
#[test]
fn should_execute_lpm_instruction() {
    let mut avr = load("LPM");
    avr.cpu.write_flash(0x40, &[0xa0]);
    avr.cpu.data[Z] = 0x80;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 3);
    assert_eq!(avr.cpu.data[R0], 0xa0);
    assert_eq!(avr.cpu.data[Z], 0x80); // verify that Z was unchanged
}

/// should execute `LPM r2, Z` instruction
#[test]
fn should_execute_lpm_r2_z_instruction() {
    let mut avr = load("LPM r2, Z");
    avr.cpu.write_flash(0x40, &[0xa0]);
    avr.cpu.data[Z] = 0x80;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 3);
    assert_eq!(avr.cpu.data[R2], 0xa0);
    assert_eq!(avr.cpu.data[Z], 0x80); // verify that Z was unchanged
}

/// should execute `LPM r1, Z+` instruction
#[test]
fn should_execute_lpm_r1_z_inc_instruction() {
    let mut avr = load("LPM r1, Z+");
    avr.cpu.write_flash(0x40, &[0xa0]);
    avr.cpu.data[Z] = 0x80;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 3);
    assert_eq!(avr.cpu.data[R1], 0xa0);
    assert_eq!(avr.cpu.data[Z], 0x81); // verify that Z was incremented
}

/// should execute `LSR r7` instruction
#[test]
fn should_execute_lsr_r7_instruction() {
    let mut avr = load("LSR r7");
    avr.cpu.data[R7] = 0x45;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R7], 0x22);
    assert_eq!(avr.cpu.data[SREG], SREG_S | SREG_V | SREG_C);
}

/// should execute `MOV r7, r8` instruction
#[test]
fn should_execute_mov_r7_r8_instruction() {
    let mut avr = load("MOV r7, r8");
    avr.cpu.data[R8] = 0x45;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R7], 0x45);
}

/// should execute `MOVW r26, r22` instruction
#[test]
fn should_execute_movw_r26_r22_instruction() {
    let mut avr = load("MOVW r26, r22");
    avr.cpu.data[R22] = 0x45;
    avr.cpu.data[R23] = 0x9a;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[X], 0x45);
    assert_eq!(avr.cpu.data[R27], 0x9a);
}

/// should execute `MUL r5, r6` instruction
#[test]
fn should_execute_mul_r5_r6_instruction() {
    let mut avr = load("MUL r5, r6");
    avr.cpu.data[R5] = 100;
    avr.cpu.data[R6] = 5;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(word(&avr, 0), 500);
    assert_eq!(avr.cpu.data[SREG], 0);
}

/// should execute `MUL r5, r6` instruction and update carry flag when numbers are big
#[test]
fn should_execute_mul_r5_r6_instruction_and_update_carry_flag_when_numbers_are_big() {
    let mut avr = load("MUL r5, r6");
    avr.cpu.data[R5] = 200;
    avr.cpu.data[R6] = 200;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(word(&avr, 0), 40000);
    assert_eq!(avr.cpu.data[SREG], SREG_C);
}

/// should execute `MUL r0, r1` and update the zero flag
#[test]
fn should_execute_mul_r0_r1_and_update_the_zero_flag() {
    let mut avr = load("MUL r0, r1");
    avr.cpu.data[R0] = 0;
    avr.cpu.data[R1] = 9;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(word(&avr, 0), 0);
    assert_eq!(avr.cpu.data[SREG], SREG_Z);
}

/// should execute `MULS r18, r19` instruction
#[test]
fn should_execute_muls_r18_r19_instruction() {
    let mut avr = load("MULS r18, r19");
    avr.cpu.data[R18] = (-5_i8).cast_unsigned();
    avr.cpu.data[R19] = 100;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(word(&avr, 0).cast_signed(), -500);
    assert_eq!(avr.cpu.data[SREG], SREG_C);
}

/// should execute `MULSU r16, r17` instruction
#[test]
fn should_execute_mulsu_r16_r17_instruction() {
    let mut avr = load("MULSU r16, r17");
    avr.cpu.data[R16] = (-5_i8).cast_unsigned();
    avr.cpu.data[R17] = 200;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(word(&avr, 0).cast_signed(), -1000);
    assert_eq!(avr.cpu.data[SREG], SREG_C);
}

/// should execute `NEG r20` instruction
#[test]
fn should_execute_neg_r20_instruction() {
    let mut avr = load("NEG r20");
    avr.cpu.data[R20] = 0x56;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[20], 0xaa);
    assert_eq!(avr.cpu.data[SREG], SREG_S | SREG_N | SREG_C);
}

/// should execute `NOP` instruction
#[test]
fn should_execute_nop_instruction() {
    let mut avr = load("NOP");
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
}

/// should execute `OUT 0x3f, r1` instruction
#[test]
fn should_execute_out_0x3f_r1_instruction() {
    let mut avr = load("OUT 0x3f, r1");
    avr.cpu.data[R1] = 0x5a;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 0x1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[0x5f], 0x5a);
}

/// should execute `POP r26` instruction
#[test]
fn should_execute_pop_r26_instruction() {
    let mut avr = load("POP r26");
    avr.cpu.data[SPH] = 0;
    avr.cpu.data[SP] = 0xff;
    avr.cpu.data[0x100] = 0x1a;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 0x1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[X], 0x1a);
    assert_eq!(word(&avr, SP), 0x100);
}

/// should execute `PUSH r11` instruction
#[test]
fn should_execute_push_r11_instruction() {
    let mut avr = load("PUSH r11");
    avr.cpu.data[11] = 0x2a;
    avr.cpu.data[SPH] = 0;
    avr.cpu.data[SP] = 0xff;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 0x1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[0xff], 0x2a);
    assert_eq!(word(&avr, SP), 0xfe);
}

/// should execute `RCALL .+6` instruction
#[test]
fn should_execute_rcall_6_instruction() {
    let mut avr = load("RCALL 6");
    avr.cpu.data[SPH] = 0;
    avr.cpu.data[SP] = 0x80;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 4);
    assert_eq!(avr.cpu.cycles, 3);
    assert_eq!(word(&avr, 0x80), 1); // RET address
    assert_eq!(avr.cpu.data[SP], 0x7e); // SP should decrement by 2
}

/// should execute `RCALL .-4` instruction
#[test]
fn should_execute_rcall_4_instruction() {
    let mut avr = load("NOP\nRCALL -4");
    avr.cpu.data[SPH] = 0;
    avr.cpu.data[SP] = 0x80;
    avr.instruction();
    avr.instruction();
    assert_eq!(avr.cpu.pc, 0);
    assert_eq!(avr.cpu.cycles, 4); // 1 for NOP, 3 for RCALL
    assert_eq!(word(&avr, 0x80), 2); // RET address
    assert_eq!(avr.cpu.data[SP], 0x7e); // SP should decrement by 2
}

/// should push 3-byte return address when executing `RCALL` instruction on device with >128k flash
#[test]
fn should_push_3_byte_return_address_when_executing_rcall_instruction_on_device_with_128k_flash() {
    let mut avr = load_big("RCALL 6");
    avr.cpu.data[SPH] = 0;
    avr.cpu.data[SP] = 0x80;
    set_word(&mut avr, Z, 0x2020);
    avr.instruction();
    assert_eq!(avr.cpu.pc, 4);
    assert_eq!(avr.cpu.cycles, 4);
    assert_eq!(word(&avr, 0x80), 1); // RET address
    assert_eq!(avr.cpu.data[SP], 0x7d); // SP Should decrement by 3
}

/// should execute `RET` instruction
#[test]
fn should_execute_ret_instruction() {
    let mut avr = load("RET");
    avr.cpu.data[SPH] = 0;
    avr.cpu.data[SP] = 0x90;
    avr.cpu.data[0x92] = 16;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 16);
    assert_eq!(avr.cpu.cycles, 4);
    assert_eq!(avr.cpu.data[SP], 0x92); // SP should increment by 2
}

/// should execute `RET` instruction on device with >128k flash
#[test]
fn should_execute_ret_instruction_on_device_with_128k_flash() {
    let mut avr = load_big("RET");
    avr.cpu.data[SPH] = 0;
    avr.cpu.data[SP] = 0x90;
    avr.cpu.data[0x91] = 0x1;
    avr.cpu.data[0x93] = 0x16;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 0x10016);
    assert_eq!(avr.cpu.cycles, 5);
    assert_eq!(avr.cpu.data[SP], 0x93); // SP should increment by 3
}

/// should execute `RETI` instruction
#[test]
fn should_execute_reti_instruction() {
    let mut avr = load("RETI");
    avr.cpu.data[SPH] = 0;
    avr.cpu.data[SP] = 0xc0;
    avr.cpu.data[0xc2] = 200;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 200);
    assert_eq!(avr.cpu.cycles, 4);
    assert_eq!(avr.cpu.data[SP], 0xc2); // SP should increment by 2
    assert_eq!(avr.cpu.data[SREG], SREG_I);
}

/// should execute `RETI` instruction on device with >128k flash
#[test]
fn should_execute_reti_instruction_on_device_with_128k_flash() {
    let mut avr = load_big("RETI");
    avr.cpu.data[SPH] = 0;
    avr.cpu.data[SP] = 0xc0;
    avr.cpu.data[0xc1] = 0x1;
    avr.cpu.data[0xc3] = 0x30;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 0x10030);
    assert_eq!(avr.cpu.cycles, 5);
    assert_eq!(avr.cpu.data[SP], 0xc3); // SP should increment by 3
    assert_eq!(avr.cpu.data[SREG], SREG_I);
}

/// should execute `RJMP 2` instruction
#[test]
fn should_execute_rjmp_2_instruction() {
    let mut avr = load("RJMP 2");
    avr.instruction();
    assert_eq!(avr.cpu.pc, 2);
    assert_eq!(avr.cpu.cycles, 2);
}

/// should execute `ROR r0` instruction
#[test]
fn should_execute_ror_r0_instruction() {
    let mut avr = load("ROR r0");
    avr.cpu.data[R0] = 0x11;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R0], 0x08); // r0 should be right-shifted
    assert_eq!(avr.cpu.data[SREG], SREG_S | SREG_V | SREG_C);
}

/// should execute `SBC r0, r1` instruction when carry is on and result overflows
#[test]
fn should_execute_sbc_r0_r1_instruction_when_carry_is_on_and_result_overflows() {
    let mut avr = load("SBC r0, r1");
    avr.cpu.data[R0] = 0;
    avr.cpu.data[R1] = 10;
    avr.cpu.data[95] = SREG_C;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R0], 245);
    assert_eq!(avr.cpu.data[SREG], SREG_H | SREG_S | SREG_N | SREG_C);
}

/// should execute `SBCI r23, 3`
#[test]
fn should_execute_sbci_r23_3() {
    let mut avr = load("SBCI r23, 3");
    avr.cpu.data[R23] = 3;
    avr.cpu.data[SREG] = SREG_I | SREG_C;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(
        avr.cpu.data[SREG],
        SREG_I | SREG_H | SREG_S | SREG_N | SREG_C
    );
}

/// should execute `SBI 0x0c, 5`
#[test]
fn should_execute_sbi_0x0c_5() {
    let mut avr = load("SBI 0x0c, 5");
    avr.cpu.data[0x2c] = 0b0000_1111;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[0x2c], 0b0010_1111);
}

/// should execute `SBIS 0x0c, 5` when bit is clear
#[test]
fn should_execute_sbis_0x0c_5_when_bit_is_clear() {
    let mut avr = load("SBIS 0x0c, 5");
    avr.cpu.data[0x2c] = 0b0000_1111;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
}

/// should execute `SBIS 0x0c, 5` when bit is set
#[test]
fn should_execute_sbis_0x0c_5_when_bit_is_set() {
    let mut avr = load("SBIS 0x0c, 5");
    avr.cpu.data[0x2c] = 0b0010_1111;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 2);
    assert_eq!(avr.cpu.cycles, 2);
}

/// should execute `SBIS 0x0c, 5` when bit is set and followed by 2-word instruction
#[test]
fn should_execute_sbis_0x0c_5_when_bit_is_set_and_followed_by_2_word_instruction() {
    let mut avr = load("SBIS 0x0c, 5\nCALL 0xb8");
    avr.cpu.data[0x2c] = 0b0010_1111;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 3);
    assert_eq!(avr.cpu.cycles, 3);
}

/// should execute `ST X, r1` instruction
#[test]
fn should_execute_st_x_r1_instruction() {
    let mut avr = load("ST X, r1");
    avr.cpu.data[R1] = 0x5a;
    avr.cpu.data[X] = 0x9a;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[0x9a], 0x5a);
    assert_eq!(avr.cpu.data[X], 0x9a); // verify that X was unchanged
}

/// should execute `ST X+, r1` instruction
#[test]
fn should_execute_st_x_inc_r1_instruction() {
    let mut avr = load("ST X+, r1");
    avr.cpu.data[R1] = 0x5a;
    avr.cpu.data[X] = 0x9a;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[0x9a], 0x5a);
    assert_eq!(avr.cpu.data[X], 0x9b); // verify that X was incremented
}

/// should execute `ST -X, r17` instruction
#[test]
fn should_execute_st_dec_x_r17_instruction() {
    let mut avr = load("ST -X, r17");
    avr.cpu.data[R17] = 0x88;
    avr.cpu.data[X] = 0x99;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[0x98], 0x88);
    assert_eq!(avr.cpu.data[X], 0x98); // verify that X was decremented
}

/// should execute `ST Y, r2` instruction
#[test]
fn should_execute_st_y_r2_instruction() {
    let mut avr = load("ST Y, r2");
    avr.cpu.data[R2] = 0x5b;
    avr.cpu.data[Y] = 0x9a;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[0x9a], 0x5b);
    assert_eq!(avr.cpu.data[Y], 0x9a); // verify that Y was unchanged
}

/// should execute `ST Y+, r1` instruction
#[test]
fn should_execute_st_y_inc_r1_instruction() {
    let mut avr = load("ST Y+, r1");
    avr.cpu.data[R1] = 0x5a;
    avr.cpu.data[Y] = 0x9a;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[0x9a], 0x5a);
    assert_eq!(avr.cpu.data[Y], 0x9b); // verify that Y was incremented
}

/// should execute `ST -Y, r1` instruction
#[test]
fn should_execute_st_dec_y_r1_instruction() {
    let mut avr = load("ST -Y, r1");
    avr.cpu.data[R1] = 0x5a;
    avr.cpu.data[Y] = 0x9a;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[0x99], 0x5a);
    assert_eq!(avr.cpu.data[Y], 0x99); // verify that Y was decremented
}

/// should execute `STD Y+17, r0` instruction
#[test]
fn should_execute_std_y_inc17_r0_instruction() {
    let mut avr = load("STD Y+17, r0");
    avr.cpu.data[R0] = 0xba;
    avr.cpu.data[Y] = 0x9a;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[0x9a + 17], 0xba);
    assert_eq!(avr.cpu.data[Y], 0x9a); // verify that Y was unchanged
}

/// should execute `ST Z, r16` instruction
#[test]
fn should_execute_st_z_r16_instruction() {
    let mut avr = load("ST Z, r16");
    avr.cpu.data[R16] = 0xdf;
    avr.cpu.data[Z] = 0x40;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[0x40], 0xdf);
    assert_eq!(avr.cpu.data[Z], 0x40); // verify that Z was unchanged
}

/// should execute `ST Z+, r0` instruction
#[test]
fn should_execute_st_z_inc_r0_instruction() {
    let mut avr = load("ST Z+, r0");
    avr.cpu.data[R0] = 0x55;
    set_word(&mut avr, Z, 0x155);
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[0x155], 0x55);
    assert_eq!(word(&avr, Z), 0x156); // verify that Z was incremented
}

/// should execute `ST -Z, r16` instruction
#[test]
fn should_execute_st_dec_z_r16_instruction() {
    let mut avr = load("ST -Z, r16");
    avr.cpu.data[R16] = 0x5a;
    avr.cpu.data[Z] = 0xff;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[0xfe], 0x5a);
    assert_eq!(avr.cpu.data[Z], 0xfe); // verify that Z was decremented
}

/// should execute `STD Z+1, r0` instruction
#[test]
fn should_execute_std_z_inc1_r0_instruction() {
    let mut avr = load("STD Z+1, r0");
    avr.cpu.data[R0] = 0xcc;
    avr.cpu.data[Z] = 0x50;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[0x51], 0xcc);
    assert_eq!(avr.cpu.data[Z], 0x50); // verify that Z was unchanged
}

/// should execute `STS 0x151, r31` instruction
#[test]
fn should_execute_sts_0x151_r31_instruction() {
    let mut avr = load("STS 0x151, r31");
    avr.cpu.data[R31] = 0x80;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 2);
    assert_eq!(avr.cpu.cycles, 2);
    assert_eq!(avr.cpu.data[0x151], 0x80);
}

/// should execute `SUB r0, r1` instruction when result overflows
#[test]
fn should_execute_sub_r0_r1_instruction_when_result_overflows() {
    let mut avr = load("SUB r0, r1");
    avr.cpu.data[R0] = 0;
    avr.cpu.data[R1] = 10;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R0], 246);
    assert_eq!(avr.cpu.data[SREG], SREG_S | SREG_N | SREG_C);
}

/// should execute `SWAP r1` instruction
#[test]
fn should_execute_swap_r1_instruction() {
    let mut avr = load("SWAP r1");
    avr.cpu.data[R1] = 0xa5;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R1], 0x5a);
}

/// should execute `WDR` instruction and call `cpu.onWatchdogReset`
///
/// The original's callback is how WDR reaches the watchdog, which starts to count again.
#[test]
fn should_execute_wdr_instruction_and_call_cpu_on_watchdog_reset() {
    let mut avr = load("WDR");
    avr.add_watchdog(WATCHDOG);
    let start = |avr: &Avr| avr.watchdog.as_ref().map(Watchdog::timeout);
    avr.cpu.cycles = 5;
    assert_eq!(start(&avr), Some(0));
    avr.instruction();
    assert_eq!(start(&avr), Some(5 + 16 * 16_000)); // 16 ms
}

/// should execute `XCH Z, r21` instruction
#[test]
fn should_execute_xch_z_r21_instruction() {
    let mut avr = load("XCH Z, r21");
    avr.cpu.data[R21] = 0xa1;
    avr.cpu.data[Z] = 0x50;
    avr.cpu.data[0x50] = 0xb9;
    avr.instruction();
    assert_eq!(avr.cpu.pc, 1);
    assert_eq!(avr.cpu.cycles, 1);
    assert_eq!(avr.cpu.data[R21], 0xb9);
    assert_eq!(avr.cpu.data[0x50], 0xa1);
}
