// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! From a part of the project to parts of the kernel (docs/architecture.md, sections 4.5 and 5.1).

use crate::atmega328p::{Atmega328p, EEPROM_BYTES, FLASH_BYTES};
use crate::noise::Noise;
use crate::parts::{parts, Limit, Part, What, PIN_AMPS};
use crate::{AttrValue, LoadError, Notice, PartSpec, ProgramProblem};
use eon_prova_firmware::{Image, Target};
use eon_prova_kernel::{BaudLink, Conductor, Core, ElementSpec, Netlist, PinRef, PinRole, PinSpec};
use eon_prova_time::Freq;
use std::collections::{BTreeMap, BTreeSet};

/// Adds the parts of one type to the circuit.
pub type Build = fn(&mut Builder<'_>) -> Result<(), LoadError>;

/// The part types that a circuit can use.
#[derive(Clone, Default)]
pub struct PartLibrary {
    types: BTreeMap<String, Type>,
}

/// How a type is built, and what is told of it.
#[derive(Clone, Copy)]
pub(crate) struct Type {
    pub build: Build,
    pub about: Option<&'static Part>,
}

impl PartLibrary {
    /// What comes with the engine: every type of [`crate::parts`].
    pub fn standard() -> PartLibrary {
        let mut library = PartLibrary::default();
        for part in parts() {
            library.add_part(part);
        }
        library
    }

    /// A type that is told by its description. One of the same name is replaced.
    pub fn add_part(&mut self, part: &'static Part) {
        let about = Some(part);
        let build = part.build;
        self.types.insert(part.kind.into(), Type { build, about });
    }

    /// A type without a description: its builder cannot ask for numbers or words of one. One of the same
    /// name is replaced.
    pub fn add(&mut self, kind: &str, build: Build) {
        let about = None;
        self.types.insert(kind.into(), Type { build, about });
    }

    /// The names of the types, in order.
    pub fn kinds(&self) -> impl Iterator<Item = &str> {
        self.types.keys().map(String::as_str)
    }

    pub(crate) fn get(&self, kind: &str) -> Option<Type> {
        self.types.get(kind).copied()
    }
}

/// Names of the project, and what they stand for in the kernel.
#[derive(Clone, Debug, Default)]
pub(crate) struct Names {
    /// Pins of a board that are pins of a chip on it.
    pub pins: BTreeMap<PinRef, PinRef>,
    /// Part and control.
    pub controls: BTreeMap<(String, String), (String, u8)>,
    /// Other names of pins, and the pin that each stands for.
    pub aliases: BTreeMap<PinRef, PinRef>,
    /// Pins at which an element of a part ends while others are joined to them by metal inside it.
    pub ends: BTreeSet<PinRef>,
    /// Parts whose pins are headers of a board.
    pub boards: BTreeSet<String>,
    /// Header pins of a board that are rails.
    pub rails: BTreeSet<PinRef>,
    /// Header pins of a board that are one piece with another one, and that one.
    pub same: BTreeMap<PinRef, PinRef>,
    /// Supply and ground pins of the parts on a board.
    pub supplies: BTreeSet<PinRef>,
    /// Of each part.
    pub limits: BTreeMap<String, Vec<(&'static str, f64)>>,
    /// The serial port that a monitor shows.
    pub monitors: BTreeMap<String, (String, u8)>,
}

impl Names {
    /// The pin that this name stands for.
    pub fn canonical<'a>(&'a self, pin: &'a PinRef) -> &'a PinRef {
        self.aliases.get(pin).unwrap_or(pin)
    }

    /// The pins of the parts on a board that are wired to each of its header pins, without rails and
    /// supplies. Pins that are one piece are there with the main one.
    pub fn behind(&self, wires: &[(PinRef, PinRef)]) -> BTreeMap<PinRef, BTreeSet<PinRef>> {
        let mut behind: BTreeMap<PinRef, BTreeSet<PinRef>> = BTreeMap::new();
        for (a, b) in wires {
            for (header, inner) in [(a, b), (b, a)] {
                let own = board_of(&inner.part) == header.part && inner.part != header.part;
                let signal = !self.rails.contains(header) && !self.supplies.contains(inner);
                if own && signal && self.boards.contains(&header.part) {
                    let main = self.same.get(header).unwrap_or(header);
                    let inner = inner.clone();
                    behind.entry(main.clone()).or_default().insert(inner);
                }
            }
        }
        behind
    }
}

/// The id of the part of the project that a part of the kernel belongs to.
pub(crate) fn board_of(id: &str) -> &str {
    id.split('/').next().unwrap_or(id)
}

/// Everything that has been built so far.
#[derive(Default)]
pub(crate) struct Assembly {
    pub netlist: Netlist,
    pub names: Names,
    pub notices: Vec<Notice>,
    pub cores: usize,
    /// Of the project.
    pub seed: u64,
}

/// Builds one part of the project out of parts of the kernel. A part of these with the name `""` has the id
/// of the part itself, and `mcu` of `uno` is `uno/mcu`.
pub struct Builder<'a> {
    spec: &'a PartSpec,
    /// The description of the type, if it has one.
    about: Option<&'static Part>,
    program: Option<&'a Image>,
    into: &'a mut Assembly,
    /// Which attributes the type has asked for.
    asked: Vec<&'static str>,
}

impl<'a> Builder<'a> {
    pub(crate) fn new(
        spec: &'a PartSpec,
        about: Option<&'static Part>,
        program: Option<&'a Image>,
        into: &'a mut Assembly,
    ) -> Builder<'a> {
        Builder {
            spec,
            about,
            program,
            into,
            asked: Vec::new(),
        }
    }

    pub(crate) fn finish(self) -> Result<(), LoadError> {
        if self.program.is_some() {
            return Err(self.wrong_program(ProgramProblem::NoChip));
        }
        for (name, _) in &self.spec.attrs {
            if !self.asked.contains(&name.as_str()) {
                self.into.notices.push(Notice::UnknownAttribute {
                    part: self.spec.id.clone(),
                    name: name.clone(),
                });
            }
        }
        Ok(())
    }

    pub fn id(&self) -> &str {
        &self.spec.id
    }

    /// The id of an inner part.
    pub fn inner(&self, name: &str) -> String {
        if name.is_empty() {
            self.spec.id.clone()
        } else {
            format!("{}/{name}", self.spec.id)
        }
    }

    // Attributes

    fn attr(&mut self, name: &'static str) -> Result<Option<&'a AttrValue>, LoadError> {
        self.asked.push(name);
        let mut found = self.spec.attrs.iter().filter(|(n, _)| n == name);
        let value = found.next().map(|(_, value)| value);
        if found.next().is_some() {
            return Err(self.wrong(name));
        }
        Ok(value)
    }

    fn wrong(&self, name: &str) -> LoadError {
        LoadError::Attribute {
            part: self.spec.id.clone(),
            name: name.into(),
        }
    }

    /// What the description of the type says of an attribute. A type that asks for one that it does not
    /// describe cannot be built.
    fn told(&self, name: &str) -> Result<&'static What, LoadError> {
        let part = self.about.and_then(|about| about.property(name));
        part.map(|p| &p.what).ok_or_else(|| self.wrong(name))
    }

    /// A number within the range of the description, or its default.
    pub fn number(&mut self, name: &'static str) -> Result<f64, LoadError> {
        match *self.told(name)? {
            What::Number {
                default,
                least,
                most,
                ..
            } => self.within(name, default, least, most),
            _ => Err(self.wrong(name)),
        }
    }

    fn within(
        &mut self,
        name: &'static str,
        default: f64,
        least: f64,
        most: f64,
    ) -> Result<f64, LoadError> {
        match self.attr(name)? {
            None => Ok(default),
            Some(&AttrValue::Number(n)) if (least..=most).contains(&n) => Ok(n),
            Some(_) => Err(self.wrong(name)),
        }
    }

    /// The same, or `None` for the word of the description, which is the default.
    pub fn number_or(&mut self, name: &'static str) -> Result<Option<f64>, LoadError> {
        let &What::NumberOr {
            word, least, most, ..
        } = self.told(name)?
        else {
            return Err(self.wrong(name));
        };
        match self.attr(name)? {
            None => Ok(None),
            Some(AttrValue::Text(text)) if text == word => Ok(None),
            Some(&AttrValue::Number(n)) if (least..=most).contains(&n) => Ok(Some(n)),
            Some(_) => Err(self.wrong(name)),
        }
    }

    /// What the part stands: any number above 0. [`crate::Simulation::limit`] tells it.
    pub(crate) fn limit(&mut self, limit: &Limit) -> Result<f64, LoadError> {
        let least = f64::from_bits(1);
        let value = self.within(limit.attribute, limit.default, least, f64::MAX)?;
        let own = self.into.names.limits.entry(self.spec.id.clone());
        own.or_default().push((limit.attribute, value));
        Ok(value)
    }

    /// One of the words of the description.
    pub fn choice(&mut self, name: &'static str) -> Result<&'static str, LoadError> {
        let &What::Choice(words) = self.told(name)? else {
            return Err(self.wrong(name));
        };
        let found = match self.attr(name)? {
            None => words.first(),
            Some(AttrValue::Text(text)) => words.iter().find(|w| *w == text),
            Some(AttrValue::Number(_)) => None,
        };
        found.copied().ok_or_else(|| self.wrong(name))
    }

    /// Any text, with the default of the description.
    pub fn word(&mut self, name: &'static str) -> Result<&'a str, LoadError> {
        let &What::Text(default) = self.told(name)? else {
            return Err(self.wrong(name));
        };
        self.text(name, default)
    }

    /// The pins of the description, none of which is read.
    pub(crate) fn pins(&self) -> Vec<PinSpec> {
        let names = self.about.map(|about| about.pins.names());
        let pins = names.unwrap_or_default().into_iter().map(|name| PinSpec {
            name,
            role: PinRole::Io,
            sense: None,
        });
        pins.collect()
    }

    /// Any text.
    pub fn text(
        &mut self,
        name: &'static str,
        default: &'static str,
    ) -> Result<&'a str, LoadError> {
        match self.attr(name)? {
            None => Ok(default),
            Some(AttrValue::Text(text)) => Ok(text),
            Some(AttrValue::Number(_)) => Err(self.wrong(name)),
        }
    }

    /// Says that the colour `given` is simulated as `used`.
    pub(crate) fn unknown_color(&mut self, given: &str, used: &'static str) {
        let plain = |c: char| if c.is_control() { '\u{fffd}' } else { c };
        self.into.notices.push(Notice::UnknownColor {
            part: self.spec.id.clone(),
            given: given.chars().take(64).map(plain).collect(),
            used,
        });
    }

    // Parts and wires

    pub fn add(&mut self, part: eon_prova_kernel::PartSpec) {
        self.into.netlist.parts.push(part);
    }

    pub fn add_core(&mut self, name: &str, core: Box<dyn Core>) {
        let part = eon_prova_kernel::PartSpec::core(&self.inner(name), core);
        self.into.cores += 1;
        self.add(part);
    }

    /// The part itself, as metal: `joins` lists the pins, by their number here, that are one piece.
    pub fn add_metal(&mut self, pins: Vec<String>, joins: Vec<Vec<u16>>) {
        let pins = pins.into_iter().map(|name| PinSpec {
            name,
            role: PinRole::Io,
            sense: None,
        });
        let part = eon_prova_kernel::PartSpec::metal(self.id(), pins.collect(), joins);
        self.add(part);
    }

    /// The part itself, as one element between two pins: a resistor, a junction, a switch or a source.
    /// The first pin is the anode or plus. It is element 0 of the part.
    pub fn add_element(&mut self, pins: [&str; 2], what: Conductor, most_amps: Option<f64>) {
        let element = ElementSpec::new(what, 0, 1);
        let pins = pins.map(|name| PinSpec {
            name: name.into(),
            role: PinRole::Io,
            sense: None,
        });
        let element = ElementSpec {
            most_amps,
            ..element
        };
        let part = eon_prova_kernel::PartSpec::metal(self.id(), pins.into(), Vec::new());
        self.add(part.elements(vec![element]));
    }

    /// The same for an element between the pins 0 and 1 of the description, with all that it stands.
    pub(crate) fn add_rated(&mut self, element: ElementSpec) {
        let part = eon_prova_kernel::PartSpec::metal(self.id(), self.pins(), Vec::new());
        self.add(part.elements(vec![element]));
    }

    /// Says at which pins an element ends, for a part that also joins pins by metal: the current of a
    /// board's header is found by these pins, wired or not.
    pub(crate) fn ends(&mut self, pins: [&str; 2]) {
        for pin in pins {
            let pin = PinRef::new(&self.spec.id, pin);
            self.into.names.ends.insert(pin);
        }
    }

    /// The chip with the program of this part. It reads the attributes `clock_hz`, `clock_ppm` and
    /// `max_pin_amps`.
    pub(crate) fn add_atmega328p(&mut self, name: &str) -> Result<(), LoadError> {
        let hz = self.number("clock_hz")?;
        let ppm = self.number("clock_ppm")?;
        for (attribute, value) in [("clock_hz", hz), ("clock_ppm", ppm)] {
            if value.fract() != 0.0 {
                return Err(self.wrong(attribute));
            }
        }
        let freq = Freq::hz(hz as u64).and_then(|f| f.off_by_ppm(ppm as i32));
        let freq = freq.ok_or_else(|| self.wrong("clock_ppm"))?;
        let (mut flash, mut eeprom) = (Vec::new(), &[][..]);
        if let Some(image) = self.program.take() {
            if image.target != Target::Avr {
                return Err(self.wrong_program(ProgramProblem::Target));
            }
            let ends = image.segments.iter();
            let mut ends = ends.map(|s| (s.address as usize).saturating_add(s.bytes.len()));
            eeprom = image.eeprom.as_deref().unwrap_or_default();
            if ends.any(|end| end > FLASH_BYTES) || eeprom.len() > EEPROM_BYTES {
                return Err(self.wrong_program(ProgramProblem::Size));
            }
            let mut bytes = image.flash();
            bytes.resize(bytes.len().next_multiple_of(2), 0xff);
            let words = bytes.as_chunks().0.iter();
            flash = words.map(|&word| u16::from_le_bytes(word)).collect();
        }
        let noise = Noise::new(self.into.seed, &format!("{}/adc", self.inner(name)));
        let chip = Atmega328p::new(&flash, eeprom, hz as u32, freq, noise);
        let part = eon_prova_kernel::PartSpec::core(&self.inner(name), Box::new(chip));
        self.into.cores += 1;
        let most = self.limit(&PIN_AMPS)?;
        self.add(part.most_amps(most));
        Ok(())
    }

    fn wrong_program(&self, problem: ProgramProblem) -> LoadError {
        LoadError::Program {
            part: self.spec.id.clone(),
            problem,
        }
    }

    fn pin(&self, (part, pin): (&str, &str)) -> PinRef {
        PinRef::new(&self.inner(part), pin)
    }

    /// Joins two pins, each given by the name of its part and its own.
    pub fn wire(&mut self, a: (&str, &str), b: (&str, &str)) {
        let wire = (self.pin(a), self.pin(b));
        self.into.netlist.wires.push(wire);
    }

    /// Joins a pin of the part itself to one of an inner part, and a probe of the first is one of the second.
    pub fn show(&mut self, outside: &str, part: &str, inside: &str) {
        self.into.names.boards.insert(self.spec.id.clone());
        self.wire(("", outside), (part, inside));
        let (outside, inside) = (self.pin(("", outside)), self.pin((part, inside)));
        self.into.names.pins.insert(outside, inside);
    }

    /// `other` is another name of the pin `name` of the part itself, for connections, probes and readings.
    pub(crate) fn alias(&mut self, other: &str, name: &str) {
        let (other, name) = (self.pin(("", other)), self.pin(("", name)));
        self.into.names.aliases.insert(other, name);
    }

    /// The headers `other` and `name` of the part itself are one piece of metal, which its joins say.
    pub(crate) fn same(&mut self, other: &str, name: &str) {
        let (other, name) = (self.pin(("", other)), self.pin(("", name)));
        self.into.names.same.insert(other, name);
    }

    /// These headers of the part itself are rails.
    pub(crate) fn rails(&mut self, names: impl IntoIterator<Item = String>) {
        for name in names {
            let pin = self.pin(("", &name));
            self.into.names.rails.insert(pin);
        }
    }

    /// Joins `VCC` and `GND` of an inner part to these headers of the part itself.
    pub(crate) fn power(&mut self, part: &str, supply: &str, ground: &str) {
        for (inside, header) in [("VCC", supply), ("GND", ground)] {
            self.wire((part, inside), ("", header));
            let pin = self.pin((part, inside));
            self.into.names.supplies.insert(pin);
        }
    }

    /// Tells a control how long a bit of a serial port is ([`BaudLink`]).
    pub fn link_baud(&mut self, (core, uart): (&str, u8), (part, control): (&str, u8)) {
        let (core, part) = (self.inner(core), self.inner(part));
        self.into.netlist.bauds.push(BaudLink {
            core,
            uart,
            part,
            control,
        });
    }

    /// Gives a control of an inner part a name.
    pub fn control(&mut self, name: &str, part: &str, control: u8) {
        let named = (self.spec.id.clone(), name.into());
        let inner = (self.inner(part), control);
        self.into.names.controls.insert(named, inner);
    }

    /// The bytes that an inner part gives out here are those of the serial monitor.
    pub fn monitor(&mut self, part: &str, uart: u8) {
        let inner = (self.inner(part), uart);
        self.into.names.monitors.insert(self.spec.id.clone(), inner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        parts, Circuit, FrameMark, LoadError, Options, PartLibrary, SimTime, Simulation, Work,
    };
    use std::collections::BTreeSet;

    fn load(spec: PartSpec) -> Result<Simulation, LoadError> {
        let circuit = Circuit {
            parts: vec![spec],
            ..Circuit::default()
        };
        let made = Simulation::new(&circuit, &PartLibrary::standard(), &Options::default());
        made.map(|(simulation, _)| simulation)
    }

    /// Number and kind of each view that the part `p` shows: 0 a level, 1 a number.
    fn views(simulation: &mut Simulation) -> BTreeSet<(u8, u8)> {
        simulation.run_until(SimTime::from_ps(20_000_000_000), Work::new(u64::MAX));
        let mut frame = Vec::new();
        simulation.frame(FrameMark(0), &mut frame);
        let part = simulation.part("p").map(|p| p.0.to_le_bytes());
        let mut found = BTreeSet::new();
        let mut rest = &frame[..];
        while rest.len() >= 10 {
            let length = u32::from_le_bytes([rest[6], rest[7], rest[8], rest[9]]) as usize;
            if part.is_some_and(|p| rest.starts_with(&p)) {
                found.insert((rest[4], rest[5]));
            }
            rest = &rest[10 + length..];
        }
        found
    }

    #[test]
    fn every_description_is_what_the_part_really_has_and_reads() {
        for part in parts() {
            let kind = part.kind;
            let spec = PartSpec::new("p", kind);
            let mut assembly = Assembly::default();
            let mut builder = Builder::new(&spec, Some(part), None, &mut assembly);
            assert_eq!((part.build)(&mut builder), Ok(()), "{kind}");
            let asked: BTreeSet<&str> = builder.asked.iter().copied().collect();
            let limits = part.limits().iter().map(|l| l.attribute);
            let told: BTreeSet<&str> = part
                .properties
                .iter()
                .map(|p| p.name)
                .chain(limits)
                .collect();
            assert_eq!(asked, told, "{kind}: attributes");

            let own = assembly.netlist.parts.iter().find(|p| p.id() == "p");
            let pins: Vec<String> = match own {
                Some(own) => own.pin_names().map(str::to_owned).collect(),
                None => Vec::new(),
            };
            assert_eq!(pins, part.pins.names(), "{kind}: pins");

            let mut simulation = load(spec).unwrap_or_else(|e| panic!("{kind}: {e:?}"));
            let shown = (0_u8..)
                .zip(part.views)
                .map(|(n, v)| (n, u8::from(v.unit.is_some())));
            assert_eq!(views(&mut simulation), shown.collect(), "{kind}: views");

            for property in part.properties.iter().filter(|p| p.live) {
                let control = simulation.control("p", property.name);
                assert!(control.is_some(), "{kind}: control {}", property.name);
            }
        }
    }

    #[test]
    fn every_property_takes_what_its_description_says_and_nothing_else() {
        for part in parts() {
            for property in part.properties {
                let (kind, name) = (part.kind, property.name);
                let given = |value: AttrValue| load(PartSpec::new("p", kind).with(name, value));
                let number = AttrValue::Number;
                let text = |t: &str| AttrValue::Text(t.into());
                let (good, bad) = match property.what {
                    What::Number {
                        default,
                        least,
                        most,
                        ..
                    } => (
                        vec![number(default), number(least), number(most)],
                        vec![
                            number(least - 1.0),
                            number(most * 2.0 + 1.0),
                            number(f64::NAN),
                            text("1"),
                        ],
                    ),
                    What::NumberOr {
                        word, least, most, ..
                    } => (
                        vec![text(word), number(least), number(most)],
                        vec![number(least - 1.0), number(most * 2.0), text("")],
                    ),
                    What::Choice(words) => (
                        words.iter().map(|&w| text(w)).collect(),
                        vec![text("no such word"), number(0.0)],
                    ),
                    What::Text(default) => (vec![text(default), text("x")], vec![number(1.0)]),
                };
                for value in good {
                    assert!(given(value.clone()).is_ok(), "{kind} {name} {value:?}");
                }
                for value in bad {
                    assert!(given(value.clone()).is_err(), "{kind} {name} {value:?}");
                }
            }
        }
    }
}
