// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Tri-state constructs Verilator rejects with `%Error-UNSUPPORTED` (V3Tristate.cpp), found on the
//! slang tree before elaboration lowers them:
//!
//! * `Unsupported: Conflicting pull directions.` — a `pullup` and a `pulldown` reach one net
//!   (`setPullDirection`), with the first pull as the second location. A pull on a constant
//!   select is recorded per bit and a conflict names the net (`setBitPullDirection`). Pulls of a
//!   child reach the parent through its output and inout connections (`visit(AstPin)`), before the
//!   parent's own pulls, as inlining orders them.
//! * `Unsupported: Unable to resolve unequal strength specifier` — an `assign` with a drive
//!   strength whose two strengths differ, unless it is the only assignment of its net.
//! * `Unsupported: tristate in top-level IO: '<pin>'` — an input port that its module compares
//!   with a Z constant (`===`/`!==`), at the connection in each parent.
//! * `Unsupported tristate construct: hierarchical driver of non-interface tri signal` — a
//!   continuous assignment to a net of another instance that holds Z.

use crate::{DiagInfo, Msg};
use std::collections::{BTreeMap, HashMap, HashSet};
use sv_lang::Symbol as SSym;
use sv_lang::{Design, Expression, SymbolId};
use sv_lang_kinds::{ExpressionKind as EK, SymbolKind as YK};

#[derive(Clone, Debug)]
struct Loc {
    file: String,
    line: u32,
    col: u32,
    len: u32,
}

#[derive(Clone, Debug)]
struct Pull {
    up: bool,
    at: Loc,
}

/// What is known of the pulls on one net.
#[derive(Clone, Default, Debug)]
struct NetPulls {
    whole: Option<Pull>,
    bits: BTreeMap<i64, bool>,
}

struct Checker<'d> {
    design: &'d Design,
    srcs: crate::fsmcov::SrcCache,
    /// Input ports that a module compares with a Z constant, by definition name and member
    /// count (the walk of a body is the one costly step; instances of a definition share it).
    z_inputs: HashMap<(String, usize), HashSet<String>>,
    /// Hierarchical name of each instance, by its body's symbol.
    body_path: HashMap<SymbolId, String>,
    trees: Vec<sv_lang::SyntaxTree>,
    texts: Vec<String>,
    msgs: Vec<Msg>,
    /// Messages already given, by (text, line, col): a definition reports once, at its first
    /// instance.
    seen: HashSet<(String, u32, u32)>,
}

/// The kind of connection a child's pulls cross.
fn crosses(d: sv_lang::ArgumentDirection) -> bool {
    matches!(
        d,
        sv_lang::ArgumentDirection::Out | sv_lang::ArgumentDirection::InOut
    )
}

fn unwrap_conn(e: Expression<'_>) -> Expression<'_> {
    let e = if e.kind() == EK::Invalid {
        e.invalid_child().unwrap_or(e)
    } else {
        e
    };
    if e.kind() == EK::Assignment {
        e.operands().first().copied().unwrap_or(e)
    } else {
        e
    }
}

/// `(net, lsb, width)` of a whole net or a constant select of one: `width` is `None` for the
/// whole net.
fn net_target<'d>(e: Expression<'d>) -> Option<(SSym<'d>, i64, Option<i64>, Option<i64>)> {
    match e.kind() {
        EK::NamedValue => Some((e.referenced_symbol()?, 0, None, None)),
        EK::ElementSelect | EK::RangeSelect => {
            let base = e.select_value()?;
            if base.kind() != EK::NamedValue {
                return None;
            }
            let sym = base.referenced_symbol()?;
            let bt = base.expr_type()?.canonical();
            let (l, r) = if bt.is_packed_array() {
                let g = bt.packed_array_range();
                (i64::from(g.left), i64::from(g.right))
            } else {
                (bt.bit_width() as i64 - 1, 0)
            };
            let pos = |i: i64| if l >= r { i - r } else { r - i };
            let (lsb, w) = if e.kind() == EK::ElementSelect {
                (pos(const_i64(e.selector()?)?), 1)
            } else if e.range_selection_kind().unwrap_or(0) == 0 {
                let (a, b) = (const_i64(e.range_left()?)?, const_i64(e.range_right()?)?);
                (pos(a).min(pos(b)), (pos(a) - pos(b)).abs() + 1)
            } else {
                return None;
            };
            Some((sym, lsb, Some(w), None))
        }
        _ => None,
    }
}

/// Byte offset of the last whole-word occurrence of `name` in `seg`.
fn last_word(seg: &str, name: &str) -> Option<usize> {
    let b = seg.as_bytes();
    seg.match_indices(name)
        .filter(|(i, _)| {
            let pre = *i == 0 || !carc_front::src_text::is_ident_byte(b[i - 1]);
            let post = b
                .get(i + name.len())
                .is_none_or(|&c| !carc_front::src_text::is_ident_byte(c));
            pre && post
        })
        .map(|(i, _)| i)
        .last()
}

fn const_i64(e: Expression<'_>) -> Option<i64> {
    let cv = e.constant_value()?;
    let sv = cv.as_integer()?;
    if sv.has_unknown() {
        return None;
    }
    sv.as_i64()
}

impl<'d> Checker<'d> {
    /// Raw file name and position of `sp`.
    fn raw_of_span(&self, sp: sv_lang::SourceSpan) -> Option<(String, u32, u32)> {
        let l = self.design.session().resolve_location(sp.start)?;
        Some((l.file.clone(), l.line as u32, l.column as u32))
    }

    /// Location of the declaration name `name` of `sym` (its syntax node, searched backwards).
    fn decl_loc(&mut self, sym: SSym<'d>, name: &str, file: &str) -> Option<Loc> {
        for (t, text) in self.trees.iter().zip(&self.texts) {
            let Some(n) = sym.syntax(t) else { continue };
            let r = n.byte_range();
            let (s, e) = (r.start.min(text.len()), r.end.min(text.len()));
            let seg = &text[s..e];
            let at = last_word(seg, name)?;
            let off = s + at;
            let before = &text.as_bytes()[..off];
            let line = before.iter().filter(|&&c| c == b'\n').count() as u32 + 1;
            let col = (off
                - before
                    .iter()
                    .rposition(|&c| c == b'\n')
                    .map_or(0, |i| i + 1)) as u32
                + 1;
            return Some(Loc {
                file: carc_front::compile::display_name(file),
                line,
                col,
                len: name.len() as u32,
            });
        }
        None
    }

    /// The instance name of a primitive instance: the first token of its syntax node.
    fn inst_name_loc(&mut self, inst: SSym<'d>, file: &str) -> Option<Loc> {
        for (t, text) in self.trees.iter().zip(&self.texts) {
            let Some(n) = inst.syntax(t) else { continue };
            let off = n.byte_range().start.min(text.len());
            let before = &text.as_bytes()[..off];
            let line = before.iter().filter(|&&c| c == b'\n').count() as u32 + 1;
            let col = (off
                - before
                    .iter()
                    .rposition(|&c| c == b'\n')
                    .map_or(0, |i| i + 1)) as u32
                + 1;
            let len = text[off..]
                .bytes()
                .take_while(|&c| carc_front::src_text::is_ident_byte(c))
                .count() as u32;
            return Some(Loc {
                file: carc_front::compile::display_name(file),
                line,
                col,
                len: len.max(1),
            });
        }
        None
    }

    fn push(&mut self, at: &Loc, text: String, inst: &str, other: Option<(Loc, String)>) {
        if !self.seen.insert((text.clone(), at.line, at.col)) {
            return;
        }
        self.msgs.push(Msg {
            file: at.file.clone(),
            line: at.line,
            col: at.col,
            text,
            diag: Some(Box::new(DiagInfo {
                error: true,
                code: "UNSUPPORTED",
                len: at.len,
                inst: inst.to_string(),
                other: other.map(|(l, t)| (l.file, l.line, l.col, l.len, t)),
            })),
        });
    }

    fn set_whole(&mut self, st: &mut NetPulls, new: Pull, inst: &str) {
        match &st.whole {
            None => st.whole = Some(new),
            Some(old) if old.up != new.up => {
                let old = old.clone();
                self.push(
                    &new.at.clone(),
                    "Unsupported: Conflicting pull directions.".to_string(),
                    inst,
                    Some((old.at, "... Location of conflicting pull.".to_string())),
                );
            }
            Some(_) => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn set_bit(
        &mut self,
        st: &mut NetPulls,
        bit: i64,
        up: bool,
        decl: &Option<Loc>,
        name: &str,
        inst: &str,
    ) {
        if let Some(&old) = st.bits.get(&bit)
            && old != up
            && let Some(at) = decl
        {
            self.push(
                at,
                format!("Conflicting pullup/pulldown direction on bit {bit} of '{name}'"),
                inst,
                None,
            );
        }
        st.bits.insert(bit, up);
    }

    /// Visit instance `sym` (path `path`); the pulls of its nets by name.
    fn visit(&mut self, sym: SSym<'d>, path: &str) -> HashMap<String, NetPulls> {
        let Some(body) = sym.instance_body() else {
            return HashMap::new();
        };
        let mut members = Vec::new();
        crate::defs::flatten(body, "", &mut members);
        let mut state: HashMap<SymbolId, (String, NetPulls)> = HashMap::new();
        let mut file = String::new();
        let remember_file = |this: &Self, e: Expression<'d>, file: &mut String| {
            if file.is_empty()
                && let Some((f, ..)) = this.raw_of_span(e.source_range())
            {
                *file = f;
            }
        };
        self.unequal_strengths(&members, path);
        self.hier_drivers(&members, path);
        // children first: their pulls reach this module's nets through output/inout pins
        for (m, prefix) in &members {
            if m.kind() != YK::Instance {
                continue;
            }
            let nm = crate::defs::inst_name(*m, prefix);
            let child_path = format!("{path}.{nm}");
            let child = self.visit(*m, &child_path);
            self.z_compared_inputs(*m, path);
            for pc in m.instance_port_connections() {
                let port = pc.port();
                if !crosses(port.port_direction()) {
                    continue;
                }
                let Some(e) = pc.expression() else { continue };
                let e = unwrap_conn(e);
                remember_file(self, e, &mut file);
                let Some(cs) = child.get(port.name()) else {
                    continue;
                };
                let Some((net, lsb, width, _)) = net_target(e) else {
                    continue;
                };
                let name = net.name().to_string();
                let decl = self.decl_loc(net, &name, &file);
                let mut st = state
                    .remove(&net.id())
                    .map_or_else(NetPulls::default, |(_, s)| s);
                match width {
                    None => {
                        if let Some(p) = &cs.whole {
                            self.set_whole(&mut st, p.clone(), path);
                        }
                        for (&b, &up) in &cs.bits {
                            self.set_bit(&mut st, b, up, &decl, &name, path);
                        }
                    }
                    Some(w) => {
                        if let Some(p) = &cs.whole {
                            for i in 0..w {
                                self.set_bit(&mut st, lsb + i, p.up, &decl, &name, path);
                            }
                        }
                        for (&b, &up) in &cs.bits {
                            self.set_bit(&mut st, lsb + b, up, &decl, &name, path);
                        }
                    }
                }
                state.insert(net.id(), (name, st));
            }
        }
        // the module's own pulls
        for (m, _) in &members {
            if m.kind() != YK::PrimitiveInstance {
                continue;
            }
            let Some(kw) = crate::prim::keyword(&self.trees, *m) else {
                continue;
            };
            if kw != "pullup" && kw != "pulldown" {
                continue;
            }
            let Some(t) = m.primitive_instance_port_connections().next() else {
                continue;
            };
            let t = unwrap_conn(t);
            remember_file(self, t, &mut file);
            let Some((net, lsb, width, _)) = net_target(t) else {
                continue;
            };
            let up = kw == "pullup";
            let name = net.name().to_string();
            let decl = self.decl_loc(net, &name, &file);
            let mut st = state
                .remove(&net.id())
                .map_or_else(NetPulls::default, |(_, s)| s);
            match width {
                None => {
                    if let Some(at) = self.inst_name_loc(*m, &file) {
                        self.set_whole(&mut st, Pull { up, at }, path);
                    }
                }
                Some(w) => {
                    for i in 0..w {
                        self.set_bit(&mut st, lsb + i, up, &decl, &name, path);
                    }
                }
            }
            state.insert(net.id(), (name, st));
        }
        state.into_values().collect()
    }
}

impl<'d> Checker<'d> {
    /// `(file, line, col, len)` of a position found by `fsmcov::Pos`.
    fn locate(&mut self, p: crate::fsmcov::Pos) -> Option<Loc> {
        let (file, line, col, len) = self.srcs.locate(self.design, p)?;
        Some(Loc {
            file,
            line,
            col,
            len,
        })
    }

    /// V3Tristate `visitAssign`: an `assign` whose two strengths differ cannot be resolved,
    /// unless it is the only assignment of its net once the static resolution has removed every
    /// assignment that cannot change the net's value (`removeAssignmentsNotStrongerThan...`).
    /// A net with anything but plain continuous assignments (gates, initialisers, delays,
    /// connections, wired kinds) is not analysed.
    fn unequal_strengths(&mut self, members: &[(SSym<'d>, String)], path: &str) {
        struct Rec<'d> {
            lhs: Expression<'d>,
            s0: u8,
            s1: u8,
            /// `Some(v)`: the right side is a constant whose bits are all `v`.
            uniform: Option<bool>,
            tri: bool,
        }
        let rank = |s: Option<sv_lang::DriveStrength>| match s {
            Some(sv_lang::DriveStrength::HighZ) => 0u8,
            Some(sv_lang::DriveStrength::Weak) => 1,
            Some(sv_lang::DriveStrength::Pull) => 2,
            Some(sv_lang::DriveStrength::Supply) => 4,
            Some(sv_lang::DriveStrength::Strong) | None => 3,
        };
        let mut recs: HashMap<SymbolId, Vec<Rec<'d>>> = HashMap::new();
        let mut opaque: HashSet<SymbolId> = HashSet::new();
        let mut any_unequal = false;
        fn mark<'d>(set: &mut HashSet<SymbolId>, e: Expression<'d>) {
            let e = unwrap_conn(e);
            if e.kind() == EK::NamedValue
                && let Some(s) = e.referenced_symbol()
            {
                set.insert(s.id());
            }
        }
        for (m, _) in members {
            match m.kind() {
                YK::ContinuousAssign => {
                    let Some(a) = m.continuous_assign_assignment() else {
                        continue;
                    };
                    let a = if a.kind() == EK::Invalid {
                        a.invalid_child().unwrap_or(a)
                    } else {
                        a
                    };
                    let ops = a.operands();
                    let (Some(&lhs), Some(&rhs)) = (ops.first(), ops.get(1)) else {
                        continue;
                    };
                    let timed = m.continuous_assign_delay().is_some();
                    let net = (lhs.kind() == EK::NamedValue)
                        .then(|| lhs.referenced_symbol())
                        .flatten()
                        .filter(|s| s.kind() == YK::Net);
                    let ds = m.continuous_assign_drive_strength();
                    let (s0, s1) = (rank(ds.strength0), rank(ds.strength1));
                    if s0 != s1 {
                        any_unequal = true;
                    }
                    match net {
                        Some(n) if !timed => {
                            let uniform = rhs
                                .constant_value()
                                .and_then(|c| c.as_integer().cloned())
                                .and_then(|v| {
                                    if v.has_unknown() {
                                        None
                                    } else if v.count_ones() == 0 {
                                        Some(false)
                                    } else if v.count_ones() == v.bit_width() {
                                        Some(true)
                                    } else {
                                        None
                                    }
                                });
                            recs.entry(n.id()).or_default().push(Rec {
                                lhs,
                                s0,
                                s1,
                                uniform,
                                tri: crate::expr::rhs_drives_z(rhs),
                            });
                        }
                        // not a plain net, or a delayed assignment: unresolvable when unequal
                        _ => {
                            mark(&mut opaque, lhs);
                            if s0 != s1 {
                                let at =
                                    self.locate(crate::fsmcov::Pos::AssignOp(lhs.source_range()));
                                if let Some(at) = at {
                                    self.push(
                                        &at,
                                        "Unsupported: Unable to resolve unequal strength specifier"
                                            .to_string(),
                                        path,
                                        None,
                                    );
                                }
                            }
                        }
                    }
                }
                YK::Net => {
                    if m.initializer().is_some() {
                        opaque.insert(m.id());
                    }
                    if matches!(
                        m.net_kind(),
                        sv_lang::NetKind::WAnd
                            | sv_lang::NetKind::WOr
                            | sv_lang::NetKind::TriAnd
                            | sv_lang::NetKind::TriOr
                    ) {
                        opaque.insert(m.id());
                    }
                }
                YK::PrimitiveInstance => {
                    for c in m.primitive_instance_port_connections() {
                        mark(&mut opaque, c);
                    }
                }
                YK::Instance => {
                    for pc in m.instance_port_connections() {
                        if let Some(e) = pc.expression() {
                            mark(&mut opaque, e);
                        }
                    }
                }
                _ => {}
            }
        }
        if !any_unequal {
            return;
        }
        let mut ordered: Vec<(SymbolId, Vec<Rec<'d>>)> = recs.into_iter().collect();
        // report in source order
        ordered.sort_by_key(|(_, v)| {
            v.first()
                .map(|r| {
                    let sp = r.lhs.source_range();
                    (sp.start.buffer, sp.start.offset)
                })
                .unwrap_or_default()
        });
        for (net, mut v) in ordered {
            if opaque.contains(&net) {
                continue;
            }
            if v.len() > 1 {
                // removeAssignmentsNotStrongerThanUniformConstant
                let strongest = |val: bool, v: &[Rec<'d>]| {
                    v.iter()
                        .enumerate()
                        .filter(|(_, r)| r.uniform == Some(val))
                        .max_by_key(|(_, r)| if val { r.s1 } else { r.s0 })
                        .map(|(i, r)| (i, if val { r.s1 } else { r.s0 }))
                };
                let mut best: Option<(usize, u8)> = None;
                for val in [false, true] {
                    if let Some((i, st)) = strongest(val, &v)
                        && best.is_none_or(|(_, g)| st >= g)
                    {
                        best = Some((i, st));
                    }
                }
                let not_stronger = |r: &Rec<'d>, st: u8| {
                    (r.s0 <= st && r.s1 <= st)
                        || (r.s0 <= st && r.uniform == Some(false))
                        || (r.s1 <= st && r.uniform == Some(true))
                };
                if let Some((keep, st)) = best {
                    let mut i = 0;
                    v.retain(|r| {
                        let k = i == keep || !not_stronger(r, st);
                        i += 1;
                        k
                    });
                }
                // removeAssignmentsNotStrongerThanNonTristate
                if v.len() > 1 {
                    let pick = v
                        .iter()
                        .enumerate()
                        .max_by(|(_, a), (_, b)| {
                            if a.tri {
                                return if b.tri {
                                    std::cmp::Ordering::Equal
                                } else {
                                    std::cmp::Ordering::Less
                                };
                            }
                            if b.tri {
                                return std::cmp::Ordering::Greater;
                            }
                            a.s0.min(a.s1).cmp(&b.s0.min(b.s1))
                        })
                        .filter(|(_, r)| !r.tri)
                        .map(|(i, r)| (i, r.s0.min(r.s1)));
                    if let Some((keep, st)) = pick {
                        let mut i = 0;
                        v.retain(|r| {
                            let k = i == keep || !not_stronger(r, st);
                            i += 1;
                            k
                        });
                    }
                }
            }
            let single = v.len() == 1;
            for r in &v {
                if r.s0 == r.s1 || single {
                    continue;
                }
                if let Some(at) = self.locate(crate::fsmcov::Pos::AssignOp(r.lhs.source_range())) {
                    self.push(
                        &at,
                        "Unsupported: Unable to resolve unequal strength specifier".to_string(),
                        path,
                        None,
                    );
                }
            }
        }
    }

    /// V3Tristate `visit(AstPin)`: an input port that its module compares with a Z constant is
    /// tri-state, and nothing resolves it at the connection.
    fn z_compared_inputs(&mut self, inst: SSym<'d>, path: &str) {
        let Some(body) = inst.instance_body() else {
            return;
        };
        let key = (
            inst.instance_definition()
                .map_or_else(|| inst.name().to_string(), |d| d.name().to_string()),
            body.members().count(),
        );
        if !self.z_inputs.contains_key(&key) {
            let mut hit: HashSet<String> = HashSet::new();
            let mut visit_expr = |e: Expression<'d>| {
                if e.kind() != EK::BinaryOp
                    || !matches!(
                        e.binary_op(),
                        Some(sv_lang::BinaryOp::CaseEquality | sv_lang::BinaryOp::CaseInequality)
                    )
                {
                    return;
                }
                let (Some(l), Some(r)) = (e.left(), e.right()) else {
                    return;
                };
                for (k, v) in [(l, r), (r, l)] {
                    if crate::expr::rhs_drives_z(k)
                        && let Some(s) = port_read(v)
                    {
                        hit.insert(s.name().to_string());
                    }
                }
            };
            for m in body.members() {
                match m.kind() {
                    YK::ContinuousAssign => {
                        if let Some(a) = m.continuous_assign_assignment() {
                            walk(a.as_sem_node(), &mut visit_expr);
                        }
                    }
                    YK::ProceduralBlock | YK::Subroutine => {
                        if let Some(b) = m.body() {
                            walk(b.as_sem_node(), &mut visit_expr);
                        }
                    }
                    _ => {}
                }
            }
            self.z_inputs.insert(key.clone(), hit);
        }
        let hit = self.z_inputs[&key].clone();
        if hit.is_empty() {
            return;
        }
        for (i, pc) in inst.instance_port_connections().enumerate() {
            let port = pc.port();
            let Some(var) = port.port_internal_symbol() else {
                continue;
            };
            if port.port_direction() != sv_lang::ArgumentDirection::In || !hit.contains(var.name())
            {
                continue;
            }
            let Some(e) = pc.expression() else { continue };
            let Some((file, line, col)) = self.raw_of_span(e.source_range()) else {
                continue;
            };
            // `.name(expr)` is at the name (verilog.y `$<fl>2`); a positional pin at its
            // expression, named `__pinNumber<n>`.
            let (name, col) = match self.srcs.line(&file, line) {
                Some(text) => {
                    let before = text.get(..col as usize - 1).unwrap_or("").trim_end();
                    match before.strip_suffix('(') {
                        Some(h) => {
                            let h = h.trim_end();
                            let n = h
                                .bytes()
                                .rev()
                                .take_while(|&c| carc_front::src_text::is_ident_byte(c))
                                .count();
                            if n > 0 && h[..h.len() - n].ends_with('.') {
                                (h[h.len() - n..].to_string(), (h.len() - n + 1) as u32)
                            } else {
                                (format!("__pinNumber{}", i + 1), col)
                            }
                        }
                        None => (format!("__pinNumber{}", i + 1), col),
                    }
                }
                None => (format!("__pinNumber{}", i + 1), col),
            };
            let len = self
                .srcs
                .line(&file, line)
                .and_then(|t| {
                    t.get(col as usize - 1..).map(|r| {
                        r.bytes()
                            .take_while(|&c| carc_front::src_text::is_ident_byte(c))
                            .count()
                            .max(1) as u32
                    })
                })
                .unwrap_or(1);
            let at = Loc {
                file: carc_front::compile::display_name(&file),
                line,
                col,
                len,
            };
            self.push(
                &at,
                format!("Unsupported: tristate in top-level IO: '{name}'"),
                path,
                None,
            );
        }
    }

    /// V3Tristate `visit(AstVarXRef)`: a continuous assignment to a tri-state net of another
    /// instance.
    fn hier_drivers(&mut self, members: &[(SSym<'d>, String)], path: &str) {
        for (m, _) in members {
            if m.kind() != YK::ContinuousAssign {
                continue;
            }
            let Some(a) = m.continuous_assign_assignment() else {
                continue;
            };
            let a = if a.kind() == EK::Invalid {
                a.invalid_child().unwrap_or(a)
            } else {
                a
            };
            let Some(&lhs) = a.operands().first() else {
                continue;
            };
            if lhs.kind() != EK::HierarchicalValue {
                continue;
            }
            let Some(net) = lhs.referenced_symbol().filter(|s| s.kind() == YK::Net) else {
                continue;
            };
            let Some(body) = net.parent().and_then(|p| p.containing_instance()) else {
                continue;
            };
            if body
                .instance_body_parent_instance()
                .is_some_and(|i| i.instance_is_interface())
            {
                continue;
            }
            let tri = !matches!(
                net.net_kind(),
                sv_lang::NetKind::Wire | sv_lang::NetKind::UWire
            ) || a
                .operands()
                .get(1)
                .is_some_and(|r| crate::expr::rhs_drives_z(*r));
            if !tri {
                continue;
            }
            let name = net.name().to_string();
            let end = lhs.source_range();
            if let Some(e) = self.design.session().resolve_location(end.end) {
                let at = Loc {
                    file: carc_front::compile::display_name(&e.file),
                    line: e.line as u32,
                    col: (e.column as u32).saturating_sub(name.len() as u32),
                    len: name.len() as u32,
                };
                self.push(
                    &at,
                    format!(
                        "Unsupported tristate construct: hierarchical driver of non-interface tri signal: '{name}'"
                    ),
                    path,
                    None,
                );
                let tpath = self.body_path.get(&body.id()).cloned().unwrap_or_default();
                if let Some(d) = self.decl_loc(net, &name, &e.file) {
                    self.push(
                        &d,
                        format!(
                            "Unsupported tristate construct (in graph; not converted): VAR '{name}'"
                        ),
                        &tpath,
                        None,
                    );
                }
            }
        }
    }
}

/// The port variable that `e` reads whole or through a select, if it is an input port's.
fn port_read<'d>(e: Expression<'d>) -> Option<SSym<'d>> {
    let e = if matches!(e.kind(), EK::ElementSelect | EK::RangeSelect) {
        e.select_value()?
    } else {
        e
    };
    if e.kind() != EK::NamedValue {
        return None;
    }
    e.referenced_symbol()
}

/// Every expression below `n`.
fn walk<'d>(n: sv_lang::SemNode<'d>, f: &mut impl FnMut(Expression<'d>)) {
    if let Some(e) = n.as_expression() {
        f(e);
    }
    for c in n.children() {
        walk(c, f);
    }
}

fn collect_paths<'d>(sym: SSym<'d>, path: &str, out: &mut HashMap<SymbolId, String>) {
    let Some(body) = sym.instance_body() else {
        return;
    };
    out.insert(body.id(), path.to_string());
    let mut members = Vec::new();
    crate::defs::flatten(body, "", &mut members);
    for (m, prefix) in members {
        if m.kind() == YK::Instance {
            let nm = crate::defs::inst_name(m, &prefix);
            collect_paths(m, &format!("{path}.{nm}"), out);
        }
    }
}

/// The `%Error-UNSUPPORTED` diagnostics of the pull checks over the whole design.
pub(crate) fn check(design: &Design) -> Vec<Msg> {
    let trees = design.syntax_trees();
    let texts: Vec<String> = trees.iter().map(|t| t.text()).collect();
    if !texts.iter().any(|t| text_mentions_tristate(t)) {
        return Vec::new();
    }
    let mut body_path = HashMap::new();
    for t in design.top_instances() {
        collect_paths(t, t.name(), &mut body_path);
    }
    let mut c = Checker {
        design,
        srcs: crate::fsmcov::SrcCache::default(),
        z_inputs: HashMap::new(),
        body_path,
        trees,
        texts,
        msgs: Vec::new(),
        seen: HashSet::new(),
    };
    for t in design.top_instances() {
        let nm = t.name().to_string();
        c.visit(t, &nm);
    }
    c.msgs
}

fn text_mentions_tristate(text: &str) -> bool {
    const WORDS: &[&str] = &[
        "pullup", "pulldown", "strong0", "strong1", "weak0", "weak1", "pull0", "pull1", "supply0",
        "supply1", "tri ", "tri\t", "tri[", "tri0", "tri1", "'bz", "'bZ", "'z", "'Z", "'hz", "'hZ",
        "'bx",
    ];
    WORDS.iter().any(|w| text.contains(w))
}

/// Does any source of `design` mention a construct that [`check`] reports on? A lint run
/// elaborates only such designs.
pub fn mentions_tristate(design: &Design) -> bool {
    design
        .syntax_trees()
        .iter()
        .any(|t| text_mentions_tristate(&t.text()))
}
