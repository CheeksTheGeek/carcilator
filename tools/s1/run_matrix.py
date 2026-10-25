#!/usr/bin/env python3
"""Drive run_cfg.py over a named plan.  Usage: run_matrix.py <plan> ; results -> $S1_RESULTS jsonl.
Skips (variant, tag) pairs that already have a result line."""
import itertools
import json
import os
import subprocess
import sys

B = os.environ.get("B", "/mnt/bulk/carc-target/s1")
RES = os.environ.get("S1_RESULTS", "/mnt/bulk/carc-bench/results/s1_matrix.jsonl")
HERE = os.path.dirname(os.path.abspath(__file__))
CYC = {"ibex": "1000000", "veer": "100000", "ot": "2000"}


def done():
    s = set()
    if os.path.exists(RES):
        for l in open(RES):
            r = json.loads(l)
            s.add((r["variant"], r["tag"]))
    return s


def run(variant, tag, **kw):
    if (variant, tag) in done():
        return
    scale = variant.split("-")[0]
    cmd = [sys.executable, HERE + "/run_cfg.py", "%s/%s" % (B, variant), tag, "--cycles", CYC[scale.rstrip("0123456789") or scale]]
    for k, v in kw.items():
        if v is True:
            cmd.append("--" + k.replace("_", "-"))
        elif v is not False and v is not None:
            cmd += ["--" + k.replace("_", "-"), str(v)]
    p = subprocess.run(cmd, capture_output=True, text=True)
    try:
        r = json.loads(p.stdout.strip().splitlines()[-1])
        c = r["clean"]
        i = r.get("incr_one_def", {})
        print(variant, tag, "clean %.1fs wall %.1fs cpu" % (c["wall"], c["cpu"]), "incr %.1f/%.1f" % (i.get("wall", -1), i.get("cpu", -1)), "run", r.get("ns_per_cycle"), r.get("checksum"), "ok" if c["ok"] else "FAIL", flush=True)
    except Exception:
        print(variant, tag, "ERR", p.stdout[-300:], p.stderr[-300:], flush=True)


def tag(opt, cgu, lto, extra=""):
    return "o%s-c%s-%s%s" % (opt, cgu, lto, extra)


def plan_core(s):
    # layout (a)=U, (b)=UC lto off, (c)=UC lto thin ; flat F ; shared R8/R8C
    for v in ("U", "UC", "F"):
        for opt, cgu, lto in itertools.product(("2", "3"), ("16", "32", "256"), ("off", "thin")):
            run("%s-%s" % (s, v), tag(opt, cgu, lto), opt=opt, cgu=cgu, lto=lto)
    for v in ("R8", "R8C"):
        for opt, cgu, lto in itertools.product(("2", "3"), ("16", "256"), ("off", "thin")):
            run("%s-%s" % (s, v), tag(opt, cgu, lto), opt=opt, cgu=cgu, lto=lto)


def plan_extra(s):
    for v in ("U", "UC", "F", "R8"):
        for opt in ("0", "1"):
            run("%s-%s" % (s, v), tag(opt, 16, "off"), opt=opt, cgu=16)
        run("%s-%s" % (s, v), "o0-c256-off", opt="0", cgu=256)
    run("%s-U" % s, "o2-c256-incr", opt="2", cgu=256, incr=True)
    run("%s-U" % s, "o0-c256-incr", opt="0", cgu=256, incr=True)
    run("%s-UC" % s, "o2-c16-incr", opt="2", cgu=16, incr=True)
    for v in ("U", "UC", "F", "R8"):
        run("%s-%s" % (s, v), "nightly-o2-c16", opt="2", cgu=16, nightly=True)
        run("%s-%s" % (s, v), "cl-o0-c16", opt="0", cgu=16, backend="cranelift")
        run("%s-%s" % (s, v), "cl-o2-c16", opt="2", cgu=16, backend="cranelift")
        run("%s-%s" % (s, v), "cl-o2-c256", opt="2", cgu=256, backend="cranelift")
    for j in ("4", "16"):
        run("%s-U" % s, "o2-c16-j" + j, opt="2", cgu=16, jobs=j)
        run("%s-UC" % s, "o2-c16-j" + j, opt="2", cgu=16, jobs=j)


def plan_ot(s):
    """Reduced key set for the largest scale (each build can take minutes)."""
    for v, opt, cgu, lto in [("UC", "2", "16", "off"), ("UC", "2", "16", "thin"), ("U", "2", "16", "off"), ("F", "2", "16", "off"),
                             ("R8C", "2", "16", "off"), ("R8", "2", "16", "off"), ("U", "2", "256", "off"), ("U", "2", "16", "thin"),
                             ("UC", "3", "16", "off"), ("UC", "0", "16", "off"), ("U", "0", "256", "off"), ("U", "3", "16", "off"), ("F", "2", "256", "off")]:
        run("%s-%s" % (s, v), tag(opt, cgu, lto), opt=opt, cgu=cgu, lto=lto)
    run("%s-U" % s, "o2-c256-incr", opt="2", cgu=256, incr=True)
    run("%s-UC" % s, "o2-c16-incr", opt="2", cgu=16, incr=True)
    for v in ("UC", "U", "F"):
        run("%s-%s" % (s, v), "cl-o2-c16", opt="2", cgu=16, backend="cranelift")
        run("%s-%s" % (s, v), "cl-o0-c16", opt="0", cgu=16, backend="cranelift")
    run("%s-UC" % s, "nightly-o2-c16", opt="2", cgu=16, nightly=True)


def plan_dense(s):
    """Bytes-matched scales (generated model text ~ Verilator's)."""
    big = s.startswith("ot")
    for v, opt, cgu, lto in [("UC", "2", "16", "off"), ("UC", "2", "16", "thin"), ("R8C", "2", "16", "off"), ("U", "2", "16", "off")] + ([] if big else [("F", "2", "16", "off"), ("U", "2", "16", "thin")]):
        run("%s-%s" % (s, v), tag(opt, cgu, lto), opt=opt, cgu=cgu, lto=lto)
    for v in ("UC", "U"):
        run("%s-%s" % (s, v), "cl-o2-c16", opt="2", cgu=16, backend="cranelift")
    run("%s-U" % s, "o2-c256-incr", opt="2", cgu=256, incr=True)
    run("%s-UC" % s, "o2-c16-incr", opt="2", cgu=16, incr=True)


def plan_sweep(s):
    """Function-size sweep: veer-K<chunk>-{UC,U}, same ops, different ops-per-function."""
    for k in ("200", "1000", "5000", "20000"):
        for v in ("UC", "U"):
            run("%s-K%s%s" % (s, k, v), "o2-c16-off", opt="2", cgu=16)


if __name__ == "__main__":
    plan, s = sys.argv[1], sys.argv[2]
    {"core": plan_core, "extra": plan_extra, "ot": plan_ot, "dense": plan_dense, "sweep": plan_sweep}[plan](s)
