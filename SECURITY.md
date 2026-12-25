<!--
SPDX-License-Identifier: AGPL-3.0-or-later
SPDX-FileCopyrightText: 2026 EON contributors
-->

# Security

Report privately through GitHub's **Security → Report a vulnerability** on this
repository; the organisation-wide policy is
[`.github/SECURITY.md`](https://github.com/EON-Extensible-Open-Network/.github/blob/main/SECURITY.md).

EON Prova is pre-alpha and nothing works yet. These are the rules it is built to:

- **Project files and firmware are untrusted input.** Opening one must not run anything on
  the computer, write outside what the person chose, or crash the program.
- **A person's code is compiled and run by separate programs, with limits** on time, memory
  and what they can reach.
- **Anything that talks to real hardware is off by default** and asks again in each session.

## Known

- Builds are not signed (plan madde 30, 34). Nothing has been released yet.
