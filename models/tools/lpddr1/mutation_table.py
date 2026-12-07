#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Renders the result of tools/lpddr1/mutate.sh (a tsv: name, name:delta, status, killed-by) as the per-limit table of
docs/ref/lpddr1/mutation-report.md and prints the totals.

  tools/lpddr1/mutation_table.py <results.tsv> <mutation-targets.txt>

Cell letters: K = killed by the CHK suite (tests/chk), E = killed by the picosecond-exact suite (tests/exact), F = killed by another suite
(features / kat_tables / api), S = survived, - = the limit was never evaluated (na). A cell is `+1/-1`; the unit is ps for a time limit and clocks
for a clock-count limit (second column)."""
import collections
import sys

units = {}
for line in open(sys.argv[2]):
    if line.startswith("#") or not line.strip():
        continue
    f = line.rstrip("\n").split("|")
    units[f[0]] = f[1]
rows = collections.OrderedDict()
tot = collections.Counter()
for line in open(sys.argv[1]):
    f = line.rstrip("\n").split("\t")
    if len(f) < 3:
        continue
    name, spec, status = f[0], f[1], f[2]
    by = f[3] if len(f) > 3 else ""
    delta = spec.rsplit(":", 1)[1]
    if status == "killed":
        c = "K"
    elif status == "killed-stage2":
        c = "E" if by.startswith("exact::") else "F"
    elif status == "survived":
        c = "S"
    else:
        c = "-"
    tot[status] += 1
    rows.setdefault(name, {})[delta] = c
for name in sorted(rows, key=str.lower):
    r = rows[name]
    print(f"| {name} | {units.get(name, '?')} | {r.get('+1', '?')}/{r.get('-1', '?')} |")
print(file=sys.stderr)
print("mutants:", sum(tot.values()), dict(tot), file=sys.stderr)
