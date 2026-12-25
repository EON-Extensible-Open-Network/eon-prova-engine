// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Executes every opcode with unmodified avr8js 0.21.1 from pseudo-random states and prints the number of
// states, then one hash per 256 opcodes. main.rs does the same with this crate and compares.
//   node record.mjs <folder with node_modules/avr8js> <states per opcode> > expected.txt
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const [folder, states] = [process.argv[2], Number(process.argv[3])];
const require = createRequire(pathToFileURL(resolve(folder, 'package.json')));
const { CPU, avrInstruction } = require('avr8js');

console.log(states);
let seed = 1;
const random = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) >>> 8;

// The state of main.rs, in the same order.
const RAM = 0x60;
const pointer = () => {
  const r = random();
  return r & 0x30000 ? r & 0x1ff : r & 0xffff;
};

for (const words of [0x2000, 0x20000]) {
  const cpu = new CPU(new Uint16Array(words), RAM);
  for (let i = 0; i < words; i++) cpu.progMem[i] = Math.imul(i, 40503) >>> 3;
  for (let high = 0; high < 256; high++) {
    let hash = 0x811c9dc5;
    const mix = (byte) => (hash = Math.imul(hash ^ byte, 0x01000193) >>> 0);
    for (let low = 0; low < 256; low++) {
      for (let state = 0; state < states; state++) {
        for (let i = 0; i < 26; i++) cpu.data[i] = random();
        for (let i = 26; i < 32; i += 2) cpu.dataView.setUint16(i, pointer(), true);
        cpu.data[0x5b] = random() & 7;
        cpu.data[0x5c] = random() & 3;
        cpu.SP = 0x100 + (random() % 0x5c);
        cpu.data[0x5f] = random();
        cpu.pc = 0x900 + (random() % (words - 0x1200));
        cpu.cycles = 0;
        const { pc } = cpu;
        const [first, second] = [cpu.progMem[pc], cpu.progMem[pc + 1]];
        cpu.progMem[pc] = (high << 8) | low;
        cpu.progMem[pc + 1] = pointer();
        avrInstruction(cpu);
        cpu.progMem[pc] = first;
        cpu.progMem[pc + 1] = second;
        cpu.data.forEach(mix);
        for (const n of [cpu.pc, cpu.cycles]) for (const s of [0, 8, 16, 24]) mix((n >>> s) & 0xff);
      }
    }
    console.log(hash.toString(16).padStart(8, '0'));
  }
}
