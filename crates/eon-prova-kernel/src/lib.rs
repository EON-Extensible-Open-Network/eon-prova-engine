// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! The event kernel of EON Prova (docs/architecture.md, sections 1.2, 2, 4, 5 and 7).
//!
//! It joins chips and parts by nets and decides who acts when. It knows no chip and no part: those come
//! from outside. It reads no clock, file or socket and has no threads, and
//! the order in which parts and wires are given means nothing.

#![cfg_attr(
    not(test),
    expect(dead_code, reason = "the loop that uses all this comes next")
)]

mod net;
mod queue;

pub use net::{Drive, Level, Of, Sense, Source};
pub use queue::Delay;
