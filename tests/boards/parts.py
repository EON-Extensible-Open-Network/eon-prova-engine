# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 EON contributors
"""The LED of the parts by ngspice: python -B parts.py <ngspice_con.exe> > parts.txt (made with ngspice 47)

The junction has the values of src/parts/led.rs; the pin is 5 V behind 25 ohm. Lines: name, volts at the
pin, amperes through the LED.
"""
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "../../crates/eon-prova-analog/tests/tables"))
from exact import GND, Circuit  # noqa: E402
from ngspice import ask  # noqa: E402

RED, BLUE = 3.3502e-17, 1.3478e-25


def circuits():
    for name, ohms, saturation in [("red-220", 220, RED), ("red-bare", 0, RED), ("red-150", 150, RED),
                                   ("blue-220", 220, BLUE)]:
        c = Circuit(name)
        pin = c.net()
        c.drive(pin, 5.0, 0.04)
        anode = pin
        if ohms:
            anode = c.net()
            c.res(pin, anode, ohms)
        c.diode(anode, GND, saturation, 2.0, rs=12.0)
        yield c


if __name__ == "__main__":
    for c in circuits():
        volts, amps = ask(sys.argv[1], c)
        # The last line of the circuit is the diode.
        print(c.name, repr(volts[0]), repr(amps[-1]))
