// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `AstNode` / `AstNodeDType` width and type queries (V3Ast.h:715-721,
//! V3AstInlines.h:28-49, V3AstNodeDType.h:80-170, V3AstNodes.cpp:2876).

use crate::dump::dtype_info;
use crate::{Ast, NodeId, NodeKind, VBasicDTypeKwd, VSigning};

/// `VL_IDATASIZE`.
pub const VL_IDATASIZE: i32 = 32;
/// `VL_QUADSIZE`.
pub const VL_QUADSIZE: i32 = 64;
/// `VL_EDATASIZE`.
pub const VL_EDATASIZE: i32 = 32;

/// `VL_WORDS_I(bits)`.
pub fn vl_words_i(bits: i32) -> i32 {
    (bits + VL_EDATASIZE - 1) / VL_EDATASIZE
}

impl Ast {
    /// `(width, widthMin, numeric, generic)` of a data-type node, `None` for other nodes.
    pub fn dtype_info_of(&self, dtypep: NodeId) -> Option<(i32, i32, VSigning, bool)> {
        dtype_info(&self.data[dtypep.index()])
    }

    /// `AstNodeDType::skipRefp()` (`skipRefIterp(true, true, assertOn=false)`,
    /// V3AstNodes.cpp:2876): `None` for an unlinked reference instead of `v3fatalSrc`.
    /// [`Ast::skip_refp`] is the asserting form.
    pub fn skip_refp_opt(&self, dtypep: NodeId) -> Option<NodeId> {
        let mut nodep = dtypep;
        for _ in 0..1000 {
            match self.kind(nodep) {
                NodeKind::MemberDType
                | NodeKind::ParamTypeDType
                | NodeKind::RefDType
                | NodeKind::RequireDType
                | NodeKind::ConstDType
                | NodeKind::EnumDType => nodep = self.sub_dtypep(nodep)?,
                _ => return Some(nodep),
            }
        }
        None
    }

    /// `AstNodeDType::basicp()` (V3AstNodeDType.h per-class overrides): the classes that
    /// forward to `subDTypep()->basicp()` recurse, `AstBasicDType` is itself, everything
    /// else (including dyn/queue/assoc arrays) is null. A packed struct/union is null here
    /// too: C++ returns a "fake" basic of the same size from the type table, which this
    /// accessor cannot create.
    pub fn basicp(&self, dtypep: NodeId) -> Option<NodeId> {
        let mut nodep = dtypep;
        for _ in 0..1000 {
            match self.kind(nodep) {
                NodeKind::BasicDType => return Some(nodep),
                NodeKind::MemberDType
                | NodeKind::RefDType
                | NodeKind::ConstDType
                | NodeKind::DefImplicitDType
                | NodeKind::EnumDType
                | NodeKind::ParamTypeDType
                | NodeKind::SampleQueueDType
                | NodeKind::PackArrayDType
                | NodeKind::UnpackArrayDType
                | NodeKind::UnsizedArrayDType
                | NodeKind::WildcardArrayDType => nodep = self.sub_dtypep(nodep)?,
                _ => return None,
            }
        }
        None
    }

    /// `AstNode::hasDType()`.
    pub fn has_dtype(&self, id: NodeId) -> bool {
        crate::dump::has_dtype(self.kind(id))
    }

    /// `AstNodeDType::isFourstate()` (V3AstNodes.cpp:2796; the struct/union override).
    pub fn is_fourstate_dtype(&self, dtypep: NodeId) -> bool {
        match self.kind(dtypep) {
            NodeKind::StructDType => self.struct_d_type_data(dtypep).is_fourstate,
            NodeKind::UnionDType => self.union_d_type_data(dtypep).is_fourstate,
            _ => self
                .basicp(dtypep)
                .is_some_and(|b| self.basic_d_type_data(b).keyword.is_fourstate()),
        }
    }

    /// `AstNode::width()`: own width for a data type, else `dtypep()->width()`.
    pub fn width(&self, id: NodeId) -> i32 {
        if let Some((w, ..)) = self.dtype_info_of(id) {
            return w;
        }
        self.dtype(id)
            .and_then(|d| self.dtype_info_of(d))
            .map_or(0, |i| i.0)
    }

    /// `AstNode::widthMin()` / `AstNodeDType::widthMin()`: `m_widthMin ? m_widthMin : m_width`.
    pub fn width_min(&self, id: NodeId) -> i32 {
        let info = self
            .dtype_info_of(id)
            .or_else(|| self.dtype(id).and_then(|d| self.dtype_info_of(d)));
        info.map_or(0, |(w, wm, ..)| if wm != 0 { wm } else { w })
    }

    /// `AstNode::widthWords()`.
    pub fn width_words(&self, id: NodeId) -> i32 {
        vl_words_i(self.width(id))
    }

    /// `AstNode::isQuad()`.
    pub fn is_quad(&self, id: NodeId) -> bool {
        let w = self.width(id);
        w > VL_IDATASIZE && w <= VL_QUADSIZE
    }

    /// `AstNode::isWide()`.
    pub fn is_wide(&self, id: NodeId) -> bool {
        self.width(id) > VL_QUADSIZE
    }

    /// `AstNodeDType::isSigned()` for a data type, `AstNode::isSigned()`
    /// (`dtypep() && dtypep()->isSigned()`) otherwise.
    pub fn is_signed(&self, id: NodeId) -> bool {
        self.dtype_info_of(id)
            .or_else(|| self.dtype(id).and_then(|d| self.dtype_info_of(d)))
            .is_some_and(|i| i.2.is_signed())
    }

    fn basic_kwd(&self, id: NodeId) -> Option<VBasicDTypeKwd> {
        let b = self.basicp(self.dtype(id)?)?;
        Some(self.basic_d_type_data(b).keyword)
    }

    /// `AstNode::isDouble()`.
    pub fn is_double(&self, id: NodeId) -> bool {
        self.basic_kwd(id) == Some(VBasicDTypeKwd::DOUBLE)
    }

    /// `AstNode::isString()`.
    pub fn is_string(&self, id: NodeId) -> bool {
        self.basic_kwd(id) == Some(VBasicDTypeKwd::STRING)
    }
}

impl Ast {
    /// `AstBasicDType::widthAlignBytes()` (V3AstNodes.cpp:763).
    pub fn basic_width_align_bytes(&self, basicp: NodeId) -> i32 {
        let w = self.width(basicp);
        if w <= 8 {
            1
        } else if w <= 16 {
            2
        } else if self.is_quad(basicp) {
            8
        } else {
            4
        }
    }
}

impl Ast {
    /// `AstNodeDType::widthAlignBytes()` (V3AstNodeDType.h per-class overrides,
    /// V3AstNodes.cpp:763 and :3408). `sizeof(void*)` is taken as 8.
    pub fn width_align_bytes(&self, dtypep: NodeId) -> i32 {
        let sub = |s: &Ast| s.sub_dtypep(dtypep).map_or(0, |d| s.width_align_bytes(d));
        match self.kind(dtypep) {
            NodeKind::BasicDType => self.basic_width_align_bytes(dtypep),
            NodeKind::StructDType | NodeKind::UnionDType => {
                let w = self.width(dtypep);
                if w <= 8 {
                    1
                } else if w <= 16 {
                    2
                } else if w <= 32 {
                    4
                } else {
                    8
                }
            }
            NodeKind::PackArrayDType
            | NodeKind::UnpackArrayDType
            | NodeKind::AssocArrayDType
            | NodeKind::ConstDType
            | NodeKind::DynArrayDType
            | NodeKind::EnumDType
            | NodeKind::MemberDType
            | NodeKind::QueueDType
            | NodeKind::UnsizedArrayDType => sub(self),
            NodeKind::RefDType => self
                .skip_refp_opt(dtypep)
                .map_or(0, |d| self.width_align_bytes(d)),
            NodeKind::CDType => 8,
            NodeKind::ClassRefDType | NodeKind::IfaceRefDType | NodeKind::ParseTypeDType => 0,
            NodeKind::ConstraintRefDType
            | NodeKind::EmptyQueueDType
            | NodeKind::IfaceGenericDType
            | NodeKind::NBACommitQueueDType
            | NodeKind::StreamDType
            | NodeKind::VoidDType => 1,
            NodeKind::CoverCrossDType | NodeKind::CoverpointDType => 8,
            NodeKind::DefImplicitDType | NodeKind::ParamTypeDType => sub(self),
            // sizeof(std::map<std::string, std::string>)
            NodeKind::SampleQueueDType | NodeKind::WildcardArrayDType => 48,
            k => panic!("widthAlignBytes: unexpected data type {k:?}"),
        }
    }

    /// `AstNodeDType::isTriviallyConstructible()` (V3AstNodes.cpp:2831).
    pub fn is_trivially_constructible(&self, dtypep: NodeId) -> bool {
        use crate::VBasicDTypeKwd as K;
        let Some(d) = self.skip_refp_opt(dtypep) else {
            panic!("Unknown data type");
        };
        match self.kind(d) {
            // Containers
            NodeKind::AssocArrayDType
            | NodeKind::CDType
            | NodeKind::WildcardArrayDType
            | NodeKind::DynArrayDType
            | NodeKind::QueueDType
            | NodeKind::SampleQueueDType
            | NodeKind::NBACommitQueueDType => return false,
            // Pointers
            NodeKind::CoverCrossDType | NodeKind::CoverpointDType | NodeKind::IfaceRefDType => {
                return true;
            }
            NodeKind::ClassRefDType => return self.class_ref_d_type_data(d).raw_pointer,
            NodeKind::UnpackArrayDType => {
                return self
                    .sub_dtypep(d)
                    .is_some_and(|s| self.is_trivially_constructible(s));
            }
            NodeKind::StructDType | NodeKind::UnionDType => {
                let packed = if self.kind(d) == NodeKind::StructDType {
                    self.struct_d_type_data(d).packed
                } else {
                    self.union_d_type_data(d).packed
                };
                if packed {
                    return true;
                }
                let mut cur = self.op(d, 1);
                while let Some(m) = cur {
                    if !self
                        .dtype(m)
                        .is_some_and(|t| self.is_trivially_constructible(t))
                    {
                        return false;
                    }
                    cur = self.next(m);
                }
                return true;
            }
            _ => {}
        }
        if let Some(b) = self.basicp(d) {
            let kwd = self.basic_d_type_data(b).keyword;
            return !kwd.is_opaque() || kwd.is_double() || kwd == K::CHARPTR || kwd == K::SCOPEPTR;
        }
        panic!("Unknown data type: {:?}", self.kind(d));
    }
}
