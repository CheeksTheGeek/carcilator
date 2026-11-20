#!/usr/bin/env python3
"""Carcilator status on RTLMeter configs (front end, --interp, native --binary).

Reads an RTLMeter checkout that the reference baseline (rtlmeter_baseline.sh) already ran in
$WORK: it reuses each config's `compile-0/_verilate/cmd` (the exact Verilator argument list) and each
test's `execute-0/<test>/_execute/cmd` (run-time plusargs). Nothing of RTLMeter is copied into this
repository; results go to a JSONL file (one record per stage) that rtlmeter_collect.py turns into
docs/bench/rtlmeter.{tsv,md}.

Usage: rtlmeter_carc.py [--wait] CONFIG...        (CONFIG = Design:config, e.g. Servant:serv)
Env:   RTLMETER, WORK, OUT (jsonl), CARC (binary), VERILATOR, CPUS (taskset range),
       T_LINT, T_INTERP, T_BUILD, T_RUN (seconds), OD_ROOT (scratch dir; use one per variant),
       CARC_SLANG_ARGS (passed through to carcilator, e.g. --single-unit)
       NATIVE_ONLY=1   skip lint and interp; build native with CARCILATOR_CODEGEN=$CODEGEN (default native-only) and
                       CARC_NATIVE_LOG=1 (schedule census lands in native.build.log); per test also run the
                       reference Verilator Vsim (WORK/.../compile-0/obj_dir) back to back on the same CPUs and record
                       its CPU time (user+sys) next to ours; stage "native" records ver_cpu/cpu and sched census
       RUN_MULT=10     per-test run timeout = max(T_RUN_MIN, RUN_MULT x Verilator elapsed) in NATIVE_ONLY mode
       SCOPE=<slice>   run builds under `systemd-run --scope --slice=<slice> -p MemoryMax=$SCOPE_MEM`
       ONLY_TESTS=a,b  restrict to these test names
       SKIP_REF=1      NATIVE_ONLY: do not run the reference Verilator beside ours (A/B builds of our own flags)
Run with: python3 -I tools/bench/rtlmeter_carc.py ...   (stdlib only)
"""

import json
import os
import re
import shlex
import shutil
import signal
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import stdout_diff  # noqa: E402  (documented stdout differences: tools/bench/stdout_diff.py)

RTLMETER = os.environ.get("RTLMETER", "/mnt/bulk/carc-bench/rtlmeter")
WORK = os.environ.get("WORK", f"{RTLMETER}/work")
OD_ROOT = os.environ.get("OD_ROOT", f"{RTLMETER}/carc")  # per-variant scratch dir
OUT = os.environ.get("OUT", f"{OD_ROOT}/results.jsonl")
CARC = os.environ.get("CARC", "/mnt/bulk/carc-target/v2-bench/release/carcilator")
VERILATOR = os.environ.get("VERILATOR", "/mnt/bulk/carc-ref/install/bin/verilator")
CPUS = os.environ.get("CPUS", "24-31")
T_LINT = int(os.environ.get("T_LINT", "900"))
T_INTERP = int(os.environ.get("T_INTERP", "180"))
T_BUILD = int(os.environ.get("T_BUILD", "1800"))
T_RUN = int(os.environ.get("T_RUN", "300"))
NATIVE_ONLY = os.environ.get("NATIVE_ONLY") == "1"
# the references are Verilator 5.053, which fires the change terms of `always @(a or b)` at time 0.
# OpenPiton depends on it, so its configs build with `--legacy-change-init`; every other design keeps
# the LRM rule. LEGACY_CHANGE_INIT=all applies it everywhere, =none nowhere.
LEGACY_MODE = os.environ.get("LEGACY_CHANGE_INIT", "openpiton")


# `--x-initial-edge` fires EVERY sensitivity once at time 0; the default build no longer needs it for NVDLA: an edge control armed
# on a net that settles to a constant sees its z/x -> constant edge (lane v9-t0e, docs/spikes/v9-t0e.md, docs/divergences.md).
# X_INITIAL_EDGE=all stays as a manual override, default none for every design.
X_EDGE_MODE = os.environ.get("X_INITIAL_EDGE", "none")


def x_initial_edge(cfg):
    return ["--x-initial-edge"] if X_EDGE_MODE == "all" else []


def legacy_init(cfg):
    on = LEGACY_MODE == "all" or (LEGACY_MODE == "openpiton" and cfg.startswith("OpenPiton:"))
    # `always @*` follows the same switch: LRM 9.2.2.2.2 (waits for an event) unless legacy, where it runs
    # once at time 0 as Verilator does (`--legacy-star-init`, docs/divergences.md)
    if on:
        return ["--legacy-change-init", "--legacy-star-init"]
    return ["--no-legacy-change-init", "--no-legacy-star-init"]
# Verilator runs `<=` in always_comb/always_latch/always @* as a blocking assignment (COMBDLY);
# BlackParrot's `bsg_dlatch` depends on it (docs/divergences.md). COMB_NBA_BLOCKING=blackparrot builds
# BlackParrot configs with `--comb-nba-blocking`, =all everywhere, =none (default) nowhere (the LRM rule).
COMB_NBA_MODE = os.environ.get("COMB_NBA_BLOCKING", "none")


# Verilator draws every process's random numbers from one global stream; carcilator's default is the
# LRM's per-process RNGs (18.14). Caliptra's expected output depends on Verilator's stream, so its configs
# build with `--legacy-random-stream`. LEGACY_RANDOM=all applies it everywhere, =none nowhere.
LEGACY_RANDOM = os.environ.get("LEGACY_RANDOM", "caliptra")


def legacy_random(cfg):
    on = LEGACY_RANDOM == "all" or (LEGACY_RANDOM == "caliptra" and cfg.startswith("Caliptra:"))
    # named either way: `--verilator-compat` alone would turn it on for every design
    return ["--legacy-random-stream"] if on else ["--no-legacy-random-stream"]


def comb_nba(cfg):
    on = COMB_NBA_MODE == "all" or (COMB_NBA_MODE == "blackparrot" and cfg.startswith("BlackParrot:"))
    return ["--comb-nba-blocking"] if on else ["--no-comb-nba-blocking"]


# The references are Verilator runs, so every build selects Verilator's behaviour for the choices the LRM
# leaves to Carcilator's defaults (two-state, no stop on a failed assertion, cover actions per Verilator, ...).
# `--verilator-compat` also turns on the two switches above; they are always named explicitly right after it
# so that LEGACY_CHANGE_INIT / COMB_NBA_BLOCKING stay the only things that decide them.
# RTLMETER_COMPAT=0 leaves the LRM defaults on, =two-state passes only `--two-state` (the four-state cost
# measurement of lane v8-lrmdef).
COMPAT = {"0": [], "two-state": ["--two-state"], "x0": ["--x-initial", "0"]}.get(os.environ.get("RTLMETER_COMPAT", ""), ["--verilator-compat"])


# Caliptra's testbench drives `axi_sram_if` variables with `assign` while `axi_if`'s tasks (`rst_mgr`, `axi_*`) write the
# same variables procedurally: illegal under LRM 6.5, so the LRM default (`--lrm-strict`) rejects it. Caliptra's
# references come from Verilator, which accepts it; outside `--verilator-compat` its builds name `--no-lrm-strict`.
# TESTBENCH/DEFINE FIX, not a simulator option (lane v9-xsr): XiangShan's registers have no reset and RTLMeter compiles out
# Chisel's own initialisation (RANDOMIZE_REG_INIT / RANDOMIZE_MEM_INIT undefined), so at the LRM default (6.8: X) the core
# never leaves reset (docs/spikes/v9-xsx.md). SimTop.v's own mechanism for four-state simulators: with these defined every
# register/memory gets `RANDOM in its initial block. RANDOM=32'h0 (not the default $random) gives exactly the all-zero start
# Verilator's top relies on (--x-initial unique without +verilator+rand+reset = 0), so the run is comparable. XS_INIT=off
# drops it (the v9-xsx LRM-default rows).
def design_defines(cfg):
    if cfg.startswith("XiangShan:") and os.environ.get("XS_INIT", "on") != "off":
        # RANDOMIZE_DELAY: arrays.v (the SRAM models) uses it, but it is only defined in SimTop.v, which comes later in the filelist
        return ["+define+RANDOMIZE_REG_INIT", "+define+RANDOMIZE_MEM_INIT", "+define+RANDOM=32'h0", "+define+RANDOMIZE_DELAY=0"]
    return []


def xs_arrays_copy(path, od):
    """arrays.v (the SRAM models) seeds its memories with a literal `$random`, not the `RANDOM macro, so the zero start needs a
    copy with `$random` -> `RANDOM` (testbench copy of the same kind as FILE_SUBST; the original is untouched)."""
    out = f"{od}/arrays.v"
    with open(path) as f, open(out, "w") as g:
        g.write(f.read().replace("$random", "`RANDOM"))
    return out


def lrm_strict(cfg):
    return ["--no-lrm-strict"] if "--verilator-compat" not in COMPAT and cfg.startswith("Caliptra:") else []


# Skipping clocked units that report on some path while silent is the generator's default since v8-bp3 (3 % of the
# instructions and 7 % of the cycles on BlackParrot, OpenTitan +0.17 % instructions: docs/spikes/v8-compat.md).
# SILENT_SKIP=none runs with CARC_NO_SILENT_SKIP=1 (the old default) for A/B.
SILENT_MODE = os.environ.get("SILENT_SKIP", "default")


def silent_skip(cfg):
    return SILENT_MODE == "none"


CODEGEN = os.environ.get("CODEGEN", "native-only" if NATIVE_ONLY else "native")
RUN_MULT = float(os.environ.get("RUN_MULT", "10"))
T_RUN_MIN = int(os.environ.get("T_RUN_MIN", "120"))
SCOPE = os.environ.get("SCOPE")
SCOPE_MEM = os.environ.get("SCOPE_MEM", "40G")
ONLY_TESTS = [x for x in os.environ.get("ONLY_TESTS", "").split(",") if x]
ENV = dict(
    os.environ,
    LC_ALL="C",
    # one target dir per run: concurrent runs sharing one wait on cargo's lock and hit T_BUILD
    CARCILATOR_TARGET_DIR=os.environ.get(
        "CARCILATOR_TARGET_DIR", "/mnt/bulk/carc-target/bench-gen/" + os.path.basename(os.path.normpath(OD_ROOT))),
    CARGO_BUILD_JOBS=os.environ.get("CARGO_BUILD_JOBS", "4"),
)
TS = re.compile(r"^\s*\d+\.\d\d \| ")
HAS_MAIN = re.compile(r"\bint\s+main\s*\(")


def sh(cmd, cwd, timeout, env=None, outfile=None, scope=False):
    """Run `cmd` under taskset + GNU time. Returns dict(rc, wall, user, sys, mem_mb, out, timeout)."""
    tf = f"{cwd}/.time.{os.getpid()}"
    full = ["taskset", "-c", CPUS, "/usr/bin/time", "-o", tf, "-f", "%e %U %S %M"] + cmd
    if SCOPE and scope:
        full = ["systemd-run", "--scope", "-q", f"--slice={SCOPE}", "-p", "MemorySwapMax=0", "-p", f"MemoryMax={SCOPE_MEM}",
                "-p", "OOMPolicy=continue"] + full
    t0 = time.time()
    # Own session, so a timeout kills the whole tree (cargo, rustc, the simulator), not just `time`.
    p = subprocess.Popen(
        full, cwd=cwd, env=env or ENV, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
        errors="replace", start_new_session=True,
    )
    try:
        stdout, stderr = p.communicate(timeout=timeout)
        rc, out, to = p.returncode, stdout + stderr, False
    except subprocess.TimeoutExpired:
        try:
            os.killpg(p.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        stdout, stderr = p.communicate()
        rc, out, to = -9, stdout + stderr, True
    wall = time.time() - t0
    user = syst = mem = None
    try:
        last = open(tf).read().strip().splitlines()[-1].split()
        wall, user, syst, mem = float(last[0]), float(last[1]), float(last[2]), float(last[3]) / 1024
    except (OSError, IndexError, ValueError):
        pass
    try:
        os.unlink(tf)
    except OSError:
        pass
    if outfile:
        with open(outfile, "w") as f:
            f.write(out)
    return dict(rc=rc, wall=wall, user=user, sys=syst, mem_mb=mem, out=out, timeout=to)


def classify(res):
    """First failure cause for a run result, or None if clean."""
    out = res["out"]
    if res["timeout"]:
        return "timeout"
    if res["rc"] == 0:
        return None
    m = re.findall(r"^%Error-UNSUPPORTED: .*$", out, re.M)
    if m:
        return "unsupported: " + norm_msg(m[0])
    if "panicked" in out or "CARC-INTERNAL" in out or res["rc"] in (101, 134, 139, -11, -6):
        line = next((l for l in out.splitlines() if "panick" in l or "INTERNAL" in l), f"rc={res['rc']}")
        return "crash: " + line.strip()[:160]
    m = re.findall(r"^%Error[^\n]*$", out, re.M)
    if m:
        return "diagnostic: " + norm_msg(m[0])
    return f"rc={res['rc']}: " + (out.strip().splitlines() or [""])[-1][:160]


def norm_msg(line):
    """Drop the file:line:col prefix so identical constructs group together."""
    line = re.sub(r"^%Error[-A-Z_]*: (?:[^ ]+:\d+:\d+: )?", "", line)
    return line.strip()[:200]


def census(out):
    """Schedule census lines of a CARC_NATIVE_LOG build (replanning rounds, dynamic units, forced reasons)."""
    keep = [l.strip()[:300] for l in out.splitlines() if "schedule has" in l or "forced dynamic" in l
            or "cannot be emitted" in l or "using the hybrid" in l]
    return keep[:12] + keep[-6:] if len(keep) > 18 else keep


def unsupported_set(out):
    return sorted({norm_msg(l) for l in re.findall(r"^%Error-UNSUPPORTED: .*$", out, re.M)})


def warn_counts(out):
    c = {}
    for m in re.finditer(r"^%(Warning|Error)(?:-([A-Z0-9_]+))?:", out, re.M):
        k = f"{m.group(1)}-{m.group(2) or ''}"
        c[k] = c.get(k, 0) + 1
    return c


def rec(fp, **kw):
    fp.write(json.dumps(kw) + "\n")
    fp.flush()


def wait_for(cfg):
    log = f"{WORK}/run.log"
    while True:
        try:
            if re.search(rf"^--- {re.escape(cfg)} rc=", open(log, errors="replace").read(), re.M):
                return
        except OSError:
            pass
        time.sleep(30)


def do_config(cfg, fp):
    d, c = cfg.split(":")
    comp = f"{WORK}/{d}/{c}/compile-0"
    cmdf = f"{comp}/_verilate/cmd"
    od = f"{OD_ROOT}/{d}/{c}"
    os.makedirs(od, exist_ok=True)
    if not os.path.exists(cmdf):
        rec(fp, cfg=cfg, stage="setup", status="no baseline compile dir")
        return
    toks = [x for x in shlex.split(open(cmdf).read().splitlines()[-1])[1:] if x != "$@"]
    args, skipped_cpp, i = [], [], 0
    while i < len(toks):
        t = toks[i]
        if t == "-f":
            lines = open(f"{comp}/{toks[i + 1]}").read().split()
            # C/C++ without `main` are DPI implementations carcilator compiles and links (docs/dpi.md);
            # a file with `main` is a Verilator C++ harness and has no carcilator equivalent
            def harness(l):
                return l.endswith((".cpp", ".c", ".cc")) and HAS_MAIN.search(
                    open(f"{comp}/{l}", errors="replace").read()) is not None
            keep = [f"{comp}/{l}" for l in lines if not harness(l)]
            # FILE_SUBST=base=path,...: build a patched copy of a source file (a testbench fix) instead
            sub = dict(x.split("=", 1) for x in os.environ.get("FILE_SUBST", "").split(",") if x)
            keep = [sub.get(os.path.basename(k), k) for k in keep]
            keep = [xs_arrays_copy(k, od) if design_defines(cfg) and os.path.basename(k) == "arrays.v" else k for k in keep]
            skipped_cpp = [os.path.basename(l) for l in lines if harness(l)]
            with open(f"{od}/filelist.abs", "w") as f:
                f.write("\n".join(keep) + "\n")
            args += ["-f", f"{od}/filelist.abs"]
            i += 2
        elif t == "-CFLAGS":
            fl = toks[i + 1]
            if fl.startswith("-I") and not os.path.isabs(fl[2:]):
                fl = "-I" + os.path.normpath(f"{comp}/obj_dir/{fl[2:]}")
            args += ["-CFLAGS", fl]
            i += 2
        elif t.startswith("+incdir+"):
            args.append("+incdir+" + comp + "/" + t[len("+incdir+"):])
            i += 1
        elif t in ("--exe", "--cc"):
            i += 1
        else:
            args.append(t)
            i += 1
    args += design_defines(cfg)
    rec(fp, cfg=cfg, stage="setup", status="ok", cpp_skipped=skipped_cpp)

    # --- front end: carcilator --lint-only vs reference verilator --lint-only
    if not NATIVE_ONLY:
      do_lint(fp, cfg, args, od)
    run_tests(fp, cfg, d, c, od, args)


# `carcilator --binary` trains a profile-guided rebuild on a short run of the design (docs/spikes/v9-selfpgo.md). A bare run without
# inputs shows the design idle, so the benchmark trains on a SHORT DIFFERENT test of the same design (SELF_PROFILE_TRAIN, default
# `hello`; `none` = no training argument, the model then decides alone): its input files are copied into the build directory (the
# training run starts there) and its plusargs go to CARC_SELF_PROFILE_ARGS. The measured tests are never the training test unless
# they are the `hello` smoke test itself.
def self_profile_training(d, c, od):
    t = os.environ.get("SELF_PROFILE_TRAIN", "hello")
    ex = f"{WORK}/{d}/{c}/execute-0/{t}"
    if t in ("", "none") or not os.path.exists(f"{ex}/_execute/cmd"):
        return {}
    for f in os.listdir(ex):
        src = os.path.realpath(f"{ex}/{f}")
        if not f.startswith("_") and os.path.isfile(src):
            shutil.copy(src, f"{od}/{f}")
    last = open(f"{ex}/_execute/cmd").read().splitlines()[-1]
    return {"CARC_SELF_PROFILE_ARGS": " ".join(x for x in shlex.split(last)[1:] if x != "$@")}


def do_lint(fp, cfg, args, od):
    cl = sh([CARC, "--lint-only"] + args, od, T_LINT, outfile=f"{od}/lint.carc.log")
    vl = sh([VERILATOR, "--lint-only"] + args, od, T_LINT, outfile=f"{od}/lint.verilator.log")
    rec(
        fp, cfg=cfg, stage="lint", carc_rc=cl["rc"], carc_wall=cl["wall"], carc_mem=cl["mem_mb"],
        ver_rc=vl["rc"], ver_wall=vl["wall"], ver_mem=vl["mem_mb"],
        carc_warn=warn_counts(cl["out"]), ver_warn=warn_counts(vl["out"]),
        carc_fail=classify(cl), ver_fail=classify(vl), carc_unsup=unsupported_set(cl["out"]),
    )



def run_tests(fp, cfg, d, c, od, args):
    comp = f"{WORK}/{d}/{c}/compile-0"
    # --- tests, shortest verilator execute first
    tests = []
    for t in os.listdir(f"{WORK}/{d}/{c}/execute-0"):
        ec = f"{WORK}/{d}/{c}/execute-0/{t}/_execute"
        if not os.path.exists(f"{ec}/cmd") or (ONLY_TESTS and t not in ONLY_TESTS):
            continue
        try:
            el = json.load(open(f"{ec}/time.json"))["elapsed"]
        except (OSError, ValueError, KeyError):
            el = 1e9
        tests.append((el, t))
    tests.sort()

    nat_exe, nat_state, nat_hybrid = None, None, False  # None = not built yet
    int_exe, int_state = None, None
    mode_dead = {}  # mode -> reason, once a mode fails for config-wide reasons
    for el, t in tests:
        cdir = f"{od}/{t}"
        os.makedirs(f"{cdir}/_execute", exist_ok=True)
        src = f"{WORK}/{d}/{c}/execute-0/{t}"
        for e in os.listdir(src):
            if not e.startswith("_") and not os.path.lexists(f"{cdir}/{e}"):
                os.symlink(os.path.realpath(f"{src}/{e}"), f"{cdir}/{e}")
        rt = [x for x in shlex.split(open(f"{src}/_execute/cmd").read().splitlines()[-1])[2:] if x != "$@"]
        plus = [a for a in rt if a.startswith("+")]
        ref_out = [TS.sub("", l) for l in open(f"{src}/_execute/stdout.log", errors="replace").read().splitlines()]
        post = open(f"{src}/_postHook/cmd").read().splitlines()[-1] if os.path.exists(f"{src}/_postHook/cmd") else None
        try:
            ver_cycles = int(open(f"{src}/_rtlmeter_cycles.txt").read())
        except (OSError, ValueError):
            ver_cycles = None

        def check(res, mode):
            """Run result -> (status, detail)."""
            f = classify(res)
            if f:
                return f.split(":")[0], f
            with open(f"{cdir}/_execute/stdout.log", "w") as fo:
                fo.write(res["out"])
            ok = None
            if post:
                p = subprocess.run(["sh", "-c", post], cwd=cdir, capture_output=True, text=True)
                ok = p.returncode == 0
            # `- ` lines are the simulator's own statistics and $finish location (path differs).
            ours_l = [l for l in res["out"].splitlines() if not l.startswith("- ")]
            kind, label, bad = stdout_diff.classify(cfg, ours_l, [l for l in ref_out if not l.startswith("- ")])
            same = kind == "same"
            if ok is False:
                return "output-mismatch", "post-hook failed" + ("" if not same else " (stdout identical?)")
            if ok is None and kind == "differs":
                return "output-mismatch", "no post-hook; stdout differs from Verilator"
            how = {"same": "identical to Verilator", "documented": f"differs from Verilator only in documented lines ({label})",
                   "differs": f"differs from Verilator in UNDOCUMENTED lines (first: {(bad or [''])[0][:80]!r})"}[kind]
            return "pass", f"post-hook {'ok' if ok else 'n/a'}; stdout {how}"

        # interpreter
        # interpreter: build the --interp --binary wrapper once, then run it with the test's plusargs
        if NATIVE_ONLY:
            int_state = "skipped"
            mode_dead["interp"] = "skipped (native only)"
        if int_state is None:
            b = sh([CARC, "--interp", "--binary", "--Mdir", f"{od}/int"] + COMPAT + lrm_strict(cfg) + ["--no-legacy-change-init", "--no-legacy-star-init", "--no-comb-nba-blocking"] + args, od, T_BUILD,
                   outfile=f"{od}/interp.build.log")
            f = classify(b)
            int_exe = f"{od}/int/Vsim"
            int_state = "ok" if (not f and os.path.exists(int_exe)) else (f or "no executable")
            rec(fp, cfg=cfg, stage="interp-build", status="pass" if int_state == "ok" else int_state.split(":")[0],
                detail=int_state, wall=b["wall"], mem_mb=b["mem_mb"], unsup=unsupported_set(b["out"]))
            if int_state != "ok":
                mode_dead["interp"] = int_state
        if "interp" not in mode_dead:
            r = sh([int_exe] + plus, cdir, T_INTERP, outfile=f"{cdir}/interp.log")
            st, det = check(r, "interp")
            rec(
                fp, cfg=cfg, test=t, stage="interp", status=st, detail=det, wall=r["wall"],
                mem_mb=r["mem_mb"], ver_exec=el, ver_cycles=ver_cycles, unsup=unsupported_set(r["out"]),
            )
            if st in ("unsupported", "diagnostic", "crash", "timeout"):
                mode_dead["interp"] = det

        else:
            rec(fp, cfg=cfg, test=t, stage="interp", status="skipped", detail="same as earlier test: " + mode_dead["interp"])

        # native codegen: only if elaboration works (the interp build got past the front end); a run-time
        # failure of the interpreter says nothing about the native model
        if not NATIVE_ONLY and int_state != "ok" and int_state.split(":")[0] in ("unsupported", "diagnostic", "crash"):
            rec(fp, cfg=cfg, test=t, stage="native", status="skipped", detail="front end/elaboration fails: " + int_state)
            continue
        if nat_state is None:
            env = dict(ENV, CARCILATOR_CODEGEN=CODEGEN)
            if silent_skip(cfg):
                env["CARC_NO_SILENT_SKIP"] = "1"
            if NATIVE_ONLY:
                env["CARC_NATIVE_LOG"] = "1"
            env.update(self_profile_training(d, c, od))
            b = sh([CARC, "--binary", "--Mdir", f"{od}/nat"] + COMPAT + lrm_strict(cfg) + legacy_init(cfg) + legacy_random(cfg) + comb_nba(cfg) + x_initial_edge(cfg) + args, od, T_BUILD, env=env,
                   outfile=f"{od}/native.build.log", scope=True)
            f = classify(b)
            exe = f"{od}/nat/Vsim"
            hybrid = "native codegen unsupported" in b["out"]
            nat_hybrid = hybrid
            nat_state = "ok" if (not f and os.path.exists(exe)) else (f or "no executable")
            nat_exe = exe
            rec(
                fp, cfg=cfg, stage="native-build", status="pass" if nat_state == "ok" else f.split(":")[0] if f else "fail",
                detail=nat_state + ("; fell back to hybrid: " + next(
                    (l.split("(", 1)[-1].rsplit(")", 1)[0] for l in b["out"].splitlines() if "native codegen unsupported" in l), "")
                    if hybrid else ""), wall=b["wall"], mem_mb=b["mem_mb"],
                census=census(b["out"]), user=b["user"], sys=b["sys"],
            )
        if nat_state != "ok":
            rec(fp, cfg=cfg, test=t, stage="native", status="skipped", detail="build: " + nat_state)
            continue
        if "native" in mode_dead:
            rec(fp, cfg=cfg, test=t, stage="native", status="skipped", detail="earlier test: " + mode_dead["native"])
            continue
        if os.environ.get("ONLY_BUILD") == "1":  # build the model only (no reference run, no native run)
            continue
        trun = max(T_RUN_MIN, RUN_MULT * el) if NATIVE_ONLY and el < 1e8 else T_RUN
        vres = None
        if NATIVE_ONLY and os.environ.get("SKIP_REF") != "1":
            vexe = f"{comp}/obj_dir/Vsim"
            vres = sh([vexe] + plus, cdir, max(trun, 600), outfile=f"{cdir}/verilator.log")
        r = sh([nat_exe] + plus, cdir, trun, outfile=f"{cdir}/native.log")
        st, det = check(r, "native")
        extra = {}
        if vres:
            vsame = [l for l in vres["out"].splitlines() if not l.startswith("- ")] == [
                l for l in ref_out if not l.startswith("- ")]
            extra = dict(ver_cpu=(vres["user"] or 0) + (vres["sys"] or 0), ver_wall_here=vres["wall"], ver_same_as_ref=vsame,
                         cpu=(r["user"] or 0) + (r["sys"] or 0), run_timeout=trun)
        kc = None
        if ver_cycles and r["wall"] and st == "pass":
            kc = ver_cycles / 1e3 / r["wall"]
        rec(fp, cfg=cfg, test=t, stage="native", status=st, detail=det, wall=r["wall"], mem_mb=r["mem_mb"],
            ver_exec=el, ver_cycles=ver_cycles, kcycles_s=kc, hybrid=nat_hybrid, **extra)
        if st == "timeout" and not NATIVE_ONLY:
            mode_dead["native"] = det


def main():
    argv = sys.argv[1:]
    wait = False
    if argv and argv[0] == "--wait":
        wait, argv = True, argv[1:]
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, "a") as fp:
        for cfg in argv:
            if wait:
                wait_for(cfg)
            rec(fp, cfg=cfg, stage="begin", t=time.time(), load=open("/proc/loadavg").read().split()[:3])
            try:
                do_config(cfg, fp)
            except Exception as e:  # keep going; record the harness failure
                rec(fp, cfg=cfg, stage="harness-error", detail=repr(e))


if __name__ == "__main__":
    main()
