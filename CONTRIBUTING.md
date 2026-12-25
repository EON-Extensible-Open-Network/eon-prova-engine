<!--
SPDX-License-Identifier: AGPL-3.0-or-later
SPDX-FileCopyrightText: 2026 EON contributors
-->

# Contributing to EON Prova engine

**Outside contributions are not merged yet.** Paid licences for closed use are planned for
later, and offering them needs a contributor agreement that does not exist yet. Until it
does, please do not send pull requests: they cannot be taken, however good they are.
**Issues and discussion are very welcome** — bug reports, ideas, corrections.

This differs, on purpose, from the organisation-wide guide,
[`.github/CONTRIBUTING.md`](https://github.com/EON-Extensible-Open-Network/.github/blob/main/CONTRIBUTING.md),
which accepts contributions under the DCO alone (plan madde 51). The rest of that guide
applies: Code of Conduct, DCO sign-off (`git commit -s`), Conventional Commits
(`feat(engine): ...`).

## Working rules

- **A bug gets a failing test first**, then a fix of the root cause. No patch over a symptom.
- **The same input always gives the same output.**
- **Ported code keeps its original copyright and licence notice.**
- **No clock, threads, files or network in the engine**, and no collection with a changing
  iteration order. CI checks it.
- A library, never a window: no GUI dependency, no binary. No telemetry.
