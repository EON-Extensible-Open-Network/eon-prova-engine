// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Says where two records differ, in terms a person can act on.

import { EV_NAME } from './format.mjs';

const hex = (v, n = 2) => '0x' + v.toString(16).padStart(n, '0');
const show = (e) =>
  e ? `${EV_NAME[e.kind]} at cycle ${e.cycle} (a=${e.a} b=${e.b} c=${e.c} d=${e.d})` : '(none)';

export function firstDifferences(expected, actual) {
  const out = [];
  if (!expected.firmwareSha256.equals(Buffer.from(actual.firmwareSha256))) out.push('different firmware');
  const sameStim = expected.sections.STIM.equals(actual.sections.STIM) &&
    expected.sections.DEVS.equals(actual.sections.DEVS);
  if (!sameStim) out.push('different stimulus');
  const n = Math.max(expected.blocks.length, actual.blocks.length);
  for (let i = 0; i < n; i++) {
    const a = expected.blocks[i];
    const b = actual.blocks[i];
    if (!a || !b || a.hash !== b.hash || a.cycles !== b.cycles) {
      const size = expected.every * expected.block;
      out.push(`state: first differing block ${i}, instructions ${i * size + 1}..${(i + 1) * size}`);
      break;
    }
  }
  const events = Math.max(expected.events.length, actual.events.length);
  for (let i = 0; i < events; i++) {
    const a = expected.events[i];
    const b = actual.events[i];
    if (!a || !b || show(a) !== show(b)) {
      out.push(`event ${i}: expected ${show(a)}, got ${show(b)}`);
      break;
    }
  }
  const f = expected.final;
  const g = actual.final;
  for (const key of ['instructions', 'cycles', 'pc']) {
    if (f[key] !== g[key]) out.push(`final ${key}: expected ${f[key]}, got ${g[key]}`);
  }
  const bytes = [];
  for (let i = 0; i < Math.max(f.data.length, g.data.length); i++) {
    if (f.data[i] !== g.data[i]) bytes.push(`${hex(i, 4)}: ${hex(f.data[i] ?? 0)} -> ${hex(g.data[i] ?? 0)}`);
  }
  if (bytes.length) out.push(`final data: ${bytes.length} bytes differ, first ${bytes.slice(0, 8).join(', ')}`);
  if (!f.eeprom.equals(Buffer.from(g.eeprom))) out.push('final EEPROM differs');
  return out;
}
