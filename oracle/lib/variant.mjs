// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// The two emulators a record can come from: `original` is avr8js as published,
// `patched` is a copy of it with every file of ../patches applied, made under
// build/. node_modules is never written.

import crypto from 'node:crypto';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { applyHunks, parsePatch } from './patch.mjs';

const require = createRequire(import.meta.url);
const ORACLE = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

export const VARIANTS = ['original', 'patched'];

export function patchList() {
  const dir = path.join(ORACLE, 'patches');
  return fs
    .readdirSync(dir)
    .filter((name) => name.endsWith('.patch'))
    .map((name) => {
      const m = /^D(\d+)-[a-z0-9-]+\.patch$/.exec(name);
      if (!m) throw new Error(`patch file name ${name}: expected D<number>-<name>.patch`);
      const text = fs.readFileSync(path.join(dir, name), 'utf8');
      return { number: Number(m[1]), name, text, sha256: crypto.createHash('sha256').update(text).digest() };
    })
    .sort((a, b) => a.number - b.number);
}

function buildPatched(patches) {
  const source = path.dirname(require.resolve('avr8js'));
  const key = crypto.createHash('sha256');
  for (const p of patches) key.update(p.sha256);
  const root = path.join(ORACLE, 'build', `avr8js-patched-${key.digest('hex').slice(0, 16)}`);
  // Made afresh under a name of its own and then moved into place, so that a
  // half-made or altered copy is never loaded.
  const work = `${root}.${process.pid}`;
  fs.rmSync(work, { recursive: true, force: true });
  fs.cpSync(source, path.join(work, 'cjs'), { recursive: true });
  // The copy sits inside this package, which is "type": "module".
  fs.writeFileSync(path.join(work, 'package.json'), '{ "type": "commonjs" }\n');
  for (const patch of patches) {
    for (const file of parsePatch(patch.text)) {
      const target = path.resolve(work, file.path);
      if (!target.startsWith(work + path.sep)) throw new Error(`${patch.name}: path outside the copy`);
      try {
        fs.writeFileSync(target, applyHunks(fs.readFileSync(target, 'utf8'), file.hunks));
      } catch (error) {
        throw new Error(`${patch.name}: ${file.path}: ${error.message}`);
      }
    }
  }
  fs.rmSync(root, { recursive: true, force: true });
  fs.renameSync(work, root);
  return path.join(root, 'cjs', 'index.js');
}

const loaded = new Map();

export function loadVariant(name = 'original') {
  if (!VARIANTS.includes(name)) throw new Error(`unknown variant ${name}: ${VARIANTS.join(' or ')}`);
  let variant = loaded.get(name);
  if (!variant) {
    const patches = name === 'patched' ? patchList() : [];
    if (name === 'patched' && !patches.length) throw new Error('no patches to apply');
    variant = {
      name,
      id: VARIANTS.indexOf(name),
      patches,
      avr8js: require(name === 'patched' ? buildPatched(patches) : 'avr8js'),
    };
    loaded.set(name, variant);
  }
  return variant;
}
