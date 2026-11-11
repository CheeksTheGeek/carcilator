// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! How the four-state bodies read and write the planes of a native two-plane field: the one place that knows the
//! layout.
//!
//! The elements of a two-plane array, and the non-blocking shadow `n<N>` of a variable, are either a packed
//! integer (`w <= MAX_QUAD`: the value plane in the low `w` bits, the unknown plane above them) or `[u64; 2K]`
//! limbs (the `K` value limbs, then the `K` unknown limbs, each plane masked to `w`). A two-plane scalar variable
//! of the top struct is two fields, the value plane `qv<N>` (typed like the two-state variable, `[u64; K]` limbs
//! above 64 bits) and the unknown plane `qx<N>` at the end of the struct (lane v8-xsplit); the `*_split` functions
//! name those. Every function returns Rust text: an expression of type `Qn<_, w>` (`carcilator_rt::native::qp`) for
//! a read, a statement for a write. The callers pass a packed field as a place expression (`s.n5`, `s.v5[p]`).

use super::quad::{qpath, targs};
use super::{Off, ty};

const QP: &str = "carcilator_rt::native::qp";

/// The `Qn` of the whole packed field `f` of width `w`.
pub(crate) fn read_packed(f: &str, w: u32) -> String {
    format!("{}::from_packed({f})", qpath(w))
}

/// The `Qn` of the bits `[off +: lw]` of the limb field `f` of logical width `rw` (the limbs the select covers are
/// read in place; bits outside the field read X, LRM 11.5.1).
pub(crate) fn read_limbs(f: &str, rw: u32, off: &Off, lw: u32) -> String {
    match off {
        Off::Never => format!("{}::all_x()", qpath(lw)),
        Off::Const(0) if lw == rw => format!("{}::from_field(&{f})", qpath(rw)),
        Off::Const(c) => format!("{QP}::qsel{}(&{f}, {rw}, {c}i64)", targs(lw)),
        Off::Dyn(e) => format!(
            "(match {e} {{ Some(lb) => {QP}::qsel{}(&{f}, {rw}, lb), None => {}::all_x() }})",
            targs(lw),
            qpath(lw)
        ),
    }
}

/// [`read_limbs`] of the planes of the split wide variable `v` of `pre` (`qv<v>`, `qx<v>`, `K` limbs each): only the
/// limbs the select covers are read, and no packed copy of the variable is made (lane v8-xslow).
pub(super) fn read_planes(pre: &str, v: usize, rw: u32, off: &Off, lw: u32) -> String {
    let (pv, px) = (format!("{pre}.qv{v}"), format!("{pre}.qx{v}"));
    match off {
        Off::Never => format!("{}::all_x()", qpath(lw)),
        Off::Const(0) if lw == rw => format!("{}::from_planes(&{pv}, &{px})", qpath(rw)),
        Off::Const(c) => format!("{QP}::qsel_pl{}(&{pv}, &{px}, {rw}, {c}i64)", targs(lw)),
        Off::Dyn(e) => format!(
            "(match {e} {{ Some(lb) => {QP}::qsel_pl{}(&{pv}, &{px}, {rw}, lb), None => {}::all_x() }})",
            targs(lw),
            qpath(lw)
        ),
    }
}

/// The statement storing the `Qn` expression `q` (of the variable's width) into both planes of the split wide
/// variable `v` of `pre`, in place, and making the X-present bit agree with the unknown plane.
pub(super) fn write_planes(pre: &str, v: usize, q: &str) -> String {
    let put = format!("{q}.to_planes(&mut {pre}.qv{v}, &mut {pre}.qx{v})");
    match crate::fast::xbit(v) {
        None => format!("{{ {put}; }}\n"),
        Some(b) => format!(
            "{{ let nz = {put}; {}; }}\n",
            crate::fast::xb_put_txt(pre, b, "nz")
        ),
    }
}

/// The statement storing `q` into the bits at `lb` of the split wide variable `v` of `pre` (logical width `qw`), in
/// place; the X-present bit follows (see `quad::xb_after_put`).
pub(super) fn write_planes_bits(pre: &str, v: usize, qw: u32, lb: &str, q: &str) -> String {
    let put = format!("{QP}::qput_pl(&mut {pre}.qv{v}, &mut {pre}.qx{v}, {qw}, {lb}, qq)");
    match crate::fast::xbit(v) {
        None => format!("{{ let qq = {q}; {put}; }}\n"),
        Some(b) => format!(
            "{{ let qq = {q}; let unk = {put}; if unk {{ {on}; }} else if {t} != 0 {{ let nz = carcilator_rt::native::quad::plane_nz(&{pre}.qx{v}); {sync}; }} }}\n",
            on = crate::fast::xb_put_txt(pre, b, "true"),
            t = crate::fast::xb_test(pre, v).unwrap_or_else(|| "1u64".into()),
            sync = crate::fast::xb_put_txt(pre, b, "nz")
        ),
    }
}

/// The packed integer holding the `Qn` expression `q` of width `w`.
pub(crate) fn pack(q: &str, w: u32) -> String {
    let t = ty(2 * w);
    format!("{{ let q = {q}; (q.v as {t}) | ((q.u as {t}) << {w}) }}")
}

/// The statement storing the `Qn` expression `q` (of width `w`) into the whole packed field `x`.
pub(crate) fn write_packed(x: &str, w: u32, q: &str) -> String {
    let t = ty(2 * w);
    format!("{{ let q = {q}; {x} = (q.v as {t}) | ((q.u as {t}) << {w}); }}\n")
}

/// The statement storing `q` into the bits at `lb` (an `i64` expression) of the packed field `x` of width `w`: both
/// planes of the selected bits are replaced, a select outside the field drops the write.
pub(crate) fn write_packed_bits(x: &str, w: u32, lb: &str, q: &str) -> String {
    let t = ty(2 * w);
    format!(
        "{{ let q = {q}; let o = {}::from_packed({x}).set_slice({lb}, q); {x} = (o.v as {t}) | ((o.u as {t}) << {w}); }}\n",
        qpath(w)
    )
}

/// The statement storing the `Qn` expression `q` (of the field's width) into the whole limb field `x`.
pub(crate) fn write_limbs(x: &str, q: &str) -> String {
    format!("{q}.to_field(&mut {x});\n")
}

/// The statement storing `q` into the bits at `lb` of the limb field `x` of logical width `qw`, in place.
pub(crate) fn write_limbs_bits(x: &str, qw: u32, lb: &str, q: &str) -> String {
    format!("{QP}::qput(&mut {x}, {qw}, {lb}, {q});\n")
}

/// The `Qn` of the whole split variable `v` of the struct `pre` (width `w <= MAX_QUAD`): the planes are read in
/// place, no packing.
pub(super) fn read_split(pre: &str, v: usize, w: u32) -> String {
    format!("{}::raw({pre}.qv{v}, {pre}.qx{v})", qpath(w))
}

/// The statement storing the `Qn` expression `q` (of width `w <= MAX_QUAD`) into both planes of the split
/// variable `v` of `pre`.
pub(super) fn write_split(pre: &str, v: usize, q: &str) -> String {
    let sync = crate::fast::xb_sync(pre, v, 1);
    format!("{{ let q = {q}; {pre}.qv{v} = q.v; {pre}.qx{v} = q.u; {sync} }}\n")
}

/// The statement storing `q` into the bits at `lb` (an `i64` expression) of the split variable `v` of `pre`
/// (width `w <= MAX_QUAD`): both planes of the selected bits are replaced, a select outside the variable drops
/// the write.
pub(super) fn write_split_bits(pre: &str, v: usize, w: u32, lb: &str, q: &str) -> String {
    let sync = crate::fast::xb_sync(pre, v, 1);
    format!(
        "{{ let q = {q}; let o = {}::raw({pre}.qv{v}, {pre}.qx{v}).set_slice({lb}, q); {pre}.qv{v} = o.v; {pre}.qx{v} = o.u; {sync} }}\n",
        qpath(w)
    )
}

/// `body` (statements mutating the packed wide field `t`, `2K` limbs) applied to the planes of the split wide
/// variable `v` of `pre`: the packed field is built (`load`: from the planes; else from zero, for a body that
/// writes every limb), mutated, and split again.
pub(super) fn with_packed_wide(pre: &str, v: usize, qw: u32, load: bool, body: &str) -> String {
    if body.is_empty() {
        return String::new();
    }
    let n = 2 * super::kw(qw);
    let init = if load {
        format!("carcilator_rt::native::quad::qpack::<{n}>(&{pre}.qv{v}, &{pre}.qx{v})")
    } else {
        format!("[0u64; {n}]")
    };
    let sync = crate::fast::xb_sync(pre, v, qw);
    format!(
        "{{ let mut t: [u64; {n}] = {init};\n{body}carcilator_rt::native::quad::qunpack(&t, &mut {pre}.qv{v}, &mut {pre}.qx{v}); {sync} }}\n"
    )
}
