// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Accessors used by the V3Dead / V3Active / V3Split / V3Reorder / V3Inline / V3Life ports:
//! members that the C++ declares once on an abstract class (`AstNodeModule`, `AstNodeFTask`,
//! `AstNodeVarRef`, `AstNodeFTaskRef`, `AstNodeDType`, `AstNodeUOrStructDType`) and that the
//! generated payloads therefore repeat per concrete kind, plus the `AstNode` virtuals
//! `getChildDTypep`, `virtRefDTypep`, `virtRefDType2p` and `undead` (V3Ast.h:1056-1062,
//! V3AstNodeDType.h:128-134).

use crate::{Ast, NodeData, NodeId, NodeKind};

impl Ast {
    /// The payload enum of `id`.
    pub fn node_data(&self, id: NodeId) -> &NodeData {
        &self.data[id.index()]
    }

    /// Mutable payload enum of `id`.
    pub fn node_data_mut(&mut self, id: NodeId) -> &mut NodeData {
        &mut self.data[id.index()]
    }

    /// `AstNode::name()` for kinds that carry a `name` member; panics otherwise.
    /// `AstVarRef::name()` favors `varp()` (V3AstInlines.h:197).
    pub fn name(&self, id: NodeId) -> &str {
        if let NodeData::VarRef(d) = &self.data[id.index()]
            && let Some(v) = d.varp
        {
            return self.name(v);
        }
        self.data[id.index()]
            .name()
            .unwrap_or_else(|| panic!("name() on {:?}", self.kind(id)))
    }

    /// `AstNode::name()` or `None` for kinds without one.
    pub fn name_opt(&self, id: NodeId) -> Option<&str> {
        if let NodeData::VarRef(_) = &self.data[id.index()] {
            return Some(self.name(id));
        }
        self.data[id.index()].name()
    }

    /// `AstNode::name(const string&)`; panics for kinds without a `name` member.
    pub fn set_name(&mut self, id: NodeId, name: impl Into<String>) {
        let kind = self.kind(id);
        *self.data[id.index()]
            .name_mut()
            .unwrap_or_else(|| panic!("set_name() on {kind:?}")) = name.into();
    }
}

/// Getter and setter for a `Copy` member declared on an abstract class.
macro_rules! group_field {
    ($group:literal; $kinds:tt; $($get:ident, $set:ident, $field:ident: $ty:ty;)+) => {
        $(group_field_one!($group; $kinds; $get, $set, $field: $ty);)+
    };
}

macro_rules! group_field_one {
    ($group:literal; [$($k:ident),+ $(,)?]; $get:ident, $set:ident, $field:ident: $ty:ty) => {
        impl Ast {
            #[doc = concat!("`", $group, "::", stringify!($field), "`")]
            pub fn $get(&self, id: NodeId) -> $ty {
                match &self.data[id.index()] {
                    $(NodeData::$k(d) => d.$field,)+
                    o => panic!("{} on non-{} {:?}", stringify!($get), $group, o.kind()),
                }
            }
            #[doc = concat!("Setter for `", $group, "::", stringify!($field), "`")]
            pub fn $set(&mut self, id: NodeId, v: $ty) {
                match &mut self.data[id.index()] {
                    $(NodeData::$k(d) => d.$field = v,)+
                    o => panic!("{} on non-{} {:?}", stringify!($set), $group, o.kind()),
                }
            }
        }
    };
}

group_field! {
    "AstNodeModule";
    [Class, ClassPackage, Iface, Module, NotFoundModule, Package, Primitive];
    node_module_dead, set_node_module_dead, dead: bool;
    node_module_mod_public, set_node_module_mod_public, mod_public: bool;
    node_module_verilator_lib, set_node_module_verilator_lib, verilator_lib: bool;
    node_module_level, set_node_module_level, level: i32;
}

group_field! {
    "AstNodeFTask";
    [Func, Let, Property, Sequence, Task];
    node_ftask_task_public, set_node_ftask_task_public, task_public: bool;
    node_ftask_class_method, set_node_ftask_class_method, class_method: bool;
    node_ftask_dpi_export, set_node_ftask_dpi_export, dpi_export: bool;
    node_ftask_dpi_import, set_node_ftask_dpi_import, dpi_import: bool;
    node_ftask_dpi_pure, set_node_ftask_dpi_pure, dpi_pure: bool;
    node_ftask_is_constructor, set_node_ftask_is_constructor, is_constructor: bool;
    node_ftask_keep_alive, set_node_ftask_keep_alive, keep_alive: bool;
    node_ftask_is_virtual, set_node_ftask_is_virtual, virtual_: bool;
}

group_field! {
    "AstNodeVarRef";
    [VarRef, VarXRef];
    node_var_ref_varp, set_node_var_ref_varp, varp: Option<NodeId>;
    node_var_ref_var_scopep, set_node_var_ref_var_scopep, var_scopep: Option<NodeId>;
    node_var_ref_class_or_packagep, set_node_var_ref_class_or_packagep, class_or_packagep: Option<NodeId>;
}

group_field! {
    "AstNodeFTaskRef";
    [FuncRef, MethodCall, New, TaskRef];
    node_ftask_ref_taskp, set_node_ftask_ref_taskp, taskp: Option<NodeId>;
    node_ftask_ref_class_or_packagep, set_node_ftask_ref_class_or_packagep, class_or_packagep: Option<NodeId>;
}

group_field! {
    "AstNodeCCall";
    [CCall, CMethodCall, CNew];
    node_c_call_funcp, set_node_c_call_funcp, funcp: Option<NodeId>;
}

group_field! {
    "AstNodeUOrStructDType";
    [StructDType, UnionDType];
    node_struct_packed, set_node_struct_packed, packed: bool;
    node_struct_class_or_packagep, set_node_struct_class_or_packagep, class_or_packagep: Option<NodeId>;
}

group_field! {
    "AstNodeDType";
    [
        AssocArrayDType, BasicDType, BracketArrayDType, CDType, ClassRefDType, ConstDType,
        ConstraintRefDType, CoverCrossDType, CoverpointDType, DefImplicitDType, DynArrayDType,
        EmptyQueueDType, EnumDType, IfaceGenericDType, IfaceRefDType, MemberDType,
        NBACommitQueueDType, PackArrayDType, ParamTypeDType, ParseTypeDType, QueueDType,
        RefDType, RequireDType, SampleQueueDType, StreamDType, StructDType, UnionDType,
        UnpackArrayDType, UnsizedArrayDType, VoidDType, WildcardArrayDType,
    ];
    node_dtype_generic, set_node_dtype_generic, generic: bool;
}

impl Ast {
    /// `AstNode::getChildDTypep()` (V3Ast.h:1056 and the overrides in V3AstNodeDType.h,
    /// V3AstNodeOther.h:2187/2534, V3AstNodeExpr.h:912/2090/2839): the `childDTypep`
    /// operand for the kinds that override it, `typeofp` (if a dtype) for `RefDType`.
    pub fn get_child_d_typep(&self, id: NodeId) -> Option<NodeId> {
        let k = self.kind(id);
        match k {
            NodeKind::PackArrayDType
            | NodeKind::UnpackArrayDType
            | NodeKind::AssocArrayDType
            | NodeKind::ConstDType
            | NodeKind::DefImplicitDType
            | NodeKind::DynArrayDType
            | NodeKind::EnumDType
            | NodeKind::MemberDType
            | NodeKind::ParamTypeDType
            | NodeKind::QueueDType
            | NodeKind::SampleQueueDType
            | NodeKind::UnsizedArrayDType
            | NodeKind::WildcardArrayDType
            | NodeKind::Typedef
            | NodeKind::Var
            | NodeKind::Cast
            | NodeKind::Pattern
            | NodeKind::ThisRef => {
                let n = Ast::op_index(k, "childDTypep")
                    .unwrap_or_else(|| panic!("{k:?} has no childDTypep"));
                self.op(id, n)
            }
            NodeKind::RefDType => self
                .op(id, Ast::op_index(k, "typeofp").expect("RefDType typeofp"))
                .filter(|t| self.kind(*t).is_node_d_type()),
            _ => None,
        }
    }

    /// `AstNodeDType::virtRefDTypep()`: the `refDTypep` link of the kinds that have one.
    pub fn virt_ref_d_typep(&self, id: NodeId) -> Option<NodeId> {
        let mut r = None;
        if self.kind(id).is_node_d_type() {
            self.data[id.index()].for_each_ptr(&mut |n, t| {
                if n == "refDTypep" {
                    r = Some(t);
                }
            });
        }
        r
    }

    /// `AstNodeDType::virtRefDType2p()`: the `keyDTypep` link of `AssocArrayDType`.
    pub fn virt_ref_d_type2p(&self, id: NodeId) -> Option<NodeId> {
        let mut r = None;
        if self.kind(id) == NodeKind::AssocArrayDType {
            self.data[id.index()].for_each_ptr(&mut |n, t| {
                if n == "keyDTypep" {
                    r = Some(t);
                }
            });
        }
        r
    }

    /// `AstNode::undead()` (V3Ast.h:1062): data types the netlist itself points to.
    pub fn undead(&self, id: NodeId) -> bool {
        matches!(
            self.kind(id),
            NodeKind::ConstraintRefDType
                | NodeKind::EmptyQueueDType
                | NodeKind::IfaceGenericDType
                | NodeKind::StreamDType
                | NodeKind::VoidDType
        )
    }
}

impl Ast {
    /// `AstNodeCoverDecl::perInstance()`
    pub fn node_cover_decl_per_instance(&self, id: NodeId) -> bool {
        match &self.data[id.index()] {
            NodeData::CoverOtherDecl(d) => d.per_instance,
            NodeData::CoverToggleDecl(d) => d.per_instance,
            o => panic!(
                "node_cover_decl_per_instance on non-AstNodeCoverDecl {:?}",
                o.kind()
            ),
        }
    }
    /// `AstNodeCoverDecl::hier()`
    pub fn node_cover_decl_hier(&self, id: NodeId) -> &str {
        match &self.data[id.index()] {
            NodeData::CoverOtherDecl(d) => &d.hier,
            NodeData::CoverToggleDecl(d) => &d.hier,
            o => panic!(
                "node_cover_decl_hier on non-AstNodeCoverDecl {:?}",
                o.kind()
            ),
        }
    }
    /// `AstNodeCoverDecl::hier(const string&)`
    pub fn set_node_cover_decl_hier(&mut self, id: NodeId, hier: String) {
        match &mut self.data[id.index()] {
            NodeData::CoverOtherDecl(d) => d.hier = hier,
            NodeData::CoverToggleDecl(d) => d.hier = hier,
            o => panic!(
                "set_node_cover_decl_hier on non-AstNodeCoverDecl {:?}",
                o.kind()
            ),
        }
    }
}

impl Ast {
    /// `AstNodeModule::origName()`
    pub fn node_module_orig_name(&self, id: NodeId) -> &str {
        match &self.data[id.index()] {
            NodeData::Class(d) => &d.orig_name,
            NodeData::ClassPackage(d) => &d.orig_name,
            NodeData::Iface(d) => &d.orig_name,
            NodeData::Module(d) => &d.orig_name,
            NodeData::NotFoundModule(d) => &d.orig_name,
            NodeData::Package(d) => &d.orig_name,
            NodeData::Primitive(d) => &d.orig_name,
            o => panic!("node_module_orig_name on non-AstNodeModule {:?}", o.kind()),
        }
    }
}
