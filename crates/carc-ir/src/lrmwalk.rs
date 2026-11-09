// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The dumpable design of an IEEE 1800-2023 clause 21.7 VCD (`$dumpvars`): the scope tree and
//! the variables a four-state VCD can hold, in one depth-first order shared by the interpreter
//! and the native generator, so both name and order the file the same way.
//!
//! A VCD holds scalars, vectors and reals; memories (unpacked arrays), strings, classes and
//! other aggregates are not dumped (21.7.2.1: "Strength information and memories are not
//! dumped"). A variable named `__...` is a compiler temporary and one marked `no_trace` is
//! excluded by the user.

use crate::{DefKind, Design, Idx, InstId, NetKind, PackedView, PortDir, Type, VarId, VarKind};

/// One step of the walk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LrmWalk {
    /// `$scope module <name>`.
    Push { name: String },
    /// `$upscope`.
    Pop,
    /// One `$var`.
    Var(LrmWalkVar),
}

/// A dumpable variable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LrmWalkVar {
    pub inst: InstId,
    pub var: VarId,
    pub name: String,
    /// The VCD `var_type` keyword (`reg`, `integer`, `wire`, `real`, `parameter`, ...).
    pub ty: &'static str,
    pub real: bool,
    pub width: u32,
    /// `[msb:lsb]` of a vector; `None` for a scalar.
    pub range: Option<(i32, i32)>,
}

fn net_type(k: &NetKind) -> &'static str {
    match k {
        NetKind::Tri => "tri",
        NetKind::Wand => "wand",
        NetKind::Wor => "wor",
        NetKind::Triand => "triand",
        NetKind::Trior => "trior",
        NetKind::Tri0 => "tri0",
        NetKind::Tri1 => "tri1",
        NetKind::Supply0 => "supply0",
        NetKind::Supply1 => "supply1",
        NetKind::Trireg => "trireg",
        NetKind::Wire | NetKind::Uwire | NetKind::User => "wire",
    }
}

/// Describe variable `v` of instance `inst` for the dump, or `None` when it is not dumped.
fn describe(d: &Design, inst: InstId, v: VarId) -> Option<LrmWalkVar> {
    let def = &d.defs[d.insts[inst].def];
    let var = &def.vars[v];
    let name = var.name.as_str();
    if name.is_empty()
        || name.starts_with([' ', '$'])
        || name.starts_with("__")
        || var.attrs.no_trace
    {
        return None;
    }
    let t = &d.types;
    let mut ty = var.ty;
    if matches!(t.get(ty), Type::Unpacked { .. }) {
        return None;
    }
    if matches!(t.get(ty), Type::Event) {
        return Some(LrmWalkVar {
            inst,
            var: v,
            name: name.to_string(),
            ty: "event",
            real: false,
            width: 1,
            range: None,
        });
    }
    let (real, width, signed, four, range) = if matches!(t.get(ty), Type::Real(_)) {
        (true, 64, true, false, None)
    } else {
        let bi = t.bits_info(ty)?;
        let mut packed = Vec::new();
        while let Type::Bits {
            view: Some(PackedView::Array { range, elem }),
            ..
        } = t.get(ty)
        {
            packed.push((range.left, range.right));
            ty = *elem;
        }
        let range = match packed.as_slice() {
            [(l, r)] => Some((*l, *r)),
            _ if bi.width > 1 => Some((bi.width as i32 - 1, 0)),
            _ => None,
        };
        (false, bi.width, bi.signed, bi.four_state, range)
    };
    let kw = match &var.kind {
        VarKind::Param { .. } => "parameter",
        VarKind::Net { kind, .. } => net_type(kind),
        VarKind::Port { dir } => match dir {
            PortDir::Input | PortDir::Inout => "wire",
            _ if real => "real",
            _ => "reg",
        },
        VarKind::Variable { .. } if real => "real",
        VarKind::Variable { .. } if width == 32 && signed && four && range == Some((31, 0)) => {
            "integer"
        }
        VarKind::Variable { .. } => "reg",
    };
    Some(LrmWalkVar {
        inst,
        var: v,
        name: name.to_string(),
        ty: if real && kw == "wire" { "real" } else { kw },
        real,
        width,
        range: if real { None } else { range },
    })
}

fn walk_inst(d: &Design, inst: InstId, name: &str, out: &mut Vec<LrmWalk>) {
    out.push(LrmWalk::Push {
        name: name.to_string(),
    });
    let def = &d.defs[d.insts[inst].def];
    let _ = DefKind::Interface; // interfaces are scopes like modules (`$scope module`)
    for v in 0..def.vars.len() {
        if let Some(w) = describe(d, inst, VarId::new(v)) {
            out.push(LrmWalk::Var(w));
        }
    }
    for &c in &d.insts[inst].children {
        let cn = d.insts[c].name.as_str().to_string();
        walk_inst(d, c, &cn, out);
    }
    out.push(LrmWalk::Pop);
}

/// The dumpable design: every top instance with its variables and children.
pub fn lrm_walk(d: &Design) -> Vec<LrmWalk> {
    let mut out = Vec::new();
    for &top in &d.tops {
        let full = d.insts[top].name.as_str();
        // A run under a driver main names the model `<model>.<module>`; the module is the top.
        let name = full.split_once('.').map_or(full, |(_, b)| b);
        walk_inst(d, top, name, &mut out);
    }
    out
}

/// Whether the design runs a clause 21.7 `$dumpvars` in LRM mode (`SysFn::DumpVars { lrm }`).
pub fn design_dumps_lrm(d: &Design) -> bool {
    use crate::{Op, SysFn};
    let any = |b: &crate::Body| {
        b.values
            .iter()
            .any(|v| matches!(&v.op, Op::SysCall(SysFn::DumpVars { lrm: true, .. }, _)))
    };
    d.defs.iter().any(|def| def.bodies.iter().any(any))
        || d.packages.iter().any(|p| p.bodies.iter().any(any))
}
