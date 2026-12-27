<!--
SPDX-License-Identifier: AGPL-3.0-or-later
SPDX-FileCopyrightText: 2026 EON contributors
-->

# Oracle

Programs run on [avr8js](https://github.com/wokwi/avr8js) 0.21.1, with what
happened written down, so that the Rust port of that emulator can be compared
with it instruction by instruction. This is a development tool: its own npm
project, outside every crate, never part of the product.

| Path | What |
|---|---|
| `sketches/<name>/` | the comparison set: a sketch and its `stimulus.json` |
| `tiny/` | eleven hand-written words that need no toolchain |
| `hostile/` | firmware that must not crash the engine; no records |
| `patches/` | the numbered deviations applied for the `patched` variant |
| `records/` | the committed records and `index.json` |
| `hashes.json` | SHA-256 of every `.hex` the sketches build into |
| `COVERAGE.md` | what the comparison set exercises |

Built `.hex` and `.elf` files contain the Arduino core (LGPL) and are not
committed. They are made in `build/`, which git ignores.

## Commands

```
npm ci
node build.mjs                 # build the sketches, compare with hashes.json
node check.mjs                 # record both variants, compare with records/
node selfcheck.mjs             # checks of the recorder itself (slow: about 25 min)
node coverage.mjs --check      # COVERAGE.md is what a run gives
node variants.mjs --check      # the table below is what a run gives
node record.mjs blink --every 1 --block 1 --variant original
node record.mjs blink --range 1000 1010 --full
node record.mjs blink --corrupt 5000:1792      # negative control
```

After a change to a sketch: `node build.mjs --update`, `node check.mjs
--update`, `node coverage.mjs`, `node variants.mjs --write`.

## Toolchain

| What | Version | SHA-256 of the download |
|---|---|---|
| arduino-cli, Windows x86-64 | 1.6.1 (commit 36efbd95c) | `af2575009a30a0e7963985322857c8ec2439f8ed026c06f293219ee314f99d87` |
| arduino-cli, Linux x86-64 (CI) | 1.6.1 | `dfc19ec8da960ac5ab8b527a8964ce1ba9252b29bf025971c496efc3294f24c4` |
| core `arduino:avr` | 1.8.8 | `a234c2a43dcd01ce54be665806f183b8e6ec4e966d2e3e0c3358b63023d6390c` |
| avr-gcc of that core, Windows | 7.3.0-atmel3.6.1-arduino7 | `a54f64755fff4cb792a1495e5defdd789902a2a3503982e81b898299cf39800e` |
| avr-gcc of that core, Linux x86-64 | 7.3.0-atmel3.6.1-arduino7 | `bd8c37f6952a2130ac9ee32c53f6a660feb79bee8353c8e289eb60fdcefed91e` |
| avr8js | 0.21.1 | integrity in `package-lock.json` |

The Windows arduino-cli zip was compared with the release's
`1.6.1-checksums.txt`; the core and compiler with `package_index.json`. The
Linux values are the published ones; those files were not downloaded here.

arduino-cli is installed outside the repository, with a configuration of its own
so that nobody's `Arduino15` or `Documents` folder is touched. `build.mjs`
expects it in `~/eon-tools/arduino-cli` (`bin/`, `arduino-cli.yaml`), or takes
`ARDUINO_CLI` and `ARDUINO_CLI_CONFIG`. The configuration:

```yaml
directories:
  data: <that folder>/data
  downloads: <that folder>/downloads
  user: <that folder>/user
updater:
  enable_notification: false
```

then `arduino-cli core update-index` and
`arduino-cli core install arduino:avr@1.8.8`, both with `--config-file`.

### Libraries the sketches include

Only what the core ships; nothing is copied into this repository.

| Library | Licence, as its source files state it |
|---|---|
| Arduino core (`cores/arduino`, including `tone()`) | LGPL-2.1-or-later |
| `Wire`, `EEPROM`, `SoftwareSerial` | LGPL-2.1-or-later |
| `SPI` | GPL-2.0 or LGPL-2.1 |

## Variants

- `original`: avr8js 0.21.1 exactly as published.
- `patched`: a copy under `build/` with every file of `patches/` applied
  (`node_modules` is never written; a patch that does not fit exactly stops the
  run). `D12`: `tick()` fires every due clock event, not at most one. `D9` and
  `D13` to `D16`: the serial port as in the datasheet; `D17`: a compare value
  and a change of timer mode; `D18`: a running ADC conversion and the free
  running mode; `D19`: `ADIF` is cleared by a one (design 4.3).

`eon-prova-avr` has the corrections too, so its tests compare it with `patched`.
What differs between the two, run side by side to the same cycle (`node variants.mjs`):

<!-- variants:begin -->
| Sketch | First instruction that differs | Pin changes moved | Furthest (cycles) | Pin changes with another value | Pin changes more or fewer |
|---|---|---|---|---|---|
| `analog_print` | 911 | 0 of 0 | 0 | 0 | 0 |
| `blink` | 1009 | 34 of 36 | 2305 | 0 | 0 |
| `button_eeprom` | 987 | 9 of 14 | 48 | 0 | 0 |
| `cov_adc` | 208 | 0 of 0 | 0 | 0 | 0 |
| `cov_eeprom` | 292624 | 0 of 0 | 0 | 0 | 0 |
| `cov_interrupts` | 684063 | 0 of 91 | 0 | 0 | 0 |
| `cov_isa` | 298944 | 0 of 12 | 0 | 0 | 0 |
| `cov_registers` | 4774 | 0 of 24 | 0 | 0 | 0 |
| `cov_spi` | 25410 | 0 of 1 | 0 | 0 | 0 |
| `cov_timers` | 349101 | 40 of 3573 | 2 | 0 | 0 |
| `cov_twi` | 3844 | 0 of 0 | 0 | 0 | 0 |
| `cov_usart` | 24522 | 0 of 0 | 0 | 0 | 0 |
| `cov_wdt_clkpr` | 47 | 0 of 0 | 0 | 0 | 0 |
| `i2c_registers` | 1839 | 0 of 2 | 0 | 0 | 0 |
| `melody` | 989 | 272 of 284 | 471 | 0 | 0 |
| `pulse_counter` | 927 | 0 of 0 | 0 | 0 | 0 |
| `pwm_fade` | 989 | 523 of 1314 | 5120 | 7 | 0 |
| `rotary_encoder` | 1017 | 0 of 4 | 0 | 0 | 0 |
| `sensor_logger` | 929 | 0 of 0 | 0 | 0 | 0 |
| `serial_console` | 1578 | 2 of 3 | 8 | 0 | 0 |
| `servo_knob` | 931 | 12 of 21 | 12 | 0 | 0 |
| `softserial_bridge` | 1623 | 112 of 141 | 46 | 0 | 0 |
| `spi_display` | 929 | 150 of 178 | 299 | 0 | 0 |
| `traffic_light` | 1031 | 286 of 294 | 101 | 0 | 0 |
| `watchdog_sleeper` | 942 | 9 of 10 | 4385 | 0 | 0 |

No difference after any instruction: `cov_mega`.
<!-- variants:end -->

## A run

A program is a `.hex` and a stimulus. The machine is an ATmega328P at 16 MHz:
flash bytes the `.hex` does not cover are `0x00`, RAM starts at zero, the stack
pointer at `0x08FF`, the EEPROM (1 KB) erased to `0xFF`. `cov_mega` runs on the
CPU of an ATmega2560 (256 KB flash, `data` of `0x2200` bytes) with no
peripheral but the watchdog, whose vector is word `0x18`.

### Order of events

While `cpu.cycles < runCycles`:

1. **Stimuli.** Every event with `cycle <= cpu.cycles` is applied, in cycle
   order, events of the same cycle in the order of the file. So a stimulus acts
   before the first instruction that starts at or after its cycle.
2. **One instruction.** Register hooks run inside it. An event it causes is
   stamped with `cpu.cycles` as it is when avr8js makes the call, which is not
   always the start of the instruction; a port has to use the same moment.
3. **`tick()`.** The due clock events (`original`: at most one; `patched`: all),
   then at most one interrupt entry, which adds 2 cycles.
4. The instruction is counted. If the count is a multiple of `every`, the state
   is hashed.

Interrupt entry is not counted as an instruction.

### Peripherals and construction order

Ports B, C, D; timers 0, 1, 2; USART; SPI; TWI; ADC; EEPROM; watchdog. Only
`PCIFR` is hooked by more than one of them (the three ports, with a handler that
serves all), so the order changes no register's behaviour; `selfcheck.mjs`
checks this. What a port must keep is the order of causes: the change of a port
is logged before anything it causes, among it the count of a timer clocked from
a pin, which may change a port again.

### Stimulus

`stimulus.json` has `cycles` (the length of the run), `events`, `twi.devices`
and `spi`. `lib/stimulus.mjs` expands its shorthands (repeated levels, serial
bytes on a pin); a record carries the expanded list, so a reader needs no JSON.

- **Pins:** the level given to `setPin`, which is what `PINx` shows for an
  input. avr8js does not feed a pull-up back into `PINx`, so a released button
  has to be driven high by the stimulus.
- **Serial receive:** `writeByte` is called; the event says whether avr8js took
  the byte.
- **ADC:** volts per channel, `AVCC` (5 V) and `AREF` (5 V) if not set.
- **TWI:** each device is 256 registers. The first byte written after its
  address sets the pointer, further bytes are stored there (at or above
  `writeLimit`: NACK), reads return registers from the pointer on. An address
  with no device is not acknowledged; a read from it gives `0xFF`. Answers are
  given inside the call.
- **SPI:** the next of `answers`, and when they are used up `mosi ^ xor`
  (`xor` is `0xFF` if not set).

## The state hash

FNV-1a, 32 bit (offset `0x811C9DC5`, prime `0x01000193`), over, in this order:

1. `data[0 .. RAMEND]`, `0x900` bytes, with `TCNT0` (`0x46`), `TCNT1L` (`0x84`)
   and `TCNT2` (`0xB2`) taken as **0**;
2. the logical value of timer 0, 1 and 2, each as `u16` little endian;
3. `pc` (words), `u32` little endian;
4. `cycles`, `u64` little endian.

The Mega program has no timers: nothing is masked and step 2 is left out.

**Why the counters are treated apart.** avr8js brings a timer up to date only
when an event fires or the program touches it, so the byte in `data` is stale by
an amount that depends on how the emulator is written. The **logical value** is
what a read of `TCNTn` at this cycle would return, computed without changing
anything (`logicalTcnt` in `lib/machine.mjs`): a pending write, else the stored
counter advanced by `(cycles - lastCycle) / divider` ticks in the current
waveform mode. A port that keeps its timers in another way has to **settle** its
counters to that value for the hash.

**Only the counters are settled.** `TIFR0..2` and every other I/O byte are
hashed **raw**, as they are after `tick()`: a flag has to be set at the step in
which avr8js sets it, even where the logical counter has passed that point
already. `TCNT1H` (`0x85`), the temporary byte a read of `TCNT1L` leaves behind,
is raw too.

`selfcheck.mjs` shows that hashing changes nothing (with `every` 1, 64 and 0 the
events and the final state are the same, and the hashes of 64 are every 64th
hash of 1), that the logical value equals a real read, and that one flipped RAM
byte changes every hash from that instruction on and none before.

## Record format, version 1

Little endian. A header, then sections.

| Offset | Size | Field |
|---|---|---|
| 0 | 8 | `45 4F 4E 50 52 45 43 00` (`EONPREC\0`) |
| 8 | 2 | version, 1 |
| 10 | 2 | chip: 1 ATmega328P, 2 ATmega2560 CPU |
| 12 | 4 | `every`: instructions per state hash |
| 16 | 4 | `block`: state hashes per block |
| 20 | 4 | length of `data` |
| 24 | 8 | clock in Hz |
| 32 | 8 | `runCycles` |
| 40 | 32 | SHA-256 of the `.hex` file |
| 72 | 1 | number of timers |
| 73 | 1 | variant: 0 `original`, 1 `patched` |
| 74 | 1 | number of patches *n* |
| 75 | 1 | 0 |
| 76 | 36·*n* | per patch: `u32` deviation number, SHA-256 of the patch file |

Each section is a 4-byte tag, a `u32` body length and the body. They come in
this order; a reader can skip by length.

**`STIM`**: `u32` count, then 24 bytes each: `u64` cycle, `u8` kind, `u8` a,
`u8` b, `u8` c, `u32` 0, `f64` value. Kinds: 1 pin (a port: 0 B, 1 C, 2 D;
b bit; c level), 2 serial byte (c), 3 ADC (a channel, value volts), 4 AVCC
(value), 5 AREF (value).

**`DEVS`**: `u8` devices; each `u8` address, `u16` write limit, 256 registers.
Then `u8` SPI xor, `u32` count of SPI answers, the answers.

**`BLKS`**: `u32` count, then 16 bytes each: `u32` hash of the block, `u32` last
state hash of the block, `u64` cycles at that hash. The block hash is FNV-1a
over the block's state hashes, 4 bytes each, little endian. Block *i* (from 0)
covers instructions `i·every·block+1 .. (i+1)·every·block`; the last block may
be short. Instructions after the last state hash are covered by `FINL` only.

**`EVNT`**: `u32` count, then 16 bytes each, in the order they happened: `u64`
cycle, `u8` kind, `u8` a, `u8` b, `u8` c, `u32` d. Unused fields are 0.

| Kind | Name | Fields |
|---|---|---|
| 1 | `PORT` | a port, b the value avr8js hands its listeners, c DDR |
| 2 | `TX` | b byte, c `TXB8`, d cycles since the frame began |
| 3 | `RX_OFFER` | b byte, c 1 if accepted |
| 4 | `RX_DONE` | b byte |
| 5 | `SPI_START` | b MOSI, c MISO |
| 6 | `SPI_DONE` | b byte received |
| 7 | `TWI_START` | a 1 if repeated |
| 8 | `TWI_CONNECT` | a address, b 1 to write, c 1 if acknowledged |
| 9 | `TWI_WRITE` | b byte, c 1 if acknowledged |
| 10 | `TWI_READ` | b byte, c 1 if the master acknowledges |
| 11 | `TWI_STOP` | |
| 12 | `ADC_START` | a input type (0 single ended, 1 differential, 2 constant, 3 temperature), b channel |
| 13 | `ADC_DONE` | d result |
| 14 | `EE_READ` | b value, d address |
| 15 | `EE_ERASE` | d address |
| 16 | `EE_WRITE` | b value written, c the cell afterwards, d address |
| 17 | `WDT_RESET` | |

**`FINL`**: `u64` instructions, `u64` cycles, `u32` pc, `u32` state hash, one
`u16` logical counter per timer, `u32` length and `data` (the three `TCNT` bytes
0), `u32` length and the EEPROM.

An event's cycle is the one at which it was noted. A `TX` event of a byte that
waited in UDR is noted after the instruction in which the frame before it ended,
but its frame begins where that one ends (D9; datasheet 19.6.1): cycle − d, the
cycle the event of avr8js was due. d is 0 for a byte that a write to UDR starts,
and always in `original`.

### Example

The first 160 bytes of `records/tiny.original.rec`:

```
0000  45 4f 4e 50 52 45 43 00 01 00 01 00 01 00 00 00
0010  10 00 00 00 00 09 00 00 00 24 f4 00 00 00 00 00
0020  64 00 00 00 00 00 00 00 d9 3c 10 56 7c 6a 9d 00
0030  98 27 7e e7 11 ef c3 0f 6d e1 d0 32 34 9d 6e aa
0040  9a 53 90 40 64 c1 dc b9 03 00 00 00 53 54 49 4d
0050  4c 00 00 00 03 00 00 00 1e 00 00 00 00 00 00 00
0060  01 02 02 01 00 00 00 00 00 00 00 00 00 00 00 00
0070  3c 00 00 00 00 00 00 00 01 02 02 00 00 00 00 00
0080  00 00 00 00 00 00 00 00 46 00 00 00 00 00 00 00
0090  02 00 00 41 00 00 00 00 00 00 00 00 00 00 00 00
```

`0000` magic; `0008` version 1, chip 1; `000c` every 1; `0010` block 16; `0014`
data length `0x900`; `0018` 16 MHz; `0020` 100 cycles; `0028..0047` SHA-256 of
`tiny.hex`; `0048` 3 timers, variant 0, no patches. `004c` is the `STIM`
section: tag, length `0x4c` (76 = 4 + 3 × 24), 3 events; the first, from
`0058`: cycle `0x1e` (30), kind 1, port 2 (D), bit 2, level 1.

### `records/index.json`

One object per record: `name`, `chip`, `variant`, `file`, `hex` (path of the
program, from `records/`), `hexSha256`, `instructions`. All records but
`tiny.*` need `node build.mjs` first, because their `.hex` is not committed; a
test that has only the repository can use `tiny`.

### When a block differs

Record the same program here with `--every 1 --block 1` to get a hash per
instruction, find the first instruction that differs, and print it with
`--range a b --full`.

## What avr8js does that a sketch author would not expect

Found while writing the sketches. They are behaviour to reproduce, not to fix
here.

- A write to `UCSR0A` clears the stored `UDRE0`; enabling the transmitter sets
  it again.
- One write setting `TXEN0` and `UDRIE0` together does not raise the "data
  register empty" interrupt.
- A byte written after an address that was not acknowledged never completes:
  `TWINT` stays clear.
- `BREAK` is not decoded. Like any word that is no instruction it only advances
  `pc` and counts one cycle (`cov_isa` runs one).
- A backward jump past address 0 leaves `pc` negative; a return past the end of
  RAM leaves it `NaN` (see `hostile/`).

## Reproducible builds

`node build.mjs --twice` builds every sketch a second time from a copy at
another path into another folder and compares. On Windows x86-64 with the
versions above every one of the 34 programs, hostile ones included, gave the
same bytes both times, with no extra compiler flags. Whether the Linux toolchain
gives the same bytes is not yet known; CI will say.

## Not covered

No input capture, analog comparator or SPM in avr8js 0.21.1, so no interrupt of
theirs; `SPM` runs as avr8js runs it. I²C and SPI slave modes do not exist
there. `COVERAGE.md` lists the rest by name.
