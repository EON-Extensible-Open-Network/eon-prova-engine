// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Records every sketch with both variants and compares, byte for byte, with the
// committed records. Run node build.mjs first.
//
//   node check.mjs [names...]
//   node check.mjs --update      write records/ (all sketches)

import fs from 'node:fs';
import path from 'node:path';
import { firstDifferences } from './lib/compare.mjs';
import { decodeRecord, encodeRecord } from './lib/format.mjs';
import { comparisonSet, loadProgram, ORACLE, RECORDS } from './lib/programs.mjs';
import { run } from './lib/run.mjs';
import { VARIANTS } from './lib/variant.mjs';

const LIMIT = 5 * 1000 * 1000; // all committed records together

const argv = process.argv.slice(2);
const update = argv.includes('--update');
const names = argv.filter((a) => !a.startsWith('--'));
if (update && names.length) throw new Error('--update records everything');

const committed = JSON.parse(fs.readFileSync(path.join(ORACLE, 'hashes.json'), 'utf8'));
const problems = [];
const wanted = new Set();
let total = 0;
if (update) fs.mkdirSync(RECORDS, { recursive: true });

for (const sketch of comparisonSet(names)) {
  const program = loadProgram(sketch);
  if (program.sha256.toString('hex') !== committed[sketch.name]) {
    problems.push(`${sketch.name}: the .hex is not the one of hashes.json`);
    continue;
  }
  for (const variant of VARIANTS) {
    const file = `${sketch.name}.${variant}.rec`;
    wanted.add(file);
    const { record } = run(program, { variant });
    const bytes = encodeRecord(record);
    total += bytes.length;
    const at = path.join(RECORDS, file);
    let note = 'written';
    if (update) {
      fs.writeFileSync(at, bytes);
    } else if (!fs.existsSync(at)) {
      problems.push(`${file}: no committed record`);
      note = 'MISSING';
    } else if (fs.readFileSync(at).equals(bytes)) {
      note = 'equal';
    } else {
      note = 'DIFFERS';
      const differences = firstDifferences(decodeRecord(fs.readFileSync(at)), decodeRecord(bytes));
      problems.push(`${file}:\n  ${differences.join('\n  ') || 'differs only in bytes not decoded'}`);
    }
    const f = record.final;
    console.log(
      `${file.padEnd(36)} ${String(f.instructions).padStart(8)} instructions ` +
        `${String(record.events.length).padStart(6)} events ${String(bytes.length).padStart(7)} bytes  ${note}`,
    );
  }
}

if (!names.length && fs.existsSync(RECORDS)) {
  for (const file of fs.readdirSync(RECORDS)) {
    if (wanted.has(file)) continue;
    if (update) fs.rmSync(path.join(RECORDS, file));
    else problems.push(`${file}: a record of no sketch`);
  }
}
console.log(`total ${total} bytes`);
if (total > LIMIT) problems.push(`records take ${total} bytes, more than ${LIMIT}`);
for (const p of problems) console.error(p);
process.exit(problems.length ? 1 : 0);
