// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Reads a stimulus file (JSON) and expands its shorthands into a flat list of
// events. The expanded list, not the JSON, is what a record carries.

export const STIM = { PIN: 1, RX: 2, ADC: 3, AVCC: 4, AREF: 5 };

// Arduino Uno pin names and port names to [port index (0 B, 1 C, 2 D), bit].
export function pinOf(name) {
  let m;
  if ((m = /^D(\d+)$/.exec(name))) {
    const n = Number(m[1]);
    if (n <= 7) return [2, n];
    if (n <= 13) return [0, n - 8];
  } else if ((m = /^A([0-5])$/.exec(name))) {
    return [1, Number(m[1])];
  } else if ((m = /^P([BCD])([0-7])$/.exec(name))) {
    return ['BCD'.indexOf(m[1]), Number(m[2])];
  }
  throw new Error(`unknown pin ${name}`);
}

function textBytes(value) {
  return typeof value === 'string' ? [...Buffer.from(value, 'latin1')] : value;
}

export function expandStimulus(spec) {
  const out = [];
  const push = (cycle, kind, a, b, c, value = 0) => {
    if (!Number.isInteger(cycle) || cycle < 0) throw new Error(`bad cycle ${cycle}`);
    out.push({ cycle, kind, a, b, c, value, order: out.length });
  };
  for (const e of spec.events ?? []) {
    const at = e.at;
    if (e.pin !== undefined && e.level !== undefined) {
      // A level, optionally repeated: {every, count} toggles the level each time.
      const [port, bit] = pinOf(e.pin);
      const count = e.repeat?.count ?? 1;
      for (let i = 0; i < count; i++) {
        push(at + i * (e.repeat?.every ?? 0), STIM.PIN, port, bit, (e.level ^ (i & 1)) & 1);
      }
    } else if (e.pin !== undefined && e.uart !== undefined) {
      // Asynchronous serial on a pin: 8 data bits, LSB first, one stop bit,
      // `bit` cycles per bit, `gap` idle cycles between bytes.
      const [port, bit] = pinOf(e.pin);
      let t = at;
      for (const byte of textBytes(e.uart)) {
        const levels = [0, ...Array.from({ length: 8 }, (_, i) => (byte >> i) & 1), 1];
        for (const level of levels) {
          push(t, STIM.PIN, port, bit, level);
          t += e.bit;
        }
        t += e.gap ?? e.bit * 4;
      }
    } else if (e.rx !== undefined) {
      // Bytes offered to the USART receiver, one every `gap` cycles.
      textBytes(e.rx).forEach((byte, i) => push(at + i * (e.gap ?? 20000), STIM.RX, 0, 0, byte));
    } else if (e.adc !== undefined) {
      push(at, STIM.ADC, e.adc, 0, 0, e.volts);
    } else if (e.avcc !== undefined) {
      push(at, STIM.AVCC, 0, 0, 0, e.avcc);
    } else if (e.aref !== undefined) {
      push(at, STIM.AREF, 0, 0, 0, e.aref);
    } else {
      throw new Error(`unknown stimulus event ${JSON.stringify(e)}`);
    }
  }
  out.sort((x, y) => x.cycle - y.cycle || x.order - y.order);
  const devices = (spec.twi?.devices ?? []).map((d) => {
    const registers = new Uint8Array(256);
    registers.set(d.registers ?? []);
    return { address: d.address, writeLimit: d.writeLimit ?? 256, registers };
  });
  const spi = { xor: spec.spi?.xor ?? 0xff, answers: spec.spi?.answers ?? [] };
  return { events: out, devices, spi };
}
