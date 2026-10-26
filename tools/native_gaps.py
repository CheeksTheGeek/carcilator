#!/usr/bin/env python3
"""Rank the native generator's gaps.

Input: the verdict file written by `xtask regress --native-check <file>` (lines
`<test>\t<verdict>`, one per verilate step; a test with several steps is OK only if every step
is) and docs/regress-status-v2.tsv (the interpreter's status). Output: docs/native-gaps.tsv.

Only tests whose interpreter run passes are ranked (the native generator must accept every
design the interpreter handles). A test that reached no generator call (front-end-only tests,
tests that bring their own C++ harness) is listed as `n/a` and left out of the ratio.

usage: native_gaps.py <verdicts> [out.tsv]
"""
import re
import sys
from collections import defaultdict


def norm(reason):
    r = reason.strip()
    # The hierarchy emitter is the last resort: its reason is the one that remains.
    if "(hier: " in r:
        r = r.rsplit("(hier: ", 1)[1].rstrip(")")
    r = r.replace("UNSUPPORTED: ", "").replace("unsupported by the native generator: ", "")
    r = re.sub(r"`[^`]*`", "`?`", r)
    # Debug dumps of CIR values: keep the leading type/variant name only.
    r = re.sub(r"\{[^{}]*\}", "{..}", r)
    r = re.sub(r"\([^()]*\)", "(..)", r)
    r = re.sub(r"\([^()]*\)", "(..)", r)
    r = re.sub(r"\d+", "#", r)
    return r[:160]


def main():
    verdict_file = sys.argv[1]
    out = sys.argv[2] if len(sys.argv) > 2 else "docs/native-gaps.tsv"
    status = {}
    with open("docs/regress-status-v2.tsv") as f:
        for l in f:
            if l.startswith("#") or l.startswith("test\t"):
                continue
            p = l.rstrip("\n").split("\t")
            if len(p) >= 3:
                status[p[0]] = p[2]
    per = defaultdict(list)
    with open(verdict_file) as f:
        for l in f:
            t, _, v = l.rstrip("\n").partition("\t")
            per[t].append(v)
    ok = []
    bad = defaultdict(list)
    na = []
    for t, s in sorted(status.items()):
        if s != "pass":
            continue
        vs = per.get(t)
        if not vs:
            na.append(t)
            continue
        firsts = [v for v in vs if v != "OK"]
        if not firsts:
            ok.append(t)
        else:
            bad[norm(firsts[0])].append(t)
    n_bad = sum(len(v) for v in bad.values())
    with open(out, "w") as f:
        f.write("# native generator verdicts for the tests whose --interp run passes\n")
        f.write(f"# interp-pass tests: {len(ok) + n_bad + len(na)}\n")
        f.write(f"# reached the generator: {len(ok) + n_bad}\n")
        f.write(f"# accepted (OK): {len(ok)}\n")
        f.write(f"# unsupported: {n_bad}\n")
        f.write(f"# n/a (no generator call: front-end-only, own C++ harness): {len(na)}\n")
        f.write("count\treason\ttests\n")
        for r, ts in sorted(bad.items(), key=lambda kv: (-len(kv[1]), kv[0])):
            f.write(f"{len(ts)}\t{r}\t{' '.join(ts)}\n")
    print(
        f"interp-pass {len(ok) + n_bad + len(na)}; generator reached {len(ok) + n_bad}: "
        f"accepted {len(ok)}, unsupported {n_bad}; n/a {len(na)}"
    )
    for r, ts in sorted(bad.items(), key=lambda kv: -len(kv[1]))[:25]:
        print(f"{len(ts):5d}  {r}")


main()
