#!/usr/bin/env python3
"""Check `CARC_SEQCONST` against a measured wake profile (docs/spikes/v8-seqconst.md).

Inputs: the map and `.counts` file of a `CARC_CLUSTER=1 CARC_PROF_CL=<map>` run (made WITHOUT
the pass, so every comb step is its own cluster and the counts are exact per-step wakes) and
the list of constant variables the pass wrote with `CARC_SEQCONST_DUMP=<file>` (lines
`F|K <value> <name>`).

A step whose written variables are all proven constant must never have changed an output (it
may still be run by a changing input and recompute the same constant): a nonzero "changed" count
is a soundness bug. The report also gives the gap, i.e. never-woken steps the pass did not mark
(data-cold logic, not provable from the structure).
"""
import sys

if len(sys.argv) != 4:
    sys.exit("usage: seqconst_check.py <map> <consts> <min-wakes-to-list>")
m, consts, _ = sys.argv[1], sys.argv[2], sys.argv[3]
const_names = {}
for line in open(consts):
    p = line.split(None, 2)
    if len(p) == 3:
        const_names[p[2].strip()] = p[0]
counts = {}
for line in open(m + ".counts"):
    c, runs, changed = line.split()
    counts[int(c)] = (int(runs), int(changed))
steps = never = marked = violations = marked_f = marked_k = 0
gap_never = 0
for line in open(m):
    p = line.split()
    c = int(p[1])
    w = p.index("w")
    written = p[w + 1 :]
    steps += 1
    runs, wakes = counts.get(c, (0, 0))
    if runs == 0:
        never += 1
    if written and all(v in const_names for v in written):
        marked += 1
        kinds = {const_names[v] for v in written}
        if kinds == {"F"}:
            marked_f += 1
        else:
            marked_k += 1
        if wakes > 0:
            violations += 1
            print("VIOLATION changed", wakes, "of", runs, "runs:", line.strip()[:200])
    elif runs == 0:
        gap_never += 1
print(
    f"steps {steps}, never woken {never}, marked constant {marked} "
    f"(all-F {marked_f}, with K {marked_k}), marked but changed an output {violations}, "
    f"never woken and not marked {gap_never}"
)
sys.exit(1 if violations else 0)
