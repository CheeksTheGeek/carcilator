// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The dumpable design of an IEEE 1800-2023 clause 21.7 VCD (`$dumpvars`): the scope tree and
//! the variables a four-state VCD can hold, in one depth-first order shared by the interpreter
//! and the native generator, so both name and order the file the same way.
//!
//! A VCD holds scalars, vectors and reals; memories (unpacked arrays), strings, classes and
//! other aggregates are not dumped (21.7.2.1: "Strength information and memories are not
//! dumped"). A variable named `__...` is a compiler temporary and one marked `no_trace` is
//! excluded by the user.

use crate::{Design, Idx, InstId, NetKind, PackedView, PortDir, Type, VarId, VarKind};

/// One step of the walk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LrmWalk {
    /// `$scope <kind> <name>`: `module` for an instance, `begin` for a generate block.
    Push { name: String, kind: &'static str },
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
    /// The direction of a port (21.7.3): 0 input, 1 output, 2 inout; `None` for the rest.
    pub port: Option<u8>,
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
            port: None,
        });
    }
    let realtime = var.attrs.vcd_kw == 2;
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
        // The declared range keeps its direction and a one-bit vector stays a vector.
        let range = match var.attrs.vcd_range {
            Some((l, r)) if (l - r).unsigned_abs() + 1 == bi.width => Some((l, r)),
            _ => range,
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
        VarKind::Variable { .. } if var.attrs.vcd_kw == 1 && width == 64 => "time",
        VarKind::Variable { .. } => "reg",
    };
    Some(LrmWalkVar {
        inst,
        var: v,
        name: name.to_string(),
        ty: match (real, kw) {
            (true, "wire") => "real",
            (true, "real") if realtime => "realtime",
            _ => kw,
        },
        real,
        width,
        range: if real { None } else { range },
        port: match &var.kind {
            VarKind::Port { dir } => match dir {
                PortDir::Input => Some(0),
                PortDir::Output => Some(1),
                PortDir::Inout => Some(2),
                PortDir::Ref => None,
            },
            _ => None,
        },
    })
}

/// A scope of the instance being walked: an instance relative name `gen[0].u` is the scope `gen[0]`
/// (a generate block, `begin`) holding the scope `u`, and a variable `gen[0].g` lives in `gen[0]`.
#[derive(Default)]
struct Node {
    name: String,
    vars: Vec<LrmWalkVar>,
    /// Child scopes in order of first appearance: `(node, instance)`.
    kids: Vec<Node>,
    inst: Option<InstId>,
}

impl Node {
    fn child(&mut self, name: &str) -> &mut Node {
        let at = match self
            .kids
            .iter()
            .position(|k| k.name == name && k.inst.is_none())
        {
            Some(i) => i,
            None => {
                self.kids.push(Node {
                    name: name.to_string(),
                    ..Node::default()
                });
                self.kids.len() - 1
            }
        };
        &mut self.kids[at]
    }

    fn emit(&self, d: &Design, kind: &'static str, out: &mut Vec<LrmWalk>) {
        out.push(LrmWalk::Push {
            name: self.name.clone(),
            kind,
        });
        for v in &self.vars {
            out.push(LrmWalk::Var(v.clone()));
        }
        for k in &self.kids {
            match k.inst {
                Some(i) => walk_inst(d, i, &k.name, out),
                None => k.emit(d, "begin", out),
            }
        }
        out.push(LrmWalk::Pop);
    }
}

fn walk_inst(d: &Design, inst: InstId, name: &str, out: &mut Vec<LrmWalk>) {
    let def = &d.defs[d.insts[inst].def];
    let mut root = Node {
        name: name.to_string(),
        ..Node::default()
    };
    // Descend the generate-block components of a dotted name, returning the node it lives in and
    // the last component.
    fn place<'a>(root: &'a mut Node, full: &'a str) -> (&'a mut Node, &'a str) {
        let mut parts = full.split('.').collect::<Vec<_>>();
        let last = parts.pop().unwrap_or(full);
        let mut at = root;
        for p in parts {
            at = at.child(p);
        }
        // `last` borrows from `full`, which outlives `root`'s borrow.
        (at, last)
    }
    for v in 0..def.vars.len() {
        if let Some(mut w) = describe(d, inst, VarId::new(v)) {
            let full = w.name.clone();
            let (node, last) = place(&mut root, &full);
            w.name = last.to_string();
            node.vars.push(w);
        }
    }
    for &c in &d.insts[inst].children {
        let full = d.insts[c].name.as_str().to_string();
        let (node, last) = place(&mut root, &full);
        node.kids.push(Node {
            name: last.to_string(),
            inst: Some(c),
            ..Node::default()
        });
    }
    root.emit(d, "module", out);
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
            .any(|v| {
                matches!(
                    &v.op,
                    Op::SysCall(
                        SysFn::DumpVars { lrm: true, .. } | SysFn::DumpPorts { .. },
                        _
                    )
                )
            })
    };
    d.defs.iter().any(|def| def.bodies.iter().any(any))
        || d.packages.iter().any(|p| p.bodies.iter().any(any))
}
