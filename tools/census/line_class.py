#!/usr/bin/env python3 -I
"""Cycle (or instruction) samples of a generated carc-codegen-native binary by statement class (v9-bp2s).

usage: line_class.py PERF_DATA BINARY MAIN_RS

PERF_DATA: `perf record -e cycles:u -c 100000 -o PERF_DATA BINARY ...`; BINARY: the generated crate built with
line tables (`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`, same flags as the measured build); MAIN_RS: its
`src/main.rs`. Every sample is mapped (llvm-symbolizer, inlined frames) to the innermost line of `main.rs`, or, when
the instruction belongs to a runtime helper (`carcilator-rt`: `track::diff`, `track::ne_bytes`, `ptr::copy_nonoverlapping`),
to that helper's file. The generated line is classified by its text: change detection (`track::`, `ne_range`, `diff_t`),
change flags, dirty marks (`s.dm[`, `s.cm[`), wide-vector helpers, array indexing, stores, ALU. Prints the share of each.
"""
import collections
import re
import subprocess
import sys

SYMBOLIZER = "/mnt/bulk/toolchains/llvm-22/bin/llvm-symbolizer"


def samples(data, binary):
    syms = {}
    for line in subprocess.run(["nm", "-n", binary], capture_output=True, text=True).stdout.splitlines():
        p = line.split()
        if len(p) == 3:
            syms[p[2]] = int(p[0], 16)
    out = subprocess.run(["perf", "script", "-i", data, "-F", "ip,sym,symoff"], capture_output=True, text=True).stdout
    addrs = collections.Counter()
    for line in out.splitlines():
        p = line.split(None, 1)
        m = re.match(r"(\S+)\+0x([0-9a-f]+)", p[1].strip()) if len(p) == 2 else None
        if m and m.group(1) in syms:
            addrs[syms[m.group(1)] + int(m.group(2), 16)] += 1
    return addrs


def frames(binary, addrs):
    keys = list(addrs)
    text = "\n".join("0x%x" % a for a in keys) + "\n"
    r = subprocess.run([SYMBOLIZER, "-e", binary, "--inlines", "-demangle=false"], input=text, capture_output=True, text=True)
    for a, blk in zip(keys, r.stdout.split("\n\n")):
        ls = blk.strip("\n").split("\n")
        fr = []
        for j in range(0, len(ls) - 1, 2):
            head, _, _col = ls[j + 1].rpartition(":")
            path, _, line = head.rpartition(":")
            fr.append((ls[j], path, int(line) if line.isdigit() else 0))
        yield addrs[a], fr


def classify(text):
    t = text.strip()
    rules = [
        (r"track::snap|ne_range|diff_t|ne_bytes|ne_all|track::diff", "change detection"),
        (r"\bf\d+ \|=|\bfv\d+", "change flags"),
        (r"s\.(dm|cm)\[", "dirty marks"),
        (r"w_get|w_put|w_ins|w_sel|w_", "wide helpers"),
        (r"s\.g\d+\.v\d+\[", "array index"),
        (r"let (mut )?v\d+", "ALU"),
        (r"s\.g\d+\.v\d+ = |s\.v\d+ = ", "store"),
    ]
    for pat, name in rules:
        if re.search(pat, t):
            return name
    return "other"


def main():
    data, binary, main_rs = sys.argv[1:4]
    src = open(main_rs, errors="replace").read().split("\n")
    addrs = samples(data, binary)
    total = sum(addrs.values())
    share = collections.Counter()
    for n, fr in frames(binary, addrs):
        if fr and not fr[0][1].endswith("main.rs"):
            share["rt:" + fr[0][1].rsplit("/", 1)[-1]] += n
            continue
        line = next((l for _, p, l in fr if p.endswith("main.rs")), 0)
        share[classify(src[line - 1]) if line else "outside main.rs"] += n
    for k, v in share.most_common(25):
        print(f"{100 * v / total:6.2f}% {k}")


if __name__ == "__main__":
    main()
