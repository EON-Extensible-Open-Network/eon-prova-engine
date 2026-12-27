// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

use crate::decode::{decode, Inst};
use crate::interrupt::Interrupt;
use crate::output::{Output, Signal};

/// Registers r0..r31, 64 I/O registers and 160 extended ones. RAM starts behind them.
pub const REGISTER_SPACE: u16 = 0x100;

pub(crate) const X: u16 = 26;
pub(crate) const Y: u16 = 28;
pub(crate) const Z: u16 = 30;
pub(crate) const RAMPZ: u16 = 0x5b;
pub(crate) const EIND: u16 = 0x5c;
pub(crate) const SP: u16 = 0x5d;
pub(crate) const SREG: u16 = 0x5f;

/// Entries of one kind the event queue will hold; what is over it is dropped, so the queue stays small.
const MAX_EVENTS_OF_A_KIND: usize = 64;

/// What can be scheduled. avr8js has closures here; an enum can be copied and compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Nothing inside the chip: comes back as [`Signal::Host`].
    Host(u32),
    /// A timer makes a step that shows.
    Timer(u8),
    /// The timer 1 of an `ATtiny85` makes a step.
    TinyTimer,
    /// A byte has left.
    UsartSent(u8),
    /// A byte has come in.
    UsartReceived { usart: u8, value: u8 },
    /// A transfer is over and has brought in `value`.
    SpiDone { spi: u8, value: u8 },
    /// What a write to TWCR has asked for begins, with TWCR, the status and TWDR as they were then.
    Twi {
        twi: u8,
        control: u8,
        status: u8,
        data: u8,
    },
    /// A conversion is over and has given this.
    AdcDone {
        result: u16,
        /// Which conversion it is: one that was cut short by [`Event::AdcOff`] is still under way here.
        turn: u8,
    },
    /// The end of a conversion that was started while the converter was switched off.
    AdcOff,
    /// The EEPROM can no longer be written.
    EepromDisarm,
    /// The EEPROM has been written.
    EepromReady,
    /// The watchdog looks whether its time is over.
    Watchdog,
}

impl Event {
    /// The same source, whatever the value it carries.
    fn same_kind(self, other: Event) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }

    /// The order within a cycle: the timers by their number, then everything else.
    fn rank(self) -> u16 {
        match self {
            Event::Timer(index) => u16::from(index),
            Event::TinyTimer => 0x100,
            _ => 0x101,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Scheduled {
    due: u64,
    event: Event,
}

#[allow(
    clippy::large_stack_arrays,
    reason = "a boxed array of a known size needs no bounds check, and this is its only safe constructor"
)]
fn empty_data() -> Box<[u8; 0x1_0000]> {
    Box::new([0; 0x1_0000])
}

/// The processor: memory, program counter, cycle count, the event queue and the pending interrupts.
/// Peripherals work on this; the instructions are in [`crate::Avr`].
#[derive(Clone)]
pub struct Cpu {
    /// Registers, I/O registers and RAM by data address. Bytes behind the RAM are always 0.
    pub data: Box<[u8; 0x1_0000]>,
    /// In words, always inside the flash.
    pub pc: u32,
    /// Clock cycles since the start. May be set forward, never back.
    pub cycles: u64,
    flash: Box<[u16]>,
    code: Box<[Inst]>,
    ram_end: u16,
    pc_22_bits: bool,
    /// Latest first, so that the next one is at the end. Within a cycle [`Event::rank`] decides, and of
    /// equal ones the newest comes first.
    events: Vec<Scheduled>,
    /// Bit n: the interrupt with address n is pending. The lowest bit is the next one.
    pending: u128,
    interrupts: Box<[Option<Interrupt>; 128]>,
    /// The cycle at which [`crate::Avr::run`] has to look up from executing instructions.
    pub(crate) wake: u64,
    /// The cycle of the last tick: what was due until then has happened. An interrupt that was served there
    /// has added its cycles behind it.
    pub(crate) boundary: u64,
    /// The flags of the timers may have changed without them: they have to look again at the next tick.
    pub(crate) timers_stale: bool,
    /// [`Signal::BadOpcode`] has been put out.
    pub(crate) bad_opcode_told: bool,
    outputs: Vec<Output>,
}

impl Cpu {
    /// `flash` in words. It is filled up with erased words to a power of two, as every AVR has.
    /// `ram` in bytes.
    pub(crate) fn new(flash: &[u16], ram: u16) -> Cpu {
        let words = flash.len().clamp(1, 1 << 22).next_power_of_two();
        let mut cpu = Cpu {
            data: empty_data(),
            pc: 0,
            cycles: 0,
            flash: vec![0xffff; words].into(),
            code: vec![decode(0xffff); words].into(),
            ram_end: (REGISTER_SPACE - 1).saturating_add(ram),
            pc_22_bits: words > 0x1_0000,
            events: Vec::with_capacity(16),
            pending: 0,
            interrupts: Box::new([None; 128]),
            wake: u64::MAX,
            boundary: 0,
            timers_stale: false,
            bad_opcode_told: false,
            outputs: Vec::new(),
        };
        cpu.write_flash(0, flash);
        cpu.restart();
        cpu
    }

    /// What a reset does to the processor itself: PC, SP and pending interrupts. As in avr8js the I/O
    /// registers keep their values.
    pub(crate) fn restart(&mut self) {
        self.set_sp(self.ram_end);
        self.pc = 0;
        self.pending = 0;
        self.update_wake();
    }

    // Memory

    /// The last address of the RAM.
    pub fn ram_end(&self) -> u16 {
        self.ram_end
    }

    pub fn flash(&self) -> &[u16] {
        &self.flash
    }

    /// Whether return addresses take three bytes (more than 128 KB of flash).
    pub fn pc_22_bits(&self) -> bool {
        self.pc_22_bits
    }

    /// Words that would be behind the end of the flash are left out.
    pub fn write_flash(&mut self, address: usize, words: &[u16]) {
        let slots = self.flash.iter_mut().zip(self.code.iter_mut());
        for ((flash, code), &word) in slots.skip(address).zip(words) {
            *flash = word;
            *code = decode(word);
        }
    }

    /// A byte of the flash; behind its end the bus reads 0.
    #[inline]
    pub fn flash_byte(&self, address: u32) -> u8 {
        let word = self.flash.get(address as usize / 2).copied().unwrap_or(0);
        word.to_le_bytes()[address as usize & 1]
    }

    /// A word of the flash; behind its end it reads as erased.
    #[inline]
    pub(crate) fn flash_word(&self, address: u32) -> u16 {
        let word = self.flash.get(address as usize);
        word.copied().unwrap_or(0xffff)
    }

    /// The instruction at PC, which is first brought into the flash, wherever a host has set it.
    #[inline]
    pub(crate) fn fetch(&mut self) -> Inst {
        self.pc &= (self.code.len() - 1) as u32;
        self.code[self.pc as usize]
    }

    /// To the word after the current one. The program counter wraps at the end of the flash.
    #[inline]
    pub(crate) fn advance_pc(&mut self) {
        self.pc = self.pc.wrapping_add(1) & (self.code.len() - 1) as u32;
    }

    /// Stores without telling a peripheral, as the stack and XCH do. Behind the RAM nothing is stored.
    #[inline]
    pub(crate) fn store(&mut self, address: u16, value: u8) {
        if address < REGISTER_SPACE {
            self.look_at_timers();
        }
        self.store_unhooked(address, value);
    }

    /// The same for an address that is no register of a peripheral.
    #[inline]
    pub(crate) fn store_unhooked(&mut self, address: u16, value: u8) {
        if address <= self.ram_end {
            self.data[usize::from(address)] = value;
        }
    }

    /// Two registers as a little-endian word.
    #[inline]
    pub(crate) fn word(&self, address: u16) -> u16 {
        let a = usize::from(address);
        u16::from_le_bytes([self.data[a], self.data[a.wrapping_add(1) & 0xffff]])
    }

    #[inline]
    pub(crate) fn set_word(&mut self, address: u16, value: u16) {
        let [low, high] = value.to_le_bytes();
        self.data[usize::from(address)] = low;
        self.data[usize::from(address.wrapping_add(1))] = high;
    }

    pub fn sp(&self) -> u16 {
        self.word(SP)
    }

    pub fn set_sp(&mut self, value: u16) {
        self.set_word(SP, value);
    }

    pub fn sreg(&self) -> u8 {
        self.data[usize::from(SREG)]
    }

    #[inline]
    pub(crate) fn set_bits(&mut self, register: u16, mask: u8) {
        self.data[usize::from(register)] |= mask;
    }

    #[inline]
    pub(crate) fn clear_bits(&mut self, register: u16, mask: u8) {
        self.data[usize::from(register)] &= !mask;
    }

    /// Pushes a return address, low byte first.
    pub(crate) fn push_pc(&mut self, pc: u32, three_bytes: bool) {
        let sp = self.sp();
        let [low, high, extended, _] = pc.to_le_bytes();
        self.store(sp, low);
        self.store(sp.wrapping_sub(1), high);
        if three_bytes {
            self.store(sp.wrapping_sub(2), extended);
        }
        self.set_sp(sp.wrapping_sub(if three_bytes { 3 } else { 2 }));
    }

    // Interrupts

    /// Starts the handler at `address`.
    pub fn interrupt(&mut self, address: u8) {
        self.push_pc(self.pc, self.pc_22_bits);
        self.clear_bits(SREG, 0x80);
        self.cycles = self.cycles.saturating_add(2);
        self.pc = u32::from(address);
    }

    /// The interrupt to serve now, if there is one and they are enabled.
    pub(crate) fn next_interrupt(&self) -> Option<Interrupt> {
        if self.pending == 0 || self.sreg() & 0x80 == 0 {
            return None;
        }
        self.interrupts[self.pending.trailing_zeros() as usize & 127]
    }

    pub(crate) fn set_interrupt_flag(&mut self, interrupt: Interrupt) {
        if interrupt.inverse_flag {
            self.clear_bits(interrupt.flag_register, interrupt.flag_mask);
        } else {
            self.set_bits(interrupt.flag_register, interrupt.flag_mask);
        }
        if self.data[usize::from(interrupt.enable_register)] & interrupt.enable_mask != 0 {
            self.queue_interrupt(interrupt);
        }
    }

    /// To be called when the enable register gets the value `register`.
    pub(crate) fn update_interrupt_enable(&mut self, interrupt: Interrupt, register: u8) {
        if register & interrupt.enable_mask == 0 {
            self.clear_interrupt(interrupt, false);
            return;
        }
        let flag = self.data[usize::from(interrupt.flag_register)] & interrupt.flag_mask != 0;
        if flag != interrupt.inverse_flag {
            self.queue_interrupt(interrupt);
        }
    }

    pub(crate) fn queue_interrupt(&mut self, interrupt: Interrupt) {
        let address = interrupt.address & 127;
        self.interrupts[usize::from(address)] = Some(interrupt);
        self.pending |= 1 << address;
        self.update_wake();
    }

    pub(crate) fn clear_interrupt(&mut self, interrupt: Interrupt, clear_flag: bool) {
        if clear_flag {
            self.clear_bits(interrupt.flag_register, interrupt.flag_mask);
        }
        self.pending &= !(1 << (interrupt.address & 127));
        self.update_wake();
    }

    /// Flags are cleared by writing a one to them.
    pub(crate) fn clear_interrupt_by_flag(&mut self, interrupt: Interrupt, register: u8) {
        if register & interrupt.flag_mask != 0 {
            self.clear_interrupt(interrupt, true);
        }
    }

    // Events

    /// Schedules `event` after `cycles`, but not before the next one.
    pub fn add_event(&mut self, event: Event, cycles: u64) {
        let same = |e: &&Scheduled| e.event.same_kind(event);
        if self.events.len() >= MAX_EVENTS_OF_A_KIND
            && self.events.iter().filter(same).count() >= MAX_EVENTS_OF_A_KIND
        {
            return;
        }
        self.insert_event(event, self.cycles.saturating_add(cycles.max(1)));
    }

    fn insert_event(&mut self, event: Event, due: u64) {
        let key = (due, event.rank());
        let earlier = self.events.iter().rev();
        let earlier = earlier.take_while(|e| (e.due, e.event.rank()) < key);
        let position = self.events.len() - earlier.count();
        self.events.insert(position, Scheduled { due, event });
        self.update_wake();
    }

    /// Puts the one event of a timer at the cycle `due`, which may be over: then the next tick fires it.
    pub(crate) fn schedule_timer(&mut self, index: u8, due: u64) {
        let event = Event::Timer(index);
        if let Some(position) = self.events.iter().rposition(|e| e.event == event) {
            if self.events[position].due == due {
                return;
            }
            self.events.remove(position);
        }
        self.insert_event(event, due);
    }

    /// Moves an event. False if it is not scheduled.
    pub fn update_event(&mut self, event: Event, cycles: u64) -> bool {
        let found = self.clear_event(event);
        if found {
            self.add_event(event, cycles);
        }
        found
    }

    /// Takes back the next event that equals `event`. False if there is none.
    pub fn clear_event(&mut self, event: Event) -> bool {
        let Some(position) = self.events.iter().rposition(|e| e.event == event) else {
            return false;
        };
        self.events.remove(position);
        self.update_wake();
        true
    }

    /// Puts `new` in the place of the next event that equals `old`. False if there is none.
    pub(crate) fn replace_event(&mut self, old: Event, new: Event) -> bool {
        let found = self.events.iter_mut().rev().find(|e| e.event == old);
        found.map(|e| e.event = new).is_some()
    }

    /// When the event of a timer is due.
    pub(crate) fn timer_due(&self, index: u8) -> Option<u64> {
        let mut events = self.events.iter().rev();
        let found = events.find(|e| e.event == Event::Timer(index));
        found.map(|e| e.due)
    }

    /// When the next event that is no timer's is due.
    pub(crate) fn other_due(&self) -> Option<u64> {
        let mut events = self.events.iter().rev();
        let found = events.find(|e| !matches!(e.event, Event::Timer(_)));
        found.map(|e| e.due)
    }

    /// Whether the order of the events matters in this tick.
    pub(crate) fn several_are_due(&self) -> bool {
        let second = self.events.iter().rev().nth(1);
        second.is_some_and(|e| e.due <= self.cycles)
    }

    pub(crate) fn take_due_event(&mut self) -> Option<Event> {
        let next = self.events.last()?;
        if next.due > self.cycles {
            return None;
        }
        let event = self.events.pop().map(|e| e.event);
        self.update_wake();
        event
    }

    /// Entries in the event queue. Bounded, whatever the firmware does.
    pub fn events(&self) -> usize {
        self.events.len()
    }

    // Outputs

    pub(crate) fn emit(&mut self, signal: Signal) {
        self.outputs.push(Output {
            at: self.cycles,
            signal,
        });
        self.wake = 0;
    }

    /// What the chip has told the world since [`Cpu::take_outputs`], oldest first.
    pub fn outputs(&self) -> &[Output] {
        &self.outputs
    }

    /// Hands over the outputs and forgets them. `into` is emptied first and can be used again and again.
    pub fn take_outputs(&mut self, into: &mut Vec<Output>) {
        into.clear();
        std::mem::swap(&mut self.outputs, into);
        self.update_wake();
    }

    /// Makes [`crate::Avr::run`] call [`crate::Avr::tick`] after this instruction.
    pub(crate) fn look_up(&mut self) {
        self.wake = 0;
    }

    /// Lets the timers work out their next events again at the next tick.
    pub(crate) fn look_at_timers(&mut self) {
        self.timers_stale = true;
        self.wake = 0;
    }

    pub(crate) fn update_wake(&mut self) {
        self.wake = if self.pending != 0 || !self.outputs.is_empty() || self.timers_stale {
            0
        } else {
            self.events.last().map_or(u64::MAX, |e| e.due)
        };
    }
}
