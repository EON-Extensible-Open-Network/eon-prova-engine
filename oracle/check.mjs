// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Records every sketch with both variants and compares, byte for byte, with the
// committed records and their index. Run node build.mjs first. The program of
// tiny/ is recorded with a hash at every instruction.
//
//   node check.mjs [names...]
//   node check.mjs --update      write records/ (all sketches)

import fs from 'node:fs';
import path from 'node:path';
import { firstDifferences } from './lib/compare.mjs';
import { decodeRecord, encodeRecord } from './lib/format.mjs';
import { comparisonSet, hexOf, loadProgram, ORACLE, RECORDS, tinyProgram } from './lib/programs.mjs';
import { run } from './lib/run.mjs';
import { VARIANTS } from './lib/variant.mjs';

const LIMIT = 5 * 1000 * 1000; // all committed records together

const argv = process.argv.slice(2);
const update = argv.includes('--update');
const names = argv.filter((a) => !a.startsWith('--'));
if (update && names.length) throw new Error('--update records everything');

const committed = JSON.parse(fs.readFileSync(path.join(ORACLE, 'hashes.json'), 'utf8'));
const problems = [];
const wanted = new Set(['index.json']);
const index = [];
let total = 0;
if (update) fs.mkdirSync(RECORDS, { recursive: true });

const programs = names.length ? comparisonSet(names) : [...comparisonSet(), tinyProgram()];
for (const sketch of programs) {
  const program = loadProgram(sketch);
  const digest = program.sha256.toString('hex');
  if (sketch.set !== 'tiny' && digest !== committed[sketch.name]) {
    problems.push(`${sketch.name}: the .hex is not the one of hashes.json`);
    continue;
  }
  for (const variant of VARIANTS) {
    const file = `${sketch.name}.${variant}.rec`;
    wanted.add(file);
    const { record } = run(program, { variant, every: sketch.set === 'tiny' ? 1 : undefined });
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
    index.push({
      name: sketch.name,
      chip: program.chip,
      variant,
      file,
      hex: path.relative(RECORDS, hexOf(sketch)).replaceAll('\\', '/'),
      hexSha256: digest,
      instructions: f.instructions,
    });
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
if (!names.length) {
  const at = path.join(RECORDS, 'index.json');
  const text = `[\n${index.map((e) => `  ${JSON.stringify(e)}`).join(',\n')}\n]\n`;
  if (update) fs.writeFileSync(at, text);
  else if (!fs.existsSync(at) || fs.readFileSync(at, 'utf8') !== text) problems.push('index.json differs');
  total += text.length;
}
console.log(`total ${total} bytes`);
if (total > LIMIT) problems.push(`records take ${total} bytes, more than ${LIMIT}`);
for (const p of problems) console.error(p);
process.exit(problems.length ? 1 : 0);
