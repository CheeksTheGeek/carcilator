#!/usr/bin/env python3
"""Instrument a generated Carcilator crate to measure skipping potential (docs/skipping.md).

usage: inst_skip.py <generated main.rs> <masks.txt from CARC_SKIP_MASKS=...> <out main.rs>

Per comb cluster (dc<N>) it records, over the run, in MC[c][tv<<2 | tb<<1 | ch]:
  tv: some variable the cluster reads differs from its value at the cluster's last exit
  tb: some READ BIT (analysis intervals) differs from the value at the last exit        (trick 4a)
  ch: some output changed (the cluster marked anything)
and, for every Nth (default 4th) evaluation with ch == 0 (sampled, scalars only), the perturbation test of trick 4b:
  starting from the state before the evaluation, apply ONE changed input at a time (all other
  changed inputs reverted to the cluster's previous values) and re-run the cluster on a copy:
  PT[c][0] = sampled evaluations, PT[c][1] = those where no single changed input alone moves an
  output ("independent": a taken-path/consulted-input mechanism could have skipped it).
The cluster's consumer class (marks dm = comb readers, cm = clocked readers, om = observers) is
printed with it. Everything is dumped at exit to $SKIP_OUT.
"""
import re
import sys

src_path, masks_path, out_path = sys.argv[1:4]
rate = int(sys.argv[4]) if len(sys.argv) > 4 else 4
s = open(src_path).read()

vtype = {}  # var -> (group, type)
for m in re.finditer(r"pub struct D0g(\d+) \{(.*?)\n\}", s, flags=re.S):
    g = int(m.group(1))
    for f in re.finditer(r"pub v(\d+): ([^,]+),", m.group(2)):
        vtype[int(f.group(1))] = (g, f.group(2).strip())

SCAL = {"u8": 8, "u16": 16, "u32": 32, "u64": 64, "i8": 8, "i16": 16, "i32": 32, "i64": 64, "bool": 1}

clusters = {}
for line in open(masks_path):
    p = line.split()
    c = int(p[1])
    nunits = int(p[3])
    ri = p.index("r")
    wi = p.index("w")
    rd = {}
    for tok in p[ri + 1 : wi]:
        v, iv = tok[1:].split(":")
        exact = not iv.endswith("*")
        lo, hi = iv.rstrip("*").split("-")
        rd.setdefault(int(v), []).append((int(lo), int(hi), exact))
    wr = [int(t[1:]) for t in p[wi + 1 :]]
    clusters[c] = (nunits, rd, wr)

pat = re.compile(r"^pub\(crate\) fn dc(\d+)\(s: &mut D0, k: &mut Kernel<World>\) \{ (.*) \}$", re.M)
extra = []
cls_of = {}
nrep = 0


def rewrite(m):
    global nrep
    c = int(m.group(1))
    body = m.group(2)
    if c not in clusters:
        return m.group(0)
    nunits, rd, wr = clusters[c]
    items = []
    unknown = False
    for v, ivs in sorted(rd.items()):
        if v not in vtype or vtype[v][1] not in SCAL:
            unknown = True
            continue
        g, ty = vtype[v]
        w = SCAL[ty]
        wm = (1 << w) - 1
        mask = 0
        for lo, hi, ex in ivs:
            hi = min(hi, w)
            if lo < hi:
                mask |= ((1 << (hi - lo)) - 1) << lo
        if mask:
            items.append((g, v, mask & wm, wm, ty))
    n = len(items)
    outs_ok = all(v in vtype and vtype[v][1] in SCAL for v in wr)
    testable = (not unknown) and outs_ok and n > 0
    cs = re.findall(r"let (c\d+) = ", body)
    fixed = bool(re.search(r"s\.(dm|cm|om)\[\d+\] \|= 0x[0-9a-f]+u64;", body))
    chk = " | ".join(cs) if cs else "0u64"
    if fixed:
        chk += " | u64::MAX"
    cl = 0
    for i, kx in enumerate(("dm", "cm", "om")):
        if re.search(rf"s\.{kx}\[", body):
            cl |= 1 << i
    cls_of[c] = cl
    extra.append(f"static mut SH{c}: [u64; {max(n, 1)}] = [0; {max(n, 1)}];")

    pure = f"pub(crate) fn dc{c}_pure(s: &mut D0, k: &mut Kernel<World>) -> u64 {{ {body} {chk} }}\n"

    ent = f"let mut __tv = unsafe {{ SHF[{c}] == 0 }}; let mut __tb = __tv; let mut __chg = [false; {max(n,1)}]; let mut __old = [0u64; {max(n,1)}]; "
    if unknown:
        ent += "__tv = true; __tb = true; "
    for i, (g, v, mask, wm, ty) in enumerate(items):
        ent += (
            f"{{ let x = (s.g{g}.v{v} as u64) & {wm:#x}u64; let o = unsafe {{ SH{c}[{i}] }}; __old[{i}] = o; let d = x ^ o; "
            f"if d != 0 {{ __tv = true; __chg[{i}] = true; }} if d & {mask:#x}u64 != 0 {{ __tb = true; }} }} "
        )
    samp = "false"
    if testable:
        samp = f"(unsafe {{ SKN += 1; SKN % {rate} == 0 }})"
    ent += f"let __pre: Option<D0> = if {samp} && unsafe {{ SHF[{c}] != 0 }} {{ Some(s.clone()) }} else {{ None }}; "
    cmpo = " || ".join(f"(s2.g{vtype[v][0]}.v{v} != pre.g{vtype[v][0]}.v{v})" for v in wr) if testable else "false"
    rev = ""
    if testable:
        for i, (g, v, mask, wm, ty) in enumerate(items):
            rev += f"if __chg[{i}] && {i} != __x {{ s2.g{g}.v{v} = __old[{i}] as {ty}; }} "
    pert = ""
    if testable:
        pert = (
            f"if let Some(pre) = __pre {{ if !__ch {{ let mut __indep = true; for __x in 0..{n} {{ if !__chg[__x] {{ continue; }} "
            f"let mut s2 = pre.clone(); {rev}let _ = dc{c}_pure(&mut s2, k); if {cmpo} {{ __indep = false; break; }} }} "
            f"unsafe {{ PT[{c}][0] += 1; if __indep {{ PT[{c}][1] += 1; }} }} }} }} "
        )
    ext = "unsafe { SHF[%d] = 1; " % c
    for i, (g, v, mask, wm, ty) in enumerate(items):
        ext += f"SH{c}[{i}] = (s.g{g}.v{v} as u64) & {wm:#x}u64; "
    ext += f"MC[{c}][((__tv as usize) << 2) | ((__tb as usize) << 1) | (__ch as usize)] += 1; }}"
    nrep += 1
    return (
        f"{pure}pub(crate) fn dc{c}(s: &mut D0, k: &mut Kernel<World>) {{ {ent}"
        f"let __ch = dc{c}_pure(s, k) != 0u64; {pert}{ext} }}"
    )


s = pat.sub(rewrite, s)
ncl = max(clusters) + 1
units = [clusters.get(c, (0, {}, []))[0] for c in range(ncl)]
cls = [cls_of.get(c, 0) for c in range(ncl)]

tail = f"""
static mut MC: [[u64; 8]; {ncl}] = [[0; 8]; {ncl}];
static mut PT: [[u64; 2]; {ncl}] = [[0; 2]; {ncl}];
static mut SHF: [u8; {ncl}] = [0; {ncl}];
static mut SKN: u64 = 0;
static SKU: [u32; {ncl}] = {units!r};
static SKC: [u8; {ncl}] = {cls!r};
static mut SKSE: u64 = 0;
{chr(10).join(extra)}
unsafe extern "C" {{ fn atexit(f: extern "C" fn()) -> i32; }}
#[allow(static_mut_refs)]
extern "C" fn skip_dump() {{ unsafe {{
    let mut o = String::new();
    o += &format!("static_evals {{}}\\n", SKSE);
    for c in 0..{ncl} {{
        let m = MC[c];
        o += &format!("dc {{}} units {{}} cls {{}} {{}} pt {{}} {{}}\\n", c, SKU[c], SKC[c], m.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" "), PT[c][0], PT[c][1]);
    }}
    let _ = std::fs::write(std::env::var("SKIP_OUT").unwrap_or("/dev/null".into()), o);
}} }}
"""
s += tail
s = s.replace("fn real_main() -> i32 {", "fn real_main() -> i32 { unsafe { atexit(skip_dump); }", 1)
s = s.replace(
    "pub fn static_eval(w: &mut World, k: &mut Kernel<World>) {",
    "pub fn static_eval(w: &mut World, k: &mut Kernel<World>) { unsafe { SKSE += 1; }",
    1,
)
# ---- unit level: would a unit whose inputs equal the values at its last run have been skippable? ----
# (the measure of intra-cluster sparse evaluation, trick 4: a pure unit with unchanged inputs gives
# unchanged outputs, so a dirty bit per unit inside a cluster would not run it)
unit_pat = re.compile(r"^pub fn u0_(\d+)\(s: &mut D0\) \{\n(.*?)\n\}\n", re.M | re.S)
uextra = []
unit_ids = []
ref_pat = re.compile(r"s\.g(\d+)\.v(\d+)(\[)?")


def unit_rw(m):
    n = int(m.group(1))
    body = m.group(2)
    writes = set()
    reads = []
    unknown = False
    for line in body.split("\n"):
        w = re.match(r"\s*s\.g(\d+)\.v(\d+)(\[[^=]*\])? (?:[-+*|&^]|<<|>>)?= ", line)
        wv = None
        if w:
            wv = int(w.group(2))
            writes.add(wv)
            rest = line[w.end() :]
        else:
            rest = line
        for r in ref_pat.finditer(rest):
            v = int(r.group(2))
            if r.group(3):
                unknown = True
            reads.append(v)
        if w and w.group(3):
            unknown = True  # indexed write: array state
    items = []
    for v in sorted(set(reads) - writes):
        if v not in vtype or vtype[v][1] not in SCAL:
            unknown = True
            continue
        items.append(v)
    k = len(items)
    unit_ids.append(n)
    uextra.append(f"static mut USH{n}: [u64; {max(k,1)}] = [0; {max(k,1)}];")
    code = f"let mut __same = unsafe {{ UF[{n}] != 0 }} && !{str(unknown).lower()}; "
    for i, v in enumerate(items):
        g, ty = vtype[v]
        code += f"{{ let x = s.g{g}.v{v} as u64; unsafe {{ if x != USH{n}[{i}] {{ __same = false; USH{n}[{i}] = x; }} }} }} "
    code += f"unsafe {{ UF[{n}] = 1; UC[{n}][__same as usize] += 1; }}"
    return f"pub fn u0_{n}(s: &mut D0) {{\n{code}\n{body}\n}}\n"


s = unit_pat.sub(unit_rw, s)
maxu = max(unit_ids) + 1 if unit_ids else 1
s += f"""
static mut UF: [u8; {maxu}] = [0; {maxu}];
static mut UC: [[u64; 2]; {maxu}] = [[0; 2]; {maxu}];
{chr(10).join(uextra)}
"""
s = s.replace(
    "    let _ = std::fs::write(std::env::var(\"SKIP_OUT\")",
    f"    for n in 0..{maxu} {{ if UC[n][0] + UC[n][1] > 0 {{ o += &format!(\"u {{}} {{}} {{}}\\n\", n, UC[n][0], UC[n][1]); }} }}\n    let _ = std::fs::write(std::env::var(\"SKIP_OUT\")",
    1,
)

open(out_path, "w").write(s)
print(f"rewrote {nrep} of {len(clusters)} clusters", file=sys.stderr)
