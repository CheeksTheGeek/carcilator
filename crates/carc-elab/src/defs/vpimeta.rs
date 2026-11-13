// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Static VPI objects (`--vpi`, IEEE 1800-2023 clause 37) the IR does not keep: typespecs and
//! typedefs (37.25), and the scope items of 37.12. They go to [`carc_ir::Design::vpi`]; nothing
//! here runs without `--vpi`, so designs that never call VPI elaborate exactly as before.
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
pub(super) const VPI_GATE: i32 = 21;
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
pub(super) const VPI_SIGNED: i32 = 65;
pub(super) const VPI_SIZE: i32 = 4;
/// Private string property: the decimal value of an enum constant.
pub(super) const K_VALUE: i32 = 0x1_0000;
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
        let name = t.is_alias().then(|| t.as_symbol().name().to_string());
        let c = t.canonical();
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
                o.ranges.push(if leaf.is_associative_array()
                    || leaf.is_queue()
                    || leaf.is_dynamically_sized_array()
                {
                    EMPTY
                } else {
                    let r = leaf.fixed_unpacked_array_range();
                    (r.left, r.right)
                });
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
        } else if c.is_class() {
            o.ty = VPI_CLASS_TS;
        } else {
            o.ty = VPI_LOGIC_TS;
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
    pub(super) fn vpi_collect(&mut self, di: usize, body: SSym<'d>, members: &[(SSym<'d>, String)]) {
        use sv_lang::ArgumentDirection as D;
        let dir_of = |d: D| match d {
            D::In => 1,
            D::Out => 2,
            D::InOut => 3,
            D::Ref => 6,
        };
        for (m, prefix) in members {
            let name = m.name().to_string();
            match m.kind() {
                YK::TypeAlias => {
                    if let Some(t) = m.as_type() {
                        let o = self.vpi_ts(t);
                        self.vpi_item(di, prefix, VPI_TYPEDEF, o);
                    }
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
                    self.vpi_item(di, &key, -1, if task { VPI_TASK } else { VPI_FUNCTION } as u32);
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
                    if self.out.defs[carc_ir::id::<carc_ir::DefId>(di)].kind == carc_ir::DefKind::Interface {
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
                    if leaf.canonical().is_event() {
                        let ts = self.vpi_ts(t);
                        let o = self.vpi_push(VpiObj {
                            ty: if dims.is_empty() { VPI_NAMED_EVENT } else { VPI_NAMED_EVENT_ARRAY },
                            name: Some(name),
                            rels: vec![(VPI_TYPESPEC, ts)],
                            ranges: dims.clone(),
                            ..VpiObj::default()
                        });
                        self.vpi_item(
                            di,
                            prefix,
                            if dims.is_empty() { VPI_NAMED_EVENT } else { VPI_NAMED_EVENT_ARRAY },
                            o,
                        );
                    }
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
                YK::Property | YK::Sequence | YK::LetDecl | YK::NetType | YK::ClassType
                    if !name.is_empty() =>
                {
                    let ty = match m.kind() {
                        YK::Property => VPI_PROPERTY_DECL,
                        YK::Sequence => VPI_SEQUENCE_DECL,
                        YK::LetDecl => VPI_LET_DECL,
                        YK::NetType => VPI_NETTYPE_DECL,
                        _ => VPI_CLASS_DEFN,
                    };
                    let o = self.vpi_push(VpiObj {
                        ty,
                        name: Some(name),
                        ..VpiObj::default()
                    });
                    self.vpi_item(di, prefix, ty, o);
                }
                YK::ContinuousAssign => {
                    let o = self.vpi_push(VpiObj {
                        ty: VPI_CONT_ASSIGN,
                        ..VpiObj::default()
                    });
                    self.vpi_item(di, prefix, VPI_CONT_ASSIGN, o);
                }
                YK::PrimitiveInstance => {
                    let o = self.vpi_push(VpiObj {
                        ty: VPI_GATE,
                        name: (!name.is_empty()).then_some(name),
                        ..VpiObj::default()
                    });
                    self.vpi_item(di, prefix, VPI_PRIMITIVE, o);
                }
                _ => {}
            }
        }
    }
}
