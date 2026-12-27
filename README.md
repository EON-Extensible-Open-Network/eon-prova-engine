<!--
SPDX-License-Identifier: AGPL-3.0-or-later
SPDX-FileCopyrightText: 2026 EON contributors
-->

# eon-prova-engine

The simulation of **EON Prova**, an electronics simulator (plan madde 51): a Rust library
with no window, meant to be used alike by the application, the command line and, compiled
to WebAssembly, a browser. How it is put together:
[docs/architecture.md](docs/architecture.md).

**Status: pre-alpha.** It runs compiled Arduino Uno programs: digital pins, timers, PWM, the
serial port, analogRead, two boards joined by wires, and resistors, LEDs, RGB LEDs, push buttons,
slide switches, passive buzzers, servos,
potentiometers and breadboards with static voltages and currents. Every part has limits that a project can change (power,
current, reverse voltage); passing one gives a warning, and nothing breaks. On 27 programs (26 Arduino sketches and one hand-written) the emulated
chip behaves as avr8js with our patches does (`oracle/`); that is a comparison with another
simulator, not with a real board.

**Not simulated yet:** capacitors and everything else that changes with time, contact
bounce, and devices on SPI and I2C: nothing answers on the two buses. Known
differences from the chip are listed in section 4.3 of the design. Nothing is released and the
interface of the library still changes.

## The four repositories

| Repository | What it holds | Licence |
|---|---|---|
| `eon-prova-spec` | The file format contracts | `Apache-2.0` |
| `eon-prova-engine` | The simulation, a library | `AGPL-3.0-or-later` |
| `eon-prova-core` | Project files, import and export, compiling; a library | `AGPL-3.0-or-later` |
| `eon-prova-app` | The desktop window and the command line | `AGPL-3.0-or-later` |

## Checks

```
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --target wasm32-unknown-unknown
```

CI runs these on Windows, Linux and macOS, with `cargo deny check`, `reuse lint` and the
project's invariants.

Licence: [`AGPL-3.0-or-later`](LICENSE).
