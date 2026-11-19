// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#![allow(non_upper_case_globals)]
//! Static objects of clause 37 that the variable and scope tables do not cover: typespecs (37.25),
//! typedefs, enum constants and the like. They come from `carc_ir::VpiMeta` through
//! `Table::objs`; a handle is `Kind::Obj`.
use crate::core::*;
use crate::ffi::*;
use crate::value::{self, Format};
use carcilator_rt::native::bitvec::BitVec;
use carcilator_rt::native::vpi::{self, ObjInfo, VarKind};

/// Private string property of an enum constant: its decimal value (see `carc-elab` `K_VALUE`).
const K_VALUE: i32 = 0x1_0000;
/// Private integer property of an attribute object: its value is a string (see `carc-elab`).
const K_IS_STR: i32 = 0x1_0002;
const K_LHS: i32 = 0x1_0001;
const K_EXT_VAR: i32 = 0x7001;
/// An object that stands for a variable, net or parameter of the design (see `carc-elab`
/// `vpiexpr.rs`): its handle is that of the variable, named by [`K_LHS`] relative to its scope.
const K_VARREF: i32 = 0x7002;
const EMPTY: i32 = i32::MIN;

fn null() -> vpiHandle {
    std::ptr::null_mut()
}

/// Is `ty` a typespec class (clause 37.25)?
fn is_typespec(ty: i32) -> bool {
    matches!(ty, 625..=644 | 692 | 696..=698 | 906)
}

/// The object behind a `Kind::Obj`.
pub fn info<'t>(t: &'t vpi::Table, k: &Kind) -> Option<&'t ObjInfo> {
    match k {
        Kind::Obj { obj, .. } => t.objs.get(*obj as usize),
        _ => None,
    }
}

/// Is `ty` an expression or assertion tree object, whose own relations take precedence over the
/// generic scope relations (`vpiParent` of a bit select is its variable, not a scope)?
fn is_tree(ty: i32) -> bool {
    matches!(
        ty,
        vpiOperation
            | vpiBitSelect
            | vpiPartSelect
            | vpiIndexedPartSelect
            | vpiAssignment
            | vpiFuncCall
            | vpiSysFuncCall
            | vpiSysTaskCall
            | vpiContAssign
            | vpiPropertySpec
            | vpiPropertyExpr
            | vpiMulticlockSequenceExpr
            | vpiClockedSeq
            | vpiClockedProp
            | vpiCaseProperty
            | vpiCasePropertyItem
            | vpiPropertyInst
            | vpiSequenceInst
            | vpiSeqFormalDecl
            | vpiPropFormalDecl
    )
}

/// The handle of static object `obj` reached from scope `scope`: the variable's own handle for a
/// reference to a variable, a net or a parameter.
pub fn obj_handle(t: &vpi::Table, obj: u32, scope: usize) -> vpiHandle {
    if let Some(o) = t.objs.get(obj as usize)
        && o.ty == K_VARREF
    {
        let Some(key) = o.strs.iter().find(|s| s.0 == K_LHS).map(|s| &s.1) else {
            return null();
        };
        let Some(sc) = t.scopes.get(scope) else {
            return null();
        };
        let full = format!("{}.{key}", sc.name);
        return match crate::core::lookup(&full, crate::core::Within::Root) {
            Some(Found::Var(vh)) => new_handle(Kind::Var(Box::new(vh))),
            _ => null(),
        };
    }
    new_handle(Kind::Obj { obj, scope })
}

/// The typespec of a variable handle: the declared type of the variable, then one
/// `vpiElemTypespec` per index applied (clause 37.25 detail 8).
fn var_typespec(t: &vpi::Table, v: &VarH) -> vpiHandle {
    let Some(&(_, mut o)) = t.var_ts.iter().find(|(vi, _)| *vi == v.var) else {
        return null();
    };
    let scope = t.vars[v.var].scope;
    for _ in 0..v.n_idx {
        match t.objs[o as usize]
            .rels
            .iter()
            .find(|r| r.0 == vpiElemTypespec)
        {
            Some(r) => o = r.1,
            None => return null(),
        }
    }
    new_handle(Kind::Obj { obj: o, scope })
}

/// `vpi_handle(ty, object)` for the objects of this module; `None`: not one of ours.
pub fn handle(ty: i32, kind: Option<&Kind>) -> Option<vpiHandle> {
    let t = vpi::table()?;
    match kind? {
        Kind::Var(v) if ty == vpiTypespec => Some(var_typespec(&t, v)),
        // 37.28 detail 5: a value parameter without an explicit range has no vpiLeftRange/vpiRightRange.
        Kind::Var(v)
            if matches!(ty, vpiLeftRange | vpiRightRange)
                && v.n_idx == 0
                && t.vars[v.var].param =>
        {
            let ts = t.var_ts.iter().find(|(vi, _)| *vi == v.var).map(|x| x.1)?;
            Some(match t.objs[ts as usize].ranges.first() {
                Some(&(l, r)) if l != EMPTY => {
                    new_handle(Kind::Const(if ty == vpiLeftRange { l } else { r }))
                }
                _ => null(),
            })
        }
        // 37.13 detail 4: an io decl's typespec and ranges are those of its type.
        Kind::Port(vi) | Kind::IoDecl(vi)
            if matches!(ty, vpiTypespec | vpiLeftRange | vpiRightRange) =>
        {
            let vh = crate::core::var_h(*vi)?;
            let ts = var_typespec(&t, &vh);
            if ty == vpiTypespec || ts.is_null() {
                return Some(ts);
            }
            // SAFETY: `ts` is a handle just made by `var_typespec`.
            let r = unsafe { cast(ts) }.and_then(|h| handle(ty, Some(&h.kind)));
            crate::api::vpi_release_handle(ts);
            r
        }
        k @ Kind::Obj { scope, .. } => {
            let o = info(&t, k)?;
            if is_tree(o.ty)
                && let Some(r) = o.rels.iter().find(|r| r.0 == ty)
            {
                return Some(obj_handle(&t, r.1, *scope));
            }
            // 37.15: a ref object's actual is what the instance connected to the port.
            if matches!(ty, vpiActual | vpiHighConn) && matches!(o.ty, vpiRefObj | vpiPort) {
                return Some(port_actual(&t, *scope, o.name.as_deref()?));
            }
            if matches!(ty, vpiScope | vpiParent | vpiModule | vpiInstance) && !is_typespec(o.ty) {
                return Some(new_handle(Kind::Scope(*scope)));
            }
            if ty == vpiLhs
                && let Some(key) = o.strs.iter().find(|s| s.0 == K_LHS).map(|s| &s.1)
            {
                let full = format!("{}.{}", t.scopes.get(*scope)?.name, key);
                return Some(
                    match crate::core::lookup(&full, crate::core::Within::Root) {
                        Some(Found::Var(vh)) => new_handle(Kind::Var(Box::new(vh))),
                        _ => null(),
                    },
                );
            }
            // 37.28: the right side of a parameter assignment is the parameter's value.
            if ty == vpiRhs && o.ty == vpiParamAssign {
                return Some(
                    match o
                        .strs
                        .iter()
                        .find(|s| s.0 == K_VALUE)
                        .and_then(|s| s.1.parse::<i128>().ok())
                        .and_then(|v| i32::try_from(v).ok())
                    {
                        Some(c) => new_handle(Kind::Const(c)),
                        None => null(),
                    },
                );
            }
            if ty == vpiLeftRange || ty == vpiRightRange {
                return Some(match o.ranges.first() {
                    Some(&(l, r)) if l != EMPTY => {
                        new_handle(Kind::Const(if ty == vpiLeftRange { l } else { r }))
                    }
                    _ => null(),
                });
            }
            Some(o.rels.iter().find(|r| r.0 == ty).map_or_else(null, |r| {
                new_handle(Kind::Obj {
                    obj: r.1,
                    scope: *scope,
                })
            }))
        }
        _ => None,
    }
}

/// `vpiConnByName` / `vpiExplicitName` of port `name` of instance `scope` (the elaborator records
/// a `#name` / `!name` entry of the connection table for each port with the property).
pub fn port_flag(t: &vpi::Table, prop: i32, scope: usize, name: &str) -> i32 {
    let key = format!("{}{name}", if prop == vpiConnByName { '#' } else { '!' });
    let sc = &t.scopes[scope].name;
    i32::from(t.conns.iter().any(|(n, p, _)| n == sc && *p == key))
}

/// What instance scope `scope` connected to its port `port`: an interface instance, a variable of
/// the parent, or a constant.
fn port_actual(t: &vpi::Table, scope: usize, port: &str) -> vpiHandle {
    let child = &t.scopes[scope].name;
    let Some(key) = t
        .conns
        .iter()
        .find(|(n, p, _)| n == child && p == port)
        .map(|c| &c.2)
    else {
        return null();
    };
    if let Some(sc) = key.strip_prefix('@') {
        return crate::core::scope_find(sc).map_or_else(null, |s| new_handle(Kind::Scope(s)));
    }
    if let Some(c) = key.strip_prefix('=') {
        return c
            .parse()
            .map_or_else(|_| null(), |c| new_handle(Kind::Const(c)));
    }
    let Some(parent) = crate::core::scope_parent(scope) else {
        return null();
    };
    match crate::core::lookup(key, crate::core::Within::Scope(parent)) {
        Some(Found::Var(vh)) => new_handle(Kind::Var(Box::new(vh))),
        _ => null(),
    }
}

/// `vpi_iterate(vpiAttribute, ..)`: the attribute objects recorded under `key`.
fn attributes(t: &vpi::Table, key: &str, scope: usize) -> Option<vpiHandle> {
    let items: Vec<(u32, usize)> = t
        .items
        .iter()
        .filter(|(n, i, _)| *i == -7 && n == key)
        .map(|(_, _, o)| (*o, scope))
        .collect();
    Some(if items.is_empty() {
        null()
    } else {
        new_handle(Kind::ObjIter { items, pos: 0 })
    })
}

/// `vpi_iterate(vpiAssertion, NULL)`: every assertion of the design (39.3.1 a).
pub fn all_assertions() -> vpiHandle {
    let Some(t) = vpi::table() else {
        return null();
    };
    let items: Vec<(u32, usize)> = t
        .items
        .iter()
        .filter(|(_, i, _)| *i == vpiAssertion)
        .filter_map(|(n, _, o)| t.scopes.iter().position(|s| s.name == *n).map(|s| (*o, s)))
        .collect();
    if items.is_empty() {
        null()
    } else {
        new_handle(Kind::ObjIter { items, pos: 0 })
    }
}

/// `vpi_iterate(ty, object)` for the objects of this module; `None`: not one of ours.
pub fn iterate(ty: i32, kind: Option<&Kind>) -> Option<vpiHandle> {
    let t = vpi::table()?;
    if kind.is_none() && ty == vpiAssertion {
        return Some(all_assertions());
    }
    match kind? {
        k @ Kind::Obj { scope, .. } => {
            let o = info(&t, k)?;
            if ty == vpiRange {
                return Some(if o.ranges.is_empty() {
                    null()
                } else {
                    new_handle(Kind::RangeIter {
                        dims: o.ranges.clone(),
                        pos: 0,
                    })
                });
            }
            let items: Vec<(u32, usize)> = o
                .iters
                .iter()
                .find(|i| i.0 == ty)
                .map(|i| i.1.iter().map(|&x| (x, *scope)).collect())
                .unwrap_or_default();
            Some(if items.is_empty() {
                null()
            } else {
                new_handle(Kind::ObjIter { items, pos: 0 })
            })
        }
        // 37.83: the attributes of a variable, net or port (marker `-7` under its full name).
        Kind::Var(v) if ty == vpiAttribute => {
            let full = crate::core::var_fullname(v);
            attributes(&t, &full, t.vars[v.var].scope)
        }
        Kind::Scope(s) if ty == vpiAttribute => attributes(&t, &t.scopes[*s].name, *s),
        Kind::Var(v) if ty == vpiDriver => {
            let full = crate::core::var_fullname(v);
            let items: Vec<(u32, usize)> = t
                .drivers
                .iter()
                .filter(|(n, _)| *n == full)
                .map(|(_, o)| (*o, t.vars[v.var].scope))
                .collect();
            Some(if items.is_empty() {
                null()
            } else {
                new_handle(Kind::ObjIter { items, pos: 0 })
            })
        }
        // 37.24: the generic interconnect nets of a module are variables of the table.
        Kind::Scope(s) if ty == vpiInterconnectNet => {
            let items: Vec<usize> = (0..t.vars.len())
                .filter(|&v| {
                    t.vars[v].scope == *s
                        && t.vars[v].vkind == 9
                        && crate::core::is_interconnect(&t, v)
                })
                .collect();
            Some(if items.is_empty() {
                null()
            } else {
                new_handle(Kind::VarIter { items, pos: 0 })
            })
        }
        Kind::Scope(s) => {
            let name = &t.scopes[*s].name;
            let items: Vec<(u32, usize)> = t
                .items
                .iter()
                .filter(|(n, i, _)| *i == ty && n == name)
                .map(|(_, _, o)| (*o, *s))
                .collect();
            if items.is_empty() {
                None
            } else {
                Some(new_handle(Kind::ObjIter { items, pos: 0 }))
            }
        }
        _ => None,
    }
}

/// `vpi_scan` of an `ObjIter`.
pub fn scan(items: &[(u32, usize)], pos: &mut usize) -> Option<vpiHandle> {
    let &(obj, scope) = items.get(*pos)?;
    *pos += 1;
    Some(match vpi::table() {
        Some(t) => obj_handle(&t, obj, scope),
        None => new_handle(Kind::Obj { obj, scope }),
    })
}

/// `vpi_get(prop, object)` of an object of this module.
pub fn get(prop: i32, kind: &Kind) -> Option<i32> {
    let t = vpi::table()?;
    let o = info(&t, kind)?;
    if prop == vpiType {
        return Some(o.ty);
    }
    if matches!(prop, vpiConnByName | vpiExplicitName)
        && o.ty == vpiPort
        && let Kind::Obj { scope, .. } = kind
    {
        return Some(port_flag(&t, prop, *scope, o.name.as_deref()?));
    }
    o.ints.iter().find(|i| i.0 == prop).map(|i| i.1)
}

/// `vpi_get_str(prop, object)`: `Some(None)` is a NULL result.
pub fn get_str(prop: i32, kind: &Kind) -> Option<Option<String>> {
    let t = vpi::table()?;
    let o = info(&t, kind)?;
    match prop {
        vpiName => Some(o.name.clone()),
        vpiFullName if !is_typespec(o.ty) && o.name.is_some() => {
            let Kind::Obj { scope, .. } = kind else {
                return None;
            };
            let sc = t.scopes.get(*scope)?;
            Some(Some(format!(
                "{}.{}",
                crate::core::scope_fullname(&sc.name),
                o.name.as_deref()?
            )))
        }
        _ => o
            .strs
            .iter()
            .find(|s| s.0 == prop)
            .map(|s| Some(s.1.clone())),
    }
}

/// The value of an enum constant in `fmt`.
pub fn value(kind: &Kind, fmt: Format) -> Option<value::Value> {
    let t = vpi::table()?;
    let o = info(&t, kind)?;
    let txt = &o.strs.iter().find(|s| s.0 == K_VALUE)?.1;
    // An attribute or constant whose value is a string (37.83, 37.59).
    if o.ints.iter().any(|i| i.0 == K_IS_STR && i.1 == 1) {
        return Some(value::Value::text(txt));
    }
    // A real constant (37.59).
    if o.ints.iter().any(|i| i.0 == K_IS_STR && i.1 == 2) {
        return Some(value::Value::Real(txt.parse().ok()?));
    }
    let w = o.ints.iter().find(|i| i.0 == vpiSize).map_or(32, |i| i.1) as u32;
    let v: i128 = txt.parse().ok()?;
    let bits = BitVec::from_u64(w.max(1), v as u64);
    Some(value::bits_to_value_w(w.max(1), VarKind::Bits, &bits, fmt))
}

/// An object of scope `scope` called `name` that the variable table does not hold (a class or
/// virtual interface variable, a named event): `vpi_handle_by_name`.
pub fn by_name(t: &vpi::Table, scope: usize, name: &str) -> Option<u32> {
    let sname = &t.scopes.get(scope)?.name;
    t.items
        .iter()
        .filter(|(n, i, _)| {
            n == sname
                && matches!(
                    *i,
                    K_EXT_VAR
                        | vpiClassVar
                        | vpiVirtualInterfaceVar
                        | vpiNamedEvent
                        | vpiNamedEventArray
                        | vpiAssertion
                )
        })
        .map(|(_, _, o)| *o)
        .find(|&o| t.objs[o as usize].name.as_deref() == Some(name))
}
