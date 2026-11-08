#!/usr/bin/env python3 -I
"""A/B of the v8-nvdla4 switches on the small designs: perf stat, min of 3, pinned. Reads od/Soff and od/Son."""
import json, os, shlex, subprocess, sys
L = "/mnt/ssd/carc-lanes/v8-nvdla4"
WORK = "/mnt/bulk/carc-bench/rtlmeter/work"
CASES = [("OpenTitan","default","hello"),("VeeR-EL2","default","dhry"),("VeeR-EH1","hiperf","dhry"),
         ("Vortex","mini","sgemm"),("XuanTie-E902","default","cmark")]
CPU = os.environ.get("CPU", "22")
def run(exe, cdir, plus):
    r = subprocess.run(["perf","stat","-x,","-e","instructions:u,cycles:u","taskset","-c",CPU,exe]+plus,
                       cwd=cdir, capture_output=True, text=True)
    ins = cyc = None
    for l in r.stderr.splitlines():
        f = l.split(",")
        if len(f) > 2 and f[2].startswith("instructions"): ins = int(f[0])
        if len(f) > 2 and f[2].startswith("cycles"): cyc = int(f[0])
    out = [l for l in r.stdout.splitlines() if not l.startswith("- ")]
    return ins, cyc, out
res = {}
only = int(os.environ.get("ONLY", "-1"))
for idx, (d, c, t) in enumerate(CASES):
    if only >= 0 and idx != only: continue
    src = f"{WORK}/{d}/{c}/execute-0/{t}"
    rt = [x for x in shlex.split(open(f"{src}/_execute/cmd").read().splitlines()[-1])[2:] if x != "$@"]
    plus = [a for a in rt if a.startswith("+")]
    row, ref = {}, None
    runs = {}
    for tag, od in (("off", "Soff"), ("on", "Son")):
        exe = f"{L}/od/{od}/{d}/{c}/nat/Vsim"
        cdir = f"{L}/od/{od}/{d}/{c}/{t}"
        if not os.path.exists(exe) or not os.path.isdir(cdir): continue
        runs[tag] = (exe, cdir, [])
    # interleave the rounds
    for rnd in range(3):
        for tag in ("off", "on"):
            if tag not in runs: continue
            exe, cdir, lst = runs[tag]
            ins, cyc, out = run(exe, cdir, plus)
            if ref is None: ref = out
            lst.append((ins, cyc, out == ref))
    for tag, (exe, cdir, lst) in runs.items():
        best_i = min(x[0] for x in lst); best_c = min(x[1] for x in lst)
        row[tag] = {"instr_G": best_i / 1e9, "cycles_G": best_c / 1e9, "same": all(x[2] for x in lst)}
    res[f"{d}:{c}:{t}"] = row
    print(d, c, t, json.dumps(row), flush=True)
json.dump(res, open(f"{L}/ab_small.json", "w"), indent=1)
