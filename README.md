<!--
SPDX-License-Identifier: AGPL-3.0-or-later
SPDX-FileCopyrightText: 2026 EON contributors
-->

# eon-prova-engine

The simulation of **EON Prova**, an electronics simulator (plan madde 51): a Rust library
with no window, meant to be used alike by the application, the command line and, compiled
to WebAssembly, a browser. How it is put together:
[docs/architecture.md](docs/architecture.md).

**Status: pre-alpha: nothing works yet.** The crate is empty.

## The four repositories

| Repository | What it holds | Licence |
|---|---|---|
| `eon-prova-spec` | The file format contracts | `Apache-2.0` |
| `eon-prova-engine` | The simulation, a library | `AGPL-3.0-or-later` |
| `eon-prova-core` | Project files, import and export, compiling; a library | `AGPL-3.0-or-later` |
| `eon-prova-app` | The desktop window and the command line | `AGPL-3.0-or-later` |

## Checks

```
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --target wasm32-unknown-unknown
```

CI runs these on Windows, Linux and macOS, with `cargo deny check`, `reuse lint` and the
project's invariants.

Licence: [`AGPL-3.0-or-later`](LICENSE).
