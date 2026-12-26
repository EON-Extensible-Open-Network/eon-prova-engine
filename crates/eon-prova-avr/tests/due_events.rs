// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Everything that is due after an instruction happens there and then: difference D12 of
//! `docs/architecture.md`, section 4.3. avr8js lets one thing happen per instruction and the rest wait.
//!
//! What is expected comes from the datasheet of the `ATmega328P` (`DS40002061B`), whose peripherals work side
//! by side and do not wait for each other:
//! - CALL takes 4 clock cycles, NOP 1 (instruction set summary).
//! - An 8-bit timer without prescaler adds one per clock cycle. `OCFnA` is set in the cycle after the one in
//!   which `TCNTn` equals `OCRnA` (Timing Diagrams). A counter started in cycle 0 can lag a cycle, so `OCRnA` = k
//!   means a flag between the cycles k and k + 2.
//! - SPI as a master with SPR = 0 and SPI2X = 0: SCK is a quarter of the clock, a byte is 8 of its periods,
//!   which are 32 cycles.
//! - USART with U2X = 1 and UBRR = 0: 8 cycles per bit, and 10 bits per byte (8N1), which are 80 cycles.
//! - Of the pending interrupts the one with the lowest vector address is served, and only its flag is
//!   cleared: TIMER2 COMPA 0x0E, TIMER0 COMPA 0x1C, SPI STC 0x22, USART TX 0x28, TWI 0x30 (in words).

use std::collections::BTreeMap;

use eon_prova_avr::{Avr, Event, Output, Signal, TwiAction};
use eon_prova_avrasm::assemble;

const HZ: u32 = 16_000_000;

const DDRB: u16 = 0x24;
const DDRD: u16 = 0x2a;
const TIFR0: u16 = 0x35;
const TIFR1: u16 = 0x36;
const TIFR2: u16 = 0x37;
const TCCR0A: u16 = 0x44;
const TCCR0B: u16 = 0x45;
const OCR0A: u16 = 0x47;
const OCR0B: u16 = 0x48;
const SPCR: u16 = 0x4c;
const SPSR: u16 = 0x4d;
const SPDR: u16 = 0x4e;
const MCUSR: u16 = 0x54;
const SREG: usize = 0x5f;
const WDTCSR: u16 = 0x60;
const TIMSK0: u16 = 0x6e;
const TIMSK2: u16 = 0x70;
const TCCR1A: u16 = 0x80;
const TCCR1B: u16 = 0x81;
const OCR1A: u16 = 0x88;
const TCCR2A: u16 = 0xb0;
const TCCR2B: u16 = 0xb1;
const OCR2A: u16 = 0xb3;
const TWSR: u16 = 0xb9;
const TWCR: u16 = 0xbc;
const UCSR0A: u16 = 0xc0;
const UCSR0B: u16 = 0xc1;
const UDR0: u16 = 0xc6;

/// Their numbers in [`Signal::Port`].
const PORT_B: u8 = 0;
const PORT_D: u8 = 2;

/// Of TIFR0, TIFR2 (`OCFnA`) and of TIMSK0, TIMSK2 (`OCIEnA`).
const COMPARE_A: u8 = 0x02;
/// SPIF, TXC0, TWINT are bits 7, 6 and 7 of SPSR, UCSR0A and TWCR.
const SPIF: u8 = 0x80;
const TXC0: u8 = 0x40;
const TWINT: u8 = 0x80;
/// TWCR: TWINT, TWSTA, TWEN, TWIE: send a START and interrupt when it is done.
const START: u8 = 0xa5;

/// A chip that executes `before` NOPs and then a CALL.
fn call_after(before: usize) -> Avr {
    let mut flash = vec![0; 0x100];
    flash[before..before + 2].copy_from_slice(&[0x940e, 0x80]);
    Avr::atmega328p(&flash, HZ)
}

fn read(avr: &Avr, address: u16, mask: u8) -> bool {
    avr.cpu.data[usize::from(address)] & mask != 0
}

fn outputs(avr: &mut Avr) -> Vec<Output> {
    let mut outputs = Vec::new();
    avr.cpu.take_outputs(&mut outputs);
    outputs
}

fn signals(avr: &mut Avr) -> Vec<(u64, Signal)> {
    let outputs = outputs(avr).into_iter();
    outputs.map(|output| (output.at, output.signal)).collect()
}

/// Timers 0 and 2 without prescaler, up to `top` and again from 0, with their interrupts.
fn start_timers(avr: &mut Avr, top: u8) {
    for (register, value) in [
        (TCCR0A, 2), // WGM01: clear the timer on compare match
        (TCCR2A, 2),
        (OCR0A, top),
        (OCR2A, top),
        (TIMSK0, COMPARE_A),
        (TIMSK2, COMPARE_A),
        (TCCR0B, 1),
        (TCCR2B, 1),
    ] {
        avr.write_data(register, value);
    }
}

/// In cycle 0 both timers start and a SPI byte leaves. The CALL lasts from cycle 30 to 34. The timers match in
/// 31 to 33, SPI is done in 32.
#[test]
fn two_timers_and_a_spi_byte_within_one_instruction() {
    let mut avr = call_after(30);
    start_timers(&mut avr, 31);
    avr.write_data(SPCR, 0xd0); // SPIE, SPE, MSTR
    avr.write_data(SPDR, 0x55);
    outputs(&mut avr);
    avr.cpu.data[SREG] = 0x80;

    avr.run(30);
    assert_eq!((avr.cpu.cycles, avr.cpu.pc), (30, 30));
    assert!(!read(&avr, TIFR0, COMPARE_A) && !read(&avr, TIFR2, COMPARE_A));
    assert!(!read(&avr, SPSR, SPIF));

    avr.run(31);
    // Timer 2 is served first, so its flag is gone; the others wait.
    assert_eq!(avr.cpu.pc, 0x0e);
    assert!(!read(&avr, TIFR2, COMPARE_A));
    assert!(read(&avr, TIFR0, COMPARE_A), "timer 0 waits");
    assert!(read(&avr, SPSR, SPIF), "SPI waits");
}

/// The same with a serial byte: the CALL from cycle 78 to 82, the matches in 79 to 81, the byte out in 80.
#[test]
fn two_timers_and_a_serial_byte_within_one_instruction() {
    let mut avr = call_after(78);
    start_timers(&mut avr, 79);
    avr.write_data(UCSR0A, 0x02); // U2X0
    avr.write_data(UCSR0B, 0x48); // TXCIE0, TXEN0
    avr.write_data(UDR0, 0x55);
    outputs(&mut avr);
    avr.cpu.data[SREG] = 0x80;

    avr.run(78);
    assert_eq!((avr.cpu.cycles, avr.cpu.pc), (78, 78));
    assert!(!read(&avr, TIFR0, COMPARE_A) && !read(&avr, TIFR2, COMPARE_A));
    assert!(!read(&avr, UCSR0A, TXC0));

    avr.run(79);
    assert_eq!(avr.cpu.pc, 0x0e);
    assert!(!read(&avr, TIFR2, COMPARE_A));
    assert!(read(&avr, TIFR0, COMPARE_A), "timer 0 waits");
    assert!(read(&avr, UCSR0A, TXC0), "the serial port waits");
}

/// Toggling a pin on compare match gives clock / (2 * (1 + `OCRnA`)), so an edge every 10 cycles for `OCRnA` = 9.
/// Two timers that start in the same cycle have all their edges in the same cycles.
#[test]
fn two_equal_timers_make_their_edges_together() {
    let mut avr = Avr::atmega328p(&[0; 0x400], HZ);
    avr.write_data(DDRB, 0x08); // PB3 is OC2A
    avr.write_data(DDRD, 0x40); // PD6 is OC0A
    start_timers(&mut avr, 9);
    avr.write_data(TCCR0A, 0x42); // COM: toggle
    avr.write_data(TCCR2A, 0x42);
    outputs(&mut avr);
    let mut edges = [const { Vec::new() }; 3];
    while avr.cpu.cycles < 1000 {
        avr.run(1000);
        for (at, signal) in signals(&mut avr) {
            if let Signal::Port { port, .. } = signal {
                edges[usize::from(port)].push(at);
            }
        }
    }
    let [port_b, port_d] = [PORT_B, PORT_D].map(|port| &edges[usize::from(port)]);
    assert!((99..=100).contains(&port_b.len()), "{}", port_b.len());
    assert!(port_b.windows(2).all(|w| w[1] - w[0] == 10), "{port_b:?}");
    assert_eq!(port_b, port_d);
}

/// PD5 is OC0B and T1: timer 0 toggles it, timer 1 counts its rising edges and toggles OC1A, PB1, at the first
/// one. All of that has happened before the next event, here one that is due in the same cycle.
#[test]
fn an_event_is_over_with_all_it_causes_before_the_next() {
    let mut avr = Avr::atmega328p(&[0; 0x100], HZ);
    for (register, value) in [
        (DDRB, 0x02),
        (DDRD, 0x20),
        (TCCR1A, 0x40), // toggle OC1A
        (TCCR1B, 7),    // the rising edges of T1
        (OCR1A, 1),
        (TCCR0A, 0x12), // toggle OC0B, count to OCR0A
        (OCR0A, 5),
        (OCR0B, 5),
    ] {
        avr.write_data(register, value);
    }
    outputs(&mut avr);
    avr.run(1);
    avr.write_data(TCCR0B, 1);
    for cycle in 1..20 {
        avr.cpu.add_event(Event::Host(0), cycle);
    }
    let mut ports = Vec::new();
    while avr.cpu.cycles < 12 {
        avr.run(12);
        let in_a_tick = signals(&mut avr).into_iter();
        let in_a_tick: Vec<Option<u8>> = in_a_tick
            .map(|(_, signal)| match signal {
                Signal::Port { port, .. } => Some(port),
                _ => None,
            })
            .collect();
        if in_a_tick.contains(&Some(PORT_D)) {
            ports = in_a_tick;
            break;
        }
    }
    assert_eq!(ports, [Some(PORT_D), Some(PORT_B), None]);
}

/// Our rule, and that of avr8js: by cycle, and of equal ones the newest first.
#[test]
fn events_happen_in_the_order_of_their_cycles_and_the_newest_first() {
    let mut avr = call_after(0);
    for (id, cycles) in [(1, 3), (2, 2), (3, 3), (4, 4), (5, 2), (6, 5)] {
        avr.cpu.add_event(Event::Host(id), cycles);
    }
    avr.run(1);
    let expected = [5, 2, 3, 1, 4].map(|id| (4, Signal::Host(id)));
    assert_eq!(signals(&mut avr), expected);
    avr.run(5);
    assert_eq!(signals(&mut avr), [(5, Signal::Host(6))]);
}

/// WDP = 0 is 2048 cycles of 128 kHz, so 16 ms or 256 000 cycles. The CALL lasts from 255 998 to 256 002. A SPI
/// byte whose interrupt is enabled ends before the reset, in 255 999. After a reset the program starts at 0,
/// WDRF is set, and an interrupt that was waiting is not served any more.
#[test]
fn a_watchdog_reset_among_other_events() {
    let mut avr = call_after(0);
    avr.write_data(WDTCSR, 0x18); // WDCE, WDE: allow a change,
    avr.write_data(WDTCSR, 0x08); // then reset after 16 ms
    avr.write_data(SPCR, 0xd0);
    avr.cpu.data[SREG] = 0x80;
    avr.cpu.cycles = 255_967;
    avr.write_data(SPDR, 0x55);
    avr.cpu.cycles = 255_998;
    avr.cpu.add_event(Event::Host(1), 1);
    avr.cpu.add_event(Event::Host(2), 3);
    avr.cpu.add_event(Event::Host(3), 4);
    outputs(&mut avr);

    avr.run(255_999);
    let expected = [
        Signal::Host(1),
        Signal::WatchdogReset,
        Signal::Host(2),
        Signal::Host(3),
    ];
    assert_eq!(signals(&mut avr), expected.map(|signal| (256_002, signal)));
    assert_eq!((avr.cpu.pc, avr.cpu.cycles), (0, 256_002));
    assert!(read(&avr, MCUSR, 0x08));
}

/// What happens after an instruction can start something new, but only for a later cycle. So a tick fires at
/// most what was in the queue when it began, however far behind it is, and that is bounded.
#[test]
fn a_tick_fires_no_more_than_what_was_waiting() {
    let mut avr = Avr::atmega328p(&[0; 0x100], HZ);
    for register in [TCCR0B, TCCR1B, TCCR2B] {
        avr.write_data(register, 1);
    }
    avr.cpu.cycles = 1;
    avr.tick(); // now all three count
    for id in 0..1000 {
        avr.cpu.add_event(Event::Host(id), 1);
    }
    assert_eq!(avr.cpu.events(), 3 + 64); // the queue holds no more than 64 of a kind

    avr.cpu.cycles = 1_000_000;
    avr.tick();
    assert_eq!(signals(&mut avr).len(), 64);
    // Each timer has caught up in one step (they overflow after 256 and 65 536 cycles) and waits for the next.
    assert!([TIFR0, TIFR1, TIFR2].iter().all(|&r| read(&avr, r, 1)));
    let counters: Vec<u16> = avr.timers.iter().map(|t| t.counter(&avr.cpu)).collect();
    assert_eq!(counters, [0x3f, 0x423f, 0x3f]); // 999 999
    assert_eq!(avr.cpu.events(), 3);

    // Nothing is due twice in a cycle.
    for register in [TIFR0, TIFR1, TIFR2] {
        avr.write_data(register, 0xff);
    }
    avr.tick();
    assert!(![TIFR0, TIFR1, TIFR2].iter().any(|&r| read(&avr, r, 1)));
}

const QUESTION: Signal = Signal::Twi {
    twi: 0,
    action: TwiAction::Start { repeated: false },
};

/// In cycle 30 a START is asked for; the CALL lasts from 30 to 34 and SPI is done in 32. The two-wire bus
/// answers at once, so both interrupts wait after the CALL, and that of SPI has the lower address.
fn question_among_events() -> Avr {
    let mut avr = call_after(30);
    avr.twis[0].attached = true;
    avr.cpu.data[SREG] = 0x80;
    avr.write_data(SPCR, 0xd0);
    avr.write_data(SPDR, 0x55);
    outputs(&mut avr);
    avr.run(30);
    assert_eq!((avr.cpu.cycles, avr.cpu.pc), (30, 30));
    avr.write_data(TWCR, START);
    avr.cpu.add_event(Event::Host(1), 1); // before the question, as the newest of its cycle
    avr.cpu.add_event(Event::Host(2), 3);
    avr
}

fn check_after_question(avr: &Avr) {
    assert_eq!((avr.cpu.pc, avr.cpu.cycles), (0x22, 36));
    assert!(!read(avr, SPSR, SPIF)); // served
    assert!(read(avr, TWCR, TWINT)); // still waiting
    assert_eq!(avr.cpu.data[usize::from(TWSR)] & 0xf8, 0x08); // a START has been sent
}

#[test]
fn run_goes_on_with_the_rest_after_an_answer() {
    let mut avr = question_among_events();
    avr.run(31);
    assert_eq!(signals(&mut avr), [(34, Signal::Host(1)), (34, QUESTION)]);
    assert_eq!((avr.cpu.pc, avr.cpu.cycles), (0x80, 34));
    avr.twis[0].complete_start(&mut avr.cpu);
    avr.run(31);
    assert_eq!(signals(&mut avr), [(34, Signal::Host(2))]);
    check_after_question(&avr);
}

#[test]
fn a_host_that_ticks_itself_goes_on_with_the_rest_after_an_answer() {
    let mut avr = question_among_events();
    avr.instruction();
    assert!(avr.fire_events());
    assert_eq!(signals(&mut avr), [(34, Signal::Host(1)), (34, QUESTION)]);
    avr.twis[0].complete_start(&mut avr.cpu);
    assert!(!avr.fire_events());
    assert_eq!(signals(&mut avr), [(34, Signal::Host(2))]);
    avr.serve_interrupt();
    check_after_question(&avr);

    // The tick is over: `run` begins with the next instruction.
    avr.run(37);
    assert_eq!((avr.cpu.pc, avr.cpu.cycles), (0x23, 37));
}

/// `tick` does not wait for answers. It leaves nothing behind either, also when `run` had begun.
#[test]
fn a_tick_is_whole_even_with_a_question_in_it() {
    let mut avr = question_among_events();
    avr.instruction();
    avr.tick();
    let expected = [Signal::Host(1), QUESTION, Signal::Host(2)];
    assert_eq!(signals(&mut avr), expected.map(|signal| (34, signal)));
    assert_eq!((avr.cpu.pc, avr.cpu.cycles), (0x22, 36));

    let mut avr = question_among_events();
    avr.run(31);
    outputs(&mut avr);
    avr.twis[0].complete_start(&mut avr.cpu);
    avr.tick();
    assert_eq!(signals(&mut avr), [(34, Signal::Host(2))]);
    check_after_question(&avr);
    avr.run(37);
    assert_eq!((avr.cpu.pc, avr.cpu.cycles), (0x23, 37));
}

/// Two timers without prescaler, one of them on a pin and one with an interrupt, and a START after the other
/// from the interrupt of the two-wire bus.
const BUSY: &str = "
        jmp main
    _LOC 0x38       ; TIMER0 COMPA
        inc r22
        reti
    _LOC 0x60       ; TWI
        inc r21
        sts 0xbc, r17
        reti
    _LOC 0x80
    main:
        ldi r16, 0x08
        out 0x04, r16   ; DDRB: PB3
        ldi r16, 0x42
        sts 0xb0, r16   ; TCCR2A: toggle on compare match
        ldi r16, 6
        sts 0xb3, r16   ; OCR2A
        ldi r16, 2
        out 0x24, r16   ; TCCR0A
        sts 0x6e, r16   ; TIMSK0
        ldi r16, 99
        out 0x27, r16   ; OCR0A
        ldi r16, 1
        out 0x25, r16   ; TCCR0B
        ldi r16, 2      ; a step in 8 cycles, so that some come behind a question
        sts 0xb1, r16   ; TCCR2B
        ldi r17, 0xa5
        sts 0xbc, r17   ; TWCR
        sei
    loop:
        call sub
        inc r20
        rjmp loop
    sub:
        push r20
        pop r20
        ret
";
const END: u64 = 20_000;

type State = (u32, Vec<u8>, Vec<u16>, usize);

struct Busy {
    avr: Avr,
    said: Vec<Output>,
    /// Outputs that came in the same tick after a question.
    behind: usize,
}

impl Busy {
    fn new(program: &[u16]) -> Busy {
        let mut avr = Avr::atmega328p(program, HZ);
        avr.twis[0].attached = true;
        Busy {
            avr,
            said: Vec::new(),
            behind: 0,
        }
    }

    /// Writes down what the chip has said and answers it. False if it has said nothing.
    fn hear(&mut self) -> bool {
        let outputs = outputs(&mut self.avr);
        for output in &outputs {
            let last = self.said.last();
            if last.is_some_and(|q| q.at == output.at && matches!(q.signal, Signal::Twi { .. })) {
                self.behind += 1;
            }
            if let Signal::Twi { .. } = output.signal {
                self.avr.twis[0].complete_start(&mut self.avr.cpu);
            }
            self.said.push(*output);
        }
        !outputs.is_empty()
    }

    fn run(&mut self, cycles: u64) {
        self.avr.run(cycles);
        while self.hear() {
            self.avr.run(cycles);
        }
    }

    fn state(&self) -> State {
        let Avr { cpu, timers, .. } = &self.avr;
        let data = cpu.data[..=usize::from(cpu.ram_end())].to_vec();
        let counters = timers.iter().map(|t| t.counter(cpu)).collect();
        (cpu.pc, data, counters, cpu.events())
    }
}

/// However a run is cut into pieces, also with a question in the middle of a tick, and also when the host does
/// the ticks: the chip is in the same state whenever it is in the same cycle.
#[test]
fn a_run_in_pieces_is_the_same_run() {
    // The host does everything, instruction by instruction.
    let program = assemble(BUSY).unwrap().words;
    let mut by_hand = Busy::new(&program);
    let mut states = BTreeMap::new();
    while by_hand.avr.cpu.cycles < END {
        by_hand.avr.instruction();
        while by_hand.avr.fire_events() {
            by_hand.hear();
        }
        by_hand.avr.serve_interrupt();
        by_hand.hear();
        states.insert(by_hand.avr.cpu.cycles, by_hand.state());
    }
    let questions = by_hand.said.iter();
    let questions = questions.filter(|output| matches!(output.signal, Signal::Twi { .. }));
    assert!(questions.count() > 100);
    assert!(by_hand.behind > 10, "{}", by_hand.behind);

    let mut random = 1_u32;
    let mut lengths: [Box<dyn FnMut() -> u64>; 4] = [
        Box::new(|| END),
        Box::new(|| 1),
        Box::new(|| 7),
        Box::new(move || {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            u64::from(random >> 24)
        }),
    ];
    for (i, length) in lengths.iter_mut().enumerate() {
        let mut pieces = Busy::new(&program);
        while pieces.avr.cpu.cycles < END {
            let stop = (pieces.avr.cpu.cycles + length()).min(END);
            pieces.run(stop);
            let now = pieces.avr.cpu.cycles;
            if now > 0 {
                assert!(Some(&pieces.state()) == states.get(&now), "{i}: {now}");
            }
        }
        assert_eq!(pieces.said, by_hand.said, "{i}");
    }
}
