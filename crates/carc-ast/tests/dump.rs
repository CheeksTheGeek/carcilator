// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Tree dump format. `cellsort.tree` is the netlist portion (everything before
//! `TYPETABLE`) of a real `verilator --dump-tree-addrids` run on the module pair
//! `t`/`sub`; the test rebuilds that tree by hand and compares line by line.
//! The `TYPETABLE` block and the header counters are not compared.
//!
//! Provenance: `cellsort.sv` is the input. `cellsort.tree` is lines 2.. of
//! `obj/Vt_002_cellsort.tree` up to (excluding) `3: TYPETABLE`, produced by
//! `verilator --cc --dump-tree 3 --dump-tree-addrids --debug-check cellsort.sv`
//! (built from /root/verilator-og-reference at 1838b6ed0, "Verilator 5.053 devel").

use carc_ast::*;
use carc_util::{FileLineId, FileLineTable};

struct B {
    ast: Ast,
    fls: FileLineTable,
}

impl B {
    /// `"4ai"` = line 4, column letters `ai` (file `t.sv`, which is file number 4).
    fn fl(&mut self, code: &str) -> FileLineId {
        let split = code.find(|c: char| c.is_ascii_alphabetic()).unwrap();
        let line: u32 = code[..split].parse().unwrap();
        let l = &code.as_bytes()[split..];
        let col = (l[0] - b'a') as u32 * 26 + (l[1] - b'a') as u32;
        self.fls.intern("t.sv", line, col, line, col)
    }
    fn mk(&mut self, kind: NodeKind, code: &str) -> NodeId {
        let fl = self.fl(code);
        self.ast.new_node(kind, fl)
    }
    /// A node with children in the given op slots.
    fn with(&mut self, kind: NodeKind, code: &str, kids: &[(usize, NodeId)]) -> NodeId {
        let n = self.mk(kind, code);
        for &(slot, k) in kids {
            self.ast.add_op(n, slot, k);
        }
        n
    }
    fn dt(
        &mut self,
        width: i32,
        width_min: i32,
        signed: bool,
        generic: bool,
        kwd: VBasicDTypeKwd,
    ) -> NodeId {
        let n = self.ast.new_node(NodeKind::BasicDType, FileLineId::NONE);
        let d = self.ast.basic_d_type_data_mut(n);
        d.width = width;
        d.width_min = width_min;
        d.numeric = VSigning::from_bool(signed);
        d.generic = generic;
        d.keyword = kwd;
        n
    }
    fn cst(&mut self, code: &str, dt: NodeId, num: V3Number) -> NodeId {
        let n = self.mk(NodeKind::Const, code);
        self.ast.const_data_mut(n).num = num;
        self.ast.set_dtype(n, Some(dt));
        n
    }
    fn pref(&mut self, code: &str, name: &str) -> NodeId {
        let n = self.mk(NodeKind::ParseRef, code);
        self.ast.parse_ref_data_mut(n).name = name.into();
        n
    }
    /// `PORT` + `VAR` pair (or a lone `VAR`) with a `logic` data type, optionally `[hi:0]`.
    #[allow(clippy::too_many_arguments)]
    fn decl(
        &mut self,
        m: NodeId,
        name: &str,
        dir: Option<VDirection>,
        code: &str,
        bt: &str,
        range: Option<(&str, &str, NodeId, &str, u64)>,
        rhs_dt: NodeId,
    ) {
        if dir.is_some() {
            let p = self.mk(NodeKind::Port, code);
            self.ast.port_data_mut(p).name = name.into();
            self.ast.add_op(m, 1, p);
        }
        let v = self.mk(NodeKind::Var, code);
        {
            let d = self.ast.var_data_mut(v);
            d.name = name.into();
            if let Some(dir) = dir {
                d.direction = dir;
                d.decl_direction = dir;
                d.var_type = VVarType::PORT;
            } else {
                d.var_type = VVarType::VAR;
            }
        }
        let b = self.mk(NodeKind::BasicDType, bt);
        {
            let d = self.ast.basic_d_type_data_mut(b);
            d.width = 1;
            d.width_min = 1;
            d.keyword = VBasicDTypeKwd::LOGIC;
        }
        self.ast.set_dtype(b, Some(b));
        if let Some((rc, lc, ldt, rcc, hi)) = range {
            let l = self.cst(lc, ldt, num_unsized_signed(32, hi));
            let r = self.cst(rcc, rhs_dt, num_unsized_signed(32, 0));
            let rg = self.with(NodeKind::Range, rc, &[(1, l), (2, r)]);
            self.ast.add_op(b, 1, rg);
        }
        self.ast.add_op(v, 1, b);
        self.ast.add_op(m, 1, v);
    }
    fn module(&mut self, kind: NodeKind, code: &str, name: &str, lib: bool) -> NodeId {
        let m = if code == "0aa" {
            self.ast.new_node(kind, FileLineId::NONE)
        } else {
            self.mk(kind, code)
        };
        macro_rules! set {
            ($d:expr) => {{
                let d = $d;
                d.name = name.into();
                d.libname = "work".into();
                d.in_library = lib;
                d.timeunit = VTimescale::TS_1PS;
            }};
        }
        match kind {
            NodeKind::Module => set!(self.ast.module_data_mut(m)),
            NodeKind::Package => set!(self.ast.package_data_mut(m)),
            _ => unreachable!(),
        }
        m
    }
    fn levels(&mut self, m: NodeId, level: i32, depth: i32) {
        match self.ast.kind(m) {
            NodeKind::Module => {
                let d = self.ast.module_data_mut(m);
                d.level = level;
                d.depth = depth;
            }
            _ => {
                let d = self.ast.package_data_mut(m);
                d.level = level;
                d.depth = depth;
            }
        }
    }
}

fn build() -> (B, NodeId) {
    let mut b = B {
        ast: Ast::new(),
        fls: FileLineTable::new(),
    };
    // File numbers: COMMAND_LINE = 0; make t.sv number 4.
    for n in ["a.sv", "b.sv", "c.sv"] {
        b.fls.intern(n, 1, 1, 1, 1);
    }
    // Typetable-owned data types (detached; the dump never prints their own lines).
    let m = b.dt(32, 3, true, true, VBasicDTypeKwd::BIT); // (G/swu32/3)
    let o = b.dt(32, 1, true, true, VBasicDTypeKwd::BIT); // (G/swu32/1)
    let jb = b.dt(32, 2, true, true, VBasicDTypeKwd::BIT); // (G/swu32/2)
    let bc = b.dt(8, 0, false, true, VBasicDTypeKwd::BIT); // (G/w8)
    let wc = b.dt(2, 0, false, true, VBasicDTypeKwd::BIT); // (G/w2)
    let ld = b.dt(4, 0, false, true, VBasicDTypeKwd::BIT); // (G/w4)
    let id = b.dt(0, 0, false, true, VBasicDTypeKwd::LOGIC); // (G/w0)
    let od = b.dt(32, 0, false, true, VBasicDTypeKwd::BIT); // (G/w32)

    let netlist = b.ast.new_node(NodeKind::Netlist, FileLineId::NONE);
    {
        let d = b.ast.netlist_data_mut(netlist);
        d.timeunit = VTimescale::TS_1PS;
        d.timeprecision = VTimescale::TS_1PS;
    }

    // ---- module t
    let t = b.module(NodeKind::Module, "4ai", "t", false);
    b.levels(t, 1, 2);
    let sub = b.module(NodeKind::Module, "1ai", "sub", false);
    b.levels(sub, 2, 3);
    b.decl(t, "clk", Some(VDirection::INPUT), "4aw", "4aq", None, o);
    b.decl(
        t,
        "d",
        Some(VDirection::INPUT),
        "4bt",
        "4bh",
        Some(("4bn", "4bo", m, "4bq", 7)),
        o,
    );
    b.decl(
        t,
        "q",
        Some(VDirection::OUTPUT),
        "4cp",
        "4cd",
        Some(("4cj", "4ck", m, "4cm", 7)),
        o,
    );
    b.decl(
        t,
        "r",
        None,
        "5ap",
        "5ad",
        Some(("5aj", "5ak", m, "5am", 7)),
        o,
    );
    b.decl(
        t,
        "s",
        None,
        "5as",
        "5ad",
        Some(("5aj", "5ak", m, "5am", 7)),
        o,
    );
    b.decl(
        t,
        "w",
        None,
        "6ap",
        "6ad",
        Some(("6aj", "6ak", jb, "6am", 3)),
        o,
    );

    // cell u
    let cell = b.mk(NodeKind::Cell, "7ah");
    {
        let d = b.ast.cell_data_mut(cell);
        d.name = "u".into();
        d.array_idx = -1;
        d.modp = Some(sub);
    }
    for (pc, pn, rc, rn, name, refname) in [
        ("7ak", 0, "7am", 0, "a", "d"),
        ("7ar", 0, "7at", 0, "y", "w"),
    ] {
        let _ = (pn, rn);
        let r = b.pref(rc, refname);
        let pin = b.with(NodeKind::Pin, pc, &[(1, r)]);
        let d = b.ast.pin_data_mut(pin);
        d.name = name.into();
        d.sv_dot_name = true;
        b.ast.add_op(cell, 1, pin);
    }
    b.ast.add_op(t, 1, cell);

    // always_ff
    let clk = b.pref("8ax", "clk");
    let si = b.with(NodeKind::SenItem, "8ap", &[(1, clk)]);
    b.ast.sen_item_data_mut(si).edge_type = VEdgeType::POSEDGE;
    let st = b.with(NodeKind::SenTree, "8an", &[(1, si)]);
    // body
    let d1 = b.pref("9ak", "d");
    let c1 = b.cst("9ao", bc, num_sized(8, 1));
    let add = b.with(NodeKind::Add, "9am", &[(1, d1), (2, c1)]);
    let r1 = b.pref("9af", "r");
    let a1 = b.with(NodeKind::AssignDly, "9ah", &[(1, add), (2, r1)]);
    let dd = b.pref("10aj", "d");
    let z = b.cst("10al", o, num_unsized_signed(32, 0));
    let sb = b.with(NodeKind::SelBit, "10ak", &[(1, dd), (2, z)]);
    let rr = b.pref("10au", "r");
    let ss = b.pref("10ap", "s");
    let a2 = b.with(NodeKind::AssignDly, "10ar", &[(1, rr), (2, ss)]);
    let c0 = b.cst("10bh", bc, num_sized(8, 0));
    let s2 = b.pref("10bc", "s");
    let a3 = b.with(NodeKind::AssignDly, "10be", &[(1, c0), (2, s2)]);
    let iff = b.with(NodeKind::If, "10af", &[(1, sb), (2, a2), (3, a3)]);
    let begin = b.with(NodeKind::Begin, "8bc", &[(2, a1)]);
    b.ast.add_op(begin, 2, iff);
    b.ast.begin_data_mut(begin).unnamed = true;
    let ec = b.with(NodeKind::EventControl, "8an", &[(1, st), (2, begin)]);
    let al = b.with(NodeKind::Always, "8ad", &[(2, ec)]);
    b.ast.always_data_mut(al).keyword = VAlwaysKwd::ALWAYS_FF;
    b.ast.add_op(t, 1, al);

    // always_comb / case
    let dsel = b.pref("13al", "d");
    let c1b = b.cst("13an", o, num_unsized_signed(32, 1));
    let c0b = b.cst("13ap", o, num_unsized_signed(32, 0));
    let sx = b.with(
        NodeKind::SelExtract,
        "13am",
        &[(1, dsel), (2, c1b), (3, c0b)],
    );
    let k0 = b.cst("14ah", wc, num_sized(2, 0));
    let r_ = b.pref("14ar", "r");
    let q0 = b.pref("14an", "q");
    let as0 = b.with(NodeKind::Assign, "14ap", &[(1, r_), (2, q0)]);
    let ci0 = b.with(NodeKind::CaseItem, "14al", &[(1, k0), (2, as0)]);
    let k1 = b.cst("15ah", wc, num_sized(2, 1));
    let s_ = b.pref("15ar", "s");
    let q1 = b.pref("15an", "q");
    let as1 = b.with(NodeKind::Assign, "15ap", &[(1, s_), (2, q1)]);
    let ci1 = b.with(NodeKind::CaseItem, "15al", &[(1, k1), (2, as1)]);
    let z4 = b.cst("16av", ld, num_sized(4, 0));
    let w_ = b.pref("16bb", "w");
    let cc = b.with(NodeKind::Concat, "16az", &[(1, z4), (2, w_)]);
    let n32 = b.cst("16au", od, num_sized(32, 1));
    let rep = b.with(NodeKind::Replicate, "16au", &[(1, cc), (2, n32)]);
    b.ast.set_dtype(rep, Some(id));
    let q2 = b.pref("16aq", "q");
    let as2 = b.with(NodeKind::Assign, "16as", &[(1, rep), (2, q2)]);
    let ci2 = b.with(NodeKind::CaseItem, "16ah", &[(2, as2)]);
    let case = b.with(NodeKind::Case, "13af", &[(1, sx), (2, ci0)]);
    b.ast.add_op(case, 2, ci1);
    b.ast.add_op(case, 2, ci2);
    let begin2 = b.with(NodeKind::Begin, "12ap", &[(2, case)]);
    b.ast.begin_data_mut(begin2).unnamed = true;
    let al2 = b.with(NodeKind::Always, "12ad", &[(2, begin2)]);
    b.ast.always_data_mut(al2).keyword = VAlwaysKwd::ALWAYS_COMB;
    b.ast.add_op(t, 1, al2);

    // packages
    let unit = b.module(NodeKind::Package, "0aa", "__024unit", true);
    let cpool = b.module(NodeKind::Package, "0aa", "__Vconstpool", true);
    for p in [unit, cpool] {
        b.levels(p, 2, 3);
    }

    // module sub
    b.decl(
        sub,
        "a",
        Some(VDirection::INPUT),
        "1be",
        "1as",
        Some(("1ay", "1az", m, "1bb", 7)),
        o,
    );
    b.decl(
        sub,
        "y",
        Some(VDirection::OUTPUT),
        "1ca",
        "1bo",
        Some(("1bu", "1bv", jb, "1bx", 3)),
        o,
    );
    let ar = b.pref("2ao", "a");
    let j2 = b.cst("2aq", jb, num_unsized_signed(32, 3));
    let j3 = b.cst("2as", o, num_unsized_signed(32, 0));
    let sx2 = b.with(NodeKind::SelExtract, "2ap", &[(1, ar), (2, j2), (3, j3)]);
    let yr = b.pref("2ak", "y");
    let aw = b.with(NodeKind::AssignW, "2am", &[(1, sx2), (2, yr)]);
    let al3 = b.with(NodeKind::Always, "2am", &[(2, aw)]);
    b.ast.always_data_mut(al3).keyword = VAlwaysKwd::CONT_ASSIGN;
    b.ast.add_op(sub, 1, al3);

    for m in [t, unit, cpool, sub] {
        b.ast.add_op(netlist, 1, m);
    }
    (b, netlist)
}

#[test]
fn dump_matches_verilator_layout() {
    let (b, root) = build();
    let text = b.ast.dump_tree_file(root, &b.fls);
    let mut lines = text.lines();
    let header = lines.next().unwrap();
    assert!(
        header.starts_with("Verilator Tree Dump (format 0x3900) from <e"),
        "{header}"
    );
    let got: Vec<&str> = lines.collect();
    let want: Vec<&str> = include_str!("cellsort.tree").lines().collect();
    for (i, (g, w)) in got.iter().zip(&want).enumerate() {
        assert_eq!(g, w, "line {} differs", i + 1);
    }
    assert_eq!(got.len(), want.len(), "line count");
}

#[test]
fn ptr_ids_follow_verilator_scheme() {
    let mut ids = PtrIds::new();
    let mut a = Ast::new();
    let ns: Vec<NodeId> = (0..30)
        .map(|_| a.new_node(NodeKind::Const, FileLineId::NONE))
        .collect();
    assert_eq!(ids.id(Some(ns[0])), "(B)");
    assert_eq!(ids.id(None), "0");
    assert_eq!(ids.id(Some(ns[1])), "(D)", "null consumed one id");
    assert_eq!(ids.id(Some(ns[0])), "(B)");
    for n in &ns[2..24] {
        ids.id(Some(*n));
    }
    // 26th map entry (including null): id 26 -> 'A' then 'B'
    assert_eq!(ids.id(Some(ns[24])), "(AB)");
}

/// `<width>'h<value>`, as Verilator prints a sized constant.
fn num_sized(width: u32, value: u64) -> V3Number {
    V3Number::from_verilog(&format!("{width}'h{value:x}")).expect("valid literal")
}

/// An unsized decimal literal: 32-bit, signed, unsized (`?32?sh..`).
fn num_unsized_signed(width: u32, value: u64) -> V3Number {
    assert_eq!(width, 32, "unsized literals are 32 bits");
    V3Number::from_verilog(&value.to_string()).expect("valid literal")
}
