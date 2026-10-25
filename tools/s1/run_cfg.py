#!/usr/bin/env python3
"""Build one generated workspace under one rustc/cargo configuration and record metrics.

Usage: run_cfg.py <variant_dir> <tag> [--opt 2] [--cgu 16] [--lto off|thin|fat] [--incr]
                  [--backend llvm|cranelift] [--nightly] [--jobs N] [--no-edit] [--cycles N]
Appends one JSON line to $S1_RESULTS (default /mnt/bulk/carc-bench/results/s1_matrix.jsonl).

Measures (each: wall seconds, user+sys CPU seconds, /proc/loadavg before/after):
  clean   - cargo build --release -p bench from an empty target dir
  incr    - same command after editing ONE leaf Definition (one operator flipped in chunk0)
  noop    - same command with nothing changed (cargo fingerprint check)
  run     - bench binary, ns per eval() cycle and state checksum
"""
import argparse
import json
import os
import re
import resource
import shutil
import subprocess
import sys
import time


def loadavg():
    return open("/proc/loadavg").read().split()[0]


def timed(cmd, env, cwd):
    r0 = resource.getrusage(resource.RUSAGE_CHILDREN)
    l0 = loadavg()
    t0 = time.time()
    p = subprocess.run(cmd, env=env, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    wall = time.time() - t0
    r1 = resource.getrusage(resource.RUSAGE_CHILDREN)
    cpu = (r1.ru_utime - r0.ru_utime) + (r1.ru_stime - r0.ru_stime)
    return dict(ok=p.returncode == 0, wall=round(wall, 2), cpu=round(cpu, 1), load0=l0, load1=loadavg(), maxrss_mb=round(r1.ru_maxrss / 1024), out=p.stdout[-1500:] if p.returncode else "")


def edit_one_def(path):
    s = open(path).read()
    i = s.index("fn chunk0")
    j = s.index(" & ", i)
    s = s[:j] + " | " + s[j + 3 :]
    open(path, "w").write(s)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("dir")
    ap.add_argument("tag")
    ap.add_argument("--opt", default="2")
    ap.add_argument("--cgu", default="16")
    ap.add_argument("--lto", default="off")
    ap.add_argument("--incr", action="store_true")
    ap.add_argument("--backend", default="llvm")
    ap.add_argument("--nightly", action="store_true")
    ap.add_argument("--jobs", default=None)
    ap.add_argument("--no-edit", action="store_true")
    ap.add_argument("--cycles", default="0")
    ap.add_argument("--rustflags", default="")
    a = ap.parse_args()
    d = os.path.abspath(a.dir)
    meta = json.load(open(d + "/meta.json"))
    tgt = "%s/target-%s" % (d, a.tag)
    shutil.rmtree(tgt, ignore_errors=True)
    env = dict(os.environ)
    env["CARGO_TARGET_DIR"] = tgt
    env["CARGO_PROFILE_RELEASE_OPT_LEVEL"] = a.opt
    env["CARGO_PROFILE_RELEASE_CODEGEN_UNITS"] = a.cgu
    env["CARGO_PROFILE_RELEASE_LTO"] = {"off": "false", "thin": "thin", "fat": "fat"}[a.lto]
    env["CARGO_PROFILE_RELEASE_INCREMENTAL"] = "true" if a.incr else "false"
    env["CARGO_INCREMENTAL"] = "1" if a.incr else "0"
    env["RUSTFLAGS"] = a.rustflags
    cmd = ["cargo"]
    if a.nightly or a.backend != "llvm":
        cmd.append("+nightly")
    cmd += ["build", "--release", "--offline", "-p", "bench"]
    if a.backend == "cranelift":
        cmd += ["-Zcodegen-backend"]
        env["CARGO_PROFILE_RELEASE_CODEGEN_BACKEND"] = "cranelift"
    if a.jobs:
        cmd += ["-j", a.jobs]
    res = dict(variant=os.path.basename(d), tag=a.tag, opt=a.opt, cgu=a.cgu, lto=a.lto, incr=a.incr, backend=a.backend, nightly=a.nightly, jobs=a.jobs, rustflags=a.rustflags, flat_hot_ops=meta["flat_hot_ops"], defs=meta["defs"], instances=meta["instances"])
    res["clean"] = timed(cmd, env, d)
    if not res["clean"]["ok"]:
        res["clean"]["out"] = res["clean"]["out"]
        print(json.dumps(res))
        with open(os.environ.get("S1_RESULTS", "/mnt/bulk/carc-bench/results/s1_matrix.jsonl"), "a") as f:
            f.write(json.dumps(res) + "\n")
        sys.exit(1)
    bench = tgt + "/release/bench"
    # text size of generated code only (symbols from our crates)
    try:
        nm = subprocess.run(["nm", "-S", "--size-sort", "-C", bench], capture_output=True, text=True).stdout
        tot = 0
        for l in nm.splitlines():
            p = l.split(None, 3)
            if len(p) == 4 and p[2] in "tTwW" and re.match(r"^(m|top|g\d+)::", p[3]):
                tot += int(p[1], 16)
        res["model_text_bytes"] = tot
    except Exception as e:  # noqa
        res["model_text_bytes"] = str(e)
    if not a.no_edit:
        res["noop"] = timed(cmd, env, d)
        ef = d + "/" + meta["edit_file"]
        orig = open(ef).read()
        edit_one_def(ef)
        res["incr_one_def"] = timed(cmd, env, d)
        open(ef, "w").write(orig)
    r = subprocess.run([bench, a.cycles], capture_output=True, text=True)
    m = re.search(r"cycles (\d+) ns_per_cycle ([\d.]+) checksum (\w+)", r.stdout)
    if m:
        res["run_cycles"] = int(m.group(1))
        res["ns_per_cycle"] = float(m.group(2))
        res["checksum"] = m.group(3)
    res["target_mb"] = round(sum(os.path.getsize(os.path.join(r_, f)) for r_, _, fs in os.walk(tgt) for f in fs) / 1e6)
    print(json.dumps(res))
    with open(os.environ.get("S1_RESULTS", "/mnt/bulk/carc-bench/results/s1_matrix.jsonl"), "a") as f:
        f.write(json.dumps(res) + "\n")
    shutil.rmtree(tgt + "/release/incremental", ignore_errors=True) if not a.incr else None


if __name__ == "__main__":
    main()
