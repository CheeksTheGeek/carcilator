// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Accessors mirroring `AstNode` / `AstNodeModule` methods that are shared by several
//! node kinds, whose payload structs are distinct generated types (V3Ast.h `name()`,
//! V3AstNodeOther.h:319 `AstNodeModule`).

use crate::{Ast, NodeData, NodeId, NodeKind, VLifetime, VTimescale};

macro_rules! node_module_field {
    ($($get:ident, $set:ident, $field:ident: $ty:ty;)+) => {
        impl Ast {
            $(
                #[doc = concat!("`AstNodeModule::", stringify!($field), "`")]
                pub fn $get(&self, id: NodeId) -> $ty {
                    match self.kind(id) {
                        NodeKind::Class => self.class_data(id).$field.clone(),
                        NodeKind::ClassPackage => self.class_package_data(id).$field.clone(),
                        NodeKind::Iface => self.iface_data(id).$field.clone(),
                        NodeKind::Module => self.module_data(id).$field.clone(),
                        NodeKind::NotFoundModule => self.not_found_module_data(id).$field.clone(),
                        NodeKind::Package => self.package_data(id).$field.clone(),
                        NodeKind::Primitive => self.primitive_data(id).$field.clone(),
                        k => panic!("{} on non-NodeModule {:?}", stringify!($get), k),
                    }
                }
                #[doc = concat!("Setter for `AstNodeModule::", stringify!($field), "`")]
                pub fn $set(&mut self, id: NodeId, v: $ty) {
                    match self.kind(id) {
                        NodeKind::Class => self.class_data_mut(id).$field = v,
                        NodeKind::ClassPackage => self.class_package_data_mut(id).$field = v,
                        NodeKind::Iface => self.iface_data_mut(id).$field = v,
                        NodeKind::Module => self.module_data_mut(id).$field = v,
                        NodeKind::NotFoundModule => self.not_found_module_data_mut(id).$field = v,
                        NodeKind::Package => self.package_data_mut(id).$field = v,
                        NodeKind::Primitive => self.primitive_data_mut(id).$field = v,
                        k => panic!("{} on non-NodeModule {:?}", stringify!($set), k),
                    }
                }
            )+
        }
    };
}

node_module_field! {
    module_orig_name, set_module_orig_name, orig_name: String;
    module_libname, set_module_libname, libname: String;
    module_some_instance_name, set_module_some_instance_name, some_instance_name: String;
    module_depth, set_module_depth, depth: i32;
    module_level, set_module_level, level: i32;
    module_lifetime, set_module_lifetime, lifetime: VLifetime;
    module_timeunit, set_module_timeunit, timeunit: VTimescale;
    mod_public, set_mod_public, mod_public: bool;
    module_verilator_lib, set_module_verilator_lib, verilator_lib: bool;
    mod_trace, set_mod_trace, mod_trace: bool;
    module_dead, set_module_dead, dead: bool;
    module_recursive, set_module_recursive, recursive: bool;
    module_hier_block, set_module_hier_block, hier_block: bool;
    module_parameterized_template, set_module_parameterized_template, parameterized_template: bool;
}

impl Ast {
    /// `AstNode::name()` for kinds that carry a `name` member; panics otherwise.
    pub fn name(&self, id: NodeId) -> &str {
        // V3AstInlines.h:197 AstVarRef::name(): `varp() ? varp()->name() : nameThis()`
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

    /// The payload enum of `id`.
    pub fn node_data(&self, id: NodeId) -> &NodeData {
        &self.data[id.index()]
    }
}
