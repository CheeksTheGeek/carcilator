#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Source mutation of the LOGIC of the bus bridges and crossbars (address translation, burst splitting, ID remapping, arbitration,
response merging). Unlike tools/mutate/mutate.py (which mutates the report sites of a protocol checker, where rule-off is the natural
mutant) the bridges and crossbars have no rule to switch off, so every mutable token of the listed files is mutated:

  lit      an integer literal +1 / -1
  cmp      a comparison operator moved to its boundary twin (< <-> <=, > <-> >=, == <-> !=)
  logic    && <-> ||
  arith    + <-> -, & <-> |, ^ -> |, << <-> >>, * -> +
  minmax   .min( <-> .max(
  bool     true <-> false (an argument, a field value or a return value)
  invert   the condition of an `if` / `while` (and an `if` match-arm guard) negated
  delete   a whole assignment / compound assignment / push statement removed (`();`)

Test, comment, doc, assert, panic, format and attribute lines are not mutated. Each mutant is built in a private copy of the tree and
tested with `cargo test --release -p <pkg>` (the package that owns the file; --no-fail-fast off: the run stops at the first failing
binary). KILLED: the build succeeds and a test fails or panics; CFAIL: does not compile (not counted); TIMEOUT: the run did not end
(never counted as a kill); SURVIVED: every test passes. Every survivor is closed by a new test or explained in
docs/ref/bridges/mutation-report.md.

  tools/mutate/logic.py --out out.tsv [--only prev.tsv] [--list] [--workers 4] [--filter REGEX]
Environment: CARGO_TARGET_DIR (prefix, one dir per worker is appended), TMPDIR, MUT_CORES (cores of the workers, one each).
"""
import argparse, glob, os, re, shutil, subprocess, sys, threading, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from mutate import mask_strings, run, INT, CMP, LOGIC, GUARD, ARM, indent  # noqa: E402

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))

# file -> package whose tests judge it. FAST: the test binaries that link the mutated module (pass 1); FULL=1 (--full): every binary of the package
PKG = {
    "amba": "--lib --test bridges --test bridge_logic --test bridge_logic_lite --test bridge_logic_axiahb --test ahb_ic_logic --test ahb_models --test ahb_addr --test ahb_addr_exact --test ahb_rules",
    "wishbone": "--lib --test wb_models --test wb_logic_w2a --test wb_logic_a2w --test wb_logic_x --test wb_intercon --test wb_rules",
    "avalon": "--lib --test av_models --test av_logic --test av_logic_mm --test av_logic_mm2 --test av_logic_chk --test av_rules",
    "tilelink": "--lib --test tl_bridges --test tl_logic_a --test tl_logic_b --test tl_net --test tl_models --test tl_uncached --test tl_coherent --test tl_rules",
}
# files whose mutants need fewer test binaries than the package default (the others never link the module)
FILE_FAST = {
    "crates/avalon/src/mm/host.rs": "--lib --test av_models --test av_logic --test av_logic_mm --test av_logic_mm2 --test av_logic_mm3 --test av_logic_mm4 --test av_logic_chk --test av_rules",
    "crates/avalon/src/mm/agent.rs": "--lib --test av_models --test av_logic --test av_logic_mm --test av_logic_mm2 --test av_logic_mm3 --test av_logic_mm4 --test av_logic_chk --test av_rules",
    "crates/avalon/src/mm/check.rs": "--lib --test av_models --test av_logic --test av_logic_mm --test av_logic_mm2 --test av_logic_mm3 --test av_logic_mm4 --test av_logic_chk --test av_rules",
    "crates/avalon/src/mm/mod.rs": "--lib --test av_models --test av_logic --test av_logic_mm --test av_logic_mm2 --test av_logic_mm3 --test av_logic_mm4 --test av_logic_chk --test av_rules",
    "crates/avalon/src/mm/harness.rs": "--lib --test av_models --test av_logic --test av_logic_mm --test av_logic_mm2 --test av_logic_mm3 --test av_logic_mm4 --test av_logic_chk --test av_rules",
    "crates/amba/src/chi_fabric.rs": "--lib --test chi_rni_logic",
    # the monitors
    "crates/amba/src/check.rs": "--lib --test check_rules --test models --test axi_logic_chk",
    "crates/amba/src/ahb/check.rs": "--lib --test ahb_rules --test ahb_models --test ahb_logic_chk",
    "crates/amba/src/apb.rs": "--lib --test apb_rules --test apb_models --test apb_logic_chk",
    "crates/amba/src/stream.rs": "--lib --test stream_tests --test stream_logic_chk",
    "crates/tilelink/src/check.rs": "--lib --test tl_rules --test tl_logic_chk --test tl_models",
    "crates/wishbone/src/check.rs": "--lib --test wb_rules --test wb_models --test wb_logic_chk --test wb_logic_w2a --test wb_logic_a2w --test wb_logic_x --test wb_intercon",
    "crates/tilelink/src/bridge.rs": "--lib --test tl_bridges --test tl_logic_a --test tl_models --test tl_rules",
    # coherent models: pass 1 = the binaries that link the module (tl_net is the slow one: only where the module is part of that network)
    "crates/tilelink/src/cache.rs": "--lib --test tl_cache_logic --test tl_hub_logic --test tl_golden_logic --test tl_xbar_logic --test tl_coh_logic --test tl_coherent --test tl_uncached --test tl_models --test tl_rules",
    "crates/tilelink/src/hub.rs": "--lib --test tl_cache_logic --test tl_hub_logic --test tl_golden_logic --test tl_xbar_logic --test tl_coh_logic --test tl_coherent --test tl_uncached --test tl_models --test tl_rules",
    "crates/tilelink/src/sys.rs": "--lib --test tl_flush_dirty --test tl_cache_logic --test tl_hub_logic --test tl_golden_logic --test tl_xbar_logic --test tl_coh_logic --test tl_coherent --test tl_uncached --test tl_models --test tl_rules",
    "crates/tilelink/src/topo.rs": "--lib --test tl_flush_dirty --test tl_xbar_logic --test tl_coh_logic --test tl_net --test tl_coherent --test tl_uncached",
    "crates/tilelink/src/net.rs": "--lib --test tl_net_logic --test tl_xbar_logic --test tl_net",
    "crates/amba/src/ace.rs": "--lib --test ace_chk_logic --test ace_replay_logic --test ace_coh_logic --test ace_system --test ace_pins --test ace_rules",
    "crates/amba/src/ace_sys.rs": "--lib --test ace_quick_logic --test ace_coh_logic --test ace_replay_logic --test ace_system --test ace_pins --test ace_rules",
    "crates/amba/src/ace_pin.rs": "--lib --test ace_quick_logic --test ace_coh_logic --test ace_replay_logic --test ace_system --test ace_pins --test ace_rules",
    "crates/amba/src/chi.rs": "--lib --test chi_chk_logic --test chi_replay_logic --test chi_coh_logic --test chi_system --test chi_pins --test chi_rules",
    "crates/amba/src/chi_sys.rs": "--lib --test chi_ext_logic --test chi_quick_logic --test chi_coh_logic --test chi_replay_logic --test chi_system --test chi_pins --test chi_rules",
    "crates/amba/src/chi_nodes.rs": "--lib --test chi_quick_logic --test chi_coh_logic --test chi_replay_logic --test chi_system --test chi_pins --test chi_rules",
    "crates/amba/src/chi_link.rs": "--lib --test chi_link_logic --test chi_quick_logic --test chi_coh_logic --test chi_replay_logic --test chi_system --test chi_pins --test chi_rules",
    "crates/amba/src/chi_pin.rs": "--lib --test chi_pin_logic --test chi_quick_logic --test chi_coh_logic --test chi_replay_logic --test chi_system --test chi_pins --test chi_rules",
    "crates/tilelink/src/xbar.rs": "--lib --test tl_net --test tl_logic_b --test tl_models --test tl_rules --test tl_coherent --test tl_uncached",
}
# pass 1 of the coherent models: only the pinned logic binary of the family (a mutant that changes a seeded run is judged by the first digest that differs, COH_FAILFAST=1 ends the
# process there); the survivors are re-run with the binaries of FILE_FAST (and --full) in the later passes
PASS1 = {
    "tilelink": "--test tl_cache_logic --test tl_hub_logic --test tl_golden_logic --test tl_coh_logic",
    "crates/tilelink/src/topo.rs": "--test tl_xbar_logic --test tl_coh_logic",
    "crates/tilelink/src/net.rs": "--test tl_net_logic --test tl_xbar_logic",
    "crates/amba/src/ace.rs": "--test ace_chk_logic --test ace_replay_logic",
    "ace": "--test ace_quick_logic --test ace_coh_logic --test ace_replay_logic",
    "crates/amba/src/chi.rs": "--test chi_chk_logic --test chi_replay_logic",
    "crates/amba/src/chi_link.rs": "--test chi_link_logic --test chi_quick_logic --test chi_coh_logic --test chi_replay_logic",
    "crates/amba/src/chi_pin.rs": "--test chi_pin_logic --test chi_quick_logic --test chi_coh_logic --test chi_replay_logic",
    "chi": "--test chi_quick_logic --test chi_coh_logic --test chi_replay_logic",
}
COHERENT = {f for f in list(PASS1) if f.startswith('crates/')} | {'crates/amba/src/ace_sys.rs', 'crates/amba/src/ace_pin.rs', 'crates/amba/src/chi_sys.rs', 'crates/amba/src/chi_nodes.rs', 'crates/tilelink/src/cache.rs', 'crates/tilelink/src/hub.rs', 'crates/tilelink/src/sys.rs'}
FILES = {
    "crates/amba/src/bridge.rs": "amba",
    "crates/amba/src/ahb/ic.rs": "amba",
    "crates/amba/src/ahb/addr.rs": "amba",
    "crates/wishbone/src/bridge.rs": "wishbone",
    "crates/wishbone/src/intercon.rs": "wishbone",
    "crates/avalon/src/bridge.rs": "avalon",
    "crates/tilelink/src/bridge.rs": "tilelink",
    "crates/tilelink/src/xbar.rs": "tilelink",
    # the models and monitors that were first left out: see docs/ref/bridges/mutation-report.md
    "crates/avalon/src/mm/host.rs": "avalon",
    "crates/avalon/src/mm/agent.rs": "avalon",
    "crates/avalon/src/mm/check.rs": "avalon",
    "crates/avalon/src/mm/mod.rs": "avalon",
    "crates/avalon/src/mm/harness.rs": "avalon",
    "crates/amba/src/chi_fabric.rs": "amba",
    # the monitors (the rule-raising code and the state it keeps): see docs/ref/bridges/mutation-report.md
    "crates/amba/src/check.rs": "amba",
    "crates/amba/src/ahb/check.rs": "amba",
    "crates/amba/src/apb.rs": "amba",
    "crates/amba/src/stream.rs": "amba",
    "crates/tilelink/src/check.rs": "tilelink",
    "crates/wishbone/src/check.rs": "wishbone",
    # the coherent models (TileLink TL-C, AMBA ACE / CHI): see docs/ref/bridges/mutation-report.md
    "crates/tilelink/src/cache.rs": "tilelink",
    "crates/tilelink/src/hub.rs": "tilelink",
    "crates/tilelink/src/topo.rs": "tilelink",
    "crates/tilelink/src/sys.rs": "tilelink",
    "crates/tilelink/src/net.rs": "tilelink",
    "crates/amba/src/ace.rs": "amba",
    "crates/amba/src/ace_sys.rs": "amba",
    "crates/amba/src/ace_pin.rs": "amba",
    "crates/amba/src/chi.rs": "amba",
    "crates/amba/src/chi_sys.rs": "amba",
    "crates/amba/src/chi_nodes.rs": "amba",
    "crates/amba/src/chi_link.rs": "amba",
    "crates/amba/src/chi_pin.rs": "amba",
}
# files that hold a monitor next to models: only the 1-based line range of the monitor is mutated
RANGES = {
    "crates/amba/src/apb.rs": (205, 380),
    "crates/amba/src/stream.rs": (181, 296),
}
# packages whose tests also judge a mutant of a monitor (the monitors are used by the bridges and models of the other crates): the second, full pass runs them
EXTRA_PKGS = {
    "crates/amba/src/check.rs": ["wishbone", "avalon", "tilelink"],
    "crates/amba/src/ahb/check.rs": [],
    "crates/amba/src/apb.rs": [],
    "crates/amba/src/stream.rs": [],
}

SKIP = re.compile(r"^\s*(//|#\[|use |pub use |mod |assert|debug_assert|panic!|unreachable!|println!|eprintln!|write!|writeln!|format!)")
ARITH = re.compile(r"(?<![<>=!\-&|+*/^%])( \+ | - | & | \| | \^ | << | >> | \* )(?![<>=])")
ARITH_TWIN = {" + ": " - ", " - ": " + ", " & ": " | ", " | ": " & ", " ^ ": " | ", " << ": " >> ", " >> ": " << ", " * ": " + "}
MINMAX = re.compile(r"\.(min|max)\(")
BOOL = re.compile(r"(?<![\w.])(true|false)(?![\w])")
IFC = re.compile(r"^(\s*(?:\}\s*else\s+)?(?:if|while)\s+)(?!let\b)(.*?)(\s*\{\s*)$")
STMT = re.compile(r"^\s*(?:self\.|[a-z_][a-z_0-9]*(?:\.[a-z_0-9]+|\[[^\]]*\])*)[^=!<>]*?(?:[-+|&^]=|=)(?!=)[^;]*;\s*$")
PUSH = re.compile(r"^\s*[\w.\[\]]+\.(push_back|push|insert|pop_front|clear)\([^;]*\);\s*$")


class Mut:
    def __init__(self, file, ln, kind, orig, new, newline):
        self.file, self.ln, self.kind, self.orig, self.new, self.newline = file, ln, kind, orig, new, newline
        self.id = f"{file}:{ln + 1}:{kind}:{new}"


def gen_file(path):
    lines = open(os.path.join(ROOT, path)).read().split("\n")
    end = len(lines)
    for i, l in enumerate(lines):
        if l.strip().startswith("#[cfg(test)]"):
            end = i; break
    out = []
    in_doc_struct = False
    lo, hi = RANGES.get(path, (1, 10**9))
    for i in range(end):
        raw = lines[i]
        if not lo <= i + 1 <= hi:
            continue
        if not raw.strip() or SKIP.match(raw):
            continue
        msk = mask_strings(raw)
        # struct field / enum variant / signature lines carry no logic
        if re.match(r"^\s*(pub(\([a-z]+\))?\s+)?(fn|struct|enum|impl|trait|type|const|static)\b", raw) and "{" not in msk.split("//")[0].rstrip()[-1:] and not msk.rstrip().endswith("{") is False:
            pass
        if re.match(r"^\s*(pub(\([a-z]+\))?\s+)?(struct|enum|type|trait)\b", raw):
            continue
        if re.match(r"^\s*(pub(\([a-z]+\))?\s+)?[a-z_0-9]+\s*:\s*[A-Za-z<\[(&][^=]*,\s*$", raw) and "=" not in msk:
            continue  # a field declaration
        if re.match(r"^\s*(pub(\([a-z]+\))?\s+)?fn\b", raw):
            # a signature: only default-free, nothing to mutate
            continue
        def add(kind, orig, new, newline):
            if newline != raw:
                out.append(Mut(path, i, kind, orig, new, newline))
        # integer literals
        for m in INT.finditer(msk):
            s, e = m.span()
            pre, post = msk[:s].rstrip()[-1:], msk[e:].lstrip()[:1]
            if pre == "[" and post == "]": continue
            if s >= 2 and msk[s - 1] == "." and msk[s - 2] not in ".=": continue
            if s >= 1 and msk[s - 1] == "." and s < 2: continue
            # a type suffix position like u8 in `as u8` is not matched by INT; array lengths `[0; N]` keep
            if raw[:s].rstrip().endswith(("..", "..=")) and False: continue
            txt = m.group(1); base = txt.replace("_", "")
            v = int(base, 16) if base.startswith("0x") else int(base)
            suf = m.group(2) or ""
            for d in (+1, -1):
                nv = v + d
                if nv < 0: continue
                new = (hex(nv) if base.startswith("0x") else str(nv)) + suf
                add("lit", raw.strip(), f"{txt}->{nv}@{s}", raw[:s] + new + raw[e:])
        for m in CMP.finditer(msk):
            s, e = m.span(); op = m.group(1).strip()
            twin = {"<": "<=", "<=": "<", ">": ">=", ">=": ">", "==": "!=", "!=": "=="}[op]
            add("cmp", raw.strip(), f"{op}->{twin}@{s}", raw[:s] + m.group(1).replace(op, twin) + raw[e:])
        for m in LOGIC.finditer(msk):
            s, e = m.span(); op = m.group(1); twin = "||" if op == "&&" else "&&"
            # `||` of a closure `|| expr` is not matched: LOGIC needs two bars
            add("logic", raw.strip(), f"{op}->{twin}@{s}", raw[:s] + twin + raw[e:])
        for m in ARITH.finditer(msk):
            s, e = m.span(); op = m.group(1)
            # skip a `|` of a match pattern / closure parameter list: the line must have an expression context
            if op == " | " and ("=>" in msk or re.match(r"^\s*\|", msk) or msk.count("|") > 2 or "matches!" in msk): continue
            if op in (" - ",) and re.search(r"->\s*$", msk[:s]): continue
            if op == " * " and re.search(r"[&:]\s*$", msk[:s]): continue
            if op == " & " and re.search(r"(=|\(|,)\s*$", msk[:s]): continue  # a reference
            add("arith", raw.strip(), f"{op.strip()}->{ARITH_TWIN[op].strip()}@{s}", raw[:s] + ARITH_TWIN[op] + raw[e:])
        for m in MINMAX.finditer(msk):
            s, e = m.span(1); twin = "max" if m.group(1) == "min" else "min"
            add("minmax", raw.strip(), f"{m.group(1)}->{twin}@{s}", raw[:s] + twin + raw[e:])
        for m in BOOL.finditer(msk):
            s, e = m.span(1); twin = "false" if m.group(1) == "true" else "true"
            add("bool", raw.strip(), f"{m.group(1)}->{twin}@{s}", raw[:s] + twin + raw[e:])
        m = IFC.match(msk)
        if m:
            # same-length slicing: groups of the masked line index the raw one
            a, b = m.span(2)
            cond = raw[a:b]
            if cond.strip() and not cond.lstrip().startswith("let ") and " let " not in cond and "matches!(" not in cond[:0]:
                add("invert", raw.strip(), f"if !({cond.strip()[:40]})", raw[:a] + f"!({cond})" + raw[b:])
        am = ARM.match(msk)
        if am and "=>" in msk:
            a, b = am.span(2)
            add("invert", raw.strip(), f"arm !({raw[a:b].strip()[:40]})", raw[:a] + f"!({raw[a:b]})" + raw[b:])
        if (STMT.match(msk) or PUSH.match(msk)) and not re.match(r"^\s*(let|return|break|continue)\b", raw):
            add("delete", raw.strip(), "delete", " " * indent(raw) + "();")
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--only", help="previous out.tsv: rerun its SURVIVED / TIMEOUT rows (matched by id)")
    ap.add_argument("--new-only", help="previous out.tsv: run only the mutants not in it")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--workers", type=int, default=4)
    ap.add_argument("--timeout", type=int, default=600)
    ap.add_argument("--filter", default="")
    ap.add_argument("--files", nargs="*", default=list(FILES))
    ap.add_argument("--pass1", action="store_true", help="coherent models: only the pinned logic binary of the family")
    ap.add_argument("--full", action="store_true", help="run every test binary of the package (the second pass over the survivors of the fast pass)")
    a = ap.parse_args()
    allm = []
    for f in a.files:
        allm += gen_file(f)
    if a.filter: allm = [m for m in allm if re.search(a.filter, m.id)]
    if a.only:
        keep = {l.split("\t")[0] for l in open(a.only) if l.rstrip("\n").split("\t")[5:6] in (["SURVIVED"], ["TIMEOUT"])}
        have = {m.id for m in allm}
        print(f"--only: {len(keep)} requested, {len(keep & have)} matched the current source", file=sys.stderr)
        if keep - have: print("UNMATCHED (source changed since the run): rerun the whole file", file=sys.stderr); sys.exit(3)
        allm = [m for m in allm if m.id in keep]
    if a.new_only:
        done = {l.split("\t")[0] for l in open(a.new_only)}
        allm = [m for m in allm if m.id not in done]
    if a.list:
        for m in allm: print(m.id, m.kind, sep="\t")
        from collections import Counter
        c = Counter((m.file, m.kind) for m in allm)
        for k in sorted(c): print(k, c[k], file=sys.stderr)
        print(len(allm), "mutants", file=sys.stderr); return
    scratch = os.environ.get("TMPDIR", "/mnt/bulk/carc-scratch-models/brdp")
    tbase = os.environ.get("CARGO_TARGET_DIR", "/mnt/bulk/carc-target/brdp-mut")
    cores = os.environ.get("MUT_CORES", "1-4,5-8,9-12,13-15").split(",")
    tag = os.path.splitext(os.path.basename(a.out))[0] + "-"
    lock = threading.Lock()
    q = list(allm); qlock = threading.Lock()
    outf = open(a.out, "a")

    def worker(w):
        d = os.path.join(scratch, f"w{tag}{w}")
        subprocess.run(["rsync", "-a", "--delete", "--exclude=.git", "--exclude=target", ROOT + "/", d + "/"], check=True)
        # a copy left mutated by an interrupted run is restored by rsync with the old mtime: touch every source so that cargo rebuilds it
        subprocess.run(["find", d, "-name", "*.rs", "-path", "*/crates/*", "-exec", "touch", "{}", "+"], check=True)
        env = dict(os.environ, CARGO_TARGET_DIR=f"{tbase}-{w}", TMPDIR=os.path.join(scratch, f"t{tag}{w}"), CARGO_INCREMENTAL="1", CARGO_PROFILE_RELEASE_DEBUG="0")
        os.makedirs(env["TMPDIR"], exist_ok=True)
        core = cores[w % len(cores)]
        pk = {FILES[f] for f in a.files}  # baseline of the packages whose files are being mutated
        base = ["taskset", "-c", core, "prlimit", "--as=8589934592", "cargo", "test", "-j4", "--release"]  # every mutant process under an 8 GB address-space cap
        p1 = lambda f: PASS1.get(f) or PASS1["tilelink" if FILES[f] == "tilelink" else ("ace" if "/ace" in f else "chi")]
        def sel(f):
            if a.pass1:
                return ["-p", FILES[f]] + p1(f).split()
            if a.full:  # every binary of the package of the file and of the packages that use it
                return sum([["-p", q] for q in [FILES[f]] + EXTRA_PKGS.get(f, [])], [])
            # the test binaries `*_cohx_*.rs` of the package (written for the survivors of the coherent models) join the judging set of its coherent files
            extra = sorted(os.path.basename(x)[:-3] for x in glob.glob(os.path.join(d, "crates", f.split("/")[1], "tests", "*_cohx_*.rs"))) if f in COHERENT else []
            return ["-p", FILES[f]] + (FILE_FAST.get(f) or PKG[FILES[f]]).split() + sum([["--test", x] for x in extra], [])
        for sl in sorted({tuple(sel(f)) for f in a.files}):  # baseline of every distinct judging set
            rc, out, _ = run(base + list(sl), d, env, 3600)
            if rc != 0:
                print(f"worker {w}: baseline of {' '.join(sl)} FAILED\n{out[-3000:]}", file=sys.stderr); os._exit(2)
        while True:
            with qlock:
                if not q: return
                m = q.pop(0)
            fp = os.path.join(d, m.file)
            orig = open(fp).read(); lines = orig.split("\n")
            lines[m.ln] = m.newline
            open(fp, "w").write("\n".join(lines))
            try:
                # one cargo invocation per test binary, in order, stopping at the first that fails: a mutant killed by the first binary links only that one
                targs = sel(m.file)
                pre, rest = targs[:2], targs[2:]
                groups, cur = [], []
                for tok in rest:
                    if tok in ("--lib", "--test") and cur and not (cur == ["--test"]):
                        groups.append(cur); cur = []
                    cur.append(tok)
                if cur: groups.append(cur)
                if not groups: groups = [[]]
                for g in groups:
                    rc, out, to = run(base + pre + g, d, env, a.timeout)
                    if rc != 0 or to: break
            finally:
                open(fp, "w").write(orig)
            if to: st, k = "KILLED", "resource limit: timeout (a mutant that does not end in the time limit is killed, never left running)"
            elif rc == 0: st, k = "SURVIVED", ""
            elif "could not compile" in out and not re.search(r"^test .* FAILED", out, re.M): st, k = "CFAIL", ""
            else:
                names = re.findall(r"^test (\S+) \.\.\. FAILED", out, re.M)
                if not names and ("memory allocation" in out or "capacity overflow" in out or "Cannot allocate" in out): names = ["resource limit: memory cap"]
                run_b = re.findall(r"Running (?:unittests )?(\S+)", out)
                st, k = "KILLED", " ".join(names[:3]) or ("exit" + str(rc) + ":" + (run_b[-1] if run_b else ""))
            with lock:
                outf.write("\t".join([m.id, m.file, str(m.ln + 1), m.kind, m.orig.replace("\t", " ")[:80], st, k]) + "\n"); outf.flush()

    ts = [threading.Thread(target=worker, args=(w,)) for w in range(a.workers)]
    for t in ts: t.start()
    for t in ts: t.join()
    outf.close()
    from collections import Counter
    print(Counter(l.rstrip("\n").split("\t")[5] for l in open(a.out)), file=sys.stderr)


if __name__ == "__main__":
    main()
