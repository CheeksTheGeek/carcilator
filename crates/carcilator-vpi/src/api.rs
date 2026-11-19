// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The exported `vpi_*` C functions (`verilated_vpi.cpp:2545-4930`).
#![allow(
    non_snake_case,
    non_upper_case_globals,
    clippy::not_unsafe_ptr_arg_deref
)]

use crate::core::*;
use crate::ffi::*;
use crate::names::{cb_name, const_type_name, method_name, obj_type_name, prop_name, val_name};
use crate::value::{self, Delay, Format, Value, Vecval, VpiError};
use carcilator_rt::FileLine;
use carcilator_rt::native::bitvec::BitVec;
use carcilator_rt::native::vpi::{self, Dir, VarKind};
use std::cell::RefCell;
use std::ffi::{CString, c_char, c_void};

thread_local! {
    static OUT_STR: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUT_TIME: RefCell<SVpiTime> = const { RefCell::new(SVpiTime { type_: 0, high: 0, low: 0, real: 0.0 }) };
    static OUT_VEC: RefCell<Vec<SVpiVecval>> = const { RefCell::new(Vec::new()) };
    /// The result of the last `vpi_get_value_array` (8-byte aligned, like `t_out_data`).
    static OUT_ARR: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    static ARGV: RefCell<(Vec<CString>, Vec<*mut c_char>)> = const { RefCell::new((Vec::new(), Vec::new())) };
}

/// `CARC_VPI_TRACE=1` prints each call of the object-model routines to stderr (debugging aid for
/// VPI clients such as cocotb).
fn trace(f: &str, a: i64, h: vpiHandle) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("CARC_VPI_TRACE").is_some()) {
        // SAFETY: user handle.
        let what = match unsafe { cast(h) }.map(|x| &x.kind) {
            Some(Kind::Scope(s)) => {
                vpi::table().map_or("?".into(), |t| format!("scope {}", t.scopes[*s].name))
            }
            Some(Kind::Var(v)) => format!("var {}", var_fullname(v)),
            Some(Kind::GenArr { base, .. }) => format!("genarr {base}"),
            Some(_) => "other".into(),
            None => "null".into(),
        };
        eprintln!("VPI {f}({a}, {what})");
    }
}

/// `VerilatedVpi::doInertialPuts`.
pub fn do_inertial_puts() {
    crate::value::do_inertial_puts();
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
        vpi_get_value_array as *const () as usize,
        vpi_put_value_array as *const () as usize,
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
        carc_vpi_handle_multi as *const () as usize,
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

/// A user system call argument that is a public variable is that variable: a temporary handle
/// of it for the property, value and handle routines (the caller releases it).
fn arg_as_var(object: vpiHandle) -> Option<vpiHandle> {
    // SAFETY: user handle.
    let Some(Kind::Arg { site, idx }) = unsafe { cast(object) }.map(|h| &h.kind) else {
        return None;
    };
    let vh = crate::systf::arg_var(*site, *idx)?;
    Some(new_handle(Kind::Var(Box::new(vh))))
}

/// `vpi_get_value` of a `w`-bit value that has no variable behind it (a call argument or the
/// value of a call).
fn store_bits(bits: &BitVec, w: u32, vp: &mut SVpiValue) {
    if vp.format == vpiObjTypeVal {
        vp.format = if w <= 32 { vpiIntVal } else { vpiVectorVal };
    }
    match Format::from_vpi(vp.format) {
        Some(Format::Real) => {
            let x = bits.to_i64(false).unwrap_or(0);
            vp.value.real = x as f64;
        }
        Some(f) => store_value(value::bits_to_value_w(w, VarKind::Bits, bits, f), vp),
        None => vpi_error(format!(
            "vpi_get_value: Unsupported format ({})",
            val_name(vp.format)
        )),
    }
}

// ----- name lookup -----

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

/// `vpi_handle_by_name` (`verilated_vpi.cpp:2873-3036`); the lookup is `core::lookup`.
#[unsafe(no_mangle)]
pub extern "C" fn vpi_handle_by_name(namep: *mut c_char, scope: vpiHandle) -> vpiHandle {
    reset_error();
    if namep.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: C string from the caller.
    let name = unsafe { cstr(namep) };
    trace(&format!("vpi_handle_by_name {name}"), 0, scope);
    let within = if let Some(sv) = var_of(scope) {
        Within::Struct(sv)
    } else if let Some(si) = scope_of(scope) {
        Within::Scope(si)
    } else {
        Within::Root
    };
    match lookup(&name, within) {
        Some(Found::Scope(si)) => scope_handle(si),
        Some(Found::GenArr(parent, base)) => new_handle(Kind::GenArr { parent, base }),
        Some(Found::Obj(obj, scope)) => new_handle(Kind::Obj { obj, scope }),
        Some(Found::Var(vh)) => new_handle(Kind::Var(Box::new(vh))),
        None => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_handle_by_index(object: vpiHandle, indx: i32) -> vpiHandle {
    reset_error();
    trace("vpi_handle_by_index", i64::from(indx), object);
    // SAFETY: user handle.
    if let Some(Kind::GenArr { parent, base }) = unsafe { cast(object) }.map(|h| &h.kind) {
        let Some(t) = vpi::table() else {
            return std::ptr::null_mut();
        };
        let want = format!("{}.{}[{}]", t.scopes[*parent].name, base, indx);
        return scope_find(&want).map_or(std::ptr::null_mut(), scope_handle);
    }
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
    trace("vpi_handle", i64::from(ty), object);
    // SAFETY: user handle.
    let kind = unsafe { cast(object) }.map(|h| &mut h.kind);
    if lrm()
        && let Some(r) = crate::meta::handle(ty, kind.as_deref())
    {
        return r;
    }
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
                Some(Kind::GenArr { parent, base }) if lrm() => array_range(*parent, base),
                _ => {
                    return warn(if ty == vpiLeftRange {
                        "vpiLeftRange"
                    } else {
                        "vpiRightRange"
                    });
                }
            };
            match r {
                // An empty range (a dynamic dimension) has no bounds (37.22 detail 2).
                Some((l, _)) if l == i32::MIN => std::ptr::null_mut(),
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
        vpiSysTfCall if object.is_null() && lrm() => {
            crate::systf::current().map_or(std::ptr::null_mut(), |s| new_handle(Kind::SysTf(s)))
        }
        vpiUserSystf if matches!(kind, Some(Kind::SysTf(_))) && lrm() => match kind {
            Some(Kind::SysTf(s)) => crate::systf::reg_of_site(*s)
                .map_or(std::ptr::null_mut(), |r| new_handle(Kind::UserSystf(r))),
            _ => std::ptr::null_mut(),
        },
        vpiScope if matches!(kind, Some(Kind::SysTf(_) | Kind::Arg { .. })) => {
            let Some(Kind::SysTf(site) | Kind::Arg { site, .. }) = kind else {
                return std::ptr::null_mut();
            };
            crate::systf::scope(*site).map_or(std::ptr::null_mut(), scope_handle)
        }
        vpiHighConn if lrm() => match kind {
            Some(Kind::Port(vi)) => vpi::table()
                .and_then(|t| {
                    let v = &t.vars[*vi];
                    let child = &t.scopes[v.scope].name;
                    let key = &t
                        .conns
                        .iter()
                        .find(|(n, p, _)| n == child && *p == v.name)?
                        .2;
                    if let Some(c) = key.strip_prefix('=') {
                        return Some(new_handle(Kind::Const(c.parse().ok()?)));
                    }
                    let parent = scope_parent(v.scope)?;
                    match lookup(key, Within::Scope(parent))? {
                        Found::Var(vh) => Some(new_handle(Kind::Var(Box::new(vh)))),
                        _ => None,
                    }
                })
                .unwrap_or(std::ptr::null_mut()),
            _ => std::ptr::null_mut(),
        },
        vpiLowConn => match kind {
            Some(Kind::Port(vi)) => var_handle(*vi).unwrap_or(std::ptr::null_mut()),
            _ => std::ptr::null_mut(),
        },
        vpiScope => match kind {
            Some(Kind::Port(vi) | Kind::IoDecl(vi)) => {
                vpi::table().map_or(std::ptr::null_mut(), |t| scope_handle(t.vars[*vi].scope))
            }
            Some(Kind::Var(v)) => {
                vpi::table().map_or(std::ptr::null_mut(), |t| scope_handle(t.vars[v.var].scope))
            }
            Some(Kind::Scope(s)) => scope_parent(*s).map_or(std::ptr::null_mut(), scope_handle),
            Some(Kind::GenArr { parent, .. }) => scope_handle(*parent),
            _ => std::ptr::null_mut(),
        },
        vpiModule => {
            let from = match kind {
                Some(Kind::Var(v)) => vpi::table().map(|t| t.vars[v.var].scope),
                Some(Kind::Scope(s)) => Some(*s),
                Some(Kind::GenArr { parent, .. }) => Some(*parent),
                _ => None,
            };
            from.and_then(enclosing_module)
                .map_or(std::ptr::null_mut(), scope_handle)
        }
        vpiParent => match kind {
            Some(Kind::Port(vi)) if lrm() => {
                vpi::table().map_or(std::ptr::null_mut(), |t| scope_handle(t.vars[*vi].scope))
            }
            Some(Kind::Var(v)) => var_handle(v.var).unwrap_or(std::ptr::null_mut()),
            Some(Kind::Scope(s)) => {
                let t = vpi::table();
                let name = t.as_ref().map(|t| t.scopes[*s].name.clone());
                match (name, scope_parent(*s)) {
                    (Some(n), Some(p)) => match gen_index(last_component(&n)) {
                        Some((b, _)) => new_handle(Kind::GenArr {
                            parent: p,
                            base: b.to_owned(),
                        }),
                        None => scope_handle(p),
                    },
                    _ => std::ptr::null_mut(),
                }
            }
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
    trace("vpi_iterate", i64::from(ty), object);
    let Some(t) = vpi::table() else {
        return std::ptr::null_mut();
    };
    // SAFETY: user handle.
    let kind = unsafe { cast(object) }.map(|h| &mut h.kind);
    if lrm()
        && let Some(r) = crate::meta::iterate(ty, kind.as_deref())
    {
        return r;
    }
    if ty == vpiTimeQueue && object.is_null() && lrm() {
        // 37.81: the future times with queued events, increasing; NULL when none is left.
        let now = time_q();
        let items: Vec<u64> = vpi::queued_times()
            .into_iter()
            .filter(|&t| t > now)
            .collect();
        return if items.is_empty() {
            std::ptr::null_mut()
        } else {
            new_handle(Kind::TimeIter { items, pos: 0 })
        };
    }
    match ty {
        vpiRange if matches!(kind, Some(Kind::GenArr { .. })) => {
            let Some(Kind::GenArr { parent, base }) = kind else {
                return std::ptr::null_mut();
            };
            let Some(r) = array_range(*parent, base) else {
                return std::ptr::null_mut();
            };
            new_handle(Kind::RangeIter {
                dims: vec![r],
                pos: 0,
            })
        }
        vpiRange => {
            let Some(Kind::Var(v)) = kind else {
                return std::ptr::null_mut();
            };
            new_handle(Kind::RangeIter {
                dims: range_dims(v),
                pos: 0,
            })
        }
        vpiArgument if lrm() => {
            let Some(Kind::SysTf(site)) = kind else {
                return std::ptr::null_mut();
            };
            if crate::systf::nargs(*site) == 0 {
                return std::ptr::null_mut();
            }
            new_handle(Kind::ArgIter {
                site: *site,
                pos: 0,
            })
        }
        vpiElement if lrm() => {
            // One packed dimension at a time (37.18 detail 3).
            let Some(Kind::Var(v)) = kind else {
                return std::ptr::null_mut();
            };
            let var = &t.vars[v.var];
            if !matches!(var.vkind, 12 | 13) || v.n_idx < var.unpacked.len() {
                return std::ptr::null_mut();
            }
            let Some(&(l, r)) = var.packed.get(v.n_idx - var.unpacked.len()) else {
                return std::ptr::null_mut();
            };
            let idx: Vec<i32> = if l >= r {
                (r..=l).rev().collect()
            } else {
                (l..=r).collect()
            };
            new_handle(Kind::RegIter {
                base: v.clone(),
                tuples: idx.into_iter().map(|i| vec![i]).collect(),
                pos: 0,
            })
        }
        vpiMember => {
            let Some(Kind::Var(v)) = kind else {
                return std::ptr::null_mut();
            };
            let items = struct_members(v.var);
            if items.is_empty() {
                return std::ptr::null_mut();
            }
            new_handle(Kind::VarIter { items, pos: 0 })
        }
        vpiReg => match kind {
            Some(Kind::Var(v)) => {
                let tuples = element_tuples(v);
                new_handle(Kind::RegIter {
                    base: v.clone(),
                    tuples,
                    pos: 0,
                })
            }
            Some(Kind::Scope(s)) => {
                // Verilator's `vpiReg` iteration walks every variable of the scope.
                let items = if lrm() {
                    scope_vars_of(*s, vpiReg)
                } else {
                    scope_vars(*s)
                };
                if items.is_empty() {
                    return std::ptr::null_mut();
                }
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
        vpiTaskFunc | vpiTask | vpiFunction | vpiClockingBlock | vpiNamedBegin | vpiNamedFork
            if lrm() && matches!(kind, Some(Kind::Scope(_))) =>
        {
            let Some(Kind::Scope(s)) = kind else {
                return std::ptr::null_mut();
            };
            let items: Vec<usize> = scope_children(Some(*s))
                .into_iter()
                .filter(|&c| {
                    t.scopes[c].kind == vpi::ScopeKind::Block && {
                        let ct = scope_type(&t, c);
                        ct == ty || (ty == vpiTaskFunc && (ct == vpiTask || ct == vpiFunction))
                    }
                })
                .collect();
            if items.is_empty() {
                return std::ptr::null_mut();
            }
            new_handle(Kind::ScopeIter { items, pos: 0 })
        }
        vpiProgram if lrm() && matches!(kind, Some(Kind::Scope(_))) => {
            let Some(Kind::Scope(s)) = kind else {
                return std::ptr::null_mut();
            };
            let items: Vec<usize> = scope_children(Some(*s))
                .into_iter()
                .filter(|&c| scope_type(&t, c) == vpiProgram)
                .collect();
            if items.is_empty() {
                return std::ptr::null_mut();
            }
            new_handle(Kind::ScopeIter { items, pos: 0 })
        }
        vpiModuleArray | vpiInterfaceArray | vpiInstanceArray if lrm() => {
            let Some(Kind::Scope(s)) = kind else {
                return std::ptr::null_mut();
            };
            let items: Vec<MixItem> = inst_arrays(*s)
                .into_iter()
                .filter(|m| match m {
                    MixItem::Arr(p, b) => ty == vpiInstanceArray || arr_type(*p, b) == ty,
                    MixItem::Scope(_) => false,
                })
                .collect();
            if items.is_empty() {
                return std::ptr::null_mut();
            }
            new_handle(Kind::MixIter { items, pos: 0 })
        }
        vpiModule | vpiInterface | vpiInstance
            if lrm() && matches!(kind, Some(Kind::GenArr { .. })) =>
        {
            let Some(Kind::GenArr { parent, base }) = kind else {
                return std::ptr::null_mut();
            };
            let items = gen_array_scopes(*parent, base);
            if items.is_empty() {
                return std::ptr::null_mut();
            }
            new_handle(Kind::ScopeIter { items, pos: 0 })
        }
        vpiGenScopeArray if lrm() => {
            let Some(Kind::Scope(s)) = kind else {
                return std::ptr::null_mut();
            };
            let items = gen_arrays(*s);
            if items.is_empty() {
                return std::ptr::null_mut();
            }
            new_handle(Kind::MixIter { items, pos: 0 })
        }
        vpiGenScope if lrm() => {
            let items: Vec<usize> = match kind {
                Some(Kind::GenArr { parent, base }) => gen_array_scopes(*parent, base),
                Some(Kind::Scope(s)) => plain_children(*s)
                    .into_iter()
                    .filter(|&c| t.scopes[c].kind == vpi::ScopeKind::Other)
                    .collect(),
                _ => return std::ptr::null_mut(),
            };
            if items.is_empty() {
                return std::ptr::null_mut();
            }
            new_handle(Kind::ScopeIter { items, pos: 0 })
        }
        vpiInternalScope if lrm() && matches!(kind, Some(Kind::Scope(_))) => {
            let Some(Kind::Scope(s)) = kind else {
                return std::ptr::null_mut();
            };
            let mut items: Vec<MixItem> =
                plain_children(*s).into_iter().map(MixItem::Scope).collect();
            items.extend(gen_arrays(*s));
            items.extend(inst_arrays(*s));
            // Not in the LRM diagram (37.85 lists the array only): the elements of each generate
            // scope array follow it as `gen[i]` scopes. cocotb's VpiImpl finds the elements of a
            // generate array (`for g in dut.gen`) by scanning the parent's internal scopes for
            // such names (its pseudo-region logic), as it does with Verilator's flat scopes.
            for c in scope_children(Some(*s)) {
                if t.scopes[c].kind == vpi::ScopeKind::Other
                    && gen_index(last_component(&t.scopes[c].name)).is_some()
                {
                    items.push(MixItem::Scope(c));
                }
            }
            new_handle(Kind::MixIter { items, pos: 0 })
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
                    ) && !(lrm() && ty == vpiModule && scope_type(&t, i) == vpiProgram)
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
        vpiNet | vpiNetArray | vpiRegArray | vpiVariables | vpiIntVar | vpiIntegerVar
        | vpiByteVar | vpiShortIntVar | vpiLongIntVar | vpiTimeVar | vpiEnumVar | vpiBitVar
        | vpiRealVar | vpiStringVar | vpiStructVar
            if lrm() =>
        {
            match kind {
                Some(Kind::Scope(s)) => {
                    let items = scope_vars_of(*s, ty);
                    if items.is_empty() {
                        return std::ptr::null_mut();
                    }
                    new_handle(Kind::VarIter { items, pos: 0 })
                }
                _ => std::ptr::null_mut(),
            }
        }
        vpiIODecl if lrm() => {
            let Some(Kind::Scope(s)) = kind else {
                return std::ptr::null_mut();
            };
            let items = scope_ports(*s);
            if items.is_empty() {
                return std::ptr::null_mut();
            }
            new_handle(Kind::IoIter { items, pos: 0 })
        }
        // 37.37: the ports of an intermodule path, driver first.
        vpiPort if lrm() && matches!(kind, Some(Kind::InterPath(_))) => {
            let Some(Kind::InterPath(ports)) = kind else {
                return std::ptr::null_mut();
            };
            new_handle(Kind::PortIter {
                scope: t.vars[ports[0]].scope,
                items: ports.iter().map(|&v| PortRef::Var(v)).collect(),
                pos: 0,
            })
        }
        vpiPort if lrm() => {
            let Some(Kind::Scope(s)) = kind else {
                return std::ptr::null_mut();
            };
            let items = scope_port_list(*s);
            if items.is_empty() {
                return std::ptr::null_mut();
            }
            new_handle(Kind::PortIter {
                scope: *s,
                items,
                pos: 0,
            })
        }
        vpiParameter => {
            if let Some(Kind::Scope(s)) = kind {
                new_handle(Kind::VarIter {
                    items: scope_params(*s),
                    pos: 0,
                })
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
    trace("vpi_scan", 0, object);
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
        Kind::TimeIter { items, pos } => items.get(*pos).map(|&t| {
            *pos += 1;
            new_handle(Kind::TimeQ(t))
        }),
        Kind::PortIter { scope, items, pos } => items.get(*pos).map(|&v| {
            *pos += 1;
            match v {
                PortRef::Var(v) => new_handle(Kind::Port(v)),
                PortRef::Obj(obj) => new_handle(Kind::Obj { obj, scope: *scope }),
            }
        }),
        Kind::IoIter { items, pos } => items.get(*pos).map(|&v| {
            *pos += 1;
            new_handle(Kind::IoDecl(v))
        }),
        Kind::ArgIter { site, pos } => (*pos < crate::systf::nargs(*site)).then(|| {
            *pos += 1;
            new_handle(Kind::Arg {
                site: *site,
                idx: *pos - 1,
            })
        }),
        Kind::ObjIter { items, pos } => crate::meta::scan(items, pos),
        Kind::MixIter { items, pos } => items.get(*pos).cloned().map(|m| {
            *pos += 1;
            match m {
                MixItem::Scope(s) => scope_handle(s),
                MixItem::Arr(parent, base) => new_handle(Kind::GenArr { parent, base }),
            }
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
    trace("vpi_get", i64::from(property), object);
    if let Some(t) = arg_as_var(object) {
        let r = vpi_get(property, t);
        release(t);
        return r;
    }
    // SAFETY: user handle.
    let kind = unsafe { cast(object) }.map(|h| &mut h.kind);
    if let Some(k) = kind.as_deref()
        && matches!(k, Kind::Obj { .. })
    {
        return crate::meta::get(property, k).unwrap_or_else(|| unsupported_prop(property));
    }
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
                Some(Kind::Scope(s)) => vpi::table().map_or(vpiUndefined, |t| scope_type(&t, *s)),
                Some(Kind::Var(v)) => var_type(v),
                Some(Kind::GenArr { parent, base }) => arr_type(*parent, base),
                Some(Kind::Port(_)) => vpiPort,
                Some(Kind::IoDecl(_)) => vpiIODecl,
                Some(Kind::Const(_)) => vpiConstant,
                Some(Kind::SysTf(s)) => {
                    if crate::systf::is_func(*s) {
                        vpiSysFuncCall
                    } else {
                        vpiSysTaskCall
                    }
                }
                Some(Kind::Arg { site, idx }) => {
                    if crate::systf::arg_const(*site, *idx) {
                        vpiConstant
                    } else {
                        vpiOperation
                    }
                }
                Some(Kind::UserSystf(_)) => vpiUserSystf,
                Some(Kind::InterPath(_)) => vpiInterModPath,
                Some(Kind::Cb { .. } | Kind::ACb(_)) => vpiCallback,
                Some(Kind::TimeQ(_)) => vpiTimeQueue,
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
            // A packed struct, union, or packed array of them (37.26, 37.18).
            if let Some(Kind::Var(v)) = &kind
                && lrm()
                && vpi::table().is_some_and(|t| matches!(t.vars[v.var].vkind, 10..=13))
            {
                return 1;
            }
            return unsupported_prop(property);
        }
        vpiPortIndex => {
            if let Some(Kind::Port(vi)) = &kind
                && let Some(t) = vpi::table()
            {
                let sc = t.vars[*vi].scope;
                return scope_port_list(sc)
                    .iter()
                    .position(|x| *x == PortRef::Var(*vi))
                    .map_or(0, |p| p as i32);
            }
        }
        vpiLocalParam if lrm() => {
            return match &kind {
                Some(Kind::Var(v)) => vpi::table().map_or(vpiUndefined, |t| {
                    if t.vars[v.var].param {
                        i32::from(t.local_params.contains(&v.var))
                    } else {
                        vpiUndefined
                    }
                }),
                _ => vpiUndefined,
            };
        }
        vpiPortType if matches!(kind, Some(Kind::Port(_))) && lrm() => return vpiPort,
        vpiConnByName | vpiExplicitName if matches!(kind, Some(Kind::Port(_))) && lrm() => {
            let Some(Kind::Port(vi)) = &kind else {
                return 0;
            };
            return vpi::table().map_or(0, |t| {
                crate::meta::port_flag(&t, property, t.vars[*vi].scope, &t.vars[*vi].name)
            });
        }
        vpiDirection | vpiScalar | vpiVector | vpiSize | vpiSigned
            if matches!(kind, Some(Kind::Port(_) | Kind::IoDecl(_))) =>
        {
            let Some(Kind::Port(vi) | Kind::IoDecl(vi)) = &kind else {
                return vpiUndefined;
            };
            let Some(vh) = var_h(*vi) else {
                return vpiUndefined;
            };
            return vpi_get_var_prop(property, &vh);
        }
        vpiSize if matches!(kind, Some(Kind::Arg { .. } | Kind::SysTf(_))) => {
            return match &kind {
                Some(Kind::Arg { site, idx }) => crate::systf::arg_width(*site, *idx) as i32,
                _ => 32,
            };
        }
        vpiFuncType if matches!(kind, Some(Kind::SysTf(_) | Kind::UserSystf(_))) && lrm() => {
            let r = match &kind {
                Some(Kind::SysTf(s)) => crate::systf::reg_of_site(*s),
                Some(Kind::UserSystf(r)) => Some(*r),
                _ => None,
            };
            return r
                .and_then(crate::systf::reg)
                .map_or(vpiUndefined, |r| r.ftype);
        }
        vpiDirection | vpiScalar | vpiVector | vpiSize | vpiSigned => {
            let v = match &kind {
                Some(Kind::Var(v)) => &**v,
                Some(Kind::GenArr { parent, base }) if property == vpiSize => {
                    return gen_array_scopes(*parent, base).len() as i32;
                }
                // 37.22 detail 2: an empty range has size 0.
                Some(Kind::Range { left, .. }) if property == vpiSize && *left == i32::MIN => {
                    return 0;
                }
                Some(Kind::Range { left, right }) if property == vpiSize => {
                    return (left - right).abs() + 1;
                }
                _ => {
                    return vpiUndefined;
                }
            };
            return vpi_get_var_prop(property, v);
        }
        _ => {}
    }
    unsupported_prop(property)
}

/// A property the object does not have: clause 38.6 (`vpi_get`) returns `vpiUndefined`; Verilator
/// (`--verilator-compat`) reports a `vpiError`, which aborts unless `fatalOnVpiError(false)`.
fn unsupported_prop(property: i32) -> i32 {
    if !lrm() {
        vpi_error(format!(
            "vpi_get: Unsupported property '{}', nothing will be returned",
            prop_name(property)
        ));
    }
    vpiUndefined
}

/// `vpiDirection`, `vpiScalar`, `vpiVector`, `vpiSize` and `vpiSigned` of a variable or port.
fn vpi_get_var_prop(property: i32, v: &VarH) -> i32 {
    let Some(t) = vpi::table() else {
        return vpiUndefined;
    };
    let info = &t.vars[v.var];
    match property {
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
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get64(property: i32, object: vpiHandle) -> i64 {
    if !lrm() {
        unimp("vpi_get64");
        return i64::from(vpiUndefined);
    }
    // Every property this layer has fits in 32 bits (clause 38.7: `vpi_get64` is the wide form of `vpi_get`).
    i64::from(vpi_get(property, object))
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get_str(property: i32, object: vpiHandle) -> *mut c_char {
    reset_error();
    trace("vpi_get_str", i64::from(property), object);
    if let Some(t) = arg_as_var(object) {
        let r = vpi_get_str(property, t);
        release(t);
        return r;
    }
    // SAFETY: user handle.
    let Some(h) = (unsafe { cast(object) }) else {
        return std::ptr::null_mut();
    };
    if matches!(h.kind, Kind::Obj { .. }) {
        return match crate::meta::get_str(property, &h.kind) {
            Some(Some(s)) => intern(&s).cast_mut(),
            _ => std::ptr::null_mut(),
        };
    }
    let t = vpi::table();
    let s: Option<String> = match (property, &h.kind) {
        (vpiName | vpiFullName, Kind::SysTf(s)) => Some(crate::systf::name(*s)),
        (vpiName, Kind::UserSystf(r)) => crate::systf::reg(*r).map(|r| r.name),
        (vpiName | vpiFullName, Kind::Arg { .. }) => Some(String::new()),
        (vpiName, Kind::Scope(s)) => t.map(|t| last_component(&t.scopes[*s].name).to_owned()),
        (vpiFullName, Kind::Scope(s)) => t.map(|t| scope_fullname(&t.scopes[*s].name).to_owned()),
        (vpiDefName, Kind::Scope(s)) => t.map(|t| t.scopes[*s].defname.clone()),
        (vpiName, Kind::GenArr { base, .. }) => Some(base.clone()),
        (vpiFullName, Kind::GenArr { parent, base }) => {
            t.map(|t| format!("{}.{}", scope_fullname(&t.scopes[*parent].name), base))
        }
        (vpiName, Kind::Port(vi) | Kind::IoDecl(vi)) => t.map(|t| t.vars[*vi].name.clone()),
        (vpiFullName, Kind::Port(vi) | Kind::IoDecl(vi)) => t.map(|t| {
            let v = &t.vars[*vi];
            format!("{}.{}", scope_fullname(&t.scopes[v.scope].name), v.name)
        }),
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
            Some(const_type_name(c).to_owned())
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
    // A time queue object (37.81) is the time of its events.
    // SAFETY: user handle.
    let at = match unsafe { cast(object) }.map(|h| &h.kind) {
        Some(Kind::TimeQ(t)) => Some(*t),
        _ => None,
    };
    if tp.type_ == vpiSimTime {
        let q = at.unwrap_or_else(time_q);
        tp.low = q as u32;
        tp.high = (q >> 32) as u32;
        return;
    }
    if tp.type_ == vpiScaledRealTime {
        let mut d = at.unwrap_or_else(time_q) as f64;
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

fn set_out_str(bytes: &[u8]) -> *mut c_char {
    OUT_STR.with(|o| {
        let mut o = o.borrow_mut();
        o.clear();
        o.extend_from_slice(bytes);
        o.push(0);
        o.as_mut_ptr().cast()
    })
}

/// Store `v` in the caller's `s_vpi_value` (strings and vectors live in thread-local buffers
/// until the next call, as Verilator's `t_outStr` / `t_outVec`).
fn store_value(v: Value, valuep: &mut SVpiValue) {
    match v {
        Value::Suppress => {}
        Value::Vector(words) => {
            let ptr = OUT_VEC.with(|o| {
                let mut o = o.borrow_mut();
                o.clear();
                o.extend(words.iter().map(|w| SVpiVecval {
                    aval: w.aval,
                    bval: w.bval,
                }));
                o.as_mut_ptr()
            });
            valuep.value.vector = ptr;
        }
        Value::BinStr(s) | Value::OctStr(s) | Value::HexStr(s) | Value::DecStr(s) => {
            valuep.value.str_ = set_out_str(s.as_bytes());
        }
        Value::Str(s) => valuep.value.str_ = set_out_str(&s),
        Value::Int(i) => valuep.value.integer = i,
        Value::Real(r) => valuep.value.real = r,
        Value::Scalar(b) => valuep.value.scalar = b,
    }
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
    if let Some(t) = arg_as_var(object) {
        vpi_get_value(t, valuep);
        release(t);
        return;
    }
    // SAFETY: user handle.
    let Some(h) = (unsafe { cast(object) }) else {
        vpi_error(format!("vpi_get_value: Unsupported vpiHandle ({object:p})"));
        return;
    };
    match &mut h.kind {
        Kind::SysTf(site) => store_bits(&crate::systf::ret_bits(*site), 32, vp),
        Kind::Arg { site, idx } => {
            let bits = crate::systf::arg_bits(*site, *idx);
            if crate::systf::arg_real(*site, *idx) {
                // A `real` argument arrives as its IEEE bits: `vpiRealVal` (also the object
                // type format) takes it as is, an integer format truncates it (clause 38.15).
                let r = f64::from_bits(bits.low_u64());
                if vp.format == vpiObjTypeVal || vp.format == vpiRealVal {
                    vp.format = vpiRealVal;
                    vp.value.real = r;
                } else {
                    let i = BitVec::from_i64(64, r as i64);
                    store_bits(&i, 64, vp);
                }
            } else {
                store_bits(&bits, crate::systf::arg_width(*site, *idx).max(1), vp);
            }
        }
        Kind::Var(v) => {
            if vp.format == vpiObjTypeVal
                && lrm()
                && let Some(t) = vpi::table()
            {
                // Clause 38.15: the format becomes the one that suits the object.
                let info = &t.vars[v.var];
                vp.format = match (info.kind, info.vkind) {
                    (VarKind::Real, _) => vpiRealVal,
                    (VarKind::Str, _) => vpiStringVal,
                    (VarKind::Bits, 7) => vpiTimeVal,
                    (VarKind::Bits, 2..=5) => vpiIntVal,
                    (VarKind::Bits, _) if v.bit_w == 1 && info.packed.is_empty() => vpiScalarVal,
                    _ => vpiVectorVal,
                };
            }
            if vp.format == vpiTimeVal && lrm() {
                if let Some(bits) = read_bits(v) {
                    let q = bits.low_u64();
                    let p = OUT_TIME.with(|o| {
                        let mut o = o.borrow_mut();
                        *o = SVpiTime {
                            type_: vpiSimTime,
                            high: (q >> 32) as u32,
                            low: q as u32,
                            real: 0.0,
                        };
                        std::ptr::addr_of_mut!(*o)
                    });
                    vp.value.time = p;
                }
                return;
            }
            let Some(fmt) = Format::from_vpi(vp.format) else {
                vpi_error(format!(
                    "vpi_get_value: Unsupported format ({}) for '{}'",
                    val_name(vp.format),
                    var_fullname(v)
                ));
                return;
            };
            match value::get(v, fmt) {
                Ok(val) => store_value(val, vp),
                Err(e) => e.emit(),
            }
        }
        Kind::Obj { .. } => {
            let fmt = if vp.format == vpiObjTypeVal {
                Some(Format::Int)
            } else {
                Format::from_vpi(vp.format)
            };
            match fmt.and_then(|f| crate::meta::value(&h.kind, f)) {
                Some(val) => {
                    if vp.format == vpiObjTypeVal {
                        vp.format = vpiIntVal;
                    }
                    store_value(val, vp);
                }
                None => vpi_error(format!("vpi_get_value: Unsupported vpiHandle ({object:p})")),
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

/// The variable handle behind `object`, or Verilator's "Unsupported vpiHandle" error.
fn array_handle<'a>(func: &str, object: vpiHandle) -> Option<&'a VarH> {
    // SAFETY: user handle.
    if let Some(h) = unsafe { cast(object) }
        && let Kind::Var(v) = &h.kind
    {
        return Some(&**v);
    }
    let p = if object.is_null() {
        "(nil)".to_owned()
    } else {
        format!("{object:p}")
    };
    vpi_error(format!("{func}: Unsupported vpiHandle '{p}'"));
    None
}

/// `vpi_get_value_array`: `num` elements of the unpacked array `object` from user index
/// `*index_p`, in `arrayvalue_p->format`. The result stays valid until the next call.
#[unsafe(no_mangle)]
pub extern "C" fn vpi_get_value_array(
    object: vpiHandle,
    arrayvalue_p: *mut SVpiArrayValue,
    index_p: *mut i32,
    num: u32,
) {
    reset_error();
    if object.is_null() {
        return;
    }
    if arrayvalue_p.is_null() {
        vpi_warning("Ignoring vpi_get_value_array with null value pointer".into());
        return;
    }
    if index_p.is_null() {
        vpi_warning("Ignoring vpi_get_value_array with null index pointer".into());
        return;
    }
    let Some(vh) = array_handle("vpi_get_value_array", object) else {
        return;
    };
    // SAFETY: caller-supplied structs.
    let (av, index) = unsafe { (&mut *arrayvalue_p, *index_p) };
    match crate::array::get(vh, av.format as i32, av.flags, index, num) {
        Ok(val) => {
            let bytes = val.to_bytes();
            let ptr = OUT_ARR.with(|o| {
                let mut o = o.borrow_mut();
                o.clear();
                o.resize(bytes.len().div_ceil(8).max(1), 0);
                // SAFETY: `o` holds at least `bytes.len()` bytes.
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        bytes.as_ptr(),
                        o.as_mut_ptr().cast(),
                        bytes.len(),
                    );
                }
                o.as_mut_ptr()
            });
            av.value.rawvals = ptr.cast();
        }
        Err(e) => e.emit(),
    }
}

/// `vpi_put_value_array`: `num` elements into the unpacked array `object` from user index
/// `*index_p`.
#[unsafe(no_mangle)]
pub extern "C" fn vpi_put_value_array(
    object: vpiHandle,
    arrayvalue_p: *mut SVpiArrayValue,
    index_p: *mut i32,
    num: u32,
) {
    use crate::array::{ArrayFormat as F, ArrayValue as A};
    reset_error();
    if arrayvalue_p.is_null() {
        vpi_warning("Ignoring vpi_put_value_array with null value pointer".into());
        return;
    }
    if index_p.is_null() {
        vpi_warning("Ignoring vpi_put_value_array with null index pointer".into());
        return;
    }
    let Some(vh) = array_handle("vpi_put_value_array", object) else {
        return;
    };
    // SAFETY: caller-supplied structs.
    let (av, index) = unsafe { (&*arrayvalue_p, *index_p) };
    let plan = match crate::array::prepare(vh, av.format as i32, av.flags, index, num, true) {
        Ok(Some(p)) => p,
        Ok(None) => return,
        Err(e) => return e.emit(),
    };
    let n = plan.entries();
    // SAFETY: the caller supplies `entries()` values of the format it named.
    let val = unsafe {
        match plan.format {
            F::ShortInt => A::ShortInt(std::slice::from_raw_parts(av.value.shortints, n).to_vec()),
            F::Int => A::Int(std::slice::from_raw_parts(av.value.integers, n).to_vec()),
            F::LongInt => A::LongInt(std::slice::from_raw_parts(av.value.longints, n).to_vec()),
            F::Vector => A::Vector(
                std::slice::from_raw_parts(av.value.vectors, n)
                    .iter()
                    .map(|e| Vecval {
                        aval: e.aval,
                        bval: e.bval,
                    })
                    .collect(),
            ),
            F::RawTwoState => {
                A::RawTwoState(std::slice::from_raw_parts(av.value.rawvals, n).to_vec())
            }
            F::RawFourState => {
                A::RawFourState(std::slice::from_raw_parts(av.value.rawvals, n).to_vec())
            }
        }
    };
    if let Err(e) = plan.put(vh, &val) {
        e.emit();
    }
}

/// The [`Value`] a caller's `s_vpi_value` holds for the variable handle `vh`; `None` if its
/// format is not one this layer supports.
fn load_value(vh: &VarH, vp: &SVpiValue) -> Option<Value> {
    load_value_w(vh.bit_w, vp)
}

/// [`load_value`] for an object `w` bits wide.
fn load_value_w(w: u32, vp: &SVpiValue) -> Option<Value> {
    let fmt = Format::from_vpi(vp.format)?;
    // SAFETY: the caller set the union member matching `format`.
    unsafe {
        Some(match fmt {
            Format::Suppress => Value::Suppress,
            Format::Vector => {
                let n = (w as usize).div_ceil(32).max(1);
                if vp.value.vector.is_null() {
                    return None;
                }
                Value::Vector(
                    std::slice::from_raw_parts(vp.value.vector, n)
                        .iter()
                        .map(|e| Vecval {
                            aval: e.aval,
                            bval: e.bval,
                        })
                        .collect(),
                )
            }
            Format::BinStr => Value::BinStr(cstr(vp.value.str_)),
            Format::OctStr => Value::OctStr(cstr(vp.value.str_)),
            Format::HexStr => Value::HexStr(cstr(vp.value.str_)),
            Format::DecStr => Value::DecStr(cstr(vp.value.str_)),
            Format::Str => Value::Str(if vp.value.str_.is_null() {
                Vec::new()
            } else {
                std::ffi::CStr::from_ptr(vp.value.str_).to_bytes().to_vec()
            }),
            Format::Int => Value::Int(vp.value.integer),
            Format::Scalar => Value::Scalar(vp.value.scalar),
            Format::Real => Value::Real(vp.value.real),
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
    if let Some(t) = arg_as_var(object) {
        let r = vpi_put_value(t, valuep, _time_p, flags);
        release(t);
        return if r.is_null() { r } else { object };
    }
    // SAFETY: user handle.
    let Some(h) = (unsafe { cast(object) }) else {
        vpi_error(format!("vpi_put_value: Unsupported vpiHandle ({object:p})"));
        return std::ptr::null_mut();
    };
    match &mut h.kind {
        Kind::SysTf(site) => {
            // The value of a user system function (clause 38.34): 32 bits, `integer`.
            let bits = load_value_w(32, vp).and_then(|v| {
                value::value_to_bits_w(
                    32,
                    VarKind::Bits,
                    &|| "the system function value".into(),
                    &v,
                )
            });
            match bits {
                Some(b) => crate::systf::put_ret(*site, b),
                None => vpi_error(format!(
                    "vpi_put_value: Unsupported format ({}) for a system function value",
                    val_name(vp.format)
                )),
            }
        }
        Kind::Arg { site, idx } => {
            let w = crate::systf::arg_width(*site, *idx).max(1);
            let bits = load_value_w(w, vp).and_then(|v| {
                value::value_to_bits_w(w, VarKind::Bits, &|| "a system task argument".into(), &v)
            });
            match bits {
                Some(b) => crate::systf::put_arg_snapshot(*site, *idx, b),
                None => vpi_error(format!(
                    "vpi_put_value: Unsupported format ({}) for a system task argument",
                    val_name(vp.format)
                )),
            }
        }
        Kind::Var(v) => {
            let fmt_err = || {
                VpiError::Error(format!(
                    "vpi_put_value: Unsupported format ({}) for '{}'",
                    val_name(vp.format),
                    var_fullname(v)
                ))
            };
            let force_flag = flags & 0xff == vpiForceFlag;
            let release = flags & 0xff == vpiReleaseFlag;
            let result = if release {
                value::force(v, None)
            } else if force_flag {
                match load_value(v, vp) {
                    Some(val) => value::force(v, Some(&val)),
                    // A format this layer cannot represent is a failed force.
                    None => value::force(v, Some(&Value::Suppress)),
                }
            } else {
                match load_value(v, vp) {
                    None => Err(fmt_err()),
                    Some(val) => {
                        let delay = if flags & 0xfff == vpiInertialDelay {
                            Delay::Inertial
                        } else {
                            Delay::NoDelay
                        };
                        let r = value::put(v, &val, delay);
                        if r.is_ok() && delay == Delay::Inertial && val != Value::Suppress {
                            return object;
                        }
                        r
                    }
                }
            };
            if let Err(e) = result {
                e.emit();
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
    if lrm() && crate::assertion::is_sys_reason(reason) {
        return match crate::assertion::register_sys(&data) {
            Some(id) => new_handle(Kind::ACb(id)),
            None => std::ptr::null_mut(),
        };
    }
    let delay = if data.time.is_null() {
        None
    } else {
        // SAFETY: caller's time struct.
        let t = unsafe { &*data.time };
        Some((u64::from(t.high) << 32) | u64::from(t.low))
    };
    match register_cb(data, delay, None, None) {
        Some(r) => new_handle(Kind::Cb {
            id: r.id,
            time: r.time,
            reason,
        }),
        None => {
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
    if let Kind::ACb(id) = h.kind {
        let r = crate::assertion::remove(id);
        release(cb_obj);
        return i32::from(r);
    }
    0
}

/// `vpi_register_assertion_cb` (IEEE 1800-2023 39.4.2).
#[unsafe(no_mangle)]
pub extern "C" fn vpi_register_assertion_cb(
    assertion: vpiHandle,
    reason: i32,
    cb_rtn: Option<
        unsafe extern "C" fn(
            i32,
            *mut SVpiTime,
            vpiHandle,
            *mut crate::assertion::SAttemptInfo,
            *mut c_char,
        ) -> i32,
    >,
    user_data: *mut c_char,
) -> vpiHandle {
    reset_error();
    match crate::assertion::register_assertion(assertion, reason, cb_rtn, user_data) {
        Some(id) => new_handle(Kind::ACb(id)),
        None => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get_cb_info(object: vpiHandle, cb: *mut SCbData) {
    reset_error();
    if !lrm() {
        unimp("vpi_get_cb_info");
        return;
    }
    // SAFETY: user handle and caller-supplied struct.
    let Some(h) = (unsafe { cast(object) }) else {
        vpi_error("vpi_get_cb_info: Unsupported vpiHandle".into());
        return;
    };
    if cb.is_null() {
        return;
    }
    match h.kind {
        Kind::Cb { id, .. } => match cb_info(id) {
            // SAFETY: `cb` is writable.
            Some(d) => unsafe { *cb = d },
            None => vpi_error("vpi_get_cb_info: callback is no longer registered".into()),
        },
        _ => vpi_error("vpi_get_cb_info: Unsupported vpiHandle".into()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_register_systf(d: *mut c_void) -> vpiHandle {
    reset_error();
    if !lrm() {
        unimp("vpi_register_systf");
        return std::ptr::null_mut();
    }
    if d.is_null() {
        vpi_error("vpi_register_systf: null s_vpi_systf_data".into());
        return std::ptr::null_mut();
    }
    // SAFETY: the caller's `s_vpi_systf_data`, copied.
    let data = unsafe { *d.cast::<SVpiSystfData>() };
    crate::systf::register(&data).map_or(std::ptr::null_mut(), |r| new_handle(Kind::UserSystf(r)))
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_get_systf_info(object: vpiHandle, d: *mut c_void) {
    reset_error();
    if !lrm() {
        unimp("vpi_get_systf_info");
        return;
    }
    // SAFETY: user handle.
    let r = match unsafe { cast(object) }.map(|h| &h.kind) {
        Some(Kind::UserSystf(r)) => Some(*r),
        Some(Kind::SysTf(s)) => crate::systf::reg_of_site(*s),
        _ => None,
    };
    let Some(reg) = r.and_then(crate::systf::reg) else {
        vpi_error("vpi_get_systf_info: not a user system task/function handle".into());
        return;
    };
    if d.is_null() {
        return;
    }
    let name = intern(&reg.name);
    // SAFETY: caller-supplied `s_vpi_systf_data`.
    unsafe {
        *d.cast::<SVpiSystfData>() = SVpiSystfData {
            type_: reg.ty,
            sysfunctype: reg.ftype,
            tfname: name.cast_mut(),
            calltf: reg.calltf,
            compiletf: reg.compiletf,
            sizetf: reg.sizetf,
            user_data: reg.user_data,
        };
    }
}

thread_local! {
    /// The tool's interactive scope (`vpi_control(vpiSetInteractiveScope, scope)`, 38.4): a table scope.
    pub(crate) static INTERACTIVE_SCOPE: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// `vpi_handle_multi(vpiInterModPath, port1, port2)` (38.22, 37.37): the path from an output port to an
/// input port of the same size, which may sit at different levels of the hierarchy. `C` supplies the
/// two references (the variadic tail is not read: the standard defines no other form).
#[unsafe(no_mangle)]
pub extern "C" fn carc_vpi_handle_multi(ty: i32, ref1: vpiHandle, ref2: vpiHandle) -> vpiHandle {
    reset_error();
    trace("vpi_handle_multi", i64::from(ty), ref1);
    let null = std::ptr::null_mut();
    if !lrm() {
        unimp("vpi_handle_multi");
        return null;
    }
    if ty != vpiInterModPath {
        vpi_warning(format!(
            "vpi_handle_multi: type {ty} has no many-to-one relationship, nothing will be returned"
        ));
        return null;
    }
    // SAFETY: user handles.
    let (a, b) = unsafe { (cast(ref1).map(|h| &h.kind), cast(ref2).map(|h| &h.kind)) };
    let (Some(Kind::Port(a)), Some(Kind::Port(b))) = (a, b) else {
        vpi_warning(
            "vpi_handle_multi: vpiInterModPath needs two vpiPort references, nothing will be returned"
                .to_string(),
        );
        return null;
    };
    let (a, b) = (*a, *b);
    let Some(t) = vpi::table() else { return null };
    let (da, db) = (t.vars[a].dir, t.vars[b].dir);
    let drives = |d: Dir| matches!(d, Dir::Out | Dir::InOut);
    let loads = |d: Dir| matches!(d, Dir::In | Dir::InOut);
    // The ports shall be an output and an input of the same size.
    let (Some(ha), Some(hb)) = (var_h(a), var_h(b)) else {
        return null;
    };
    if var_size(&ha) != var_size(&hb) {
        vpi_warning("vpi_handle_multi: the ports differ in size".to_string());
        return null;
    }
    let ports = if drives(da) && loads(db) {
        vec![a, b]
    } else if drives(db) && loads(da) {
        vec![b, a]
    } else {
        vpi_warning("vpi_handle_multi: needs an output port and an input port".to_string());
        return null;
    };
    new_handle(Kind::InterPath(ports))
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
pub extern "C" fn vpi_compare_objects(a: vpiHandle, b: vpiHandle) -> i32 {
    reset_error();
    if !lrm() {
        unimp("vpi_compare_objects");
        return 0;
    }
    // SAFETY: user handles.
    let (Some(x), Some(y)) = (unsafe { cast(a) }, unsafe { cast(b) }) else {
        return 0;
    };
    // Clause 38.3: two handles for the same object (a variable with the same selection) compare equal.
    i32::from(match (&x.kind, &y.kind) {
        (Kind::Scope(i), Kind::Scope(j)) => i == j,
        (Kind::Port(i), Kind::Port(j)) => i == j,
        (Kind::Var(i), Kind::Var(j)) => {
            i.var == j.var && i.idx == j.idx && i.bit_off == j.bit_off && i.bit_w == j.bit_w
        }
        (Kind::GenArr { parent: p, base: b }, Kind::GenArr { parent: q, base: c }) => {
            p == q && b == c
        }
        (Kind::Cb { id: i, .. }, Kind::Cb { id: j, .. }) => i == j,
        (Kind::ACb(i), Kind::ACb(j)) => i == j,
        (Kind::Obj { obj: i, scope: p }, Kind::Obj { obj: j, scope: q }) => i == j && p == q,
        (Kind::Const(i), Kind::Const(j)) => i == j,
        _ => false,
    })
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
pub extern "C" fn vpi_get_userdata(object: vpiHandle) -> *mut c_void {
    reset_error();
    if !lrm() {
        unimp("vpi_get_userdata");
        return std::ptr::null_mut();
    }
    // SAFETY: user handle.
    match unsafe { cast(object) }.map(|h| &h.kind) {
        Some(Kind::SysTf(s)) => crate::systf::user_data(*s),
        Some(Kind::UserSystf(r)) => {
            crate::systf::reg(*r).map_or(std::ptr::null_mut(), |r| r.user_data.cast())
        }
        _ => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_put_userdata(object: vpiHandle, data: *mut c_void) -> i32 {
    reset_error();
    if !lrm() {
        unimp("vpi_put_userdata");
        return 0;
    }
    // SAFETY: user handle.
    match unsafe { cast(object) }.map(|h| &h.kind) {
        Some(Kind::SysTf(s)) => {
            crate::systf::set_user_data(*s, data);
            1
        }
        _ => 0,
    }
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
    /// Multi-channel descriptors (clause 21.3.1): bit 0 is the log (standard output), bit `i`
    /// (1 to 30) is the file opened `i`-th; the name is kept for `vpi_mcd_name`.
    static MCD: RefCell<Vec<Option<(std::fs::File, String)>>> = const { RefCell::new(Vec::new()) };
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_mcd_open(name: *mut c_char) -> u32 {
    if name.is_null() {
        return 0;
    }
    // SAFETY: C string from the caller.
    let n = unsafe { cstr(name) };
    let Ok(f) = std::fs::File::create(&n) else {
        return 0;
    };
    MCD.with(|m| {
        let mut m = m.borrow_mut();
        if m.is_empty() {
            m.resize_with(31, || None);
        }
        // Channel 0 is the log; the lowest free bit above it is the new channel's.
        match (1..31).find(|&i| m[i].is_none()) {
            Some(i) => {
                m[i] = Some((f, n));
                1u32 << i
            }
            None => 0,
        }
    })
}

/// The channel indices (bits 1 to 30) set in `mcd`.
fn mcd_bits(mcd: u32) -> impl Iterator<Item = usize> {
    (1..31).filter(move |i| mcd & (1 << i) != 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_mcd_close(mcd: u32) -> u32 {
    // Returns the bits that could not be closed: an unopened channel, and the log (bit 0).
    MCD.with(|m| {
        let mut m = m.borrow_mut();
        let mut bad = mcd & 1;
        for i in mcd_bits(mcd) {
            match m.get_mut(i) {
                Some(e @ Some(_)) => *e = None,
                _ => bad |= 1 << i,
            }
        }
        bad | (mcd & 0x8000_0000)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_mcd_flush(mcd: u32) -> i32 {
    use std::io::Write;
    if mcd & 1 != 0 {
        vpi_flush();
    }
    MCD.with(|m| {
        for i in mcd_bits(mcd) {
            if let Some(Some((f, _))) = m.borrow_mut().get_mut(i) {
                let _ = f.flush();
            }
        }
    });
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn vpi_mcd_name(mcd: u32) -> *mut c_char {
    if !lrm() {
        unimp("vpi_mcd_name");
        return std::ptr::null_mut();
    }
    // The name of a single opened channel; a null pointer for the log and for sets of channels.
    if mcd.count_ones() != 1 || mcd & 1 != 0 {
        return std::ptr::null_mut();
    }
    let i = mcd.trailing_zeros() as usize;
    MCD.with(|m| {
        m.borrow()
            .get(i)
            .and_then(|e| e.as_ref())
            .map_or(std::ptr::null_mut(), |(_, n)| intern(n).cast_mut())
    })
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
    if mcd & 1 != 0 {
        print(&s);
    }
    MCD.with(|m| {
        for i in mcd_bits(mcd) {
            if let Some(Some((f, _))) = m.borrow_mut().get_mut(i) {
                let _ = f.write_all(s.as_bytes());
            }
        }
    });
    s.len() as i32
}

/// `vpi_control` (`verilated_vpi.cpp:4908-4927`).
#[unsafe(no_mangle)]
pub extern "C" fn carc_vpi_control_impl(op: i32, a1: vpiHandle, a2: *mut c_void, a3: i32) -> i32 {
    reset_error();
    if lrm()
        && let Some(r) = crate::assertion::control(op, a1, a2, a3)
    {
        return r;
    }
    match op {
        vpiFinish => {
            with_ctx(|c| c.finish(FileLine::new("", 0)));
            1
        }
        vpiStop => {
            with_ctx(|c| c.stop(FileLine::new("", 0)));
            1
        }
        // 38.4: the tool's interactive scope becomes the scope of the handle (a scope-class object).
        vpiSetInteractiveScope if lrm() => {
            // SAFETY: user handle.
            match unsafe { cast(a1) }.map(|h| &h.kind) {
                Some(Kind::Scope(s)) => {
                    INTERACTIVE_SCOPE.with(|c| c.set(Some(*s)));
                    1
                }
                _ => {
                    vpi_warning(
                        "vpi_control: vpiSetInteractiveScope needs a handle of the vpiScope class"
                            .to_string(),
                    );
                    0
                }
            }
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
