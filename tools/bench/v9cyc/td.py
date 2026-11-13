#!/usr/bin/env python3
"""td.py CPU RUNDIR 'plusargs' name=exe ... : Zen4 top-down groups (3 runs/group, medians), per variant.
Prints slots% (retiring/badspec/frontend/backend), per-1k-instr rates."""
import sys, subprocess, statistics
cpu, rd, plus = sys.argv[1], sys.argv[2], sys.argv[3].split()
vs = [a.split('=',1) for a in sys.argv[4:]]
C="cycles:u,instructions:u"
groups = [
 C+",ex_ret_ops:u,de_src_op_disp.all:u",
 C+",de_no_dispatch_per_slot.backend_stalls:u,de_no_dispatch_per_slot.no_ops_from_frontend:u,de_no_dispatch_per_slot.smt_contention:u",
 C+",ex_ret_brn_misp:u,ex_ret_brn_tkn:u,bp_de_redirect:u,bp_l2_btb_correct:u",
 C+",de_src_op_disp.op_cache:u,de_src_op_disp.decoder:u,ic_cache_fill_sys:u,ic_cache_fill_l2:u",
 C+",ic_tag_hit_miss.instruction_cache_miss:u,ls_any_fills_from_sys.local_l2:u,L1-dcache-load-misses:u,ex_ret_brn_ind_misp:u",
 C+",ex_no_retire.load_not_complete:u,ex_no_retire.empty:u,ex_no_retire.not_complete:u,op_cache_hit_miss.op_cache_miss:u",
 C+",cpu/event=0x1a0,umask=0x1,cmask=6/,ls_misal_loads.ma64:u",
]
def run(exe, ev):
    r = subprocess.run(["perf","stat","-x,","-e",ev,"taskset","-c",cpu,exe]+plus, cwd=rd, capture_output=True, text=True, timeout=1800)
    d = {}
    for l in r.stderr.splitlines():
        f = l.split(',')
        if len(f) > 2 and f[0].replace('.','').isdigit(): d[f[2]] = float(f[0])
    return d
for k, exe in vs:
    agg = {}
    for ev in groups:
        rs = [run(exe, ev) for _ in range(3)]
        for key in rs[0]:
            if key in ("cycles:u","instructions:u"): continue
            agg[key] = statistics.median(r.get(key,0) for r in rs)
        for key in ("cycles:u","instructions:u"):
            agg.setdefault(key+"_all", []).append(statistics.median(r[key] for r in rs))
    cyc = statistics.median(agg["cycles:u_all"]); ins = statistics.median(agg["instructions:u_all"])
    # per-group cycle ratio normalises: use cycles of the group that holds the event
    slots = 6*cyc
    g = lambda n: agg.get(n,0)
    print(f"== {k}: cycles {cyc/1e9:.3f}G instr {ins/1e9:.3f}G IPC {ins/cyc:.2f}")
    print(f"  slots%: retiring {100*g('ex_ret_ops:u')/slots:.1f} badspec {100*(g('de_src_op_disp.all:u')-g('ex_ret_ops:u'))/slots:.1f} frontend {100*g('de_no_dispatch_per_slot.no_ops_from_frontend:u')/slots:.1f} backend {100*g('de_no_dispatch_per_slot.backend_stalls:u')/slots:.1f} smt {100*g('de_no_dispatch_per_slot.smt_contention:u')/slots:.1f}")
    k1 = ins/1000
    print("  per1k instr: " + " ".join(f"{n.split(':')[0]}={g(n)/k1:.3f}" for n in agg if not n.endswith("_all") and n not in ("ex_ret_ops:u","de_src_op_disp.all:u") and not n.startswith("de_no_dispatch")))
    print(f"  frontend-latency(cmask6) {100*g('cpu/event=0x1a0,umask=0x1,cmask=6/')/cyc:.1f}% of cycles; decoder share {100*g('de_src_op_disp.decoder:u')/max(1,g('de_src_op_disp.all:u')):.1f}%")
