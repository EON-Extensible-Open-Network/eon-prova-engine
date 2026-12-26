// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

import { fnv1a } from './fnv.mjs';
import { CLOCK_HZ, Machine } from './machine.mjs';
import { loadVariant } from './variant.mjs';

export const DEFAULT_EVERY = 64;
export const DEFAULT_BLOCK = 16;

// Runs a loaded program to its end and returns the record. `observe` is called
// around every instruction (coverage, --range) and may not change anything.
// `corrupt` = {at, address} is the negative control: after instruction `at`,
// one byte of RAM is flipped.
export function run(
  program,
  { variant = 'original', every = DEFAULT_EVERY, block = DEFAULT_BLOCK, hashes, corrupt, observe } = {},
) {
  const emulator = loadVariant(variant);
  const m = new Machine(program.chip, program.flash, program.stimulus, emulator);
  const blocks = [];
  let pending = [];
  const closeBlock = () => {
    if (!pending.length) return;
    const bytes = Buffer.alloc(pending.length * 4);
    pending.forEach((h, i) => bytes.writeUInt32LE(h, i * 4));
    blocks.push({ hash: fnv1a(bytes), last: pending[pending.length - 1], cycles: lastCycles });
    pending = [];
  };
  let lastCycles = 0;
  const { cpu } = m;
  while (cpu.cycles < program.runCycles) {
    m.applyDueStimuli();
    observe?.before(m);
    const vector = m.step();
    if (corrupt && m.instructions === corrupt.at) cpu.data[corrupt.address] ^= 0x01;
    observe?.after(m, vector);
    if (every && m.instructions % every === 0) {
      const h = m.stateHash();
      hashes?.push(h);
      pending.push(h);
      lastCycles = cpu.cycles;
      if (pending.length === block) closeBlock();
    }
  }
  closeBlock();
  const record = {
    chip: m.chip.id,
    variant: emulator.id,
    patches: emulator.patches.map(({ number, sha256 }) => ({ number, sha256 })),
    every,
    block,
    dataLen: m.dataLen,
    clockHz: CLOCK_HZ,
    runCycles: program.runCycles,
    firmwareSha256: program.sha256,
    timers: m.chip.timers,
    stimulus: program.stimulus,
    blocks,
    events: m.events,
    final: {
      instructions: m.instructions,
      cycles: cpu.cycles,
      pc: cpu.pc >>> 0,
      hash: m.stateHash(),
      tcnt: m.tcnt(),
      data: m.canonicalData(),
      eeprom: m.eepromMemory ?? new Uint8Array(0),
    },
  };
  return { record, machine: m };
}
