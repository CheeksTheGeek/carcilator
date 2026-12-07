#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Copy the citation of every timing row into the rule registry: for each rule of crates/gddr5x/src/rules.rs that a row of
docs/ref/gddr5x/timing.toml names, the rule's source string is the citation of the FIRST row naming it (one source of truth: the generator
tools/gddr5/gen_timing.py). A Rust test (tests/kat.rs `rule_citations_match_the_timing_rows_and_name_rows`) fails when the two drift apart.

Usage: python3 -I tools/gddr5x/sync_rule_cites.py <repo root>
"""
import re
import sys
import tomllib

root = sys.argv[1]
rows = tomllib.load(open(f"{root}/docs/ref/gddr5x/timing.toml", "rb"))["param"]
first = {}
for r in rows:
    if r["rule"] not in ("output", "info") and r["rule"] not in first:
        first[r["rule"]] = r["cite"]
path = f"{root}/crates/gddr5x/src/rules.rs"
s = open(path).read()
n = 0
for rule, cite in first.items():
    pat = re.compile(r'(    ' + re.escape(rule) + r' => \("[^"]*", )"[^"]*"(\),)')
    if len(pat.findall(s)) != 1:
        sys.exit(f"sync_rule_cites: rule {rule} not found exactly once in rules.rs")
    s = pat.sub(lambda m: m.group(1) + '"' + cite.replace('"', '\\"') + '"' + m.group(2), s)
    n += 1
open(path, "w").write(s)
print(f"{n} rule citations synchronised")
