#!/usr/bin/env python3
"""Make a `CARC_XLIVE` profile from the `CARC_XSPEC` lines of a run.

Build the model once with `CARC_XSPEC_STATS=1` (generation time; the same options as the model the profile is for: the unit
numbers of a replanned design depend on them), run the workload with `CARC_RT_STATS=1 CARC_XSPEC_ALL=1` and keep stderr in <log>.
Then `xlive_profile.py <log> > profile.txt` gives one `u0_<unit> <fast> <four_state>` line per unit of the top Definition: how often the
unit took its fast body through its entry (a unit inlined into a cluster's fast branch is not counted) and how often its four-state
body ran. `CARC_XLIVE=profile.txt` at generation time then isolates the units whose four-state body ran often (`fuse::xlive_profile`).
The output is sorted, so one input gives one file.
"""
import re
import sys

rows = {}
for l in open(sys.argv[1], errors="replace"):
    m = re.match(r"CARC_XSPEC unit=(\d+) fast=(\d+) four_state=(\d+)", l)
    if m:
        rows[int(m.group(1))] = (int(m.group(2)), int(m.group(3)))
for u in sorted(rows):
    print(f"u0_{u} {rows[u][0]} {rows[u][1]}")
