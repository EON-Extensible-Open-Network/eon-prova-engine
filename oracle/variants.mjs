// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Runs every sketch with both variants side by side and says where they part:
// the first instruction after which the state differs, and what happened to the
// pin changes.
//
//   node variants.mjs            print the table
//   node variants.mjs --write    also put it into README.md
//   node variants.mjs --check    fail unless README.md holds this table

import fs from 'node:fs';
import path from 'node:path';
import { EV } from './lib/format.mjs';
import { Machine } from './lib/machine.mjs';
import { comparisonSet, loadProgram, ORACLE } from './lib/programs.mjs';
import { loadVariant } from './lib/variant.mjs';

const BEGIN = '<!-- variants:begin -->';
const END = '<!-- variants:end -->';

function sameState(a, b) {
  const x = a.cpu;
  const y = b.cpu;
  if (x.pc !== y.pc || x.cycles !== y.cycles) return false;
  const lazy = [0x46, 0x84, 0xb2];
  const keep = [];
  if (a.chip.timers) {
    for (const at of lazy) {
      keep.push(x.data[at], y.data[at]);
      x.data[at] = 0;
      y.data[at] = 0;
    }
  }
  const same = Buffer.compare(x.data, y.data) === 0;
  if (a.chip.timers) {
    lazy.forEach((at, i) => {
      x.data[at] = keep[2 * i];
      y.data[at] = keep[2 * i + 1];
    });
  }
  return same && a.tcnt().every((t, i) => t === b.tcnt()[i]);
}

// The nth pin change of a port in one run against the nth of the other.
function pinChanges(a, b) {
  const result = { moved: 0, furthest: 0, changed: 0, missing: 0, total: 0 };
  for (let port = 0; port < 3; port++) {
    const of = (m) => m.events.filter((e) => e.kind === EV.PORT && e.a === port);
    const x = of(a);
    const y = of(b);
    result.total += x.length;
    result.missing += Math.abs(x.length - y.length);
    for (let i = 0; i < Math.min(x.length, y.length); i++) {
      if (x[i].b !== y[i].b || x[i].c !== y[i].c) result.changed++;
      else if (x[i].cycle !== y[i].cycle) {
        result.moved++;
        result.furthest = Math.max(result.furthest, Math.abs(y[i].cycle - x[i].cycle));
      }
    }
  }
  return result;
}

function compare(sketch) {
  const program = loadProgram(sketch);
  const [a, b] = ['original', 'patched'].map(
    (name) => new Machine(program.chip, program.flash, program.stimulus, loadVariant(name)),
  );
  let first = 0;
  // Both run to the same cycle; once they have parted they may need a different
  // number of instructions.
  for (;;) {
    const goA = a.cpu.cycles < program.runCycles;
    const goB = b.cpu.cycles < program.runCycles;
    if (!goA && !goB) break;
    if (goA) a.step();
    if (goB) b.step();
    if (!first && !sameState(a, b)) first = a.instructions;
  }
  return { name: sketch.name, first, instructions: a.instructions, pins: pinChanges(a, b), events: [a.events.length, b.events.length] };
}

const results = comparisonSet().map(compare);
const rows = results.map((r) => {
  const p = r.pins;
  return r.first
    ? `| \`${r.name}\` | ${r.first} | ${p.moved} of ${p.total} | ${p.furthest} | ${p.changed} | ${p.missing} |`
    : null;
});
const equal = results.filter((r) => !r.first).map((r) => `\`${r.name}\``);
const table = [
  '| Sketch | First instruction that differs | Pin changes moved | Furthest (cycles) | Pin changes with another value | Pin changes more or fewer |',
  '|---|---|---|---|---|---|',
  ...rows.filter(Boolean),
  '',
  `No difference after any instruction: ${equal.join(', ') || 'none'}.`,
].join('\n');
console.log(table);

const readme = path.join(ORACLE, 'README.md');
if (process.argv.includes('--write') || process.argv.includes('--check')) {
  const text = fs.readFileSync(readme, 'utf8');
  const a = text.indexOf(BEGIN);
  const b = text.indexOf(END);
  if (a < 0 || b < a) throw new Error('README.md has no variants markers');
  const next = text.slice(0, a + BEGIN.length) + '\n' + table + '\n' + text.slice(b);
  if (process.argv.includes('--write')) fs.writeFileSync(readme, next);
  else if (next !== text) {
    console.error('the table in README.md is out of date: node variants.mjs --write');
    process.exit(1);
  }
}
