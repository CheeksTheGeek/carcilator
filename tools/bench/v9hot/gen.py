#!/usr/bin/env python3
# gen.py <outdir> <design: C906|E902|EL2|EH2|HB|BP|VX|SV> [CARC_GEN_ONLY=1 if env]: the harness's native --binary command (RTLMETER_COMPAT=0) for a design
import os, re, shlex, subprocess, sys, time
out, des = sys.argv[1], sys.argv[2]
W = os.environ["W"]; carc = os.environ.get("CARC") or os.environ["CARGO_TARGET_DIR"] + "/release/carcilator"
d, sub = {"C906": ("XuanTie-C906/default", None), "EL2": ("VeeR-EL2/default", W + "/tools/bench/v9/EL2_tb_top.sv"), "E902": ("XuanTie-E902/default", None), "E906": ("XuanTie-E906/default", None), "EH2": ("VeeR-EH2/asic", W + "/tools/bench/v9/EH2_tb_top.sv"), "BP": ("BlackParrot/1x1", None), "BP2": ("BlackParrot/2x2", None), "BP4": ("BlackParrot/4x4", None), "VX": ("Vortex/mini", None), "HB": ("HammerBlade/2x1", None), "SV": ("Servant/serv", None), "EH1": ("VeeR-EH1/hiperf", W + "/tools/bench/v9/EH1_tb_top.sv"), "EH1A": ("VeeR-EH1/asic", W + "/tools/bench/v9/EH1_tb_top.sv")}[des]
comp = "/mnt/bulk/carc-bench/rtlmeter/work/" + d + "/compile-0"
toks = [x for x in shlex.split(open(f"{comp}/_verilate/cmd").read().splitlines()[-1])[1:] if x != "$@"]
HAS_MAIN = re.compile(r"\bint\s+main\s*\(")
args = []; i = 0
while i < len(toks):
    t = toks[i]
    if t == "-f":
        lines = open(f"{comp}/{toks[i+1]}").read().split()
        keep = [f"{comp}/{l}" for l in lines if not (l.endswith((".cpp", ".c", ".cc")) and HAS_MAIN.search(open(f"{comp}/{l}", errors="replace").read()))]
        if sub: keep = [sub if os.path.basename(k) == "tb_top.sv" else k for k in keep]
        os.makedirs(out, exist_ok=True)
        fl_ = out + "/filelist.abs"; open(fl_, "w").write("\n".join(keep) + "\n")
        args += ["-f", fl_]; i += 2
    elif t == "-CFLAGS":
        fl = toks[i+1]
        if fl.startswith("-I") and not os.path.isabs(fl[2:]): fl = "-I" + os.path.normpath(f"{comp}/obj_dir/{fl[2:]}")
        args += ["-CFLAGS", fl]; i += 2
    elif t.startswith("+incdir+"):
        args.append("+incdir+" + comp + "/" + t[len("+incdir+"):]); i += 1
    elif t in ("--exe", "--cc"): i += 1
    else: args.append(t); i += 1
env = dict(os.environ, LC_ALL="C", CARCILATOR_CODEGEN="native-only", CARC_NATIVE_LOG="1")
cmd = [carc, "--binary", "--Mdir", out + "/nat", "--no-legacy-change-init", "--no-legacy-random-stream", "--no-comb-nba-blocking"] + args
t0 = time.time()
r = subprocess.run(cmd, env=env, cwd=out, capture_output=True, text=True)
open(out + "/native.build.log", "w").write(r.stdout + r.stderr)
print("rc", r.returncode, "wall %.0f" % (time.time() - t0))
