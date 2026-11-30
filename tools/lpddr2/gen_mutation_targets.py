#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate tools/lpddr2/mutation-targets.txt: every limit of the lpddr2 timing checker the mutation hook (crates/lpddr2/src/mutation.rs)
can offset. Format per line: label|sense|LPDDR2_MUTATE spec without the delta (sense: min = +1 is tighter, max = +1 is looser).

* rule:<Rule name>   every `Rule` (src/rules.rs): the final nCK / ps limit handed to Device::need / need_ps / setup / arm_hold (a rule
                     whose check has no limit, e.g. bank_state, reports n/a: the marker is never hit)
* param:<row>:min|max  every timing.toml row the checker resolves (src/timing.rs), per side that exists
* lit:<key>          literals of the checker (refresh count R, burst refresh window count)

Usage: python3 -I tools/lpddr2/gen_mutation_targets.py > tools/lpddr2/mutation-targets.txt
"""
import re
import sys
from pathlib import Path

root = Path(__file__).resolve().parents[2]
rules_rs = (root / "crates/lpddr2/src/rules.rs").read_text()
timing_rs = (root / "crates/lpddr2/src/timing.rs").read_text()

# parameters the model resolves but never checks: device output guarantees / clock statistics (rules.rs classify_param)
NOT_LIMITS = {"tINIT5", "tCK(avg)"}

out = ["# label|sense of the +1 offset (min: +1 = tighter, max: +1 = looser)|LPDDR2_MUTATE spec without the delta"]

names = re.findall(r'^\s+\w+ => \("([^"]+)", (?:Core|Overlay),', rules_rs, re.M)
for n in names:
    out.append(f"{n}|min|rule:{n}")

rows = []
for side, pat in (("min", r'min\("([^"]+)"\)'), ("max", r'max\("([^"]+)"\)')):
    for m in re.finditer(pat, timing_rs):
        rows.append((m.group(1), side))
# rows built with format!("tRCD({g})") etc.: the Typ grade is what the tests use
for base in ("tRCD", "tRPpb", "tRPab4", "tRPab8"):
    rows.append((f"{base}(Typ)", "min"))
for lit in ("tRCD(NVM)", "tRRD(NVM)", "tRC(NVM)", "tRAS(NVM)"):
    rows.append((lit, "min"))
seen = set()
for r, s in rows:
    if "{" in r or (r, s) in seen or r in NOT_LIMITS:
        continue
    seen.add((r, s))
    out.append(f"{r} {s}|{s}|param:{r}:{s}")
for lit in ("R", "REFBW"):
    out.append(f"lit {lit}|min|lit:{lit}")
print("\n".join(out))
sys.stderr.write(f"{len(out) - 1} targets\n")
