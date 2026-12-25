// SPDX-License-Identifier: AGPL-3.0-or-later AND MIT
// SPDX-FileCopyrightText: 2026 EON contributors
// SPDX-FileCopyrightText: Uri Shaked and contributors

/// One interrupt source: where its flag and its enable bit are, and where its handler starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interrupt {
    /// Word address of the vector; the lowest one is served first. Below 128.
    pub address: u8,
    pub flag_register: u16,
    pub flag_mask: u8,
    pub enable_register: u16,
    pub enable_mask: u8,
    /// Whether serving it leaves the flag set.
    pub sticky: Sticky,
    /// The interrupt is asked for by a cleared flag (EEPROM ready).
    pub inverse_flag: bool,
}

/// Whether an interrupt stays pending when its handler starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sticky {
    No,
    Yes,
    /// As long as this external interrupt is set to "low level".
    External {
        port: u8,
        pin: u8,
    },
}

impl Interrupt {
    pub(crate) const fn new(
        address: u8,
        (flag_register, flag_mask): (u16, u8),
        (enable_register, enable_mask): (u16, u8),
    ) -> Interrupt {
        Interrupt {
            address,
            flag_register,
            flag_mask,
            enable_register,
            enable_mask,
            sticky: Sticky::No,
            inverse_flag: false,
        }
    }

    pub(crate) const fn sticky(mut self, sticky: Sticky) -> Interrupt {
        self.sticky = sticky;
        self
    }
}
