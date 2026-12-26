// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Same circuit, same bits: whatever the slices, budgets, readers and the order of the file
//! (docs/architecture.md, section 6).

use crate::programs::{blink, echo, ping_pong, EIGHT_N_ONE};
use crate::{library, load, unos, us, wire};
use eon_prova_engine::{
    Circuit, ControlValue, Edge, FrameMark, InputEvent, Options, PartSpec, PinRef, ProbeId,
    RunStatus, SimTime, Simulation, Span, StreamId, TraceMode, Work,
};

/// Numbers that look random: `SplitMix64`.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
    }
}

/// Long enough for the views to close once.
const END: SimTime = us(18_000);

/// Two boards that talk through a gate one way and a wire the other, with clocks that differ; one that
/// answers what is typed; one that only blinks.
fn circuit() -> Circuit {
    let mut circuit = unos(
        &[
            ("a", &ping_pong(true, EIGHT_N_ONE)),
            ("b", &ping_pong(false, EIGHT_N_ONE)),
            ("echo", &echo()),
            ("blink", &blink(90)),
        ],
        &[
            "a:1 gate:IN",
            "gate:OUT b:0",
            "b:1 a:0",
            "gate:VCC a:5V",
            "gate:GND a:GND.1",
        ],
    );
    circuit.parts[1] = circuit.parts[1].clone().with("clock_ppm", 137.0);
    circuit.parts.push(PartSpec::new("gate", "buffer"));
    circuit
}

fn options() -> Options {
    Options {
        trace: TraceMode::Hash,
        ..Options::default()
    }
}

/// What a person does.
fn inputs(simulation: &Simulation) -> Vec<InputEvent> {
    let serial = simulation.control("echo", "serial").unwrap();
    let button = simulation.control("blink", "reset").unwrap();
    let event = |at: u64, control: eon_prova_engine::Control, value| InputEvent {
        at: SimTime::from_ps(at),
        part: control.part,
        control: control.number,
        value,
    };
    vec![
        event(
            3_000_000_001,
            serial,
            ControlValue::Bytes(b"what a day".to_vec()),
        ),
        event(9_000_000_000, button, ControlValue::Number(1.0)),
        event(9_100_000_007, button, ControlValue::Number(0.0)),
        event(
            20_000_000_000,
            serial,
            ControlValue::Bytes(vec![0, 0xff, 0x55]),
        ),
    ]
}

fn whole(circuit: &Circuit) -> Simulation {
    let mut simulation = load(circuit, &options());
    for event in inputs(&simulation) {
        simulation.input_at(event).unwrap();
    }
    simulation
}

/// The hash is the same on every system. If it changes, so has what a simulation gives; the commit that
/// changes it says why.
const HASH: u64 = 0x515b_0bba_429e_8436;

#[test]
fn a_hundred_runs_have_one_hash() {
    for run in 0..100 {
        let mut simulation = whole(&circuit());
        let status = simulation.run_until(END, Work::new(u64::MAX));
        assert_eq!(status, RunStatus::Reached);
        assert_eq!(simulation.trace_hash(), HASH, "run {run}");
        assert_eq!(simulation.diagnostics(), []);
    }
}

#[test]
fn the_order_of_the_file_means_nothing() {
    let mut random = Random(1);
    for run in 0..100 {
        let mut circuit = circuit();
        random.shuffle(&mut circuit.parts);
        random.shuffle(&mut circuit.connections);
        random.shuffle(&mut circuit.programs);
        for wire in &mut circuit.connections {
            if random.below(2) == 0 {
                std::mem::swap(&mut wire.0, &mut wire.1);
            }
        }
        let mut simulation = whole(&circuit);
        simulation.run_until(END, Work::new(u64::MAX));
        assert_eq!(simulation.trace_hash(), HASH, "run {run}");
    }
}

/// Looks at everything at its own moments.
struct Reader {
    mark: FrameMark,
    probe: ProbeId,
    edges: u64,
    monitor: StreamId,
    bytes: Vec<u8>,
}

impl Reader {
    fn new(simulation: &mut Simulation, board: &str) -> Reader {
        Reader {
            mark: FrameMark(0),
            probe: simulation.probe(&PinRef::new(board, "1"), 1_000).unwrap(),
            edges: 0,
            monitor: simulation.monitor(board).unwrap(),
            bytes: Vec::new(),
        }
    }

    fn read(&mut self, simulation: &Simulation) {
        self.mark = simulation.frame(self.mark, &mut Vec::new());
        let mut edges: Vec<Edge> = Vec::new();
        self.edges = simulation.edges(self.probe, self.edges, &mut edges);
        let since = self.bytes.len() as u64;
        simulation.stream(self.monitor, since, &mut self.bytes);
    }
}

#[test]
fn slices_budgets_and_readers_change_nothing() {
    let mut whole_bytes = Vec::new();
    for run in 0..40 {
        let mut random = Random(run);
        let mut simulation = whole(&circuit());
        let boards = ["a", "echo", "b"].into_iter().take(run as usize % 4);
        let mut readers: Vec<Reader> = boards
            .map(|board| Reader::new(&mut simulation, board))
            .collect();
        let mut to = SimTime::ZERO;
        while to < END {
            // From an instant to several closings of the views.
            let slice = 10_u64.pow(random.below(8) as u32 + 4);
            to = END.min(to.after(Span::from_ps(random.next() % slice)));
            loop {
                let budget = 1 + random.next() % [50, 5_000, 1_000_000][random.below(3)];
                let status = simulation.run_until(to, Work::new(budget));
                for reader in &mut readers {
                    if random.below(20) == 0 {
                        reader.read(&simulation);
                    }
                }
                match status {
                    RunStatus::Reached => break,
                    RunStatus::Budget(at) => assert!(at <= to),
                    other => panic!("{other:?}"),
                }
            }
            if random.below(50) == 0 {
                simulation = simulation.try_clone().unwrap();
            }
        }
        assert_eq!(simulation.trace_hash(), HASH, "run {run}");
        if let Some(reader) = readers.first_mut() {
            reader.read(&simulation);
            whole_bytes.push(std::mem::take(&mut reader.bytes));
        }
    }
    assert!(whole_bytes[0].len() > 90);
    assert!(whole_bytes.windows(2).all(|b| b[0] == b[1]));
}

#[test]
fn a_recording_plays_again() {
    let mut live = load(&circuit(), &options());
    let serial = live.control("echo", "serial").unwrap();
    let button = live.control("a", "reset").unwrap();
    let mut random = Random(5);
    for i in 0..60_u8 {
        live.run_until(us(u64::from(i) * 300), Work::new(random.next() % 9_000));
        if random.below(3) == 0 {
            let value = ControlValue::Number(f64::from(i % 2));
            live.input(button, value).unwrap();
        } else {
            live.input(serial, ControlValue::Bytes(vec![i; 3])).unwrap();
        }
    }
    live.run_until(END, Work::new(u64::MAX));
    let mut again = load(&circuit(), &options());
    for event in live.recording() {
        again.input_at(event.clone()).unwrap();
    }
    again.run_until(END, Work::new(u64::MAX));
    assert_eq!(live.recording(), again.recording());
    assert_eq!(live.trace_hash(), again.trace_hash());
    assert_ne!(live.trace_hash(), HASH);
}

#[test]
fn a_board_more_does_not_change_the_others() {
    let bytes = |circuit: &Circuit| {
        let (mut simulation, _) = Simulation::new(circuit, &library(), &options()).unwrap();
        simulation.run_until(END, Work::new(u64::MAX));
        let mut times = Vec::new();
        simulation.serial(simulation.monitor("b").unwrap(), 0, &mut times);
        times
    };
    let mut more = circuit();
    let other = unos(&[("0", &blink(3)), ("z", &blink(5))], &[]);
    more.parts.extend(other.parts);
    more.programs.extend(other.programs);
    more.connections.push(wire("0:13 z:2"));
    let expected = bytes(&circuit());
    assert!(expected.len() > 90);
    assert_eq!(bytes(&more), expected);
}
