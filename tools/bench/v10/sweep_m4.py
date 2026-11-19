#!/usr/bin/env python3
"""(v10-m4 copy of tools/bench/v9/sweep.py: adds the tier stats run and the build phases of the build log to each row.)
sweep.py cfg...: v9-sweep driver. Per config: harness run (NATIVE_ONLY=1 RTLMETER_COMPAT=0: build ours at the LRM default,
run every execute-0 test of ours and of Verilator, status + cpu times), then `perf stat` (instructions:u, cycles:u,
branch-misses:u, task-clock) of ours and Verilator on the same run command, then one `perf record` (10 s) of ours on the
test with the worst cycles ratio, classified by cls2.py. Rows -> $L/rows.jsonl; build tree deleted at the end.
Env: L (scratch), B (models), W (worktree), CARC, CPU (perf pin, default 0)."""
import json, os, re, shlex, shutil, subprocess, sys, time
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import stdout_diff
L = os.environ["L"]; B = os.environ["B"]; W = os.environ["W"]
CARC = os.environ["CARC"]; CPU = os.environ.get("CPU", "0")
WORK = "/mnt/bulk/carc-bench/rtlmeter/work"
EV = "instructions:u,cycles:u,branch-misses:u,task-clock"
TB = {"VeeR-EL2": "EL2_tb_top.sv", "VeeR-EH1": "EH1_tb_top.sv", "VeeR-EH2": "EH2_tb_top.sv", "NVDLA": "axi_memory.v=NVDLA_axi_memory.v", "Servant": "servant_sim.v=Servant_servant_sim.v", "OpenTitan": "chip_earlgrey_verilator.sv=OT_chip_earlgrey_verilator.sv"}

def perf(exe, plus, cdir, outf, tmo):
    pf = outf + ".perf"
    cmd = ["taskset", "-c", CPU, "perf", "stat", "-x,", "-e", EV, "-o", pf, "timeout", "-s", "KILL", str(int(tmo)), exe] + plus
    with open(outf, "w") as fo:
        r = subprocess.run(cmd, cwd=cdir, stdout=fo, stderr=subprocess.STDOUT)
    ev = {}
    try:
        for l in open(pf):
            p = l.strip().split(",")
            if len(p) > 3 and not l.startswith("#"):
                try: ev[p[2]] = float(p[0])
                except ValueError: ev[p[2]] = None
    except OSError: pass
    if os.path.exists(pf): os.unlink(pf)
    return r.returncode, ev

TS = re.compile(r"^\s*\d+\.\d\d \| ")
def lines(path):
    try: return [x for x in (TS.sub("", l) for l in open(path, errors="replace").read().splitlines()) if not x.startswith("- ")]
    except OSError: return None

def _rm():
    try: return float(open(f"{L}/run_mult").read().split()[0])
    except (OSError, ValueError, IndexError): return float(os.environ.get("RUN_MULT", "10"))
RUN_MULT = _rm()
def _tb():
    try: return open(f"{L}/build_t").read().split()[0]
    except (OSError, IndexError): return os.environ.get("T_BUILD", "5400")

def do(cfg):
    d, c = cfg.split(":")
    hj = f"{L}/h/{d}_{c}.jsonl"; os.makedirs(f"{L}/h", exist_ok=True)
    if os.path.exists(hj): os.unlink(hj)
    env = dict(os.environ, NATIVE_ONLY="1", RTLMETER_COMPAT="0", CARC=CARC, CPUS=os.environ.get("HCPUS", "0-3,16-19"), SCOPE="carc-lanes.slice",
               SCOPE_MEM="40G", OD_ROOT=f"{B}/run", OUT=hj, CARCILATOR_TARGET_DIR=f"{B}/gt", COMB_NBA_BLOCKING="blackparrot",
               CARGO_BUILD_JOBS="4", T_BUILD=_tb(), RUN_MULT=str(RUN_MULT))
    if d in TB: env["FILE_SUBST"] = (lambda t: f"{t.split('=')[0]}={W}/tools/bench/v9/{t.split('=')[1]}" if "=" in t else f"tb_top.sv={W}/tools/bench/v9/{t}")(TB[d])
    load = open("/proc/loadavg").read().split()[:3]
    t0 = time.time()
    subprocess.run(["python3", "-I", f"{W}/tools/bench/rtlmeter_carc.py", cfg], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    recs = [json.loads(x) for x in open(hj)] if os.path.exists(hj) else []
    bld = next((r for r in recs if r.get("stage") == "native-build"), {})
    tests = {r["test"]: r for r in recs if r.get("stage") == "native" and "test" in r}
    od = f"{B}/run/{d}/{c}"; comp = f"{WORK}/{d}/{c}/compile-0"
    ferr = None
    try:  # how the build trained (or why it did not): the self-profile line of the build log, kept in every row
        train = next((x.strip()[:200] for x in open(f"{od}/native.build.log", errors="replace") if "self-profile: instrumented" in x or "self-profile skipped" in x), "no self-profile line")
    except OSError: train = "no build log"
    if bld.get("status") != "pass":
        try:
            lg = open(f"{od}/native.build.log", errors="replace").read().splitlines()
            ferr = next((x.strip()[:300] for x in lg if re.match(r"\s*(error(\[E\d+\])?:|%Error|thread .* panicked|.*cannot be emitted)", x)), None) or (lg[-1].strip()[:300] if lg else None)
        except OSError: pass
    phases = {}
    try:
        for x in open(f"{od}/native.build.log", errors="replace"):
            m = re.search(r"phase ([\w+-]+): (?:wall ([\d.]+) s, )?cpu ([\d.]+) s", x)
            if m:
                k = m.group(1)
                phases[k] = [phases.get(k, [0, 0])[0] + float(m.group(2) or 0), phases.get(k, [0, 0])[1] + float(m.group(3))]
    except OSError: pass
    rows = []
    for t, r in sorted(tests.items(), key=lambda kv: kv[1].get("ver_exec", 0)):
        src = f"{WORK}/{d}/{c}/execute-0/{t}"; cdir = f"{od}/{t}"
        plus = [a for a in shlex.split(open(f"{src}/_execute/cmd").read().splitlines()[-1])[2:] if a.startswith("+")]
        el = r.get("ver_exec") or 0
        trun = max(120, RUN_MULT * el)
        row = dict(design=d, cfg=c, test=t, status=r["status"], detail=r.get("detail", ""), build=bld.get("status"), first_error=ferr, build_wall=bld.get("wall"),
                   ours_cpu_s=r.get("cpu"), ver_cpu_s=r.get("ver_cpu"), ver_elapsed=el, load=load, train=train, phases=phases)
        pd = f"{L}/pf/{d}_{c}"; os.makedirs(pd, exist_ok=True)
        if r["status"] != "skipped" and os.path.isdir(cdir):
            vexe = f"{comp}/obj_dir/Vsim"
            _, vev = perf(vexe, plus, cdir, f"{pd}/{t}.ver", max(600, trun))
            row["ver_ev"] = vev
            if r["status"] != "timeout":
                rc, oev = perf(f"{od}/nat/Vsim", plus, cdir, f"{pd}/{t}.ours", trun)
                row["ours_ev"] = oev
                a, b = lines(f"{pd}/{t}.ours"), lines(f"{pd}/{t}.ver")
                row["stdout_same"] = (a == b)
                if a is not None and b is not None:  # documented-difference-only runs are reported as such (tools/bench/stdout_diff.py)
                    kind, label, bad = stdout_diff.classify(f"{d}:{c}", a, b)
                    row["stdout_kind"] = kind; row["stdout_doc"] = label; row["stdout_undocumented"] = bad[:5]
                import hashlib
                row["out_md5"] = hashlib.md5("\n".join(a or []).encode()).hexdigest()
                row["perf_rc"] = rc
                if os.environ.get("CARC_TIERS"):
                    se = f"{pd}/{t}.tstat"
                    with open(se, "w") as fe:
                        subprocess.run(["taskset", "-c", CPU, "timeout", "-s", "KILL", str(int(trun)), f"{od}/nat/Vsim"] + plus, cwd=cdir, stdout=subprocess.DEVNULL, stderr=fe, env=dict(os.environ, CARC_TIER_STATS="1"))
                    st = [l.strip() for l in open(se, errors="replace") if l.startswith("carc-tier:")]
                    row["tier_stats"] = st[:1]
                    os.unlink(se)
        rows.append(row)
    # perf record of the worst cycles ratio among measured tests
    best, bt = 0, None
    for row in rows:
        o, v = row.get("ours_ev"), row.get("ver_ev")
        if o and v and o.get("cycles:u") and v.get("cycles:u") and v["cycles:u"] > 2e9:
            q = o["cycles:u"] / v["cycles:u"]
            if q > best: best, bt = q, row["test"]
    if bt:
        src = f"{WORK}/{d}/{c}/execute-0/{bt}"; cdir = f"{od}/{bt}"
        plus = [a for a in shlex.split(open(f"{src}/_execute/cmd").read().splitlines()[-1])[2:] if a.startswith("+")]
        data = f"{L}/pf/{d}_{c}.data"
        subprocess.run(["timeout", "-s", "INT", "10", "taskset", "-c", CPU, "perf", "record", "-F", "999", "-e", "instructions:u", "-o", data,
                        "--", f"{od}/nat/Vsim"] + plus, cwd=cdir, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            cl = json.loads(subprocess.run(["python3", "-I", f"{W}/tools/bench/v9/cls2.py", data, "8"], capture_output=True, text=True).stdout)
        except Exception as e: cl = dict(error=repr(e))
        os.unlink(data) if os.path.exists(data) else None
        os.makedirs(f"{L}/cls", exist_ok=True)
        json.dump(dict(cfg=cfg, test=bt, ratio=best, cls=cl), open(f"{L}/cls/{d}_{c}.json", "w"))
    if not rows:
        rows.append(dict(design=d, cfg=c, test="*", status="build-fail" if bld.get("status") != "pass" else "no-tests", detail=bld.get("detail", ""), build=bld.get("status"), load=load, first_error=ferr, build_wall=bld.get("wall")))
    with open(f"{L}/rows.jsonl", "a") as fp:
        for row in rows: fp.write(json.dumps(row) + "\n")
    shutil.rmtree(f"{od}", ignore_errors=True)
    shutil.rmtree(pd, ignore_errors=True) if os.path.isdir(f"{L}/pf/{d}_{c}") else None
    open(f"{L}/sweep.log", "a").write(f"{cfg} done {time.strftime('%T')} wall={time.time()-t0:.0f}s build={bld.get('status')}\n")

for cfg in sys.argv[1:]: do(cfg)
