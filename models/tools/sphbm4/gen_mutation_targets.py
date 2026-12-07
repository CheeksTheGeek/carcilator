#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Writes tools/sphbm4/mutation-targets.txt: every named rule of the SPHBM4 checker the mutation runner offsets (crates/sphbm4/src/mutation.rs).

Line format: label|sense|spec. `spec` is the SPHBM4_MUTATE value without its delta: `rule:<rule name>` (the lower / only limit) or
`rule:<rule name>` with the `:hi` side appended by the runner for the rules listed as two-sided (those whose source calls `adjust_hi`).
A rule whose limit is never consulted in any test (no numeric limit: state, encoding, four-state rules) reports `na`, which the report explains."""
import re
import sys

root = sys.argv[1] if len(sys.argv) > 1 else "."
rules = open(f"{root}/crates/sphbm4/src/rules.rs").read()
src = "".join(open(f"{root}/crates/sphbm4/src/{f}").read() for f in ("chan.rs", "quad.rs", "ieee1500.rs", "mr.rs"))
ids = re.findall(r'^\s{4}(\w+) => \("([^"]+)",', rules, re.M)
hi = set(re.findall(r"adjust_hi\(Rule::(\w+)", src))
L = []
for ident, name in ids:
    L.append(f"{name}|min|rule:{name}")
    if ident in hi:
        L.append(f"{name}(max)|max|rule:{name}:hi")
open(f"{root}/tools/sphbm4/mutation-targets.txt", "w").write("\n".join(L) + "\n")
print(f"{len(ids)} rules, {len(hi)} two-sided")
