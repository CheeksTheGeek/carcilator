// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The exported `vpi_*` C functions (`verilated_vpi.cpp:2545-4930`).
#![allow(
    non_snake_case,
    non_upper_case_globals,
    clippy::not_unsafe_ptr_arg_deref
)]

use crate::core::*;
use crate::ffi::*;
use crate::names::{cb_name, method_name, obj_type_name, prop_name, val_name};
use carcilator_rt::FileLine;
use carcilator_rt::native::bitvec::BitVec;
use carcilator_rt::native::vpi::{self, Dir, VarKind};
use std::cell::RefCell;
use std::ffi::{CString, c_char, c_void};

thread_local! {
    static OUT_STR: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUT_VEC: RefCell<Vec<SVpiVecval>> = const { RefCell::new(Vec::new()) };
    static ARGV: RefCell<(Vec<CString>, Vec<*mut c_char>)> = const { RefCell::new((Vec::new(), Vec::new())) };
}

/// A `vpi_put_value` with `vpiInertialDelay` waiting for `doInertialPuts`
/// (`VerilatedVpiPutHolder`, `verilated_vpi.cpp:1011`).
struct Held {
    var: vpiHandle,
    format: i32,
    scalar: i32,
    real: f64,
    text: Option<CString>,
    vec: Vec<SVpiVecval>,
}

thread_local! {
    static INERTIAL: RefCell<Vec<Held>> = const { RefCell::new(Vec::new()) };
}

/// `VerilatedVpi::doInertialPuts`.
pub fn do_inertial_puts() {
    let held = INERTIAL.with(|i| std::mem::take(&mut *i.borrow_mut()));
    for mut h in held {
        // SAFETY: a plain union write; the pointers outlive the call below.
        let mut v = SVpiValue {
            format: h.format,
            value: VpiValueU { integer: 0 },
        };
        match h.format {
            vpiScalarVal | vpiIntVal => v.value.integer = h.scalar,
            vpiRealVal => v.value.real = h.real,
            vpiVectorVal => v.value.vector = h.vec.as_mut_ptr(),
            _ => {
                if let Some(t) = &h.text {
                    v.value.str_ = t.as_ptr().cast_mut();
                }
            }
        }
        vpi_put_value(h.var, &mut v, std::ptr::null_mut(), vpiNoDelay);
    }
}

/// Keep every exported symbol reachable from generated code.
pub fn force_link() -> usize {
    let fns: &[usize] = &[
        vpi_register_cb as *const () as usize,
        vpi_remove_cb as *const () as usize,
        vpi_handle_by_name as *const () as usize,
        vpi_handle_by_index as *const () as usize,
        vpi_handle_by_multi_index as *const () as usize,
        vpi_handle as *const () as usize,
        vpi_iterate as *const () as usize,
        vpi_scan as *const () as usize,
        vpi_get as *const () as usize,
        vpi_get64 as *const () as usize,
        vpi_get_str as *const () as usize,
        vpi_get_value as *const () as usize,
        vpi_put_value as *const () as usize,
        vpi_get_time as *const () as usize,
        vpi_free_object as *const () as usize,
        vpi_release_handle as *const () as usize,
        vpi_chk_error as *const () as usize,
        vpi_get_vlog_info as *const () as usize,
        vpi_flush as *const () as usize,
        vpi_mcd_open as *const () as usize,
        vpi_mcd_close as *const () as usize,
        vpi_mcd_flush as *const () as usize,
        vpi_register_systf as *const () as usize,
        vpi_get_cb_info as *const () as usize,
        vpi_get_systf_info as *const () as usize,
        carc_vpi_print as *const () as usize,
        carc_vpi_mcd_print as *const () as usize,
        carc_vpi_control_impl as *const () as usize,
        carc_vpi_unimp as *const () as usize,
        vpi_get_delays as *const () as usize,
        vpi_put_delays as *const () as usize,
        vpi_mcd_name as *const () as usize,
        vpi_compare_objects as *const () as usize,
        vpi_get_data as *const () as usize,
        vpi_put_data as *const () as usize,
        vpi_get_userdata as *const () as usize,
        vpi_put_userdata as *const () as usize,
    ];
    // SAFETY: a plain C function with no arguments.
    fns.iter().sum::<usize>()
        + crate::shim::anchors().iter().sum::<usize>()
        + unsafe { carc_vpi_shim_anchor() } as usize
}

unsafe extern "C" {
    fn carc_vpi_shim_anchor() -> i32;
}

fn unimp(name: &str) {
    vpi_error(format!("Unsupported VPI function: {name}"));
}

/// `VerilatedVpioVar::type()` (`verilated_vpi.cpp:548-562`).
fn var_type(vh: &VarH) -> i32 {
    let Some(t) = vpi::table() else {
        return vpiUndefined;
    };
    let v = &t.vars[vh.var];
    if v.param {
        return vpiParameter;
    }
    if vh.n_idx < v.unpacked.len() {
        return vpiRegArray;
    }
    match v.kind {
        VarKind::Real => vpiRealVar,
        VarKind::Str => vpiStringVar,
        VarKind::Struct => vpiStructVar,
        VarKind::Bits => {
            if v.bit_var {
                vpiBitVar
            } else {
                vpiReg
            }
        }
    }
}

/// `VerilatedVpioParam::constType` (`verilated_vpi.cpp:305`); undefined for a non-parameter.
fn param_const_type(v: &vpi::VarInfo) -> i32 {
    if !v.param {
        return vpiUndefined;
    }
    match v.kind {
        VarKind::Bits => vpiDecConst,
        VarKind::Str => vpiStringConst,
        VarKind::Real => vpiRealConst,
        VarKind::Struct => vpiUndefined,
    }
}

/// The range of the dimension this handle indexes next.
fn var_range(vh: &VarH) -> Option<(i32, i32)> {
    let t = vpi::table()?;
    let v = &t.vars[vh.var];
    let nun = v.unpacked.len();
    if vh.n_idx < nun {
        Some(v.unpacked[vh.n_idx])
    } else {
        v.packed.get(vh.n_idx - nun).copied()
    }
}

fn var_size(vh: &VarH) -> i32 {
    let Some(t) = vpi::table() else { return 0 };
    let v = &t.vars[vh.var];
    let nun = v.unpacked.len();
    if vh.n_idx < nun {
        v.unpacked[vh.n_idx..]
            .iter()
            .map(|d| dims_len(d) as i32)
            .product()
    } else {
        vh.bit_w as i32
    }
}

fn var_fullname(vh: &VarH) -> String {
    let Some(t) = vpi::table() else {
        return String::new();
    };
    let v = &t.vars[vh.var];
    let mut s = format!("{}.{}", t.scopes[v.scope].name, v.name);
    for i in &vh.idx {
        s.push_str(&format!("[{i}]"));
    }
    s
}

// ----- name lookup -----

/// `vl_vpi_parse_indices` (`verilated_vpi.cpp:2638-2701`).
type Indices = (Vec<i32>, Option<(i32, i32)>);

fn parse_indices(name: &mut String) -> Option<Indices> {
    if !name.ends_with(']') {
        return None;
    }
    let esc_space = name
        .rfind('\\')
        .and_then(|b| name[b..].find(' ').map(|p| p + b));
    let mut indices = Vec::new();
    let mut range = None;
    let mut end = name.len();
    let mut first = true;
    while end > 0 && name.as_bytes()[end - 1] == b']' {
        let close = end - 1;
        let open = name[..close].rfind('[')?;
        if let Some(e) = esc_space
            && open < e
        {
            break;
        }
        let content = &name[open + 1..close];
        if content.is_empty() {
            return None;
        }
        if first && let Some((hi, lo)) = content.split_once(':') {
            range = Some((hi.trim().parse().ok()?, lo.trim().parse().ok()?));
            end = open;
            first = false;
            continue;
        }
        first = false;
        indices.push(content.trim().parse().ok()?);
        end = open;
    }
    if indices.is_empty() && range.is_none() {
        return None;
    }
    indices.reverse();
    name.truncate(end);
    Some((indices, range))
}

fn scope_handle(idx: usize) -> vpiHandle {
    new_handle(Kind::Scope(idx))
}

/// `Handle` -> index of the scope behind it.
fn scope_of(h: vpiHandle) -> Option<usize> {
    // SAFETY: a user-provided handle; we read its magic word as Verilator does.
    match unsafe { cast(h) }?.kind {
        Kind::Scope(i) => Some(i),
        _ => None,
    }
}

fn var_of<'a>(h: vpiHandle) -> Option<&'a mut VarH> {
    // SAFETY: as above.
    match &mut unsafe { cast(h) }?.kind {
        Kind::Var(v) => Some(v),
        _ => None,
    }
}

fn apply_indices(base: vpiHandle, idx: &[i32]) -> Option<vpiHandle> {
    let mut cur = base;
    let mut owned: Option<vpiHandle> = None;
    for &i in idx {
        let next = with_index(var_of(cur)?, i);
        if let Some(o) = owned.take() {
            release(o);
        }
        let n = next?;
        owned = Some(n);
        cur = n;
    }
    Some(cur)
}

fn release(h: vpiHandle) {
    // SAFETY: a handle we created.
    if let Some(hh) = unsafe { cast(h) } {
        hh.kind = Kind::Dead;
        hh.magic = 0;
    }
}

/// `vpi_handle_by_name` (`verilated_vpi.cpp:2873-3036`).
#[unsafe(no_mangle)]
pub extern "C" fn vpi_handle_by_name(namep: *mut c_char, scope: vpiHandle) -> vpiHandle {
    reset_error();
    if namep.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: C string from the caller.
    let mut name = unsafe { cstr(namep) };
    while name.contains("  ") {
        name = name.replace("  ", " ");
    }
    let Some(t) = vpi::table() else {
        return std::ptr::null_mut();
    };
    // A struct variable as the scope: `vpi_handle_by_name("member", struct_handle)`
    // (`VerilatedVpioVar::withMember`).
    if let Some(sv) = var_of(scope) {
        let var = &t.vars[sv.var];
        if var.kind != VarKind::Struct {
            return std::ptr::null_mut();
        }
        let full = format!("{}.{}", var.name, name);
        return t
            .vars
            .iter()
            .position(|v| v.scope == var.scope && v.name == full)
            .and_then(var_handle)
            .unwrap_or(std::ptr::null_mut());
    }
    if let Some(r) = name.strip_prefix("$root.") {
        name = r.to_owned();
    } else if let Some(si) = scope_of(scope) {
        name = format!("{}.{}", t.scopes[si].name, name);
    }
    if let Some(si) = scope_find(&name) {
        return scope_handle(si);
    }
    // The variable name may itself contain dots (a struct member, `s.a.b`): take the longest
    // prefix that is a scope.
    let mut split = name.rfind('.');
    let mut found = None;
    while let Some(p) = split {
        if let Some(si) = scope_find(&name[..p]) {
            found = Some((si, name[..p].to_owned(), name[p + 1..].to_owned()));
            break;
        }
        split = name[..p].rfind('.');
    }
    let Some((si, _scopename, mut basename)) = found else {
        return std::ptr::null_mut();
    };
    let parsed = parse_indices(&mut basename);
    let Some(vi) = t
        .vars
        .iter()
        .position(|v| v.scope == si && v.name == basename)
    else {
        return std::ptr::null_mut();
    };
    let Some(mut h) = var_handle(vi) else {
        return std::ptr::null_mut();
    };
    if let Some((idx, range)) = parsed {
        if !idx.is_empty() {
            let Some(n) = apply_indices(h, &idx) else {
                release(h);
                return std::ptr::null_mut();
            };
            if n != h {
                release(h);
            }
            h = n;
        }
        if let Some((hi, lo)) = range {
            let Some(vh) = var_of(h) else {
                return std::ptr::null_mut();
            };
            let Some(p) = part_select(vh, hi, lo) else {
                release(h);
                return std::ptr::null_mut();
            };
            release(h);
            h = p;
        }
    }
    h
}

/// `VerilatedVpioVar::withPartSelect` (`verilated_vpi.cpp:464-490`).
fn part_select(src: &VarH, hi: i32, lo: i32) -> Option<vpiHandle> {
    let t = vpi::table()?;
    let v = &t.vars[src.var];
    if src.n_idx < v.unpacked.len() {
        return None;
    }
    let (l, r) = var_range(src)?;
    let (sl, sh) = (hi.min(lo), hi.max(lo));
    let (dl, dh) = (l.min(r), l.max(r));
    if sl < dl || sh > dh {
        return None;
    }
    let norm = if l > r { sl - dl } else { r - sh };
    let vh = VarH {
        var: src.var,
        elem: src.elem,
        n_idx: src.n_idx,
        idx: src.idx.clone(),
        bit_off: src.bit_off + norm as u32,
        bit_w: (sh - sl + 1) as u32,
        part: true,
        prev: None,
    };
    Some(new_handle(Kind::Var(Box::new(vh))))
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_handle_by_index(object: vpiHandle, indx: i32) -> vpiHandle {
    reset_error();
    match var_of(object) {
        Some(v) => with_index(v, indx).unwrap_or(std::ptr::null_mut()),
        None => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_handle_by_multi_index(
    obj: vpiHandle,
    num_index: i32,
    index_array: *mut i32,
) -> vpiHandle {
    reset_error();
    if obj.is_null() || index_array.is_null() || num_index <= 0 || var_of(obj).is_none() {
        return std::ptr::null_mut();
    }
    // SAFETY: the caller supplies `num_index` integers.
    let idx = unsafe { std::slice::from_raw_parts(index_array, num_index as usize) };
    apply_indices(obj, idx).map_or(std::ptr::null_mut(), |h| {
        if h == obj { std::ptr::null_mut() } else { h }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_handle(ty: i32, object: vpiHandle) -> vpiHandle {
    reset_error();
    // SAFETY: user handle.
    let kind = unsafe { cast(object) }.map(|h| &mut h.kind);
    let warn = |m: &str| {
        vpi_warning(format!(
            "vpi_handle: Unsupported vpiHandle '{object:p}' for type '{m}', nothing will be returned"
        ));
        std::ptr::null_mut()
    };
    match ty {
        vpiLeftRange | vpiRightRange => {
            let r = match kind {
                Some(Kind::Var(v)) => var_range(v),
                Some(Kind::Range { left, right }) => Some((*left, *right)),
                _ => {
                    return warn(if ty == vpiLeftRange {
                        "vpiLeftRange"
                    } else {
                        "vpiRightRange"
                    });
                }
            };
            match r {
                Some((l, rr)) => new_handle(Kind::Const(if ty == vpiLeftRange { l } else { rr })),
                None => std::ptr::null_mut(),
            }
        }
        vpiIndex => match kind {
            Some(Kind::Var(v)) => v
                .idx
                .last()
                .map_or(std::ptr::null_mut(), |&i| new_handle(Kind::Const(i))),
            _ => std::ptr::null_mut(),
        },
        vpiScope => match kind {
            Some(Kind::Var(v)) => {
                vpi::table().map_or(std::ptr::null_mut(), |t| scope_handle(t.vars[v.var].scope))
            }
            _ => std::ptr::null_mut(),
        },
        vpiParent => match kind {
            Some(Kind::Var(v)) => var_handle(v.var).unwrap_or(std::ptr::null_mut()),
            _ => std::ptr::null_mut(),
        },
        _ => {
            vpi_warning(format!(
                "vpi_handle: Unsupported type {}, nothing will be returned",
                method_name(ty)
            ));
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_iterate(ty: i32, object: vpiHandle) -> vpiHandle {
    reset_error();
    let Some(t) = vpi::table() else {
        return std::ptr::null_mut();
    };
    // SAFETY: user handle.
    let kind = unsafe { cast(object) }.map(|h| &mut h.kind);
    match ty {
        vpiRange => {
            let Some(Kind::Var(v)) = kind else {
                return std::ptr::null_mut();
            };
            let var = &t.vars[v.var];
            let nun = var.unpacked.len();
            let mut dims: Vec<(i32, i32)> = if v.n_idx < nun {
                var.unpacked[v.n_idx..].to_vec()
            } else {
                var.packed.get(v.n_idx - nun..).unwrap_or(&[]).to_vec()
            };
            if dims.is_empty() {
                dims.push((0, 0));
            }
            new_handle(Kind::RangeIter { dims, pos: 0 })
        }
        vpiMember => {
            let Some(Kind::Var(v)) = kind else {
                return std::ptr::null_mut();
            };
            let var = &t.vars[v.var];
            if var.kind != VarKind::Struct {
                return std::ptr::null_mut();
            }
            let pre = format!("{}.", var.name);
            let items: Vec<usize> = (0..t.vars.len())
                .filter(|&i| {
                    t.vars[i].scope == var.scope
                        && t.vars[i]
                            .name
                            .strip_prefix(&pre)
                            .is_some_and(|r| !r.contains('.'))
                })
                .collect();
            if items.is_empty() {
                return std::ptr::null_mut();
            }
            new_handle(Kind::VarIter { items, pos: 0 })
        }
        vpiReg => match kind {
            Some(Kind::Var(v)) => {
                // `VerilatedVpioRegIter`: the remaining unpacked dimensions, each from its
                // right bound toward its left, the last dimension fastest.
                let var = &t.vars[v.var];
                let ranges: Vec<(i32, i32)> = var.unpacked.get(v.n_idx..).unwrap_or(&[]).to_vec();
                let mut tuples: Vec<Vec<i32>> = Vec::new();
                if !ranges.is_empty() {
                    let mut cur: Vec<i32> = ranges.iter().map(|&(_, r)| r).collect();
                    let inside = |i: i32, (l, r): (i32, i32)| i >= l.min(r) && i <= l.max(r);
                    'outer: loop {
                        tuples.push(cur.clone());
                        for k in (0..ranges.len()).rev() {
                            let (l, r) = ranges[k];
                            cur[k] += if l > r { 1 } else { -1 };
                            if inside(cur[k], ranges[k]) {
                                continue 'outer;
                            }
                            if k == 0 {
                                break 'outer;
                            }
                            cur[k] = r;
                        }
                    }
                }
                new_handle(Kind::RegIter {
                    base: v.clone(),
                    tuples,
                    pos: 0,
                })
            }
            Some(Kind::Scope(s)) => {
                let mut items: Vec<usize> = (0..t.vars.len())
                    .filter(|&i| {
                        t.vars[i].scope == *s && !t.vars[i].name.contains('.') && !t.vars[i].param
                    })
                    .collect();
                items.sort_by(|&a, &b| t.vars[a].name.cmp(&t.vars[b].name));
                new_handle(Kind::VarIter { items, pos: 0 })
            }
            _ => std::ptr::null_mut(),
        },
        // A null object keys the hierarchy map's top-level scopes (`verilated_vpi.cpp:3176-3192`).
        vpiModule | vpiInterface if object.is_null() => {
            let items: Vec<usize> = (0..t.scopes.len())
                .filter(|&i| scope_is_top(&t.scopes[i].name))
                .filter(|&i| {
                    use vpi::ScopeKind::*;
                    matches!(
                        (ty, t.scopes[i].kind),
                        (vpiModule, Module) | (vpiInterface, Interface)
                    )
                })
                .collect();
            if items.is_empty() {
                return std::ptr::null_mut();
            }
            new_handle(Kind::ScopeIter { items, pos: 0 })
        }
        vpiModule | vpiInterface | vpiInternalScope => {
            let Some(Kind::Scope(s)) = kind else {
                return std::ptr::null_mut();
            };
            let pre = format!("{}.", t.scopes[*s].name);
            let items: Vec<usize> = (0..t.scopes.len())
                .filter(|&i| {
                    t.scopes[i]
                        .name
                        .strip_prefix(&pre)
                        .is_some_and(|r| !r.contains('.'))
                })
                .filter(|&i| {
                    use vpi::ScopeKind::*;
                    matches!(
                        (ty, t.scopes[i].kind),
                        (vpiModule, Module) | (vpiInterface, Interface) | (vpiInternalScope, _)
                    )
                })
                .collect();
            if items.is_empty() && ty != vpiInternalScope {
                return std::ptr::null_mut();
            }
            new_handle(Kind::ScopeIter { items, pos: 0 })
        }
        vpiInstance => {
            if !object.is_null() {
                return std::ptr::null_mut();
            }
            let items: Vec<usize> = (0..t.scopes.len())
                .filter(|&i| scope_is_top(&t.scopes[i].name))
                .collect();
            if items.is_empty() {
                return std::ptr::null_mut();
            }
            new_handle(Kind::ScopeIter { items, pos: 0 })
        }
        vpiParameter => {
            if let Some(Kind::Scope(s)) = kind {
                let mut items: Vec<usize> = (0..t.vars.len())
                    .filter(|&i| t.vars[i].scope == *s && t.vars[i].param)
                    .collect();
                items.sort_by(|&a, &b| t.vars[a].name.cmp(&t.vars[b].name));
                new_handle(Kind::VarIter { items, pos: 0 })
            } else {
                std::ptr::null_mut()
            }
        }
        _ => {
            vpi_warning(format!(
                "vpi_iterate: Unsupported type {}, nothing will be returned",
                obj_type_name(ty)
            ));
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_scan(object: vpiHandle) -> vpiHandle {
    reset_error();
    // SAFETY: user handle.
    let Some(h) = (unsafe { cast(object) }) else {
        return std::ptr::null_mut();
    };
    let out = match &mut h.kind {
        Kind::RangeIter { dims, pos } => dims.get(*pos).map(|&(l, r)| {
            *pos += 1;
            new_handle(Kind::Range { left: l, right: r })
        }),
        Kind::RegIter { base, tuples, pos } => tuples.get(*pos).and_then(|tup| {
            *pos += 1;
            let mut vh = (**base).clone();
            for &i in tup {
                vh = with_index_h(&vh, i)?;
            }
            Some(new_handle(Kind::Var(Box::new(vh))))
        }),
        Kind::VarIter { items, pos } => items.get(*pos).and_then(|&v| {
            *pos += 1;
            var_handle(v)
        }),
        Kind::ScopeIter { items, pos } => items.get(*pos).map(|&s| {
            *pos += 1;
            scope_handle(s)
        }),
        _ => return std::ptr::null_mut(),
    };
    match out {
        Some(p) => p,
        None => {
            // IEEE 37.2.2: vpi_scan at the end releases the iterator.
            release(object);
            std::ptr::null_mut()
        }
    }
}

// ----- properties -----

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get(property: i32, object: vpiHandle) -> i32 {
    reset_error();
    // SAFETY: user handle.
    let kind = unsafe { cast(object) }.map(|h| &mut h.kind);
    match property {
        vpiTimePrecision => return with_ctx(|c| c.time_precision).unwrap_or(0),
        vpiTimeUnit => {
            if let Some(Kind::Scope(s)) = &kind {
                return vpi::table().map_or(0, |t| i32::from(t.scopes[*s].timeunit));
            }
            return with_ctx(|c| c.time_unit).unwrap_or(0);
        }
        vpiType => {
            return match &kind {
                None => vpiUndefined,
                Some(Kind::Scope(s)) => {
                    vpi::table().map_or(vpiUndefined, |t| scope_vpi_type(t.scopes[*s].kind))
                }
                Some(Kind::Var(v)) => var_type(v),
                Some(Kind::Const(_)) => vpiConstant,
                Some(Kind::Cb { .. }) => vpiCallback,
                Some(Kind::Range { .. }) => vpiRange,
                Some(_) => vpiIterator,
            };
        }
        vpiConstType => {
            return match &kind {
                Some(Kind::Const(_)) => vpiDecConst,
                Some(Kind::Var(v)) => {
                    vpi::table().map_or(vpiUndefined, |t| param_const_type(&t.vars[v.var]))
                }
                _ => vpiUndefined,
            };
        }
        vpiPacked => {
            // `isStructOrUnion` is 0; a packed aggregate would be 1; anything else is an error.
            if let Some(Kind::Var(v)) = &kind
                && vpi::table().is_some_and(|t| t.vars[v.var].kind == VarKind::Struct)
            {
                return 0;
            }
            vpi_error(format!(
                "vpi_get: Unsupported property '{}', nothing will be returned",
                prop_name(property)
            ));
            return vpiUndefined;
        }
        vpiDirection | vpiScalar | vpiVector | vpiSize | vpiSigned => {
            let v = match &kind {
                Some(Kind::Var(v)) => &**v,
                Some(Kind::Range { left, right }) if property == vpiSize => {
                    return (left - right).abs() + 1;
                }
                _ => {
                    return vpiUndefined;
                }
            };
            let Some(t) = vpi::table() else {
                return vpiUndefined;
            };
            let info = &t.vars[v.var];
            return match property {
                vpiDirection => match info.dir {
                    Dir::In => vpiInput,
                    Dir::Out => vpiOutput,
                    Dir::InOut => vpiInout,
                    Dir::None => vpiNoDirection,
                },
                vpiScalar | vpiVector => {
                    let scalar_like = info.packed.is_empty() || var_range(v).is_none();
                    i32::from((property == vpiVector) ^ scalar_like)
                }
                vpiSize => var_size(v),
                _ => i32::from(info.signed),
            };
        }
        _ => {}
    }
    vpi_error(format!(
        "vpi_get: Unsupported property '{}', nothing will be returned",
        prop_name(property)
    ));
    vpiUndefined
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get64(_property: i32, _object: vpiHandle) -> i64 {
    unimp("vpi_get64");
    i64::from(vpiUndefined)
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get_str(property: i32, object: vpiHandle) -> *mut c_char {
    reset_error();
    // SAFETY: user handle.
    let Some(h) = (unsafe { cast(object) }) else {
        return std::ptr::null_mut();
    };
    let t = vpi::table();
    let s: Option<String> = match (property, &h.kind) {
        (vpiName, Kind::Scope(s)) => t.map(|t| last_component(&t.scopes[*s].name).to_owned()),
        (vpiFullName, Kind::Scope(s)) => t.map(|t| scope_fullname(&t.scopes[*s].name).to_owned()),
        (vpiDefName, Kind::Scope(s)) => t.map(|t| t.scopes[*s].defname.clone()),
        (vpiName, Kind::Var(v)) => t.map(|t| {
            let n = &t.vars[v.var].name;
            n.rsplit_once('.').map_or(n.clone(), |(_, m)| m.to_owned())
        }),
        (vpiFullName, Kind::Var(v)) => Some(var_fullname(v)),
        (vpiName | vpiFullName | vpiDefName, _) => Some(String::new()),
        (vpiType, _) => {
            let ty = vpi_get(vpiType, object);
            Some(obj_type_name(ty).to_owned())
        }
        (vpiConstType, Kind::Const(_)) => Some("vpiDecConst".to_owned()),
        (vpiConstType, Kind::Var(v)) => {
            let c = t.map_or(vpiUndefined, |t| param_const_type(&t.vars[v.var]));
            Some(
                match c {
                    vpiDecConst => "vpiDecConst",
                    vpiRealConst => "vpiRealConst",
                    vpiStringConst => "vpiStringConst",
                    _ => "*undefined*",
                }
                .to_owned(),
            )
        }
        _ => {
            vpi_warning(format!(
                "vpi_get_str: Unsupported type {}, nothing will be returned",
                prop_name(property)
            ));
            return std::ptr::null_mut();
        }
    };
    s.map_or(std::ptr::null_mut(), |s| intern(&s).cast_mut())
}

// ----- time -----

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get_time(object: vpiHandle, time_p: *mut SVpiTime) {
    reset_error();
    if time_p.is_null() {
        vpi_warning("vpi_get_time: Ignoring vpi_get_time with nullptr value pointer".into());
        return;
    }
    // SAFETY: caller-supplied struct.
    let tp = unsafe { &mut *time_p };
    if tp.type_ == vpiSimTime {
        let q = time_q();
        tp.low = q as u32;
        tp.high = (q >> 32) as u32;
        return;
    }
    if tp.type_ == vpiScaledRealTime {
        let mut d = time_q() as f64;
        if let Some(si) = scope_of(object) {
            let prec = with_ctx(|c| c.time_precision).unwrap_or(0);
            let unit = vpi::table().map_or(0, |t| i32::from(t.scopes[si].timeunit));
            d *= 10f64.powi(prec - unit);
        }
        tp.real = d;
        return;
    }
    vpi_error(format!("vpi_get_time: Unsupported type ({})", tp.type_));
}

// ----- values -----

/// The handle's value as a two-state word vector (X and Z read as 0).
fn words_of(b: &BitVec) -> Vec<u32> {
    let n = (b.width() as usize).div_ceil(32).max(1);
    let (val, unk) = (b.val_plane(), b.unk_plane());
    (0..n)
        .map(|i| {
            let w = val.get(i / 2).copied().unwrap_or(0) & !unk.get(i / 2).copied().unwrap_or(0);
            (w >> ((i % 2) * 32)) as u32
        })
        .collect()
}

fn bit_known(b: &BitVec, i: u32) -> bool {
    b.bit(i) == carcilator_rt::native::Bit::One
}

fn set_out_str(bytes: &[u8]) -> *mut c_char {
    OUT_STR.with(|o| {
        let mut o = o.borrow_mut();
        o.clear();
        o.extend_from_slice(bytes);
        o.push(0);
        o.as_mut_ptr().cast()
    })
}

fn format_ok(info: &vpi::VarInfo, fmt: i32, put: bool) -> bool {
    match info.kind {
        VarKind::Bits => match fmt {
            vpiVectorVal | vpiBinStrVal | vpiOctStrVal | vpiHexStrVal | vpiStringVal
            | vpiIntVal | vpiScalarVal | vpiSuppressVal => true,
            vpiDecStrVal => info.width <= 64,
            _ => false,
        },
        VarKind::Real => matches!(fmt, vpiRealVal | vpiSuppressVal),
        VarKind::Str => matches!(fmt, vpiStringVal | vpiSuppressVal) && !put,
        VarKind::Struct => false,
    }
}

/// `vl_vpi_get_value` (`verilated_vpi.cpp:3580-3700`).
fn get_value_bits(vh: &VarH, bits: &BitVec, valuep: &mut SVpiValue) -> bool {
    let w = vh.bit_w;
    let Some(t) = vpi::table() else { return false };
    let info = &t.vars[vh.var];
    match valuep.format {
        vpiSuppressVal => return true,
        vpiVectorVal => {
            let words = words_of(bits);
            let n = (w as usize).div_ceil(32).max(1);
            let ptr = OUT_VEC.with(|o| {
                let mut o = o.borrow_mut();
                o.clear();
                for i in 0..n {
                    let mut a = words.get(i).copied().unwrap_or(0);
                    if i == n - 1 && !w.is_multiple_of(32) {
                        a &= (1u32 << (w % 32)) - 1;
                    }
                    o.push(SVpiVecval { aval: a, bval: 0 });
                }
                o.as_mut_ptr()
            });
            valuep.value.vector = ptr;
        }
        vpiBinStrVal => {
            let s: Vec<u8> = (0..w)
                .rev()
                .map(|i| if bit_known(bits, i) { b'1' } else { b'0' })
                .collect();
            valuep.value.str_ = set_out_str(&s);
        }
        vpiOctStrVal => {
            let n = w.div_ceil(3);
            let s: Vec<u8> = (0..n)
                .rev()
                .map(|d| {
                    let mut v = 0u8;
                    for k in 0..3 {
                        let i = d * 3 + k;
                        if i < w && bit_known(bits, i) {
                            v |= 1 << k;
                        }
                    }
                    b'0' + v
                })
                .collect();
            valuep.value.str_ = set_out_str(&s);
        }
        vpiHexStrVal => {
            let n = (w + 3) >> 2;
            let s: Vec<u8> = (0..n)
                .rev()
                .map(|d| {
                    let mut v = 0u8;
                    for k in 0..4 {
                        let i = d * 4 + k;
                        if i < w && bit_known(bits, i) {
                            v |= 1 << k;
                        }
                    }
                    b"0123456789abcdef"[v as usize]
                })
                .collect();
            valuep.value.str_ = set_out_str(&s);
        }
        vpiDecStrVal => {
            let v = words_of(bits);
            let q = u64::from(v[0]) | v.get(1).map_or(0, |&x| u64::from(x) << 32);
            let q = if w < 64 { q & ((1u64 << w) - 1) } else { q };
            valuep.value.str_ = set_out_str(q.to_string().as_bytes());
        }
        vpiStringVal => {
            if info.kind == VarKind::Str {
                let bytes: Vec<u8> = (0..bits.width() / 8)
                    .rev()
                    .map(|i| bits.sel(i64::from(i) * 8, 8).low_u64() as u8)
                    .collect();
                valuep.value.str_ = set_out_str(&bytes);
            } else {
                let n = w.div_ceil(8);
                let s: Vec<u8> = (0..n)
                    .rev()
                    .map(|i| {
                        let c = bits.sel(i64::from(i) * 8, 8.min(w - i * 8)).low_u64() as u8;
                        if c == 0 { b' ' } else { c }
                    })
                    .collect();
                valuep.value.str_ = set_out_str(&s);
            }
        }
        vpiIntVal => {
            valuep.value.integer = words_of(bits)[0] as i32;
        }
        vpiRealVal => {
            valuep.value.real = f64::from_bits(bits.low_u64());
        }
        vpiScalarVal => {
            valuep.value.scalar = if bit_known(bits, 0) { vpi1 } else { vpi0 };
        }
        _ => return false,
    }
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get_value(object: vpiHandle, valuep: *mut SVpiValue) {
    reset_error();
    if valuep.is_null() {
        vpi_warning("vpi_get_value: Ignoring vpi_get_value with nullptr value pointer".into());
        return;
    }
    // SAFETY: caller-supplied struct.
    let vp = unsafe { &mut *valuep };
    // SAFETY: user handle.
    let Some(h) = (unsafe { cast(object) }) else {
        vpi_error(format!("vpi_get_value: Unsupported vpiHandle ({object:p})"));
        return;
    };
    match &mut h.kind {
        Kind::Var(v) => {
            let Some(t) = vpi::table() else { return };
            let info = &t.vars[v.var];
            if !format_ok(info, vp.format, false) {
                vpi_error(format!(
                    "vpi_get_value: Unsupported format ({}) for '{}'",
                    val_name(vp.format),
                    var_fullname(v)
                ));
                return;
            }
            if let Some(bits) = read_bits(v) {
                get_value_bits(v, &bits, vp);
            }
        }
        Kind::Const(n) => {
            if vp.format == vpiIntVal {
                vp.value.integer = *n;
            } else {
                vpi_error(format!(
                    "vpi_get_value: Unsupported format ({}) for constant",
                    val_name(vp.format)
                ));
            }
        }
        _ => vpi_error(format!("vpi_get_value: Unsupported vpiHandle ({object:p})")),
    }
}

/// Build the value to write from `valuep`, `None` if the format is unusable.
fn put_bits(vh: &VarH, info: &vpi::VarInfo, vp: &SVpiValue) -> Option<BitVec> {
    let w = vh.bit_w;
    // SAFETY: the caller set the union member matching `format`.
    unsafe {
        Some(match vp.format {
            vpiVectorVal => {
                let n = (w as usize).div_ceil(32).max(1);
                if vp.value.vector.is_null() {
                    return None;
                }
                let v = std::slice::from_raw_parts(vp.value.vector, n);
                let mut acc = BitVec::zero(w.max(32 * n as u32));
                for (i, e) in v.iter().enumerate() {
                    acc.set_slice(i as i64 * 32, &BitVec::from_u64(32, u64::from(e.aval)));
                }
                acc.resize(w)
            }
            vpiBinStrVal | vpiOctStrVal | vpiHexStrVal | vpiDecStrVal => {
                let s = cstr(vp.value.str_);
                let s = s.trim();
                let (radix, bpd) = match vp.format {
                    vpiBinStrVal => (2, 1),
                    vpiOctStrVal => (8, 3),
                    vpiHexStrVal => (16, 4),
                    _ => (10, 0),
                };
                if radix == 10 {
                    let q: u64 = s.parse().unwrap_or(0);
                    BitVec::from_u64(64, q).resize(w)
                } else {
                    let s = if radix == 16 {
                        s.strip_prefix("0x").or(s.strip_prefix("0X")).unwrap_or(s)
                    } else {
                        s
                    };
                    let mut acc = BitVec::zero(w);
                    let mut pos: i64 = 0;
                    for c in s.chars().rev() {
                        let d = if c == '_' {
                            continue;
                        } else {
                            c.to_digit(radix)
                        };
                        let d = d.unwrap_or_else(|| {
                            vpi_warning(format!(
                                "vpi_put_value: Non-{} character '{}' in '{}' as value {} for '{}'",
                                match radix {
                                    2 => "binary",
                                    8 => "octal",
                                    _ => "hex",
                                },
                                c,
                                s,
                                val_name(vp.format),
                                var_fullname(vh)
                            ));
                            0
                        });
                        if pos < i64::from(w) {
                            let take = (bpd as i64).min(i64::from(w) - pos) as u32;
                            acc.set_slice(pos, &BitVec::from_u64(take, u64::from(d)));
                        }
                        pos += i64::from(bpd);
                    }
                    acc
                }
            }
            vpiStringVal => {
                let s = cstr(vp.value.str_).into_bytes();
                let mut acc = BitVec::zero(w);
                for (k, &c) in s.iter().rev().enumerate() {
                    let pos = (k as i64) * 8;
                    if pos >= i64::from(w) {
                        break;
                    }
                    let take = 8.min(i64::from(w) - pos) as u32;
                    acc.set_slice(pos, &BitVec::from_u64(take, u64::from(c)));
                }
                acc
            }
            vpiIntVal => BitVec::from_i64(64, i64::from(vp.value.integer)).resize(w),
            vpiScalarVal => BitVec::from_u64(w, u64::from(vp.value.scalar == vpi1)),
            vpiRealVal => {
                if info.kind == VarKind::Real {
                    BitVec::from_u64(64, vp.value.real.to_bits())
                } else {
                    BitVec::from_i64(64, vp.value.real as i64).resize(w)
                }
            }
            _ => return None,
        })
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_put_value(
    object: vpiHandle,
    valuep: *mut SVpiValue,
    _time_p: *mut SVpiTime,
    flags: i32,
) -> vpiHandle {
    reset_error();
    if valuep.is_null() {
        vpi_warning("vpi_put_value: Ignoring vpi_put_value with nullptr value pointer".into());
        return std::ptr::null_mut();
    }
    // SAFETY: caller-supplied struct.
    let vp = unsafe { &*valuep };
    // SAFETY: user handle.
    let Some(h) = (unsafe { cast(object) }) else {
        vpi_error(format!("vpi_put_value: Unsupported vpiHandle ({object:p})"));
        return std::ptr::null_mut();
    };
    match &mut h.kind {
        Kind::Var(v) => {
            let Some(t) = vpi::table() else {
                return std::ptr::null_mut();
            };
            let info = &t.vars[v.var];
            if info.param {
                vpi_warning(format!(
                    "vpi_put_value: Ignoring vpi_put_value to vpiParameter '{}'",
                    var_fullname(v)
                ));
                return std::ptr::null_mut();
            }
            if info.readonly {
                vpi_error(format!(
                    "vpi_put_value was used on signal marked read-only, use public_flat_rw instead for '{}'",
                    var_fullname(v)
                ));
                return std::ptr::null_mut();
            }
            if flags & 0xff == vpiForceFlag || flags & 0xff == vpiReleaseFlag {
                let release = flags & 0xff == vpiReleaseFlag;
                let ok = if info.force.is_none() {
                    false
                } else if release {
                    force_bits(v, None)
                } else if !format_ok(info, vp.format, true) || vp.format == vpiSuppressVal {
                    false
                } else if let Some(bits) = put_bits(v, info, vp) {
                    force_bits(v, Some(&bits))
                } else {
                    false
                };
                if !ok {
                    // `verilated_vpi.cpp:3793`; here also a variable that cannot be forced from
                    // VPI (a net, port, array or real).
                    vpi_error_at_nowhere(format!(
                        "vpi_put_value used with {} on non-forceable signal '{}'",
                        if release {
                            "vpiReleaseFlag"
                        } else {
                            "vpiForceFlag"
                        },
                        var_fullname(v)
                    ));
                }
                return std::ptr::null_mut();
            }
            if !format_ok(info, vp.format, true) {
                vpi_error(format!(
                    "vpi_put_value: Unsupported format ({}) for '{}'",
                    val_name(vp.format),
                    var_fullname(v)
                ));
                return std::ptr::null_mut();
            }
            if vp.format == vpiSuppressVal {
                return std::ptr::null_mut();
            }
            if flags & 0xfff == vpiInertialDelay {
                // `VerilatedVpiPutHolder`: copy the value; `doInertialPuts` applies it later.
                let words = match info.width {
                    0..=32 => 1,
                    33..=64 => 2,
                    w => w.div_ceil(32) as usize,
                };
                let mut hold = Held {
                    var: new_handle(Kind::Var(v.clone())),
                    format: vp.format,
                    scalar: 0,
                    real: 0.0,
                    text: None,
                    vec: Vec::new(),
                };
                // SAFETY: the union member read matches the format, as the caller promised.
                unsafe {
                    match vp.format {
                        vpiBinStrVal | vpiOctStrVal | vpiDecStrVal | vpiHexStrVal
                        | vpiStringVal => {
                            if !vp.value.str_.is_null() {
                                hold.text =
                                    Some(std::ffi::CStr::from_ptr(vp.value.str_).to_owned());
                            }
                        }
                        vpiScalarVal | vpiIntVal => hold.scalar = vp.value.integer,
                        vpiRealVal => hold.real = vp.value.real,
                        vpiVectorVal => {
                            if !vp.value.vector.is_null() {
                                hold.vec =
                                    std::slice::from_raw_parts(vp.value.vector, words).to_vec();
                            }
                        }
                        _ => {
                            vpi_warning(format!(
                                "vpi_put_value: Unsupported p_vpi_value as requested for '{}' with vpiInertialDelay",
                                var_fullname(v)
                            ));
                            return std::ptr::null_mut();
                        }
                    }
                }
                INERTIAL.with(|i| i.borrow_mut().push(hold));
                return object;
            }
            crate::shim::set_eval_needed();
            if let Some(bits) = put_bits(v, info, vp) {
                write_bits(v, &bits);
            }
        }
        Kind::Const(_) => {
            vpi_warning("vpi_put_value: Ignoring vpi_put_value to vpiConstant '<null>'".into());
        }
        _ => vpi_error(format!("vpi_put_value: Unsupported vpiHandle ({object:p})")),
    }
    std::ptr::null_mut()
}

// ----- callbacks -----

#[unsafe(no_mangle)]
pub extern "C" fn vpi_register_cb(cb_data_p: *mut SCbData) -> vpiHandle {
    reset_error();
    if cb_data_p.is_null() {
        vpi_warning("vpi_register_cb: VPI callback data pointer is null".into());
        return std::ptr::null_mut();
    }
    // SAFETY: caller-supplied struct; copied, as Verilator does.
    let mut data = unsafe { *cb_data_p };
    let reason = data.reason;
    // `VerilatedVpiCbHolder`: a value-change callback gets its own copy of the variable handle
    // (its previous value taken now); every other reason has no object.
    if reason == cbValueChange {
        if let Some(v) = var_of(data.obj) {
            let mut c = v.clone();
            c.prev = read_bits(&c);
            data.obj = new_handle(Kind::Var(Box::new(c)));
        }
    } else {
        data.obj = std::ptr::null_mut();
    }
    match reason {
        cbAfterDelay | cbAtEndOfSimTime | cbAtStartOfSimTime | cbReadOnlySynch
        | cbReadWriteSynch => {
            let abs = reason == cbAtStartOfSimTime || reason == cbAtEndOfSimTime;
            let now = time_q();
            let mut abstime = 0;
            if !data.time.is_null() {
                // SAFETY: caller's time struct.
                let t = unsafe { &*data.time };
                let q = (u64::from(t.high) << 32) | u64::from(t.low);
                abstime = if abs { q } else { now + q };
            }
            let id = next_id();
            let h = new_handle(Kind::Cb {
                id,
                time: abstime,
                reason,
            });
            if abstime <= now {
                cb_current_add(id, data);
            } else {
                cb_future_add(id, data, abstime);
            }
            h
        }
        cbNextSimTime => {
            let id = next_id();
            let h = new_handle(Kind::Cb {
                id,
                time: 0,
                reason,
            });
            cb_next_add(id, data, time_q());
            h
        }
        cbEndOfSimulation
        | cbEnterInteractive
        | cbExitInteractive
        | cbInteractiveScopeChange
        | cbPLIError
        | cbStartOfSimulation
        | cbValueChange => {
            let id = next_id();
            let h = new_handle(Kind::Cb {
                id,
                time: 0,
                reason,
            });
            if reason == cbValueChange
                && let Some(v) = var_of(data.obj)
                && v.prev.is_none()
            {
                v.prev = read_bits(v);
            }
            cb_current_add(id, data);
            h
        }
        _ => {
            vpi_warning(format!(
                "vpi_register_cb: Unsupported callback type '{}'",
                cb_name(reason)
            ));
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_remove_cb(cb_obj: vpiHandle) -> i32 {
    reset_error();
    // SAFETY: user handle.
    let Some(h) = (unsafe { cast(cb_obj) }) else {
        return 0;
    };
    if let Kind::Cb { id, time, reason } = h.kind {
        cb_reason_remove(id, reason, time);
        release(cb_obj);
        return 1;
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get_cb_info(_object: vpiHandle, _cb: *mut SCbData) {
    unimp("vpi_get_cb_info");
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_register_systf(_d: *mut c_void) -> vpiHandle {
    unimp("vpi_register_systf");
    std::ptr::null_mut()
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get_systf_info(_object: vpiHandle, _d: *mut c_void) {
    unimp("vpi_get_systf_info");
}

/// `VL_VPI_UNIMP_` for the C shim's variadic stubs.
#[unsafe(no_mangle)]
pub extern "C" fn carc_vpi_unimp(name: *const c_char) {
    // SAFETY: a NUL-terminated name from `shim.c`.
    unimp(&unsafe { cstr(name) });
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get_delays(_object: vpiHandle, _delay: *mut c_void) {
    unimp("vpi_get_delays");
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_put_delays(_object: vpiHandle, _delay: *mut c_void) {
    unimp("vpi_put_delays");
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_mcd_name(_mcd: u32) -> *mut c_char {
    unimp("vpi_mcd_name");
    std::ptr::null_mut()
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_compare_objects(_a: vpiHandle, _b: vpiHandle) -> i32 {
    unimp("vpi_compare_objects");
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get_data(_id: i32, _loc: *mut c_char, _n: i32) -> i32 {
    unimp("vpi_get_data");
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_put_data(_id: i32, _loc: *mut c_char, _n: i32) -> i32 {
    unimp("vpi_put_data");
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get_userdata(_object: vpiHandle) -> *mut c_void {
    unimp("vpi_get_userdata");
    std::ptr::null_mut()
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_put_userdata(_object: vpiHandle, _data: *mut c_void) -> i32 {
    unimp("vpi_put_userdata");
    0
}

// ----- release, errors, info -----

/// `vpi_release_handle` (`verilated_vpi.cpp:~4850`).
#[unsafe(no_mangle)]
pub extern "C" fn vpi_release_handle(object: vpiHandle) -> i32 {
    reset_error();
    if object.is_null() {
        return 0;
    }
    // SAFETY: Verilator also dereferences whatever it is given.
    if unsafe { cast(object) }.is_none() {
        fatal(
            "verilated_vpi.cpp",
            0,
            "vpi_release_handle() called on same object twice, or on non-Verilator VPI object",
        );
        return 0;
    }
    release(object);
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_free_object(object: vpiHandle) -> i32 {
    vpi_release_handle(object)
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_chk_error(info: *mut SVpiErrorInfo) -> i32 {
    match get_error() {
        Some(e) => {
            let level = e.level;
            if !info.is_null() {
                // SAFETY: caller-supplied struct.
                unsafe { *info = e };
            }
            level
        }
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get_vlog_info(info: *mut SVpiVlogInfo) -> i32 {
    reset_error();
    if info.is_null() {
        return 0;
    }
    let mut args = with_ctx(|c| c.command_args.clone()).unwrap_or_default();
    if args.is_empty() {
        // `argv[0]` is the program, as `Verilated::commandArgs` keeps it.
        args.push(
            std::env::current_exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "carcilator".into()),
        );
    }
    ARGV.with(|a| {
        let mut a = a.borrow_mut();
        a.0 = args
            .iter()
            .map(|s| CString::new(s.replace('\0', "")).unwrap_or_default())
            .collect();
        a.1 = a.0.iter().map(|s| s.as_ptr().cast_mut()).collect();
        a.1.push(std::ptr::null_mut());
        // SAFETY: caller-supplied struct; the argv storage lives in this thread-local.
        unsafe {
            (*info).argc = args.len() as i32;
            (*info).argv = a.1.as_mut_ptr();
            (*info).product = c"Verilator".as_ptr().cast_mut();
            (*info).version = c"5.053".as_ptr().cast_mut();
        }
    });
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_flush() -> i32 {
    with_ctx(|c| c.flush());
    0
}

thread_local! {
    static MCD: RefCell<Vec<Option<std::fs::File>>> = const { RefCell::new(Vec::new()) };
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_mcd_open(name: *mut c_char) -> u32 {
    // SAFETY: C string from the caller.
    let n = unsafe { cstr(name) };
    match std::fs::File::create(n) {
        Ok(f) => MCD.with(|m| {
            let mut m = m.borrow_mut();
            m.push(Some(f));
            (m.len() as u32) + 1
        }),
        Err(_) => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_mcd_close(mcd: u32) -> u32 {
    MCD.with(|m| {
        if let Some(e) = m.borrow_mut().get_mut((mcd as usize).wrapping_sub(2)) {
            *e = None;
        }
    });
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_mcd_flush(mcd: u32) -> i32 {
    use std::io::Write;
    if mcd == 1 {
        return vpi_flush();
    }
    MCD.with(|m| {
        if let Some(Some(f)) = m.borrow_mut().get_mut((mcd as usize).wrapping_sub(2)) {
            let _ = f.flush();
        }
    });
    0
}

/// Called by the C shim for `vpi_printf` (`VL_VPRINTF`).
#[unsafe(no_mangle)]
pub extern "C" fn carc_vpi_print(text: *const c_char) -> i32 {
    // SAFETY: NUL-terminated by the shim.
    let s = unsafe { cstr(text) };
    print(&s);
    s.len() as i32
}

/// Called by the C shim for `vpi_mcd_printf`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_vpi_mcd_print(mcd: u32, text: *const c_char) -> i32 {
    use std::io::Write;
    // SAFETY: NUL-terminated by the shim.
    let s = unsafe { cstr(text) };
    if mcd & 1 != 0 || mcd == 0 {
        print(&s);
    }
    MCD.with(|m| {
        if let Some(Some(f)) = m.borrow_mut().get_mut((mcd as usize).wrapping_sub(2)) {
            let _ = f.write_all(s.as_bytes());
        }
    });
    s.len() as i32
}

/// `vpi_control` (`verilated_vpi.cpp:4908-4927`).
#[unsafe(no_mangle)]
pub extern "C" fn carc_vpi_control_impl(op: i32) -> i32 {
    reset_error();
    match op {
        vpiFinish => {
            with_ctx(|c| c.finish(FileLine::new("", 0)));
            1
        }
        vpiStop => {
            with_ctx(|c| c.stop(FileLine::new("", 0)));
            1
        }
        _ => {
            vpi_warning(format!(
                "vpi_control: Unsupported type {}, ignoring",
                prop_name(op)
            ));
            0
        }
    }
}
