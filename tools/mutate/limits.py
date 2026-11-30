#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Inventory of the numeric comparisons of a checker's rule code (the `lit:` limit mutants' scope).

Lists every line of the checker bodies (the `impl Checker` / `impl Tracker` / `impl NetMon` blocks of the funnel files of gen_targets.py) that compares against a number
or a configuration limit: `<` `<=` `>` `>=` `==` `!=` with a literal or a `cfg.` field, shifts, `%`, `count_ones`, `.len()`, `crosses(`,
`is_multiple_of`. A line is `hooked` when it already calls `crate::lim(` (a `lit:` mutant exists), else `open`; the human classification of the open ones
(structural / equivalent / needs a hook) lives in docs/ref/<family>/mutation-report.md.

  tools/mutate/limits.py <crate> [--open]
"""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
FUNNELS = {
    "amba": ["check.rs", "chi.rs", "ace.rs", "ahb/check.rs", "apb.rs", "stream.rs"],
    "wishbone": ["check.rs"],
    "avalon": ["mm/check.rs", "credit.rs", "st.rs", "irq.rs"],
    "tilelink": ["check.rs", "net.rs"],
}
CMP = re.compile(r"(?:[<>]=?|[=!]=)\s*(?:\(?\s*)?(?:0x[0-9a-fA-F_]+|\d+|u?\d+\w*|\w*\.?cfg\.\w+|self\.cfg\.\w+|cfg\.\w+|c\.\w+|depth|max\w*|limit\w*|timeout|t\b)|>>\s*\d+|<<\s*\d+|%\s*\d+|count_ones|crosses\(|is_multiple_of|\.len\(\)\s*[<>]")


def regions(lines):
    """Line ranges (1-based, inclusive) of `impl Checker` / `impl Tracker` / `impl NetMon` blocks (the checker bodies), plus free functions between them."""
    out = []
    i = 0
    while i < len(lines):
        if re.match(r"impl (Checker|Tracker|NetMon)\b", lines[i]):
            depth, j = 0, i
            while j < len(lines):
                depth += lines[j].count("{") - lines[j].count("}")
                if depth == 0 and j > i:
                    break
                j += 1
            out.append((i + 1, j + 1))
            i = j
        i += 1
    return out


def main():
    crate = sys.argv[1]
    only_open = "--open" in sys.argv
    src = os.path.join(ROOT, "crates", crate, "src")
    n_hooked = n_open = 0
    for f in FUNNELS[crate]:
        lines = open(os.path.join(src, f)).read().split("\n")
        end = len(lines)
        for i, l in enumerate(lines):
            if l.strip() == "#[cfg(test)]":
                end = i
                break
        regs = regions(lines[:end])
        for i, l in enumerate(lines[:end], 1):
            if not any(a <= i <= b for a, b in regs):
                continue
            s = l.strip()
            if s.startswith("//") or s.startswith("(Rule::") or s.startswith("pub ") and ":" in s and "(" not in s:
                continue
            if CMP.search(l):
                hooked = "crate::lim(" in l
                n_hooked += hooked
                n_open += not hooked
                if not (only_open and hooked):
                    print("%s:%d|%s|%s" % (f, i, "hooked" if hooked else "open", s[:150]))
    print("# %s: %d hooked, %d open" % (crate, n_hooked, n_open), file=sys.stderr)


main()
