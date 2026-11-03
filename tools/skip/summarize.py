#!/usr/bin/env python3
"""summarize.py <skip-out> <design cycles>: numbers for docs/skipping.md from inst_skip.py's dump."""
import sys
p, cycles = sys.argv[1], float(sys.argv[2])
if cycles <= 0:
    cycles = float('nan')
se = 0
rows = []
for l in open(p):
    t = l.split()
    if t[0] == "static_evals":
        se = int(t[1])
    elif t[0] == "u":
        us = globals().setdefault("us", [0, 0])
        us[0] += int(t[2])
        us[1] += int(t[3])
    else:
        rows.append((int(t[1]), int(t[3]), int(t[5]), [int(x) for x in t[6:14]], int(t[15]), int(t[16])))
ev = ue = 0
cat = [[0, 0] for _ in range(8)]  # [evals, unit evals] by tv<<2|tb<<1|ch
bycls = {}
for c, u, cl, m, _p0, _p1 in rows:
    for i in range(8):
        cat[i][0] += m[i]
        cat[i][1] += m[i] * u
        ev += m[i]
        ue += m[i] * u
    b = bycls.setdefault(cl, [0, 0, 0, 0])
    b[0] += sum(m)
    b[1] += sum(m) * u
    b[2] += sum(m[i] for i in range(8) if i & 1)  # changed
    b[3] += sum(m[i] * u for i in range(8) if i & 1)
print(f"design cycles {cycles:.0f}; static evals {se} ({se/cycles:.2f}/cycle); clusters {len(rows)}")
print(f"cluster evals {ev} ({ev/cycles:.1f}/cycle); unit evals {ue} ({ue/cycles:.0f}/cycle)")
def pct(x, y): return 100.0 * x / y if y else 0.0
chg = sum(cat[i][0] for i in range(8) if i & 1)
chu = sum(cat[i][1] for i in range(8) if i & 1)
print(f"evals with an output change: {chg} = {pct(chg,ev):.1f}% of evals, {pct(chu,ue):.1f}% of unit evals")
print(f"NO output change (upper bound of any input-sensitivity skip): {pct(ev-chg,ev):.1f}% of evals, {pct(ue-chu,ue):.1f}% of unit evals")
# 4a: no read BIT changed -> skippable by bit masks
nb = sum(cat[i][0] for i in range(8) if not (i & 2))
nbu = sum(cat[i][1] for i in range(8) if not (i & 2))
nv = sum(cat[i][0] for i in range(8) if not (i & 4))
nvu = sum(cat[i][1] for i in range(8) if not (i & 4))
print(f"4a no read variable changed since last exit (stale mark): {pct(nv,ev):.1f}% of evals, {pct(nvu,ue):.1f}% of unit evals")
print(f"4a no read BIT changed since last exit: {pct(nb,ev):.1f}% of evals, {pct(nbu,ue):.1f}% of unit evals")
# must be no output change when no bit read changed (sanity: pure function)
bad = sum(cat[i][0] for i in range(8) if not (i & 2) and (i & 1))
print(f"sanity: evals with no read bit changed but an output change (feedback through own outputs / arrays): {bad}")
ex = sum(cat[i][0] for i in range(8) if (i & 2) and not (i & 1))
exu = sum(cat[i][1] for i in range(8) if (i & 2) and not (i & 1))
print(f"4b headroom: a read bit changed but no output did: {pct(ex,ev):.1f}% of evals, {pct(exu,ue):.1f}% of unit evals")
# 4b: perturbation test on sampled no-change evaluations, scaled by each cluster's no-change evals
est_e = est_u = tested_e = tested_u = 0.0
samp = indep = 0
for c, u, cl, m, p0, p1 in rows:
    nch = sum(m[i] for i in range(8) if not (i & 1))
    samp += p0
    indep += p1
    if p0:
        est_e += nch * p1 / p0
        est_u += nch * u * p1 / p0
        tested_e += nch
        tested_u += nch * u
print(f"4b perturbation test: {samp} sampled no-change evals, {indep} independent of every single changed input ({pct(indep,samp):.1f}%)")
gfrac = indep / samp if samp else 0.0
nonch = ev - chg
nonch_u = ue - chu
print(f"4b estimate (global fraction {pct(indep,samp):.1f}% applied to the testable no-change evals): {pct(tested_e*gfrac,ev):.1f}% of evals, {pct(tested_u*gfrac,ue):.1f}% of unit evals")
print(f"4b estimate (scaled per cluster): taken-path-style skip bound {pct(est_e,ev):.1f}% of evals, {pct(est_u,ue):.1f}% of unit evals (testable clusters cover {pct(tested_e,ev-chg):.1f}% of the no-change evals)")
names = {0: "feeds nothing", 1: "comb readers", 2: "clocked readers only", 3: "comb+clocked", 4: "observers only", 5: "comb+obs", 6: "clk+obs", 7: "all"}
print("by consumer class (trick 5 bound: clocked-readers-only clusters):")
for cl, b in sorted(bycls.items()):
    print(f"  {names.get(cl,cl):24s} evals {b[0]:>10} ({pct(b[0],ev):5.1f}%) unit evals {pct(b[1],ue):5.1f}%  with change {pct(b[2],b[0]):5.1f}%")
if "us" in globals():
    tot = us[0] + us[1]
    print(f"unit level: {tot} unit evaluations, {us[0]} ({pct(us[0],tot):.1f}%) had every input equal to its value at the unit's previous run (skippable by a per-unit dirty bit)")
