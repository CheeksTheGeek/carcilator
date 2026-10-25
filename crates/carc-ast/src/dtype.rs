// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `AstTypeTable` basic-dtype interning (V3AstNodes.cpp:4092-4215) and
//! `AstBasicDType::init` (V3AstNodes.cpp:696-731).

use crate::{Ast, NodeId, NodeKind, VBasicDTypeKwd, VBasicTypeKey, VNumRange, VSigning};
use carc_util::FileLineId;

/// Handle to the `TypeTable` node (the `m_basicps[]` cache lives in its payload).
#[derive(Clone, Debug)]
pub struct DTypeTable {
    /// The `TypeTable` node.
    pub typetable: NodeId,
}

impl Ast {
    /// `new AstBasicDType{fl, kwd, numer, wantwidth, wantwidthmin}` for the range-less
    /// constructors (V3AstNodes.cpp:696 `init`). `wantwidthmin == -1` means "default".
    /// The new node is its own dtype and is *not* linked into any tree.
    pub fn new_basic_dtype(
        &mut self,
        fl: FileLineId,
        kwd: VBasicDTypeKwd,
        numer: VSigning,
        wantwidth: i32,
        wantwidthmin: i32,
    ) -> NodeId {
        let id = self.new_node(NodeKind::BasicDType, fl);
        self.basic_dtype_init(id, kwd, numer, wantwidth, wantwidthmin, None);
        id
    }

    /// `AstBasicDType{fl, kwd, numer, VNumRange, widthmin}`: width from the range's element
    /// count, the range itself kept in `nrange` (V3AstNodeDType.h:457).
    pub fn new_basic_dtype_ranged(
        &mut self,
        fl: FileLineId,
        kwd: VBasicDTypeKwd,
        numer: VSigning,
        range: VNumRange,
        widthmin: i32,
    ) -> NodeId {
        let id = self.new_node(NodeKind::BasicDType, fl);
        self.basic_dtype_init(id, kwd, numer, range.elements(), widthmin, None);
        self.basic_d_type_data_mut(id).nrange = range;
        id
    }

    /// `AstBasicDType::init` (V3AstNodes.cpp:696-731) without a `rangep` child.
    fn basic_dtype_init(
        &mut self,
        id: NodeId,
        kwd: VBasicDTypeKwd,
        mut numer: VSigning,
        wantwidth: i32,
        wantwidthmin: i32,
        rangep: Option<NodeId>,
    ) {
        let mut keyword = kwd;
        // "parameter X" is implicit and sized from initial value, "parameter reg x" not
        if keyword == VBasicDTypeKwd::LOGIC_IMPLICIT && (rangep.is_some() || wantwidth != 0) {
            keyword = VBasicDTypeKwd::LOGIC;
        }
        if numer == VSigning::NOSIGN {
            if keyword.is_signed() {
                numer = VSigning::SIGNED;
            } else if keyword.is_unsigned() {
                numer = VSigning::UNSIGNED;
            }
        }
        let mut nrange = VNumRange::default();
        let (w, wmin);
        if rangep.is_none() && (wantwidth != 0 || wantwidthmin >= 0) {
            // Constant width
            if wantwidth > 1 {
                nrange = VNumRange::with_hi_lo(wantwidth - 1, 0, false);
            }
            w = wantwidth;
            wmin = if wantwidthmin >= 0 {
                wantwidthmin
            } else {
                wantwidth
            };
        } else {
            // Set based on keyword properties
            if keyword.width() > 1 && !keyword.is_opaque() {
                nrange = VNumRange::with_hi_lo(keyword.width() - 1, 0, false);
            }
            w = keyword.width();
            wmin = keyword.width();
        }
        let d = self.basic_d_type_data_mut(id);
        d.keyword = keyword;
        d.numeric = numer;
        d.nrange = nrange;
        d.width = w;
        d.width_min = wmin;
        self.set_dtype(id, Some(id));
    }

    /// `VBasicTypeKey` of a `BasicDType` node.
    pub fn basic_type_key(&self, id: NodeId) -> VBasicTypeKey {
        let d = self.basic_d_type_data(id);
        VBasicTypeKey {
            width: d.width,
            // `widthMin()` (V3AstNodes.cpp:4146): a raw 0 means the width
            width_min: if d.width_min != 0 {
                d.width_min
            } else {
                d.width
            },
            numeric: d.numeric,
            keyword: d.keyword,
            nrange: d.nrange,
        }
    }
}

impl DTypeTable {
    /// Wrap an existing `TypeTable` node (empty cache).
    pub fn new(typetable: NodeId) -> DTypeTable {
        DTypeTable { typetable }
    }

    /// `addTypesp`
    fn add_typesp(&self, ast: &mut Ast, id: NodeId) {
        ast.add_op1p(self.typetable, id);
    }

    /// `findCreateSameDType` (V3AstNodes.cpp:4144): the canonical, `generic` copy of `node`
    /// for its key, creating and appending it to `typesp` on first use. `node` itself is
    /// not linked; the caller still owns it.
    pub fn find_create_same(&mut self, ast: &mut Ast, node: NodeId) -> NodeId {
        let key = ast.basic_type_key(node);
        if let Some(&e) = ast.type_table_data(self.typetable).detailed_map.get(&key) {
            return e;
        }
        // A dump cannot tell raw `widthMin == 0` from `widthMin == width` on a sized
        // loaded type, so a miss may match the other spelling of a loaded entry.
        let alt_wm = if key.width_min == 0 {
            Some(key.width)
        } else if key.width_min == key.width {
            Some(0)
        } else {
            None
        };
        if let Some(wm) = alt_wm {
            let mut alt = key;
            alt.width_min = wm;
            let amb = if wm == 0 { key } else { alt };
            if ast.ambiguous_dtype_keys.contains(&amb) {
                if let Some(&e) = ast.type_table_data(self.typetable).detailed_map.get(&alt) {
                    return e;
                }
            }
        }
        let entry = ast.clone_tree(node, false);
        ast.basic_d_type_data_mut(entry).generic = true;
        ast.type_table_data_mut(self.typetable)
            .detailed_map
            .insert(key, entry);
        self.add_typesp(ast, entry);
        entry
    }

    /// `findInsertSameDType` (V3AstNodes.cpp:4170): intern an already-linked node; returns
    /// the canonical node (maybe `node` itself, which then becomes `generic`).
    pub fn find_insert_same(&mut self, ast: &mut Ast, node: NodeId) -> NodeId {
        let key = ast.basic_type_key(node);
        let map = &mut ast.type_table_data_mut(self.typetable).detailed_map;
        if let Some(&e) = map.get(&key) {
            return e;
        }
        map.insert(key, node);
        ast.basic_d_type_data_mut(node).generic = true;
        node
    }

    /// `findBasicDType(fl, kwd)` (V3AstNodes.cpp:4128).
    pub fn find_basic(&mut self, ast: &mut Ast, fl: FileLineId, kwd: VBasicDTypeKwd) -> NodeId {
        if let Some(&p) = ast.type_table_data(self.typetable).basicps.get(&kwd) {
            return p;
        }
        let tmp = ast.new_basic_dtype(fl, kwd, VSigning::NOSIGN, 0, -1);
        let found = self.find_create_same(ast, tmp);
        ast.delete_tree(tmp);
        ast.type_table_data_mut(self.typetable)
            .basicps
            .insert(kwd, found);
        found
    }

    /// `findLogicBitDType(fl, kwd, width, widthMin, numeric)` (V3AstNodes.cpp:4177).
    pub fn find_logic_bit(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        kwd: VBasicDTypeKwd,
        width: i32,
        width_min: i32,
        numeric: VSigning,
    ) -> NodeId {
        let tmp = ast.new_basic_dtype(fl, kwd, numeric, width, width_min);
        let found = self.find_create_same(ast, tmp);
        ast.delete_tree(tmp);
        found
    }

    /// `findLogicBitDType(fl, kwd, VNumRange, widthMin, numeric)`.
    pub fn find_logic_bit_range(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        kwd: VBasicDTypeKwd,
        range: VNumRange,
        width_min: i32,
        numeric: VSigning,
    ) -> NodeId {
        let tmp = ast.new_basic_dtype_ranged(fl, kwd, numeric, range, width_min);
        let found = self.find_create_same(ast, tmp);
        ast.delete_tree(tmp);
        found
    }

    /// `findLogicDType(width, widthMin, numeric)` (V3Ast.cpp `AstNode::findLogicDType`).
    pub fn find_logic(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        width: i32,
        width_min: i32,
        numeric: VSigning,
    ) -> NodeId {
        self.find_logic_bit(ast, fl, VBasicDTypeKwd::LOGIC, width, width_min, numeric)
    }

    /// `findBitDType(width, widthMin, numeric)`.
    pub fn find_bit(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        width: i32,
        width_min: i32,
        numeric: VSigning,
    ) -> NodeId {
        self.find_logic_bit(ast, fl, VBasicDTypeKwd::BIT, width, width_min, numeric)
    }

    /// `clearCache` (V3AstNodes.cpp:4098): forget the maps and clear `generic` flags.
    pub fn clear_cache(&mut self, ast: &mut Ast) {
        ast.type_table_data_mut(self.typetable).basicps.clear();
        ast.type_table_data_mut(self.typetable).detailed_map.clear();
        let mut cur = ast.op1p(self.typetable);
        while let Some(n) = cur {
            if ast.kind(n) == NodeKind::BasicDType {
                ast.basic_d_type_data_mut(n).generic = false;
            }
            cur = ast.next(n);
        }
    }

    /// `repairCache` (V3AstNodes.cpp:4207): rebuild after a mass `widthMin` change.
    pub fn repair_cache(&mut self, ast: &mut Ast) {
        self.clear_cache(ast);
        let mut cur = ast.op1p(self.typetable);
        while let Some(n) = cur {
            if ast.kind(n) == NodeKind::BasicDType {
                self.find_insert_same(ast, n);
            }
            cur = ast.next(n);
        }
    }
}
