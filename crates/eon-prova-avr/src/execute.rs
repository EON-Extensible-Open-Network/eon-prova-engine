// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! The instructions. The arithmetic follows avr8js to the letter, in `i32` as JavaScript does it, so
//! that where the original is wrong this is wrong in the same way until a fix with a test changes it.

use crate::cpu::{EIND, RAMPZ, SREG, X, Y, Z};
use crate::decode::{is_two_words, Op};
use crate::output::Signal;
use crate::Avr;

const C: u8 = 0x01;
const ZERO: u8 = 0x02;
const T: u8 = 0x40;
const I: u8 = 0x80;

/// Z, N, V and S of an 8-bit result. S is always N ^ V.
#[inline]
const fn znvs(result: i32, overflow: bool) -> u8 {
    let negative = result & 0x80 != 0;
    znvs_of(result == 0, negative, overflow)
}

#[inline]
const fn znvs16(result: i32, overflow: bool) -> u8 {
    let negative = result & 0x8000 != 0;
    znvs_of(result == 0, negative, overflow)
}

#[inline]
const fn znvs_of(zero: bool, n: bool, v: bool) -> u8 {
    (zero as u8) << 1 | (n as u8) << 2 | (v as u8) << 3 | ((n != v) as u8) << 4
}

/// C and H of a subtraction. H is taken from bit 0, as in avr8js; the chip takes it from bit 3.
#[inline]
const fn borrow(a: i32, b: i32, result: i32, carry: bool) -> u8 {
    let half = 1 & ((!a & b) | (b & result) | (result & !a)) != 0;
    carry as u8 | (half as u8) << 5
}

/// C and H of an addition; H as in [`borrow`].
#[inline]
const fn carry(a: i32, b: i32, result: i32, carry: bool) -> u8 {
    let half = 1 & ((a & b) | (b & !result) | (!result & a)) != 0;
    carry as u8 | (half as u8) << 5
}

impl Avr {
    #[inline]
    fn reg(&self, register: u8) -> i32 {
        i32::from(self.cpu.data[usize::from(register)])
    }

    #[inline]
    fn reg16(&self, register: u16) -> i32 {
        i32::from(self.cpu.data[usize::from(register)])
    }

    #[inline]
    fn set_reg(&mut self, register: u8, value: i32) {
        self.cpu.data[usize::from(register)] = value as u8;
    }

    /// Keeps the flags of `keep` and sets the others to `flags`.
    #[inline]
    fn set_flags(&mut self, keep: u8, flags: u8) {
        let sreg = &mut self.cpu.data[usize::from(SREG)];
        *sreg = *sreg & keep | flags;
    }

    /// AND, OR, EOR and their immediate forms.
    #[inline]
    fn logic(&mut self, register: u8, result: i32) {
        self.set_reg(register, result);
        self.set_flags(0xe1, znvs(result, false));
    }

    #[inline]
    fn compare(&mut self, a: i32, b: i32) -> i32 {
        let result = a - b;
        let overflow = (a ^ b) & (a ^ result) & 0x80 != 0;
        self.set_flags(0xc0, znvs(result, overflow) | borrow(a, b, result, b > a));
        result
    }

    /// With carry; Z can only stay set, so that it is right for the whole multi-byte number.
    #[inline]
    fn compare_with_carry(&mut self, a: i32, b: i32) -> i32 {
        let sreg = self.cpu.sreg();
        let c = i32::from(sreg & C);
        let result = a - b - c;
        let overflow = (a ^ b) & (a ^ result) & 0x80 != 0;
        let flags = znvs(result, overflow) & (sreg | !ZERO);
        self.set_flags(0xc0, flags | borrow(a, b, result, b + c > a));
        result
    }

    /// The shifts to the right: C is the bit that falls out, V is N ^ C.
    #[inline]
    fn shifted(&mut self, register: u8, result: i32, out: i32) {
        self.set_reg(register, result);
        let negative = result & 0x80 != 0;
        let flags = znvs(result, negative != (out & 1 != 0));
        self.set_flags(0xe0, flags | (out & 1) as u8);
    }

    /// The product goes to r1:r0. C is bit 15 of it, for the FMUL family before it is shifted.
    #[inline]
    fn product(&mut self, product: i32, shift: u8) {
        let result = (product << shift) as u16;
        self.cpu.set_word(0, result);
        let flags = u8::from(result == 0) << 1 | u8::from(product & 0x8000 != 0);
        self.set_flags(0xfc, flags);
        self.cpu.cycles += 1;
    }

    #[inline]
    fn jump_by(&mut self, distance: u16) {
        let distance = i32::from(distance.cast_signed());
        self.cpu.pc = self.cpu.pc.wrapping_add_signed(distance);
    }

    #[inline]
    fn skip_if(&mut self, condition: bool) {
        if condition {
            let next = self.cpu.flash_word(self.cpu.pc + 1);
            let words = if is_two_words(next) { 2 } else { 1 };
            self.cpu.pc += words;
            self.cpu.cycles += u64::from(words);
        }
    }

    /// The second word of the instruction at PC.
    #[inline]
    fn operand(&self) -> u16 {
        self.cpu.flash_word(self.cpu.pc + 1)
    }

    /// The address of CALL and JMP, one less, because every instruction ends with PC + 1.
    #[inline]
    fn before_target(&self, high: u8) -> u32 {
        (u32::from(high) << 16 | u32::from(self.operand())).wrapping_sub(1)
    }

    #[inline]
    fn before_z(&self) -> u32 {
        u32::from(self.cpu.word(Z)).wrapping_sub(1)
    }

    fn call(&mut self, return_to: u32, before_target: u32) {
        let three_bytes = self.cpu.pc_22_bits();
        self.cpu.push_pc(return_to, three_bytes);
        self.cpu.pc = before_target;
        self.cpu.cycles += if three_bytes { 3 } else { 2 };
    }

    fn pop_pc(&mut self) {
        let three_bytes = self.cpu.pc_22_bits();
        let old = u32::from(self.cpu.sp());
        let sp = old + if three_bytes { 3 } else { 2 };
        self.cpu.set_sp(sp as u16);
        // Above the end of the address space there is nothing; it reads as 0.
        let byte = |address: u32| {
            let address = u16::try_from(address).ok();
            address.map_or(0, |a| u32::from(self.cpu.data[usize::from(a)]))
        };
        let mut pc = (byte(sp - 1) << 8 | byte(sp)).wrapping_sub(1);
        if three_bytes {
            pc |= byte(sp - 2) << 16;
        }
        self.cpu.pc = pc;
        self.cpu.cycles += if three_bytes { 4 } else { 3 };
    }

    #[inline]
    fn load(&mut self, register: u8, address: u16) {
        self.cpu.cycles += 1;
        let value = self.read_data(address);
        self.cpu.data[usize::from(register)] = value;
    }

    /// LD with the pointer moved: before the access for -X, after it for X+.
    #[inline]
    fn load_dec(&mut self, register: u8, pointer: u16) {
        let address = self.cpu.word(pointer).wrapping_sub(1);
        self.cpu.set_word(pointer, address);
        self.load(register, address);
    }

    #[inline]
    fn load_inc(&mut self, register: u8, pointer: u16) {
        let address = self.cpu.word(pointer);
        self.load(register, address);
        self.cpu.set_word(pointer, address.wrapping_add(1));
    }

    #[inline]
    fn store(&mut self, address: u16, register: u8) {
        let value = self.cpu.data[usize::from(register)];
        self.write_data(address, value);
        self.cpu.cycles += 1;
    }

    /// The value is read before the pointer moves: `ST -X, r26`.
    #[inline]
    fn store_dec(&mut self, pointer: u16, register: u8) {
        let value = self.cpu.data[usize::from(register)];
        let address = self.cpu.word(pointer).wrapping_sub(1);
        self.cpu.set_word(pointer, address);
        self.write_data(address, value);
        self.cpu.cycles += 1;
    }

    #[inline]
    fn store_inc(&mut self, pointer: u16, register: u8) {
        let address = self.cpu.word(pointer);
        self.store(address, register);
        self.cpu.set_word(pointer, address.wrapping_add(1));
    }

    /// LAC, LAS and LAT: the old value goes to the register, `change(old, register)` to memory.
    fn exchange(&mut self, register: u8, change: fn(u8, u8) -> u8) {
        let address = self.cpu.word(Z);
        let operand = self.cpu.data[usize::from(register)];
        let old = self.read_data(address);
        self.write_data(address, change(old, operand));
        self.cpu.data[usize::from(register)] = old;
    }

    /// Executes the instruction at PC and nothing else: events and interrupts wait for [`Avr::tick`].
    #[allow(
        clippy::too_many_lines,
        reason = "one arm per instruction; splitting it hides the list"
    )]
    #[inline]
    pub fn instruction(&mut self) {
        let inst = self.cpu.fetch();
        let (a, b) = (inst.a, inst.b);
        match inst.op {
            Op::Adc | Op::Add => {
                let with = if inst.op == Op::Adc {
                    self.cpu.sreg() & C
                } else {
                    0
                };
                let (left, right) = (self.reg(a), self.reg16(b));
                let sum = left + right + i32::from(with);
                let result = sum & 0xff;
                self.set_reg(a, result);
                let overflow = (result ^ right) & (left ^ result) & 0x80 != 0;
                let flags = carry(left, right, result, sum & 0x100 != 0);
                self.set_flags(0xc0, flags | znvs(result, overflow));
            }
            Op::Adiw => {
                let value = i32::from(self.cpu.word(u16::from(a)));
                let result = (value + i32::from(b)) & 0xffff;
                self.cpu.set_word(u16::from(a), result as u16);
                let flags = znvs16(result, !value & result & 0x8000 != 0);
                self.set_flags(0xe0, flags | u8::from(!result & value & 0x8000 != 0));
                self.cpu.cycles += 1;
            }
            Op::And => self.logic(a, self.reg(a) & self.reg16(b)),
            Op::Andi => self.logic(a, self.reg(a) & i32::from(b)),
            Op::Asr => {
                let value = self.reg(a);
                self.shifted(a, value >> 1 | value & 0x80, value);
            }
            Op::Bclr => self.cpu.clear_bits(SREG, a),
            Op::Bld => {
                let mask = b as u8;
                let t = if self.cpu.sreg() & T != 0 { mask } else { 0 };
                let register = &mut self.cpu.data[usize::from(a)];
                *register = *register & !mask | t;
            }
            Op::Brbc => {
                if self.cpu.sreg() & a == 0 {
                    self.jump_by(b);
                    self.cpu.cycles += 1;
                }
            }
            Op::Brbs => {
                if self.cpu.sreg() & a != 0 {
                    self.jump_by(b);
                    self.cpu.cycles += 1;
                }
            }
            Op::Bset => self.cpu.set_bits(SREG, a),
            Op::Bst => {
                let t = self.reg(a) & i32::from(b) != 0;
                self.set_flags(!T, if t { T } else { 0 });
            }
            Op::Call => {
                self.call(self.cpu.pc + 2, self.before_target(a));
                self.cpu.cycles += 1;
            }
            Op::Cbi => {
                let value = self.read_data(b);
                self.write_data_masked(b, value & !a, a);
            }
            Op::Com => {
                let result = 255 - self.reg(a);
                self.set_reg(a, result);
                self.set_flags(0xe1, znvs(result, false) | C);
            }
            Op::Cp => {
                self.compare(self.reg(a), self.reg16(b));
            }
            Op::Cpc => {
                self.compare_with_carry(self.reg(a), self.reg16(b));
            }
            Op::Cpi => {
                self.compare(self.reg(a), i32::from(b));
            }
            Op::Cpse => self.skip_if(self.reg(a) == self.reg16(b)),
            Op::Dec => {
                let value = self.reg(a);
                let result = value - 1;
                self.set_reg(a, result);
                self.set_flags(0xe1, znvs(result, value == 0x80));
            }
            Op::Eicall => {
                let target = u32::from(self.cpu.data[usize::from(EIND)]) << 16;
                self.cpu.push_pc(self.cpu.pc + 1, true);
                self.cpu.pc = (target | u32::from(self.cpu.word(Z))).wrapping_sub(1);
                self.cpu.cycles += 3;
            }
            Op::Eijmp => {
                let target = u32::from(self.cpu.data[usize::from(EIND)]) << 16;
                self.cpu.pc = (target | u32::from(self.cpu.word(Z))).wrapping_sub(1);
                self.cpu.cycles += 1;
            }
            Op::Elpm | Op::ElpmInc => {
                let bank = u32::from(self.cpu.data[usize::from(RAMPZ)]);
                let z = self.cpu.word(Z);
                let value = self.cpu.flash_byte(bank << 16 | u32::from(z));
                self.cpu.data[usize::from(a)] = value;
                if inst.op == Op::ElpmInc {
                    self.cpu.set_word(Z, z.wrapping_add(1));
                    if z == 0xffff {
                        let banks = self.cpu.flash().len() as u32 >> 15;
                        let next = (bank + 1).checked_rem(banks).unwrap_or(0);
                        self.cpu.data[usize::from(RAMPZ)] = next as u8;
                    }
                }
                self.cpu.cycles += 2;
            }
            Op::Eor => self.logic(a, self.reg(a) ^ self.reg16(b)),
            Op::Fmul => {
                self.product(self.reg(a) * self.reg16(b), 1);
            }
            Op::Fmuls => {
                self.product(self.signed(a) * self.signed(b as u8), 1);
            }
            Op::Fmulsu => {
                self.product(self.signed(a) * self.reg16(b), 1);
                // avr8js has it the wrong way round.
                self.cpu.data[usize::from(SREG)] ^= ZERO;
            }
            Op::Icall => self.call(self.cpu.pc + 1, self.before_z()),
            Op::Ijmp => {
                self.cpu.pc = self.before_z();
                self.cpu.cycles += 1;
            }
            Op::In => {
                let value = self.read_data(b);
                self.cpu.data[usize::from(a)] = value;
            }
            Op::Inc => {
                let value = self.reg(a);
                let result = (value + 1) & 0xff;
                self.set_reg(a, result);
                self.set_flags(0xe1, znvs(result, value == 0x7f));
            }
            Op::Jmp => {
                self.cpu.pc = self.before_target(a);
                self.cpu.cycles += 2;
            }
            Op::Lac => self.exchange(a, |old, register| old & !register),
            Op::Las => self.exchange(a, |old, register| old | register),
            Op::Lat => self.exchange(a, |old, register| old ^ register),
            Op::Ldi => self.cpu.data[usize::from(a)] = b as u8,
            Op::Lds => {
                self.load(a, self.operand());
                self.cpu.pc += 1;
            }
            Op::LdX => self.load(a, self.cpu.word(X)),
            Op::LdXInc => self.load_inc(a, X),
            Op::LdXDec => self.load_dec(a, X),
            Op::LdYInc => self.load_inc(a, Y),
            Op::LdYDec => self.load_dec(a, Y),
            // Past 0xffff there is nothing; the saturated address is behind the RAM too.
            Op::LdYDisp => self.load(a, self.cpu.word(Y).saturating_add(b)),
            Op::LdZInc => self.load_inc(a, Z),
            Op::LdZDec => self.load_dec(a, Z),
            Op::LdZDisp => self.load(a, self.cpu.word(Z).saturating_add(b)),
            Op::Lpm | Op::LpmInc => {
                let z = self.cpu.word(Z);
                self.cpu.data[usize::from(a)] = self.cpu.flash_byte(u32::from(z));
                if inst.op == Op::LpmInc {
                    self.cpu.set_word(Z, z.wrapping_add(1));
                }
                self.cpu.cycles += 2;
            }
            Op::Lsr => {
                let value = self.reg(a);
                self.shifted(a, value >> 1, value);
            }
            Op::Mov => self.set_reg(a, self.reg16(b)),
            Op::Movw => {
                let value = self.cpu.word(b);
                self.cpu.set_word(u16::from(a), value);
            }
            Op::Mul => {
                self.product(self.reg(a) * self.reg16(b), 0);
            }
            Op::Muls => {
                self.product(self.signed(a) * self.signed(b as u8), 0);
            }
            Op::Mulsu => {
                self.product(self.signed(a) * self.reg16(b), 0);
            }
            Op::Neg => {
                let value = self.reg(a);
                let result = -value;
                self.set_reg(a, result);
                // V is never set in avr8js (the chip sets it for 0x80), and H comes from bit 0.
                let half = u8::from((result | value) & 1 != 0) << 5;
                let flags = znvs(result, false) | u8::from(result != 0) | half;
                self.set_flags(0xc0, flags);
            }
            Op::Wdr => {
                if let Some(watchdog) = &mut self.watchdog {
                    watchdog.restart(&self.cpu, &self.clock);
                }
            }
            Op::Nop | Op::Sleep | Op::Spm => {}
            Op::Unknown => self.undefined_instruction(),
            Op::Or => self.logic(a, self.reg(a) | self.reg16(b)),
            Op::Ori => self.logic(a, self.reg(a) | i32::from(b)),
            Op::Out => {
                let value = self.cpu.data[usize::from(a)];
                self.write_data(b, value);
            }
            Op::Pop => {
                let sp = self.cpu.sp().wrapping_add(1);
                self.cpu.set_sp(sp);
                // From 0xffff the pointer wraps to 0, but the byte behind the end is not r0.
                let value = if sp == 0 {
                    0
                } else {
                    self.cpu.data[usize::from(sp)]
                };
                self.cpu.data[usize::from(a)] = value;
                self.cpu.cycles += 1;
            }
            Op::Push => {
                let sp = self.cpu.sp();
                let value = self.cpu.data[usize::from(a)];
                self.cpu.store(sp, value);
                self.cpu.set_sp(sp.wrapping_sub(1));
                self.cpu.cycles += 1;
            }
            Op::Rcall => {
                let from = self.cpu.pc;
                self.call(from + 1, from);
                self.jump_by(b);
            }
            Op::Ret => self.pop_pc(),
            Op::Reti => {
                self.pop_pc();
                self.cpu.set_bits(SREG, I);
            }
            Op::Rjmp => {
                self.jump_by(b);
                self.cpu.cycles += 1;
            }
            Op::Ror => {
                let value = self.reg(a);
                let carry = i32::from(self.cpu.sreg() & C);
                self.shifted(a, value >> 1 | carry << 7, value);
            }
            Op::Sbc => {
                let result = self.compare_with_carry(self.reg(a), self.reg16(b));
                self.set_reg(a, result);
            }
            Op::Sbci => {
                let result = self.compare_with_carry(self.reg(a), i32::from(b));
                self.set_reg(a, result);
            }
            Op::Sbi => {
                let value = self.read_data(b);
                self.write_data_masked(b, value | a, a);
                self.cpu.cycles += 1;
            }
            Op::Sbic => {
                let value = self.read_data(b);
                self.skip_if(value & a == 0);
            }
            Op::Sbis => {
                let value = self.read_data(b);
                self.skip_if(value & a != 0);
            }
            Op::Sbiw => {
                let (value, k) = (i32::from(self.cpu.word(u16::from(a))), i32::from(b));
                let result = value - k;
                self.cpu.set_word(u16::from(a), result as u16);
                let flags = znvs16(result, value & !result & 0x8000 != 0);
                // The chip leaves H alone.
                self.set_flags(0xc0, flags | borrow(value, k, result, k > value));
                self.cpu.cycles += 1;
            }
            Op::Sbrc => self.skip_if(self.reg(a) & i32::from(b) == 0),
            Op::Sbrs => self.skip_if(self.reg(a) & i32::from(b) != 0),
            Op::Sts => {
                self.store(self.operand(), a);
                self.cpu.pc += 1;
            }
            Op::StX => self.store(self.cpu.word(X), a),
            Op::StXInc => self.store_inc(X, a),
            Op::StXDec => self.store_dec(X, a),
            Op::StYInc => self.store_inc(Y, a),
            Op::StYDec => self.store_dec(Y, a),
            Op::StYDisp => self.store(self.cpu.word(Y).saturating_add(b), a),
            Op::StZInc => self.store_inc(Z, a),
            Op::StZDec => self.store_dec(Z, a),
            Op::StZDisp => self.store(self.cpu.word(Z).saturating_add(b), a),
            Op::Sub => {
                let result = self.compare(self.reg(a), self.reg16(b));
                self.set_reg(a, result);
            }
            Op::Subi => {
                let result = self.compare(self.reg(a), i32::from(b));
                self.set_reg(a, result);
            }
            Op::Swap => {
                let register = &mut self.cpu.data[usize::from(a)];
                *register = register.rotate_left(4);
            }
            Op::Xch => {
                let address = self.cpu.word(Z);
                let old = self.cpu.data[usize::from(address)];
                let value = self.cpu.data[usize::from(a)];
                self.cpu.store(address, value);
                self.cpu.data[usize::from(a)] = old;
            }
        }
        self.cpu.advance_pc();
        self.cpu.cycles += 1;
    }

    /// Like NOP, as in avr8js, but the first one is told. BREAK is an instruction of the chip that does
    /// nothing without a debugger, so it is not one.
    #[cold]
    fn undefined_instruction(&mut self) {
        const BREAK: u16 = 0x9598;
        let word = self.cpu.flash_word(self.cpu.pc);
        if word != BREAK && !std::mem::replace(&mut self.cpu.bad_opcode_told, true) {
            let address = self.cpu.pc * 2;
            self.cpu.emit(Signal::BadOpcode { address, word });
        }
    }

    #[inline]
    fn signed(&self, register: u8) -> i32 {
        i32::from(self.cpu.data[usize::from(register)].cast_signed())
    }
}
