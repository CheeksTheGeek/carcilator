#!/usr/bin/env python3 -I
"""usage: steps.py STEPMAP CLCOUNTS CYCLES [depth]   -> per-engine table of steps run vs steps that changed their output"""
import sys, collections, re
sm, cn, cyc = sys.argv[1], sys.argv[2], int(sys.argv[3])
depth = int(sys.argv[4]) if len(sys.argv) > 4 else 3
runs = {}
for l in open(cn):
    c, r, ch = l.split(); runs[int(c)] = (int(r), int(ch))
chg = {}
for l in open(sm + ".stepc"):
    i, x = l.split(); chg[int(i)] = int(x)
E = collections.defaultdict(lambda: [0, 0, 0, 0, 0, 0])  # steps, measured steps, step-runs, measured step-runs, changed, clusterruns
T = [0] * 6
for l in open(sm):
    p = l.split()
    i, c, nm = int(p[1]), int(p[2]), int(p[3]); name = p[4] if len(p) > 4 else "-"
    k = ".".join(name.split(".")[:depth]) if name != "-" else "(unmeasured)"
    r = runs.get(c, (0, 0))[0]
    e = E[k]
    for t in (e, T):
        t[0] += 1; t[2] += r
        if nm: t[1] += 1; t[3] += r
        t[4] += chg.get(i, 0)
print(f"steps {T[0]} (measured {T[1]}); step runs/cycle {T[2]/cyc:.0f}; measured step runs/cycle {T[3]/cyc:.0f}; changed {T[4]/cyc:.0f} = {100*T[4]/max(T[3],1):.1f}% of measured step runs")
print(f"{'group':64s} {'steps':>7s} {'runs/cyc':>9s} {'meas/cyc':>9s} {'chg/cyc':>9s} {'chg%':>6s}")
for k, e in sorted(E.items(), key=lambda x: -x[1][2])[:int(sys.argv[5]) if len(sys.argv) > 5 else 25]:
    print(f"{k[:64]:64s} {e[0]:7d} {e[2]/cyc:9.0f} {e[3]/cyc:9.0f} {e[4]/cyc:9.0f} {100*e[4]/max(e[3],1):6.1f}")
