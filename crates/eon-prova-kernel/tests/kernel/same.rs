// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Same circuit, same trace: whatever the slices, budgets, readers, order of the file and groups
//! (docs/architecture.md, section 6).

use crate::naive::Circuit;
use crate::toys::{self, Logic, Random, Walker};
use eon_prova_kernel::{
    BaudLink, ControlValue, FrameMark, InputError, InputEvent, Kernel, Netlist, Options, PartIx,
    PartSpec, ProbeId, RunStatus, TraceMode, Work,
};
use eon_prova_time::{Freq, SimTime, Span};

const END: SimTime = SimTime::from_ps(40_000_000_000);

fn after(span: Span) -> SimTime {
    SimTime::ZERO.after(span)
}

/// Two boards joined by a wire and by a gate, one that is alone, and a part that counts on each.
/// 40 ms, so that views close twice.
fn boards(random: &mut Random) -> Netlist {
    let mut netlist = Netlist::default();
    let mut add = |part: PartSpec, id: &str| {
        netlist.parts.push(part);
        netlist.wires.extend(toys::powered(id));
    };
    for (id, seed, ppm) in [("a", 1, 0), ("b", 2, 48), ("c", 3, -20)] {
        let freq = Freq::hz(1_000_000).unwrap().off_by_ppm(ppm).unwrap();
        add(PartSpec::core(id, Box::new(Walker::new(seed, freq))), id);
        let id = format!("count/{id}");
        add(toys::counter(&id), &id);
    }
    add(toys::gate("gate", Logic::Nand, 2, Span::from_ns(8)), "gate");
    netlist.parts.push(toys::power());
    netlist.wires.extend([
        toys::wire("a:p0", "b:p0"),
        toys::wire("a:p1", "gate:in0"),
        toys::wire("b:p1", "gate:in1"),
        toys::wire("gate:out", "b:p2"),
        toys::wire("count/a:in", "a:p0"),
        toys::wire("count/b:in", "gate:out"),
        toys::wire("count/c:in", "c:p0"),
        toys::wire("count/c:out", "c:p1"),
    ]);
    random.shuffle(&mut netlist.parts);
    random.shuffle(&mut netlist.wires);
    for wire in &mut netlist.wires {
        if random.one_in(2) {
            std::mem::swap(&mut wire.0, &mut wire.1);
        }
    }
    netlist
}

fn options(one_group: bool) -> Options {
    Options {
        trace: TraceMode::Hash,
        one_group,
        ..Options::default()
    }
}

/// Reads frames, probes and bytes at any moment, and can check that nothing is ever missed or changed.
#[derive(Default)]
struct Reader {
    mark: FrameMark,
    probes: Vec<(ProbeId, u64)>,
    edges: usize,
    bytes: Vec<u8>,
}

impl Reader {
    fn new(kernel: &mut Kernel, random: &mut Random) -> Reader {
        let mut reader = Reader::default();
        for id in ["a", "b", "c"] {
            let part = kernel.part(id).unwrap();
            let probe = kernel.probe(part, random.below(4) as u16, 100).unwrap();
            reader.probes.push((probe, 0));
        }
        reader
    }

    fn read(&mut self, kernel: &Kernel) {
        let mut frame = Vec::new();
        self.mark = kernel.frame(self.mark, &mut frame);
        for (probe, since) in &mut self.probes {
            let mut edges = Vec::new();
            *since = kernel.edges(*probe, *since, &mut edges);
            self.edges += edges.len();
        }
        let part = kernel.part("count/a").unwrap();
        kernel.serial(part, 0, self.bytes.len() as u64, &mut self.bytes);
    }
}

/// Runs in random slices with random budgets.
fn run(kernel: &mut Kernel, random: &mut Random, readers: usize, end: SimTime) {
    let mut readers: Vec<Reader> = (0..readers).map(|_| Reader::new(kernel, random)).collect();
    let mut to = SimTime::ZERO;
    let mut last = SimTime::ZERO;
    while to < end {
        let slice = [1_000, 1_000_000, 20_000_000_000][random.below(3)];
        to = end.min(to.after(Span::from_ps(random.next() % slice)));
        loop {
            let budget = [1, 100, 100_000][random.below(3)];
            let status = kernel.run_until(to, Work::new(1 + random.next() % budget));
            if let Some(reader) = readers.first_mut().filter(|_| random.one_in(100)) {
                reader.read(kernel);
            }
            match status {
                RunStatus::Reached => break,
                RunStatus::Budget(t) => assert!(t >= last && t <= to, "{t}"),
                other => panic!("{other:?}"),
            }
            if let RunStatus::Budget(t) = status {
                last = t;
            }
        }
        for reader in &mut readers {
            reader.read(kernel);
        }
    }
    let edges: Vec<usize> = readers.iter().map(|r| r.edges).collect();
    assert!(edges.iter().all(|&e| e > 0), "{edges:?}");
}

#[test]
fn slices_order_groups_and_readers_change_nothing() {
    let mut random = Random(7);
    let mut whole = Kernel::new(boards(&mut random), &options(false)).unwrap();
    assert_eq!(whole.groups(), 2);
    assert_eq!(
        whole.run_until(END, Work::new(u64::MAX)),
        RunStatus::Reached
    );
    let hash = whole.trace_hash();
    // Written down, so that another machine or a later version has to give the same.
    assert_eq!(hash, 0x3872_6d94_fc58_9d17, "{hash:#018x}");
    for i in 0..12 {
        let one_group = i % 2 == 1;
        let mut kernel = Kernel::new(boards(&mut random), &options(one_group)).unwrap();
        assert_eq!(kernel.groups(), if one_group { 1 } else { 2 });
        run(&mut kernel, &mut random, i % 4, END);
        assert_eq!(kernel.trace_hash(), hash, "run {i}");
        assert_eq!(kernel.diagnostics(), whole.diagnostics());
        let (mut a, mut b) = (Vec::new(), Vec::new());
        assert_eq!(kernel.frame(FrameMark(0), &mut a), FrameMark(2));
        whole.frame(FrameMark(0), &mut b);
        assert_eq!(a, b);
    }
}

#[test]
fn random_circuits_run_as_one_group_give_the_same_trace() {
    for seed in 0..400 {
        let circuit = Circuit::random(&mut Random(seed));
        let hash = |one_group| {
            let mut kernel = Kernel::new(circuit.netlist(), &options(one_group)).ok()?;
            let end = after(Span::from_us(5));
            assert_eq!(
                kernel.run_until(end, Work::new(u64::MAX)),
                RunStatus::Reached
            );
            Some(kernel.trace_hash())
        };
        assert_eq!(hash(false), hash(true), "seed {seed}");
    }
}

#[test]
fn a_copy_goes_on_in_the_same_way() {
    fn can_move_to_another_thread(_: &impl Send) {}
    let mut random = Random(8);
    let mut kernel = Kernel::new(boards(&mut random), &options(false)).unwrap();
    // Somewhere in the middle, with things planned and a log that is not empty.
    let status = kernel.run_until(END, Work::new(12_345));
    assert!(matches!(status, RunStatus::Budget(_)));
    let mut copy = kernel.try_clone().unwrap();
    can_move_to_another_thread(&copy);
    kernel.run_until(END, Work::new(u64::MAX));
    assert_ne!(copy.trace_hash(), kernel.trace_hash());
    copy.run_until(END, Work::new(u64::MAX));
    assert_eq!(copy.trace_hash(), kernel.trace_hash());
}

#[test]
fn a_recording_is_a_replay() {
    let mut random = Random(9);
    let mut live = Kernel::new(boards(&mut random), &options(false)).unwrap();
    let part = live.part("count/c").unwrap();
    let mut to = SimTime::ZERO;
    for i in 0..60 {
        to = to.after(Span::from_us(400));
        // Often cut in the middle, and sometimes two inputs at once.
        live.run_until(to, Work::new(random.next() % 2_000));
        let value = ControlValue::Number(f64::from(i % 2));
        let at = live.input(part, 0, value).unwrap();
        if i % 3 == 0 {
            let typed = ControlValue::Bytes(b"on".to_vec());
            assert_eq!(live.input(part, 0, typed.clone()), Ok(at));
            assert_eq!(live.input(part, 0, typed), Ok(at));
        }
    }
    live.run_until(END, Work::new(u64::MAX));
    let mut typed = Vec::new();
    assert_eq!(live.serial(part, 1, 0, &mut typed), 80);
    assert!(typed.starts_with(b"onononon"));

    let mut replay = Kernel::new(boards(&mut random), &options(true)).unwrap();
    for event in live.recording() {
        replay.input_at(event.clone()).unwrap();
    }
    run(&mut replay, &mut random, 0, END);
    assert_eq!(replay.trace_hash(), live.trace_hash());
}

#[test]
fn an_input_is_refused_when_it_cannot_be_right() {
    let mut kernel = Kernel::new(boards(&mut Random(1)), &options(false)).unwrap();
    let (counter, chip) = (kernel.part("count/a").unwrap(), kernel.part("a").unwrap());
    let one = || ControlValue::Number(1.0);
    for (part, control) in [(counter, 1), (chip, 0), (PartIx(999), 0)] {
        assert_eq!(
            kernel.input(part, control, one()),
            Err(InputError::UnknownControl)
        );
    }
    let nan = ControlValue::Number(f64::NAN);
    assert_eq!(kernel.input(counter, 0, nan), Err(InputError::Number));
    let end = after(Span::from_us(3));
    kernel.run_until(end, Work::new(u64::MAX));
    let late = InputEvent {
        at: end,
        part: counter,
        control: 0,
        value: one(),
    };
    assert_eq!(kernel.input_at(late), Err(InputError::TooLate));
    let at = kernel.input(counter, 0, one()).unwrap();
    assert_eq!(at, end.after(Span::from_ps(1)));
    assert_eq!(kernel.recording().len(), 1);
}

#[test]
fn a_frame_holds_what_has_changed_since_its_mark() {
    let mut kernel = Kernel::new(boards(&mut Random(1)), &options(false)).unwrap();
    let mut frame = Vec::new();
    assert_eq!(kernel.frame(FrameMark(0), &mut frame), FrameMark(0));
    assert_eq!(frame, []);
    kernel.run_until(after(Span::from_ms(17)), Work::new(u64::MAX));
    let mark = kernel.frame(FrameMark(0), &mut frame);
    // three counters with a number and a level each
    assert_eq!((mark, frame.len()), (FrameMark(1), 3 * (10 + 8 + 10 + 1)));
    let part = kernel.part("count/a").unwrap();
    assert_eq!(frame[..10], [part.0 as u8, 0, 0, 0, 0, 1, 8, 0, 0, 0]);
    let mut bytes = Vec::new();
    let edges = kernel.serial(part, 0, 0, &mut bytes);
    // The bytes go on after the closing.
    let shown = f64::from_le_bytes(frame[10..18].try_into().unwrap());
    assert!(shown > 0.0 && shown <= edges as f64, "{shown} {edges}");
    frame.clear();
    assert_eq!(kernel.frame(mark, &mut frame), mark);
    assert_eq!(frame, []);
}

#[test]
fn baud_links_need_a_chip_and_a_control() {
    let link = |core: &str, part: &str, control| BaudLink {
        core: core.into(),
        uart: 0,
        part: part.into(),
        control,
    };
    let load = |link| {
        let mut netlist = boards(&mut Random(1));
        netlist.bauds.push(link);
        Kernel::new(netlist, &options(false)).map(|k| k.groups())
    };
    assert_eq!(load(link("a", "count/a", 0)), Ok(2));
    // A chip that tells a part something can influence it.
    assert_eq!(load(link("a", "count/c", 0)), Ok(1));
    for wrong in [
        link("a", "count/a", 1),
        link("gate", "count/a", 0),
        link("x", "count/a", 0),
    ] {
        assert!(load(wrong).is_err());
    }
}
