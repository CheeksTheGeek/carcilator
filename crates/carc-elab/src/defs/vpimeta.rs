// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Static VPI objects (`--vpi`, IEEE 1800-2023 clause 37) the IR does not keep: typespecs and
//! typedefs (37.25), and the scope items of 37.12. They go to [`carc_ir::Design::vpi`]; nothing
//! here runs without `--vpi`, so designs that never call VPI elaborate exactly as before.
use super::vpiexpr::{ExprBuilder, Frag, VPI_RHS_REL};
use super::{P1, SSym, YK};
use carc_ir::{VpiItem, VpiObj};
use sv_lang::Type as SType;

// sv_vpi_user.h object types, properties and constants (Annex M).
pub(super) const VPI_TYPEDEF: i32 = 725;
pub(super) const VPI_NAMED_BEGIN: i32 = 33;
pub(super) const VPI_NAMED_FORK: i32 = 35;
pub(super) const VPI_NAMED_EVENT: i32 = 34;
pub(super) const VPI_NAMED_EVENT_ARRAY: i32 = 129;
pub(super) const VPI_CLOCKING_BLOCK: i32 = 650;
pub(super) const VPI_TASK: i32 = 59;
pub(super) const VPI_FUNCTION: i32 = 20;
pub(super) const VPI_IODECL: i32 = 28;
pub(super) const VPI_DIRECTION: i32 = 20;
pub(super) const VPI_MODPORT: i32 = 606;
pub(super) const VPI_PROPERTY_DECL: i32 = 655;
pub(super) const VPI_SEQUENCE_DECL: i32 = 661;
pub(super) const VPI_LET_DECL: i32 = 903;
pub(super) const VPI_NETTYPE_DECL: i32 = 523;
pub(super) const VPI_CLASS_DEFN: i32 = 652;
pub(super) const VPI_CONT_ASSIGN: i32 = 8;
pub(super) const VPI_PARAM_ASSIGN: i32 = 40;
pub(super) const VPI_GATE: i32 = 21;
pub(super) const VPI_ARRAY_VAR: i32 = 116;
pub(super) const VPI_FILE: i32 = 5;
pub(super) const VPI_LINE_NO: i32 = 6;
pub(super) const VPI_START_LINE: i32 = 661;
pub(super) const VPI_COLUMN: i32 = 662;
const VPI_END_LINE: i32 = 663;
const VPI_END_COLUMN: i32 = 664;
pub(super) const VPI_PRIM_TERM: i32 = 46;
pub(super) const VPI_TERM_INDEX: i32 = 30;
pub(super) const VPI_UDP: i32 = 65;
pub(super) const VPI_PRIM_TYPE: i32 = 33;
pub(super) const VPI_DEF_NAME: i32 = 9;
pub(super) const VPI_CLASS_VAR: i32 = 615;
pub(super) const VPI_VIRTUAL_INTERFACE_VAR: i32 = 728;
pub(super) const VPI_PROGRAM: i32 = 602;
pub(super) const VPI_ASSERT: i32 = 686;
pub(super) const VPI_ASSUME: i32 = 687;
pub(super) const VPI_COVER: i32 = 688;
pub(super) const VPI_RESTRICT: i32 = 901;
pub(super) const VPI_IMMEDIATE_ASSERT: i32 = 665;
pub(super) const VPI_IMMEDIATE_ASSUME: i32 = 694;
pub(super) const VPI_IMMEDIATE_COVER: i32 = 695;
pub(super) const VPI_IS_COVER_SEQUENCE: i32 = 659;
pub(super) const VPI_ASSERTION: i32 = 744;
const VPI_INTERCONNECT_NET: i32 = 533;
/// Item class of the generic interconnect nets (their variables carry the data).
const K_ICN: i32 = 0x7003;
const VPI_EXPR_REL: i32 = 102;
const VPI_IS_DEFERRED: i32 = 657;
const VPI_IS_FINAL: i32 = 670;
pub(super) const VPI_INTERFACE_TF_DECL: i32 = 607;
pub(super) const VPI_ACCESS_TYPE: i32 = 604;
pub(super) const VPI_FORK_JOIN_ACC: i32 = 1;
pub(super) const VPI_PRIMITIVE: i32 = 103;
pub(super) const VPI_LONGINT_TS: i32 = 625;
pub(super) const VPI_SHORTREAL_TS: i32 = 626;
pub(super) const VPI_BYTE_TS: i32 = 627;
pub(super) const VPI_SHORTINT_TS: i32 = 628;
pub(super) const VPI_INT_TS: i32 = 629;
pub(super) const VPI_CLASS_TS: i32 = 630;
pub(super) const VPI_STRING_TS: i32 = 631;
pub(super) const VPI_CHANDLE_TS: i32 = 632;
pub(super) const VPI_ENUM_TS: i32 = 633;
pub(super) const VPI_ENUM_CONST: i32 = 634;
pub(super) const VPI_INTEGER_TS: i32 = 635;
pub(super) const VPI_TIME_TS: i32 = 636;
pub(super) const VPI_REAL_TS: i32 = 637;
pub(super) const VPI_STRUCT_TS: i32 = 638;
pub(super) const VPI_UNION_TS: i32 = 639;
pub(super) const VPI_BIT_TS: i32 = 640;
pub(super) const VPI_LOGIC_TS: i32 = 641;
pub(super) const VPI_ARRAY_TS: i32 = 642;
pub(super) const VPI_VOID_TS: i32 = 643;
pub(super) const VPI_TS_MEMBER: i32 = 644;
pub(super) const VPI_PACKED_ARRAY_TS: i32 = 692;
pub(super) const VPI_EVENT_TS: i32 = 698;
pub(super) const VPI_INTERFACE_TS: i32 = 906;
pub(super) const VPI_TYPESPEC: i32 = 605;
pub(super) const VPI_TYPEDEF_ALIAS: i32 = 701;
pub(super) const VPI_INDEX_TS: i32 = 702;
pub(super) const VPI_BASE_TS: i32 = 703;
pub(super) const VPI_ELEM_TS: i32 = 704;
pub(super) const VPI_ARRAY_TYPE: i32 = 606;
pub(super) const VPI_PACKED: i32 = 630;
pub(super) const VPI_TAGGED: i32 = 632;
pub(super) const VPI_SOFT: i32 = 639;
pub(super) const VPI_VECTOR: i32 = 18;
pub(super) const VPI_ATTRIBUTE: i32 = 105;
pub(super) const VPI_DEF_ATTRIBUTE: i32 = 55;
/// Private integer property of an attribute object: its value is a string.
pub(super) const K_IS_STR: i32 = 0x1_0002;
pub(super) const VPI_SCALAR: i32 = 17;
pub(super) const VPI_PORT: i32 = 44;
pub(super) const VPI_PORT_INDEX: i32 = 29;
pub(super) const VPI_PORT_TYPE: i32 = 611;
pub(super) const VPI_INTERFACE_PORT: i32 = 1;
pub(super) const VPI_MODPORT_PORT: i32 = 2;
pub(super) const VPI_REF_OBJ: i32 = 608;
pub(super) const VPI_GENERIC: i32 = 653;
pub(super) const VPI_LOW_CONN: i32 = 80;
pub(super) const VPI_SIGNED: i32 = 65;
pub(super) const VPI_SIZE: i32 = 4;
/// Private string property: the decimal value of an enum constant.
pub(super) const K_VALUE: i32 = 0x1_0000;
/// Item class of variables that only exist as objects (`vpi_handle_by_name`, no iteration).
pub(super) const K_EXT_VAR: i32 = 0x7001;
/// Private string property of a continuous assignment: the variable it assigns (a whole variable).
pub(super) const K_LHS: i32 = 0x1_0001;
/// The empty range of a dynamic dimension.
pub(super) const EMPTY: (i32, i32) = (i32::MIN, i32::MIN);

/// The unsigned value of a printed SystemVerilog integer literal (`2'b10`, `32'sd5`, `7`).
fn sv_literal(t: &str) -> Option<u128> {
    let t = t.trim().replace('_', "");
    let Some((_, rest)) = t.split_once('\'') else {
        return t.parse().ok();
    };
    let rest = rest.trim_start_matches(['s', 'S']);
    let (base, digits) = rest.split_at(1);
    let radix = match base {
        "b" | "B" => 2,
        "o" | "O" => 8,
        "d" | "D" => 10,
        "h" | "H" => 16,
        _ => return None,
    };
    u128::from_str_radix(digits, radix).ok()
}

impl<'d> P1<'d> {
    fn vpi_push(&mut self, o: VpiObj) -> u32 {
        self.out.vpi.objs.push(o);
        (self.out.vpi.objs.len() - 1) as u32
    }

    /// The typespec object of `t` (clause 37.25), building it (and what it refers to) on first use.
    pub(super) fn vpi_ts(&mut self, t: SType<'d>) -> u32 {
        // Only named types are shared: the id of an anonymous type is not unique.
        let key = t.is_alias().then(|| format!("{:?}", t.as_symbol().id()));
        if let Some(k) = &key
            && let Some(&o) = self.vpi_memo.get(k)
        {
            return o;
        }
        let c = t.canonical();
        // A class typespec is named by its class (37.32); other built-in types have no name.
        let name = if t.is_alias() || c.is_class() {
            Some(
                if t.is_alias() {
                    t.as_symbol()
                } else {
                    c.as_symbol()
                }
                .name()
                .to_string(),
            )
        } else {
            None
        };
        let mut o = VpiObj {
            name,
            ..VpiObj::default()
        };
        // `typedef X name`: an alias of another typedef or of a predefined type has a
        // `vpiTypedefAlias` (detail 1 and 6); a typedef that names a struct, enum, union or
        // array body does not.
        let alias_target = if t.is_alias() {
            t.as_symbol().declared_type().filter(|a| {
                a.is_alias()
                    || !(a.is_enum()
                        || a.is_struct()
                        || a.is_union()
                        || a.is_packed_array()
                        || a.is_unpacked_array())
            })
        } else {
            None
        };
        // Reserve the slot first so the object's own index is stable while its parts are built.
        let idx = self.vpi_push(VpiObj::default());
        if let Some(k) = key {
            self.vpi_memo.insert(k, idx);
        }
        if let Some(a) = alias_target {
            let at = self.vpi_ts(a);
            o.rels.push((VPI_TYPEDEF_ALIAS, at));
        }
        self.vpi_fill_ts(c, &mut o);
        self.out.vpi.objs[idx as usize] = o;
        idx
    }

    fn vpi_fill_ts(&mut self, c: SType<'d>, o: &mut VpiObj) {
        use sv_lang::{FloatKind, PredefinedIntegerKind as P, ScalarKind};
        let flag = |o: &mut VpiObj, p: i32, v: bool| o.ints.push((p, i32::from(v)));
        if c.is_enum() {
            o.ty = VPI_ENUM_TS;
            if let Some(b) = c.enum_base() {
                let bt = self.vpi_ts(b);
                o.rels.push((VPI_BASE_TS, bt));
            }
            let w = c.bit_width() as i32;
            let mut consts = Vec::new();
            for m in c.enum_members() {
                let k = self.vpi_push(VpiObj {
                    ty: VPI_ENUM_CONST,
                    name: Some(m.name().to_string()),
                    ints: vec![(VPI_SIZE, w)],
                    strs: m
                        .enum_member_value()
                        .and_then(|v| sv_literal(&v))
                        .map(|v| (K_VALUE, v.to_string()))
                        .into_iter()
                        .collect(),
                    ..VpiObj::default()
                });
                consts.push(k);
            }
            o.iters.push((VPI_ENUM_CONST, consts));
        } else if c.is_struct() || c.is_union() {
            let st = c.is_struct();
            o.ty = if st { VPI_STRUCT_TS } else { VPI_UNION_TS };
            let packed = if st {
                !c.is_unpacked_struct()
            } else {
                c.is_packed_union()
            };
            flag(o, VPI_PACKED, packed);
            if !st {
                let (tagged, soft) = if packed {
                    (c.packed_union_is_tagged(), c.packed_union_is_soft())
                } else {
                    (c.unpacked_union_is_tagged(), false)
                };
                flag(o, VPI_TAGGED, tagged);
                flag(o, VPI_SOFT, soft);
            } else {
                flag(o, VPI_TAGGED, false);
                flag(o, VPI_SOFT, false);
            }
            let mut members = Vec::new();
            for f in c.fields() {
                let Some(ft) = f.declared_type() else {
                    continue;
                };
                let ft = self.vpi_ts(ft);
                let m = self.vpi_push(VpiObj {
                    ty: VPI_TS_MEMBER,
                    name: Some(f.name().to_string()),
                    rels: vec![(VPI_TYPESPEC, ft)],
                    ..VpiObj::default()
                });
                members.push(m);
            }
            o.iters.push((VPI_TS_MEMBER, members));
        } else if c.is_packed_array() || (c.is_scalar() && !c.is_unpacked_array()) {
            // `bit`/`logic` with its packed dimensions, or a packed array of something else.
            let mut dims = Vec::new();
            let mut leaf = c;
            while leaf.is_packed_array() {
                let r = leaf.fixed_range();
                dims.push((r.left, r.right));
                match leaf.element_type() {
                    Some(e) => leaf = e.canonical(),
                    None => break,
                }
            }
            if leaf.is_scalar() {
                o.ty = if leaf.scalar_kind() == ScalarKind::Bit {
                    VPI_BIT_TS
                } else {
                    VPI_LOGIC_TS
                };
                flag(o, VPI_VECTOR, !dims.is_empty());
                flag(o, VPI_SIGNED, c.is_signed());
            } else {
                o.ty = VPI_PACKED_ARRAY_TS;
                flag(o, VPI_PACKED, true);
            }
            o.ranges = dims;
            if c.is_packed_array()
                && let Some(e) = c.element_type()
            {
                let et = self.vpi_ts(e);
                o.rels.push((VPI_ELEM_TS, et));
            }
        } else if c.is_unpacked_array() {
            o.ty = VPI_ARRAY_TS;
            let kind = if c.is_associative_array() {
                3
            } else if c.is_queue() {
                4
            } else if c.is_dynamically_sized_array() {
                2
            } else {
                1
            };
            o.ints.push((VPI_ARRAY_TYPE, kind));
            // The ranges run through arrays that a typedef names (detail 8): `vpi_iterate(vpiRange)`
            // of the 4 x 3 array of `unparrtype` has both; `vpiElemTypespec` unwinds one level.
            let mut leaf = c;
            while leaf.is_unpacked_array() {
                o.ranges.push(
                    if leaf.is_associative_array()
                        || leaf.is_queue()
                        || leaf.is_dynamically_sized_array()
                    {
                        EMPTY
                    } else {
                        let r = leaf.fixed_unpacked_array_range();
                        (r.left, r.right)
                    },
                );
                match leaf.element_type() {
                    Some(e) => leaf = e,
                    None => break,
                }
            }
            if c.is_associative_array()
                && let Some(i) = c.associative_index_type()
            {
                let it = self.vpi_ts(i);
                o.rels.push((VPI_INDEX_TS, it));
            }
            if let Some(e) = c.element_type() {
                let et = self.vpi_ts(e);
                o.rels.push((VPI_ELEM_TS, et));
            }
        } else if c.is_predefined_integer() {
            o.ty = match c.predefined_integer_kind() {
                P::ShortInt => VPI_SHORTINT_TS,
                P::Int => VPI_INT_TS,
                P::LongInt => VPI_LONGINT_TS,
                P::Byte => VPI_BYTE_TS,
                P::Integer => VPI_INTEGER_TS,
                P::Time => VPI_TIME_TS,
            };
        } else if c.is_floating() {
            o.ty = if c.floating_kind() == FloatKind::ShortReal {
                VPI_SHORTREAL_TS
            } else {
                VPI_REAL_TS
            };
        } else if c.is_string() {
            o.ty = VPI_STRING_TS;
        } else if c.is_chandle() {
            o.ty = VPI_CHANDLE_TS;
        } else if c.is_event() {
            o.ty = VPI_EVENT_TS;
        } else if c.is_void() {
            o.ty = VPI_VOID_TS;
        } else if c.is_virtual_interface() {
            o.ty = VPI_INTERFACE_TS;
        } else if c.is_class() {
            o.ty = VPI_CLASS_TS;
        } else {
            o.ty = VPI_LOGIC_TS;
        }
    }

    /// An assertion object (37.49): `assert`/`assume`/`cover`/`restrict` property or the immediate forms.
    fn vpi_assertion(
        &mut self,
        di: usize,
        prefix: &str,
        name: Option<String>,
        st: &sv_lang::Statement<'d>,
        body: SSym<'d>,
    ) {
        use sv_lang::AssertionKind as A;
        let concurrent = st.kind() == sv_lang_kinds::StatementKind::ConcurrentAssertion;
        let Some(kind) = (if concurrent {
            st.assertion_kind()
        } else {
            st.immediate_assertion_kind()
        }) else {
            return;
        };
        let ty = match (concurrent, kind) {
            (true, A::Assert | A::Expect) => VPI_ASSERT,
            (true, A::Assume) => VPI_ASSUME,
            (true, A::CoverProperty | A::CoverSequence) => VPI_COVER,
            (true, A::Restrict) => VPI_RESTRICT,
            (false, A::Assume) => VPI_IMMEDIATE_ASSUME,
            (false, A::CoverProperty | A::CoverSequence) => VPI_IMMEDIATE_COVER,
            (false, _) => VPI_IMMEDIATE_ASSERT,
        };
        let mut o = VpiObj {
            ty,
            name,
            ..VpiObj::default()
        };
        if kind == A::CoverSequence {
            o.ints.push((VPI_IS_COVER_SEQUENCE, 1));
        }
        // The static source location (39.3.2): file, line and column of the statement.
        if let Some(l) = self
            .design
            .session()
            .resolve_location(st.source_range().start)
        {
            o.strs
                .push((VPI_FILE, carc_front::compile::display_name(&l.file)));
            o.ints.push((VPI_LINE_NO, l.line as i32));
            o.ints.push((VPI_START_LINE, l.line as i32));
            o.ints.push((VPI_COLUMN, l.column as i32));
        }
        // The end of the statement (37.49 location: vpiEndLine, vpiEndColumn).
        if let Some(l) = self
            .design
            .session()
            .resolve_location(st.source_range().end)
        {
            o.ints.push((VPI_END_LINE, l.line as i32));
            o.ints.push((VPI_END_COLUMN, l.column as i32));
        }
        let at = self
            .design
            .session()
            .resolve_location(st.source_range().start)
            .map(|l| (l.line as u32, l.column as u32));
        let o = self.vpi_push(o);
        // 37.55: an immediate assertion has its expression and the deferred / final flags.
        if !concurrent {
            let mut frag = Frag::new();
            if let Some(c) = st
                .as_sem_node()
                .children()
                .first()
                .and_then(|n| n.as_expression())
            {
                let root = ExprBuilder {
                    frag: &mut frag,
                    body,
                }
                .expr(c);
                frag.objs[0].rels.push((VPI_EXPR_REL, root));
            }
            let fin = st.is_final_assertion().unwrap_or(false);
            let deferred = st.is_deferred_assertion().unwrap_or(false) || fin;
            frag.objs[0]
                .ints
                .push((VPI_IS_DEFERRED, i32::from(deferred)));
            frag.objs[0].ints.push((VPI_IS_FINAL, i32::from(fin)));
            frag.merge(&mut self.out.vpi.objs, o, prefix);
        }
        if let Some(at) = at {
            self.infos[di].vpi_assert.insert(at, o);
        }
        self.vpi_item(di, prefix, VPI_ASSERTION, o);
    }

    /// Is the statement block `m` the label of an assertion statement (`name: assert property ...`)?
    fn vpi_label_of_assertion(&self, m: &SSym<'d>) -> bool {
        self.trees
            .iter()
            .find_map(|t| m.syntax(t))
            .is_some_and(|n| {
                let k = format!("{:?}", n.kind());
                k.ends_with("Statement")
                    && [
                        "Assert",
                        "Assume",
                        "Cover",
                        "Restrict",
                        "Expect",
                        "Immediate",
                    ]
                    .iter()
                    .any(|p| k.starts_with(p))
            })
    }

    /// The ports of instance `inst` (now `child`) that connect to a whole variable or net of `body`:
    /// `vpiHighConn` (37.14 detail 3) reaches it.
    pub(super) fn vpi_conns(&mut self, inst: SSym<'d>, child: carc_ir::InstId, body: SSym<'d>) {
        use carc_ir::Idx;
        // How the connection list is written (37.14 `vpiConnByName`): positional entries first.
        let (mut ordered, mut wild, mut named) = (0usize, false, Vec::<String>::new());
        if let Some(n) = self.trees.iter().find_map(|t| inst.syntax(t)) {
            for d in n.descendants() {
                match format!("{:?}", d.kind()).as_str() {
                    "OrderedPortConnection" => ordered += 1,
                    "WildcardPortConnection" => wild = true,
                    "NamedPortConnection" => {
                        let txt = d.text();
                        if let Some((_, r)) = txt.split_once('.') {
                            named.push(
                                r.trim_start()
                                    .chars()
                                    .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
                                    .collect(),
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
        for (pi, pc) in inst.instance_port_connections().enumerate() {
            let pname = pc.port().name().to_string();
            let by_name = pi >= ordered && (named.contains(&pname) || wild);
            for (flag, on) in [
                ("#", by_name),
                (
                    "!",
                    pc.port().kind() == YK::Port && pc.port().port_internal_expr().is_some(),
                ),
            ] {
                if on {
                    self.out.vpi.conns.push(carc_ir::VpiConn {
                        inst: child.index() as u32,
                        port: format!("{flag}{pname}"),
                        var: String::new(),
                    });
                }
            }
            // An interface port is connected to an interface instance (resolved to the
            // instance's scope once every instance exists: `vpi_resolve_ifc`).
            if pc.port().kind() == YK::InterfacePort {
                if let (Some(i), _) = pc.iface_conn()
                    && i.kind() == YK::Instance
                {
                    self.vpi_ifc_pending
                        .push((child, pc.port().name().to_string(), i.id()));
                }
                continue;
            }
            let Some(mut e) = pc.expression() else {
                continue;
            };
            while let Some(o) = e.conversion_operand() {
                e = o;
            }
            // A constant connection is the constant itself.
            if let Some(sv_lang::ConstantValue::Integer(i)) = e.constant_value()
                && let Some(v) = i.as_i64()
                && let Ok(v) = i32::try_from(v)
            {
                self.out.vpi.conns.push(carc_ir::VpiConn {
                    inst: child.index() as u32,
                    port: pc.port().name().to_string(),
                    var: format!("={v}"),
                });
                continue;
            }
            // `v[3]`: a constant bit or element select of a whole variable.
            let (base, sel) = if e.kind() == sv_lang_kinds::ExpressionKind::ElementSelect {
                let sel = e
                    .selector()
                    .and_then(|x| x.constant_value())
                    .and_then(|c| match c {
                        sv_lang::ConstantValue::Integer(i) => i.as_i64(),
                        _ => None,
                    });
                match (e.select_value(), sel) {
                    (Some(b), Some(i)) => (b, format!("[{i}]")),
                    _ => continue,
                }
            } else {
                (e, String::new())
            };
            let Some(sym) = base.symbol_reference(false) else {
                continue;
            };
            if !matches!(sym.kind(), YK::Variable | YK::Net) {
                continue;
            }
            let Some(var) = super::scope_key(sym, body) else {
                continue;
            };
            self.out.vpi.conns.push(carc_ir::VpiConn {
                inst: child.index() as u32,
                port: pc.port().name().to_string(),
                var: format!("{var}{sel}"),
            });
        }
    }

    /// The instance arrays of `scope` (generate blocks included), with their declared range
    /// (37.11 detail: `vpiLeftRange` is the declared left bound): marker `-6`, scope `<prefix><array>`.
    fn vpi_inst_arrays(&mut self, di: usize, scope: SSym<'d>, prefix: &str) {
        for m in scope.members() {
            match m.kind() {
                YK::GenerateBlock if !m.generate_block_is_uninstantiated() => {
                    self.vpi_inst_arrays(di, m, &format!("{prefix}{}.", m.name()));
                }
                YK::GenerateBlockArray => {
                    for e in m.generate_block_array_entries() {
                        if e.generate_block_is_uninstantiated() {
                            continue;
                        }
                        let idx = e
                            .generate_block_array_index()
                            .and_then(|c| c.as_integer().and_then(|i| i.as_i64()))
                            .unwrap_or(0);
                        self.vpi_inst_arrays(di, e, &format!("{prefix}{}[{idx}].", m.name()));
                    }
                }
                YK::InstanceArray => {
                    let r = m.instance_array_range();
                    let o = self.vpi_push(VpiObj {
                        ty: 0,
                        name: Some(m.name().to_string()),
                        ranges: vec![(r.left, r.right)],
                        ..VpiObj::default()
                    });
                    self.vpi_item(di, &format!("{prefix}{}", m.name()), -6, o);
                }
                _ => {}
            }
        }
    }

    /// The ports a variable table cannot hold: `ref` ports and interface/modport ports (37.14,
    /// 37.15). Each is a `vpiPort` object (index, direction, type, size) whose `vpiLowConn` is a
    /// `vpiRefObj` object; what the ref object stands for comes from [`VpiMeta::conns`].
    fn vpi_extra_ports(&mut self, di: usize, body: SSym<'d>) {
        use sv_lang::ArgumentDirection as D;
        for (k, p) in body.instance_body_ports().enumerate() {
            let (ref_obj, port_obj) = match p.kind() {
                YK::InterfacePort => {
                    let modport = p.interface_port_modport();
                    let generic = p.interface_port_is_generic();
                    let def = p
                        .interface_port_interface_def()
                        .map(|d| d.name().to_string());
                    let mut ints = vec![(VPI_GENERIC, i32::from(generic))];
                    if p.interface_port_declared_range().next().is_some() {
                        ints.push((VPI_VECTOR, 1));
                    }
                    let r = VpiObj {
                        ty: VPI_REF_OBJ,
                        name: Some(p.name().to_string()),
                        ints,
                        strs: if modport.is_empty() {
                            def.into_iter().map(|d| (VPI_DEF_NAME, d)).collect()
                        } else {
                            vec![(VPI_DEF_NAME, modport.to_string())]
                        },
                        ..VpiObj::default()
                    };
                    let pt = if modport.is_empty() {
                        VPI_INTERFACE_PORT
                    } else {
                        VPI_MODPORT_PORT
                    };
                    (r, (pt, vec![]))
                }
                YK::Port if p.port_direction() == D::Ref => {
                    let ts = p.port_type().map(|t| self.vpi_ts(t));
                    let w = p.port_type().map_or(1, |t| t.bit_width() as i32);
                    let r = VpiObj {
                        ty: VPI_REF_OBJ,
                        name: Some(p.name().to_string()),
                        ints: vec![(VPI_GENERIC, -1)],
                        rels: ts.map(|t| (VPI_TYPESPEC, t)).into_iter().collect(),
                        ..VpiObj::default()
                    };
                    (
                        r,
                        (
                            VPI_PORT,
                            vec![
                                (VPI_DIRECTION, 6),
                                (VPI_SIZE, w),
                                (VPI_SCALAR, i32::from(w == 1)),
                                (VPI_VECTOR, i32::from(w > 1)),
                            ],
                        ),
                    )
                }
                _ => continue,
            };
            let ro = self.vpi_push(ref_obj);
            let mut ints = vec![(VPI_PORT_INDEX, k as i32), (VPI_PORT_TYPE, port_obj.0)];
            ints.extend(port_obj.1);
            let po = self.vpi_push(VpiObj {
                ty: VPI_PORT,
                name: Some(p.name().to_string()),
                ints,
                rels: vec![(VPI_LOW_CONN, ro)],
                ..VpiObj::default()
            });
            self.vpi_item(di, "", VPI_PORT, po);
        }
    }

    /// The attributes of `m` (37.83): marker `-7`, scope `<prefix><name>`.
    fn vpi_attrs(&mut self, di: usize, key: &str, m: SSym<'d>) {
        for a in m.attributes() {
            // A string literal is an integer of 8 bits per character: its width stays.
            let (text, is_str, w) = match a.attribute_value() {
                Some(sv_lang::ConstantValue::String(s)) => (s, true, 32),
                Some(sv_lang::ConstantValue::Integer(i)) => (
                    i.as_u64().map(|v| v.to_string()).unwrap_or_default(),
                    false,
                    i.bit_width().clamp(1, 64) as i32,
                ),
                _ => (String::new(), false, 32),
            };
            let mut ints = vec![(VPI_DEF_ATTRIBUTE, 0), (K_IS_STR, i32::from(is_str))];
            if !is_str {
                ints.push((VPI_SIZE, w));
            }
            let o = self.vpi_push(VpiObj {
                ty: VPI_ATTRIBUTE,
                name: Some(a.name().to_string()),
                ints,
                strs: vec![(K_VALUE, text)],
                ..VpiObj::default()
            });
            self.vpi_item(di, key, -7, o);
        }
    }

    /// Interface port connections as `@<instance index>` entries of [`VpiMeta::conns`].
    pub(super) fn vpi_resolve_ifc(&mut self) {
        use carc_ir::Idx;
        for (inst, port, id) in std::mem::take(&mut self.vpi_ifc_pending) {
            if let Some(t) = self.inst_syms.iter().position(|s| s.id() == id) {
                self.out.vpi.conns.push(carc_ir::VpiConn {
                    inst: inst.index() as u32,
                    port,
                    var: format!("@{t}"),
                });
            }
        }
    }

    fn vpi_item(&mut self, di: usize, scope: &str, iter: i32, obj: u32) {
        self.out.vpi.items.push(VpiItem {
            def: di as u32,
            scope: scope.to_string(),
            iter,
            obj,
        });
    }

    /// The typedefs (37.25, `vpiTypedef` iteration) and the other scope items of definition `di`:
    /// scope markers (named blocks, tasks, functions, clocking blocks: 37.12), named events (37.27),
    /// modports (37.7), property, sequence and let declarations, nettypes and class definitions.
    pub(super) fn vpi_collect(
        &mut self,
        di: usize,
        body: SSym<'d>,
        members: &[(SSym<'d>, String)],
    ) {
        use sv_lang::ArgumentDirection as D;
        let dir_of = |d: D| match d {
            D::In => 1,
            D::Out => 2,
            D::InOut => 3,
            D::Ref => 6,
        };
        self.vpi_inst_arrays(di, body, "");
        self.vpi_extra_ports(di, body);
        // A program is an instance of a different class (37.9): marker `-4` on its definition.
        if body
            .instance_body_definition()
            .and_then(|d| d.definition_kind())
            == Some(sv_lang::DefinitionKind::Program)
        {
            self.vpi_item(di, "", -4, VPI_PROGRAM as u32);
        }
        let dump = std::env::var_os("CARC_VPI_DUMP").is_some();
        let mut label: Option<String> = None;
        for (m, prefix) in members {
            let name = m.name().to_string();
            if !name.is_empty()
                && !prefix.ends_with('#')
                && matches!(m.kind(), YK::Variable | YK::Net | YK::Instance | YK::Port)
            {
                self.vpi_attrs(di, &format!("{prefix}{name}"), *m);
            }
            if dump {
                eprintln!(
                    "vpi-dump def{di} {:?} {name:?} prefix={prefix:?} syntax={:?}",
                    m.kind(),
                    self.trees
                        .iter()
                        .find_map(|t| m.syntax(t))
                        .map(|n| n.kind())
                );
            }
            match m.kind() {
                YK::TypeAlias => {
                    if let Some(t) = m.as_type() {
                        let o = self.vpi_ts(t);
                        self.vpi_item(di, prefix, VPI_TYPEDEF, o);
                    }
                }
                // A label on an assertion is a `StatementBlock` named like it, followed by the
                // procedural block with the assertion itself (a member-level assertion).
                YK::StatementBlock if !name.is_empty() && self.vpi_label_of_assertion(m) => {
                    label = Some(name);
                }
                YK::ProceduralBlock => {
                    let member = self
                        .trees
                        .iter()
                        .find_map(|t| m.syntax(t))
                        .is_some_and(|n| {
                            matches!(
                                format!("{:?}", n.kind()).as_str(),
                                "ConcurrentAssertionMember" | "ImmediateAssertionMember"
                            )
                        });
                    if member && let Some(a) = m.body().and_then(|b| find_assertion(&b)) {
                        self.vpi_assertion(di, prefix, label.take(), &a, body);
                    }
                    label = None;
                }
                YK::StatementBlock if !name.is_empty() => {
                    if let Some(key) = super::scope_key(*m, body) {
                        let ty = match m.statement_block_kind() {
                            Some(sv_lang::StatementBlockKind::Sequential) | None => VPI_NAMED_BEGIN,
                            _ => VPI_NAMED_FORK,
                        };
                        self.vpi_item(di, &key, -1, ty as u32);
                    }
                }
                YK::ClockingBlock if !name.is_empty() => {
                    if let Some(key) = super::scope_key(*m, body) {
                        self.vpi_item(di, &key, -1, VPI_CLOCKING_BLOCK as u32);
                    }
                }
                YK::Subroutine if !name.is_empty() => {
                    let Some(key) = super::scope_key(*m, body) else {
                        continue;
                    };
                    let task = m.subroutine_kind() == Some(sv_lang::SubroutineKind::Task);
                    self.vpi_item(
                        di,
                        &key,
                        -1,
                        if task { VPI_TASK } else { VPI_FUNCTION } as u32,
                    );
                    // The formal arguments are the `io decl`s of the task or function (37.13).
                    let mut decls = Vec::new();
                    for a in m.subroutine_arguments() {
                        let mut o = VpiObj {
                            ty: VPI_IODECL,
                            name: Some(a.name().to_string()),
                            ints: vec![(VPI_DIRECTION, dir_of(a.formal_argument_direction()))],
                            ..VpiObj::default()
                        };
                        if let Some(t) = a.declared_type() {
                            o.ints.push((VPI_SIZE, t.bit_width() as i32));
                            let ts = self.vpi_ts(t);
                            o.rels.push((VPI_TYPESPEC, ts));
                        }
                        decls.push(self.vpi_push(o));
                    }
                    for d in decls {
                        self.vpi_item(di, &key, VPI_IODECL, d);
                    }
                    // A task or function of an interface is also an `interface tf decl` (37.8).
                    if self.out.defs[carc_ir::id::<carc_ir::DefId>(di)].kind
                        == carc_ir::DefKind::Interface
                    {
                        let o = self.vpi_push(VpiObj {
                            ty: VPI_INTERFACE_TF_DECL,
                            name: Some(name),
                            ints: vec![(VPI_ACCESS_TYPE, VPI_FORK_JOIN_ACC)],
                            ..VpiObj::default()
                        });
                        self.vpi_item(di, prefix, VPI_INTERFACE_TF_DECL, o);
                    }
                }
                YK::Variable => {
                    let Some(t) = m.declared_type() else { continue };
                    let mut leaf = t;
                    let mut dims = Vec::new();
                    while leaf.is_unpacked_array() {
                        let r = leaf.fixed_unpacked_array_range();
                        dims.push((r.left, r.right));
                        match leaf.element_type() {
                            Some(e) => leaf = e,
                            None => break,
                        }
                    }
                    let canon = leaf.canonical();
                    if dims.is_empty() && (canon.is_class() || canon.is_virtual_interface()) {
                        let ty = if canon.is_class() {
                            VPI_CLASS_VAR
                        } else {
                            VPI_VIRTUAL_INTERFACE_VAR
                        };
                        let ts = self.vpi_ts(t);
                        let o = self.vpi_push(VpiObj {
                            ty,
                            name: Some(name),
                            rels: vec![(VPI_TYPESPEC, ts)],
                            ..VpiObj::default()
                        });
                        self.vpi_item(di, prefix, ty, o);
                    } else if t.canonical().is_unpacked_array()
                        && (t.canonical().is_dynamically_sized_array()
                            || t.canonical().is_associative_array()
                            || t.canonical().is_queue())
                    {
                        // A dynamic array, queue or associative array has no storage in the table:
                        // an `array var` object carries its type (37.17 detail 4).
                        let ts = self.vpi_ts(t);
                        let o = self.vpi_push(VpiObj {
                            ty: VPI_ARRAY_VAR,
                            name: Some(name),
                            rels: vec![(VPI_TYPESPEC, ts)],
                            ..VpiObj::default()
                        });
                        self.vpi_item(di, prefix, K_EXT_VAR, o);
                    } else if canon.is_event() {
                        let ts = self.vpi_ts(t);
                        let o = self.vpi_push(VpiObj {
                            ty: if dims.is_empty() {
                                VPI_NAMED_EVENT
                            } else {
                                VPI_NAMED_EVENT_ARRAY
                            },
                            name: Some(name),
                            rels: vec![(VPI_TYPESPEC, ts)],
                            ranges: dims.clone(),
                            ..VpiObj::default()
                        });
                        self.vpi_item(
                            di,
                            prefix,
                            if dims.is_empty() {
                                VPI_NAMED_EVENT
                            } else {
                                VPI_NAMED_EVENT_ARRAY
                            },
                            o,
                        );
                    }
                }
                // 37.24: a generic interconnect net is a variable of the table whose class is
                // `vpiInterconnectNet`; this item names it (marker class `K_ICN`).
                YK::Net
                    if !name.is_empty()
                        && m.declared_type().is_some_and(|t| t.is_untyped_type()) =>
                {
                    let o = self.vpi_push(VpiObj {
                        ty: VPI_INTERCONNECT_NET,
                        name: Some(name),
                        ..VpiObj::default()
                    });
                    self.vpi_item(di, prefix, K_ICN, o);
                }
                YK::Modport => {
                    let mut ports = Vec::new();
                    for p in m.members() {
                        if p.kind() == YK::ModportPort {
                            ports.push(self.vpi_push(VpiObj {
                                ty: VPI_IODECL,
                                name: Some(p.name().to_string()),
                                ints: vec![(VPI_DIRECTION, dir_of(p.modport_port_direction()))],
                                ..VpiObj::default()
                            }));
                        }
                    }
                    let o = self.vpi_push(VpiObj {
                        ty: VPI_MODPORT,
                        name: Some(name),
                        iters: vec![(VPI_IODECL, ports)],
                        ..VpiObj::default()
                    });
                    self.vpi_item(di, prefix, VPI_MODPORT, o);
                }
                YK::Property
                | YK::Sequence
                | YK::LetDecl
                | YK::NetType
                | YK::ClassType
                | YK::GenericClassDef
                    if !name.is_empty() =>
                {
                    let ty = match m.kind() {
                        YK::Property => VPI_PROPERTY_DECL,
                        YK::Sequence => VPI_SEQUENCE_DECL,
                        YK::LetDecl => VPI_LET_DECL,
                        YK::NetType => VPI_NETTYPE_DECL,
                        _ => VPI_CLASS_DEFN,
                    };
                    // The formals of a property or sequence declaration, in declaration order
                    // (37.51 detail 1, 37.53 detail 1).
                    let mut formals: Vec<u32> = Vec::new();
                    if matches!(m.kind(), YK::Property | YK::Sequence) {
                        let is_prop = m.kind() == YK::Property;
                        let ports: Vec<_> = if is_prop {
                            m.property_ports().collect()
                        } else {
                            m.sequence_ports().collect()
                        };
                        for fp in ports {
                            // 37.51 detail 5, 37.53 detail 4: no direction unless a local variable.
                            let dir = if fp.assertion_port_is_local_var() {
                                match fp.assertion_port_direction() {
                                    Some(D::Out) => 2,
                                    Some(D::InOut) => 3,
                                    _ => 1,
                                }
                            } else {
                                5
                            };
                            let mut fo = VpiObj {
                                ty: if is_prop { 699 } else { 679 },
                                name: Some(fp.name().to_string()),
                                ints: vec![(VPI_DIRECTION, dir)],
                                ..VpiObj::default()
                            };
                            // The typespec is NULL for an untyped formal (detail 3 / 2).
                            if let Some(t) = fp.declared_type()
                                && !t.is_untyped_type()
                            {
                                let ts = self.vpi_ts(t);
                                fo.rels.push((VPI_TYPESPEC, ts));
                            }
                            formals.push(self.vpi_push(fo));
                        }
                    }
                    let formal_iter = match m.kind() {
                        YK::Property => 699,
                        _ => 679,
                    };
                    // The data type of a user-defined nettype (37.23).
                    let mut rels = Vec::new();
                    if m.kind() == YK::NetType
                        && let Some(t) = m.declared_type().filter(|t| !t.is_untyped_type())
                    {
                        let ts = self.vpi_ts(t);
                        rels.push((VPI_TYPESPEC, ts));
                    }
                    let o = self.vpi_push(VpiObj {
                        ty,
                        name: Some(name),
                        rels,
                        iters: if formals.is_empty() {
                            Vec::new()
                        } else {
                            vec![(formal_iter, formals)]
                        },
                        ..VpiObj::default()
                    });
                    self.vpi_item(di, prefix, ty, o);
                }
                // 37.28: each parameter has a `vpiParamAssign` (the parameter and its value).
                YK::Parameter if !name.is_empty() => {
                    let mut strs = vec![(K_LHS, format!("{prefix}{name}"))];
                    if let Some(v) = m.parameter_value().and_then(|v| sv_literal(&v)) {
                        strs.push((K_VALUE, v.to_string()));
                    }
                    let o = self.vpi_push(VpiObj {
                        ty: VPI_PARAM_ASSIGN,
                        strs,
                        ..VpiObj::default()
                    });
                    self.vpi_item(di, prefix, VPI_PARAM_ASSIGN, o);
                }
                YK::ContinuousAssign => {
                    // The assigned variable, when the left side is a whole variable or net.
                    let lhs = m
                        .continuous_assign_assignment()
                        .and_then(|a| a.left())
                        .and_then(|l| l.symbol_reference(false))
                        .filter(|s| matches!(s.kind(), YK::Variable | YK::Net))
                        .and_then(|s| super::scope_key(s, body));
                    let o = self.vpi_push(VpiObj {
                        ty: VPI_CONT_ASSIGN,
                        strs: lhs.iter().map(|k| (K_LHS, k.clone())).collect(),
                        ..VpiObj::default()
                    });
                    // The right side (37.47): the expression tree.
                    if let Some(r) = m.continuous_assign_assignment().and_then(|a| a.right()) {
                        let mut frag = Frag::new();
                        let root = ExprBuilder {
                            frag: &mut frag,
                            body,
                        }
                        .expr(r);
                        frag.objs[0].rels.push((VPI_RHS_REL, root));
                        frag.merge(&mut self.out.vpi.objs, o, prefix);
                    }
                    self.vpi_item(di, prefix, VPI_CONT_ASSIGN, o);
                    // The assignment drives that variable (`vpiDriver`, 37.21/37.46): marker `-5`.
                    if let Some(k) = lhs {
                        self.vpi_item(di, &k, -5, o);
                    }
                }
                YK::PrimitiveInstance => {
                    // A gate (`vpiGate`) or a user-defined primitive (`vpiUdp`), told by the keyword.
                    let kw = crate::prim::keyword(&self.trees, *m).unwrap_or_default();
                    const PRIMS: [&str; 26] = [
                        "and", "nand", "nor", "or", "xor", "xnor", "buf", "not", "bufif0",
                        "bufif1", "notif0", "notif1", "nmos", "pmos", "cmos", "rnmos", "rpmos",
                        "rcmos", "rtran", "rtranif0", "rtranif1", "tran", "tranif0", "tranif1",
                        "pullup", "pulldown",
                    ];
                    let mut o = VpiObj {
                        name: (!name.is_empty()).then_some(name),
                        ..VpiObj::default()
                    };
                    if let Some(i) = PRIMS.iter().position(|g| *g == kw) {
                        o.ty = VPI_GATE;
                        o.ints.push((VPI_PRIM_TYPE, i as i32 + 1));
                    } else {
                        o.ty = VPI_UDP;
                        let seq = crate::prim::find_udp(self.design, &kw)
                            .is_some_and(|u| u.primitive_is_sequential());
                        o.ints.push((VPI_PRIM_TYPE, if seq { 27 } else { 28 }));
                        o.strs.push((VPI_DEF_NAME, kw));
                    }
                    let o = self.vpi_push(o);
                    self.vpi_item(di, prefix, VPI_PRIMITIVE, o);
                    // Its output terminal drives the net it connects to (`vpiDriver`, 37.46).
                    let out = m
                        .primitive_instance_port_connections()
                        .next()
                        .and_then(|e| e.symbol_reference(false))
                        .filter(|s| matches!(s.kind(), YK::Variable | YK::Net))
                        .and_then(|s| super::scope_key(s, body));
                    if let Some(k) = out {
                        let t = self.vpi_push(VpiObj {
                            ty: VPI_PRIM_TERM,
                            ints: vec![(VPI_DIRECTION, 2), (VPI_TERM_INDEX, 0)],
                            ..VpiObj::default()
                        });
                        self.vpi_item(di, &k, -5, t);
                    }
                }
                _ => {}
            }
        }
    }
}

/// The first assertion statement at or under `st`.
fn find_assertion<'d>(st: &sv_lang::Statement<'d>) -> Option<sv_lang::Statement<'d>> {
    if matches!(
        st.kind(),
        sv_lang_kinds::StatementKind::ImmediateAssertion
            | sv_lang_kinds::StatementKind::ConcurrentAssertion
    ) {
        return Some(*st);
    }
    st.statements().iter().find_map(find_assertion)
}
