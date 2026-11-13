#!/usr/bin/env python3
"""runall.py CPU_LIST cfg...: per config, per test: run ours-default (def), ours-two-state (ts), Verilator (ver) under
perf stat (count events), check stdout identity against the stored Verilator reference and the live Verilator run.
Writes JSONL rows to $L/rows.jsonl. Workers: one thread per CPU in CPU_LIST (comma separated), configs from a queue."""
import json, os, re, shlex, subprocess, sys, threading, queue, time
L = "/mnt/ssd/carc-lanes/v9-bench"; B = "/mnt/bulk/carc-bench/v9-bench"; WORK = "/mnt/bulk/carc-bench/rtlmeter/work"
TS = re.compile(r"^\s*\d+\.\d\d \| ")
G0 = "instructions:u,cycles:u,branch-misses:u,de_src_op_disp.decoder:u,de_src_op_disp.op_cache:u"
G1 = "instructions:u,cycles:u,ic_cache_fill_l2:u,ic_cache_fill_sys:u,ic_tag_hit_miss.instruction_cache_miss:u,ic_tag_hit_miss.all_instruction_cache_accesses:u"
lock = threading.Lock()
G1_ALL = os.environ.get("G1_ALL") == "1"
DEFDIR = os.environ.get("DEFDIR", "def")  # directory of the ours-default build (def|trst|x0)
TSDIR = os.environ.get("TSDIR", "ts")
D2 = {"def": DEFDIR, "ts": os.environ.get("TSDIR", "ts")}

def perf(cpu, events, exe, plus, cdir, outf, tmo):
    pf = f"{outf}.perf"
    cmd = ["taskset", "-c", str(cpu), "perf", "stat", "-x,", "-e", events, "-o", pf, "timeout", "-s", "KILL", str(int(tmo)), exe] + plus
    t0 = time.time()
    with open(outf, "w") as fo:
        r = subprocess.run(cmd, cwd=cdir, stdout=fo, stderr=subprocess.STDOUT)
    wall = time.time() - t0
    ev = {}
    try:
        for l in open(pf):
            p = l.strip().split(",")
            if len(p) > 3 and not l.startswith("#"):
                try: ev[p[2]] = int(p[0])
                except ValueError: ev[p[2]] = None
    except OSError: pass
    os.unlink(pf) if os.path.exists(pf) else None
    return r.returncode, wall, ev

def lines(path):
    try: return [TS.sub("", l) for l in open(path, errors="replace").read().splitlines() if not TS.sub("", l).startswith("- ")]
    except OSError: return None

def built(cfg):
    for v in (DEFDIR, TSDIR):
        try:
            if f"{cfg} done" not in open(f"{L}/bld.{v}.log").read(): return False
        except OSError: return False
    return True

def do_cfg(cpu, cfg, fp):
    while not built(cfg): time.sleep(20)
    d, c = cfg.split(":")
    ex = f"{WORK}/{d}/{c}/execute-0"
    tests = []
    for t in os.listdir(ex):
        if not os.path.exists(f"{ex}/{t}/_execute/cmd"): continue
        if os.environ.get("ONLY") and f"{cfg}:{t}" not in os.environ["ONLY"].split(","): continue
        try: el = json.load(open(f"{ex}/{t}/_execute/time.json"))["elapsed"]
        except Exception: el = 1e9
        tests.append((el, t))
    tests.sort()
    big = [t for t in tests if t[0] > 5]
    gtest = big[0][1] if big else tests[-1][1]   # shortest long test gets the front-end group
    dead = {}
    for el, t in tests:
        src = f"{ex}/{t}"
        plus = [a for a in shlex.split(open(f"{src}/_execute/cmd").read().splitlines()[-1])[2:] if a.startswith("+")]
        ref = lines(f"{src}/_execute/stdout.log")
        post = open(f"{src}/_postHook/cmd").read().splitlines()[-1] if os.path.exists(f"{src}/_postHook/cmd") else None
        row = dict(cfg=cfg, test=t, ver_elapsed=el)
        outs = {}
        for v in ("ver", "def", "ts"):
            if v == "ts" and os.environ.get("SKIPTS") == "1": continue
            if v in dead and v != "ver": row[v] = dict(status="skipped", detail=dead[v]); continue
            exe = f"{WORK}/{d}/{c}/compile-0/obj_dir/Vsim" if v == "ver" else f"{B}/{D2[v]}/{d}/{c}/nat/Vsim"
            cdir = f"{B}/{D2['def'] if v == 'ver' else D2[v]}/{d}/{c}/{t}"
            if not os.path.exists(exe): row[v] = dict(status="nobuild"); continue
            od = f"{B}/runs/{d}/{c}/{t}"; os.makedirs(od, exist_ok=True)
            of = f"{od}/{v}.out"
            TM = float(os.environ.get("TMULT", "8"))
            tmo = max(300, TM * el) if v != "def" else max(120, TM * el)
            rc, wall, ev = perf(cpu, G0, exe, plus, cdir, of, tmo)
            to = rc == 137 or rc == -9
            r = dict(rc=rc, wall=wall, timeout=to, ev=ev)
            if post and not to:
                r["post_ok"] = subprocess.run(["sh", "-c", post], cwd=cdir, capture_output=True).returncode == 0
            outs[v] = lines(of); r["lines"] = len(outs[v] or [])
            if t == gtest or G1_ALL:
                rc2, wall2, ev2 = perf(cpu, G1, exe, plus, cdir, of + ".g1", tmo); r["ev1"] = ev2
                os.unlink(of + ".g1")
            if to and v != "ver": dead[v] = f"timeout on {t}"
            row[v] = r
        for v in ("def", "ts"):
            r = row.get(v, {})
            if "lines" in r and "ver" in outs and v in outs:
                r["same_as_ver_live"] = outs[v] == outs["ver"]
                r["same_as_ref"] = outs[v] == ref
                if not r["same_as_ver_live"] and not r["timeout"]:
                    a, b = outs[v] or [], outs["ver"] or []
                    i = next((i for i in range(min(len(a), len(b))) if a[i] != b[i]), min(len(a), len(b)))
                    r["first_diff"] = dict(line=i, ours=(a[i] if i < len(a) else None), ver=(b[i] if i < len(b) else None))
        with lock:
            fp.write(json.dumps(row) + "\n"); fp.flush()

def main():
    cpus = sys.argv[1].split(","); cfgs = sys.argv[2:]
    q = queue.Queue()
    for c in cfgs: q.put(c)
    fp = open(os.environ.get("ROWS", f"{L}/rows.jsonl"), "a")
    def worker(cpu):
        while True:
            try: c = q.get_nowait()
            except queue.Empty: return
            try: do_cfg(cpu, c, fp)
            except Exception as e:
                with lock: fp.write(json.dumps(dict(cfg=c, error=repr(e))) + "\n"); fp.flush()
            with lock: open(f"{L}/run.log", "a").write(f"{c} done {time.strftime('%T')} cpu{cpu}\n")
    th = [threading.Thread(target=worker, args=(c,)) for c in cpus]
    [t.start() for t in th]; [t.join() for t in th]
    open(f"{L}/runall.done", "a").write("done\n")
main()
