// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! IEEE 1800-2023 clause 21.7.1 dump tasks in the interpreter: `$dumpvars` and friends feed the
//! shared four-state VCD writer (`carcilator_rt::lrm_dump`). The design walk is
//! [`carc_ir::lrm_walk`], the same list the native generator turns into its table, so both
//! engines write the same scopes and variables in the same order.

use crate::interp::Interp;
use crate::value::Value;
use carc_ir::{Idx as _, LrmWalk, LrmWalkVar, lrm_walk};
use carcilator_rt::lrm_dump::lrm::{LrmItem, LrmVar, Sampled, ScopeType, ValKind, VarType};

fn var_type(s: &str) -> VarType {
    match s {
        "event" => VarType::Event,
        "integer" => VarType::Integer,
        "parameter" => VarType::Parameter,
        "real" => VarType::Real,
        "realtime" => VarType::Realtime,
        "supply0" => VarType::Supply0,
        "supply1" => VarType::Supply1,
        "time" => VarType::Time,
        "tri" => VarType::Tri,
        "triand" => VarType::Triand,
        "trior" => VarType::Trior,
        "trireg" => VarType::Trireg,
        "tri0" => VarType::Tri0,
        "tri1" => VarType::Tri1,
        "wand" => VarType::Wand,
        "wire" => VarType::Wire,
        "wor" => VarType::Wor,
        _ => VarType::Reg,
    }
}

/// The writer's declaration list for a walk, and its variables in the order `sample` indexes.
pub fn items_of(walk: &[LrmWalk]) -> (Vec<LrmItem>, Vec<LrmWalkVar>) {
    let mut items = Vec::new();
    let mut vars = Vec::new();
    for w in walk {
        match w {
            LrmWalk::Push { name, kind } => items.push(LrmItem::Push {
                name: name.clone(),
                ty: if *kind == "begin" {
                    ScopeType::Begin
                } else {
                    ScopeType::Module
                },
            }),
            LrmWalk::Pop => items.push(LrmItem::Pop),
            LrmWalk::Var(v) => {
                items.push(LrmItem::Var(LrmVar {
                    name: v.name.clone(),
                    ty: var_type(v.ty),
                    kind: if v.real {
                        ValKind::Real
                    } else if v.ty == "event" {
                        ValKind::Event
                    } else {
                        ValKind::Bits
                    },
                    width: v.width,
                    range: v.range,
                }));
                vars.push(v.clone());
            }
        }
    }
    (items, vars)
}

impl Interp<'_> {
    /// `$dumpvars(levels, targets)` (the first one opens the file).
    pub(crate) fn lrm_vars(&mut self, levels: u32, targets: Vec<String>) {
        if self.lrm.is_open() {
            self.lrm.vars(&mut self.ctx, Vec::new, levels, targets);
            return;
        }
        let (items, vars) = items_of(&lrm_walk(self.d));
        self.lrm_vars = vars;
        self.lrm.vars(&mut self.ctx, move || items, levels, targets);
    }

    /// The end of a time step: write what the dump tasks asked for and what changed.
    #[inline]
    pub(crate) fn lrm_step(&mut self) {
        if !self.lrm.active() {
            return;
        }
        let time = self.ctx.time;
        let vars = std::mem::take(&mut self.lrm_vars);
        let mut ctl = std::mem::take(&mut self.lrm);
        ctl.step(time, &mut |i, s: &mut Sampled| {
            let v = &vars[i];
            let c = self.inst_cells[v.inst.index()][v.var.index()];
            match &self.cells[c].value {
                Value::Bits(b) => {
                    let b = match self.inst_views.get(&(v.inst.index(), v.var.index())) {
                        Some(&(lsb, w)) => b.sel(lsb, w),
                        None => b.resize(v.width),
                    };
                    s.val.clear();
                    s.val.extend_from_slice(b.val_plane());
                    s.unk.clear();
                    s.unk.extend_from_slice(b.unk_plane());
                }
                Value::Real(r) => s.real = *r,
                Value::Event { count, .. } => s.count = *count,
                _ => {
                    s.val.clear();
                    s.unk.clear();
                    s.unk.resize((v.width as usize).div_ceil(64), !0);
                }
            }
        });
        self.lrm_vars = vars;
        self.lrm = ctl;
    }
}
