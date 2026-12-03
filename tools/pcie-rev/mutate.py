#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Mutation over the PCIe spec-revision data (tools/mutate style, runtime hook instead of a rebuild per mutant).

`pcie-rev` has a `mutation` cargo feature: with it, the environment variable `PCIE_REV_MUT=<kind>:<key>:<delta>` moves one piece of data
after it is read:

  intro:<ID>:<+1|-1>   the revision that introduces a rule that `spec_rev` switches (kind base / model) one revision later / earlier
  eff:<ID>:<+1|-1>     the revision from which the checkers apply it (SR-IOV: 3.0 for a 4.0 text)
  lim:<field>:<+1|-1>  a numeric limit of `Limits`
  rate:<x10>:<+1|-1>   the revision that defines a data rate (SPEC_RATES)
  msg:<code>:<+1|-1>   the revision that defines a message code (MSG_CODES)

Every mutant runs the test binaries of the family that consumes the datum (already built with the feature: no rebuild) under
`prlimit --as=8589934592 -- timeout <s>`: KILLED when one fails or the run is capped / times out (a cap or timeout counts as killed), SURVIVED when
all pass. The document test (`the_document_is_the_rendering_of_the_data`) is never one of the binaries: a data mutant must be caught by a
behavioural test of a checker or by the oracle (`pcie_rev::oracle`, hand written), not by a snapshot of the generated text.

  tools/pcie-rev/mutate.py <out.tsv> [--workers N] [--cores LIST] [--only PREFIX] [--list]
Environment: CARGO_TARGET_DIR (as the build), TMPDIR, CARC_SRC (for the pcie4-carc manifest).
"""
import argparse
import json
import os
import re
import subprocess
import sys
import threading

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
DATA = os.path.join(ROOT, "crates/pcie-rev/src/data.rs")
REVS = ["1.0", "2.0", "3.0", "4.0", "5.0", "6.0"]
LIMITS = ["detect_quiet_ms", "polling_active_ms", "cto_min_us", "cto_max_ms", "max_tag_bits", "pcie_cap_version", "skp_8b10b_lo", "skp_8b10b_hi",
          "skp_128b130b_lo", "x12_x32_widths"]
RATES = [25, 50, 80, 160, 320, 640]
MSGS = [0x00, 0x10, 0x12, 0x14, 0x18, 0x19, 0x1B, 0x20, 0x27, 0x30, 0x31, 0x33, 0x50]
TIMEOUT = int(os.environ.get("MUT_TIMEOUT", "300"))
CAP = 8589934592

# (name, cargo package, manifest dir relative to ROOT or None, features, test selection) ; test selection: ("lib", [filters]) or ("test", name)
SUITES = {
    "lane": ("pcievhost", None, ("lib", ["specphy::checker::", "specphy::retfwd::", "specphy::retltssm::", "specphy::l0plink::"])),
    "flit": ("pcie-flit", None, ("test", "negatives")),
    "tl": ("pcie4-axis", None, ("test", "chk_tl")),
    "pt": ("ptile-axis", None, ("test", "rules_gate")),
    "rt": ("rtile-axis", None, ("test", "rules_gate")),
    "cfg": ("pcie4-carc", "crates/pcie4-carc", ("lib", ["cfgrules::"])),
    "oracle": ("pcie-rev", None, ("test", "gate", ["pcievhost_limits_agree", "the_oracle_agrees", "rules_that_exist_only", "limits_follow", "message_codes_follow"])),
}


def family(rid):
    if rid.startswith("PHY"):
        return ["lane"]
    if re.match(r"(TL|PL|DL|FC|LP|NG)-", rid):
        return ["flit"]
    if rid.startswith("CHK-TL"):
        return ["tl"]
    if rid.startswith("PT-"):
        return ["pt"]
    if rid.startswith("RT-"):
        return ["rt"]
    if rid.startswith("CS-"):
        return ["cfg"]
    return []


def parse_hist():
    s = open(DATA).read()
    out = []
    for m in re.finditer(r'Hist \{\s*id: "([^"]+)",\s*kind: Kind::(\w+),\s*intro: V(\d)_0,\s*eff: V(\d)_0,', s):
        out.append((m.group(1), m.group(2), int(m.group(3)) - 1, int(m.group(4)) - 1))
    return out


def mutants():
    for rid, kind, intro, eff in parse_hist():
        if kind not in ("Base", "Model"):
            continue
        for d in (1, -1):
            # a rule that is applied later than its text (eff > intro: FC-06, the Flit checker's rule with a 4.0 text) is driven by `eff` alone; its `intro`
            # only dates the text (clause columns), which no checker reads: not a behavioural datum
            if 0 <= intro + d <= 5 and eff <= intro:
                yield ("intro", rid, d, family(rid) + ["oracle"])
            if eff != intro and 0 <= eff + d <= 5 and (eff > intro or eff + d <= intro):
                yield ("eff", rid, d, family(rid) + ["oracle"])
    for f in LIMITS:
        for d in (1, -1):
            yield ("lim", f, d, ["cfg", "tl", "oracle"])
    for r in RATES:
        for d in (1, -1):
            if 0 <= RATES.index(r) + d <= 5:
                yield ("rate", str(r), d, ["cfg", "oracle"])
    for c in MSGS:
        for d in (1, -1):
            if d < 0 and c not in (0x10, 0x12):
                continue   # a code that is in the table of 1.0 cannot move earlier (the shift is clamped: an equivalent mutant)
            yield ("msg", "%d" % c, d, ["tl", "pt", "rt", "oracle"])


def discover():
    """The test executables of every suite, built with the mutation feature."""
    exe = {}
    for name, spec in SUITES.items():
        pkg, mdir, sel = spec[0], spec[1], spec[2]
        cmd = ["cargo", "test", "-j4", "--release", "-p", pkg, "--features", "pcie-rev/mutation", "--no-run", "--message-format=json"]
        cwd = os.path.join(ROOT, mdir) if mdir else ROOT
        if mdir:
            cmd = [c for c in cmd if c != "-p" and c != pkg]
        r = subprocess.run(["taskset", "-c", os.environ.get("BUILD_CORES", "1-15,17-31")] + cmd, cwd=cwd, capture_output=True, text=True)
        if r.returncode != 0:
            sys.exit("build of suite %s failed:\n%s" % (name, r.stderr[-2000:]))
        for l in r.stdout.splitlines():
            try:
                j = json.loads(l)
            except ValueError:
                continue
            if j.get("reason") != "compiler-artifact" or not j.get("executable") or not j.get("profile", {}).get("test"):
                continue
            t = j["target"]
            if sel[0] == "lib" and "lib" in t["kind"]:
                exe[name] = (j["executable"], sel[1])
            if sel[0] == "test" and t["name"] == sel[1] and "test" in t["kind"]:
                exe[name] = (j["executable"], spec[2][2] if len(spec[2]) > 2 else [])
        if name not in exe:
            sys.exit("no executable for suite %s" % name)
    return exe


def run_one(m, exe, core):
    kind, key, delta, suites = m
    env = dict(os.environ, PCIE_REV_MUT="%s:%s:%+d" % (kind, key, delta))
    for s in suites:
        path, filters = exe[s]
        cmd = ["taskset", "-c", core, "prlimit", "--as=%d" % CAP, "--", "timeout", str(TIMEOUT), path] + list(filters) + ["--test-threads=2"]
        try:
            r = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=TIMEOUT + 30, cwd=ROOT if s != "cfg" else os.path.join(ROOT, "crates/pcie4-carc"))
        except subprocess.TimeoutExpired:
            return "killed", s + " (timeout)"
        if r.returncode != 0:
            why = "timeout" if r.returncode == 124 else "cap" if r.returncode in (-6, 134, -11) else "fail"
            return "killed", "%s (%s)" % (s, why)
    return "survived", ""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--workers", type=int, default=6)
    ap.add_argument("--cores", default="1-15,17-31")
    ap.add_argument("--only", default="")
    ap.add_argument("--kind", default="")
    ap.add_argument("--list", action="store_true")
    a = ap.parse_args()
    ms = [m for m in mutants() if a.only in m[1] and (not a.kind or m[0] == a.kind)]
    if a.list:
        for m in ms:
            print(m[:3], m[3])
        print(len(ms), "mutants")
        return
    exe = discover()
    # the baseline: every suite passes without a mutation
    for s, (path, filters) in exe.items():
        r = subprocess.run([path] + list(filters), capture_output=True, text=True, cwd=ROOT if s != "cfg" else os.path.join(ROOT, "crates/pcie4-carc"))
        if r.returncode != 0:
            sys.exit("baseline of suite %s fails:\n%s" % (s, (r.stdout + r.stderr)[-1500:]))
    cores = []
    for part in a.cores.split(","):
        lo, _, hi = part.partition("-")
        cores += [str(c) for c in range(int(lo), int(hi or lo) + 1)]
    per = max(1, len(cores) // a.workers)
    lock = threading.Lock()
    res = []
    todo = list(ms)

    def worker(i):
        core = ",".join(cores[i * per:(i + 1) * per])
        while True:
            with lock:
                if not todo:
                    return
                m = todo.pop()
            st, by = run_one(m, exe, core)
            with lock:
                res.append((m, st, by))
                if len(res) % 25 == 0:
                    print("%d/%d" % (len(res), len(ms)), file=sys.stderr, flush=True)

    ts = [threading.Thread(target=worker, args=(i,)) for i in range(a.workers)]
    [t.start() for t in ts]
    [t.join() for t in ts]
    with open(a.out, "w") as f:
        for m, st, by in sorted(res, key=lambda x: x[0][:3]):
            f.write("%s:%s:%+d\t%s\t%s\n" % (m[0], m[1], m[2], st, by))
    k = sum(1 for r in res if r[1] == "killed")
    print("%d mutants: %d killed, %d survived" % (len(res), k, len(res) - k))


main()
