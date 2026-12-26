// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors
//
// Runs the circuit of the native test 100 times in WebAssembly and compares every trace hash with the
// native one. Exits with 1 on a difference. Build the module first (Cargo.toml says how).

import { readFile } from 'node:fs/promises';

const built = new URL('target/wasm32-unknown-unknown/release/eon_prova_wasm_check.wasm', import.meta.url);
const { instance } = await WebAssembly.instantiate(await readFile(process.argv[2] ?? built), {});
const hex = (value) => '0x' + BigInt.asUintN(64, value).toString(16).padStart(16, '0');

let failed = false;
// The boards 100 times; a run with an island as often; the solver alone once.
for (const [name, expectedOf, runOf, runs] of [
  ['boards', 'expected_hash', 'one_run', 100],
  ['island', 'expected_island_hash', 'island_run', 100],
  ['solver', 'expected_solver_hash', 'solver_run', 1],
]) {
  const expected = hex(instance.exports[expectedOf]());
  let different = 0;
  let first = '';
  for (let run = 0; run < runs; run++) {
    const hash = hex(instance.exports[runOf]());
    if (hash !== expected) {
      different++;
      first ||= `, first in run ${run}: ${hash}`;
    }
  }
  const result = different ? `${different} differ${first}` : 'all equal';
  console.log(`wasm-check: ${name}, ${runs} runs, hash ${expected}, ${result}, Node ${process.version}`);
  failed ||= different > 0;
}
process.exitCode = failed ? 1 : 0;
