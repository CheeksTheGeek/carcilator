// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Bidirectional switch networks (IEEE 1800-2023 28.8, 28.13, 28.14): the nets that `tran`-family
//! switches join, when a switch has a run-time control or reduces strength.
//!
//! Each member net `X` keeps a hidden variable `X.__Vext` that every driver of `X` in its module
//! writes (a continuous assignment, a gate output, a declaration assignment: the write targets of
//! those processes are redirected after lowering), and a process per member computes the visible
//! `X` from the strength of every member's own drivers and the controls of the switches
//! (`SysFn::SwitchSolve`, `carcilator_rt::native::strength`). The network is solved in whole, so
//! contention, strength reduction (resistive devices, supply to strong) and unknown controls
//! follow 28.12-28.14 for the signals the members' own drivers give.

use super::*;
use carc_ir::{Arg, Place, SysFn, WriteKind};
use std::collections::HashMap as Map;

impl<'d> P1<'d> {
    /// Build the switch networks of definition `di` from the switches `prims`.
    pub(super) fn sw_build(
        &mut self,
        di: usize,
        did: DefId,
        members: &[(SSym<'d>, String)],
        prims: Vec<SwPrim<'d>>,
    ) {
        if prims.is_empty() {
            return;
        }
        let mut parent: Map<VarId, VarId> = Map::new();
        fn find(p: &mut Map<VarId, VarId>, x: VarId) -> VarId {
            let mut r = x;
            while let Some(&n) = p.get(&r) {
                if n == r {
                    break;
                }
                r = n;
            }
            r
        }
        let mut ends: Vec<(VarId, VarId)> = Vec::new();
        let mut ok_prims: Vec<&SwPrim<'d>> = Vec::new();
        for p in &prims {
            let (va, vb) = (
                self.infos[di].var_of.get(&p.a.id()).copied(),
                self.infos[di].var_of.get(&p.b.id()).copied(),
            );
            let (Some(va), Some(vb)) = (va, vb) else {
                self.note(
                    "Unsupported in carcilator: bidirectional pass gate terminal without storage"
                        .into(),
                );
                continue;
            };
            if va == vb {
                continue;
            }
            for v in [va, vb] {
                parent.entry(v).or_insert(v);
            }
            let (ra, rb) = (find(&mut parent, va), find(&mut parent, vb));
            if ra != rb {
                parent.insert(rb, ra);
            }
            ends.push((va, vb));
            ok_prims.push(p);
        }
        // the nets a connection of an instance mentions are driven from outside this module
        let mut instance_nets: HashSet<SymbolId> = HashSet::new();
        for (m, _) in members {
            if matches!(m.kind(), YK::Instance) {
                for c in m.instance_port_connections() {
                    if let Some(e) = c.expression() {
                        for p in &prims {
                            for s in [p.a, p.b] {
                                if crate::prim::mentions(e, &s.id()) {
                                    instance_nets.insert(s.id());
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut roots: Vec<VarId> = parent.keys().copied().collect();
        roots.sort_by_key(|v| v.index());
        let mut groups: Vec<(VarId, Vec<VarId>)> = Vec::new();
        for v in roots {
            let r = find(&mut parent, v);
            match groups.iter_mut().find(|g| g.0 == r) {
                Some(g) => g.1.push(v),
                None => groups.push((r, vec![v])),
            }
        }
        for (_, vars) in groups {
            let mut bad: Option<&str> = None;
            let mut width = None;
            for &v in &vars {
                let ty = self.infos[di].var_ty[v.index()];
                let kind_ok = matches!(self.out.defs[did].vars[v].kind, VarKind::Net { .. });
                match self.out.types.bits_info(ty) {
                    Some(i) if i.four_state && kind_ok => {
                        if width.is_some_and(|w| w != i.width) {
                            bad = Some("terminals of different widths");
                        }
                        width = Some(i.width);
                    }
                    _ => bad = Some("terminal that is not a four-state net"),
                }
                if self.infos[di].ports.contains(&v) {
                    bad = Some("terminal that is a port");
                }
                if self.out.defs[did].vars[v].attrs.proc_tri {
                    bad = Some("terminal driven by a procedural block");
                }
                if self.infos[di]
                    .var_syms
                    .get(v.index())
                    .copied()
                    .flatten()
                    .is_some_and(|s| instance_nets.contains(&s.id()))
                {
                    bad = Some("terminal connected to an instance port");
                }
            }
            if let Some(why) = bad {
                self.note(format!(
                    "Unsupported in carcilator: bidirectional pass gate network with a {why} (supported: whole nets of one module that no port or instance connection drives)"
                ));
                continue;
            }
            let gi = self.infos[di].sw_groups.len();
            let mut mem: Vec<(VarId, VarId, TypeId, u32, u8)> = Vec::new();
            for &v in &vars {
                let ty = self.infos[di].var_ty[v.index()];
                let w = self.out.types.bits_info(ty).map_or(1, |i| i.width);
                let (name, kind) = {
                    let var = &self.out.defs[did].vars[v];
                    (var.name.to_string(), var.kind.clone())
                };
                let hn = format!("{name}.__Vext");
                let ext = self.out.defs[did].vars.push(Var {
                    name: Symbol::new(&hn),
                    ty,
                    kind,
                    init: None,
                    attrs: VarAttrs {
                        no_trace: true,
                        ..VarAttrs::default()
                    },
                    loc: SrcLoc::NONE,
                });
                self.out.defs[did].vars[v].kind = VarKind::Net {
                    kind: NetKind::Wire,
                    resolution: Resolution::Wire,
                };
                let info = &mut self.infos[di];
                info.var_ty.push(ty);
                info.var_syms.push(None);
                info.var_by_name.insert(hn, ext);
                info.net_ext.insert(v, ext);
                info.sw_member.insert(v, (gi, mem.len()));
                let charge = match self.out.defs[did].vars[ext].kind {
                    VarKind::Net {
                        resolution: Resolution::Trireg,
                        ..
                    } => match self.infos[di]
                        .var_syms
                        .get(v.index())
                        .copied()
                        .flatten()
                        .and_then(|s| s.net_charge_strength())
                    {
                        Some(sv_lang::ChargeStrength::Small) => 1,
                        Some(sv_lang::ChargeStrength::Large) => 4,
                        _ => 2,
                    },
                    _ => 0,
                };
                mem.push((v, ext, ty, w, charge));
            }
            let mut edges = Vec::new();
            let mut ctls = Vec::new();
            for (p, (va, vb)) in ok_prims.iter().zip(&ends) {
                let (Some(a), Some(b)) = (
                    mem.iter().position(|m| m.0 == *va),
                    mem.iter().position(|m| m.0 == *vb),
                ) else {
                    continue;
                };
                let c = match p.ctl {
                    Some(e) if p.sense != 0 => {
                        ctls.push(e);
                        ctls.len() - 1
                    }
                    _ => 0,
                };
                edges.push((a as u8, b as u8, p.sense, p.resistive, c as u8, p.directed));
            }
            let n = mem.len();
            self.infos[di].sw_groups.push(SwGroup {
                members: mem,
                edges,
                ctls,
            });
            for mi in 0..n {
                self.infos[di].items.push(Item::SwNet(gi, mi));
            }
            self.tristate = true;
        }
    }
}

impl<'x, 'a, 'd, 't> crate::expr::Lower<'x, 'a, 'd, 't> {
    /// The strength vector member `mi` of switch network `gi` has (`SysFn::SwitchSolve`).
    pub(crate) fn sw_solve_value(&mut self, gi: usize, mi: usize) -> carc_ir::ValueId {
        let (members, edges, ctls) = {
            let g = &self.cx.info().sw_groups[gi];
            (g.members.clone(), g.edges.clone(), g.ctls.clone())
        };
        let mut args = Vec::new();
        for (vis, ext, ety, w, charge) in &members {
            let sty = self.b.types().bits(w * 8, false, false);
            // the value read (not used by the runtime) makes the process sensitive to the member
            let held = self.b.read(Place::Var(*ext), *ety);
            let mut a = vec![Arg::Place(Place::Var(*ext)), Arg::Val(held)];
            if *charge != 0 {
                // a `trireg` keeps the charge of the whole network: its held value is the
                // visible one (6.6.4.1)
                let cur = self.b.read(Place::Var(*vis), *ety);
                a.push(Arg::Val(cur));
            }
            let sv = self.sys_emit(sty, SysFn::NetStrength { charge: *charge }, a);
            args.push(Arg::Val(sv));
        }
        for c in ctls {
            let v = self.pin(c);
            args.push(Arg::Val(v));
        }
        let w = members[mi].3;
        let sty = self.b.types().bits(w * 8, false, false);
        self.sys_emit(
            sty,
            SysFn::SwitchSolve {
                n: members.len() as u8,
                member: mi as u8,
                edges,
            },
            args,
        )
    }

    /// The process of member `mi` of network `gi`: the visible net follows the network.
    pub(crate) fn lower_sw_net(&mut self, gi: usize, mi: usize) {
        let (vis, ty) = {
            let g = &self.cx.info().sw_groups[gi];
            (g.members[mi].0, g.members[mi].2)
        };
        let sv = self.sw_solve_value(gi, mi);
        let v = self.sys_emit(ty, SysFn::StrValue, vec![Arg::Val(sv)]);
        self.b.write(Place::Var(vis), v, WriteKind::Blocking);
    }
}

/// Retarget the writes of a driver process from the member nets to their hidden variables.
pub(super) fn redirect_writes(body: &mut carc_ir::Body, map: &Map<VarId, VarId>) {
    fn remap(p: &mut Place, map: &Map<VarId, VarId>) {
        match p {
            Place::Var(v) => {
                if let Some(e) = map.get(v) {
                    *v = *e;
                }
            }
            Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => remap(b, map),
            Place::Concat(ps) => ps.iter_mut().for_each(|q| remap(q, map)),
            _ => {}
        }
    }
    for vd in body.values.iter_mut() {
        if let carc_ir::Op::Write { place, .. } = &mut vd.op {
            remap(place, map);
        }
    }
}
