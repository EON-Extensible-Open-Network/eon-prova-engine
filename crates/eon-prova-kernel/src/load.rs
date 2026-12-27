// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! From a list of parts and wires to nets and groups (docs/architecture.md, sections 2.2 and 7).

use crate::group::{Baud, Chip, Group, Inside as Local, Net, Part, Pin, Scratch, Watch, Wired};
use crate::island::{Conductor, ElementSpec, Island};
use crate::net::{Branch, Rails, MAX_VOLTS};
use crate::part::{MAX_CONTROLS, MAX_PINS};
use crate::queue::Queue;
use crate::{Behaviour, Causes, Core, Level, Limits, Sense};
use eon_prova_analog::{Circuit, CircuitError, Element, Node};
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
    elements: Vec<ElementSpec>,
    most_amps: f64,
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
            elements: Vec::new(),
            most_amps: f64::INFINITY,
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

    pub fn id(&self) -> &str {
        &self.id
    }

    /// The names of its pins, in the order of their numbers.
    pub fn pin_names(&self) -> impl Iterator<Item = &str> {
        self.pins.iter().map(|pin| pin.name.as_str())
    }

    #[must_use]
    pub fn joined(mut self, joins: Vec<Vec<u16>>) -> PartSpec {
        self.joins = joins;
        self
    }

    /// What conducts between its pins. The elements are known by their places in this list. A behaviour can
    /// change their values with [`crate::Ctx::set_element`]; in any other part they stay what they are.
    #[must_use]
    pub fn elements(mut self, elements: Vec<ElementSpec>) -> PartSpec {
        self.elements = elements;
        self
    }

    /// The most that one of its pins stands to drive, in amperes.
    #[must_use]
    pub fn most_amps(mut self, amps: f64) -> PartSpec {
        self.most_amps = amps;
        self
    }

    /// Nothing in it but metal.
    fn is_metal(&self) -> bool {
        matches!(self.inside, Inside::Nothing) && self.elements.is_empty()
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
    /// Element `element` of the part: a number out of range, or a pin that is not there or only looks.
    Element {
        part: String,
        element: usize,
    },
    /// This element closes a loop of sources without any resistance.
    SourceLoop {
        part: String,
        element: usize,
    },
    /// This supply or ground pin hangs on something that can change its voltage. What the part takes from
    /// there is not simulated yet, and to ignore it would be wrong.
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
            LoadError::Element { part, element } => {
                write!(f, "{part}: element {element} is not possible")
            }
            LoadError::SourceLoop { part, element } => {
                write!(
                    f,
                    "{part}: element {element} closes a loop of ideal sources"
                )
            }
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
    pub metal: Metal,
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
    let elements: usize = netlist.parts.iter().map(|p| p.elements.len()).sum();
    let is_core = |p: &&PartSpec| matches!(p.inside, Inside::Core(_));
    for (what, number, limit) in [
        ("parts", netlist.parts.len(), limits.parts),
        ("wires", netlist.wires.len(), limits.wires),
        ("baud links", netlist.bauds.len(), limits.parts),
        ("pins", pins, limits.pins.min(usize::from(u16::MAX))),
        (
            "elements",
            elements,
            limits.elements.min(usize::from(u16::MAX)),
        ),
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
        for (element, spec) in part.elements.iter().enumerate() {
            let looks = |pin: u16| {
                let pin = part.pins.get(usize::from(pin));
                pin.is_none_or(|p| p.role == PinRole::Observer)
            };
            // False for NaN.
            let heat = spec.most_heat;
            let most = [spec.most_amps, spec.most_reverse]
                .into_iter()
                .chain([heat.map(|h| h.watts), heat.map(|h| h.ohms)])
                .all(|most| most.is_none_or(|most| most >= 0.0));
            if looks(spec.a) || looks(spec.b) || !most {
                let part = part.id.clone();
                return Err(LoadError::Element { part, element });
            }
        }
    }
    Ok(())
}

/// The nets: which pins are one piece of metal, and which of those pieces have a fixed voltage. A pin is
/// known by its number in the whole circuit, in canonical order, and a net by its least pin.
#[derive(Clone)]
pub(crate) struct Metal {
    /// The number of the first pin of each part.
    first: Vec<u32>,
    /// The net of each pin.
    net: Vec<u32>,
    pub fixed: BTreeMap<u32, f64>,
    /// The pins that hold the fixed nets.
    pub rails: BTreeMap<u32, Vec<u32>>,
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
        let mut pins_of: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (part, &first) in netlist.parts.iter().zip(&first) {
            for (pin, number) in part.pins.iter().zip(first..) {
                let PinRole::Rail(volts) = pin.role else {
                    continue;
                };
                pins_of
                    .entry(net[number as usize])
                    .or_default()
                    .push(number);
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
        Ok(Metal {
            first,
            net,
            fixed,
            rails: pins_of,
        })
    }

    /// The numbers of a pin and of its net in the whole circuit.
    pub fn net_of(&self, part: u32, pin: u16) -> Option<(u32, u32)> {
        let first = *self.first.get(part as usize)?;
        let end = self.first.get(part as usize + 1);
        let end = end.map_or(self.net.len(), |&e| e as usize);
        let number = first + u32::from(pin);
        let net = self.net.get(..end)?.get(number as usize)?;
        Some((number, *net))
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
        if part.is_metal() {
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
        for pin in part.elements.iter().flat_map(|e| [e.a, e.b]) {
            let number = first + u32::from(pin);
            driven[metal.net[number as usize] as usize] = true;
            // Also a second supply pin, which nothing else looks at.
            let pin = &part.pins[usize::from(pin)];
            if pin.role != PinRole::Io && metal.volts(number).is_none() {
                let name = PinRef::new(&part.id, &pin.name);
                return Err(LoadError::SupplyNotFixed(name));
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
        if part.is_metal() {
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
        metal,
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
        let group = group.finish(bauds, &mut loaded.cores, limits, &loaded.names)?;
        loaded.groups.push(group);
    }
    Ok(loaded)
}

/// A net by its number in the circuit.
#[derive(Default)]
struct Members {
    /// The pins that can drive or read it.
    pins: Vec<u32>,
    /// The part of the first pin, and whether there is another one.
    part: Option<u32>,
    many: bool,
}

#[derive(Default)]
struct Building {
    parts: Vec<Part>,
    pins: Vec<Pin>,
    nets: BTreeMap<u32, Members>,
    elements: Vec<Wired>,
    watched: Vec<Watch>,
    behaviours: Vec<Box<dyn Behaviour>>,
    reacting: Vec<u32>,
    cores: Vec<Box<dyn Core>>,
    chips: Vec<Chip>,
}

impl Building {
    fn add(&mut self, ix: u32, spec: PartSpec, first: u32, rails: Rails, metal: &Metal) {
        let part = self.parts.len() as u32;
        let first_pin = self.pins.len() as u32;
        let acts = !matches!(spec.inside, Inside::Nothing);
        let changes = matches!(spec.inside, Inside::Behaviour(_));
        let role = |role| spec.pins.iter().position(|p| p.role == role);
        let (supply_pin, ground_pin) = (role(PinRole::Supply), role(PinRole::Ground));
        for ((pin, number), n) in spec.pins.iter().zip(first..).zip(0..) {
            let volts = metal.volts(number);
            let io = pin.role == PinRole::Io;
            if io && volts.is_none() {
                let members = self.nets.entry(metal.net[number as usize]).or_default();
                members.many |= *members.part.get_or_insert(part) != part;
                if acts {
                    members.pins.push(self.pins.len() as u32);
                }
            }
            self.pins.push(Pin {
                part,
                number: n,
                // The number in the circuit, until all nets are known.
                net: (io && volts.is_none()).then_some(metal.net[number as usize]),
                drives: io && acts,
                branch: Branch::default(),
                place: 0,
                thresholds: pin.sense.filter(|_| io).and_then(|s| rails.thresholds(s)),
                level: Level::Low,
                seen: volts.unwrap_or(0.0),
                watched: false,
                planned: VecDeque::new(),
                rival: None,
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
            Inside::Nothing => Local::Nothing,
        };
        let first_element = self.elements.len() as u32;
        let elements = spec.elements.len() as u16;
        for (e, number) in spec.elements.into_iter().zip(first_element..) {
            self.watched.extend(Watch::of(number, &e));
            // The ends come with the island.
            let (a, b) = (Node::Fixed(0.0), Node::Fixed(0.0));
            let what = match e.what {
                Conductor::Resistor(ohms) => Element::Resistor { a, b, ohms },
                Conductor::Switch { ohms, closed } => Element::Switch { a, b, ohms, closed },
                Conductor::Source { volts, ohms } => Element::Source { a, b, volts, ohms },
                Conductor::Junction(model) => Element::Junction {
                    anode: a,
                    cathode: b,
                    model,
                },
            };
            self.elements.push(Wired {
                part,
                a: e.a,
                b: e.b,
                what,
                most_reverse: e.most_reverse,
                island: 0,
                number: 0,
                place: changes.then_some(0),
                planned: 0.0,
            });
        }
        self.parts.push(Part {
            ix,
            first_pin,
            pins: spec.pins.len() as u16,
            first_element,
            elements,
            most_amps: spec.most_amps,
            supply_pin: supply_pin.map(|p| p as u16),
            ground_pin: ground_pin.map(|p| p as u16),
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

    /// Joins the nets that elements connect. The numbers in an island follow the canonical order of its nets,
    /// drives and elements, so they do not depend on what else is in the group.
    fn islands(
        elements: &mut [Wired],
        parts: &[Part],
        pins: &mut [Pin],
        nets: &mut [Net],
        members: &[u32],
        limits: &Limits,
        names: &Names,
    ) -> Result<Vec<Island>, LoadError> {
        let slot =
            |e: &Wired, pin: u16| (parts[e.part as usize].first_pin + u32::from(pin)) as usize;
        let mut sets = Sets::new(nets.len());
        for e in elements.iter() {
            if let (Some(a), Some(b)) = (pins[slot(e, e.a)].net, pins[slot(e, e.b)].net) {
                sets.join(a, b);
            }
        }
        // By the least net; an element between fixed nets is an island without nets.
        let mut found: BTreeMap<(u32, usize), Vec<usize>> = BTreeMap::new();
        for (number, e) in elements.iter().enumerate() {
            let net = pins[slot(e, e.a)].net.or(pins[slot(e, e.b)].net);
            let key = net.map_or((u32::MAX, number), |net| (sets.root(net), 0));
            found.entry(key).or_default().push(number);
        }
        let mut nets_of: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for net in 0..nets.len() as u32 {
            let root = sets.root(net);
            if found.contains_key(&(root, 0)) {
                nets_of.entry(root).or_default().push(net);
            }
        }
        let mut islands = Vec::with_capacity(found.len());
        for ((root, _), inside) in found {
            let island = islands.len() as u32;
            let own = nets_of.remove(&root).unwrap_or_default();
            let mut circuit = Circuit {
                nets: own.len() as u32,
                elements: Vec::new(),
            };
            let mut drives = Vec::new();
            for (&net, n) in own.iter().zip(0..) {
                nets[net as usize].island = Some((island, n));
                for &pin in &members[nets[net as usize].members.clone()] {
                    pins[pin as usize].place = drives.len() as u32;
                    drives.push(pin);
                    circuit.elements.push(Element::Drive {
                        a: Node::Net(n),
                        volts: 0.0,
                        siemens: 0.0,
                    });
                }
            }
            let mut changing = Vec::new();
            for &number in &inside {
                let [a, b] = [elements[number].a, elements[number].b].map(|pin| {
                    let pin = &pins[slot(&elements[number], pin)];
                    let place = pin.net.and_then(|net| nets[net as usize].island);
                    place.map_or(Node::Fixed(pin.seen), |(_, n)| Node::Net(n))
                });
                let e = &mut elements[number];
                match &mut e.what {
                    Element::Resistor { a: from, b: to, .. }
                    | Element::Switch { a: from, b: to, .. }
                    | Element::Source { a: from, b: to, .. }
                    | Element::Junction {
                        anode: from,
                        cathode: to,
                        ..
                    } => (*from, *to) = (a, b),
                    Element::Drive { .. } => {}
                }
                (e.island, e.number) = (island, circuit.elements.len() as u32);
                if let Some(place) = &mut e.place {
                    *place = (drives.len() + changing.len()) as u32;
                    changing.push(e.number);
                }
                circuit.elements.push(e.what);
            }
            let limits = eon_prova_analog::Limits {
                unknowns: limits.unknowns,
                elements: usize::MAX,
            };
            circuit.check(&limits).map_err(|error| {
                let wired = |n: usize| {
                    let e = &elements[inside[n.saturating_sub(drives.len()).min(inside.len() - 1)]];
                    let part = &parts[e.part as usize];
                    let element = e.number_in(part, elements);
                    (names.part(part.ix).to_owned(), element)
                };
                match error {
                    CircuitError::SourceLoop(n) => {
                        let (part, element) = wired(n);
                        LoadError::SourceLoop { part, element }
                    }
                    CircuitError::Number(n) | CircuitError::UnknownNet(n) => {
                        let (part, element) = wired(n);
                        LoadError::Element { part, element }
                    }
                    CircuitError::TooManyUnknowns { limit }
                    | CircuitError::TooManyElements { limit } => LoadError::TooMany {
                        what: "unknowns in what its elements join",
                        limit,
                        part: Some(wired(0).0),
                    },
                }
            })?;
            islands.push(Island::new(own, drives, circuit, &changing));
        }
        Ok(islands)
    }

    fn finish(
        self,
        bauds: Vec<Baud>,
        cores: &mut Vec<Box<dyn Core>>,
        limits: &Limits,
        names: &Names,
    ) -> Result<Group, LoadError> {
        let mut pins = self.pins;
        let mut nets = Vec::with_capacity(self.nets.len());
        let mut members: Vec<u32> = Vec::new();
        let mut floating = Vec::new();
        let local: BTreeMap<u32, u32> = self.nets.keys().copied().zip(0..).collect();
        for pin in &mut pins {
            pin.net = pin.net.and_then(|net| local.get(&net).copied());
        }
        for (net, of_net) in self.nets.into_values().enumerate() {
            let reads = |&pin: &u32| pins[pin as usize].thresholds.is_some();
            if of_net.many && of_net.pins.iter().any(reads) {
                floating.push(net as u32);
            }
            let start = members.len();
            let stands = |&pin: &u32| self.parts[pins[pin as usize].part as usize].most_amps;
            let least_amps = of_net.pins.iter().map(stands).fold(f64::INFINITY, f64::min);
            members.extend(of_net.pins);
            nets.push(Net {
                island: None,
                members: start..members.len(),
                touched: false,
                floats: false,
                least_amps,
            });
        }
        let mut elements = self.elements;
        let mut islands = Building::islands(
            &mut elements,
            &self.parts,
            &mut pins,
            &mut nets,
            &members,
            limits,
            names,
        )?;
        for (number, e) in (0..).zip(&elements) {
            if e.most_reverse.is_some() {
                islands[e.island as usize].watched.push(number);
            }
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
            islands,
            watched: self.watched,
            elements,
            closed_at: SimTime::ZERO,
            failed: None,
            queue: Queue::default(),
            inputs: BTreeMap::new(),
            samples: BTreeMap::new(),
            planned: 0,
            most_planned: limits.planned_changes,
            log: Vec::new(),
            last: SimTime::ZERO,
            floating,
            meters: None,
            scratch: Scratch::default(),
        };
        group.plan_start();
        Ok(group)
    }
}
