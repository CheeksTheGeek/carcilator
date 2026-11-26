// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The typed fast emitter: a CIR body of two-state values of at most 128 bits becomes straight
//! Rust over native integers (`u8`..`u128`), reading and writing the fields of a per-Definition
//! state struct (`struct D<def>`, fields `v<var>`, NBA shadows `n<var>`, children `c<k>`).
//!
//! Every value is kept canonical (bits above its width are zero), so a mask is emitted only
//! where an operation can set bits above the width (add, sub, mul, shifts left, not, neg) and
//! the width is smaller than the Rust type. The operation semantics are those of
//! `carcilator_rt::native::ops` (which mirror `carc-interp`) specialised to two-state values:
//! operands of a binary operation are extended to the wider width (signed only if both are),
//! the operation is computed at that width and the result is fitted (truncated or zero
//! extended) to the result type; division and modulus by zero give 0 (X dropped to 0); shifts
//! take the unsigned amount, an amount at or beyond the operand width gives 0 (or the sign for
//! `>>>` of a signed operand).
//!
//! Verilator code read: `V3Number.cpp` `opAdd`/`opShiftL` style helpers are not used; the
//! emitted shape follows `V3EmitCFunc.h` `visit(AstNodeBiop)` (operate on the C word types, mask
//! the result with `VL_MASK_*` only when the width is not the word width, lines ~395-470 and
//! `V3EmitCFunc.cpp` `emitVarDecl`).

use crate::ty::{Res, unsup};
use carc_ir::{
    Arg, ArgDir, Block, BlockId, Body, Callee, CaseItem, CaseMode, Const, DefId, Design, HierRoot,
    Idx, Lifetime, Op, PackedView, Place, Terminator, Type, ValueDef, ValueId, VarId, VarKind,
    WriteKind,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::rc::Rc;

mod defn;
mod layout;
pub(crate) mod qfield;
pub(crate) mod quad;
mod scan;
mod wide;
pub(crate) use quad::{CellInfo, no_quad, quad_cells};
pub(crate) use wide::prelude_wide;

/// Children (Definition per child position) of every Definition that has instances.
pub(crate) type ChildMap = HashMap<DefId, Vec<DefId>>;

/// Largest width of a wide native value (`[u64; K]`): 16 777 216 bits, which is past the widest SystemVerilog vector
/// (16 777 215 bits), so no variable is refused by width (lane v9-calip; Caliptra's FIFO storage is 524 288 bits).
/// `CARC_MAX_WIDE=262144` = the limit before that (the buses of the HammerBlade pods are 107 520 bits),
/// `CARC_MAX_WIDE=16384` = the old limit of every wide value.
pub(crate) fn max_wide() -> u32 {
    static V: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *V.get_or_init(|| {
        std::env::var("CARC_MAX_WIDE")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(16_777_216)
    })
}

/// Widest variable that is a wide native field on its own account: 20 480 bits (the 19 320-bit
/// shift registers of the Caliptra NTT). A variable above it is a native field only as a bus
/// (`bus_ok` in `stat.rs`: every access a constant-offset slice, at most a few whole-variable
/// copies), because each op of the static emitter materialises its operands as `[u64; K]` locals.
/// `CARC_NO_BUS=1` keeps every variable above it a kernel value (A/B switch).
pub(crate) const PLAIN_WIDE: u32 = 20480;

/// Are buses above [`PLAIN_WIDE`] native fields at all?
pub(crate) fn bus_enabled() -> bool {
    std::env::var_os("CARC_NO_BUS").is_none()
}

/// The widest variable the plan may consider for a wide native field.
pub(crate) fn max_wide_var() -> u32 {
    if bus_enabled() {
        max_wide()
    } else {
        max_wide().min(PLAIN_WIDE)
    }
}

thread_local! {
    /// Wide (more than 128 bits) variables and arrays `(Definition, variable)` that the plan keeps
    /// as native `[u64; K]` fields: the static units are their only users (`stat.rs wide_native`).
    static WIDE_NATIVE: RefCell<std::collections::HashSet<(usize, usize)>> =
        RefCell::new(Default::default());
}

thread_local! {
    /// Variables `(Definition, variable)` that a `force` names and that stay native fields with a
    /// force mask (`fa`/`fe`/`fv` beside `v`, lane v8-cal3): every blocking store of static code
    /// puts the forced bits back, a `force`/`release` statement sets and clears the mask.
    static FORCED_NATIVE: RefCell<std::collections::HashSet<(usize, usize)>> =
        RefCell::new(Default::default());
}

/// Replace the set of forced native variables; returns the previous set.
pub(crate) fn set_forced_native(
    s: std::collections::HashSet<(usize, usize)>,
) -> std::collections::HashSet<(usize, usize)> {
    FORCED_NATIVE.with(|c| std::mem::replace(&mut *c.borrow_mut(), s))
}

/// The forced native variables (`(Definition, variable)`).
pub(crate) fn forced_native_set() -> std::collections::HashSet<(usize, usize)> {
    let mut s = FORCED_NATIVE.with(|c| c.borrow().clone());
    // (a forced four-state variable counts once the plan has made it a two-plane field)
    FORCED_QUAD.with(|f| {
        QUAD_NATIVE.with(|q| {
            let q = q.borrow();
            s.extend(f.borrow().iter().filter(|k| q.contains(*k)).copied());
        })
    });
    s
}

thread_local! {
    /// Four-state variables `(Definition, variable)` that a `force` names and that may stay native two-plane
    /// fields with a force mask (the register blocks' `hwif_in` of Caliptra, forced by its testbench): they are
    /// forced natives exactly when the plan made them two-plane fields ([`quad_w`]), else kernel cells.
    static FORCED_QUAD: RefCell<std::collections::HashSet<(usize, usize)>> =
        RefCell::new(Default::default());
}

/// Replace the set of forced four-state variables that may be native; returns the previous set.
pub(crate) fn set_forced_quad(
    s: std::collections::HashSet<(usize, usize)>,
) -> std::collections::HashSet<(usize, usize)> {
    FORCED_QUAD.with(|c| std::mem::replace(&mut *c.borrow_mut(), s))
}

/// Does a `force` name this variable while it is a native field (with a force mask)? A two-plane
/// variable counts once the plan has made it one: its mask `fe` has the logical width (a bit forced
/// in both planes), its forced value `fv` the layout of the field ([`qf_phys`]).
pub(crate) fn is_forced_native(def: usize, v: usize) -> bool {
    FORCED_NATIVE.with(|c| c.borrow().contains(&(def, v)))
        || (FORCED_QUAD.with(|c| c.borrow().contains(&(def, v)))
            && QUAD_NATIVE.with(|c| c.borrow().contains(&(def, v))))
}

/// Can a `force` name this four-state variable while it is a native two-plane field? A plain variable
/// that would be a two-plane field without the force (`CARC_NO_QFORCE=1`, generation time, keeps every
/// forced four-state variable in a kernel cell).
pub(crate) fn force_quad_candidate(d: &Design, def: DefId, v: VarId) -> bool {
    if std::env::var_os("CARC_NO_QFORCE").is_some()
        || std::env::var_os("CARC_NO_FORCE_NATIVE").is_some()
        || !xspec_on()
    {
        return false;
    }
    let var = &d.defs[def].vars[v];
    if !matches!(var.kind, VarKind::Variable { .. }) || var.init.is_some() || var.attrs.forceable {
        return false;
    }
    let df = &d.defs[def];
    let cont_driven = df.procs.iter().any(|p| {
        p.kind == carc_ir::ProcKind::ContAssign
            && df.bodies[p.body].values.iter().any(|vd| {
                matches!(&vd.op, Op::Write { place, .. }
                    if place.root().is_some_and(|r| matches!(r, Place::Var(x) | Place::Hier(_, x) if *x == v)))
            })
    });
    !cont_driven
        && d.types.bits_info(var.ty).is_some_and(|i| i.four_state)
        && quad_candidate(d, def, v).is_some()
}

/// The statement that puts the forced bits of the native two-plane variable `{pre}.{f}{v}` (logical
/// width `qw`) back after a store: the mask `fe` has the logical width and applies to both planes of the
/// field, `fv` holds the forced four-state value in the field's layout.
pub(crate) fn force_fix_q(pre: &str, f: char, v: usize, qw: u32) -> String {
    if qw <= MAX_QUAD {
        let t = ty(2 * qw);
        format!(
            "if {pre}.fa{v} {{ let m = ({pre}.fe{v} as {t}) | (({pre}.fe{v} as {t}) << {qw}); {pre}.{f}{v} = ({pre}.{f}{v} & !m) | ({pre}.fv{v} & m); }}\n"
        )
    } else {
        let k = kw(qw);
        // the mask of limb `i`: an integer field up to 128 bits, an array above
        let limb = if qw <= 128 {
            "((*fe >> (64 * i as u32)) as u64)".to_string()
        } else {
            "fe[i]".to_string()
        };
        if f == 'v' {
            // the live field of a wide two-plane variable is the two planes `qv<N>`, `qx<N>` (`qsplit.rs`
            // refuses an in-place index store into the packed name), the forced value `fv<N>` stays packed
            // limbs; the X-present bit follows the unknown plane
            let sync = xb_sync(pre, v, qw);
            format!(
                "if {pre}.fa{v} {{ let fe = &{pre}.fe{v}; for i in 0..{k} {{ let m = {limb}; {pre}.qv{v}[i] = ({pre}.qv{v}[i] & !m) | ({pre}.fv{v}[i] & m); {pre}.qx{v}[i] = ({pre}.qx{v}[i] & !m) | ({pre}.fv{v}[{k} + i] & m); }} {sync} }}\n"
            )
        } else {
            // (the non-blocking shadow of a wide variable stays packed limbs, `nshadow_split`)
            format!(
                "if {pre}.fa{v} {{ let fe = &{pre}.fe{v}; for i in 0..{k} {{ let m = {limb}; {pre}.{f}{v}[i] = ({pre}.{f}{v}[i] & !m) | ({pre}.fv{v}[i] & m); {pre}.{f}{v}[{k} + i] = ({pre}.{f}{v}[{k} + i] & !m) | ({pre}.fv{v}[{k} + i] & m); }} }}\n"
            )
        }
    }
}

/// The statement that puts the forced bits of the native variable `{pre}.v{v}` (width `rw`) back
/// after a blocking store: `fa` is set while any bit is forced, `fe` holds the forced bits and
/// `fv` their values (`carc-interp` `store_cell`: a write to a forced bit is discarded).
pub(crate) fn force_fix(pre: &str, v: usize, rw: u32) -> String {
    force_fix_in(pre, 'v', v, rw)
}

/// The same for the non-blocking shadow `{pre}.n{v}` before the commit pass copies it to `v`: a
/// non-blocking store to a forced bit is discarded like a blocking one (`carc-interp` `store_cell`).
pub(crate) fn force_fix_shadow(pre: &str, v: usize, rw: u32) -> String {
    force_fix_in(pre, 'n', v, rw)
}

fn force_fix_in(pre: &str, f: char, v: usize, rw: u32) -> String {
    if rw > 128 {
        format!(
            "if {pre}.fa{v} {{ for i in 0..{} {{ {pre}.{f}{v}[i] = ({pre}.{f}{v}[i] & !{pre}.fe{v}[i]) | ({pre}.fv{v}[i] & {pre}.fe{v}[i]); }} }}\n",
            kw(rw)
        )
    } else {
        format!(
            "if {pre}.fa{v} {{ {pre}.{f}{v} = ({pre}.{f}{v} & !{pre}.fe{v}) | ({pre}.fv{v} & {pre}.fe{v}); }}\n"
        )
    }
}

/// Is the variable one a `force` can name while it stays a native field? A two-state bit vector
/// that is a plain variable (no resolved net, no initialiser: the forced value has no other
/// home). `CARC_NO_FORCE_NATIVE=1` keeps every forced variable in a kernel cell (A/B switch).
pub(crate) fn force_native_candidate(d: &Design, def: DefId, v: VarId) -> bool {
    let why = |why: &str| {
        if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
            eprintln!("FORCE-NATIVE no: {} ({why})", d.defs[def].vars[v].name);
        }
        false
    };
    if std::env::var_os("CARC_NO_FORCE_NATIVE").is_some() {
        return false;
    }
    let var = &d.defs[def].vars[v];
    if !matches!(var.kind, VarKind::Variable { .. }) {
        return why("not a plain variable (net or parameter)");
    }
    if var.init.is_some() {
        return why("has an initialiser");
    }
    if var.attrs.forceable {
        return why("forceable attribute");
    }
    // A variable a continuous assignment drives (an `assign`, a port connection of a flattened
    // hierarchy) goes back to the driver's value on `release`: the kernel cell tracks that
    // (`carc-interp` `NetInfo`), a force mask does not.
    let df = &d.defs[def];
    let cont_driven = df.procs.iter().any(|p| {
        p.kind == carc_ir::ProcKind::ContAssign
            && df.bodies[p.body].values.iter().any(|vd| {
                matches!(&vd.op, Op::Write { place, .. }
                    if place.root().is_some_and(|r| matches!(r, Place::Var(x) | Place::Hier(_, x) if *x == v)))
            })
    });
    if cont_driven {
        return why("driven by a continuous assignment");
    }
    match d.types.bits_info(var.ty) {
        Some(i) if i.four_state => why("four-state"),
        Some(i) if !(1..=max_wide()).contains(&i.width) => why("width over the limit"),
        Some(_) => true,
        None => why("not a bit vector"),
    }
}

thread_local! {
    /// Depth in the combinational network of each combinational process `(instance, process or
    /// connection number)` (`stat.rs`, from the schedule's analysis); the event kernel's comb
    /// queue runs a woken thread after the shallower ones.
    static COMB_LEVEL: RefCell<std::collections::HashMap<(usize, usize), u32>> =
        RefCell::new(Default::default());
}

/// Replace the combinational depths.
pub(crate) fn set_comb_levels(m: std::collections::HashMap<(usize, usize), u32>) {
    COMB_LEVEL.with(|c| *c.borrow_mut() = m);
}

/// `k.set_level(t, L);` for a combinational process, or nothing when its depth is unknown or 0.
/// Off unless `CARC_COMB_LEVELS=1` (generation time): on OpenTitan it cut activations by 4 % and
/// changed the wall time by nothing measurable, and VeeR C906 `memcpy` ran 0-9 % slower with it
/// (`docs/spikes/v8-ot3.md` section 2.3).
pub(crate) fn comb_level_stmt(inst: usize, n: usize) -> String {
    if std::env::var_os("CARC_COMB_LEVELS").is_none() {
        return String::new();
    }
    match COMB_LEVEL.with(|c| c.borrow().get(&(inst, n)).copied()) {
        Some(l) if l > 0 && l != u32::MAX => format!(" k.set_level(t, {l});"),
        _ => String::new(),
    }
}

/// Replace the set of wide native variables.
pub(crate) fn set_wide_native(s: std::collections::HashSet<(usize, usize)>) {
    WIDE_NATIVE.with(|c| *c.borrow_mut() = s);
}

/// Has the variable been taken out of the native fields (`exclude_native`)?
pub(crate) fn is_excluded(def: usize, v: usize) -> bool {
    NO_NATIVE_ARR.with(|c| c.borrow().contains(&(def, v)))
}

fn is_wide_native(def: DefId, v: VarId) -> bool {
    WIDE_NATIVE.with(|c| c.borrow().contains(&(def.index(), v.index())))
}

/// Width of a two-state bit-vector variable, or element of an unpacked array variable, wider than
/// 128 bits that could be a wide native field.
pub(crate) fn wide_candidate(d: &Design, def: DefId, v: VarId) -> Option<u32> {
    let var = &d.defs[def].vars[v];
    if matches!(var.kind, VarKind::Param { .. }) {
        return None;
    }
    let mut t = var.ty;
    let mut len = 1usize;
    while let Type::Unpacked { elem, range } = d.types.get(t) {
        len = len.checked_mul(range.len() as usize)?;
        t = *elem;
    }
    if len > MAX_ARR {
        return None;
    }
    let i = d.types.bits_info(t)?;
    // above PLAIN_WIDE only a single variable (a bus), never an array of them
    let top = if len == 1 {
        max_wide_var()
    } else {
        max_wide().min(PLAIN_WIDE)
    };
    (!i.four_state && i.width > 128 && i.width <= top).then_some(i.width)
}

/// Words of a `w`-bit wide value.
pub(crate) fn kw(w: u32) -> u32 {
    w.div_ceil(64)
}

/// The `BitVec` expression of the native field `place` of width `w` (an integer up to 128 bits, a
/// `[u64; K]` limb array above).
pub(crate) fn bv_of(w: u32, place: &str) -> String {
    if w > 128 {
        format!("bvw({w}, &{place})")
    } else {
        format!("bv({w}, {place} as u128)")
    }
}

/// The `BitVec` of the two-plane field `place` of logical width `qw` (see [`qf_phys`]).
/// Testbench kernel path (v9-tbkern): the waiters and notifications of a narrow four-state variable are told
/// from the packed planes, with no `BitVec` built per clock edge. `CARC_NO_TBQ=1` restores the `BitVec`s.
pub(crate) fn tbq_on() -> bool {
    std::env::var_os("CARC_NO_TBQ").is_none()
}

/// The notification statement of a four-state variable of logical width `qw` held as the packed field `place`.
pub(crate) fn qf_notify(cell: u32, qw: u32, place: &str) -> String {
    if tbq_on() && qw <= MAX_QUAD {
        format!("k.notify_q({cell}, {qw}, {place} as u128);")
    } else {
        format!("k.notify({cell}, &{});", qf_bv(qw, place))
    }
}

pub(crate) fn qf_bv(qw: u32, place: &str) -> String {
    if qw > MAX_QUAD {
        format!("carcilator_rt::native::quad::bvq_wide({qw}, &{place})")
    } else {
        format!("bvq({qw}, {place} as u128)")
    }
}

/// The two-plane field value of the `BitVec` expression `b` (a reference) for a variable of
/// logical width `qw`.
pub(crate) fn qf_ub(qw: u32, b: &str) -> String {
    if qw > MAX_QUAD {
        format!(
            "carcilator_rt::native::quad::ubq_wide::<{}>({b}, {qw})",
            2 * kw(qw)
        )
    } else {
        format!("ubq({b}, {qw}) as {}", ty(2 * qw))
    }
}

/// Longest two-plane array a unit's entry scans for unknown bits to take the fast body.
pub(crate) const XARR_SCAN_MAX: usize = 64;

/// The `u64` expression that is non-zero when element `i` of the two-plane array `pre.v<v>` (logical element width
/// `qw`) has an unknown bit.
pub(crate) fn xarr_elem_test(pre: &str, v: usize, i: usize, qw: u32) -> String {
    if qw > MAX_QUAD {
        let k = kw(qw);
        format!("({pre}.v{v}[{i}][{k}..].iter().fold(0u64, |a, x| a | *x))")
    } else {
        format!("(({pre}.v{v}[{i}] >> {qw}) as u64)")
    }
}

/// The unknown-plane bits of the elements of the two-plane array `pre.v<v>` (logical element width `qw`) ORed
/// together, as a `u64` (non-zero: some element has an unknown bit; a `Vec` or an inline array: `iter` serves
/// both). An OR over the elements has no early exit: the compiler vectorises it, where `any` is a compare and
/// a branch per element.
pub(crate) fn xarr_unk_test(pre: &str, v: usize, qw: u32) -> String {
    format!("(({pre}.v{v}.iter().fold(0, |a, e| a | *e) >> {qw}) as u64)")
}

/// The unknown-plane bits of the two-plane field `pre.v<v>` as a `u64` (non-zero: some bit is unknown; the
/// bits of a wide field are ORed limb by limb). The tests of a unit's entry are ORed and compared with zero once.
pub(crate) fn qf_unk_test(pre: &str, v: usize, qw: u32) -> String {
    // the unknown plane is a field of its own (`qx<N>`)
    if qw > MAX_QUAD {
        format!("({pre}.qx{v}.iter().fold(0u64, |a, x| a | *x))")
    } else {
        format!("({pre}.qx{v} as u64)")
    }
}

/// The initial value of a two-plane field when the design starts from X: unknown plane all ones, and
/// the value plane too for a net nobody drives (Z).
pub(crate) fn qf_init(qw: u32, z: bool, x: bool) -> String {
    if qw > MAX_QUAD {
        return format!(
            "carcilator_rt::native::quad::qf_init::<{}>({qw}, {x}, {z})",
            2 * kw(qw)
        );
    }
    if !x {
        return zero(2 * qw);
    }
    let ones = (1u128 << qw) - 1;
    format!(
        "0x{:x}{}",
        (ones << qw) | if z { ones } else { 0 },
        ty(2 * qw)
    )
}

/// Rust type of one plane (`qv<N>` value, `qx<N>` unknown) of a two-plane variable of logical width `qw`: the
/// two-state type of the width up to [`MAX_QUAD`] bits, `[u64; K]` limbs above.
pub(crate) fn qplane_ty(qw: u32) -> String {
    if qw > MAX_QUAD {
        format!("[u64; {}]", kw(qw))
    } else {
        ty(qw).to_string()
    }
}

/// A plane of `qw` bits that is all ones (`ones`) or all zeros, as a literal of [`qplane_ty`].
fn qplane_lit(qw: u32, ones: bool) -> String {
    if qw > MAX_QUAD {
        let k = kw(qw) as usize;
        let limbs: Vec<String> = (0..k)
            .map(|i| {
                let n = (qw as usize - 64 * i).min(64);
                let v = if !ones {
                    0
                } else if n == 64 {
                    u64::MAX
                } else {
                    (1u64 << n) - 1
                };
                format!("0x{v:x}u64")
            })
            .collect();
        format!("[{}]", limbs.join(", "))
    } else if ones {
        format!("0x{:x}{}", (1u128 << qw) - 1, ty(qw))
    } else {
        format!("0{}", ty(qw))
    }
}

/// The initial value plane of a two-plane field (see [`qf_init`]): ones for a net nobody drives (Z) that starts
/// from X, else zero.
pub(crate) fn qv_init(qw: u32, z: bool, x: bool) -> String {
    qplane_lit(qw, x && z)
}

/// The initial unknown plane of a two-plane field (see [`qf_init`]): all ones when the design starts from X.
pub(crate) fn qx_init(qw: u32, x: bool) -> String {
    qplane_lit(qw, x)
}

thread_local! {
    /// Bit of the X-present bitmap `xb` of each two-plane variable of the top struct (`set_quad_native`).
    static QBIT: RefCell<HashMap<usize, usize>> = RefCell::new(HashMap::new());
}

thread_local! {
    /// The two-plane variables whose non-blocking shadow is two plane fields (`nv<N>`, `nx<N>`).
    static NSHADOW: RefCell<BTreeSet<usize>> = const { RefCell::new(BTreeSet::new()) };
}

thread_local! {
    /// The two-plane variables some unit works on through a private shadow (`Fast::qloc`): their shadow fields exist though no unit stores
    /// them non-blockingly as far as the schedule is concerned.
    static QLOC_VARS: RefCell<BTreeSet<usize>> = const { RefCell::new(BTreeSet::new()) };
}

/// Record that variable `v` of the top Definition has a private shadow in some unit.
pub(crate) fn qloc_note(v: usize) {
    QLOC_VARS.with(|c| c.borrow_mut().insert(v));
}

/// Does a unit work on variable `v` through a private shadow?
pub(crate) fn qloc_has(v: usize) -> bool {
    QLOC_VARS.with(|c| c.borrow().contains(&v))
}

/// Record that variable `v` has a split shadow.
pub(crate) fn nshadow_note(v: usize) {
    NSHADOW.with(|c| c.borrow_mut().insert(v));
}

/// The variables with a split shadow.
pub(crate) fn nshadow_vars() -> Vec<usize> {
    NSHADOW.with(|c| c.borrow().iter().copied().collect())
}

/// The bit of variable `v` in the X-present bitmap.
pub(crate) fn xbit(v: usize) -> Option<usize> {
    QBIT.with(|c| c.borrow().get(&v).copied())
}

/// Number of `u64` words of the bitmap (at least one when any variable has a bit).
pub(crate) fn xb_words() -> usize {
    // whole 8-byte words: a cluster guard reads the bitmap as `u64`
    QBIT.with(|c| c.borrow().len()).div_ceil(64).max(1) * 8
}

/// Is the non-blocking shadow of a two-plane variable of logical width `qw` two plane fields (`nv<N>`, `nx<N>`)?
/// The wide shadows stay packed limbs.
pub(crate) fn nshadow_split(qw: u32) -> bool {
    qw <= MAX_QUAD
}

/// The statement that makes the shadow-X bit (`nb`) of variable `v` of `pre` agree with the shadow's unknown plane.
pub(crate) fn nb_sync(pre: &str, v: usize) -> String {
    let Some(b) = xbit(v) else {
        return String::new();
    };
    format!(
        "{{ let nz = {pre}.nx{v} != 0; carcilator_rt::native::quad::nb_put(&mut {pre}.nb, {b}, nz); }}"
    )
}

/// The condition "the shadow's unknown plane may be non-zero" (the `nb` bit of `v`).
pub(crate) fn nb_gate(pre: &str, v: usize) -> Option<String> {
    xb_wm(v).map(|(w, m)| format!("carcilator_rt::native::quad::xl({pre}.nb[{w}] & {m:#x} != 0)"))
}

/// The condition "the unknown plane of the variable or of its shadow may be non-zero".
pub(crate) fn xnb_gate(pre: &str, v: usize) -> Option<String> {
    xb_wm(v).map(|(w, m)| {
        format!("carcilator_rt::native::quad::xl(({pre}.nb[{w}] | {pre}.xb[{w}]) & {m:#x} != 0)")
    })
}

/// `(word, mask)` of the bit of variable `v`.
fn xb_wm(v: usize) -> Option<(usize, u64)> {
    xbit(v).map(|b| (b >> 3, 1u64 << (b & 7)))
}

/// The `u64` expression that is non-zero when the bitmap says variable `v` of `pre` has an unknown bit.
pub(crate) fn xb_test(pre: &str, v: usize) -> Option<String> {
    xb_wm(v).map(|(w, m)| format!("(({pre}.xb[{w}] & {m:#x}) as u64)"))
}

/// The condition "the bitmap has a set bit and the one of `v` is set" (the unknown plane may be non-zero).
pub(crate) fn xb_gate(pre: &str, v: usize) -> Option<String> {
    xb_wm(v).map(|(w, m)| format!("carcilator_rt::native::quad::xl(({pre}.xb[{w}] & {m:#x}) != 0)"))
}

/// The statement that makes the bit of split variable `v` of `pre` agree with its unknown plane (`qw` wide).
pub(crate) fn xb_sync(pre: &str, v: usize, qw: u32) -> String {
    let Some(b) = xbit(v) else {
        return String::new();
    };
    let nz = if qw > MAX_QUAD {
        format!("carcilator_rt::native::quad::plane_nz(&{pre}.qx{v})")
    } else {
        format!("{pre}.qx{v} != 0")
    };
    format!("{{ let nz = {nz}; {}; }}", xb_put_txt(pre, b, "nz"))
}

/// The per-cluster counters of set X-present bits are on (lane v8-xfloor; `CARC_NO_XCOUNT=1`, generation time, keeps the
/// plain bitmap functions of the runtime).
pub(crate) fn xcount_on() -> bool {
    std::env::var_os("CARC_NO_XCOUNT").is_none()
}

/// The argument passing the state `pre` (a `&mut D` parameter, or a place like `w.sd`) to a function taking `&mut D`.
fn st_arg(pre: &str) -> String {
    if pre == "s" {
        "s".to_string()
    } else {
        format!("&mut {pre}")
    }
}

/// The expression making bit `b` of the X-present bitmap of the state `pre` equal to `on` (a `bool` expression).
pub(crate) fn xb_put_txt(pre: &str, b: usize, on: &str) -> String {
    if xcount_on() {
        format!("xbp({}, {b}, {on})", st_arg(pre))
    } else {
        format!("carcilator_rt::native::quad::xb_put(&mut {pre}.xb, &mut {pre}.xn, {b}, {on})")
    }
}

/// The `bool` expression clearing bit `b` of the X-present bitmap of the state `pre`: true when it was set.
pub(crate) fn xb_clr_txt(pre: &str, b: usize) -> String {
    if xcount_on() {
        format!("xbc({}, {b})", st_arg(pre))
    } else {
        format!("carcilator_rt::native::quad::xb_clr(&mut {pre}.xb, &mut {pre}.xn, {b})")
    }
}

/// The copy-in lines of a clock group (`s.n<N> = s.v<N>;` one per line) with each run of two-plane variables whose
/// shadows are `nv`/`nx` planes turned into one statement per run of at most [`COPY_RUN`] variables: the value
/// planes are copied unconditionally and the unknown planes (with the shadow-X bits) only when one test of the
/// bitmap words, `xb | nb`, says some variable of the run may have unknown bits. Other lines stay as they are.
pub(crate) fn group_copy_in(lines: &[String]) -> Vec<String> {
    // `s.n<N> = s.v<N>;` -> N
    let parse = |l: &str| -> Option<usize> {
        let t = l.trim().strip_prefix("s.n")?;
        let n: String = t.chars().take_while(char::is_ascii_digit).collect();
        let rest = t[n.len()..].strip_prefix(" = s.v")?;
        let m: String = rest.chars().take_while(char::is_ascii_digit).collect();
        (n == m && !n.is_empty() && &rest[m.len()..] == ";").then(|| n.parse().ok())?
    };
    let ok = |v: usize| -> bool {
        qsplit_w(v).is_some_and(|w| nshadow_split(w) && w <= MAX_QUAD) && xbit(v).is_some()
    };
    let mut out: Vec<String> = Vec::new();
    let mut run: Vec<usize> = Vec::new();
    let flush = |run: &mut Vec<usize>, out: &mut Vec<String>| {
        if run.len() < 2 {
            for v in run.drain(..) {
                out.push(format!("            s.n{v} = s.v{v};"));
            }
            return;
        }
        let mut bits: BTreeMap<usize, u8> = BTreeMap::new();
        let mut vals = String::new();
        let mut cold = String::new();
        for v in run.iter() {
            if let Some((byte, mask)) = xb_byte_mask(*v) {
                *bits.entry(byte).or_default() |= mask;
            }
            let _ = write!(vals, "s.nv{v} = s.qv{v}; ");
            let _ = write!(cold, "s.nx{v} = s.qx{v}; {} ", nb_sync("s", *v));
        }
        out.push(format!(
            "            {{ {vals}if carcilator_rt::native::quad::xl(({} | {}) != 0) {{ {cold}}} }}",
            bm_any("s", "xb", &bits),
            bm_any("s", "nb", &bits)
        ));
        run.clear();
    };
    for l in lines {
        match parse(l) {
            Some(v) if ok(v) => {
                run.push(v);
                if run.len() == COPY_RUN {
                    flush(&mut run, &mut out);
                }
            }
            _ => {
                flush(&mut run, &mut out);
                out.push(l.clone());
            }
        }
    }
    flush(&mut run, &mut out);
    out
}

/// Most variables of one grouped copy-in statement ([`group_copy_in`]).
pub(crate) const COPY_RUN: usize = 16;

/// Statement text storing known bits: `body` (writes the planes) runs, the unknown plane being cleared only when
/// the bitmap says it may be non-zero; `zero` clears the whole unknown plane (the bit goes with it), else
/// `xbody` rewrites part of it and the bit is synced.
pub(crate) fn xb_known_store(pre: &str, v: usize, qw: u32, zero: bool, xbody: &str) -> String {
    let Some(g) = xb_gate(pre, v) else {
        return xbody.to_string();
    };
    let t = if zero {
        let b = xbit(v).unwrap_or(0);
        let clr = if qw > MAX_QUAD {
            format!("{pre}.qx{v}.fill(0);")
        } else {
            format!("{pre}.qx{v} = 0;")
        };
        format!("if {} {{ {clr} }}", xb_clr_txt(pre, b))
    } else {
        format!("if {g} {{ {xbody} {} }}", xb_sync(pre, v, qw))
    };
    // marked so that a cluster whose epilogue clears the unknown plane of `v` can drop the check (`strip_xmarks`); `z`: a whole store
    // (`dedup_xmarks` keeps the first of several in one straight-line stretch)
    format!("{XMARK}{v}{}*/{t}{XEND}", if zero { "z" } else { "" })
}

/// `text` with the whole-store checks that an earlier one of the same variable dominates cut out (`CARC_NO_XDEDUP=1`, generation time,
/// keeps them). A fast body stores known bits only, so once the first check of a whole store has run the variable's bit is clear and its
/// unknown plane is zero; the checks of the later whole stores of that variable on the same path cannot fire. Dominance is by block
/// structure: a check inside `{ .. }` does not count after the closing brace, and a check directly inside a `match` block (an arm
/// without braces) counts for nothing. The marks of the checks that stay are kept (`strip_xmarks`).
pub(crate) fn dedup_xmarks(text: &str) -> String {
    if std::env::var_os("CARC_NO_XDEDUP").is_some() || text.contains('"') || !text.contains(XMARK) {
        return text.to_string();
    }
    /// One open `{ .. }`: the variables whose whole-store check dominates the current point of it, whether it is a `match`
    /// block, and for a labelled block (`'l: {`): the sets at its `break 'l` statements (their intersection) and whether
    /// its end is unreachable (a `break`/`continue`/`return` statement ended its own level).
    struct Frame {
        set: std::collections::HashSet<usize>,
        is_match: bool,
        label: Option<String>,
        acc: Option<std::collections::HashSet<usize>>,
        dead: bool,
        /// a bare `{ .. }` statement block (always entered, left only at its end or by a `break` to an outer label)
        plain: bool,
    }
    let new_frame =
        |set: std::collections::HashSet<usize>, is_match: bool, label: Option<String>| Frame {
            set,
            is_match,
            label,
            acc: None,
            dead: false,
            plain: false,
        };
    let mut out = String::with_capacity(text.len());
    let mut frames: Vec<Frame> = vec![new_frame(std::collections::HashSet::new(), false, None)];
    let mut pending_match = false;
    // a `'l:` (or `'l: loop`) seen, waiting for its `{`; `true`: a loop (its exit is not merged: after it, only what held before it)
    let mut pending_label: Option<(String, bool)> = None;
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    // `CARC_XDEDUP_UNSAFE=1` (unsound, for the proof test): a check counts after the block that holds it closes
    let flat = std::env::var_os("CARC_XDEDUP_UNSAFE").is_some();
    // lane v9-xloop: a labelled block that is left only by `break 'l` statements and its fall-through end passes on the
    // intersection of the sets at those exits (`CARC_NO_XLABEL=1`: a block's checks count for nothing after it)
    let merge = std::env::var_os("CARC_NO_XLABEL").is_none();
    let scan = |seg: &str,
                frames: &mut Vec<Frame>,
                pending_match: &mut bool,
                pending_label: &mut Option<(String, bool)>| {
        if flat {
            return;
        }
        let b = seg.as_bytes();
        // at the start of a statement (a check ends one)
        let mut stmt = true;
        let mut i = 0;
        while i < b.len() {
            let c = b[i];
            match c {
                b'{' => {
                    let top = frames
                        .last()
                        .map_or_else(Default::default, |f| f.set.clone());
                    let lab = pending_label.take();
                    let lab_none = lab.is_none();
                    let name = match lab {
                        Some((n, false)) if merge => Some(n),
                        _ => None,
                    };
                    let bare = stmt && !*pending_match && lab_none;
                    let mut fr = new_frame(top, *pending_match, name);
                    fr.plain = bare && merge;
                    frames.push(fr);
                    *pending_match = false;
                    stmt = true;
                }
                b'}' => {
                    if frames.len() > 1 {
                        let f = frames.pop().expect("a frame");
                        if f.plain
                            && !f.dead
                            && let Some(parent) = frames.last_mut()
                            && !parent.is_match
                        {
                            parent.set.extend(f.set.iter().copied());
                        }
                        if f.label.is_some() {
                            // the set after the block: what holds at every way out of it
                            let mut exit = f.acc.clone();
                            if !f.dead {
                                exit = Some(match exit {
                                    Some(e) => e.intersection(&f.set).copied().collect(),
                                    None => f.set.clone(),
                                });
                            }
                            if let (Some(e), Some(parent)) = (exit, frames.last_mut())
                                && !parent.is_match
                            {
                                parent.set.extend(e);
                            }
                        }
                    }
                    stmt = true;
                }
                b';' => stmt = true,
                b'\'' => {
                    let n: String = seg[i + 1..]
                        .chars()
                        .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                        .collect();
                    let after = seg[i + 1 + n.len()..].trim_start();
                    if !n.is_empty() && after.starts_with(':') && !after.starts_with("::") {
                        *pending_label = Some((n.clone(), false));
                    }
                    i += n.len();
                    stmt = false;
                }
                _ if (c.is_ascii_alphabetic() || c == b'_') && (i == 0 || !word(b[i - 1])) => {
                    let w: String = seg[i..]
                        .chars()
                        .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                        .collect();
                    let next = i + w.len();
                    match w.as_str() {
                        "match" => *pending_match = true,
                        "loop" => {
                            if let Some(l) = pending_label.as_mut() {
                                l.1 = true;
                            }
                        }
                        "break" | "continue" | "return" => {
                            let mut tgt: Option<String> = None;
                            if w != "return" {
                                let t = seg[next..].trim_start();
                                if let Some(r) = t.strip_prefix('\'') {
                                    let n: String = r
                                        .chars()
                                        .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                                        .collect();
                                    if !n.is_empty() {
                                        tgt = Some(n);
                                    }
                                }
                            }
                            if w == "break"
                                && let Some(t) = &tgt
                            {
                                let cur = frames.last().map(|f| f.set.clone());
                                if let (Some(cur), Some(fr)) = (
                                    cur,
                                    frames
                                        .iter_mut()
                                        .rev()
                                        .find(|f| f.label.as_deref() == Some(t)),
                                ) {
                                    fr.acc = Some(match fr.acc.take() {
                                        Some(a) => a.intersection(&cur).copied().collect(),
                                        None => cur,
                                    });
                                }
                            }
                            if stmt && let Some(f) = frames.last_mut() {
                                f.dead = true;
                            }
                        }
                        _ => {}
                    }
                    i = next - 1;
                    stmt = false;
                }
                _ if c.is_ascii_whitespace() => {}
                _ => stmt = false,
            }
            i += 1;
        }
    };
    let mut rest = text;
    while let Some(p) = rest.find(XMARK) {
        scan(
            &rest[..p],
            &mut frames,
            &mut pending_match,
            &mut pending_label,
        );
        out.push_str(&rest[..p]);
        let tail = &rest[p + XMARK.len()..];
        let n: String = tail.chars().take_while(char::is_ascii_digit).collect();
        let (Some(close), Some(v)) = (tail.find("*/"), n.parse::<usize>().ok()) else {
            out.push_str(&rest[p..]);
            return out;
        };
        let whole = &tail[n.len()..close] == "z";
        let body = &tail[close + 2..];
        let Some(e) = body.find(XEND) else {
            out.push_str(&rest[p..]);
            return out;
        };
        let end = p + XMARK.len() + close + 2 + e + XEND.len();
        let top = frames.last_mut().expect("a frame");
        // a fast body stores known bits only: once a whole store of `v` has run, its bit is clear and its unknown plane zero, so
        // every later check of `v` (whole or partial) on the same path finds nothing to do
        if top.set.contains(&v) {
            // dominated by an earlier whole-store check of the same variable
        } else {
            out.push_str(&rest[p..end]);
            if whole && !top.is_match {
                top.set.insert(v);
            }
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Start of a store's X-present check in a fast body: `/*XS<var>*/` (a comment; the check follows it), up to [`XEND`].
pub(crate) const XMARK: &str = "/*XS";
/// End of a store's X-present check (a comment).
pub(crate) const XEND: &str = "/*XE*/";

/// Start of the shadow-X check of a non-blocking store into a split shadow in a fast body: `/*XN<var>*/` up to [`NBEND`].
pub(crate) const NBMARK: &str = "/*XN";
/// End of a shadow-X check (a comment).
pub(crate) const NBEND: &str = "/*XNE*/";

/// The variables whose shadow-X checks `text` holds (see [`NBMARK`]).
pub(crate) fn nbmarked(text: &str) -> BTreeSet<usize> {
    let mut r = BTreeSet::new();
    let mut rest = text;
    while let Some(p) = rest.find(NBMARK) {
        rest = &rest[p + NBMARK.len()..];
        let n: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(v) = n.parse::<usize>() {
            r.insert(v);
        }
    }
    r
}

/// `text` with the shadow-X checks of the variables in `drop` cut out (the caller tests their `nb` bits); the marks of the others
/// are removed and their checks stay.
pub(crate) fn strip_nbmarks(text: &str, drop: &BTreeSet<usize>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(p) = rest.find(NBMARK) {
        out.push_str(&rest[..p]);
        let tail = &rest[p + NBMARK.len()..];
        let n: String = tail.chars().take_while(char::is_ascii_digit).collect();
        let (Some(close), Some(e)) = (tail.find("*/"), tail.find(NBEND)) else {
            out.push_str(&rest[p..]);
            return out;
        };
        if !n.parse::<usize>().is_ok_and(|v| drop.contains(&v)) {
            out.push_str(&tail[close + 2..e]);
        }
        rest = &tail[e + NBEND.len()..];
    }
    out.push_str(rest);
    out
}

/// The variables whose store checks `text` holds (see [`xb_known_store`]).
pub(crate) fn xmarked(text: &str) -> BTreeSet<usize> {
    let mut r = BTreeSet::new();
    let mut rest = text;
    while let Some(p) = rest.find(XMARK) {
        rest = &rest[p + XMARK.len()..];
        let n: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(v) = n.parse::<usize>() {
            r.insert(v);
        }
    }
    r
}

/// `text` without the store checks of the variables in `drop` (their unknown planes are cleared by the epilogue of
/// the cluster the text is inlined into): the marked check is cut out; every other check stays, its marks removed.
pub(crate) fn strip_xmarks(text: &str, drop: &BTreeSet<usize>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(p) = rest.find(XMARK) {
        out.push_str(&rest[..p]);
        let tail = &rest[p + XMARK.len()..];
        let n: String = tail.chars().take_while(char::is_ascii_digit).collect();
        let Some(close) = tail.find("*/") else {
            out.push_str(&rest[p..]);
            return out;
        };
        let body = &tail[close + 2..];
        let Some(e) = body.find(XEND) else {
            out.push_str(&rest[p..]);
            return out;
        };
        if !n.parse::<usize>().is_ok_and(|v| drop.contains(&v)) {
            out.push_str(&body[..e]);
        }
        rest = &body[e + XEND.len()..];
    }
    out.push_str(rest);
    out
}

/// The `(byte, mask)` of variable `v` in the X-present bitmap (`xb[byte] & mask`).
pub(crate) fn xb_byte_mask(v: usize) -> Option<(usize, u8)> {
    xb_wm(v).map(|(w, m)| (w, m as u8))
}

/// The `u64` expression that is non-zero when any of the bitmap bits `bits` (`(byte, mask)`, merged by byte) of
/// the struct `pre` is set: one masked `u64` load for each 8-byte word that holds two or more of the bytes, one
/// masked byte for a lone byte.
pub(crate) fn xb_any(pre: &str, bits: &BTreeMap<usize, u8>) -> String {
    bm_any(pre, "xb", bits)
}

/// [`xb_any`] over the bitmap field `arr` (`xb`, or `nb` for the shadow-X bitmap).
pub(crate) fn bm_any(pre: &str, arr: &str, bits: &BTreeMap<usize, u8>) -> String {
    let mut words: BTreeMap<usize, Vec<(usize, u8)>> = BTreeMap::new();
    for (b, m) in bits {
        words.entry(b / 8).or_default().push((*b, *m));
    }
    let mut parts: Vec<String> = Vec::new();
    for (k, bs) in &words {
        if bs.len() == 1 {
            let (b, m) = bs[0];
            parts.push(format!("(({pre}.{arr}[{b}] & {m:#x}) as u64)"));
        } else {
            let mask: u64 = bs
                .iter()
                .fold(0, |a, (b, m)| a | (u64::from(*m) << (8 * (b % 8))));
            parts.push(format!(
                "(carcilator_rt::native::quad::xbw(&{pre}.{arr}, {k}) & {mask:#x}u64)"
            ));
        }
    }
    if parts.is_empty() {
        "0u64".to_string()
    } else {
        parts.join(" | ")
    }
}

thread_local! {
    /// The two-plane variables of the top Definition the state struct holds as split `qv`/`qx` fields (set while
    /// the struct is emitted; `qsplit.rs` rewrites the packed accesses of the generic text to them).
    static QSPLIT: RefCell<std::collections::BTreeMap<usize, u32>> = const { RefCell::new(std::collections::BTreeMap::new()) };
}

/// The value of variable `v` of the top struct for a change test: the value plane `s.qv<v>` of a split two-plane
/// variable (its unknown plane is compared by [`plane_x`]), else the field `s.v<v>`.
pub(crate) fn plane_pair(v: usize) -> String {
    if QSPLIT.with(|c| c.borrow().contains_key(&v)) {
        format!("s.qv{v}")
    } else {
        format!("s.v{v}")
    }
}

/// For a split two-plane variable `v`: the size in bytes of one plane (the value plane `s.qv<v>` and the unknown
/// plane have the same type).
pub(crate) fn plane_bytes(v: usize) -> Option<usize> {
    let qw = QSPLIT.with(|c| c.borrow().get(&v).copied())?;
    Some(tbits(qw) as usize / 8)
}

/// For a split two-plane variable `v`: its unknown plane `s.qx<v>`, the plane's type and its zero.
pub(crate) fn plane_x(v: usize) -> Option<(String, String, String)> {
    let qw = QSPLIT.with(|c| c.borrow().get(&v).copied())?;
    let zero = if qw > MAX_QUAD {
        format!("[0u64; {}]", kw(qw))
    } else {
        "0".to_string()
    };
    Some((format!("s.qx{v}"), qplane_ty(qw), zero))
}

/// The logical width of the split two-plane variable `v` of the top struct (`None`: not one).
pub(crate) fn qsplit_w(v: usize) -> Option<u32> {
    QSPLIT.with(|c| c.borrow().get(&v).copied())
}

/// The declaration of a local `fv<v>` standing for the value plane of the split variable `v` (`None`: not one).
pub(crate) fn qplane_local(v: usize) -> Option<String> {
    let qw = qsplit_w(v)?;
    Some(format!(
        "let mut fv{v}: {} = {}; ",
        qplane_ty(qw),
        qplane_lit(qw, false)
    ))
}

/// The field that holds the value bits of `v` in the top struct: its value plane `qv<v>` when it is a split two-plane
/// variable, else `v<v>`. Unlike [`plane_pair`] it names a place (a block snapshot reads the struct's own bytes).
pub(crate) fn plane_val(v: usize) -> String {
    if QSPLIT.with(|c| c.borrow().contains_key(&v)) {
        format!("s.qv{v}")
    } else {
        format!("s.v{v}")
    }
}

/// Record that variable `v` of logical width `qw` is a split two-plane field of the top struct.
pub(crate) fn qsplit_note(v: usize, qw: u32) {
    QSPLIT.with(|c| c.borrow_mut().insert(v, qw));
}

/// Forget the split variables (a new plan is about to emit its structs).
pub(crate) fn qsplit_reset() {
    NSHADOW.with(|c| c.borrow_mut().clear());
    QSPLIT.with(|c| c.borrow_mut().clear());
    QARR.with(|c| c.borrow_mut().clear());
}

thread_local! {
    /// The two-plane arrays of the top struct, each with a bit of the X-present bitmap (lane v8-xarr): variable ->
    /// (logical element width, number of elements). The bit is set whenever any element's unknown plane may be non-zero.
    static QARR: RefCell<std::collections::BTreeMap<usize, (u32, usize)>> = const { RefCell::new(std::collections::BTreeMap::new()) };
}

/// Record that variable `v` of the top struct is a two-plane array (`qw` bits per element, `len` elements).
pub(crate) fn qarr_note(v: usize, qw: u32, len: usize) {
    QARR.with(|c| c.borrow_mut().insert(v, (qw, len)));
}

/// The two-plane arrays of the top struct (variable, element width, length).
pub(crate) fn qarr_vars() -> Vec<(usize, u32, usize)> {
    QARR.with(|c| c.borrow().iter().map(|(v, (w, n))| (*v, *w, *n)).collect())
}

/// Does the X-present bitmap exist (a split variable or a two-plane array has a bit)?
pub(crate) fn xb_present() -> bool {
    QSPLIT.with(|c| !c.borrow().is_empty()) || QARR.with(|c| !c.borrow().is_empty())
}

/// The per-array X-present bit is on (`CARC_NO_XARR=1`, generation time, keeps the plane scan of the entry).
pub(crate) fn xarr_on() -> bool {
    std::env::var_os("CARC_NO_XARR").is_none()
}

/// `CARC_XARR_UNSAFE=<rule>` (generation time; UNSOUND, for the reducers that prove each rule load-bearing): `noset`
/// (a four-state store does not set the array's bit), `noevent` (an event-driven store does not), `blind` (the
/// rescan clears the bit without looking).
pub(crate) fn xarr_unsafe(rule: &str) -> bool {
    std::env::var("CARC_XARR_UNSAFE").is_ok_and(|v| v.split(',').any(|r| r == rule))
}

/// The rank of array `v` among the two-plane arrays of the top struct (the index of its rescan counter `s.xa[..]`).
pub(crate) fn xarr_rank(v: usize) -> Option<usize> {
    QARR.with(|c| c.borrow().keys().position(|k| *k == v))
}

/// The statement noting that the element at position `p` (a `usize` expression) of array `v` of the top struct `pre`
/// has just been stored by code that may store X: the array's bit is set when the element's unknown plane is not zero
/// (the bit is also set then when the element's other bits were X: they set it before).
pub(crate) fn xarr_set_elem(pre: &str, v: usize, p: &str) -> String {
    if xbit(v).is_none() || !xarr_on() {
        return String::new();
    }
    if xarr_unsafe("noset") {
        return String::new();
    }
    format!("xas{v}({}, {p});\n", st_arg(pre))
}

/// [`xarr_set_elem`] for the event-driven emitter (`CARC_XARR_UNSAFE=noevent` leaves it out).
pub(crate) fn xarr_set_elem_ev(pre: &str, v: usize, p: &str) -> String {
    if xarr_unsafe("noevent") {
        return String::new();
    }
    xarr_set_elem(pre, v, p)
}

/// [`xarr_set_all`] for the event-driven emitter.
pub(crate) fn xarr_set_all_ev(pre: &str, v: usize) -> String {
    if xarr_unsafe("noevent") {
        return String::new();
    }
    xarr_set_all(pre, v)
}

/// The statement noting that elements of array `v` were stored by code that may store X, not saying which: the array's
/// bit is set.
pub(crate) fn xarr_set_all(pre: &str, v: usize) -> String {
    if xbit(v).is_none() || !xarr_on() {
        return String::new();
    }
    if xarr_unsafe("noset") {
        return String::new();
    }
    format!("xaa{v}({});\n", st_arg(pre))
}

/// The cheap tick of the array bits (lane v9-bp1; `CARC_NO_XAT_INLINE=1` at generation time keeps the out-of-line `xat<v>`, one call
/// per entry, and one tick per read of the array in a body): the counter inline, the rescan out of line, one tick per array and
/// unit, and the ticks of a shared body made by the unit wrapper (`sshare`).
pub(crate) fn xat_cheap() -> bool {
    std::env::var_os("CARC_NO_XAT_INLINE").is_none()
}

/// The statement of the entry of a four-state body that reads array `v`: it counts the entry and rescans the array
/// now and then, clearing the bit when no unknown bit is left (see [`xarr_helpers`]).
pub(crate) fn xarr_tick(st: &str, v: usize) -> String {
    format!("xat{v}({st});")
}

/// The generated functions of the per-array X-present bits of the top struct `D{tdi}` (lane v8-xarr; the bitmap
/// and `xbp` are defined where the counters are, `stat.rs`):
///
/// * `xau<v>(s)`: does any element have an unknown bit? (the rescan, also the `CARC_XB_CHECK` invariant)
/// * `xas<v>(s, p)`: after a store of element `p` that may have stored X: set the bit when the element has one
/// * `xaa<v>(s)`: set the bit (a whole-array store of unknown content)
/// * `xat<v>(s)`: the entry of a four-state body of a reader: when the bit is set, count; every `len` counts rescan
///   (amortised one element per entry), and clear the bit when the scan finds none
///
/// Clearing policy: a lazy rescan, driven by the readers that were sent to their four-state body by the bit. A store of
/// known data never clears (it would have to know the rest of the array is known); the scan is the only way down, so
/// the bit can only be wrong on the safe side (set while no element has an unknown bit).
pub(crate) fn xarr_helpers(tdi: usize) -> String {
    let mut out = xd_helpers(tdi);
    for (v, qw, len) in qarr_vars() {
        let (Some(b), Some(rank)) = (xbit(v), xarr_rank(v)) else {
            continue;
        };
        let unk = if qw > MAX_QUAD {
            let k = kw(qw);
            format!(
                "{{ let mut a = 0u64; for e in s.v{v}.iter() {{ for x in &e[{k}..] {{ a |= *x; }} }} a != 0 }}"
            )
        } else {
            format!("s.v{v}.iter().fold(0u128, |a, e| a | ((*e as u128) >> {qw})) != 0")
        };
        let el = if qw > MAX_QUAD {
            let k = kw(qw);
            format!("s.v{v}[p][{k}..].iter().any(|x| *x != 0)")
        } else {
            format!("((s.v{v}[p] as u128) >> {qw}) != 0")
        };
        let (wd, mk) = (b >> 3, 1u32 << (b & 7));
        let th = len.max(8);
        let nz = if xarr_unsafe("blind") {
            "false".to_string()
        } else {
            format!("xau{v}(s)")
        };
        if xat_cheap() {
            // the tick is the counter only (inline: a call and a return cost more than the three instructions they carry); the
            // rescan, every `th` entries, is the function (lane v9-bp1)
            out.push_str(&format!(
                "#[inline(never)]\npub fn xau{v}(s: &D{tdi}) -> bool {{ {unk} }}\n\n#[inline(always)]\npub fn xas{v}(s: &mut D{tdi}, p: usize) {{ if {el} {{ {}; }} }}\n\n#[inline(always)]\npub fn xaa{v}(s: &mut D{tdi}) {{ {}; }}\n\n#[inline(never)]\npub fn xar{v}(s: &mut D{tdi}) {{\n    s.xa[{rank}] = 0;\n    let nz = {nz};\n    {};\n}}\n\n#[inline(always)]\npub fn xat{v}(s: &mut D{tdi}) {{\n    if s.xb[{wd}] & {mk:#x} == 0 {{ return; }}\n    s.xa[{rank}] += 1;\n    if (s.xa[{rank}] as usize) >= {th} {{ xar{v}(s); }}\n}}\n\n",
                xb_put_txt("s", b, "true"),
                xb_put_txt("s", b, "true"),
                xb_put_txt("s", b, "nz"),
            ));
            continue;
        }
        out.push_str(&format!(
            "#[inline(never)]\npub fn xau{v}(s: &D{tdi}) -> bool {{ {unk} }}\n\n#[inline(always)]\npub fn xas{v}(s: &mut D{tdi}, p: usize) {{ if {el} {{ {}; }} }}\n\n#[inline(always)]\npub fn xaa{v}(s: &mut D{tdi}) {{ {}; }}\n\n#[inline(never)]\npub fn xat{v}(s: &mut D{tdi}) {{\n    if s.xb[{wd}] & {mk:#x} == 0 {{ return; }}\n    s.xa[{rank}] += 1;\n    if (s.xa[{rank}] as usize) < {th} {{ return; }}\n    s.xa[{rank}] = 0;\n    let nz = {nz};\n    {};\n}}\n\n",
            xb_put_txt("s", b, "true"),
            xb_put_txt("s", b, "true"),
            xb_put_txt("s", b, "nz"),
        ));
    }
    out
}

/// The number of rescan counters (`s.xa`): one per two-plane array.
pub(crate) fn xarr_count() -> usize {
    QARR.with(|c| c.borrow().len())
}

/// Is any two-plane variable split? (`!qsplit_vars().is_empty()` without the copy: the callers in a per-unit loop made NVDLA's plan
/// 10 minutes of the 25 the generator needs.)
pub(crate) fn qsplit_any() -> bool {
    QSPLIT.with(|c| !c.borrow().is_empty())
}

/// The split two-plane variables of the top struct (variable index, logical width).
pub(crate) fn qsplit_vars() -> Vec<(usize, u32)> {
    QSPLIT.with(|c| c.borrow().iter().map(|(v, w)| (*v, *w)).collect())
}

/// The native field value (of width `w`) of the `BitVec` expression `b` (a reference).
pub(crate) fn ub_to(w: u32, b: &str) -> String {
    if w > 128 {
        format!("ubw::<{}>({b})", kw(w))
    } else {
        format!("ub({b}) as {}", ty(w))
    }
}

/// Rust type holding a `w`-bit value, wide ones included.
pub(crate) fn tyd(w: u32) -> String {
    if w > 128 {
        format!("[u64; {}]", kw(w))
    } else {
        ty(w).to_string()
    }
}

/// Flag on the width a trigger sample reports when the sample is a whole unpacked array (a
/// `Vec` of elements of the width below the flag).
pub(crate) const TRIG_ARR: u32 = 1 << 31;

/// Rust type of a trigger sample of width `w` (see [`TRIG_ARR`]).
pub(crate) fn ttyd(w: u32) -> String {
    if w & TRIG_ARR != 0 {
        format!("Vec<{}>", tyd(w & !TRIG_ARR))
    } else {
        tyd(w)
    }
}

/// The initial value of a trigger sample of width `w`.
pub(crate) fn tzero(w: u32) -> String {
    if w & TRIG_ARR != 0 {
        "Vec::new()".to_string()
    } else {
        zero(w)
    }
}

/// The zero of [`tyd`].
/// The mask over both planes of a two-plane element of logical width `qw`, as a literal of its
/// physical type ([`qf_phys`]): the queued non-blocking write of a whole element replaces everything.
fn qfull(qw: u32) -> String {
    if qw <= MAX_QUAD {
        lit(mask_u128(!0, 2 * qw), 2 * qw)
    } else {
        let k = kw(qw) as usize;
        let top = if qw.is_multiple_of(64) {
            !0u64
        } else {
            (1u64 << (qw % 64)) - 1
        };
        let plane: Vec<String> = (0..k)
            .map(|i| format!("{:#x}u64", if i + 1 == k { top } else { !0u64 }))
            .collect();
        format!("[{0}, {0}]", plane.join(", "))
    }
}

pub(crate) fn zero(w: u32) -> String {
    if w > 128 {
        format!("[0u64; {}]", kw(w))
    } else {
        "0".to_string()
    }
}

thread_local! {
    /// Four-state variables `(Definition, variable)` of at most [`MAX_QUAD`] bits that the plan keeps
    /// as native two-plane fields (`stat.rs quad_native_set`): only static units touch them.
    static QUAD_NATIVE: RefCell<std::collections::HashSet<(usize, usize)>> =
        RefCell::new(Default::default());
    /// Nets `(Definition, variable)` whose only writers are procedural (the variable behind an `output reg` port):
    /// they start as that variable does (X or 0), not as an undriven net (Z).
    static PROC_NETS: RefCell<std::collections::HashSet<(usize, usize)>> =
        RefCell::new(Default::default());
    /// Static two-plane variables are allowed for the design being emitted (no trace, VPI,
    /// testbench model or driver main reaches variables by their `World` cells).
    static QUAD_STATIC_OK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Widest four-state variable held as a native two-plane field: both planes pack into a `u128`.
pub(crate) const MAX_QUAD: u32 = 64;

/// Widest four-state variable held as a native two-plane field (wide layout, [`qf_phys`]): the
/// width of a plain wide two-state variable ([`PLAIN_WIDE`]), so a four-state variable crosses the
/// schedule's boundary wherever the two-state one does (the register blocks' `field_storage` of
/// Caliptra are 8 550 to 12 000 bits). `CARC_QWIDE_LEGACY=1` (generation time): the old 5632.
pub(crate) const MAX_QWIDE: u32 = PLAIN_WIDE;

/// The old limit of [`MAX_QWIDE`].
const MAX_QWIDE_LEGACY: u32 = 5632;

/// Width in bits of the storage of a two-plane variable of logical width `qw`. Up to
/// [`MAX_QUAD`] bits both planes pack into one integer (value plane low, unknown plane above);
/// wider variables are `[u64; 2K]` (`K = kw(qw)`): the `K` limbs of the value plane, then the `K`
/// limbs of the unknown plane, each plane masked to the width.
pub(crate) fn qf_phys(qw: u32) -> u32 {
    if qw <= MAX_QUAD { 2 * qw } else { 128 * kw(qw) }
}

thread_local! {
    /// The emitter is producing the speculative fast body of a unit (`CARC_NO_XSPEC` unset): four-state
    /// values are two-state values (the prologue of the unit proved every input known), native two-plane
    /// variables are read through their value plane and written with a zero unknown plane.
    static XFAST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Why the fast body created an unknown value (or cannot be shown not to): such a unit has no fast body.
    static XBIRTH: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The users and the block of each value of a body ([`Fast::dom_cone`]).
type DomMaps = (
    std::collections::HashMap<ValueId, Vec<ValueId>>,
    std::collections::HashMap<ValueId, BlockId>,
);

/// What part of a two-plane variable or array one read of the fast body covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum XSpan {
    /// Value-plane bits `lo..hi` of a field.
    Bits(u64, u64),
    /// One element (constant position) of a two-plane array.
    Elem(usize),
    /// One element of a two-plane array at a run-time index, which the fast body checks itself (it leaves for the four-state
    /// body when the element has an unknown bit or the index is outside the array; lane v9-xcen).
    Dyn,
    /// A read that only the non-dominating operand of an `&&`, `||`, `&` or `|` uses: the fast body tests its unknown
    /// plane when the other operand does not decide the result, so the entry of the unit does not (lane v9-dom).
    Lazy(Box<XSpan>),
    /// Anything else (a run-time offset or index): the whole variable.
    All,
}

/// `CARC_XDOM=1` (generation time, **off by default**: lane v9-dom, `docs/spikes/v9-dom.md`): the entry of a unit does not test the
/// variables only the non-deciding operand of an `&&`, `||`, `&` or `|` reads; the fast body tests them when the other operand does
/// not decide the result (LRM 11.4.7, 11.4.8: `0 && x` is 0, `1 || x` is 1, `0 & x` is 0, `all-ones | x` is all ones). Vortex mini
/// -0.4 to -0.7 % cycles (-1.4 % instructions), VeeR-EL2 dhry +1.4 % (+1.5 % instructions, no hit at all): the unit that does not
/// test at its entry pays the test and the counters in its body on every run, and only a design whose slow runs are mostly such
/// dominated reads gets it back.
pub(crate) fn xdom_on() -> bool {
    xdom_env() && XDOM_LAZY.with(std::cell::Cell::get)
}

thread_local! {
    /// The lazy tests are emitted only into the second fast body of a unit (`set_xdom_lazy`, lane v9-xdom).
    static XDOM_LAZY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Emit (or not) the lazy tests of the dominated operands into the fast bodies emitted from now on.
pub(crate) fn set_xdom_lazy(on: bool) {
    XDOM_LAZY.with(|c| c.set(on));
}

/// Lane v9-xdom: `CARC_XDOM=1` (generation time, **off by default**: `docs/spikes/v9-xdom.md`) turns the dominance guards on.
pub(crate) fn xdom_env() -> bool {
    std::env::var_os("CARC_NO_XDOM").is_none() && std::env::var_os("CARC_XDOM").is_some()
}

/// The test of the read `e` of a variable of the top struct `def` that the fast body reads through its value plane: the unknown
/// bits of the part read (a `bool`) and the bit of the variable in the X-present bitmap (lane v9-dom).
pub(crate) fn dom_test(
    d: &Design,
    def: DefId,
    e: &(String, usize, DefId, XSpan),
) -> Option<(String, usize)> {
    let (pre, v, o, span) = e;
    if pre != "s" || *o != def {
        return None;
    }
    let b = xbit(*v)?;
    if let XSpan::Elem(i) = span {
        let qw = quad_arr(d, *o, VarId::new(*v))?;
        return Some((format!("{} != 0", xarr_elem_test(pre, *v, *i, qw)), b));
    }
    let qw = quad_w(d, *o, VarId::new(*v))?;
    let (lo, hi) = match span {
        XSpan::Bits(lo, hi) if hi > lo && *hi <= u64::from(qw) => (*lo, *hi),
        _ => return None,
    };
    let bit = xb_test(pre, *v)?;
    let t = if qw <= MAX_QUAD {
        let m = mask_u128(!0, (hi - lo) as u32) << lo;
        format!("(({pre}.qx{v} as u64) & {m:#x}u64)")
    } else {
        let mut parts: Vec<String> = Vec::new();
        for l in lo / 64..=(hi - 1) / 64 {
            let (a, b) = (l * 64, l * 64 + 64);
            let (x, y) = (lo.max(a) - a, hi.min(b) - a);
            let m = mask_u128(!0, (y - x) as u32) << x;
            parts.push(format!("({pre}.qx{v}[{l}] & {m:#x}u64)"));
        }
        format!("({})", parts.join(" | "))
    };
    Some((format!("({bit} != 0) & ({t} != 0)"), b))
}

/// `CARC_NO_XARR_ELEM=1` (generation time): the fast body does not check the element of a four-state array it reads at a
/// run-time index; the entry of the unit tests the array's bit, as before lane v9-xcen.
fn xarr_elem_on() -> bool {
    std::env::var_os("CARC_NO_XARR_ELEM").is_none()
        && (xarr_adapt_on() || XARR_ELEM_OK.load(std::sync::atomic::Ordering::Relaxed))
    // (the unit-count window of lane v9-xcen stays the default: its replacement by a run-time decision, `CARC_XARR_ADAPT=1`,
    // measured worse on both designs the window was fitted to, `docs/spikes/v9-dom.md`)
}

/// `CARC_XARR_ADAPT=1` (generation time, **off by default**, lane v9-dom negative experiment): every array decides for itself at run
/// time whether its element tests pay ([`xd_helpers`]) instead of the unit-count window of lane v9-xcen. Measured, it is slower than
/// the window on both designs the window was fitted to (`docs/spikes/v9-dom.md` section 3).
pub(crate) fn xarr_adapt_on() -> bool {
    std::env::var_os("CARC_XARR_ADAPT").is_some()
}

/// A window of the run-time decision of a guard: it ends after this many tests of the fast bodies that found an unknown bit
/// where the entry test would have sent the unit to its four-state body anyway.
const XD_WINDOW: u32 = 256;

/// The entry guard of a variable takes over when `hits * XD_DEN >= saves` over a window (a `saves` count is a run in which the
/// fast body's own test spared the four-state body).
const XD_DEN: u64 = 1;

/// A variable on the entry guard goes back to its fast-body test after this many entries of the four-state bodies of its readers
/// (`xdt`), and decides again: the mix of known and unknown reads changes with the phase of the run (reset, then steady state).
const XD_PROBE: u32 = 1 << 16;

/// `CARC_XDOM_STATIC=1` (generation time): the variables only a non-deciding operand reads are tested in the fast body for good,
/// as before the run-time decision (lane v9-dom).
pub(crate) fn xdom_adapt_on() -> bool {
    std::env::var_os("CARC_XDOM_ADAPT").is_some()
}

/// Does the state carry the counters of the run-time decision (`s.xm`, `s.xd`)? Only with one of the opt-in rules on.
pub(crate) fn xd_state_on() -> bool {
    (xdom_env() && xdom_adapt_on()) || xarr_adapt_on()
}

/// The functions of the run-time decision of the guards (lane v9-dom). A fast body that tests the unknown plane of what it reads
/// itself (an element of an array at a run-time index, an operand of an `&&`, `||`, `&`, `|` that the other one does not decide)
/// counts per variable (index `b` of its bit of the X-present bitmap) the runs in which that test spared the four-state body
/// (`s.xd[b][0]`) and calls `xdh(s, b)` when it found the unknown bit that sends the unit to the four-state body from the middle
/// of its work (`s.xd[b][1]`: the work done is lost, and the branch follows the data). After `XD_WINDOW` such hits a variable
/// whose hits are not outnumbered by its saves is guarded at the entry of the units that read it (`s.xm`: a bit parallel to the
/// bitmap): that is the guard of the units before lane v9-dom, a predictable branch, and the unit does not start its fast work.
pub(crate) fn xd_helpers(tdi: usize) -> String {
    if !xb_present() || !xd_state_on() {
        return String::new();
    }
    // (`CARC_XD_NOSAVE=1`, generation time, measuring only: the fast bodies do not count their saves and no variable switches)
    let den = if std::env::var_os("CARC_XD_NOSAVE").is_some() {
        0
    } else {
        XD_DEN
    };
    format!(
        "#[inline(never)]\npub fn xdh(s: &mut D{tdi}, b: usize) {{\n    let e = &mut s.xd[b];\n    e[1] = e[1].wrapping_add(1);\n    if e[1] < {XD_WINDOW} {{ return; }}\n    if std::env::var_os(\"CARC_XD_LOG\").is_some() {{ eprintln!(\"xd {{b}}: {{}} hits, {{}} saves\", e[1], e[0]); }}\n    if (e[1] as u64) * {den} > e[0] as u64 {{ s.xm[b >> 3] |= 1u8 << (b & 7); }}\n    s.xd[b] = [0, 0];\n}}\n\n#[inline(never)]\npub fn xdp(s: &mut D{tdi}, b: usize) {{\n    let e = &mut s.xd[b];\n    e[0] = e[0].wrapping_add(1);\n    if e[0] < {XD_PROBE} {{ return; }}\n    s.xm[b >> 3] &= !(1u8 << (b & 7));\n    s.xd[b] = [0, 0];\n}}\n\n"
    )
}

/// The statement that counts a run in which the fast body's test of the variable with bit `b` of the bitmap spared the four-state body
/// (`cond`: a `bool` expression that says the variable may be unknown).
pub(crate) fn xd_save(b: usize, cond: &str) -> String {
    if std::env::var_os("CARC_XD_NOSAVE").is_some() {
        return String::new();
    }
    format!("s.xd[{b}][0] = s.xd[{b}][0].wrapping_add(({cond}) as u32);")
}

/// The test of the entry of a unit for a variable (bit `b`) whose own fast-body test went over to the entry guard: `t` (a `bool`
/// expression) only once `xdh` has set the variable's bit of `s.xm`.
pub(crate) fn xd_entry(pre: &str, b: usize, t: &str, tick: Option<usize>) -> String {
    if std::env::var_os("CARC_XD_NOENTRY").is_some() {
        return "0u64".to_string();
    }
    // (the entry guard counts its runs, `xdp`, and the array's rescan runs with them, `xat`: both only while the guard is on)
    let tk = tick.map(|v| xarr_tick(pre, v)).unwrap_or_default();
    format!(
        "(if ({pre}.xm[{}] & {:#x}) != 0 {{ xdp({pre}, {b}usize); {tk} ({t}) as u64 }} else {{ 0u64 }})",
        b >> 3,
        1u32 << (b & 7)
    )
}

static XARR_ELEM_OK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// The rule of [`xarr_elem_on`] applies to a design of at most `CARC_XARR_ELEM_MAX` units (default 19 500; the last schedule of the
/// design sets it). The element test swaps the predictable "the array has an unknown element: take the four-state body" for a
/// branch that follows the data: Vortex mini (17 061 units, register files and cache RAMs whose reads mostly select known
/// words) gains 13 %, BlackParrot 1x1 (21 736 units, 1 177 such readers of 64-word RAMs) loses 1.6-2.6 % of its cycles to 7 %
/// more branch misses although it runs 0.8 % fewer instructions. The limit is the middle of that gap; it stands for a measure
/// of the readers' hit rate that a generator has not.
pub(crate) fn set_xarr_elem_units(total: usize) {
    let max = std::env::var("CARC_XARR_ELEM_MAX")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(19_500usize);
    XARR_ELEM_OK.store(total <= max, std::sync::atomic::Ordering::Relaxed);
    if std::env::var_os("CARC_NATIVE_LOG").is_some() {
        eprintln!(
            "carc-native: element tests of dynamic array reads: {} ({total} units, limit {max})",
            total <= max
        );
    }
}

thread_local! {
    /// The reads of two-plane variables and arrays the fast body made, with the part each covers:
    /// the entry test of a dual unit scans only those (`stat.rs dual_unit`).
    static XREADS: RefCell<Vec<(String, usize, DefId, XSpan)>> = const { RefCell::new(Vec::new()) };
}

fn xread(pre: &str, v: usize, o: DefId, span: XSpan) {
    XREADS.with(|c| c.borrow_mut().push((pre.to_string(), v, o, span)));
}

fn xreads_len() -> usize {
    XREADS.with(|c| c.borrow().len())
}

/// The reads recorded in `lo..hi` (indices of [`xreads_len`]).
fn xreads_range(lo: usize, hi: usize) -> Vec<(String, usize, DefId, XSpan)> {
    XREADS.with(|c| c.borrow()[lo..hi].to_vec())
}

/// Mark the reads at `idx` (indices of [`xreads_len`]) lazy.
fn xreads_mark_lazy(idx: &[usize]) {
    XREADS.with(|c| {
        let mut c = c.borrow_mut();
        for &i in idx {
            let old = std::mem::replace(&mut c[i].3, XSpan::All);
            c[i].3 = XSpan::Lazy(Box::new(old));
        }
    });
}

/// The reads recorded since the fast body started ([`set_xfast`]).
pub(crate) fn take_xreads() -> Vec<(String, usize, DefId, XSpan)> {
    XREADS.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

/// `CARC_NO_XALIAS=1` (generation time): the fast body copies a wide four-state variable at every read, as before lane v8-xtwin.
fn no_xalias() -> bool {
    std::env::var_os("CARC_NO_XALIAS").is_some()
}

/// `CARC_NO_XFWD=1` (generation time): readers of a two-plane copy do not read its source (copy forwarding stops at two-state fields).
pub(crate) fn xfwd_on() -> bool {
    std::env::var_os("CARC_NO_XFWD").is_none()
}

/// `CARC_XFWD_UNSAFE=dropall` (generation time, unsound, for the proof test): every forwarded copy unit is dropped but the readers of
/// a two-plane copy keep reading the copy.
pub(crate) fn xfwd_unsafe() -> bool {
    std::env::var("CARC_XFWD_UNSAFE").is_ok_and(|v| v == "dropall")
}

/// Is the speculative fast body being emitted?
pub(crate) fn xfast() -> bool {
    XFAST.with(|c| c.get())
}

/// Start or end the emission of a fast body; starting clears the X-birth record.
pub(crate) fn set_xfast(on: bool) {
    XFAST.with(|c| c.set(on));
    if on {
        XBIRTH.with(|c| *c.borrow_mut() = None);
        XREADS.with(|c| c.borrow_mut().clear());
    }
}

/// The fast body may create X or Z here (or reads state that can only be judged at run time that
/// way): it is not used. Only the first reason is kept.
pub(crate) fn xbirth(why: impl FnOnce() -> String) {
    if xfast() {
        XBIRTH.with(|c| {
            let mut c = c.borrow_mut();
            if c.is_none() {
                *c = Some(why());
            }
        });
    }
}

/// The reason the last fast body has no X-free guarantee, if any.
pub(crate) fn take_xbirth() -> Option<String> {
    XBIRTH.with(|c| c.borrow_mut().take())
}

/// Is speculative two-state evaluation of units over four-state values on? (`CARC_NO_XSPEC=1`,
/// generation time, keeps the two-plane emitter only.)
pub(crate) fn xspec_on() -> bool {
    std::env::var_os("CARC_NO_XSPEC").is_none()
}

/// Replace the set of nets that only procedural code writes.
pub(crate) fn set_proc_nets(s: std::collections::HashSet<(usize, usize)>) {
    PROC_NETS.with(|c| *c.borrow_mut() = s);
}

/// Is the net one that only procedural code writes (it starts as a variable, not as an undriven net)?
pub(crate) fn is_proc_net(def: usize, v: usize) -> bool {
    PROC_NETS.with(|c| c.borrow().contains(&(def, v)))
}

/// Does the design being emitted have native two-plane variables?
pub(crate) fn quad_native_any() -> bool {
    QUAD_NATIVE.with(|c| !c.borrow().is_empty())
}

/// Replace the set of native two-plane variables.
pub(crate) fn set_quad_native(s: std::collections::HashSet<(usize, usize)>) {
    // the X-present bitmap bit of each variable (the set is the top Definition's): dense, in variable order
    let mut vs: Vec<usize> = s.iter().map(|(_, v)| *v).collect();
    vs.sort_unstable();
    vs.dedup();
    QBIT.with(|c| *c.borrow_mut() = vs.iter().enumerate().map(|(b, v)| (*v, b)).collect());
    crate::stat::xsets_reset();
    QUAD_NATIVE.with(|c| *c.borrow_mut() = s);
}

/// Allow (or forbid) native two-plane variables for the design about to be emitted.
pub(crate) fn set_quad_static_ok(ok: bool) {
    QUAD_STATIC_OK.with(|c| c.set(ok));
}

/// May this design hold four-state variables as native two-plane fields? (`CARC_NO_Q4STATIC=1`
/// turns it off at generation time, for an A/B run of one binary.)
pub(crate) fn quad_static_ok() -> bool {
    QUAD_STATIC_OK.with(|c| c.get()) && std::env::var_os("CARC_NO_Q4STATIC").is_none()
}

/// Logical width of a variable held as a native two-plane field (see [`nat_width`] for its
/// storage), or `None` when it is not one.
pub(crate) fn quad_w(d: &Design, def: DefId, v: VarId) -> Option<u32> {
    if !QUAD_NATIVE.with(|c| c.borrow().contains(&(def.index(), v.index()))) {
        return None;
    }
    d.types.bits_info(d.defs[def].vars[v].ty).map(|i| i.width)
}

/// Width of a four-state variable that could be a native two-plane field.
pub(crate) fn quad_candidate(d: &Design, def: DefId, v: VarId) -> Option<u32> {
    let var = &d.defs[def].vars[v];
    if matches!(var.kind, VarKind::Param { .. }) || is_excluded(def.index(), v.index()) {
        return None;
    }
    let i = d.types.bits_info(var.ty)?;
    (i.four_state && (1..=quad_max()).contains(&i.width)).then_some(i.width)
}

/// Widest element of a two-plane array: [`quad_max`] (`CARC_NO_QWIDE_ARR=1`, generation time: [`MAX_QUAD`]).
pub(crate) fn quad_max_arr() -> u32 {
    if std::env::var_os("CARC_NO_QWIDE_ARR").is_some() {
        MAX_QUAD
    } else {
        // as wide as a four-state variable (lane v9-calip; `CARC_QWIDE_ARR_LEGACY=1`: the old 5632)
        if std::env::var_os("CARC_QWIDE_ARR_LEGACY").is_some() {
            quad_max().min(MAX_QWIDE_LEGACY)
        } else {
            quad_max()
        }
    }
}

/// Widest two-plane variable: [`MAX_QWIDE`] (`CARC_NO_QWIDE=1` at generation time: [`MAX_QUAD`]).
pub(crate) fn quad_max() -> u32 {
    if std::env::var_os("CARC_NO_QWIDE").is_some() {
        MAX_QUAD
    } else if std::env::var_os("CARC_QWIDE_LEGACY").is_some() {
        MAX_QWIDE_LEGACY
    } else {
        // lane v9-calip: a four-state variable is a two-plane field up to the widest wide value
        // (Caliptra's `mldsa_test_vector` is a 98 464-bit packed struct); `CARC_QWIDE_PLAIN=1`: the old 20 480
        if std::env::var_os("CARC_QWIDE_PLAIN").is_some() {
            MAX_QWIDE
        } else {
            max_wide().max(MAX_QWIDE)
        }
    }
}

/// Width of a variable stored as a native field, or `None` when it is not (parameters are
/// inlined; arrays, reals and strings are not native; wide ones are only when the plan decided
/// so, see [`set_wide_native`]). A native two-plane variable ([`quad_w`]) is one field of twice
/// its width: the value plane in the low half, the unknown plane above it (`(v, u)` per bit as
/// `carcilator_rt::native::quad::Q`: 0 is (0,0), 1 is (1,0), X is (0,1), Z is (1,1)); the
/// returned width is that of the field.
pub(crate) fn nat_width(d: &Design, def: DefId, v: VarId) -> Option<u32> {
    if let Some(w) = quad_w(d, def, v) {
        return Some(qf_phys(w));
    }
    nat_width_2s(d, def, v)
}

/// A function generated for event-driven callers (see [`pure_function`]).
pub(crate) struct PureFn {
    /// Rust name (inside the module [`pure_module`] builds).
    pub name: String,
    /// Parameters (local, direction, width).
    pub params: Vec<(usize, ArgDir, u32)>,
    /// Width of the returned value (`None`: void).
    pub ret: Option<u32>,
}

/// Generate function `fid` of `def` (of package `pkg` when given) as typed Rust (`uN` / `[u64; K]`
/// values, the static emitter's code) for a caller that runs on the event kernel. Only a function
/// that names no module variable qualifies (reading or writing one needs the kernel's cells), and
/// no system task: the result is a plain function of its arguments. `sink` collects the generated
/// functions (the callees too); [`pure_module`] renders them.
pub(crate) fn pure_function(
    d: &Design,
    def: DefId,
    pkg: Option<carc_ir::PkgId>,
    fid: carc_ir::FuncId,
    nargs: usize,
    sink: &Funcs,
) -> Res<PureFn> {
    let kids = ChildMap::new();
    let cbody = match pkg {
        None => &d.defs[def].bodies[d.defs[def].funcs[fid].body],
        Some(p) => &d.packages[p].bodies[d.packages[p].funcs[fid].body],
    };
    let mut f = Fast::new(d, def, &kids, cbody, "s");
    f.funcs = Some(sink.clone());
    f.pure_state = true;
    let e = f.ensure_func(sink, pkg, fid, Some(nargs))?;
    let (name, params, ret) = (e.name, e.params, e.ret);
    let key = (
        pkg.map_or(def.index(), |p| PKG_KEY + p.index()),
        fid.index(),
    );
    let out = sink.borrow().done[&key].clone();
    if !out.rd.is_empty() || !out.wr.is_empty() {
        return unsup("function names a module variable");
    }
    Ok(PureFn { name, params, ret })
}

/// The module `pf` holding the functions of [`pure_function`] that name no state (empty when
/// there is none). It sits in the crate beside the integer helpers of the typed thread bodies
/// (`use super::*`).
pub(crate) fn pure_module(sink: &Funcs) -> String {
    let s = sink.borrow();
    let mut body = String::new();
    for out in s.done.values() {
        if out.rd.is_empty() && out.wr.is_empty() && !out.stateful {
            body.push_str(&out.text);
            body.push('\n');
        }
    }
    if body.is_empty() {
        return String::new();
    }
    let prelude = prelude_wide();
    format!(
        "#[allow(dead_code, unused, non_snake_case, clippy::all)]\npub mod pf {{\nuse super::*;\n{prelude}\n{body}}}\n"
    )
}

/// Why `v` has no native field, as a short tag (`CARC_NATIVE_LOG` counts the tags): the cause
/// classes of the "variable is not a native field" refusals (docs/spikes/v8-ot2.md).
pub(crate) fn not_native_cause(d: &Design, def: DefId, v: VarId) -> String {
    let var = &d.defs[def].vars[v];
    if matches!(var.kind, VarKind::Param { .. }) {
        return "cause: parameter".into();
    }
    if is_excluded(def.index(), v.index()) {
        return "cause: kept out of the native fields (resolved net or array)".into();
    }
    let Some(i) = d.types.bits_info(var.ty) else {
        let mut t = var.ty;
        let mut len = 1usize;
        let mut any = false;
        while let Type::Unpacked { elem, range } = d.types.get(t) {
            len = len.saturating_mul(range.len() as usize);
            t = *elem;
            any = true;
        }
        if !any {
            return "cause: not a bit vector (real, string, struct, class, queue, ...)".into();
        }
        let Some(e) = d.types.bits_info(t) else {
            return "cause: unpacked array of elements that are not bit vectors".into();
        };
        if e.four_state {
            return format!(
                "cause: unpacked array of four-state elements ({} bits)",
                e.width
            );
        }
        if len > MAX_ARR {
            return "cause: unpacked array over the element limit".into();
        }
        if e.width > max_wide() {
            return format!(
                "cause: unpacked array of {}-bit elements, wider than {}",
                e.width,
                max_wide()
            );
        }
        if e.width > 128 {
            let why = if var.init.is_some() {
                "has a declaration initialiser"
            } else if !matches!(var.kind, VarKind::Variable { .. } | VarKind::Net { .. }) {
                "port or other kind"
            } else if matches!(var.kind, VarKind::Net { resolution, .. } if resolution != carc_ir::Resolution::Wire)
            {
                "resolved net"
            } else {
                "event-driven code or a hierarchy keeps it a kernel value"
            };
            return format!(
                "cause: unpacked array of wide ({} bits) elements, {why}",
                e.width
            );
        }
        return format!(
            "cause: unpacked array of {}-bit elements (not native)",
            e.width
        );
    };
    if i.four_state {
        return format!(
            "cause: four-state, {} bits, not in the two-plane set",
            i.width
        );
    }
    if i.width > max_wide() {
        return format!("cause: {} bits, wider than {}", i.width, max_wide());
    }
    if i.width > 128 {
        let why = if var.init.is_some() {
            "has a declaration initialiser"
        } else if !matches!(var.kind, VarKind::Variable { .. } | VarKind::Net { .. }) {
            "port or other kind"
        } else if matches!(var.kind, VarKind::Net { resolution, .. } if resolution != carc_ir::Resolution::Wire)
        {
            "resolved net"
        } else {
            "event-driven code or a hierarchy keeps it a kernel value"
        };
        return format!("cause: wide ({} bits) {why}", i.width);
    }
    "cause: other".into()
}

/// [`nat_width`] of a two-state variable (a two-plane one is not one).
pub(crate) fn nat_width_2s(d: &Design, def: DefId, v: VarId) -> Option<u32> {
    let var = &d.defs[def].vars[v];
    if matches!(var.kind, VarKind::Param { .. }) {
        return None;
    }
    if NO_NATIVE_ARR.with(|c| c.borrow().contains(&(def.index(), v.index()))) {
        return None;
    }
    let i = d.types.bits_info(var.ty)?;
    if i.four_state {
        return None;
    }
    if (1..=128).contains(&i.width) {
        Some(i.width)
    } else {
        (i.width > 128 && i.width <= max_wide() && is_wide_native(def, v)).then_some(i.width)
    }
}

/// An associative array with a two-state integral key of at most 64 bits and a two-state element of
/// at most 64 bits (`bit [7:0] mem[bit [31:0]]`): the static code reaches it, as a `Value::Map`, in its
/// kernel cell.
#[derive(Clone, Copy)]
pub(crate) struct AssocInfo {
    /// Key width.
    pub kw: u32,
    /// The key type is signed (the order of the entries).
    pub ks: bool,
    /// Element width.
    pub ew: u32,
}

thread_local! {
    /// Associative arrays an event control or `wait` depends on (all of them when `.0`): static code
    /// stores to the kernel cell without telling waiters, so these stay out of static reach.
    static ASSOC_WATCHED: std::cell::RefCell<(bool, std::collections::HashSet<(usize, usize)>)> =
        std::cell::RefCell::new(Default::default());
}

/// Record the watched associative arrays of the plan being made (`stat.rs`).
pub(crate) fn set_assoc_watched(w: (bool, std::collections::HashSet<(usize, usize)>)) {
    ASSOC_WATCHED.with(|c| *c.borrow_mut() = w);
}

/// [`AssocInfo`] of a variable; `CARC_NO_ASSOC=1` switches the support off (A/B runs).
pub(crate) fn nat_assoc(d: &Design, def: DefId, v: VarId) -> Option<AssocInfo> {
    let var = &d.defs[def].vars[v];
    if matches!(var.kind, VarKind::Param { .. }) || std::env::var_os("CARC_NO_ASSOC").is_some() {
        return None;
    }
    if ASSOC_WATCHED.with(|c| {
        let c = c.borrow();
        c.0 || c.1.contains(&(def.index(), v.index()))
    }) {
        return None;
    }
    let Type::Assoc { elem, key: Some(k) } = d.types.get(var.ty) else {
        return None;
    };
    let (ki, ei) = (d.types.bits_info(*k)?, d.types.bits_info(*elem)?);
    let ok = |w: u32| (1..=64).contains(&w);
    (!ki.four_state && !ei.four_state && ok(ki.width) && ok(ei.width)).then_some(AssocInfo {
        kw: ki.width,
        ks: ki.signed,
        ew: ei.width,
    })
}

/// A fixed-size unpacked array of two-state packed elements of at most 128 bits, stored as a
/// native `Vec` field in position order (position 0 is the `left` element of the outermost
/// dimension, the innermost dimension varies fastest).
pub(crate) struct ArrInfo {
    /// Element width (of the storage: twice the logical width of a two-plane array).
    pub ew: u32,
    /// Total number of elements.
    pub len: usize,
    /// A two-plane array of four-state elements (`quad_native_set`): the logical element width.
    /// Each element is one packed field, value plane below the unknown plane (as [`nat_width`]).
    pub qw: Option<u32>,
}

/// A whole unpacked array, or one row of a multi-dimensional one, as a value (`emit_agg`): the
/// storage `<pre>.v<var>`, the flat position of its first element and its number of elements.
#[derive(Clone)]
struct AggLoc {
    pre: String,
    v: usize,
    owner: DefId,
    start: Off,
    n: usize,
    /// Element width.
    ew: u32,
    /// The array is a local of the body (`[T; N]` named so), not a native variable.
    local: Option<String>,
    /// A local array of four-state elements (two-plane fields, [`local_array_elem`]).
    four: bool,
}

impl AggLoc {
    /// The Rust expression of the element storage.
    fn base(&self) -> String {
        match &self.local {
            Some(n) => n.clone(),
            None => format!("{}.v{}", self.pre, self.v),
        }
    }
}

/// Is the native array a fixed `[T; N]` field of the state (no pointer load, a constant bound),
/// not a `Vec`? Small arrays only (`CARC_ARR_VEC=1` keeps every array a `Vec`, at generation time).
pub(crate) fn inline_array(a: &ArrInfo) -> bool {
    let eb = tbits(a.ew.max(1)) as usize / 8;
    a.len.saturating_mul(eb) <= INLINE_ARR_BYTES && std::env::var_os("CARC_ARR_VEC").is_none()
}

/// Largest native array (bytes) held inline in the state.
const INLINE_ARR_BYTES: usize = 4096;

/// Largest number of elements of a native array (NVDLA's testbench memory is 2^27 words; the
/// storage is one zeroed allocation whose pages are touched lazily), and the largest total size.
const MAX_ARR: usize = 1 << 28;
const MAX_ARR_BYTES: usize = 2 << 30;

thread_local! {
    /// Arrays `(Definition, variable)` that stay out of the native fields: event-driven code the
    /// typed emitter cannot take reaches them (`design.rs` replans after such an emission failure).
    static NO_NATIVE_ARR: std::cell::RefCell<std::collections::HashSet<(usize, usize)>> =
        std::cell::RefCell::new(Default::default());
}

thread_local! {
    /// Native arrays `(Definition, variable)` that event-driven code waits on and that therefore
    /// carry an `arr_sync<var>` function (`stat.rs`): every store to one tells the waiters which
    /// element changed. Set by the static plan, read by the thread emitters that follow it.
    static SYNC_ARR: std::cell::RefCell<std::collections::HashSet<(usize, usize)>> =
        std::cell::RefCell::new(Default::default());
}

thread_local! {
    /// Native scalars `(Definition, variable)` that a static unit writes and that event-driven
    /// code watches: the static part keeps the last value it told the kernel (`np<var>`,
    /// `stat.rs` `sync_out`), so a store by event-driven code, which tells the kernel itself, must
    /// move that copy too (otherwise the next static store back to the old value is not reported).
    static NP_SYNC: std::cell::RefCell<std::collections::HashSet<(usize, usize)>> =
        std::cell::RefCell::new(Default::default());
}

/// A delayed non-blocking store of a static unit (`q <= #d v`): the unit queues `(site, ticks, value)`
/// in `s.dq`, the static evaluation hands the queue to the kernel's timed queue, and the update
/// lands as the function the plan generates for the site (`stat.rs`, lane v8-slow).
#[derive(Clone, Debug)]
pub(crate) struct DlySite {
    /// The variable (index in the top Definition).
    pub v: usize,
    /// Lvalue of the whole variable (`s.v<N>`; `s` is the static state).
    pub x: String,
    /// Constant bit offset, written width, variable width.
    pub off: i64,
    pub w: u32,
    pub rw: u32,
    /// A whole narrow two-plane variable (`rw` bits, packed field `s.v<N>`): the queue carries the
    /// value plane and the unknown plane (lane v9-e203d).
    pub quad: bool,
    /// The variable is told to the kernel's told-copy (`s.np<N>`) as a store of a process would.
    pub np: bool,
}

thread_local! {
    static DLY_SITES: std::cell::RefCell<Vec<DlySite>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Forget the sites of an earlier emission (the plan starts again).
pub(crate) fn clear_dly_sites() {
    DLY_SITES.with(|c| c.borrow_mut().clear());
    QP.with(|c| *c.borrow_mut() = QpIds::default());
}

/// Pending bits of the non-blocking queues of the top state (`s.q<v>`): a push sets the bit of its
/// queue in `s.qp`, the commit tests the bit instead of the queue's header. Every clocked arm used to
/// read the length of its queues' headers on every cycle (274 headers of 24 bytes = 104 lines of
/// BlackParrot's 880 per cycle, for 8 bytes each). `CARC_NO_QPEND=1` (generation time) keeps the
/// header test.
#[derive(Default)]
struct QpIds {
    ids: std::collections::BTreeMap<usize, usize>,
    /// queues pushed through another prefix than `s` (no bit)
    poisoned: std::collections::BTreeSet<usize>,
    /// the `qp` field is sized: no new id
    frozen: bool,
    violation: bool,
}

thread_local! {
    static QP: std::cell::RefCell<QpIds> = std::cell::RefCell::new(QpIds::default());
}

fn qp_off() -> bool {
    std::env::var_os("CARC_NO_QPEND").is_some()
}

/// The statement that marks the queue `v` of `pre` as non-empty (empty when it has no bit).
pub(crate) fn qpend_in(top: bool, pre: &str, v: usize) -> String {
    // only the top Definition's state is `D<tdi>`: another Definition's `s` is a struct of its own
    // (its `q<v>` numbering is its own too)
    if qp_off() || !top {
        return String::new();
    }
    QP.with(|c| {
        let mut q = c.borrow_mut();
        if pre != "s" {
            if q.ids.contains_key(&v) && q.frozen {
                q.violation = true;
            }
            q.poisoned.insert(v);
            return String::new();
        }
        let id = match q.ids.get(&v) {
            Some(i) => *i,
            None if q.frozen || q.poisoned.contains(&v) => return String::new(),
            None => {
                let i = q.ids.len();
                q.ids.insert(v, i);
                i
            }
        };
        format!("s.qp[{}] |= {:#x}u64; ", id / 64, 1u64 << (id % 64))
    })
}

/// The pending bit of the queue `v` as `(word, mask)`, when it has one.
pub(crate) fn qp_bit(v: usize) -> Option<(usize, u64)> {
    QP.with(|c| {
        let q = c.borrow();
        if q.poisoned.contains(&v) {
            return None;
        }
        q.ids.get(&v).map(|i| (i / 64, 1u64 << (i % 64)))
    })
}

/// Number of `u64` words of `s.qp`; no queue gets a new bit afterwards.
pub(crate) fn qp_freeze() -> usize {
    QP.with(|c| {
        let mut q = c.borrow_mut();
        q.frozen = true;
        q.ids.len().div_ceil(64)
    })
}

/// A queue with a bit was pushed through another prefix after the field was sized: the commit
/// would miss that push.
pub(crate) fn qp_violation() -> bool {
    QP.with(|c| c.borrow().violation)
}

/// The sites registered since the last [`clear_dly_sites`], in site order.
pub(crate) fn dly_sites() -> Vec<DlySite> {
    DLY_SITES.with(|c| c.borrow().clone())
}

/// Replace the set of told-copy variables; returns the previous set.
pub(crate) fn set_np_sync(
    s: std::collections::HashSet<(usize, usize)>,
) -> std::collections::HashSet<(usize, usize)> {
    NP_SYNC.with(|c| std::mem::replace(&mut *c.borrow_mut(), s))
}

/// Does the native scalar `(def, v)` have a told copy `np<v>` in the static state?
pub(crate) fn np_synced(def: usize, v: usize) -> bool {
    std::env::var_os("CARC_NO_NP_SYNC").is_none()
        && NP_SYNC.with(|c| c.borrow().contains(&(def, v)))
}

thread_local! {
    /// The waited-on native arrays no static unit writes (`stat.rs`): an element store of event-driven code is the only
    /// way an element differs from the copy the waiters were told, so the store reports that element (`arr_sync_e<var>`)
    /// instead of scanning the whole array.
    static ELEM_SYNC_ARR: std::cell::RefCell<std::collections::HashSet<(usize, usize)>> =
        std::cell::RefCell::new(Default::default());
}

pub(crate) fn set_elem_sync_arrays(s: std::collections::HashSet<(usize, usize)>) {
    ELEM_SYNC_ARR.with(|c| *c.borrow_mut() = s);
}

/// The call that tells the waiters of the waited-on array `(def, v)` of the state `st` about a store: of the element
/// `elem` (a `usize` expression) when it is the only change possible, else the whole-array scan.
pub(crate) fn arr_sync_call(def: usize, v: usize, st: &str, elem: Option<&str>) -> String {
    match elem {
        Some(e) if ELEM_SYNC_ARR.with(|c| c.borrow().contains(&(def, v))) => {
            format!("arr_sync_e{v}(&mut {st}, k, {e});")
        }
        _ => format!("arr_sync{v}(&mut {st}, k);"),
    }
}

/// Replace the set of waited-on native arrays; returns the previous set.
pub(crate) fn set_sync_arrays(
    s: std::collections::HashSet<(usize, usize)>,
) -> std::collections::HashSet<(usize, usize)> {
    SYNC_ARR.with(|c| std::mem::replace(&mut *c.borrow_mut(), s))
}

/// Does the native array `(def, v)` have an `arr_sync<v>` function (event-driven code waits on it)?
pub(crate) fn arr_synced(def: usize, v: usize) -> bool {
    SYNC_ARR.with(|c| c.borrow().contains(&(def, v)))
}

/// Do event-driven bodies of the general emitter use integer values and reach native arrays
/// (`CARC_TYPED=0` switches it off for A/B runs)?
pub(crate) fn typed_threads() -> bool {
    std::env::var("CARC_TYPED").map_or(true, |v| v != "0")
}

/// Keep a variable out of the native fields (a resolved net the kernel must resolve). Returns
/// whether it was not excluded before.
pub(crate) fn exclude_native(def: usize, v: usize) -> bool {
    NO_NATIVE_ARR.with(|c| c.borrow_mut().insert((def, v)))
}

/// Replace the set of arrays kept out of the native fields; returns the previous set.
pub(crate) fn set_excluded_arrays(
    s: std::collections::HashSet<(usize, usize)>,
) -> std::collections::HashSet<(usize, usize)> {
    NO_NATIVE_ARR.with(|c| std::mem::replace(&mut *c.borrow_mut(), s))
}

/// The arrays kept out of the native fields.
pub(crate) fn excluded_arrays() -> std::collections::HashSet<(usize, usize)> {
    NO_NATIVE_ARR.with(|c| c.borrow().clone())
}

/// The elements of the unpacked array variable `v` are four-state.
fn quad_elem_four_state(d: &Design, def: DefId, v: VarId) -> Option<bool> {
    let mut t = d.defs[def].vars[v].ty;
    while let Type::Unpacked { elem, .. } = d.types.get(t) {
        t = *elem;
    }
    Some(d.types.bits_info(t)?.four_state)
}

pub(crate) fn nat_array(d: &Design, def: DefId, v: VarId) -> Option<ArrInfo> {
    if NO_NATIVE_ARR.with(|c| c.borrow().contains(&(def.index(), v.index()))) {
        return None;
    }
    let var = &d.defs[def].vars[v];
    if matches!(var.kind, VarKind::Param { .. }) {
        return None;
    }
    let mut t = var.ty;
    let mut len = 1usize;
    let mut any = false;
    while let Type::Unpacked { elem, range } = d.types.get(t) {
        len = len.checked_mul(range.len() as usize)?;
        t = *elem;
        any = true;
    }
    let i = d.types.bits_info(t)?;
    if i.four_state {
        // a two-plane array: only the plan's set (`stat.rs quad_native_set`), slow body only. An element
        // of more than `MAX_QUAD` bits is `[u64; 2K]` (value limbs, then unknown limbs, as a wide field)
        let phys = qf_phys(i.width);
        let bytes = len.saturating_mul(if i.width > MAX_QUAD {
            phys as usize / 8
        } else {
            tbits(phys.max(1)) as usize / 8
        });
        return (any
            && i.width <= quad_max_arr()
            && len <= MAX_ARR
            && bytes <= MAX_ARR_BYTES
            && QUAD_NATIVE.with(|c| c.borrow().contains(&(def.index(), v.index()))))
        .then_some(ArrInfo {
            ew: phys,
            len,
            qw: Some(i.width),
        });
    }
    let ok_w = (1..=128).contains(&i.width)
        || (i.width > 128 && i.width <= max_wide() && is_wide_native(def, v));
    let bytes = len.saturating_mul(tbits(i.width.max(1)) as usize / 8);
    (any && len <= MAX_ARR && bytes <= MAX_ARR_BYTES && ok_w).then_some(ArrInfo {
        ew: i.width,
        len,
        qw: None,
    })
}

/// Logical element width of a two-plane array variable (see [`ArrInfo::qw`]).
pub(crate) fn quad_arr(d: &Design, def: DefId, v: VarId) -> Option<u32> {
    nat_array(d, def, v).and_then(|a| a.qw)
}

/// Width of a four-state unpacked array's element, and its length, when the array could be a
/// two-plane array (`stat.rs quad_native_set` decides).
pub(crate) fn quad_arr_candidate(d: &Design, def: DefId, v: VarId) -> Option<(u32, usize)> {
    let var = &d.defs[def].vars[v];
    if matches!(var.kind, VarKind::Param { .. }) || is_excluded(def.index(), v.index()) {
        return None;
    }
    let mut t = var.ty;
    let mut len = 1usize;
    let mut any = false;
    while let Type::Unpacked { elem, range } = d.types.get(t) {
        len = len.checked_mul(range.len() as usize)?;
        t = *elem;
        any = true;
    }
    let i = d.types.bits_info(t)?;
    (any && i.four_state && (1..=quad_max_arr()).contains(&i.width) && len <= MAX_ARR)
        .then_some((i.width, len))
}

/// The `const` item (named `A`) of an unpacked array parameter of two-state elements of at most
/// 128 bits (`localparam int Idx [5] = '{4, 0, 1, 2, 3}`), the elements in storage order (position
/// 0 is the `left` element of the outermost dimension, the innermost dimension varies fastest).
pub(crate) fn param_array(d: &Design, def: DefId, v: VarId) -> Option<String> {
    let var = &d.defs[def].vars[v];
    let VarKind::Param { value } = &var.kind else {
        return None;
    };
    let mut t = var.ty;
    let mut len = 1usize;
    let mut any = false;
    while let Type::Unpacked { elem, range } = d.types.get(t) {
        len = len.checked_mul(range.len() as usize)?;
        t = *elem;
        any = true;
    }
    let i = d.types.bits_info(t)?;
    // elements wider than 128 bits are `[u64; K]` limbs (`CARC_NO_WIDE_PARAM_ARRAY=1`, generation
    // time, keeps them out for an A/B run)
    let wide_ok = i.width > 128
        && i.width <= max_wide()
        && std::env::var_os("CARC_NO_WIDE_PARAM_ARRAY").is_none();
    if !any || i.four_state || !((1..=128).contains(&i.width) || wide_ok) || len > 1 << 16 {
        return None;
    }
    fn flat(c: &Const, out: &mut Vec<String>, w: u32) -> Option<()> {
        match c {
            Const::Aggregate(items) => items.iter().try_for_each(|x| flat(x, out, w)),
            Const::Bits(b) if b.unknown.iter().all(|u| *u == 0) => {
                if w <= 128 {
                    out.push(lit(mask_u128(const_u128(&b.value), w), w));
                } else {
                    let n = kw(w) as usize;
                    let mut limbs: Vec<u64> = (0..n)
                        .map(|k| b.value.get(k).copied().unwrap_or(0))
                        .collect();
                    if !w.is_multiple_of(64)
                        && let Some(top) = limbs.last_mut()
                    {
                        *top &= (1u64 << (w % 64)) - 1;
                    }
                    let l: Vec<String> = limbs.iter().map(|x| format!("{x:#x}u64")).collect();
                    out.push(format!("[{}]", l.join(", ")));
                }
                Some(())
            }
            _ => None,
        }
    }
    let mut el = Vec::with_capacity(len);
    flat(value, &mut el, i.width)?;
    if el.len() != len {
        return None;
    }
    let et = if i.width > 128 {
        format!("[u64; {}]", kw(i.width))
    } else {
        ty(i.width).to_string()
    };
    Some(format!("const A: [{et}; {len}] = [{}];", el.join(", ")))
}

/// The `const` item (named `A`) of an unpacked array parameter of four-state elements (lane v9-xarrf), the elements in
/// storage order and in the two-plane layout of the elements of a two-plane array ([`qf_phys`]: a packed integer for
/// elements of at most [`MAX_QUAD`] bits, else `[u64; 2K]` limbs, the value limbs then the unknown limbs), unknown
/// and high-impedance bits included. Read only: the four-state body reads it like a local array (`CARC_NO_QPARAM_ARR=1`,
/// generation time, keeps such a parameter out of the static path as before). Returns the item and the logical
/// element width.
pub(crate) fn param_array_q(d: &Design, def: DefId, v: VarId) -> Option<(String, u32)> {
    let var = &d.defs[def].vars[v];
    let VarKind::Param { value } = &var.kind else {
        return None;
    };
    let mut t = var.ty;
    let mut len = 1usize;
    let mut any = false;
    while let Type::Unpacked { elem, range } = d.types.get(t) {
        len = len.checked_mul(range.len() as usize)?;
        t = *elem;
        any = true;
    }
    let i = d.types.bits_info(t)?;
    if !any
        || !i.four_state
        || !(1..=quad_max_arr()).contains(&i.width)
        || len > 1 << 12
        || std::env::var_os("CARC_NO_QPARAM_ARR").is_some()
    {
        return None;
    }
    let w = i.width;
    fn flat<'c>(c: &'c Const, out: &mut Vec<&'c carc_ir::ConstBits>) -> Option<()> {
        match c {
            Const::Aggregate(items) => items.iter().try_for_each(|x| flat(x, out)),
            Const::Bits(b) => {
                out.push(b);
                Some(())
            }
            _ => None,
        }
    }
    let mut bits = Vec::with_capacity(len);
    flat(value, &mut bits)?;
    if bits.len() != len || bits.iter().any(|b| b.width != w) {
        return None;
    }
    let k = kw(w) as usize;
    let top = |x: u64, j: usize| {
        if j + 1 == k && !w.is_multiple_of(64) {
            x & ((1u64 << (w % 64)) - 1)
        } else {
            x
        }
    };
    let el: Vec<String> = bits
        .iter()
        .map(|b| {
            let limb = |p: &[u64], j: usize| top(p.get(j).copied().unwrap_or(0), j);
            if w <= MAX_QUAD {
                let (v, u) = (limb(&b.value, 0) as u128, limb(&b.unknown, 0) as u128);
                lit(v | (u << w), 2 * w)
            } else {
                let l: Vec<String> = (0..k)
                    .map(|j| format!("{:#x}u64", limb(&b.value, j)))
                    .chain((0..k).map(|j| format!("{:#x}u64", limb(&b.unknown, j))))
                    .collect();
                format!("[{}]", l.join(", "))
            }
        })
        .collect();
    let et = if w <= MAX_QUAD {
        ty(2 * w).to_string()
    } else {
        format!("[u64; {}]", 2 * k)
    };
    Some((format!("const A: [{et}; {len}] = [{}];", el.join(", ")), w))
}

/// Value of a bit-typed parameter.
pub(crate) fn param_value(d: &Design, def: DefId, v: VarId) -> Option<u128> {
    let var = &d.defs[def].vars[v];
    let VarKind::Param {
        value: Const::Bits(b),
    } = &var.kind
    else {
        return None;
    };
    let i = d.types.bits_info(var.ty)?;
    if i.four_state || !(1..=128).contains(&i.width) || b.unknown.iter().any(|u| *u != 0) {
        return None;
    }
    Some(mask_u128(const_u128(&b.value), i.width))
}

pub(crate) fn const_u128(words: &[u64]) -> u128 {
    let lo = u128::from(words.first().copied().unwrap_or(0));
    let hi = u128::from(words.get(1).copied().unwrap_or(0));
    lo | (hi << 64)
}

pub(crate) fn mask_u128(v: u128, w: u32) -> u128 {
    if w >= 128 { v } else { v & ((1u128 << w) - 1) }
}

/// Rust unsigned type holding a `w`-bit value (at most 128 bits; a wide value has no integer
/// type: the marker makes a unit that reaches one by an unported path fail instead of miscompile).
pub(crate) fn ty(w: u32) -> &'static str {
    match w {
        0..=8 => "u8",
        9..=16 => "u16",
        17..=32 => "u32",
        33..=64 => "u64",
        65..=128 => "u128",
        _ => WIDE_MISUSE,
    }
}

/// Marker text of a wide value used where only integers are handled.
const WIDE_MISUSE: &str = "WIDE_MISUSE_TY";

/// Bits of the Rust type for `w`.
pub(crate) fn tbits(w: u32) -> u32 {
    match w {
        0..=8 => 8,
        9..=16 => 16,
        17..=32 => 32,
        33..=64 => 64,
        65..=128 => 128,
        _ => kw(w) * 64,
    }
}

/// Literal of `v` in the type for `w`.
pub(crate) fn lit(v: u128, w: u32) -> String {
    if w > 128 {
        format!("w_from::<{}>({v:#x}u128)", kw(w))
    } else {
        format!("{v:#x}{}", ty(w))
    }
}

/// Mask `e` (an expression of the type for `w`) to `w` bits when `w` is not the type's width.
pub(crate) fn masked(e: &str, w: u32) -> String {
    if w == tbits(w) {
        e.to_string()
    } else if w > 128 {
        format!("w_mask::<{}>({e}, {w})", kw(w))
    } else {
        format!("(({e}) & {})", lit(mask_u128(!0, w), w))
    }
}

/// Fit an expression of width `from` to width `to` (zero extension or truncation).
pub(crate) fn conv(e: &str, from: u32, to: u32) -> String {
    if from > 128 || to > 128 {
        let (kf, kt) = (kw(from), kw(to));
        return match (from > 128, to > 128) {
            (true, true) if kf == kt && from <= to => e.to_string(),
            (true, true) => format!("w_resize::<{kf}, {kt}>({e}, {to})"),
            (true, false) => masked(&format!("(w_lo(&{e}) as {})", ty(to)), to),
            _ => format!("w_from::<{kt}>(({e}) as u128)"),
        };
    }
    let (tf, tt) = (tbits(from), tbits(to));
    let c = if tf == tt {
        e.to_string()
    } else {
        format!("(({e}) as {})", ty(to))
    };
    if to < from { masked(&c, to) } else { c }
}

/// `e` of width `w` extended to width `m` (sign-extended when `signed`).
pub(crate) fn extend_to(e: &str, w: u32, m: u32, signed: bool) -> String {
    if w == m {
        e.to_string()
    } else if signed {
        masked(&format!("({} as {})", sx(e, w, m), ty(m)), m)
    } else {
        conv(e, w, m)
    }
}

/// `e` (width `w`, canonical) sign-extended into the signed domain of width `m`.
pub(crate) fn sx(e: &str, w: u32, m: u32) -> String {
    let (dom, db) = if m <= 64 { ("i64", 64) } else { ("i128", 128) };
    if w == db {
        format!("(({e}) as {dom})")
    } else {
        format!("(((({e}) as {dom}) << {}) >> {})", db - w, db - w)
    }
}

/// Where a place's storage is.
#[derive(Clone)]
enum Root {
    /// `<prefix>.v<var>` (shadow `<prefix>.n<var>`), of width `w`.
    Field(String, usize, DefId),
    /// A local of the body.
    Local(String),
    /// A parameter.
    Const(u128),
    /// An unpacked array variable `<prefix>.v<var>` (a `Vec`) and the linear position selected so
    /// far. While the location's type is still unpacked the whole (sub)array is meant; once it
    /// is an element type, `root_w` is the element width and the position is the element.
    Arr(String, usize, DefId, Off),
    /// An unpacked array parameter: the `const` item of its elements in storage order (named `A`)
    /// and the linear position selected so far, as for [`Root::Arr`]. Read only, no state.
    PArr(String, Off),
    /// A local unpacked array of the body (`let mut l<n>: [T; N]`, the elements in storage order)
    /// and the linear position selected so far, as for [`Root::Arr`]. Blocking writes only.
    LArr(String, Off),
    /// An element of a local unpacked array of four-state elements (lane v9-xarrf), four-state body only: the array
    /// `let mut l<n>: [T; N]` (`T` the two-plane element of [`qf_phys`]), the linear position of the element
    /// (`Off::Dyn`/`Never` as for [`Root::Arr`]: a position outside the array reads X and drops a write, LRM 7.4.6)
    /// and the logical element width. `root_w` is that width, `off`/`w` select bits of the element.
    QLElem(String, Off, u32),
    /// A four-state local wider than [`quad::QMAX`] bits of the four-state body, held as a `BitVec` (lane v9-xarrf:
    /// `let mut l<n>: BitVec`): the name, `root_w` its width, `off`/`w` the bits selected.
    WLocal(String),
    /// A `Q` expression of a kernel cell (four-state body, read only).
    Cell(String),
    /// A four-state local of a function or unit of the four-state body, held as a `Q` (`let mut l<n>: Q`).
    QL(String),
    /// A native two-plane variable `<prefix>.v<var>` (shadow `<prefix>.n<var>`): `root_w` is its
    /// logical width, the field packs the value plane in the low `root_w` bits and the unknown
    /// plane above them (see [`nat_width`]). Read as a `Q`, written whole as a `Q`.
    QF(String, usize, DefId),
    /// An associative array: the pointer expression of its `Value` cell, its shape and, once
    /// indexed, the key expression (`u64`, already of the key width).
    Assoc(String, AssocInfo, Option<String>),
}

/// How a body reaches the `Value` cell of an associative array.
#[derive(Clone, Default)]
pub(crate) enum AssocMode {
    /// Not at all (the array is not a native field).
    #[default]
    Off,
    /// A static unit or a function it calls: the pointer field `<prefix>.am<var>` that the static
    /// evaluation sets from the kernel cell on entry.
    Static,
}

/// A bit offset.
#[derive(Clone, PartialEq)]
pub(crate) enum Off {
    Const(i64),
    /// Statically out of range.
    Never,
    /// An expression of type `Option<i64>`.
    Dyn(String),
}

/// A store window `[off +: w]` of a `qw`-bit variable that is partly outside it (LRM 11.5.1: the bits inside are
/// written, the bits outside are ignored) is a run-time window for the clipping store; a constant window wholly
/// outside stays `Off::Const` (the stores drop it).
fn clip_off(off: &Off, w: u32, qw: u32) -> Off {
    match off {
        Off::Const(c)
            if (*c < 0 || (*c as u64) + u64::from(w) > u64::from(qw))
                && *c + i64::from(w) > 0
                && *c < i64::from(qw) =>
        {
            Off::Dyn(format!("Some({c}i64)"))
        }
        o => o.clone(),
    }
}

/// Name, parameters (variable, direction, width) and result width of a generated function.
struct EnsuredFn {
    name: String,
    params: Vec<(usize, ArgDir, u32)>,
    ret: Option<u32>,
    ctx: bool,
    /// Per parameter: is it a `Q` (a four-state parameter of the four-state body)?
    pq: Vec<bool>,
    /// Is the result a `Q`?
    ret_q: bool,
}

/// Does a function work on four-state values (a four-state result, parameter, local or value, or an output argument
/// of a call, whose place may be one)? Only such a function has a four-state variant.
fn fn_is_four_state(d: &Design, ret: carc_ir::TypeId, body: &Body) -> bool {
    let four = |t: carc_ir::TypeId| d.types.bits_info(t).is_some_and(|i| i.four_state);
    four(ret)
        || body.locals.iter().any(|l| four(l.ty))
        || body.values.iter().any(|v| {
            four(v.ty)
                || matches!(&v.op, Op::Call { args, .. } if args.iter().any(|a| matches!(a, Arg::Place(_))))
        })
}

/// Bit of the function number that tells the four-state variant of a function (`Q` parameters and locals) from
/// the two-state one in `FuncSink::done` and in its Rust name.
const QFN: usize = 1 << 20;

/// Bit of the function number of the speculative (fast) variant: four-state values are plain integers.
const XFN: usize = 1 << 21;

impl Off {
    fn add(self, o: Off) -> Off {
        match (self, o) {
            (Off::Never, _) | (_, Off::Never) => Off::Never,
            (Off::Const(a), Off::Const(b)) => Off::Const(a + b),
            (Off::Const(0), x) | (x, Off::Const(0)) => x,
            (Off::Dyn(a), Off::Const(b)) | (Off::Const(b), Off::Dyn(a)) => {
                Off::Dyn(format!("ops::addo({a}, Some({b}))"))
            }
            (Off::Dyn(a), Off::Dyn(b)) => Off::Dyn(format!("ops::addo({a}, {b})")),
        }
    }
}

/// The type of the current location while resolving.
#[derive(Clone, Copy)]
enum Pty {
    T(carc_ir::TypeId),
    Raw,
}

/// A part select that may lie partly outside its enclosing window (see `Fast::nested_clip`).
struct Clip {
    base: Loc,
    idx: Off,
    w: u32,
    w0: u32,
}

#[derive(Clone)]
struct Loc {
    root: Root,
    root_w: u32,
    off: Off,
    /// Width of the selected bits.
    w: u32,
    pty: Pty,
}

/// Units of at most this many ops are `#[inline]` (and, in `stat.rs`, fused into their cluster).
/// 120 instead of 40 (lane v8-el2, interleaved cycles, one core): EL2 dhry -5 %, C906 memcpy -5.6 %,
/// E902 cmark -1.5 %, instructions -3.3 / -0.9 / -0.1 %; 400 is worse on EL2 (+4 % cycles: code size).
const INLINE_OPS: usize = 120;

/// The functions generated for calls in static code, shared by every emitter of one plan:
/// (Definition, function) -> text, native variables read and written.
#[derive(Default)]
pub(crate) struct FuncSink {
    pub done: BTreeMap<(usize, usize), FuncOut>,
    /// DPI imports called from static code (each needs its `dpis<i>` wrapper, `dpi_stat.rs`).
    pub dpi: BTreeSet<usize>,
    /// Exports (indices into `Design::exports`) with a static function, for the entry points of
    /// `context` imports called from static code.
    pub exports: BTreeSet<usize>,
    active: BTreeSet<(usize, usize)>,
}

/// One generated function: its text and the native variables it reads and writes.
#[derive(Clone)]
pub(crate) struct FuncOut {
    pub text: String,
    /// Locals of a static function that live in the state between calls (LRM 13.3.1): the state
    /// field `sl<function>_<local>` and the width of each.
    pub persist: Vec<(String, u32)>,
    /// The function or one it calls keeps locals in the state (`persist`): it cannot be one of
    /// the state-free functions of event-driven callers (`pure_function`).
    pub stateful: bool,
    pub rd: Vec<(String, usize, DefId)>,
    pub wr: Vec<(String, usize, DefId, bool, bool)>,
    /// Why the fast variant of the function may create X (`xbirth`); every caller's fast body inherits it.
    pub xbirth: Option<String>,
}

pub(crate) type Funcs = Rc<RefCell<FuncSink>>;

/// Offset of the key of a package function in `FuncSink::done` (above any Definition index).
pub(crate) const PKG_KEY: usize = 1 << 24;

/// Parameters of a function being generated: (local index, direction, width) and the width of the
/// returned value.
struct FuncSig {
    params: Vec<(usize, ArgDir, u32)>,
    ret: Option<u32>,
    /// The result is a `Q`.
    ret_q: bool,
}

/// What kind of function a body becomes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FMode {
    /// A user function or task called from static code (see [`FuncSink`]).
    Func,
    /// A unit of a process: runs one iteration, returns nothing.
    Unit,
    /// A variable initialiser: returns its value.
    Value,
    /// A dynamic process: a coroutine over a frame, suspending at delays and event controls.
    Proc,
}

/// Configuration of a dynamic process body.
#[derive(Clone)]
pub(crate) struct ProcCfg {
    /// Process index (frame `w.f<pid>`, function `p<pid>`).
    pub pid: usize,
    /// Ticks per time unit of the Definition.
    pub tf: u64,
    /// Time unit exponent (`%t`).
    pub unit: i32,
    /// `%m` scope.
    pub scope: String,
    /// Variables the static partition reads: a store sets `k.static_dirty`.
    pub dirty: std::rc::Rc<BTreeSet<usize>>,
    /// Statements run when an iteration completes (after the frame reset).
    pub completion: String,
    /// The first part of the process runs as a static unit (a split unit, `stat.rs`): the thread
    /// starts at the block the kernel hands it (`Kernel::take_cont`), with the constants the
    /// static part had in scope.
    pub split: bool,
}

/// A static unit whose body suspends: it runs up to the first suspension and leaves the rest to
/// the process's event-driven function (the continuation).
#[derive(Clone)]
pub(crate) struct SplitCfg {
    /// Ordinal of the unit among the split units (`s.sp<n>`, `s.busy<n>`, ...).
    pub n: usize,
    /// Ticks per time unit of the Definition.
    pub tf: u64,
}

/// A value that is bits `[off +: w]` of `base`, a wide SSA local that stays as it is: a select of
/// a select of a select (`in[x][y][z]` of a 1 600-bit Keccak state) is one select of the base
/// (`CARC_NO_SEL_FUSE=1` at generation time keeps the chain).
#[derive(Clone)]
pub(super) struct SelInfo {
    pub base: String,
    pub rw: u32,
    /// `Option<i64>` expression of the position in `base`.
    pub off: String,
    pub w: u32,
    /// Boolean expression: every select of the chain was inside its source (otherwise the chain
    /// is evaluated as written).
    pub guard: String,
    /// The value as an expression of `base` alone.
    pub unf: String,
}

pub(crate) struct Fast<'a> {
    d: &'a Design,
    def: DefId,
    kids: &'a ChildMap,
    body: &'a Body,
    /// The tests of dominated operands waiting for the first store of the body (`flush_lazy`).
    lazy_pending: Vec<String>,
    /// Rust path of the instance state (`s`).
    st: String,
    pub out: String,
    consts: HashMap<ValueId, (u128, u32)>,
    /// Constants that only label a switch emitted as a `match`: no local, no statement.
    skip_k: std::collections::HashSet<ValueId>,
    /// Whole reads of a wide two-plane field the four-state body never materialises as a `BitVec`
    /// (every use selects a constant part or copies the field): the field expression and width.
    lazy_wq: std::collections::HashMap<ValueId, (String, u32)>,
    /// Constants with X or Z bits that only a `?:` arm uses (the fast body guards the select).
    xarm: std::collections::HashSet<ValueId>,
    /// Constants with X or Z bits that the fast body of a unit that can leave (`bail`) leaves for the four-state body at every
    /// use (lane v9-xconst): the operations that use one and have not been emitted yet (each emits the leave first).
    xk: std::collections::HashSet<ValueId>,
    xk_users: std::collections::HashSet<ValueId>,
    xk_pending: std::collections::HashSet<ValueId>,
    /// The range of the thread's recorded reads (`XREADS`) each value's emission pushed (lane v9-dom).
    xr_of: std::collections::HashMap<ValueId, (usize, usize)>,
    /// The users and the block of each value (lane v9-dom), computed on first use.
    dom_maps: Option<DomMaps>,
    multi: bool,
    /// The body is a clock generator (`always #d c <= !c;`, [`Fast::clock_gen`]): its queued whole-variable write is a
    /// typed queue entry (`CARC_NO_NBAQ_T=1` keeps the boxed closure).
    tick_gen: bool,
    /// Structured control flow of a unit (labelled blocks, `loop`s): the layout of its blocks.
    lbl: Option<layout::Layout>,
    /// Position (in `lbl`) of the block being emitted.
    cur_pos: usize,
    /// Values read in place (`plan_alias`).
    alias: HashMap<ValueId, String>,
    /// Values that are a select of a stable wide base (`SelInfo`), for fusing a chain of selects.
    selinfo: HashMap<ValueId, SelInfo>,
    /// The variables a plain body writes (set by `plan_alias`): a whole wide element of any other
    /// array, at a position that is a constant when the read is emitted, is read in place.
    alias_written: Option<std::collections::HashSet<(String, usize)>>,
    /// Whole unpacked arrays read by the body and not written in it: value -> (prefix, variable,
    /// owner). A write of such a value copies the array (`emit_agg`).
    aggs: HashMap<ValueId, AggLoc>,
    /// Constant aggregates (`'{default: 0}`): value -> the literal of every element in storage order.
    aggc: HashMap<ValueId, Vec<String>>,
    /// The same constants as two-plane storage values (value plane, zero unknown plane), for an array
    /// of four-state elements, whose physical element type is wider than the logical one.
    aggq: HashMap<ValueId, Vec<String>>,
    /// Variables (prefix, variable) the body writes, any part of them (`plan_written`).
    written: Option<std::collections::HashSet<(String, usize)>>,
    /// The body-local variables some operation writes or passes (see `local_written`).
    locals_written: Option<std::collections::HashSet<carc_ir::LocalId>>,
    /// Guarded scans of the unit (`scan.rs`) and the block being emitted.
    scans: Vec<scan::ScanPlan>,
    cur_blk: usize,
    /// Ranges of the counters of constant-bound loops of the body (`loopr.rs`), computed at the first select.
    loopr: std::cell::OnceCell<crate::loopr::LoopRanges>,
    /// Facts that hold in every path to a block (`guard.rs`), and whether the blocks are being emitted.
    gfacts: HashMap<usize, Vec<crate::guard::Atom>>,
    in_blk: bool,
    /// Native variables read: (instance path prefix, variable, owner Definition).
    pub rd: Vec<(String, usize, DefId)>,
    /// The facts at the block of each read of `rd` (empty: unguarded), in the same order.
    pub rd_facts: Vec<Vec<crate::guard::Atom>>,
    /// Native variables written: (prefix, variable, owner, non-blocking).
    pub wr: Vec<(String, usize, DefId, bool, bool)>,
    proc: Option<ProcCfg>,
    /// This unit is split at its suspensions.
    split: Option<SplitCfg>,
    /// Delayed non-blocking writes (`q <= #d v`) are queued to the kernel through `s.dq` (ticks
    /// per time unit); `dly_vars` are the variables so written (`plan_dly`).
    dly: Option<u64>,
    dly_vars: Option<std::collections::HashSet<(String, usize)>>,
    dly_bad: std::collections::HashSet<(String, usize)>,
    spill: String,
    /// Four-state constants (case-item wildcards): value plane, unknown plane, width.
    wild: HashMap<ValueId, (u128, u128, u32)>,
    /// Four-state-typed values known to hold no X/Z (constants without unknown bits and
    /// conversions of known values): they are read as plain two-state integers.
    k4: std::collections::HashSet<ValueId>,
    /// A unique/priority case with no match may record a warning (a clocked unit or a process).
    warn_ok: bool,
    /// Owner of this unit's pending `unique` reports (`flush_warn`).
    warn_id: u32,
    /// Non-blocking targets stored straight into a local and written back when the unit returns
    /// (instance prefix, variable, width): no shadow field, no commit pass. Valid only when no
    /// other clocked unit reads the variable in the same evaluation (decided by the caller).
    direct: Vec<(String, usize, u32)>,
    /// Two-plane targets of non-blocking stores that may be stored in place (lane v8-xfloor): candidates chosen by the
    /// caller (the same rule as `direct`), and the ones this unit never reads (`plan_dq`), whose stores are blocking
    /// stores of the planes: no shadow `nv`/`nx`, no copy-in, no commit.
    direct_q: Vec<(String, usize)>,
    qin: std::collections::HashSet<(String, usize)>,
    /// Two-plane direct candidates the unit reads (lane v9-xarm): stored in place like `qin` (no round-level shadow, no commit pass), but the
    /// unit works on the shadow fields as private temporaries: it copies the live planes in at its entry and commits them at every return,
    /// so every read in the unit sees the old value. `CARC_NO_DQ_LOCAL=1` (generation time) keeps the round-level shadow.
    qloc: std::collections::BTreeSet<(String, usize)>,
    /// Direct targets of a straight-line unit written once, whole and unconditionally: the value
    /// is stored into the field right after the last operation that reads the variable, so no
    /// local (and no register pressure from hundreds of pending values) is needed.
    sunk: std::collections::HashSet<(String, usize)>,
    /// Direct targets of a branching unit that the unit never reads: the store goes straight to
    /// the field (no `nbs_` local, no copy-in at the start and no copy-out at the end, which made
    /// 1 000 live locals per call of a wide register file). `CARC_NO_INPLACE_NBA=1` keeps the locals.
    inplace: std::collections::HashSet<(String, usize)>,
    /// Operation index -> sunk targets stored after that operation.
    sink_at: HashMap<usize, Vec<(String, usize)>>,
    /// Top variables a dynamic process reads from their canonical source path (see the plan).
    lazy: HashMap<usize, String>,
    /// Copy forwarding (`carc_schedule::fwd`): a static unit reads top variable `.0` from `.1`.
    fwd: HashMap<usize, usize>,
    /// Selection forwarding (`carc_schedule::fwd`, lane v9-winl): variables whose bits are bits of other variables.
    selfwd: Rc<HashMap<usize, Vec<carc_schedule::fwd::SelSeg>>>,
    /// A static (clocked) unit may print and finish: ticks per time unit, time unit exponent and
    /// the `%m` scope (`None` below the top: `%m` is refused). Such a unit takes `c: &mut Context`.
    sys: Option<(u64, i32, Option<String>)>,
    /// Where the functions called by this body are generated (`None`: calls are refused).
    funcs: Option<Funcs>,
    /// String constants by value (file names of `$readmem`).
    strs: HashMap<ValueId, String>,
    /// This body is a called function: it may not write non-blockingly.
    fsig: Option<FuncSig>,
    /// The package whose function this emitter generates (its calls name that package's functions).
    pkg: Option<carc_ir::PkgId>,
    /// Four-state values are `Q`s (a process that the plain typed emission refused).
    quad: bool,
    /// Non-native variables of the emitted instance a quad body may read.
    cells: std::rc::Rc<HashMap<usize, CellInfo>>,
    /// Functions generated for event-driven callers (`pure_function`): they name no state, so
    /// every one is generic over it.
    pure_state: bool,
    /// How associative arrays are reached.
    assoc: AssocMode,
    /// Locals of the function being generated that keep their value between calls: they are loaded
    /// from the state fields `s.sl<function>_<local>` on entry and stored back at every return.
    persist: Vec<usize>,
    /// Name of the function being generated.
    fname: String,
    /// Set when a called function keeps locals in the state (`FuncOut::stateful`); shared with
    /// the caller that generates this function.
    stateful: Rc<std::cell::Cell<bool>>,
    /// Does no read of a four-state local of the body see its initial X (`defn.rs`)? Computed on first use.
    ldef: std::cell::Cell<Option<bool>>,
    /// The fast body of a unit that its four-state body can redo from the start (`unit_redoable`): the name
    /// of that body. An operation that would create X leaves for it when its run time condition fails.
    bail: Option<String>,
    /// Reads of a wide two-plane place whose only use is a select taken right after in the same block (no store
    /// between): the select reads the limbs it needs (`qsel_wide`) and the whole value is never built. Value ->
    /// its place.
    wsel: HashMap<ValueId, Place>,
    /// Reads of a whole split wide four-state variable that only selects of the same block use, with no store
    /// between (`plan_qsel`): value -> (receiver, variable, width). The select reads the limbs it covers from the
    /// planes in place and the whole variable is never copied (lane v8-xslow).
    qsel: HashMap<ValueId, (String, usize, DefId, u32)>,
    /// The selects of such a read that only selects of the same block use in turn: value -> (receiver, variable,
    /// width of the variable, width of the select). They are held as an offset (`qsel1`, filled when emitted) and
    /// read as one nested select.
    qsel_mid: std::collections::HashSet<ValueId>,
    qsel1: HashMap<ValueId, (String, usize, u32, u32, Off)>,
    /// Reads of one element of a wide two-plane array (`ram[waddr]`, 129..=QMAX bits) that only selects of the same block
    /// use, with no store between (`plan_qsel`, lane v9-vx3): value -> its place. The select reads the limbs it covers
    /// from the element in place (`qsel`), so the whole element (up to 128 bytes of both planes) is never copied.
    qasel: HashMap<ValueId, Place>,
}

use carc_analyze::footprint::static_locals_fresh_in;

/// Is the value a constant vector wider than any native type (a string literal)?
fn is_wide_const(d: &Design, vd: &ValueDef) -> bool {
    matches!(vd.op, Op::Const(Const::Bits(_)))
        && d.types.bits_info(vd.ty).is_some_and(|i| i.width > 128)
}

/// Can the four-state body of a unit redo the unit from its start after the fast body ran part of it
/// (`Fast::bail`)? A combinational unit whose operations are blocking stores into module variables and
/// values, no call or system task, and no variable that it both stores to and reads unless the unit
/// stores it as a whole before anything reads it: a second run then sees the same inputs and writes the
/// same values over the first run's.
///
/// A clocked unit (`clocked`, lane v9-xconst) may also hold non-blocking stores without a delay: they go to a shadow (or a queue
/// that keeps the order of the stores) that the commit pass applies, no read of the run sees them, and the second run stores the
/// same values in the same order over the first run's.
pub(crate) fn unit_redo_why(d: &Design, def: DefId, body: &Body, clocked: bool) -> Option<String> {
    if std::env::var_os("CARC_NO_XBAIL").is_some() || body.may_suspend() {
        return Some("suspends".into());
    }
    // (opt in, `CARC_XCLOCKED_BAIL=1`: a clocked unit that can leave measured neutral on BlackParrot, Servant, E902, EL2 and EH1)
    // NOTE (integrator, merge with v9-xarm): the shadow argument above predates `Fast::qloc` (CARC_NO_DQ_LOCAL), which stores a
    // self-read non-blocking target in place; re-check soundness against it before turning this on.
    let clocked = clocked && std::env::var_os("CARC_XCLOCKED_BAIL").is_some();
    let mut written: BTreeSet<usize> = BTreeSet::new();
    let mut read: BTreeSet<usize> = BTreeSet::new();
    for vd in body.values.iter() {
        match &vd.op {
            Op::Write {
                place,
                kind: WriteKind::Blocking | WriteKind::NonBlocking { delay: None },
                ..
            } if clocked
                || matches!(
                    &vd.op,
                    Op::Write {
                        kind: WriteKind::Blocking,
                        ..
                    }
                ) =>
            {
                match place.root() {
                    Some(Place::Var(x)) => {
                        written.insert(x.index());
                    }
                    // a body local is not state: a second run starts it afresh
                    Some(Place::Local(_)) => {}
                    _ => return Some("writes a place that is not a variable or a local".into()),
                }
            }
            Op::Write { .. }
            | Op::Call { .. }
            | Op::DpiCall { .. }
            | Op::Dpi(..)
            | Op::Trigger(_)
            | Op::NbTrigger(_)
            | Op::Triggered(_)
            | Op::Agg { .. }
            | Op::Disable(_) => return Some(format!("op {:?}", vd.op).chars().take(60).collect()),
            // (a system function with no side effect and no context)
            Op::SysCall(f, _) if is_pure_sys(f) => {}
            Op::SysCall(..) => return Some(format!("op {:?}", vd.op).chars().take(60).collect()),
            Op::Read(p) => match p.root() {
                Some(Place::Var(x)) => {
                    read.insert(x.index());
                }
                Some(Place::Local(_)) => {}
                _ => return Some("reads a place that is not a variable or a local".into()),
            },
            _ => {}
        }
    }
    let _ = (&written, &read);
    // a variable the unit both stores to and reads must be stored (in the bits read) before it is read
    defn::vars_stored_before_read(d, def, body)
        .map(|v| format!("may read `{v}` before it stores it"))
}

/// Does the body call a system task or function?
pub(crate) fn has_sys(body: &Body) -> bool {
    body.values.iter().any(|v| matches!(v.op, Op::SysCall(..)))
}

/// Does `body` hold system functions only of the pure two-state kind (`$countones`, `$onehot`,
/// `$onehot0`, `$isunknown`: the emitter needs no context for them) and no call? Such a unit runs
/// statically outside the clocked groups too. `CARC_NO_PURE_SYS=1` restores the refusal.
pub(crate) fn only_pure_sys(body: &Body) -> bool {
    if std::env::var_os("CARC_NO_PURE_SYS").is_some() {
        return false;
    }
    body.values.iter().all(|v| match &v.op {
        Op::SysCall(f, _) => is_pure_sys(f),
        Op::Call { .. } | Op::DpiCall { .. } => false,
        _ => true,
    })
}

fn is_pure_sys(f: &carc_ir::SysFn) -> bool {
    use carc_ir::SysFn;
    matches!(
        f,
        SysFn::CountOnes | SysFn::OneHot | SysFn::OneHot0 | SysFn::IsUnknown
    )
}

/// Are all system tasks reachable from `body` draws of the random generator (which depend on no
/// Definition's time scale or scope)?
pub(crate) fn only_random(
    d: &Design,
    def: DefId,
    pkg: Option<carc_ir::PkgId>,
    body: &Body,
) -> bool {
    fn go(d: &Design, def: DefId, pkg: Option<carc_ir::PkgId>, body: &Body, depth: u32) -> bool {
        if depth > 16 {
            return false;
        }
        body.values.iter().all(|v| match &v.op {
            Op::SysCall(f, _) => matches!(
                f,
                carc_ir::SysFn::Random | carc_ir::SysFn::Urandom | carc_ir::SysFn::UrandomRange
            ),
            Op::Call { callee, .. } => {
                let (p, f) = match (callee, pkg) {
                    (Callee::Func(f), None) => (None, f),
                    (Callee::Func(f), Some(p)) => (Some(p), f),
                    (Callee::Pkg(p, f), _) => (Some(*p), f),
                    _ => return true,
                };
                let (func, bodies) = match p {
                    None => (&d.defs[def].funcs[*f], &d.defs[def].bodies),
                    Some(p) => (&d.packages[p].funcs[*f], &d.packages[p].bodies),
                };
                go(d, def, p, &bodies[func.body], depth + 1)
            }
            _ => true,
        })
    }
    go(d, def, pkg, body, 0)
}

/// Does running `body` need the simulation context (`c`): a system task of its own, or a call of
/// a function (of the Definition `def`, or of package `pkg` when the body is a package function)
/// that needs it. Static functions take the context as an extra argument exactly then.
pub(crate) fn needs_ctx(d: &Design, def: DefId, pkg: Option<carc_ir::PkgId>, body: &Body) -> bool {
    fn go(d: &Design, def: DefId, pkg: Option<carc_ir::PkgId>, body: &Body, depth: u32) -> bool {
        if has_sys(body) {
            return true;
        }
        if depth > 16 {
            // deeper than any real call chain (a recursive function is refused anyway)
            return true;
        }
        body.values.iter().any(|v| {
            let Op::Call { callee, .. } = &v.op else {
                return false;
            };
            let (p, f) = match (callee, pkg) {
                (Callee::Func(f), None) => (None, f),
                (Callee::Func(f), Some(p)) => (Some(p), f),
                (Callee::Pkg(p, f), _) => (Some(*p), f),
                _ => return false,
            };
            let (func, bodies) = match p {
                None => (&d.defs[def].funcs[*f], &d.defs[def].bodies),
                Some(p) => (&d.packages[p].funcs[*f], &d.packages[p].bodies),
            };
            go(d, def, p, &bodies[func.body], depth + 1)
        })
    }
    go(d, def, pkg, body, 0)
}

thread_local! {
    static LEGACY_RNG: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    static RNG_KEYS: std::cell::RefCell<std::collections::HashMap<(usize, usize), u64>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// The RNG keys of the design's processes (`Design::proc_rng_keys`), for the spawn code.
pub(crate) fn set_rng_keys(d: &Design) {
    RNG_KEYS.with(|k| *k.borrow_mut() = d.proc_rng_keys());
}

/// The RNG key of process `n` of instance `inst`.
pub(crate) fn rng_key_for(inst: usize, n: usize) -> u64 {
    RNG_KEYS.with(|k| {
        k.borrow()
            .get(&(inst, n))
            .copied()
            .unwrap_or(((inst as u64) << 32) | n as u64)
    })
}

/// `--legacy-random-stream`: draws come from one global stream, so a static unit may draw.
pub(crate) fn set_legacy_rng(on: bool) {
    LEGACY_RNG.with(|c| c.set(on));
}

/// Does `body`, or a function it calls, draw random numbers or touch a process's RNG? Under the
/// per-process RNGs of IEEE 1800-2023 18.14 such a unit runs as a process of the event kernel
/// (which knows which process draws), not as a static unit shared by every instance.
pub(crate) fn draws_rng(d: &Design, def: DefId, pkg: Option<carc_ir::PkgId>, body: &Body) -> bool {
    if LEGACY_RNG.with(std::cell::Cell::get) {
        return false;
    }
    fn go(d: &Design, def: DefId, pkg: Option<carc_ir::PkgId>, body: &Body, depth: u32) -> bool {
        use carc_ir::SysFn;
        if body.values.iter().any(|v| {
            matches!(
                &v.op,
                Op::SysCall(
                    SysFn::Random
                        | SysFn::Urandom
                        | SysFn::UrandomRange
                        | SysFn::RngEnsure
                        | SysFn::ProcRandstate
                        | SysFn::ProcSetRandstate
                        | SysFn::ProcSrandom
                        | SysFn::RandSolve { .. },
                    _
                )
            )
        }) {
            return true;
        }
        if depth > 16 {
            return true;
        }
        body.values.iter().any(|v| {
            let Op::Call { callee, .. } = &v.op else {
                return false;
            };
            let (p, f) = match (callee, pkg) {
                (Callee::Func(f), None) => (None, f),
                (Callee::Func(f), Some(p)) => (Some(p), f),
                (Callee::Pkg(p, f), _) => (Some(*p), f),
                _ => return false,
            };
            let (func, bodies) = match p {
                None => (&d.defs[def].funcs[*f], &d.defs[def].bodies),
                Some(p) => (&d.packages[p].funcs[*f], &d.packages[p].bodies),
            };
            go(d, def, p, &bodies[func.body], depth + 1)
        })
    }
    go(d, def, pkg, body, 0)
}

fn dname(pre: &str, v: usize) -> String {
    format!("nb{}_{v}", pre.replace('.', "_"))
}

fn w_of(d: &Design, t: carc_ir::TypeId) -> Res<(u32, bool)> {
    match d.types.bits_info(t) {
        Some(i) if (!i.four_state || xfast()) && (1..=128).contains(&i.width) => {
            Ok((i.width, i.signed))
        }
        Some(i) if i.four_state => unsup(format!(
            "four-state value in the static path ({} bits)",
            i.width
        )),
        Some(i) => unsup(format!("value of width {} in the static path", i.width)),
        None => unsup(format!(
            "non-bit value in the static path ({})",
            non_bit_kind(d, t)
        )),
    }
}

/// A short name for a type that is not a bit vector (the census of `CARC_NATIVE_LOG`).
fn non_bit_kind(d: &Design, t: carc_ir::TypeId) -> String {
    match d.types.get(t) {
        Type::Real(_) => "real".into(),
        Type::String => "string".into(),
        Type::Struct { .. } => "unpacked struct".into(),
        Type::Union { .. } => "unpacked union".into(),
        Type::Unpacked { .. } => {
            let (mut leaf, mut dims) = (t, 0);
            while let Type::Unpacked { elem, .. } = d.types.get(leaf) {
                leaf = *elem;
                dims += 1;
            }
            match d.types.bits_info(leaf) {
                Some(i) => format!(
                    "{dims}-dimensional unpacked array of {}-bit {} elements",
                    i.width,
                    if i.four_state {
                        "four-state"
                    } else {
                        "two-state"
                    }
                ),
                None => format!(
                    "{dims}-dimensional unpacked array of {}",
                    non_bit_kind(d, leaf)
                ),
            }
        }
        Type::Dynamic { .. } => "dynamic array".into(),
        Type::Queue { .. } => "queue".into(),
        Type::Assoc { .. } => "associative array".into(),
        Type::Class(_) => "class handle".into(),
        Type::Chandle | Type::Event => "chandle or event".into(),
        other => format!(
            "other: {}",
            format!("{other:?}").chars().take(40).collect::<String>()
        ),
    }
}

/// As [`w_of`], also admitting a two-state vector wider than 128 bits (a `[u64; K]` local,
/// parameter or result of a function).
fn wl_of(d: &Design, t: carc_ir::TypeId) -> Res<(u32, bool)> {
    match d.types.bits_info(t) {
        // `CARC_NO_WIDE_FUNC=1` (generation time) restores the 128-bit limit for an A/B run
        Some(i)
            if (!i.four_state || (xfast() && i.width <= 128))
                && (1..=max_wide()).contains(&i.width)
                && (i.width <= 128 || std::env::var_os("CARC_NO_WIDE_FUNC").is_none()) =>
        {
            Ok((i.width, i.signed))
        }
        _ => w_of(d, t),
    }
}

impl<'a> Fast<'a> {
    /// See [`qpend_in`].
    pub(crate) fn qpend(&self, pre: &str, v: usize) -> String {
        let top = self
            .d
            .tops
            .first()
            .is_some_and(|t| self.d.insts[*t].def == self.def);
        qpend_in(top, pre, v)
    }

    pub fn new(
        d: &'a Design,
        def: DefId,
        kids: &'a ChildMap,
        body: &'a Body,
        st: impl Into<String>,
    ) -> Self {
        Fast {
            lazy_pending: Vec::new(),
            d,
            def,
            kids,
            body,
            st: st.into(),
            out: String::new(),
            consts: HashMap::new(),
            skip_k: std::collections::HashSet::new(),
            lazy_wq: std::collections::HashMap::new(),
            xarm: std::collections::HashSet::new(),
            xk: std::collections::HashSet::new(),
            xk_users: std::collections::HashSet::new(),
            xk_pending: std::collections::HashSet::new(),
            xr_of: std::collections::HashMap::new(),
            dom_maps: None,
            multi: body.blocks.len() > 1,
            tick_gen: false,
            lbl: None,
            cur_pos: 0,
            alias: HashMap::new(),
            selinfo: HashMap::new(),
            alias_written: None,
            scans: Vec::new(),
            aggs: HashMap::new(),
            aggc: HashMap::new(),
            aggq: HashMap::new(),
            written: None,
            locals_written: None,
            cur_blk: 0,
            loopr: std::cell::OnceCell::new(),
            gfacts: HashMap::new(),
            in_blk: false,
            rd: Vec::new(),
            rd_facts: Vec::new(),
            wr: Vec::new(),
            proc: None,
            split: None,
            dly: None,
            dly_vars: None,
            dly_bad: Default::default(),
            spill: String::new(),
            wild: HashMap::new(),
            k4: std::collections::HashSet::new(),
            warn_ok: false,
            warn_id: 0,
            direct: Vec::new(),
            direct_q: Vec::new(),
            qin: std::collections::HashSet::new(),
            qloc: Default::default(),
            sunk: std::collections::HashSet::new(),
            inplace: std::collections::HashSet::new(),
            sink_at: HashMap::new(),
            lazy: HashMap::new(),
            fwd: HashMap::new(),
            selfwd: Rc::default(),
            sys: None,
            funcs: None,
            strs: HashMap::new(),
            fsig: None,
            pkg: None,
            quad: false,
            cells: Default::default(),
            pure_state: false,
            assoc: AssocMode::Off,
            persist: Vec::new(),
            fname: String::new(),
            stateful: Default::default(),
            ldef: std::cell::Cell::new(None),
            bail: None,
            wsel: HashMap::new(),
            qsel: HashMap::new(),
            qsel_mid: std::collections::HashSet::new(),
            qsel1: HashMap::new(),
            qasel: HashMap::new(),
        }
    }

    /// The fast body may leave for the four-state body `slow` (a function of the state alone) when an
    /// operation would create X: only for a unit it can redo (`unit_redoable`).
    pub fn with_bail(mut self, slow: String) -> Self {
        self.bail = Some(slow);
        self
    }

    /// The fast body meets an operation that creates X unless the Rust `bool` expression `ok` holds. A body
    /// with a `bail` leaves for the four-state body when it does not; any other has no fast body.
    fn xguard(&mut self, ok: Option<String>, why: impl FnOnce() -> String) {
        if !xfast() {
            return;
        }
        match (&self.bail, ok) {
            (Some(slow), Some(ok)) => {
                let _ = writeln!(self.out, "if !({ok}) {{ {slow}(s); return; }}");
            }
            _ => xbirth(why),
        }
    }

    /// Reach associative arrays through the pointer fields of the static state.
    pub fn with_assoc(mut self, m: AssocMode) -> Self {
        self.assoc = m;
        self
    }

    /// Hold four-state values as `Q`s; `cells` are the kernel cells the body may read.
    pub fn with_quad(mut self, cells: std::rc::Rc<HashMap<usize, CellInfo>>) -> Self {
        self.quad = true;
        self.cells = cells;
        self
    }

    /// Let the body call user functions; they are generated into `f`.
    pub fn with_funcs(mut self, f: Funcs) -> Self {
        self.funcs = Some(f);
        self
    }

    /// Static units read these top variables (copy targets) from their sources.
    pub fn with_fwd(mut self, f: HashMap<usize, usize>) -> Self {
        self.fwd = f;
        self
    }

    /// Static units read the bits of these top variables (selects, extensions, concatenations) from their sources.
    pub fn with_selfwd(mut self, f: Rc<HashMap<usize, Vec<carc_schedule::fwd::SelSeg>>>) -> Self {
        self.selfwd = f;
        self
    }

    /// Reads of these top variables by a dynamic process use the given source path instead.
    pub fn with_lazy(mut self, l: HashMap<usize, String>) -> Self {
        self.lazy = l;
        self
    }

    /// Decide which direct targets of the straight-line operation list `ops` can be stored in
    /// place (see `sunk`). Reads of other variables are unaffected; a variable that is read after
    /// its write, written twice or partially keeps its local.
    fn plan_sink(&mut self, ops: &[ValueId]) {
        // A callee may read a variable after the sunk store: no sinking around calls.
        if self.direct.is_empty()
            || ops.iter().any(|v| {
                matches!(
                    self.body.values[*v].op,
                    Op::Call { .. } | Op::DpiCall { .. }
                )
            })
        {
            return;
        }
        let mut write_at: HashMap<(String, usize), Option<usize>> = HashMap::new();
        let mut last_read: HashMap<(String, usize), usize> = HashMap::new();
        for (j, v) in ops.iter().enumerate() {
            match &self.body.values[*v].op {
                Op::Read(p) => {
                    if let Ok(l) = self.resolve(p)
                        && let Root::Field(pre, x, _) = l.root
                    {
                        last_read.insert((pre, x), j);
                    }
                }
                Op::Write { place, kind, .. } => {
                    let Ok(l) = self.resolve(place) else { continue };
                    let Root::Field(pre, x, _) = l.root else {
                        continue;
                    };
                    let whole = matches!(l.off, Off::Const(0)) && l.w == l.root_w;
                    let nba = matches!(kind, WriteKind::NonBlocking { delay: None });
                    let e = write_at.entry((pre, x)).or_insert(None);
                    // a second write, or a partial / blocking one, disqualifies
                    *e = if e.is_none() && whole && nba {
                        Some(j)
                    } else {
                        Some(usize::MAX)
                    };
                }
                _ => {}
            }
        }
        for (pre, x, _) in self.direct.clone() {
            let key = (pre.clone(), x);
            if let Some(Some(w)) = write_at.get(&key)
                && *w != usize::MAX
            {
                let at = last_read.get(&key).copied().map_or(*w, |r| r.max(*w));
                self.sunk.insert(key.clone());
                self.sink_at.entry(at).or_default().push(key);
            }
        }
    }

    /// Which direct targets of a branching unit are never read by it (see `inplace`). Any operation
    /// that could read a variable by a route this scan does not see (a call, an aggregate
    /// operation, an event) keeps every local.
    fn plan_inplace(&mut self) {
        if self.direct.is_empty() || std::env::var_os("CARC_NO_INPLACE_NBA").is_some() {
            return;
        }
        let mut read: std::collections::HashSet<(String, usize)> = std::collections::HashSet::new();
        for (_, vd) in self.body.values.iter_enumerated() {
            match &vd.op {
                Op::Read(p) => match self.resolve(p) {
                    Ok(l) => {
                        if let Root::Field(pre, v, _) = l.root {
                            read.insert((pre, v));
                        }
                    }
                    Err(_) => return,
                },
                Op::Write { .. }
                | Op::Const(_)
                | Op::Un(..)
                | Op::Bin(..)
                | Op::Inside(..)
                | Op::Concat(_)
                | Op::Replicate(..)
                | Op::Extract { .. }
                | Op::ZExt(_)
                | Op::SExt(_)
                | Op::Trunc(_)
                | Op::Cast(_)
                | Op::Mux(..) => {}
                Op::SysCall(_, args) if args.iter().all(|a| matches!(a, carc_ir::Arg::Val(_))) => {}
                _ => return,
            }
        }
        for (pre, v, _) in self.direct.clone() {
            if !read.contains(&(pre.clone(), v)) {
                self.inplace.insert((pre, v));
            }
        }
    }

    /// Two-plane non-blocking targets stored in place when the unit never reads them (see `direct_q`).
    pub fn with_direct_q(mut self, d: Vec<(String, usize)>) -> Self {
        self.direct_q = d;
        self
    }

    /// Which two-plane direct candidates this unit may store in place: the ones it never reads (any operation that
    /// could read one by a route this scan does not see keeps every shadow), and writes only by whole-statement
    /// non-blocking assignments (no delay, no lvalue concatenation).
    fn plan_dq(&mut self, entry: BlockId) {
        if self.direct_q.is_empty()
            || std::env::var_os("CARC_NO_DQ").is_some()
            || self.proc.is_some()
        {
            return;
        }
        let mut ok: std::collections::HashSet<(String, usize)> =
            self.direct_q.iter().cloned().collect();
        // removals that no copy of the old value repairs (a delayed or partial-lvalue write)
        let mut hard: std::collections::HashSet<(String, usize)> = Default::default();
        let key = |me: &mut Self, p: &Place| -> Option<(String, usize)> {
            match me.resolve(p) {
                Ok(Loc {
                    root: Root::QF(pre, v, _) | Root::Field(pre, v, _),
                    ..
                }) => Some((pre, v)),
                _ => None,
            }
        };
        // A straight-line unit (one block, no branch) emits its operations in order: a target all of whose reads come
        // before its first store is read before the in-place store lands (`r <= r + 1`). A branching unit may read it
        // after a store on some path: any read keeps the shadow.
        let mut at: HashMap<ValueId, usize> = HashMap::new();
        if !self.multi {
            for (j, v) in self.body.blocks[entry].ops.iter().enumerate() {
                at.insert(*v, j);
            }
        }
        // A branching unit (`CARC_NO_DQ_CFG=1`, generation time, keeps the old rule that any read keeps the shadow): the
        // site (block, position) of every operation. A read of a target is safe when no store of that target can reach it
        // (the hold arm of `if (en) q <= d; else q <= q;`, the reads of a branch no store precedes): it sees the old
        // value, as it does against a shadow.
        let cfg_mode = self.multi && std::env::var_os("CARC_NO_DQ_CFG").is_none();
        let mut site: HashMap<ValueId, (BlockId, usize)> = HashMap::new();
        if cfg_mode {
            for (b, blk) in self.body.blocks.iter_enumerated() {
                for (j, v) in blk.ops.iter().enumerate() {
                    site.insert(*v, (b, j));
                }
            }
        }
        let mut read_sites: HashMap<(String, usize), Vec<(BlockId, usize)>> = HashMap::new();
        let mut write_sites: HashMap<(String, usize), Vec<(BlockId, usize)>> = HashMap::new();
        let mut last_read: HashMap<(String, usize), usize> = HashMap::new();
        let mut first_write: HashMap<(String, usize), usize> = HashMap::new();
        for (id, vd) in self.body.values.iter_enumerated() {
            match &vd.op {
                Op::Read(p) => match self.resolve_rd(p) {
                    Ok(l) => {
                        if let Root::QF(pre, v, _) | Root::Field(pre, v, _) = l.root
                            && !crate::stat::unsafe_dq("reads")
                        {
                            match (at.get(&id), site.get(&id)) {
                                (Some(j), _) => {
                                    let e = last_read.entry((pre, v)).or_insert(*j);
                                    *e = (*e).max(*j);
                                }
                                (None, Some(st)) => {
                                    read_sites.entry((pre, v)).or_default().push(*st);
                                }
                                (None, None) => {
                                    ok.remove(&(pre, v));
                                }
                            }
                        }
                    }
                    Err(_) => {
                        if std::env::var_os("CARC_DQ_WHY").is_some() {
                            eprintln!(
                                "DQWHY give-up unresolved read targets {:?}",
                                self.direct_q.iter().map(|x| x.1).collect::<Vec<_>>()
                            );
                        }
                        return;
                    }
                },
                Op::Write { place, kind, .. } => {
                    let plain = matches!(kind, WriteKind::NonBlocking { delay: None });
                    match place {
                        Place::Concat(ps) => {
                            for q in ps {
                                if let Some(k) = key(self, q) {
                                    hard.insert(k.clone());
                                    ok.remove(&k);
                                }
                            }
                        }
                        _ => {
                            if let Some(k) = key(self, place) {
                                if !matches!(self.resolve(place), Ok(Loc { off: Off::Const(0), w, root_w, .. }) if w == root_w)
                                {
                                    hard.insert(k.clone());
                                }
                                if !plain {
                                    hard.insert(k.clone());
                                    ok.remove(&k);
                                } else if let Some(j) = at.get(&id) {
                                    let e = first_write.entry(k).or_insert(*j);
                                    *e = (*e).min(*j);
                                } else if let Some(st) = site.get(&id) {
                                    write_sites.entry(k).or_default().push(*st);
                                } else if cfg_mode {
                                    hard.insert(k.clone());
                                    ok.remove(&k);
                                }
                            }
                        }
                    }
                }
                Op::Const(_)
                | Op::Un(..)
                | Op::Bin(..)
                | Op::Inside(..)
                | Op::Concat(_)
                | Op::Replicate(..)
                | Op::Extract { .. }
                | Op::ZExt(_)
                | Op::SExt(_)
                | Op::Trunc(_)
                | Op::Cast(_)
                | Op::Mux(..) => {}
                Op::SysCall(_, args) if args.iter().all(|a| matches!(a, carc_ir::Arg::Val(_))) => {}
                other => {
                    if std::env::var_os("CARC_DQ_WHY").is_some() {
                        eprintln!(
                            "DQWHY give-up op {:?} targets {:?}",
                            std::mem::discriminant(other),
                            self.direct_q.iter().map(|x| x.1).collect::<Vec<_>>()
                        );
                    }
                    return;
                }
            }
        }
        // (a target read in a straight-line unit: every read before the first store)
        for (k, r) in &last_read {
            if first_write.get(k).is_none_or(|w| r >= w) {
                if std::env::var_os("CARC_DQ_WHY").is_some() {
                    eprintln!("DQWHY straight read-not-before-write {:?}", k);
                }
                ok.remove(k);
            }
        }
        // (a target read in a branching unit: no store of it reaches any read: the store is later in the same block, or
        // in a block that is not reachable from the read's block (and the read's block is not on a cycle with a store))
        if !read_sites.is_empty() {
            // blocks reachable from each block through one edge or more
            let nb = self.body.blocks.len();
            let mut reach: HashMap<BlockId, std::collections::HashSet<BlockId>> = HashMap::new();
            for (b, _) in self.body.blocks.iter_enumerated() {
                let mut seen: std::collections::HashSet<BlockId> = Default::default();
                let mut stack: Vec<BlockId> = self.body.successors(b);
                while let Some(x) = stack.pop() {
                    if seen.insert(x) {
                        stack.extend(self.body.successors(x));
                    }
                }
                reach.insert(b, seen);
                debug_assert!(reach.len() <= nb);
            }
            for (k, reads) in &read_sites {
                let ws = write_sites.get(k).map(Vec::as_slice).unwrap_or(&[]);
                let bad = !crate::stat::unsafe_dq("cfg")
                    && reads.iter().any(|(rb, rj)| {
                        ws.iter().any(|(wb, wj)| {
                            (wb == rb && wj < rj) || reach.get(wb).is_some_and(|s| s.contains(rb))
                        })
                    });
                if bad {
                    if std::env::var_os("CARC_DQ_WHY").is_some() {
                        eprintln!("DQWHY cfg read-after-store {:?}", k);
                    }
                    ok.remove(k);
                }
            }
        }
        // the candidates only a read kept from the in-place store keep a private copy of the shadow (`qloc`)
        if std::env::var_os("CARC_NO_DQ_LOCAL").is_none() {
            for k in &self.direct_q {
                if !ok.contains(k)
                    && !hard.contains(k)
                    && k.0 == "s"
                    && xbit(k.1).is_some()
                    && quad_w(self.d, self.def, carc_ir::VarId::new(k.1)).is_some_and(nshadow_split)
                {
                    self.qloc.insert(k.clone());
                    qloc_note(k.1);
                }
            }
        }
        self.qin = ok;
    }

    /// Non-blocking targets handled through a local (see the `direct` field).
    pub fn with_direct(mut self, d: Vec<(String, usize, u32)>) -> Self {
        self.direct = d;
        self
    }

    /// Let a static unit print, finish and read the time (it then takes the context as `c`).
    pub fn with_sys(mut self, tf: u64, unit: i32, scope: Option<String>) -> Self {
        let (tf, unit) = self.body_unit(tf, unit);
        self.sys = Some((tf, unit, scope));
        self
    }

    /// Split the unit at its suspensions (see [`SplitCfg`]).
    pub fn with_split(mut self, mut c: SplitCfg) -> Self {
        c.tf = self.body_unit(c.tf, 0).0;
        self.split = Some(c);
        self
    }

    /// Let the unit queue delayed non-blocking writes (`q <= #d v`) to the kernel (`s.dq`): `tf`
    /// ticks per time unit of the Definition. Only for a clocked unit of the top Definition.
    pub fn with_dly(mut self, tf: u64) -> Self {
        let (tf, _) = self.body_unit(tf, 0);
        self.dly = Some(tf);
        self
    }

    /// The variables the body writes non-blockingly with a delay, by (prefix, variable); a variable
    /// that the body also writes any other way is left out of the set and refused at its first store.
    fn plan_dly(&mut self) {
        if self.dly_vars.is_some() {
            return;
        }
        let body = self.body;
        let mut delayed: std::collections::HashSet<(String, usize)> = Default::default();
        let mut other: std::collections::HashSet<(String, usize)> = Default::default();
        for vd in body.values.iter() {
            let Op::Write { place, kind, .. } = &vd.op else {
                continue;
            };
            let mut ps = vec![place];
            while let Some(p) = ps.pop() {
                match p {
                    Place::Concat(qs) => ps.extend(qs.iter()),
                    p => {
                        if let Ok(Loc {
                            root: Root::Field(pre, v, _) | Root::QF(pre, v, _),
                            ..
                        }) = self.resolve(p)
                        {
                            match kind {
                                WriteKind::NonBlocking { delay: Some(_) } => {
                                    delayed.insert((pre, v));
                                }
                                WriteKind::NonBlocking { delay: None } => {}
                                _ => {
                                    other.insert((pre, v));
                                }
                            }
                        }
                    }
                }
            }
        }
        // a blocking write of such a variable has no place in the queue's order: refuse (the
        // store of the delayed write reports it)
        self.dly_vars = Some(delayed.difference(&other).cloned().collect());
        self.dly_bad = other.intersection(&delayed).cloned().collect();
    }

    /// Does a non-blocking write to `place` go through the delayed queue (the body also writes
    /// the variable with a delay: all its non-blocking writes keep the queue's creation order)?
    fn dly_target(&mut self, place: &Place) -> bool {
        if self.dly.is_none() || self.proc.is_some() || self.fsig.is_some() {
            return false;
        }
        self.plan_dly();
        if matches!(place, Place::Concat(_)) {
            return false;
        }
        match self.resolve(place) {
            Ok(Loc {
                root: Root::Field(pre, v, _),
                ..
            }) => self
                .dly_vars
                .as_ref()
                .is_some_and(|s| s.contains(&(pre, v))),
            Ok(Loc {
                root: Root::QF(pre, v, _),
                ..
            }) if std::env::var_os("CARC_NO_DLY_QUAD").is_none() => self
                .dly_vars
                .as_ref()
                .is_some_and(|s| s.contains(&(pre, v))),
            _ => false,
        }
    }

    /// `place <= #delay value` (or, `delay` `None`, a plain `place <= value` of a variable that
    /// has delayed writes) in a static unit: queue `(site, ticks, value)`; the kernel lands the
    /// update in the NBA region of `now + ticks` (`nba_dly`), where the site's function stores it
    /// and tells the readers, as an event-driven store would.
    fn emit_delayed_nba(
        &mut self,
        place: &Place,
        value: ValueId,
        delay: Option<ValueId>,
    ) -> Res<()> {
        let Some(tf) = self.dly else {
            return unsup("delayed non-blocking write, force or deassign");
        };
        if self.proc.is_some() || self.fsig.is_some() || self.st != "s" || self.pure_state {
            return unsup("delayed non-blocking write outside a static unit");
        }
        if matches!(place, Place::Concat(_)) {
            return unsup("delayed non-blocking write of a concatenation or four-state value");
        }
        let l = self.resolve(place)?;
        if matches!(l.root, Root::QF(..)) && std::env::var_os("CARC_NO_DLY_QUAD").is_none() {
            return self.emit_delayed_nba_q(&l, value, delay, tf);
        }
        if self.is_q(value) {
            return unsup("delayed non-blocking write of a concatenation or four-state value");
        }
        let Root::Field(pre, v, o) = l.root.clone() else {
            return unsup("delayed non-blocking write to something other than a native scalar");
        };
        if pre != "s" || is_forced_native(o.index(), v) || l.root_w > 128 {
            return unsup("delayed non-blocking write to a forced, child or wide variable");
        }
        if self.direct.iter().any(|(p, i, _)| *p == pre && *i == v) {
            return unsup("delayed non-blocking write to a direct target");
        }
        self.plan_dly();
        if self.dly_bad.contains(&(pre.clone(), v)) {
            return unsup("variable written with a delay and in another way by one unit");
        }
        let off = match l.off {
            Off::Never => return Ok(()),
            Off::Const(c) => c,
            Off::Dyn(_) => return unsup("delayed non-blocking write at a run-time position"),
        };
        let (vw, val) = (self.vw(value)?.0, self.vn(value));
        let nv = conv(&val, vw, l.w);
        let ticks = self.dly_ticks(delay, tf)?;
        let site = DLY_SITES.with(|c| {
            let mut c = c.borrow_mut();
            c.push(DlySite {
                v,
                x: self.root_expr(&l.root, false),
                off,
                w: l.w,
                rw: l.root_w,
                quad: false,
                np: false,
            });
            c.len() - 1
        });
        let _ = writeln!(
            self.out,
            "s.dq.push(({site}u32, {ticks}, ({nv}) as u128, 0u128));"
        );
        Ok(())
    }

    /// The delay of a delayed non-blocking write in kernel ticks, as an expression.
    fn dly_ticks(&mut self, delay: Option<ValueId>, tf: u64) -> Res<String> {
        Ok(match delay {
            None => "0u64".to_string(),
            Some(dv) => {
                if self
                    .d
                    .types
                    .bits_info(self.body.values[dv].ty)
                    .is_none_or(|i| i.four_state)
                {
                    return unsup("delay that is not a two-state integer");
                }
                let (w, _) = self.vw(dv)?;
                let n = self.vn(dv);
                if w > 128 {
                    return unsup("delay wider than 128 bits");
                }
                if w <= 64 {
                    format!("({n} as u64).saturating_mul({tf}u64)")
                } else {
                    format!("u64::try_from({n}).unwrap_or(0).saturating_mul({tf}u64)")
                }
            }
        })
    }

    /// `place <= #delay value` of a whole narrow two-plane variable (the flops of an X-live cone,
    /// RTLMeter E203 `default`): the queue carries the value plane and the unknown plane, and the
    /// landing stores the packed field and tells the readers as the continuation of a split unit
    /// does (`store_qf_proc`). `CARC_NO_DLY_QUAD=1` (generation time) refuses it again.
    fn emit_delayed_nba_q(
        &mut self,
        l: &Loc,
        value: ValueId,
        delay: Option<ValueId>,
        tf: u64,
    ) -> Res<()> {
        let Root::QF(pre, v, o) = l.root.clone() else {
            return unsup("not a two-plane variable");
        };
        if pre != "s" || is_forced_native(o.index(), v) || l.root_w > MAX_QUAD {
            return unsup("delayed non-blocking write to a forced, child or wide variable");
        }
        if !(matches!(l.off, Off::Const(0)) && l.w == l.root_w) {
            return unsup("delayed non-blocking write to part of a four-state variable");
        }
        if self.direct.iter().any(|(p, i, _)| *p == pre && *i == v)
            || self.sunk.contains(&(pre.clone(), v))
            || self.inplace.contains(&(pre.clone(), v))
            || self.qin.contains(&(pre.clone(), v))
        {
            return unsup("delayed non-blocking write to a direct target");
        }
        self.plan_dly();
        if self.dly_bad.contains(&(pre.clone(), v)) {
            return unsup("variable written with a delay and in another way by one unit");
        }
        let qw = l.root_w;
        // the value and unknown planes of the written value, as the bits of the variable
        let planes = if xfast() || !self.quad {
            // a fast body: every input is known
            let vw = self.vw(value)?.0;
            let nv = conv(&self.vn(value), vw, qw);
            format!("(({nv}) as u128, 0u128)")
        } else {
            let q = self.sq(&quad::QSrc::Val(value), qw)?;
            format!("{{ let qq = {q}; (qq.v as u128, qq.u as u128) }}")
        };
        let ticks = self.dly_ticks(delay, tf)?;
        let site = DLY_SITES.with(|c| {
            let mut c = c.borrow_mut();
            c.push(DlySite {
                v,
                x: self.root_expr(&l.root, false),
                off: 0,
                w: qw,
                rw: qw,
                quad: true,
                np: np_synced(o.index(), v),
            });
            c.len() - 1
        });
        let _ = writeln!(
            self.out,
            "{{ let (pv, px) = {planes}; s.dq.push(({site}u32, {ticks}, pv, px)); }}"
        );
        Ok(())
    }

    /// `(ticks per unit, unit)` of the body: its own unit when it came from an instance under
    /// another `timescale` (`Body::time_unit`), else the given ones.
    fn body_unit(&self, tf: u64, unit: i32) -> (u64, i32) {
        match self.body.time_unit {
            Some(u) => (
                carc_ir::ticks_per_unit(u, self.d.timescale.precision),
                i32::from(u.0),
            ),
            None => (tf, unit),
        }
    }

    /// Allow `unique`/`priority` case statements (their no-match warning is queued).
    pub fn with_warn(mut self, ok: bool, id: u32) -> Self {
        self.warn_ok = ok;
        self.warn_id = id;
        self
    }

    /// Store the direct non-blocking locals back (before every return of a unit).
    fn write_back(&mut self) {
        for (pre, v) in self.qloc.clone() {
            if self.quad {
                let _ = writeln!(self.out, "{pre}.v{v} = {pre}.n{v};");
            } else if let Some(qw) = quad_w(self.d, self.def, carc_ir::VarId::new(v)) {
                let _ = writeln!(
                    self.out,
                    "if lw{v} {{ {pre}.qv{v} = lv{v}; {} }}",
                    xb_known_store(&pre, v, qw, true, &format!("{pre}.qx{v} = 0;"))
                );
            }
        }
        for (pre, v, _) in &self.direct {
            if self.sunk.contains(&(pre.clone(), *v)) || self.inplace.contains(&(pre.clone(), *v)) {
                continue;
            }
            let _ = writeln!(self.out, "{pre}.v{v} = {};", dname(pre, *v));
        }
    }

    fn vw(&self, v: ValueId) -> Res<(u32, bool)> {
        let t = self.body.values[v].ty;
        if self.k4.contains(&v)
            && let Some(i) = self.d.types.bits_info(t)
        {
            return Ok((i.width, i.signed));
        }
        w_of(self.d, t)
    }

    /// Result width of a width/sign conversion `vid` of `ops`; a four-state result is admitted
    /// only when every operand is known (no X/Z can have been created).
    fn conv_w(&mut self, vid: ValueId, t: carc_ir::TypeId, ops: &[ValueId]) -> Res<(u32, bool)> {
        match self.d.types.bits_info(t) {
            Some(i) if i.four_state && (1..=128).contains(&i.width) => {
                for o in ops {
                    self.vw(*o)?;
                }
                self.k4.insert(vid);
                Ok((i.width, i.signed))
            }
            _ => w_of(self.d, t),
        }
    }

    /// Name of a value: its local, or (a wide read that needs no copy, `plan_alias`) the storage
    /// expression it reads.
    fn vn(&self, v: ValueId) -> String {
        match self.alias.get(&v) {
            Some(e) => e.clone(),
            None => format!("v{}", v.index()),
        }
    }

    /// The variables the body writes (any part of them, blocking or not), computed once; `None`
    /// when a write cannot be placed (then no value read from a variable may be shared).
    fn plan_written(&mut self) -> Option<std::collections::HashSet<(String, usize)>> {
        if let Some(w) = &self.written {
            return Some(w.clone());
        }
        let body = self.body;
        let mut written: std::collections::HashSet<(String, usize)> = Default::default();
        for vd in body.values.iter() {
            if let Op::Write { place, .. } = &vd.op {
                let mut ps = vec![place];
                while let Some(p) = ps.pop() {
                    match p {
                        Place::Concat(qs) => ps.extend(qs.iter()),
                        p => match self.resolve(p) {
                            Ok(Loc {
                                root:
                                    Root::Field(pre, v, _)
                                    | Root::QF(pre, v, _)
                                    | Root::Arr(pre, v, _, _),
                                ..
                            }) => {
                                written.insert((pre, v));
                            }
                            Ok(_) => {}
                            Err(_) => return None,
                        },
                    }
                }
            }
        }
        self.written = Some(written.clone());
        Some(written)
    }

    /// The variables the body writes other than by a queued non-blocking write (any part of
    /// them), computed once; `None` when a write cannot be placed. A whole-array value read in
    /// place (`emit_agg`) stays valid while the array is only queued to.
    fn written_blocking(&mut self) -> Option<std::collections::HashSet<(String, usize)>> {
        let body = self.body;
        let mut written: std::collections::HashSet<(String, usize)> = Default::default();
        for vd in body.values.iter() {
            let Op::Write { place, kind, .. } = &vd.op else {
                continue;
            };
            let queued = matches!(kind, WriteKind::NonBlocking { delay: None });
            let mut ps = vec![place];
            while let Some(p) = ps.pop() {
                match p {
                    Place::Concat(qs) => ps.extend(qs.iter()),
                    p => match self.resolve(p) {
                        Ok(Loc {
                            root:
                                Root::Field(pre, v, _) | Root::QF(pre, v, _) | Root::Arr(pre, v, _, _),
                            ..
                        }) => {
                            if !queued {
                                written.insert((pre, v));
                            }
                        }
                        Ok(_) => {}
                        Err(_) => return None,
                    },
                }
            }
        }
        Some(written)
    }

    /// A read of an unpacked array (`vid`, `base` the storage expression of its array) is the
    /// array in place (`emit_agg`): the value is still the array's content at every use when each
    /// use is a write of the value in the same block and no write to that array, call or system
    /// task lies between the read and that write.
    fn array_value_is_fresh(&mut self, vid: ValueId, base: &str) -> bool {
        let body = self.body;
        let Some((blk, at)) = body
            .blocks
            .iter()
            .find_map(|b| b.ops.iter().position(|o| *o == vid).map(|i| (b, i)))
        else {
            return false;
        };
        let mut uses = 0;
        for (id, vd) in body.values.iter_enumerated() {
            let mut used = false;
            vd.op.operands(&mut |x| used |= x == vid);
            if !used {
                continue;
            }
            uses += 1;
            let ok = match &vd.op {
                Op::Write { value, .. } => *value == vid,
                // a called function takes its own copy of an array argument
                Op::Call { args, .. } => args
                    .iter()
                    .any(|a| matches!(a, carc_ir::Arg::Val(x) if *x == vid)),
                _ => false,
            };
            let Some(j) = blk.ops.iter().position(|o| *o == id) else {
                return false;
            };
            if !ok || j <= at {
                return false;
            }
            for o in &blk.ops[at + 1..j] {
                match &body.values[*o].op {
                    Op::Write { place, .. } => {
                        let mut ps = vec![place];
                        while let Some(p) = ps.pop() {
                            if let Place::Concat(qs) = p {
                                ps.extend(qs.iter());
                                continue;
                            }
                            match self.resolve(p) {
                                Ok(Loc {
                                    root: Root::Arr(pre, v, _, _),
                                    ..
                                }) if format!("{pre}.v{v}") == base => return false,
                                Ok(Loc {
                                    root: Root::LArr(name, _),
                                    ..
                                }) if name == base => return false,
                                Ok(_) => {}
                                Err(_) => return false,
                            }
                        }
                    }
                    Op::Call { .. } | Op::SysCall(..) | Op::DpiCall { .. } => return false,
                    _ => {}
                }
            }
        }
        uses > 0
    }

    /// The array a location names as a value: a whole native array variable or one row of a
    /// multi-dimensional one (`q[i]` of `q [A][B]`), with the flat position of its first element.
    fn agg_loc(&self, l: &Loc) -> Option<AggLoc> {
        let (pre, v, owner, lin, local) = match &l.root {
            Root::Arr(pre, v, owner, lin) => (pre, *v, *owner, lin, None),
            Root::LArr(name, lin) => (name, usize::MAX, self.def, lin, Some(name.clone())),
            // a parameter array: the elements of a `const`, read only
            Root::PArr(..) if l.root_w > 128 => return None,
            Root::PArr(decl, lin) => (
                decl,
                usize::MAX,
                self.def,
                lin,
                Some(format!("{{ {decl} A }}")),
            ),
            _ => return None,
        };
        let Pty::T(t) = l.pty else { return None };
        let mut n = 1usize;
        let mut ty = t;
        let mut any = false;
        while let Type::Unpacked { elem, range } = self.d.types.get(ty) {
            n = n.checked_mul(range.len() as usize)?;
            ty = *elem;
            any = true;
        }
        if !any {
            return None;
        }
        let start = match lin {
            Off::Never => Off::Never,
            Off::Const(c) => Off::Const(c.checked_mul(i64::try_from(n).ok()?)?),
            Off::Dyn(e) => Off::Dyn(format!("{e}.map(|p| p * {n}i64)")),
        };
        let bi = self.d.types.bits_info(ty)?;
        let four = local.is_some() && bi.four_state;
        let ew = bi.width;
        Some(AggLoc {
            pre: pre.clone(),
            v,
            owner,
            start,
            n,
            ew,
            local,
            four,
        })
    }

    /// Whole unpacked arrays of bits as values (a port or `assign` copy `a = b`, `state_o =
    /// storage`): a read names the array in place when the body never writes it, and a write of
    /// that value copies element for element (a blocking write at once, a non-blocking one as one
    /// queue entry per element, as the stores of single elements do). Returns whether `vd` was
    /// handled. Only for static code over a whole native array variable of the same shape.
    fn emit_agg(&mut self, vid: ValueId, vd: &ValueDef) -> Res<bool> {
        if self.proc.is_some() || std::env::var_os("CARC_NO_AGG").is_some() {
            return Ok(false);
        }
        match &vd.op {
            Op::Read(p) if matches!(self.d.types.get(vd.ty), Type::Unpacked { .. }) => {
                let l = self.resolve(p)?;
                let Some(a) = self.agg_loc(&l) else {
                    return unsup("read of a part of an unpacked array");
                };
                if !matches!(l.pty, Pty::T(t) if t == vd.ty)
                    || (a.local.is_none() && nat_array(self.d, a.owner, VarId::new(a.v)).is_none())
                {
                    return unsup("read of an unpacked array that is not a native array");
                }
                // a native array nothing writes blockingly keeps its value; otherwise the value
                // must be used before the next write (`array_value_is_fresh`)
                let unwritten = a.local.is_none()
                    && self
                        .written_blocking()
                        .is_some_and(|w| !w.contains(&(a.pre.clone(), a.v)));
                if !unwritten && !self.array_value_is_fresh(vid, &a.base()) {
                    return unsup("unpacked array read and written in one body");
                }
                if a.local.is_none() {
                    self.rd.push((a.pre.clone(), a.v, a.owner));
                    self.note_rd();
                }
                self.aggs.insert(vid, a);
                Ok(true)
            }
            Op::Const(Const::Aggregate(items))
                if matches!(self.d.types.get(vd.ty), Type::Unpacked { .. }) =>
            {
                let mut flat: Vec<&carc_ir::ConstBits> = Vec::new();
                let mut work: Vec<&Const> = items.iter().rev().collect();
                while let Some(c) = work.pop() {
                    match c {
                        Const::Bits(b) => flat.push(b),
                        Const::Aggregate(xs) => work.extend(xs.iter().rev()),
                        _ => return unsup("aggregate constant with a non-bit element"),
                    }
                }
                let mut lits = Vec::with_capacity(flat.len());
                let mut qlits = Vec::with_capacity(flat.len());
                for b in flat {
                    if b.unknown.iter().any(|u| *u != 0) {
                        return unsup("aggregate constant with unknown bits");
                    }
                    let w = b.width;
                    if w > max_wide() {
                        return unsup("aggregate constant element too wide");
                    }
                    qlits.push(if w > MAX_QUAD {
                        let k = kw(w) as usize;
                        let mut words: Vec<String> = (0..k)
                            .map(|i| {
                                let x = b.value.get(i).copied().unwrap_or(0);
                                let x = if i + 1 == k && w % 64 != 0 {
                                    x & ((1u64 << (w % 64)) - 1)
                                } else {
                                    x
                                };
                                format!("{x:#x}u64")
                            })
                            .collect();
                        words.extend((0..k).map(|_| "0x0u64".to_string()));
                        format!("[{}]", words.join(", "))
                    } else {
                        lit(mask_u128(const_u128(&b.value), w), 2 * w)
                    });
                    lits.push(if w > 128 {
                        let n = kw(w) as usize;
                        let mut words: Vec<String> = (0..n)
                            .map(|i| format!("{:#x}u64", b.value.get(i).copied().unwrap_or(0)))
                            .collect();
                        if w % 64 != 0
                            && let Some(l) = words.last_mut()
                        {
                            let top =
                                b.value.get(n - 1).copied().unwrap_or(0) & ((1u64 << (w % 64)) - 1);
                            *l = format!("{top:#x}u64");
                        }
                        format!("[{}]", words.join(", "))
                    } else {
                        lit(mask_u128(const_u128(&b.value), w), w)
                    });
                }
                self.aggc.insert(vid, lits);
                self.aggq.insert(vid, qlits);
                Ok(true)
            }
            Op::Write { place, value, kind } if self.aggc.contains_key(value) => {
                let nba = match kind {
                    WriteKind::Blocking | WriteKind::ProcAssign => false,
                    WriteKind::NonBlocking { delay: None } => true,
                    _ => return unsup("delayed non-blocking write, force or deassign"),
                };
                let mut lits = self.aggc[value].clone();
                let l = self.resolve(place)?;
                let Some(dst) = self.agg_loc(&l) else {
                    return unsup("write of an aggregate constant to a part of an array");
                };
                // an array of four-state elements holds two-plane storage values, not the logical ones
                let quad = dst.local.is_none()
                    && nat_array(self.d, dst.owner, VarId::new(dst.v))
                        .is_some_and(|a| a.qw.is_some());
                if quad {
                    lits = self.aggq[value].clone();
                }
                let ok = dst.n == lits.len()
                    && (dst.local.is_some()
                        || nat_array(self.d, dst.owner, VarId::new(dst.v))
                            .is_some_and(|a| a.len >= dst.n));
                if !ok || !matches!(l.pty, Pty::T(t) if t == self.body.values[*value].ty) {
                    return unsup("aggregate constant of another shape than the array");
                }
                if (self.fsig.is_some() && nba) || lits.len() > 4096 {
                    return unsup("aggregate constant store this emitter does not take");
                }
                if nba && dst.local.is_some() {
                    return unsup("non-blocking write to a local");
                }
                let dbase = dst.base();
                let AggLoc {
                    pre: dpre,
                    v: dv,
                    owner: dd,
                    start,
                    n,
                    ew,
                    local,
                    four: _,
                } = dst;
                if local.is_none() {
                    self.wr.push((dpre.clone(), dv, dd, nba, false));
                }
                let m = if quad {
                    qfull(ew)
                } else if ew > 128 {
                    format!("w_mask([!0u64; {}], {ew})", kw(ew))
                } else {
                    lit(mask_u128(!0, ew), ew)
                };
                let mut code = String::new();
                let (open, s0, close) = match &start {
                    Off::Never => return Ok(true),
                    Off::Const(c) => (String::new(), format!("{c}usize"), String::new()),
                    Off::Dyn(e) => (
                        format!("if let Some(s0) = {e} {{ let s0 = s0 as usize;\n"),
                        "s0".to_string(),
                        "}\n".to_string(),
                    ),
                };
                // a local array is typed by its own element type, which can be wider than the literal's
                // (`[u128; 2]` filled with `0x0u64`): the numeric cast infers it
                if local.is_some() {
                    for x in lits.iter_mut().filter(|x| !x.starts_with('[')) {
                        *x = format!("({x} as _)");
                    }
                }
                if !nba && lits.windows(2).all(|w| w[0] == w[1]) {
                    let _ = writeln!(code, "{dbase}[{s0}..{s0} + {n}].fill({});", lits[0]);
                } else {
                    for (i, x) in lits.iter().enumerate() {
                        if nba {
                            let _ = writeln!(
                                code,
                                "{}{dpre}.q{dv}.push(({s0} + {i}usize, {x}, {m}));",
                                self.qpend(&dpre, dv)
                            );
                        } else {
                            let _ = writeln!(code, "{dbase}[{s0} + {i}] = {x};");
                        }
                    }
                }
                let _ = write!(self.out, "{open}{code}{close}");
                Ok(true)
            }
            Op::Write { place, value, kind } if self.aggs.contains_key(value) => {
                let nba = match kind {
                    WriteKind::Blocking | WriteKind::ProcAssign => false,
                    WriteKind::NonBlocking { delay: None } => true,
                    _ => return unsup("delayed non-blocking write, force or deassign"),
                };
                let src = self.aggs[value].clone();
                let l = self.resolve(place)?;
                let Some(dst) = self.agg_loc(&l) else {
                    return unsup("write of an unpacked array to a part of an array");
                };
                let native = |a: &AggLoc| {
                    a.local.is_some() || nat_array(self.d, a.owner, VarId::new(a.v)).is_some()
                };
                let ok = native(&src) && native(&dst) && src.ew == dst.ew && src.n == dst.n;
                if !ok || !matches!(l.pty, Pty::T(t) if t == self.body.values[*value].ty) {
                    return unsup("copy between unpacked arrays of different shapes");
                }
                if self.fsig.is_some() && nba {
                    return unsup("non-blocking write in a called function");
                }
                if nba && dst.local.is_some() {
                    return unsup("non-blocking write to a local");
                }
                let ew = dst.ew;
                let n = dst.n;
                let quad = dst.four
                    || (dst.local.is_none()
                        && nat_array(self.d, dst.owner, VarId::new(dst.v))
                            .is_some_and(|a| a.qw.is_some()));
                let z = zero(if quad { qf_phys(ew) } else { ew });
                if dst.local.is_none() {
                    self.wr
                        .push((dst.pre.clone(), dst.v, dst.owner, nba, false));
                }
                let (sbase, dbase) = (src.base(), dst.base());
                let (dpre, dv) = (&dst.pre, dst.v);
                // Positions are `Option<i64>`: a source row out of range reads as the default
                // value, a destination row out of range drops the write.
                let sexp = match &src.start {
                    Off::Never => "None::<usize>".to_string(),
                    Off::Const(c) => format!("Some({c}usize)"),
                    Off::Dyn(e) => format!("{e}.map(|p| p as usize)"),
                };
                let (dopen, d0, dclose) = match &dst.start {
                    Off::Never => return Ok(true),
                    Off::Const(c) => (String::new(), format!("{c}usize"), String::new()),
                    Off::Dyn(e) => (
                        format!("if let Some(d0) = {e} {{ let d0 = d0 as usize;\n"),
                        "d0".to_string(),
                        "}\n".to_string(),
                    ),
                };
                let mut code = String::new();
                if nba {
                    let m = if quad {
                        qfull(ew)
                    } else if ew > 128 {
                        format!("w_mask([!0u64; {}], {ew})", kw(ew))
                    } else {
                        lit(mask_u128(!0, ew), ew)
                    };
                    let _ = writeln!(
                        code,
                        "{{ let s0 = {sexp}; for k in 0..{n}usize {{ let e = match s0 {{ Some(s0) => {sbase}[s0 + k], None => {z} }}; {qpe}{dpre}.q{dv}.push(({d0} + k, e, {m})); }} }}",
                        qpe = self.qpend(dpre, dv)
                    );
                } else if sbase == dbase {
                    let _ = writeln!(
                        code,
                        "match {sexp} {{ Some(s0) => {dbase}.copy_within(s0..s0 + {n}, {d0}), None => {dbase}[{d0}..{d0} + {n}].fill({z}) }}"
                    );
                } else {
                    let _ = writeln!(
                        code,
                        "match {sexp} {{ Some(s0) => {dbase}[{d0}..{d0} + {n}].copy_from_slice(&{sbase}[s0..s0 + {n}]), None => {dbase}[{d0}..{d0} + {n}].fill({z}) }}"
                    );
                }
                // a four-state body copies the planes: when the source may hold X, so may the destination (the
                // fast body copies known data: its entry proved the source known)
                if quad && !xfast() {
                    let set = xarr_set_all(dpre, dv);
                    if !set.is_empty() {
                        let from_bit = (src.local.is_none()
                            && nat_array(self.d, src.owner, VarId::new(src.v))
                                .is_some_and(|a| a.qw.is_some()))
                        .then(|| xb_test(&src.pre, src.v))
                        .flatten();
                        match from_bit {
                            Some(t) => {
                                let _ = writeln!(code, "if {t} != 0 {{ {set} }}");
                            }
                            None => code.push_str(&set),
                        }
                    }
                }
                let _ = write!(self.out, "{dopen}{code}{dclose}");
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Values that are the read of a whole wide variable the body never writes, mapped to the
    /// storage expression. Such a value is the same wherever it is used inside the body, so it
    /// needs no copy (a `[u64; K]` local) at the read: every use reads the field in place. A
    /// loop that reads a 1,000-bit register file per iteration copied 128 bytes per read.
    /// Only for a body of plain operations (a call or system task may write the variable).
    /// Find the reads of a wide two-plane place that only a select in the same block uses (see `wsel`).
    fn plan_wsel(&mut self) {
        if !self.quad || xfast() || std::env::var_os("CARC_NO_WSEL").is_some() {
            return;
        }
        let body = self.body;
        let mut uses: HashMap<ValueId, usize> = HashMap::new();
        for blk in body.blocks.iter() {
            for v in &blk.ops {
                body.values[*v]
                    .op
                    .operands(&mut |u| *uses.entry(u).or_default() += 1);
            }
            blk.term.operands(&mut |u| *uses.entry(u).or_default() += 1);
        }
        for blk in body.blocks.iter() {
            for (j, v) in blk.ops.iter().enumerate() {
                let Op::Extract { value, .. } = &body.values[*v].op else {
                    continue;
                };
                let Op::Read(p) = &body.values[*value].op else {
                    continue;
                };
                if uses.get(value) != Some(&1) || !self.is_wq(*value) {
                    continue;
                }
                // the read is earlier in this block, and nothing between the two can store
                let Some(i) = blk.ops.iter().position(|x| x == value) else {
                    continue;
                };
                if i >= j
                    || blk.ops[i + 1..j].iter().any(|x| {
                        matches!(
                            body.values[*x].op,
                            Op::Write { .. }
                                | Op::Call { .. }
                                | Op::SysCall(..)
                                | Op::DpiCall { .. }
                                | Op::Dpi(..)
                        )
                    })
                {
                    continue;
                }
                let p = p.clone();
                if self.wide_qf_place(&p) {
                    self.wsel.insert(*value, p);
                }
            }
        }
    }

    /// Find the reads of a whole split wide four-state variable that only selects of the same block use, with no store
    /// between (see `qsel`), and the first-level selects of those that only selects of the same block use in turn
    /// (`qsel_mid`).
    fn plan_qsel(&mut self) {
        if !self.quad
            || xfast()
            || self.proc.is_some()
            || std::env::var_os("CARC_NO_QSEL").is_some()
            || std::env::var_os("CARC_NO_QPLANES").is_some()
        {
            return;
        }
        let body = self.body;
        // (block, position) of every use of a value; a terminator use has position `usize::MAX`
        let mut uses: HashMap<ValueId, Vec<(usize, usize)>> = HashMap::new();
        let mut at: HashMap<ValueId, (usize, usize)> = HashMap::new();
        for (bi, blk) in body.blocks.iter().enumerate() {
            for (j, v) in blk.ops.iter().enumerate() {
                at.insert(*v, (bi, j));
                body.values[*v]
                    .op
                    .operands(&mut |u| uses.entry(u).or_default().push((bi, j)));
            }
            blk.term
                .operands(&mut |u| uses.entry(u).or_default().push((bi, usize::MAX)));
        }
        // does every use of `x` (at `(bi, i)`) select from it in its own block, with no store in between?
        let only_selects = |me: &Self, x: ValueId, bi: usize, i: usize| -> bool {
            let Some(us) = uses.get(&x) else {
                return false;
            };
            let ops = &body.blocks[carc_ir::BlockId::new(bi)].ops;
            us.iter().all(|&(ub, uj)| {
                if ub != bi || uj == usize::MAX || uj <= i {
                    return false;
                }
                let u = ops[uj];
                let Op::Extract { value, lsb, .. } = &body.values[u].op else {
                    return false;
                };
                *value == x
                    && *lsb != x
                    && me.is_q(u)
                    && !ops[i + 1..uj].iter().any(|y| {
                        matches!(
                            body.values[*y].op,
                            Op::Write { .. }
                                | Op::Call { .. }
                                | Op::SysCall(..)
                                | Op::DpiCall { .. }
                                | Op::Dpi(..)
                        )
                    })
            })
        };
        for (r, vd) in body.values.iter_enumerated() {
            let Op::Read(p @ Place::Var(_)) = &vd.op else {
                continue;
            };
            let Some(&(bi, i)) = at.get(&r) else {
                continue;
            };
            if !self.is_q(r) {
                continue;
            }
            let Ok(l) = self.resolve(p) else {
                continue;
            };
            let Root::QF(pre, v, o) = &l.root else {
                continue;
            };
            if l.root_w <= MAX_QUAD
                || l.w != l.root_w
                || !matches!(l.off, Off::Const(0))
                || !only_selects(self, r, bi, i)
            {
                continue;
            }
            self.qsel.insert(r, (pre.clone(), *v, *o, l.root_w));
            for u in uses[&r]
                .iter()
                .map(|&(_, uj)| body.blocks[carc_ir::BlockId::new(bi)].ops[uj])
            {
                let &(_, uj) = &at[&u];
                if only_selects(self, u, bi, uj) {
                    self.qsel_mid.insert(u);
                }
            }
        }
    }

    /// The reads of one element of a wide two-plane array whose every use is a select of the same block (lane v9-vx3).
    fn plan_qasel(&mut self) {
        if !self.quad
            || xfast()
            || self.proc.is_some()
            || std::env::var_os("CARC_NO_QASEL").is_some()
        {
            return;
        }
        let body = self.body;
        let mut uses: HashMap<ValueId, Vec<(usize, usize)>> = HashMap::new();
        let mut at: HashMap<ValueId, (usize, usize)> = HashMap::new();
        for (bi, blk) in body.blocks.iter().enumerate() {
            for (j, v) in blk.ops.iter().enumerate() {
                at.insert(*v, (bi, j));
                body.values[*v]
                    .op
                    .operands(&mut |u| uses.entry(u).or_default().push((bi, j)));
            }
            blk.term
                .operands(&mut |u| uses.entry(u).or_default().push((bi, usize::MAX)));
        }
        for (r, vd) in body.values.iter_enumerated() {
            let Op::Read(p) = &vd.op else {
                continue;
            };
            if matches!(p, Place::Var(_)) || !self.is_q(r) {
                continue;
            }
            let (Some(&(bi, i)), Some(us)) = (at.get(&r), uses.get(&r)) else {
                continue;
            };
            let Ok(l) = self.resolve(p) else {
                continue;
            };
            let Root::Arr(_, v, o, _) = &l.root else {
                continue;
            };
            let Some(qw) = quad_arr(self.d, *o, VarId::new(*v)) else {
                continue;
            };
            if qw <= MAX_QUAD
                || qw > quad::qmax()
                || l.root_w != qw
                || l.w != qw
                || !matches!(l.off, Off::Const(0))
            {
                continue;
            }
            let ops = &body.blocks[carc_ir::BlockId::new(bi)].ops;
            let ok = us.iter().all(|&(ub, uj)| {
                if ub != bi || uj == usize::MAX || uj <= i {
                    return false;
                }
                let u = ops[uj];
                let Op::Extract { value, lsb, width } = &body.values[u].op else {
                    return false;
                };
                *value == r
                    && *lsb != r
                    && *width <= quad::qmax()
                    && self.is_q(u)
                    && !ops[i + 1..uj].iter().any(|y| {
                        matches!(
                            body.values[*y].op,
                            Op::Write { .. }
                                | Op::Call { .. }
                                | Op::SysCall(..)
                                | Op::DpiCall { .. }
                                | Op::Dpi(..)
                        )
                    })
            });
            if ok {
                self.qasel.insert(r, p.clone());
            }
        }
    }

    fn plan_alias(&mut self) {
        if self.proc.is_some() || std::env::var_os("CARC_NO_ALIAS").is_some() {
            return;
        }
        let body = self.body;
        let plain = body.values.iter().all(|vd| {
            matches!(
                vd.op,
                Op::Read(_)
                    | Op::Write { .. }
                    | Op::Const(_)
                    | Op::Un(..)
                    | Op::Bin(..)
                    | Op::Inside(..)
                    | Op::Concat(_)
                    | Op::Replicate(..)
                    | Op::Extract { .. }
                    | Op::ZExt(_)
                    | Op::SExt(_)
                    | Op::Trunc(_)
                    | Op::Cast(_)
                    | Op::Mux(..)
            )
        });
        if !plain {
            return;
        }
        let Some(written) = self.plan_written() else {
            return;
        };
        // The locals the body writes (a parameter that is only read keeps its entry value).
        let mut wlocals: std::collections::HashSet<String> = Default::default();
        for vd in body.values.iter() {
            if let Op::Write { place, .. } = &vd.op {
                let mut ps = vec![place];
                while let Some(p) = ps.pop() {
                    match p {
                        Place::Concat(qs) => ps.extend(qs.iter()),
                        p => {
                            if let Ok(Loc {
                                root: Root::Local(n),
                                ..
                            }) = self.resolve(p)
                            {
                                wlocals.insert(n);
                            }
                        }
                    }
                }
            }
        }
        let local_alias = std::env::var_os("CARC_NO_LOCAL_ALIAS").is_none();
        // `CARC_NO_ARR_ALIAS=1` (generation time) keeps the copy of an array element
        if std::env::var_os("CARC_NO_ARR_ALIAS").is_none() {
            self.alias_written = Some(written.clone());
        }
        // A queued non-blocking write goes to the shadow (or a local written back at the end), so a
        // read of the field in place still sees the old value: only blocking writes bar the alias
        // (a 46-iteration loop of `v[2*i +: 2] <= ..` copied the 536-byte register per iteration,
        // Caliptra hello: 39 % of the run in memcpy). `CARC_NO_NBA_ALIAS=1` = old.
        // A `direct` target is stored back in place at its statement (the later reads of the body
        // would see the new value), so it stays barred.
        let written_field = if std::env::var_os("CARC_NO_NBA_ALIAS").is_none() {
            let mut w = self.written_blocking().unwrap_or_else(|| written.clone());
            for (pre, v, _) in &self.direct {
                w.insert((pre.clone(), *v));
            }
            w
        } else {
            written.clone()
        };
        for (id, vd) in body.values.iter_enumerated() {
            let Op::Read(p) = &vd.op else { continue };
            let wide = self
                .d
                .types
                .bits_info(vd.ty)
                // (a fast body of a four-state unit holds four-state values as plain integers and limbs, so its
                // wide reads are in place like the two-state emitter's: lane v8-xtwin, `CARC_NO_XALIAS=1` = old)
                .is_some_and(|i| (!i.four_state || (xfast() && !no_xalias())) && i.width > 128);
            if !wide {
                continue;
            }
            if let Ok(Loc {
                root: Root::Field(pre, v, _),
                root_w,
                off: Off::Const(0),
                w,
                ..
            }) = self.resolve(p)
                && w == root_w
                && root_w > 128
                && !written_field.contains(&(pre.clone(), v))
                && self.vwd(id).is_ok_and(|(vw, _)| vw == w)
            {
                self.alias.insert(id, format!("{pre}.v{v}"));
            } else if xfast()
                && !no_xalias()
                && let Ok(Loc {
                    root: Root::QF(pre, v, _),
                    root_w,
                    off: Off::Const(0),
                    w,
                    ..
                }) = self.resolve(p)
                && w == root_w
                && root_w > 128
                && !written_field.contains(&(pre.clone(), v))
                && self.vwd(id).is_ok_and(|(vw, _)| vw == w)
            {
                // the value plane of a wide two-plane variable, a `[u64; K]` field of the state
                self.alias.insert(id, format!("{pre}.qv{v}"));
            } else if local_alias
                && let Ok(Loc {
                    root: Root::Local(n),
                    root_w,
                    off: Off::Const(0),
                    w,
                    ..
                }) = self.resolve(p)
                && w == root_w
                && root_w > 128
                && !wlocals.contains(&n)
                && self.vwd(id).is_ok_and(|(vw, _)| vw == w)
            {
                // a wide parameter or local nothing writes: every use reads it in place (a loop
                // over the 1 600 bits of a Keccak state copied 200 bytes per bit)
                self.alias.insert(id, n);
            }
        }
    }

    /// Resolve a place to its storage, offset and width.
    fn resolve(&mut self, p: &Place) -> Res<Loc> {
        let types = &self.d.types;
        Ok(match p {
            Place::Var(v) => self.var_loc(self.def, &self.st.clone(), *v)?,
            Place::Hier(h, v) => {
                if !matches!(h.root, HierRoot::Up(0)) {
                    return unsup("hierarchical reference upwards or from the top");
                }
                let mut def = self.def;
                let mut st = self.st.clone();
                for &k in &h.steps {
                    let Some(kd) = self.kids.get(&def).and_then(|c| c.get(k as usize)) else {
                        return unsup("hierarchical step to a missing child");
                    };
                    def = *kd;
                    let _ = write!(st, ".c{k}");
                }
                self.var_loc(def, &st, *v)?
            }
            Place::Local(l) => {
                let t = self.body.locals[*l].ty;
                if xfast() && self.d.types.bits_info(t).is_some_and(|i| i.four_state) {
                    // an automatic variable starts as X: fine when every read follows an assignment
                    let ok = self.ldef.get().unwrap_or_else(|| {
                        let ok = defn::locals_read_defined(self.d, self.body);
                        self.ldef.set(Some(ok));
                        ok
                    });
                    if !ok {
                        xbirth(|| {
                            "four-state local variable that may be read before it is assigned"
                                .into()
                        });
                    }
                }
                if self.qloc(t) {
                    // a four-state local of the four-state body is a `Q`
                    let w = self.d.types.bits_info(t).map_or(1, |i| i.width);
                    return Ok(Loc {
                        root: Root::QL(format!("l{}", l.index())),
                        root_w: w,
                        off: Off::Const(0),
                        w,
                        pty: Pty::T(t),
                    });
                }
                if self.wqloc(t) {
                    let w = self.d.types.bits_info(t).map_or(1, |i| i.width);
                    return Ok(Loc {
                        root: Root::WLocal(format!("l{}", l.index())),
                        root_w: w,
                        off: Off::Const(0),
                        w,
                        pty: Pty::T(t),
                    });
                }
                if matches!(self.d.types.get(t), Type::Unpacked { .. }) {
                    local_array_elem(self.d, t)?;
                    return Ok(Loc {
                        root: Root::LArr(format!("l{}", l.index()), Off::Const(0)),
                        root_w: 0,
                        off: Off::Const(0),
                        w: 0,
                        pty: Pty::T(t),
                    });
                }
                let (w, _) = wl_of(self.d, t)?;
                Loc {
                    root: Root::Local(format!("l{}", l.index())),
                    root_w: w,
                    off: Off::Const(0),
                    w,
                    pty: Pty::T(t),
                }
            }
            Place::Index(b, i) => {
                let mut l = self.resolve(b)?;
                let idx = self.index_of(*i)?;
                match l.pty {
                    Pty::Raw => {
                        self.nest_window(&mut l, idx, *i, 1)?;
                        l.pty = Pty::Raw;
                    }
                    Pty::T(t) => match types.get(t) {
                        Type::Unpacked { elem, range } => {
                            if let Root::PArr(decl, lin) = l.root.clone() {
                                let lin = lin_off(lin, i64::from(range.len()), upos(idx, range));
                                match types.get(*elem) {
                                    Type::Unpacked { .. } => l.w = 0,
                                    _ => {
                                        let ew = types.bits_info(*elem).map_or(1, |i| i.width);
                                        l.root_w = ew;
                                        l.w = ew;
                                    }
                                }
                                l.root = Root::PArr(decl, lin);
                                l.pty = Pty::T(*elem);
                                return Ok(l);
                            }
                            if let Root::LArr(name, lin) = l.root.clone() {
                                let lin = lin_off(lin, i64::from(range.len()), upos(idx, range));
                                match types.get(*elem) {
                                    Type::Unpacked { .. } => l.w = 0,
                                    _ => {
                                        // a four-state local array: its elements are two-plane fields, which the
                                        // four-state body reads and writes (`CARC_NO_QLARR_ELEM=1` keeps the
                                        // whole-array copies only); the fast body has no such access
                                        if types.bits_info(*elem).is_some_and(|i| i.four_state) {
                                            if !self.quad
                                                || xfast()
                                                || std::env::var_os("CARC_NO_QLARR_ELEM").is_some()
                                            {
                                                return unsup(
                                                    "element of a four-state local array",
                                                );
                                            }
                                            let ew = types.bits_info(*elem).map_or(1, |i| i.width);
                                            l.root = Root::QLElem(name, lin, ew);
                                            l.root_w = ew;
                                            l.w = ew;
                                            l.pty = Pty::T(*elem);
                                            return Ok(l);
                                        }
                                        let ew = types.bits_info(*elem).map_or(1, |i| i.width);
                                        l.root_w = ew;
                                        l.w = ew;
                                    }
                                }
                                l.root = Root::LArr(name, lin);
                                l.pty = Pty::T(*elem);
                                return Ok(l);
                            }
                            let Root::Arr(pre, v, o, lin) = l.root else {
                                return unsup("index into an unpacked non-array");
                            };
                            let lin = lin_off(lin, i64::from(range.len()), upos(idx, range));
                            match types.get(*elem) {
                                Type::Unpacked { .. } => {
                                    l.w = 0;
                                }
                                _ => {
                                    let ew = types.bits_info(*elem).map_or(1, |i| i.width);
                                    l.root_w = ew;
                                    l.w = ew;
                                }
                            }
                            l.root = Root::Arr(pre, v, o, lin);
                            l.pty = Pty::T(*elem);
                        }
                        Type::Bits {
                            view: Some(PackedView::Array { range, elem }),
                            ..
                        } => {
                            let ew = types.bits_info(*elem).map_or(1, |i| i.width);
                            let o = poff(idx, range.left, range.right, i64::from(ew));
                            l.off = l.off.add(o);
                            l.w = ew;
                            l.pty = Pty::T(*elem);
                        }
                        Type::Assoc { elem, .. } => {
                            let Root::Assoc(ptr, a, None) = l.root.clone() else {
                                return unsup("index into an associative array element");
                            };
                            let (kw, _) = self.key_of(*i, &a)?;
                            l.root = Root::Assoc(ptr, a, Some(kw));
                            l.root_w = a.ew;
                            l.w = a.ew;
                            l.pty = Pty::T(*elem);
                        }
                        Type::Bits { .. } => {
                            self.nest_window(&mut l, idx, *i, 1)?;
                            l.pty = Pty::Raw;
                        }
                        Type::Enum { .. } => {
                            self.nest_window(&mut l, idx, *i, 1)?;
                            l.pty = Pty::Raw;
                        }
                        other => return unsup(format!("index into {other:?}")),
                    },
                }
                l
            }
            Place::Slice(b, i, w, _) => {
                let mut l = self.resolve(b)?;
                let idx = self.index_of(*i)?;
                self.nest_window(&mut l, idx, *i, *w)?;
                l.pty = Pty::Raw;
                l
            }
            Place::Field(b, k) => {
                let mut l = self.resolve(b)?;
                let Pty::T(t) = l.pty else {
                    return unsup("field of an untyped place");
                };
                match types.get(t) {
                    Type::Bits {
                        view: Some(PackedView::Struct(fs) | PackedView::Union(fs)),
                        ..
                    } => {
                        let f = &fs[*k as usize];
                        let w = types.bits_info(f.ty).map_or(1, |i| i.width);
                        l.off = l.off.add(Off::Const(i64::from(f.lsb)));
                        l.w = w;
                        l.pty = Pty::T(f.ty);
                    }
                    other => return unsup(format!("field of {other:?}")),
                }
                l
            }
            other => return unsup(format!("place {other:?} in the static path")),
        })
    }

    /// The window `[idx +: w]` of the window `l` (the whole variable, or a part of it: an element of a packed array,
    /// a member of a packed struct, an earlier select). LRM 11.5.1: the bits of the new window outside the old one
    /// are not written and read X, they are not the neighbouring bits of the variable. A window inside the old one
    /// (provably, or at run time) is the sum of the offsets; a bit select outside it has no offset (`Off::Never`, or
    /// `None` at run time: a write is dropped, a read is X). A part select partly outside the old window is not
    /// clipped here but treated as wholly outside (residual: the interpreter clips it).
    fn nest_window(&self, l: &mut Loc, idx: Off, i: ValueId, w: u32) -> Res<()> {
        let whole = matches!(l.off, Off::Const(0)) && l.w == l.root_w;
        let w0 = l.w;
        let idx = if whole {
            idx
        } else {
            match idx {
                Off::Never => Off::Never,
                Off::Const(c) if c >= 0 && c + i64::from(w) <= i64::from(w0) => Off::Const(c),
                Off::Const(_) => Off::Never,
                Off::Dyn(e) => {
                    let inside = self.idx_within(i, w, w0)
                        || self.irange(i, 0).is_some_and(|(lo, hi)| {
                            lo >= 0 && hi + i128::from(w) <= i128::from(w0)
                        });
                    if inside {
                        Off::Dyn(e)
                    } else {
                        Off::Dyn(format!(
                            "(match {e} {{ Some(i) if i >= 0 && i + {w}i64 <= {w0}i64 => Some(i), _ => None }})"
                        ))
                    }
                }
            }
        };
        l.off = l.off.clone().add(idx);
        l.w = w;
        Ok(())
    }

    fn var_loc(&self, def: DefId, st: &str, v: VarId) -> Res<Loc> {
        let var = &self.d.defs[def].vars[v];
        if let Some(c) = param_value(self.d, def, v) {
            let (w, _) = w_of(self.d, var.ty)?;
            return Ok(Loc {
                root: Root::Const(c),
                root_w: w,
                off: Off::Const(0),
                w,
                pty: Pty::T(var.ty),
            });
        }
        if self.quad
            && !xfast()
            && let Some((decl, _)) = param_array_q(self.d, def, v)
        {
            // a parameter array of four-state elements: a `static` table of the two-plane elements, read as a
            // local array is (`Root::QLElem` elements)
            return Ok(Loc {
                root: Root::LArr(format!("(*{{ {decl} &A }})"), Off::Const(0)),
                root_w: 0,
                off: Off::Const(0),
                w: 0,
                pty: Pty::T(var.ty),
            });
        }
        if let Some(decl) = param_array(self.d, def, v) {
            return Ok(Loc {
                root: Root::PArr(decl, Off::Const(0)),
                root_w: 0,
                off: Off::Const(0),
                w: 0,
                pty: Pty::T(var.ty),
            });
        }
        if let Some(qw) = quad_arr(self.d, def, v) {
            // a two-plane array is read by the fast body through its value plane (the unit's entry
            // tests the unknown planes of the whole array, `xarr_unk_test`); writes have no fast body
            if !xfast() && !self.quad {
                return unsup("four-state value in the static path");
            }
            if xfast() && qw > MAX_QUAD && !(xarr_on() && xbit(v.index()).is_some()) {
                return unsup("array of wide four-state elements in the fast body");
            }
        }
        if nat_array(self.d, def, v).is_some() {
            return Ok(Loc {
                root: Root::Arr(st.to_string(), v.index(), def, Off::Const(0)),
                root_w: 0,
                off: Off::Const(0),
                w: 0,
                pty: Pty::T(var.ty),
            });
        }
        if let Some(a) = nat_assoc(self.d, def, v) {
            let ptr = match &self.assoc {
                AssocMode::Static => format!("{st}.am{}", v.index()),
                _ => return unsup("associative array in this emitter"),
            };
            return Ok(Loc {
                root: Root::Assoc(ptr, a, None),
                root_w: 0,
                off: Off::Const(0),
                w: 0,
                pty: Pty::T(var.ty),
            });
        }
        if let Some(qw) = quad_w(self.d, def, v) {
            if !self.quad && !xfast() {
                return unsup("four-state value in the static path");
            }
            return Ok(Loc {
                root: Root::QF(st.to_string(), v.index(), def),
                root_w: qw,
                off: Off::Const(0),
                w: qw,
                pty: Pty::T(var.ty),
            });
        }
        let Some(w) = nat_width(self.d, def, v) else {
            if self.quad
                && def == self.def
                && let Some(l) = self.cell_loc(v)
            {
                return Ok(l);
            }
            return unsup(format!(
                "variable `{}` is not a native field ({})",
                var.name.as_str(),
                not_native_cause(self.d, def, v)
            ));
        };
        Ok(Loc {
            root: Root::Field(st.to_string(), v.index(), def),
            root_w: w,
            off: Off::Const(0),
            w,
            pty: Pty::T(var.ty),
        })
    }

    /// The key of an associative-array element: a `u64` expression of the key width.
    fn key_of(&mut self, v: ValueId, a: &AssocInfo) -> Res<(String, ())> {
        if self.is_q(v) {
            return unsup("four-state associative-array key");
        }
        let (w, signed) = self.vw(v)?;
        if signed && w < a.kw {
            return unsup("narrow signed associative-array key");
        }
        let n = self.vn(v);
        let mask = if a.kw >= 64 {
            "u64::MAX".to_string()
        } else {
            format!("{:#x}u64", (1u64 << a.kw) - 1)
        };
        Ok((format!("((({n}) as u64) & {mask})"), ()))
    }

    /// The function index of the generated function's name (`f<def>_<function>`).
    fn fid_of_name(&self) -> &str {
        self.fname.rsplit('_').next().unwrap_or("0")
    }

    /// Index operand as an offset (a constant when known).
    fn index_of(&mut self, v: ValueId) -> Res<Off> {
        if self.is_q(v) {
            let (_, signed, _) = self.qinfo(v)?;
            return Ok(Off::Dyn(format!("{}.index({signed})", self.vn(v))));
        }
        let (w, signed) = self.vw(v)?;
        if let Some((c, _)) = self.consts.get(&v) {
            let x = if signed {
                let s = 128 - w;
                (((*c << s) as i128) >> s) as i64
            } else {
                match i64::try_from(*c) {
                    Ok(x) => x,
                    Err(_) => return Ok(Off::Never),
                }
            };
            return Ok(Off::Const(x));
        }
        let n = self.vn(v);
        Ok(Off::Dyn(if signed {
            if w <= 64 {
                format!("Some({} as i64)", sx(&n, w, 64))
            } else {
                format!("i64::try_from({}).ok()", sx(&n, w, 128))
            }
        } else if w <= 63 {
            format!("Some({n} as i64)")
        } else {
            format!("i64::try_from({n}).ok()")
        }))
    }

    /// Expression (type for `l.w`) reading the selected bits; out-of-range bits read 0.
    /// `Option<i64>` expression of an offset (`None` for a position outside every value).
    fn off_opt(off: &Off) -> Option<String> {
        match off {
            Off::Never => None,
            Off::Const(c) => Some(format!("Some({c}i64)")),
            Off::Dyn(e) => Some(e.clone()),
        }
    }

    /// The select of bits `[off +: w]` of `value` fused with the select that made `value`, when
    /// `value` is one (`selinfo`); records the result as a select of the same base.
    fn fuse_select(&mut self, vid: ValueId, value: ValueId, off2: &Off, w2: u32) -> Option<String> {
        if std::env::var_os("CARC_NO_SEL_FUSE").is_some() {
            return None;
        }
        let i = self.selinfo.get(&value)?.clone();
        let e2 = Self::off_opt(off2)?;
        let guard = format!(
            "({}) && matches!({e2}, Some(l2) if l2 >= 0 && l2 + {w2} <= {})",
            i.guard, i.w
        );
        let off = format!("ops::addo({}, {e2})", i.off);
        let at = |base: &str, rw: u32, o: &Off| {
            if rw > 128 {
                wide::sel_expr_w(base, rw, o, w2)
            } else {
                self.sel_expr(base, rw, o, w2)
            }
        };
        let fast = at(&i.base, i.rw, &Off::Dyn(off.clone()));
        let unf = at(&format!("{{ {} }}", i.unf), i.w, off2);
        let e = format!("(if {guard} {{ {fast} }} else {{ {unf} }})");
        self.selinfo.insert(
            vid,
            SelInfo {
                base: i.base,
                rw: i.rw,
                off,
                w: w2,
                guard,
                unf,
            },
        );
        Some(e)
    }

    fn sel_expr(&self, base: &str, root_w: u32, off: &Off, w: u32) -> String {
        match off {
            Off::Never => format!("0{}", ty(w)),
            Off::Const(l) => {
                if *l >= 0 && (*l as u64) + u64::from(w) <= u64::from(root_w) {
                    if *l == 0 && w == root_w {
                        return base.to_string();
                    }
                    let sh = if *l == 0 {
                        base.to_string()
                    } else {
                        format!("(({base}) >> {l})")
                    };
                    conv(&sh, root_w, w)
                } else if narrow_idx(root_w, w) {
                    format!("(selb64({base} as u64, {root_w}, {l}, {w}) as {})", ty(w))
                } else {
                    format!("(selb({base} as u128, {root_w}, {l}, {w}) as {})", ty(w))
                }
            }
            Off::Dyn(e) if narrow_idx(root_w, w) => format!(
                "(match {e} {{ Some(lb) => selb64({base} as u64, {root_w}, lb, {w}) as {}, None => 0 }})",
                ty(w)
            ),
            Off::Dyn(e) => format!(
                "(match {e} {{ Some(lb) => selb({base} as u128, {root_w}, lb, {w}) as {}, None => 0 }})",
                ty(w)
            ),
        }
    }

    fn root_expr(&self, r: &Root, shadow: bool) -> String {
        match r {
            Root::Field(p, v, _) => {
                if shadow {
                    format!("{p}.n{v}")
                } else {
                    format!("{p}.v{v}")
                }
            }
            Root::Local(n) => n.clone(),
            Root::Cell(_) => "CELL_MISUSE".to_string(),
            Root::QL(_) => "QLOCAL_MISUSE".to_string(),
            Root::QLElem(..) => "QLARR_MISUSE".to_string(),
            Root::WLocal(_) => "WQLOCAL_MISUSE".to_string(),
            Root::Assoc(..) => "ASSOC_MISUSE".to_string(),
            Root::QF(p, v, _) => {
                if shadow {
                    format!("{p}.n{v}")
                } else {
                    format!("{p}.v{v}")
                }
            }
            Root::Const(c) => lit(*c, 128),
            Root::Arr(p, v, _, off) => match off {
                Off::Never => "0".to_string(),
                Off::Const(i) => format!("{p}.v{v}[{i}]"),
                Off::Dyn(e) => {
                    format!("(match {e} {{ Some(p) => {p}.v{v}[p as usize], None => 0 }})")
                }
            },
            Root::LArr(n, off) => match off {
                Off::Never => "0".to_string(),
                Off::Const(i) => format!("{n}[{i}]"),
                Off::Dyn(e) => format!("(match {e} {{ Some(p) => {n}[p as usize], None => 0 }})"),
            },
            Root::PArr(decl, off) => match off {
                Off::Never => "0".to_string(),
                Off::Const(i) => format!("{{ {decl} A[{i}] }}"),
                Off::Dyn(e) => {
                    format!("(match {e} {{ Some(p) => {{ {decl} A[p as usize] }}, None => 0 }})")
                }
            },
        }
    }

    /// Is the location a whole (sub)array rather than an element or bits of one?
    fn whole_array(&self, l: &Loc) -> bool {
        matches!(l.root, Root::Arr(..) | Root::PArr(..) | Root::LArr(..))
            && matches!(l.pty, Pty::T(t) if matches!(self.d.types.get(t), Type::Unpacked { .. }))
    }

    /// Copy forwarding (`carc_schedule::fwd`): a static unit that reads the copy `b` of `a` reads `a`.
    /// A two-plane copy has the planes, the layout and the bitmap bit of its source (the copy unit
    /// stores both planes whole), so the same substitution holds: `CARC_NO_XFWD=1` (generation time)
    /// keeps the four-state reads of the copy.
    fn fwd_loc(&self, l: &mut Loc) {
        if self.proc.is_some() || (self.fwd.is_empty() && self.selfwd.is_empty()) {
            return;
        }
        self.fwd_loc_whole(l);
        // a read inside one segment of a select / extension / concatenation wire reads the source
        // (through every forwarding the source has)
        for _ in 0..8 {
            let v = match &l.root {
                Root::Field(pre, v, _) | Root::QF(pre, v, _) if *pre == self.st => *v,
                _ => break,
            };
            let Some(segs) = self.selfwd.get(&v) else {
                break;
            };
            let Off::Const(o) = l.off else { break };
            let (Ok(o), w) = (u32::try_from(o), l.w) else {
                break;
            };
            let Some(sg) = segs
                .iter()
                .find(|s| s.lo <= o && o.saturating_add(w) <= s.lo + s.len)
            else {
                break;
            };
            let src = VarId::new(sg.src);
            let Some(sw) = self
                .d
                .types
                .bits_info(self.d.defs[self.def].vars[src].ty)
                .map(|i| i.width)
            else {
                break;
            };
            let ok = match &l.root {
                Root::Field(..) => nat_width(self.d, self.def, src) == Some(sw),
                Root::QF(_, _, d) => {
                    quad_w(self.d, *d, src) == Some(sw) && xfwd_on() && !xfwd_unsafe()
                }
                _ => false,
            };
            if !ok {
                break;
            }
            match &mut l.root {
                Root::Field(_, x, _) | Root::QF(_, x, _) => *x = sg.src,
                _ => {}
            }
            l.root_w = sw;
            l.off = Off::Const(i64::from(o - sg.lo + sg.src_lo));
            self.fwd_loc_whole(l);
        }
    }

    fn fwd_loc_whole(&self, l: &mut Loc) {
        if self.fwd.is_empty() {
            return;
        }
        match &mut l.root {
            Root::Field(pre, v, _) if *pre == self.st => {
                if let Some(src) = self.fwd.get(v) {
                    *v = *src;
                }
            }
            Root::QF(pre, v, o) if *pre == self.st && xfwd_on() && !xfwd_unsafe() => {
                if let Some(&src) = self.fwd.get(v)
                    && quad_w(self.d, *o, VarId::new(src)) == Some(l.root_w)
                {
                    *v = src;
                }
            }
            _ => {}
        }
    }

    /// `resolve` of a place that is read (not written): the copy forwarding applies.
    fn resolve_rd(&mut self, p: &Place) -> Res<Loc> {
        let mut l = self.resolve(p)?;
        self.fwd_loc(&mut l);
        Ok(l)
    }

    fn read_place(&mut self, p: &Place, vw: u32) -> Res<String> {
        let l = self.resolve_rd(p)?;
        if self.whole_array(&l) {
            return unsup("whole unpacked array read");
        }
        if let Root::Assoc(ptr, a, key) = &l.root {
            let Some(key) = key else {
                return unsup("whole associative array read");
            };
            if l.w != a.ew || !matches!(l.off, Off::Const(0)) {
                return unsup("part select of an associative-array element");
            }
            let e = format!(
                "(dynv::assoc_get(unsafe {{ &*{ptr} }}, {key}, {}, {}) as {})",
                a.kw,
                a.ks,
                ty(a.ew)
            );
            return Ok(conv(&e, a.ew, vw));
        }
        if let Root::QF(pre, v, o) = &l.root
            && xfast()
        {
            // The fast body: every input is known, so the field is the value plane (a zero
            // unknown plane above it). A select outside the variable would read X: no fast body.
            self.rd.push((pre.clone(), *v, *o));
            self.note_rd();
            self.xq_select_ok(&l, p);
            xread(
                pre,
                *v,
                *o,
                match &l.off {
                    Off::Const(c) if *c >= 0 => XSpan::Bits(*c as u64, *c as u64 + u64::from(l.w)),
                    _ => XSpan::All,
                },
            );
            let qw = l.root_w;
            if qw > MAX_QUAD {
                let k = kw(qw);
                // the value plane is the field `qv<N>` (`[u64; K]` limbs)
                let e = if qw > 128 {
                    let sl = format!("{pre}.qv{v}[..{k}]");
                    if matches!(l.off, Off::Const(0)) && l.w == qw {
                        format!("{pre}.qv{v}")
                    } else {
                        wide::sel_expr_w(&sl, qw, &l.off, l.w)
                    }
                } else {
                    let base =
                        format!("(({pre}.qv{v}[0] as u128) | (({pre}.qv{v}[1] as u128) << 64))");
                    self.sel_expr(&base, qw, &l.off, l.w)
                };
                return Ok(conv(&e, l.w, vw));
            }
            let base = format!("({pre}.qv{v} as {})", ty(qw));
            let e = self.sel_expr(&base, qw, &l.off, l.w);
            return Ok(conv(&e, l.w, vw));
        }
        if let Root::Arr(pre, v, o, lin) = &l.root
            && xfast()
            && let Some(qw) = quad_arr(self.d, *o, VarId::new(*v))
        {
            // The fast body reads an element of a two-plane array through its value plane: the entry
            // of the unit proved the whole array known. An index that may lie outside the array
            // reads X (LRM 7.4.6), and a long array would make that entry test slow.
            let len = nat_array(self.d, *o, VarId::new(*v)).map_or(0, |a| a.len);
            // (an index that is a counter of a constant-bound loop, a masked value or a small unsigned one is proved
            // inside by `place_idx_safe`)
            if !matches!(lin, Off::Const(i) if *i >= 0 && (*i as usize) < len)
                && !self.place_idx_safe(p)
            {
                let cond = match lin {
                    Off::Dyn(e) => Some(format!(
                        "matches!({e}, Some(p) if p >= 0 && (p as usize) < {len})"
                    )),
                    _ => None,
                };
                self.xguard(cond, || {
                    format!(
                        "index of a four-state array that may lie outside it ({})",
                        match lin {
                            Off::Const(i) => format!("const {i} of {len}"),
                            Off::Dyn(_) => format!("dynamic, length {len}"),
                            Off::Never => format!("never, length {len}"),
                        }
                    )
                });
            }
            // (the entry tests the array's bit of the X-present bitmap, not its elements, when it has one)
            let has_bit = xarr_on() && pre == "s" && xbit(*v).is_some();
            if len > XARR_SCAN_MAX && !has_bit && !matches!(lin, Off::Const(_)) {
                xbirth(|| "four-state array too long for the entry test".into());
            }
            self.rd.push((pre.clone(), *v, *o));
            self.note_rd();
            self.xq_select_ok(&l, p);
            // lane v9-xcen: a read at a run-time index of an array with a bit in the bitmap, in a body that can leave for the
            // four-state body: the element is tested here, not the whole array at the entry. While the array's bit is clear no
            // element has an unknown bit; otherwise the element selected must be known and inside the array.
            let elem_chk = match (&self.bail, lin) {
                (Some(slow), Off::Dyn(e)) if has_bit && xarr_elem_on() => {
                    let k = kw(qw);
                    let known = if qw > MAX_QUAD {
                        format!("{pre}.v{v}[p as usize][{k}..].iter().all(|x| *x == 0)")
                    } else {
                        format!("(({pre}.v{v}[p as usize] >> {qw}) as u64) == 0")
                    };
                    let bit = xb_test(pre, *v).unwrap_or_else(|| "1u64".to_string());
                    if xarr_adapt_on()
                        && let Some(b) = xbit(*v)
                    {
                        // lane v9-dom: the reads that find a known element are counted, the ones that find an unknown one report
                        // (`xdh`): an array whose reads hit too often is guarded at the entry again
                        let _ = writeln!(
                            self.out,
                            "if {bit} != 0 {{ if matches!({e}, Some(p) if p >= 0 && (p as usize) < {len} && {known}) {{ {} }} else {{ xdh(s, {b}usize); {slow}(s); return; }} }}",
                            xd_save(b, "true")
                        );
                    } else {
                        let _ = writeln!(
                            self.out,
                            "if {bit} != 0 && !matches!({e}, Some(p) if p >= 0 && (p as usize) < {len} && {known}) {{ {slow}(s); return; }}"
                        );
                    }
                    true
                }
                _ => false,
            };
            xread(
                pre,
                *v,
                *o,
                match lin {
                    Off::Const(i) if *i >= 0 => XSpan::Elem(*i as usize),
                    _ if elem_chk => XSpan::Dyn,
                    _ => XSpan::All,
                },
            );
            if qw > MAX_QUAD {
                // an element of `[u64; 2K]` limbs: the fast body reads the `K` limbs of the value plane in place
                let k = kw(qw);
                let sl = match lin {
                    Off::Never => format!("[0u64; {k}]"),
                    Off::Const(i) => format!("{pre}.v{v}[{i}][..{k}]"),
                    Off::Dyn(e) => format!(
                        "(*match {e} {{ Some(p) => &{pre}.v{v}[p as usize][..{k}], None => &[0u64; {k}][..] }})"
                    ),
                };
                let e = if qw > 128 {
                    if matches!(l.off, Off::Const(0)) && l.w == qw {
                        format!("carcilator_rt::native::quad::w_head::<{k}>(&{sl})")
                    } else {
                        wide::sel_expr_w(&sl, qw, &l.off, l.w)
                    }
                } else {
                    let base = format!(
                        "{{ let sl = &{sl}; ((sl[0] as u128) | ((sl[1] as u128) << 64)) }}"
                    );
                    self.sel_expr(&base, qw, &l.off, l.w)
                };
                return Ok(conv(&e, l.w, vw));
            }
            let el = self.root_expr(&l.root, false);
            let base = format!(
                "(({el} & {}) as {})",
                lit(mask_u128(!0, qw), 2 * qw),
                ty(qw)
            );
            let e = self.sel_expr(&base, qw, &l.off, l.w);
            return Ok(conv(&e, l.w, vw));
        }
        if matches!(l.root, Root::QF(..)) && self.proc.is_some() && xspec_on() {
            // a typed process would read the unknown plane as 0: the general emitter keeps it
            return unsup("two-state read of a two-plane variable in a process");
        }
        if let Root::QF(..) = &l.root
            && l.root_w > MAX_QUAD
            && l.root_w <= quad::qmax()
            && vw <= quad::qmax()
            && l.w <= quad::qmax()
            && self.quad
        {
            // typed: the limbs are read in place, X and Z read 0
            let e = self.place_q(&l, vw, false)?;
            return Ok(format!(
                "({e}).known_v(){}",
                if vw > 128 { ".0" } else { "" }
            ));
        }
        if let Root::QF(..) = &l.root
            && l.root_w > MAX_QUAD
        {
            let e = self.place_wbv(&l, vw, false)?;
            return Ok(if vw > 128 {
                format!("carcilator_rt::native::quad::bv_arr::<{}>(&{e})", kw(vw))
            } else {
                format!("({}::from_bv(&{e}).known_v())", quad::qpath(vw))
            });
        }
        if matches!(l.root, Root::Cell(_) | Root::QF(..)) {
            let e = self.place_q(&l, vw, false)?;
            return Ok(format!("(({e}).known_v())"));
        }
        if let Root::Field(pre, v, o) | Root::Arr(pre, v, o, _) = &l.root {
            self.rd.push((pre.clone(), *v, *o));
            self.note_rd();
        }
        let base = match &l.root {
            Root::Const(c) => lit(*c, l.root_w),
            Root::Field(pre, v, _) if self.proc.is_some() && *pre == self.st => {
                match self.lazy.get(v) {
                    Some(src) => format!("{}{}", self.st, &src[1..]),
                    None => self.root_expr(&l.root, false),
                }
            }
            r => self.root_expr(r, false),
        };
        let e = self.sel_expr(&base, l.root_w, &l.off, l.w);
        Ok(conv(&e, l.w, vw))
    }

    /// A read of bits of a four-state variable that can lie outside it reads X (LRM 11.5.1): the fast
    /// body does not cover it.
    fn xq_select_ok(&mut self, l: &Loc, p: &Place) {
        let ok = match &l.off {
            Off::Const(o) => *o >= 0 && (*o as u64) + u64::from(l.w) <= u64::from(l.root_w),
            // `v[i]` / `v[i +: w]` of a plain vector with an unsigned index of so few bits that
            // it cannot reach past the end
            Off::Dyn(_) => self.place_idx_safe(p),
            Off::Never => false,
        };
        if !ok {
            let (w, rw) = (l.w, l.root_w);
            let cond = match &l.off {
                Off::Dyn(e) => Some(format!(
                    "matches!({e}, Some(lb) if lb >= 0 && lb + {w}i64 <= {rw}i64)"
                )),
                _ => None,
            };
            self.xguard(cond, || {
                "select of a four-state variable that may lie outside it".into()
            });
        }
    }

    /// Is the constant `v` used only as label items of switches (a wildcard pattern)? `CARC_NO_XLABEL=1`
    /// (generation time) keeps such a constant an X-birth.
    fn xconst_label_only(&self, v: ValueId) -> bool {
        if std::env::var_os("CARC_NO_XLABEL").is_some() {
            return false;
        }
        for blk in self.body.blocks.iter() {
            for &o in &blk.ops {
                let mut uses = false;
                self.body.values[o].op.operands(&mut |u| uses |= u == v);
                if uses {
                    return false;
                }
            }
        }
        let mut labels = 0;
        for blk in self.body.blocks.iter() {
            match &blk.term {
                Terminator::Switch { value, cases, .. } => {
                    if *value == v {
                        return false;
                    }
                    for (l, _) in cases {
                        for it in &l.items {
                            match it {
                                carc_ir::CaseItem::Value(i) if *i == v => labels += 1,
                                carc_ir::CaseItem::Range(a, b) if *a == v || *b == v => {
                                    return false;
                                }
                                _ => {}
                            }
                        }
                    }
                }
                t => {
                    let mut uses = false;
                    t.operands(&mut |u| uses |= u == v);
                    if uses {
                        return false;
                    }
                }
            }
        }
        labels > 0
    }

    /// Can the fast body leave for the four-state body at every operation that uses the X/Z constant `v`? Only operations (no
    /// terminator reads it) and not when `CARC_NO_XCONST_FAST=1` (lane v9-xconst, generation time). Registers the users.
    fn xconst_leave_at_use(&mut self, v: ValueId) -> bool {
        if std::env::var_os("CARC_NO_XCONST_FAST").is_some()
            || (self.bail.is_none() && std::env::var_os("CARC_XCONST_SYS").is_none())
        {
            // (a body that cannot leave, a unit that needs the context, gets a fast body for exact uses only with
            // `CARC_XCONST_SYS=1`: lane v9-xconst measured 276 assertion units of BlackParrot, whose X-present inputs
            // mispredict the guard, at +0.9 % instructions with it)
            return false;
        }
        // a switch may use it as a label item (a wildcard pattern: `case_cond` decides the match from the planes of the item) and
        // in no other way
        for blk in self.body.blocks.iter() {
            match &blk.term {
                Terminator::Switch { value, cases, .. } => {
                    if *value == v {
                        return false;
                    }
                    for (l, _) in cases {
                        for it in &l.items {
                            if matches!(it, carc_ir::CaseItem::Range(a, b) if *a == v || *b == v) {
                                return false;
                            }
                            // (`CARC_NO_XLABEL=1` keeps a constant that labels a switch an X-birth, for the A/B test)
                            if matches!(it, carc_ir::CaseItem::Value(i) if *i == v)
                                && std::env::var_os("CARC_NO_XLABEL").is_some()
                            {
                                return false;
                            }
                        }
                    }
                }
                t => {
                    let mut uses = false;
                    t.operands(&mut |u| uses |= u == v);
                    if uses {
                        return false;
                    }
                }
            }
        }
        let mut users = Vec::new();
        for (id, vd) in self.body.values.iter_enumerated() {
            let mut uses = false;
            vd.op.operands(&mut |u| uses |= u == v);
            if uses {
                users.push(id);
            }
        }
        // a body that cannot leave needs a use that is exact
        if self.bail.is_none() {
            for id in &users {
                let vd = self.body.values[*id].clone();
                if !self.xconst_exact(*id, &vd, false).unwrap_or(false) {
                    return false;
                }
            }
        } else {
            // a use that leaves on every run (every path from the entry to a return passes through its block) makes the fast
            // body a wasted prefix of the four-state body: no fast body then
            for id in &users {
                let vd = self.body.values[*id].clone();
                if !self.xconst_exact(*id, &vd, false).unwrap_or(false)
                    && self.block_always_reached(*id)
                {
                    return false;
                }
            }
        }
        self.xk.insert(v);
        self.xk_users.extend(users.iter().copied());
        self.xk_pending.extend(users);
        true
    }

    /// Does every run of the body reach the block of the operation `op`? (Every path from the entry to a terminator that
    /// leaves the body passes through it; conservative: false for a very large body.)
    fn block_always_reached(&self, op: ValueId) -> bool {
        let body = self.body;
        let Some(target) = body
            .blocks
            .iter_enumerated()
            .find_map(|(b, blk)| blk.ops.contains(&op).then_some(b))
        else {
            return false;
        };
        if body.blocks.len() > 600 {
            return false;
        }
        if target == body.entry {
            return true;
        }
        // reachable exits without passing through `target`
        let mut seen = vec![false; body.blocks.len()];
        let mut stack = vec![body.entry];
        while let Some(b) = stack.pop() {
            if b == target || std::mem::replace(&mut seen[b.index()], true) {
                continue;
            }
            let t = &body.blocks[b].term;
            let succ = t.successors();
            // (a jump back to the entry is the end of a process iteration)
            if succ.is_empty() || (b != body.entry && succ.contains(&body.entry)) {
                return false;
            }
            stack.extend(succ);
        }
        true
    }

    /// Is `v` a constant with X or Z bits (of at most 128 bits)? The value of the body, not the emission state.
    fn is_xconst(&self, v: ValueId) -> bool {
        let vd = &self.body.values[v];
        matches!(&vd.op, Op::Const(Const::Bits(b)) if b.unknown.iter().any(|u| *u != 0))
            && self
                .d
                .types
                .bits_info(vd.ty)
                .is_some_and(|i| i.four_state && (1..=128).contains(&i.width))
    }

    /// The `(value, unknown, width)` of the constant `v` with X or Z bits.
    fn xconst_bits(&self, v: ValueId) -> Option<(u128, u128, u32)> {
        let vd = &self.body.values[v];
        let (Op::Const(Const::Bits(b)), Some(i)) = (&vd.op, self.d.types.bits_info(vd.ty)) else {
            return None;
        };
        Some((
            mask_u128(const_u128(&b.value), i.width),
            mask_u128(const_u128(&b.unknown), i.width),
            i.width,
        ))
    }

    /// The operation `vd` uses a constant with X or Z bits and the fast body knows its result without leaving: `a === c` is 0 and
    /// `a !== c` is 1 for a known `a` (LRM 11.4.6), `a ==? c` takes the X and Z bits of `c` as wildcards, `a inside {.., c, ..}`
    /// the same (`case_cond`). With `emit` the result of a comparison is set (`Ok(true)`: emitted); an `inside` is emitted as
    /// any other. `Ok(false)`: the use leaves.
    fn xconst_exact(&mut self, vid: ValueId, vd: &ValueDef, emit: bool) -> Res<bool> {
        use carc_ir::BinOp as B;
        match &vd.op {
            Op::Inside(v, items) => Ok(!self.is_xconst(*v)
                && items.iter().all(|it| match it {
                    carc_ir::InsideItem::Value(_) => true,
                    carc_ir::InsideItem::Range(a, b) => !self.is_xconst(*a) && !self.is_xconst(*b),
                })),
            Op::Bin(op @ (B::CaseEq | B::CaseNe), a, b)
                if self.is_xconst(*a) != self.is_xconst(*b) =>
            {
                if emit {
                    let (w, _) = w_of(self.d, vd.ty)?;
                    self.set(vid, &lit(u128::from(*op == B::CaseNe), w));
                }
                Ok(true)
            }
            Op::Bin(op @ (B::WildEq | B::WildNe), a, b)
                if !self.is_xconst(*a) && self.is_xconst(*b) =>
            {
                let (w, _) = w_of(self.d, vd.ty)?;
                let (wa, _) = self.vw(*a)?;
                let Some((cv, cu, cw)) = self.xconst_bits(*b) else {
                    return Ok(false);
                };
                if wa != cw {
                    return Ok(false);
                }
                if emit {
                    let cmp = if *op == B::WildEq { "==" } else { "!=" };
                    let e = format!(
                        "((({} ^ {}) & {}) {cmp} 0)",
                        self.vn(*a),
                        lit(cv & !cu, cw),
                        lit(mask_u128(!0, cw) & !cu, cw)
                    );
                    self.set(vid, &conv(&format!("({e} as u8)"), 1, w));
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// The kinds of operation (and terminator) that use the value `v`, for the generation log.
    fn xconst_users(&self, v: ValueId) -> String {
        let mut k: Vec<String> = Vec::new();
        let head = |s: String| s.split(['(', ' ', '{']).next().unwrap_or("").to_string();
        for vd in self.body.values.iter() {
            let mut uses = false;
            vd.op.operands(&mut |u| uses |= u == v);
            if uses {
                k.push(head(format!("{:?}", vd.op)));
            }
        }
        for blk in self.body.blocks.iter() {
            let mut uses = false;
            blk.term.operands(&mut |u| uses |= u == v);
            if uses {
                k.push(head(format!("{:?}", blk.term)));
            }
        }
        k.sort();
        k.dedup();
        k.join(",")
    }

    /// Is the constant `v` used only as one arm of `?:` operations whose condition and other arm
    /// are not that constant?
    fn xconst_mux_only(&self, v: ValueId) -> bool {
        let mut users = 0;
        for vd in self.body.values.iter() {
            let mut uses = false;
            vd.op.operands(&mut |u| uses |= u == v);
            if !uses {
                continue;
            }
            users += 1;
            match &vd.op {
                Op::Mux(c, a, b)
                    if *c != v
                        && (*a == v) != (*b == v)
                        && self
                            .d
                            .types
                            .bits_info(self.body.values[*c].ty)
                            .is_some_and(|i| i.width <= 128) => {}
                _ => return false,
            }
        }
        users > 0
    }

    /// The inclusive range of values the integer value `v` (of at most 64 bits, signed or
    /// not) can take, when it can be bounded: a constant, an extension or cast whose source fits
    /// the target, a sum, difference or product that cannot wrap, a mask by a non-negative
    /// constant, a value of the type's own range otherwise.
    fn irange(&self, v: ValueId, depth: u32) -> Option<(i128, i128)> {
        let vd = &self.body.values[v];
        let info = self.d.types.bits_info(vd.ty)?;
        if info.width == 0 || info.width > 64 {
            return None;
        }
        let w = info.width;
        let ty_range = if info.signed {
            (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1)
        } else {
            (0, (1i128 << w) - 1)
        };
        if depth > 8 {
            return Some(ty_range);
        }
        let fit = |r: Option<(i128, i128)>| match r {
            Some((lo, hi)) if lo >= ty_range.0 && hi <= ty_range.1 => (lo, hi),
            _ => ty_range,
        };
        let sub = |a: &ValueId| self.irange(*a, depth + 1);
        Some(match &vd.op {
            Op::Const(Const::Bits(b)) if b.unknown.iter().all(|u| *u == 0) => {
                let raw = mask_u128(const_u128(&b.value), w) as i128;
                let c = if info.signed && raw >= (1i128 << (w - 1)) {
                    raw - (1i128 << w)
                } else {
                    raw
                };
                (c, c)
            }
            _ if self.consts.contains_key(&v) => {
                let (c, _) = self.consts[&v];
                let raw = (c & mask_u128(!0, w)) as i128;
                let c = if info.signed && raw >= (1i128 << (w - 1)) {
                    raw - (1i128 << w)
                } else {
                    raw
                };
                (c, c)
            }
            Op::ZExt(a) | Op::Cast(a) | Op::SExt(a) => fit(sub(a)),
            Op::Concat(vs) => {
                // the first part is the most significant; every part is a non-negative field
                let mut lo = 0i128;
                let mut hi = 0i128;
                let mut sh = 0u32;
                let mut ok = true;
                for p in vs.iter().rev() {
                    let pw = self
                        .d
                        .types
                        .bits_info(self.body.values[*p].ty)
                        .map_or(0, |i| i.width);
                    match self.irange(*p, depth + 1) {
                        Some((l, h)) if l >= 0 && pw > 0 && sh + pw <= 64 => {
                            lo += l << sh;
                            hi += h << sh;
                        }
                        _ => ok = false,
                    }
                    sh += pw;
                }
                if ok { fit(Some((lo, hi))) } else { ty_range }
            }
            Op::Bin(carc_ir::BinOp::Add, a, b) => match (sub(a), sub(b)) {
                (Some((l1, h1)), Some((l2, h2))) => fit(Some((l1 + l2, h1 + h2))),
                _ => ty_range,
            },
            Op::Bin(carc_ir::BinOp::Sub, a, b) => match (sub(a), sub(b)) {
                (Some((l1, h1)), Some((l2, h2))) => fit(Some((l1 - h2, h1 - l2))),
                _ => ty_range,
            },
            Op::Bin(carc_ir::BinOp::Mul, a, b) => match (sub(a), sub(b)) {
                (Some((l1, h1)), Some((l2, h2))) => {
                    let ps = [l1 * l2, l1 * h2, h1 * l2, h1 * h2];
                    fit(Some((
                        ps.into_iter().min().unwrap_or(0),
                        ps.into_iter().max().unwrap_or(0),
                    )))
                }
                _ => ty_range,
            },
            Op::Bin(carc_ir::BinOp::And, a, b) => {
                // a mask by a non-negative constant bounds the result
                let hi = [sub(a), sub(b)]
                    .into_iter()
                    .flatten()
                    .filter(|r| r.0 >= 0)
                    .map(|r| r.1)
                    .min();
                match hi {
                    Some(h) => fit(Some((0, h))),
                    None => ty_range,
                }
            }
            // a read of a counter of a constant-bound loop (`loopr.rs`), where the block is inside the loop
            Op::Read(Place::Local(_)) => {
                let lr = self
                    .loopr
                    .get_or_init(|| crate::loopr::analyse(self.body, &self.d.types));
                fit(lr.range(v, self.cur_blk))
            }
            _ => ty_range,
        })
    }

    /// Does the index value `i` always lie in `lo..=hi`?
    fn idx_in(&self, i: ValueId, lo: i64, hi: i64) -> bool {
        self.irange(i, 0)
            .is_some_and(|(a, b)| a >= i128::from(lo) && b <= i128::from(hi))
    }

    /// Does every run-time index of the place (an array element, a packed element, a bit or part
    /// select, at any depth) provably lie inside what it indexes? Then a read of it never makes X
    /// from an out-of-range select (LRM 11.5.1, 7.4.6): the fast body may do it.
    fn place_idx_safe(&mut self, p: &Place) -> bool {
        match p {
            Place::Var(_) | Place::Local(_) | Place::Hier(..) | Place::Pkg(..) => true,
            Place::Field(b, _) => self.place_idx_safe(b),
            Place::Index(b, i) => {
                if !self.place_idx_safe(b) {
                    return false;
                }
                let Ok(l) = self.resolve(b) else {
                    return false;
                };
                let Pty::T(t) = l.pty else {
                    return false;
                };
                let types = &self.d.types;
                let bound = |r: &carc_ir::Range| {
                    (
                        i64::from(r.left.min(r.right)),
                        i64::from(r.left.max(r.right)),
                    )
                };
                match types.get(t) {
                    Type::Unpacked { range, .. } => {
                        let (lo, hi) = bound(range);
                        self.idx_in(*i, lo, hi)
                    }
                    Type::Bits {
                        view: Some(PackedView::Array { range, .. }),
                        ..
                    } => {
                        let (lo, hi) = bound(range);
                        self.idx_in(*i, lo, hi)
                    }
                    // a bit of a plain vector declared `[w-1:0]`
                    Type::Bits { view: None, .. } => self.idx_in(*i, 0, i64::from(l.w) - 1),
                    _ => false,
                }
            }
            Place::Slice(b, i, w, _) => {
                if !self.place_idx_safe(b) {
                    return false;
                }
                let Ok(l) = self.resolve(b) else {
                    return false;
                };
                match self.irange(*i, 0) {
                    Some((lo, hi)) => lo >= 0 && hi + i128::from(*w) <= i128::from(l.w),
                    None => false,
                }
            }
            _ => false,
        }
    }

    /// Does the unsigned index value `i` stay below `len - w + 1`, whatever its value?
    fn idx_within(&self, i: ValueId, w: u32, len: u32) -> bool {
        match self.d.types.bits_info(self.body.values[i].ty) {
            Some(b) if !b.signed && b.width <= 31 => {
                (1u64 << b.width) - 1 + u64::from(w) <= u64::from(len)
            }
            _ => false,
        }
    }

    /// The fast body stores `val` into a native two-plane variable: its value plane and a zero
    /// unknown plane (whole variable), or bits of it with their unknown-plane bits cleared (partial).
    /// An out-of-range partial write is ignored.
    #[allow(clippy::too_many_arguments)]
    /// The statement putting the forced bits of the forced two-plane variable `pre.v<v>` back after a store
    /// (empty for a variable that is not forced; a non-blocking store to a shadow is fixed by the commit
    /// pass, one in place by the store itself). A variable held in a local cannot take a force mask.
    pub(super) fn qforce_fix(
        &self,
        pre: &str,
        v: usize,
        o: DefId,
        qw: u32,
        nba: bool,
    ) -> Res<String> {
        if !is_forced_native(o.index(), v) {
            return Ok(String::new());
        }
        if self.sunk.contains(&(pre.to_string(), v)) {
            return unsup("write of a forced variable held in a local");
        }
        if nba && std::env::var_os("CARC_NO_FORCE_NBA").is_some() {
            return unsup("non-blocking write of a forced variable");
        }
        let is_direct = nba && self.direct.iter().any(|(p, i, _)| p == pre && *i == v);
        Ok(if nba && !is_direct {
            String::new()
        } else {
            force_fix_q(pre, 'v', v, qw)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn store_qk(
        &mut self,
        pre: &str,
        v: usize,
        o: DefId,
        l: &Loc,
        val: &str,
        vw: u32,
        nba: bool,
    ) -> Res<String> {
        let mut st = self.store_qk_plain(pre, v, o, l, val, vw, nba)?;
        let fix = self.qforce_fix(pre, v, o, l.root_w, nba)?;
        if is_forced_native(o.index(), v) {
            // the forced bits put back may be unknown whatever the stored value was: a body that took its
            // inputs as known cannot say what a later read of the variable sees
            xbirth(|| "stores a forced two-plane variable".into());
        }
        st.push_str(&fix);
        Ok(st)
    }

    #[allow(clippy::too_many_arguments)]
    fn store_qk_plain(
        &mut self,
        pre: &str,
        v: usize,
        o: DefId,
        l: &Loc,
        val: &str,
        vw: u32,
        nba: bool,
    ) -> Res<String> {
        if self.proc.is_some() || (nba && self.fsig.is_some()) {
            return unsup("four-state variable stored by a process or function");
        }
        // a target stored in place (`plan_dq`): a blocking store of the planes
        let nba = nba && !self.qin.contains(&(pre.to_string(), v));
        let (qw, w) = (l.root_w, l.w);
        let phys = qf_phys(qw);
        let whole = matches!(l.off, Off::Const(0)) && w == qw;
        let loff = clip_off(&l.off, w, qw);
        let wnba = nba && !self.qloc.contains(&(pre.to_string(), v));
        self.wr
            .push((pre.to_string(), v, o, wnba, self.multi || !whole));
        if nba && !wnba && whole && !self.quad {
            // a target the unit reads and stores in place at its returns: the value goes to a local, the reads see the old value
            let t = ty(qw);
            return Ok(format!(
                "lv{v} = ({}) as {t}; lw{v} = true;\n",
                conv(val, vw, w)
            ));
        }
        let x = self.root_expr(&l.root, nba);
        if !nba {
            // the planes of the variable: the value plane takes the value, the unknown bits written clear
            return Ok(Self::store_qk_split(pre, v, qw, &loff, w, val, vw));
        }
        if nshadow_split(qw) && xbit(v).is_some() {
            return Ok(Self::store_qk_nshadow(pre, v, qw, &loff, w, val, vw));
        }
        if qw > MAX_QUAD {
            return Ok(Self::store_qk_wide(
                &format!("{x}[..{}]", kw(qw)),
                &format!("{x}[{}..]", kw(qw)),
                qw,
                &loff,
                w,
                val,
                vw,
                None,
            ));
        }
        let nv = conv(val, vw, w);
        let t = ty(phys);
        // the written bits become known: their unknown-plane bits are cleared with the value bits
        Ok(match &loff {
            _ if whole => format!("{x} = ({nv}) as {t};\n"),
            Off::Never => String::new(),
            Off::Const(c) if *c < 0 || (*c as u64) + u64::from(w) > u64::from(qw) => String::new(),
            Off::Const(c) => {
                let m = mask_u128(!0, w) << c;
                let m2 = m | (m << qw);
                format!(
                    "{x} = ({x} & !{}) | (({nv} as {t}) << {c});\n",
                    lit(m2, phys)
                )
            }
            Off::Dyn(e) => {
                let m = mask_u128(!0, w);
                format!(
                    "if let Some(lb) = {e} {{ if lb >= 0 && lb + {w}i64 <= {qw}i64 {{ let m = (({}) as {t}) << lb; {x} = ({x} & !(m | (m << {qw}))) | (({nv} as {t}) << lb); }} else {{ let mk = setb(0, {qw}, lb, {w}, {m}u128) as {t}; let nvc = setb(0, {qw}, lb, {w}, ({nv}) as u128) as {t}; {x} = ({x} & !(mk | (mk << {qw}))) | nvc; }} }}\n",
                    lit(m, phys)
                )
            }
        })
    }

    /// [`Fast::store_qk`] of a non-blocking store into the shadow planes `nv<v>` and `nx<v>` (`qw <= MAX_QUAD`): the
    /// value plane takes the value; the unknown plane is touched only when the `nb` bit says it may be non-zero.
    fn store_qk_nshadow(
        pre: &str,
        v: usize,
        qw: u32,
        off: &Off,
        w: u32,
        val: &str,
        vw: u32,
    ) -> String {
        let (vf, xf) = (format!("{pre}.nv{v}"), format!("{pre}.nx{v}"));
        let g = nb_gate(pre, v).unwrap_or_else(|| "true".to_string());
        let sync = nb_sync(pre, v);
        let nv = conv(val, vw, w);
        let t = ty(qw);
        // (the shadow-X check is marked so that a clocked arm whose guard tests the `nb` bit of `v` can drop it: `strip_nbmarks`)
        let (xs, xe) = (format!("{NBMARK}{v}*/"), NBEND);
        match off {
            Off::Const(0) if w == qw => {
                format!("{vf} = ({nv}) as {t}; {xs}if {g} {{ {xf} = 0; {sync} }}{xe}\n")
            }
            Off::Never => String::new(),
            Off::Const(c) if *c < 0 || (*c as u64) + u64::from(w) > u64::from(qw) => String::new(),
            Off::Const(c) => {
                let m = lit(mask_u128(!0, w) << c, qw);
                format!(
                    "{vf} = ({vf} & !{m}) | (({nv} as {t}) << {c}); {xs}if {g} {{ {xf} &= !{m}; {sync} }}{xe}\n"
                )
            }
            Off::Dyn(e) => {
                let m = mask_u128(!0, w);
                format!(
                    "if let Some(lb) = {e} {{ if lb >= 0 && lb + {w}i64 <= {qw}i64 {{ let m = (({}) as {t}) << lb; {vf} = ({vf} & !m) | (({nv} as {t}) << lb); if {g} {{ {xf} &= !m; {sync} }} }} else {{ let m = setb(0, {qw}, lb, {w}, {m}u128) as {t}; {vf} = ({vf} & !m) | (setb(0, {qw}, lb, {w}, ({nv}) as u128) as {t}); if {g} {{ {xf} &= !m; {sync} }} }} }}\n",
                    lit(m, qw)
                )
            }
        }
    }

    /// [`Fast::store_qk`] of a blocking store into the planes `qv<v>` and `qx<v>` of the variable `v` of `pre`.
    fn store_qk_split(
        pre: &str,
        v: usize,
        qw: u32,
        off: &Off,
        w: u32,
        val: &str,
        vw: u32,
    ) -> String {
        let (vf, xf) = (format!("{pre}.qv{v}"), format!("{pre}.qx{v}"));
        if qw > MAX_QUAD {
            return Self::store_qk_wide(&vf, &xf, qw, off, w, val, vw, Some((pre, v)));
        }
        let nv = conv(val, vw, w);
        let t = ty(qw);
        match off {
            Off::Const(0) if w == qw => format!(
                "{vf} = ({nv}) as {t}; {}\n",
                xb_known_store(pre, v, qw, true, &format!("{xf} = 0;"))
            ),
            Off::Never => String::new(),
            Off::Const(c) if *c < 0 || (*c as u64) + u64::from(w) > u64::from(qw) => String::new(),
            Off::Const(c) => {
                let m = lit(mask_u128(!0, w) << c, qw);
                format!(
                    "{vf} = ({vf} & !{m}) | (({nv} as {t}) << {c}); {}\n",
                    xb_known_store(pre, v, qw, false, &format!("{xf} &= !{m};"))
                )
            }
            Off::Dyn(e) => {
                let m = mask_u128(!0, w);
                format!(
                    "if let Some(lb) = {e} {{ if lb >= 0 && lb + {w}i64 <= {qw}i64 {{ let m = (({}) as {t}) << lb; {vf} = ({vf} & !m) | (({nv} as {t}) << lb); {} }} else {{ let m = setb(0, {qw}, lb, {w}, {m}u128) as {t}; {vf} = ({vf} & !m) | (setb(0, {qw}, lb, {w}, ({nv}) as u128) as {t}); {} }} }}\n",
                    lit(m, qw),
                    xb_known_store(pre, v, qw, false, &format!("{xf} &= !m;")),
                    xb_known_store(pre, v, qw, false, &format!("{xf} &= !m;"))
                )
            }
        }
    }

    /// [`Fast::store_qk`] for a wide two-plane field `x` (`[u64; 2K]`): the value limbs take the
    /// value, the unknown limbs of the written bits become zero.
    #[allow(clippy::too_many_arguments)]
    fn store_qk_wide(
        vp: &str,
        up: &str,
        qw: u32,
        off: &Off,
        w: u32,
        val: &str,
        vw: u32,
        // the struct and variable of a split field: the unknown limbs are written only when the bitmap says
        // they may be non-zero, and the bit follows
        split: Option<(&str, usize)>,
    ) -> String {
        let nv = conv(val, vw, w);
        let arr = |n: &str| {
            if w > 128 {
                n.to_string()
            } else {
                format!("w_from::<{}>(({n}) as u128)", kw(w))
            }
        };
        let xput = |o: &str| {
            let body = if w <= 128 {
                format!("w_put(&mut {up}, {qw}, {o}, {w}, 0);")
            } else {
                format!("w_ins(&mut {up}, {qw}, {o}, {w}, &[0u64; {}]);", kw(w))
            };
            match split {
                Some((pre, v)) => xb_known_store(pre, v, qw, false, &body),
                None => body,
            }
        };
        let vput = |o: &str| {
            if w <= 128 {
                format!("w_put(&mut {vp}, {qw}, {o}, {w}, ({nv}) as u128);")
            } else {
                format!("w_ins(&mut {vp}, {qw}, {o}, {w}, &{});", arr(&nv))
            }
        };
        let put = |o: &str| format!("{} {}", vput(o), xput(o));
        match off {
            Off::Never => String::new(),
            Off::Const(0) if w == qw => {
                let xz = match split {
                    Some((pre, v)) => xb_known_store(pre, v, qw, true, &format!("{up}.fill(0);")),
                    None => format!("{up}.fill(0);"),
                };
                if split.is_some() {
                    // (a whole-variable store of a split variable is an array assignment: `copy_from_slice` is a
                    // call and a libc `memcpy`)
                    format!("{{ {vp} = {}; {xz} }}\n", arr(&nv))
                } else {
                    format!("{{ {vp}.copy_from_slice(&{}); {xz} }}\n", arr(&nv))
                }
            }
            Off::Const(c) if *c < 0 || (*c as u64) + u64::from(w) > u64::from(qw) => String::new(),
            Off::Const(c) => format!("{{ {} }}\n", put(&c.to_string())),
            // `w_put` / `w_ins` write the bits inside the variable and ignore the others (LRM 11.5.1)
            Off::Dyn(e) => format!("if let Some(lb) = {e} {{ {} }}\n", put("lb")),
        }
    }

    /// Does the place resolve to a wide (more than [`MAX_QUAD`] bits) two-plane variable?
    pub(super) fn wide_qf_place(&mut self, p: &Place) -> bool {
        match self.resolve(p) {
            Ok(Loc {
                root: Root::QF(..),
                root_w,
                ..
            }) => root_w > MAX_QUAD,
            // an element of an array of wide two-plane elements
            Ok(Loc {
                root: Root::Arr(_, v, o, _),
                ..
            }) => quad_arr(self.d, o, VarId::new(v)).is_some_and(|qw| qw > MAX_QUAD),
            Ok(Loc {
                root: Root::QLElem(_, _, qw),
                ..
            }) => qw > MAX_QUAD,
            _ => false,
        }
    }

    /// Does the place resolve to a two-plane variable?
    pub(super) fn qf_place(&mut self, p: &Place) -> bool {
        if let Place::Concat(ps) = p {
            return ps.iter().any(|q| self.qf_place(q));
        }
        matches!(
            self.resolve(p),
            Ok(Loc {
                root: Root::QF(..),
                ..
            })
        )
    }

    /// Does the place resolve to a four-state local or local-array element of more than 128 bits, held as a `Qn`
    /// of at most [`quad::QMAX`] bits (lane v9-xarrf: such a place used to take the two-state wide path, which
    /// refuses a four-state value; `CARC_NO_WIDE_QL=1` restores it)?
    pub(super) fn wide_ql_place(&mut self, p: &Place) -> bool {
        if std::env::var_os("CARC_NO_WIDE_QL").is_some() {
            return false;
        }
        match self.resolve(p) {
            Ok(Loc {
                root: Root::QL(..),
                root_w,
                ..
            }) => root_w > 128 && root_w <= quad::qmax(),
            Ok(Loc {
                root: Root::QLElem(..) | Root::WLocal(..),
                ..
            }) => true,
            _ => false,
        }
    }

    /// Is the place (or a part of an lvalue concatenation) a four-state local held as a `Qn`?
    pub(super) fn ql_place(&mut self, p: &Place) -> bool {
        if let Place::Concat(ps) = p {
            return ps.iter().any(|q| self.ql_place(q));
        }
        match self.resolve(p) {
            Ok(Loc {
                root: Root::QL(..), ..
            }) => true,
            // an element of a two-plane array is stored like a two-plane variable
            Ok(Loc {
                root: Root::Arr(_, v, o, _),
                ..
            }) => quad_arr(self.d, o, VarId::new(v)).is_some(),
            // ... and so is an element of a four-state local array
            Ok(Loc {
                root: Root::QLElem(..),
                ..
            }) => true,
            _ => false,
        }
    }

    /// A part select `[i +: w]` (`w > 1`) of a window that is a part of its variable (an element of a packed array, a
    /// member of a packed struct, an earlier select) and may lie partly outside that window: LRM 11.5.1 writes the
    /// bits inside it. `None` for the other places (a window provably inside, a bit select, a whole variable).
    fn nested_clip(&mut self, p: &Place) -> Res<Option<Clip>> {
        let Place::Slice(b, i, w, _) = p else {
            return Ok(None);
        };
        if *w < 2 || !matches!(**b, Place::Slice(..) | Place::Field(..) | Place::Index(..)) {
            return Ok(None);
        }
        let base = self.resolve(b)?;
        if matches!(base.off, Off::Const(0)) && base.w == base.root_w {
            return Ok(None);
        }
        let (w0, w) = (base.w, *w);
        let idx = self.index_of(*i)?;
        let inside = match &idx {
            Off::Const(c) => *c >= 0 && *c + i64::from(w) <= i64::from(w0),
            Off::Never => true,
            Off::Dyn(_) => {
                self.idx_within(*i, w, w0)
                    || self
                        .irange(*i, 0)
                        .is_some_and(|(lo, hi)| lo >= 0 && hi + i128::from(w) <= i128::from(w0))
            }
        };
        Ok((!inside).then_some(Clip { base, idx, w, w0 }))
    }

    /// The store of `value` into a [`Clip`]ped place: the whole select when it is inside the window (the store of
    /// `write_store_plain`), else one single-bit store per bit of the select that is inside.
    fn write_store(&mut self, place: &Place, value: ValueId, nba: bool) -> Res<()> {
        let Some(cl) = self.nested_clip(place)? else {
            return self.write_store_plain(place, value, nba);
        };
        let (w, w0) = (cl.w, cl.w0);
        if w > 128 || self.is_wq(value) {
            return unsup(
                "part select of a select that may be partly outside the first, wider than 128 bits",
            );
        }
        let bit_off = match &cl.idx {
            Off::Never => return Ok(()),
            Off::Const(c) => Off::Dyn(format!(
                "(if {c}i64 + kk >= 0 && {c}i64 + kk < {w0}i64 {{ Some({c}i64 + kk) }} else {{ None }})"
            )),
            Off::Dyn(e) => Off::Dyn(format!(
                "(match {e} {{ Some(i) if i + kk >= 0 && i + kk < {w0}i64 => Some(i + kk), _ => None }})"
            )),
        };
        let mut bl = cl.base.clone();
        bl.off = bl.off.clone().add(bit_off);
        bl.w = 1;
        bl.pty = Pty::Raw;
        let isq = self.is_q(value);
        let vn = self.vn(value);
        let known = if isq {
            format!("{vn}.known_v()")
        } else {
            vn.clone()
        };
        let bit = format!("(((({known}) as u128) >> kk) & 1)");
        let qbit = if isq {
            format!("({vn}).sel{}(kk)", quad::targs(1))
        } else {
            format!("{}::known_from_u128({bit})", quad::qpath(1))
        };
        let stmt = if !xfast() && matches!(bl.root, Root::QF(..)) {
            self.store_qf_src(&bl, &quad::QSrc::Q(qbit), nba)?
        } else if !xfast() && matches!(bl.root, Root::QL(..)) {
            if nba {
                return unsup("non-blocking write to a local");
            }
            self.store_ql_src(&bl, &quad::QSrc::Q(qbit))?
        } else if !xfast()
            && let Root::Arr(_, v, o, _) = &bl.root
            && quad_arr(self.d, *o, VarId::new(*v)).is_some()
        {
            self.store_qa_src(&bl, &quad::QSrc::Q(qbit), nba)?
        } else if !xfast() && matches!(bl.root, Root::QLElem(..)) {
            if nba {
                return unsup("non-blocking write to a local");
            }
            self.store_qla_src(&bl, &quad::QSrc::Q(qbit))?
        } else {
            self.store_loc(bl, &bit, 1, nba)?
        };
        let looped = format!("for kk in 0i64..{w}i64 {{\n{stmt}}}\n");
        match &cl.idx {
            Off::Dyn(e) => {
                let saved = std::mem::take(&mut self.out);
                let r = self.write_store_plain(place, value, nba);
                let normal = std::mem::replace(&mut self.out, saved);
                r?;
                let _ = write!(
                    self.out,
                    "if matches!({e}, Some(i) if i >= 0 && i + {w}i64 <= {w0}i64) {{\n{normal}}} else {{\n{looped}}}\n"
                );
            }
            _ => self.out.push_str(&looped),
        }
        Ok(())
    }

    /// The store of the value `value` into `place` (not forced, not delayed): the four-state, two-plane or
    /// two-state store the place needs.
    fn write_store_plain(&mut self, place: &Place, value: ValueId, nba: bool) -> Res<()> {
        if self.quad
            && !xfast()
            && let Place::Concat(ps) = place
            && ps.iter().any(|q| self.qf_place(q) || self.ql_place(q))
        {
            let st = self.store_concat_q(ps, value, nba)?;
            self.out.push_str(&st);
            return Ok(());
        }
        if !matches!(place, Place::Concat(_))
            && !xfast()
            && let Ok(l) = self.resolve(place)
        {
            if matches!(l.root, Root::QF(..)) {
                let s = self.store_qf(&l, value, nba)?;
                self.out.push_str(&s);
                return Ok(());
            }
            if matches!(l.root, Root::QL(..)) {
                if nba {
                    return unsup("non-blocking write to a local");
                }
                let s = self.store_ql_src(&l, &quad::QSrc::Val(value))?;
                self.out.push_str(&s);
                return Ok(());
            }
            if let Root::Arr(_, v, o, _) = &l.root
                && quad_arr(self.d, *o, VarId::new(*v)).is_some()
            {
                let s = self.store_qa(&l, value, nba)?;
                self.out.push_str(&s);
                return Ok(());
            }
            if matches!(l.root, Root::QLElem(..)) {
                if nba {
                    return unsup("non-blocking write to a local");
                }
                let s = self.store_qla_src(&l, &quad::QSrc::Val(value))?;
                self.out.push_str(&s);
                return Ok(());
            }
            if matches!(l.root, Root::WLocal(..)) {
                if nba {
                    return unsup("non-blocking write to a local");
                }
                let s = self.store_wql_src(&l, &quad::QSrc::Val(value))?;
                self.out.push_str(&s);
                return Ok(());
            }
        }
        if self.is_wq(value) {
            return unsup(
                "wide four-state value stored to a place that is not a two-plane variable",
            );
        }
        let (vw, val) = if self.is_q(value) {
            let (w, _, _) = self.qinfo(value)?;
            if w > 128 {
                return unsup(
                    "wide four-state value stored to a place that is not a two-plane variable",
                );
            }
            (w, format!("{}.known_v()", self.vn(value)))
        } else {
            (self.vw(value)?.0, self.vn(value))
        };
        let s = self.store(place, &val, vw, nba)?;
        self.out.push_str(&s);
        Ok(())
    }

    /// Statement storing `val` (an expression of width `vw`) into the place.
    fn store(&mut self, p: &Place, val: &str, vw: u32, nba: bool) -> Res<String> {
        if let Place::Concat(ps) = p {
            // `{a, b} = v`: the first part takes the most significant bits.
            let mut ws = Vec::new();
            for q in ps {
                ws.push(self.resolve(q)?.w);
            }
            let tot: u32 = ws.iter().sum();
            if tot == 0 || tot > 128 || ws.contains(&0) {
                return unsup("lvalue concatenation of unsupported width");
            }
            let mut sh = tot;
            let mut out = String::new();
            for (q, w) in ps.iter().zip(&ws) {
                sh -= w;
                let part = format!("((({val}) as u128) >> {sh}) as {}", ty(*w));
                out.push_str(&self.store(q, &masked(&part, *w), *w, nba)?);
            }
            return Ok(out);
        }
        let l = self.resolve(p)?;
        self.store_loc(l, val, vw, nba)
    }

    /// [`Fast::store`] into the resolved location `l`.
    fn store_loc(&mut self, l: Loc, val: &str, vw: u32, nba: bool) -> Res<String> {
        if let Root::Assoc(ptr, a, key) = &l.root {
            let Some(key) = key else {
                return unsup("whole associative array write");
            };
            if nba {
                return unsup("non-blocking write to an associative array");
            }
            if l.w != a.ew || !matches!(l.off, Off::Const(0)) {
                return unsup("part select write of an associative-array element");
            }
            let nv = conv(val, vw, a.ew);
            return Ok(format!(
                "unsafe {{ dynv::assoc_set(&mut *{ptr}, {key}, {}, {}, ({nv}) as u64, {}); }}\n",
                a.kw, a.ks, a.ew
            ));
        }
        if matches!(l.root, Root::Cell(_)) {
            return unsup("write to a kernel cell");
        }
        if let Root::QF(pre, v, o) = &l.root {
            if !xfast() {
                return unsup("write of a four-state variable that is not a whole-variable store");
            }
            return self.store_qk(pre, *v, *o, &l, val, vw, nba);
        }
        if matches!(l.root, Root::Const(_)) {
            return unsup("write to a parameter");
        }
        if nba && matches!(l.root, Root::Local(_) | Root::LArr(..)) {
            return unsup("non-blocking write to a local");
        }
        if nba && self.fsig.is_some() {
            return unsup("non-blocking write in a called function");
        }
        if self.whole_array(&l) {
            return unsup("whole unpacked array write");
        }
        if let Root::Arr(pre, v, o, lin) = &l.root {
            if xfast()
                && let Some(qw) = quad_arr(self.d, *o, VarId::new(*v))
            {
                // The fast body stores a known value into an element of a two-plane array: the value
                // plane, and a zero unknown plane for the bits written (the entry of the unit tested
                // what it reads; a store only makes the array more known).
                if qw > MAX_QUAD {
                    return self.store_kw(&l, val, vw, nba, qw);
                }
                if !matches!(l.off, Off::Const(0)) || l.w != qw || l.root_w != qw {
                    return self.store_ka_bits(&l, val, vw, nba, qw);
                }
                let mut pl = l.clone();
                pl.root_w = 2 * qw;
                pl.w = 2 * qw;
                return self.store_arr((pre, *v, *o, lin), &pl, val, vw, nba);
            }
            return self.store_arr((pre, *v, *o, lin), &l, val, vw, nba);
        }
        if let Root::LArr(name, lin) = &l.root {
            let (rw, nv) = (l.root_w, conv(val, vw, l.w));
            return Ok(match lin {
                Off::Never => String::new(),
                Off::Const(p) => bits_stmt(&format!("{name}[{p}]"), &l.off, l.w, rw, &nv, false),
                Off::Dyn(e) => format!(
                    "if let Some(p) = {e} {{ let ex = &mut {name}[p as usize];\n{} }}\n",
                    bits_stmt("(*ex)", &l.off, l.w, rw, &nv, false)
                ),
            });
        }
        let is_direct = nba
            && matches!(&l.root, Root::Field(pre, v, _)
                if self.direct.iter().any(|(p, i, _)| p == pre && i == v));
        // A forced native variable: the blocking store puts the forced bits back
        // (`force_fix`); a non-blocking one would need the commit pass to do it too.
        let fix = match &l.root {
            Root::Field(pre, v, o) if is_forced_native(o.index(), *v) => {
                if self.sunk.contains(&(pre.clone(), *v)) {
                    return unsup("write of a forced variable held in a local");
                }
                if nba && std::env::var_os("CARC_NO_FORCE_NBA").is_some() {
                    return unsup("non-blocking write of a forced variable");
                }
                // a non-blocking store goes to the shadow; the commit pass applies the mask
                // (`stat.rs`), unless the store is in place (`direct`)
                if nba && !is_direct {
                    String::new()
                } else {
                    force_fix(pre, *v, l.root_w)
                }
            }
            _ => String::new(),
        };
        if let Root::Field(pre, v, o) = &l.root {
            self.wr.push((
                pre.clone(),
                *v,
                *o,
                nba && !is_direct,
                self.multi || l.w != l.root_w,
            ));
        }
        // A dynamic process queues its non-blocking write for the NBA region: the closure stores
        // into the field itself (no shadow) and tells the waiters, as the general emitter does.
        let proc_nba = nba && self.proc.is_some();
        let x = match &l.root {
            Root::Field(pre, v, _) if is_direct && self.inplace.contains(&(pre.clone(), *v)) => {
                self.root_expr(&l.root, false)
            }
            Root::Field(pre, v, _) if is_direct => dname(pre, *v),
            r => self.root_expr(r, nba && !proc_nba),
        };
        let rw = l.root_w;
        let nv = conv(val, vw, l.w);
        let mut after = String::new();
        if let Some(cfg) = &self.proc
            && let Root::Field(pre, v, o) = &l.root
        {
            if *pre != self.st {
                return unsup("child-instance write by a dynamic process");
            }
            let _ = writeln!(
                after,
                "if k.watched({v}) {{ k.notify_u({v}, {rw}, {x} as u128); }}"
            );
            if np_synced(o.index(), *v) {
                let _ = writeln!(after, "{pre}.np{v} = {pre}.v{v};");
            }
            if cfg.dirty.contains(v) {
                let _ = writeln!(after, "k.dirty_in({v});");
            }
        }
        let sunk =
            matches!(&l.root, Root::Field(pre, v, _) if self.sunk.contains(&(pre.clone(), *v)));
        if proc_nba && !sunk && !is_direct {
            // A typed queue entry (`Kernel::nba_t`): a capture-free function, the value and the
            // resolved bit offset travel in the entry, no allocation.
            let tn = ty(l.w);
            let (off, pre) = match &l.off {
                Off::Never => return Ok(String::new()),
                Off::Dyn(_) => (Off::Dyn("Some(lb)".to_string()), "lb"),
                Off::Const(c) => (Off::Const(*c), "0i64"),
            };
            let stmt = bits_stmt(&x, &off, l.w, rw, "nvv", false);
            let call = format!(
                "k.nba_t(|w: &mut World, k: &mut Kernel<World>, nvu: u128, lb: i64| {{ let nvv = nvu as {tn}; {stmt}{after} }}, ({nv}) as u128, {pre});\n"
            );
            return Ok(match &l.off {
                Off::Dyn(e) => format!("if let Some(lb) = {e} {{ {call} }}\n"),
                _ => call,
            });
        }
        let stmt = bits_stmt(&x, &l.off, l.w, rw, &nv, sunk);
        if proc_nba {
            return Ok(format!(
                "k.nba(Box::new(move |w: &mut World, k: &mut Kernel<World>| {{ {stmt}{after} }}));\n"
            ));
        }
        Ok(format!("{stmt}{fix}{after}"))
    }

    /// The fast body stores the known value `val` (`vw` bits) into an element, or bits of one, of an array of wide
    /// two-plane elements (`[u64; 2K]`: `K` value limbs, then `K` unknown limbs): the bits written take the value and a
    /// zero unknown plane, the rest of the element is kept; a non-blocking store is queued with a mask over both planes.
    /// A select with no bit inside the element, or a position outside the array, drops the write; one partly outside writes the bits inside (LRM 11.5.1). The value is
    /// known (the entry of the unit proved its inputs known), so the array's bit of the X-present bitmap is not touched.
    fn store_kw(&mut self, l: &Loc, val: &str, vw: u32, nba: bool, qw: u32) -> Res<String> {
        let Root::Arr(pre, v, o, lin) = &l.root else {
            return unsup("not a two-plane array");
        };
        let (pre, v, o) = (pre.clone(), *v, *o);
        self.wr.push((pre.clone(), v, o, nba, false));
        let qpe = self.qpend(&pre, v);
        let (w, k) = (l.w, kw(qw) as usize);
        let n = 2 * k;
        let kv = kw(w);
        let nv = conv(val, vw, w);
        let arr = if w > 128 {
            nv.clone()
        } else {
            format!("w_from::<{kv}>(({nv}) as u128)")
        };
        let ones = format!("w_mask([!0u64; {kv}], {w})");
        let whole = matches!(l.off, Off::Const(0)) && w == qw;
        let one = |p: &str, lb: &str| {
            let body = if nba {
                if whole {
                    format!(
                        "let nvl = {arr}; let mut ev = [0u64; {n}]; let mut em = [0u64; {n}]; let ex = {ones}; for i in 0..{k} {{ ev[i] = nvl[i]; em[i] = ex[i]; em[{k} + i] = ex[i]; }} {qpe}{pre}.q{v}.push(({p}, ev, em));"
                    )
                } else {
                    format!(
                        "let nvl = {arr}; let mut ev = [0u64; {n}]; let mut em = [0u64; {n}]; w_ins(&mut ev[..{k}], {qw}, lb, {w}, &nvl); w_ins(&mut em[..{k}], {qw}, lb, {w}, &{ones}); w_ins(&mut em[{k}..], {qw}, lb, {w}, &{ones}); {qpe}{pre}.q{v}.push(({p}, ev, em));"
                    )
                }
            } else if whole {
                format!(
                    "let nvl = {arr}; let ex = &mut {pre}.v{v}[{p}]; for i in 0..{k} {{ ex[i] = nvl[i]; ex[{k} + i] = 0; }}"
                )
            } else {
                format!(
                    "let nvl = {arr}; let ex = &mut {pre}.v{v}[{p}]; w_ins(&mut ex[..{k}], {qw}, lb, {w}, &nvl); w_ins(&mut ex[{k}..], {qw}, lb, {w}, &[0u64; {kv}]);"
                )
            };
            // `w_ins` keeps the bits of the select that lie inside the element and drops the rest (LRM 11.5.1); a select
            // with no bit inside writes nothing
            format!(
                "{{ let lb: i64 = {lb}; if lb < {qw}i64 && lb.saturating_add({w}i64) > 0 {{ {body} }} }}\n"
            )
        };
        let at = |lb: &str| match lin {
            Off::Never => String::new(),
            Off::Const(p) => one(&format!("{p}usize"), lb),
            Off::Dyn(le) => format!("if let Some(p) = {le} {{ {} }}\n", one("p as usize", lb)),
        };
        Ok(match &l.off {
            Off::Never => String::new(),
            Off::Const(c) => at(&format!("{c}i64")),
            Off::Dyn(e) => format!("if let Some(lbo) = {e} {{ {} }}\n", at("lbo")),
        })
    }

    /// The fast body stores the known value `val` into bits of an element of a two-plane array (`qw` bits
    /// per element, planes packed in one integer): the bits of both planes are replaced, in place or
    /// queued with a mask over both planes (`store_qa_bits` for the four-state body). A select outside the
    /// element, or an element position outside the array, drops the write.
    fn store_ka_bits(&mut self, l: &Loc, val: &str, vw: u32, nba: bool, qw: u32) -> Res<String> {
        let Root::Arr(pre, v, o, lin) = &l.root else {
            return unsup("not a two-plane array");
        };
        let (pre, v, o) = (pre.clone(), *v, *o);
        self.wr.push((pre.clone(), v, o, nba, false));
        let qpe = self.qpend(&pre, v);
        let (w, t) = (l.w, ty(2 * qw));
        let ones = mask_u128(!0, w);
        let nv = conv(val, vw, w);
        let one = |p: &str, lb: &str| {
            let apply = if nba {
                format!("{qpe}{pre}.q{v}.push(({p}, nv, mk));")
            } else {
                format!("let ex = &mut {pre}.v{v}[{p}]; *ex = (*ex & !mk) | nv;")
            };
            format!(
                "{{ let lb: i64 = {lb}; if lb >= 0 && lb + {w}i64 <= {qw}i64 {{ let mk: {t} = (({ones}u128 as {t}) << lb) | (({ones}u128 as {t}) << (lb + {qw})); let nv: {t} = ((({nv}) as {t}) & ({ones}u128 as {t})) << lb; {apply} }} else {{ let mk1 = setb(0, {qw}, lb, {w}, {ones}u128) as {t}; let mk: {t} = mk1 | (mk1 << {qw}); let nv: {t} = setb(0, {qw}, lb, {w}, ({nv}) as u128) as {t}; {apply} }} }}\n"
            )
        };
        let at = |lb: &str| match lin {
            Off::Never => String::new(),
            Off::Const(p) => one(&format!("{p}usize"), lb),
            Off::Dyn(le) => format!("if let Some(p) = {le} {{ {} }}\n", one("p as usize", lb)),
        };
        Ok(match &l.off {
            Off::Never => String::new(),
            Off::Const(c) => at(&format!("{c}i64")),
            Off::Dyn(e) => format!("if let Some(lbo) = {e} {{ {} }}\n", at("lbo")),
        })
    }

    /// Store into an element (or bits of an element) of an unpacked array. A non-blocking store
    /// is queued as (position, value, mask) in `<prefix>.q<var>` and applied by the commit pass;
    /// a position out of range drops the write.
    fn store_arr(
        &mut self,
        (pre, v, o, lin): (&str, usize, DefId, &Off),
        l: &Loc,
        val: &str,
        vw: u32,
        nba: bool,
    ) -> Res<String> {
        self.wr.push((pre.to_string(), v, o, nba, false));
        let mut after = String::new();
        if let Some(cfg) = &self.proc {
            if pre != self.st {
                return unsup("child-instance write by a dynamic process");
            }
            if cfg.dirty.contains(&v) {
                let _ = writeln!(after, "k.dirty_in({v});");
            }
            // the waiters of a waited-on array are told which element changed (`stat.rs`)
            if arr_synced(o.index(), v) {
                let _ = writeln!(after, "arr_sync{v}(&mut {pre}, k);");
            }
        }
        let (rw, nv) = (l.root_w, conv(val, vw, l.w));
        if nba && self.proc.is_some() {
            // A dynamic process: the position and value are captured now, the element is merged
            // when the kernel runs the non-blocking queue (the static commit pass does not see
            // writes of event-driven code).
            let (mask, nv) = match &l.off {
                Off::Const(0) if l.w == rw => (mask_u128(!0, rw), nv),
                Off::Const(c) if *c >= 0 && (*c as u64) + u64::from(l.w) <= u64::from(rw) => (
                    mask_u128(!0, l.w) << c,
                    format!("(({nv} as {}) << {c})", ty(rw)),
                ),
                Off::Never => (0, nv),
                Off::Dyn(e) if rw <= 128 => {
                    // the bit position is known only at run time: the closure computes the
                    // shifted value and mask when the kernel runs the queue
                    let e = e.clone();
                    let one = |p: &str| {
                        format!(
                            "{{ let nvv = {nv} as u128; k.nba(Box::new(move |w: &mut World, k: &mut Kernel<World>| {{ let nv = setb(0, {rw}, lb, {bw}, nvv) as {t}; let m = setb(0, {rw}, lb, {bw}, {mk}) as {t}; let ex = &mut {pre}.v{v}[{p}]; *ex = (*ex & !m) | (nv & m);\n{after}let _ = &k; }})); }}\n",
                            bw = l.w,
                            mk = mask_u128(!0, l.w),
                            t = ty(rw)
                        )
                    };
                    return Ok(match &lin {
                        Off::Never => String::new(),
                        Off::Const(p) => {
                            format!(
                                "if let Some(lb) = {e} {{ {} }}\n",
                                one(&format!("{p}usize"))
                            )
                        }
                        Off::Dyn(le) => format!(
                            "if let (Some(lb), Some(p)) = ({e}, {le}) {{ let p = p as usize; {} }}\n",
                            one("p")
                        ),
                    });
                }
                _ => return unsup("non-blocking write to a dynamic part of an array element"),
            };
            let closure = |p: &str| {
                let m = lit(mask, rw);
                format!(
                    "k.nba_t(|w: &mut World, k: &mut Kernel<World>, nvu: u128, p: i64| {{ let nv = nvu as {t}; let ex = &mut {pre}.v{v}[p as usize]; *ex = (*ex & !{m}) | (nv & {m});\n{after}let _ = &k; }}, ({nv}) as u128, {p} as i64);\n",
                    t = ty(rw)
                )
            };
            return Ok(match &lin {
                Off::Never => String::new(),
                Off::Const(p) => closure(&format!("{p}usize")),
                Off::Dyn(e) => format!(
                    "if let Some(p) = {e} {{ let p = p as usize; {} }}\n",
                    closure("p")
                ),
            });
        }
        let stmt = if nba {
            let (mask, nv) = match &l.off {
                Off::Const(0) if l.w == rw => (mask_u128(!0, rw), nv),
                Off::Const(c) if *c >= 0 && (*c as u64) + u64::from(l.w) <= u64::from(rw) => (
                    mask_u128(!0, l.w) << c,
                    format!("(({nv} as {}) << {c})", ty(rw)),
                ),
                Off::Never => (0, nv),
                Off::Dyn(e) if rw <= 128 => {
                    let e = e.clone();
                    let ent = |p: &str| {
                        format!(
                            "{qpe}{pre}.q{v}.push(({p}, setb(0, {rw}, lb, {bw}, {nv} as u128) as {t}, setb(0, {rw}, lb, {bw}, {mk}) as {t}));\n",
                            qpe = self.qpend(pre, v),
                            bw = l.w,
                            mk = mask_u128(!0, l.w),
                            t = ty(rw)
                        )
                    };
                    let body = match lin {
                        Off::Never => String::new(),
                        Off::Const(p) => ent(&format!("{p}usize")),
                        Off::Dyn(le) => {
                            format!("if let Some(p) = {le} {{ {} }}\n", ent("p as usize"))
                        }
                    };
                    return Ok(format!("if let Some(lb) = {e} {{ {body} }}\n{after}"));
                }
                _ => return unsup("non-blocking write to a dynamic part of an array element"),
            };
            let ent = |p: &str| {
                format!(
                    "{}{pre}.q{v}.push(({p}, {nv}, {}));\n",
                    self.qpend(pre, v),
                    lit(mask, rw)
                )
            };
            match lin {
                Off::Never => String::new(),
                Off::Const(p) => ent(&format!("{p}usize")),
                Off::Dyn(e) => format!("if let Some(p) = {e} {{ {} }}\n", ent("p as usize")),
            }
        } else {
            match lin {
                Off::Never => String::new(),
                Off::Const(p) => {
                    bits_stmt(&format!("{pre}.v{v}[{p}]"), &l.off, l.w, rw, &nv, false)
                }
                Off::Dyn(e) => format!(
                    "if let Some(p) = {e} {{ let ex = &mut {pre}.v{v}[p as usize];\n{} }}\n",
                    bits_stmt("(*ex)", &l.off, l.w, rw, &nv, false)
                ),
            }
        };
        Ok(format!("{stmt}{after}"))
    }

    fn set(&mut self, v: ValueId, e: &str) {
        // an integer result (a system function: `$time`) that the four-state body holds as a `Q`
        if self.is_q(v)
            && let Ok((w, _, _)) = self.qinfo(v)
        {
            let q = format!("{}::known(({e}) as {})", quad::qpath(w), quad::plane_ty(w));
            if self.multi {
                let _ = writeln!(self.out, "{} = {q};", self.vn(v));
            } else {
                let _ = writeln!(self.out, "let {}: {} = {q};", self.vn(v), quad::qty(w));
            }
            return;
        }
        let wd = self
            .wild
            .get(&v)
            .map(|x| x.2)
            .or_else(|| self.vwd(v).ok().map(|x| x.0))
            .unwrap_or(64);
        let t = tyd(wd);
        if self.multi {
            let _ = writeln!(self.out, "{} = {e};", self.vn(v));
        } else {
            let _ = writeln!(self.out, "let {}: {t} = {e};", self.vn(v));
        }
    }

    fn emit_op(&mut self, vid: ValueId, vd: &ValueDef) -> Res<()> {
        let x0 = if xfast() { xreads_len() } else { 0 };
        let r = self.emit_op_inner(vid, vd);
        if xfast() {
            let x1 = xreads_len();
            if x1 > x0 {
                self.xr_of.insert(vid, (x0, x1));
            }
        }
        r
    }

    fn emit_op_inner(&mut self, vid: ValueId, vd: &ValueDef) -> Res<()> {
        if self.emit_agg(vid, vd)? {
            return Ok(());
        }
        if self.known_wide_src(vid).is_some() {
            // no local: `quad.rs` selects its parts from the two-state source
            return Ok(());
        }
        if self.quad
            && !xfast()
            && let Op::Call { callee, args } = &vd.op
        {
            // a call from the four-state body: the callee is the function's four-state variant
            return self.emit_call(vid, vd, callee, args);
        }
        if self.q_involved(vid, vd) {
            return self.emit_op_q(vid, vd);
        }
        if xfast() {
            if self.xk_users.contains(&vid) {
                self.xk_pending.remove(&vid);
                // an operation that uses a constant with X or Z bits: exact in the fast body (a comparison sets its result, an
                // `inside` is emitted as usual), else reaching it leaves for the four-state body, which evaluates it (LRM 11.4);
                // the code after it is the fast body's value of the operation, never run with X
                if self.xconst_exact(vid, vd, true)? {
                    if matches!(vd.op, Op::Bin(..)) {
                        return Ok(());
                    }
                } else {
                    self.xguard(Some("false".into()), || "constant with X or Z bits".into());
                }
            }
            self.xfast_check(vd);
        }
        if self.wide_op(vd) {
            return self.emit_wide(vid, vd);
        }
        match &vd.op {
            Op::Const(Const::Bits(b)) if is_wide_const(self.d, vd) => {
                // A string literal as a wide vector: its characters, first character highest.
                let n = b.width as usize / 8;
                let bytes: Vec<u8> = (0..n)
                    .rev()
                    .map(|i| (b.value.get(i / 8).copied().unwrap_or(0) >> (8 * (i % 8))) as u8)
                    .skip_while(|c| *c == 0)
                    .collect();
                self.strs
                    .insert(vid, String::from_utf8_lossy(&bytes).into_owned());
            }
            Op::Const(Const::Bits(b))
                if self
                    .d
                    .types
                    .bits_info(vd.ty)
                    .is_some_and(|i| i.four_state && (1..=128).contains(&i.width)) =>
            {
                // A four-state constant: only a case label may use it as such (a wildcard
                // pattern); anywhere else it is read as the two-state value (X/Z are 0).
                let w = self.d.types.bits_info(vd.ty).map_or(1, |i| i.width);
                let (val, unk) = (
                    mask_u128(const_u128(&b.value), w),
                    mask_u128(const_u128(&b.unknown), w),
                );
                self.wild.insert(vid, (val, unk, w));
                if unk == 0 {
                    self.k4.insert(vid);
                    // a known constant of the fast body is a constant index and offset like any other
                    if xfast() {
                        self.consts.insert(vid, (val, w));
                    }
                } else if xfast() && self.bail.is_some() && self.xconst_mux_only(vid) {
                    // the select that picks this arm hands over to the four-state body (`Op::Mux`)
                    self.xarm.insert(vid);
                } else if xfast() && self.xconst_label_only(vid) {
                    // a `casez`/`casex` pattern or an unmatchable item: against a known selector (the fast body's inputs are
                    // known) `case_cond` decides the match from the planes of the item and no X is created
                } else if xfast() && self.xconst_leave_at_use(vid) {
                    // every operation that uses it leaves for the four-state body (`emit_op_inner`)
                } else {
                    xbirth(|| {
                        format!(
                            "constant with X or Z bits (used by {})",
                            self.xconst_users(vid)
                        )
                    });
                }
                self.set(vid, &lit(val & !unk, w));
            }
            Op::Const(Const::Bits(b)) => {
                let (w, _) = w_of(self.d, vd.ty)?;
                if b.unknown.iter().any(|u| *u != 0) {
                    return unsup("constant with unknown bits");
                }
                let c = mask_u128(const_u128(&b.value), w);
                self.consts.insert(vid, (c, w));
                self.set(vid, &lit(c, w));
            }
            Op::Const(Const::Str(t)) => {
                self.strs.insert(vid, t.clone());
            }
            // a read only a select next to it uses: the select reads what it needs (`emit_op_wq`)
            Op::Read(_) if self.wsel.contains_key(&vid) => {}
            // a read only selects next to it use: they read the planes in place (`plan_qsel`)
            Op::Read(_) if self.qsel.contains_key(&vid) => {
                let (pre, v, o, _) = self.qsel[&vid].clone();
                self.rd.push((pre, v, o));
            }
            // an element of a wide two-plane array only selects next to it use: they read the limbs in place (`plan_qsel`)
            Op::Read(_) if self.qasel.contains_key(&vid) => {}
            Op::Read(p) if self.is_wq(vid) || (self.quad && self.wide_qf_place(p)) => {
                self.read_wq(vid, p)?
            }
            Op::Read(p) if self.is_q(vid) => self.read_q(vid, p)?,
            Op::Read(p) => {
                let (w, _) = w_of(self.d, vd.ty)?;
                let e = self.read_place(p, w)?;
                self.set(vid, &e);
            }
            Op::Write { place, value, kind } => {
                self.flush_lazy();
                if self.quad
                    && !xfast()
                    && let Some((src, qw)) = self.lazy_wq.get(value).cloned()
                    && !matches!(kind, WriteKind::NonBlocking { delay: Some(_) })
                    && !matches!(place, Place::Concat(_))
                    && !self.dly_target(place)
                    && let Ok(l) = self.resolve(place)
                    && matches!(l.root, Root::QF(..))
                    && l.root_w == qw
                {
                    let nba = matches!(kind, WriteKind::NonBlocking { delay: None });
                    let s = self.store_qf_copy(&l, &src, nba)?;
                    self.out.push_str(&s);
                    return Ok(());
                }
                if matches!(kind, WriteKind::Force | WriteKind::Release)
                    && std::env::var_os("CARC_NO_FORCE_UNITS").is_none()
                {
                    return self.emit_force_static(place, *value, *kind, false);
                }
                if let WriteKind::NonBlocking { delay: Some(dv) } = kind
                    && self.dly.is_some()
                {
                    return self.emit_delayed_nba(place, *value, Some(*dv));
                }
                let nba = match kind {
                    WriteKind::Blocking | WriteKind::ProcAssign => false,
                    WriteKind::NonBlocking { delay: None } => true,
                    _ => return unsup("delayed non-blocking write, force or deassign"),
                };
                if nba && self.dly_target(place) {
                    return self.emit_delayed_nba(place, *value, None);
                }
                self.write_store(place, *value, nba)?;
            }
            Op::Un(op, a) => {
                let (w, _) = w_of(self.d, vd.ty)?;
                let (wa, _) = self.vw(*a)?;
                self.set(vid, &un_expr(*op, &self.vn(*a), wa, w));
            }
            Op::Bin(op, a, b) => self.emit_bin(vid, vd, *op, *a, *b)?,
            Op::Concat(vs) => {
                let (w, _) = w_of(self.d, vd.ty)?;
                let mut tot = 0u32;
                let mut ws = Vec::new();
                for v in vs {
                    let (x, _) = self.vw(*v)?;
                    ws.push(x);
                    tot += x;
                }
                if tot == 0 || tot > 128 {
                    return unsup("concatenation wider than 128 bits");
                }
                let mut parts = Vec::new();
                let mut sh = tot;
                for (v, x) in vs.iter().zip(&ws) {
                    sh -= x;
                    parts.push(format!("(({} as {}) << {sh})", self.vn(*v), ty(tot)));
                }
                let e = if parts.is_empty() {
                    "0".to_string()
                } else {
                    parts.join(" | ")
                };
                self.set(vid, &conv(&format!("({e})"), tot, w));
            }
            Op::Replicate(a, n) => {
                let (w, _) = w_of(self.d, vd.ty)?;
                let (wa, _) = self.vw(*a)?;
                let tot = wa * *n;
                if tot == 0 || tot > 128 {
                    return unsup("replication wider than 128 bits");
                }
                self.set(vid, &conv(&rep_expr(&self.vn(*a), wa, *n), tot, w));
            }
            Op::Extract { value, lsb, width } => {
                let (w, _) = w_of(self.d, vd.ty)?;
                let (wv, _) = self.vw(*value)?;
                let off = self.index_of(*lsb)?;
                let e = match self.fuse_select(vid, *value, &off, *width) {
                    Some(e) => e,
                    None => self.sel_expr(&self.vn(*value), wv, &off, *width),
                };
                self.set(vid, &conv(&e, *width, w));
            }
            Op::ZExt(a) | Op::Trunc(a) | Op::Cast(a) => {
                let (w, _) = self.conv_w(vid, vd.ty, &[*a])?;
                let (wa, _) = self.vw(*a)?;
                self.set(vid, &conv(&self.vn(*a), wa, w));
            }
            Op::SExt(a) => {
                let (w, _) = self.conv_w(vid, vd.ty, &[*a])?;
                let (wa, _) = self.vw(*a)?;
                if w <= wa {
                    self.set(vid, &conv(&self.vn(*a), wa, w));
                } else {
                    let m = w.max(wa);
                    let s = sx(&self.vn(*a), wa, m);
                    self.set(vid, &masked(&format!("({s} as {})", ty(w)), w));
                }
            }
            Op::Mux(c, a, b) => {
                let (w, _) = w_of(self.d, vd.ty)?;
                let (wc, _) = self.vw(*c)?;
                if xfast() && (self.xarm.contains(a) || self.xarm.contains(b)) {
                    let cn = self.vn(*c);
                    // the arm that is an X constant must not be selected
                    let ok = if self.xarm.contains(a) {
                        format!("({cn}) == 0")
                    } else {
                        format!("({cn}) != 0")
                    };
                    self.xguard(Some(ok), || "constant with X or Z bits".into());
                }
                let (wa, _) = self.vw(*a)?;
                let (wb, _) = self.vw(*b)?;
                let _ = wc;
                if xfast() && self.bail.is_some() && xdom_on() && a != b && wc <= 128 {
                    self.lazy_dom_mux(vid, *c, *a, *b);
                }
                self.set(
                    vid,
                    &format!(
                        "(if {} != 0 {{ {} }} else {{ {} }})",
                        self.vn(*c),
                        conv(&self.vn(*a), wa, w),
                        conv(&self.vn(*b), wb, w)
                    ),
                );
            }
            Op::Inside(v, items) => {
                let (w, _) = w_of(self.d, vd.ty)?;
                let mut conds = Vec::new();
                for it in items {
                    let ci = match it {
                        carc_ir::InsideItem::Value(x) => CaseItem::Value(*x),
                        carc_ir::InsideItem::Range(a, b) => CaseItem::Range(*a, *b),
                    };
                    conds.push(self.case_cond(*v, &ci, CaseMode::Inside)?);
                }
                let e = if conds.is_empty() {
                    "false".to_string()
                } else {
                    conds.join(" || ")
                };
                self.set(vid, &conv(&format!("(({e}) as u8)"), 1, w));
            }
            Op::SysCall(f, args)
                if self.proc.is_some() || self.sys.is_some() || (!self.quad && is_pure_sys(f)) =>
            {
                self.emit_sys(vid, vd, f, args)?
            }
            Op::Call { callee, args } => self.emit_call(vid, vd, callee, args)?,
            Op::DpiCall { import, args } => self.emit_dpi(vid, vd, *import, args)?,
            other => return unsup(format!("op {other:?} in the static path")),
        }
        Ok(())
    }

    /// Generate (once per plan) the static function for SV function `fid` of this Definition and
    /// merge the native variables it reads and writes into this emitter. Returns its Rust name,
    /// parameters (local, direction, width) and result width. `nargs` is the call's argument
    /// count when it must match the parameters (a call from SV; `None` for a DPI export entry).
    fn ensure_func(
        &mut self,
        sink: &Funcs,
        pkg: Option<carc_ir::PkgId>,
        fid: carc_ir::FuncId,
        nargs: Option<usize>,
    ) -> Res<EnsuredFn> {
        let d = self.d;
        // A package (or compilation-unit) function names no variable of the Definition: it is
        // generated like a function of the Definition, under a key that cannot clash with one.
        let (func, cbody) = match pkg {
            None => {
                let def = &d.defs[self.def];
                (&def.funcs[fid], &def.bodies[def.funcs[fid].body])
            }
            Some(p) => {
                let pk = &d.packages[p];
                (&pk.funcs[fid], &pk.bodies[pk.funcs[fid].body])
            }
        };
        if nargs.is_some_and(|n| cbody.params.len() != n) {
            return unsup("call with default arguments");
        }
        // the four-state body calls the four-state variant of the function: four-state parameters, results and
        // locals of at most [`quad::QMAX`] bits are `Qn`s (the fast body calls the plain variant, `xfast`)
        let qm = self.quad && !xfast() && fn_is_four_state(d, func.ret, cbody);
        let key = (
            pkg.map_or(self.def.index(), |p| PKG_KEY + p.index()),
            fid.index() | if qm { QFN } else { 0 } | if xfast() { XFN } else { 0 },
        );
        let name = format!("f{}_{}", key.0, key.1);
        let is4 = |t: carc_ir::TypeId| qm && d.types.bits_info(t).is_some_and(|i| i.four_state);
        let q_w = |t: carc_ir::TypeId| -> Res<u32> {
            match d.types.bits_info(t) {
                Some(i) if (1..=quad::qmax()).contains(&i.width) => Ok(i.width),
                // wider than the typed limit: a `BitVec` (`CARC_NO_WQ_ARG=1` refuses it)
                Some(i)
                    if i.width <= max_wide() && std::env::var_os("CARC_NO_WQ_ARG").is_none() =>
                {
                    Ok(i.width)
                }
                _ => unsup(
                    "four-state parameter or result wider than the typed limit in the four-state body",
                ),
            }
        };
        let ret_q = is4(func.ret);
        let ret_w = match d.types.bits_info(func.ret) {
            Some(_) if ret_q => Some(q_w(func.ret)?),
            Some(_) => Some(wl_of(d, func.ret)?.0),
            None if matches!(d.types.get(func.ret), Type::Void) => None,
            None => return unsup("function returning a non-bit value"),
        };
        let mut params = Vec::new();
        let mut pq = Vec::new();
        for p in cbody.params.iter() {
            let l = &cbody.locals[*p];
            let dir = l.dir.unwrap_or(ArgDir::Input);
            if dir == ArgDir::Ref {
                return unsup("ref argument in the static path");
            }
            if matches!(d.types.get(l.ty), Type::Unpacked { .. }) {
                // an unpacked array input: width 0, passed as `&[T; N]`
                if dir != ArgDir::Input {
                    return unsup("unpacked array output argument in the static path");
                }
                // (four-state elements: the four-state variant of the function takes the two-plane elements,
                // `CARC_NO_QLARR_ARG=1` refuses them)
                if qm && std::env::var_os("CARC_NO_QLARR_ARG").is_none() {
                    local_array_elem(d, l.ty)?;
                } else {
                    local_array(d, l.ty)?;
                }
                params.push((p.index(), dir, 0));
                pq.push(false);
                continue;
            }
            if is4(l.ty) {
                params.push((p.index(), dir, q_w(l.ty)?));
                pq.push(true);
            } else {
                params.push((p.index(), dir, wl_of(d, l.ty)?.0));
                pq.push(false);
            }
        }
        // A static function whose locals may be read before they are assigned keeps them in the
        // state of the instance (LRM 13.3.1). `CARC_NO_STATIC_STATE=1` refuses it as before.
        let mut persist: Vec<usize> = Vec::new();
        if func.lifetime == Lifetime::Static && !static_locals_fresh_in(d, self.def, pkg, cbody) {
            if pkg.is_some() || qm || std::env::var_os("CARC_NO_STATIC_STATE").is_some() {
                return unsup("static function keeps a local between calls");
            }
            for (id, l) in cbody.locals.iter_enumerated() {
                if l.dir.is_none() && !cbody.params.contains(&id) {
                    persist.push(id.index());
                }
            }
        }
        // A function that prints, draws random numbers or calls one that does takes the context
        // as an extra argument; only a static unit that has the context can call it, and a
        // package function (shared by every Definition) cannot bake one Definition's time scale in.
        let ctx = needs_ctx(d, self.def, pkg, cbody);
        if ctx && (self.sys.is_none() || (pkg.is_some() && !only_random(d, self.def, pkg, cbody))) {
            return unsup("system task in a function called from this static code");
        }
        let known = sink.borrow().done.contains_key(&key);
        if !known {
            if !sink.borrow_mut().active.insert(key) {
                return unsup("recursive function in the static path");
            }
            let mut cf = Fast::new(d, self.def, self.kids, cbody, self.st.clone());
            if qm {
                cf = cf.with_quad(self.cells.clone());
            }
            cf.funcs = Some(sink.clone());
            cf.pkg = pkg;
            cf.pure_state = self.pure_state;
            cf.assoc = self.assoc.clone();
            cf.persist = persist.clone();
            if ctx {
                cf.sys = self.sys.clone();
            }
            cf.fsig = Some(FuncSig {
                params: params.clone(),
                ret: ret_w,
                ret_q,
            });
            let callee_stateful = Rc::new(std::cell::Cell::new(false));
            cf.stateful = callee_stateful.clone();
            // the X-births of the callee are its own record (a later caller reuses the text)
            let outer_birth = take_xbirth();
            let r = cf.function_io(&name, FMode::Func, ret_w);
            let birth = take_xbirth();
            if let Some(b) = outer_birth {
                xbirth(|| b);
            }
            // a refused function is not "active": a later caller gets the same refusal, not a
            // false recursion
            sink.borrow_mut().active.remove(&key);
            let (text, _, rd, wr) = r?;
            let mut s = sink.borrow_mut();
            let mut fields = Vec::new();
            for l in &persist {
                let (w, _) = wl_of(d, cbody.locals[carc_ir::LocalId::new(*l)].ty)?;
                fields.push((format!("sl{}_{l}", key.1), w));
            }
            s.done.insert(
                key,
                FuncOut {
                    text,
                    stateful: !fields.is_empty() || callee_stateful.get(),
                    persist: fields,
                    rd,
                    wr,
                    xbirth: birth,
                },
            );
        }
        let out = sink.borrow().done[&key].clone();
        if let Some(b) = &out.xbirth {
            xbirth(|| b.clone());
        }
        if out.stateful {
            if self.pure_state {
                return unsup("function keeps a local between calls (state of the instance)");
            }
            self.stateful.set(true);
        }
        self.rd_facts
            .extend(std::iter::repeat_n(Vec::new(), out.rd.len()));
        self.rd.extend(out.rd);
        self.wr.extend(
            out.wr
                .into_iter()
                .map(|(a, b, c, e, f)| (a, b, c, e, f || self.multi)),
        );
        Ok(EnsuredFn {
            name,
            params,
            ret: ret_w,
            ctx,
            pq,
            ret_q,
        })
    }

    /// A call of a function or task of the same Definition. The callee becomes one Rust function
    /// `f<def>_<func>(s, inputs.., &mut outputs..) -> ret`, generated once per plan; `output` and
    /// `inout` arguments are copied in before and out after the call, as the interpreter does
    /// (`carc-interp` `do_call`). Departure from Verilator (V3Task.cpp inlines or makes a C
    /// function with a frame struct): a static function's locals are not kept between calls, which
    /// is only unobservable when each is assigned before it is read (checked; else refused).
    fn emit_call(&mut self, vid: ValueId, vd: &ValueDef, callee: &Callee, args: &[Arg]) -> Res<()> {
        let (pkg, fid) = match (callee, self.pkg) {
            (Callee::Func(f), None) => (None, f),
            (Callee::Func(f), Some(p)) => (Some(p), f),
            (Callee::Pkg(p, f), _) => (Some(*p), f),
            _ => return unsup("call target other than a plain function"),
        };
        let Some(sink) = self.funcs.clone() else {
            return unsup("op Call in this emitter");
        };
        if self.proc.is_some() {
            return unsup("function call in a dynamic process");
        }
        if self.st != "s" {
            return unsup("function call outside a unit");
        }
        let EnsuredFn {
            name,
            params,
            ret: ret_w,
            ctx,
            pq,
            ret_q,
        } = self.ensure_func(&sink, pkg, *fid, Some(args.len()))?;
        let mut call_args = Vec::new();
        let mut copy_out = Vec::new();
        for (k, a) in args.iter().enumerate() {
            let (_, dir, pw) = params[k];
            match (a, dir) {
                (Arg::Val(v), ArgDir::Input) if pw == 0 => {
                    // an array argument: the array in place (`emit_agg`), copied by the callee
                    if let Some(lits) = self.aggc.get(v) {
                        // a constant array (a parameter folded to its value)
                        let vt = self.body.values[*v].ty;
                        let (ew, n, four) = local_array_elem(self.d, vt)?;
                        if four {
                            // four-state elements: the two-plane literals (a known value, zero unknown plane)
                            let q = self.aggq.get(v).cloned().unwrap_or_default();
                            if q.len() != n || !self.quad || xfast() {
                                return unsup("constant array argument of another shape");
                            }
                            let pt = ty(qf_phys(ew));
                            let q: Vec<String> = q
                                .into_iter()
                                .map(|x| {
                                    if x.starts_with('[') {
                                        x
                                    } else {
                                        format!("({x} as {pt})")
                                    }
                                })
                                .collect();
                            call_args.push(format!("&[{}]", q.join(", ")));
                            continue;
                        }
                        if lits.len() != n
                            || (ew <= 128 && lits.iter().any(|x| !x.ends_with(ty(ew))))
                        {
                            return unsup("constant array argument of another shape");
                        }
                        call_args.push(format!("&[{}]", lits.join(", ")));
                        continue;
                    }
                    let Some(a) = self.aggs.get(v).cloned() else {
                        return unsup("array argument that is not an array in place");
                    };
                    let Off::Const(s0) = a.start else {
                        return unsup("array argument at a run time row");
                    };
                    // a copy: the array may be a field of the state the callee takes `&mut`
                    let base = a.base();
                    let t = format!("ca{}_{k}", vid.index());
                    // (the storage of a four-state element is the two-plane field)
                    let four = a.four
                        || (a.local.is_none()
                            && nat_array(self.d, a.owner, VarId::new(a.v))
                                .is_some_and(|i| i.qw.is_some()));
                    let sw = if four { qf_phys(a.ew) } else { a.ew };
                    if four && (!self.quad || xfast()) {
                        return unsup("four-state array argument outside the four-state body");
                    }
                    let _ = writeln!(
                        self.out,
                        "let {t}: [{}; {}] = ({base}[{s0}..{s0} + {}]).try_into().unwrap();",
                        tyd(sw),
                        a.n,
                        a.n
                    );
                    call_args.push(format!("&{t}"));
                }
                (Arg::Val(v), ArgDir::Input) if pq[k] && pw > quad::qmax() => {
                    call_args.push(format!("ops::fit({}.clone(), {pw}, true)", self.bvx(*v)?))
                }
                (Arg::Val(v), ArgDir::Input) if pq[k] => call_args.push(self.qx_fit(*v, pw)?),
                (Arg::Val(v), ArgDir::Input) if self.is_q(*v) || self.is_wq(*v) => {
                    // a four-state argument of a two-state parameter: the value plane (X and Z read 0)
                    if self.is_wq(*v) {
                        return unsup("wide four-state argument of a two-state parameter");
                    }
                    let (wv, _, _) = self.qinfo(*v)?;
                    if wv > 128 || pw > 128 {
                        return unsup("wide four-state argument of a two-state parameter");
                    }
                    call_args.push(conv(&format!("{}.known_v()", self.vn(*v)), wv, pw));
                }
                (Arg::Val(v), ArgDir::Input) => {
                    let (wv, _) = self.vwd(*v)?;
                    call_args.push(conv(&self.vn(*v), wv, pw));
                }
                (Arg::Place(p), ArgDir::Output | ArgDir::Inout) if pq[k] && pw > quad::qmax() => {
                    let t = format!("ct{}_{k}", vid.index());
                    let init = if dir == ArgDir::Inout {
                        let l = self.resolve(p)?;
                        self.place_wbv(&l, pw, true)?
                    } else {
                        format!("BitVec::all_x({pw})")
                    };
                    let _ = writeln!(self.out, "let mut {t}: BitVec = {init};");
                    call_args.push(format!("&mut {t}"));
                    copy_out.push((p.clone(), t, pw, true));
                }
                (Arg::Place(p), ArgDir::Output | ArgDir::Inout) if pq[k] => {
                    let t = format!("ct{}_{k}", vid.index());
                    let init = if dir == ArgDir::Inout {
                        let l = self.resolve(p)?;
                        self.place_q(&l, pw, true)?
                    } else {
                        format!("{}::all_x()", quad::qpath(pw))
                    };
                    let _ = writeln!(self.out, "let mut {t}: {} = {init};", quad::qty(pw));
                    call_args.push(format!("&mut {t}"));
                    copy_out.push((p.clone(), t, pw, true));
                }
                (Arg::Place(p), ArgDir::Output | ArgDir::Inout) => {
                    let t = format!("ct{}_{k}", vid.index());
                    let init = if dir == ArgDir::Inout {
                        if pw > 128 {
                            self.read_place_w(p, pw)?
                        } else {
                            self.read_place(p, pw)?
                        }
                    } else if pw > 128 {
                        zero(pw)
                    } else {
                        format!("0{}", ty(pw))
                    };
                    let _ = writeln!(self.out, "let mut {t}: {} = {init};", tyd(pw));
                    call_args.push(format!("&mut {t}"));
                    copy_out.push((p.clone(), t, pw, false));
                }
                _ => return unsup("argument kind does not match the parameter direction"),
            }
        }
        let r = format!("cr{}", vid.index());
        let _ = writeln!(
            self.out,
            "let {r} = {name}({}{}{}{});",
            self.st,
            if ctx { ", c" } else { "" },
            if call_args.is_empty() { "" } else { ", " },
            call_args.join(", ")
        );
        for (p, t, pw, is_q) in copy_out {
            let stmt = if is_q {
                self.store_q_place(&p, &t, pw > quad::qmax())?
            } else if pw > 128 || self.place_wide(&p) {
                self.store_w(&p, &t, pw, false)?
            } else {
                self.store(&p, &t, pw, false)?
            };
            self.out.push_str(&stmt);
        }
        if let Some(rw) = ret_w {
            if ret_q && self.is_q(vid) && rw > quad::qmax() {
                return unsup("wide four-state result read as a typed value");
            } else if ret_q && self.is_wq(vid) {
                self.setbv(
                    vid,
                    &format!("ops::fit({r}.clone(), {}, true)", self.binfo(vid)?.0),
                )?;
            } else if ret_q && self.is_q(vid) {
                let (w, _, _) = self.qinfo(vid)?;
                self.setq(vid, &format!("{r}.ext{}()", quad::targs(w)))?;
            } else if ret_q {
                // a four-state result read as a two-state value: the value plane
                let (vw, _) = self.vwd(vid)?;
                self.set(
                    vid,
                    &conv(
                        &format!("{r}.known_v(){}", if rw > 128 { ".0" } else { "" }),
                        rw,
                        vw,
                    ),
                );
            } else {
                let (vw, _) = self.vwd(vid)?;
                self.set(vid, &conv(&r, rw, vw));
            }
        }
        let _ = vd;
        Ok(())
    }

    /// A DPI import called from static code: one `dpis<i>` call (`dpi_stat.rs`) on native values,
    /// in program order. Output arguments are written back through `store`, like a function call.
    fn emit_dpi(
        &mut self,
        vid: ValueId,
        vd: &ValueDef,
        import: carc_ir::ImportId,
        args: &[Arg],
    ) -> Res<()> {
        let Some(sink) = self.funcs.clone() else {
            return unsup("op DpiCall in this emitter");
        };
        if self.proc.is_some() || self.st != "s" {
            return unsup("DPI call outside a static unit");
        }
        if self.pure_state {
            // A function called typed from event-driven code (`pf::`) has no wrapper `dpis<i>`
            // and no model state: the call goes through the kernel's own DPI path.
            return unsup("DPI call in a function emitted for typed event-driven calls");
        }
        let d = self.d;
        let Some(imp) = d.imports.get(import) else {
            return unsup("unknown DPI import");
        };
        if imp.is_task {
            return unsup("DPI import task in the static path");
        }
        if imp.context {
            // The callee may call any export (analysis merged all their footprints into this
            // unit): generate each as a static function here so its reads and writes count as
            // this unit's, and `dpi_stat` puts the entry points on top of them.
            if !d.tops.first().is_some_and(|t| d.insts[*t].def == self.def) {
                return unsup("context DPI import outside the top Definition");
            }
            for (j, e) in d.exports.iter().enumerate() {
                self.ensure_func(&sink, None, e.func, None)?;
                sink.borrow_mut().exports.insert(j);
            }
        }
        if imp.args.len() != args.len() {
            return unsup("DPI call with default arguments");
        }
        sink.borrow_mut().dpi.insert(import.index());
        let mut call_args = Vec::new();
        let mut copy_out = Vec::new();
        for (k, a) in args.iter().enumerate() {
            let pw = w_of(d, imp.args[k])?.0;
            let dir = crate::dpi::norm_dir(imp.dirs.get(k).copied().unwrap_or(ArgDir::Input));
            match (a, dir) {
                (Arg::Val(v), ArgDir::Input) => {
                    let (wv, _) = self.vw(*v)?;
                    call_args.push(conv(&self.vn(*v), wv, pw));
                }
                (Arg::Place(p), ArgDir::Output | ArgDir::Inout) => {
                    let t = format!("ct{}_{k}", vid.index());
                    let init = if dir == ArgDir::Inout {
                        self.read_place(p, pw)?
                    } else {
                        format!("0{}", ty(pw))
                    };
                    let _ = writeln!(self.out, "let mut {t}: {} = {init};", ty(pw));
                    call_args.push(format!("&mut {t}"));
                    copy_out.push((p.clone(), t, pw));
                }
                _ => return unsup("DPI argument kind does not match the direction"),
            }
        }
        if imp.context {
            let (file, line) = (
                self.d.files.file_name(vd.loc).to_string(),
                vd.loc.line as i32,
            );
            call_args.insert(0, format!("c{file:?}, {line}"));
            call_args.insert(0, self.st.clone());
        }
        let call = format!("dpis{}({})", import.index(), call_args.join(", "));
        if matches!(d.types.get(imp.ret), Type::Void) {
            let _ = writeln!(self.out, "{call};");
        } else {
            let rw = w_of(d, imp.ret)?.0;
            let r = format!("cr{}", vid.index());
            let _ = writeln!(self.out, "let {r} = {call};");
            let (vw, _) = self.vw(vid)?;
            self.set(vid, &conv(&r, rw, vw));
        }
        for (p, t, pw) in copy_out {
            let stmt = self.store(&p, &t, pw, false)?;
            self.out.push_str(&stmt);
        }
        let _ = vd;
        Ok(())
    }

    /// `$value$plusargs(fmt, var)` in a dynamic process into a two-state vector.
    fn emit_value_plusargs(
        &mut self,
        vid: ValueId,
        fmt: &str,
        args: &[carc_ir::Arg],
        cx: &str,
    ) -> Res<()> {
        let Some(carc_ir::Arg::Place(p)) = args.first() else {
            return unsup("$value$plusargs without a destination");
        };
        let w = self.resolve(p)?.w;
        if w == 0 || w > 128 {
            return unsup("$value$plusargs into a value wider than 128 bits");
        }
        let t = ty(w);
        let store = self.store(p, "sv", w, false)?;
        let n = vid.index();
        let _ = writeln!(
            self.out,
            "let pa{n} = {{ let mut o = [0u64; 2]; if {cx}.value_plusargs({w}, {fmt:?}, &mut o) {{ let sv = ((u128::from(o[1]) << 64) | u128::from(o[0])) as {t}; {store} true }} else {{ false }} }};"
        );
        let (rw, _) = w_of(self.d, self.body.values[vid].ty)?;
        self.set(vid, &conv(&format!("u128::from(pa{n})"), 128, rw));
        Ok(())
    }

    /// The text of a string-literal operand: a wide constant decoded earlier, or a literal of at
    /// most 128 bits, which is an ordinary constant vector (its characters, first one highest).
    fn const_text(&self, v: ValueId) -> Option<String> {
        self.strs.get(&v).cloned().or_else(|| {
            self.consts.get(&v).map(|(c, w)| {
                let bytes: Vec<u8> = (0..(*w as usize).div_ceil(8))
                    .rev()
                    .map(|i| (*c >> (8 * i)) as u8)
                    .skip_while(|b| *b == 0)
                    .collect();
                String::from_utf8_lossy(&bytes).into_owned()
            })
        })
    }

    /// `$readmemh`/`$readmemb(file, mem[, start[, finish]])` into a whole native array: the rows
    /// are copied out in Verilator's order (every dimension from its lowest index, rightmost
    /// fastest), `Context::readmem` (a port of `VL_READMEM_N`) fills them and they are copied
    /// back, so rows the file does not mention keep their value.
    fn emit_readmem(&mut self, hex: bool, lrm: bool, args: &[carc_ir::Arg], cx: &str) -> Res<()> {
        use carc_ir::Arg;
        let (Some(Arg::Val(file)), Some(Arg::Place(mem))) = (args.first(), args.get(1)) else {
            return unsup("$readmem without a file and a memory");
        };
        let Some(file) = self.const_text(*file) else {
            return unsup("$readmem with a non-constant file name");
        };
        if !matches!(mem, Place::Var(_)) {
            return unsup("$readmem into part of a variable");
        }
        let l = self.resolve(mem)?;
        let Root::Arr(pre, v, o, _) = &l.root else {
            return unsup("$readmem target is not a native unpacked array");
        };
        let Pty::T(t) = l.pty else {
            return unsup("$readmem target");
        };
        let Some(ai) = nat_array(self.d, *o, VarId::new(*v)) else {
            return unsup("$readmem target");
        };
        let mut dims = Vec::new();
        let mut et = t;
        while let Type::Unpacked { elem, range } = self.d.types.get(et) {
            dims.push(*range);
            et = *elem;
        }
        let lsb = dims[0].left.min(dims[0].right);
        // Row `r` of the file order to the storage position.
        let mut pos = String::from("0usize");
        let mut stride = 1usize;
        for r in dims.iter().rev() {
            let n = r.len() as usize;
            let k = format!("((r / {stride}) % {n})");
            let digit = if r.left >= r.right {
                format!("({} - {k})", n - 1)
            } else {
                k
            };
            pos = format!("{pos} + {digit} * {stride}");
            stride *= n;
        }
        let sval = |x: Option<&Arg>| -> Res<Option<String>> {
            match x {
                None => Ok(None),
                Some(Arg::Val(x)) => {
                    let (w, _) = self.vw(*x)?;
                    let e = self.vn(*x);
                    Ok(Some(format!(
                        "((({e} as u128) << {}) as i128 >> {}) as i64",
                        128 - w,
                        128 - w
                    )))
                }
                Some(_) => unsup("$readmem address"),
            }
        };
        let start = match sval(args.get(2))? {
            Some(e) => format!("({e}).max({lsb}i64) as u64"),
            None => format!("{lsb}i64 as u64"),
        };
        let finish = match sval(args.get(3))? {
            Some(e) => format!("({e}) as u64"),
            None => "u64::MAX".to_string(),
        };
        let (n, ew) = (ai.len, ai.ew);
        let nl = ew.div_ceil(64) as usize;
        // Elements wider than 128 bits are `[u64; nl]` (least significant word first), the row
        // layout the reader uses: copy word by word, masking the top word on the way back.
        let top = if ew % 64 == 0 {
            u64::MAX
        } else {
            (1u64 << (ew % 64)) - 1
        };
        let getv = if ew > 128 {
            format!("m[r * {nl}..r * {nl} + {nl}].copy_from_slice(&{pre}.v{v}[p]);")
        } else if nl == 1 {
            format!("m[r * 1] = {pre}.v{v}[p] as u64;")
        } else {
            format!("m[r * 2] = {pre}.v{v}[p] as u64; m[r * 2 + 1] = ({pre}.v{v}[p] >> 64) as u64;")
        };
        let setv = if ew > 128 {
            format!(
                "{pre}.v{v}[p].copy_from_slice(&m[r * {nl}..r * {nl} + {nl}]); {pre}.v{v}[p][{}] &= {top:#x}u64;",
                nl - 1
            )
        } else if nl == 1 {
            format!(
                "{pre}.v{v}[p] = (m[r] as {}) & {};",
                ty(ew),
                lit(mask_u128(!0, ew), ew)
            )
        } else {
            format!(
                "{pre}.v{v}[p] = ((m[r * 2] as u128) | ((m[r * 2 + 1] as u128) << 64)) & {};",
                lit(mask_u128(!0, ew), ew)
            )
        };
        let _ = writeln!(
            self.out,
            "{{ let mut m = vec![0u64; {n} * {nl}];\nfor r in 0..{n}usize {{ let p = {pos}; {getv} }}\n{cx}.readmem({hex}, {ew}, {n}, {lsb}, {file:?}, &mut m, {start}, {finish}, {lrm});\nfor r in 0..{n}usize {{ let p = {pos}; {setv} }} }}"
        );
        self.wr.push((pre.clone(), *v, *o, false, false));
        if let Some(cfg) = &self.proc {
            if pre != &self.st {
                return unsup("$readmem into a child instance from a dynamic process");
            }
            if cfg.dirty.contains(v) {
                let _ = writeln!(self.out, "k.dirty_in({v});");
            }
        }
        Ok(())
    }

    /// System tasks and functions of a dynamic process (the subset with native arguments).
    /// May a string literal be a `$display` operand (`CARC_NO_STR_ARG=1`: refused as before)?
    fn str_arg_ok(&self) -> bool {
        std::env::var_os("CARC_NO_STR_ARG").is_none()
    }

    /// [`w_of`] of the type of a system function's result; the four-state body also takes a
    /// four-state result of at most 128 bits (`set` makes it a `Q`).
    fn w_res(&self, t: carc_ir::TypeId) -> Res<(u32, bool)> {
        match self.d.types.bits_info(t) {
            Some(i) if self.quad && i.four_state && (1..=128).contains(&i.width) => {
                Ok((i.width, i.signed))
            }
            _ => w_of(self.d, t),
        }
    }

    fn emit_sys(
        &mut self,
        vid: ValueId,
        vd: &ValueDef,
        f: &carc_ir::SysFn,
        args: &[carc_ir::Arg],
    ) -> Res<()> {
        use carc_ir::SysFn;
        // The context: `k.ctx` in a process, the `c` argument in a static unit.
        let (tf, unit, scope, cx, in_unit) = if let Some(cfg) = &self.proc {
            (
                cfg.tf.max(1),
                cfg.unit,
                Some(format!("{:?}", cfg.scope)),
                "k.ctx",
                false,
            )
        } else if let Some((tf, unit, scope)) = &self.sys {
            (
                (*tf).max(1),
                *unit,
                scope.as_ref().map(|s| format!("{s:?}")),
                "c",
                true,
            )
        } else if !self.quad && is_pure_sys(f) {
            // no context needed: the arms of these functions never name it
            (1, 0, None, "c", true)
        } else {
            return unsup("system task in the static path");
        };
        if let SysFn::ReadMem { hex, lrm } = f {
            return self.emit_readmem(*hex, *lrm, args, cx);
        }
        if let SysFn::ValuePlusargs { fmt } = f {
            return self.emit_value_plusargs(vid, fmt, args, cx);
        }
        if matches!(
            f,
            SysFn::NetStrength { .. } | SysFn::SwitchSolve { .. } | SysFn::StrValue
        ) {
            return unsup("net strength in a fast unit");
        }
        let file = self.d.files.file_name(vd.loc).to_string();
        let line = vd.loc.line as i32;
        let mut vals = Vec::new();
        for a in args {
            match a {
                carc_ir::Arg::Val(v) => vals.push(*v),
                carc_ir::Arg::Place(_) => return unsup("place argument of a system task"),
            }
        }
        match f {
            SysFn::Display { kind, fmt, fd } => {
                if !matches!(
                    kind,
                    carc_ir::DisplayKind::Display | carc_ir::DisplayKind::Write
                ) {
                    return unsup("$strobe or $monitor");
                }
                // `$fdisplay(fd, ...)`: the first operand is the descriptor.
                let (fdx, vals) = if *fd {
                    let Some(first) = vals.first() else {
                        return unsup("file display without a descriptor");
                    };
                    let d = if self.is_q(*first) {
                        format!("{}.v", self.vn(*first))
                    } else {
                        self.vn(*first)
                    };
                    (Some(format!("{d} as u32")), &vals[1..])
                } else {
                    (None, &vals[..])
                };
                // `%m` names the instance; a Definition shared by instances cannot know it.
                let scope = match scope {
                    Some(s) => s,
                    None if fmt.contains("%m") || fmt.contains("%M") => {
                        return unsup("%m below the top in the static path");
                    }
                    None => "\"\"".to_string(),
                };
                let mut parts = Vec::new();
                let convs = fmt_arg_convs(fmt);
                for (ai, v) in vals.iter().enumerate() {
                    // only a `%s` operand may be rendered from literal bytes: a wide constant
                    // under `%d`/`%h`/... is a number
                    let is_s = convs.get(ai) == Some(&'s');
                    if let Some(t) = self.strs.get(v).filter(|_| self.str_arg_ok() && is_s) {
                        // a string literal operand: rendered from its bytes
                        parts.push(format!(
                            "FmtArg {{ value: FmtVal::Str(&{:?}), signed: false }}",
                            t.as_bytes()
                        ));
                        continue;
                    }
                    if self.strs.contains_key(v) {
                        // a string literal operand (`%s` of a file name) has no local
                        return unsup("string literal argument in the static path");
                    }
                    if self.quad && (self.is_q(*v) || self.is_wq(*v)) {
                        // a four-state value prints with its X and Z bits
                        let (_, signed, _) = self.binfo(*v)?;
                        let bits = self.bvx(*v)?;
                        parts.push(format!(
                            "FmtArg {{ value: FmtVal::Bits(&{bits}), signed: {signed} }}"
                        ));
                        continue;
                    }
                    let (w, signed) = self.vwd(*v)?;
                    let bits = if w > 128 {
                        // a wide value: its limbs, no unknown bits
                        format!(
                            "BitVec::from_planes({w}, &{}, &[0u64; {}])",
                            self.vn(*v),
                            kw(w)
                        )
                    } else {
                        format!("bv({w}, {} as u128)", self.vn(*v))
                    };
                    parts.push(format!(
                        "FmtArg {{ value: FmtVal::Bits(&{bits}), signed: {signed} }}"
                    ));
                }
                let nl = if *kind == carc_ir::DisplayKind::Display {
                    "s.push(b'\\n');"
                } else {
                    ""
                };
                let sink = match fdx {
                    Some(fdx) => format!("{cx}.nwrite({fdx} as u32, &s);"),
                    None => format!("{cx}.print(&s);"),
                };
                let _ = writeln!(
                    self.out,
                    "{{ let mut s = render(&{cx}, {fmt:?}, &[{}], {unit}, \"\", {scope}); {nl} {sink} }}",
                    parts.join(", ")
                );
            }
            SysFn::FinishLevel(l) => {
                let _ = writeln!(self.out, "{cx}.set_finish_level({l});");
            }
            SysFn::Finish { .. } if in_unit => {
                // The kernel learns of it from `got_finish` after the static evaluation.
                let _ = writeln!(self.out, "c.finish(FileLine::new({file:?}, {line}));");
            }
            SysFn::Stop { .. } if in_unit => {
                // As `Kernel::finish(.., stop = true)`; the kernel takes `got_error` as the stop.
                let _ = writeln!(
                    self.out,
                    "c.print_warn_error(\"%Error\", FileLine::new({file:?}, {line}), \"Verilog $stop\"); c.print(b\"Aborting...\\n\"); c.got_error = true; c.got_finish = true;"
                );
            }
            SysFn::Finish { .. } => {
                let _ = writeln!(self.out, "k.finish({file:?}, {line}, false);");
            }
            SysFn::Stop { .. } => {
                let _ = writeln!(self.out, "k.finish({file:?}, {line}, true);");
            }
            SysFn::AssertCtl { directives } => {
                if vals.len() > 2 {
                    return unsup("assertion control with a scope list in the static path");
                }
                let arg = |i: usize| {
                    vals.get(i)
                        .map_or("0u32".to_string(), |v| format!("({} as u32)", self.vn(*v)))
                };
                let _ = writeln!(
                    self.out,
                    "{cx}.assert_ctl({}, {}, {directives});",
                    arg(0),
                    arg(1)
                );
            }
            SysFn::AssertCtlGet {
                query,
                types,
                directives,
                label,
            } => {
                let (w, _) = self.w_res(vd.ty)?;
                let e = if self.d.assert_scoped {
                    let Some(scope) = &scope else {
                        return unsup("scoped assertion control below the top in the static path");
                    };
                    format!(
                        "u64::from({cx}.assert_ctl_get_at(carcilator_rt::assertctl::AssertQuery::{query:?}, {types}, {directives}, {scope}, {label:?}))"
                    )
                } else {
                    format!(
                        "u64::from({cx}.assert_ctl_get(carcilator_rt::assertctl::AssertQuery::{query:?}, {types}, {directives}))"
                    )
                };
                self.set(vid, &conv(&e, 64, w));
            }
            SysFn::StopIgnored => {
                let (w, _) = self.w_res(vd.ty)?;
                let e = format!("u64::from({cx}.stop_ignored(FileLine::new({file:?}, {line})))");
                self.set(vid, &conv(&e, 64, w));
            }
            SysFn::Time | SysFn::STime => {
                let (w, _) = self.w_res(vd.ty)?;
                let e = format!("(({cx}.time + {tf}u64 / 2) / {tf}u64)");
                self.set(vid, &conv(&e, 64, w));
            }
            SysFn::Urandom if !vals.is_empty() => {
                let (w, _) = w_of(self.d, vd.ty)?;
                let e = format!(
                    "u64::from({cx}.urandom_seeded_ii({} as u32))",
                    self.vn(vals[0])
                );
                self.set(vid, &conv(&e, 64, w));
            }
            SysFn::Random | SysFn::Urandom => {
                // One draw of the shared generator, in program order, like the event-driven
                // body (`body.rs`): a static unit runs only when it is due (it is a unit with a
                // system task, so the dirty-bit skipping never elides a run).
                let (w, _) = self.w_res(vd.ty)?;
                self.set(vid, &conv(&format!("u64::from({cx}.random_i())"), 64, w));
            }
            SysFn::UrandomRange => {
                // `$urandom_range(hi, lo)`: one draw, the same helper as the event-driven body.
                let (w, _) = self.w_res(vd.ty)?;
                let arg = |i: usize| {
                    vals.get(i)
                        .map_or("0u32".to_string(), |v| format!("({} as u32)", self.vn(*v)))
                };
                let e = format!("u64::from({cx}.urandom_range_i({}, {}))", arg(0), arg(1));
                self.set(vid, &conv(&e, 64, w));
            }
            // A two-state value has no X/Z (the quad emitter keeps refusing this).
            SysFn::IsUnknown if !self.quad => {
                let (w, _) = self.w_res(vd.ty)?;
                self.set(vid, &conv("0u64", 64, w));
            }
            // Population counts of a two-state operand (narrow: one `u128`, wide: its limbs); a
            // four-state operand keeps the kernel's `BitVec` form (red first: BlackParrot's
            // `assert($countones(..) <= 1)` forced 18 clocked units dynamic).
            SysFn::CountOnes | SysFn::OneHot | SysFn::OneHot0 if !self.quad => {
                let Some(v) = vals.first() else {
                    return unsup("system function without an argument");
                };
                let (wa, _) = self.vwd(*v)?;
                let a = self.vn(*v);
                let ones = if wa > 128 {
                    format!("{a}.iter().map(|l| l.count_ones()).sum::<u32>()")
                } else {
                    format!("{a}.count_ones()")
                };
                let (w, _) = self.w_res(vd.ty)?;
                let e = match f {
                    SysFn::CountOnes => format!("u64::from({ones})"),
                    SysFn::OneHot => format!("u64::from({ones} == 1)"),
                    _ => format!("u64::from({ones} <= 1)"),
                };
                self.set(vid, &conv(&e, 64, w));
            }
            SysFn::RandReset {
                scope,
                salt,
                assign,
            } => {
                let (w, _) = self.w_res(vd.ty)?;
                let words = format!(
                    "{cx}.scoped_rand_bits({w}, carcilator_rt::rand::murmur64_hash({scope:?}), {salt}u64, {assign})"
                );
                let e = if w <= 64 {
                    conv(&format!("{words}[0]"), 64, w)
                } else {
                    conv(
                        &format!(
                            "{{ let r = {words}; u128::from(r[0]) | (u128::from(r[1]) << 64) }}"
                        ),
                        128,
                        w,
                    )
                };
                self.set(vid, &e);
            }
            SysFn::TestPlusargs => {
                let Some(text) = vals.first().and_then(|v| self.const_text(*v)) else {
                    return unsup("$test$plusargs with a non-constant pattern");
                };
                let (w, _) = self.w_res(vd.ty)?;
                self.set(
                    vid,
                    &conv(&format!("u128::from({cx}.test_plusargs({text:?}))"), 128, w),
                );
            }
            SysFn::Ignored(n) if n.starts_with("systf\u{1}") => {
                return unsup("a user system task or function (VPI) in static code");
            }
            SysFn::Ignored(n) if n.starts_with("vpiassert\u{1}") => {
                return unsup("a VPI assertion hook in static code");
            }
            SysFn::Ignored(_) => {}
            SysFn::Fopen if in_unit => {
                // The static evaluation keeps its descriptors in the `Context` table (`Context::fopen`,
                // the table `$fwrite`/`$fclose` of static code use), the event kernel's in its own:
                // a descriptor made here must stay with static code, so the result may only be
                // stored to a local of the body (`fp = $fopen(..)` in a task).
                let local_only = self.body.values.iter().all(|u| match &u.op {
                    Op::Write { value, place, .. } if *value == vid => {
                        matches!(place, Place::Local(_))
                    }
                    op => {
                        let mut used = false;
                        op.operands(&mut |x| used |= x == vid);
                        !used
                    }
                });
                if !local_only {
                    return unsup("$fopen descriptor stored outside a local");
                }
                let Some(name) = vals.first().and_then(|v| self.const_text(*v)) else {
                    return unsup("$fopen with a non-constant name");
                };
                let mode = match vals.get(1) {
                    Some(m) => match self.const_text(*m) {
                        Some(m) => m,
                        None => return unsup("$fopen with a non-constant mode"),
                    },
                    None => return unsup("multi-channel $fopen in static code"),
                };
                let (w, _) = self.w_res(vd.ty)?;
                self.set(
                    vid,
                    &conv(
                        &format!("u64::from({cx}.nfiles.open({name:?}, {mode:?}))"),
                        64,
                        w,
                    ),
                );
            }
            SysFn::Fflush | SysFn::Fclose => {
                // No operand: every open stream (`$fflush;`).
                let m = if matches!(f, SysFn::Fclose) {
                    "fclose"
                } else {
                    "fflush"
                };
                match vals.first() {
                    Some(fd) => {
                        // (the one descriptor table of the model, `Context::nfiles`)
                        let call = if m == "fclose" { "close" } else { "fflush" };
                        let _ = writeln!(self.out, "{cx}.nfiles.{call}({} as u32);", self.vn(*fd));
                    }
                    None if m == "fflush" => {
                        let _ = writeln!(self.out, "{cx}.fflush_all();");
                    }
                    None => return unsup("$fclose without a descriptor"),
                }
            }
            other => return unsup(format!("system task {other:?} in a native process")),
        }
        Ok(())
    }

    fn emit_bin(
        &mut self,
        vid: ValueId,
        vd: &ValueDef,
        op: carc_ir::BinOp,
        a: ValueId,
        b: ValueId,
    ) -> Res<()> {
        let (w, _) = w_of(self.d, vd.ty)?;
        let (wa, sa) = self.vw(a)?;
        let (wb, sb) = self.vw(b)?;
        if xfast() && self.bail.is_some() && xdom_on() {
            self.lazy_dom_operand(vid, op, a, b, w);
        }
        let e = bin_expr(op, &self.vn(a), wa, sa, &self.vn(b), wb, sb, w)?;
        self.set(vid, &e);
        Ok(())
    }

    /// The values only `root` (an operand of `owner`) computes, transitively, in the block of `owner`: nothing else uses them.
    fn dom_cone(&mut self, root: ValueId, owner: ValueId) -> Vec<ValueId> {
        let body = self.body;
        let (users, blk) = self.dom_maps.get_or_insert_with(|| {
            let mut users: std::collections::HashMap<ValueId, Vec<ValueId>> = Default::default();
            let mut blk: std::collections::HashMap<ValueId, BlockId> = Default::default();
            for (bid, b) in body.blocks.iter_enumerated() {
                for &v in &b.ops {
                    blk.insert(v, bid);
                }
            }
            for (id, vd) in body.values.iter_enumerated() {
                vd.op
                    .operands(&mut |u| users.entry(u).or_default().push(id));
            }
            // a terminator's operands count as users outside any cone
            let outside = ValueId::new(body.values.len());
            for b in body.blocks.iter() {
                b.term
                    .operands(&mut |u| users.entry(u).or_default().push(outside));
            }
            (users, blk)
        });
        let Some(&ob) = blk.get(&owner) else {
            return Vec::new();
        };
        let mut cone: std::collections::HashSet<ValueId> = Default::default();
        let mut stack = vec![root];
        while let Some(c) = stack.pop() {
            if blk.get(&c) != Some(&ob) || !cone.insert(c) {
                continue;
            }
            body.values[c].op.operands(&mut |u| stack.push(u));
        }
        loop {
            let bad: Vec<ValueId> = cone
                .iter()
                .copied()
                .filter(|c| {
                    users
                        .get(c)
                        .is_none_or(|us| us.iter().any(|u| *u != owner && !cone.contains(u)))
                })
                .collect();
            if bad.is_empty() {
                break;
            }
            for c in bad {
                cone.remove(&c);
            }
        }
        cone.into_iter().collect()
    }

    /// `owner = a OP b` for `&&`, `||`, `&`, `|`: when the operand `d` is a known value that decides the result (`0 && x`,
    /// `1 || x`, `0 & x`, `1..1 | x`; LRM 11.4.7, 11.4.8) the unknown bits of the other operand `l` do not matter. The reads
    /// that only `l`'s computation makes get their unknown-plane test here, when `d` does not decide (lane v9-dom): the entry
    /// of the unit then does not test them (`XSpan::Lazy`). Writes `if !(d decides) && (tests) { four-state body }`.
    fn lazy_dom_operand(
        &mut self,
        owner: ValueId,
        op: carc_ir::BinOp,
        a: ValueId,
        b: ValueId,
        w: u32,
    ) {
        use carc_ir::BinOp as B;
        let Some(slow) = self.bail.clone() else {
            return;
        };
        if a == b || !matches!(op, B::LogAnd | B::LogOr | B::And | B::Or) {
            return;
        }
        let Ok((wd_a, _)) = self.vw(a) else { return };
        let Ok((wd_b, _)) = self.vw(b) else { return };
        if wd_a > 128 || wd_b > 128 || w > 128 {
            return;
        }
        let Some(written) = self.written_blocking() else {
            return;
        };
        for (d, l, wd) in [(a, b, wd_a), (b, a, wd_b)] {
            let decides = match op {
                B::LogAnd | B::And => format!("{} == 0", self.vn(d)),
                B::LogOr => format!("{} != 0", self.vn(d)),
                _ if wd == w => format!("{} == {}", self.vn(d), lit(mask_u128(!0, w), w)),
                _ => continue,
            };
            if self.lazy_dom_side(owner, l, Some(d), &decides, &slow, &written) {
                return;
            }
        }
    }

    /// The pending tests of the dominated operands as one branch to the four-state body.
    fn flush_lazy(&mut self) {
        if self.lazy_pending.is_empty() {
            return;
        }
        let Some(slow) = self.bail.clone() else {
            return;
        };
        let mut c = std::mem::take(&mut self.lazy_pending).join(" | ");
        if std::env::var_os("CARC_XDOM_STATS").is_some() {
            c = format!("carcilator_rt::native::quad::xdl(\"{slow}\", {c})");
        }
        let _ = writeln!(self.out, "if {c} {{ {slow}(s); return; }}");
    }

    /// `owner = c ? a : b`: the reads only the arm `a` computes are irrelevant when `c` is known zero, those of `b` when `c` is known
    /// non-zero (the select's own reads stay on the entry guard, so `c` is known here; lane v9-xdom).
    fn lazy_dom_mux(&mut self, owner: ValueId, c: ValueId, a: ValueId, b: ValueId) {
        let Some(slow) = self.bail.clone() else {
            return;
        };
        let Some(written) = self.written_blocking() else {
            return;
        };
        let cn = self.vn(c);
        self.lazy_dom_side(owner, a, Some(c), &format!("{cn} == 0"), &slow, &written);
        self.lazy_dom_side(owner, b, Some(c), &format!("{cn} != 0"), &slow, &written);
    }

    /// The lazy test of the reads only `l` (an operand of `owner`) computes: `decides` is the condition under which the other
    /// operand `d` (when it is one) makes `l`'s unknown bits irrelevant. True when some read became lazy.
    fn lazy_dom_side(
        &mut self,
        owner: ValueId,
        l: ValueId,
        d: Option<ValueId>,
        decides: &str,
        slow: &str,
        written: &std::collections::HashSet<(String, usize)>,
    ) -> bool {
        {
            let cone = self.dom_cone(l, owner);
            if d.is_some_and(|d| cone.contains(&d)) {
                return false;
            }
            let mut idx: Vec<usize> = Vec::new();
            let mut tests: Vec<(String, usize)> = Vec::new();
            for c in &cone {
                let Some(&(lo, hi)) = self.xr_of.get(c) else {
                    continue;
                };
                for (k, e) in xreads_range(lo, hi).iter().enumerate() {
                    if matches!(e.3, XSpan::Lazy(_)) || written.contains(&(e.0.clone(), e.1)) {
                        continue;
                    }
                    // (the variables that are not arrays stay on the entry guard unless `CARC_XDOM_VARS=1`: measured on Vortex
                    // mini hello, the fast prefix of the units whose scalar reads are X as often as not costs more than it spares)
                    if !matches!(e.3, XSpan::Elem(_))
                        && std::env::var_os("CARC_XDOM_NOVARS").is_some()
                    {
                        continue;
                    }
                    if let Some(t) = dom_test(self.d, self.def, e) {
                        idx.push(lo + k);
                        tests.push(t);
                    }
                }
            }
            if tests.is_empty() {
                return false;
            }
            xreads_mark_lazy(&idx);
            if xdom_adapt_on() {
                // the runs a deciding operand spares are counted per variable; a test that finds an unknown bit reports it
                let mut save = String::new();
                let mut chain = String::new();
                let mut seen: Vec<usize> = Vec::new();
                for (t, b) in &tests {
                    if !seen.contains(b) {
                        seen.push(*b);
                        save.push_str(&xd_save(
                            *b,
                            &format!("dm & (s.xb[{}] & {:#x} != 0)", b >> 3, 1u32 << (b & 7)),
                        ));
                        save.push(' ');
                    }
                    let _ = write!(
                        chain,
                        "if !dm & ({t}) {{ xdh(s, {b}usize); {slow}(s); return; }} "
                    );
                }
                // (the whole of it only while one of the variables' bits is set: a design with little X pays one test)
                let any: Vec<String> = seen
                    .iter()
                    .map(|b| format!("(s.xb[{}] & {:#x})", b >> 3, 1u32 << (b & 7)))
                    .collect();
                let _ = writeln!(
                    self.out,
                    "if ({}) != 0 {{ let dm = {decides}; {save}{chain}}}",
                    any.join(" | ")
                );
            } else {
                // one branch before the first store, the tests combined without short circuits (lane v9-xdom: a branch per
                // dominated operand mispredicted as often as the data changes)
                let ts: Vec<&str> = tests.iter().map(|t| t.0.as_str()).collect();
                self.lazy_pending
                    .push(format!("(!({decides}) & (({})))", ts.join(") | (")));
            }
            true
        }
    }

    /// `a ** b` of known operands never creates X (`CARC_NO_POW_DEFINED=1` restores the refusal): LRM 11.4.3 Table 11-4
    /// gives x only for a zero base with a negative exponent, so a base that is a nonzero constant, or an exponent that
    /// is unsigned or a nonnegative constant, is a defined result of the machine-word power (`powu`).
    fn pow_defined(&self, a: ValueId, b: ValueId) -> bool {
        if std::env::var_os("CARC_NO_POW_DEFINED").is_some() {
            return false;
        }
        let unsafe_all = std::env::var("CARC_POW_DEFINED_UNSAFE").is_ok_and(|v| v == "all");
        if unsafe_all {
            return true;
        }
        let nonzero_base = self.consts.get(&a).is_some_and(|c| c.0 != 0);
        let signed_b = self
            .d
            .types
            .bits_info(self.body.values[b].ty)
            .is_none_or(|i| i.signed);
        let nonneg_b = !signed_b
            || self.consts.get(&b).is_some_and(|(c, w)| {
                // a signed constant is nonnegative when its top bit (bit w-1) is clear
                *w == 0 || (*c >> (*w - 1).min(127)) & 1 == 0
            });
        nonzero_base || nonneg_b
    }

    /// Operations of a fast body that can create X or Z from known operands (LRM 11.4.2 division by
    /// zero, 11.5.1 select outside the value, a function's uninitialised result, calls the fast body
    /// does not model): the unit keeps only its four-state body.
    fn xfast_check(&mut self, vd: &ValueDef) {
        let four = |t: carc_ir::TypeId| self.d.types.bits_info(t).is_some_and(|i| i.four_state);
        match &vd.op {
            Op::Bin(carc_ir::BinOp::Div | carc_ir::BinOp::Mod, _, b)
                if four(vd.ty) && !self.consts.get(b).is_some_and(|c| c.0 != 0) =>
            {
                let cond = self
                    .vwd(*b)
                    .ok()
                    .filter(|(w, _)| *w <= 128)
                    .map(|_| format!("{} != 0", self.vn(*b)));
                self.xguard(cond, || "division by a divisor that may be zero".into());
            }
            Op::Bin(carc_ir::BinOp::Pow, a, b) if four(vd.ty) => {
                if !self.pow_defined(*a, *b) {
                    xbirth(|| "power".into());
                }
            }
            Op::Extract { value, lsb, width } => {
                let vw = self
                    .d
                    .types
                    .bits_info(self.body.values[*value].ty)
                    .map_or(0, |i| i.width);
                let inside = self
                    .consts
                    .get(lsb)
                    .is_some_and(|(c, _)| *c + u128::from(*width) <= u128::from(vw))
                    || self.idx_within(*lsb, *width, vw)
                    || self.irange(*lsb, 0).is_some_and(|(lo, hi)| {
                        lo >= 0 && hi + i128::from(*width) <= i128::from(vw)
                    });
                if four(self.body.values[*value].ty) && !inside {
                    let cond = match self.index_of(*lsb) {
                        Ok(Off::Dyn(e)) => Some(format!(
                            "matches!({e}, Some(lb) if lb >= 0 && lb + {width}i64 <= {vw}i64)"
                        )),
                        _ => None,
                    };
                    self.xguard(cond, || {
                        "part select of a four-state value that may lie outside it".into()
                    });
                }
            }
            // a call of a function is emitted in the fast variant, which records its own X-births
            Op::DpiCall { .. } | Op::Dpi(..) => {
                xbirth(|| "call".into());
            }
            // (`$time`/`$stime` are four-state typed but always known: their value planes are the simulation time)
            Op::SysCall(f, _)
                if four(vd.ty)
                    && (std::env::var_os("CARC_NO_XCONST_FAST").is_some()
                        || (self.bail.is_none()
                            && std::env::var_os("CARC_XCONST_SYS").is_none())
                        || !matches!(f, carc_ir::SysFn::Time | carc_ir::SysFn::STime)) =>
            {
                xbirth(|| format!("system function with a four-state result ({f:?})"));
            }
            _ => {}
        }
    }

    /// Rust `bool` expression: does the (two-state) case value match the item under `mode`?
    /// Wildcard bits come from the unknown plane of a four-state constant item: `z` for `casez`,
    /// `x` and `z` for `casex` and `inside`; against a known value an `x` bit of a `case`/`casez`
    /// item matches nothing (`carcilator_rt::native::bitvec`: `case_eq`, `casez_match`,
    /// `casex_match`, `wild_eq`).
    fn case_cond(&self, value: ValueId, it: &CaseItem, mode: CaseMode) -> Res<String> {
        let (wv, sv) = self.vwd(value)?;
        // `CARC_NO_WIDE_CASE=1` (generation time): a case or `inside` over a wide value stays
        // refused, for an A/B run
        if wv > 128 && std::env::var_os("CARC_NO_WIDE_CASE").is_some() {
            return unsup(format!("value of width {wv} in the static path"));
        }
        let xv = self.vn(value);
        match it {
            CaseItem::Value(i) => {
                let (val, unk, wi) = match self.wild.get(i) {
                    Some(&(v, u, w)) => (v, u, w),
                    None => {
                        let (wi, _) = self.vwd(*i)?;
                        let _ = wi;
                        return Ok(format!(
                            "{} == {}",
                            conv(&xv, wv, wv.max(wi)),
                            conv(&self.vn(*i), wi, wv.max(wi))
                        ));
                    }
                };
                if wv.max(wi) > 128 {
                    return unsup("case item with unknown bits on a wide value");
                }
                let m = wv.max(wi);
                let full = mask_u128(!0, m);
                let zbits = val & unk;
                let xbits = unk & !val;
                let wildcard = match mode {
                    CaseMode::Case => 0,
                    CaseMode::CaseZ => zbits,
                    CaseMode::CaseX | CaseMode::Inside => unk,
                };
                if unk & !wildcard != 0 {
                    // An unknown item bit that is not a wildcard equals no known value.
                    return Ok("false".to_string());
                }
                let _ = xbits;
                let known = val & !unk;
                Ok(format!(
                    "(({} ^ {}) & {}) == 0",
                    conv(&xv, wv, m),
                    lit(known, m),
                    lit(full & !wildcard, m)
                ))
            }
            CaseItem::Range(lo, hi) => {
                let (wl, sl) = self.vwd(*lo)?;
                let (wh, sh) = self.vwd(*hi)?;
                let m = wv.max(wl).max(wh);
                if m > 128 {
                    // an unsigned range of wide values: limb-wise order
                    if sv || sl || sh {
                        return unsup("signed range on wide values");
                    }
                    let (v, l, h) = (
                        conv(&xv, wv, m),
                        conv(&self.vn(*lo), wl, m),
                        conv(&self.vn(*hi), wh, m),
                    );
                    return Ok(format!(
                        "(w_cmp(&{v}, &{l}) != std::cmp::Ordering::Less && w_cmp(&{v}, &{h}) != std::cmp::Ordering::Greater)"
                    ));
                }
                let ext = |x: &str, wx: u32| -> String {
                    if sv {
                        sx(&extend_to(x, wx, m, true), m, m)
                    } else {
                        conv(x, wx, m)
                    }
                };
                let (v, l, h) = (ext(&xv, wv), ext(&self.vn(*lo), wl), ext(&self.vn(*hi), wh));
                Ok(format!("({v} >= {l} && {v} <= {h})"))
            }
        }
    }

    /// Is the switch emitted as a `match`?
    fn switch_is_match(
        &self,
        value: ValueId,
        cases: &[(carc_ir::CaseLabel, BlockId)],
        cm: CaseMode,
        check: carc_ir::UniqPrio,
    ) -> bool {
        !self.switch_q(value, cases)
            && cm == CaseMode::Case
            && check == carc_ir::UniqPrio::None
            && cases.len() >= 8
            && std::env::var_os("CARC_NO_SWMATCH").is_none()
            && self.match_arms(value, cases, &|_| String::new()).is_some()
    }

    /// Constants whose every use is a label item of a switch emitted as a `match`.
    fn match_label_consts(&self) -> std::collections::HashSet<ValueId> {
        let mut label: HashMap<ValueId, usize> = HashMap::new();
        for blk in self.body.blocks.iter() {
            if let Terminator::Switch {
                value,
                cases,
                mode,
                check,
                ..
            } = &blk.term
                && self.switch_is_match(*value, cases, *mode, *check)
            {
                for (l, _) in cases {
                    for it in &l.items {
                        if let carc_ir::CaseItem::Value(v) = it {
                            *label.entry(*v).or_default() += 1;
                        }
                    }
                }
            }
        }
        if label.is_empty() {
            return Default::default();
        }
        let mut uses: HashMap<ValueId, usize> = HashMap::new();
        for blk in self.body.blocks.iter() {
            for &o in &blk.ops {
                self.body.values[o]
                    .op
                    .operands(&mut |x| *uses.entry(x).or_default() += 1);
            }
            blk.term.operands(&mut |x| *uses.entry(x).or_default() += 1);
        }
        label
            .into_iter()
            .filter(|(v, n)| {
                uses.get(v) == Some(n)
                    && matches!(self.body.values[*v].op, Op::Const(Const::Bits(_)))
            })
            .map(|(v, _)| v)
            .collect()
    }

    /// The arms of a `match` for a case over constants (`None` when one item is not a plain
    /// unsigned constant of the value's type size, or a value would repeat).
    fn match_arms(
        &self,
        value: ValueId,
        cases: &[(carc_ir::CaseLabel, BlockId)],
        jump: &dyn Fn(BlockId) -> String,
    ) -> Option<String> {
        let (wv, sv) = self.vwd(value).ok()?;
        if sv || wv > 128 {
            return None;
        }
        let mut seen = std::collections::HashSet::new();
        let mut arms = String::new();
        for (label, target) in cases {
            if label.items.is_empty() {
                return None;
            }
            let mut pats = Vec::new();
            for it in &label.items {
                let carc_ir::CaseItem::Value(i) = it else {
                    return None;
                };
                if self.wild.contains_key(i) {
                    return None;
                }
                let &(v, wi) = self.consts.get(i)?;
                let (_, si) = self.vwd(*i).ok()?;
                if si || wi > 128 || mask_u128(v, wv) != v {
                    return None;
                }
                if seen.insert(v) {
                    pats.push(lit(v, wv));
                }
            }
            if pats.is_empty() {
                continue;
            }
            arms.push_str(&format!("{} => {}, ", pats.join(" | "), jump(*target)));
        }
        Some(arms)
    }

    fn goto(b: BlockId) -> String {
        format!("blk = {}; continue 'run;", b.index())
    }

    /// The jump to block `b` as the leaf of an expression: the block number the `loop`/`match`
    /// form assigns to `blk`, or a `break` out of the label of the block (structured form).
    fn jleaf(&self, b: BlockId) -> String {
        // a jump of a guarded scan's body to its latch leaves the loop (`scan.rs`)
        let b = match self
            .scans
            .iter()
            .find(|p| b.index() == p.latch && p.hit.contains(&self.cur_blk))
        {
            Some(p) => BlockId::new(p.exit),
            None => b,
        };
        match &self.lbl {
            Some(l) => {
                let q = l.pos[&b.index()];
                if l.is_back(self.cur_pos, q) {
                    format!("continue 'L{q}")
                } else {
                    format!("break 'l{q}")
                }
            }
            None => b.index().to_string(),
        }
    }

    /// The statement ending a jump whose targets are leaves of `expr`.
    fn jstmt(&self, expr: &str) -> String {
        match &self.lbl {
            Some(_) => format!("{expr};"),
            None => format!("blk = {expr}; continue 'run;"),
        }
    }

    fn emit_term(&mut self, blk: &Block, mode: FMode) -> Res<()> {
        if mode == FMode::Unit
            && let Some(sp) = self.split.clone()
        {
            match &blk.term {
                Terminator::Delay { amount, resume } => {
                    let (w, _) = self.vw(*amount)?;
                    let n = self.vn(*amount);
                    let t = if w <= 64 {
                        format!("({n} as u64).saturating_mul({}u64)", sp.tf)
                    } else {
                        format!(
                            "u64::try_from({n}).unwrap_or(0).saturating_mul({}u64)",
                            sp.tf
                        )
                    };
                    let _ = writeln!(
                        self.out,
                        "s.spt{n_} = {t}; s.sp{n_} = {}; s.busy{n_} = true;",
                        resume.index() + 1,
                        n_ = sp.n
                    );
                    self.write_back();
                    self.out.push_str("return;\n");
                    return Ok(());
                }
                Terminator::Wait { event, resume } => {
                    // the terms are built by the dispatch (`split_epilogue`); refuse here what it
                    // cannot build
                    self.proc_terms(event)?;
                    let _ = writeln!(
                        self.out,
                        "s.sp{n_} = {}; s.busy{n_} = true;",
                        resume.index() + 1,
                        n_ = sp.n
                    );
                    self.write_back();
                    self.out.push_str("return;\n");
                    return Ok(());
                }
                _ => {}
            }
        }
        if mode == FMode::Proc {
            let Some(cfg) = &self.proc else {
                return unsup("process mode without a configuration");
            };
            let (pid, tf) = (cfg.pid, cfg.tf);
            match &blk.term {
                Terminator::Delay { amount, resume } => {
                    let (w, _) = self.vw(*amount)?;
                    let n = self.vn(*amount);
                    let t = if w <= 64 {
                        format!("({n} as u64).saturating_mul({tf}u64)")
                    } else {
                        format!("u64::try_from({n}).unwrap_or(0).saturating_mul({tf}u64)")
                    };
                    let sp = self.spill.clone();
                    let _ = writeln!(
                        self.out,
                        "{sp}w.f{pid}.blk = {}; k.delay(tc.tid, {t}); return;",
                        resume.index()
                    );
                    return Ok(());
                }
                Terminator::Wait { event, resume } => {
                    let terms = self.proc_terms(event)?;
                    let sp = self.spill.clone();
                    let _ = writeln!(
                        self.out,
                        "{{ {terms} {sp}w.f{pid}.blk = {}; k.subscribe(tc.tid, terms); return; }}",
                        resume.index()
                    );
                    return Ok(());
                }
                Terminator::Finish(kind) => {
                    let stop = matches!(kind, carc_ir::FinishKind::Stop(_));
                    let file = self.d.files.file_name(blk.term_loc).to_string();
                    let line = blk.term_loc.line as i32;
                    let _ = writeln!(
                        self.out,
                        "k.finish({file:?}, {line}, {stop});\nk.end(tc.tid); return;"
                    );
                    return Ok(());
                }
                Terminator::Unreachable => {
                    let file = self.d.files.file_name(blk.term_loc).to_string();
                    let line = blk.term_loc.line;
                    let _ = writeln!(
                        self.out,
                        "k.fail(format!(\"reached an unreachable terminator at {{}}:{line}\", {file:?})); return;"
                    );
                    return Ok(());
                }
                _ => {}
            }
        }
        match &blk.term {
            Terminator::Jump(t) => {
                let g = match &self.lbl {
                    Some(_) => self.jstmt(&self.jleaf(*t)),
                    None => Self::goto(*t),
                };
                let _ = writeln!(self.out, "{g}");
            }
            Terminator::Branch {
                cond,
                then_,
                else_,
                x_is,
            } if self.is_q(*cond) || self.is_wq(*cond) => {
                let s = self.branch_q(*cond, *then_, *else_, x_is);
                let _ = writeln!(self.out, "{s}");
            }
            Terminator::Branch {
                cond, then_, else_, ..
            } => {
                let e = format!(
                    "if {} != 0 {{ {} }} else {{ {} }}",
                    self.vn(*cond),
                    self.jleaf(*then_),
                    self.jleaf(*else_)
                );
                let st = self.jstmt(&e);
                let _ = writeln!(self.out, "{st}");
            }
            Terminator::Switch {
                value,
                cases,
                default,
                mode: cm,
                check,
            } => {
                let mut s = String::new();
                let quad_sw = self.switch_q(*value, cases);
                // a plain `case` over constants is a Rust `match` (a jump table), not an if-chain
                // (`CARC_NO_SWMATCH=1` keeps the chain)
                if self.switch_is_match(*value, cases, *cm, *check)
                    && let Some(arms) = self.match_arms(*value, cases, &|b| self.jleaf(b))
                {
                    let st = self.jstmt(&format!(
                        "match {} {{ {arms}_ => {} }}",
                        self.vn(*value),
                        self.jleaf(*default)
                    ));
                    let _ = writeln!(self.out, "{st}");
                    return Ok(());
                }
                let mut label_conds: Vec<String> = Vec::new();
                for (label, target) in cases {
                    let mut conds = Vec::new();
                    for it in &label.items {
                        conds.push(if quad_sw {
                            self.case_cond_q(*value, it, *cm)?
                        } else {
                            self.case_cond(*value, it, *cm)?
                        });
                    }
                    let cond = if conds.is_empty() {
                        "false".to_string()
                    } else {
                        conds.join(" || ")
                    };
                    label_conds.push(cond.clone());
                    let _ = write!(s, "if {cond} {{ {} }} else ", self.jleaf(*target));
                }
                let file = self.d.files.file_name(blk.term_loc).to_string();
                let line = blk.term_loc.line as i32;
                let report = |me: &Self, msg: &str| -> Res<String> {
                    if me.proc.is_some() {
                        Ok(format!("k.pend_viol({file:?}, {line}, {msg:?}); "))
                    } else if me.warn_ok {
                        Ok(format!(
                            "pend_warn({}, {file:?}, {line}, {msg:?}); ",
                            me.warn_id
                        ))
                    } else {
                        unsup("unique/priority case in a combinational unit")
                    }
                };
                let warn = if check.reports_no_match() {
                    report(self, check.no_match_msg())?
                } else {
                    String::new()
                };
                // more than one arm matches (LRM 12.5.3): reported, the first match is taken
                let mut overlap: Option<String> = None;
                if check.checks_overlap()
                    && label_conds.len() > 1
                    && carc_ir::switch_may_overlap(self.body, cases, *cm)
                {
                    let n = label_conds
                        .iter()
                        .map(|c| format!("(({c}) as u32)"))
                        .collect::<Vec<_>>()
                        .join(" + ");
                    let w = report(self, check.overlap_msg())?;
                    overlap = Some(format!("if {n} > 1 {{ {w} }}\n"));
                }
                let _ = write!(s, "{{ {warn}{} }}", self.jleaf(*default));
                if let Some(o) = overlap {
                    s = format!("{{ {o}{s} }}");
                }
                let st = self.jstmt(&s);
                let _ = writeln!(self.out, "{st}");
            }
            Terminator::Return(v) => match (mode, v) {
                (FMode::Func, v) => {
                    let sig = self.fsig.as_ref().expect("function signature");
                    let outs: Vec<usize> = sig
                        .params
                        .iter()
                        .filter(|p| p.1 != ArgDir::Input)
                        .map(|p| p.0)
                        .collect();
                    let ret = sig.ret;
                    let sig_ret_q = sig.ret_q;
                    for l in outs {
                        let lt = self.body.locals[carc_ir::LocalId::new(l)].ty;
                        if self.wqloc(lt) {
                            let _ = writeln!(self.out, "*o{l} = l{l}.clone();");
                        } else {
                            let _ = writeln!(self.out, "*o{l} = l{l};");
                        }
                    }
                    let fid = self.fid_of_name().to_string();
                    for l in self.persist.clone() {
                        let _ = writeln!(self.out, "{}.sl{fid}_{l} = l{l};", self.st);
                    }
                    let ret_q = sig_ret_q;
                    match (ret, v) {
                        (Some(rw), Some(v)) if ret_q && rw > quad::qmax() => {
                            let e = format!("ops::fit({}.clone(), {rw}, true)", self.bvx(*v)?);
                            let _ = writeln!(self.out, "return {e};");
                        }
                        (Some(rw), Some(v)) if ret_q => {
                            let e = self.qx_fit(*v, rw)?;
                            let _ = writeln!(self.out, "return {e};");
                        }
                        (Some(rw), None) if ret_q && rw > quad::qmax() => {
                            let _ = writeln!(self.out, "return BitVec::all_x({rw});");
                        }
                        (Some(rw), Some(v)) if self.is_q(*v) => {
                            // a four-state value returned as a two-state result: the value plane
                            let (wv, _, _) = self.qinfo(*v)?;
                            if wv > 128 || rw > 128 {
                                return unsup(
                                    "wide four-state value returned as a two-state result",
                                );
                            }
                            let e = format!("{}.known_v()", self.vn(*v));
                            let _ = writeln!(self.out, "return {};", conv(&e, wv, rw));
                        }
                        (Some(rw), Some(v)) => {
                            let (wv, _) = self.vwd(*v)?;
                            let _ = writeln!(self.out, "return {};", conv(&self.vn(*v), wv, rw));
                        }
                        (Some(rw), None) if ret_q => {
                            let _ = writeln!(self.out, "return {}::all_x();", quad::qpath(rw));
                        }
                        (Some(rw), None) => {
                            xbirth(|| "function result never assigned".into());
                            if rw > 128 {
                                let _ = writeln!(self.out, "return {};", zero(rw));
                            } else {
                                let _ = writeln!(self.out, "return 0{};", ty(rw));
                            }
                        }
                        (None, _) => self.out.push_str("return;\n"),
                    }
                }
                (FMode::Proc, _) => self.out.push_str("break 'run;\n"),
                (FMode::Unit, _) => {
                    self.write_back();
                    self.out.push_str("return;\n");
                }
                (FMode::Value, Some(v)) => {
                    let _ = writeln!(self.out, "return {};", self.vn(*v));
                }
                (FMode::Value, None) => return unsup("initialiser without a value"),
            },
            // A wait reached after the entry means the unit's iteration is over.
            Terminator::Wait { .. } => match mode {
                FMode::Unit => {
                    self.write_back();
                    self.out.push_str("return;\n");
                }
                FMode::Value | FMode::Func => {
                    return unsup("event control in an initialiser or function");
                }
                FMode::Proc => unreachable!("handled below"),
            },
            // `$stop`/`$fatal` (and a `$stop` past the error limit) in a static unit: as the
            // `SysFn::Stop` arm, the kernel takes `got_error` as the stop after the evaluation;
            // nothing after it in the unit runs.
            Terminator::Finish(kind) if matches!(mode, FMode::Unit) && self.sys.is_some() => {
                let file = self.d.files.file_name(blk.term_loc).to_string();
                let line = blk.term_loc.line as i32;
                if matches!(kind, carc_ir::FinishKind::Stop(_)) {
                    let _ = writeln!(
                        self.out,
                        "c.print_warn_error(\"%Error\", FileLine::new({file:?}, {line}), \"Verilog $stop\"); c.print(b\"Aborting...\\n\"); c.got_error = true; c.got_finish = true;"
                    );
                } else {
                    let _ = writeln!(self.out, "c.finish(FileLine::new({file:?}, {line}));");
                }
                self.write_back();
                self.out.push_str("return;\n");
            }
            Terminator::Unreachable => self.out.push_str("unreachable!();\n"),
            other => return unsup(format!("terminator {other:?} in the static path")),
        }
        Ok(())
    }

    /// The whole function text for `name`; `ret` is the Rust return type of a value function.
    pub fn function(self, name: &str, mode: FMode, ret_w: Option<u32>) -> Res<(String, usize)> {
        let (t, n, _, _) = self.function_io(name, mode, ret_w)?;
        Ok((t, n))
    }

    /// The facts at the block being emitted for the read just recorded in `rd`.
    fn note_rd(&mut self) {
        let f = if self.in_blk {
            self.gfacts.get(&self.cur_blk).cloned().unwrap_or_default()
        } else {
            Vec::new()
        };
        self.rd_facts.push(f);
    }

    /// As [`Fast::function`], also returning the native variables read and written.
    #[allow(clippy::type_complexity)]
    pub fn function_io(
        self,
        name: &str,
        mode: FMode,
        ret_w: Option<u32>,
    ) -> Res<(
        String,
        usize,
        Vec<(String, usize, DefId)>,
        Vec<(String, usize, DefId, bool, bool)>,
    )> {
        let (t, n, rd, wr, _) = self.function_io_g(name, mode, ret_w)?;
        Ok((t, n, rd, wr))
    }

    /// As [`Fast::function_io`], also returning for every read the facts at its block.
    #[allow(clippy::type_complexity)]
    pub fn function_io_g(
        mut self,
        name: &str,
        mode: FMode,
        ret_w: Option<u32>,
    ) -> Res<(
        String,
        usize,
        Vec<(String, usize, DefId)>,
        Vec<(String, usize, DefId, bool, bool)>,
        Vec<Vec<crate::guard::Atom>>,
    )> {
        let body = self.body;
        let multi = self.multi;
        let mut structured = false;
        let mut ops = 0usize;
        // Entry: skip a pure leading wait (the single entry event control of a clocked unit).
        let entry = {
            let b = &body.blocks[body.entry];
            match (&b.term, b.ops.is_empty(), mode) {
                (Terminator::Wait { resume, .. }, true, FMode::Unit) => *resume,
                _ => body.entry,
            }
        };
        let mut text = String::new();
        let ret_q = self.fsig.as_ref().is_some_and(|f| f.ret_q);
        let rty = ret_w.map_or(String::new(), |w| {
            if ret_q && w > quad::qmax() {
                " -> BitVec".to_string()
            } else if ret_q {
                format!(" -> {}", quad::qty(w))
            } else {
                format!(" -> {}", tyd(w))
            }
        });
        let mut extra = String::new();
        if let Some(sig) = &self.fsig {
            for (l, dir, w) in &sig.params {
                let lt = body.locals[carc_ir::LocalId::new(*l)].ty;
                let pt = if self.qloc(lt) {
                    quad::qty(*w)
                } else if self.wqloc(lt) {
                    "BitVec".to_string()
                } else {
                    tyd(*w)
                };
                if *w == 0 {
                    let (ew, n, four) = local_array_elem(self.d, lt)?;
                    let sw = if four { qf_phys(ew) } else { ew };
                    let _ = write!(extra, ", a{l}: &[{}; {n}]", tyd(sw));
                } else if *dir == ArgDir::Input {
                    let _ = write!(extra, ", a{l}: {pt}");
                } else {
                    let _ = write!(extra, ", o{l}: &mut {pt}");
                }
            }
        }
        // a package function names no state: generic, so that every Definition can call it
        let (generic, state_ty) = match self.pkg {
            Some(_) => ("<S>".to_string(), "S".to_string()),
            None if self.pure_state => ("<S>".to_string(), "S".to_string()),
            None => (String::new(), format!("D{}", self.def.index())),
        };
        let _ = writeln!(
            text,
            "#[allow(unused_variables)]\n#[inline(never)]\npub fn {name}{generic}({}: &mut {state_ty}{}{extra}){rty} {{",
            self.st,
            if self.sys.is_some() && needs_ctx(self.d, self.def, self.pkg, body) {
                ", c: &mut Context"
            } else {
                ""
            }
        );
        if self.quad {
            text.push_str("use carcilator_rt::native::qp::{L, Qn};\n");
        }
        self.plan_alias();
        self.plan_wsel();
        self.plan_qsel();
        self.plan_qasel();
        if !self.multi {
            self.plan_sink(&body.blocks[entry].ops);
        } else {
            self.plan_inplace();
        }
        self.plan_dq(entry);
        self.fname = name.to_string();
        for (id, l) in body.locals.iter_enumerated() {
            if matches!(self.d.types.get(l.ty), Type::Unpacked { .. }) {
                if self.persist.contains(&id.index()) {
                    return unsup("a static function keeping a local array");
                }
                let (ew, n, four) = local_array_elem(self.d, l.ty)?;
                // (a four-state element is the two-plane field)
                let sw = if four { qf_phys(ew) } else { ew };
                let _ = writeln!(
                    text,
                    "let mut l{}: [{}; {n}] = [{}; {n}];",
                    id.index(),
                    tyd(sw),
                    zero(sw)
                );
                continue;
            }
            if self.wqloc(l.ty) {
                // a four-state local wider than the typed limit: a `BitVec`, X until assigned (LRM 6.8)
                if self.persist.contains(&id.index()) {
                    return unsup("a static function keeping a four-state local");
                }
                let w = self.d.types.bits_info(l.ty).map_or(1, |i| i.width);
                let _ = writeln!(
                    text,
                    "let mut l{}: BitVec = BitVec::all_x({w});",
                    id.index()
                );
                continue;
            }
            if self.qloc(l.ty) {
                // a four-state local of the four-state body: a `Q`, X until assigned (LRM 6.8)
                if self.persist.contains(&id.index()) {
                    return unsup("a static function keeping a four-state local");
                }
                let w = self.d.types.bits_info(l.ty).map_or(1, |i| i.width);
                let _ = writeln!(
                    text,
                    "let mut l{}: {} = {}::all_x();",
                    id.index(),
                    quad::qty(w),
                    quad::qpath(w)
                );
                continue;
            }
            let (w, _) = wl_of(self.d, l.ty)?;
            if self.persist.contains(&id.index()) {
                let _ = writeln!(
                    text,
                    "let mut l{}: {} = {}.sl{}_{};",
                    id.index(),
                    tyd(w),
                    self.st,
                    self.fid_of_name(),
                    id.index()
                );
                continue;
            }
            let _ = writeln!(text, "let mut l{}: {} = {};", id.index(), tyd(w), zero(w));
        }
        if let Some(sig) = &self.fsig {
            for (l, dir, _) in &sig.params {
                match dir {
                    ArgDir::Input => {
                        let arr = matches!(
                            self.d.types.get(body.locals[carc_ir::LocalId::new(*l)].ty),
                            Type::Unpacked { .. }
                        );
                        let _ = writeln!(text, "l{l} = {}a{l};", if arr { "*" } else { "" });
                    }
                    ArgDir::Inout => {
                        let _ = writeln!(text, "l{l} = *o{l};");
                    }
                    _ => {}
                }
            }
        }
        // (the private shadows of the in-place targets the unit reads: the live planes are copied in, `write_back` commits them)
        for (pre, v) in &self.qloc.clone() {
            if self.quad {
                let _ = writeln!(text, "{pre}.n{v} = {pre}.v{v};");
            } else if let Some(qw) = quad_w(self.d, self.def, carc_ir::VarId::new(*v)) {
                let _ = writeln!(
                    text,
                    "let mut lv{v}: {} = 0; let mut lw{v} = false;",
                    ty(qw)
                );
            }
        }
        for (pre, v, w) in &self.direct {
            if self.sunk.contains(&(pre.clone(), *v)) || self.inplace.contains(&(pre.clone(), *v)) {
                continue;
            }
            let _ = writeln!(
                text,
                "let mut {}: {} = {pre}.v{v};",
                dname(pre, *v),
                tyd(*w)
            );
        }
        if self.multi {
            self.seed_consts();
            self.skip_k = self.match_label_consts();
            for (id, vd) in body.values.iter_enumerated() {
                if matches!(vd.op, Op::Write { .. })
                    || self.skip_k.contains(&id)
                    || self.alias.contains_key(&id)
                    || self.known_wide_src(id).is_some()
                {
                    continue;
                }
                // System tasks have no value; string constants are used by name.
                let numeric_wide = is_wide_const(self.d, vd)
                    && self.d.types.bits_info(vd.ty).is_some_and(|i| {
                        (!i.four_state || self.quad || xfast()) && i.width <= max_wide()
                    });
                // a whole unpacked array value is the array itself (`emit_agg`): no local
                if matches!(self.d.types.get(vd.ty), Type::Unpacked { .. }) {
                    continue;
                }
                if (is_wide_const(self.d, vd) && !numeric_wide)
                    || (self.d.types.bits_info(vd.ty).is_none()
                        && (matches!(vd.op, Op::SysCall(..) | Op::Call { .. })
                            || (matches!(vd.op, Op::DpiCall { .. })
                                && matches!(self.d.types.get(vd.ty), Type::Void)
                                && std::env::var_os("CARC_NO_VOID_DPI").is_none())
                            || matches!(vd.op, Op::Const(Const::Str(_)))))
                {
                    continue;
                }
                if self.is_q(id) {
                    let (w, _, _) = self.qinfo(id)?;
                    let _ = writeln!(
                        text,
                        "let mut v{}: {} = {}::zero();",
                        id.index(),
                        quad::qty(w),
                        quad::qpath(w)
                    );
                    continue;
                }
                if self.is_wq(id) {
                    let _ = writeln!(
                        text,
                        "let mut v{}: BitVec = BitVec::placeholder();",
                        id.index()
                    );
                    continue;
                }
                // Four-state typed values are declared by width; using one is judged at the use.
                let (w, _) = match self.d.types.bits_info(vd.ty) {
                    Some(i) if i.four_state && (1..=128).contains(&i.width) => (i.width, i.signed),
                    Some(i)
                        if (!i.four_state || xfast()) && (129..=max_wide()).contains(&i.width) =>
                    {
                        (i.width, i.signed)
                    }
                    _ => w_of(self.d, vd.ty)?,
                };
                let _ = writeln!(text, "let mut v{}: {} = {};", id.index(), tyd(w), zero(w));
            }
            // A split unit emits the part that runs before a suspension; the rest belongs to the
            // continuation (its writes are not the unit's).
            let reach = self.split.is_some().then(|| self.prefix_blocks(entry));
            // A unit whose blocks form a reducible graph is emitted as labelled blocks (a forward
            // jump is a `break`) and `loop`s (a backward jump is a `continue`), not as a
            // `loop { match blk }` dispatch (`layout.rs`). `CARC_OLD_CFG=1` (generation time)
            // keeps the dispatch for an A/B run.
            let order = if mode != FMode::Proc && std::env::var_os("CARC_OLD_CFG").is_none() {
                self.block_layout(entry, reach.as_ref())
            } else {
                None
            };
            let structured_layout = order.is_some();
            if let Some(l) = order {
                self.scans = self.find_scans(&l);
                self.lbl = Some(l);
            } else {
                let _ = writeln!(
                    text,
                    "let mut blk: usize = {};\n'run: loop {{ match blk {{",
                    entry.index()
                );
            }
            let mut texts: HashMap<usize, String> = HashMap::new();
            if mode == FMode::Unit
                && self.proc.is_none()
                && self.split.is_none()
                && self.selfwd.is_empty()
                && crate::guard::guard_wake()
            {
                let nofwd = HashMap::new();
                let fwd = if self.fwd.is_empty() {
                    &nofwd
                } else {
                    &self.fwd
                };
                self.gfacts = crate::guard::block_facts(self.d, self.def, body, entry, fwd);
            }
            self.in_blk = true;
            for (bid, blk) in body.blocks.iter_enumerated() {
                if reach.as_ref().is_some_and(|r| !r.contains(&bid)) {
                    continue;
                }
                if let Some(l) = &self.lbl {
                    match l.pos.get(&bid.index()) {
                        Some(q) => self.cur_pos = *q,
                        None => continue,
                    }
                }
                let start = self.out.len();
                self.cur_blk = bid.index();
                if !structured_layout {
                    let _ = writeln!(self.out, "{} => {{", bid.index());
                }
                for v in &blk.ops {
                    if self.skip_k.contains(v) {
                        continue;
                    }
                    self.emit_op(*v, &body.values[*v])?;
                    ops += 1;
                }
                for p in self.scans.clone().iter().filter(|p| p.pre == bid.index()) {
                    // the loop starts at the one iteration that can match (`scan.rs`)
                    let x = self.read_place(&p.x_place, p.xw)?;
                    let _ = writeln!(
                        self.out,
                        "{{ let xs = ({x}) as u128; l{} = if xs >= {}u128 && xs < {}u128 {{ xs as {} }} else {{ {} }}; }}",
                        p.local, p.a, p.n, p.lty, p.n
                    );
                }
                self.emit_term(blk, mode)?;
                if !structured_layout {
                    self.out.push_str("}\n");
                } else {
                    texts.insert(bid.index(), self.out.split_off(start));
                }
            }
            match &self.lbl {
                None => self.out.push_str("_ => unreachable!(),\n} }\n"),
                Some(l) => {
                    // block `q` of the order sits after the end of label `'l{q}`; every forward
                    // jump is a `break` of such a label, every backward one a `continue` of the
                    // loop of its header
                    let n = l.order.len();
                    let open = |out: &mut String, scope: Option<usize>| {
                        let mut qs: Vec<usize> = l
                            .labels
                            .iter()
                            .filter(|(_, sc)| *sc == scope)
                            .map(|(q, _)| *q)
                            .collect();
                        qs.sort_unstable_by(|a, b| b.cmp(a));
                        for q in qs {
                            let _ = writeln!(out, "'l{q}: {{");
                        }
                    };
                    open(&mut self.out, None);
                    for (q, b) in l.order.iter().enumerate() {
                        // loops that end before `q` close first, then the label of `q`, then a
                        // loop that starts at `q` opens (with the labels of its body)
                        let mut ends: Vec<&(usize, usize)> =
                            l.loops.iter().filter(|x| x.1 + 1 == q).collect();
                        ends.sort_by_key(|x| x.1 - x.0);
                        for _ in ends {
                            self.out.push_str("}\n");
                        }
                        if l.labels.iter().any(|(t, _)| *t == q) {
                            self.out.push_str("}\n");
                        }
                        if l.loops.iter().any(|x| x.0 == q) {
                            let _ = writeln!(self.out, "'L{q}: loop {{");
                            open(&mut self.out, Some(q));
                        }
                        self.out.push_str(&texts[b]);
                    }
                    for _ in l.loops.iter().filter(|x| x.1 + 1 == n) {
                        self.out.push_str("}\n");
                    }
                    structured = true;
                }
            }
        } else {
            let blk = &body.blocks[entry];
            for (j, v) in blk.ops.iter().enumerate() {
                self.emit_op(*v, &body.values[*v])?;
                ops += 1;
                if let Some(ts) = self.sink_at.get(&j) {
                    for (pre, x) in ts {
                        let _ = writeln!(self.out, "{pre}.v{x} = {};", dname(pre, *x));
                    }
                }
            }
            self.emit_term(blk, mode)?;
        }
        text.push_str(&self.out);
        if text.contains(WIDE_MISUSE) {
            // the first statement that reached it, for `CARC_NATIVE_LOG`
            let at = text
                .lines()
                .find(|l| l.contains(WIDE_MISUSE))
                .map_or(String::new(), |l| {
                    l.trim().chars().take(240).collect::<String>()
                });
            return unsup(format!("wide value reached an integer-only path: {at}"));
        }
        text.push_str("}\n\n");
        if xfast() && !self.xk_pending.is_empty() {
            xbirth(|| "an operation on a constant with X or Z bits was not emitted".into());
        }
        // Small units are inlined into their callers (the per-call overhead dominates them);
        // large ones stay separate functions so no single function grows past a few thousand ops.
        let inline_ops = std::env::var("CARC_INLINE_OPS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(INLINE_OPS);
        if ops <= inline_ops && (!multi || structured) {
            text = text.replacen("#[inline(never)]", "#[inline]", 1);
        }
        Ok((text, ops, self.rd, self.wr, self.rd_facts))
    }

    /// The layout of the blocks of a unit (`layout.rs`; `None` when the graph is irreducible).
    /// Only the jumps of `Jump`/`Branch`/`Switch` count: any other terminator of a unit ends it.
    fn block_layout(
        &self,
        entry: BlockId,
        reach: Option<&std::collections::HashSet<BlockId>>,
    ) -> Option<layout::Layout> {
        let succ = |b: usize| -> Vec<usize> {
            match &self.body.blocks[BlockId::new(b)].term {
                t @ (Terminator::Jump(_)
                | Terminator::Branch { .. }
                | Terminator::Switch { .. }) => t
                    .successors()
                    .into_iter()
                    .filter(|x| reach.is_none_or(|r| r.contains(x)))
                    .map(|x| x.index())
                    .collect(),
                _ => Vec::new(),
            }
        };
        layout::structured(entry.index(), &succ)
    }

    /// The blocks reachable from `entry` without passing a `#` or `@`.
    fn prefix_blocks(&self, entry: BlockId) -> std::collections::HashSet<BlockId> {
        let mut seen = std::collections::HashSet::new();
        let mut work = vec![entry];
        while let Some(b) = work.pop() {
            if !seen.insert(b) {
                continue;
            }
            match &self.body.blocks[b].term {
                Terminator::Delay { .. } | Terminator::Wait { .. } => {}
                t => work.extend(t.successors()),
            }
        }
        seen
    }

    /// The blocks the continuation runs: everything reachable from the resume block of a
    /// suspension that the prefix can reach.
    pub fn continuation_blocks(&self) -> std::collections::HashSet<BlockId> {
        let pre = self.prefix_blocks(self.body.entry);
        let mut seen = std::collections::HashSet::new();
        let mut work: Vec<BlockId> = Vec::new();
        for b in &pre {
            if let Terminator::Delay { resume, .. } | Terminator::Wait { resume, .. } =
                &self.body.blocks[*b].term
            {
                work.push(*resume);
            }
        }
        while let Some(b) = work.pop() {
            if seen.insert(b) {
                work.extend(self.body.blocks[b].term.successors());
            }
        }
        seen
    }

    /// For each suspension of the prefix: its `sp` code (resume block + 1) and the statements
    /// that start the continuation (run by the dispatch right after the unit, with `s` and the
    /// kernel `k` in scope).
    pub fn split_epilogue(&mut self, n: usize) -> Res<Vec<(usize, String)>> {
        self.seed_consts();
        let pre = self.prefix_blocks(self.body.entry);
        let mut out = Vec::new();
        let mut ids: Vec<BlockId> = pre.into_iter().collect();
        ids.sort_by_key(|b| b.index());
        for b in ids {
            match self.body.blocks[b].term.clone() {
                Terminator::Delay { resume, .. } => out.push((
                    resume.index() + 1,
                    format!("k.delay_cont(s.sptid{n}, s.spt{n}, {});", resume.index()),
                )),
                Terminator::Wait { event, resume } => {
                    let terms = self.proc_terms(&event)?;
                    out.push((
                        resume.index() + 1,
                        format!(
                            "{{ {terms} k.subscribe_cont(s.sptid{n}, terms, {}); }}",
                            resume.index()
                        ),
                    ));
                }
                _ => {}
            }
        }
        Ok(out)
    }

    /// `let mut terms` for an event expression over top-level native variables.
    fn proc_terms(&mut self, ev: &carc_ir::EventExpr) -> Res<String> {
        use carc_ir::Edge;
        let mut s = String::from("let mut terms = Terms::new();\n");
        for t in &ev.terms {
            if t.iff.is_some() {
                return unsup("event control with an iff guard");
            }
            let edge = match t.edge {
                Edge::Change => "KEdge::Change",
                Edge::Pos => "KEdge::Pos",
                Edge::Neg => "KEdge::Neg",
                Edge::Event => return unsup("named event control"),
            };
            let l = self.resolve(&t.place)?;
            // a two-plane variable (four-state): the term watches its four-state value (`term_cell`)
            if let Root::QF(pre, v, _) = &l.root {
                if *pre != self.st {
                    return unsup("event control on a child-instance variable");
                }
                let place = self.root_expr(&l.root, false);
                let cell = qf_bv(l.root_w, &place);
                match l.off {
                    Off::Const(0) if l.w == l.root_w => {
                        if tbq_on() && l.root_w <= MAX_QUAD {
                            let _ = writeln!(
                                s,
                                "terms.push(term_q({v}, {edge}, {}, {place} as u128));",
                                l.root_w
                            );
                        } else {
                            let _ = writeln!(s, "terms.push(term_cell({v}, {edge}, &{cell}));");
                        }
                    }
                    Off::Const(o) => {
                        let _ = writeln!(
                            s,
                            "terms.push(term_bits({v}, {edge}, &{cell}, {o}, {}));",
                            l.w
                        );
                    }
                    _ => return unsup("event control on a dynamic bit select"),
                }
                continue;
            }
            let Root::Field(pre, v, _) = &l.root else {
                return unsup("event control on a non-variable");
            };
            if *pre != self.st {
                return unsup("event control on a child-instance variable");
            }
            let cell = format!(
                "bv({}, {} as u128)",
                l.root_w,
                self.root_expr(&l.root, false)
            );
            match l.off {
                Off::Const(0) if l.w == l.root_w => {
                    let _ = writeln!(
                        s,
                        "terms.push(term_u({v}, {edge}, {} as u128));",
                        self.root_expr(&l.root, false)
                    );
                }
                Off::Const(o) => {
                    let _ = writeln!(
                        s,
                        "terms.push(term_bits({v}, {edge}, &{cell}, {o}, {}));",
                        l.w
                    );
                }
                _ => return unsup("event control on a dynamic bit select"),
            }
        }
        Ok(s)
    }

    /// `always #d c = ~c;`-shaped process (a delay of constants, then straight-line operations
    /// and a return): the text of `tkp<pid>() -> u64` (the period in ticks) and
    /// `tk<pid>(w, k)` (the toggle, stores as the thread's), for `Kernel::new_tick`. `None` when
    /// the body is not of that shape.
    pub fn clock_gen(mut self, cfg: ProcCfg) -> Res<Option<String>> {
        let body = self.body;
        let pid = cfg.pid;
        if body.blocks.len() != 2 || !body.locals.is_empty() {
            return Ok(None);
        }
        let b0 = &body.blocks[body.entry];
        let Terminator::Delay { amount, resume } = b0.term else {
            return Ok(None);
        };
        let b1 = &body.blocks[resume];
        if !matches!(b1.term, Terminator::Return(None))
            || b0
                .ops
                .iter()
                .any(|v| !matches!(body.values[*v].op, Op::Const(_)))
            || !b0.ops.contains(&amount)
        {
            return Ok(None);
        }
        let mut writes = 0;
        for v in &b1.ops {
            match &body.values[*v].op {
                // `always #d c <= ~c;` (Servant's testbench) queues the toggle for the NBA region at
                // the tick, where the thread would; `CARC_NO_NBA_TICK=1` keeps it a thread
                Op::Write {
                    kind: WriteKind::Blocking,
                    ..
                } => writes += 1,
                Op::Write {
                    kind: WriteKind::NonBlocking { delay: None },
                    ..
                } if std::env::var_os("CARC_NO_NBA_TICK").is_none() => writes += 1,
                Op::Read(_) | Op::Const(_) | Op::Un(..) | Op::Bin(..) => {}
                _ => return Ok(None),
            }
        }
        if writes != 1 {
            return Ok(None);
        }
        let tf = cfg.tf;
        // a real delay (`#16.5`): the interpreter's `(r * ticks per unit).round()`, once
        let real = match &body.values[amount].op {
            Op::Const(Const::Real(r)) if b0.ops.len() == 1 => Some(*r),
            _ => None,
        };
        if real.is_none() {
            let (aw, _) = self.vw(amount)?;
            if aw > 64 {
                return Ok(None);
            }
        }
        self.multi = true;
        self.tick_gen = true;
        self.proc = Some(cfg);
        let mut decl = String::new();
        let b0_ops: &[ValueId] = if real.is_some() { &[] } else { &b0.ops };
        for v in b0_ops.iter().chain(&b1.ops) {
            let vd = &body.values[*v];
            if matches!(vd.op, Op::Write { .. }) {
                continue;
            }
            if self.is_q(*v) {
                // a four-state clock (`logic clk; always #5 clk = ~clk;`): a typed value, not an integer
                let (w, _, _) = self.qinfo(*v)?;
                let _ = writeln!(
                    decl,
                    "let mut v{}: {} = {}::zero();",
                    v.index(),
                    quad::qty(w),
                    quad::qpath(w)
                );
                continue;
            }
            let (w, _) = w_of(self.d, vd.ty)?;
            let _ = writeln!(decl, "let mut v{}: {} = 0;", v.index(), ty(w));
        }
        let mut head = String::new();
        for v in b0_ops {
            self.emit_op(*v, &body.values[*v])?;
        }
        head.push_str(&std::mem::take(&mut self.out));
        for v in &b1.ops {
            self.emit_op(*v, &body.values[*v])?;
        }
        let mut toggle = std::mem::take(&mut self.out);
        // the toggle's one write (checked above) applies in place when the kernel would apply it at once (`Kernel::nba_t_tick`)
        if toggle.matches("k.nba_t(").count() == 1
            && std::env::var_os("CARC_NO_TICK_INPLACE").is_none()
        {
            toggle = toggle.replace("k.nba_t(", "k.nba_t_tick(w, ");
        }
        if let Some(r) = real {
            return Ok(Some(format!(
                "fn tkp{pid}() -> u64 {{\n(f64::from_bits({:#x}u64) * {tf}u64 as f64).round().max(0.0) as u64\n}}\n\nfn tk{pid}(w: &mut World, k: &mut Kernel<World>) {{\n{decl}{toggle}}}\n\n",
                r.to_bits()
            )));
        }
        if self.is_q(amount) {
            return Ok(None);
        }
        let n = self.vn(amount);
        Ok(Some(format!(
            "fn tkp{pid}() -> u64 {{\n{decl}{head}({n} as u64).saturating_mul({tf}u64)\n}}\n\nfn tk{pid}(w: &mut World, k: &mut Kernel<World>) {{\n{decl}{head}{toggle}}}\n\n"
        )))
    }

    /// A dynamic process: `(frame struct and impl, function text, ops)`.
    pub fn proc_function(mut self, mut cfg: ProcCfg) -> Res<(String, String, usize)> {
        (cfg.tf, cfg.unit) = self.body_unit(cfg.tf, cfg.unit);
        let body = self.body;
        let pid = cfg.pid;
        self.multi = true;
        // Values used outside their defining block, and all locals, live in the frame.
        // A split process runs only the blocks after a suspension of its static prefix.
        let live: Option<std::collections::HashSet<BlockId>> =
            cfg.split.then(|| self.continuation_blocks());
        let is_live = |b: BlockId| live.as_ref().is_none_or(|l| l.contains(&b));
        let mut def_blk: HashMap<ValueId, BlockId> = HashMap::new();
        for (bid, b) in body.blocks.iter_enumerated() {
            for v in &b.ops {
                def_blk.insert(*v, bid);
            }
        }
        let mut spilled: BTreeSet<usize> = BTreeSet::new();
        for (bid, b) in body.blocks.iter_enumerated() {
            if !is_live(bid) {
                continue;
            }
            let mut visit = |u: ValueId| {
                if def_blk.get(&u).is_some_and(|d| *d != bid) {
                    spilled.insert(u.index());
                }
            };
            for v in &b.ops {
                body.values[*v].op.operands(&mut visit);
            }
            b.term.operands(&mut visit);
        }
        // (name, Rust type, initial value)
        let mut fields: Vec<(String, String, String)> = Vec::new();
        for (id, l) in body.locals.iter_enumerated() {
            let (w, _) = w_of(self.d, l.ty)?;
            fields.push((
                format!("l{}", id.index()),
                ty(w).to_string(),
                "0".to_string(),
            ));
        }
        for i in &spilled {
            let id = ValueId::new(*i);
            let vd = &body.values[id];
            if self.is_q(id) {
                let (w, _, _) = self.qinfo(id)?;
                fields.push((
                    format!("v{i}"),
                    format!("carcilator_rt::native::qp::{}", quad::qty(w)),
                    format!("carcilator_rt::native::qp::{}::zero()", quad::qpath(w)),
                ));
                continue;
            }
            let (w, _) = w_of(self.d, vd.ty)?;
            fields.push((format!("v{i}"), ty(w).to_string(), "0".to_string()));
        }
        self.spill = fields
            .iter()
            .map(|(n, _, _)| format!("w.f{pid}.{n} = {n}; "))
            .collect();
        // A split process starts where the kernel resumes it. What the static part had in scope
        // is re-created: only constants are, two-plane ones too (`emit_op` assigns the spilled `Qn`; anything else live
        // across the suspension keeps the unit event-driven).
        let mut cont_pre = String::new();
        if cfg.split {
            if !body.locals.is_empty() {
                return unsup("split unit with locals");
            }
            for i in &spilled {
                let id = ValueId::new(*i);
                let vd = &body.values[id];
                if !matches!(vd.op, Op::Const(_)) {
                    return unsup("split unit with a value live across a suspension");
                }
                let saved = std::mem::take(&mut self.out);
                let r = self.emit_op(id, vd);
                cont_pre.push_str(&std::mem::replace(&mut self.out, saved));
                r?;
            }
        }
        self.proc = Some(cfg.clone());
        let mut text = format!(
            "fn p{pid}(w: &mut World, k: &mut Kernel<World>, tc: Tc) {{\nlet mut blk: usize = w.f{pid}.blk;\n"
        );
        if self.quad {
            text.push_str("use carcilator_rt::native::qp::{L, Qn};\n");
        }
        for (n, _, _) in &fields {
            let _ = writeln!(text, "let mut {n} = w.f{pid}.{n};");
        }
        for (id, vd) in body.values.iter_enumerated() {
            if matches!(vd.op, Op::Write { .. })
                || spilled.contains(&id.index())
                || def_blk.get(&id).is_some_and(|b| !is_live(*b))
            {
                continue;
            }
            if self.is_q(id) {
                let (w, _, _) = self.qinfo(id)?;
                let _ = writeln!(
                    text,
                    "let mut v{}: {} = {}::zero();",
                    id.index(),
                    quad::qty(w),
                    quad::qpath(w)
                );
                continue;
            }
            let Ok((w, _)) = w_of(self.d, vd.ty) else {
                // Void-typed (system tasks): no storage.
                if is_wide_const(self.d, vd)
                    || (self.d.types.bits_info(vd.ty).is_none()
                        && (matches!(vd.op, Op::SysCall(..))
                            || matches!(vd.op, Op::Const(Const::Str(_)))))
                {
                    continue;
                }
                return unsup(format!(
                    "non-native value in a dynamic process: {:?}",
                    vd.op
                ));
            };
            let _ = writeln!(text, "let mut v{}: {} = 0;", id.index(), ty(w));
        }
        if !cont_pre.is_empty() || self.proc.as_ref().is_some_and(|c| c.split) {
            let _ = writeln!(
                text,
                "{{ let c = k.take_cont(tc.tid); if c != u32::MAX {{ blk = c as usize;\n{cont_pre}}} }}"
            );
        }
        text.push_str("'run: loop { match blk {\n");
        let mut ops = 0usize;
        for (bid, blk) in body.blocks.iter_enumerated() {
            if !is_live(bid) {
                continue;
            }
            let _ = writeln!(self.out, "{} => {{", bid.index());
            for v in &blk.ops {
                self.emit_op(*v, &body.values[*v])?;
                ops += 1;
            }
            self.emit_term(blk, FMode::Proc)?;
            self.out.push_str("}\n");
        }
        self.out.push_str("_ => unreachable!(),\n} }\n");
        text.push_str(&self.out);
        let cfg = self.proc.take().unwrap_or_else(|| unreachable!());
        let _ = writeln!(text, "w.f{pid} = F{pid}::new();\n{}\n}}\n", cfg.completion);
        let mut fr = format!("pub struct F{pid} {{\n    pub blk: usize,\n");
        let mut fi = format!(
            "impl F{pid} {{\n    pub fn new() -> Self {{\n        F{pid} {{\n            blk: {},\n",
            body.entry.index()
        );
        for (n, t, init) in &fields {
            let _ = writeln!(fr, "    pub {n}: {t},");
            let _ = writeln!(fi, "            {n}: {init},");
        }
        fr.push_str("}\n");
        fi.push_str("        }\n    }\n}\n");
        Ok((format!("{fr}{fi}"), text, ops))
    }

    /// Expression reading a trigger place (width of the place's selection) and that width.
    /// Record the two-state constants of the body (for the index operands of a place that is
    /// resolved without emitting the body).
    pub fn seed_consts(&mut self) {
        for (id, vd) in self.body.values.iter_enumerated() {
            let Some(i) = self.d.types.bits_info(vd.ty) else {
                continue;
            };
            if i.four_state || !(1..=128).contains(&i.width) {
                continue;
            }
            let c = match &vd.op {
                Op::Const(Const::Bits(b)) if b.unknown.iter().all(|u| *u == 0) => {
                    Some(const_u128(&b.value))
                }
                Op::Bin(op, a, b) => match (self.consts.get(a), self.consts.get(b)) {
                    (Some((x, _)), Some((y, _))) => match op {
                        carc_ir::BinOp::Add => Some(x.wrapping_add(*y)),
                        carc_ir::BinOp::Sub => Some(x.wrapping_sub(*y)),
                        carc_ir::BinOp::Mul => Some(x.wrapping_mul(*y)),
                        _ => None,
                    },
                    _ => None,
                },
                Op::ZExt(a) | Op::Trunc(a) | Op::Cast(a) => self.consts.get(a).map(|c| c.0),
                Op::SExt(a) => self.consts.get(a).map(|(c, w)| {
                    let s = 128 - w;
                    (((*c << s) as i128) >> s) as u128
                }),
                _ => None,
            };
            if let Some(c) = c {
                self.consts.insert(id, (mask_u128(c, i.width), i.width));
            }
        }
    }

    pub fn trigger_read(&mut self, p: &Place) -> Res<(String, u32)> {
        let l = self.resolve(p)?;
        // A whole two-plane variable is sampled as its packed field (a change of either plane is
        // a change); parts of it and edges are the caller's to refuse.
        if let Root::QF(pre, v, _) = &l.root {
            if !(matches!(l.off, Off::Const(0)) && l.w == l.root_w) {
                // a constant part (`always @*` over `v[7:4]`): the sample holds both planes of the
                // bits, value below unknown, so a change of either is a change
                if let Off::Const(c) = l.off
                    && c >= 0
                    && (c as u64) + u64::from(l.w) <= u64::from(l.root_w)
                {
                    let (qw, w) = (l.root_w, l.w);
                    if w > MAX_QUAD {
                        // a wide constant part (`always @(a[287:0])` over a 289-bit variable): the sample is the `[u64; N]`
                        // of the value plane of the bits (low) and their unknown plane (above), `2w` bits
                        let (k, kk, k2) = (kw(qw), kw(w), kw(2 * w));
                        return Ok((
                            format!(
                                "{{ let mut sm = [0u64; {k2}]; w_ins(&mut sm, {}, 0, {w}, &w_sel::<{kk}>(&{pre}.v{v}[..{k}], {qw}, {c}, {w})); w_ins(&mut sm, {}, {w}, {w}, &w_sel::<{kk}>(&{pre}.v{v}[{k}..], {qw}, {c}, {w})); sm }}",
                                2 * w,
                                2 * w
                            ),
                            2 * w,
                        ));
                    }
                    let (vp, up) = if qw <= MAX_QUAD {
                        let m = format!("{:#x}u128", mask_u128(!0, w));
                        (
                            format!("((({pre}.v{v} as u128) >> {c}) & {m})"),
                            format!("((({pre}.v{v} as u128) >> {}) & {m})", i64::from(qw) + c),
                        )
                    } else {
                        let k = kw(qw);
                        (
                            format!("w_get(&{pre}.v{v}[..{k}], {qw}, {c}, {w})"),
                            format!("w_get(&{pre}.v{v}[{k}..], {qw}, {c}, {w})"),
                        )
                    };
                    return Ok((
                        format!("((({vp}) | (({up}) << {w})) as {})", ty(2 * w)),
                        2 * w,
                    ));
                }
                return unsup("trigger on a part of a four-state variable");
            }
            return Ok((format!("{pre}.v{v}"), qf_phys(l.root_w)));
        }
        // An element of a four-state array held as two planes is stored packed (value below, unknown above, `qf_phys`
        // bits): a change of either plane is a change of the element (LRM 9.4.2), so the sample is the packed element
        // and has the physical width, not the logical one. A part of an element is not sampled.
        if let Root::Arr(_, v, owner, _) = &l.root
            && !self.whole_array(&l)
            && let Some(qw) = quad_arr(self.d, *owner, VarId::new(*v))
        {
            if matches!(l.off, Off::Const(0)) && l.w == l.root_w {
                return Ok((self.root_expr(&l.root, false), qf_phys(qw)));
            }
            return unsup("trigger on a part of a four-state array element");
        }
        let base = match &l.root {
            Root::Const(_) => return unsup("trigger on a parameter"),
            Root::Arr(pre, v, owner, Off::Const(0)) if self.whole_array(&l) => {
                // the whole variable (`always @*` over an unpacked array): a copy of the elements,
                // compared with the previous copy by level terms and change triggers
                let Some(a) = nat_array(self.d, *owner, VarId::new(*v)) else {
                    return unsup("trigger on an unpacked array");
                };
                return Ok((format!("{pre}.v{v}.clone()"), a.ew | TRIG_ARR));
            }
            Root::Arr(_, v, _, _) if self.whole_array(&l) => {
                return unsup(format!(
                    "trigger on a sub-array of an unpacked array (`{}`)",
                    self.d.defs[self.def].vars[VarId::new(*v)].name.as_str()
                ));
            }
            r => self.root_expr(r, false),
        };
        // an element of a two-plane array (`v[i]` of a four-state unpacked array of at most `MAX_QUAD`
        // bits): the element is stored packed (value plane low, unknown plane above), so the sample is
        // the packed element, `qf_phys` bits wide, as for a whole `QF` variable
        if let Root::Arr(_, v, owner, _) = &l.root
            && !self.whole_array(&l)
            && l.root_w <= MAX_QUAD
            && nat_array(self.d, *owner, VarId::new(*v)).is_some()
            && let Some(vi) = quad_elem_four_state(self.d, *owner, VarId::new(*v))
            && vi
        {
            if matches!(l.off, Off::Const(0)) && l.w == l.root_w {
                return Ok((base, qf_phys(l.root_w)));
            }
            return unsup("trigger on a part of an element of a four-state array");
        }
        if l.root_w > 128 {
            // a wide vector or a bit or part of one (`always @(posedge bus[3])`, `@(wide_bus)`):
            // selected from the words; a wide sample is a `[u64; N]` (edges look at its bit 0)
            return Ok((self::wide::sel_expr_w(&base, l.root_w, &l.off, l.w), l.w));
        }
        Ok((self.sel_expr(&base, l.root_w, &l.off, l.w), l.w))
    }
}

/// Storage position of the index `idx` in the unpacked dimension `r` (position 0 is the `left`
/// element); statically or dynamically out of range gives `Never` or `None`.
/// Rust expression (of the type for `w`) of the two-state binary operation `op` on the canonical
/// operands `xa` (width `wa`, signedness `sa`) and `xb`, fitted to the result width `w`. Shared
/// by the static emitter and the thread emitter (`body.rs`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn bin_expr(
    op: carc_ir::BinOp,
    xa: &str,
    wa: u32,
    sa: bool,
    xb: &str,
    wb: u32,
    sb: bool,
    w: u32,
) -> Res<String> {
    use carc_ir::BinOp as B;
    let (xa, xb) = (xa.to_string(), xb.to_string());
    let both = sa && sb;
    let shift = matches!(op, B::Shl | B::Shr | B::AShr);
    let logical = matches!(op, B::LogAnd | B::LogOr | B::LogImpl | B::LogEquiv);
    if matches!(op, B::Pow) {
        let e = format!(
            "powu({xa} as u128, {wa}, {xb} as u128, {wb}, {sa}, {sb}) as {}",
            ty(wa)
        );
        return Ok(conv(&format!("({e})"), wa, w));
    }
    if shift {
        let amount_ok = format!("{xb} < {}", lit(u128::from(wa), wb));
        let (e, ew) = match op {
            B::Shl => (
                format!(
                    "(if {amount_ok} {{ {} }} else {{ 0 }})",
                    masked(&format!("({xa} << ({xb} as u32))"), wa)
                ),
                wa,
            ),
            B::Shr => (
                format!("(if {amount_ok} {{ {xa} >> ({xb} as u32) }} else {{ 0 }})"),
                wa,
            ),
            _ => {
                if sa {
                    let dom = if wa <= 64 { 64 } else { 128 };
                    let s = sx(&xa, wa, wa);
                    let amt = format!(
                        "(if {xb} < {} {{ {xb} as u32 }} else {{ {} }})",
                        lit(u128::from(wa - 1), wb),
                        wa - 1
                    );
                    let _ = dom;
                    (masked(&format!("(({s} >> {amt}) as {})", ty(wa)), wa), wa)
                } else {
                    (
                        format!("(if {amount_ok} {{ {xa} >> ({xb} as u32) }} else {{ 0 }})"),
                        wa,
                    )
                }
            }
        };
        return Ok(conv(&e, ew, w));
    }
    if logical && wa == 1 && wb == 1 && std::env::var_os("CARC_OLD_BOOL").is_none() {
        // canonical one-bit operands are 0 or 1: the logical operators are bitwise (one
        // instruction instead of two compares, two flag reads and a combine)
        let e = match op {
            B::LogAnd => format!("({xa} & {xb})"),
            B::LogOr => format!("({xa} | {xb})"),
            B::LogImpl => format!("(({xa} ^ 1) | {xb})"),
            _ => format!("(({xa} ^ {xb}) ^ 1)"),
        };
        return Ok(conv(&e, 1, w));
    }
    if logical {
        let (ta, tb) = (format!("({xa} != 0)"), format!("({xb} != 0)"));
        let e = match op {
            B::LogAnd => format!("({ta} && {tb})"),
            B::LogOr => format!("({ta} || {tb})"),
            B::LogImpl => format!("(!{ta} || {tb})"),
            _ => format!("({ta} == {tb})"),
        };
        return Ok(conv(&format!("({e} as u8)"), 1, w));
    }
    // Extend both operands to m.
    let m = wa.max(wb);
    let ext = |x: &str, wx: u32, sgn: bool| -> String {
        if wx == m {
            x.to_string()
        } else if sgn && both {
            masked(&format!("({} as {})", sx(x, wx, m), ty(m)), m)
        } else {
            conv(x, wx, m)
        }
    };
    let (ea, eb) = (ext(&xa, wa, sa), ext(&xb, wb, sb));
    let sgn = |x: &str, wx: u32| sx(&ext(x, wx, true), m, m);
    let (e, ew) = match op {
        B::Add => (masked(&format!("{ea}.wrapping_add({eb})"), m), m),
        B::Sub => (masked(&format!("{ea}.wrapping_sub({eb})"), m), m),
        B::Mul => (masked(&format!("{ea}.wrapping_mul({eb})"), m), m),
        B::Div | B::Mod => {
            let (uop, sop) = if matches!(op, B::Div) {
                ("/", "wrapping_div")
            } else {
                ("%", "wrapping_rem")
            };
            if both {
                (
                    masked(
                        &format!(
                            "(if {eb} == 0 {{ 0 }} else {{ ({}.{sop}({}) as {}) }})",
                            sgn(&xa, wa),
                            sgn(&xb, wb),
                            ty(m)
                        ),
                        m,
                    ),
                    m,
                )
            } else {
                (
                    format!("(if {eb} == 0 {{ 0 }} else {{ {ea} {uop} {eb} }})"),
                    m,
                )
            }
        }
        B::And => (format!("({ea} & {eb})"), m),
        B::Or => (format!("({ea} | {eb})"), m),
        B::Xor => (format!("({ea} ^ {eb})"), m),
        B::Xnor => (masked(&format!("!({ea} ^ {eb})"), m), m),
        B::Eq | B::CaseEq | B::WildEq => (format!("(({ea} == {eb}) as u8)"), 1),
        B::Ne | B::CaseNe | B::WildNe => (format!("(({ea} != {eb}) as u8)"), 1),
        B::Lt | B::Le | B::Gt | B::Ge => {
            let c = match op {
                B::Lt => "<",
                B::Le => "<=",
                B::Gt => ">",
                _ => ">=",
            };
            if both {
                (
                    format!("(({} {c} {}) as u8)", sgn(&xa, wa), sgn(&xb, wb)),
                    1,
                )
            } else {
                (format!("(({ea} {c} {eb}) as u8)"), 1)
            }
        }
        _ => return unsup(format!("binary op {op:?} in the static path")),
    };
    Ok(conv(&e, ew, w))
}

/// Rust expression (of the type for `w`) of the two-state unary operation `op` on the canonical
/// operand `x` of width `wa`.
pub(crate) fn un_expr(op: carc_ir::UnOp, x: &str, wa: u32, w: u32) -> String {
    use carc_ir::UnOp as U;
    let full = mask_u128(!0, wa);
    let (e, ew) = match op {
        U::Neg => (masked(&format!("{x}.wrapping_neg()"), wa), wa),
        U::Not => (masked(&format!("!{x}"), wa), wa),
        U::RedAnd => (format!("(({x} == {}) as u8)", lit(full, wa)), 1),
        U::RedOr => (format!("(({x} != 0) as u8)"), 1),
        U::RedXor => (format!("((({x}).count_ones() & 1) as u8)"), 1),
        U::RedNand => (format!("(({x} != {}) as u8)", lit(full, wa)), 1),
        U::RedNor => (format!("(({x} == 0) as u8)"), 1),
        U::RedXnor => (format!("((({x}).count_ones() & 1 == 0) as u8)"), 1),
        U::LogNot if wa == 1 && std::env::var_os("CARC_OLD_BOOL").is_none() => {
            (format!("({x} ^ 1)"), 1)
        }
        U::LogNot => (format!("(({x} == 0) as u8)"), 1),
    };
    conv(&e, ew, w)
}

/// `{n{x}}` of the canonical `wa`-bit integer `x` as an integer of `wa * n` (at most 128) bits: a
/// select of all ones for one bit, else a multiply by the repeating pattern (the copies cannot
/// overlap), instead of `n` shifted terms.
pub(crate) fn rep_expr(x: &str, wa: u32, n: u32) -> String {
    let tot = wa * n;
    let t = ty(tot);
    if wa == 1 {
        return format!(
            "(if {x} != 0 {{ {} }} else {{ 0 }})",
            lit(mask_u128(!0, tot), tot)
        );
    }
    let mut pat = 0u128;
    for i in 0..n {
        pat |= 1u128 << (i * wa);
    }
    format!("(({x} as {t}).wrapping_mul({}))", lit(pat, tot))
}

fn upos(idx: Off, r: &carc_ir::Range) -> Off {
    match idx {
        Off::Never => Off::Never,
        Off::Const(i) => r
            .position(i)
            .map_or(Off::Never, |p| Off::Const(i64::from(p))),
        Off::Dyn(e) => {
            let sign = if r.left >= r.right { -1 } else { 1 };
            Off::Dyn(format!(
                "{e}.and_then(|i| {{ let d = i.checked_sub({}i64)?.checked_mul({sign}i64)?; (0i64..{}i64).contains(&d).then_some(d) }})",
                r.left,
                r.len()
            ))
        }
    }
}

/// A local unpacked array of two-state elements of at most [`max_wide`] bits (a `uN` or a `[u64; K]`
/// per element, see [`tyd`]): (element width, number of elements).
fn local_array(d: &Design, t: carc_ir::TypeId) -> Res<(u32, usize)> {
    match local_array_elem(d, t)? {
        (ew, n, false) => Ok((ew, n)),
        _ => unsup("local unpacked array of this element type"),
    }
}

/// [`local_array`] that also takes elements of four-state values (at most [`MAX_QWIDE`] bits), which the body
/// only copies whole (`rk = sel ? ka : kb` over unpacked arrays): (logical element width, number of elements,
/// four-state). A four-state element is stored as the two-plane field of [`qf_phys`], the storage of the native
/// two-plane arrays it is copied from and to. `CARC_NO_QLARR=1` (generation time) refuses them.
fn local_array_elem(d: &Design, t: carc_ir::TypeId) -> Res<(u32, usize, bool)> {
    let mut n = 1usize;
    let mut leaf = t;
    while let Type::Unpacked { elem, range } = d.types.get(leaf) {
        n = n.saturating_mul(range.len() as usize);
        leaf = *elem;
    }
    match d.types.bits_info(leaf) {
        Some(i) if !i.four_state && (1..=max_wide()).contains(&i.width) && n <= 1 << 16 => {
            Ok((i.width, n, false))
        }
        Some(i)
            if i.four_state
                && (1..=quad_max_arr()).contains(&i.width)
                && n <= 1 << 12
                && xspec_on()
                && std::env::var_os("CARC_NO_QLARR").is_none() =>
        {
            Ok((i.width, n, true))
        }
        _ => unsup("local unpacked array of this element type"),
    }
}

/// Linear position `prev * len + pos` of nested unpacked dimensions.
fn lin_off(prev: Off, len: i64, pos: Off) -> Off {
    match (prev, pos) {
        (Off::Never, _) | (_, Off::Never) => Off::Never,
        (Off::Const(a), Off::Const(b)) => Off::Const(a * len + b),
        (Off::Const(0), x) => x,
        (Off::Const(a), Off::Dyn(e)) => Off::Dyn(format!("{e}.map(|p| p + {}i64)", a * len)),
        (Off::Dyn(a), Off::Const(b)) => Off::Dyn(format!("{a}.map(|p| p * {len}i64 + {b}i64)")),
        (Off::Dyn(a), Off::Dyn(b)) => {
            Off::Dyn(format!("{a}.zip({b}).map(|(x, y)| x * {len}i64 + y)"))
        }
    }
}

/// Whether a variable-index select of `w` bits of a `wv`-bit vector uses the 64-bit helpers
/// (`selb64`/`setb64`); `CARC_NO_NARROW_IDX=1` (generation time) keeps the 128-bit ones.
pub(crate) fn narrow_idx(wv: u32, w: u32) -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    wv <= 64 && w <= 64 && *ON.get_or_init(|| std::env::var_os("CARC_NO_NARROW_IDX").is_none())
}

/// Statement storing `nv` (width `w`) at bit offset `off` of `x` (an lvalue of the type for `rw`).
pub(crate) fn bits_stmt(x: &str, off: &Off, w: u32, rw: u32, nv: &str, sunk: bool) -> String {
    match off {
        Off::Never => String::new(),
        Off::Const(_) if sunk => format!("let {x} = {nv};\n"),
        Off::Const(o) if *o == 0 && w == rw => format!("{x} = {nv};\n"),
        Off::Const(o) if *o >= 0 && (*o as u64) + u64::from(w) <= u64::from(rw) => {
            let m = mask_u128(!0, w) << o;
            format!(
                "{x} = ({x} & !{}) | (({nv} as {}) << {o});\n",
                lit(m, rw),
                ty(rw)
            )
        }
        Off::Const(o) if narrow_idx(rw, w) => format!(
            "{x} = setb64({x} as u64, {rw}, {o}, {w}, {nv} as u64) as {};\n",
            ty(rw)
        ),
        Off::Const(o) => format!(
            "{x} = setb({x} as u128, {rw}, {o}, {w}, {nv} as u128) as {};\n",
            ty(rw)
        ),
        Off::Dyn(e) if narrow_idx(rw, w) => format!(
            "if let Some(lb) = {e} {{ {x} = setb64({x} as u64, {rw}, lb, {w}, {nv} as u64) as {}; }}\n",
            ty(rw)
        ),
        Off::Dyn(e) => format!(
            "if let Some(lb) = {e} {{ {x} = setb({x} as u128, {rw}, lb, {w}, {nv} as u128) as {}; }}\n",
            ty(rw)
        ),
    }
}

/// `poff` with a possibly constant index.
fn poff(idx: Off, left: i32, right: i32, ew: i64) -> Off {
    match idx {
        Off::Never => Off::Never,
        Off::Const(i) => {
            let (lo, hi, desc) = if left >= right {
                (i64::from(right), i64::from(left), true)
            } else {
                (i64::from(left), i64::from(right), false)
            };
            if i < lo || i > hi {
                return Off::Never;
            }
            Off::Const((if desc { i - lo } else { hi - i }) * ew)
        }
        Off::Dyn(e) => Off::Dyn(format!("ops::poff({e}, {left}, {right}, {ew})")),
    }
}

/// Helpers every generated crate includes.
/// The pure prelude of the generated code; `CARC_NO_POW2=1` (generation time) compiles `powu` with the multiply loop for every base.
pub(crate) fn prelude_pure() -> String {
    if std::env::var_os("CARC_NO_POW2").is_some() {
        PRELUDE_PURE.replace("const POW2: bool = true;", "const POW2: bool = false;")
    } else {
        PRELUDE_PURE.to_string()
    }
}

pub(crate) const PRELUDE_PURE: &str = r#"
#[inline(always)]
pub fn selb(v: u128, wv: u32, l: i64, w: u32) -> u128 {
    // Bits [l +: w] of a wv-bit canonical value; bits outside read 0.
    if l >= 0 {
        if l >= i64::from(wv) || l >= 128 {
            return 0;
        }
        let m = if w >= 128 { !0u128 } else { (1u128 << w) - 1 };
        return (v >> l) & m;
    }
    selb_slow(v, wv, l, w)
}
/// The window starts below bit 0: bit by bit, out of line (the loop is long when `w` is large and a
/// negative start is rare).
#[cold]
#[inline(never)]
pub fn selb_slow(v: u128, wv: u32, l: i64, w: u32) -> u128 {
    let mut r = 0u128;
    for i in 0..w.min(128) {
        let p = l + i64::from(i);
        if p >= 0 && p < i64::from(wv) {
            r |= ((v >> p) & 1) << i;
        }
    }
    r
}
#[inline(always)]
pub fn setb(v: u128, wv: u32, l: i64, w: u32, val: u128) -> u128 {
    // v with bits [l +: w] replaced by val; bits outside the vector are ignored.
    if w != 0 && l >= 0 && l + i64::from(w) <= i64::from(wv) {
        // a window inside the vector (`l < 128`): one masked insert, not `w` single-bit steps
        let m = if w >= 128 { !0u128 } else { (1u128 << w) - 1 };
        return (v & !(m << l)) | ((val & m) << l);
    }
    setb_slow(v, wv, l, w, val)
}
/// `setb` bit by bit, for a window partly outside the vector (or empty), out of line.
#[cold]
#[inline(never)]
pub fn setb_slow(v: u128, wv: u32, l: i64, w: u32, val: u128) -> u128 {
    let mut r = v;
    for i in 0..w {
        let p = l + i64::from(i);
        if p >= 0 && p < i64::from(wv) {
            let b = (val >> i) & 1;
            r = (r & !(1u128 << p)) | (b << p);
        }
    }
    r
}
/// `selb` for `wv <= 64` and `w <= 64`: `selb` in 64-bit arithmetic (same branches, no `u128` shift by a
/// variable amount).
#[inline(always)]
pub fn selb64(v: u64, wv: u32, l: i64, w: u32) -> u64 {
    if l >= 0 {
        if l >= i64::from(wv) {
            return 0;
        }
        let m = if w >= 64 { !0u64 } else { (1u64 << w) - 1 };
        return (v >> l) & m;
    }
    selb64_slow(v, wv, l, w)
}
/// `selb64` for a window that starts below bit 0, out of line.
#[cold]
#[inline(never)]
pub fn selb64_slow(v: u64, wv: u32, l: i64, w: u32) -> u64 {
    let mut r = 0u64;
    for i in 0..w.min(64) {
        let p = l + i64::from(i);
        if p >= 0 && p < i64::from(wv) {
            r |= ((v >> p) & 1) << i;
        }
    }
    r
}
/// `setb` for `wv <= 64` and `w <= 64`: a window inside the vector is one masked insert; a window
/// partly outside goes bit by bit as `setb` does, out of line.
#[inline(always)]
pub fn setb64(v: u64, wv: u32, l: i64, w: u32, val: u64) -> u64 {
    if l >= 0 && l + i64::from(w) <= i64::from(wv) {
        let m = if w >= 64 { !0u64 } else { (1u64 << w) - 1 };
        return (v & !(m << l)) | ((val & m) << l);
    }
    setb64_slow(v, wv, l, w, val)
}
#[cold]
#[inline(never)]
pub fn setb64_slow(v: u64, wv: u32, l: i64, w: u32, val: u64) -> u64 {
    let mut r = v;
    for i in 0..w {
        let p = l + i64::from(i);
        if p >= 0 && p < i64::from(wv) {
            r = (r & !(1u64 << p)) | (((val >> i) & 1) << p);
        }
    }
    r
}
const POW2: bool = true;
#[inline(always)]
pub fn powu(a: u128, wa: u32, b: u128, wb: u32, sa: bool, sb: bool) -> u128 {
    // `a ** b` at the width of `a` (LRM 11.4.3, two-state: an X result is 0).
    let m = if wa >= 128 { !0u128 } else { (1u128 << wa) - 1 };
    if b == 0 {
        return 1 & m;
    }
    let neg_b = sb && wb > 0 && (b >> (wb - 1)) & 1 == 1;
    if neg_b {
        if a == 0 {
            return 0;
        }
        if a == 1 {
            return 1;
        }
        if sa && a == m {
            return if b & 1 == 1 { m } else { 1 };
        }
        return 0;
    }
    // a power of two (`2 ** lvl`, the commonest base): one shift, no multiply loop (lane v9-opdhry; the TLB's `2 ** lvl` of cva6 spent
    // 25 instructions per power). `a ** b = 2 ** (k * b)` wraps to 0 once `k * b >= wa` (`CARC_NO_POW2=1` at generation time keeps the loop: `prelude_pure`)
    if POW2 && a != 0 && a & (a - 1) == 0 {
        let k = a.trailing_zeros();
        if k == 0 {
            return 1 & m;
        }
        return if b < u128::from(wa) && u128::from(k) * b < u128::from(wa) {
            (1u128 << (u128::from(k) * b)) & m
        } else {
            0
        };
    }
    let (mut out, mut p, mut e) = (1u128, a, b);
    while e != 0 {
        if e & 1 == 1 {
            out = out.wrapping_mul(p) & m;
        }
        p = p.wrapping_mul(p) & m;
        e >>= 1;
    }
    out & m
}
thread_local! {
    static WARNS: std::cell::RefCell<Vec<(u32, &'static str, i32, &'static str)>> = const { std::cell::RefCell::new(Vec::new()) };
}
/// The "list is not empty" mirror: a process-wide flag (one model, one simulation thread per generated binary), so the
/// per-evaluation test is one plain load and never a thread-local `LocalKey::with` call (v9-step: that call was not inlined
/// and cost about 1 % of Servant's instructions).
static WARN_ANY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn pend_warn(id: u32, f: &'static str, l: i32, m: &'static str) {
    WARNS.with(|w| w.borrow_mut().push((id, f, l, m)));
    WARN_ANY.store(true, std::sync::atomic::Ordering::Relaxed);
}
/// A unit re-evaluates: its pending `unique` reports are flushed (LRM 12.5.3.1). The call sites are
/// the starts of 100+ hot units and nothing is pending almost always: the test is inline, the flush
/// is out of line (v8-bpperf: the call was 0.9 % of BlackParrot's instructions).
#[inline(always)]
pub fn flush_warn(id: u32) {
    if warns_pending() {
        flush_warn_slow(id);
    }
}
#[cold]
#[inline(never)]
pub fn flush_warn_slow(id: u32) {
    WARNS.with(|w| {
        let mut w = w.borrow_mut();
        if !w.is_empty() {
            w.retain(|e| e.0 != id);
        }
        WARN_ANY.store(!w.is_empty(), std::sync::atomic::Ordering::Relaxed);
    });
}
/// Is a `unique` report pending? (`drain_warns` runs at every evaluation; the common answer is no.)
/// Read from a flag mirror of "the list is not empty": the list itself owns a `Vec`, so its thread-local access registers
/// a destructor lazily and is a call (`LocalKey::with`, 34 k calls in a 900 k-call sample of BlackParrot 1x1).
#[inline(always)]
pub fn warns_pending() -> bool {
    WARN_ANY.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn take_warns() -> Vec<(&'static str, i32, &'static str)> {
    WARN_ANY.store(false, std::sync::atomic::Ordering::Relaxed);
    WARNS.with(|w| std::mem::take(&mut *w.borrow_mut()).into_iter().map(|e| (e.1, e.2, e.3)).collect())
}
"#;

/// Kernel-side helpers (always in the top crate).
pub(crate) const PRELUDE_TOP: &str = r#"
fn drain_warns(k: &mut Kernel<World>) {
    if !warns_pending() {
        return;
    }
    for (f, l, m) in take_warns() {
        k.add_matured(f, l, m);
    }
}
fn drain_warns_now(k: &mut Kernel<World>) {
    if k.immediate_unique && warns_pending() {
        for (f, l, m) in take_warns() {
            k.ctx.warn(carcilator_rt::context::FileLine::new(f, l), m);
        }
    }
}
#[inline(always)]
fn bv(w: u32, v: u128) -> BitVec {
    if w <= 64 {
        BitVec::from_u64(w, v as u64)
    } else {
        BitVec::from_planes(w, &[v as u64, (v >> 64) as u64], &[0, 0])
    }
}
/// The `BitVec` of a native two-plane field of logical width `w` (value plane below, unknown plane above).
#[inline(always)]
fn bvq(w: u32, p: u128) -> BitVec {
    carcilator_rt::native::quad::Q::new(w, p & ((1u128 << w) - 1), p >> w).to_bv()
}
/// The packed native two-plane field of a `BitVec` of width `w`.
#[inline(always)]
fn ubq(b: &BitVec, w: u32) -> u128 {
    let q = carcilator_rt::native::quad::Q::from_bv(b).fit(w, true);
    q.v | (q.u << w)
}
#[inline(always)]
fn ub(b: &BitVec) -> u128 {
    let p = b.val_plane();
    let mut r = u128::from(p[0]);
    if p.len() > 1 {
        r |= u128::from(p[1]) << 64;
    }
    // a native field is two-state: an X/Z bit stored into it reads as 0
    if b.has_unknown() {
        let u = b.unk_plane();
        let mut m = u128::from(u[0]);
        if u.len() > 1 {
            m |= u128::from(u[1]) << 64;
        }
        r &= !m;
    }
    r
}
/// A whole native unpacked array as a `Value::Array` of `BitVec` elements (`f` converts one).
fn natv<T>(a: &[T], f: impl Fn(&T) -> BitVec) -> Value {
    Value::Array(a.iter().map(|x| Value::Bits(f(x))).collect())
}
/// Store the elements of the `Value::Array` `v` into the native array `a` (`f` converts one; the
/// array keeps its length, extra or missing elements are ignored).
fn nats<T>(a: &mut [T], v: &Value, f: impl Fn(&BitVec) -> T) {
    if let Value::Array(xs) = v {
        for (d, s) in a.iter_mut().zip(xs) {
            if let Value::Bits(b) = s {
                *d = f(b);
            }
        }
    }
}
/// The `BitVec` of a wide native field (`[u64; K]`, two-state, high bits zero).
#[inline(always)]
fn bvw<const K: usize>(w: u32, a: &[u64; K]) -> BitVec {
    BitVec::from_planes(w, a, &[0u64; K])
}
/// The wide native field of a `BitVec`: an X/Z bit reads as 0 (the field is two-state).
#[inline(always)]
fn ubw<const K: usize>(b: &BitVec) -> [u64; K] {
    let mut r = [0u64; K];
    let p = b.val_plane();
    let n = p.len().min(K);
    r[..n].copy_from_slice(&p[..n]);
    if b.has_unknown() {
        let u = b.unk_plane();
        for i in 0..u.len().min(K) {
            r[i] &= !u[i];
        }
    }
    r
}
"#;

/// The conversion characters of a `$display` format, one per argument (`%%`, `%m` and `%l` take none).
fn fmt_arg_convs(fmt: &str) -> Vec<char> {
    let mut out = Vec::new();
    let mut it = fmt.chars().peekable();
    while let Some(c) = it.next() {
        if c != '%' {
            continue;
        }
        while let Some(&n) = it.peek() {
            if n.is_ascii_digit() || matches!(n, '-' | '+' | '.' | '0' | '_') {
                it.next();
            } else {
                break;
            }
        }
        match it.next() {
            Some('%') | Some('m') | Some('M') | Some('l') | Some('L') | None => {}
            Some(k) => out.push(k.to_ascii_lowercase()),
        }
    }
    out
}

#[cfg(test)]
mod xcluster_tests {
    use super::*;

    #[test]
    fn store_checks_are_cut_only_for_the_named_variables() {
        let t = "s.qv1 = a; /*XS1*/if c1 { s.qx1 = 0; }/*XE*/ s.qv2 = b; /*XS2*/if c2 { s.qx2 = 0; }/*XE*/ x;";
        assert_eq!(xmarked(t), [1usize, 2].into_iter().collect::<BTreeSet<_>>());
        let cut = strip_xmarks(t, &[1usize].into_iter().collect());
        assert_eq!(cut, "s.qv1 = a;  s.qv2 = b; if c2 { s.qx2 = 0; } x;");
        // nothing named: every check stays, its comments go
        let keep = strip_xmarks(t, &BTreeSet::new());
        assert!(keep.contains("if c1 { s.qx1 = 0; }") && !keep.contains("/*"));
    }

    #[test]
    fn a_whole_store_check_is_dominated_by_an_earlier_one_on_the_same_path_only() {
        let chk = |v: usize| format!("{XMARK}{v}z*/if c{v} {{ s.qx{v} = 0; }}{XEND}");
        // straight line: the second check of variable 1 goes, the one of variable 2 stays
        let t = format!("{} a; {} b; {} c;", chk(1), chk(2), chk(1));
        let d = dedup_xmarks(&t);
        assert_eq!(d.matches("c1 {").count(), 1, "{d}");
        assert_eq!(d.matches("c2 {").count(), 1, "{d}");
        // a check inside a branch does not dominate the one after it; an outer one dominates the inner
        let t = format!(
            "if p {{ {} a; }} {} b; if q {{ {} c; }}",
            chk(1),
            chk(1),
            chk(1)
        );
        let d = dedup_xmarks(&t);
        assert_eq!(d.matches("c1 {").count(), 2, "{d}");
        // a check directly in a `match` block (an arm without braces) counts for nothing
        let t = format!("match m {{ A => {}, B => 0 }} {} z;", chk(3), chk(3));
        let d = dedup_xmarks(&t);
        assert_eq!(d.matches("c3 {").count(), 2, "{d}");
        // a partial store's check (no `z`) is never cut
        let part = format!("{XMARK}4*/if m4 {{ s.qx4 &= !1; }}{XEND}");
        let t = format!("{part} {part}");
        assert_eq!(dedup_xmarks(&t).matches("m4 {").count(), 2);
    }

    #[test]
    fn checks_before_a_labelled_block_and_a_loop_dominate_the_checks_in_them() {
        let chk = |v: usize| format!("{XMARK}{v}z*/if c{v} {{ s.qx{v} = 0; }}{XEND}");
        let part = |v: usize| format!("{XMARK}{v}*/if m{v} {{ s.qx{v} &= !1; }}{XEND}");
        // the preamble block ends with `break 'l1;`: its checks hold in the loop after it, whole and partial ones alike
        let t = format!(
            "'l1: {{ {} {} a; break 'l1; }} 'L1: loop {{ {} {} b; continue 'L1; }}",
            chk(1),
            chk(2),
            chk(1),
            part(2)
        );
        let d = dedup_xmarks(&t);
        assert_eq!(d.matches("c1 {").count(), 1, "{d}");
        assert_eq!(d.matches("m2 {").count(), 0, "{d}");
        // negative control: a conditional `break 'l1` before the check leaves a way out that skips it
        let t = format!(
            "'l1: {{ if p {{ break 'l1; }} {} a; }} {} b;",
            chk(1),
            chk(1)
        );
        let d = dedup_xmarks(&t);
        assert_eq!(d.matches("c1 {").count(), 2, "{d}");
        // a way out after the check does not hurt, and a fall-through end counts too
        let t = format!(
            "'l1: {{ {} if p {{ break 'l1; }} a; }} {} b;",
            chk(1),
            chk(1)
        );
        let d = dedup_xmarks(&t);
        assert_eq!(d.matches("c1 {").count(), 1, "{d}");
        // negative control: a check on only one of two ways out
        let t = format!(
            "'l1: {{ if p {{ {} break 'l1; }} else {{ break 'l1; }} }} {} b;",
            chk(1),
            chk(1)
        );
        let d = dedup_xmarks(&t);
        assert_eq!(d.matches("c1 {").count(), 2, "{d}");
        // a loop's checks count for nothing after it
        let t = format!("'L1: loop {{ {} break 'L1; }} {} b;", chk(1), chk(1));
        let d = dedup_xmarks(&t);
        assert_eq!(d.matches("c1 {").count(), 2, "{d}");
        // a bare statement block passes its checks on (the emitter wraps a wide store in one); a branch body or a `match` arm does not
        let t = format!("{{ a; {} b; }} {} c;", chk(1), chk(1));
        let d = dedup_xmarks(&t);
        assert_eq!(d.matches("c1 {").count(), 1, "{d}");
        let t = format!("if p {{ {} b; }} {} c;", chk(1), chk(1));
        let d = dedup_xmarks(&t);
        assert_eq!(d.matches("c1 {").count(), 2, "{d}");
        let t = format!("if p {{ a; }} else {{ {} b; }} {} c;", chk(1), chk(1));
        let d = dedup_xmarks(&t);
        assert_eq!(d.matches("c1 {").count(), 2, "{d}");
        // a bare block that always breaks out passes nothing on to the code after it in its parent (unreachable anyway)
        let t = format!(
            "'l1: {{ {{ {} break 'l1; }} {} c; }} {} d;",
            chk(1),
            chk(1),
            chk(1)
        );
        let d = dedup_xmarks(&t);
        assert_eq!(d.matches("c1 {").count(), 2, "{d}");
        // a labelled block in an arm without braces passes nothing on to the next arm
        let t = format!(
            "match m {{ A => 'l1: {{ {} break 'l1; }}, B => 0 }} {} z;",
            chk(3),
            chk(3)
        );
        let d = dedup_xmarks(&t);
        assert_eq!(d.matches("c3 {").count(), 2, "{d}");
    }

    #[test]
    fn bitmap_tests_merge_by_byte_and_by_word() {
        let mut bits: BTreeMap<usize, u8> = BTreeMap::new();
        bits.insert(3, 0x01);
        bits.insert(5, 0x80);
        bits.insert(17, 0x10);
        let e = xb_any("s", &bits);
        // bytes 3 and 5 share the word 0 (one `u64` load, one mask), byte 17 is alone
        assert!(e.contains("xbw(&s.xb, 0) & 0x800001000000u64"), "{e}");
        assert!(e.contains("(s.xb[17] & 0x10) as u64"), "{e}");
    }

    #[test]
    fn copy_in_runs_test_the_bitmaps_once() {
        set_quad_native([(0usize, 4usize), (0, 5), (0, 9)].into_iter().collect());
        for (v, w) in [(4usize, 8u32), (5, 8), (9, 8)] {
            qsplit_note(v, w);
        }
        let lines: Vec<String> = [
            "            s.n4 = s.v4;",
            "            s.n5 = s.v5;",
            "            s.n77 = s.v77;",
            "            s.n9 = s.v9;",
        ]
        .iter()
        .map(|l| l.to_string())
        .collect();
        let out = group_copy_in(&lines);
        // variables 4 and 5 become one statement; 77 is no split variable and 9 is a run of one
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(
            out[0].contains("s.nv4 = s.qv4; s.nv5 = s.qv5; if carcilator_rt::native::quad::xl(("),
            "{out:?}"
        );
        assert!(out[0].contains("s.nx4 = s.qx4;") && out[0].contains("s.nx5 = s.qx5;"));
        assert_eq!(out[1], lines[2]);
        assert_eq!(out[2], lines[3]);
        qsplit_reset();
    }
}
