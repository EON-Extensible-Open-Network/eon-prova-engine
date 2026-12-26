// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Builds every sketch with the pinned arduino-cli and core into build/, and
// compares the SHA-256 of each .hex with hashes.json.
//
//   node build.mjs [names...]      build and compare
//   node build.mjs --update        build everything and write hashes.json
//   node build.mjs --twice         also build a copy from another folder and compare
//
// arduino-cli is taken from $ARDUINO_CLI and its configuration from
// $ARDUINO_CLI_CONFIG, else from ~/eon-tools/arduino-cli. A configuration file
// is required, so that a person's own Arduino folders are never touched.

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { BOARDS, BUILD, ORACLE, sha256, sketchList } from './lib/programs.mjs';

const pinned = JSON.parse(fs.readFileSync(path.join(ORACLE, 'toolchain.json'), 'utf8'));
const hashesFile = path.join(ORACLE, 'hashes.json');

function tool() {
  const home = path.join(os.homedir(), 'eon-tools', 'arduino-cli');
  const local = path.join(home, 'bin', process.platform === 'win32' ? 'arduino-cli.exe' : 'arduino-cli');
  const cli = process.env.ARDUINO_CLI ?? (fs.existsSync(local) ? local : 'arduino-cli');
  const config = process.env.ARDUINO_CLI_CONFIG ?? path.join(home, 'arduino-cli.yaml');
  if (!fs.existsSync(config)) throw new Error(`no arduino-cli configuration at ${config}: set ARDUINO_CLI_CONFIG`);
  const call = (...args) => execFileSync(cli, [...args, '--config-file', config], { encoding: 'utf8', maxBuffer: 1 << 26 });
  const version = JSON.parse(call('version', '--format', 'json')).VersionString;
  if (version !== pinned.arduinoCli) throw new Error(`arduino-cli ${version}, pinned ${pinned.arduinoCli}`);
  const cores = JSON.parse(call('core', 'list', '--format', 'json')).platforms ?? [];
  const core = cores.find((c) => c.id === pinned.core);
  if (core?.installed_version !== pinned.coreVersion) {
    throw new Error(`core ${pinned.core} ${core?.installed_version ?? 'not installed'}, pinned ${pinned.coreVersion}`);
  }
  return call;
}

function compile(call, program, sketchDir, buildDir) {
  const args = ['compile', '--fqbn', BOARDS[program.board].fqbn, '--build-path', buildDir, '--clean', '--jobs', '2'];
  if (program.spec.linkerFlags) args.push('--build-property', `compiler.c.elf.extra_flags=${program.spec.linkerFlags}`);
  args.push(sketchDir);
  call(...args);
  return fs.readFileSync(path.join(buildDir, `${program.name}.ino.hex`));
}

// A copy of the sketch at another path and depth, built into another folder.
function compileElsewhere(call, program) {
  const root = fs.mkdtempSync(path.join(BUILD, '.again-'));
  try {
    const copy = path.join(root, 'some', 'where', 'else', program.name);
    fs.cpSync(program.dir, copy, { recursive: true });
    return compile(call, program, copy, path.join(root, 'out'));
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
}

function main() {
  const argv = process.argv.slice(2);
  const update = argv.includes('--update');
  const twice = argv.includes('--twice');
  const names = argv.filter((a) => !a.startsWith('--'));
  const all = sketchList();
  const chosen = names.length ? all.filter((p) => names.includes(p.name)) : all;
  if (names.length && chosen.length !== names.length) throw new Error('unknown sketch name');
  if (update && names.length) throw new Error('--update builds everything');

  const call = tool();
  const committed = fs.existsSync(hashesFile) ? JSON.parse(fs.readFileSync(hashesFile, 'utf8')) : {};
  const hashes = {};
  const problems = [];
  fs.mkdirSync(BUILD, { recursive: true });
  for (const program of chosen) {
    const hex = compile(call, program, program.dir, path.join(BUILD, '.work', program.name));
    fs.writeFileSync(path.join(BUILD, `${program.name}.hex`), hex);
    const digest = sha256(hex).toString('hex');
    hashes[program.name] = digest;
    let note = '';
    if (twice) {
      const same = sha256(compileElsewhere(call, program)).toString('hex') === digest;
      note = same ? '  (same from another folder)' : '  (DIFFERS from another folder)';
      if (!same) problems.push(`${program.name}: the build depends on where it runs`);
    }
    if (!update && committed[program.name] !== digest) {
      problems.push(`${program.name}: ${committed[program.name] ? 'hash differs from' : 'missing in'} hashes.json`);
    }
    console.log(`${digest}  ${program.name}.hex${note}`);
  }
  if (!update && !names.length) {
    for (const name of Object.keys(committed)) {
      if (!(name in hashes)) problems.push(`${name}: in hashes.json but there is no such sketch`);
    }
  }
  if (update) {
    fs.writeFileSync(hashesFile, JSON.stringify(hashes, null, 2) + '\n');
    console.log(`wrote ${hashesFile}`);
  }
  for (const p of problems) console.error(p);
  process.exit(problems.length ? 1 : 0);
}

main();
