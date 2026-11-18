// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Continuous `force`/`release` and procedural `assign`/`deassign` (IEEE 1800-2023 10.6).
//!
//! A forced or assigned variable keeps following its expression: when an operand changes the
//! expression is evaluated again (10.6.1, 10.6.2). The engines only know the one-shot `Force`
//! write (it sets the value and makes the target ignore other writes) and `Release`, so the
//! following is built here: each site that has an expression to follow gets one process
//! (`always @*`) that re-applies the force while that site is still the one in force.
//!
//! State, all hidden variables of the definition:
//! - `act` per forced lvalue (root variable + constant selection): the site number in force, 0 for none;
//! - `snap` per site: the epoch of the root variable when the site forced;
//! - `fepoch`/`aepoch` per root variable: advanced by a whole-variable force/release (resp. `assign`/
//!   `deassign`), which ends every site of that layer;
//! - `fon` per root variable: 1 while a `force` is in effect. An `assign` is overridden by it and is
//!   re-applied when it ends (10.6.2: release of a forced variable restores the `assign`).
//!
//! An `assign` is applied with the engines' force write too (10.6.1: it overrides every
//! procedural assignment to the variable until `deassign`), and `deassign` releases it, unless a
//! `force` of the same variable is still in effect (`fon`). Departures: a lvalue with a
//! non-constant select, a class member or a local keeps the one-shot force; a partial `release`
//! of a variable forced in several parts ends only the part it names.

use crate::expr::{ForceSite, Lower};
use carc_ir::{BinOp, Place, TypeId, VarId, WriteKind};
use sv_lang::{Expression, SymbolId};
use sv_lang_kinds::ExpressionKind as EK;

/// The root symbol of a lvalue of constant selections and the key of the selection (`""` = whole).
fn lval_key(e: Expression<'_>) -> Option<(SymbolId, String)> {
    match e.kind() {
        EK::NamedValue | EK::HierarchicalValue => {
            Some((e.referenced_symbol()?.id(), String::new()))
        }
        EK::ElementSelect => {
            let (root, k) = lval_key(e.select_value()?)?;
            let i = crate::expr::Lower::const_i64(e.selector()?)?;
            Some((root, format!("{k}[{i}]")))
        }
        EK::RangeSelect => {
            let (root, k) = lval_key(e.select_value()?)?;
            let (l, r) = (
                crate::expr::Lower::const_i64(e.range_left()?)?,
                crate::expr::Lower::const_i64(e.range_right()?)?,
            );
            Some((
                root,
                format!("{k}[{l}:{r}:{}]", e.range_selection_kind().unwrap_or(0)),
            ))
        }
        EK::MemberAccess => {
            let base = e.operands().first().copied().or_else(|| e.operand())?;
            let (root, k) = lval_key(base)?;
            Some((root, format!("{k}.{}", e.member_symbol()?.name())))
        }
        _ => None,
    }
}

/// The write that applies a site: the engines' force, after which the target ignores other
/// writes (10.6.1, 10.6.2). With `--verilator-compat` (`lrm_strict` off) an `assign` is a plain
/// store instead: later procedural writes are not ignored, which keeps the race of t_assign_dff in
/// Verilator's order.
fn apply_kind(assign: bool, lrm: bool) -> WriteKind {
    if assign && !lrm {
        WriteKind::ProcAssign
    } else {
        WriteKind::Force
    }
}

impl<'d> Lower<'_, '_, 'd, '_> {
    fn force_int(&mut self) -> TypeId {
        self.b.types().bits(32, true, false)
    }

    fn force_root_vars(&mut self, root: SymbolId) -> [VarId; 3] {
        if let Some(v) = self.cx.force_epoch.get(&root) {
            return *v;
        }
        let t = self.force_int();
        let n = self.cx.force_epoch.len();
        let vars = [
            self.cx.samp.alloc(format!("__Vfepoch{n}"), t, None),
            self.cx.samp.alloc(format!("__Vaepoch{n}"), t, None),
            self.cx.samp.alloc(format!("__Vfon{n}"), t, None),
        ];
        self.cx.force_epoch.insert(root, vars);
        vars
    }

    fn force_act_var(&mut self, root: SymbolId, key: &str) -> VarId {
        if let Some(v) = self.cx.force_act.get(&(root.clone(), key.to_string())) {
            return *v;
        }
        let t = self.force_int();
        let n = self.cx.force_act.len();
        let v = self.cx.samp.alloc(format!("__Vfact{n}"), t, None);
        self.cx.force_act.insert((root, key.to_string()), v);
        v
    }

    fn set_int(&mut self, v: VarId, x: i64) {
        let t = self.force_int();
        let c = self.b.sint(32, x);
        self.b.write(Place::Var(v), c, WriteKind::Blocking);
        let _ = t;
    }

    fn force_bump(&mut self, v: VarId) {
        let t = self.force_int();
        let cur = self.b.read(Place::Var(v), t);
        let one = self.b.sint(32, 1);
        let n = self.b.bin(BinOp::Add, cur, one);
        self.b.write(Place::Var(v), n, WriteKind::Blocking);
    }

    /// Whether a force/assign of `lhs` can follow its expression: a variable of this definition
    /// reached through constant selections, in the body of a module-level process or subroutine.
    fn followable(&self) -> bool {
        self.cx.samp.enabled && !self.cx.in_class
    }

    /// `force lhs = rhs` (`assign == false`) or `assign lhs = rhs`: the state that makes the
    /// expression keep being applied, then the one-shot write. `Some(())` when lowered here.
    pub(crate) fn follow_force(
        &mut self,
        lhs: Expression<'d>,
        rhs: Expression<'d>,
        p: Place,
        v: carc_ir::ValueId,
        assign: bool,
    ) -> Option<()> {
        if !self.followable() {
            return None;
        }
        let (root, key) = lval_key(lhs)?;
        let [fe, ae, fon] = self.force_root_vars(root.clone());
        // The `force` and `assign` layers name their sites separately.
        let act = self.force_act_var(
            root.clone(),
            &format!("{}{key}", if assign { 'A' } else { 'F' }),
        );
        let whole = key.is_empty();
        let constant = rhs.constant_value().is_some();
        // Layer state first: a whole-variable force/assign ends the other sites of its layer.
        if whole {
            self.force_bump(if assign { ae } else { fe });
        }
        if !assign {
            self.set_int(fon, 1);
        }
        if constant && !assign {
            // Nothing to follow: it only supersedes an earlier site on this lvalue.
            self.set_int(act, 0);
        } else {
            let id = self.cx.force_sites.len() as i64 + 1;
            let snap = {
                let t = self.force_int();
                self.cx.samp.alloc(format!("__Vfsnap{id}"), t, None)
            };
            let epoch = if assign { ae } else { fe };
            let t = self.force_int();
            let cur = self.b.read(Place::Var(epoch), t);
            self.b.write(Place::Var(snap), cur, WriteKind::Blocking);
            self.set_int(act, id);
            self.cx.force_sites.push(ForceSite {
                id,
                act,
                snap,
                epoch,
                fon,
                lhs,
                rhs,
                assign,
            });
        }
        self.b
            .write(p, v, apply_kind(assign, self.cx.mode.lrm_strict));
        Some(())
    }

    /// `release lhs` / `deassign lhs` with state: ends the sites it covers. `false` leaves the
    /// caller to emit the plain write.
    pub(crate) fn follow_release(&mut self, lhs: Expression<'d>, assign: bool) -> bool {
        if !self.followable() {
            return false;
        }
        let Some((root, key)) = lval_key(lhs) else {
            return false;
        };
        let [fe, ae, fon] = self.force_root_vars(root.clone());
        let act = self.force_act_var(
            root.clone(),
            &format!("{}{key}", if assign { 'A' } else { 'F' }),
        );
        if key.is_empty() {
            self.force_bump(if assign { ae } else { fe });
        }
        self.set_int(act, 0);
        if !assign {
            self.set_int(fon, 0);
        }
        true
    }

    /// The `fon` variable (1 while a `force` of the root variable is in effect) of the lvalue of a
    /// `deassign`, when its state is followed.
    pub(crate) fn force_fon_of(&mut self, lhs: Expression<'d>) -> Option<VarId> {
        if !self.followable() {
            return None;
        }
        let (root, _) = lval_key(lhs)?;
        Some(self.force_root_vars(root)[2])
    }

    /// The process of one site: while it is in force, apply the expression again.
    pub(crate) fn lower_force_site(&mut self, site: ForceSite<'d>) {
        let t = self.force_int();
        let a = self.b.read(Place::Var(site.act), t);
        let k = self.b.sint(32, site.id);
        let is = self.b.bin(BinOp::Eq, a, k);
        let sn = self.b.read(Place::Var(site.snap), t);
        let ep = self.b.read(Place::Var(site.epoch), t);
        let same = self.b.bin(BinOp::Eq, sn, ep);
        let mut on = self.b.bin(BinOp::LogAnd, is, same);
        if site.assign {
            // An `assign` yields to a `force` of the same variable.
            let f = self.b.read(Place::Var(site.fon), t);
            let z = self.b.sint(32, 0);
            let off = self.b.bin(BinOp::Eq, f, z);
            on = self.b.bin(BinOp::LogAnd, on, off);
        }
        self.when(on, |lw| {
            if let Some((p, pty)) = lw.place(site.lhs) {
                let v = lw.expr(site.rhs);
                let v = lw.fit(v, pty);
                let k = apply_kind(site.assign, lw.cx.mode.lrm_strict);
                lw.b.write(p, v, k);
            }
        });
        self.b.ret(None);
    }
}
