#!/usr/bin/env python3
"""sweep_agg.py ROWS CLSDIR OUT_PREFIX: rows.jsonl (sweep.py) -> OUT_PREFIX.tsv and OUT_PREFIX.md."""
import json, glob, os, sys, collections
rows_f, cls_d, out = sys.argv[1:4]
notes = sys.argv[4] if len(sys.argv) > 4 else None
rows = [json.loads(l) for l in open(rows_f)]
def g(ev, k): return (ev or {}).get(k)
def ratio(a, b): return a / b if a and b else None
tsv = ["design\tcfg\ttest\tstatus\tours_instr\tver_instr\tours_cycles\tver_cycles\tours_cpu_s\tver_cpu_s\tnotes"]
meas = []; fails = []
for r in rows:
    o, v = r.get("ours_ev"), r.get("ver_ev")
    note = []
    if r.get("stdout_same") is not None: note.append("stdout " + ("identical" if r["stdout_same"] else "DIFFERS") + " vs Verilator (perf run)")
    if r["status"] not in ("pass",): note.append(r.get("detail", "")[:160])
    if r.get("first_error"): note.append("first error: " + r["first_error"][:200])
    note.append("load " + "/".join(r.get("load", [])))
    f = lambda x: "" if x is None else (f"{x:.0f}" if x > 1000 else f"{x:.2f}")
    tsv.append("\t".join([r["design"], r["cfg"], r["test"], r["status"], f(g(o, "instructions:u")) if g(o, "instructions:u") else "", f(g(v, "instructions:u")) if g(v, "instructions:u") else "",
        f(g(o, "cycles:u")) if g(o, "cycles:u") else "", f(g(v, "cycles:u")) if g(v, "cycles:u") else "",
        "" if r.get("ours_cpu_s") is None else str(r["ours_cpu_s"]), "" if r.get("ver_cpu_s") is None else str(r["ver_cpu_s"]), "; ".join(n.replace("\t", " ") for n in note)]))
    cr = ratio(g(o, "cycles:u"), g(v, "cycles:u"))
    if cr and r["status"] == "pass": meas.append((cr, r, ratio(g(o, "instructions:u"), g(v, "instructions:u"))))
    if r["status"] != "pass": fails.append(r)
open(out + ".tsv", "w").write("\n".join(tsv) + "\n")
md = ["# RTLMeter sweep 2026-11-14 (lane v9-sweep)", "",
      "Ours = Carcilator at the LRM default (four-state, `RTLMETER_COMPAT=0`, native-only), main 93121e90; reference = Verilator two-state `Vsim`. Every ratio is ours/Verilator.",
      "Counts are `perf stat` single runs pinned to one CPU (`instructions:u`, `cycles:u`); cycles are load-sensitive (host load per row in the tsv), instructions are not.", "",
      "## Summary by cycles ratio (representative passing test per config)", ""]
rep = {}; worst = {}
for cr, r, ir in meas:
    k = (r["design"], r["cfg"]); vc = g(r["ver_ev"], "cycles:u") or 0
    if k not in rep or vc > rep[k][3]: rep[k] = (cr, r, ir, vc)
    if k not in worst or cr > worst[k][0]: worst[k] = (cr, r, ir)
bucket = collections.defaultdict(list)
for k, (cr, r, ir, vc) in rep.items():
    bucket["< 1.0x" if cr < 1.0 else "1.0-1.5x" if cr <= 1.5 else "> 1.5x"].append((cr, f"{k[0]}:{k[1]} ({r['test']} cycles {cr:.2f}x, instr {ir:.2f}x; worst test {worst[k][1]['test']} {worst[k][0]:.2f}x)"))
fcfg = collections.defaultdict(list)
for r in fails: fcfg[(r["design"], r["cfg"])].append(r)
md.append("Bucket = cycles ratio (ours/Verilator) of the representative test (the passing test with the most Verilator cycles; startup-dominated `hello` tests are noise); worst passing test in brackets.")
md.append(""); md.append("| bucket | configs |"); md.append("|---|---|")
for b in ("< 1.0x", "1.0-1.5x", "> 1.5x"):
    md.append(f"| {b} | " + "; ".join(x for _, x in sorted(bucket[b])) + " |")
md.append("| failing (any test not `pass`) | " + "; ".join(f"{d}:{c} ({len(v)} test(s): {', '.join(sorted({x['status'] for x in v}))})" for (d, c), v in sorted(fcfg.items())) + " |")
md += ["", "## All measured tests, sorted by cycles ratio (passing tests with both counters)", "",
       "| config | test | cycles ours/ver | instr ours/ver | ours cycles | ver cycles | ours cpu s | ver cpu s | stdout |", "|---|---|---|---|---|---|---|---|---|"]
for cr, r, ir in sorted(meas, key=lambda x: -x[0]):
    o, v = r["ours_ev"], r["ver_ev"]
    md.append(f"| {r['design']}:{r['cfg']} | {r['test']} | {cr:.2f} | {ir:.2f} | {o['cycles:u']:.3g} | {v['cycles:u']:.3g} | {r.get('ours_cpu_s')} | {r.get('ver_cpu_s')} | {'same' if r.get('stdout_same') else 'DIFFERS'} |")
md += ["", "## Failures and non-pass tests (first error and stage)", "", "| config | test | status | stage | first line |", "|---|---|---|---|---|"]
for r in fails:
    stage = "build" if r.get("build") != "pass" else "run"
    line = (r.get("first_error") or r.get("detail") or "")[:240].replace("|", "\\|")
    md.append(f"| {r['design']}:{r['cfg']} | {r['test']} | {r['status']} | {stage} | {line} |")
md += ["", "## Symbol classes of the worst cycle ratios (perf record, 10 s, ours, instructions:u; percent of samples)", "",
       "| config | test | cycles ratio | classes |", "|---|---|---|---|"]
cl = []
for f in glob.glob(cls_d + "/*.json"):
    try: cl.append(json.load(open(f)))
    except Exception: pass
for c in sorted(cl, key=lambda c: -c["ratio"])[:5]:
    md.append(f"| {c['cfg']} | {c['test']} | {c['ratio']:.2f} | " + ", ".join(f"{k} {v}" for k, v in c["cls"].get("classes", {}).items()) + " |")
open(out + ".md", "w").write("\n".join(md) + "\n" + (open(notes).read() if notes else ""))
