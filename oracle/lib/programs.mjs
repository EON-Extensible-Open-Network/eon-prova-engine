// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// The programs of the comparison set: every folder of ../sketches holds one
// sketch and its stimulus.json.

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseIntelHex } from './intelhex.mjs';
import { CHIPS } from './machine.mjs';
import { expandStimulus } from './stimulus.mjs';

export const ORACLE = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const BUILD = path.join(ORACLE, 'build');
export const RECORDS = path.join(ORACLE, 'records');

export const BOARDS = {
  uno: { fqbn: 'arduino:avr:uno', chip: 'atmega328p' },
  mega: { fqbn: 'arduino:avr:mega', chip: 'atmega2560-cpu' },
};

export const sha256 = (bytes) => crypto.createHash('sha256').update(bytes).digest();

function folders(dir) {
  return fs.existsSync(dir)
    ? fs.readdirSync(dir, { withFileTypes: true }).filter((d) => d.isDirectory()).map((d) => d.name).sort()
    : [];
}

export function sketchList() {
  const list = [];
  for (const set of ['sketches', 'hostile']) {
    for (const name of folders(path.join(ORACLE, set))) {
      const dir = path.join(ORACLE, set, name);
      const specFile = path.join(dir, 'stimulus.json');
      const spec = fs.existsSync(specFile) ? JSON.parse(fs.readFileSync(specFile, 'utf8')) : {};
      list.push({ name, set, dir, spec, board: spec.board ?? 'uno' });
    }
  }
  return list;
}

export function comparisonSet(only) {
  const list = sketchList().filter((p) => p.set === 'sketches');
  if (!only?.length) return list;
  return only.map((name) => {
    const found = list.find((p) => p.name === name);
    if (!found) throw new Error(`no sketch named ${name}`);
    return found;
  });
}

export function loadFirmware(hexPath, chipName) {
  const bytes = fs.readFileSync(hexPath);
  return {
    flash: parseIntelHex(bytes.toString('latin1'), CHIPS[chipName].flashBytes),
    sha256: sha256(bytes),
  };
}

// The hand-written program of ../tiny, which needs no toolchain.
export function tinyProgram() {
  const dir = path.join(ORACLE, 'tiny');
  const spec = JSON.parse(fs.readFileSync(path.join(dir, 'stimulus.json'), 'utf8'));
  return { name: 'tiny', set: 'tiny', dir, spec, board: 'uno', hex: path.join(dir, 'tiny.hex') };
}

export const hexOf = (program) => program.hex ?? path.join(BUILD, `${program.name}.hex`);

export function loadProgram(program) {
  const { chip } = BOARDS[program.board];
  const hex = hexOf(program);
  if (!fs.existsSync(hex)) throw new Error(`${hex} is missing: run node build.mjs first`);
  return {
    name: program.name,
    chip,
    ...loadFirmware(hex, chip),
    stimulus: expandStimulus(program.spec),
    runCycles: program.spec.cycles,
  };
}
