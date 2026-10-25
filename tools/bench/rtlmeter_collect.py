#!/usr/bin/env python3
"""Join the RTLMeter reference baseline (work dir) with rtlmeter_carc.py results into
docs/bench/rtlmeter.tsv and docs/bench/rtlmeter.md (tables are generated; prose is in the header).

Usage: python3 -I tools/bench/rtlmeter_collect.py OUTDIR      (stdlib only)
Env:   RTLMETER, WORK, RESULTS (jsonl from rtlmeter_carc.py)
"""

import collections
import json
import os
import statistics
import sys

RTLMETER = os.environ.get("RTLMETER", "/mnt/bulk/carc-bench/rtlmeter")
WORK = os.environ.get("WORK", f"{RTLMETER}/work")
RESULTS = os.environ.get("RESULTS", f"{RTLMETER}/carc/results.jsonl")


def jload(p):
    try:
        return json.load(open(p))
    except (OSError, ValueError):
        return None


def status(p):
    try:
        return open(p).read().strip()
    except OSError:
        return None


def baseline():
    rows, comps = {}, {}
    for d in sorted(os.listdir(WORK)):
        dp = f"{WORK}/{d}"
        if not os.path.isdir(dp):
            continue
        for c in sorted(os.listdir(dp)):
            cp = f"{dp}/{c}/compile-0"
            if not os.path.isdir(cp):
                continue
            vm = jload(f"{cp}/_verilate/metrics.json")
            cm = jload(f"{cp}/_cppbuild/metrics.json")
            vs, cs = status(f"{cp}/_verilate/status"), status(f"{cp}/_cppbuild/status")
            comp = dict(
                verilate_s=None, verilate_mb=None, cpp_s=None, cpp_cpu_s=None, cpp_mb=None,
                code_mb=None, vstatus=vs, cstatus=cs,
            )
            if vm:
                v = next(iter(vm.values()))["verilate"]
                comp.update(verilate_s=v["elapsed"], verilate_mb=v["memory"])
            if cm:
                v = next(iter(cm.values()))["cppbuild"]
                comp.update(cpp_s=v["elapsed"], cpp_cpu_s=v["cpu"], cpp_mb=v["memory"], code_mb=v.get("codeSize"))
            comps[f"{d}:{c}"] = comp
            tests = collections.defaultdict(list)
            for e in sorted(os.listdir(f"{dp}/{c}")):
                if not e.startswith("execute-"):
                    continue
                for t in os.listdir(f"{dp}/{c}/{e}"):
                    ex = f"{dp}/{c}/{e}/{t}"
                    m = jload(f"{ex}/_execute/metrics.json")
                    es, ps = status(f"{ex}/_execute/status"), status(f"{ex}/_postHook/status")
                    tests[t].append((m, es, ps))
            for t, runs in tests.items():
                ok = [r[0] for r in runs if r[0]]
                ex = [next(iter(m.values()))["execute"] for m in ok]
                passed = bool(runs) and all(r[1] == "success" and r[2] == "success" for r in runs)
                rows[f"{d}:{c}:{t}"] = dict(
                    exec_s=statistics.median(x["elapsed"] for x in ex) if ex else None,
                    exec_n=len(ex), exec_mb=max((x["memory"] for x in ex), default=None),
                    clocks=ex[0]["clocks"] if ex else None,
                    kcyc_s=statistics.median(x["speed"] for x in ex) if ex else None,
                    status="pass" if passed else "FAIL(" + ",".join(f"{r[1]}/{r[2]}" for r in runs) + ")",
                )
    return rows, comps


def carc():
    recs = collections.defaultdict(lambda: collections.defaultdict(list))
    try:
        lines = open(RESULTS).read().splitlines()
    except OSError:
        lines = []
    for l in lines:
        r = json.loads(l)
        recs[r["cfg"]][r["stage"]].append(r)
    return recs


def f(x, nd=2):
    return "" if x is None else (f"{x:.{nd}f}" if isinstance(x, float) else str(x))


def main():
    out = sys.argv[1]
    rows, comps = baseline()
    recs = carc()
    # --- TSV, one row per case
    hdr = [
        "case", "ver_verilate_s", "ver_verilate_mb", "ver_cppbuild_s", "ver_cppbuild_cpu_s", "ver_cppbuild_mb",
        "ver_exec_s_median", "ver_exec_runs", "ver_exec_mb", "ver_clocks", "ver_kcycles_per_s", "ver_status",
        "lint_carc", "lint_verilator", "interp", "interp_detail", "native", "native_detail", "native_kcycles_per_s",
    ]
    tsv = ["\t".join(hdr)]
    for case in sorted(rows):
        d, c, t = case.split(":")
        cfg, r, cp = f"{d}:{c}", rows[case], comps.get(f"{d}:{c}", {})
        lint = (recs[cfg].get("lint") or [{}])[0]

        def pick(stage):
            for x in recs[cfg].get(stage, []):
                if x.get("test") == t:
                    return x
            return {}

        i, n = pick("interp"), pick("native")
        nb = (recs[cfg].get("native-build") or [{}])[0]
        nstat = n.get("status") or ""
        ndet = n.get("detail") or ""
        if nstat == "skipped" and nb:
            nstat, ndet = "build-" + nb.get("status", "?"), nb.get("detail", "")
        tsv.append("\t".join([
            case, f(cp.get("verilate_s")), f(cp.get("verilate_mb"), 1), f(cp.get("cpp_s")), f(cp.get("cpp_cpu_s")),
            f(cp.get("cpp_mb"), 1), f(r["exec_s"]), str(r["exec_n"]), f(r["exec_mb"], 1), f(r["clocks"]),
            f(r["kcyc_s"], 1), r["status"],
            "ok" if lint and not lint.get("carc_fail") else (lint.get("carc_fail") or "not-run"),
            "ok" if lint and not lint.get("ver_fail") else (lint.get("ver_fail") or "not-run"),
            i.get("status", "not-run"), (i.get("detail") or "").replace("\t", " "),
            nstat or "not-run", ndet.replace("\t", " "), f(n.get("kcycles_s"), 1),
        ]))
    open(f"{out}/rtlmeter.tsv", "w").write("\n".join(tsv) + "\n")

    # --- blockers: distinct unsupported messages and first-failure classes, by design and config
    by_msg = collections.defaultdict(set)
    first = {}
    for cfg, st in recs.items():
        d = cfg.split(":")[0]
        for stage in ("lint", "interp"):
            for x in st.get(stage, []):
                for m in x.get("carc_unsup", []) + x.get("unsup", []):
                    by_msg[m.replace("Unsupported in carcilator: ", "")].add(cfg)
        lint = (st.get("lint") or [{}])[0]
        ints = st.get("interp") or []
        fail = lint.get("carc_fail") or next((x["detail"] for x in ints if x.get("status") not in (None, "pass", "skipped")), None)
        first[cfg] = fail
    # --- markdown
    md = []
    md.append("## Reference Verilator baseline (compile, per configuration)\n")
    md.append("| config | verilate s | verilate MB | cppbuild s (elapsed) | cppbuild CPU s | cppbuild MB | code MB | status |")
    md.append("|---|---|---|---|---|---|---|---|")
    for cfg, cp in sorted(comps.items()):
        stt = "ok" if cp["vstatus"] == "success" and cp["cstatus"] == "success" else f"verilate={cp['vstatus']} cppbuild={cp['cstatus']}"
        md.append(f"| {cfg} | {f(cp['verilate_s'])} | {f(cp['verilate_mb'],0)} | {f(cp['cpp_s'])} | {f(cp['cpp_cpu_s'])} | {f(cp['cpp_mb'],0)} | {f(cp['code_mb'],2)} | {stt} |")
    md.append("\n## Reference Verilator baseline (execute, per case; median of runs)\n")
    md.append("| case | exec s | runs | exec MB | cycles | kcycles/s | status |")
    md.append("|---|---|---|---|---|---|---|")
    for case in sorted(rows):
        r = rows[case]
        md.append(f"| {case} | {f(r['exec_s'])} | {r['exec_n']} | {f(r['exec_mb'],1)} | {f(r['clocks'])} | {f(r['kcyc_s'],1)} | {r['status']} |")
    md.append("\n## Carcilator status (per configuration; first failure cause)\n")
    md.append("| config | lint carc / verilator | interp (cases pass/total) | native (cases pass/total) | first failure |")
    md.append("|---|---|---|---|---|")
    for cfg in sorted(recs):
        st = recs[cfg]
        lint = (st.get("lint") or [{}])[0]
        lc = "ok" if not lint.get("carc_fail") else "FAIL"
        lv = "ok" if not lint.get("ver_fail") else "FAIL"
        def tally(stage):
            xs = [x for x in st.get(stage, []) if x.get("test")]
            return f"{sum(x['status'] == 'pass' for x in xs)}/{len(xs)}" if xs else "-"
        nb = (st.get("native-build") or [{}])[0]
        nat = tally("native") + ("" if not nb else f" (build {nb.get('status')})")
        md.append(f"| {cfg} | {lc} / {lv} | {tally('interp')} | {nat} | {(first.get(cfg) or 'none')[:140]} |")
    md.append("\n## Blockers ranked by configurations blocked\n")
    md.append("| # | construct / cause | designs | configs |")
    md.append("|---|---|---|---|")
    rank = sorted(by_msg.items(), key=lambda kv: (-len({c.split(':')[0] for c in kv[1]}), -len(kv[1]), kv[0]))
    for n, (m, cfgs) in enumerate(rank, 1):
        ds = sorted({c.split(":")[0] for c in cfgs})
        md.append(f"| {n} | {m} | {len(ds)} ({', '.join(ds)[:100]}) | {len(cfgs)} |")
    open(f"{out}/rtlmeter.generated.md", "w").write("\n".join(md) + "\n")


if __name__ == "__main__":
    main()
