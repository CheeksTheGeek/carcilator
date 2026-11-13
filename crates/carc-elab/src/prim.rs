// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Gate and user-defined primitive instances (IEEE 1800-2023 28, 29).
//!
//! Which primitive an instance is comes from the syntax tree (binding request BR-elab-5: slang
//! has no `PrimitiveInstanceSymbol::primitiveType` accessor): the first token of the enclosing
//! instantiation is the gate keyword or the UDP name.
//!
//! Gates become continuous drivers of their output connection. `pullup` / `pulldown` drive a
//! constant with `pull` strength. A combinational UDP is a priority mux over its table, the last
//! matching row winning (`V3Udp.cpp:1-265`, one `if` per row in file order); a sequential UDP is
//! a state variable updated by a process that tracks the previous value of each input, and a
//! continuous driver of the output from the state.
//!
//! Departures from Verilator, recorded in `docs/divergences.md`: strengths other than
//! `strong` / `pull` / `weak` / `supply` / `highz` are not modelled, `rnmos`/`rpmos`/`rcmos` only
//! lower the drive strength by one level, and the bidirectional `tran` family joins nets (`defs::net_alias_groups`) only
//! when always conducting (`tran`, `tranif*` with a constant control).

use crate::expr::Lower;
use crate::types::resolve_unknown;
use carc_ir::Idx;
use carc_ir::{
    BinOp, Const, ConstBits, DriveStrength, Place, Strength, UnOp, ValueId, VarId, WriteKind,
};
use sv_lang::{DriveStrengthPair, Expression, Symbol, SyntaxTree};
use sv_lang_kinds::SymbolKind as YK;

type Sym<'d> = Symbol<'d>;

/// Gate keywords and what they lower to.
const GATES: &[&str] = &[
    "and", "nand", "or", "nor", "xor", "xnor", "buf", "not", "bufif0", "bufif1", "notif0",
    "notif1", "nmos", "pmos", "rnmos", "rpmos", "cmos", "rcmos", "pullup", "pulldown", "tran",
    "rtran", "tranif0", "tranif1", "rtranif0", "rtranif1",
];

/// The gate keyword or UDP name an instance was written with.
pub(crate) fn keyword(trees: &[SyntaxTree], inst: Sym<'_>) -> Option<String> {
    for t in trees {
        let Some(n) = inst.syntax(t) else { continue };
        let first = n.parent()?.first_token()?;
        return Some(first.text().to_string());
    }
    None
}

/// The static keyword of a built-in gate, if `kw` is one.
pub(crate) fn gate_of(kw: &str) -> Option<&'static str> {
    GATES.iter().copied().find(|g| *g == kw)
}

/// Does the gate produce a high-impedance output?
pub(crate) fn gate_has_z(g: &str) -> bool {
    matches!(
        g,
        "bufif0"
            | "bufif1"
            | "notif0"
            | "notif1"
            | "nmos"
            | "pmos"
            | "rnmos"
            | "rpmos"
            | "cmos"
            | "rcmos"
    )
}

/// The user-defined primitive called `name`.
pub(crate) fn find_udp<'d>(design: &'d sv_lang::Design, name: &str) -> Option<Sym<'d>> {
    design.compilation_units().find_map(|cu| {
        cu.members()
            .find(|m| m.kind() == YK::Primitive && m.name() == name)
    })
}

/// A drive strength pair is the default `(strong0, strong1)`.
pub(crate) fn pair_is_default(p: &DriveStrengthPair) -> bool {
    p.strength0.is_none() && p.strength1.is_none()
}

fn strength(s: Option<sv_lang::DriveStrength>) -> Strength {
    use sv_lang::DriveStrength as D;
    match s {
        None | Some(D::Strong) => Strength::Strong,
        Some(D::Supply) => Strength::Supply,
        Some(D::Pull) => Strength::Pull,
        Some(D::Weak) => Strength::Weak,
        Some(D::HighZ) => Strength::HighZ,
    }
}

/// The level of a drive strength in the LRM 28.12 numbering used by `%v`: highz 0, weak 3, pull 5,
/// strong 6, supply 7.
fn strength_level(s: Strength) -> u8 {
    match s {
        Strength::HighZ => 0,
        Strength::Weak => 3,
        Strength::Pull => 5,
        Strength::Strong => 6,
        Strength::Supply => 7,
    }
}

pub(crate) fn mentions(e: Expression<'_>, id: &sv_lang::SymbolId) -> bool {
    if e.referenced_symbol().is_some_and(|s| s.id() == *id) {
        return true;
    }
    if e.kind() == sv_lang_kinds::ExpressionKind::Conversion
        && let Some(o) = e.conversion_operand()
        && mentions(o, id)
    {
        return true;
    }
    e.operands().into_iter().any(|o| mentions(o, id))
}

impl<'d> Lower<'_, '_, 'd, '_> {
    /// The strengths `(strength0, strength1)` a `%v` of the net `a` shows (21.2.1.5), when the
    /// net has exactly one driver in its module that is a continuous assignment, a gate or a net
    /// declaration assignment: a `supply` net, or an undriven `tri0`/`tri1`/wire. A net with
    /// several or unknown drivers (ports, instances, generate blocks) gives `None`.
    pub(crate) fn net_static_strength(&mut self, a: Expression<'d>) -> Option<(u8, u8)> {
        use sv_lang::NetKind as NK;
        use sv_lang_kinds::ExpressionKind as EK;
        let mut a = a;
        while a.kind() == EK::Conversion {
            a = a.conversion_operand()?;
        }
        if a.kind() != EK::NamedValue {
            return None;
        }
        let sym = a.referenced_symbol()?;
        if sym.kind() != YK::Net {
            return None;
        }
        let info = self.cx.info();
        let v = *info.var_of.get(&sym.id())?;
        if info.ports.contains(&v) {
            return None;
        }
        let id = sym.id();
        let trees = self.cx.design.syntax_trees();
        let nkind = crate::defs::net_keyword_of(&trees, &sym);
        match nkind {
            NK::Supply0 | NK::Supply1 => return Some((7, 7)),
            NK::Wire
            | NK::Tri
            | NK::Tri0
            | NK::Tri1
            | NK::WAnd
            | NK::WOr
            | NK::TriAnd
            | NK::TriOr
            | NK::TriReg
            | NK::UWire => {}
            _ => return None,
        }
        let mut drivers: Vec<DriveStrength> = Vec::new();
        if sym.initializer().is_some() {
            let ds = sym.net_drive_strength();
            drivers.push(if pair_is_default(&ds) {
                DriveStrength::STRONG
            } else {
                drive_of(&ds)
            });
        }
        for m in info.body.members() {
            match m.kind() {
                YK::ContinuousAssign => {
                    let Some(asg) = m.continuous_assign_assignment() else {
                        continue;
                    };
                    let Some(lhs) = asg.operands().first().copied() else {
                        continue;
                    };
                    if !mentions(lhs, &id) {
                        continue;
                    }
                    let mut l = lhs;
                    while l.kind() == EK::Conversion {
                        l = l.conversion_operand()?;
                    }
                    if l.kind() != EK::NamedValue {
                        return None;
                    }
                    let ds = m.continuous_assign_drive_strength();
                    drivers.push(if pair_is_default(&ds) {
                        DriveStrength::STRONG
                    } else {
                        drive_of(&ds)
                    });
                }
                YK::PrimitiveInstance => {
                    let conns: Vec<Expression<'d>> =
                        m.primitive_instance_port_connections().collect();
                    if !conns.iter().any(|c| mentions(*c, &id)) {
                        continue;
                    }
                    let kw = keyword(&trees, m)?;
                    let gate = gate_of(&kw)?;
                    let outs: &[Expression<'d>] = match gate {
                        "buf" | "not" => &conns[..conns.len().saturating_sub(1)],
                        "tran" | "rtran" | "tranif0" | "tranif1" | "rtranif0" | "rtranif1" => {
                            return None;
                        }
                        _ => &conns[..conns.len().min(1)],
                    };
                    if !outs.iter().any(|c| mentions(*c, &id)) {
                        continue;
                    }
                    if !outs
                        .iter()
                        .all(|c| !mentions(*c, &id) || c.referenced_symbol().is_some())
                    {
                        return None;
                    }
                    let ds = m.primitive_instance_drive_strength();
                    let d = match gate {
                        "pullup" | "pulldown" => {
                            let s = if pair_is_default(&ds) {
                                Strength::Pull
                            } else if gate == "pullup" {
                                strength(ds.strength1)
                            } else {
                                strength(ds.strength0)
                            };
                            DriveStrength { zero: s, one: s }
                        }
                        _ if pair_is_default(&ds) => DriveStrength::STRONG,
                        _ => drive_of(&ds),
                    };
                    drivers.push(d);
                }
                // anything else that could connect or drive the net: unknown
                YK::Instance
                | YK::InstanceArray
                | YK::GenerateBlock
                | YK::GenerateBlockArray
                | YK::CheckerInstance => return None,
                _ => {}
            }
        }
        match drivers.as_slice() {
            // a `tri0`/`tri1` pulls its `z` bits: the driver alone does not fix the strength
            [_] if matches!(nkind, NK::Tri0 | NK::Tri1 | NK::TriReg) => None,
            [d] => Some((strength_level(d.zero), strength_level(d.one))),
            [] => match nkind {
                NK::Tri0 | NK::Tri1 => Some((5, 5)),
                NK::TriReg => None,
                _ => Some((6, 6)),
            },
            _ => None,
        }
    }
}

/// The `(strength0, strength1)` of a parsed pair (absent sides are `strong`).
pub(crate) fn drive_of(p: &DriveStrengthPair) -> DriveStrength {
    DriveStrength {
        zero: strength(p.strength0),
        one: strength(p.strength1),
    }
}

fn reduce(s: Strength) -> Strength {
    match s {
        Strength::Supply => Strength::Pull,
        Strength::Strong => Strength::Pull,
        Strength::Pull => Strength::Weak,
        o => o,
    }
}

/// One cell of a UDP table row.
#[derive(Clone, Copy)]
enum Cell {
    /// A level symbol: `0 1 x ? b`.
    Level(char),
    /// A transition `(ab)` (`r f p n *` are expanded by the matcher).
    Edge(char, char),
    /// `r f p n *`.
    Short(char),
}

fn parse_cells(s: &str) -> Vec<Cell> {
    let cs: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '(' && i + 3 < cs.len() {
            let (a, b) = (
                cs[i + 1].to_ascii_lowercase(),
                cs[i + 2].to_ascii_lowercase(),
            );
            out.push(Cell::Edge(a, b));
            i += 4;
            continue;
        }
        let c = cs[i].to_ascii_lowercase();
        out.push(match c {
            'r' | 'f' | 'p' | 'n' | '*' => Cell::Short(c),
            _ => Cell::Level(c),
        });
        i += 1;
    }
    out
}

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// A one-bit constant `0 1 x z`: four-state where the value has to survive, else resolved
    /// like any literal in two-state mode.
    fn pconst(&mut self, c: char, keep4: bool) -> ValueId {
        let mut b = ConstBits::zero(1);
        match c {
            '1' => b.value[0] = 1,
            'x' => b.unknown[0] = 1,
            'z' => {
                b.value[0] = 1;
                b.unknown[0] = 1;
                self.cx.saw_z = true;
            }
            _ => {}
        }
        let four = self.cx.mode.four_state || keep4 || (self.cx.mode.nets4 && c == 'z');
        if !four {
            resolve_unknown(&mut b, self.cx.mode.x_ones);
        }
        let ty = self.b.types().bits(1, false, four);
        self.b.konst(ty, Const::Bits(b))
    }

    /// One-bit value of a primitive input connection.
    pub(crate) fn pin(&mut self, e: Expression<'d>) -> ValueId {
        self.expr4 = self.cx.expr4_item();
        let v = self.expr(e);
        self.expr4 = false;
        match self.bi(v) {
            Some(i) if i.width > 1 => self.b.trunc(v, 1),
            _ => v,
        }
    }

    fn pgate_delay(&mut self, inst: Sym<'d>, span: sv_lang::SourceSpan) -> Option<ValueId> {
        self.gate_delays = None;
        let n = inst.primitive_instance_delay()?;
        if self.cx.mode.no_timing {
            return None;
        }
        // slang hands a gate delay over as the delay expression itself, or as a timing control.
        match n.as_expression() {
            Some(e) => Some(self.delay_value(e)),
            None => {
                // `#(rise, fall[, turn-off])`: `pout` picks the amount by the new value
                self.gate_delays = self.delay_list_of(n);
                self.delay_amount_of(n, span)
            }
        }
    }

    /// A driver whose strength on one value is `highz` (6.3.2.2: `assign (highz1, strong0) w = d`)
    /// drives nothing where it would drive that value (LRM 28.11): those bits become `z`, which
    /// every net resolution already ignores. Unknown bits keep driving.
    pub(crate) fn mask_highz(&mut self, v: ValueId, ds: DriveStrength) -> ValueId {
        let (hz0, hz1) = (ds.zero == Strength::HighZ, ds.one == Strength::HighZ);
        let Some(i) = self.bi(v).filter(|i| i.four_state && (hz0 || hz1)) else {
            return v;
        };
        let z = self.pconst('z', true);
        let mut parts = Vec::new();
        for b in (0..i.width).rev() {
            let bit = if i.width == 1 {
                v
            } else {
                let lsb = self.b.uint(32, u64::from(b));
                self.b.extract(v, lsb, 1)
            };
            let mut r = bit;
            for (hz, c) in [(hz1, '1'), (hz0, '0')] {
                if hz {
                    let is = self.ceq(bit, c);
                    r = self.b.mux(is, z, r);
                }
            }
            parts.push(r);
        }
        if parts.len() == 1 {
            parts[0]
        } else {
            self.b.concat(&parts)
        }
    }

    /// Drive output connection `out` with `val` (a delayed update when `delay` is set).
    fn pout(&mut self, out: Expression<'d>, val: ValueId, delay: Option<ValueId>) {
        let Some((p, pty)) = self.place(out) else {
            return;
        };
        let mut v = self.fit(val, pty);
        if let Some(ds) = self.gate_highz {
            v = self.mask_highz(v, ds);
        }
        let delay = match (delay, self.gate_delays.clone()) {
            (Some(_), Some(list)) => Some(self.select_delay(&list, &p, pty, v)),
            (d, _) => d,
        };
        let kind = match delay {
            Some(d) => WriteKind::NonBlocking { delay: Some(d) },
            None => WriteKind::Blocking,
        };
        self.set_loc(out.source_range());
        self.b.write(p, v, kind);
    }

    fn four(&mut self, v: ValueId) -> ValueId {
        match self.bi(v) {
            Some(i) if !i.four_state => self.b.cast(v, false, true),
            _ => v,
        }
    }

    /// `on ? data : (off ? z : x)`. A tri-state gate (Table 28-5) drives x for a `z` data input
    /// when it conducts; a MOS switch (Table 28-6) passes `z` and, with an unknown control, drives
    /// `z` for a `z` input (`mos`) and the L/H/x value otherwise.
    fn pswitch(&mut self, data: ValueId, on: ValueId, off: ValueId, mos: bool) -> ValueId {
        let z = self.pconst('z', true);
        let x = self.pconst('x', true);
        let d = self.four(data);
        let unknown = if mos {
            let dz = self.ceq(d, 'z');
            self.b.mux(dz, z, x)
        } else {
            x
        };
        let inner = self.b.mux(off, z, unknown);
        let passed = if mos {
            d
        } else {
            let zero = self.pconst('0', true);
            self.b.bin(BinOp::Or, d, zero)
        };
        self.b.mux(on, passed, inner)
    }

    fn ceq(&mut self, v: ValueId, c: char) -> ValueId {
        let k = self.pconst(c, true);
        self.b.bin(BinOp::CaseEq, v, k)
    }

    /// Lower a gate instance into the (continuous) body being built.
    pub(crate) fn lower_gate(&mut self, inst: Sym<'d>, gate: &'static str) {
        let conns: Vec<Expression<'d>> = inst.primitive_instance_port_connections().collect();
        let span = conns
            .first()
            .map_or_else(sv_lang::SourceSpan::default, |c| c.source_range());
        let ds = inst.primitive_instance_drive_strength();
        let delay = self.pgate_delay(inst, span);
        let mut cur = if pair_is_default(&ds) {
            DriveStrength {
                zero: Strength::Strong,
                one: Strength::Strong,
            }
        } else {
            drive_of(&ds)
        };
        self.gate_highz =
            Some(cur).filter(|d| d.zero == Strength::HighZ || d.one == Strength::HighZ);
        match gate {
            "pullup" | "pulldown" => {
                let Some(&out) = conns.first() else { return };
                let s = if pair_is_default(&ds) {
                    Strength::Pull
                } else if gate == "pullup" {
                    strength(ds.strength1)
                } else {
                    strength(ds.strength0)
                };
                cur = DriveStrength { zero: s, one: s };
                let mut v = self.pconst(if gate == "pullup" { '1' } else { '0' }, false);
                // Verilator pulls every bit of a vector net (t_tri_select: `pullup p1(PAD)` on a
                // 2-bit net), not just the least significant one.
                if gate == "pullup"
                    && let Some(w) = out
                        .expr_type()
                        .map(|t| t.bit_width() as u32)
                        .filter(|&w| w > 1)
                {
                    v = self.b.replicate(v, w);
                }
                self.pout(out, v, None);
            }
            "and" | "nand" | "or" | "nor" | "xor" | "xnor" => {
                let Some((&out, ins)) = conns.split_first() else {
                    return;
                };
                let mut it = ins
                    .iter()
                    .map(|&c| self.pin(c))
                    .collect::<Vec<_>>()
                    .into_iter();
                let Some(mut acc) = it.next() else { return };
                let op = match gate {
                    "and" | "nand" => BinOp::And,
                    "or" | "nor" => BinOp::Or,
                    _ => BinOp::Xor,
                };
                for v in it {
                    acc = self.b.bin(op, acc, v);
                }
                if matches!(gate, "nand" | "nor" | "xnor") {
                    acc = self.b.un(UnOp::Not, acc);
                }
                self.pout(out, acc, delay);
            }
            "buf" | "not" => {
                let Some((&inp, outs)) = conns.split_last() else {
                    return;
                };
                let mut v = self.pin(inp);
                if gate == "not" {
                    v = self.b.un(UnOp::Not, v);
                } else if self.bi(v).is_some_and(|i| i.four_state) {
                    // LRM 28.5: a `z` input is an unknown value, so `buf` drives x (`not` does).
                    let zero = self.pconst('0', true);
                    v = self.b.bin(BinOp::Or, v, zero);
                }
                for &o in outs {
                    self.pout(o, v, delay);
                }
            }
            "bufif0" | "bufif1" | "notif0" | "notif1" => {
                let [out, inp, ctl] = conns[..] else { return };
                let mut d = self.pin(inp);
                if gate.starts_with("notif") {
                    d = self.b.un(UnOp::Not, d);
                }
                let c = self.pin(ctl);
                let (a, b) = if gate.ends_with('1') {
                    ('1', '0')
                } else {
                    ('0', '1')
                };
                let (on, off) = (self.ceq(c, a), self.ceq(c, b));
                let v = self.pswitch(d, on, off, false);
                self.pout(out, v, delay);
            }
            "nmos" | "pmos" | "rnmos" | "rpmos" => {
                let [out, inp, ctl] = conns[..] else { return };
                let d = self.pin(inp);
                let c = self.pin(ctl);
                let (a, b) = if gate.ends_with("nmos") {
                    ('1', '0')
                } else {
                    ('0', '1')
                };
                let (on, off) = (self.ceq(c, a), self.ceq(c, b));
                let v = self.pswitch(d, on, off, true);
                if gate.starts_with('r') {
                    cur = DriveStrength {
                        zero: reduce(cur.zero),
                        one: reduce(cur.one),
                    };
                }
                self.pout(out, v, delay);
            }
            "cmos" | "rcmos" => {
                let [out, inp, nc, pc] = conns[..] else {
                    return;
                };
                let d = self.pin(inp);
                let (n, p) = (self.pin(nc), self.pin(pc));
                let (n1, p0) = (self.ceq(n, '1'), self.ceq(p, '0'));
                let on = self.b.bin(BinOp::Or, n1, p0);
                let (n0, p1) = (self.ceq(n, '0'), self.ceq(p, '1'));
                let off = self.b.bin(BinOp::And, n0, p1);
                let v = self.pswitch(d, on, off, true);
                if gate == "rcmos" {
                    cur = DriveStrength {
                        zero: reduce(cur.zero),
                        one: reduce(cur.one),
                    };
                }
                self.pout(out, v, delay);
            }
            _ => {
                self.cx.unsup(
                    span,
                    &format!(
                        "bidirectional pass gate '{gate}' (supported: tran, and tranif0/tranif1 with a constant control, between whole nets of one module; not the resistive rtran* nor a run-time control)"
                    ),
                );
                return;
            }
        }
        if cur
            != (DriveStrength {
                zero: Strength::Strong,
                one: Strength::Strong,
            })
        {
            self.cx.drive = Some(cur);
        }
    }

    /// Cells that match when input value `v` has previous value `pv`.
    fn level_match(&mut self, v: ValueId, c: char) -> ValueId {
        match c {
            '?' => self.b.uint(1, 1),
            'b' => {
                let (a, b) = (self.ceq(v, '0'), self.ceq(v, '1'));
                self.b.bin(BinOp::Or, a, b)
            }
            c => self.ceq(v, c),
        }
    }

    fn edge_match(&mut self, prev: ValueId, cur: ValueId, a: char, b: char) -> ValueId {
        let (pa, cb) = (self.level_match(prev, a), self.level_match(cur, b));
        let m = self.b.bin(BinOp::And, pa, cb);
        let ne = self.b.bin(BinOp::CaseNe, prev, cur);
        self.b.bin(BinOp::And, m, ne)
    }

    fn cell_match(&mut self, cell: Cell, prev: Option<ValueId>, cur: ValueId) -> ValueId {
        match cell {
            Cell::Level(c) => self.level_match(cur, c),
            Cell::Edge(a, b) => match prev {
                Some(p) => self.edge_match(p, cur, a, b),
                None => self.b.uint(1, 0),
            },
            Cell::Short(s) => {
                let Some(p) = prev else {
                    return self.b.uint(1, 0);
                };
                let pairs: &[(char, char)] = match s {
                    'r' => &[('0', '1')],
                    'f' => &[('1', '0')],
                    'p' => &[('0', '1'), ('0', 'x'), ('x', '1')],
                    'n' => &[('1', '0'), ('1', 'x'), ('x', '0')],
                    _ => &[('?', '?')],
                };
                let mut acc = None;
                for &(a, b) in pairs {
                    let m = self.edge_match(p, cur, a, b);
                    acc = Some(match acc {
                        None => m,
                        Some(x) => self.b.bin(BinOp::Or, x, m),
                    });
                }
                acc.unwrap_or_else(|| self.b.uint(1, 0))
            }
        }
    }

    /// Does a row of the UDP table match? `prevs` are the previous input values (sequential).
    fn row_match(
        &mut self,
        inputs: &str,
        state: &str,
        curs: &[ValueId],
        prevs: Option<&[ValueId]>,
        q: Option<ValueId>,
    ) -> ValueId {
        let cells = parse_cells(inputs);
        let mut acc = self.b.uint(1, 1);
        for (i, cell) in cells.into_iter().enumerate() {
            let Some(&cur) = curs.get(i) else { break };
            let m = self.cell_match(cell, prevs.map(|p| p[i]), cur);
            acc = self.b.bin(BinOp::And, acc, m);
        }
        if let (Some(q), Some(c)) = (q, state.chars().next()) {
            let m = self.level_match(q, c.to_ascii_lowercase());
            acc = self.b.bin(BinOp::And, acc, m);
        }
        acc
    }

    /// A combinational UDP instance.
    pub(crate) fn lower_udp_comb(&mut self, inst: Sym<'d>, prim: Sym<'d>) {
        let conns: Vec<Expression<'d>> = inst.primitive_instance_port_connections().collect();
        let Some((&out, ins)) = conns.split_first() else {
            return;
        };
        let span = out.source_range();
        let delay = self.pgate_delay(inst, span);
        let curs: Vec<ValueId> = ins.iter().map(|&c| self.pin(c)).collect();
        let keep4 = self.cx.expr4_item();
        let mut res = self.pconst('x', keep4);
        for (inputs, output, state) in prim.primitive_table() {
            let Some(oc) = output.chars().next() else {
                continue;
            };
            if oc == '-' {
                continue;
            }
            let m = self.row_match(inputs, state, &curs, None, None);
            let v = self.pconst(oc.to_ascii_lowercase(), keep4);
            res = self.b.mux(m, v, res);
        }
        self.pout(out, res, delay);
        self.set_drive(inst);
    }

    fn set_drive(&mut self, inst: Sym<'d>) {
        let ds = inst.primitive_instance_drive_strength();
        if !pair_is_default(&ds) {
            self.cx.drive = Some(drive_of(&ds));
        }
    }

    /// The state-update process of a sequential UDP. `q` is the state variable and
    /// `prev0 + i` the previous value of input `i`.
    pub(crate) fn lower_udp_state(&mut self, inst: Sym<'d>, prim: Sym<'d>, q: VarId, prev0: VarId) {
        let conns: Vec<Expression<'d>> = inst.primitive_instance_port_connections().collect();
        let curs: Vec<ValueId> = conns.iter().skip(1).map(|&c| self.pin(c)).collect();
        let qty = self.cx.info().var_ty[q.index()];
        let mut prevs = Vec::new();
        for i in 0..curs.len() {
            let v = carc_ir::id::<VarId>(prev0.index() + i);
            let ty = self.cx.info().var_ty[v.index()];
            prevs.push(self.b.read(Place::Var(v), ty));
        }
        let qv = self.b.read(Place::Var(q), qty);
        let mut res = qv;
        let mut has_edge = false;
        for (inputs, output, state) in prim.primitive_table() {
            let Some(oc) = output.chars().next() else {
                continue;
            };
            has_edge |= parse_cells(inputs)
                .iter()
                .any(|c| !matches!(c, Cell::Level(_)));
            if oc == '-' {
                continue;
            }
            let m = self.row_match(inputs, state, &curs, Some(&prevs), Some(qv));
            let keep4 = self.cx.mode.four_state;
            let v = self.pconst(oc.to_ascii_lowercase(), keep4);
            let v = self.fit(v, qty);
            res = self.b.mux(m, v, res);
        }
        let kind = if has_edge {
            WriteKind::NonBlocking { delay: None }
        } else {
            WriteKind::Blocking
        };
        self.b.write(Place::Var(q), res, kind);
        for (i, &c) in curs.iter().enumerate() {
            let v = carc_ir::id::<VarId>(prev0.index() + i);
            let ty = self.cx.info().var_ty[v.index()];
            let c = self.fit(c, ty);
            self.b.write(Place::Var(v), c, WriteKind::Blocking);
        }
    }

    /// Drive the output of a sequential UDP from its state variable.
    pub(crate) fn lower_udp_out(&mut self, inst: Sym<'d>, q: VarId) {
        let Some(out) = inst.primitive_instance_port_connections().next() else {
            return;
        };
        let delay = self.pgate_delay(inst, out.source_range());
        let qty = self.cx.info().var_ty[q.index()];
        let v = self.b.read(Place::Var(q), qty);
        self.pout(out, v, delay);
        self.set_drive(inst);
    }
}
