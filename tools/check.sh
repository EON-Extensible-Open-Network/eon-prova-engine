#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 EON contributors
#
# The rules of this repository that no compiler checks. Runs from the root of the repository, in CI and
# in Git Bash. tools/check-the-checks.sh proves that each rule really fails when it is broken.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
failed=0
fail() {
  echo "::error::$1"
  failed=1
}

manifests=(Cargo.toml)
sources=(src)
for dir in crates/*/; do
  [ -d "$dir" ] || continue
  manifests+=("${dir}Cargo.toml")
  sources+=("${dir}src")
done
[ "${#sources[@]}" -gt 1 ] || fail "no crate found under crates/: this script would check almost nothing"

# No telemetry (madde 36).
if grep -rIn -iE 'telemetry|analytics|sentry|mixpanel|posthog' "${sources[@]}" "${manifests[@]}"; then
  fail "telemetry-shaped code found (madde 36)"
fi

# No GUI dependency.
if grep -nE '^\s*(tauri|wry|tao|winit|gtk|egui|eframe|iced|slint|druid)\b' "${manifests[@]}"; then
  fail "the engine never takes a GUI dependency"
fi

# Libraries only. Benchmarks live in benches/, test programs in tests/.
if grep -nE '^\[\[bin\]\]' "${manifests[@]}"; then fail "the engine has no binary target"; fi
for src in "${sources[@]}"; do
  if [ -e "$src/main.rs" ] || [ -e "$src/bin" ]; then fail "the engine has no binary target: $src"; fi
done

# Same input, same output: no wall clock, no threads, no files, network or environment, and no collection
# whose iteration order changes from run to run. clippy.toml bans the same by path; this also reads what
# a cfg hides from clippy.
if grep -rnE '\b(Instant|SystemTime|HashMap|HashSet)\b|std::(thread|fs|net|env)\b|use std::\{.*\b(thread|fs|net|env)\b' "${sources[@]}"; then
  fail "the engine takes its time and data from its caller only"
fi

# A crate that does not inherit the lints is not linted.
for manifest in "${manifests[@]}"; do
  tr -d '\r' <"$manifest" | grep -A1 -xF '[lints]' | grep -qxF 'workspace = true' ||
    fail "$manifest does not inherit the workspace lints"
done

# Every source file says whose it is and under which licence. REUSE.toml has a fallback for whole
# folders, so `reuse lint` alone would accept a file without a header.
# REUSE-IgnoreStart
while IFS= read -r file; do
  head -n 5 "$file" | grep -q 'SPDX-License-Identifier: ' || fail "no SPDX header: $file"
done < <(find src crates tools oracle bench wasm-check -type d \( -name node_modules -o -name target -o -path oracle/build \) -prune -o \
  -type f \( -name '*.rs' -o -name '*.sh' -o -name '*.mjs' -o -name '*.ts' -o -name '*.toml' -o -name '*.asm' \) -print 2>/dev/null)
# REUSE-IgnoreEnd

# Which crate may use which (docs/architecture.md, section 12). A new crate gets its line here first.
allowed() {
  case "$1" in
    eon-prova-time | eon-prova-avr | eon-prova-avrasm | eon-prova-firmware) echo "" ;;
    eon-prova-analog) echo "eon-prova-time libm" ;;
    eon-prova-kernel) echo "eon-prova-time eon-prova-analog" ;;
    eon-prova-parts) echo "eon-prova-kernel" ;;
    eon-prova-engine) echo "eon-prova-time eon-prova-avr eon-prova-firmware eon-prova-kernel eon-prova-analog eon-prova-parts" ;;
    eon-prova-planted) echo "" ;; # only ever exists in the copy tools/check-the-checks.sh makes
    *) return 1 ;;
  esac
}
for manifest in "${manifests[@]}"; do
  crate=$(tr -d '\r' <"$manifest" | sed -nE 's/^name = "([^"]+)"$/\1/p' | head -n 1)
  if ! may=$(allowed "$crate"); then
    fail "$crate is not in the table of tools/check.sh: say what it may use"
    continue
  fi
  if ! uses=$(cargo tree --quiet -p "$crate" --edges normal --target all --depth 1 --prefix none --format '{p}' | tail -n +2); then
    fail "cargo tree failed for $crate"
    continue
  fi
  while read -r name _; do
    [ -n "$name" ] || continue
    case " $may " in
      *" $name "*) ;;
      *) fail "$crate must not use $name (docs/architecture.md, section 12)" ;;
    esac
  done <<<"$uses"
done

[ "$failed" = 0 ] && echo "check.sh: ${#manifests[@]} crates, every rule holds"
exit "$failed"
