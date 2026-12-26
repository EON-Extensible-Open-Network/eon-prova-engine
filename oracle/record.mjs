// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Runs one program on unmodified avr8js and writes its record.
//
//   node record.mjs <sketch name> [options]
//   node record.mjs --hex <file.hex> --stimulus <file.json> [--board uno|mega] [options]
//
//   -o <file>          where the record goes (default build/records/<name>.<variant>.rec)
//   --variant <v>      original (avr8js as published, default) or patched
//   --every <K>        instructions per state hash (default 64; 1 for a precise run)
//   --block <B>        state hashes per committed block hash (default 16)
//   --range <a> <b>    print the state after each instruction a..b (from 1)
//   --full             with --range, also dump the whole data space
//   --serial           print what the program sent on the serial port
//   --corrupt <n:addr> negative control: flip one RAM byte after instruction n

import fs from 'node:fs';
import path from 'node:path';
import { formOf } from './lib/decode.mjs';
import { encodeRecord, EV } from './lib/format.mjs';
import { BOARDS, BUILD, comparisonSet, loadFirmware, loadProgram } from './lib/programs.mjs';
import { run } from './lib/run.mjs';
import { expandStimulus } from './lib/stimulus.mjs';

function parse(argv) {
  const o = { names: [], variant: 'original' };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const next = () => {
      if (i + 1 >= argv.length) throw new Error(`${a} needs a value`);
      return argv[++i];
    };
    const number = () => {
      const v = Number(next());
      if (!Number.isInteger(v) || v < 0) throw new Error(`${a} needs a whole number`);
      return v;
    };
    if (a === '-o') o.out = next();
    else if (a === '--hex') o.hex = next();
    else if (a === '--stimulus') o.stimulus = next();
    else if (a === '--board') o.board = next();
    else if (a === '--variant') o.variant = next();
    else if (a === '--every') o.every = number();
    else if (a === '--block') o.block = number();
    else if (a === '--range') o.range = [number(), number()];
    else if (a === '--full') o.full = true;
    else if (a === '--serial') o.serial = true;
    else if (a === '--corrupt') {
      const [at, address] = next().split(':').map(Number);
      if (!Number.isInteger(at) || !Number.isInteger(address)) throw new Error('--corrupt n:address');
      o.corrupt = { at, address };
    } else if (a.startsWith('-')) throw new Error(`unknown option ${a}`);
    else o.names.push(a);
  }
  return o;
}

const hex = (v, n = 2) => v.toString(16).padStart(n, '0');

function printer([first, last], full) {
  let form;
  let pc;
  let previous;
  return {
    before(m) {
      const i = m.instructions + 1;
      if (i < first || i > last) return;
      pc = m.cpu.pc;
      form = formOf(m.cpu.progMem[pc]);
      previous = m.canonicalData();
    },
    after(m, vector) {
      const i = m.instructions;
      if (i < first || i > last) return;
      const { cpu } = m;
      const data = m.canonicalData();
      const changed = [];
      for (let a = 32; a < data.length; a++) {
        if (data[a] !== previous[a] && a !== 93 && a !== 94 && a !== 95) changed.push(`${hex(a, 4)}=${hex(data[a])}`);
      }
      console.log(
        `#${i} ${hex(pc, 4)} ${form}  -> pc=${hex(cpu.pc >>> 0, 4)} cycles=${cpu.cycles}` +
          ` sreg=${hex(cpu.SREG)} sp=${hex(cpu.SP, 4)} tcnt=[${m.tcnt()}] hash=${hex(m.stateHash(), 8)}` +
          (vector >= 0 ? ` interrupt->${hex(vector, 2)}` : ''),
      );
      console.log('  r0..r31 ' + [...data.subarray(0, 32)].map((b) => hex(b)).join(' '));
      if (changed.length) console.log('  changed ' + changed.join(' '));
      if (full) {
        for (let a = 0; a < data.length; a += 32) {
          console.log(`  ${hex(a, 4)} ${Buffer.from(data.subarray(a, a + 32)).toString('hex')}`);
        }
      }
    },
  };
}

function main() {
  const o = parse(process.argv.slice(2));
  let program;
  if (o.hex) {
    if (!o.stimulus) throw new Error('--hex needs --stimulus');
    const spec = JSON.parse(fs.readFileSync(o.stimulus, 'utf8'));
    const { chip } = BOARDS[o.board ?? spec.board ?? 'uno'];
    program = {
      name: path.basename(o.hex, '.hex'),
      chip,
      ...loadFirmware(o.hex, chip),
      stimulus: expandStimulus(spec),
      runCycles: spec.cycles,
    };
  } else {
    if (o.names.length !== 1) throw new Error('name one sketch, or give --hex and --stimulus');
    program = loadProgram(comparisonSet(o.names)[0]);
  }
  const { record } = run(program, {
    variant: o.variant,
    every: o.every,
    block: o.block,
    corrupt: o.corrupt,
    observe: o.range && printer(o.range, o.full),
  });
  const out = o.out ?? path.join(BUILD, 'records', `${program.name}.${o.variant}.rec`);
  fs.mkdirSync(path.dirname(path.resolve(out)), { recursive: true });
  const bytes = encodeRecord(record);
  fs.writeFileSync(out, bytes);
  const f = record.final;
  console.log(
    `${program.name} (${o.variant}): ${f.instructions} instructions, ${f.cycles} cycles, ${record.events.length} events, ` +
      `final hash ${hex(f.hash, 8)}, ${bytes.length} bytes -> ${out}`,
  );
  if (o.serial) {
    process.stdout.write(Buffer.from(record.events.filter((e) => e.kind === EV.TX).map((e) => e.b)).toString('latin1'));
  }
}

main();
