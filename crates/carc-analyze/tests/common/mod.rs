// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Test helpers: build designs with `carc_ir::BodyBuilder` only (no front end).
#![allow(dead_code)]
use carc_analyze::*;
use carc_ir::*;

pub struct Mod {
    pub d: Design,
    pub def: Definition,
}

pub fn module(name: &str) -> Mod {
    Mod {
        d: Design::new(),
        def: Definition::new(name, DefKind::Module),
    }
}

fn mkvar(name: &str, ty: TypeId, kind: VarKind) -> Var {
    Var {
        name: Symbol::new(name),
        ty,
        kind,
        init: None,
        attrs: VarAttrs::default(),
        loc: SrcLoc::NONE,
    }
}

pub fn ev(terms: &[(Edge, VarId)]) -> EventExpr {
    EventExpr {
        terms: terms
            .iter()
            .map(|(e, v)| EventTerm {
                edge: *e,
                place: Place::Var(*v),
                iff: None,
            })
            .collect(),
    }
}

impl Mod {
    pub fn ty(&mut self, w: u32) -> TypeId {
        self.d.types.bits(w, false, true)
    }
    /// A variable of `w` bits.
    pub fn var(&mut self, name: &str, w: u32) -> (VarId, TypeId) {
        let ty = self.ty(w);
        let id = self.def.vars.push(mkvar(
            name,
            ty,
            VarKind::Variable {
                lifetime: Lifetime::Static,
            },
        ));
        (id, ty)
    }
    /// A wire of `w` bits.
    pub fn net(&mut self, name: &str, w: u32) -> (VarId, TypeId) {
        let ty = self.ty(w);
        let id = self.def.vars.push(mkvar(
            name,
            ty,
            VarKind::Net {
                kind: NetKind::Wire,
                resolution: Resolution::Wire,
            },
        ));
        (id, ty)
    }
    pub fn port(&mut self, name: &str, w: u32, dir: PortDir) -> (VarId, TypeId) {
        let ty = self.ty(w);
        let id = self.def.vars.push(mkvar(name, ty, VarKind::Port { dir }));
        (id, ty)
    }
    pub fn var_of(&mut self, name: &str, ty: TypeId) -> VarId {
        self.def.vars.push(mkvar(
            name,
            ty,
            VarKind::Variable {
                lifetime: Lifetime::Static,
            },
        ))
    }
    /// Build a body; the closure may leave it unterminated (a `Return` is added).
    pub fn body(&mut self, f: impl FnOnce(&mut BodyBuilder)) -> BodyId {
        let mut b = BodyBuilder::new(&mut self.d.types);
        f(&mut b);
        if matches!(b.body().blocks[b.cur()].term, Terminator::Unreachable) {
            b.ret(None);
        }
        let body = b.finish();
        self.def.bodies.push(body)
    }
    pub fn proc_(&mut self, kind: ProcKind, sens: Sensitivity, body: BodyId) -> ProcId {
        self.def.procs.push(Process {
            kind,
            sens,
            body,
            loc: SrcLoc::NONE,
        })
    }
    /// A continuous assignment whose body is built by `f`.
    pub fn cont(&mut self, f: impl FnOnce(&mut BodyBuilder)) -> ProcId {
        let body = self.body(f);
        self.proc_(ProcKind::ContAssign, Sensitivity::None, body)
    }
    /// A process of the given kind with implicit sensitivity.
    pub fn implicit(&mut self, kind: ProcKind, f: impl FnOnce(&mut BodyBuilder)) -> ProcId {
        let body = self.body(f);
        self.proc_(kind, Sensitivity::Implicit, body)
    }
    /// `always_comb`.
    pub fn comb(&mut self, f: impl FnOnce(&mut BodyBuilder)) -> ProcId {
        let body = self.body(f);
        self.proc_(ProcKind::AlwaysComb, Sensitivity::Implicit, body)
    }
    /// `always @*`.
    pub fn at_star(&mut self, f: impl FnOnce(&mut BodyBuilder)) -> ProcId {
        let body = self.body(f);
        self.proc_(ProcKind::Always, Sensitivity::Implicit, body)
    }
    /// `always_ff @(terms)` with an explicit event expression.
    pub fn ff(&mut self, terms: &[(Edge, VarId)], f: impl FnOnce(&mut BodyBuilder)) -> ProcId {
        let body = self.body(f);
        self.proc_(
            ProcKind::AlwaysFF,
            Sensitivity::Explicit(ev(terms)),
            body,
        )
    }
    pub fn initial(&mut self, f: impl FnOnce(&mut BodyBuilder)) -> ProcId {
        let body = self.body(f);
        self.proc_(ProcKind::Initial, Sensitivity::None, body)
    }
    /// Finish as a design with this module as the only top.
    pub fn finish(mut self) -> (Design, DefId) {
        let did = self.d.defs.push(self.def);
        let inst = self.d.insts.push(Instance {
            name: Symbol::new("top"),
            def: did,
            parent: None,
            children: vec![],
            ports: vec![],
            loc: SrcLoc::NONE,
        });
        self.d.tops.push(inst);
        verify(&self.d).expect("design verifies");
        (self.d, did)
    }
}

pub fn rd(b: &mut BodyBuilder, v: VarId, ty: TypeId) -> ValueId {
    b.read(Place::Var(v), ty)
}

pub fn analyze(d: &Design, def: DefId) -> DefAnalysis {
    analyze_design(d, AnalysisOptions::default()).defs[def].clone()
}

/// `(name, lo, hi)` of every interval of a set, for readable asserts.
pub fn names(da: &DefAnalysis, d: &Design, s: &AccessSet) -> Vec<(String, u64, u64)> {
    s.iter()
        .map(|a| (da.slots.name(d, da.def, a.slot), a.lo, a.hi))
        .collect()
}

pub fn unit(da: &DefAnalysis, p: ProcId) -> UnitId {
    da.unit_of_proc(p).expect("unit of proc")
}

pub fn n(s: &str, lo: u64, hi: u64) -> (String, u64, u64) {
    (s.to_string(), lo, hi)
}
