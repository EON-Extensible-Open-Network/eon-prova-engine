// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// Intel HEX reader for firmware images. Unknown record types are refused.
export function parseIntelHex(text, flashBytes) {
  const flash = new Uint8Array(flashBytes);
  let base = 0;
  let ended = false;
  const lines = text.split(/\r?\n/);
  for (let n = 0; n < lines.length; n++) {
    const line = lines[n].trim();
    if (!line) continue;
    if (ended) throw new Error(`hex line ${n + 1}: data after the end record`);
    if (!/^:([0-9a-fA-F]{2}){5,}$/.test(line)) throw new Error(`hex line ${n + 1}: malformed`);
    const bytes = Buffer.from(line.slice(1), 'hex');
    const count = bytes[0];
    if (bytes.length !== count + 5) throw new Error(`hex line ${n + 1}: wrong length`);
    if (bytes.reduce((a, b) => (a + b) & 255, 0) !== 0) throw new Error(`hex line ${n + 1}: bad checksum`);
    const address = (bytes[1] << 8) | bytes[2];
    const type = bytes[3];
    const data = bytes.subarray(4, 4 + count);
    if (type === 0) {
      const at = base + address;
      if (at + count > flash.length) throw new Error(`hex line ${n + 1}: beyond flash`);
      flash.set(data, at);
    } else if (type === 1) {
      ended = true;
    } else if (type === 2) {
      base = ((data[0] << 8) | data[1]) * 16;
    } else if (type === 4) {
      base = ((data[0] << 8) | data[1]) * 65536;
    } else if (type !== 3 && type !== 5) {
      throw new Error(`hex line ${n + 1}: unknown record type ${type}`);
    }
  }
  if (!ended) throw new Error('hex: no end record');
  return flash;
}
