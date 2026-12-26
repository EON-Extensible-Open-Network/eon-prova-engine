// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors
//
// Runs the circuit of the native test 100 times in WebAssembly and compares every trace hash with the
// native one. Exits with 1 on a difference. Build the module first (Cargo.toml says how).

import { readFile } from 'node:fs/promises';

const built = new URL('target/wasm32-unknown-unknown/release/eon_prova_wasm_check.wasm', import.meta.url);
const { instance } = await WebAssembly.instantiate(await readFile(process.argv[2] ?? built), {});
const hex = (value) => '0x' + BigInt.asUintN(64, value).toString(16).padStart(16, '0');

const RUNS = 100;
const expected = hex(instance.exports.expected_hash());
let different = 0;
let first = '';
for (let run = 0; run < RUNS; run++) {
  const hash = hex(instance.exports.one_run());
  if (hash !== expected) {
    different++;
    first ||= `, first in run ${run}: ${hash}`;
  }
}
const result = different ? `${different} differ${first}` : 'all equal';
console.log(`wasm-check: ${RUNS} runs, hash ${expected}, ${result}, Node ${process.version}`);
process.exitCode = different ? 1 : 0;
