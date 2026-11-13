// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Phase 1 of specify blocks (`specify.rs`): the path destinations' hidden variables and the state
//! variables of the path processes.

use super::*;
use crate::specify::{
    DlySig, Leg, NegCons, SpecDest, SpecPath, Src, TcCheck, TcEv, cond_key, const_delay, edge_mask,
    expand_delays,
};
use carc_ir::Const;
use sv_lang::EdgeKind;
use sv_lang_kinds::ExpressionKind as EK;

/// A module path destination: its position among the declared outputs, the port symbol and the
/// bit range of a select.
type PathTarget<'d> = (usize, SSym<'d>, Option<(u32, u32)>);

impl<'d> P1<'d> {
    /// The symbols named as module path destinations in the specify blocks of `body`.
    pub(super) fn spec_dest_set(body: SSym<'d>) -> HashSet<SymbolId> {
        crate::specify::path_outputs(body)
            .into_iter()
            .map(|(_, s)| s.id())
            .collect()
    }

    /// The destination `m` (whose port variable is `port`) keeps the port variable for the world
    /// outside, and its own logic works on a hidden variable instead.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn spec_hide(
        &mut self,
        di: usize,
        did: DefId,
        m: SSym<'d>,
        name: &str,
        ty: TypeId,
        port: VarId,
        net: Option<(NetKind, Resolution)>,
    ) {
        // A plain wire is a variable here: it starts at x like the port variable it stands for
        // (a net would start at z in native code until its drivers ran).
        let kind = match net {
            Some((kind, resolution))
                if !(kind == NetKind::Wire && resolution == Resolution::Wire) =>
            {
                VarKind::Net { kind, resolution }
            }
            _ => VarKind::Variable {
                lifetime: Lifetime::Static,
            },
        };
        let hn = format!("{name}.__Vpd");
        let vi = self.out.defs[did].vars.push(Var {
            name: Symbol::new(&hn),
            ty,
            kind,
            init: None,
            attrs: VarAttrs::default(),
            loc: SrcLoc::NONE,
        });
        let info = &mut self.infos[di];
        info.var_ty.push(ty);
        info.var_syms.push(None);
        info.var_by_name.insert(hn, vi);
        info.var_of.insert(m.id(), vi);
        info.spec_split.insert(m.id(), (port, vi, ty));
    }

    /// The inout destination `m` (port variable `port`): the module's own drivers write a hidden
    /// net (`DefInfo::net_ext`) and the path processes drive the port from it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn spec_hide_inout(
        &mut self,
        di: usize,
        did: DefId,
        m: SSym<'d>,
        name: &str,
        ty: TypeId,
        port: VarId,
        net: (NetKind, Resolution),
    ) {
        let hn = format!("{name}.__Vpd");
        let vi = self.out.defs[did].vars.push(Var {
            name: Symbol::new(&hn),
            ty,
            kind: VarKind::Net {
                kind: net.0,
                resolution: net.1,
            },
            init: None,
            attrs: VarAttrs {
                no_trace: true,
                ..VarAttrs::default()
            },
            loc: SrcLoc::NONE,
        });
        let info = &mut self.infos[di];
        info.var_ty.push(ty);
        info.var_syms.push(None);
        info.var_by_name.insert(hn, vi);
        info.net_ext.insert(port, vi);
        info.spec_split.insert(m.id(), (port, vi, ty));
    }

    /// With `$sdf_annotate` in the design, every specparam of the module becomes a variable that
    /// an SDF `LABEL` can annotate (32.4.3).
    pub(super) fn spec_params(&mut self, di: usize, did: DefId, body: SSym<'d>) {
        if self.mode.no_timing || !self.sdf_in_design() {
            return;
        }
        let real = self.out.types.real();
        let mut found: Vec<SSym<'d>> = Vec::new();
        for m in body.members() {
            match m.kind() {
                YK::Specparam => found.push(m),
                YK::SpecifyBlock => found.extend(m.members().filter(|x| x.kind() == YK::Specparam)),
                _ => {}
            }
        }
        for m in found {
            if m.name().starts_with("PATHPULSE$") {
                continue;
            }
            let Some(init) = m.initializer().and_then(const_delay) else {
                continue;
            };
            let v = self.spec_var(
                di,
                did,
                format!("__Vsp.{}", m.name()),
                real,
                Some(Const::Real(init)),
            );
            self.infos[di].sparams.insert(m.id(), v);
            self.infos[di].sparam_list.push(crate::specify::Sparam {
                name: m.name().to_string(),
                var: v,
                init,
            });
        }
    }

    /// Does any source file of the design call `$sdf_annotate`?
    pub(super) fn sdf_in_design(&mut self) -> bool {
        if self.sdf_used.is_none() {
            let used = self
                .design
                .syntax_trees()
                .iter()
                .any(|t| t.root().text().contains("$sdf_annotate"));
            self.sdf_used = Some(used);
        }
        self.sdf_used == Some(true)
    }

    /// An input port of a cell (`m`, port variable `port`): the module's logic reads a delayed
    /// copy (`specify.rs`, `SpecDest::mipd`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn spec_hide_in(
        &mut self,
        di: usize,
        did: DefId,
        m: SSym<'d>,
        name: &str,
        ty: TypeId,
        port: VarId,
        net: Option<(NetKind, Resolution)>,
    ) {
        // A plain wire is a variable here: it starts at x like the port variable it stands for
        // (a net would start at z in native code until its drivers ran).
        let kind = match net {
            Some((kind, resolution))
                if !(kind == NetKind::Wire && resolution == Resolution::Wire) =>
            {
                VarKind::Net { kind, resolution }
            }
            _ => VarKind::Variable {
                lifetime: Lifetime::Static,
            },
        };
        let hn = format!("{name}.__Vmipd");
        let vi = self.out.defs[did].vars.push(Var {
            name: Symbol::new(&hn),
            ty,
            kind,
            init: None,
            attrs: VarAttrs::default(),
            loc: SrcLoc::NONE,
        });
        let info = &mut self.infos[di];
        info.var_ty.push(ty);
        info.var_syms.push(None);
        info.var_by_name.insert(hn, vi);
        info.var_of.insert(m.id(), vi);
        info.spec_in.push((m.name().to_string(), port, vi, ty));
    }

    fn spec_var(
        &mut self,
        di: usize,
        did: DefId,
        name: String,
        ty: TypeId,
        init: Option<carc_ir::Const>,
    ) -> VarId {
        let init = init.map(|c| {
            let mut b = BodyBuilder::new(&mut self.out.types);
            let v = b.konst(ty, c);
            b.ret(Some(v));
            self.out.defs[did].bodies.push(b.finish())
        });
        let v = self.out.defs[did].vars.push(Var {
            name: Symbol::new(&name),
            ty,
            kind: VarKind::Variable {
                lifetime: Lifetime::Static,
            },
            init,
            attrs: VarAttrs::default(),
            loc: SrcLoc::NONE,
        });
        let info = &mut self.infos[di];
        info.var_ty.push(ty);
        info.var_syms.push(None);
        info.var_by_name.insert(name, v);
        v
    }

    /// Build the path destinations of `body` once all its variables exist.
    pub(super) fn spec_build(&mut self, di: usize, did: DefId, body: SSym<'d>) {
        // A design without specify blocks must not change at all (not even its type table).
        if self.mode.no_timing || !body.members().any(|m| m.kind() == YK::SpecifyBlock) {
            return;
        }
        let real = self.out.types.real();
        let u32t = self.out.types.bits(32, false, false);
        let four = self.mode.keep4(true);
        // pulse control declarations (30.7)
        let mut styles: HashMap<SymbolId, (bool, bool)> = HashMap::new();
        let mut pathpulse: Vec<(String, f64, f64)> = Vec::new();
        for blk in body.members().filter(|m| m.kind() == YK::SpecifyBlock) {
            for m in blk.members() {
                match m.kind() {
                    YK::PulseStyle => {
                        for t in m.pulse_style_terminals() {
                            if let Some(s) = t.referenced_symbol() {
                                let e = styles.entry(s.id()).or_default();
                                match m.pulse_style_kind() {
                                    sv_lang::PulseStyleKind::OnDetect => e.0 = true,
                                    sv_lang::PulseStyleKind::OnEvent => e.0 = false,
                                    sv_lang::PulseStyleKind::ShowCancelled => e.1 = true,
                                    sv_lang::PulseStyleKind::NoShowCancelled => e.1 = false,
                                }
                            }
                        }
                    }
                    YK::Specparam if m.name().starts_with("PATHPULSE$") => {
                        if let Some((r, e)) = self.pathpulse_values(m) {
                            pathpulse.push((m.name().to_string(), r, e));
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut dests: Vec<SpecDest<'d>> = Vec::new();
        let mut by_sym: HashMap<(SymbolId, Option<(u32, u32)>), usize> = HashMap::new();
        let mut npath = 0usize;
        for blk in body.members() {
            if blk.kind() != YK::SpecifyBlock {
                continue;
            }
            for p in blk.members() {
                if p.kind() != YK::TimingPath {
                    continue;
                }
                let delays: Vec<Expression<'d>> = p.timing_path_delays().collect();
                let n = delays.len();
                if ![1usize, 2, 3, 6, 12].contains(&n) {
                    self.note(format!(
                        "Unsupported in carcilator: module path delay with {n} values"
                    ));
                    continue;
                }
                let outs: Vec<Expression<'d>> = p.timing_path_outputs().collect();
                let ins: Vec<Expression<'d>> = p.timing_path_inputs().collect();
                // the destinations this module hides; others are left without a delay
                let mut targets: Vec<PathTarget<'d>> = Vec::new();
                for (oidx, o) in outs.iter().enumerate() {
                    let sel = crate::specify::select_target(*o);
                    match o.referenced_symbol() {
                        Some(s)
                            if o.kind() == EK::NamedValue
                                && self.infos[di].spec_split.contains_key(&s.id()) =>
                        {
                            targets.push((oidx, s, None));
                        }
                        Some(s) if o.kind() == EK::NamedValue => {
                            if self.infos[di].spec_unsupported.insert(s.id()) {
                                eprintln!(
                                    "%Warning-SPECPATH: module path to '{}' ignored (only an output port of plain bit type without an initializer takes a path delay)",
                                    s.name()
                                );
                            }
                        }
                        _ => match sel {
                            Some((s, lo, w)) if self.infos[di].spec_split.contains_key(&s.id()) => {
                                targets.push((oidx, s, Some((lo, w))));
                            }
                            _ => eprintln!(
                                "%Warning-SPECPATH: module path to a select of a port that cannot take a delay (or a non-constant select) ignored"
                            ),
                        },
                    }
                }
                if targets.is_empty() {
                    continue;
                }
                let vals: Vec<f64> = delays
                    .iter()
                    .enumerate()
                    .map(|(j, e)| {
                        const_delay(*e)
                            .unwrap_or_else(|| {
                                self.note(format!(
                                    "Unsupported in carcilator: module path delay that is not a constant (value {j})"
                                ));
                                0.0
                            })
                            .max(0.0)
                    })
                    .collect();
                let twelve = expand_delays(&vals);
                let rt = self.out.types.real();
                let arr_ty = self
                    .out
                    .types
                    .unpacked(rt, carc_ir::Range { left: 0, right: 11 });
                let arr = self.spec_var(
                    di,
                    did,
                    format!("__Vspec{npath}.d"),
                    arr_ty,
                    Some(Const::Aggregate(
                        twelve.iter().map(|x| Const::Real(*x)).collect(),
                    )),
                );
                let lim = self.spec_lim_var(
                    di,
                    did,
                    &format!("__Vspec{npath}.lim"),
                    pulse_limits(
                        &pathpulse,
                        ins.first()
                            .and_then(|e| e.referenced_symbol())
                            .map(|s| s.name().to_string()),
                        outs.first()
                            .and_then(|e| e.referenced_symbol())
                            .map(|s| s.name().to_string()),
                    ),
                );
                npath += 1;
                let cond = p.timing_path_condition_expr();
                let ifnone = p.timing_path_is_state_dependent() && cond.is_none();
                let edge = p.timing_path_edge_identifier();
                let parallel = p.timing_path_connection_kind()
                    == sv_lang::TimingPathConnectionKind::Parallel
                    && ins.len() == outs.len();
                for (opos, osym, sel) in targets.iter() {
                    let opos = *opos;
                    let (port, int, full_ty) = self.infos[di].spec_split[&osym.id()];
                    let whole_w = self.out.types.bits_info(full_ty).map_or(1, |b| b.width);
                    // a select of all the bits is the whole port
                    let sel = sel.filter(|&(lo, w)| !(lo == 0 && w == whole_w));
                    let key = (osym.id(), sel);
                    let k = match by_sym.get(&key) {
                        Some(&k) => k,
                        None => {
                            let dfour = self
                                .out
                                .types
                                .bits_info(full_ty)
                                .is_some_and(|b| b.four_state);
                            let (width, ty, slice) = match sel {
                                Some((lo, w)) => {
                                    (w, self.out.types.bits(w, false, dfour), Some((lo, full_ty)))
                                }
                                None => (whole_w, full_ty, None),
                            };
                            let nm = match sel {
                                Some((lo, w)) => format!("{}[{lo}+:{w}].__Vpd", osym.name()),
                                None => format!("{}.__Vpd", osym.name()),
                            };
                            let yprev = self.spec_var(di, did, format!("{nm}.prev"), ty, None);
                            let yqt = self.out.types.bits(32 + width, false, dfour);
                            let yq = self.spec_var(
                                di,
                                did,
                                format!("{nm}.q"),
                                yqt,
                                yq_init(width, dfour),
                            );
                            let ctr = self.spec_var(
                                di,
                                did,
                                format!("{nm}.ctr"),
                                u32t,
                                Some(Const::uint(32, 0)),
                            );
                            let live = self.spec_var(
                                di,
                                did,
                                format!("{nm}.live"),
                                u32t,
                                Some(Const::uint(32, 0)),
                            );
                            let pend = self.spec_var(
                                di,
                                did,
                                format!("{nm}.pend"),
                                real,
                                Some(Const::Real(-1.0)),
                            );
                            let (ondetect, showcancelled) =
                                styles.get(&osym.id()).copied().unwrap_or((false, false));
                            // the invocation options take precedence over the declarations (30.7.4)
                            let ondetect = self.mode.pulse_ondetect.unwrap_or(ondetect);
                            let showcancelled =
                                self.mode.pulse_showcancelled.unwrap_or(showcancelled);
                            dests.push(SpecDest {
                                ondetect,
                                showcancelled,
                                mipd: false,
                                name: osym.name().to_string(),
                                port,
                                int,
                                ty,
                                width,
                                slice,
                                srcs: Vec::new(),
                                paths: Vec::new(),
                                legs: Vec::new(),
                                yprev,
                                yq,
                                ctr,
                                live,
                                pend,
                            });
                            by_sym.insert(key, dests.len() - 1);
                            dests.len() - 1
                        }
                    };
                    let pi = dests[k].paths.len();
                    dests[k].paths.push(SpecPath {
                        cond_key: cond.map(cond_key),
                        lim,
                        arr,
                        cond,
                        ifnone,
                        dexprs: delays.clone(),
                    });
                    for (ii, inp) in ins.iter().enumerate() {
                        if parallel && ii != opos {
                            continue;
                        }
                        let sym = (inp.kind() == EK::NamedValue)
                            .then(|| inp.referenced_symbol().map(|s| s.id()))
                            .flatten();
                        let found = sym.as_ref().and_then(|s| {
                            dests[k]
                                .srcs
                                .iter()
                                .position(|x| x.sym.as_ref() == Some(s) && x.edge == edge)
                        });
                        let si = match found {
                            Some(si) => si,
                            None => {
                                let w = inp.expr_type().map_or(1, |t| t.bit_width().max(1)) as u32;
                                let pty = self.out.types.bits(w, false, four);
                                let tag = format!("{}.__Vpd.s{}", osym.name(), dests[k].srcs.len());
                                let prev = self.spec_var(di, did, format!("{tag}.prev"), pty, None);
                                let ts = self.spec_var(
                                    di,
                                    did,
                                    format!("{tag}.ts"),
                                    real,
                                    Some(Const::Real(-1.0)),
                                );
                                dests[k].srcs.push(Src {
                                    name: inp
                                        .referenced_symbol()
                                        .map_or("?".to_string(), |s| s.name().to_string()),
                                    expr: *inp,
                                    sym,
                                    edge,
                                    prev,
                                    pty,
                                    ts,
                                });
                                dests[k].srcs.len() - 1
                            }
                        };
                        dests[k].legs.push(Leg { path: pi, src: si });
                    }
                }
            }
        }
        let _ = EdgeKind::None;
        // input port delays
        let ins = self.infos[di].spec_in.clone();
        for (name, port, hidden, ty) in ins {
            let bi = self.out.types.bits_info(ty);
            let width = bi.map_or(1, |b| b.width);
            let dfour = bi.is_some_and(|b| b.four_state);
            let nm = format!("{name}.__Vmipd");
            let arr_ty = self
                .out
                .types
                .unpacked(real, carc_ir::Range { left: 0, right: 11 });
            let arr = self.spec_var(
                di,
                did,
                format!("{nm}.d"),
                arr_ty,
                Some(Const::Aggregate(vec![Const::Real(0.0); 12])),
            );
            let yprev = self.spec_var(di, did, format!("{nm}.prev"), ty, None);
            let yqt = self.out.types.bits(32 + width, false, dfour);
            let yq = self.spec_var(di, did, format!("{nm}.q"), yqt, yq_init(width, dfour));
            let ctr = self.spec_var(di, did, format!("{nm}.ctr"), u32t, Some(Const::uint(32, 0)));
            let live = self.spec_var(
                di,
                did,
                format!("{nm}.live"),
                u32t,
                Some(Const::uint(32, 0)),
            );
            let pend = self.spec_var(di, did, format!("{nm}.pend"), real, Some(Const::Real(-1.0)));
            dests.push(SpecDest {
                ondetect: false,
                showcancelled: false,
                mipd: true,
                name,
                port: hidden,
                int: port,
                ty,
                width,
                slice: None,
                srcs: Vec::new(),
                paths: vec![SpecPath {
                    cond_key: None,
                    lim: self.spec_lim_var(di, did, &format!("{nm}.lim"), None),
                    arr,
                    cond: None,
                    ifnone: false,
                    dexprs: Vec::new(),
                }],
                legs: vec![Leg { path: 0, src: 0 }],
                yprev,
                yq,
                ctr,
                live,
                pend,
            });
        }
        self.spec_checks(di, did, body);
        // the bits of a port that no select destination covers follow the module's value at once
        let mut seen: Vec<VarId> = Vec::new();
        for d in dests.iter().filter(|d| d.slice.is_some()) {
            if seen.contains(&d.int) {
                continue;
            }
            seen.push(d.int);
            let (_, full) = d.slice.expect("slice");
            let whole = self.out.types.bits_info(full).map_or(1, |b| b.width);
            let mut covered = vec![false; whole as usize];
            let mut whole_covered = false;
            for o in dests.iter().filter(|o| o.int == d.int && !o.mipd) {
                match o.slice {
                    Some((lo, _)) => {
                        for b in lo..lo + o.width {
                            covered[b as usize] = true;
                        }
                    }
                    None => whole_covered = true,
                }
            }
            if whole_covered {
                continue;
            }
            let mut runs = Vec::new();
            let mut b = 0usize;
            while b < covered.len() {
                if covered[b] {
                    b += 1;
                    continue;
                }
                let st = b;
                while b < covered.len() && !covered[b] {
                    b += 1;
                }
                runs.push((st as u32, (b - st) as u32));
            }
            if !runs.is_empty() {
                let i = self.infos[di].ppass.len();
                self.infos[di].ppass.push((d.port, d.int, full, runs));
                self.infos[di].items.push(Item::PathPass(i));
            }
        }
        for d in dests {
            let k = self.infos[di].pdests.len();
            self.infos[di].pdests.push(d);
            self.infos[di].items.push(Item::PathSched(k));
            self.infos[di].items.push(Item::PathLand(k));
        }
    }
}

impl<'d> P1<'d> {
    /// The system timing checks of the specify blocks of `body`.
    fn spec_checks(&mut self, di: usize, did: DefId, body: SSym<'d>) {
        use sv_lang::SystemTimingCheckKind as K;
        let real = self.out.types.real();
        let four = self.mode.keep4(true);
        let mut n = 0usize;
        let mut any_neg = false;
        for blk in body.members() {
            if blk.kind() != YK::SpecifyBlock {
                continue;
            }
            for c in blk.members() {
                if c.kind() != YK::SystemTimingCheck {
                    continue;
                }
                let kind = c.system_timing_check_kind();
                let args: Vec<sv_lang::SystemTimingCheckArg<'d>> =
                    c.system_timing_check_arguments().collect();
                // positions of (reference, data, limits, notifier) per kind
                let (ev_idx, lim_idx, ntf_idx, name): (&[usize], &[usize], usize, &str) = match kind
                {
                    K::Setup => (&[1, 0], &[2], 3, "$setup"),
                    K::Hold => (&[0, 1], &[2], 3, "$hold"),
                    K::SetupHold => (&[0, 1], &[2, 3], 4, "$setuphold"),
                    K::Removal => (&[0, 1], &[2], 3, "$removal"),
                    K::Recovery => (&[0, 1], &[2], 3, "$recovery"),
                    K::RecRem => (&[0, 1], &[2, 3], 4, "$recrem"),
                    K::Skew => (&[0, 1], &[2], 3, "$skew"),
                    K::TimeSkew => (&[0, 1], &[2], 3, "$timeskew"),
                    K::FullSkew => (&[0, 1], &[2, 3], 4, "$fullskew"),
                    K::Width => (&[0], &[1, 2], 3, "$width"),
                    K::Period => (&[0], &[1], 2, "$period"),
                    K::NoChange => (&[0, 1], &[2, 3], 4, "$nochange"),
                    K::Unknown => continue,
                };
                let mut evs = Vec::new();
                let mut text: Vec<(usize, String)> = Vec::new();
                let mut bad = false;
                for (j, &i) in ev_idx.iter().enumerate() {
                    let Some(a) = args.get(i) else {
                        bad = true;
                        break;
                    };
                    let Some(e) = a.expr else {
                        bad = true;
                        break;
                    };
                    let w = e.expr_type().map_or(1, |t| t.bit_width().max(1)) as u32;
                    let pty = self.out.types.bits(w, false, four);
                    let tag = format!("__Vtc{n}.e{j}");
                    let prev = self.spec_var(di, did, format!("{tag}.prev"), pty, None);
                    let ts =
                        self.spec_var(di, did, format!("{tag}.ts"), real, Some(Const::Real(-1.0)));
                    let (mask, any) = edge_mask(a.edge, &a.edge_descriptors);
                    let nm = e
                        .referenced_symbol()
                        .map_or("?".to_string(), |s| s.name().to_string());
                    let pre = match (a.edge, a.edge_descriptors.is_empty()) {
                        (EdgeKind::PosEdge, _) => "posedge ".to_string(),
                        (EdgeKind::NegEdge, _) => "negedge ".to_string(),
                        (_, false) => format!("edge[{}] ", a.edge_descriptors.join(",")),
                        (EdgeKind::BothEdges, _) => "edge ".to_string(),
                        _ => String::new(),
                    };
                    text.push((i, format!("{pre}{nm}")));
                    let edge_txt = match (a.edge, a.edge_descriptors.is_empty()) {
                        (EdgeKind::PosEdge, _) => "posedge".to_string(),
                        (EdgeKind::NegEdge, _) => "negedge".to_string(),
                        (_, false) => a.edge_descriptors.join(","),
                        (EdgeKind::BothEdges, _) => "edge".to_string(),
                        _ => String::new(),
                    };
                    evs.push(TcEv {
                        name: nm,
                        edge_txt,
                        cond_key: a.condition.map(cond_key),
                        expr: e,
                        cond: a.condition,
                        mask,
                        any,
                        prev,
                        pty,
                        ts,
                        dly: None,
                    });
                }
                if bad {
                    self.note(format!(
                        "Unsupported in carcilator: {name} with an elided event argument"
                    ));
                    continue;
                }
                let mut lims = Vec::new();
                let lim_exprs: Vec<Option<Expression<'d>>> = lim_idx
                    .iter()
                    .map(|&i| args.get(i).and_then(|a| a.expr))
                    .collect();
                for (j, &i) in lim_idx.iter().enumerate() {
                    let v = match args.get(i).and_then(|a| a.expr) {
                        Some(e) => const_delay(e).unwrap_or_else(|| {
                            self.note(format!(
                                "Unsupported in carcilator: {name} limit that is not a constant"
                            ));
                            0.0
                        }),
                        // an absent $width threshold is zero
                        None => 0.0,
                    };
                    if v < 0.0 && matches!(kind, K::SetupHold | K::RecRem) {
                        any_neg = true;
                    }
                    lims.push(self.spec_var(
                        di,
                        did,
                        format!("__Vtc{n}.l{j}"),
                        real,
                        Some(Const::Real(v)),
                    ));
                }
                let ntf = args.get(ntf_idx).and_then(|a| a.expr);
                let mut extra = Vec::new();
                if kind == K::NoChange {
                    extra.push(self.spec_var(
                        di,
                        did,
                        format!("__Vtc{n}.trail"),
                        real,
                        Some(Const::Real(-1.0)),
                    ));
                }
                // `$timeskew`/`$fullskew`: active flag, which event started the window, the token
                // of the window and the timer that expires it
                let mut flags = [false; 2];
                if matches!(kind, K::TimeSkew | K::FullSkew) {
                    let u32t = self.out.types.bits(32, false, false);
                    for (j, nm) in ["act", "tsev", "tok", "tmq"].iter().enumerate() {
                        let _ = j;
                        extra.push(self.spec_var(
                            di,
                            did,
                            format!("__Vtc{n}.{nm}"),
                            u32t,
                            Some(Const::uint(32, 0)),
                        ));
                    }
                    let fi = if kind == K::TimeSkew { 4 } else { 5 };
                    for (j, fl) in flags.iter_mut().enumerate() {
                        *fl = args
                            .get(fi + j)
                            .and_then(|a| a.expr)
                            .and_then(const_delay)
                            .is_some_and(|v| v != 0.0);
                    }
                }
                // `$setuphold(ref, data, s, h, ntf, tscond, tccond, delayed_ref, delayed_data)`
                // (the same positions in `$recrem`): the delayed signals follow the originals
                let mut copies = Vec::new();
                if matches!(kind, K::SetupHold | K::RecRem) {
                    for (ai, ei) in [(7usize, 0usize), (8, 1)] {
                        if let Some(dst) = args.get(ai).and_then(|a| a.expr)
                            && let Some(ev) = evs.get(ei)
                        {
                            copies.push((dst, ev.expr, ei));
                        }
                    }
                }
                let tsccond = if matches!(kind, K::SetupHold | K::RecRem) {
                    [
                        args.get(5).and_then(|a| a.expr),
                        args.get(6).and_then(|a| a.expr),
                    ]
                } else {
                    [None, None]
                };
                text.sort();
                let text: Vec<String> = text.into_iter().map(|(_, t)| t).collect();
                let ktext = format!("{name}({})", text.join(", "));
                let k = self.infos[di].tchecks.len();
                self.infos[di].tchecks.push(TcCheck {
                    cname: name.to_string(),
                    kind,
                    evs,
                    lims,
                    ntf,
                    text: ktext,
                    extra,
                    copies: copies.clone(),
                    tsccond,
                    flags,
                    ci: None,
                    lim_exprs,
                });
                self.infos[di].items.push(Item::TimingCheck(k));
                for j in 0..copies.len() {
                    self.infos[di].items.push(Item::TcCopy(k, j));
                }
                n += 1;
            }
        }
        if self.mode.neg_tchk && (any_neg || self.sdf_in_design()) {
            self.spec_neg(di, did);
        }
    }

    /// The negative-limit option (31.9): delayed copies of the reference and data signals of
    /// the `$setuphold`/`$recrem` checks, one per signal (31.9.1 examples 2 and 3), and the
    /// constraints their delays must satisfy.
    fn spec_neg(&mut self, di: usize, did: DefId) {
        use sv_lang::SystemTimingCheckKind as K;
        let nchecks = self.infos[di].tchecks.len();
        let sym_of = |e: Expression<'d>| e.referenced_symbol().map(|s| s.id());
        // signals that get a delayed version: those of the creating checks
        let mut sigs: Vec<(SymbolId, String, TypeId)> = Vec::new();
        for k in 0..nchecks {
            let c = &self.infos[di].tchecks[k];
            if !matches!(c.kind, K::SetupHold | K::RecRem) {
                continue;
            }
            for ev in c.evs.iter().take(2) {
                if let Some(id) = sym_of(ev.expr)
                    && !sigs.iter().any(|(x, _, _)| *x == id)
                {
                    sigs.push((id, ev.name.clone(), ev.pty));
                }
            }
        }
        if sigs.is_empty() {
            return;
        }
        let mut dlys = Vec::new();
        for (id, name, ty) in &sigs {
            let q = self.spec_var(di, did, format!("__Vdly.{name}"), *ty, None);
            let src = (0..nchecks)
                .flat_map(|k| self.infos[di].tchecks[k].evs.iter())
                .find(|e| sym_of(e.expr).as_ref() == Some(id))
                .map(|e| e.expr)
                .expect("signal of a check");
            dlys.push(DlySig {
                src,
                ty: *ty,
                q,
                sym: id.clone(),
            });
        }
        let u32t = self.out.types.bits(32, false, false);
        let warn = self.spec_var(
            di,
            did,
            "__Vneg.warned".to_string(),
            u32t,
            Some(Const::uint(32, 0)),
        );
        let mut negc = Vec::new();
        for k in 0..nchecks {
            let kind = self.infos[di].tchecks[k].kind;
            let creator = matches!(kind, K::SetupHold | K::RecRem);
            let uses = matches!(
                kind,
                K::Setup | K::Hold | K::Removal | K::Recovery | K::Width | K::Period | K::NoChange
            );
            if !creator && !uses {
                continue;
            }
            let nev = self.infos[di].tchecks[k].evs.len();
            for e in 0..nev {
                let id = sym_of(self.infos[di].tchecks[k].evs[e].expr);
                self.infos[di].tchecks[k].evs[e].dly =
                    id.and_then(|id| dlys.iter().position(|d: &DlySig<'d>| d.sym == id));
            }
            if creator {
                let c = &self.infos[di].tchecks[k];
                if let (Some(a), Some(b)) = (c.evs[0].dly, c.evs[1].dly) {
                    let (ls, lh) = if kind == K::SetupHold {
                        (c.lims[0], c.lims[1])
                    } else {
                        (c.lims[1], c.lims[0])
                    };
                    self.infos[di].tchecks[k].ci = Some(negc.len());
                    negc.push(NegCons { a, b, ls, lh });
                }
            }
        }
        let n = dlys.len();
        self.infos[di].dlys = dlys;
        self.infos[di].negc = negc;
        self.infos[di].neg_warn = Some(warn);
        for i in 0..n {
            self.infos[di].items.push(Item::TcDelay(i));
        }
    }
}

/// The reject and error limits of the path whose first terminals are `i` and `o`: the
/// path-specific `PATHPULSE$i$o`, else the global `PATHPULSE$` (30.7.1).
fn pulse_limits(
    pp: &[(String, f64, f64)],
    i: Option<String>,
    o: Option<String>,
) -> Option<(f64, f64)> {
    let specific = match (i, o) {
        (Some(i), Some(o)) => {
            let n = format!("PATHPULSE${i}${o}");
            pp.iter().find(|(x, _, _)| *x == n)
        }
        _ => None,
    };
    specific
        .or_else(|| pp.iter().find(|(x, _, _)| x == "PATHPULSE$"))
        .map(|(_, r, e)| (*r, *e))
}

impl<'d> P1<'d> {
    /// The real array of pulse limits of a path: 12 reject limits then 12 error limits, a
    /// negative value meaning "the delay" (30.7).
    pub(super) fn spec_lim_var(
        &mut self,
        di: usize,
        did: DefId,
        name: &str,
        lim: Option<(f64, f64)>,
    ) -> VarId {
        let rt = self.out.types.real();
        let ty = self
            .out
            .types
            .unpacked(rt, carc_ir::Range { left: 0, right: 23 });
        let (r, e) = lim.unwrap_or((
            crate::specify::pct_marker(self.mode.pulse_r),
            crate::specify::pct_marker(self.mode.pulse_e),
        ));
        let mut v = vec![Const::Real(r); 12];
        v.extend(vec![Const::Real(e); 12]);
        self.spec_var(di, did, name.to_string(), ty, Some(Const::Aggregate(v)))
    }

    /// `PATHPULSE$... = (reject [, error])`: slang keeps only the first value of the pair as the
    /// constant, so the declaration's own text gives the error limit.
    fn pathpulse_values(&mut self, m: SSym<'d>) -> Option<(f64, f64)> {
        let init = m.initializer()?;
        let first = crate::specify::const_delay(init)?.max(0.0);
        let text = self
            .trees
            .iter()
            .find_map(|t| m.syntax(t))
            .map(|n| n.text())
            .and_then(|d| d.split_once('=').map(|(_, r)| r.trim().to_string()));
        if std::env::var_os("CARC_SPEC_DEBUG").is_some() {
            eprintln!("pathpulse {} first={first} text={text:?}", m.name());
        }
        let err = text.and_then(|t| {
            let t = t.trim();
            let t = t.strip_prefix('(').and_then(|x| x.strip_suffix(')'))?;
            let mut depth = 0;
            let mut at = None;
            for (k, c) in t.char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    ',' if depth == 0 => {
                        at = Some(k);
                        break;
                    }
                    _ => {}
                }
            }
            let second = t[at? + 1..].trim();
            // `min:typ:max` takes the typical value
            let v = second
                .split(':')
                .nth(if second.contains(':') { 1 } else { 0 })?;
            v.trim().parse::<f64>().ok()
        });
        match err {
            Some(e) => Some((first, e.max(first))),
            None => Some((first, first)),
        }
    }
}

/// The initial `{token, value}` of a destination's update variable: token 0 and an unknown value,
/// which the lander applies at time 0 so the port starts at x like any output port variable.
fn yq_init(width: u32, four: bool) -> Option<Const> {
    let v = if four { "x" } else { "0" };
    let lit = format!(
        "{}'b{}{}",
        32 + width,
        "0".repeat(32),
        v.repeat(width as usize)
    );
    carc_ir::ConstBits::parse(&lit).ok().map(Const::Bits)
}
