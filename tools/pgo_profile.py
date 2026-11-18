#!/usr/bin/env python3
"""Join a `CARC_PROF_CL` map and its `.counts` file into a `CARC_PGO` profile.

Build the model once with `CARC_CLUSTER=1 CARC_PROF_CL=<map>` and run the workload; at exit the
model writes `<map>.counts`. Then `pgo_profile.py <map> > profile.txt` gives one `u<def>_<unit>
<wakes>` line per comb step (a cluster of one step: how many evaluations ran it).
"""
import sys

m = sys.argv[1]
counts = {}
for l in open(m + ".counts"):
    c, r = l.split()[:2]
    counts[int(c)] = int(r)
for l in open(m):
    p = l.split()
    c = int(p[1])
    w = p.index("w")
    units = p[4:w]
    for u in units:
        # a cluster of several steps gives every member the cluster's count (coarse, but a
        # profile of a design too large for `CARC_CLUSTER=1`)
        print(u, counts.get(c, 0))
