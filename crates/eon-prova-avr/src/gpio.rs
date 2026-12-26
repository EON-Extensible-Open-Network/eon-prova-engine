// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

//! I/O ports, external interrupts and pin change interrupts.

use std::collections::VecDeque;

use crate::cpu::Cpu;
use crate::interrupt::{Interrupt, Sticky};
use crate::output::Signal;
use crate::usi::Usi;

/// Edges on timer clock pins that wait to be counted. No chip gets near it.
pub(crate) const MAX_CLOCK_EDGES: usize = 64;

#[derive(Clone, Copy, Debug)]
pub struct ExternalInterrupt {
    /// The one of EICRA and EICRB that says what this interrupt reacts to.
    pub eicr: u16,
    pub eimsk: u16,
    pub eifr: u16,
    /// Where its two bits start in that register.
    pub isc_offset: u8,
    /// Bit in EIMSK and EIFR.
    pub index: u8,
    /// Vector address.
    pub interrupt: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct PinChangeInterrupt {
    /// Bit in PCICR and PCIFR.
    pub pcie: u8,
    pub pcicr: u16,
    pub pcifr: u16,
    pub pcmsk: u16,
    /// Vector address.
    pub interrupt: u8,
    /// The pins of the port that have one.
    pub mask: u8,
    /// Bit of pin 0 in PCMSK.
    pub offset: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct PortConfig {
    pub pin: u16,
    pub ddr: u16,
    pub port: u16,
    pub pin_change: Option<PinChangeInterrupt>,
    pub external_interrupts: [Option<ExternalInterrupt>; 8],
}

impl PortConfig {
    /// PIN, DDR and PORT follow each other on every AVR.
    pub const fn new(pin: u16) -> PortConfig {
        PortConfig {
            pin,
            ddr: pin + 1,
            port: pin + 2,
            pin_change: None,
            external_interrupts: [None; 8],
        }
    }

    const fn with_pin_change(mut self, pcie: u8, pcmsk: u16, interrupt: u8) -> PortConfig {
        self.pin_change = Some(PinChangeInterrupt {
            pcie,
            pcicr: 0x68,
            pcifr: 0x3b,
            pcmsk,
            interrupt,
            mask: 0xff,
            offset: 0,
        });
        self
    }
}

const INT0: ExternalInterrupt = ExternalInterrupt {
    eicr: 0x69,
    eimsk: 0x3d,
    eifr: 0x3c,
    isc_offset: 0,
    index: 0,
    interrupt: 2,
};

const INT1: ExternalInterrupt = ExternalInterrupt {
    isc_offset: 2,
    index: 1,
    interrupt: 4,
    ..INT0
};

// The interrupts are those of the ATmega328P, as in avr8js.
pub const PORT_A: PortConfig = PortConfig::new(0x20);
pub const PORT_B: PortConfig = PortConfig::new(0x23).with_pin_change(0, 0x6b, 6);
pub const PORT_C: PortConfig = PortConfig::new(0x26).with_pin_change(1, 0x6c, 8);
pub const PORT_D: PortConfig = PortConfig {
    external_interrupts: [None, None, Some(INT0), Some(INT1), None, None, None, None],
    ..PortConfig::new(0x29).with_pin_change(2, 0x6d, 10)
};
pub const PORT_E: PortConfig = PortConfig::new(0x2c);
pub const PORT_F: PortConfig = PortConfig::new(0x2f);
pub const PORT_G: PortConfig = PortConfig::new(0x32);
pub const PORT_H: PortConfig = PortConfig::new(0x100);
pub const PORT_J: PortConfig = PortConfig::new(0x103);
pub const PORT_K: PortConfig = PortConfig::new(0x106);
pub const PORT_L: PortConfig = PortConfig::new(0x109);

/// What a pin does to the net it is connected to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinState {
    Low,
    High,
    Input,
    InputPullUp,
}

/// How a compare unit of a timer takes over a pin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinOverride {
    /// Gives the pin back to the PORT register.
    None,
    /// Takes it, at the level it has in the PORT register.
    Enable,
    Set,
    Clear,
    Toggle,
}

/// An edge on the pin that clocks `timer`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClockEdge {
    pub timer: u8,
    pub rising: bool,
}

#[derive(Clone, Debug)]
pub struct Port {
    config: PortConfig,
    /// Levels from outside.
    pin_value: u8,
    override_mask: u8,
    override_value: u8,
    last_value: u8,
    last_ddr: u8,
    last_pin: u8,
    /// Bit per pin: its external interrupt is set to "low level".
    level_interrupts: u8,
    /// Per pin, the timer that counts its edges.
    clocks: [Option<u8>; 8],
    /// Outputs that only pull down.
    pub open_collector: u8,
}

impl Port {
    pub fn config(&self) -> &PortConfig {
        &self.config
    }

    /// What pin `index` (0 to 7) does now.
    pub fn pin_state(&self, cpu: &Cpu, index: u8) -> PinState {
        let mask = 1 << (index & 7);
        let read = |register: u16| cpu.data[usize::from(register)] & mask != 0;
        let open = if read(self.config.port) {
            PinState::InputPullUp
        } else {
            PinState::Input
        };
        if !read(self.config.ddr) {
            open
        } else if self.last_value & mask == 0 {
            PinState::Low
        } else if self.open_collector & mask != 0 {
            open
        } else {
            PinState::High
        }
    }

    /// The level a timer gives pin `index`; `None` while the PORT register decides.
    pub fn timer_level(&self, index: u8) -> Option<bool> {
        let mask = 1 << (index & 7);
        let taken = self.override_mask & mask == 0;
        taken.then_some(self.override_value & mask != 0)
    }

    fn external(&self, number: u8, pin: u8) -> Option<Interrupt> {
        let config = self.config.external_interrupts[usize::from(pin)]?;
        let bit = 1 << config.index;
        let interrupt = Interrupt::new(config.interrupt, (config.eifr, bit), (config.eimsk, bit));
        Some(interrupt.sticky(Sticky::External { port: number, pin }))
    }

    fn pin_change(&self) -> Option<Interrupt> {
        let config = self.config.pin_change?;
        let bit = 1 << config.pcie;
        Some(Interrupt::new(
            config.interrupt,
            (config.pcifr, bit),
            (config.pcicr, bit),
        ))
    }
}

/// The ports of a chip.
#[derive(Clone, Debug, Default)]
pub struct Ports {
    list: Vec<Port>,
    clock_edges: VecDeque<ClockEdge>,
    usi: Option<Usi>,
}

impl Ports {
    pub(crate) fn add(&mut self, config: PortConfig) -> u8 {
        self.list.push(Port {
            config,
            pin_value: 0,
            override_mask: 0xff,
            override_value: 0,
            last_value: 0,
            last_ddr: 0,
            last_pin: 0,
            level_interrupts: 0,
            clocks: [None; 8],
            open_collector: 0,
        });
        (self.list.len() - 1) as u8
    }

    /// How many there are.
    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The port that was added as number `index`.
    pub fn get(&self, index: u8) -> Option<&Port> {
        self.list.get(usize::from(index))
    }

    /// The number of the port with this PORT register.
    pub(crate) fn find(&self, port_register: u16) -> Option<u8> {
        let index = self
            .list
            .iter()
            .position(|p| p.config.port == port_register)?;
        Some(index as u8)
    }

    fn port(&mut self, index: u8) -> &mut Port {
        &mut self.list[usize::from(index)]
    }

    // The registers

    pub(crate) fn write_ddr(&mut self, cpu: &mut Cpu, index: u8, value: u8) {
        let PortConfig { ddr, port, .. } = self.port(index).config;
        cpu.data[usize::from(ddr)] = value;
        self.drive(cpu, index, cpu.data[usize::from(port)], value);
    }

    pub(crate) fn write_port(&mut self, cpu: &mut Cpu, index: u8, value: u8) {
        let PortConfig { ddr, port, .. } = self.port(index).config;
        cpu.data[usize::from(port)] = value;
        self.drive(cpu, index, value, cpu.data[usize::from(ddr)]);
    }

    /// Ones written to PIN toggle bits of PORT.
    pub(crate) fn write_pin(&mut self, cpu: &mut Cpu, index: u8, value: u8) {
        let port = self.port(index).config.port;
        self.write_port(cpu, index, cpu.data[usize::from(port)] ^ value);
    }

    /// The level that something outside gives the pin.
    pub(crate) fn set_pin(&mut self, cpu: &mut Cpu, index: u8, pin: u8, high: bool) {
        let Some(port) = self.list.get_mut(usize::from(index)) else {
            return;
        };
        let mask = 1 << (pin & 7);
        port.pin_value = port.pin_value & !mask | if high { mask } else { 0 };
        let ddr = cpu.data[usize::from(port.config.ddr)];
        self.update_pin_register(cpu, index, ddr);
    }

    /// A timer changes what `pin` of the port with the register `port_register` puts out.
    pub(crate) fn override_pin(
        &mut self,
        cpu: &mut Cpu,
        port_register: u16,
        pin: u8,
        mode: PinOverride,
    ) {
        let Some(index) = self.find(port_register) else {
            return;
        };
        let port = self.port(index);
        let mask = 1 << (pin & 7);
        let latch = cpu.data[usize::from(port.config.port)];
        if mode == PinOverride::None {
            port.override_mask |= mask;
            port.override_value &= !mask;
        } else {
            port.override_mask &= !mask;
        }
        match mode {
            PinOverride::None | PinOverride::Clear => port.override_value &= !mask,
            PinOverride::Enable => {
                port.override_value = port.override_value & !mask | latch & mask;
            }
            PinOverride::Set => port.override_value |= mask,
            PinOverride::Toggle => port.override_value ^= mask,
        }
        let ddr = cpu.data[usize::from(port.config.ddr)];
        self.drive(cpu, index, latch, ddr);
    }

    fn drive(&mut self, cpu: &mut Cpu, index: u8, latch: u8, ddr: u8) {
        let port = self.port(index);
        let driven = latch & port.override_mask | port.override_value;
        let value = driven & ddr | latch & !ddr;
        let old = port.last_value;
        if value != old || ddr != port.last_ddr {
            port.last_value = value;
            port.last_ddr = ddr;
            cpu.emit(Signal::Port {
                port: index,
                value,
                old,
                ddr,
            });
            if let Some(usi) = self.usi.filter(|usi| usi.port == index) {
                usi.port_changed(cpu, value);
            }
        }
        self.update_pin_register(cpu, index, ddr);
    }

    /// PIN shows the own level of outputs and the outside level of inputs. Its changes ask for interrupts
    /// and clock the timers. avr8js calls the timer from here; when that timer changes a pin of the same
    /// port, it comes back here before the change is recorded, and so on without an end. Hence the queue.
    fn update_pin_register(&mut self, cpu: &mut Cpu, index: u8, ddr: u8) {
        let port = self.port(index);
        let new = port.pin_value & !ddr | port.last_value & ddr;
        cpu.data[usize::from(port.config.pin)] = new;
        let mut changed = new ^ port.last_pin;
        port.last_pin = new;
        while changed != 0 {
            let pin = changed.trailing_zeros() as u8;
            changed &= changed - 1;
            let rising = new & 1 << pin != 0;
            self.pin_changed(cpu, index, pin, rising);
            if let Some(timer) = self.port(index).clocks[usize::from(pin)] {
                if self.clock_edges.len() < MAX_CLOCK_EDGES {
                    self.clock_edges.push_back(ClockEdge { timer, rising });
                }
            }
        }
    }

    // Interrupts

    fn pin_changed(&mut self, cpu: &mut Cpu, index: u8, pin: u8, rising: bool) {
        let port = self.port(index);
        let mask = 1 << pin;
        let config = port.config.external_interrupts[usize::from(pin)];
        if let (Some(config), Some(interrupt)) = (config, port.external(index, pin)) {
            if cpu.data[usize::from(config.eimsk)] & 1 << config.index != 0 {
                let sense = cpu.data[usize::from(config.eicr)] >> config.isc_offset & 3;
                port.level_interrupts &= !mask;
                match (sense, rising) {
                    (0, _) => {
                        port.level_interrupts |= mask;
                        if rising {
                            cpu.clear_interrupt(interrupt, true);
                        } else {
                            cpu.set_interrupt_flag(interrupt);
                        }
                    }
                    (1, _) | (2, false) | (3, true) => cpu.set_interrupt_flag(interrupt),
                    _ => {}
                }
            }
        }
        if let (Some(config), Some(interrupt)) = (port.config.pin_change, port.pin_change()) {
            // PCMSK has eight bits; a pin beyond them has no interrupt.
            let enabled = u32::from(cpu.data[usize::from(config.pcmsk)]);
            if config.mask & mask != 0 && enabled >> (pin + config.offset) & 1 != 0 {
                cpu.set_interrupt_flag(interrupt);
            }
        }
    }

    pub(crate) fn is_level_interrupt(&self, port: u8, pin: u8) -> bool {
        let port = self.list.get(usize::from(port));
        port.is_some_and(|p| p.level_interrupts & 1 << (pin & 7) != 0)
    }

    /// EICRA and EICRB.
    pub(crate) fn write_interrupt_control(&self, cpu: &mut Cpu, register: u16, value: u8) {
        cpu.data[usize::from(register)] = value;
        self.check_level_interrupts(cpu, |_, _| {});
    }

    /// EIMSK.
    pub(crate) fn write_interrupt_mask(&self, cpu: &mut Cpu, register: u16, value: u8) {
        cpu.data[usize::from(register)] = value;
        self.check_level_interrupts(cpu, |cpu, interrupt| {
            cpu.update_interrupt_enable(interrupt, value);
        });
    }

    /// EIFR. The flag of a "low level" interrupt cannot be cleared.
    pub(crate) fn write_interrupt_flags(&self, cpu: &mut Cpu, value: u8) {
        self.check_level_interrupts(cpu, |cpu, interrupt| {
            if let Sticky::External { port, pin } = interrupt.sticky {
                if !self.is_level_interrupt(port, pin) {
                    cpu.clear_interrupt_by_flag(interrupt, value);
                }
            }
        });
    }

    /// Port by port: `each` external interrupt, then those that are on, set to "low level" and low.
    fn check_level_interrupts(&self, cpu: &mut Cpu, each: impl Fn(&mut Cpu, Interrupt)) {
        for (number, port) in self.list.iter().enumerate() {
            for pin in 0..8 {
                if let Some(interrupt) = port.external(number as u8, pin) {
                    each(cpu, interrupt);
                }
            }
            for pin in 0..8 {
                let config = port.config.external_interrupts[usize::from(pin)];
                let (Some(config), Some(interrupt)) = (config, port.external(number as u8, pin))
                else {
                    continue;
                };
                let enabled = cpu.data[usize::from(config.eimsk)] & 1 << config.index != 0;
                let low = port.last_pin & 1 << pin == 0;
                let sense = cpu.data[usize::from(config.eicr)] >> config.isc_offset & 3;
                if enabled && low && sense == 0 {
                    cpu.queue_interrupt(interrupt.sticky(Sticky::Yes));
                }
            }
        }
    }

    /// PCIFR.
    pub(crate) fn write_pin_change_flags(&self, cpu: &mut Cpu, value: u8) {
        for interrupt in self.list.iter().filter_map(Port::pin_change) {
            cpu.clear_interrupt_by_flag(interrupt, value);
        }
    }

    /// PCMSK0 and so on. avr8js compares its value with the bits of PCICR here.
    pub(crate) fn write_pin_change_mask(&self, cpu: &mut Cpu, register: u16, value: u8) {
        cpu.data[usize::from(register)] = value;
        for interrupt in self.list.iter().filter_map(Port::pin_change) {
            cpu.update_interrupt_enable(interrupt, value);
        }
    }

    // Other peripherals

    pub(crate) fn set_open_collector(&mut self, index: u8, mask: u8) {
        if let Some(port) = self.list.get_mut(usize::from(index)) {
            port.open_collector = mask;
        }
    }

    pub(crate) fn connect_usi(&mut self, usi: Usi) {
        self.usi = Some(usi);
    }

    pub(crate) fn set_clock(&mut self, index: u8, pin: u8, timer: Option<u8>) {
        self.port(index).clocks[usize::from(pin & 7)] = timer;
    }

    pub(crate) fn take_clock_edge(&mut self) -> Option<ClockEdge> {
        self.clock_edges.pop_front()
    }

    #[inline]
    pub(crate) fn has_clock_edges(&self) -> bool {
        !self.clock_edges.is_empty()
    }
}
