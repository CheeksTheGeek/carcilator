#!/usr/bin/env python3 -I
"""A/B: perf stat instructions/cycles, min of N, pinned. usage: ab.py N tagA tagB ... (od/<tag>)"""
import json, os, shlex, subprocess, sys
L = "/mnt/ssd/carc-lanes/v8-vx2"
WORK = "/mnt/bulk/carc-bench/rtlmeter/work"
CASES = {"el2":("VeeR-EL2","default","dhry"),"eh1":("VeeR-EH1","hiperf","dhry"),"e902":("XuanTie-E902","default","cmark"),
         "ot":("OpenTitan","default","hello"),"bp":("BlackParrot","1x1","dhry"),"vxh":("Vortex","mini","hello"),"vxs":("Vortex","mini","sgemm")}
CPU = os.environ.get("CPU", "7")
N = int(sys.argv[1]); keys = os.environ.get("KEYS", "el2,eh1,e902,ot,bp,vxh,vxs").split(","); tags = sys.argv[2:]
PLUS_OVERRIDE = {k: v.split() for k, v in (x.split("=",1) for x in os.environ.get("PLUS", "").split(";") if x)}
def run(exe, cdir, plus):
    r = subprocess.run(["perf","stat","-x,","-e","instructions:u,cycles:u","taskset","-c",CPU,exe]+plus, cwd=cdir, capture_output=True, text=True)
    ins = cyc = None
    for l in r.stderr.splitlines():
        f = l.split(",")
        if len(f) > 2 and f[2].startswith("instructions"): ins = int(f[0])
        if len(f) > 2 and f[2].startswith("cycles"): cyc = int(f[0])
    return ins, cyc, [l for l in r.stdout.splitlines() if not l.startswith("- ")]
for k in keys:
    d, c, t = CASES[k]
    src = f"{WORK}/{d}/{c}/execute-0/{t}"
    rt = [x for x in shlex.split(open(f"{src}/_execute/cmd").read().splitlines()[-1])[2:] if x != "$@"]
    plus = PLUS_OVERRIDE.get(k) or [a for a in rt if a.startswith("+")]
    runs = {}
    for tag in tags:
        exe = f"{L}/od/{tag}/{d}/{c}/nat/Vsim"; cdir = f"{L}/od/{tag}/{d}/{c}/{t}"
        if os.path.exists(exe) and os.path.isdir(cdir): runs[tag] = (exe, cdir, [])
    ref = None
    for rnd in range(N):
        for tag, (exe, cdir, lst) in runs.items():
            ins, cyc, out = run(exe, cdir, plus)
            if ref is None: ref = out
            lst.append((ins, cyc, out == ref))
    for tag, (exe, cdir, lst) in runs.items():
        print(f"{k:5s} {tag:4s} ins {min(x[0] for x in lst)/1e9:9.3f} G  cyc {min(x[1] for x in lst)/1e9:8.3f} G  same={all(x[2] for x in lst)}", flush=True)
