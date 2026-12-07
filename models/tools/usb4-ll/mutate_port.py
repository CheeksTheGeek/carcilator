#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Mutation driver of the usb4-ll Port timer / state code (crates/usb4-ll/src/port/{train,asym,rxc,rec,clx,clx4}.rs and crates/usb4-ll/src/port.rs).

`tools/mutate/mutate.py` mutates the sites around `flag(Rule::X, ..)` statements, which a Port has none of. This driver mutates every line of the named Port files that
holds a comparison, a boolean connective or a time literal (`N * US` / `NS` / `MS`):

  cmp    `<` `<=` `>` `>=` `==` `!=` moved to the boundary twin (`<` <-> `<=`, `>` <-> `>=`, `==` <-> `!=`)
  logic  `&&` <-> `||`
  lit    the integer literal of a time constant +1 and -1
  invert the condition of an `if` line negated

Each mutant is built in a private copy of the tree (one per worker) and tested in two stages: the test binaries that exercise the file (stage 1), and when none fails, the full
`cargo test --release -p usb4-ll` (stage 2). KILLED: a test failed (a test binary that was killed by the address-space cap or the timeout counts as failed); CFAIL: does not compile
(not counted); SURVIVED: every test passed. Every test binary runs under `prlimit --as=8589934592 -- timeout 1200` (cargo runner).

  tools/usb4-ll/mutate_port.py --out out.tsv [--workers 6] [--list] [--files port/train.rs ...]
Environment: CARGO_TARGET_DIR (prefix, one directory per worker is appended), TMPDIR, MUT_CORES (e.g. "1-2,3-4"), MUT_RUNNER (the test-binary runner; default the prlimit / timeout wrapper; a runner that stops at the first failing test makes a kill cheap).
"""
import argparse, json, os, re, subprocess, sys, threading, time

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
PKG = "usb4-ll"
SRC = "crates/usb4-ll/src/"
STAGE1 = {
    "port/train.rs": ["boundary_port", "boundary_train", "skew_rx", "neg_train"],
    "port/asym.rs": ["boundary_port", "asym", "neg_asym"],
    "port/rxc.rs": ["boundary_port", "neg_rxc"],
    "port/rec.rs": ["boundary_port", "neg_rec", "neg_rec2"],
    "port/clx4.rs": ["boundary_port", "boundary_clx23", "clx4_lp", "neg_clx4b", "neg_clx4", "clx_inflight"],
    # the Port core (Lane Initialization, the Gen 2 / Gen 3 and Gen 4 lane machines, bonding, the sideband glue)
    "port.rs": ["boundary_core", "init", "gen4_init", "boundary_init", "boundary_g23", "boundary_g4", "boundary_g4b", "boundary_order", "boundary_extra", "boundary_port", "clean", "iface", "reconnect"],
    "port/clx.rs": ["boundary_clx23", "clx23", "neg_clx", "clx_cross", "neg_clx_cross", "clx_inflight"],
}
# Stage 2 runs every test binary that instantiates a Port, without the Re-timer suites (the codec known answers, the synthetic checker boundary tests and the Re-timer
# suites cannot see a Port timer that no other test sees); `--full` runs the whole suite.
STAGE2 = ["boundary_core", "init", "gen4_init", "clean", "clx23", "iface", "clx4_lp", "asym", "skew_rx", "neg", "neg_clx", "neg_clx4", "neg_clx4b", "neg_rec", "neg_rec2", "neg_comp",
          "neg_train", "neg_asym", "neg_rxc", "boundary_train", "boundary_port", "clx_cross", "neg_clx_cross", "clx_inflight", "tsnos", "neg_tsnos", "reconnect", "boundary_clx23"]
CMP = re.compile(r"(<=|>=|==|!=| < | > )")
TWIN = {"<=": "<", ">=": ">", "==": "!=", "!=": "==", " < ": " <= ", " > ": " >= "}
LOGIC = re.compile(r"(&&|\|\|)")
LIT = re.compile(r"\b(\d+)( \* (?:US|NS|MS)\b)")
IFL = re.compile(r"^(\s*(?:\}\s*else\s+)?if\s+)(?!let\b)(.*?)(\s*\{\s*)$")


def mask(s):
    out, i, n = [], 0, len(s)
    while i < n:
        c = s[i]
        if s.startswith("//", i):
            out.append(" " * (n - i)); break
        if c == '"':
            j = i + 1
            while j < n and s[j] != '"':
                j += 2 if s[j] == "\\" else 1
            out.append('"' + "_" * max(0, j - i - 1) + '"'[: j < n]); i = j + 1; continue
        out.append(c); i += 1
    return "".join(out)[:n].ljust(n)


def gen(rel):
    path = os.path.join(ROOT, SRC, rel)
    lines = open(path).read().split("\n")
    muts = []
    in_test = False
    for i, raw in enumerate(lines):
        if raw.strip().startswith("#[cfg(test)]") or "Test hooks (`#[doc(hidden)]`)" in raw:
            in_test = True
        if in_test:
            continue
        m = mask(raw)
        if not m.strip() or raw.strip().startswith("//"):
            continue
        # a line that is a function signature, attribute or a `use` is skipped
        if re.match(r"\s*(pub(\([a-z]+\))? )?(fn|use|mod|const|struct|enum|impl|#)", m):
            continue
        base = f"{rel}:{i + 1}"
        for k, mm in enumerate(CMP.finditer(m)):
            # not a generic bracket, an arrow or a closure bar
            op = mm.group(1)
            if op in (" < ", " > ") and re.search(r"[A-Za-z_]<|->", m[max(0, mm.start() - 2):mm.end() + 1]):
                continue
            new = raw[: mm.start()] + TWIN[op] + raw[mm.end():]
            muts.append((f"{base}#cmp{k}", rel, i, new, "cmp " + op.strip()))
        for k, mm in enumerate(LOGIC.finditer(m)):
            new = raw[: mm.start()] + ("||" if mm.group(1) == "&&" else "&&") + raw[mm.end():]
            muts.append((f"{base}#logic{k}", rel, i, new, "logic " + mm.group(1)))
        for k, mm in enumerate(LIT.finditer(m)):
            v = int(mm.group(1))
            for d in (+1, -1):
                if v + d < 0:
                    continue
                new = raw[: mm.start(1)] + str(v + d) + raw[mm.end(1):]
                muts.append((f"{base}#lit{k}{'p' if d > 0 else 'm'}", rel, i, new, f"lit {v}{d:+d}"))
        im = IFL.match(m)
        if im:
            cs, ce = im.start(2), im.end(2)
            new = raw[:cs] + "!(" + raw[cs:ce] + ")" + raw[ce:]
            muts.append((f"{base}#inv", rel, i, new, "invert if"))
    return muts


def run(cmd, cwd, env, timeout):
    p = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", start_new_session=True)
    try:
        out, _ = p.communicate(timeout=timeout)
        return p.returncode, out, False
    except subprocess.TimeoutExpired:
        try: os.killpg(p.pid, 9)
        except Exception: pass
        out, _ = p.communicate()
        return -9, out or "", True


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--files", nargs="*", default=list(STAGE1))
    ap.add_argument("--workers", type=int, default=6)
    ap.add_argument("--timeout", type=int, default=2400)
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--stage1-only", action="store_true", help="a mutant that passes its stage 1 binaries is reported SURVIVED1 and the rest of the suite does not run (the survivors are then killed by a new test or proven equivalent one by one)")
    ap.add_argument("--skip-baseline", action="store_true", help="do not run the unmutated suite first (a rerun of a tree whose baseline passed)")
    ap.add_argument("--full", action="store_true", help="stage 2 runs the whole suite (default: every test binary that instantiates a Port)")
    ap.add_argument("--resume", help="a previous out.tsv: skip its KILLED / CFAIL rows (rerun the rest: SURVIVED, TIMEOUT and never run)")
    ap.add_argument("--new-only", help="a previous out.tsv: skip every mutant that has a row in it (run only what it never ran)")
    ap.add_argument("--cov", help="cov.json of tools/usb4-ll/cov_map.py: a mutant runs only the tests that execute its line (the others cannot see it); a line no test executes is reported UNCOVERED")
    ap.add_argument("--max-sec", type=float, default=0, help="with --cov: run only the covering tests that took at most this many seconds in cov_map.py (a mutant that survives them is reported SURVIVED-FAST)")
    ap.add_argument("--exclude", default="", help="with --cov: regex of test names that do not run")
    ap.add_argument("--also", default="", help="with --max-sec: regex of test names that run although they are slower")
    ap.add_argument("--defects", action="store_true", help="with --cov: run only the golden_port `defect_*` tests of the defects the mutated line names (`fault::NAME`)")
    ap.add_argument("--only-bin", default="", help="with --cov: run only the tests of these test binaries (comma separated)")
    ap.add_argument("--min-sec", type=float, default=0, help="with --cov: run only the covering tests that took more than this many seconds (the second half of a --max-sec run)")
    ap.add_argument("--shard", help="K/N: run every N-th mutant starting at K (0-based), so that N processes on disjoint cores split one file")
    ap.add_argument("--only", help="a previous out.tsv: rerun only its SURVIVED / SURVIVED1 / TIMEOUT rows")
    a = ap.parse_args()
    allm = []
    for f in a.files:
        allm += gen(f)
    if a.only:
        keep = {l.split("\t")[0] for l in open(a.only) if l.rstrip("\n").split("\t")[3:4] in (["SURVIVED"], ["TIMEOUT"], ["SURVIVED1"], ["SURVIVED-FAST"], ["UNCOVERED"])}
        allm = [m for m in allm if m[0] in keep]
    if a.new_only:
        seen = {l.split("\t")[0] for l in open(a.new_only)}
        allm = [m for m in allm if m[0] not in seen]
    if a.resume:
        done = {l.split("\t")[0] for l in open(a.resume) if l.rstrip("\n").split("\t")[3:4] in (["KILLED"], ["CFAIL"])}
        allm = [m for m in allm if m[0] not in done]
    if a.shard:
        k, n = (int(x) for x in a.shard.split("/"))
        allm = allm[k::n]
    if a.list:
        for m in allm:
            print(m[0], m[4], sep="\t")
        print(len(allm), "mutants", file=sys.stderr)
        return
    scratch = os.environ.get("TMPDIR", "/mnt/bulk/carc-scratch-models/usb4ll2/mut")
    tbase = os.environ.get("CARGO_TARGET_DIR", "/mnt/bulk/carc-target/usb4ll2-mutp")
    cores = os.environ.get("MUT_CORES", "1-2,3-4,5-6,7-8,9-10,11-12").split(",")
    tag = os.path.splitext(os.path.basename(a.out))[0] + "-"
    lock, qlock, q = threading.Lock(), threading.Lock(), list(allm)
    outf = open(a.out, "w")
    cov = json.load(open(a.cov)) if a.cov else None

    def plan(rel, line):
        """{test binary: [test names]} of the tests that execute `rel:line`, or None when no test does."""
        ids = cov["cover"].get(SRC + rel, {}).get(str(line))
        if not ids:
            return None
        by = {}
        for i in ids:
            b, n, _ = cov["tests"][i]
            by.setdefault(b, []).append(n)
        return by

    def worker(w):
        d = os.path.join(scratch, f"w{tag}{w}")
        subprocess.run(["rsync", "-a", "--delete", "--exclude=.git", "--exclude=target", ROOT + "/", d + "/"], check=True)
        env = dict(os.environ, CARGO_TARGET_DIR=f"{tbase}-{tag}{w}", TMPDIR=os.path.join(scratch, f"t{tag}{w}"), CARGO_INCREMENTAL="1",
                   CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER=os.environ.get("MUT_RUNNER", "prlimit --as=8589934592 -- timeout 1200"))
        os.makedirs(env["TMPDIR"], exist_ok=True)
        core = cores[w % len(cores)]
        base = ["taskset", "-c", core, "cargo", "test", "--release", "-j2", "-p", PKG]
        rc, out, _ = run(base + ["--no-run"] if a.skip_baseline else base, d, env, 3600)
        if rc != 0:
            print(f"worker {w}: baseline FAILED\n{out[-3000:]}", file=sys.stderr); os._exit(2)
        while True:
            with qlock:
                if not q: return
                mid, rel, li, new, kind = q.pop(0)
            fp = os.path.join(d, SRC, rel)
            orig = open(fp).read()
            lines = orig.split("\n")
            lines[li] = new
            open(fp, "w").write("\n".join(lines))
            try:
                st, k = "SURVIVED", ""
                if cov:
                    pl = plan(rel, li + 1)
                    if pl is None:
                        st, k = "UNCOVERED", "no test executes this line"
                    else:
                        # build only the covering binaries, then run the covering tests one by one, fastest first, and stop at the first failure
                        ts = sorted(((cov["tests"][i][2], cov["tests"][i][0], cov["tests"][i][1]) for i in cov["cover"][SRC + rel][str(li + 1)]))
                        if a.max_sec:
                            ts = [x for x in ts if x[0] <= a.max_sec or (a.also and re.search(a.also, x[2]))]
                        if a.exclude:
                            ts = [x for x in ts if not re.search(a.exclude, x[2])]
                        if a.only_bin:
                            ts = [x for x in ts if x[1] in a.only_bin.split(",")]
                        if a.defects:
                            consts = dict(re.findall(r"pub const ([A-Z0-9_]+): u32 = (\d+);", open(os.path.join(d, SRC, "port.rs")).read().split("pub mod fault {")[1].split("\n}\n")[0]))
                            ids = {consts[t] for t in re.findall(r"fault::([A-Z0-9_]+)", new) if t in consts}
                            ts = [x for x in ts if x[1] == "golden_port" and x[2].startswith("defect_") and x[2].rsplit("_", 1)[1] in ids]
                        if a.min_sec:
                            ts = [x for x in ts if x[0] > a.min_sec]
                        # a test whose file names a defect constant that the mutated line tests runs first (the negative tests of that defect kill a flipped defect condition at once)
                        toks = re.findall(r"fault::([A-Z0-9_]+)", new)
                        if True:
                            def rel_first(x):
                                src = open(os.path.join(d, "crates/usb4-ll/tests", x[1] + ".rs")).read() if os.path.exists(os.path.join(d, "crates/usb4-ll/tests", x[1] + ".rs")) else ""
                                return (0 if x[1] == "golden_port" or any(("fault::" + t) in src or (t in src) for t in toks) else 1, x[0])
                            ts = sorted(ts, key=rel_first)
                        build = list(base) + ["--no-run", "--message-format=json"]
                        for b in sorted({x[1] for x in ts}):
                            build += ["--lib"] if b == "usb4_ll" else ["--test", b]
                        rc, out, to = run(build, d, env, 3600) if ts else (0, "", False)
                        exe = {}
                        for ln in out.splitlines():
                            if ln.startswith("{"):
                                try:
                                    jj = json.loads(ln)
                                except ValueError:
                                    continue
                                if jj.get("reason") == "compiler-artifact" and jj.get("executable") and jj.get("profile", {}).get("test"):
                                    exe[jj["target"]["name"]] = jj["executable"]
                        if not ts:
                            st, k = ("SURVIVED-FAST" if a.max_sec else "SURVIVED"), "0 covering tests in range"
                        elif rc != 0 or not exe:
                            st, k = "CFAIL", ""
                        else:
                            st, k = ("SURVIVED-FAST" if a.max_sec else "SURVIVED"), f"{len(ts)} covering tests"
                            for dur, b, n in ts:
                                rc, out, to = run(["taskset", "-c", core, "prlimit", "--as=8589934592", "--", "timeout", "900", exe[b], "--exact", n, "--test-threads=1"], os.path.join(d, "crates/usb4-ll"), env, 1000)
                                if rc != 0 or to:
                                    st, k = "KILLED", f"cov {b}::{n}" + (" (timeout / cap)" if to or rc == 124 else "")
                                    break
                    with lock:
                        outf.write("\t".join([mid, rel, str(li + 1), st, k, kind, new.strip()[:100]]) + "\n"); outf.flush()
                    continue
                s2 = base if a.full else base + sum([["--test", t] for t in STAGE2], [])
                for stage, cmd in (("1", base + sum([["--test", t] for t in STAGE1[rel]], [])), ("2", s2)):
                    if stage == "2" and a.stage1_only:
                        st = "SURVIVED1"
                        break
                    rc, out, to = run(cmd, d, env, a.timeout)
                    if to:
                        st, k = "TIMEOUT", stage
                        break
                    if rc == 0:
                        continue
                    if "could not compile" in out and "test result" not in out and not re.search(r"^test .* FAILED", out, re.M):
                        st, k = "CFAIL", ""
                    else:
                        names = re.findall(r"^test (\S+) \.\.\. FAILED", out, re.M)
                        st, k = "KILLED", f"stage{stage} " + (" ".join(names[:3]) or "exit" + str(rc))
                    break
            finally:
                open(fp, "w").write(orig)
            with lock:
                outf.write("\t".join([mid, rel, str(li + 1), st, k, kind, new.strip()[:100]]) + "\n"); outf.flush()

    ts = [threading.Thread(target=worker, args=(w,)) for w in range(a.workers)]
    for t in ts: t.start()
    for t in ts: t.join()
    outf.close()
    from collections import Counter
    print(Counter(l.split("\t")[3] for l in open(a.out)), file=sys.stderr)


if __name__ == "__main__":
    main()
