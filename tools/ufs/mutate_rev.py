#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Mutation of crates/ufs/src/rev.rs, which holds no numeric tokens for tools/mutate/mutate.py: every rule name of a match arm of `since()` /
`changes()` is dropped from its pattern in turn (the rule falls through to the default arm), every revision string of `since()` is swapped for
another one and every arm of `changes()` is replaced by `None`. A mutant is KILLED when `cargo test -p ufs --test table` fails.
Usage: tools/ufs/mutate_rev.py out.tsv   (env CARGO_TARGET_DIR, TMPDIR, MUT_CORES)"""
import os, re, shutil, subprocess, sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
SRC = "crates/ufs/src/rev.rs"


def mutants(text):
    out = []
    lines = text.split("\n")
    fn = None
    for i, l in enumerate(lines):
        if l.startswith("pub fn since"):
            fn = "since"
        elif l.startswith("pub fn changes"):
            fn = "changes"
        if fn is None:
            continue
        m = re.match(r"^(\s*)((?:[A-Z][A-Za-z0-9]*\s*\|?\s*)+)=>\s*(.*)$", l)
        if not m and not re.match(r"^\s*\|", l):
            continue
        # arm continuation lines start with `|`: treat the pattern part of the line only
        pat_end = l.find("=>")
        head = l if pat_end < 0 else l[:pat_end]
        for name in re.findall(r"\b[A-Z][A-Za-z0-9]+\b", head):
            if name in ("Some", "Rule", "None"):
                continue
            nl = re.sub(r"\b" + name + r"\b\s*\|?\s*", "", l, count=1, flags=0) if pat_end < 0 or re.search(r"\b" + name + r"\b", head) else l
            if "=>" in l and not re.search(r"\b[A-Z][A-Za-z0-9]+\b", nl[: nl.find("=>")]):
                # the last name of the arm: the arm is deleted
                nl = ""
            out.append((i, nl, f"{fn}: drop {name}"))
        if "=>" in l and fn == "since":
            for a, b in (('"UFSHCI 2.1"', '"UFS 3.1"'), ('"UFS 4.0"', '"UFS 3.1"'), ('"UFSHCI 4.0"', '"UFSHCI 2.1"'), ('"UFS 3.1"', '"UFS 4.0"')):
                if a in l:
                    out.append((i, l.replace(a, b), f"since: {a} -> {b} at line {i + 1}"))
        if "=>" in l and fn == "changes" and "Some(" not in l and "=> \"" in l:
            out.append((i, re.sub(r"=>\s*\".*\",?\s*$", "=> return None,", l), f"changes: arm at line {i + 1} returns None"))
    return out


def main():
    outp = sys.argv[1]
    text = open(os.path.join(ROOT, SRC)).read()
    ms = mutants(text)
    tmp = os.environ.get("TMPDIR", "/mnt/bulk/carc-scratch-models/ufs2/mut")
    d = os.path.join(tmp, "revmut")
    subprocess.run(["rsync", "-a", "--delete", "--exclude=.git", "--exclude=target", ROOT + "/", d + "/"], check=True)
    env = dict(os.environ, CARGO_TARGET_DIR=os.environ.get("CARGO_TARGET_DIR", "/mnt/bulk/carc-target/ufs2-revmut"), CARGO_PROFILE_RELEASE_DEBUG="0")
    core = os.environ.get("MUT_CORES", "13-14")
    cmd = ["taskset", "-c", core, "prlimit", "--as=8589934592", "--", "timeout", "900", "cargo", "test", "--release", "-p", "ufs", "--test", "table"]
    killed = surv = cfail = 0
    with open(outp, "w") as f:
        for (i, nl, what) in ms:
            lines = text.split("\n")
            if nl == "":
                del lines[i]
            else:
                lines[i] = nl
            open(os.path.join(d, SRC), "w").write("\n".join(lines))
            r = subprocess.run(cmd, cwd=d, env=env, capture_output=True, text=True)
            if "could not compile" in r.stderr + r.stdout:
                st = "CFAIL"; cfail += 1
            elif r.returncode != 0:
                st = "KILLED"; killed += 1
            else:
                st = "SURVIVED"; surv += 1
            f.write(f"{what}\t{st}\n")
            f.flush()
    open(os.path.join(d, SRC), "w").write(text)
    print(f"rev.rs mutants {len(ms)}: killed {killed}, survived {surv}, not compiled {cfail}")


main()
