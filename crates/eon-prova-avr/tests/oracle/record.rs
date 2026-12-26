// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Reads the files that `oracle/record.mjs` writes. The format is described in `oracle/README.md`.

pub struct Record {
    /// 1 is an `ATmega328P`, 2 the processor of an `ATmega2560`.
    pub chip: u16,
    /// Instructions per state hash, and state hashes per block.
    pub every: u32,
    pub block: u32,
    pub data_len: usize,
    pub clock_hz: u32,
    pub run_cycles: u64,
    pub stimuli: Vec<Stimulus>,
    pub devices: Vec<Device>,
    pub spi_xor: u8,
    pub spi_answers: Vec<u8>,
    pub blocks: Vec<Block>,
    pub events: Vec<Event>,
    /// The cycle at which each serial byte sent began, in the order of the `TX` events. An event is stamped
    /// after the instruction in which it ran; its `d` says how long before that the frame began.
    #[allow(dead_code, reason = "read by the test of the boards")]
    pub frames: Vec<u64>,
    pub last: Final,
}

#[derive(Clone, Copy)]
pub struct Stimulus {
    pub cycle: u64,
    pub kind: u8,
    pub a: u8,
    pub b: u8,
    pub c: u8,
    pub value: f64,
}

/// A device on the two-wire bus: registers behind a pointer.
#[derive(Clone)]
pub struct Device {
    pub address: u8,
    pub write_limit: u16,
    pub registers: Vec<u8>,
    pub pointer: u8,
}

pub struct Block {
    /// Over its state hashes.
    pub hash: u32,
    /// The last state hash in it.
    pub last: u32,
    pub cycles: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub cycle: u64,
    pub kind: u8,
    pub a: u8,
    pub b: u8,
    pub c: u8,
}

pub struct Final {
    pub instructions: u64,
    pub cycles: u64,
    pub pc: u32,
    pub hash: u32,
    pub tcnt: Vec<u16>,
    pub data: Vec<u8>,
    pub eeprom: Vec<u8>,
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn bytes(&mut self, count: usize) -> Vec<u8> {
        let (head, tail) = self.0.split_at(count);
        self.0 = tail;
        head.to_vec()
    }

    fn array<const N: usize>(&mut self) -> [u8; N] {
        let mut array = [0; N];
        array.copy_from_slice(&self.bytes(N));
        array
    }

    fn u8(&mut self) -> u8 {
        self.array::<1>()[0]
    }

    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.array())
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.array())
    }

    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.array())
    }

    /// As many as the number in front of them says.
    fn list<T>(&mut self, mut read: impl FnMut(&mut Self) -> T) -> Vec<T> {
        (0..self.u32()).map(|_| read(self)).collect()
    }

    fn section(&mut self, tag: &str) {
        assert_eq!(self.bytes(4), tag.as_bytes());
        self.u32();
    }
}

impl Record {
    pub fn read(file: &[u8]) -> Record {
        let mut r = Reader(file);
        assert_eq!(r.bytes(8), b"EONPREC\0");
        assert_eq!(r.u16(), 1, "version of the format");
        let chip = r.u16();
        let [every, block, data_len] = [(); 3].map(|()| r.u32());
        let [clock_hz, run_cycles] = [(); 2].map(|()| r.u64());
        r.bytes(32); // SHA-256 of the program
        let [timers, _variant, patches, _] = r.array();
        r.bytes(36 * usize::from(patches));

        r.section("STIM");
        let stimuli = r.list(|r| {
            let cycle = r.u64();
            let [kind, a, b, c, _, _, _, _] = r.array();
            let value = f64::from_le_bytes(r.array());
            Stimulus {
                cycle,
                kind,
                a,
                b,
                c,
                value,
            }
        });
        r.section("DEVS");
        let devices = (0..r.u8())
            .map(|_| Device {
                address: r.u8(),
                write_limit: r.u16(),
                registers: r.bytes(256),
                pointer: 0,
            })
            .collect();
        let spi_xor = r.u8();
        let spi_answers = r.list(Reader::u8);
        r.section("BLKS");
        let blocks = r.list(|r| Block {
            hash: r.u32(),
            last: r.u32(),
            cycles: r.u64(),
        });
        r.section("EVNT");
        let events = r.list(|r| {
            let cycle = r.u64();
            let [kind, a, b, c, d0, d1, d2, d3] = r.array();
            let event = Event {
                cycle,
                kind,
                a,
                b,
                c,
            };
            (event, u32::from_le_bytes([d0, d1, d2, d3]))
        });
        let sent = events.iter().filter(|(event, _)| event.kind == 2);
        let frames = sent
            .map(|&(event, late)| event.cycle - u64::from(late))
            .collect();
        let events = events.into_iter().map(|(event, _)| event).collect();
        r.section("FINL");
        let last = Final {
            instructions: r.u64(),
            cycles: r.u64(),
            pc: r.u32(),
            hash: r.u32(),
            tcnt: (0..timers).map(|_| r.u16()).collect(),
            data: r.list(Reader::u8),
            eeprom: r.list(Reader::u8),
        };
        Record {
            chip,
            every,
            block,
            data_len: data_len as usize,
            clock_hz: clock_hz as u32,
            run_cycles,
            stimuli,
            devices,
            spi_xor,
            spi_answers,
            blocks,
            events,
            frames,
            last,
        }
    }
}
