#!/usr/bin/env python3
# gen.py <outdir> <carc binary> <EL2|E902> [extra args...] : CARC_GEN_ONLY=1 at the LRM default exactly as the harness (rtlmeter_carc.py) would
import os, re, shlex, subprocess, sys
out, carc, des = sys.argv[1], sys.argv[2], sys.argv[3]; extra = sys.argv[4:]
W = "/root/carcilator/.claude/worktrees/v9-dlayout"
d, sub = {"EL2": ("VeeR-EL2/default", W + "/tools/bench/v9/EL2_tb_top.sv"), "E902": ("XuanTie-E902/default", None), "EH2": ("VeeR-EH2/asic", W + "/tools/bench/v9/EH2_tb_top.sv")}[des]
comp = "/mnt/bulk/carc-bench/rtlmeter/work/" + d + "/compile-0"
toks = [x for x in shlex.split(open(f"{comp}/_verilate/cmd").read().splitlines()[-1])[1:] if x != "$@"]
HAS_MAIN = re.compile(r"\bmain\s*\(")
args = []; i = 0
while i < len(toks):
    t = toks[i]
    if t == "-f":
        lines = open(f"{comp}/{toks[i+1]}").read().split()
        keep = [f"{comp}/{l}" for l in lines if not (l.endswith((".cpp", ".c", ".cc")) and HAS_MAIN.search(open(f"{comp}/{l}", errors="replace").read()))]
        if sub: keep = [sub if os.path.basename(k) == "tb_top.sv" else k for k in keep]
        os.makedirs(os.path.dirname(out), exist_ok=True)
        fl_ = out + ".filelist.abs"; open(fl_, "w").write("\n".join(keep) + "\n")
        args += ["-f", fl_]; i += 2
    elif t == "-CFLAGS":
        fl = toks[i+1]
        if fl.startswith("-I") and not os.path.isabs(fl[2:]): fl = "-I" + os.path.normpath(f"{comp}/obj_dir/{fl[2:]}")
        args += ["-CFLAGS", fl]; i += 2
    elif t.startswith("+incdir+"):
        args.append("+incdir+" + comp + "/" + t[len("+incdir+"):]); i += 1
    elif t in ("--exe", "--cc"): i += 1
    else: args.append(t); i += 1
env = dict(os.environ, CARC_GEN_ONLY="1", CARCILATOR_CODEGEN="native-only", CARC_NATIVE_LOG="1")
cmd = [carc, "--binary", "--Mdir", out] + extra + ["--no-legacy-change-init", "--no-legacy-random-stream", "--no-comb-nba-blocking"] + args
r = subprocess.run(cmd, env=env, cwd=os.environ["TMPDIR"], capture_output=True, text=True)
open(out + ".log", "w").write(r.stdout + r.stderr)
print("rc", r.returncode)
