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

/// The `vpi_register` function: scopes of every instance and the public variables of the top
/// instance that the emitted `World` can reach.
fn table_code(d: &Design, main_rs: &str, top_scope: &str) -> String {
    let mut s = String::from(
        "fn vpi_register() {\n    use carcilator_rt::native::vpi::{Dir, ScopeInfo, ScopeKind, Table, VarInfo, VarKind as VK};\n    let mut t = Table::default();\n",
    );
    // Scopes: depth-first from the top; names are dotted paths.
    fn walk(
        d: &Design,
        i: carc_ir::InstId,
        prefix: Option<&str>,
        top_scope: &str,
        s: &mut String,
        n: &mut usize,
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
        *n += 1;
        for &c in &inst.children {
            walk(d, c, Some(&name), top_scope, s, n);
        }
    }
    let mut n = 0usize;
    walk(d, d.tops[0], None, top_scope, &mut s, &mut n);
    let mut fns = String::new();
    // Variables of the top instance (scope 0) when the kernel emitter laid them out.
    if d.insts.len() == 1 {
        let def = &d.defs[d.insts[d.tops[0]].def];
        for (vid, var) in def.vars.iter_enumerated() {
            if !var.attrs.public {
                continue;
            }
            let i = vid.index();
            let dir = match &var.kind {
                VarKind::Variable { .. } => "None",
                VarKind::Port { dir } => match dir {
                    PortDir::Input => "In",
                    PortDir::Output => "Out",
                    _ => "InOut",
                },
                _ => continue,
            };
            if !main_rs.contains(&format!("    pub s{i}: ")) {
                continue;
            }
            let Some(sh) = shape(d, var.ty) else { continue };
            let path = elem_path(&sh.unpacked);
            let f = format!("w.s{i}{path}");
            let (get, put, kind) = if sh.real {
                (
                    format!("BitVec::from_u64(64, {f}.to_bits())"),
                    format!("{f} = f64::from_bits(v.low_u64());"),
                    "Real",
                )
            } else {
                let notify = if sh.unpacked.is_empty() {
                    format!("if k.watched({i}) {{ k.notify({i}, &w.s{i}); }}")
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
                "unsafe fn vpi_get{i}(w: *const (), e: usize) -> BitVec {{ let w = unsafe {{ &*(w as *const World) }}; {get} }}\nunsafe fn vpi_put{i}(w: *mut (), k: *mut (), e: usize, v: &BitVec) {{ let w = unsafe {{ &mut *(w as *mut World) }}; let k = unsafe {{ &mut *(k as *mut Kernel<World>) }}; {put} }}\n"
            );
            let _ = writeln!(
                s,
                "    t.vars.push(VarInfo {{ scope: 0, name: {:?}.to_string(), kind: VK::{kind}, width: {}, signed: {}, four: {}, dir: Dir::{dir}, packed: {}, unpacked: {}, get: vpi_get{i}, put: vpi_put{i} }});",
                var.name.as_str(),
                sh.width,
                sh.signed,
                sh.four,
                dims(&sh.packed),
                dims(&sh.unpacked)
            );
        }
    }
    s.push_str("    carcilator_rt::native::vpi::register_table(t);\n}\n\n");
    s.push_str(&fns);
    s
}

/// Does any variable of the top definition carry the `public` attribute?
pub(crate) fn has_public(d: &Design) -> bool {
    d.tops.first().is_some_and(|&t| {
        d.defs[d.insts[t].def]
            .vars
            .iter()
            .any(|v| v.attrs.public && !matches!(v.kind, VarKind::Param { .. }))
    })
}

/// Turn the emitted `main_rs` into a `--vpi` program. `top_scope` is the name of the top scope
/// (`t`, or `top.t` under a driver main).
pub(crate) fn apply(d: &Design, main_rs: String, top_scope: &str) -> String {
    let table = table_code(d, &main_rs, top_scope);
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
        "    carcilator_vpi::init();\n    std::hint::black_box(carcilator_vpi::force_link());\n    let mut ctx = Context::new();\n    ctx.command_args(",
        1,
    );
    s = s.replacen(
        "let exit = k.run(&mut w);",
        "let exit = match carcilator_rt::native::vpi::hooks() {\n        Some(h) => k.run_vpi(&mut w, h),\n        None => k.run(&mut w),\n    };",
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
