#!/usr/bin/env python3
# meas.py CWD N "ARGS" label=binary ... : N interleaved runs on CPU 15 (31 idle); min/median cycles:u + instructions:u + stdout md5
import subprocess, sys, os, statistics, hashlib
cwd, n, args = sys.argv[1], int(sys.argv[2]), sys.argv[3].split(); bins = [a.split("=", 1) for a in sys.argv[4:]]
res = {l: {"c": [], "i": [], "md5": set()} for l, _ in bins}
for r in range(n):
    for l, b in bins:
        p = subprocess.run(["taskset", "-c", "15", "perf", "stat", "-x,", "-e", "cycles:u,instructions:u", b, "+verilator+quiet"] + args,
                           cwd=cwd, capture_output=True, text=True, timeout=1800)
        for line in p.stderr.splitlines():
            f = line.split(",")
            if len(f) > 2 and f[2].startswith("cycles"): res[l]["c"].append(int(f[0]))
            if len(f) > 2 and f[2].startswith("instructions"): res[l]["i"].append(int(f[0]))
        res[l]["md5"].add(hashlib.md5("\n".join(x for x in p.stdout.splitlines() if "$finish" not in x).encode()).hexdigest()[:8])
ver = res.get("ver")
for l, _ in bins:
    d = res[l]; c = d["c"]; i = d["i"]
    s = f"{l:8s} cycles min {min(c)/1e9:.4f}G med {statistics.median(c)/1e9:.4f}G | instr min {min(i)/1e9:.4f}G | md5 {','.join(sorted(d['md5']))} | n={len(c)}"
    if ver and l != "ver": s += f" | vs ver: cyc min {min(c)/min(ver['c']):.3f}x med {statistics.median(c)/statistics.median(ver['c']):.3f}x instr {min(i)/min(ver['i']):.3f}x"
    print(s)
