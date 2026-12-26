// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// The record file, version 1. Little endian throughout. See ../README.md.

export const MAGIC = 'EONPREC\0';
export const VERSION = 1;
export const EVENT_SIZE = 16;
export const STIM_SIZE = 24;
export const HEADER_SIZE = 76; // followed by PATCH_SIZE bytes for each patch
export const PATCH_SIZE = 36;

export const EV = {
  PORT: 1, TX: 2, RX_OFFER: 3, RX_DONE: 4, SPI_START: 5, SPI_DONE: 6,
  TWI_START: 7, TWI_CONNECT: 8, TWI_WRITE: 9, TWI_READ: 10, TWI_STOP: 11,
  ADC_START: 12, ADC_DONE: 13, EE_READ: 14, EE_ERASE: 15, EE_WRITE: 16, WDT_RESET: 17,
};
export const EV_NAME = Object.fromEntries(Object.entries(EV).map(([k, v]) => [v, k]));

class Writer {
  constructor() {
    this.parts = [];
  }
  u8(v) { this.parts.push(Buffer.from([v & 255])); }
  u16(v) { const b = Buffer.alloc(2); b.writeUInt16LE(v & 0xffff); this.parts.push(b); }
  u32(v) { const b = Buffer.alloc(4); b.writeUInt32LE(v >>> 0); this.parts.push(b); }
  u64(v) { const b = Buffer.alloc(8); b.writeBigUInt64LE(BigInt(v)); this.parts.push(b); }
  f64(v) { const b = Buffer.alloc(8); b.writeDoubleLE(v); this.parts.push(b); }
  bytes(v) { this.parts.push(Buffer.from(v)); }
  done() { return Buffer.concat(this.parts); }
}

function section(tag, body) {
  const w = new Writer();
  w.bytes(Buffer.from(tag, 'latin1'));
  w.u32(body.length);
  w.bytes(body);
  return w.done();
}

export function encodeRecord(r) {
  const head = new Writer();
  head.bytes(Buffer.from(MAGIC, 'latin1'));
  head.u16(VERSION);
  head.u16(r.chip);
  head.u32(r.every);
  head.u32(r.block);
  head.u32(r.dataLen);
  head.u64(r.clockHz);
  head.u64(r.runCycles);
  head.bytes(r.firmwareSha256);
  head.u8(r.timers);
  head.u8(r.variant);
  head.u8(r.patches.length);
  head.u8(0);
  for (const p of r.patches) {
    head.u32(p.number);
    head.bytes(p.sha256);
  }

  const stim = new Writer();
  stim.u32(r.stimulus.events.length);
  for (const e of r.stimulus.events) {
    stim.u64(e.cycle);
    stim.u8(e.kind);
    stim.u8(e.a);
    stim.u8(e.b);
    stim.u8(e.c);
    stim.u32(0);
    stim.f64(e.value);
  }

  const devs = new Writer();
  devs.u8(r.stimulus.devices.length);
  for (const d of r.stimulus.devices) {
    devs.u8(d.address);
    devs.u16(d.writeLimit);
    devs.bytes(d.registers);
  }
  devs.u8(r.stimulus.spi.xor);
  devs.u32(r.stimulus.spi.answers.length);
  devs.bytes(r.stimulus.spi.answers);

  const blks = new Writer();
  blks.u32(r.blocks.length);
  for (const b of r.blocks) {
    blks.u32(b.hash);
    blks.u32(b.last);
    blks.u64(b.cycles);
  }

  const events = Buffer.alloc(4 + r.events.length * EVENT_SIZE);
  events.writeUInt32LE(r.events.length, 0);
  r.events.forEach((e, i) => {
    const o = 4 + i * EVENT_SIZE;
    events.writeBigUInt64LE(BigInt(e.cycle), o);
    events[o + 8] = e.kind;
    events[o + 9] = e.a;
    events[o + 10] = e.b;
    events[o + 11] = e.c;
    events.writeUInt32LE(e.d >>> 0, o + 12);
  });

  const f = r.final;
  const finl = new Writer();
  finl.u64(f.instructions);
  finl.u64(f.cycles);
  finl.u32(f.pc);
  finl.u32(f.hash);
  for (const t of f.tcnt) finl.u16(t);
  finl.u32(f.data.length);
  finl.bytes(f.data);
  finl.u32(f.eeprom.length);
  finl.bytes(f.eeprom);

  return Buffer.concat([
    head.done(),
    section('STIM', stim.done()),
    section('DEVS', devs.done()),
    section('BLKS', blks.done()),
    section('EVNT', events),
    section('FINL', finl.done()),
  ]);
}

export function decodeRecord(buf) {
  if (buf.toString('latin1', 0, 8) !== MAGIC) throw new Error('not a record file');
  const u64 = (b, o) => Number(b.readBigUInt64LE(o));
  const r = {
    version: buf.readUInt16LE(8),
    chip: buf.readUInt16LE(10),
    every: buf.readUInt32LE(12),
    block: buf.readUInt32LE(16),
    dataLen: buf.readUInt32LE(20),
    clockHz: u64(buf, 24),
    runCycles: u64(buf, 32),
    firmwareSha256: buf.subarray(40, 72),
    timers: undefined,
  };
  if (r.version !== VERSION) throw new Error(`record version ${r.version}`);
  r.timers = buf[72];
  r.variant = buf[73];
  r.patches = Array.from({ length: buf[74] }, (_, i) => {
    const p = HEADER_SIZE + i * PATCH_SIZE;
    return { number: buf.readUInt32LE(p), sha256: buf.subarray(p + 4, p + 36) };
  });
  let o = HEADER_SIZE + r.patches.length * PATCH_SIZE;
  const sections = {};
  while (o < buf.length) {
    const tag = buf.toString('latin1', o, o + 4);
    const len = buf.readUInt32LE(o + 4);
    sections[tag] = buf.subarray(o + 8, o + 8 + len);
    o += 8 + len;
  }
  const b = sections.BLKS;
  r.blocks = Array.from({ length: b.readUInt32LE(0) }, (_, i) => ({
    hash: b.readUInt32LE(4 + i * 16),
    last: b.readUInt32LE(8 + i * 16),
    cycles: u64(b, 12 + i * 16),
  }));
  const e = sections.EVNT;
  r.events = Array.from({ length: e.readUInt32LE(0) }, (_, i) => {
    const p = 4 + i * EVENT_SIZE;
    return {
      cycle: u64(e, p), kind: e[p + 8], a: e[p + 9], b: e[p + 10], c: e[p + 11],
      d: e.readUInt32LE(p + 12),
    };
  });
  const f = sections.FINL;
  let p = 24;
  const tcnt = [];
  for (let i = 0; i < r.timers; i++, p += 2) tcnt.push(f.readUInt16LE(p));
  const dataLen = f.readUInt32LE(p);
  const data = f.subarray(p + 4, p + 4 + dataLen);
  p += 4 + dataLen;
  r.final = {
    instructions: u64(f, 0), cycles: u64(f, 8), pc: f.readUInt32LE(16), hash: f.readUInt32LE(20),
    tcnt, data, eeprom: f.subarray(p + 4, p + 4 + f.readUInt32LE(p)),
  };
  r.sections = sections;
  return r;
}
