# SPDX-License-Identifier: AGPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 EON contributors
"""Random static circuits and their voltages, solved with 60 digits: python exact.py > exact.txt

The equations are written here a second time, from docs/architecture.md, sections 2.2 and 3.1. They have
one solution, so the way to it does not matter: Newton with a limiter, the sources raised in steps.
"""
import math
import random
from decimal import Decimal as D, getcontext

getcontext().prec = 60
VT = D(1.380649e-23 * 300.15 / 1.602176634e-19)
LEAK = D(1e-12)
E = D(math.e)


class Circuit:
    def __init__(self, name):
        self.name, self.nets, self.lines, self.r = name, 0, [], random.Random(name)

    def net(self):
        self.nets += 1
        return self.nets - 1

    def log(self, lo, hi):
        return float("%.6g" % math.exp(self.r.uniform(math.log(lo), math.log(hi))))

    def lin(self, lo, hi):
        return float("%.6g" % self.r.uniform(lo, hi))

    def supply(self):
        return "v%s" % self.r.choice([1.8, 3.3, 5.0, 9.0, 12.0, 24.0, 48.0, 325.0])

    def res(self, a, b, lo, hi=None):
        self.lines.append(("R", a, b, self.log(lo, hi or lo)))

    def switch(self, a, b, closed=True):
        self.lines.append(("S", a, b, 0.01, int(closed)))

    def drive(self, a, volts, siemens):
        self.lines.append(("P", a, volts, siemens))

    def source(self, a, b, volts, ohms=0.0):
        self.lines.append(("V", a, b, volts, ohms))

    def diode(self, a, k, i0, n, bv=0.0, rs=None):
        self.lines.append(("D", a, k, i0, n, rs or self.log(*self.rs), bv))

    rs = (0.01, 10.0)

    def led(self, a, k):
        self.diode(a, k, self.log(1e-30, 1e-14), self.lin(1.3, 3.0))

    def si(self, a, k):
        self.diode(a, k, self.log(1e-15, 1e-8), self.lin(1.0, 2.0))

    def zener(self, a, k):
        self.diode(a, k, 1e-14, self.lin(1.0, 1.5), self.log(1.8, 200.0))

    def any(self, a, k):
        self.r.choice([self.led, self.si, self.zener, lambda a, k: self.zener(k, a)])(a, k)


GND = "v0.0"


def build(family, seed):
    c = Circuit("%s/%d" % (family, seed))
    r, n, coin = c.r, c.net, lambda p: c.r.random() < p
    chain = lambda a, k: [a] + [n() for _ in range(k - 1)] + [GND]
    if family == "ledser":
        l = n()
        c.res(c.supply(), l, 1e-3, 1e6)
        p = chain(l, r.randint(1, 12))
        for a, b in zip(p, p[1:]):
            c.led(b, a) if coin(0.05) else c.led(a, b)
    elif family == "ledpar":
        l = n()
        c.res(c.supply(), l, 1e-3, 1e5)
        for _ in range(r.randint(1, 5)):
            p = chain(l, r.randint(1, 4))
            for a, b in zip(p, p[1:]):
                c.led(a, b) if coin(0.5) else c.si(a, b)
    elif family == "matrix":
        rows, cols = [n() for _ in range(3)], [n() for _ in range(4)]
        for row in rows:
            c.drive(row, 5.0 * r.randint(0, 1), 1 / r.choice([25.0, 220.0]))
        for col in cols:
            c.drive(col, 5.0 * r.randint(0, 1), r.choice([0.0, 0.04]))
        for row in rows:
            for col in cols:
                c.led(row, col)
    elif family == "zener":
        s, l = c.supply(), n()
        c.res(s, l, r.choice([1e-3, 1e-2]))
        p = chain(l, r.randint(1, 4))
        for a, b in zip(p, p[1:]):
            c.zener(b, a) if coin(0.75) else c.zener(a, b)
    elif family == "tied":
        rails, mid = [c.supply() for _ in range(r.randint(2, 6))], n()
        for rail in rails:
            c.switch(rail, mid, coin(0.8))
        for _ in range(r.randint(0, 3)):
            p = n()
            c.source(p, mid, c.lin(-20, 20))
            c.switch(p, rails[1])
            c.any(p, GND)
    elif family == "noground":
        for _ in range(r.randint(1, 2)):
            ns, p = [n() for _ in range(r.randint(2, 6))], n()
            c.source(p, ns[0], c.log(1, 48))
            c.res(p, ns[1], 1e-3, 1e5)
            for _ in range(len(ns) * 2):
                x, y = r.sample(ns, 2)
                c.res(x, y, 1e-2, 1e6) if coin(0.4) else c.switch(x, y) if coin(0.3) else c.any(x, y)
    elif family == "wide":
        ns = [n() for _ in range(r.randint(3, 14))]
        p = [c.supply()] + ns + [GND]
        for a, b in zip(p, p[1:]):
            c.res(a, b, 1e-3, 1e8)
        for _ in ns:
            x, y = r.sample(ns, 2)
            c.res(x, y, 1e-3, 1e8) if coin(0.75) else c.any(x, y)
    elif family == "pot":
        hi = s = c.supply()
        for _ in range(r.randint(1, 5)):
            w, t, at = n(), c.log(100, 1e6), r.choice([0.0, 1.0, 0.5, 1e-6])
            c.res(hi, w, max(t * at, 1e-3))
            c.res(w, GND, max(t * (1 - at), 1e-3))
            r.choice([lambda: c.led(w, GND), lambda: c.led(s, w), lambda: c.res(w, GND, 1, 1e6)])()
            hi = w if coin(0.5) else hi
    elif family == "loops":
        ns = [n() for _ in range(r.randint(3, 12))]
        c.res(c.supply(), ns[0], 1e-3, 1e4)
        for a, b in zip(ns, ns[1:] + ns[:1]):
            c.res(a, b, 1e-3) if coin(0.5) else c.switch(a, b)
        for _ in range(r.randint(1, 4)):
            c.any(r.choice(ns), GND)
        c.res(r.choice(ns), GND, 1, 1e6)
    elif family == "blocked":
        p = [c.supply()] + chain(n(), r.randint(1, 10))
        for a, b in zip(p, p[1:]):
            c.si(b, a) if coin(0.6) else c.led(b, a)
            if b != GND and coin(0.2):
                c.res(b, GND, 1e6, 1e8)
    elif family == "bridges":
        p, q = c.supply(), GND
        for _ in range(r.randint(1, 4)):
            x, y, z, v = n(), n(), n(), n()
            c.res(p, z, 1e-2, 10)
            c.res(q, v, 1e-2, 10)
            for a, k in [(z, x), (v, x), (y, z), (y, v)]:
                c.si(a, k) if coin(0.7) else c.led(a, k)
            c.zener(y, x)
            c.res(x, y, 10, 1e7)
            p, q = r.choice([(x, y), (y, x)])
    elif family == "tinyrs":
        c.rs = (1e-6, 1e-3)
        l = n()
        c.res(c.supply(), l, 1e-3)
        for _ in range(r.randint(1, 4)):
            p = chain(l, r.randint(1, 4))
            for a, b in zip(p, p[1:]):
                c.any(a, b)
    elif family == "schottky":
        ns = [n() for _ in range(r.randint(2, 8))]
        c.res(c.supply(), ns[0], 1e-3, 1e6)
        for _ in range(len(ns) * 3):
            x, y = r.sample(ns + [GND], 2)
            if coin(0.25):
                c.res(x, y, 1, 1e8)
            else:
                c.diode(x, y, c.log(1e-9, 1e-3), c.lin(1, 1.3), c.lin(15, 100) if coin(0.5) else 0.0)
    elif family == "highv":
        v = c.log(100, 1e6) * r.choice([1, -1])
        p = ["v%r" % v] + chain(n(), r.randint(1, 8))
        for a, b in zip(p, p[1:]):
            c.any(a, b)
            if coin(0.4):
                c.any(b, a)
    return c


def lin(rows, b):
    n = len(b)
    left, order = set(range(n)), []
    for _ in range(n):
        best = None
        for j in range(n):
            hit = [(i, abs(rows[i][j])) for i in left if rows[i].get(j)]
            if (j,) in order or not hit or any(o[1] == j for o in order):
                continue
            most = max(h[1] for h in hit)
            for i, v in hit:
                if v > most * D("1e-15"):
                    cost = (len(hit) - 1) * (len(rows[i]) - 1)
                    best = min(best or (cost, i, j), (cost, i, j))
        _, i, j = best
        left.discard(i)
        order.append((i, j))
        for r in left:
            if rows[r].get(j):
                f = rows[r].pop(j) / rows[i][j]
                for k, v in rows[i].items():
                    if k != j:
                        rows[r][k] = rows[r].get(k, D(0)) - f * v
                b[r] -= f * b[i]
    y = [D(0)] * n
    for i, j in reversed(order):
        y[j] = (b[i] - sum(v * y[k] for k, v in rows[i].items() if k != j)) / rows[i][j]
    return y


def solve(c):
    parts, size = [], c.nets
    inner = [l for l in c.lines if l[0] == "D"]
    branch = c.nets + len(inner)
    for l in c.lines:
        if l[0] == "D":
            parts += [("B", l[1], size, D(0), D(l[5]), branch), ("D", size, l[2], D(l[3]), D(l[4]) * VT, D(l[6]))]
            size, branch = size + 1, branch + 1
        elif l[0] in "RV" or (l[0] == "S" and l[4]):
            ohms, volts = (l[4], l[3]) if l[0] == "V" else (l[3], 0)
            parts.append(("B", l[1], l[2], D(volts), D(ohms), branch))
            branch += 1
        elif l[0] == "P" and l[3]:
            parts.append(("B", l[1], "v0", D(l[2]), 1 / D(l[3]), branch))
            branch += 1
    group = list(range(size + 1))

    def root(x):
        x = size if isinstance(x, str) else x
        while group[x] != x:
            x = group[x]
        return x

    for p in parts:
        a, b = root(p[1]), root(p[2])
        group[min(a, b)] = max(a, b)
    refs = {}
    for net in range(size):
        if root(net) != root("v0"):
            refs.setdefault(root(net), net)
    refs = set(refs.values())
    x, last = [D(0)] * branch, [D(0)] * len(parts)

    def newton(scale):
        for _ in range(300):
            rows, f, limited = [{} for _ in x], [D(0)] * branch, False

            def volts(a):
                return D(float(a[1:])) * scale if isinstance(a, str) else x[a]

            def add(i, j, v):
                if not isinstance(i, str) and not isinstance(j, str):
                    rows[i][j] = rows[i].get(j, D(0)) + v

            def flow(i, v):
                if not isinstance(i, str):
                    f[i] += v

            for net in range(size):
                g = LEAK + (1 if net in refs else 0)
                add(net, net, g)
                f[net] += g * x[net]
            for m, p in enumerate(parts):
                a, b = p[1], p[2]
                if p[0] == "B":
                    i = p[5]
                    flow(a, x[i]), flow(b, -x[i])
                    f[i] += volts(a) - volts(b) - p[3] * scale - p[4] * x[i]
                    add(a, i, D(1)), add(b, i, D(-1)), add(i, a, D(1)), add(i, b, D(-1)), add(i, i, -p[4])
                    continue
                i0, nv, bv = p[3:]
                asked = v = volts(a) - volts(b)
                crit = nv * (nv / (D(2).sqrt() * i0)).ln()

                def up(u, old):
                    if u <= crit or abs(u - old) <= 2 * nv:
                        return u
                    if old <= 0:
                        return nv * (u / nv).ln()
                    g = 1 + (u - old) / nv
                    return old + nv * g.ln() if g > 0 else crit

                if bv > 0 and v < min(10 * nv - bv, 0):
                    v = -(up(-(v + bv), -(last[m] + bv)) + bv)
                else:
                    v = up(v, last[m])
                limited |= abs(v - asked) > D("1e-30")
                last[m] = v
                if v >= -3 * nv:
                    e = (v / nv).exp()
                    i, g = i0 * (e - 1), i0 * e / nv
                else:
                    e = (3 * nv / (v * E)) ** 3
                    i, g = -i0 * (1 + e), 3 * i0 * e / v
                i, g = i + LEAK * v, g + LEAK
                if bv > 0:
                    e = D(1e-3) * min((-bv - v) / nv, D(80)).exp()
                    i, g = i - e, g + e / nv
                i += g * (asked - v)
                flow(a, i), flow(b, -i)
                add(a, a, g), add(b, b, g), add(a, b, -g), add(b, a, -g)
            dx = lin(rows, [-v for v in f])
            for k, d in enumerate(dx):
                x[k] += d
            if not limited and max(map(abs, dx)) < D("1e-28"):
                return True
        return False

    at, step = D(0), D(1)
    while at < 1:
        keep = x[:], last[:]
        to = min(at + step, D(1))
        if newton(to):
            at, step = to, step * 2
        else:
            x[:], last[:] = keep
            step /= 4
            assert step > D("1e-9"), c.name
    return [float(v) for v in x[: c.nets]]


def text(at):
    return at if isinstance(at, str) else "n%d" % at


def show(c):
    out = ["circuit %s %d" % (c.name, c.nets)]
    for l in c.lines:
        ends = 1 if l[0] == "P" else 2
        out.append(" ".join([l[0]] + [text(a) for a in l[1 : 1 + ends]] + [repr(v) for v in l[1 + ends :]]))
    return out


FAMILIES = "ledser ledpar matrix zener tied noground wide pot loops blocked bridges tinyrs schottky highv"

if __name__ == "__main__":
    for family in FAMILIES.split():
        for seed in range(6):
            c = build(family, seed)
            print("\n".join(show(c)))
            print("= " + " ".join(map(repr, solve(c))))
