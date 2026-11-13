#!/usr/bin/env python3
"""class_tab.py: per config, instructions (G) by symbol class for ours-default (or trst/x0), ours-two-state and Verilator's total (counter test).
Class groups: body = dw+dc+_f (cluster bodies incl. inlined), xslow = dc_x+_s+xl+rt (X dispatch/slow units/X tests/BitVec), crun, seval = static_eval, kern = kernel/dirty_scan/std/libc, other."""
import json, glob, os, sys, collections
L = "/mnt/ssd/carc-lanes/v9-bench"
sm = {s["cfg"]: s for s in json.load(open(f"{L}/summary.json"))}
G = {"body": ["dw dirty walk (+inlined)", "dc dispatch", "_f fast cluster"],
     "xslow": ["dc_x (X dispatch)", "_s slow unit", "xl/xflip X tests", "rt helpers (BitVec/mem)"],
     "crun": ["crun/ccm clocked"], "seval": ["static_eval"],
     "kern": ["event kernel/runtime", "dirty_scan/run_dirty/settle", "std/alloc", "libc/sys"], "other": ["other"]}
def grp(j, instr):
    out = {}
    for g, ks in G.items(): out[g] = sum(j["classes"].get(k, 0) for k in ks) / 100.0 * instr / 1e9
    return out
print("| config | variant | body def/ts | xslow def/ts | crun def/ts | static_eval def/ts | kernel+std def/ts | other def/ts | total def/ts/Ver (G instr) |")
print("|---|---|---|---|---|---|---|---|---|")
for cfg, s in sm.items():
    d, c = cfg.split(":"); t = s["test"]; dv = s["defvar"]
    if not dv: continue
    fd = f"{L}/perf/{d}_{c}.{t}.{'def' if dv=='def' else dv}.json"; ft = f"{L}/perf/{d}_{c}.{t}.ts.json"
    if not (os.path.exists(fd) and os.path.exists(ft)): continue
    try: jd = json.load(open(fd)); jt = json.load(open(ft))
    except Exception: continue
    a = grp(jd, s["di"]); b = grp(jt, s["ti"])
    print("| %s | %s | %s |" % (cfg, dv, " | ".join("%.1f/%.1f" % (a[g], b[g]) for g in G)) + " %.1f/%.1f/%.1f |" % (s["di"]/1e9, s["ti"]/1e9, s["vi"]/1e9))
