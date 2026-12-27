<!--
SPDX-License-Identifier: AGPL-3.0-or-later
SPDX-FileCopyrightText: 2026 EON contributors
-->

# Changelog

## Unreleased — repository scaffold

Licence, contribution and security notes, and CI.

The design of the engine, with what was measured for it, what was rejected and what is
still at risk: `docs/architecture.md`. The solver of static islands is settled there; the dynamic one is unproven.

The repository is now a workspace of crates under `crates/`. Its rules moved from the CI
file into `tools/check.sh` and `clippy.toml`, and cover every crate;
`tools/check-the-checks.sh` plants one violation of each kind and demands that it is caught.

- `eon-prova-time`: instants and lengths of time in whole picoseconds, and clocks of any
  exact frequency whose edges do not drift.
- `eon-prova-avr`: AVR microcontrollers, a port of avr8js 0.21.1. The processor with
  every peripheral that has, and an ATmega328P made of them. Unlike in avr8js, everything
  that is due after an instruction happens there and then, not one thing per instruction.
- `eon-prova-kernel`: nets with drives behind conductances, instants, chips and reacting
  parts, groups of what can influence each other, view closings, probes, serial bytes and
  the hash of the trace. It knows no chip and no part. Resistors, switches, junctions and sources join
  nets into islands, which are solved when something changes and remembered; voltages, currents and
  ampere-seconds can be read at any time, and too much current is reported.
- The parts `resistor`, `led`, `breadboard-half`, `breadboard-full`, `breadboard-mini` and
  `unsupported`, each model with a card that says where its numbers come from. Voltages,
  currents and ampere-seconds are read by the names of the project; an Uno pin over 40 mA
  and an LED over 20 mA are reported.
- The parts `pushbutton-6mm` and `pushbutton`: a switch of 0.1 ohm that the control `pressed`
  closes. No contact bounce yet.
- The part `servo`: the pulses of Arduino's Servo library turn it at 0.1 s per 60 degrees while it has 4 V;
  angle, target and power as views, and its supply load while it stands and turns.
- The part `buzzer`: a passive piezo disc of 1 kilohm with its frequency as a view; silent at a steady voltage.
- The part `rgb-led`: three junctions like those of `led` with a common anode or cathode.
- The part `slide-switch`: two contacts that break before they make (1 ms), the attribute and control `position`,
  and 0.3 A as its limit.
- The parts `potentiometer` and `slide-potentiometer`: two resistors, 1 ohm left at each end, and a control `position`
  that moves the wiper while the program runs. The Uno has a model card too, which names what the ADC simplifies.
- Limits of the parts, changeable in the project: the power of a resistor (`max_watts`, 0.25 W) and of a potentiometer's
  track (0.1 W), the current and reverse voltage of an LED, the current of a button (0.05 A), of a pin, a chip and the
  supplies of an Uno and of a breadboard strip. `limits(kind)` lists them with their defaults and sources and
  `Simulation::limit` tells the value in force. Too much power (`PartOverPower`) or current through a button
  (`PartOverCurrent`) is reported by its mean, not by its peak. Nothing breaks yet. What goes through a whole chip, a
  supply or a strip is a sum that the engine does not watch.
- Two outputs that drive against each other are reported with both pins (`OutputConflict`).
- Meters for a whole circuit, when asked for: for each wired header pin, rail and element the volts and amperes,
  charge and energy, lowest and highest, the rhythm (period, time on) and a curve, added up in simulated time at
  every change; and what all of them give and take together. What a board uses itself is named as unknown.
- Two header pins of a board on one wire each have their own current in `pin_amps`, no longer the sum of both.
- `eon-prova-engine` itself: a circuit of boards with their programs becomes a simulation.
  The first board is the Arduino Uno R3 with its serial monitor, reset button and the LED
  beside pin 13. Serial bytes go over the pins bit by bit, in both directions.
- `analogRead`: the ADC of the Uno converts the voltages of A0 to A5, sampled at the instant of the datasheet, against
  AVCC, 1.1 V or the AREF pin. A pin that nothing drives reads noise, the same in every run of a seed.
- Diagnostics for a first use of SPI, the two-wire bus or a trigger of the ADC, which are not simulated yet, and for an
  undefined instruction (`BadOpcode`).
- `eon-prova-analog`: static circuits of resistors, switches, diodes, LEDs, Zener diodes and sources, solved as a pure
  function with the same bits everywhere; checked against 60-digit arithmetic and ngspice. The kernel uses it for its islands.
- A write to UCSR0B with the receiver on no longer forgets a byte that waits to be read (D13).
- A write to UCSR0A no longer clears RXC and UDRE (D14).
- Serial receive buffer of two bytes beside the shift register, with DOR (D15).
- The data register empty interrupt is a level: serving it leaves UDRE (D16).
- UDR has a buffer in front of the shift register: bytes in a row have no gap; writes to a full or disabled transmitter are ignored (D9).
- A compare value written in a PWM mode counts after a change to CTC or normal mode (D17).
- ADC: the free running mode; a running conversion cannot be taken back, ends when the converter is switched off,
  and does not replace a result of which half has been read (D4 in part, F5, F6, F7).
- ADC: writing a one to `ADIF` clears it and a zero leaves it, so a program that polls the flag no longer reads the
  result of the conversion before.
