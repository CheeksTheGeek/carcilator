#!/usr/bin/env python3
# dwcensus.py exe(main.rs-debug build, CARC_NO_DC_INLINE=1) main.rs addrs.txt prof.counts out.tsv win0 [win1..]
# Per dirty-walk cluster `dc<N>` of a design: symbol bytes (fast + `_x`), executed bytes per window by region of the generated source
# (prologue / guard / body / xepi / chg / marks, found by `llvm-symbolizer` line:col -> offset in main.rs), runs / changed / slow runs of
# a CARC_PROF_CL run (`prof.counts`: cluster runs changed slow), bits stored by the body (w_put/qv stores), calls per window from the ss.c census.
import sys, re, subprocess, struct, bisect, collections, os
exe, src, addrf, profc, outf = sys.argv[1:6]; wins = sys.argv[6:]
SYMB = "/mnt/bulk/toolchains/llvm-22/bin/llvm-symbolizer"
text = open(src, errors="replace").read()
lines = text.split("\n"); lstart = [0]
for l in lines: lstart.append(lstart[-1] + len(l) + 1)
# --- symbols
syms = []
for l in subprocess.run(["nm", "-C", "-S", "--defined-only", exe], capture_output=True, text=True).stdout.splitlines():
    q = l.split(None, 3)
    if len(q) == 4 and q[2] in "tTwW":
        m = re.search(r"::(dc\d+_x|dc\d+)$", q[3].strip())
        if m: syms.append((int(q[0], 16), int(q[1], 16), m.group(1)))
syms.sort(); starts = [s[0] for s in syms]
size = {s[2]: s[1] for s in syms}
# --- function text of every dc<N> / dc<N>_x
fn = {}
for m in re.finditer(r"\nfn (dc\d+(?:_x)?)\(|\npub\(crate\) fn (dc\d+(?:_x)?)\(", text):
    name = m.group(1) or m.group(2); a = m.start() + 1
    e = text.find("\n\n\n#[", a)
    e = len(text) if e < 0 else e
    fn[name] = (a, e)
MARK = re.compile(r"s\.(?:dm|um|lm|cm|om|tg)\[\d+\] \|=")
def regions(name):
    a, e = fn[name]; t = text[a:e]
    g = t.find("if carcilator_rt::native::quad::xl(")
    fe = t.find("} else {", g) if g >= 0 else -1
    fast0 = fe + 8 if fe >= 0 else 0
    last = 0
    for m in re.finditer(r"break 'u\d+;\n\}", t): last = m.end()
    if last < fast0: last = fast0
    mk = MARK.search(t, last); mk = mk.start() if mk else len(t)
    ch = t.find("let rm", last, mk); ch2 = t.find("ne_all", last, mk)
    chs = min([x for x in (ch, ch2) if x >= 0], default=mk)
    # bounds (relative offsets): prologue [0,g) guard [g,fast0) body [fast0,last) xepi [last,chs) chg [chs,mk) marks [mk,end)
    return a, [("prologue", 0, max(g, 0)), ("guard", max(g, 0), fast0), ("body", fast0, last), ("xepi", last, chs), ("chg", chs, mk), ("marks", mk, len(t))]
reg = {n: regions(n) for n in fn if not n.endswith("_x")}
# --- stored bits of the body (w_put width + plain stores): count `w_put(&mut s.<f>, <total>, <lo>, <w>` widths and `s.<g>.qv<N> =` stores
def stored(name):
    a, e = fn[name]; t = text[a:e]
    bits = 0
    for m in re.finditer(r"w_put\(&mut s\.\w+\.qv\d+, \d+, [^,]+, (\d+),", t): bits += int(m.group(1))
    n_st = len(re.findall(r"s\.g\d+\.qv\d+(?:\[[^\]]*\])? = ", t))
    return bits, n_st
# --- instruction lengths and execution counts
addrs = [int(x, 16) for x in open(addrf).read().split()]
ilen = {addrs[i]: addrs[i + 1] - addrs[i] for i in range(len(addrs) - 1)}
def fsym(a):
    i = bisect.bisect_right(starts, a) - 1
    if i >= 0 and a < syms[i][0] + max(syms[i][1], 1): return syms[i]
    return None
W = []
for w in wins:
    d = {}
    for a, c in struct.iter_unpack("<II", open(w, "rb").read()): d[a] = c
    W.append(d)
# symbolize every executed address inside a dc function
todo = sorted({a for d in W for a in d if fsym(a) and not fsym(a)[2].endswith("_x") or (a in d and fsym(a))})
todo = sorted({a for d in W for a in d if fsym(a)})
inp = "\n".join("0x%x" % a for a in todo) + "\n"
out = subprocess.run([SYMB, "-e", exe, "--no-demangle", "--inlines"], input=inp, capture_output=True, text=True).stdout
blocks = out.split("\n\n")
loc = {}
for a, b in zip(todo, blocks):
    ls = [x for x in b.split("\n") if x]
    # frames are "func\nfile:line:col"; the outermost frame is last
    fl = [x for x in ls if re.search(r":\d+:\d+$", x)]
    if fl:
        m = re.search(r":(\d+):(\d+)$", fl[-1])
        loc[a] = (fl[-1], int(m.group(1)), int(m.group(2)))
# --- per cluster tables
prof = {}
for l in open(profc):
    p = l.split()
    if len(p) >= 4: prof[int(p[0])] = tuple(map(int, p[1:4]))
rows = []
nw = len(W)
clus = sorted({int(re.match(r"dc(\d+)", n).group(1)) for n in size})
EX = collections.defaultdict(collections.Counter); CALLS = collections.Counter(); XCALLS = collections.Counter()
SB = {s[2]: s[0] for s in syms}
DYN = collections.Counter()
LB = collections.defaultdict(lambda: [0, 0])
for d in W:
    for a, cnt in d.items():
        s = fsym(a)
        if s is None: continue
        nm = s[2]
        if nm.endswith("_x"):
            if a == s[0]: XCALLS[nm[:-2]] += cnt
            continue
        if a == s[0]: CALLS[nm] += cnt
        L = ilen.get(a, 0); lc = loc.get(a); r = "unk"
        if lc is not None and nm in reg:
            a0, rs = reg[nm]; off = lstart[lc[1] - 1] + lc[2] - 1 - a0
            for nmr, x, y in rs:
                if x <= off < y: r = nmr; break
        EX[nm][r] += L
        if lc is not None and r == 'body':
            LB[re.sub(r'\d+', 'N', lines[lc[1] - 1].strip())[:170]][0] += L; LB[re.sub(r'\d+', 'N', lines[lc[1] - 1].strip())[:170]][1] += cnt * L
        DYN[r] += cnt
for c in clus:
    f, fx = "dc%d" % c, "dc%d_x" % c
    row = {"c": c, "sym": size.get(f, 0), "symx": size.get(fx, 0), "calls": CALLS[f], "xcalls": XCALLS[f]}
    if f in reg:
        a0, rs = reg[f]
        row["bits"], row["stores"] = stored(f)
        for r in ("prologue", "guard", "body", "xepi", "chg", "marks", "unk"): row["ex_" + r] = EX[f][r] / max(nw, 1)
        row["srclen"] = sum(y - x for _, x, y in rs)
        for nmr, x, y in rs: row["src_" + nmr] = y - x
    row["pruns"], row["pchg"], row["pslow"] = prof.get(c, (0, 0, 0))
    rows.append(row)
keys = ["c", "sym", "symx", "calls", "xcalls", "pruns", "pchg", "pslow", "bits", "stores", "srclen", "src_prologue", "src_guard", "src_body", "src_xepi", "src_chg", "src_marks",
        "ex_prologue", "ex_guard", "ex_body", "ex_xepi", "ex_chg", "ex_marks", "ex_unk"]
with open(outf, "w") as o:
    o.write("\t".join(keys) + "\n")
    for r in rows: o.write("\t".join(str(round(r.get(k, 0), 1)) if isinstance(r.get(k, 0), float) else str(r.get(k, 0)) for k in keys) + "\n")
print("dynamic instructions per window by region", {k: round(v / max(nw, 1)) for k, v in DYN.items()})
print("clusters", len(rows), "wrote", outf)

import json
top = sorted(LB.items(), key=lambda kv: -kv[1][1])[:60]
with open(outf + ".lines", "w") as o:
    for k, v in top: o.write("%d\t%d\t%s\n" % (v[0] // max(nw, 1), v[1] // max(nw, 1), k))

# --- the slow sequences `dc<N>_x`: executed bytes by statement kind (the statement starting at the instruction's column)
XS = collections.defaultdict(lambda: [0, 0, 0])
for d in W:
    for a, cnt in d.items():
        s = fsym(a)
        if s is None or not s[2].endswith("_x"): continue
        lc = loc.get(a)
        if lc is None: k = "unlocated"
        else:
            ln = lines[lc[1] - 1]; seg = ln[lc[2] - 1: lc[2] + 70]
            seg = re.split(r"[;{}]", seg)[0]
            k = re.sub(r"\d+", "N", seg.strip())[:90]
        L = ilen.get(a, 0)
        XS[k][0] += L; XS[k][1] += cnt * L; XS[k][2] += 1
with open(outf + ".xlines", "w") as o:
    for k, v in sorted(XS.items(), key=lambda kv: -kv[1][0])[:50]: o.write("%d\t%d\t%d\t%s\n" % (v[0] // max(nw, 1), v[1] // max(nw, 1), v[2] // max(nw, 1), k))

# --- raw (not digit-normalised) hottest body lines, with dynamic instruction count and bytes per execution of the line
RL = collections.defaultdict(lambda: [0, 0, 0])
for d in W:
    for a, cnt in d.items():
        s = fsym(a)
        if s is None or s[2].endswith("_x"): continue
        lc = loc.get(a)
        if lc is None: continue
        k = lc[1]
        RL[k][0] += ilen.get(a, 0); RL[k][1] += cnt; RL[k][2] += 1
with open(outf + ".rawlines", "w") as o:
    for k, v in sorted(RL.items(), key=lambda kv: -kv[1][1])[:80]:
        o.write("%d\t%d\t%d\t%d\t%s\n" % (k, v[0] // max(nw, 1), v[1] // max(nw, 1), v[2] // max(nw, 1), lines[k - 1][:150].replace("\n", " ")))

if os.environ.get("DW_UNK"):
    c = int(os.environ["DW_UNK"]); nm = "dc%d" % c
    base, sz = [(s[0], s[1]) for s in syms if s[2] == nm][0]
    with open(outf + ".unk", "w") as o:
        for a in sorted(x for d in W[:1] for x in d):
            if base <= a < base + sz:
                lc = loc.get(a)
                r = "unk"
                if lc is not None and nm in reg:
                    a0, rs = reg[nm]; off = lstart[lc[1] - 1] + lc[2] - 1 - a0
                    for nmr, x, y in rs:
                        if x <= off < y: r = nmr; break
                o.write("%x\t%s\t%d\t%s\n" % (a, "-" if lc is None else "%d:%d" % (lc[1], lc[2]), W[0][a], r))
