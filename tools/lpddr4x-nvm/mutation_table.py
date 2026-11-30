#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Renders the result of tools/lpddr4x-nvm/mutate.sh (a tsv: rule, spec, status, killed-by / limit) as the per-rule table of
docs/ref/lpddr4x-nvm/mutation-report.md and prints the totals.

  tools/lpddr4x-nvm/mutation_table.py <results.tsv>

Cell letters: K = killed by the CHK suite (tests/chk), F = killed by another suite (exact / kat / smoke / scenario), S = survived, - = the limit was
never evaluated (na), e = equivalent by construction (the arm of the limit that was offset is absent, 0: +-1 of nothing cannot change a verdict that
no test exercises, and the mutant is explained, not counted as unexplained). A cell is `+1/-1`. The final line counts the unexplained survivors."""
import collections
import re
import sys

rows = collections.OrderedDict()
tot = collections.Counter()
unexplained = []
for line in open(sys.argv[1]):
    f = line.rstrip("\n").split("\t")
    if len(f) < 3:
        continue
    name, spec, status = f[0], f[1], f[2]
    by = f[3] if len(f) > 3 else ""
    _, _, arm, delta = spec.split(":")
    if status == "killed":
        c = "K"
    elif status == "killed-stage2":
        c = "F"
    elif status == "survived":
        m = re.search(r"ps=(-?\d+) nck=(-?\d+)", by)
        absent = m and ((arm == "ps" and int(m.group(1)) == 0) or (arm == "nck" and int(m.group(2)) == 0))
        if absent:
            c = "e"
            status = "equivalent"
        else:
            c = "S"
            unexplained.append((name, spec, by))
    else:
        c = "-"
    tot[status] += 1
    rows.setdefault(name, {})[(arm, delta)] = c
for name in sorted(rows, key=str.lower):
    r = rows[name]
    cell = lambda a: "{}/{}".format(r.get((a, "+1"), "?"), r.get((a, "-1"), "?"))
    print(f"| {name} | {cell('nck')} | {cell('ps')} |")
print(file=sys.stderr)
print("mutants:", sum(tot.values()), dict(tot), file=sys.stderr)
print("unexplained survivors:", len(unexplained), file=sys.stderr)
for u in unexplained:
    print("  ", *u, file=sys.stderr)
