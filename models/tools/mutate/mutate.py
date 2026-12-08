#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generic rule-level mutation driver for the protocol checkers (USB2, USB3, PIPE, peripherals, PCIe TL).

For every place a checker emits a rule violation (`self.flag(Rule::X, ..)`, `self.viol(..)`, `self.v("CHK-..", ..)`,
`self.check("PIPE-..", cond, ..)`, `self.report(..)`, `self.event(..)`) it generates source mutants:

  disable   the whole emission statement is removed (the rule can no longer fire at that site)
  cond      `check(id, COND, ..)` style: COND replaced by `false`
  invert    the nearest enclosing `if` / match-arm guard is negated
  lit       an integer literal in the emission statement, in a guard header of the enclosing chain, or in the `let`
            lines just above the nearest guard is moved by +1 and -1 (the limit off by one)
  cmp       a comparison operator in those places is moved to its boundary twin (< <-> <=, > <-> >=, == <-> !=)
  logic     `&&` <-> `||` in those places

Each mutant is built and tested (`cargo test -p <pkg>`) in a private copy of the tree; a mutant is KILLED when the build
succeeds and some test fails, CFAIL when it does not compile (not counted), TIMEOUT when the run did not end (reported
apart, never counted as killed) and SURVIVED when every test passes. Everything survived is either closed by a new test or
explained in docs/ref/<fam>/mutation-report.md.

  tools/mutate/mutate.py --pkg usb --files crates/usb/src/checker.rs --out out.tsv [--only survivors.tsv] [--list]
Environment: CARGO_TARGET_DIR (prefix; one directory per worker is appended), TMPDIR, MUT_CORES (e.g. "1-3,5-7").
"""
import argparse, os, re, shutil, subprocess, sys, threading, time

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
EMIT_FN = r"(?:viol|flag|flag_ps|v|report|check|event" + ("|" + os.environ["MUT_EMIT_EXTRA"] if os.environ.get("MUT_EMIT_EXTRA") else "") + r")"   # MUT_EMIT_EXTRA="rep": more emission function names (opencapi)
RULE_TOK = re.compile(r'\b(?:[A-Za-z0-9]*Rule|Class)::([A-Za-z0-9_]+)|"([A-Z][A-Z0-9]{1,6}-[A-Z0-9-]+)"')   # ids such as HDMI2-R4 / HDMI21-F1 carry numerals in the prefix
# `out.push(f(Class::X, ..))` (the pure-function rules of pcie4-axis/src/tlprules.rs) is an emission statement too
STMT_START = re.compile(r"\b(?:self\.)?" + EMIT_FN + r"\(|\bout\.push\(f\(")
INT = re.compile(r"(?<!\w)(0x[0-9a-fA-F_]+|\d[\d_]*)((?:u|i)(?:8|16|32|64|128|size))?(?!\w|\.\d)")
CMP = re.compile(r"(?<![<>=!\-&|])(<=|>=|==|!=| < | > )(?![<>=])")
LOGIC = re.compile(r"(&&|\|\|)")
GUARD = re.compile(r"^\s*(?:\}\s*else\s+)?if\s+(?!let\b)(.*)$")
ARM = re.compile(r"^(\s*[^=]*?\s)if\s+(.*?)\s*=>(.*)$")


def mask_strings(s):
    """Same length string with the contents of string/char literals and comments blanked (so regexes skip them)."""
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
        if c == "'" and i + 2 < n and (s[i + 2] == "'" or (s[i + 1] == "\\" and "'" in s[i + 2:i + 5])):
            j = s.index("'", i + 2) if s[i + 1] != "\\" else s.index("'", i + 3)
            out.append(" " * (j - i + 1)); i = j + 1; continue
        out.append(c); i += 1
    return "".join(out)[:n].ljust(n)


def indent(l):
    return len(l) - len(l.lstrip())


class Mut:
    def __init__(self, file, l0, l1, new_lines, kind, orig, new, rules):
        self.file, self.l0, self.l1, self.new_lines = file, l0, l1, new_lines
        self.kind, self.orig, self.new, self.rules = kind, orig, new, set(rules)
        self.id = f"{file}:{l0 + 1}:{kind}:{new.strip()[:60]}"


REGIONS = {}
INVERT_REGIONS = False


def gen_file(path, text):
    lines = text.split("\n")
    end = len(lines)
    for i, l in enumerate(lines):
        if l.strip().startswith("#[cfg(test)]"):
            end = i; break
    muts = {}

    def add(l0, l1, new_lines, kind, orig, new, rules):
        m = Mut(path, l0, l1, new_lines, kind, orig, new, rules)
        if "\n".join(new_lines) == "\n".join(lines[l0:l1 + 1]):
            return
        if m.id in muts: muts[m.id].rules |= set(rules)
        else: muts[m.id] = m

    def lit_cmp_logic(l0, l1, rules, what):
        """token mutants inside lines[l0..l1]; `what` is the start column bound for the first line (guard cond only)."""
        for li in range(l0, l1 + 1):
            raw = lines[li]
            msk = mask_strings(raw)
            lo = 0
            if li == l0 and what is not None: lo = what
            for rx, kind in ((INT, "lit"), (CMP, "cmp"), (LOGIC, "logic")):
                for m in rx.finditer(msk, lo):
                    s, e = m.span()
                    if kind == "lit":
                        # skip array indices [0] and ranges, keep everything else
                        pre, post = msk[:s].rstrip()[-1:], msk[e:].lstrip()[:1]
                        if pre == "[" and post == "]": continue
                        if s >= 2 and msk[s - 1] == "." and msk[s - 2] not in ".=": continue
                        if s >= 1 and msk[s - 1] == "." and s < 2: continue
                        txt = m.group(1)
                        base = txt.replace("_", "")
                        v = int(base, 16) if base.startswith("0x") else int(base)
                        suf = m.group(2) or ""
                        for d in (+1, -1):
                            nv = v + d
                            if nv < 0: continue
                            new = (hex(nv) if base.startswith("0x") else str(nv)) + suf
                            nl = raw[:s] + new + raw[m.end():]
                            add(li, li, [nl], "lit", raw.strip(), f"{txt}->{nv}@{li+1}:{s}", rules)
                    elif kind == "cmp":
                        op = m.group(1).strip()
                        twin = {"<": "<=", "<=": "<", ">": ">=", ">=": ">", "==": "!=", "!=": "=="}[op]
                        nl = raw[:s] + m.group(1).replace(op, twin) + raw[e:]
                        add(li, li, [nl], "cmp", raw.strip(), f"{op}->{twin}@{li+1}:{s}", rules)
                    else:
                        op = m.group(1); twin = "||" if op == "&&" else "&&"
                        nl = raw[:s] + twin + raw[e:]
                        add(li, li, [nl], "logic", raw.strip(), f"{op}->{twin}@{li+1}:{s}", rules)

    def guard_header(gi):
        """(first, last line of the header, cond text span) of the `if` at line gi, or None."""
        g = GUARD.match(mask_strings(lines[gi]))
        if not g: return None
        j, depth = gi, 0
        while j < end:
            m = mask_strings(lines[j])
            depth += sum(m.count(c) for c in "([") - sum(m.count(c) for c in ")]")
            if m.rstrip().endswith("{") and depth <= 0: return gi, j
            j += 1
            if j - gi > 12: return None
        return None

    for (r0, r1, name) in REGIONS.get(path, []):
        lit_cmp_logic(r0 - 1, r1 - 1, [name], None)
        if INVERT_REGIONS:
            # every `if <cond> {` / `else if <cond> {` header (not `if let`) and every match-arm guard in the region: the condition is negated
            for gi in range(r0 - 1, min(r1, end)):
                h = guard_header(gi)
                if h:
                    g0, g1 = h
                    hdr = "\n".join(lines[g0:g1 + 1]); mh = mask_strings(hdr)
                    mm = re.search(r"\bif\s+", mh)
                    bs = mh.rstrip().rindex("{")
                    cond = hdr[mm.end():bs].rstrip()
                    if cond.lstrip().startswith("let ") or " let " in cond or not cond.strip(): continue
                    nh = hdr[:mm.end()] + f"!({cond})" + hdr[mm.end() + len(cond):]
                    add(g0, g1, nh.split("\n"), "invert", cond.strip()[:50], f"invert guard@{g0+1}", [name])
                else:
                    am = ARM.match(mask_strings(lines[gi]))
                    if am and "let " not in am.group(2):
                        raw = lines[gi]; cs, ce = am.start(2), am.end(2)
                        add(gi, gi, [raw[:cs] + f"!({raw[cs:ce]})" + raw[ce:]], "invert", raw[cs:ce].strip()[:50], f"invert arm@{gi+1}", [name])
        for li in range(r0 - 1, r1):
            if re.match(r"^\s*(?:return )?Some\(", lines[li]) or re.match(r"^\s*(?:return )?Some\(format!", lines[li].lstrip()):
                pass
    for i in range(end):
        msk = mask_strings(lines[i])
        tok = RULE_TOK.search(msk if '"' not in lines[i] else lines[i])
        if not tok or lines[i].lstrip().startswith(("//", "use ", "pub use ")):
            continue
        rule = tok.group(1) or tok.group(2)
        # statement start: the nearest line at or above with an emit call
        s = None
        for k in range(i, max(-1, i - 7), -1):
            if STMT_START.search(mask_strings(lines[k])):
                s = k; break
        if s is None: continue
        # statement end
        depth, e, ok = 0, s, False
        for k in range(s, min(end, s + 20)):
            m = mask_strings(lines[k]); st = m.lstrip() if k > s else m[STMT_START.search(m).start():]
            for ch in st:
                if ch in "([{": depth += 1
                elif ch in ")]}": depth -= 1
            if depth <= 0 and (m.rstrip().endswith(";") or m.rstrip().endswith("}") or m.rstrip().endswith(",")):
                e, ok = k, True; break
        if not ok or lines[s].strip().startswith(("fn ", "pub fn ")): continue
        first = lines[s]
        # the call must be a statement of its own (`self.x(..);`), otherwise only the token mutants apply
        stmt_only = bool(re.match(r"^\s*(?:(?:self\.)?" + EMIT_FN + r"\(|out\.push\(f\()", mask_strings(first))) and mask_strings(lines[e]).rstrip().endswith(";")
        rules = [rule]
        if stmt_only:
            add(s, e, [" " * indent(first) + "();"], "disable", first.strip(), f"disable {rule}", rules)
            # check(id, cond, ..) : cond := false, cond := !(cond)
            if re.match(r"^\s*(?:self\.)?check\(", mask_strings(first)):
                joined = "\n".join(lines[s:e + 1]); mj = mask_strings(joined)
                a0 = mj.index("(") + 1
                depth, commas = 0, []
                for k in range(a0, len(mj)):
                    ch = mj[k]
                    if ch in "([{": depth += 1
                    elif ch in ")]}":
                        if depth == 0: break
                        depth -= 1
                    elif ch == "," and depth == 0: commas.append(k)
                if len(commas) >= 2:
                    c0, c1 = commas[0] + 1, commas[1]
                    cond = joined[c0:c1]
                    for new, kind in (("false", "cond"), (f"!({cond.strip()})", "invert")):
                        nj = joined[:c0] + " " + new + joined[c1:]
                        add(s, e, nj.split("\n"), kind, cond.strip()[:50], f"{kind} {rule}", rules)
        lit_cmp_logic(s, e, rules, None) if stmt_only and re.match(r"^\s*(?:self\.)?check\(", mask_strings(first)) else None
        # enclosing guards, innermost first, bounded by the function
        ind = indent(lines[s]); chain = []
        for k in range(s - 1, -1, -1):
            l = lines[k]
            if not l.strip() or l.strip().startswith("//"): continue
            if indent(l) < ind:
                ind = indent(l)
                if re.match(r"^\s*(pub\s+)?(const\s+)?fn\s", l): break
                if GUARD.match(mask_strings(l)) or ARM.match(mask_strings(l)): chain.append(k)
        for gi in chain:
            h = guard_header(gi)
            if h:
                g0, g1 = h
                m0 = mask_strings(lines[g0])
                gm = GUARD.match(m0)
                cs = gm.start(1)
                # invert the whole condition (when it ends the header line before `{`)
                hdr = "\n".join(lines[g0:g1 + 1]); mh = mask_strings(hdr)
                mm = re.search(r"\bif\s+", mh)
                bs = mh.rstrip().rindex("{")
                cond = hdr[mm.end():bs].rstrip()
                if not cond.lstrip().startswith("let ") and " let " not in cond:
                    nh = hdr[:mm.end()] + f"!({cond})" + hdr[mm.end() + len(cond):]
                    add(g0, g1, nh.split("\n"), "invert", cond.strip()[:50], f"invert guard@{g0+1}", rules)
                lit_cmp_logic(g0, g1, rules, cs)
                # `let` lines just above (limit computations)
                up = g0 - 1; seen = 0
                while up >= 0 and seen < 2:
                    if lines[up].strip() and not lines[up].strip().startswith("//"):
                        if lines[up].lstrip().startswith("let ") and indent(lines[up]) == indent(lines[g0]):
                            lit_cmp_logic(up, up, rules, None)
                        else: break
                        seen += 1
                    up -= 1
            else:
                am = ARM.match(mask_strings(lines[gi]))
                if am:
                    raw = lines[gi]
                    cs, ce = am.start(2), am.end(2)
                    cond = raw[cs:ce]
                    add(gi, gi, [raw[:cs] + f"!({cond})" + raw[ce:]], "invert", cond.strip()[:50], f"invert arm@{gi+1}", rules)
                    lit_cmp_logic(gi, gi, rules, cs)
    return list(muts.values())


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
    ap.add_argument("--pkg", required=True)
    ap.add_argument("--files", nargs="+", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--only", help="a previous out.tsv: rerun only its survived / timeout rows")
    ap.add_argument("--new-only", help="a previous out.tsv: run only the mutants that are not in it")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--workers", type=int, default=2)
    ap.add_argument("--timeout", type=int, default=900)
    ap.add_argument("--cargo-args", default="")
    ap.add_argument("--region", action="append", default=[], help="file:first-last[:name]: token mutants over a line range (checks not reached through an emit call)")
    ap.add_argument("--invert-regions", action="store_true", help="with --region: also negate every if / else-if / match-arm guard condition in the region")
    ap.add_argument("--subdir", default="", help="run cargo in this directory of the tree (a crate outside the workspace, e.g. crates/pcie4-carc)")
    ap.add_argument("--filter", default="", help="regex on the mutant id")
    ap.add_argument("--stage1", default="", help="'file-substring=testbin,testbin;...': a mutant of such a file is first run through these test binaries only (cargo --test NAME); only when they all pass the whole suite runs")
    ap.add_argument("--stage1-only", action="store_true", help="a mutant that passes its stage 1 tests is reported SURVIVED1 and the whole suite does not run (to find the survivors fast; rerun them without this flag with --only)")
    ap.add_argument("--no-baseline", action="store_true", help="the baseline of each worker only builds the tests (the suite is known to pass on this tree)")
    ap.add_argument("--cap-as", type=int, default=0, help="run every cargo test under `prlimit --as=N -- timeout --timeout`; a mutant that hits the memory cap or the timeout is KILLED (cap-timeout)")
    ap.add_argument("--cap", type=int, dest="cap_as", default=argparse.SUPPRESS, help="alias of --cap-as (kept for tools/usbclass/mutate.sh)")
    a = ap.parse_args()
    global INVERT_REGIONS
    INVERT_REGIONS = a.invert_regions
    allm = []
    for r in a.region:
        f, rng, *nm = r.split(":")
        r0, r1 = rng.split("-")
        REGIONS.setdefault(f, []).append((int(r0), int(r1), nm[0] if nm else "region"))
    for f in a.files:
        allm += gen_file(f, open(os.path.join(ROOT, f)).read())
    if a.filter: allm = [m for m in allm if re.search(a.filter, m.id)]
    if a.only:
        keep = {l.split("\t")[0] for l in open(a.only) if l.rstrip("\n").split("\t")[7:8] in (["SURVIVED"], ["TIMEOUT"], ["SURVIVED1"])}
        allm = [m for m in allm if m.id in keep]
    if a.new_only:
        done = {l.split("\t")[0] for l in open(a.new_only)}
        allm = [m for m in allm if m.id not in done]
    if a.list:
        for m in allm: print(m.id, sorted(m.rules), sep="\t")
        print(len(allm), "mutants", file=sys.stderr); return
    scratch = os.environ.get("TMPDIR", "/mnt/bulk/carc-scratch-models/mutio")
    tbase = os.environ.get("CARGO_TARGET_DIR", "/mnt/bulk/carc-target/mutio")
    cores = os.environ.get("MUT_CORES", "1-3,5-7").split(",")
    tag = os.path.splitext(os.path.basename(a.out))[0] + "-"
    lock, results = threading.Lock(), []
    q = list(allm); qlock = threading.Lock()
    outf = open(a.out, "w")

    def prep(w):
        d = os.path.join(scratch, f"w{tag}{w}")
        subprocess.run(["rsync", "-a", "--delete", "--exclude=.git", "--exclude=target", ROOT + "/", d + "/"], check=True)
        return d

    def worker(w):
        d = prep(w)
        env = dict(os.environ, CARGO_TARGET_DIR=f"{tbase}-{tag}{w}", TMPDIR=os.path.join(scratch, f"t{tag}{w}"), CARGO_INCREMENTAL="1")
        os.makedirs(env["TMPDIR"], exist_ok=True)
        if os.environ.get("MUT_RUNNER"):
            # every test binary runs under this wrapper (e.g. "prlimit --as=8589934592 -- timeout 1200"): a binary killed by the cap or the timeout is a failing run, i.e. the mutant is killed
            env["CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER"] = os.environ["MUT_RUNNER"]
        core = cores[w % len(cores)]
        cargo = ["cargo", "test", "-j2", "-p", a.pkg] + a.cargo_args.split()
        wd = os.path.join(d, a.subdir)
        if a.cap_as:
            cmd = ["taskset", "-c", core, "prlimit", f"--as={a.cap_as}", "--", "timeout", str(a.timeout)] + cargo
            base_cmd = ["taskset", "-c", core, "prlimit", f"--as={a.cap_as}", "--", "timeout", "3600"] + cargo
        else:
            cmd = base_cmd = ["taskset", "-c", core] + cargo
        rc, out, _ = run(base_cmd + (["--no-run"] if a.no_baseline else []), wd, env, 3700)
        if rc != 0:
            print(f"worker {w}: baseline FAILED\n{out[-3000:]}", file=sys.stderr); os._exit(2)
        while True:
            with qlock:
                if not q: return
                m = q.pop(0)
            fp = os.path.join(d, m.file)
            orig = open(fp).read(); lines = orig.split("\n")
            lines[m.l0:m.l1 + 1] = m.new_lines
            open(fp, "w").write("\n".join(lines))
            try:
                t0 = time.time()
                tmo = a.timeout + 120 if a.cap_as else a.timeout
                cmd1 = None
                for ent in a.stage1.split(";"):
                    if "=" in ent and ent.split("=")[0] in m.file:
                        sel = sum([["--test", t] for t in ent.split("=")[1].split(",")], [])
                        ci = cmd.index("cargo")
                        di = cmd.index("--", ci) if "--" in cmd[ci:] else len(cmd)
                        cmd1 = cmd[:di] + sel + cmd[di:]
                if cmd1:
                    rc, out, to = run(cmd1, wd, env, tmo)
                    if rc == 0 and not to and a.stage1_only:
                        st, k = "SURVIVED1", ""
                        with lock:
                            outf.write("\t".join([m.id, m.file, str(m.l0 + 1), m.kind, ",".join(sorted(m.rules)), m.orig.replace("\t", " ")[:80], m.new, st, k]) + "\n"); outf.flush()
                        continue
                    if rc == 0 and not to:
                        rc, out, to = run(cmd, wd, env, tmo)
                else:
                    rc, out, to = run(cmd, wd, env, tmo)
            finally:
                open(fp, "w").write(orig)
            capk = bool(a.cap_as) and bool(re.search(r"memory allocation of \d+ bytes failed|Cannot allocate memory|SIGABRT", out))
            if a.cap_as and rc == 124: st, k = "KILLED", "cap-timeout"
            elif to: st, k = "TIMEOUT", ""
            elif rc == 0: st, k = "SURVIVED", ""
            elif "could not compile" in out and "test result" not in out and "FAILED" not in out and not re.search(r"^test .* FAILED", out, re.M): st, k = "CFAIL", ""
            else:
                names = re.findall(r"^test (\S+) \.\.\. FAILED", out, re.M)
                run_b = re.findall(r"Running (?:unittests )?(\S+)", out)
                st, k = "KILLED", " ".join(names[:4]) or ("exit" + str(rc) + ":" + (run_b[-1] if run_b else ""))
            with lock:
                outf.write("\t".join([m.id, m.file, str(m.l0 + 1), m.kind, ",".join(sorted(m.rules)), m.orig.replace("\t", " ")[:80], m.new, st, k]) + "\n"); outf.flush()

    ts = [threading.Thread(target=worker, args=(w,)) for w in range(a.workers)]
    for t in ts: t.start()
    for t in ts: t.join()
    outf.close()
    rows = [l.split("\t") for l in open(a.out)]
    from collections import Counter
    print(Counter(r[7] for r in rows), file=sys.stderr)


if __name__ == "__main__":
    main()
