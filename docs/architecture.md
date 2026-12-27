<!--
SPDX-License-Identifier: AGPL-3.0-or-later
SPDX-FileCopyrightText: 2026 EON contributors
-->

# EON Prova engine: architecture

Status: design, no product code yet. Numbers marked **[Mn]** were measured with throw-away code and are listed in the appendix with their commands.
Everything else that sounds like a number is a choice or is marked as an estimate. Component values (thresholds, resistances) are illustrative until a
model card names its datasheet page.

## 0. The design in one page
1. Time is a `u64` count of picoseconds. A clock is an exact fraction; the instant of its edge *n* is always computed from *n*, so nothing drifts.
2. Every effect takes time. A part may never answer in the same instant (at least 1 ns). So there are no delta cycles, and a combinational loop is an
   oscillator with a real frequency, not a hang.
3. Everything that happens at one instant is applied together, solved once, then seen by everybody at once. No order exists that could leak from the file
   or from insertion.
4. A pin acts on its net as a source behind a conductance. A purely digital net is the one-node case of the analog problem, solved in closed form. There is
   one electrical model, not two joined by a converter.
5. The circuit falls apart into islands at the supply rails. An island is *bare* (closed form), *static* (resistors, diodes, switches: a pure function of
   its inputs, remembered per input state) or *dynamic* (capacitors, coils, transistors: integrated with adaptive steps).
6. Instruments are not in the circuit. They read what was computed and can change nothing, bit for bit.
7. A chip with a clock runs ahead alone until the next known event and stops at its own output. Chips that can influence each other in any way, through a
   wire or through a part, run in exact order of instruction start.
8. All state is plain data. No closures, no shared pointers, no hash maps, no wall clock, no threads.
9. The emulator is a port of avr8js; its tests are ported with it and it is compared with the original instruction by instruction. A partial trial port
   agreed with it as far as it went; §4.3 says exactly how far. Known differences between avr8js and the chip are a numbered list, never a surprise.

## 1. Time and events
### 1.1 Representation
```rust
pub struct SimTime(u64);   // picoseconds since the start; ordered; MAX means "never"
pub struct Span(u64);      // a length of time in picoseconds
pub struct Freq { num: u64, den: u32 }          // num/den hertz, reduced; num ≤ 10^12, 1 ≤ den ≤ 10^6
pub struct Clock { origin: SimTime, freq: Freq } // edge 0 is at `origin`
impl Clock {
    pub fn at(&self, n: u64) -> SimTime;                    // origin + floor(n·den·10^12 / num), in u128
    pub fn edge_at_or_after(&self, t: SimTime) -> u64;      // exact inverse
    pub fn retune(&mut self, n: u64, f: Freq);              // origin = at(n); edges count from 0 again
}
```

- Range 2^64 ps = 213 days. `run_until` refuses more; a delay past the end becomes `MAX`.
- 16 MHz is exactly 62 500 ps. 11.0592 MHz and 133 MHz are not whole numbers of picoseconds: an edge is placed less than 1 ps early, and **the error does
  not accumulate** because edge *n* is computed from *n*. The u128 product stays under 2^124.
- Measured **[M1]**: the inverse was exact for 10^6 random edges at five frequencies. Adding a period as `f64` instead was 50 ns off after 18 s at 11.0592
  MHz. Cost: 2.3 ns (0.3 ns when the period is whole).
- **Prescalers.** `Clock` describes the *oscillator*. A core maps its cycles to oscillator ticks: `tick = tick0 + (cycle − cycle0)·prescale`, all integers.
  Writing `CLKPR` moves `(cycle0, tick0)` and loses nothing. avr8js does this in floating point (`cyclesDelta`); that class is ported for its tests only.
- **Tunable RC oscillators** (`OSCCAL`) do change the oscillator: `retune` rounds once, under 1 ps per write, always the same way. The real part's
  tolerance is percents, so no exactness is lost that exists.
- **PLLs** (RP2040) are a derived `Freq`, e.g. 12 MHz·133/12. A crystal's error in ppm goes into `Freq` too: 16 MHz + 23 ppm = 16 000 368 Hz.

Rejected: `f64` seconds (drifts, and equality at an instant becomes luck); `u64` ns (62.5 ns does not fit); `u64` fs (range 5.1 h); a tick at the least
common multiple of all clocks (changes meaning when a part is added, and a tuned oscillator breaks it); u128 (twice the size of every event, for range
nobody needs).

### 1.2 What an instant is
The kernel handles all things due at one time *t* as one **instant**:

```
1 gather   all events due at t, from every source
2 apply    drives, element values, control changes
3 solve    each net or island that was touched, once
4 sense    compare each reading pin with its thresholds; collect the changes per part
5 react    call each part that has something to react to once, with all of it
```

- In step 5 every part sees the same solved circuit and may only schedule things for later. So the order of the calls cannot matter. **This is why order
  does not depend on the file**, not a sort key.
- `Delay` cannot be constructed below 1 ns. Real logic takes nanoseconds (each gate model carries its datasheet's typical delay); relays milliseconds.
- **Combinational loops** therefore advance time. Three inverters in a ring oscillate at 1/(2·3·t_pd), as they do on a table. Nothing can hang; it can only
  be slow, and the work budget (§9) returns control to the host. A part that reacts more than 10^7 times per simulated second raises `FastOscillation`
  naming the nets and the frequency.
- A scheduled drive on a pin replaces the one still pending on it (inertial delay: a gate swallows pulses shorter than its delay). A part's timers are
  numbered; setting one replaces it.
- An instant at *t* runs only when no core that could influence it can still act at or before *t* (§4.2, §7).

The queue is a binary heap ordered by `(time, kind, target, tag)`. **There is no insertion counter**; two entries with equal keys are the same entry. Order
in the log and in every floating-point sum is **canonical**: parts by the bytes of their id, pins in the order the part type declares, nets by their least
pin. Reordering a file changes nothing; renaming a part may change last bits and its noise.

Rejected: VHDL/Verilog delta cycles. They need an iteration limit, a heuristic for "endless", a rule for glitches of zero width, and they model an answer
in no time, which no part gives. Rejected: sequence numbers for ties (what most event queues do): this is exactly the insertion accident.

## 2. Pins, nets, and the join of digital and analog
### 2.1 The one electrical model
```rust
/// What a pin does to its net: a source behind a conductance.
pub struct Drive { pub source: Source, pub siemens: f64 }     // siemens = 0: high impedance
pub enum Source { Low, High, Volts(f64) }   // the part's own ground pin, its own supply pin, or volts above its ground
/// When a pin reads high or low. Between the two it keeps its last level.
pub struct Sense { pub fall: f64, pub rise: f64, pub of: Of }  // Of::Supply (a fraction) or Of::Volts
pub enum Level { Low, High }
```

| Pin state | Drive (AVR at 5 V, illustrative) |
|---|---|
| output high / low | `High, 1/25 Ω` / `Low, 1/25 Ω` |
| input, input with pull-up | `siemens = 0`, `High, 1/35 kΩ` |
| open drain low / released | `Low, 1/25 Ω` / `siemens = 0` |
| DAC, function generator | `Volts(v), 1/R` |

Strong, weak and pull are just conductances; any mix of them has a voltage and a current, and a conflict yields the number a student should see: 5 V across
2·25 Ω = 100 mA. `Low`/`High` refer to the part's own supply pins, so 3.3 V and 5 V boards, a sagging battery and an unpowered chip need no new type.

- If the supply net is not fixed (a battery with inner resistance), `High` is a resistor to that net, and the supply net is part of the island.
- **Conflict or short:** solved like everything else. A current above the pin's absolute maximum raises `PinOverCurrent`. The level follows from the
  voltage; between the thresholds the last level holds.
- **Floating input:** no conducting path to any source. The level **holds** (the charge on the gate) and `FloatingInput` is raised once if the net has
  other parts on it (the button without a resistor). A seeded noise mode is a later option. An ADC reading a floating pin gets seeded noise: each conversion an independent voltage between ground and supply, all equally likely (estimated; a real pin wanders with the hum around it). A third logic
  value `X` is rejected: a CPU register cannot hold it.
- **Over-voltage:** solve without clamp diodes; only if a pin leaves the supply range by more than 0.3 V add its two clamp diodes and solve again, and
  raise `PinOverVoltage`. So the usual case pays nothing.

### 2.2 Islands
At load: wires and metal joints (breadboard rows) merge pins into **nets**. Nets held by an ideal source (a board's GND, 5 V, 3.3 V) are **fixed**.
Elements connect nets; connected groups of non-fixed nets are **islands**. Because the rails are fixed, ten LEDs on one Uno are ten islands of two
unknowns, not one of twenty.  A battery with inner resistance is not fixed and joins its loads.

| Island | Contains | Solved | Cost |
|---|---|---|---|
| bare | one net, only pins | `V = Σ Gᵢ·Vᵢ / Σ Gᵢ`, canonical order | 7 ns per edge **[M2]** |
| static | plus resistors, diodes, LEDs, switches, pots | Newton from a **fixed** start (all unknowns 0 V, 0 A, junctions 0 V), then the ladder of §3.3, then the sources ramped from 0; result kept per input state | 12 ns per edge once seen **[M2]** |
| dynamic | plus any capacitor, coil, transistor, op-amp, motor | integrated in time, starts from its last state | §3 |

**Why static islands may be remembered.** Positive resistors, independent sources and junctions whose current rises strictly with voltage have exactly one
solution. Remembering does not rely on it: every solve starts from the same guess **and finds its pivot order anew**; nothing of an earlier state (voltages,
limiter memory, pivot order) is used. So hit and miss are bit-identical. Keeping the pivot order of an earlier state changed the last bits in 401 of 3 000
networks; finding it anew, in none **[M13]**. The key is the exact bits of the driver states and element values; up to 64 entries, oldest out. Transistor or
op-amp circuits may have two stable states (a latch): they remember, so they are dynamic. Transistors in static islands are not tested.

**Reference nets.** Before each static solve the nets are grouped over everything that conducts: resistors, closed switches, sources, junctions in either
direction. Open switches do not join. A group without a fixed net (a battery and an LED without ground) gets a reference: its first net in canonical order
has 1 S to 0 V besides its 10⁻¹² S. No current of the circuit flows there; differences inside the group are exact. The groups follow the switch states, so
they belong to the solve, not to the load. Why: without it only 10⁻¹² S per net holds the whole group, less than the rounding of 1 S and more inside it,
and 118 of 1 000 battery-and-LED circuits without ground failed; with it none **[M13]**.

**Barely held nets.** After the solve, group again, leaving out junctions with a slope under 10⁻¹⁰ S and resistors over 10¹⁰ Ω. A net whose group has no
fixed or reference net is *barely held*: meters show its value marked "floating". Its last mV may be rounding. The mark also falls on some right values
(inside an underfed LED string), so it marks the number and never hides it.

**In the kernel.** The drives of the pins are the first elements of an island's circuit, then come the elements of the parts, both in canonical order, so an
answer does not depend on what else is loaded. An island with more than 1 024 numbers (inputs, nets, elements) remembers fewer than 64 states, at least 2. A
forgotten state leaves its ampere-seconds behind. A net that nothing holds shows the solver's number with the mark `Not`, while the pins on it keep their
levels. A supply or ground pin of a part on a net that is not fixed is refused at load (`SupplyNotFixed`): "`High` is a resistor to that net" (§2.1) is not
built. Over-currents of pins are looked for whenever an island is solved. On a bare net they need two outputs that differ,
and only then are they looked for, so an edge of a net with one output pays one comparison.

**What happens when something is clipped to a digital net:**

| Clipped on | Effect |
|---|---|
| oscilloscope, logic analyser, voltmeter | None. It is a probe (§5.4): not in any net's list, not in the canonical order. Bit-identical results. |
| resistor to anything | The net turns from bare to static. Voltages move as they really would. Edges stay at the same picosecond unless a threshold is really crossed. |
| capacitor | The net becomes dynamic: edges get slower, as they really do. |
| ammeter | In series: a real, small resistor. It changes the circuit, as a real one does. |

A real probe loads a net with about 1 MΩ and some pF. Prova's does not; the card says so.

### 2.3 What triggers a solve, and why fast pins stay affordable
A solve happens only when a drive or element of that island changes. A 16 MHz chip that toggles one pin touches one island. Measured on a mini-kernel of
this shape **[M2]**, at 4 million edges per second: bare net about 7.5 ns per edge beyond the emulator, LED + resistor 12 ns, the same plus an inverter
that answers 8 ns later into another pin 29 ns. LED brightness and ammeter averages come from the time spent in each remembered state, so the display never
needs a solve.

**Dynamic islands are lazy and causal.** Between changes nobody needs their voltages except thresholds, the ADC and probes.

1. The island holds a committed state and one **pending step**, computed as if inputs stay constant.
2. A driver changes inside the pending step: throw it away, step again to end exactly there, commit.
3. If any pin on the island senses it, the pending step's first threshold crossing (or its end) is an event in the queue. If nothing does, there are no
   events at all until somebody asks.
4. Reading a voltage interpolates linearly inside the step. **Reading never ends or shapes a step**, and the step controller never learns when the next
   change comes. Hence the committed states are a function of the input history alone. Measured **[M3]**: 0, 1, 3 and 50 random readings per half period of
   a PWM into RC + diode gave the same hash of all committed states over 2 s.
5. After each change the first step is 1 ns (a real edge is slower than that), which finds the voltages just after the jump. A digital input on a dynamic
   island sees a direct edge at most 1 ns late.

The relation to MCU cycles: none is needed. Steps are as long as the waveform allows, cut at drive changes. PWM of 31.4 kHz into RC costs 137 ns per edge,
0.9 % of one core; 490 Hz costs 2.2 µs per edge, 0.2 % **[M3]**. A capacitor on an 8 MHz SPI clock costs about 2 s per simulated second (16 M edges × 137
ns): slower than real time, **never silently approximated**; the frame carries "0.4× real time" and which island costs the most.

### 2.4 What is right in which version
| | v0.0.0 | Analog alpha | Wokwi, by its own documentation |
|---|---|---|---|
| Levels, pull-ups, open drain, conflicts, floating | yes, with currents | | "digital simulator with basic analog support" |
| Resistor, LED current and brightness, pot and sensor dividers, button | yes (static islands) | | resistors do not work together with a pot or an NTC |
| RC, coils, transistors, op-amps, 555, motors with load | no: refused at load with a message, never faked | yes | |
| Instruments | meters | scope, generator | |
| Two boards in one circuit | yes: pins, UART, I²C with slave mode | | only the first board runs (two ESP32 in its editor extension) |

Not planned: transmission lines, coupling between wires, breadboard capacitance, self-heating.

## 3. The solver
### 3.1 Formulation
Modified nodal analysis per island: unknowns are the non-fixed node voltages, plus one branch current per coil, ideal source, op-amp output, closed switch
or resistor under 1 Ω. Storage elements store **charge** `q = C·v` or **flux** `φ = L·i`, not voltages, so charge is conserved for nonlinear capacitors.
`Element` is an enum (Resistor, Switch, Diode, Capacitor, Inductor, Source, Bjt, Mosfet, OpAmp, MotorWinding), not a trait: the set is ours, it must be
`Clone`, and a third party gets variable resistors and drives, not raw matrix access.

**Small resistances and junctions.** The branch of a closed switch or a resistor under 1 Ω is `v_a − v_b − R·i = 0`. A resistance of 0, also one that a pot
at its end stop yields, is 1 mΩ; no element divides by less. Every junction (diode, LED, Zener) has a series resistance, with a net of its own between;
without it 51 of 1 000 networks with extreme values failed **[M13]**.

**Load errors** (`Circuit::check` in `eon-prova-analog`): a model card without a series resistance, or with one under 1 µΩ; a value that is not finite; a resistance that is still not
positive; `Is` or `n` not positive; a value outside the range tried: resistance 1 mΩ to 10¹² Ω (a series resistance from 1 µΩ), sources up to 1 MV, `Is`
10⁻⁴⁰ to 10⁻³ A, `n` 0.5 to 10.

### 3.2 Integration: two-stage SDIRK (Alexander), order 2, L-stable
**The dynamic part is unproven.** In throw-away code all 51 realistic runs finished; 20 of the 21 that differ from ngspice have an explained cause and 1 has
not; the larger populations have not been run, and the junction models there had no series resistance. Nothing may be built on it before that experiment is
finished.

`γ = 1 − 1/√2`, stages at `γh` and `h`; each stage has the form of one backward Euler step, `(q(x) − q_base)/(γh) = i(x)`, with the same matrix for both
stages.

| Method | Why not |
|---|---|
| Trapezoidal (SPICE default) | Rings after a switch opens on a coil; needs damping tricks exactly where our users are (PWM, relays). |
| Gear/BDF2 | Needs history; every PWM edge throws the history away and restarts at order 1. |
| TR-BDF2 | Good, but its first stage needs the currents just after the jump, a second kind of solve with capacitors turned into sources. |
| Matrix exponential | Exact for linear islands and tempting for PWM + RC; a second solver to keep equal to the first. Possible later behind the same interface. |

One-step methods also make the pending step cheap to discard: the state at its start is all there is.

**Error control.** The embedded first-order formula (weight `2 − 5√2/4`) gives an estimate per storage element. Accept when it is under `100 µV + 10⁻⁴·|v|`
(coils: `1 µA + 10⁻⁴·|i|`); new step × `clamp(0.9/√r, 0.1, 5)`. Smallest step 1 ns, largest 1 s. Measured against the exact answer **[M3]**: tolerance 10⁻⁴
gave a worst error of 50 µV at 36 steps per edge (490 Hz, τ = 1 ms), 10⁻³ gave 447 µV at 13.5 steps. One step of a 10-bit ADC at 5 V is 4.9 mV.

### 3.3 Newton and convergence
1. Newton with the junction limiter of SPICE (no junction lies between two fixed nets, because of the net inside it). "Limited" is what the limiter decided, never a comparison of
   recomputed voltages. Converged when all three hold: nothing was limited; the last move was under `1 µV + 10⁻⁶·|v|` (branch currents `1 nA + 10⁻⁶·|i|`);
   and in every row `r`, with residual `f`, Jacobian `J` and unknowns `x`:
   `|f_r| ≤ base + 10⁻⁶·T_r + 4·2⁻⁵³·( Σ_c |J_rc·x_c| + |Σ_c J_rc|·V_fix )`
   `base` is 1 pA for a net's row and 1 µV for a branch's; `T_r` is the largest term of the row; `V_fix` is the largest magnitude of a fixed net, and the
   product with it is only in the rows of nets. The last part is the rounding of the row itself (the factor 4 was chosen, not tuned): without it 25 of 3 000
   networks failed **[M13]**. At most 50 iterations; at the 50th the last move is not asked for when every row is within the rounding part alone.
2. Dynamic: halve the step, down to 1 ns. Static: first the ladder, a conductance to 0 V on every net, 10⁻³ S down to 10⁻¹² S by decades, each rung from
   the last one. Then the ramp: sources from 0, first step 0.1, × 1.5 after success, × 0.25 after failure, stop under 10⁻⁶ or after 400 steps. Then item 3.
   A solve also gives up after 2·10⁹ operations, or when the elimination needs more than 2²⁴ (a dense circuit of 360 unknowns).
3. Still nothing: the island is failed, `SolverFailed` names its parts, the simulation **stops**. It never shows the last iterate as a result.

For static islands, items 1 and 2 with §2.2 and §3.1 were checked on 49 200 networks against 60-digit arithmetic: no failure, and no net that is firmly
held was off by more than 1 mV + 0.1 % **[M13]**.

- **Floating nodes and singular matrices:** every net has 10⁻¹² S to 0 V (5 pA at 5 V). Whether a net *floats* is decided by the graph, not by the number
  that comes out: reference nets and barely held nets, §2.2.
- **Switches:** two-valued resistors, 10 mΩ closed (attribute), open = absent. No topology change. A switch changes at an event, so it is a breakpoint like
  any drive.
- **Ideal sources:** to ground they make fixed nets and vanish; elsewhere they cost a branch current. Two different ideal sources on one net is a load
  error (`SupplyShort`), and so is a loop of ideal floating sources. An element with both ends on one net is left out of the
  equations: a source of 10⁸ A in a loop on one net drowned everything else on it.

### 3.4 Matrices
One path for all sizes: order the pivots (Markowitz count, threshold 10⁻³) and **record the elimination as a list of operations** on a flat array; each
factorisation replays it. A static island finds the order anew at every solve (§2.2), a dynamic one at load on nominal values. Replay measured **[M4]**
against dense LU with row pivoting:

| unknowns | 2 | 4 | 8 | 16 | 32 | 50 | 100 | 200 |
|---|---|---|---|---|---|---|---|---|
| dense, ns | 14 | 44 | 143 | 444 | 1 660 | 4 615 | 24 675 | 200 595 |
| recorded, ns | 12 | 29 | 75 | 179 | 514 | 974 | 3 295 | 15 395 |

It wins at every size, and the answers agree to 3·10⁻¹⁴. A pivot below 10⁻³ of its column forces a new order: in a static island for that solve only, in a
dynamic one from then on. The search for the order works on sparse rows (900 unknowns in a grid: well under a second in a test build): the dense search of the trial grows with n³ and took 0.24 s at 540
unknowns and up to 45 s at 839. The largest island tried had 922 unknowns; the limit is in §10. Rejected: a dense path for small islands (a second path to
test, and slower); `faer` 0.24 (MIT, good, a large tree for islands of ten); KLU (LGPL and C).

### 3.5 The same bits on every machine
IEEE 754 fixes the result of `+ − × ÷ √` exactly, and WebAssembly adds nondeterminism only in the bits of NaN. The rest is not fixed: Rust documents the
precision of `exp`, `sin`, `ln` as non-deterministic across platforms and versions.

| Operation | Rule |
|---|---|
| `+ − * / sqrt`, `abs`, `floor`, compare | allowed |
| `exp ln sin cos tan pow tanh` | only through the `libm` crate (plain Rust arithmetic). `f64::exp` and friends are banned by lint. |
| `mul_add` | banned. Rust does not fuse `a*b+c` on its own. |
| SIMD reductions, parallel sums | not used; sums run in canonical order |
| NaN, infinity | never stored: a non-finite result is a solver failure |

Measured **[M5]**: over 10^6 arguments, Windows' `exp` differed from `libm`'s in 95 409 cases, `sin` in 15 660, `ln` in 41 519. With `libm`, native x86-64
and WebAssembly gave the same hash for all 3·10^6 values and for a PWM + RC + diode island run. ARM64 is **unconfirmed** (no machine here); CI has to show
it.

**Promise:** same engine version, project, firmware, and recorded inputs → same trace, bit for bit, on x86-64, ARM64 and WASM. **Not promised:** the same
bits from two engine versions; anything involving a core outside the process (§4.6).

## 4. Chips and boards
### 4.1 The trait
A `Core` is a **chip with one time front**, not a CPU: an ATmega328P with its timers, or an RP2040 with two CPUs, DMA and PIO, whose inner interleaving is
its own business.

```rust
pub trait Core {
    fn pins(&self) -> &[CorePin];                    // name, sense, absolute maximum
    /// Start of the next thing this chip does. MAX: only an input can wake it.
    fn next_at(&self) -> SimTime;
    /// Does, in order, everything that starts at or before `limit`. Returns right after an action with output.
    fn run(&mut self, limit: SimTime, work: &mut Work, out: &mut Vec<CoreOutput>) -> Stop;
    /// These pins have this level from `at` on. Only called when next_at() > at.
    fn input(&mut self, at: SimTime, pins: &[(PinIx, Level)]);
    fn sampled(&mut self, at: SimTime, ticket: u16, volts: Option<f64>);   // above its ground; None: the net floats
    fn supply(&mut self, at: SimTime, volts: f64);
    fn reset(&mut self, at: SimTime, kind: Reset);
    fn boxed_clone(&self) -> Option<Box<dyn Core>>;  // None: this core cannot be copied
    fn store(&self, name: &str) -> Option<&[u8]> { None }   // memory that survives a run, §5.5
}
pub enum CoreOutput {
    Drive  { at: SimTime, pin: PinIx, drive: Drive },
    Sample { at: SimTime, pin: PinIx, ticket: u16 }, // read the voltage at `at`, answer through sampled()
    Baud   { uart: u8, bit: Span },                  // for a serial monitor set to "auto", nothing else
    Note(Diagnostic),
}
pub enum Stop { Limit, Output, Budget, Breakpoint, Fault(CoreFault) }
```

Users: AVR (slice 1), RP2040, Cortex-M, the external process. `Box<dyn Core>` costs almost nothing: 4.6× against 4.9× real time for an enum, two boards,
one call per instruction **[M6]**. Later additions are methods with a default body (`quiet` in §4.4, `debug` and `set_stops` in §4.7), so a core written in
slice 1 compiles unchanged and stays correct.

### 4.2 Who owns time, and how far a chip runs ahead
The kernel owns time. A core owns its cycle count and its `Clock`.

**Rule of visibility.** An action is atomic at its start. It sees every net change *before* its start, never one at the same instant, and its outputs are
stamped at or after its start. (A real AVR input goes through a synchroniser, so "strictly before" is also the physical rule.)

Everything that can influence each other is one **group** (§7), with its own event queue. Groups cannot affect one another, so they run one after the other
between two view closings (60 per simulated second, §9):

```
for each closing time tk up to `end`:
    for each group:
        loop:  c     = core of the group with the least next_at (ties: canonical; the result does not depend on it)
               stop  = min(queue.next, tk, end)
               if      next_at(c) ≤ stop:            c.run(min(stop, least next_at of the group's other cores)); queue its outputs
               else if queue.next ≤ min(tk, end):    run the instant at queue.next
               else    next group
    if tk ≤ end: close the views at tk
```

- **One core in its group:** the limit is the next queued event. Everything that could change an input is in the queue, or is an answer to the core's own
  output, and the core stops there. No lookahead is guessed, no input change can be missed. Stopping at every edge cost 1–14 % in the trial, at up to 4
  million edges per simulated second **[M7]**.
- **Several cores:** exact order of instruction starts. Cost in §7.
- A long instruction or a serial bit may produce output later than the limit; it is queued with its stamp.
- **Sleep:** `next_at` becomes the next timer, serial or watchdog event that can wake the chip, or `MAX`. Idle time costs nothing. Skipping busy loops such
  as `delay()` is rejected: the emulator is fast enough and recognising loops is a source of wrong results.

Rejected: a fixed quantum for all chips (the usual co-simulation; an answer arrives up to one quantum late, so results depend on its length); each chip
calling the kernel for every pin access (the same as a limit, but slower and re-entrant).

### 4.3 The AVR port: what is kept, what is wrapped
`eon-prova-avr` is a port of wokwi/avr8js 0.21.1 (MIT). It counts cycles and knows neither time nor nets.

**Kept, so that its 264 tests can be ported nearly line for line** (plus 83 of its assembler, ported as a test tool):

| avr8js | Here | Semantics that must survive |
|---|---|---|
| `CPU` with public `data`, `pc`, `cycles`, `SP`, `SREG` | the same fields and accessors; tests write them (`cpu.cycles += …`) | `data` holds registers, I/O and RAM in one array |
| `writeHooks[addr] = fn(value, old, addr, mask) → bool` | a table address → `HookId` (u8), a `match` in one function | `true` means "do not store the raw value"; `mask` carries SBI/CBI; the hook of the last constructor wins |
| `readHooks` | the same, only for addresses ≥ 32 | reading TCNT brings the timer up to date |
| `addClockEvent(callback, cycles)` | `add_event(Event, cycles)` with an `enum Event` instead of a closure | at least 1 cycle ahead; sorted by due cycle; **equal cycles: the timers first, by their number, then the others, newest first** (avr8js: newest first; see below); `clear` removes the first match |
| `tick()` after each instruction | the same, but for D12 | after the instruction and before the interrupt check, **every event that is due**, in the order of the queue; a watchdog reset among them does not lose the others. An event can add another only for a later cycle, so a tick fires at most what the queue held. It pauses at a two-wire question and does the rest after the answer, before the interrupt |
| `AVRIOPort` listeners `(value, old)` | the port appends to a change list; tests read the list | called on a change of value **or** DDR; PORT bits of inputs included (pull-ups) |
| `setPin`, `updatePinRegister`, pin-change logic | the same | PINx = outside level on inputs, own value on outputs; INTn and PCINT on the change of that value |
| timers: one event per timer tick, `timerOverridePin` | an event only at the next step that can be seen; the steps between are caught up | OCR buffering, TOV rules, all modes (`tests/lazy_timers.rs` compares with a chip that makes every step) |
| `onByteTransmit`, `eventHandler.start()`, `onADCRead` | an `Action` queue (`Tx(u8)`, `TwiStart{…}`, `AdcRead{…}`), answered with `complete_*` as before | same call order |

A callback that captures the CPU cannot be cloned or compared, and safe Rust does not allow it. That is the only structural change, and it is the one that
gives `Clone` for free.

Speed decisions: flash is decoded once into an op table (300–337 Mcycles/s against 154–177 with the original's chain of tests **[M7]**; writes to flash
re-decode the word). `data` is `[u8; 65536]` indexed by `u16`, which needs no bounds check and no `unsafe`; a store beyond RAM is dropped and reported.

**What a trial port had shown before the port was written, and what it had not [M8].** (The port's own tests are in §11.) A throw-away port of the CPU, ports B, C, D, timers 0, 1, 2 and the USART *transmitter* ran
beside unmodified avr8js 0.21.1. Compared: a 32-bit FNV-1a hash over `data[0..0x900]` (registers, all I/O registers, 2 KB of RAM), `pc` and `cycles`. All
of these were equal:

| Program | Instructions | Compared after | What it exercises |
|---|---|---|---|
| `arduino.asm`, hand-written in the shape of a sketch | 2 000 000 (0.16 s simulated) | every instruction | 141 code words; timer 0 overflow interrupt 159 times, USART "data empty" interrupt 10 times; 10 bytes sent; 2 pin changes |
| `pwm.asm`, three timers in PWM modes, TCNT1 read in a loop | 2 000 000 (0.21 s simulated) | every instruction | 33 code words; 40 694 pin changes; no interrupt |
| ten random programs | 200 000 each | every 50 instructions | about 15 850 code words each; port, timer and USART registers written at random; 153 combinations of timer mode and prescaler; no interrupt |

- **Instructions never executed:** CALL, ICALL, IJMP, LPM (all three forms), SBIC, SLEEP, WDR; not in the trial at all: EICALL, EIJMP, ELPM, SPM, and the
  22-bit program counter. The other 79 of the 88 decoded forms ran, RCALL and RET only in `arduino.asm`.
- **Peripherals not in the trial, so nothing is known:** SPI, TWI, ADC, EEPROM, watchdog, clock prescaler, USART receiver, external and pin-change
  interrupts, input capture, ATtiny timer and USI. External timer clocks and forced compare were excluded.
- **In the trial but not compared:** pins driven from outside; every interrupt but the two above; nested interrupts; 9-bit USART; state outside `data`
  (buffered compare values, event queue), seen only through its later effects; serial bytes; the stamps of pin changes (levels are seen through PINx).
- No program built by avr-gcc was run, and none of avr8js' own tests has been ported yet.

So it shows that replacing closures by enums and the linked list by a sorted array can keep avr8js' order of events in the covered part. It does not
validate the port. Slice 1 does that, or finds out.

**Wrapped around it**, in the adapter that implements `Core`: the `Clock` and cycle map; `Drive` per pin from DDR/PORT/override/open drain; and the **wire
engines** for UART, SPI and I²C, which turn byte actions into pin changes and back. A pin change made by an instruction is stamped with the value of
`cycles` at the moment the hook runs, as the original's listeners would see it. The wire engines have their own queue: extra entries in the ported
one would have shifted its one-event-per-instruction timing. Since D12 is fixed they would not, so this may be simplified. Their actions carry exact due
times and obey the rule of visibility.

**Known differences from the chip**, found while reading and running the original. Each becomes a fix *after* the port is equal, one commit each, with a
test from the datasheet. **Fixed: D6, D9, D12 to D17. Open: D1 to D3, D5, D7, D10, D11, and D4 but for the free running ADC. D8: see there.**

| | avr8js | Consequence |
|---|---|---|
| D1 | `SLEEP` does nothing; the instruction after `SEI` is not protected | low-power sketches; both must land together |
| D2 | watchdog reset restores SP and PC only; I/O registers keep their values | sketches that restart themselves |
| D3 | I²C and SPI have master mode only | two boards cannot talk; needed for §7 |
| D4 | no input capture, no ADC auto trigger, no analog comparator | some libraries. The free running mode of the ADC is **done**, as `oracle/patches/D18-*` does in avr8js; its other triggers start nothing and are told (`AdcNotSimulated`) |
| D5 | `FMULSU` sets Z inverted (`0xffff & R ? 2 : 0`) | rare, wrong |
| D6 | a timer clocked from T0/T1 whose own output drives that pin recursed until the stack overflowed | **fixed** in the port: the edges wait in a bounded queue (`ClockEdge` in `gpio.rs`); `self_clock` in `tests/fuzz` runs it |
| D7 | interrupt entry costs 2 cycles, the datasheet says at least 4 | timing |
| D8 | the ADC reads at the start of a conversion, the chip samples 1.5 ADC clocks later (13.5 for the first) | ripple is sampled at the wrong phase. **Fixed** for boards: the chip asks for the voltage at `Adc::sample_at` and answers then. `channel_values`, which only the tests of the crate use, are still read as avr8js does |
| D9 | UDR has no buffer: "empty" comes when the byte is out; every write is sent, also with TXEN off | **fixed**, as `oracle/patches/D09-*` does in avr8js; a buffer in front of the shift register, writes while UDRE is clear and with TXEN off ignored, pending bytes finished (DS 19.6, 19.10.1) |
| D10 | a timer edge is stamped with the end of the instruction | up to 3 cycles of jitter at prescaler 1 |
| D11 | an output that is shorted still reads its own value | conflicts invisible to the sketch |
| D12 | `tick()` fires at most one due event per instruction, so the steps of several fast timers delay each other and everything else | **fixed**, as `oracle/patches/D12-*` does in avr8js. when it was the only patch, 16 of the 25 sketches ran differently and pin changes moved by up to 15 cycles |
| D13 | a write to UCSRB with the receiver on forgot the byte that waits | **fixed**, as `oracle/patches/D13-*` does in avr8js; only reading UDR or switching the receiver off does (DS 19.10.2, 19.10.3) |
| D14 | a write to UCSRA cleared RXC and UDRE | **fixed**, as `oracle/patches/D14-*` does in avr8js; it changes TXC (cleared by a one), U2X and MPCM only (DS 19.10.2) |
| D15 | one received byte is kept and the next overwrites it; DOR is never set | **fixed**, as `oracle/patches/D15-*` does in avr8js; a buffer of two and the shift register, DOR, FE and UPE go with their bytes (DS 19.7.4, 19.10) |
| D16 | serving the data register empty interrupt clears UDRE | **fixed**, as `oracle/patches/D16-*` does in avr8js; the interrupt comes while UDRE and UDRIE are set (DS 19.6.3) |
| D17 | a compare value written in a PWM mode was never used after a change to CTC or normal mode | **fixed**, as `oracle/patches/D17-*` does in avr8js (DS 14.5) |

**Found later by a review against the data sheets, and open.** avr8js does the same wherever this was looked up (all of F1 to F23; later ones where found).
Each has an ignored test in `crates/eon-prova-avr/tests/review.rs` that fails on purpose (F18 to F22 and F24 are fixed, as D9 and D13 to D17; F5 to F7 as `oracle/patches/D18-*` and F65 as `D19-*` do in avr8js).

| | What happens | Ignored test |
|---|---|---|
| F1 | the pending EEPROM ready interrupt comes during a write | `the_eeprom_interrupt_waits_for_the_end_of_a_write` |
| F2 | setting `EERIE` during a write clears `EEPE` | `a_write_to_eecr_does_not_end_the_eeprom_write` |
| F3 | `EEMPE` and `EEPE` in one write program the byte | `both_eeprom_write_bits_at_once_write_nothing` |
| F4 | EEPROM write time follows the CPU clock | `an_eeprom_write_takes_as_long_at_8_mhz` |
| F5 | writing `ADSC` = 0 clears a running conversion | `a_conversion_cannot_be_taken_back` |
| F6 | `ADEN` = 0 does not end a conversion | `switching_the_adc_off_ends_the_conversion` |
| F7 | `ADCL`/`ADCH` are not locked between reads | `reading_adcl_holds_the_result_until_adch_is_read` |
| F8 | read-only bits take a write | `read_only_bits_keep_their_values` |
| F9 | `PRR` does nothing | `the_power_reduction_register_stops_a_timer` |
| F10 | `MCUSR` is 0 in a new chip | `a_new_chip_knows_that_the_power_came` |
| F11 | the watchdog stands still after its own reset | `the_watchdog_goes_on_after_its_reset` |
| F12 | `WDE` can be cleared while `WDRF` is set | `the_watchdog_stays_on_while_wdrf_is_set` |
| F13 | `WDE` alone is ignored | `the_watchdog_can_be_switched_on_without_the_timed_sequence` |
| F14 | `WDIE` = 0 keeps a pending interrupt | `a_watchdog_interrupt_that_is_disabled_does_not_come` |
| F15 | a later `CLKPR` stretches the watchdog | `the_watchdog_does_not_follow_the_clock` |
| F16 | SPI `SPIF` stays after SPSR, SPDR | `reading_the_spi_data_clears_its_flag` |
| F17 | SPI stays master with `SS` low | `a_low_ss_input_ends_the_master_mode` |
| F23 | ATtiny85 `PB1`: the last of `OC0B` and `OC1A` wins; the chip ORs them | `pb1_of_an_attiny85_is_high_while_oc0b_or_oc1a_is` |
| F25 | fast PWM with OCR 0 leaves the pin high | `fast_pwm_with_0_is_a_narrow_spike` |
| F26 | fast PWM with OCR 255 has a low step | `fast_pwm_with_255_is_always_high` |
| F27 | the compare flag comes one timer step early | `the_compare_flag_comes_with_the_step_after_the_match` |
| F28 | a compare value equal to the counter is missed | `a_compare_value_equal_to_the_counter_matches` |
| F29 | a counter above TOP jumps back at once | `a_counter_above_its_new_top_goes_on_to_255` |
| F30 | a compare value above TOP matches | `a_compare_value_above_the_top_never_matches` |
| F31 | CTC with 0 does not toggle | `ctc_with_0_toggles_the_pin_at_half_the_clock` |
| F32 | writing the same `TCCRnB` again holds the prescaler | `writing_the_same_clock_again_does_not_hold_the_timer` |
| F33 | `GTCCR` does nothing | `gtccr_holds_the_timers` |
| F34 | `ICR1` can be written in every mode | `icr1_cannot_be_written_before_its_mode_is_set` |
| F35 | `ICF1` never comes when `ICR1` is TOP | `icf1_is_set_when_the_counter_reaches_icr1` |
| F36 | a pin given to a timer starts at its `PORT` level | `a_pin_given_to_the_timer_shows_oc0a_and_not_port` |
| F37 | the timer `TEMP` register is not shared | `the_temporary_high_byte_is_shared_by_reads_and_writes` |
| F38 | `FOC1A/B` read back | `foc1a_reads_as_zero` |
| F39 | `INTF0/1` are set only while enabled | `an_edge_sets_intf0_while_int0_is_off` |
| F40 | LOW then FALLING serves the request for ever | `a_low_level_asks_no_longer_once_an_edge_is_chosen` |
| F41 | `INTF0` reads 1 for a level | `intf0_reads_as_zero_for_a_low_level` |
| F42 | `PIN` shows an output at once | `pind_shows_a_new_level_one_cycle_late` |
| F43 | `PUD` does nothing | `pud_switches_all_pull_ups_off` |
| F44 | `DIDR0` does nothing | `didr0_switches_a_digital_input_off` |
| F45 | ATtiny85 timer 1 PWM counts up and down | `timer_1_of_an_attiny85_only_counts_up_in_pwm_mode` |
| F46 | ATtiny85 `OC1A` with COM = 1 and the pins `PB0`, `PB3` | `oc1a_of_an_attiny85_has_an_inverted_partner_on_pb0` |
| F47 | ATtiny85 `OCR1C` starts at 0 | `ocr1c_of_an_attiny85_starts_at_255` |
| F48 | ATtiny85 PLL never locks | `the_pll_of_an_attiny85_locks` |
| F49 | ATtiny85 `FOC1A/B` do nothing | `foc1a_of_an_attiny85_moves_oc1a` |
| F50 | ATtiny85 `OCR1A/B` take effect at once | `ocr1a_of_an_attiny85_is_buffered_in_pwm_mode` |
| F51 | a START during a STOP is dropped | `twint_is_not_set_after_a_stop` |
| F52 | a STOP sets `TWINT` | `a_start_right_after_a_stop_waits_for_it` |
| F53 | entering the two-wire handler clears `TWINT` | `serving_the_twi_interrupt_leaves_twint` |
| F54 | writing `TWCR` without `TWINT` clears it | `twint_is_not_cleared_by_a_zero` |
| F55 | STA with STO does only the START | `stop_and_start_at_once_do_both` |
| F56 | `TWEN` = 0 does not end an action | `switching_the_twi_off_ends_what_it_does` |
| F57 | `TWWC` is never set | `writing_twdr_too_early_sets_twwc` |
| F58 | USI data leaves `PB0` | `three_wire_mode_puts_its_data_on_pb1` |
| F59 | USI drives a pin while off | `usidr_does_not_change_portb` |
| F60 | USI START is seen late or not | `a_clock_edge_with_the_data_low_is_no_start` |
| F61 | the USI does not see edges from outside | `the_usi_sees_a_start_from_outside` |
| F62 | the handler clears the USI flags | `serving_the_usi_overflow_interrupt_leaves_its_flag` |
| F63 | `USIDC` looks at `PB7` | `usidc_shows_that_somebody_holds_the_data_line` |
| F64 | first values of `TWCR`, `TWDR`, `TWAR` | `registers_begin_with_their_initial_values` |
| F65 | a one written to `ADIF` left it set and a zero cleared it. **Fixed** | `writing_a_one_to_adif_clears_it` |

**Order within one cycle.** Events due in the same cycle run timers first, by number, then the others, newest first. On an ATtiny85 `OC0B` and `OC1A`
can both drive `PB1` in one cycle, and this order leaves another last level than avr8js' order: 23 of 4000 random register-write runs differ, all on the
ATtiny85; the state notes say all 4000 are equal once avr8js' queue has this order (not rerun for this text). Neither order is the chip, which ORs the two (F23).

### 4.4 UART, SPI and I²C: always on the pins, and how fast SPI stays affordable
**Every bit appears on the net**, so parts, logic analysers and a wrong baud rate work without a second code path. A receiver samples at its own mid-bit
times: 2 % clock mismatch is fine and 6 % is garbage, as on a table.

| Bus | Edges per simulated second at full load | At 30 ns per edge, this machine |
|---|---|---|
| UART 115 200 | ≤ 0.12 M | 0.4 % of a core |
| I²C 400 kHz | ≈ 1.2 M | 4 % |
| NeoPixel | 1.6 M | 5 % |
| SPI 8 MHz | ≈ 20 M | 60 %, so about 150 % of the laptop assumed in §11 |
| SPI 62.5 MHz (RP2040) | ≈ 156 M | impossible |

The first three need nothing. SPI displays are ordinary projects, so SPI gets two steps, both planned.

**Step 1, slice 3, with the first display: listeners that cannot answer.** A core has to stop at its output only because somebody might answer. A display
cannot. So a behaviour says per pin how it listens:

```rust
pub enum Listen { React, Absorb, Off }     // ctx.listen(pin, …); the default is React
trait Behaviour { … fn absorb(&mut self, edges: &[Edge], ctx: &mut SinkCtx<'_>) {} }  // SinkCtx: level, framebuffer, warn
pub struct Edge { pub at: SimTime, pub pin: u8, pub level: Level }
trait Core { … fn quiet(&mut self, pins: PinMask) {} }  // need not stop at these; ignoring it is slow, not wrong
```

- `SinkCtx` has no `drive`, `wake` or `set_element`. That a sink cannot answer is a fact of the types, not a promise.
- A core's pin is **quiet** while its island is bare or static, nobody else drives it, and every pin sensing the island is `Absorb` or `Off`. The kernel
  keeps the mask. A second chip on the bus sets SCK to `Off` while its select line is high.
- Quiet changes go into a log; the island's remembered states, probes and the trace take theirs from the same log.
- The kernel hands a sink its edges up to time *t* before any instant at *t* that touches the part, before each view closing, and never past the time at
  which another core of the group could still write.
- There is **one** code path: edges of these pins always arrive through `absorb`, one at a time or a thousand.

**Step 2, with the RP2040: a burst.** One log entry stands for up to eight bits: `Burst { at, half, clock, data, bits, n }`, defined as the exact list of
edges it expands to. The core writes it when the byte is *complete*. If `run` has to return in the middle, or another pin changes during the byte, the core
writes single edges instead. So no burst is ever cut, cancelled or known in advance. A sink takes it through `absorb_burst`, whose default body expands it
and calls `absorb`.

Measured, one byte of random data into a framebuffer, with the board's own LED on SCK as on an Uno; framebuffer, last byte time and LED on-time identical
in all three **[M12]**:

| | per byte | SPI 8 MHz | SPI 62.5 MHz |
|---|---|---|---|
| every edge an instant (without the core's stop, so less than the 30 ns above) | 310 ns | 31 % | 242 % |
| logged and absorbed | 82–99 ns | 8–10 % | 64–77 % |
| one burst per byte | 2 ns | under 1 % | 2 % |

This is transport and display only, without emulator, trace and probes; real shares will be higher.

**It fits slice 1 as written:** `run` already fills a *list* of outputs; `CoreOutput::Burst` is a new variant; `Causes` is read through methods only, so it
can grow; `quiet` and `absorb` have default bodies; trace and probes expand a burst into the edges they would have seen; log and burst are plain data, and
a rolled-back core drops its entries after the restored time, which no sink has been given yet.

**What stays slow:** a part that answers (SD card, SPI flash) gets single edges, about 0.9 µs per byte. When that hurts, the start of a burst can become a
cause to which the part hands its eight reply bits; the core still receives them as ordinary `input` edges. A display driven by RP2040 PIO has no byte to
wait for: edges are logged, at 4–5 ns each (§15).

Bytes that bypass the pins are refused for good. For I²C even a burst is: acknowledge, stretching and arbitration are a conversation, not a stream.

### 4.5 Boards and firmware
A board is a **sub-circuit**: `arduino-uno-r3` expands to `uno/mcu` (ATmega328P core), `uno/usb` (serial bridge), supplies, the L LED, the reset button. A
bare chip on a breadboard is the same `mcu` part.

USB-powered boards share the reference (the computer's ground), and `GroundsNotWired` tells the student that it works for that reason only. Serial monitor:
`auto` uses the `Baud` note; a fixed rate behaves as fixed.

```rust
pub struct FirmwareImage { pub target: Target, pub segments: Vec<(u32, Vec<u8>)>, pub eeprom: Option<Vec<u8>> }
```

Intel HEX, UF2 and raw binaries, and ELF by its loadable segments (AVR: below 0x80_0000 flash, 0x81_0000 EEPROM), written by hand, roughly 300 lines, no
dependency. Symbols and lines for the debugger come later, with `object`/`gimli` (Apache-2.0 OR MIT). Execution starts at the reset vector; no bootloader
is simulated.

### 4.6 The later chips
- **RP2040** (rp2040js, MIT): the same method (enum events, hook tables, ported tests). To be changed, not copied: it has **one** CPU core; its clock adds
  `f64` nanoseconds and its runner assumes 125 MHz; its **PIO is driven by `setTimeout`** in batches of 1 000 steps, so it has no defined time relative to
  the CPU and cannot be compared in lock step. Both CPUs, DMA and eight PIO machines advance on one cycle count inside one `Core`. Expect below real time
  when both CPUs are busy (estimate).
- **QEMU (ESP32)**: a `Core` in the application, not in the engine, speaking to a separate process. It returns `None` from `boxed_clone`. It is exact only
  if QEMU can stop at a given instruction count and at every pin access; otherwise it runs in fixed quanta and the project is marked **not reproducible**.
  Never in the browser.

### 4.7 The debugger
Not built in slice 1. A separate, optional trait, because the kernel needs none of it to run.

```rust
trait Core { …
    fn debug(&self) -> Option<&dyn Debug> { None }
    fn set_stops(&mut self, stops: &[StopPoint]) -> bool { false }     // false: not supported
}
pub trait Debug {                                                      // users: AVR, RP2040. QEMU has its own GDB server.
    fn cpus(&self) -> u8;
    fn registers(&self, cpu: u8, out: &mut Vec<u64>);                  // in GDB's order for the chip, PC and SP included
    fn read(&self, space: Space, addr: u32, out: &mut [u8]) -> usize;  // Flash, Data, Eeprom
    fn retired(&self, cpu: u8) -> u64;                                 // instructions finished
}
pub enum StopPoint { Exec { cpu: u8, addr: u32 }, Data { space: Space, first: u32, last: u32, on: Access } }
```

- **Inspecting cannot change a result**, because all of `Debug` takes `&self`. `read` runs no read hook: looking at UDR does not consume the byte, and TCNT
  is computed for the answer, not stored.
- **Writing** a variable or register does change the result, so it is an input: an `InputEvent` with its time, in the recording.
- **Breakpoints** stop *before* the instruction starts: `run` returns `Breakpoint` with `next_at` at its start. In the op table the instruction is replaced
  by a stop, so an unused debugger costs nothing. **Watchpoints** use the hook table and stop after the instruction that touched the range. Stops are not
  part of the state and not in the trace.
- **There is one simulated time.** A breakpoint in one board stops everything. `Simulation::step(part, cpu)` runs the *whole* simulation until that CPU has
  finished one instruction (and an interrupt entry that follows it). The other boards run exactly as far as they would have, usually an instruction or
  less; another board's breakpoint may come first and is reported as such. Freezing one board while the others go on is not offered: it would be a
  different experiment.
- From the first view closing after a debugger attaches, all groups run as one, so that "now" is one time everywhere. That is always allowed (§7). Without
  a debugger, a pause in one group leaves the others at most one closing interval ahead; they cannot influence it.
- Step over, step a line, variables and the GDB protocol belong to the host: they need the ELF file, DWARF and a socket.
- Test: a run that stops at random breakpoints and reads all registers and memory each time has the same trace as one that does not.

## 5. Parts
### 5.1 Declaration
```rust
pub struct PartDef {
    pub type_id: String,                 // "led", "hd44780-16x2"
    pub pins: Vec<PinDef>,               // name, aliases, sense, role (Io, Supply, Ground, Observer)
    pub joins: Vec<Vec<u16>>,            // pins that are one piece of metal
    pub attrs: Vec<AttrDef>,             // name, SI unit, default, range
    pub controls: Vec<ControlDef>,       // what a person can move while it runs
    pub views: Vec<ViewDef>,             // what a window can show
    pub card: ModelCard,
    pub build: fn(&Attrs, &mut Builder) -> Result<(), BuildError>,   // adds elements, a behaviour, inner parts
}
pub trait Behaviour {
    fn react(&mut self, why: &Causes, ctx: &mut Ctx<'_>);     // once per instant, with everything that happened
    fn view(&self, out: &mut ViewWriter<'_>) {}
    fn boxed_clone(&self) -> Box<dyn Behaviour>;
}
impl Causes { fn started(&self) -> bool; fn pin(&self, i: u8) -> bool; fn timer(&self, i: u8) -> bool; fn control(&self, i: u8) -> bool; }
impl Ctx<'_> {
    fn now(&self) -> SimTime;                 fn level(&self, pin: u8) -> Level;
    fn volts(&self, pin: u8) -> f64;          fn control(&self, c: u8) -> f64;
    fn drive(&mut self, pin: u8, d: Drive, after: Delay);         // replaces the pin's pending drive
    fn set_element(&mut self, e: u8, value: f64, after: Delay);   // variable resistor, switch, load torque
    fn wake(&mut self, timer: u8, after: Delay);  fn cancel(&mut self, timer: u8);
    fn noise(&mut self) -> &mut PartRng;      fn warn(&mut self, d: Diagnostic);
}
```

*As built:* there is no `PartDef`. A type is a function that adds kernel parts through a `Builder`, and `model_card`
gives its card. `resistor`, `led`, the three breadboards (columns of five and four unbroken rails; 30, 63 and 17
columns, estimated), `potentiometer` and `slide-potentiometer` (`GND`, `SIG`, `VCC`; two resistors, 1 ohm left at each
end, linear, moved by the control `position`), `pushbutton-6mm` and `pushbutton` (legs `1.l`, `1.r`, `2.l`, `2.r`; 0.1 ohm when closed, one
nanosecond after the control `pressed` changes; no bounce, whatever the attribute `bounce` says), `slide-switch` (`1`,
`2` the common one, `3`; attribute `position` `left` or `right`, control `position` 0 or 1; both contacts open for 1 ms, estimated, when it moves), `rgb-led` (`R`, `G`, `B`, `COM`; attribute `common` `anode` or `cathode`; elements 0, 1, 2 are red,
green, blue, each the junction of an `led`), `buzzer` (`1` minus, `2` plus; a passive piezo disc: 1 kilohm, estimated; view 0 the frequency in Hz and
view 1 whether it sounds, from the rising edges of the voltage across it), `servo` (`PWM`, `V+`, `GND`; views 0 angle and 1 target in degrees,
2 powered; its load from `V+` to `GND` is 500 ohm standing and 33.3 ohm turning)
and `unsupported` are there.
`arduino-uno-r3` has a card too: what of its ADC is simplified. An Uno's pins also answer to
`D0` to `D13`, `GND`, `SDA` and `SCL`; the circuit has only the main names.

**Limits.** What a part stands is an attribute named `max_…` (eon-prova-spec, `docs/project.md`, "Limits"). `limits(kind)` lists those of a type with
default, unit and source; the parts read the same rows, so a default stands once. `Simulation::limit(part, attribute)` is the value in force. A value is any
finite number above 0, anything else a `LoadError::Attribute`. Nothing breaks when a limit is passed: a warning comes, and the numbers go on as before.

| Limit | Parts | Default | Who looks |
|---|---|---|---|
| `max_watts` | resistor; potentiometer, slide-potentiometer (the whole track) | 0.25 W; 0.1 W | the kernel, mean between two view closings: `PartOverPower` |
| `max_amps` | led | 0.02 A | the kernel, the same mean: `LedOverCurrent` |
| `max_amps`, `max_reverse_volts` | rgb-led (each colour) | 0.02 A, 4 V | as for led; the pins of the warning tell the colour |
| `max_reverse_volts` | led | 4 V | the kernel, when an island is solved: `ReversedPart` |
| `max_amps` | pushbutton, pushbutton-6mm | 0.05 A | the kernel, mean of the size of the current: `PartOverCurrent` |
| `max_amps` | slide-switch (each contact) | 0.3 A | the kernel, mean of the size of the current: `PartOverCurrent` |
| `max_amps` | buzzer | 0.03 A | the kernel, mean of the size of the current: `PartOverCurrent` |
| `max_pin_amps` | arduino-uno-r3, atmega328p | 0.04 A | the kernel, when an island is solved: `PinOverCurrent`, `OutputConflict` |
| `max_chip_amps`, `max_5v_amps`, `max_3v3_amps` | arduino-uno-r3 | 0.2 A, 0.5 A, 0.05 A | the session, from the meters (§5.6) |
| `max_amps` of one strip or rail | breadboards | 1 A | the session, from the meters |

The last two rows are sums of many currents, which the kernel does not have: it knows what an element and a pin carry, not what flows inside a piece of metal.
So the session of the application adds up the meters and compares with `Simulation::limit`. The same goes for the wires of a project.

*Heat per ohm.* A resistor of R ohms that stands W watts stands a mean square of its current of W / R. That holds for each side of a wiper too, whatever its
resistance is at the time: a short piece makes less heat and has less track to lose it. So the kernel adds up i² and never needs the power of a resistance that
changes, and the limit is a constant. Values of the diagnostic: the watts that the whole track would have with that current, and the limit. At the very end of the
track, where a real wiper stands on the metal of the end, this warns early.

*What the mean leaves out.* It is that of one frame (1/60 s): PWM counts by its mean and a peak is never told, but half a second of too much is, although a
real resistor would hardly be warm. Heat that builds up comes with damage. What stands exactly its limit is not over it: 10⁻⁹ of it is allowed for rounding
(5 V on 100 ohm is a quarter of a watt).

`Causes` is a few bit sets behind methods, so that a new kind of cause is not a change for existing parts. A part with a behaviour has at most 64 pins, 32
timers and 32 controls; parts that are only metal and elements have no such limit (a breadboard has 830 points).

| Part | Elements | Behaviour |
|---|---|---|
| LED | diode | none; its light is an `Integral` view of its current (§9) |
| RGB LED | three diodes | none; an `Integral` view of each current |
| buzzer | resistor | times the rising edges; view = frequency and whether it sounds |
| potentiometer | two resistors, `VCC`–`SIG` and `SIG`–`GND` | changes both when `position` changes |
| button | switch; `joins` for its paired legs | moves the switch when `pressed` changes; later bounce: seeded edges after a press |
| servo | supply load, two values | pulse width on the signal pin → target; the angle at an instant follows from start, target and time; stall and torque are not modelled; no limit, as nothing warns of too much voltage |
| HD44780 LCD | supply load, contrast pin | latches on E falling; busy for its command times; view = characters |
| SPI display | supply load | absorbs clock and data (§4.4); view = framebuffer |
| DHT22 | none | open drain answer timed by timers; temperature and humidity are controls |
| NeoPixel | supply load by colour | pulse width → bit; reset gap → show; passes the rest on after a delay |
| logic gate | none | levels in → drive after the datasheet delay |
| op-amp | `OpAmp` with gain, one pole, output resistance, rails | none |
| ammeter | 10 mΩ resistor | none; an `Integral` view of its current |
| voltmeter, oscilloscope | none | none: probes |

Protocol helpers (`I2cTarget`, `SpiTarget`, `UartLine`) are plain state machines fed with edges, each used by several parts and by the wire engines' tests.

### 5.2 Where definitions live; other people's chips
Built-in parts: one module each, `src/parts/<name>.rs` (§12). Pictures and pin positions belong to the application; the engine knows names only. Wokwi type names are
mapped by the importer in `eon-prova-core`.

Custom chips later attach as a `Behaviour` that calls a WebAssembly module. Wokwi's C API maps onto `Ctx`: `pin_write`/`pin_mode` → `drive`;
`pin_read`/`pin_watch` → `level`/`Causes`; `timer_start_ns` → `wake`; `pin_adc_read` → `volts`; `pin_dac_write` → `Volts`; `attr_read` → `control`;
`spi/i2c/uart_init` → the helpers; framebuffer → view. `wasmi` (MIT/Apache-2.0, an interpreter) works where the engine itself is WebAssembly; `wasmtime`
cannot run there. Their answers get the 1 ns minimum like everyone's.

### 5.3 The model card
Data, not prose, so the window can show it and a test can refuse a part without it: equations; units (SI); assumptions; valid range; what is not modelled;
every parameter with its source (datasheet, page) or the word "estimated"; the limits of the part with theirs (§5.1); validation: `NotValidated | Analytic | Ngspice{tolerance} | Measured{report}`.
Everything starts as `NotValidated`, and the window says so.

### 5.4 Probes
A probe names a net or an element's current and keeps a ring of `(time, value)` points, reduced to minimum and maximum per bucket. Its pins have the role
`Observer`:
- O1 observer pins join metal (two wires on one terminal are connected) but never enter a net's driver, sensor or element lists, nor its canonical name.
- O2 a probe reads committed values or interpolates; it never requests a step.
- O3 it has no random stream and no events in the queue, and it joins no groups (§7).
- O4 test: every example runs with and without probes on every net; the traces must be equal.

### 5.5 Memory that survives a run
EEPROM, an SD card's image, and later flash that a sketch writes are **stores**: named byte arrays of a part, with a size and a fill value (EEPROM 0xFF) in
its definition.

- What a store holds at the start is an **input**, like the firmware: `Circuit::stores`. If the host gives nothing, it is the image's EEPROM section, else
  the fill value. A reset does not clear it; a new `Simulation` does.
- `Simulation::store(part, name) -> Option<&[u8]>` reads it whenever the simulation is not running. Reading changes nothing.
- **The engine never carries a store over by itself.** The host decides whether the next run starts from what the last one left, and passes it in. That is
  then a different input, and a recording names it by its hash. The 100-run test always starts from what the project says.
- An SD image is the raw image, counted in `Limits`. Turning files into an image is the project layer's work.

### 5.6 Meters
Who gives, who takes, how much and in what rhythm, for a whole circuit. As built, for static islands and bare nets: `Simulation::start_meters`,
`src/meters.rs`, `crates/eon-prova-kernel/src/meter.rs`. The bookkeeping lives in the kernel because only it sees each solution; a host sees the state of the
moment and the changes of a level.

- **What has one.** Each header pin that a wire names, each rail with a wire on it (all its pins are one piece of metal and one meter), each element, and each
  wired pin of a chip outside a board. No current is in two of them, so what all give is what all take. The two sums are kept apart and compared by tests
  (10⁻⁹); they are never made to agree. A rail has no current of its own to compare: it gives what everything else on its net takes.
- **Sums.** Between two changes of the solution everything is constant, so each change adds one product: amperes and watts times whole picoseconds. Nothing is
  sampled. What an instant ends with counts from there on: a value that lasts no time is in no sum, no extreme and no rhythm.
- **Window.** A hundred equal slices with their sums, lowest and highest. The figures are those of the last hundred that are over, so they stand still between two
  closings of a slice, and they lag by one slice at most. The same slices are the curve. The host chooses the length, 0.1 to 1 000 s; `METER_WINDOW` is **4 s**,
  not one: a sketch that blinks once in 2 s would swing between nothing and everything in one second, and with whole periods in the window its mean stands
  still. The price is that a mean needs 4 s to settle after a change; the present current does not.
- **Rhythm.** On: the half of the range of the window, lowest to highest, that is further from 0. A period lasts from one time the current goes on to the next. The
  answer comes from whole periods only: those that began in the window, at least the last 2, at most the last 16. Seven of eight must be within 2 % of the
  middle one, or it is `Irregular`; one interrupt in sixteen turns of a loop is allowed. `Steady`: the window has no change over 0.1 % or 1 nA.
- **Memory** does not depend on the program: 100 slices of 56 bytes and 16 periods of 40 per meter, at most `Limits::meters` of them.
- **Several groups on one rail** run one after the other. Each then writes the change of its share into the log, and the kernel adds them up in the order of
  time. A net that is not fixed is always in one group.
- **Nothing changes.** Meters write nothing into the trace, and reading one works on a copy: where a run is cut, who reads and when are in no bit of a figure
  (tested on random circuits). They do count as `Work`. Without them a change costs one comparison.
- **Limits of sums** are the host's to compare: what goes through a whole chip, `5V`, `3.3V`, a strip of a breadboard or a wire is a sum of meters, and
  `Simulation::limit` tells what it may be (§5.1).
- **Not known** is said, not shown as 0: what a board uses itself (`Power::unknown`), a voltage that nothing holds (`Held::Not`), how two boards share a joined
  rail. What is lost in the 25 Ω of a pin belongs to the board's own use: a pin gives what leaves it.

*Limits of today:* the edges of a timer at prescaler 1 come at the end of an instruction (D10), and CTC with 0 makes none (F31), so the fastest pins are as exact
as the chip, not as the meter. Dynamic islands will need the products of their committed steps instead of one product per change.

## 6. Determinism
1. The engine has no clock, thread, file or socket. Time and data come from the caller.
2. `HashMap`, `HashSet`, `Instant`, `SystemTime`, `std::thread` and the float functions of §3.5 are banned by `clippy.toml` in all engine crates; CI greps
   as well.
3. Noise: each part has its own xoshiro256++ stream, seeded by SplitMix64 from `(project seed, FNV-1a of "part-id/stream-name")`. Adding a part does not
   disturb another's noise. Written by us (30 lines, published algorithms, test vectors): the `rand` crates may change their streams between versions.
4. Outside events are data: `InputEvent { at: SimTime, part, control, value }`, serial input included. The host passes a change without a time; the engine
   stamps it with the latest time any group has reached and records it. A recording plus the project is a full replay.
5. Slicing: `run_until(a); run_until(b)` equals `run_until(b)`, for any slices and any budget.

**Trace.** The list of level changes, serial bytes, diagnostics and closed views (§9), ordered by time and then by name, using names, not indices. Its
FNV-1a hash is what "same output" means. The 100-run test of the plan is: 100 runs in one process, 100 with shuffled part and wire order, one per CI system
and one in WebAssembly, all with one hash.

**Renaming a part** is a change of the circuit: its noise and the last bits of sums may differ. So an id is an identity, not a caption. A window that lets
people rename should change a caption the engine never sees; if it changes the id, the running simulation keeps the ids it was loaded with until the next
start. A golden trace of a renamed circuit is recorded anew. The compare tool accepts `old=new` pairs, which helps to see that only noise and last bits
moved; it never calls the two equal.

**Snapshots.** v0 ships no snapshot file. It keeps `Simulation: Clone` true for circuits whose cores can be copied, because that costs only discipline now
and cannot be added later: no closures, no `Rc`, no handles in state. Uses waiting for it: rollback (§7), stepping back in the debugger, undoing a slice.

## 7. Several boards
**Two things are coupled if one can influence the other by any path**, not only by a common net. A logic gate, an optocoupler, a relay module, an infrared
remote or a conveyor joins two boards that share no wire. Computed once at load, with a union-find:

```
for every part P that is a core, a behaviour, a set of elements, or a physics world:
    join P with every net it has a pin on, hidden nets included, fixed nets excluded
groups = the resulting classes
```

- **A part joins all its sides**, isolated or not: coil and contact of a relay, both halves of an optocoupler, both directions of a gate.
- **Links without a wire** are hidden nets. A part declares a hidden pin with a medium and a channel (`ir`, channel 1); all hidden pins of the same medium
  and channel are one net, which nobody can wire but which behaves, and is probed, like any other. A radio with packets will be one invisible part that all
  radios of a channel have a hidden pin on. A physics world is one part.
- **Fixed nets do not join**, because their voltage is a function of recorded inputs alone. A supply with an inner resistance is not fixed and does join.
- **The state of a switch or relay does not matter.** An open contact counts as connected, so nothing that happens during a run can change the groups. That
  costs speed in rare circuits, never a result. New wires or parts mean a new load.
- **Joining too much is always correct.** The rule of visibility gives the same trace when unrelated boards are run as one group (`one_group`, used by the
  debugger and by tests). Joining too little is not.

A silent error, measured **[M11]**: two boards joined only by two 8 ns gates, treated as uncoupled because no net is common. 22 531 inputs reached a board
that was already past them, by up to 99.7 ms, and the 23rd edge was wrong. Coupled through the gates: none.

Inside a group, cores run in order of instruction start, one core at a time, up to the next start of the others. With the rule of visibility this is exact,
whatever the clocks: no quantum, no error to state. A shared analog net needs nothing extra: outputs are stamped, the island is solved per instant.

Cost **[M6]**, Arduino-shaped programs, all always busy: 1 board 18–19× real time, 2 in a group 4.4–4.9×, 3: 2.4–2.7×, 4: 1.5–1.8×. The loss is the
switching itself (about 11 ns per turn), not the emulation. Boards in different groups cost only their sum.

**If that is too slow,** the same results can be had faster: copy core A, let it run to its first output or a window's end, run B up to that point, and if
B spoke first, restore A and run it to B's time. Measured on a toy pair **[M9]**: the 450 706 edges were identical to exact interleaving; two quiet boards
ran 9.0× instead of 5.7×; a busy link gained nothing (6.3× against 6.9×). So interleaving first, windows when three boards or an RP2040 need them. An
uncopyable core can take part if it is the last to run in each window; two of them cannot be exact. A path through a relay takes milliseconds, which could
let a core run that far ahead without copies; not used in v0.

## 8. Machines and physics, later
A motor is one element with two unknowns, current and speed: `V = R·i + L·di/dt + Kₑ·ω`, `J·dω/dt = Kₜ·i − b·ω − T_load`. **Both halves live in the analog
island**, speed as a stored quantity like a capacitor's charge. So a motor with a load torque works with no physics engine at all.

A physics world joins as a co-simulator with a fixed step (1 ms), at exact multiples in the event queue:
- The island owns the rotor (`J`, `ω`). The world owns the belt and the boxes. The **shaft** between them is a spring and damper, `T = k·(θ_motor − θ_belt)
  + d·(ω_motor − ω_belt)`, computed at each step, held until the next, applied to both sides with opposite sign: `set_element(load, T)` to the island, a
  torque to the world.
- Sensors come back as controls: a photocell's beam is a control set at a step boundary, like a person's hand.
- Stability needs `k` and `d` limited by the step and the smaller inertia; the coupling checks it at load.
- Rapier (Apache-2.0) has an `enhanced-determinism` feature for identical results across platforms, provided bodies are added in the same order (we have a
  canonical one).

**Deliberately not built now:** the world trait, 3D, gears, friction, the machine file. What slices 1 and 2 must hold for it: events at exact times,
elements changed from outside, controls set by code, no assumption that inputs come from a person. All four exist for other reasons.

## 9. The host interface
```rust
pub struct Circuit {                                   // what a host builds from a project file (§16)
    pub seed: u64,
    pub parts: Vec<PartSpec>,                          // id, type, attributes
    pub connections: Vec<(PinRef, PinRef)>,
    pub programs: Vec<(PartId, FirmwareImage)>,
    pub stores: Vec<(PartId, String, Vec<u8>)>,        // §5.5
}
impl Simulation {
    pub fn new(circuit: &Circuit, library: &PartLibrary, limits: &Limits) -> Result<(Self, Vec<Diagnostic>), LoadError>;
    /// Runs to `end`, or until the work budget is spent. Where it is cut never changes a result.
    pub fn run_until(&mut self, end: SimTime, budget: Work) -> RunStatus;   // Reached | Budget(t) | Paused(t, why) | Failed(t, Fault); all groups have reached t
    pub fn input(&mut self, part: PartIx, control: u8, value: ControlValue);
    pub fn frame(&self, since: FrameMark, out: &mut Vec<u8>) -> FrameMark;  // views closed after `since`
    pub fn view_now(&self, out: &mut Vec<u8>);                              // for a pause between two closings
    pub fn probe(&mut self, target: ProbeTarget, depth: usize) -> Result<ProbeId, LimitError>;
    pub fn stream(&self, id: StreamId, since: u64, out: &mut Vec<u8>) -> u64;  // serial bytes, probe points: by position, returns the new one
    pub fn diagnostics(&self, since: DiagMark) -> &[Diagnostic];
    pub fn store(&self, part: PartIx, name: &str) -> Option<&[u8]>;
    pub fn recording(&self) -> &Recording;
}
pub struct FrameMark(u64);                             // the number k of a view closing; 0 before the first
```

**What exists** (`src/simulation.rs`; the listing above is the design): `new` (takes `Options`, which holds the limits, and returns `Notice`s; `Circuit` has no
`stores`), `run_until`, `control`, `input`, `input_at`, `recording`, `frame`, `probe` with `edges`, `monitor` with `stream` and `serial`, `diagnostics`,
`trace_hash`, `trace`, `part`, `id_of`, `groups`, `try_clone`. **Readings**, by the names of the project: `pin` (net, volts, how firmly held),
`pin_amps` (amperes at a pin), `element` (current and ampere-seconds of a `resistor` or `led`). **Meters** (§5.6): `start_meters`, `stop_meters`, `meters`,
`meter`, `curve`, `power`. **Not there:** `view_now`, `store`.

- **Work** counts instructions, events and solver operations, so a budget is reproducible. The host measures its own wall time per call and adjusts the
  budget: 8 ms per call at 60 Hz in a worker, larger on a server.
- **Pacing** is the host's: ask for `start + elapsed·speed`; if the budget runs out first, show the real factor and carry on from there. Never skip
  simulated time.

**What a window shows** follows simulated time only, never the moment at which a host asks:
- V1 Views **close** at the edges of a simulated 60 Hz clock (`Clock`, so exact). The rate is a constant of the engine in v0, because closed views are in
  the trace.
- V2 At closing *k* all groups stand at exactly *t_k*. Each view that changed keeps its new value and the number *k*. Only the latest value is kept; a
  framebuffer keeps *k* per row.
- V3 `frame(since)` returns the latest value of every view, and every framebuffer row, whose number is above `since`. It depends on the state and on
  `since`, on nothing else, so it takes `&self`, needs no history, and serves two viewers with different marks.
- V4 **An average is never sent as an average.** LED light and meter readings are views of kind `Integral`: the current summed over time since the start
  (A·s). The host subtracts the value of its previous frame and divides by the simulated time between the two marks. For static islands the engine keeps
  whole picoseconds per remembered state and multiplies at the closing; for dynamic ones it adds committed steps, and reads the open one by interpolation,
  so a closing shapes no step.
  *As built:* the integral is not a view and not in the trace. `Kernel::element` gives the current, the ampere-seconds since the start and the time they
  belong to, at any moment and without an effect; the host subtracts as above. `net`, `net_volts` and `pin_amps` give the rest of what a person asks a
  wire. The current in one wire is not known here, a net is one node: it follows from the currents at the pins on one side of the wire, which add up to 0
  over a net. Several ideal supplies on one net share its current in an unknown way (`None`).
- V5 In a pause between closings (breakpoint, step) `view_now` computes all views as they stand. It is not in the trace.

| Speed | Closings per real second | A window at 60 Hz sees |
|---|---|---|
| 1× | 60 | a new closing each time |
| 0.4× | 24 | something new in two of five frames, nothing in the others; a dimmed LED is as bright as at 1× |
| 10× | 600 | every tenth closing: positions and text as of then, all rows changed in the ten, and light averaged over all ten |

- **Format:** `(part u32, view u8, kind u8, length u32, bytes)`, little endian: levels, numbers, integrals, text, framebuffer rows. An idle circuit costs a
  few bytes. In a browser the buffer is a window on WebAssembly memory, read without a copy; a server sends the same bytes.
- **The same shape everywhere:** Rust hosts call it; a worker binding exposes these functions with numbers and byte ranges; a server runs one `Simulation`
  per session. The engine never calls out.
- **Memory:** an Uno needs about 200 KB (address space, hook and op tables); an RP2040 about 1 MB plus flash pages actually used, not 16 MB. The trial AVR
  port ran at 17× real time in WebAssembly and 18.4× native, with the same state hash after 160 million cycles **[M10]**.

Rejected: a mean "since the last call" (depends on who asks when, and needs a history per viewer); closings in real time (the trace would depend on the
machine); pushing every change to the host (4 million a second for a PWM pin).

## 10. Errors
No panics: `unwrap`, `expect`, `panic` and `unsafe` are denied by lint; slices from outside are read with `get`. A bug may still panic (an index), so a
native host runs the simulation behind `catch_unwind` and a browser in a worker it can replace.

| Kind | Meaning | Examples |
|---|---|---|
| `LoadError` | cannot start; names the place in the file | unknown part or pin, two ideal supplies on one net, limits exceeded, broken firmware |
| `Diagnostic` | something a person should see; the simulation goes on | below |
| `Fault` | stopped at a known time; state stays readable | `SolverFailed`, `CoreFault`, limit reached |

A `Diagnostic` has a stable code, severity, first time, count, parts and pins, and **numbers** (31 mA, limit 20 mA), never a finished sentence: the window
has the Turkish and English text. It is raised once per cause.

| Code | Severity | When |
|---|---|---|
| `LedOverCurrent` | warning | mean current between two view closings above the element's maximum (the missing resistor); looked for until found once |
| `PartOverCurrent` | warning | the same for an element that is no junction: the contact of a button. The mean of the size of the current |
| `PartOverPower` | warning | the same for the power of a resistor or of a potentiometer's track (§5.1), in watts |
| `PinOverCurrent`, `ChipOverCurrent` | error | above the absolute maximum of the pin, or the sum for the chip (the second by the session, §5.1) |
| `SupplyOverload` | error, pauses | rail current, summed at each view closing, above what the board can give; a button shorting 5 V to GND (by the session, §5.1) |
| `PinOverVoltage` | error | a pin outside its supply range (5 V into a 3.3 V board, 9 V into A0) |
| `OutputConflict` | error | two outputs against each other |
| `FloatingInput`, `FastOscillation`, `ReversedPart` | warning | §2.1; §1.2; LED or polarised capacitor in reverse (below) |
| `NotPowered`, `GroundsNotWired` | warning | a chip without supply; two boards without a common wire |
| `StackIntoRegisters`, `WildStore` | warning | runaway firmware: SP below RAM, a store past RAM |
| `BadOpcode` | warning | the first undefined instruction (BREAK is one of the chip's); values: flash address in bytes, word |
| `AdcNotSimulated`, `SpiNotSimulated`, `TwiNotSimulated` | warning | the first use of a unit that is not simulated yet; of the ADC only its triggers other than the free running mode, without pins; the four pins of SPI; SDA and SCL |

*As built:* `PinOverCurrent` is looked for when an island is solved and when a pin wired straight to a fixed voltage
changes. `LedOverCurrent`, `PartOverCurrent`, `PartOverPower`, `PinOverCurrent`, `OutputConflict` and `ReversedPart` are what
circuits with parts raise. Each limit is an attribute of its part (§5.1); the numbers here are the defaults.

`OutputConflict`: on one net, more current flows from outputs into outputs than one of the two strongest opponents
stands. It names those two instead of a `PinOverCurrent` for each; other pins over their limit get their own. Values: that
current and the limit. The second pin may belong to another part (`Diagnostic::other`). Only what is there at the end of an
instant counts, so pins that change over together are no conflict. Of n pins that take turns at most n pairs are named.

`ReversedPart` for an LED: when its island is solved, the cathode is more than **4 V** above the anode and both ends are
firmly held; once per LED, values: the volts and 4. The usual rating is 5 V (estimated), which a reversed LED on a 5 V
pin only reaches, so the limit is lower. A right LED that blinks has 0 V or more forward, and of two LEDs back to back
the blocking one has the forward voltage of the other: about 3.5 V at most (blue, no resistor). A reversed LED on a
3.3 V circuit is not found. No capacitor yet.

Nothing burns in v0: models keep their equations beyond their range and the diagnostic says they are beyond it.

**Untrusted input.** Projects, firmware and later chips are hostile until parsed. Every length is checked before allocation. Starting limits, all in
`Limits`: 4 096 parts, 65 536 pins and wires, 2 000 unknowns per dynamic island and 1 000 per static one (proposed), 16 MB firmware, 64 probes of 10^6
points, 64 MB of framebuffers, the last 1 MB of serial output per port (a host that reads too late is told how much it missed), 10^6 queued events. Runaway
firmware is normal firmware: an endless loop spends its budget and returns.

## 11. Tests
`cargo test --workspace` on Windows x86-64: 576 passed, 0 failed, 59 ignored (58 known deviations of §4.3 and one test that needs real `.hex`/`.elf` pairs,
`hex_and_elf_of_a_sketch_give_the_same_flash`). The table is the plan. **There today:** the ported avr8js tests; the records of 26 programs; lazy against
every-step timers; fuzz and hostile firmware and circuits; static circuits against closed forms, 60-digit and ngspice tables; an LED on a breadboard
against ngspice; one trace hash over 100 runs (`tests/boards/same.rs`, and in WebAssembly through `wasm-check/`, by hand). **Not yet:** dynamic circuits,
golden traces of example projects, `proptest` over shuffled projects, the CI jobs (never run).

| What | How |
|---|---|
| Ported avr8js tests | all 264 cases in the avr crate, file for file, same names; `vi.fn()` becomes reading the change list |
| Lock step | `oracle/` runs unmodified avr8js under Node with our test firmware and writes a hash of `data`, `pc`, `cycles` every 64 instructions, plus every port change with its cycle. Rust replays and compares; on a difference it repeats that block every instruction and prints the bytes that differ. Programs: per-peripheral assembler, blink and serial and servo sketches, 50 random programs per night |
| …result before any fix | `tests/oracle` of the AVR crate against the records of unmodified avr8js: all 26 programs, 35,801,212 instructions, are equal in every state hash (the 25 sketches also with one after every instruction), every event with its cycle, the final data and the EEPROM, both one instruction at a time and through `Avr::run`. Not reported by the port, so only seen through the state: the end of SPI transfers and conversions, EEPROM accesses |
| …known difference | at most 64 events of a kind wait at once. Since D9 the serial port has only one "sent" event at a time, so firmware no longer reaches the cap that way: all 40 random programs (hash after every instruction) are equal to `patched` |
| …after a fix of §4.3 | the original gets the same fix as a small patch in `oracle/patches/`; new features have no oracle and are tested from the datasheet |
| …kept out of the product | `oracle/` is its own npm project with a lock file, outside every crate. Its recorded hashes are committed, so `cargo test` needs no Node; one CI job regenerates them and compares |
| Analytic circuits | divider, RC charge, RL, RLC ringing, diode with Lambert-W, motor to steady speed; halving the tolerance must halve the error |
| ngspice | about 30 netlists with the same device equations, `reltol 1e-6`; node voltages within 1 mV + 0.1 %, currents within 1 %, compared away from edges by one step. Installed in one CI job, never shipped |
| Coupling (§7) | two Unos joined only by a gate, an optocoupler, a relay, an infrared pair: same trace as with `one_group`. The gate case must **fail** when behaviours are left out of the union |
| Displays (§4.4) | the same project with quiet pins and bursts off, quiet pins on, bursts on: same trace, same framebuffer |
| Frames (§9) | frames taken at random marks and speeds rebuild the same values; reading never changes the trace |
| Properties (`proptest`) | clock inverse and no drift; Kirchhoff sums; shuffled files, random slices, probes added: same trace; parsers never panic |
| Golden traces | the example projects, with the first difference printed by name and time |
| Across machines | the same hashes everywhere. Before the first push only Windows x86-64 and WebAssembly under Node can be checked; Linux, macOS and ARM64 stay **unconfirmed** until CI has run (compiling for them can be checked here) |
| Fuzzing | firmware, circuit and recording parsers, nightly |

**Speed.** On the development machine (i9-14900HX), the crate with all peripherals, medians of 7 runs on a quiet machine: Arduino-shaped program 23.6×
an Uno and three fast PWM timers 22.7× on a performance core; 4.7× and 3.9× when Windows throttles the process to efficiency cores. The priority class
changes nothing. So the application must ask Windows not to throttle its simulation. `bench/` is the measurement.

- **Target:** reference circuit R1 (Uno; LCD; servo; three dimmed LEDs; pot on the ADC; serial at 115 200; two scope channels) at **4× real time or
  better** here. Assuming a mid laptop has 40 % of this core (an assumption), that is 1.6× there.
- **Budgets here:** Arduino-shaped ≥ 15× and PWM ≥ 12× at full speed, both ≥ 3× throttled, bare edge ≤ 40 ns, edge with a part ≤ 100 ns, two coupled boards ≥ 3×.
- **CI that does not flake:** count instructions, not time. `gungraun` (Apache-2.0 OR MIT, runs Valgrind) on Linux x86-64 runs each budget program for 50
  simulated ms; more than 5 % over the committed count fails, and the commit that changes the count says why. Besides that one generous wall-clock check:
  R1 at least 1×, best of three.

## 12. Crates
Root package `eon-prova-engine` with members under `crates/`. A crate appears with the slice that needs it.

| Crate | One job | May use | Alone useful for | Slice |
|---|---|---|---|---|
| `eon-prova-time` | instants, clocks | – | any simulator | 1 |
| `eon-prova-avr` | AVR chips in cycles | – | any AVR tool, an autograder | 1 |
| `eon-prova-firmware` | image formats | – | flashing tools | 1 |
| `eon-prova-kernel` | nets, instants, `Core`, `Behaviour`, probes, trace | time, analog | mixed-signal simulators | 1 |
| `eon-prova-engine` | `Circuit` → `Simulation`, chip adapters, boards | all | – | 1 |
| `eon-prova-analog` | islands | time, libm | a small circuit solver | 2 |
| later: `-rp2040`, `-chips` (WebAssembly chips), `-world` (physics) | | | | |

**Parts** live in the root package, `src/parts/<name>.rs`, one module each. A crate of their own would need `Builder` from the root package, which needs the
parts: a cycle. When something outside the engine wants the parts alone, `Builder` moves out with them.

Arrows point one way; `avr` never learns of time or nets, `kernel` never of a chip or part, `analog` never of digital levels. A test over `cargo metadata`
checks it. Ported files say `AGPL-3.0-or-later AND MIT` with Uri Shaked's copyright line, and `NOTICE` carries the MIT text.

**The checks have to move with the code.** The scaffolded CI looks only into the root `src/` and `Cargo.toml`; with `crates/` it would pass while checking
nothing. Slice 1 therefore begins with: every cargo command with `--workspace`; lints in `[workspace.lints]`, which each crate inherits; a `clippy.toml`
that bans the types and float methods of §6 and §3.5 by path; the grep over `crates/*/src` as well as `src`; the "no binary" and "no GUI" checks over all
manifests. And a check of the checks: a script plants one violation of each kind in a copy of the tree and demands that the job fails.

**Dependencies:** one. `libm` 0.2.16 (MIT, Rust project, no dependencies): writing our own `exp` and `log` with the same care would be weeks for nothing.
By us: heap use, RNG, hash, HEX/UF2/ELF, LU; each under 300 lines and part of the promise of §3.5. Development only: `proptest` (MIT OR Apache-2.0),
`gungraun`. No `serde` here: the file format belongs to `-spec` and `-core`, which hand over a `Circuit`. No `thiserror`: a dozen `Display` lines.

## 13. Slices, and what is expensive to change
| Slice | Contents | Done when |
|---|---|---|
| **1** | the CI checks of §12; time; avr (whole port); firmware (HEX, ELF); kernel with bare nets, gates of delay, groups; Uno with its serial bridge | the command line in `eon-prova-app` runs a blink `.hex` for 3 simulated seconds and prints the edges of pin 13 and the serial bytes with simulated times, equal to avr8js' own; 264 tests; two Unos over UART and through a gate; 100 runs, one hash on Windows and WebAssembly. The other systems after the first push |
| **2** | analog, static islands; resistor, LED, button, pot, switch; ADC; diagnostics; view closings | dividers and LED currents against ngspice; the missing resistor is reported |
| **3** | wire engines for SPI and I²C with slave mode; LCD, servo, DHT22, NeoPixel; the first SPI display **with quiet pins** (§4.4 step 1); stores; D1–D3, D5–D9 | ten Wokwi Uno projects; a display at 8 MHz SPI at real time or better here with the budget of §11; v0.0.0 |
| **4** | dynamic islands, scope, meters, transistors, op-amp, motor; the debugger (§4.7) | the analog alpha |
| **5** | RP2040, with **bursts** (§4.4 step 2) | a display at 62.5 MHz SPI |
| **6+** | chips API, QEMU, physics | |

Nothing of slice 1 changes type afterwards:

| Added | New | In slice 1's types |
|---|---|---|
| static islands | `Element`, solver behind "solve touched nets" | `Net` gains `island: Option<…>`; `Drive`, `Sense` already carry conductance and volts |
| dynamic islands | a new event source | one more queue kind; `SimTime` already finer than any step |
| more boards | – | groups and the loop over `Vec<Box<dyn Core>>` from the first day |
| fast SPI | `Listen`, `absorb`, `quiet`, `CoreOutput::Burst` | default methods, one enum variant, `Causes` behind methods (§4.4) |
| debugger | `Debug`, `StopPoint` | two default methods on `Core`; `Stop::Breakpoint` exists |
| RP2040 | one `impl Core` | – |
| physics | a queue kind | `set_element`, `input` exist |

| Expensive later | Why it is believed right |
|---|---|
| `SimTime` in ps, `Freq` as a fraction | exact for every clock in the plan **[M1]**; in every recording |
| `Drive { source, siemens }` | carries every pin state of §2.1 and the physics of a conflict; the same numbers go into the matrix. Naming the supply rather than volts was added because a battery-powered board would have broken the simpler form |
| "effects take ≥ 1 ns", one pass per instant | removes the class of ordering bugs; true of all hardware; the custom chip API survives it |
| rule of visibility (strictly before) | makes two boards exact and tie-free **[M9]**, and lets any boards be run as one group |
| groups by influence, not by nets | the narrower rule was tried and is wrong **[M11]** |
| views close in simulated time | the only rule under which views can be in the trace |
| `Core` as "chip with one time front" | carried AVR, two-core RP2040 and an outside process on paper |
| ids, pin names, canonical order, trace format | everything recorded refers to them |

## 14. Three traces on paper
### (a) Uno, LED through 220 Ω, oscilloscope on pin 13
Nets: `N1 = {uno:13, r1:1}` (the scope's pin is an observer, not listed), `N2 = {led1:A, r1:2}`, GND fixed. One static island {N1, N2} because of the
resistor and the diode.

1. `setup` runs `sbi DDRB,5`, start at cycle c₁. Port hook → change list → `Drive{Low, 1/25}` at `clock.at(c₁)`. `run` returns.
2. Instant: apply; key {Low, 0.04} unseen → Newton from the fixed start: all 0 V. Remembered. Nobody senses a change.
3. `sbi PORTB,5` at c₂ → `Drive{High, 0.04}` → Newton once: with a 1.9 V LED, I = 3.1 V/245 Ω = 12.7 mA, N1 = 4.68 V. PB5's own sense goes high. Current
   under 20 mA: no diagnostic.
4. The core runs through `delay` and stops only for the view closings.
5. Low again: state 1 is found in memory. From here on no solve ever happens.
6. At each view closing the LED's integral grows by picoseconds in state × current of that state; the window divides the difference of two frames by their
   distance. The scope's ring has two points per edge.
*As built:* the red LED has 2.0 V at 20 mA and 1.9 V at 12.7 mA (n = 2, 12 Ω, estimated), and ngspice agrees:
12.70 mA, 4.68 V.

7. Without the scope, steps 1–6 are the same operations on the same data: O1 kept its pin out of every list.

### (b) `analogWrite(9, 128)` → 10 kΩ → 1 µF → A0, read by `analogRead`
Timer 1, phase correct, 8 bit, /64: period 510·64 cycles = 2.04 ms. Dynamic island {D9 net, capacitor net}; A0's digital input also senses it, so crossings
are events.

1. Compare match at cycle c → `timerOverridePin` → `Drive{High}` at `clock.at(c)`. The island drops its pending step, steps to exactly that time, commits,
   changes the input.
2. A 1 ns step finds the jump on the D9 net. Then adaptive steps, each announcing its end or the crossing of A0's threshold.
3. `analogRead`: the write to ADCSRA → `Action::AdcRead` → `Sample{at: +1.5 ADC clocks = 12 µs}` (D8). The sample is a queue event, so the core cannot run
   past it. At that instant the voltage is interpolated (no step is shaped), `sampled()` hands it over, and the code floor(V·1024/Vref) appears 13 ADC
   clocks (104 µs) after the start, as in avr8js.
4. Exact answer for this circuit: ripple 2.383 … 2.637 V, so codes 487 … 540 depending on phase. A sketch sees it move, as on a table. Solver error of 0.05
   mV is a hundredth of a code.

This trace added the 1 ns step after a jump, and reading without shaping steps.

### (c) Two Unos on I²C, 4.7 kΩ pull-ups, B's crystal 48 ppm slow
SDA and SCL are two static islands of one unknown: two pins and a resistor to the 5 V rail. States per line: each side low or released, four in all.
Clocks: A 62 500 ps, B 62 503 ps. The boards are coupled.

1. A's sketch writes TWCR (start). The register logic is avr8js'; `Action::TwiStart` goes to A's wire engine: SDA `Drive{Low, 1/25}` at a cycle of A.
   Instant: SDA = 5 V·25/4 725 = 26 mV → low on both chips. `input()` gives B's engine the time to the picosecond.
2. TWBR = 72: SCL is 80 cycles low, 80 high. A releases SCL; the line resolves high; A's engine sees **the line**, not its own wish, and starts counting
   the high time then. That is all that clock stretching needs.
3. B's engine (new, D3) shifts on SCL edges as they come; its own clock does not matter for that. On an address match it pulls SDA low after SCL falls: an
   action of B, at an instant of B's clock, at least one cycle later.
4. After the acknowledge B's TWINT is set and it holds SCL low until its sketch answers. A sees SCL low although released, and waits. Both cores have run
   interleaved by instruction start all the time, so neither saw the other's future.
5. Same instant on both clocks: both actions run, neither sees the other (strictly before), one instant applies both.

Cost: about 27 edges per byte of 90 µs, below 1 µs of work. If the ground wire is missing: `GroundsNotWired`. What this trace changed: wire engines react
to edges by their time and not at the next instruction, and have their own queue.

## 15. Risks, and the experiment that retires each
| Risk | Experiment |
|---|---|
| **Open.** The dynamic solver is unproven (§3.2); 555, H-bridge with coil and diodes, and a transistor latch may need more convergence help | Slice 4 starts with these four circuits against ngspice, before any part is written |
| Threshold + dynamic island ping-pong (555, comparator oscillators) makes many tiny steps | Same circuits, count steps per period; target below 200 |
| ARM64 gives other bits | Run the hash programs of M5 and M10 on the ARM CI runners, first thing after the first push |
| **Open.** Two boards that talk without a pause run at 2.9× real time, under the budget of 3× (§11) | Profile the change of chip at every instruction |
| **Open.** A bare edge costs about 85 ns against a budget of 40 (81 to 86 ns measured, other programs running) | Profile first, keep the same hashes |
| Three or more boards or an RP2040 fall below real time | Windows with copies (M9) on the real adapter; RP2040 interpreter speed on one Dhrystone-like loop before the port begins |
| **Retired** (25 sketches equal to the patched avr8js). Real Arduino binaries use what random programs do not | Lock step on ten sketches built with arduino-cli in the first week of slice 1 (none was available here) |
| SPI displays with the real emulator, trace and L LED cost more than the 82–99 ns per byte of M12 | First week of slice 3, before any display model: a sketch that fills 320×240 at 8 MHz; below real time here, bursts move from slice 5 to slice 3 |
| A display driven by RP2040 PIO makes 125–156 million edges a second: 0.6 s per simulated second for the log alone (estimate) | Before the RP2040 port: a PIO interpreter running the SPI program into M12's log; if too slow, let the PIO core write bursts for a shift-out loop it has decoded |
| QEMU cannot stop at pin accesses | A one-day trial with instruction counting on, before promising ESP32 |
| Linear 25 Ω outputs are too crude for LED-only circuits | Compare with the datasheet's curves; if off by more than 10 %, a two-piece curve inside the static island |
| Wokwi projects omit supply wires | `power: "assumed"` per part, set by the importer with a warning; count it over the ten projects |
| **Retired** (D12 fixed; timers make an event only at the next step that can be seen). One event per instruction (kept from avr8js) delays edges with several fast timers | D10: timers that schedule only their next visible change. The PWM program shows both the error and the gain (8× → about 20×, estimate) |

## 16. What a project file must contain
This is what the **engine** needs; it becomes `Circuit` (§9). The format itself, with positions, colours, wire routes, notes, sources and build settings,
is defined in `eon-prova-spec`, and the engine ignores all of those.

```json
{
  "simulation": { "seed": "0x5eed", "floating_inputs": "hold" },
  "parts": [
    { "id": "uno",  "type": "arduino-uno-r3", "attrs": { "clock_hz": 16000000, "clock_ppm": 0, "power": "usb" } },
    { "id": "r1",   "type": "resistor", "attrs": { "ohms": 220 } },
    { "id": "bb1",  "type": "breadboard-half" }
  ],
  "connections": [ { "from": "uno:13", "to": "bb1:10a" }, { "from": "r1:1", "to": "bb1:10b" } ],
  "programs": [ { "part": "uno", "sources": ["…"], "build": {}, "firmware": { "path": "build/blink.hex", "sha256": "…" } } ],
  "serial_monitor": [ { "part": "uno", "baud": "auto" } ]
}
```

- **Part id:** 1–64 of `A–Z a–z 0–9 _ -`, unique, case-sensitive. `/` is reserved for the inside of boards (`uno/mcu`), `:` for pins, `~` for hidden pins.
  An id is an identity (§6).
- **Type `unsupported`:** a part an importer could not translate. It loads with any pin names, connects nothing inside, has no behaviour, and is reported.
- **`floating_inputs`:** `hold` is §2.1. `noise` is refused at load with a message until that mode exists.
- **Pin:** `part:pin`, with the names of the part definition (`13`, `A0`, `GND.1`, `10a`). Aliases (`D13`, `SDA`) are accepted when read and written back
  as the main name. An unknown pin is an error with its place in the file.
- **Nets are not stored.** They follow from connections and joints. A net's name is its least pin.
- **Breadboard:** an ordinary part whose *definition* lists which holes are one strip (`joins`). The file never repeats that. A leg in a hole is a
  connection like any wire; **the engine never concludes a connection from positions.** Paired legs of a button and a board's several GND pins are `joins`
  too.
- **Attributes:** numbers in SI units, the unit in the name or the definition; never `"10k"`. The importer translates. Unknown attributes are kept and
  reported.
- **Programs:** the project layer builds or loads the file, checks the hash and hands over `(part, FirmwareImage)`. The engine sees no path, source or
  build setting. Several parts may have programs; a part has at most one.
- **Stores** (§5.5): if a project gives EEPROM or an SD image a start content, the project layer passes the bytes.
- **64-bit values** (seed, picosecond times) are strings: JSON numbers lose precision above 2^53.
- **Order of parts, connections and programs means nothing.**
- **Instruments** are parts whose definition has `Observer` pins. Speed or "stop after 10 s" are arguments of the host, not of the project.
- A **recording** is a separate file: engine version, project hash, hashes of firmware and stores, `[{ "at_ps": "1500000000000", "part": "btn1", "control":
  "pressed", "value": 1 }]`.

## Appendix: measurements
Windows 11, i9-14900HX, rustc 1.98.1 `--release` (LTO, one codegen unit), Node 26.13.1. Sources in the scratch folder `prova/experiments`; run with `pwsh
run.ps1 <exe>`, which pins the process to one performance core. Built with `cargo build --release -j 2`.

| | What | Program |
|---|---|---|
| M1 | clock mapping: inverse, drift, cost | `analog/…/clock.exe` |
| M2 | cost of one edge in a mini-kernel | `avr/…/kernel.exe` |
| M3 | SDIRK2 on PWM + RC (+ diode): error, steps, independence from readers | `analog/…/rc.exe` |
| M4 | dense against recorded LU | `analog/…/lu.exe` |
| M5 | `exp`/`sin`/`ln`: std, `libm`, WebAssembly | `analog/…/fp.exe`; `node oracle/wasm.mjs <analog_exp.wasm>` |
| M6 | 1–4 boards in start order, enum against `dyn` | `avr/…/multi.exe` |
| M7 | AVR port speed; avr8js for comparison | `avr/…/speed.exe`; `node b.mjs` in `bench/` |
| M8 | lock step against avr8js 0.21.1 | `node oracle/run.mjs <bin> <n> <every> <out>`, then `avr/…/lockstep.exe <bin> <out> <every>`; coverage: `avr/…/cover.exe <bin> <n> …` |
| M9 | two coupled boards: interleaving against copy and rollback | `avr/…/pair.exe` |
| M10 | the AVR port in WebAssembly, state hash against native | `node oracle/wasmavr.mjs <avr_exp.wasm>`; `avr/…/hash.exe` |
| M11 | two boards joined by gates only: coupled by nets against coupled by influence | `avr/…/gate.exe` |
| M12 | an SPI byte into a display: instants, log, burst | `avr/…/spi.exe` |
| M13 | static islands against 60 digits; bits after other histories | `analog2/…/statj.exe`, `hard.exe`, `verify.py`, `again.exe` |

M8 excludes external timer clocks and forced compare, which the trial did not port (D6 was found because an early version included them). M9 used `Vec`
copies and a polling "slave", not I²C. M2's kernel has the right shape but not the right size. M12 has a synthetic sender, not an emulated one. All speeds
of M2, M6, M7, M9 and M10 come from the partial port of §4.3. Sources read for facts: avr8js at `bee6f0a`, rp2040js at `9a7aed3`, the Wokwi documentation,
the Rust documentation of `f64`, the WebAssembly nondeterminism page, the Rapier determinism guide, and `cargo info` for versions and licences. Datasheet
figures were written from memory and **must be checked when each model is written**.

The experiments were throw-away code and are not in this repository. A number that matters after slice 1 is measured again by a budget program or a test in
the repository (§11).
