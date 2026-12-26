# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 EON contributors
"""Voltages and currents by ngspice: python ngspice.py <ngspice_con.exe> > ngspice.txt (made with ngspice 47)

Its own diode model, with the values of the table; no equation of ours is handed over.
"""
import os
import re
import subprocess
import sys
import tempfile

from exact import GND, Circuit, build, show


def by_hand():
    c = Circuit("led-220")
    a, b = c.net(), c.net()
    c.drive(a, 5.0, 0.04)
    c.res(a, b, 220)
    c.diode(b, GND, 1e-20, 1.8, rs=2.0)
    yield c
    c = Circuit("led-without-resistor")
    a = c.net()
    c.drive(a, 5.0, 0.04)
    c.diode(a, GND, 1e-20, 1.8, rs=2.0)
    yield c
    c = Circuit("wheatstone")
    a, b = c.net(), c.net()
    for x, y, ohms in [("v9.0", a, 1e3), (a, GND, 2e3), ("v9.0", b, 2e3), (b, GND, 1e3), (a, b, 500)]:
        c.res(x, y, ohms)
    yield c
    c = Circuit("zener-and-load")
    a = c.net()
    c.res("v12.0", a, 470)
    c.diode(GND, a, 1e-14, 1.0, 5.1, 1.0)
    c.res(a, GND, 2200)
    yield c


def netlist(c):
    out, prints = [c.name], []

    def at(node):
        if isinstance(node, str):
            name = "f" + re.sub(r"\W", "_", node)
            line = "v%s %s 0 %s" % (name, name, node[1:])
            if line not in out:
                out.append(line)
            return name
        prints.append("v(n%d)" % node)
        return "n%d" % node

    for i, l in enumerate(c.lines):
        a, m = at(l[1]), "m%d" % i
        b = at(l[2]) if l[0] != "P" else at("v%r" % l[2])
        out.append("vs%d %s %s 0" % (i, a, m))
        if l[0] in "RS":
            out.append("r%d %s %s %r" % (i, m, b, l[3] if l[0] == "R" or l[4] else 1e15))
        elif l[0] == "V":
            out.append("v%d %s %s %r" % (i, m, b, l[3]))
        elif l[0] == "P":
            out.append("r%d %s %s %r" % (i, m, b, 1 / l[3] if l[3] else 1e15))
        else:
            back = " bv=%r ibv=1e-3" % l[6] if l[6] else ""
            out.append("d%d %s %s d%d" % (i, m, b, i))
            out.append(".model d%d d(is=%r n=%r rs=%r%s)" % (i, l[3], l[4], l[5], back))
    wanted = ["v(n%d)" % n for n in range(c.nets)] + ["i(vs%d)" % i for i in range(len(c.lines))]
    out += [".options reltol=1e-6 vntol=1e-9 abstol=1e-14 gmin=1e-12 temp=27 tnom=27", ".control"]
    out += ["set numdgt=12", "op"] + ["print " + w for w in wanted] + ["quit", ".endc", ".end"]
    return "\n".join(out) + "\n", wanted


def ask(program, c):
    text, wanted = netlist(c)
    with tempfile.TemporaryDirectory() as folder:
        file = os.path.join(folder, "c.cir")
        with open(file, "w") as f:
            f.write(text)
        said = subprocess.run([program, "-b", file], capture_output=True, text=True, timeout=60).stdout
    found = dict(re.findall(r"^(\S+) = (\S+)", said, re.M))
    values = [float(found[w]) for w in wanted]
    return values[: c.nets], values[c.nets :]


# Not among them: chains of blocked junctions (ledser/1, zener/2), where only the leaks of a program decide, and
# those of ngspice are others; and bridges/3, where ngspice finds no operating point. exact.txt has them all.
PICKED = "ledser/4 ledpar/0 ledpar/2 matrix/1 matrix/3 zener/3 wide/1 pot/2 bridges/0 bridges/1 schottky/1"

if __name__ == "__main__":
    circuits = list(by_hand())
    for name in PICKED.split():
        family, seed = name.split("/")
        circuits.append(build(family, int(seed)))
    for c in circuits:
        volts, amps = ask(sys.argv[1], c)
        print("\n".join(show(c)))
        print("= " + " ".join(map(repr, volts)))
        print("~ " + " ".join(map(repr, amps)))
