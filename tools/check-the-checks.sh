#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 EON contributors
#
# A check that never fails checks nothing. This plants one violation of each rule in a crate of a copy of
# the tree and demands that the check fails, and for the right reason.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
root=$(pwd)
copy=$(mktemp -d)
trap 'rm -rf "$copy"' EXIT
git ls-files -z --cached --others --exclude-standard | tar --null -T - --ignore-failed-read -cf - 2>/dev/null | tar -xf - -C "$copy"
cd "$copy" || exit 2
export CARGO_TARGET_DIR="$root/target/check-the-checks"
crate=crates/eon-prova-planted
bad=0

fresh() { # a small crate that breaks no rule
  rm -rf "$crate" && mkdir -p "$crate/src"
  cat >"$crate/Cargo.toml" <<'TOML'
# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 EON contributors
[package]
name = "eon-prova-planted"
version.workspace = true
edition.workspace = true
license.workspace = true
publish.workspace = true

[lints]
workspace = true

[dependencies]
TOML
  cat >"$crate/src/lib.rs" <<'RUST'
// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Planted.
RUST
}
checks() { bash tools/check.sh 2>&1; }
lints() { cargo clippy --quiet -p eon-prova-planted --all-targets -- -D warnings 2>&1; }

passes() { # what, command
  local out
  if out=$($2); then echo "ok      $1"; else
    echo "WRONG   $1: should pass"
    echo "$out"
    bad=1
  fi
}
fails() { # what, command, text that must be in the output
  local out
  if out=$($2); then
    echo "WRONG   $1: not noticed"
    bad=1
  elif ! grep -qF -- "$3" <<<"$out"; then
    echo "WRONG   $1: failed for another reason than '$3'"
    echo "$out"
    bad=1
  else echo "caught  $1"; fi
  fresh
}
code() { printf '%s\n' "$1" >>"$crate/src/lib.rs"; }

fresh
passes "a crate without a violation (check.sh)" checks
passes "a crate without a violation (clippy)" lints

code '// sends analytics'
fails "telemetry" checks "telemetry-shaped code"
echo 'tauri = "2"' >>"$crate/Cargo.toml"
fails "a GUI dependency" checks "never takes a GUI dependency"
printf '[[bin]]\nname = "planted"\npath = "src/lib.rs"\n' >>"$crate/Cargo.toml"
fails "a binary target in the manifest" checks "no binary target"
cp "$crate/src/lib.rs" "$crate/src/main.rs"
fails "src/main.rs" checks "no binary target: crates/eon-prova-planted/src"
code '#[cfg(windows)] fn now() -> std::time::Instant { std::time::Instant::now() }'
fails "a wall clock behind a cfg" checks "takes its time and data from its caller"
code 'pub fn read() -> Vec<u8> { std::fs::read("x").unwrap_or_default() }'
fails "a file" checks "takes its time and data from its caller"
sed -i '/^\[lints\]/,/^workspace = true/d' "$crate/Cargo.toml"
fails "a crate that does not inherit the lints" checks "does not inherit the workspace lints"
printf '//! Planted.\n' >"$crate/src/lib.rs"
fails "a file without an SPDX header" checks "no SPDX header: crates/eon-prova-planted/src/lib.rs"
mkdir -p bench/src && printf '//! Planted.\n' >bench/src/planted.rs
fails "a file without an SPDX header in bench/" checks "no SPDX header: bench/src/planted.rs"
rm bench/src/planted.rs
mkdir -p wasm-check/src && printf '//! Planted.\n' >wasm-check/src/planted.rs
fails "a file without an SPDX header in wasm-check/" checks "no SPDX header: wasm-check/src/planted.rs"
rm wasm-check/src/planted.rs
echo 'eon-prova-engine = { path = "../.." }' >>"$crate/Cargo.toml"
fails "a dependency against the arrows" checks "eon-prova-planted must not use eon-prova-engine"
sed -i 's/^name = .*/name = "eon-prova-unknown"/' "$crate/Cargo.toml"
fails "a crate nobody described" checks "is not in the table"

code 'pub fn f() -> usize { std::collections::HashMap::<u8, u8>::new().len() }'
fails "HashMap (clippy)" lints "disallowed type"
code 'pub fn f() -> std::time::Instant { std::time::Instant::now() }'
fails "Instant (clippy)" lints "disallowed type"
code 'pub fn f(x: f64) -> f64 { x.sin() }'
fails "f64::sin (clippy)" lints "disallowed method"
code 'pub fn f(x: f64) -> f64 { x.mul_add(x, 1.0) }'
fails "mul_add (clippy)" lints "disallowed method"
code 'pub fn f() -> std::rc::Rc<u8> { std::rc::Rc::new(1) }'
fails "a shared pointer (clippy)" lints "disallowed type"
code 'pub fn f(x: Option<u8>) -> u8 { x.unwrap() }'
fails "unwrap (clippy)" lints "used \`unwrap()\`"
code 'pub fn f(x: &u8) -> u8 { unsafe { *std::ptr::from_ref(x) } }'
fails "unsafe" lints "usage of an \`unsafe\` block"

[ "$bad" = 0 ] && echo "check-the-checks.sh: every planted violation was caught"
exit "$bad"
