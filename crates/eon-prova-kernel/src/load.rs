// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! From a list of parts and wires to nets and groups (docs/architecture.md, sections 2.2 and 7).

use crate::group::{Baud, Chip, Group, Inside as Local, Net, Part, Pin, Scratch};
use crate::net::{Branch, Rails, MAX_VOLTS};
use crate::part::{MAX_CONTROLS, MAX_PINS};
use crate::queue::Queue;
use crate::{Behaviour, Causes, Core, Level, Limits, Sense};
use eon_prova_time::SimTime;
use std::collections::{BTreeMap, VecDeque};
use std::fmt;

/// A pin by its names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PinRef {
    pub part: String,
    pub pin: String,
}

impl PinRef {
    pub fn new(part: &str, pin: &str) -> PinRef {
        let (part, pin) = (part.into(), pin.into());
        PinRef { part, pin }
    }
}

impl fmt::Display for PinRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.part, self.pin)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PinSpec {
    pub name: String,
    pub role: PinRole,
    /// Only an `Io` pin of a chip or a behaviour reads.
    pub sense: Option<Sense>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PinRole {
    Io,
    /// [`crate::Source::High`] of the part. The first one counts; others are joined to it by the part.
    Supply,
    /// [`crate::Source::Low`] of the part. Without such a pin a part measures from the common reference.
    Ground,
    /// Holds its net at these volts above the common reference, whatever current that takes.
    Rail(f64),
    /// Joins metal and is not there otherwise: an instrument.
    Observer,
}

pub struct PartSpec {
    id: String,
    pins: Vec<PinSpec>,
    joins: Vec<Vec<u16>>,
    controls: Vec<f64>,
    inside: Inside,
}

enum Inside {
    Nothing,
    Behaviour(Box<dyn Behaviour>),
    Core(Box<dyn Core>),
}

impl PartSpec {
    /// Metal and ideal supplies: a breadboard, the headers and rails of a board. `joins` lists the pins
    /// that are one piece of metal.
    pub fn metal(id: &str, pins: Vec<PinSpec>, joins: Vec<Vec<u16>>) -> PartSpec {
        PartSpec {
            id: id.into(),
            pins,
            joins,
            controls: Vec::new(),
            inside: Inside::Nothing,
        }
    }

    pub fn behaviour(id: &str, pins: Vec<PinSpec>, behaviour: Box<dyn Behaviour>) -> PartSpec {
        PartSpec {
            inside: Inside::Behaviour(behaviour),
            ..PartSpec::metal(id, pins, Vec::new())
        }
    }

    /// Its pins are those of [`Core::pins`].
    pub fn core(id: &str, core: Box<dyn Core>) -> PartSpec {
        PartSpec {
            pins: core.pins().to_vec(),
            inside: Inside::Core(core),
            ..PartSpec::metal(id, Vec::new(), Vec::new())
        }
    }

    #[must_use]
    pub fn joined(mut self, joins: Vec<Vec<u16>>) -> PartSpec {
        self.joins = joins;
        self
    }

    /// What the controls of a behaviour are set to at the start.
    #[must_use]
    pub fn controls(mut self, values: Vec<f64>) -> PartSpec {
        self.controls = values;
        self
    }
}

/// Tells a control of the part `part` the length of a bit of serial port `uart` of the chip `core`, in
/// picoseconds and whenever the chip announces it ([`crate::CoreOutput::Baud`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaudLink {
    pub core: String,
    pub uart: u8,
    pub part: String,
    pub control: u8,
}

/// What a kernel is made of. The order of all three lists means nothing.
#[derive(Default)]
pub struct Netlist {
    pub parts: Vec<PartSpec>,
    pub wires: Vec<(PinRef, PinRef)>,
    pub bauds: Vec<BaudLink>,
}

/// Why a circuit cannot be simulated, and where. `wire` and `link` count in the lists of the [`Netlist`].
#[derive(Clone, Debug, PartialEq)]
pub enum LoadError {
    TooMany {
        what: &'static str,
        limit: usize,
        /// The part that has too many; `None`: the circuit.
        part: Option<String>,
    },
    /// Not 1 to 128 of `A-Z a-z 0-9 _ - /`.
    PartId(String),
    /// Two parts with one id.
    SamePart(String),
    /// Empty, longer than 64 bytes, or with `:`, a space or something invisible in it.
    PinName(PinRef),
    /// Two pins of a part with one name.
    SamePin(PinRef),
    /// The part joins pins that it does not have.
    Join(String),
    /// Not finite, too large, or the lower threshold above the upper one.
    Number(PinRef),
    UnknownPart {
        wire: usize,
        part: String,
    },
    UnknownPin {
        wire: usize,
        pin: PinRef,
    },
    BaudLink {
        link: usize,
    },
    /// Two supplies of different voltage on one net.
    Supplies(PinRef, PinRef),
    /// This supply or ground pin hangs on a pin that can change its voltage. That needs the solver for
    /// islands, and to ignore the current would be wrong.
    SupplyNotFixed(PinRef),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::TooMany { what, limit, part } => {
                let part = part.as_deref().unwrap_or("the circuit");
                write!(f, "{part}: more than {limit} {what}")
            }
            LoadError::PartId(id) => write!(f, "not a part id: {id:?}"),
            LoadError::SamePart(id) => write!(f, "two parts with the id {id}"),
            LoadError::PinName(pin) => write!(f, "{}: not a pin name: {:?}", pin.part, pin.pin),
            LoadError::SamePin(pin) => write!(f, "two pins {pin}"),
            LoadError::Join(part) => write!(f, "{part}: joins a pin that it does not have"),
            LoadError::Number(pin) => write!(f, "{pin}: a number that no pin can have"),
            LoadError::UnknownPart { wire, part } => write!(f, "wire {wire}: no part {part:?}"),
            LoadError::UnknownPin { wire, pin } => write!(f, "wire {wire}: no pin {pin}"),
            LoadError::BaudLink { link } => write!(f, "baud link {link}: no such chip or control"),
            LoadError::Supplies(a, b) => write!(f, "{a} and {b} hold one net at two voltages"),
            LoadError::SupplyNotFixed(pin) => write!(f, "{pin} is not supplied by a fixed voltage"),
        }
    }
}

impl std::error::Error for LoadError {}

/// Canonical numbers to names: parts by the bytes of their ids, pins in the order of the part.
#[derive(Clone, Debug, Default)]
pub(crate) struct Names(Vec<Named>);

#[derive(Clone, Debug)]
struct Named {
    id: String,
    pins: Vec<String>,
    /// The numbers of the pins, sorted by their names.
    by_name: Vec<u16>,
}

impl Named {
    fn new(part: &PartSpec) -> Named {
        let mut by_name: Vec<u16> = (0..part.pins.len() as u16).collect();
        by_name.sort_unstable_by_key(|&p| &part.pins[usize::from(p)].name);
        Named {
            id: part.id.clone(),
            pins: part.pins.iter().map(|p| p.name.clone()).collect(),
            by_name,
        }
    }
}

impl Names {
    pub fn part(&self, part: u32) -> &str {
        self.0.get(part as usize).map_or("", |p| &p.id)
    }

    /// Chips and behaviours name pins in what they report, so any number is possible here.
    pub fn pin(&self, part: u32, pin: u16) -> &str {
        let pins = self.0.get(part as usize).map(|p| &p.pins);
        pins.and_then(|p| p.get(usize::from(pin)))
            .map_or("?", |p| p)
    }

    pub fn find_part(&self, id: &str) -> Option<u32> {
        let place = self.0.binary_search_by(|p| p.id.as_str().cmp(id));
        place.ok().map(|p| p as u32)
    }

    pub fn find_pin(&self, part: u32, name: &str) -> Option<u16> {
        let part = self.0.get(part as usize)?;
        let compare = |&p: &u16| part.pins[usize::from(p)].as_str().cmp(name);
        let place = part.by_name.binary_search_by(compare).ok()?;
        part.by_name.get(place).copied()
    }
}

pub(crate) struct Loaded {
    pub names: Names,
    pub groups: Vec<Group>,
    pub cores: Vec<Box<dyn Core>>,
    /// The parts without power, with the pin that should bring it.
    pub not_powered: Vec<(u32, u16)>,
    /// How many there are, metal included.
    pub parts: usize,
}

/// Union-find. The root of a set is its least element.
struct Sets(Vec<u32>);

impl Sets {
    fn new(elements: usize) -> Sets {
        Sets((0..elements as u32).collect())
    }

    fn root(&mut self, mut x: u32) -> u32 {
        while self.0[x as usize] != x {
            let above = self.0[self.0[x as usize] as usize];
            self.0[x as usize] = above;
            x = above;
        }
        x
    }

    fn join(&mut self, a: u32, b: u32) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b) as usize] = a.min(b);
    }
}

fn check(netlist: &Netlist, limits: &Limits) -> Result<(), LoadError> {
    let too_many = |what, limit, part: Option<&PartSpec>| LoadError::TooMany {
        what,
        limit,
        part: part.map(|p| p.id.clone()),
    };
    let pins: usize = netlist.parts.iter().map(|p| p.pins.len()).sum();
    let is_core = |p: &&PartSpec| matches!(p.inside, Inside::Core(_));
    for (what, number, limit) in [
        ("parts", netlist.parts.len(), limits.parts),
        ("wires", netlist.wires.len(), limits.wires),
        ("baud links", netlist.bauds.len(), limits.parts),
        ("pins", pins, limits.pins.min(usize::from(u16::MAX))),
        (
            "chips",
            netlist.parts.iter().filter(is_core).count(),
            limits.cores,
        ),
    ] {
        if number > limit {
            return Err(too_many(what, limit, None));
        }
    }
    for part in &netlist.parts {
        let letter = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'/');
        if !(1..=128).contains(&part.id.len()) || !part.id.bytes().all(letter) {
            return Err(LoadError::PartId(part.id.clone()));
        }
        if matches!(part.inside, Inside::Behaviour(_)) {
            if part.pins.len() > MAX_PINS {
                return Err(too_many("pins", MAX_PINS, Some(part)));
            }
            if part.controls.len() > MAX_CONTROLS {
                return Err(too_many("controls", MAX_CONTROLS, Some(part)));
            }
        }
        for pin in &part.pins {
            let refuse =
                |error: fn(PinRef) -> LoadError| Err(error(PinRef::new(&part.id, &pin.name)));
            let name = pin.name.as_str();
            let bad = |c: char| c == ':' || c.is_whitespace() || c.is_control();
            if !(1..=64).contains(&name.len()) || name.contains(bad) {
                return refuse(LoadError::PinName);
            }
            // False for NaN.
            let fits = |v: f64| v.abs() <= MAX_VOLTS;
            let holds = !matches!(pin.role, PinRole::Rail(v) if !fits(v));
            let reads = pin
                .sense
                .is_none_or(|s| fits(s.fall) && fits(s.rise) && s.fall <= s.rise);
            if !(holds && reads) {
                return refuse(LoadError::Number);
            }
        }
        let mut names: Vec<&str> = part.pins.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        if let Some(same) = names.windows(2).find(|w| w[0] == w[1]) {
            return Err(LoadError::SamePin(PinRef::new(&part.id, same[0])));
        }
        if part
            .joins
            .iter()
            .flatten()
            .any(|&p| usize::from(p) >= part.pins.len())
        {
            return Err(LoadError::Join(part.id.clone()));
        }
    }
    Ok(())
}

/// The nets: which pins are one piece of metal, and which of those pieces have a fixed voltage. A pin is
/// known by its number in the whole circuit, in canonical order, and a net by its least pin.
struct Metal {
    /// The number of the first pin of each part.
    first: Vec<u32>,
    /// The net of each pin.
    net: Vec<u32>,
    fixed: BTreeMap<u32, f64>,
}

impl Metal {
    fn new(netlist: &Netlist, names: &Names) -> Result<Metal, LoadError> {
        let mut first = Vec::with_capacity(netlist.parts.len());
        let mut pins = 0;
        for part in &netlist.parts {
            first.push(pins);
            pins += part.pins.len() as u32;
        }
        let mut sets = Sets::new(pins as usize);
        for (part, &first) in netlist.parts.iter().zip(&first) {
            for join in &part.joins {
                for pair in join.windows(2) {
                    sets.join(first + u32::from(pair[0]), first + u32::from(pair[1]));
                }
            }
        }
        for (wire, (a, b)) in netlist.wires.iter().enumerate() {
            let find = |pin: &PinRef| {
                let part = names.find_part(&pin.part).ok_or_else(|| {
                    let part = pin.part.clone();
                    LoadError::UnknownPart { wire, part }
                })?;
                let number = names.find_pin(part, &pin.pin).ok_or_else(|| {
                    let pin = pin.clone();
                    LoadError::UnknownPin { wire, pin }
                })?;
                Ok(first[part as usize] + u32::from(number))
            };
            sets.join(find(a)?, find(b)?);
        }
        let net: Vec<u32> = (0..pins).map(|pin| sets.root(pin)).collect();
        let mut rails: BTreeMap<u32, (f64, PinRef)> = BTreeMap::new();
        for (part, &first) in netlist.parts.iter().zip(&first) {
            for (pin, number) in part.pins.iter().zip(first..) {
                let PinRole::Rail(volts) = pin.role else {
                    continue;
                };
                let name = PinRef::new(&part.id, &pin.name);
                let rail = rails.entry(net[number as usize]).or_insert((volts, name));
                // One reference of many boards is one net at 0 V, so equal voltages are no conflict.
                if (rail.0 - volts).abs() > 0.0 {
                    let name = PinRef::new(&part.id, &pin.name);
                    return Err(LoadError::Supplies(rail.1.clone(), name));
                }
            }
        }
        let fixed = rails
            .into_iter()
            .map(|(net, (volts, _))| (net, volts))
            .collect();
        Ok(Metal { first, net, fixed })
    }

    fn volts(&self, pin: u32) -> Option<f64> {
        self.fixed.get(&self.net[pin as usize]).copied()
    }
}

/// What `Low` and `High` are for a part, and the pin that is to blame if it has no power.
fn rails(
    part: &PartSpec,
    first: u32,
    metal: &Metal,
    driven: &[bool],
) -> Result<(Rails, Option<u16>), LoadError> {
    let find = |role: PinRole| -> Result<Option<(u16, Option<f64>)>, LoadError> {
        let Some(number) = part.pins.iter().position(|p| p.role == role) else {
            return Ok(None);
        };
        let pin = first + number as u32;
        let volts = metal.volts(pin);
        if volts.is_none() && driven[metal.net[pin as usize] as usize] {
            let name = PinRef::new(&part.id, &part.pins[number].name);
            return Err(LoadError::SupplyNotFixed(name));
        }
        Ok(Some((number as u16, volts)))
    };
    let (ground, supply) = (find(PinRole::Ground)?, find(PinRole::Supply)?);
    let volts = ground.map_or(Some(0.0), |g| g.1);
    let blame = match (ground, supply) {
        (Some((pin, None)), _) | (_, Some((pin, None))) => Some(pin),
        (_, Some((pin, Some(v)))) if v <= volts.unwrap_or(0.0) => Some(pin),
        _ => None,
    };
    let rails = Rails {
        ground: volts.unwrap_or(0.0),
        supply: supply.and_then(|s| s.1),
        powered: blame.is_none(),
    };
    Ok((rails, blame))
}

/// The groups: what can influence each other, by a net or through a part. The result gives every part a
/// number that is the same for all of its group.
fn groups(netlist: &Netlist, metal: &Metal, bauds: &[(u32, Baud)], one_group: bool) -> Vec<u32> {
    let parts = netlist.parts.len() as u32;
    let mut sets = Sets::new(parts as usize + metal.net.len());
    let mut any = None;
    for (number, part) in netlist.parts.iter().enumerate() {
        let number = number as u32;
        // Metal joins nets, and that is done.
        if matches!(part.inside, Inside::Nothing) {
            continue;
        }
        if one_group {
            sets.join(*any.get_or_insert(number), number);
        }
        for (spec, pin) in part.pins.iter().zip(metal.first[number as usize]..) {
            if spec.role != PinRole::Observer && metal.volts(pin).is_none() {
                sets.join(number, parts + metal.net[pin as usize]);
            }
        }
    }
    for (core, baud) in bauds {
        sets.join(*core, baud.part);
    }
    (0..parts).map(|part| sets.root(part)).collect()
}

/// The links with numbers of parts in the circuit; the first is the chip.
fn baud_links(netlist: &Netlist, names: &Names) -> Result<Vec<(u32, Baud)>, LoadError> {
    let find = |link: &BaudLink| {
        let core = names.find_part(&link.core)?;
        let part = names.find_part(&link.part)?;
        let is_core = matches!(netlist.parts[core as usize].inside, Inside::Core(_));
        let to = &netlist.parts[part as usize];
        let reacts = matches!(to.inside, Inside::Behaviour(_));
        let there = usize::from(link.control) < to.controls.len();
        let baud = Baud {
            core,
            uart: link.uart,
            part,
            control: link.control,
        };
        (is_core && reacts && there).then_some((core, baud))
    };
    let links = netlist.bauds.iter().enumerate();
    links
        .map(|(link, l)| find(l).ok_or(LoadError::BaudLink { link }))
        .collect()
}

pub(crate) fn load(
    mut netlist: Netlist,
    limits: &Limits,
    one_group: bool,
) -> Result<Loaded, LoadError> {
    check(&netlist, limits)?;
    netlist.parts.sort_by(|a, b| a.id.cmp(&b.id));
    if let Some(same) = netlist.parts.windows(2).find(|w| w[0].id == w[1].id) {
        return Err(LoadError::SamePart(same[0].id.clone()));
    }
    let names = Names(netlist.parts.iter().map(Named::new).collect());
    let metal = Metal::new(&netlist, &names)?;
    let mut driven = vec![false; metal.net.len()];
    for (part, &first) in netlist.parts.iter().zip(&metal.first) {
        for (pin, number) in part.pins.iter().zip(first..) {
            if pin.role == PinRole::Io && !matches!(part.inside, Inside::Nothing) {
                driven[metal.net[number as usize] as usize] = true;
            }
        }
    }
    let bauds = baud_links(&netlist, &names)?;
    let group_of = groups(&netlist, &metal, &bauds, one_group);

    // Parts come in canonical order, so the groups do too, by their least part.
    let mut building: BTreeMap<u32, Building> = BTreeMap::new();
    let mut not_powered = Vec::new();
    let mut local = vec![0; netlist.parts.len()];
    for (ix, part) in netlist.parts.into_iter().enumerate() {
        if matches!(part.inside, Inside::Nothing) {
            continue;
        }
        let first = metal.first[ix];
        let (rails, blame) = rails(&part, first, &metal, &driven)?;
        not_powered.extend(blame.map(|pin| (ix as u32, pin)));
        let group = building.entry(group_of[ix]).or_default();
        local[ix] = group.parts.len() as u32;
        group.add(ix as u32, part, first, rails, &metal);
    }
    let mut loaded = Loaded {
        names,
        groups: Vec::with_capacity(building.len()),
        cores: Vec::new(),
        not_powered,
        parts: local.len(),
    };
    for (_, group) in building {
        let bauds = bauds.iter().filter_map(|(core, baud)| {
            let core = local[*core as usize];
            // Both parts are in the same group.
            let chip = group.chips.iter().position(|c| c.part == core)?;
            (group.parts[core as usize].ix == baud.core).then(|| Baud {
                core: chip as u32,
                part: local[baud.part as usize],
                ..baud.clone()
            })
        });
        let bauds = bauds.collect();
        loaded
            .groups
            .push(group.finish(bauds, &mut loaded.cores, limits));
    }
    Ok(loaded)
}

#[derive(Default)]
struct Building {
    parts: Vec<Part>,
    pins: Vec<Pin>,
    /// Local numbers of the nets, by their number in the circuit, with their pins.
    nets: BTreeMap<u32, Vec<u32>>,
    behaviours: Vec<Box<dyn Behaviour>>,
    reacting: Vec<u32>,
    cores: Vec<Box<dyn Core>>,
    chips: Vec<Chip>,
}

impl Building {
    fn add(&mut self, ix: u32, spec: PartSpec, first: u32, rails: Rails, metal: &Metal) {
        let part = self.parts.len() as u32;
        let first_pin = self.pins.len() as u32;
        for ((pin, number), n) in spec.pins.iter().zip(first..).zip(0..) {
            let volts = metal.volts(number);
            let io = pin.role == PinRole::Io;
            if io && volts.is_none() {
                let members = self.nets.entry(metal.net[number as usize]).or_default();
                members.push(self.pins.len() as u32);
            }
            self.pins.push(Pin {
                part,
                number: n,
                // The number in the circuit, until all nets are known.
                net: (io && volts.is_none()).then_some(metal.net[number as usize]),
                drives: io,
                branch: Branch::default(),
                thresholds: pin.sense.filter(|_| io).and_then(|s| rails.thresholds(s)),
                level: Level::Low,
                seen: volts.unwrap_or(0.0),
                watched: false,
                planned: VecDeque::new(),
            });
        }
        let inside = match spec.inside {
            Inside::Behaviour(behaviour) => {
                self.behaviours.push(behaviour);
                self.reacting.push(part);
                Local::Behaviour(self.behaviours.len() as u32 - 1)
            }
            Inside::Core(mut core) => {
                let volts = rails.supply.map_or(0.0, |v| v - rails.ground);
                core.supply(SimTime::ZERO, if rails.powered { volts } else { 0.0 });
                self.chips.push(Chip {
                    part,
                    next: core.next_at(),
                    fault: None,
                });
                self.cores.push(core);
                Local::Core(self.cores.len() as u32 - 1)
            }
            Inside::Nothing => return,
        };
        self.parts.push(Part {
            ix,
            first_pin,
            pins: spec.pins.len() as u16,
            rails,
            inside,
            controls: spec.controls,
            causes: Causes::default(),
            changed: false,
            reactions: 0,
            window: 0,
            busy_pins: 0,
        });
    }

    fn finish(self, bauds: Vec<Baud>, cores: &mut Vec<Box<dyn Core>>, limits: &Limits) -> Group {
        let mut pins = self.pins;
        let mut nets = Vec::with_capacity(self.nets.len());
        let mut members: Vec<u32> = Vec::new();
        let mut floating = Vec::new();
        for (net, of_net) in self.nets.into_values().enumerate() {
            let part = |pin: u32| pins[pin as usize].part;
            let reads = |&pin: &u32| pins[pin as usize].thresholds.is_some();
            if of_net.iter().any(|&p| part(p) != part(of_net[0])) && of_net.iter().any(reads) {
                floating.push(net as u32);
            }
            for &pin in &of_net {
                pins[pin as usize].net = Some(net as u32);
            }
            let start = members.len();
            members.extend(of_net);
            nets.push(Net {
                members: start..members.len(),
                touched: false,
                floats: false,
            });
        }
        let start = cores.len();
        cores.extend(self.cores);
        let mut group = Group {
            parts: self.parts,
            pins,
            nets,
            members,
            behaviours: self.behaviours,
            reacting: self.reacting,
            cores: start..cores.len(),
            chips: self.chips,
            bauds,
            queue: Queue::default(),
            inputs: BTreeMap::new(),
            planned: 0,
            most_planned: limits.planned_changes,
            log: Vec::new(),
            last: SimTime::ZERO,
            floating,
            scratch: Scratch::default(),
        };
        group.plan_start();
        group
    }
}
