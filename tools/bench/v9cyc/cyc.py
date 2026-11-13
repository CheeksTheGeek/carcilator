#!/usr/bin/env python3
"""cyc.py CPU N RUNDIR 'plusargs' name=exe ... : interleaved perf stat runs pinned to CPU; prints min/median cycles, instr, brmiss, + extra events"""
import sys, subprocess, statistics, os, hashlib
cpu, n, rd, plus = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4].split()
vs = [a.split('=',1) for a in sys.argv[5:]]
EV = os.environ.get("EV", "cycles:u,instructions:u,branch-misses:u")
evs = EV.split(',')
res = {k: [] for k,_ in vs}
md = {}
for i in range(n):
    for k, exe in vs:
        r = subprocess.run(["perf","stat","-x,","-e",EV,"taskset","-c",cpu,exe]+plus, cwd=rd, capture_output=True, text=True, timeout=1200)
        d = {}
        for l in r.stderr.splitlines():
            f = l.split(',')
            if len(f) > 2 and f[0].replace('.','').isdigit(): d[f[2]] = float(f[0])
        res[k].append(d)
        if k not in md: md[k] = hashlib.md5("\n".join(x for x in r.stdout.splitlines() if not x.startswith("- ")).encode()).hexdigest()[:8]
for k,_ in vs:
    out = [k, "md5="+md[k]]
    for e in evs:
        xs = [d.get(e, 0) for d in res[k]]
        out.append(f"{e.split(':')[0]}: min {min(xs)/1e9:.4f}G med {statistics.median(xs)/1e9:.4f}G spread {(max(xs)-min(xs))/min(xs)*100:.1f}%" if e.startswith("cycles") or e.startswith("instr") else f"{e.split(':')[0]}: min {min(xs)/1e6:.2f}M med {statistics.median(xs)/1e6:.2f}M")
    print(" | ".join(out))
