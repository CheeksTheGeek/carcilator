// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--vpi`: the scope/variable table a natively generated model registers with
//! `carcilator_rt::native::vpi`, and the edits that turn the emitted `main` into the
//! `--vpi` main of `V3EmitCMain.cpp:106-157`.
//!
//! The table is built from the elaborated [`Design`] after the model source exists, so the
//! single-instance event-kernel emitter and the hierarchical one are not touched: a variable
//! gets an accessor only when the emitted `World` has its plain `pub s{i}` field (the kernel
//! path); static-partition and hierarchical designs register their scopes without variables
//! (documented in `docs/vpi.md`).
//!
//! Departure from Verilator: `V3EmitCSyms.cpp` emits `VerilatedScope::varInsert` calls with
//! `void*` into the model; the accessors here are typed functions over `World`.

use carc_ir::{DefKind, Design, Idx, PackedView, PortDir, Type, TypeId, VarKind};
use std::fmt::Write as _;

/// Dimensions of a variable type: unpacked ranges outermost first, packed ranges outermost
/// first, and the leaf (`Bits`/`Real`) type.
pub(crate) struct Shape {
    pub(crate) unpacked: Vec<(i32, i32)>,
    pub(crate) packed: Vec<(i32, i32)>,
    pub(crate) width: u32,
    pub(crate) signed: bool,
    pub(crate) four: bool,
    pub(crate) real: bool,
}

pub(crate) fn shape(d: &Design, mut ty: TypeId) -> Option<Shape> {
    let t = &d.types;
    let mut unpacked = Vec::new();
    while let Type::Unpacked { elem, range } = t.get(ty) {
        unpacked.push((range.left, range.right));
        ty = *elem;
    }
    if matches!(t.get(ty), Type::Real(_)) {
        return Some(Shape {
            unpacked,
            packed: Vec::new(),
            width: 64,
            signed: true,
            four: false,
            real: true,
        });
    }
    let bi = t.bits_info(ty)?;
    let mut packed = Vec::new();
    let mut cur = ty;
    while let Type::Bits {
        view: Some(PackedView::Array { range, elem }),
        ..
    } = t.get(cur)
    {
        packed.push((range.left, range.right));
        cur = *elem;
    }
    if packed.is_empty() && bi.width > 1 {
        packed.push((bi.width as i32 - 1, 0));
    }
    Some(Shape {
        unpacked,
        packed,
        width: bi.width,
        signed: bi.signed,
        four: bi.four_state,
        real: false,
    })
}

/// `VarInfo::vkind` of a variable: its declared class, or 9 for a net.
fn vpi_kind(var: &carc_ir::Var) -> u8 {
    if matches!(var.kind, VarKind::Net { .. }) {
        9
    } else {
        var.attrs.vpi_kind
    }
}

fn dims(v: &[(i32, i32)]) -> String {
    let mut s = String::from("vec![");
    for (l, r) in v {
        let _ = write!(s, "({l}, {r}), ");
    }
    s.push(']');
    s
}

/// Rust index suffix selecting flat element `e` of unpacked dimensions `un`.
fn elem_path(un: &[(i32, i32)]) -> String {
    let lens: Vec<usize> = un
        .iter()
        .map(|(l, r)| ((l - r).unsigned_abs() + 1) as usize)
        .collect();
    let mut s = String::new();
    for i in 0..lens.len() {
        let stride: usize = lens[i + 1..].iter().product();
        let _ = write!(s, "[(e / {stride}) % {}]", lens[i]);
    }
    s
}

/// Where a registered variable lives in the emitted `World`.
struct Slot {
    /// Unique suffix of its accessor functions.
    key: String,
    /// `World` field.
    field: String,
    /// Kernel cell index (for change notification).
    cell: usize,
    /// Index into the scope table.
    scope: usize,
}

/// Register an unpacked struct variable `s{i}` (a `Value::Array` of its members): the struct
/// itself (`VarKind::Struct`, no value) and every leaf bit-vector member under the dotted name
/// `var.member[.member]`, which `vpi_handle_by_name` and `vpi_iterate(vpiMember, ..)` resolve.
/// Members that are arrays or non-bit types are skipped.
fn struct_var(
    d: &Design,
    slot: &Slot,
    name: &str,
    ty: TypeId,
    dir: &str,
    s: &mut String,
    fns: &mut String,
) {
    let (i, sc) = (slot.key.as_str(), slot.scope);
    let _ = write!(
        fns,
        "unsafe fn vpi_get{i}(_w: *const (), _e: usize) -> BitVec {{ BitVec::zero(0) }}\nunsafe fn vpi_put{i}(_w: *mut (), _k: *mut (), _e: usize, _v: &BitVec) {{}}\n"
    );
    let _ = writeln!(
        s,
        "    t.vars.push(VarInfo {{ scope: {sc}, name: {name:?}.to_string(), kind: VK::Struct, width: 0, signed: false, four: false, vkind: 0, param: false, readonly: false, dir: Dir::{dir}, packed: Vec::new(), unpacked: Vec::new(), get: vpi_get{i}, put: vpi_put{i}, force: None }});"
    );
    let mut n = 0usize;
    struct_leaves(d, slot, name, ty, &mut Vec::new(), s, fns, &mut n);
}

#[allow(clippy::too_many_arguments)]
fn struct_leaves(
    d: &Design,
    slot: &Slot,
    name: &str,
    ty: TypeId,
    path: &mut Vec<usize>,
    s: &mut String,
    fns: &mut String,
    n: &mut usize,
) {
    let (i, sc, fld) = (slot.key.as_str(), slot.scope, slot.field.as_str());
    let Type::Struct { fields } = d.types.get(ty) else {
        return;
    };
    for (k, (fname, fty)) in fields.iter().enumerate() {
        path.push(k);
        let full = format!("{name}.{}", fname.as_str());
        if let Type::Struct { .. } = d.types.get(*fty) {
            let _ = writeln!(
                s,
                "    t.vars.push(VarInfo {{ scope: {sc}, name: {full:?}.to_string(), kind: VK::Struct, width: 0, signed: false, four: false, vkind: 0, param: false, readonly: false, dir: Dir::None, packed: Vec::new(), unpacked: Vec::new(), get: vpi_get_none, put: vpi_put_none, force: None }});"
            );
            struct_leaves(d, slot, &full, *fty, path, s, fns, n);
        } else if let Some(sh) = shape(d, *fty).filter(|sh| sh.unpacked.is_empty() && !sh.real) {
            *n += 1;
            let id = format!("{i}_{n}");
            let p = path
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            let _ = write!(
                fns,
                "unsafe fn vpi_get{id}(w: *const (), _e: usize) -> BitVec {{ let w = unsafe {{ &*(w as *const World) }}; match vpi_member(&w.{fld}, &[{p}]) {{ Some(Value::Bits(b)) => b.clone(), _ => BitVec::zero({})}} }}\nunsafe fn vpi_put{id}(w: *mut (), _k: *mut (), _e: usize, v: &BitVec) {{ let w = unsafe {{ &mut *(w as *mut World) }}; if let Some(m) = vpi_member_mut(&mut w.{fld}, &[{p}]) {{ *m = Value::Bits(ops::fit(v.clone(), {}, {})); }} }}\n",
                sh.width, sh.width, sh.four
            );
            let _ = writeln!(
                s,
                "    t.vars.push(VarInfo {{ scope: {sc}, name: {full:?}.to_string(), kind: VK::Bits, width: {}, signed: {}, four: {}, vkind: 0, param: false, readonly: false, dir: Dir::None, packed: {}, unpacked: Vec::new(), get: vpi_get{id}, put: vpi_put{id}, force: None }});",
                sh.width,
                sh.signed,
                sh.four,
                dims(&sh.packed)
            );
        }
        path.pop();
    }
}

/// The accessors of a packed struct or union variable, which its members slice.
struct PackedRoot<'a> {
    /// Suffix of the variable's `vpi_get`/`vpi_put` functions.
    key: &'a str,
    /// Table scope.
    scope: usize,
    /// `public_flat_rd`.
    readonly: bool,
}

/// Register the members of a packed struct or union variable `name` of type `ty` (clause 37.26:
/// `vpiMember`) as table variables `name.member`, each reading and writing its bit range of the
/// variable's value; nested packed structs and unions recurse (`base` is the bit offset of `ty`
/// within the variable). A member that is a packed struct/union is itself a `vpiStructVar` /
/// `vpiUnionVar` (kind 10/11).
#[allow(clippy::too_many_arguments)]
fn packed_members(
    d: &Design,
    ty: TypeId,
    name: &str,
    root: &PackedRoot<'_>,
    base: u32,
    n: &mut usize,
    s: &mut String,
    fns: &mut String,
) {
    let Type::Bits {
        view: Some(PackedView::Struct(fields) | PackedView::Union(fields)),
        ..
    } = d.types.get(ty)
    else {
        return;
    };
    for f in fields {
        let Some(sh) = shape(d, f.ty).filter(|sh| sh.unpacked.is_empty() && !sh.real) else {
            continue;
        };
        *n += 1;
        let (key, id, sc) = (root.key, format!("{}_m{n}", root.key), root.scope);
        let lsb = base + f.lsb;
        let full = format!("{name}.{}", f.name.as_str());
        let vkind = match d.types.get(f.ty) {
            Type::Bits {
                view: Some(PackedView::Struct(_)),
                ..
            } => 10,
            Type::Bits {
                view: Some(PackedView::Union(_)),
                ..
            } => 11,
            _ if sh.four => 0,
            _ => 1,
        };
        let _ = write!(
            fns,
            "unsafe fn vpi_get{id}(w: *const (), e: usize) -> BitVec {{ unsafe {{ vpi_get{key}(w, e) }}.sel({lsb}, {w}) }}\nunsafe fn vpi_put{id}(w: *mut (), k: *mut (), e: usize, v: &BitVec) {{ let mut p = unsafe {{ vpi_get{key}(w.cast_const(), e) }}; p.set_slice({lsb}, &ops::fit(v.clone(), {w}, {four})); unsafe {{ vpi_put{key}(w, k, e, &p) }}; }}\n",
            w = sh.width,
            four = sh.four
        );
        let _ = writeln!(
            s,
            "    t.vars.push(VarInfo {{ scope: {sc}, name: {full:?}.to_string(), kind: VK::Bits, width: {}, signed: {}, four: {}, vkind: {vkind}, param: false, readonly: {}, dir: Dir::None, packed: {}, unpacked: Vec::new(), get: vpi_get{id}, put: vpi_put{id}, force: None }});",
            sh.width,
            sh.signed,
            sh.four,
            root.readonly,
            dims(&sh.packed)
        );
        if vkind >= 10 {
            packed_members(d, f.ty, &full, root, lsb, n, s, fns);
        }
    }
}

/// The `<name>__VforceEn` and `<name>__VforceVal` controls of a `forceable` bit-vector variable
/// (V3Force): two public variables of the scope whose writes force the variable through the
/// kernel's force state (`Kernel::force_ctl`). Their values live in a thread-local pair (one
/// model per process); a write applies at once, so the next `eval` sees the forced value.
fn force_ctl_vars(
    name: &str,
    slot: &Slot,
    sh: &Shape,
    sc: usize,
    net: Option<(String, u8)>,
    s: &mut String,
    fns: &mut String,
) {
    let drivers = match &net {
        Some((df, res)) => format!(
            "if w.{df}.is_empty() {{ None }} else {{ Some(net::resolve_net({res}, &w.{df}, &w.strn, &w.{})) }}",
            slot.field
        ),
        None => "None".to_string(),
    };
    let (key, fld, cell) = (&slot.key, &slot.field, slot.cell);
    let (w, four) = (sh.width, sh.four);
    let _ = write!(
        fns,
        "thread_local! {{ static FC{key}: std::cell::RefCell<(BitVec, BitVec)> = std::cell::RefCell::new((BitVec::zero({w}), BitVec::zero({w}))); }}\n\
unsafe fn vpi_get_fe{key}(_w: *const (), _e: usize) -> BitVec {{ FC{key}.with(|c| c.borrow().0.clone()) }}\n\
unsafe fn vpi_get_fv{key}(_w: *const (), _e: usize) -> BitVec {{ FC{key}.with(|c| c.borrow().1.clone()) }}\n\
unsafe fn vpi_force_apply{key}(w: *mut (), k: *mut ()) {{ let w = unsafe {{ &mut *(w as *mut World) }}; let k = unsafe {{ &mut *(k as *mut Kernel<World>) }}; let (en, val) = FC{key}.with(|c| c.borrow().clone()); let drv: Option<BitVec> = {drivers}; if k.force_ctl({cell}, &mut w.{fld}, &en, &val, drv) && k.watched({cell}) {{ k.notify({cell}, &w.{fld}); }} }}\n\
unsafe fn vpi_put_fe{key}(w: *mut (), k: *mut (), _e: usize, v: &BitVec) {{ FC{key}.with(|c| c.borrow_mut().0 = ops::fit(v.clone(), {w}, {four})); unsafe {{ vpi_force_apply{key}(w, k) }}; }}\n\
unsafe fn vpi_put_fv{key}(w: *mut (), k: *mut (), _e: usize, v: &BitVec) {{ FC{key}.with(|c| c.borrow_mut().1 = ops::fit(v.clone(), {w}, {four})); unsafe {{ vpi_force_apply{key}(w, k) }}; }}\n"
    );
    for (suffix, g, p) in [("__VforceEn", "fe", "fe"), ("__VforceVal", "fv", "fv")] {
        let _ = writeln!(
            s,
            "    t.vars.push(VarInfo {{ scope: {sc}, name: {:?}.to_string(), kind: VK::Bits, width: {w}, signed: false, four: {four}, vkind: 0, param: false, readonly: false, dir: Dir::None, packed: {}, unpacked: Vec::new(), get: vpi_get_{g}{key}, put: vpi_put_{p}{key}, force: None }});",
            format!("{name}{suffix}"),
            dims(&sh.packed)
        );
    }
}

/// Helpers the struct-member accessors share (emitted once with the table).
const MEMBER_HELPERS: &str = "unsafe fn vpi_get_none(_w: *const (), _e: usize) -> BitVec { BitVec::zero(0) }\nunsafe fn vpi_put_none(_w: *mut (), _k: *mut (), _e: usize, _v: &BitVec) {}\nfn vpi_member<'a>(v: &'a Value, p: &[usize]) -> Option<&'a Value> {\n    match p.split_first() {\n        None => Some(v),\n        Some((k, rest)) => match v {\n            Value::Array(a) => vpi_member(a.get(*k)?, rest),\n            _ => None,\n        },\n    }\n}\nfn vpi_member_mut<'a>(v: &'a mut Value, p: &[usize]) -> Option<&'a mut Value> {\n    match p.split_first() {\n        None => Some(v),\n        Some((k, rest)) => match v {\n            Value::Array(a) => vpi_member_mut(a.get_mut(*k)?, rest),\n            _ => None,\n        },\n    }\n}\n";

/// The `vpi_register` function: scopes of every instance and the public variables of the top
/// instance that the emitted `World` can reach.
/// Full name of every instance, by instance index (the names `walk` gives the table scopes).
fn scope_full_names(d: &Design, top_scope: &str) -> Vec<(usize, String)> {
    fn go(
        d: &Design,
        i: carc_ir::InstId,
        prefix: Option<&str>,
        top: &str,
        out: &mut Vec<(usize, String)>,
    ) {
        let inst = &d.insts[i];
        let name = match prefix {
            None => top.to_string(),
            Some(p) => format!("{p}.{}", inst.name.as_str()),
        };
        out.push((i.index(), name.clone()));
        for &c in &inst.children {
            go(d, c, Some(&name), top, out);
        }
    }
    let mut out = Vec::new();
    go(d, d.tops[0], None, top_scope, &mut out);
    out
}

/// The static objects (`Design::vpi`): the pool, and which scope lists which object.
fn meta_code(d: &Design, scope_names: &[(usize, String)], s: &mut String) {
    for o in &d.vpi.objs {
        let name = match &o.name {
            Some(n) => format!("Some({n:?}.to_string())"),
            None => "None".to_string(),
        };
        let strs: Vec<String> = o
            .strs
            .iter()
            .map(|(k, v)| format!("({k}, {v:?}.to_string())"))
            .collect();
        let iters: Vec<String> = o
            .iters
            .iter()
            .map(|(k, v)| format!("({k}, vec!{v:?})"))
            .collect();
        let _ = writeln!(
            s,
            "    t.objs.push(carcilator_rt::native::vpi::ObjInfo {{ ty: {}, name: {name}, ints: vec!{:?}, strs: vec![{}], rels: vec!{:?}, iters: vec![{}], ranges: vec!{:?} }});",
            o.ty,
            o.ints,
            strs.join(", "),
            o.rels,
            iters.join(", "),
            o.ranges
        );
    }
    for c in &d.vpi.conns {
        if let Some((_, name)) = scope_names.iter().find(|(ii, _)| *ii == c.inst as usize) {
            // `@<instance>`: an interface port's interface, as that instance's scope name.
            let var = match c
                .var
                .strip_prefix('@')
                .and_then(|n| n.parse::<usize>().ok())
            {
                Some(n) => match scope_names.iter().find(|(ii, _)| *ii == n) {
                    Some((_, t)) => format!("@{t}"),
                    None => continue,
                },
                None => c.var.clone(),
            };
            let _ = writeln!(
                s,
                "    t.conns.push(({name:?}.to_string(), {:?}.to_string(), {var:?}.to_string()));",
                c.port
            );
        }
    }
    for it in &d.vpi.items {
        for (ii, name) in scope_names {
            if d.insts[carc_ir::InstId::new(*ii)].def.index() != it.def as usize {
                continue;
            }
            let full = match it.scope.trim_end_matches('.') {
                "" => name.clone(),
                p => format!("{name}.{p}"),
            };
            if it.iter == -5 {
                let _ = writeln!(
                    s,
                    "    t.drivers.push(({:?}.to_string(), {}));",
                    format!("{name}.{}", it.scope),
                    it.obj
                );
            } else if it.iter == -1 || it.iter == -4 {
                let _ = writeln!(
                    s,
                    "    t.scope_ty.push(({full:?}.to_string(), {}));",
                    it.obj
                );
            } else {
                let _ = writeln!(
                    s,
                    "    t.items.push(({full:?}.to_string(), {}, {}));",
                    it.iter, it.obj
                );
            }
        }
    }
}

fn table_code(d: &Design, main_rs: &str, top_scope: &str, lrm: bool) -> String {
    let mut s = String::from(
        "fn vpi_register() {\n    use carcilator_rt::native::vpi::{Dir, ScopeInfo, ScopeKind, SystfArg, Table, VarInfo, VarKind as VK};\n    let mut t = Table::default();\n",
    );
    let _ = writeln!(s, "    t.lrm = {lrm};");
    // Scopes: depth-first from the top; names are dotted paths.
    fn walk(
        d: &Design,
        i: carc_ir::InstId,
        prefix: Option<&str>,
        top_scope: &str,
        s: &mut String,
        n: &mut usize,
        scope_of: &mut Vec<(usize, usize)>,
    ) {
        let inst = &d.insts[i];
        let def = &d.defs[inst.def];
        let name = match prefix {
            None => top_scope.to_string(),
            Some(p) => format!("{p}.{}", inst.name.as_str()),
        };
        let kind = match def.kind {
            DefKind::Interface => "Interface",
            _ => "Module",
        };
        let _ = writeln!(
            s,
            "    t.scopes.push(ScopeInfo {{ name: {name:?}.to_string(), defname: {:?}.to_string(), timeunit: {}, kind: ScopeKind::{kind} }});",
            def.name.as_str(),
            def.time_unit.0
        );
        scope_of.push((i.index(), *n));
        *n += 1;
        for &c in &inst.children {
            walk(d, c, Some(&name), top_scope, s, n, scope_of);
        }
    }
    let mut n = 0usize;
    let mut scope_of = Vec::new();
    walk(d, d.tops[0], None, top_scope, &mut s, &mut n, &mut scope_of);
    let scope_names = scope_full_names(d, top_scope);
    let mut fns = String::new();
    // First kernel cell of each instance (`hier.rs`: cells are numbered instance by instance).
    let mut cellbase = Vec::new();
    let mut ncell = 0usize;
    for inst in d.insts.iter() {
        cellbase.push(ncell);
        ncell += d.defs[inst.def].vars.len();
    }
    // Public variables of every instance whose storage the emitted `World` lays out as a plain
    // field: `s{var}` (single-instance kernel layout) or `i{inst}.s{var}` (hierarchy layout,
    // the per-instance `WI{inst}` struct).
    // A variable aliased to another instance's storage (an interface or by-reference port) has no
    // field of its own and is not registered.
    for &(ii, sc) in &scope_of {
        let def = &d.defs[d.insts[carc_ir::InstId::new(ii)].def];
        for (vid, var) in def.vars.iter_enumerated() {
            if !var.attrs.public && !var.attrs.forceable {
                continue;
            }
            let i = vid.index();
            let dir = match &var.kind {
                VarKind::Variable { .. } | VarKind::Net { .. } => "None",
                VarKind::Port { dir } => match dir {
                    PortDir::Input => "In",
                    PortDir::Output => "Out",
                    _ => "InOut",
                },
                _ => continue,
            };
            // The hierarchy layout (`WI{inst}` structs) is told from the single-instance one by
            // the struct: both have a `pub s{i}` field text.
            let slot = if let Some(body) = inst_struct(main_rs, ii) {
                if !body.contains(&format!("    pub s{i}: ")) {
                    continue;
                }
                Slot {
                    key: format!("{ii}_{i}"),
                    field: format!("i{ii}.s{i}"),
                    cell: cellbase[ii] + i,
                    scope: sc,
                }
            } else if d.insts.len() == 1
                && let Some(ty) = static_field(main_rs, i)
            {
                // Held by the static partition (`w.sd.v{i}`, a plain unsigned integer): the
                // accessors go through it, and a store marks the static part's input dirty.
                let Some(sh) = shape(d, var.ty)
                    .filter(|sh| sh.unpacked.is_empty() && !sh.real && !sh.four && sh.width <= 128)
                else {
                    continue;
                };
                let mask = if sh.width >= 128 {
                    "u128::MAX".to_string()
                } else {
                    format!("{}u128", (1u128 << sh.width) - 1)
                };
                let (get, from) = if ty == "bool" {
                    (
                        format!("bv({}, u128::from(w.sd.v{i}))", sh.width),
                        format!("w.sd.v{i} = x != 0;"),
                    )
                } else {
                    (
                        format!("bv({}, w.sd.v{i} as u128)", sh.width),
                        format!("w.sd.v{i} = (x & {mask}) as {ty};"),
                    )
                };
                let key = format!("{i}");
                let _ = write!(
                    fns,
                    "unsafe fn vpi_get{key}(w: *const (), _e: usize) -> BitVec {{ let w = unsafe {{ &*(w as *const World) }}; {get} }}\nunsafe fn vpi_put{key}(w: *mut (), k: *mut (), _e: usize, v: &BitVec) {{ let w = unsafe {{ &mut *(w as *mut World) }}; let k = unsafe {{ &mut *(k as *mut Kernel<World>) }}; let l = v.val_plane(); let x = (l.first().copied().unwrap_or(0) as u128) | ((l.get(1).copied().unwrap_or(0) as u128) << 64); {from} k.dirty_in({i}); if k.watched({i}) {{ k.notify_u({i}, {w}, x & {mask}); }} }}\n",
                    w = sh.width
                );
                let kind = match &var.kind {
                    VarKind::Port { .. } => dir,
                    _ => "None",
                };
                let _ = writeln!(
                    s,
                    "    t.vars.push(VarInfo {{ scope: {sc}, name: {:?}.to_string(), kind: VK::Bits, width: {}, signed: {}, four: false, vkind: {}, param: false, readonly: {}, dir: Dir::{kind}, packed: {}, unpacked: Vec::new(), get: vpi_get{key}, put: vpi_put{key}, force: None }});",
                    var.name.as_str(),
                    sh.width,
                    sh.signed,
                    vpi_kind(var),
                    var.attrs.public_rd,
                    dims(&sh.packed)
                );
                continue;
            } else if d.insts.len() == 1 && main_rs.contains(&format!("    pub s{i}: ")) {
                Slot {
                    key: format!("{i}"),
                    field: format!("s{i}"),
                    cell: i,
                    scope: sc,
                }
            } else {
                continue;
            };
            let (key, fld, cell, sc) = (&slot.key, &slot.field, slot.cell, slot.scope);
            if let Type::Struct { .. } = d.types.get(var.ty) {
                let first = s.len();
                struct_var(d, &slot, var.name.as_str(), var.ty, dir, &mut s, &mut fns);
                // The struct variable is the first table entry `struct_var` makes (its members follow).
                if let Some(ts) = var.attrs.vpi_ts
                    && let Some(at) = s[first..].find("t.vars.push(")
                {
                    let end = first
                        + at
                        + s[first + at..]
                            .find('\n')
                            .map_or(s.len() - first - at, |e| e + 1);
                    s.insert_str(
                        end,
                        &format!("    t.var_ts.push((t.vars.len() - 1, {ts}));\n"),
                    );
                }
                continue;
            }
            if matches!(d.types.get(var.ty), Type::String)
                && matches!(var.kind, VarKind::Variable { .. })
            {
                // A `string` variable (`Vec<u8>`, text order): a `vpiStringVar` whose value is
                // its bytes (`vpiStringVal`), most significant character first.
                let _ = write!(
                    fns,
                    "unsafe fn vpi_get{key}(w: *const (), _e: usize) -> BitVec {{ let w = unsafe {{ &*(w as *const World) }}; let b = &w.{fld}; if b.is_empty() {{ return BitVec::zero(8); }} let mut planes = vec![0u64; b.len().div_ceil(8)]; for (j, &c) in b.iter().rev().enumerate() {{ planes[j / 8] |= u64::from(c) << ((j % 8) * 8); }} BitVec::from_planes(b.len() as u32 * 8, &planes, &[]) }}\nunsafe fn vpi_put{key}(w: *mut (), _k: *mut (), _e: usize, v: &BitVec) {{ let w = unsafe {{ &mut *(w as *mut World) }}; let n = (v.width() / 8) as usize; let mut out = Vec::with_capacity(n); for j in (0..n).rev() {{ let c = v.sel(j as i64 * 8, 8).low_u64() as u8; if c != 0 || !out.is_empty() {{ out.push(c); }} }} w.{fld} = out; }}\n"
                );
                let _ = writeln!(
                    s,
                    "    t.vars.push(VarInfo {{ scope: {sc}, name: {:?}.to_string(), kind: VK::Str, width: 8, signed: false, four: false, vkind: 0, param: false, readonly: {}, dir: Dir::{dir}, packed: Vec::new(), unpacked: Vec::new(), get: vpi_get{key}, put: vpi_put{key}, force: None }});",
                    var.name.as_str(),
                    var.attrs.public_rd
                );
                if let Some(ts) = var.attrs.vpi_ts {
                    let _ = writeln!(s, "    t.var_ts.push((t.vars.len() - 1, {ts}));");
                }
                continue;
            }
            let Some(mut sh) = shape(d, var.ty) else {
                continue;
            };
            if lrm && !var.attrs.vpi_packed.is_empty() {
                sh.packed = var.attrs.vpi_packed.clone();
            }
            if var.attrs.forceable
                && sh.unpacked.is_empty()
                && !sh.real
                && matches!(var.kind, VarKind::Variable { .. } | VarKind::Net { .. })
            {
                // A resolved net (hierarchy layout, a driver list `d{var}`) re-resolves on release.
                let net = inst_struct(main_rs, ii)
                    .filter(|b| b.contains(&format!("    pub d{i}: ")))
                    .map(|_| {
                        let k: u8 = match &var.kind {
                            VarKind::Net { resolution, .. } => match resolution {
                                carc_ir::Resolution::Wand => 1,
                                carc_ir::Resolution::Wor => 2,
                                carc_ir::Resolution::Tri0 => 3,
                                carc_ir::Resolution::Tri1 => 4,
                                carc_ir::Resolution::Trireg => 5,
                                _ => 0,
                            },
                            _ => 0,
                        };
                        let two = !def.four_state;
                        (format!("i{ii}.d{i}"), if two { k | 0x80 } else { k })
                    });
                force_ctl_vars(var.name.as_str(), &slot, &sh, sc, net, &mut s, &mut fns);
            }
            if !var.attrs.public {
                continue;
            }
            let path = elem_path(&sh.unpacked);
            let f = format!("w.{fld}{path}");
            let (get, put, kind) = if sh.real {
                (
                    format!("BitVec::from_u64(64, {f}.to_bits())"),
                    format!("{f} = f64::from_bits(v.low_u64());"),
                    "Real",
                )
            } else {
                let notify = if sh.unpacked.is_empty() {
                    format!("if k.watched({cell}) {{ k.notify({cell}, &w.{fld}); }}")
                } else {
                    String::new()
                };
                (
                    format!("{f}.clone()"),
                    format!(
                        "{f} = ops::fit(v.clone(), {}, {}); {notify}",
                        sh.width, sh.four
                    ),
                    "Bits",
                )
            };
            let _ = write!(
                fns,
                "unsafe fn vpi_get{key}(w: *const (), e: usize) -> BitVec {{ let w = unsafe {{ &*(w as *const World) }}; {get} }}\nunsafe fn vpi_put{key}(w: *mut (), k: *mut (), e: usize, v: &BitVec) {{ let w = unsafe {{ &mut *(w as *mut World) }}; let k = unsafe {{ &mut *(k as *mut Kernel<World>) }}; {put} }}\n"
            );
            // `vpi_put_value` with vpiForceFlag/vpiReleaseFlag: a variable, port or net that is one
            // bit-vector cell. A resolved net of the hierarchy layout (a driver list `d{var}`)
            // takes the drivers' value again when released.
            let forceable = !sh.real
                && sh.unpacked.is_empty()
                && matches!(
                    var.kind,
                    VarKind::Variable { .. } | VarKind::Port { .. } | VarKind::Net { .. }
                );
            if forceable {
                let redrive = match inst_struct(main_rs, ii)
                    .filter(|b| b.contains(&format!("    pub d{i}: ")))
                    .filter(|_| matches!(var.kind, VarKind::Net { .. }))
                {
                    Some(_) => {
                        let k: u8 = match &var.kind {
                            VarKind::Net { resolution, .. } => match resolution {
                                carc_ir::Resolution::Wand => 1,
                                carc_ir::Resolution::Wor => 2,
                                carc_ir::Resolution::Tri0 => 3,
                                carc_ir::Resolution::Tri1 => 4,
                                carc_ir::Resolution::Trireg => 5,
                                _ => 0,
                            },
                            _ => 0,
                        };
                        let k = if def.four_state { k } else { k | 0x80 };
                        format!(
                            "if !w.i{ii}.d{i}.is_empty() {{ let drv = net::resolve_net({k}, &w.i{ii}.d{i}, &w.strn, &w.{fld}); w.{fld} = match m {{ Some(m) => w.{fld}.merge_masked(&drv, m), None => drv }}; }} "
                        )
                    }
                    None => String::new(),
                };
                let _ = writeln!(
                    fns,
                    "unsafe fn vpi_force{key}(w: *mut (), k: *mut (), _e: usize, v: Option<&BitVec>, m: Option<&BitVec>) {{ let w = unsafe {{ &mut *(w as *mut World) }}; let k = unsafe {{ &mut *(k as *mut Kernel<World>) }}; match v {{ Some(v) => {{ w.{fld} = ops::fit(v.clone(), {}, {}); k.force_mark({cell}, m.cloned()); if k.watched({cell}) {{ k.notify({cell}, &w.{fld}); }} }} None => {{ if k.force_release({cell}, m.cloned()).is_some() {{ {redrive}if k.watched({cell}) {{ k.notify({cell}, &w.{fld}); }} }} }} }} }}",
                    sh.width, sh.four
                );
            }
            let force = if forceable {
                format!("Some(vpi_force{key})")
            } else {
                "None".to_string()
            };
            let _ = writeln!(
                s,
                "    t.vars.push(VarInfo {{ scope: {sc}, name: {:?}.to_string(), kind: VK::{kind}, width: {}, signed: {}, four: {}, vkind: {}, param: false, readonly: {}, dir: Dir::{dir}, packed: {}, unpacked: {}, get: vpi_get{key}, put: vpi_put{key}, force: {force} }});",
                var.name.as_str(),
                sh.width,
                sh.signed,
                sh.four,
                vpi_kind(var),
                var.attrs.public_rd,
                dims(&sh.packed),
                dims(&sh.unpacked)
            );
            if let Some(ts) = var.attrs.vpi_ts {
                let _ = writeln!(s, "    t.var_ts.push((t.vars.len() - 1, {ts}));");
            }
            if lrm && sh.unpacked.is_empty() && !sh.real && matches!(vpi_kind(var), 10 | 11) {
                let mut n = 0usize;
                packed_members(
                    d,
                    var.ty,
                    var.name.as_str(),
                    &PackedRoot {
                        key,
                        scope: sc,
                        readonly: var.attrs.public_rd,
                    },
                    0,
                    &mut n,
                    &mut s,
                    &mut fns,
                );
            }
        }
    }
    // Parameters (`public`): constants, read through a getter that rebuilds the value.
    for &(ii, sc) in &scope_of {
        let def = &d.defs[d.insts[carc_ir::InstId::new(ii)].def];
        for (vid, var) in def.vars.iter_enumerated() {
            let VarKind::Param { value } = &var.kind else {
                continue;
            };
            if !var.attrs.public {
                continue;
            }
            let key = format!("p{ii}_{}", vid.index());
            // Aggregate constants (unpacked arrays of constants) flatten to their leaves.
            fn leaves<'c>(c: &'c carc_ir::Const, out: &mut Vec<&'c carc_ir::Const>) {
                match c {
                    carc_ir::Const::Aggregate(v) => v.iter().for_each(|e| leaves(e, out)),
                    _ => out.push(c),
                }
            }
            let mut lv = Vec::new();
            leaves(value, &mut lv);
            let leaf_expr = |c: &carc_ir::Const| -> Option<(String, &'static str, u32, bool)> {
                Some(match c {
                    carc_ir::Const::Bits(b) => (crate::ty::bits_expr(b), "Bits", b.width, b.signed),
                    carc_ir::Const::Real(r) => (
                        format!("BitVec::from_u64(64, {:#x}u64)", r.to_bits()),
                        "Real",
                        64,
                        true,
                    ),
                    carc_ir::Const::Str(t) => {
                        let mut planes = Vec::new();
                        for chunk in t.as_bytes().rchunks(8) {
                            let mut w = 0u64;
                            for &b in chunk {
                                w = (w << 8) | u64::from(b);
                            }
                            planes.push(format!("{w:#x}"));
                        }
                        (
                            format!(
                                "BitVec::from_planes({}, &[{}], &[])",
                                t.len() * 8,
                                planes.join(", ")
                            ),
                            "Str",
                            (t.len() * 8) as u32,
                            false,
                        )
                    }
                    _ => return None,
                })
            };
            let exprs: Vec<_> = lv.iter().map(|c| leaf_expr(c)).collect();
            let Some(Some((_, kind, width, signed))) = exprs.first() else {
                continue;
            };
            if exprs.iter().any(Option::is_none) {
                continue;
            }
            let (kind, width, signed) = (*kind, *width, *signed);
            let signed = signed || d.types.bits_info(var.ty).is_some_and(|i| i.signed);
            let sh = shape(d, var.ty);
            let (packed, unpacked) = sh.map(|sh| (sh.packed, sh.unpacked)).unwrap_or_default();
            let get = if exprs.len() == 1 {
                exprs[0].as_ref().map(|e| e.0.clone()).unwrap_or_default()
            } else {
                let mut m = String::from("match e {");
                for (k, e) in exprs.iter().enumerate() {
                    let _ = write!(
                        m,
                        " {k} => {},",
                        e.as_ref().map(|e| e.0.as_str()).unwrap_or("")
                    );
                }
                m.push_str(" _ => BitVec::zero(1) }");
                m
            };
            let _ = writeln!(
                fns,
                "unsafe fn vpi_get{key}(_w: *const (), e: usize) -> BitVec {{ let _ = e; {get} }}\nunsafe fn vpi_put{key}(_w: *mut (), _k: *mut (), _e: usize, _v: &BitVec) {{}}"
            );
            let _ = writeln!(
                s,
                "    t.vars.push(VarInfo {{ scope: {sc}, name: {:?}.to_string(), kind: VK::{kind}, width: {width}, signed: {signed}, four: false, vkind: 0, param: true, readonly: true, dir: Dir::None, packed: {}, unpacked: {}, get: vpi_get{key}, put: vpi_put{key}, force: None }});",
                var.name.as_str(),
                dims(&packed),
                dims(&unpacked)
            );
            if let Some(ts) = var.attrs.vpi_ts {
                let _ = writeln!(s, "    t.var_ts.push((t.vars.len() - 1, {ts}));");
            }
            if var.attrs.vpi_local {
                let _ = writeln!(s, "    t.local_params.push(t.vars.len() - 1);");
            }
        }
    }
    meta_code(d, &scope_names, &mut s);
    for site in &d.systf {
        let args: Vec<String> = site
            .args
            .iter()
            .map(|a| {
                format!(
                    "SystfArg {{ width: {}, konst: {}, real: {}, var: {} }}",
                    a.width,
                    a.konst,
                    a.real,
                    match &a.var {
                        Some(v) => format!("Some({v:?}.to_string())"),
                        None => "None".to_string(),
                    }
                )
            })
            .collect();
        let _ = writeln!(
            s,
            "    t.systf.push(carcilator_rt::native::vpi::SystfSite {{ name: {:?}.to_string(), file: {:?}.to_string(), line: {}, args: vec![{}] }});",
            site.name,
            site.at.0,
            site.at.1,
            args.join(", ")
        );
    }
    s.push_str("    carcilator_rt::native::vpi::register_table(t);\n}\n\n");
    // Table scope of each instance, for the handle of a Rust `$c` (`carcilator_rt::inline`).
    let mut of = vec![usize::MAX; d.insts.len()];
    for &(ii, sc) in &scope_of {
        of[ii] = sc;
    }
    let _ = writeln!(
        s,
        "#[allow(dead_code)]\nfn inline_scope(inst: usize) -> usize {{\n    const OF: [usize; {}] = {of:?};\n    OF.get(inst).copied().unwrap_or(usize::MAX)\n}}\n",
        of.len()
    );
    s.push_str(&fns);
    if fns.contains("vpi_member(") || fns.contains("vpi_get_none") {
        s.push_str(MEMBER_HELPERS);
    }
    s
}

/// Does any variable of the top definition carry the `public` attribute?
pub(crate) fn has_public(d: &Design) -> bool {
    d.defs.iter().any(|def| {
        def.vars
            .iter()
            .any(|v| v.attrs.public && !matches!(v.kind, VarKind::Param { .. }))
    })
}

/// Register the model's table without the rest of `--vpi` (the handle of a Rust `$c` reads
/// public variables through it).
pub(crate) fn apply_table(d: &Design, main_rs: String, top_scope: &str, lrm: bool) -> String {
    let table = table_code(d, &main_rs, top_scope, lrm);
    let mut s = main_rs;
    for pat in [
        "    let mut k: Kernel<World> = Kernel::new(",
        "    let k: Kernel<World> = Kernel::new(",
    ] {
        if let Some(p) = s.find(pat) {
            s.insert_str(p, "    vpi_register();\n");
            break;
        }
    }
    s.push('\n');
    s.push_str(&table);
    s
}

/// Turn the emitted `main_rs` into a `--vpi` program. `top_scope` is the name of the top scope
/// (`t`, or `top.t` under a driver main).
pub(crate) fn apply(
    d: &Design,
    main_rs: String,
    top_scope: &str,
    nonfatal: bool,
    lrm: bool,
) -> String {
    let init = if nonfatal {
        "carcilator_vpi::init();\n    carcilator_vpi::set_fatal_on_error(false);"
    } else {
        "carcilator_vpi::init();"
    };
    let table = table_code(d, &main_rs, top_scope, lrm);
    let mut s = main_rs;
    // Register in `make`, before the kernel exists.
    for pat in [
        "    let mut k: Kernel<World> = Kernel::new(",
        "    let k: Kernel<World> = Kernel::new(",
    ] {
        if let Some(p) = s.find(pat) {
            s.insert_str(p, "    vpi_register();\n");
            break;
        }
    }
    // The event-kernel main: install the hooks before the command line is parsed and run the
    // `--vpi` loop.
    s = s.replacen(
        "    let mut ctx = Context::new();\n    ctx.command_args(",
        &format!(
            "    {init}\n    std::hint::black_box(carcilator_vpi::force_link());\n    let mut ctx = Context::new();\n    ctx.command_args("
        ),
        1,
    );
    s = s.replacen(
        "let exit = run_kernel(&mut k, &mut w);",
        "let exit = match carcilator_rt::native::vpi::hooks() {\n        Some(h) => k.run_vpi(&mut w, h),\n        None => run_kernel(&mut k, &mut w),\n    };",
        1,
    );
    // A driver main (`sim_main` + testbench `real_main`): DPI/VPI calls reach the shared
    // context through the thread context.
    s = s.replacen(
        "    let ctx = ContextRef::new();\n    let mut top =",
        "    carcilator_vpi::init();\n    std::hint::black_box(carcilator_vpi::force_link());\n    let ctx = ContextRef::new();\n    carcilator_vpi::set_thread_context(Some(ctx.clone()));\n    let mut top =",
        1,
    );
    s.push('\n');
    s.push_str(&table);
    s
}

/// The type of variable `v`'s field in the static partition's state `D0` (`pub v{v}: u8,`) when
/// it is a plain unsigned integer or `bool`.
fn static_field(main_rs: &str, v: usize) -> Option<&str> {
    let head = "pub struct D0 {\n";
    let start = main_rs.find(head)? + head.len();
    let len = main_rs[start..].find("\n}\n")?;
    let body = &main_rs[start..start + len];
    let line = body.lines().find_map(|l| {
        l.trim()
            .strip_prefix(&format!("pub v{v}: "))
            .map(|t| t.trim_end_matches(','))
    })?;
    matches!(line, "u8" | "u16" | "u32" | "u64" | "u128" | "bool").then_some(line)
}

/// The body of the hierarchy layout's per-instance storage struct `WI{inst}`, if it exists.
fn inst_struct(main_rs: &str, inst: usize) -> Option<&str> {
    let head = format!("pub struct WI{inst} {{\n");
    let start = main_rs.find(&head)? + head.len();
    let len = main_rs[start..].find("\n}\n")?;
    Some(&main_rs[start..start + len + 1])
}
