#!/usr/bin/env python3
"""Run Carcilator on RTLMeter configs, one stage at a time (lint / interp / native).

Reads the reference run in $WORK (read only): each config's `compile-0/_verilate/cmd` and file list, each
test's `execute-0/<test>/_execute/{cmd,stdout.log}`. Scratch output goes to $OD (default
/mnt/bulk/carc-target/v2-rtl/rtl). DPI helper .cpp/.cc/.c files are NOT stripped: they are passed to
carcilator as user DPI sources.

Usage: rtlmeter_cases.py STAGE Design:config [test ...]     STAGE = lint | interp | native
Env:   CARC (binary), WORK, OD, T (timeout s), CARC_ARGS (extra carcilator args)
Run with: python3 -I tools/bench/rtlmeter_cases.py ...   (stdlib only)
"""
import os, re, shlex, subprocess, sys, time

CARC = os.environ.get("CARC", "/mnt/bulk/carc-target/v2-rtl/release/carcilator")
WORK = os.environ.get("WORK", "/mnt/bulk/carc-bench/rtlmeter/work")
OD = os.environ.get("OD", "/mnt/bulk/carc-target/v2-rtl/rtl")
T = int(os.environ.get("T", "600"))
TS = re.compile(r"^\s*\d+\.\d\d \| ")


def args_for(comp, od):
    cmdf = f"{comp}/_verilate/cmd"
    toks = [x for x in shlex.split(open(cmdf).read().splitlines()[-1])[1:] if x != "$@"]
    args, i = [], 0
    while i < len(toks):
        t = toks[i]
        if t == "-f":
            lines = open(f"{comp}/{toks[i + 1]}").read().split()
            with open(f"{od}/filelist.abs", "w") as f:
                f.write("\n".join(f"{comp}/{l}" for l in lines) + "\n")
            args += ["-f", f"{od}/filelist.abs"]
            i += 2
        elif t == "-CFLAGS":
            args += [t, toks[i + 1]]
            i += 2
        elif t.startswith("+incdir+"):
            args.append("+incdir+" + comp + "/" + t[len("+incdir+"):])
            i += 1
        elif t in ("--cc", "--exe"):
            i += 1
        else:
            args.append(t)
            i += 1
    return args


def main():
    stage, cfg, tests = sys.argv[1], sys.argv[2], sys.argv[3:]
    d, c = cfg.split(":")
    comp = f"{WORK}/{d}/{c}/compile-0"
    od = f"{OD}/{d}/{c}"
    os.makedirs(od, exist_ok=True)
    args = args_for(comp, od) + shlex.split(os.environ.get("CARC_ARGS", ""))
    env = dict(os.environ, LC_ALL="C", CARCILATOR_TARGET_DIR="/mnt/bulk/carc-target/v2-rtl/gen")
    if stage == "lint":
        cmd = [CARC, "--lint-only"] + args
        run(cmd, od, env, f"{od}/lint.log")
        return
    if not tests:
        tests = sorted(os.listdir(f"{WORK}/{d}/{c}/execute-0"))
    if stage == "native":
        env["CARCILATOR_CODEGEN"] = "native"
    mdir = f"{od}/{'nat' if stage == 'native' else 'int'}"
    mode = [] if stage == "native" else ["--interp"]
    r = run([CARC, "--binary"] + mode + ["--Mdir", mdir] + args, od, env, f"{od}/{stage}.build.log")
    if r != 0:
        return
    for t in tests:
        src = f"{WORK}/{d}/{c}/execute-0/{t}"
        cdir = f"{od}/{t}"
        os.makedirs(cdir, exist_ok=True)
        for e in os.listdir(src):
            if not e.startswith("_") and not os.path.lexists(f"{cdir}/{e}"):
                os.symlink(os.path.realpath(f"{src}/{e}"), f"{cdir}/{e}")
        rt = [x for x in shlex.split(open(f"{src}/_execute/cmd").read().splitlines()[-1])[2:] if x != "$@"]
        plus = [a for a in rt if a.startswith("+")]
        ref = [TS.sub("", l) for l in open(f"{src}/_execute/stdout.log", errors="replace").read().splitlines()]
        cmd = [f"{mdir}/Vsim"] + plus
        t0 = time.time()
        rc = run(cmd, cdir, env, f"{cdir}/{stage}.log")
        out = [TS.sub("", l) for l in open(f"{cdir}/{stage}.log", errors="replace").read().splitlines()]
        out = [l for l in out if not l.startswith("- ")]
        ref = [l for l in ref if not l.startswith("- ")]
        print(f"[{cfg}:{t}] rc={rc} wall={time.time()-t0:.1f}s stdout {'IDENTICAL' if out == ref else 'DIFFERS'} vs reference")


def run(cmd, cwd, env, log):
    try:
        p = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True, errors="replace", timeout=T)
        out, rc = p.stdout + p.stderr, p.returncode
    except subprocess.TimeoutExpired:
        out, rc = "TIMEOUT", -9
    open(log, "w").write(out)
    print(f"rc={rc} log={log}")
    print("\n".join(out.splitlines()[:25]))
    return rc


main()
