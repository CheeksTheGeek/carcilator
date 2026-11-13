#!/usr/bin/env python3
"""agg2.py: rows.*.jsonl (+perf/*.json) -> docs tsv (per config,test) and markdown summary table.
rows from rows.t*.jsonl hold the TRST-pulse testbench copy builds as 'def' (-> trst); rows.x* = x0 builds (-> x0)."""
import json, glob, collections, sys, os
L = "/mnt/ssd/carc-lanes/v9-bench"
R = collections.defaultdict(dict)   # (cfg,test) -> {variant: dict}
for f in sorted(glob.glob(f"{L}/rows.*.jsonl")):
    kind = os.path.basename(f).split(".")[1][0]   # m,t,x,...
    for l in open(f):
        try: r = json.loads(l)
        except Exception: continue
        if "test" not in r: continue
        k = (r["cfg"], r["test"]); e = R[k]
        e["ver_elapsed"] = r["ver_elapsed"]
        for v in ("ver", "ts"):
            if v in r and not (r[v] or {}).get("status") and (v not in e or kind == "m"): e[v] = r[v]
        d = r.get("def")
        if d is not None and d.get("status") not in ("nobuild",):
            name = {"t": "trst", "x": "x0"}.get(kind, "def")
            e[name] = d
def ev(x, k, g="ev"): return ((x or {}).get(g) or {}).get(k)
def okstr(x):
    if not x: return "-"
    if x.get("status"): return x["status"]
    if x.get("timeout"): return "timeout"
    return "same" if x.get("same_as_ver_live") else "DIFF"
cols = ["cfg","test","ver_elapsed_s","variant","stdout_vs_verilator","first_diff","instr","cycles","branch_misses","decoder_ops","opcache_ops","ic_fill_l2","ic_fill_sys","ipc"]
out = ["\t".join(cols)]
for (cfg, test), e in sorted(R.items()):
    for v in ("ver", "ts", "def", "trst", "x0"):
        x = e.get(v)
        if not x: continue
        o = [cfg, test, "%.1f" % e["ver_elapsed"], v, "ref" if v == "ver" else okstr(x), json.dumps((x.get("first_diff") or "")) if v != "ver" else ""]
        for k in ("instructions:u","cycles:u","branch-misses:u","de_src_op_disp.decoder:u","de_src_op_disp.op_cache:u"): o.append(str(ev(x,k)))
        o += [str(ev(x,"ic_cache_fill_l2:u","ev1")), str(ev(x,"ic_cache_fill_sys:u","ev1"))]
        i, c = ev(x,"instructions:u"), ev(x,"cycles:u"); o.append("%.2f" % (i/c) if i and c else "")
        out.append("\t".join(o))
open(sys.argv[1] if len(sys.argv) > 1 else f"{L}/lrm.tsv", "w").write("\n".join(out) + "\n")
# summary per config
by = collections.defaultdict(dict)
for (cfg, test), e in R.items(): by[cfg][test] = e
def q(a, b): return a / b if a and b else None
def f(x, s="%.2f"): return s % x if x is not None else "-"
sm = []
for cfg in sorted(by):
    ts_ = by[cfg]
    big = sorted((e["ver_elapsed"], t) for t, e in ts_.items() if e["ver_elapsed"] > 5) or sorted((e["ver_elapsed"], t) for t, e in ts_.items())
    t = big[0][1]; e = ts_[t]
    def usable(x): return bool(x) and not str((x.get("first_diff") or {}).get("ours", "")).startswith("timeout") and ev(x, "instructions:u")
    dv = "trst" if usable(e.get("trst")) else ("def" if usable(e.get("def")) else ("x0" if usable(e.get("x0")) else None))
    D = e.get(dv) if dv else None
    vi, ti, di = ev(e.get("ver"),"instructions:u"), ev(e.get("ts"),"instructions:u"), ev(D,"instructions:u")
    vc, tc, dc = ev(e.get("ver"),"cycles:u"), ev(e.get("ts"),"cycles:u"), ev(D,"cycles:u")
    n_ok = lambda v: sum(1 for x in ts_.values() if x.get(v) and okstr(x[v]) == "same"); n = len(ts_)
    nd = max([n_ok("def"), n_ok("trst"), n_ok("x0")])
    dec = lambda x: q(ev(x,"de_src_op_disp.decoder:u"), (ev(x,"de_src_op_disp.decoder:u") or 0) + (ev(x,"de_src_op_disp.op_cache:u") or 0))
    sm.append(dict(cfg=cfg, test=t, defvar=dv, n=n, ok_def=nd, ok_ts=n_ok("ts"), d_V=q(di,vi), ts_V=q(ti,vi), tax=q(di,ti), dcy_V=q(dc,vc), tcy_V=q(tc,vc),
        ipc_d=q(di,dc), ipc_t=q(ti,tc), ipc_v=q(vi,vc), dec_d=dec(D), dec_v=dec(e.get("ver")), l2_d=ev(D,"ic_cache_fill_sys:u","ev1"), l2_v=ev(e.get("ver"),"ic_cache_fill_sys:u","ev1"),
        di=di, ti=ti, vi=vi))
json.dump(sm, open(f"{L}/summary.json", "w"), indent=1)
print("| config | counter test | LRM-default variant | stdout ok def/ts (of n) | instr def/Ver | instr ts/Ver | tax def/ts | cyc def/Ver (noisy) | cyc ts/Ver (noisy) | IPC def/ts/Ver | decoder share def/Ver | L1i fills beyond L2 def/Ver |")
print("|---|---|---|---|---|---|---|---|---|---|---|---|")
for s in sm:
    print("| %s | %s | %s | %d/%d of %d | %s | %s | %s | %s | %s | %s/%s/%s | %s/%s | %s/%s |" % (s["cfg"], s["test"], s["defvar"] or "none", s["ok_def"], s["ok_ts"], s["n"], f(s["d_V"],"%.3f"), f(s["ts_V"],"%.3f"), f(s["tax"],"%.3f"),
        f(s["dcy_V"]), f(s["tcy_V"]), f(s["ipc_d"]), f(s["ipc_t"]), f(s["ipc_v"]), f(s["dec_d"]), f(s["dec_v"]), s["l2_d"], s["l2_v"]))
