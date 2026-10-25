#!/usr/bin/env python3
"""S1 spike generator: synthetic Rust shaped like Carcilator v2 output (docs/design-v2.md 3.1/3.3).

Emits a Cargo workspace for one design "shape":
  --layout hier-1crate   one lib crate `m`, one module per Definition (layout (a))
  --layout hier-crates   one lib crate per Definition group + `top` crate (layouts (b)/(c))
  --layout flat          Verilator shape: one State struct holding every instance's signals,
                         per-instance eval functions, one crate

Each Definition has: a State struct (fields f0..fN; f0-f3 are input ports, f4-f7 output ports),
`chunk_i(s: &mut S)` eval functions of straight-line bitvector ops on u8..u128 and [u64;N]
(wide ops go through the prebuilt `s1rt` rlib), an `eval` that interleaves chunks with instance
calls, a cold `init`, and `checksum`.  The same per-Definition op program is rendered by the
hier and flat emitters, so hier and flat builds must produce identical checksums.

Op counts / signal counts are set from measurements of real designs (see docs/spikes/s1-build-time.md).
"""
import argparse
import json
import math
import os
import random
import re
import shutil
import sys

# ---------------------------------------------------------------- type model

SCALAR_BITS = {"u8": 8, "u16": 16, "u32": 32, "u64": 64, "u128": 128}


def mask_lit(ty, w):
    bits = SCALAR_BITS[ty]
    if w >= bits:
        return None
    return "0x%x%s" % ((1 << w) - 1, ty)


def rand_width(rng, ty):
    if ty == "u8":
        return 1 if rng.random() < 0.55 else rng.randint(2, 8)
    if ty == "u16":
        return rng.randint(9, 16)
    if ty == "u32":
        return 32 if rng.random() < 0.45 else rng.randint(17, 32)
    if ty == "u64":
        return 64 if rng.random() < 0.6 else rng.randint(33, 64)
    return rng.randint(65, 128)


# field type mix, from reference-Verilator root structs (veer: CData 76% IData 20% SData 2% QData 2%)
FIELD_MIX = [("u8", 0.70), ("u16", 0.03), ("u32", 0.215), ("u64", 0.04), ("u128", 0.005), ("W", 0.01)]
# op result type mix (Verilator promotes to 32-bit for most expression evaluation)
OP_MIX = [("u32", 0.55), ("u8", 0.20), ("u64", 0.15), ("u16", 0.05), ("u128", 0.05)]
WIDE_LIMBS = [3, 4, 8]


def pick(rng, mix):
    r = rng.random()
    acc = 0.0
    for k, p in mix:
        acc += p
        if r < acc:
            return k
    return mix[-1][0]


class Field:
    __slots__ = ("ty", "w", "n")

    def __init__(self, ty, w=0, n=0):
        self.ty = ty  # u8..u128 or 'W'
        self.w = w
        self.n = n  # limbs for W

    def rust(self):
        return "[u64; %d]" % self.n if self.ty == "W" else self.ty


# ---------------------------------------------------------------- chunk generator


class ChunkGen:
    """Generates one straight-line chunk body as a list of source lines (hier spelling: s.fN)."""

    def __init__(self, rng, fields, wide_frac, wb_prob):
        self.rng = rng
        self.fields = fields
        self.wide_idx = {}
        for i, f in enumerate(fields):
            if f.ty == "W":
                self.wide_idx.setdefault(f.n, []).append(i)
        self.scalar_idx = [i for i, f in enumerate(fields) if f.ty != "W"]
        self.by_type = {}
        for i, f in enumerate(fields):
            if f.ty != "W":
                self.by_type.setdefault(f.ty, []).append(i)
        self.wide_frac = wide_frac if self.wide_idx else 0.0
        self.wb_prob = wb_prob
        self.cursor = 0

    def next_field(self):
        n = len(self.fields)
        for _ in range(n):
            i = 8 + self.cursor % (n - 8)
            self.cursor += 1
            if self.fields[i].ty != "W":
                return i
        return 8

    # value = (name, ty, w) ; ty in scalar or ('W', n)
    def gen(self, nops, start_tmp=0):
        """Straight-line chunk.  Tracks 'known significant bits' (kw) per value so shifts/masks do not
        let LLVM prove temps constant (that would make the synthetic code vanish under -O)."""
        rng = self.rng
        fields = self.fields
        nf = len(fields)
        win = rng.sample(range(nf), min(nf, 48)) if nf > 48 else list(range(nf))
        swin = [i for i in win if fields[i].ty != "W"] or self.scalar_idx
        lines = []
        pool = []  # (name, ty, w, kw) ; ty may be ('W', n)
        unused = []
        tmp = [start_tmp]
        B = SCALAR_BITS

        def newname():
            tmp[0] += 1
            return "t%d" % (tmp[0] - 1)

        def read_field(ty, wide_n=None):
            if wide_n is not None:
                return "s.f%d" % rng.choice(self.wide_idx[wide_n])
            if ty in self.by_type and rng.random() < 0.9:
                i = rng.choice(self.by_type[ty])
            else:
                i = rng.choice(self.scalar_idx)
            f = fields[i]
            if f.ty == ty:
                return "s.f%d" % i, B[ty]
            return "(s.f%d as %s)" % (i, ty), min(B[f.ty], B[ty])

        def get(ty, lit=True):
            """-> (expr, kw)"""
            r = rng.random()
            if lit and r < 0.05:
                w = rand_width(rng, ty)
                return "0x%x%s" % (rng.getrandbits(w) | 1, ty), B[ty]
            if r < 0.30 or not pool:
                return read_field(ty)
            if unused and rng.random() < 0.9:
                k = max(0, len(unused) - 1 - int(rng.expovariate(0.7)))
                for kk in range(len(unused) - 1, max(-1, len(unused) - 9), -1):
                    if pool[unused[kk]][1] == ty and rng.random() < 0.9:
                        k = kk
                        break
                idx = unused.pop(k)
            else:
                idx = max(0, len(pool) - 1 - int(rng.expovariate(0.15)))
            name, vty, w, kw = pool[idx]
            if isinstance(vty, tuple):
                return "(%s[0] as %s)" % (name, ty), B[ty]
            if vty == ty:
                return name, kw
            return "(%s as %s)" % (name, ty), min(kw, B[ty])

        def getw(n):
            cand = [i for i in range(max(0, len(pool) - 12), len(pool)) if isinstance(pool[i][1], tuple) and pool[i][1][1] == n]
            if cand and rng.random() < 0.5:
                idx = rng.choice(cand)
                if idx in unused:
                    unused.remove(idx)
                return pool[idx][0]
            return read_field(None, n)

        def emit(ty, w, expr, kw=None):
            name = newname()
            bits = B[ty] if not isinstance(ty, tuple) else 0
            if not isinstance(ty, tuple) and w < bits and rng.random() < 0.35:
                expr = "(%s) & %s" % (expr, mask_lit(ty, w))
                kw = min(kw if kw is not None else bits, w)
            else:
                w = bits
                kw = kw if kw is not None else bits
            lines.append("    let %s: %s = %s;" % (name, ty if not isinstance(ty, tuple) else "[u64; %d]" % ty[1], expr))
            pool.append((name, ty, w, kw))
            unused.append(len(pool) - 1)
            return name

        def store(name, ty):
            i = self.next_field()
            f = fields[i]
            src = name if f.ty == ty else "(%s as %s)" % (name, f.ty)
            lines.append("    s.f%d = %s;" % (i, src))

        def maybe_writeback(name, ty):
            if isinstance(ty, tuple):
                return
            if rng.random() < self.wb_prob:
                store(name, ty)
                for u in range(len(unused) - 1, -1, -1):
                    if pool[unused[u]][0] == name:
                        unused.pop(u)
                        break

        for _ in range(nops):
            if rng.random() < self.wide_frac:
                n = rng.choice(list(self.wide_idx))
                k = rng.random()
                if k < 0.3:
                    emit(("W", n), 0, "rt::wxor(&%s, &%s)" % (getw(n), getw(n)))
                elif k < 0.5:
                    emit(("W", n), 0, "rt::wand(&%s, &%s)" % (getw(n), getw(n)))
                elif k < 0.65:
                    emit(("W", n), 0, "rt::wor(&%s, &%s)" % (getw(n), getw(n)))
                elif k < 0.8:
                    emit(("W", n), 0, "rt::wadd(&%s, &%s)" % (getw(n), getw(n)))
                elif k < 0.9:
                    emit(("W", n), 0, "rt::wshl(&%s, %d)" % (getw(n), rng.randint(1, 63 * n)))
                else:
                    emit(("W", n), 0, "rt::wmux(%s != 0, &%s, &%s)" % (get("u8", False)[0], getw(n), getw(n)))
                continue
            ty = pick(rng, OP_MIX)
            w = rand_width(rng, ty)
            bits = B[ty]
            k = rng.random()
            if k < 0.36:
                a, ka = get(ty, False)
                b, kb = get(ty)
                op = rng.choice("&|^")
                kw = min(ka, kb) if op == "&" else max(ka, kb)
                nm = emit(ty, w, "%s %s %s" % (a, op, b), kw)
            elif k < 0.54:
                a, ka = get(ty, False)
                b, kb = get(ty)
                f = rng.choice(["wrapping_add", "wrapping_sub", "wrapping_add", "wrapping_mul"])
                nm = emit(ty, w, "%s.%s(%s)" % (a, f, b))
            elif k < 0.62:
                a, ka = get(ty, False)
                nm = emit(ty, bits, "%s << %d" % (a, rng.randint(1, max(1, bits // 2))))
            elif k < 0.70:
                a, ka = get(ty, False)
                nm = emit(ty, bits, "%s >> %d" % (a, rng.randint(1, max(1, min(ka, bits) // 2))), max(1, ka // 2))
            elif k < 0.74:
                a, ka = get(ty, False)
                nm = emit(ty, w, "!%s" % a)
            elif k < 0.84:
                c, _ = get("u8", False)
                a, ka = get(ty, False)
                b, kb = get(ty)
                if a == b:
                    b = "!" + a
                    kb = bits
                nm = emit(ty, w, "if %s != 0 { %s } else { %s }" % (c, a, b), max(ka, kb))
            elif k < 0.91:
                a, ka = get(ty, False)
                b, kb = get(ty)
                cmp_ = rng.choice(["<", ">", "==", "!=", "<=", ">="])
                nm = emit("u8", 1, "(%s %s %s) as u8" % (a, cmp_, b), 1)
                ty = "u8"
            elif k < 0.95:
                a, ka = get(ty, False)
                nm = emit("u8", 1, "(%s != 0) as u8" % a, 1)
                ty = "u8"
            elif k < 0.97:
                a, ka = get(ty, False)
                nm = emit("u8", 1, "(%s.count_ones() & 1) as u8" % a, 1)
                ty = "u8"
            else:
                t2 = "u64" if bits <= 64 else "u128"
                a, ka = get(t2, False)
                b, kb = get(t2)
                sh = rng.randint(1, B[t2] // 2)
                nm = emit(t2, B[t2], "(%s << %d) | %s" % (a, sh, b))
                ty = t2
            maybe_writeback(nm, ty)

        for idx in list(unused):
            name, ty, w, kw = pool[idx]
            if isinstance(ty, tuple):
                cands = self.wide_idx.get(ty[1])
                if cands:
                    lines.append("    s.f%d = %s;" % (rng.choice(cands), name))
                continue
            store(name, ty)
        return lines, tmp[0]


def gen_cold(rng, fields, nops):
    """Straight-line init code: constant stores and a few folded ops (Verilator __Slow shape)."""
    lines = []
    sc = [i for i, f in enumerate(fields) if f.ty != "W"]
    done = 0
    while done < nops:
        i = rng.choice(sc)
        f = fields[i]
        w = f.w
        c = "0x%x%s" % (rng.getrandbits(w), f.ty)
        j = rng.choice(sc)
        if rng.random() < 0.5:
            lines.append("    s.f%d = %s;" % (i, c))
            done += 1
        else:
            lines.append("    s.f%d = (s.f%d as %s) ^ %s;" % (i, j, f.ty, c))
            done += 2
    return lines


# ---------------------------------------------------------------- design model


class Def:
    def __init__(self, did, name):
        self.did = did
        self.name = name
        self.fields = []
        self.chunks = []  # list of list[str]
        self.cold = []  # list of list[str]
        self.children = []  # list of (child Def, child_instance_name)
        self.glue = []  # per child: list of lines (hier spelling, with {c} = child field prefix)
        self.group = None


def make_fields(rng, n):
    fs = []
    for i in range(n):
        if i < 8:
            fs.append(Field("u32", 32))
            continue
        t = pick(rng, FIELD_MIX)
        if t == "W":
            fs.append(Field("W", 0, rng.choice(WIDE_LIMBS)))
        else:
            fs.append(Field(t, rand_width(rng, t)))
    return fs


def build_def(rng, d, ops, cold_ops, sigs_per_op, wide_frac, chunk):
    nf = max(16, int(math.ceil(ops * sigs_per_op)) + 8)
    d.fields = make_fields(rng, nf)
    wb = min(0.5, max(0.01, sigs_per_op))
    cg = ChunkGen(rng, d.fields, wide_frac, wb)
    nch = max(1, int(round(ops / chunk)))
    per = max(1, ops // nch)
    tmp = 0
    for c in range(nch):
        lines, tmp = cg.gen(per if c < nch - 1 else ops - per * (nch - 1))
        d.chunks.append(lines)
    # cold: chunks of ~chunk ops
    cn = max(0, cold_ops)
    while cn > 0:
        k = min(cn, max(chunk, 1000))
        d.cold.append(gen_cold(rng, d.fields, k))
        cn -= k


def lognorm_sizes(rng, n, mean, sigma=1.0, lo=20):
    raw = [rng.lognormvariate(0, sigma) for _ in range(n)]
    s = sum(raw) / n
    return [max(lo, int(r / s * mean)) for r in raw]


def build_design(args):
    rng = random.Random(args.seed)
    T = args.ops
    G = args.groups
    m_leaf = args.leaf_ops
    m_sub = args.sub_ops or args.leaf_ops
    top_ops = max(200, args.leaf_ops)
    n_inst = max(G, int((T - top_ops - G * m_sub) / m_leaf))
    R = args.repl
    cold_total = args.cold_ops
    cold_per_op = cold_total / max(1, T)

    defs = []

    def newdef(name):
        d = Def(len(defs), name)
        defs.append(d)
        return d

    top = newdef("top")
    build_def(rng, top, top_ops, int(top_ops * cold_per_op), args.sigs_per_op, args.wide_frac, args.chunk)
    # distribute instances over groups
    per_group = [n_inst // G + (1 if g < n_inst % G else 0) for g in range(G)]
    subs = []
    for g in range(G):
        sub = newdef("sub%d" % g)
        sub.group = g
        build_def(rng, sub, m_sub, int(m_sub * cold_per_op), args.sigs_per_op, args.wide_frac, args.chunk)
        n_def = max(1, int(math.ceil(per_group[g] / R)))
        sizes = lognorm_sizes(rng, n_def, m_leaf)
        leaves = []
        for k in range(n_def):
            ld = newdef("g%d_l%d" % (g, k))
            ld.group = g
            build_def(rng, ld, sizes[k], int(sizes[k] * cold_per_op), args.sigs_per_op, args.wide_frac, args.chunk)
            leaves.append(ld)
        for j in range(per_group[g]):
            sub.children.append((leaves[j % n_def], "c%d" % j))
        subs.append(sub)
    for g, sub in enumerate(subs):
        top.children.append((sub, "c%d" % g))
    return defs, top


def glue_for(rng, parent, child, cname):
    """lines run around a child instance call: drive 4 inputs from parent fields, fold 4 outputs back."""
    pre = []
    post = []
    pf = [i for i, f in enumerate(parent.fields) if f.ty != "W"]
    for p in range(4):
        i = rng.choice(pf)
        f = parent.fields[i]
        pre.append("    s.%s.f%d = s.f%d as u32;" % (cname, p, i) if f.ty != "u128" else "    s.%s.f%d = (s.f%d as u32);" % (cname, p, i))
    for p in range(4, 8):
        i = rng.choice(pf)
        f = parent.fields[i]
        post.append("    s.f%d ^= (s.%s.f%d as %s)%s;" % (i, cname, p, f.ty, " & " + mask_lit(f.ty, f.w) if mask_lit(f.ty, f.w) else ""))
    return pre, post


# ---------------------------------------------------------------- emitters

FILE_HDR = "// generated by tools/s1/gen.py -- do not edit\n#![allow(unused, non_snake_case, clippy::all)]\n"


def struct_text(d, child_ty_of, flat=False):
    out = ["#[repr(C)]", "pub struct S {"]
    for i, f in enumerate(d.fields):
        out.append("    pub f%d: %s," % (i, f.rust()))
    for ch, cn in d.children:
        out.append("    pub %s: %s," % (cn, child_ty_of(ch)))
    out.append("}")
    return "\n".join(out)


def checksum_lines(d, child_cs):
    out = ["pub fn checksum(s: &S, a: &mut u64) {"]
    for i, f in enumerate(d.fields):
        if f.ty == "W":
            out.append("    for x in s.f%d.iter() { *a = a.rotate_left(5) ^ *x; }" % i)
        elif f.ty == "u128":
            out.append("    *a = a.rotate_left(5) ^ (s.f%d as u64) ^ ((s.f%d >> 64) as u64);" % (i, i))
        else:
            out.append("    *a = a.rotate_left(5) ^ (s.f%d as u64);" % i)
    for ch, cn in d.children:
        out.append("    %s(&s.%s, a);" % (child_cs(ch), cn))
    out.append("}")
    return "\n".join(out)


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)


RT_LIB = r'''//! Prebuilt runtime stand-in: wide-value helpers (u64 limbs).  Built once, never per design.
#![allow(clippy::all)]
#[inline] pub fn wxor<const N: usize>(a: &[u64; N], b: &[u64; N]) -> [u64; N] { let mut r = [0u64; N]; for i in 0..N { r[i] = a[i] ^ b[i]; } r }
#[inline] pub fn wand<const N: usize>(a: &[u64; N], b: &[u64; N]) -> [u64; N] { let mut r = [0u64; N]; for i in 0..N { r[i] = a[i] & b[i]; } r }
#[inline] pub fn wor<const N: usize>(a: &[u64; N], b: &[u64; N]) -> [u64; N] { let mut r = [0u64; N]; for i in 0..N { r[i] = a[i] | b[i]; } r }
#[inline] pub fn wadd<const N: usize>(a: &[u64; N], b: &[u64; N]) -> [u64; N] {
    let mut r = [0u64; N]; let mut c = false;
    for i in 0..N { let (x, c1) = a[i].overflowing_add(b[i]); let (y, c2) = x.overflowing_add(c as u64); r[i] = y; c = c1 | c2; }
    r
}
#[inline] pub fn wshl<const N: usize>(a: &[u64; N], k: u32) -> [u64; N] {
    let limb = (k / 64) as usize; let bit = k % 64; let mut r = [0u64; N];
    for i in limb..N { let lo = a[i - limb] << bit; let hi = if bit != 0 && i > limb { a[i - limb - 1] >> (64 - bit) } else { 0 }; r[i] = lo | hi; }
    r
}
#[inline] pub fn wmux<const N: usize>(c: bool, a: &[u64; N], b: &[u64; N]) -> [u64; N] { if c { *a } else { *b } }
#[inline] pub fn wlow<const N: usize>(a: &[u64; N]) -> u64 { a[0] }
'''


def emit_def_module(d, mode, rng_glue, inst=None, names=None):
    """Return source text of the module for Definition d.
    mode 'hier': S struct + chunk fns on S.  names(child)->(type path, eval path, cs path, init path, new path)
    """
    L = [FILE_HDR, "use s1rt as rt;\n"]
    attr = "#[inline(never)]\n" if names["inline_never"] else ""
    L.append(struct_text(d, lambda c: names["ty"](d, c)))
    L.append("")
    nch = len(d.chunks)
    for i, ch in enumerate(d.chunks):
        L.append("%sfn chunk%d(s: &mut S) {" % (attr, i))
        L.extend(ch)
        L.append("}")
    for i, ch in enumerate(d.cold):
        L.append("#[cold]\n#[inline(never)]\nfn cold%d(s: &mut S) {" % i)
        L.extend(ch)
        L.append("}")
    # init
    L.append("pub fn init(s: &mut S) {")
    for i in range(len(d.cold)):
        L.append("    cold%d(s);" % i)
    for ch, cn in d.children:
        L.append("    %s(&mut s.%s);" % (names["init"](d, ch), cn))
    L.append("}")
    # eval: interleave chunks and child calls evenly
    L.append("pub fn eval(s: &mut S) {")
    nchild = len(d.children)
    seq = []
    # schedule: children spread across chunk boundaries
    ci = 0
    for i in range(nch):
        seq.append(("chunk", i))
        want = int(round((i + 1) * nchild / nch)) if nch else nchild
        while ci < want:
            seq.append(("child", ci))
            ci += 1
    while ci < nchild:
        seq.append(("child", ci))
        ci += 1
    for kind, i in seq:
        if kind == "chunk":
            L.append("    chunk%d(s);" % i)
        else:
            ch, cn = d.children[i]
            pre, post = d.glue[i]
            L.extend(pre)
            L.append("    %s(&mut s.%s);" % (names["eval"](d, ch), cn))
            L.extend(post)
    L.append("}")
    L.append(checksum_lines(d, lambda c: names["cs"](d, c)))
    return "\n".join(L) + "\n"


def cargo_toml(name, deps, lib=True, extra=""):
    s = '[package]\nname = "%s"\nversion = "0.0.0"\nedition = "2024"\n\n' % name
    if lib:
        s += '[lib]\npath = "src/lib.rs"\n\n'
    s += "[dependencies]\n"
    for dn, dp in deps:
        s += '%s = { path = "%s" }\n' % (dn, dp)
    s += extra
    return s


MODEL_TMPL = r'''
pub struct Model {
    pub top: %(top_ty)s,
}
impl Model {
    pub fn new() -> Box<Model> {
        unsafe {
            let l = core::alloc::Layout::new::<Model>();
            let p = std::alloc::alloc_zeroed(l) as *mut Model;
            if p.is_null() { std::alloc::handle_alloc_error(l); }
            let mut b = Box::from_raw(p);
            %(init)s(&mut b.top);
            b
        }
    }
    pub fn set_inputs(&mut self, c: u64) {
        self.top.f0 = c as u32;
        self.top.f1 = (c >> 3) as u32 ^ 0x5a5a;
        self.top.f2 = (c.wrapping_mul(0x9e3779b97f4a7c15) >> 32) as u32;
        self.top.f3 = (c >> 1) as u32;
    }
    pub fn eval(&mut self) { %(eval)s(&mut self.top); }
    pub fn checksum(&self) -> u64 { let mut a = 0u64; %(cs)s(&self.top, &mut a); a }
}
'''

BENCH_MAIN = r'''use std::time::Instant;
fn main() {
    let cycles: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut m = %(krate)s::Model::new();
    // probe: pick a cycle count giving ~1 s unless one is given
    let cycles = if cycles == 0 {
        let t = Instant::now();
        for c in 0..20u64 { m.set_inputs(c); m.eval(); }
        let per = t.elapsed().as_secs_f64() / 20.0;
        let n = ((1.0 / per) as u64).clamp(20, 50_000_000);
        println!("probe_cycles {}", n);
        m = %(krate)s::Model::new();
        n
    } else { cycles };
    let t = Instant::now();
    for c in 0..cycles { m.set_inputs(c); m.eval(); }
    let dt = t.elapsed().as_secs_f64();
    println!("cycles {} ns_per_cycle {:.1} checksum {:016x}", cycles, dt * 1e9 / cycles as f64, m.checksum());
}
'''


def emit_hier(defs, top, args, out):
    rng = random.Random(args.seed + 1)
    for d in defs:
        d.glue = []
        for ch, cn in d.children:
            d.glue.append(glue_for(rng, d, ch, cn))
    one = args.layout == "hier-1crate"
    inl = args.inline_attr == "never"
    deps_rt = [("s1rt", "../rt")]
    os.makedirs(out, exist_ok=True)
    write(out + "/rt/Cargo.toml", cargo_toml("s1rt", []))
    write(out + "/rt/src/lib.rs", RT_LIB)
    members = ["rt"]
    if one:
        ml = []
        for d in defs:
            names = dict(
                inline_never=inl,
                ty=lambda p, c: "crate::d%d::S" % c.did,
                eval=lambda p, c: "crate::d%d::eval" % c.did,
                cs=lambda p, c: "crate::d%d::checksum" % c.did,
                init=lambda p, c: "crate::d%d::init" % c.did,
            )
            write(out + "/m/src/d%d.rs" % d.did, emit_def_module(d, "hier", rng, names=names))
            ml.append("pub mod d%d;" % d.did)
        lib = FILE_HDR + "\n".join(ml) + "\n" + MODEL_TMPL % dict(top_ty="d0::S", init="d0::init", eval="d0::eval", cs="d0::checksum")
        write(out + "/m/src/lib.rs", lib)
        write(out + "/m/Cargo.toml", cargo_toml("m", deps_rt))
        members.append("m")
        krate = "m"
        edit_def = next(d for d in defs if d.group == args.groups // 2 and d.name.startswith("g"))
        edit_file = "m/src/d%d.rs" % edit_def.did
    else:
        G = args.groups
        for g in range(G):
            gd = [d for d in defs if d.group == g]
            sub = gd[0]
            ml = []
            for d in gd:
                names = dict(
                    inline_never=inl,
                    ty=lambda p, c: "crate::d%d::S" % c.did,
                    eval=lambda p, c: "crate::d%d::eval" % c.did,
                    cs=lambda p, c: "crate::d%d::checksum" % c.did,
                    init=lambda p, c: "crate::d%d::init" % c.did,
                )
                write(out + "/g%d/src/d%d.rs" % (g, d.did), emit_def_module(d, "hier", rng, names=names))
                ml.append("pub mod d%d;" % d.did)
            write(out + "/g%d/src/lib.rs" % g, FILE_HDR + "\n".join(ml) + "\n")
            write(out + "/g%d/Cargo.toml" % g, cargo_toml("g%d" % g, deps_rt))
            members.append("g%d" % g)
        names = dict(
            inline_never=inl,
            ty=lambda p, c: "g%d::d%d::S" % (c.group, c.did),
            eval=lambda p, c: "g%d::d%d::eval" % (c.group, c.did),
            cs=lambda p, c: "g%d::d%d::checksum" % (c.group, c.did),
            init=lambda p, c: "g%d::d%d::init" % (c.group, c.did),
        )
        topsrc = emit_def_module(top, "hier", rng, names=names)
        lib = FILE_HDR + "pub mod d0;\n" + MODEL_TMPL % dict(top_ty="d0::S", init="d0::init", eval="d0::eval", cs="d0::checksum")
        write(out + "/top/src/d0.rs", topsrc)
        write(out + "/top/src/lib.rs", lib)
        write(out + "/top/Cargo.toml", cargo_toml("top", deps_rt + [("g%d" % g, "../g%d" % g) for g in range(G)]))
        members.append("top")
        krate = "top"
        edit_def = next(d for d in defs if d.group == G // 2 and d.name.startswith("g"))
        edit_file = "g%d/src/d%d.rs" % (edit_def.group, edit_def.did)
    write(out + "/bench/Cargo.toml", cargo_toml("bench", deps_rt + [(krate, "../" + krate)], lib=False, extra='\n[[bin]]\nname = "bench"\npath = "src/main.rs"\n'))
    write(out + "/bench/src/main.rs", BENCH_MAIN % dict(krate=krate))
    members.append("bench")
    write_workspace(out, members)
    return edit_file


def write_workspace(out, members):
    ws = "[workspace]\nresolver = \"3\"\nmembers = [%s]\n\n[profile.release]\nopt-level = 2\ncodegen-units = 16\ndebug = false\npanic = \"abort\"\nincremental = false\n" % ", ".join('"%s"' % m for m in members)
    write(out + "/Cargo.toml", ws)


def emit_flat(defs, top, args, out):
    """One State struct for the whole design (Verilator's shape); per-instance eval fns on it."""
    rng = random.Random(args.seed + 1)
    for d in defs:
        d.glue = []
        for ch, cn in d.children:
            d.glue.append(glue_for(rng, d, ch, cn))
    inl = args.inline_attr == "never"
    # enumerate instances depth-first
    insts = []  # (inst_id, def, parent_inst, cname)

    def walk(d, parent, cname):
        iid = len(insts)
        insts.append((iid, d, parent, cname))
        kids = []
        for ch, cn in d.children:
            kids.append(walk(ch, iid, cn))
        insts[iid] = (iid, d, parent, cname, kids)
        return iid

    walk(top, None, None)
    os.makedirs(out, exist_ok=True)
    write(out + "/rt/Cargo.toml", cargo_toml("s1rt", []))
    write(out + "/rt/src/lib.rs", RT_LIB)
    fld = re.compile(r"\bs\.f(\d+)\b")
    state = ["#[repr(C)]", "pub struct S {"]
    ml = []
    for iid, d, parent, cname, kids in insts:
        for i, f in enumerate(d.fields):
            state.append("    pub i%d_f%d: %s," % (iid, i, f.rust()))
    state.append("}")
    write(out + "/m/src/state.rs", FILE_HDR + "\n".join(state) + "\n")
    attr = "#[inline(never)]\n" if inl else ""
    for iid, d, parent, cname, kids in insts:
        pre = "i%d_f" % iid
        L = [FILE_HDR, "use s1rt as rt;\nuse crate::state::S;\n"]
        sub = lambda m: "s.%s%s" % (pre, m.group(1))
        for i, ch in enumerate(d.chunks):
            L.append("%sfn chunk%d(s: &mut S) {" % (attr, i))
            L.extend(fld.sub(sub, l) for l in ch)
            L.append("}")
        for i, ch in enumerate(d.cold):
            L.append("#[cold]\n#[inline(never)]\nfn cold%d(s: &mut S) {" % i)
            L.extend(fld.sub(sub, l) for l in ch)
            L.append("}")
        L.append("pub fn init(s: &mut S) {")
        for i in range(len(d.cold)):
            L.append("    cold%d(s);" % i)
        for k in kids:
            L.append("    crate::i%d::init(s);" % k)
        L.append("}")
        L.append("pub fn eval(s: &mut S) {")
        nch = len(d.chunks)
        nchild = len(d.children)
        seq = []
        ci = 0
        for i in range(nch):
            seq.append(("chunk", i))
            want = int(round((i + 1) * nchild / nch)) if nch else nchild
            while ci < want:
                seq.append(("child", ci))
                ci += 1
        while ci < nchild:
            seq.append(("child", ci))
            ci += 1
        for kind, i in seq:
            if kind == "chunk":
                L.append("    chunk%d(s);" % i)
            else:
                kid = kids[i]
                pre_l, post_l = d.glue[i]
                cn = d.children[i][1]
                cpre = "i%d_f" % kid
                for l in pre_l:
                    l = l.replace("s.%s.f" % cn, "s.%s" % cpre)
                    L.append(fld.sub(sub, l))
                L.append("    crate::i%d::eval(s);" % kid)
                for l in post_l:
                    l = l.replace("s.%s.f" % cn, "s.%s" % cpre)
                    L.append(fld.sub(sub, l))
        L.append("}")
        L.append("pub fn checksum(s: &S, a: &mut u64) {")
        for i, f in enumerate(d.fields):
            n = "s.i%d_f%d" % (iid, i)
            if f.ty == "W":
                L.append("    for x in %s.iter() { *a = a.rotate_left(5) ^ *x; }" % n)
            elif f.ty == "u128":
                L.append("    *a = a.rotate_left(5) ^ (%s as u64) ^ ((%s >> 64) as u64);" % (n, n))
            else:
                L.append("    *a = a.rotate_left(5) ^ (%s as u64);" % n)
        for k in kids:
            L.append("    crate::i%d::checksum(s, a);" % k)
        L.append("}")
        write(out + "/m/src/i%d.rs" % iid, "\n".join(L) + "\n")
        ml.append("pub mod i%d;" % iid)
    lib = FILE_HDR + "pub mod state;\n" + "\n".join(ml) + "\n"
    model = MODEL_TMPL % dict(top_ty="state::S", init="i0::init", eval="i0::eval", cs="i0::checksum")
    model = model.replace("self.top.f", "self.top.i0_f")
    write(out + "/m/src/lib.rs", lib + model)
    write(out + "/m/Cargo.toml", cargo_toml("m", [("s1rt", "../rt")]))
    write(out + "/bench/Cargo.toml", cargo_toml("bench", [("s1rt", "../rt"), ("m", "../m")], lib=False, extra='\n[[bin]]\nname = "bench"\npath = "src/main.rs"\n'))
    write(out + "/bench/src/main.rs", BENCH_MAIN % dict(krate="m"))
    write_workspace(out, ["rt", "m", "bench"])
    edit = [i for i in insts if i[1].name.startswith("g") and i[1].group == args.groups // 2][0]
    return "m/src/i%d.rs" % edit[0]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--layout", choices=["hier-1crate", "hier-crates", "flat"], required=True)
    ap.add_argument("--ops", type=int, required=True, help="hot ops executed per cycle (flat count)")
    ap.add_argument("--cold-ops", type=int, default=0)
    ap.add_argument("--sigs-per-op", type=float, default=0.08)
    ap.add_argument("--wide-frac", type=float, default=0.005)
    ap.add_argument("--repl", type=int, default=1, help="instances per leaf Definition (shared-code factor)")
    ap.add_argument("--groups", type=int, default=16)
    ap.add_argument("--leaf-ops", type=int, default=400, help="mean ops per leaf Definition")
    ap.add_argument("--sub-ops", type=int, default=0)
    ap.add_argument("--chunk", type=int, default=1000, help="ops per eval function")
    ap.add_argument("--inline-attr", choices=["never", "none"], default="never")
    ap.add_argument("--seed", type=int, default=1)
    args = ap.parse_args()
    if os.path.exists(args.out):
        shutil.rmtree(args.out)
    defs, top = build_design(args)
    if args.layout == "flat":
        edit = emit_flat(defs, top, args, args.out)
    else:
        edit = emit_hier(defs, top, args, args.out)
    # stats
    hot = sum(sum(1 for l in c if l.lstrip().startswith("let ")) for d in defs for c in d.chunks)
    nfields = sum(len(d.fields) for d in defs)
    meta = dict(args=vars(args), defs=len(defs), hier_code_ops=hot, hier_fields=nfields, edit_file=edit)

    def count_inst(d):
        return 1 + sum(count_inst(c) for c, _ in d.children)

    n_inst = count_inst(top)

    def count_ops(d):
        return sum(sum(1 for l in c if l.lstrip().startswith("let ")) for c in d.chunks) + sum(count_ops(c) for c, _ in d.children)

    def count_fields(d):
        return len(d.fields) + sum(count_fields(c) for c, _ in d.children)

    meta["instances"] = n_inst
    meta["flat_hot_ops"] = count_ops(top)
    meta["flat_fields"] = count_fields(top)
    with open(args.out + "/meta.json", "w") as f:
        json.dump(meta, f, indent=1)
    src = sum(os.path.getsize(os.path.join(r, fn)) for r, _, fs in os.walk(args.out) for fn in fs if fn.endswith(".rs"))
    print(json.dumps({k: meta[k] for k in ("defs", "instances", "hier_code_ops", "flat_hot_ops", "flat_fields", "edit_file")}), "src_bytes", src)


if __name__ == "__main__":
    main()
