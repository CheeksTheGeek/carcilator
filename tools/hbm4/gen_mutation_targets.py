#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Writes tools/hbm4/mutation-targets.txt: every limit of the HBM4 checker the mutation runner offsets.

Line format: label|sense|spec (`sense` documents what +1 does: min = tighter). `spec` is the HBM4_MUTATE value without its delta
(crates/hbm4/src/mutation.rs): `t:<Timings field>` (every resolved limit: half clocks, ps, pulse counts), `rule:<rule name>` (the final
limit handed to need_hc / need_fs) and `lit:<key>` (literals of the checker)."""
import re
import sys

root = sys.argv[1] if len(sys.argv) > 1 else "."
timing = open(f"{root}/crates/hbm4/src/timing.rs").read()
rules = open(f"{root}/crates/hbm4/src/rules.rs").read()
src = "".join(open(f"{root}/crates/hbm4/src/{f}").read() for f in ("cmd.rs", "ctl.rs", "data.rs", "device.rs", "mr.rs"))

L = []
fields = re.findall(r'"(\w+)"', timing[timing.index("pub const MUTABLE"):])
for f in fields:
    L.append(f"{f}|min|t:{f}")
for m in re.finditer(r'^\s+\w+ => \("([^"]+)", Core,', rules, re.M):
    L.append(f"{m.group(1)}|min|rule:{m.group(1)}")
lits = sorted(set(re.findall(r'self\.lit\("([\w()]+)"', src)))
for k in lits:
    L.append(f"{k}|min|lit:{k}")
open(f"{root}/tools/hbm4/mutation-targets.txt", "w").write("\n".join(L) + "\n")
print(f"{len(fields)} Timings fields, {len(L) - len(fields) - len(lits)} rules, {len(lits)} literals")
