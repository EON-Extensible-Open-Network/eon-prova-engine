// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 EON contributors

//! Circuits with a formula.

use super::*;
use eon_prova_analog::{Held, THERMAL_VOLTS};

/// W with W·e^W = exp(ln z), by Newton on W + ln W = ln z.
fn lambert_of_exp(ln_z: f64) -> f64 {
    let mut w = if ln_z > 1.0 { ln_z } else { libm::exp(ln_z) };
    for _ in 0..100 {
        w -= (w + libm::log(w) - ln_z) * w / (1.0 + w);
    }
    w
}

/// Amperes through a resistance and a junction in series at `volts`.
fn led_amps(volts: f64, ohms: f64, model: &Junction) -> f64 {
    let nvt = model.emission * THERMAL_VOLTS;
    let rise = model.saturation * (ohms + model.ohms) / nvt;
    let w = lambert_of_exp(libm::log(rise) + volts / nvt + rise);
    w * nvt / (ohms + model.ohms) - model.saturation
}

#[test]
fn divider() {
    let five = Node::Fixed(5.0);
    let s = solved(
        1,
        vec![
            resistor(five, net(0), 1000.0),
            resistor(net(0), GROUND, 2200.0),
        ],
    );
    near(s.volts[0], 5.0 * 2200.0 / 3200.0, 1e-8);
    near(s.amps[0], 5.0 / 3200.0, 1e-8);
    near(s.amps[1], s.amps[0], 1e-8);
    assert_eq!(s.held, [Held::Firmly]);
}

#[test]
fn bridge() {
    // 1k and 2k beside 2k and 1k, 500 ohms across
    let top = Node::Fixed(9.0);
    let s = solved(
        2,
        vec![
            resistor(top, net(0), 1e3),
            resistor(net(0), GROUND, 2e3),
            resistor(top, net(1), 2e3),
            resistor(net(1), GROUND, 1e3),
            resistor(net(0), net(1), 500.0),
        ],
    );
    // Thevenin: 3 V behind 4/3 kilohms
    let amps = 3.0 / (4000.0 / 3.0 + 500.0);
    near(s.amps[4], amps, 1e-7);
    near(s.volts[0] + s.volts[1], 9.0, 1e-8);
    near(s.volts[0] - s.volts[1], amps * 500.0, 1e-7);
}

#[test]
fn led_behind_a_resistor() {
    for (volts, ohms) in [
        (5.0, 220.0),
        (5.0, 1e4),
        (3.3, 47.0),
        (9.0, 1e6),
        (1.5, 220.0),
    ] {
        let s = solved(
            2,
            vec![
                drive(net(0), volts, 0.04),
                resistor(net(0), net(1), ohms),
                diode(net(1), GROUND, LED),
            ],
        );
        let amps = led_amps(volts, ohms + 25.0, &LED);
        // The formula knows nothing of the 10^-12 S to 0 V at each net and across the junction.
        for is in [s.amps[2], s.amps[1], -s.amps[0]] {
            let off = (is - amps).abs();
            assert!(off < 2e-6 * amps + 4e-12 * volts, "{is} instead of {amps}");
        }
        near(s.volts[0], volts - 25.0 * amps, 1e-6);
    }
}

#[test]
fn a_zener_holds_its_voltage() {
    let model = Junction {
        saturation: 1e-14,
        emission: 1.0,
        ohms: 1.0,
        breakdown: Some(5.1),
    };
    let s = solved(
        1,
        vec![
            resistor(Node::Fixed(12.0), net(0), 470.0),
            diode(GROUND, net(0), model),
        ],
    );
    let amps = (12.0 - s.volts[0]) / 470.0;
    let inside = 5.1 + THERMAL_VOLTS * libm::log(amps / 1e-3) + amps;
    near(s.volts[0], inside, 1e-6);
    near(s.amps[1], -amps, 1e-6);
}

#[test]
fn a_battery_without_ground_drives_its_led() {
    let battery = source(net(0), net(2), 3.0, 0.0);
    let s = solved(
        3,
        vec![
            battery,
            resistor(net(0), net(1), 100.0),
            diode(net(1), net(2), LED),
        ],
    );
    near(s.amps[2], led_amps(3.0, 100.0, &LED), 1e-6);
    assert_eq!(s.held, [Held::Not; 3]);
}

#[test]
fn a_net_behind_a_blocked_junction_is_barely_held() {
    let s = solved(2, vec![diode(GROUND, net(0), LED), drive(net(1), 5.0, 0.0)]);
    assert_eq!(s.held, [Held::Barely, Held::Not]);
}

#[test]
fn an_open_switch_carries_nothing_and_a_closed_one_is_ten_milliohms() {
    for closed in [false, true] {
        let s = solved(
            1,
            vec![
                resistor(Node::Fixed(5.0), net(0), 100.0),
                switch(net(0), GROUND, closed),
            ],
        );
        if closed {
            near(s.amps[1], 5.0 / 100.01, 1e-6);
        } else {
            near(s.volts[0], 5.0, 1e-9);
            assert!(s.amps[1].abs() <= 0.0);
        }
    }
}

#[test]
fn no_resistance_is_taken_as_a_milliohm() {
    let s = solved(0, vec![resistor(Node::Fixed(1.0), GROUND, 0.0)]);
    near(s.amps[0], 1000.0, 1e-6);
}
