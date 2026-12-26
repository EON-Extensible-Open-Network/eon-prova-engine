// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Names every opcode the way avr8js decodes it. The table is not written by
// hand: the conditions and names are read from the installed decoder, in its
// order, so it cannot disagree with what runs.

import fs from 'node:fs';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);

function loadForms() {
  const file = require.resolve('avr8js/dist/cjs/cpu/instruction.js');
  const source = fs.readFileSync(file, 'utf8');
  const start = source.indexOf('function avrInstruction(');
  const body = source.slice(start);
  const branch = /(?:else )?if \(([^{]*?)\) \{\s*\/\* ([A-Z]+(?:\([A-Z]+\))?)[, ]/g;
  const forms = [];
  for (let m; (m = branch.exec(body)); ) {
    const [, condition, name] = m;
    // Trusted input: the pinned npm package, verified by the lock file.
    forms.push({ name, test: new Function('opcode', `return ${condition};`) });
  }
  return forms;
}

export const FORMS = loadForms();
export const UNDEFINED = '(undefined)';

const cache = new Array(0x10000);
export function formOf(opcode) {
  let name = cache[opcode];
  if (name === undefined) {
    name = FORMS.find((f) => f.test(opcode))?.name ?? UNDEFINED;
    cache[opcode] = name;
  }
  return name;
}
