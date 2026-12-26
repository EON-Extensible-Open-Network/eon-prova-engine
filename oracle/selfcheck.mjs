// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Checks of the recorder itself. Needs build/ (node build.mjs).
//
//   node selfcheck.mjs                 all sketches
//   SKETCHES=blink,melody node selfcheck.mjs

import assert from 'node:assert/strict';
import test from 'node:test';
import { decodeRecord, encodeRecord, EV } from './lib/format.mjs';
import { Machine } from './lib/machine.mjs';
import { applyHunks, parsePatch } from './lib/patch.mjs';
import { comparisonSet, loadProgram } from './lib/programs.mjs';
import { run } from './lib/run.mjs';
import { expandStimulus, STIM } from './lib/stimulus.mjs';
import { loadVariant, patchList, VARIANTS } from './lib/variant.mjs';

const chosen = comparisonSet(process.env.SKETCHES?.split(','));
const programOf = (name) => loadProgram(comparisonSet([name])[0]);

test('hashing does not change the run: K=64 is every 64th hash of K=1', async (t) => {
  for (const sketch of chosen) {
    await t.test(sketch.name, () => {
      const program = loadProgram(sketch);
      for (const variant of VARIANTS) {
        const fine = [];
        const coarse = [];
        const a = run(program, { variant, every: 1, block: 1024, hashes: fine }).record;
        const b = run(program, { variant, every: 64, hashes: coarse }).record;
        const none = run(program, { variant, every: 0 }).record;
        assert.equal(coarse.length, Math.floor(fine.length / 64));
        coarse.forEach((h, i) => assert.equal(h, fine[(i + 1) * 64 - 1], `hash ${i}`));
        for (const other of [a, b]) {
          assert.deepEqual(other.events, none.events);
          assert.deepEqual(other.final, none.final);
        }
      }
    });
  }
});

test('the logical counter value is what a read of TCNTn returns', async (t) => {
  for (const name of ['cov_timers', 'melody', 'servo_knob']) {
    await t.test(name, () => {
      const program = programOf(name);
      // Where the stored counter lags, or counts up and down, is where it matters.
      const lagging = [];
      run(program, {
        every: 0,
        observe: {
          before() {},
          after(m) {
            const lags = m.timers.some((timer, i) => m.tcnt()[i] !== timer.tcnt);
            if (lags) lagging.push(m.instructions);
          },
        },
      });
      assert.ok(lagging.length > 0, 'no instruction with a lagging counter: the check would be empty');
      const step = Math.max(1, Math.floor(lagging.length / 100));
      let checked = 0;
      for (let i = 0; i < lagging.length; i += step) {
        const m = new Machine(program.chip, program.flash, program.stimulus);
        while (m.instructions < lagging[i]) m.step();
        const logical = m.tcnt();
        // A real read, side effects and all; this machine is thrown away.
        const { cpu } = m;
        const low0 = cpu.readData(0x46);
        const low1 = cpu.readData(0x84);
        const read = [low0, low1 | (cpu.data[0x85] << 8), cpu.readData(0xb2)];
        assert.deepEqual(logical, read, `instruction ${lagging[i]}`);
        checked++;
      }
      t.diagnostic(`${name}: ${lagging.length} lagging instructions, ${checked} compared with a read`);
    });
  }
});

test('negative control: one flipped RAM byte shows from that instruction on', () => {
  const program = programOf('blink');
  const at = 100_000;
  const address = 0x0700; // free RAM between .bss and the stack
  const clean = [];
  const dirty = [];
  const a = run(program, { every: 1, block: 1024, hashes: clean }).record;
  const b = run(program, { every: 1, block: 1024, hashes: dirty, corrupt: { at, address } }).record;
  assert.equal(clean.length, dirty.length);
  clean.forEach((h, i) => {
    if (i + 1 < at) assert.equal(dirty[i], h, `instruction ${i + 1} is before the flip`);
    else assert.notEqual(dirty[i], h, `instruction ${i + 1} is after the flip`);
  });
  const first = a.blocks.findIndex((x, i) => x.hash !== b.blocks[i].hash);
  assert.equal(first, Math.floor((at - 1) / 1024));
  assert.equal(b.final.data[address], a.final.data[address] ^ 1);
});

test('a stimulus is applied before the first instruction that starts at or after it', () => {
  const program = programOf('rotary_encoder');
  const { events } = program.stimulus;
  let checked = 0;
  run(program, {
    every: 0,
    observe: {
      before(m) {
        // applyDueStimuli has run; this instruction starts now.
        const applied = m.nextStimulus;
        if (applied > 0) assert.ok(events[applied - 1].cycle <= m.cpu.cycles);
        if (applied < events.length) assert.ok(events[applied].cycle > m.cpu.cycles);
        checked++;
      },
      after() {},
    },
  });
  assert.ok(checked > 0);
});

test('a record survives encoding and decoding', () => {
  for (const variant of VARIANTS) {
    const { record } = run(programOf('i2c_registers'), { variant });
    const back = decodeRecord(encodeRecord(record));
    assert.equal(back.variant, VARIANTS.indexOf(variant));
    assert.deepEqual(back.patches.map((p) => p.number), record.patches.map((p) => p.number));
    assert.deepEqual(back.blocks, record.blocks);
    assert.deepEqual(back.events, record.events);
    assert.equal(back.final.hash, record.final.hash);
    assert.deepEqual([...back.final.data], [...record.final.data]);
    assert.ok(record.events.some((e) => e.kind === EV.TWI_CONNECT));
  }
});

test('the patched variant differs from the published one only in its patches', () => {
  const original = loadVariant('original').avr8js;
  const patched = loadVariant('patched').avr8js;
  assert.match(patched.CPU.prototype.tick.toString(), /while \(/);
  assert.doesNotMatch(original.CPU.prototype.tick.toString(), /while \(/);
  // D12: two events due at once both fire in one tick.
  for (const [avr8js, expected] of [[original, 1], [patched, 2]]) {
    const cpu = new avr8js.CPU(new Uint16Array(16), 0x100);
    let fired = 0;
    cpu.addClockEvent(() => fired++, 1);
    cpu.addClockEvent(() => fired++, 1);
    cpu.cycles += 1;
    cpu.tick();
    assert.equal(fired, expected);
  }
});

test('no register depends on the order the peripherals are made in', () => {
  const a = loadVariant('original').avr8js;
  const cpu = new a.CPU(new Uint16Array(64), 0x800);
  const clock = new a.AVRClock(cpu, 16e6, a.clockConfig);
  const owners = new Map();
  const make = (name, construct) => {
    const before = { read: { ...cpu.readHooks }, write: { ...cpu.writeHooks } };
    construct();
    for (const kind of ['read', 'write']) {
      for (const [address, hook] of Object.entries(cpu[`${kind}Hooks`])) {
        if (before[kind][address] === hook) continue;
        const key = `${kind} 0x${Number(address).toString(16)}`;
        owners.set(key, [...(owners.get(key) ?? []), name]);
      }
    }
  };
  for (const p of ['B', 'C', 'D']) make(`port${p}`, () => new a.AVRIOPort(cpu, a[`port${p}Config`]));
  for (const n of [0, 1, 2]) make(`timer${n}`, () => new a.AVRTimer(cpu, a[`timer${n}Config`]));
  make('usart', () => new a.AVRUSART(cpu, a.usart0Config, 16e6));
  make('spi', () => new a.AVRSPI(cpu, a.spiConfig, 16e6));
  make('twi', () => new a.AVRTWI(cpu, a.twiConfig, 16e6));
  make('adc', () => new a.AVRADC(cpu, a.adcConfig));
  make('eeprom', () => new a.AVREEPROM(cpu, new a.EEPROMMemoryBackend(1024), a.eepromConfig));
  make('watchdog', () => new a.AVRWatchdog(cpu, a.watchdogConfig, clock));
  const shared = [...owners].filter(([, names]) => names.length > 1);
  assert.deepEqual(shared, [['write 0x3b', ['portB', 'portC', 'portD']]]);
});

// A source with each hunk's old lines where the hunk says they are, and the same
// source as it must look once every hunk is applied.
function sourceFor(hunks) {
  const source = [];
  const expected = [];
  let filled = 0;
  const fill = () => {
    const line = `filler ${filled++}`;
    source.push(line);
    expected.push(line);
  };
  for (const h of hunks) {
    assert.ok(source.length <= h.start - 1, `hunk at line ${h.start} overlaps the one before`);
    while (source.length < h.start - 1) fill();
    source.push(...h.before);
    expected.push(...h.after);
  }
  fill();
  return { source, expected };
}

test('a patch that does not fit is refused', async (t) => {
  const patches = patchList();
  assert.ok(patches.length > 0);
  for (const patch of patches) {
    for (const file of parsePatch(patch.text)) {
      await t.test(`${patch.name} ${file.path}`, () => {
        const { hunks } = file;
        const { source, expected } = sourceFor(hunks);
        const refused = (lines, some = hunks) =>
          assert.throws(() => applyHunks(lines.join('\n'), some), /does not apply/);
        assert.equal(applyHunks(source.join('\n'), hunks), expected.join('\n'));
        refused(['one more', ...source]);
        for (const h of hunks) {
          h.before.forEach((line, i) => {
            const changed = [...source];
            changed[h.start - 1 + i] = line.slice(0, -1) + (line.endsWith('x') ? 'y' : 'x');
            refused(changed);
          });
          refused(['one more', ...source], [h]);
        }
        const last = hunks.at(-1);
        refused(source.slice(0, last.start - 1 + last.before.length - 1));
      });
    }
  }
  assert.throws(() => parsePatch('nothing'), /no hunk/);
  assert.throws(() => parsePatch('+++ b/f\n@@ -1,2 +1,2 @@\n a'), /truncated hunk/);
});

test('stimulus shorthands expand in cycle order', () => {
  const s = expandStimulus({
    events: [
      { at: 50, rx: [1, 2], gap: 10 },
      { at: 0, pin: 'D13', level: 1, repeat: { every: 100, count: 2 } },
      { at: 55, pin: 'D2', uart: [0x80], bit: 2 },
    ],
  });
  assert.deepEqual(s.events.slice(0, 3).map((e) => [e.cycle, e.kind]), [[0, STIM.PIN], [50, STIM.RX], [55, STIM.PIN]]);
  assert.equal(s.events.filter((e) => e.kind === STIM.PIN && e.a === 2).length, 10);
  assert.equal(s.events.at(-1).cycle, 100);
});
