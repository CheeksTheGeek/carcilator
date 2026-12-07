#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Renders the result of tools/lpddr4/mutate.sh (a tsv: name, name:unit:delta, status, killed-by) as the per-limit table of
docs/ref/lpddr4/mutation-report.md and prints the totals.

  tools/lpddr4/mutation_table.py <results.tsv>

Cell letters: K = killed by the CHK suite (tests/chk), E = killed by the picosecond-exact suite (tests/exact), F = killed by another suite
(func / kat / smoke), S = survived, - = the limit was never evaluated (na). A cell is `+1/-1`."""
import collections
import sys

rows = collections.OrderedDict()
tot = collections.Counter()
for line in open(sys.argv[1]):
    f = line.rstrip("\n").split("\t")
    if len(f) < 3:
        continue
    name, spec, status = f[0], f[1], f[2]
    by = f[3] if len(f) > 3 else ""
    _, unit, delta = spec.rsplit(":", 2)
    if status == "killed":
        c = "K"
    elif status == "killed-stage2":
        c = "E" if by.startswith("exact::") else "F"
    elif status == "survived":
        c = "S"
    else:
        c = "-"
    tot[status] += 1
    rows.setdefault(name, {})[(unit, delta)] = c
for name in sorted(rows, key=str.lower):
    r = rows[name]
    cell = lambda u: "{}/{}".format(r.get((u, "+1"), "?"), r.get((u, "-1"), "?"))
    print(f"| {name} | {cell('ck')} | {cell('ps')} |")
print(file=sys.stderr)
print("mutants:", sum(tot.values()), dict(tot), file=sys.stderr)
