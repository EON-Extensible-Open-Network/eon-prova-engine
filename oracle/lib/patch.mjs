// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

// A strict applier for unified diffs: every context and removed line must be
// exactly where the hunk says. No offsets, no fuzz; anything else throws.

export function parsePatch(text) {
  const files = [];
  let file = null;
  let hunk = null;
  for (const line of text.split('\n')) {
    let m;
    if (hunk && (hunk.oldLeft > 0 || hunk.newLeft > 0)) {
      const mark = line[0];
      if (mark !== ' ' && mark !== '-' && mark !== '+') throw new Error(`bad line in hunk: ${line}`);
      if (mark !== '+') {
        hunk.before.push(line.slice(1));
        hunk.oldLeft--;
      }
      if (mark !== '-') {
        hunk.after.push(line.slice(1));
        hunk.newLeft--;
      }
    } else if ((m = /^\+\+\+ b\/(\S+)$/.exec(line))) {
      file = { path: m[1], hunks: [] };
      files.push(file);
    } else if ((m = /^@@ -(\d+),(\d+) \+(\d+),(\d+) @@/.exec(line))) {
      if (!file) throw new Error('hunk before a file name');
      hunk = { start: Number(m[1]), oldLeft: Number(m[2]), newLeft: Number(m[4]), before: [], after: [] };
      file.hunks.push(hunk);
    }
  }
  if (!files.length || files.some((f) => !f.hunks.length)) throw new Error('no hunk in patch');
  if (files.some((f) => f.hunks.some((h) => h.oldLeft || h.newLeft))) throw new Error('truncated hunk');
  return files;
}

export function applyHunks(source, hunks) {
  const lines = source.split('\n');
  let shift = 0;
  for (const h of hunks) {
    const at = h.start - 1 + shift;
    const found = lines.slice(at, at + h.before.length);
    if (found.length !== h.before.length || found.some((l, i) => l !== h.before[i])) {
      throw new Error(`patch does not apply at line ${h.start}`);
    }
    lines.splice(at, h.before.length, ...h.after);
    shift += h.after.length - h.before.length;
  }
  return lines.join('\n');
}
