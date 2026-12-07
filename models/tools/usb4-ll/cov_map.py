#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Per-test line coverage of the usb4-ll test suite, for `mutate_port.py --cov`.

A mutant of a source line can only be killed by a test that executes that line, so a mutant needs to run only the tests that cover its line (and a line no test covers is a survivor
that no test could ever kill). This script runs every test of every test binary of the crate alone, built with `-C instrument-coverage`, and writes
`{"tests": [[binary, name, seconds], ..], "cover": {"crates/usb4-ll/src/port.rs": {"123": [test index, ..]}}}`.

  RUSTFLAGS="-C instrument-coverage" CARGO_TARGET_DIR=T cargo test --release -p usb4-ll --no-run --message-format=json > build.json
  tools/usb4-ll/cov_map.py --build build.json --out cov.json [--jobs 10] [--cpus 19-28] [--scratch DIR]
"""
import argparse, json, os, re, subprocess, sys, time, tempfile
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
RUSTLIB = subprocess.run(["rustc", "--print", "sysroot"], capture_output=True, text=True).stdout.strip() + "/lib/rustlib/x86_64-unknown-linux-gnu/bin/"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--build", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--jobs", type=int, default=8)
    ap.add_argument("--cpus", default="1-15,17-31")
    ap.add_argument("--scratch", default=os.environ.get("TMPDIR", "/mnt/bulk/carc-scratch-models/usb4fixg/cov"))
    ap.add_argument("--timeout", type=int, default=1200)
    ap.add_argument("--only", help="comma-separated test binaries: map only these ...")
    ap.add_argument("--merge", help="... and add them to this existing cov.json (replacing what it holds for them)")
    a = ap.parse_args()
    exes = []
    for l in open(a.build):
        try:
            j = json.loads(l)
        except ValueError:
            continue
        if j.get("reason") == "compiler-artifact" and j.get("executable") and j.get("profile", {}).get("test"):
            exes.append((j["target"]["name"], j["executable"]))
    only = set(a.only.split(",")) if a.only else None
    tests = []
    for name, exe in exes:
        if only is not None and name not in only:
            continue
        out = subprocess.run([exe, "--list", "--format", "terse"], capture_output=True, text=True).stdout
        for t in re.findall(r"^(.*): test$", out, re.M):
            tests.append((name, exe, t))
    print(len(exes), "binaries", len(tests), "tests", file=sys.stderr)
    os.makedirs(a.scratch, exist_ok=True)

    def one(i):
        name, exe, t = tests[i]
        d = os.path.join(a.scratch, f"c{i}")
        os.makedirs(d, exist_ok=True)
        env = dict(os.environ, LLVM_PROFILE_FILE=os.path.join(d, "p.profraw"))
        t0 = time.time()
        try:
            subprocess.run(["taskset", "-c", a.cpus, "prlimit", "--as=8589934592", "--", "timeout", str(a.timeout), exe, "--exact", t, "--test-threads=1"], env=env, capture_output=True, cwd=os.path.join(ROOT, "crates/usb4-ll"))
        except Exception as e:
            print("run failed", name, t, e, file=sys.stderr)
        dt = time.time() - t0
        cov = {}
        raw = os.path.join(d, "p.profraw")
        if os.path.exists(raw):
            prof = os.path.join(d, "p.profdata")
            subprocess.run([RUSTLIB + "llvm-profdata", "merge", "-o", prof, raw], check=True, capture_output=True)
            lc = subprocess.run([RUSTLIB + "llvm-cov", "export", "--format=lcov", exe, f"-instr-profile={prof}", "-ignore-filename-regex=(\\.cargo|rustc|/tests/|/periph/)"], capture_output=True, text=True).stdout
            cur = None
            for line in lc.splitlines():
                if line.startswith("SF:"):
                    cur = os.path.relpath(line[3:], ROOT)
                elif line.startswith("DA:") and cur:
                    ln, c = line[3:].split(",")[:2]
                    if int(c) > 0:
                        cov.setdefault(cur, []).append(int(ln))
            subprocess.run(["rm", "-rf", d])
        return i, dt, cov

    cover = {}
    meta = [None] * len(tests)
    with ThreadPoolExecutor(a.jobs) as ex:
        for i, dt, cov in ex.map(one, range(len(tests))):
            meta[i] = [tests[i][0], tests[i][2], round(dt, 2)]
            for f, lines in cov.items():
                m = cover.setdefault(f, {})
                for ln in lines:
                    m.setdefault(str(ln), []).append(i)
    if a.merge:
        old = json.load(open(a.merge))
        keep = [i for i, t in enumerate(old["tests"]) if only is None or t[0] not in only]
        remap = {}
        tests_out = []
        for i in keep:
            remap[i] = len(tests_out)
            tests_out.append(old["tests"][i])
        base = len(tests_out)
        tests_out += meta
        cov_out = {}
        for f, m in old["cover"].items():
            for ln, ids in m.items():
                ids2 = [remap[i] for i in ids if i in remap]
                if ids2:
                    cov_out.setdefault(f, {})[ln] = ids2
        for f, m in cover.items():
            for ln, ids in m.items():
                cov_out.setdefault(f, {}).setdefault(ln, []).extend(base + i for i in ids)
        meta, cover = tests_out, cov_out
    json.dump({"tests": meta, "cover": cover}, open(a.out, "w"))
    print("done", len(tests), "tests", file=sys.stderr)


if __name__ == "__main__":
    main()
