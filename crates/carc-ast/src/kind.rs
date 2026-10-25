// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Generated `NodeKind` / `Group` enums, range predicates and static node tables.
//!
//! Everything here is emitted by `build.rs` from `nodes.spec`; see that file for
//! the ordering rule (Verilator astgen `Node.complete()`).
#![allow(clippy::all, missing_docs)]

/// How an op slot (or `ptr` link) is populated.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arity {
    /// The class has no such slot.
    Unused,
    /// Exactly one child (`Ast*`).
    Required,
    /// Zero or one child (`Optional[Ast*]`).
    Optional,
    /// The slot heads a `next`-linked list (`List[Ast*]`).
    List,
}

/// A `@astgen ptr` non-owning link.
#[derive(Clone, Copy, Debug)]
pub struct PtrInfo {
    pub name: &'static str,
    pub arity: Arity,
    /// Target class, or `A|B` for several legal classes.
    pub ty: &'static str,
}

/// A payload member (`m_name`) of a node class.
#[derive(Clone, Copy, Debug)]
pub struct FieldInfo {
    pub name: &'static str,
    pub rust_type: &'static str,
    /// The C++ declaration type, bit width included (`bool : 1`).
    pub cpp_type: &'static str,
}

/// Static description of one concrete kind. Slots, ptrs and fields are the
/// effective ones, i.e. inherited members come first.
#[derive(Clone, Copy, Debug)]
pub struct NodeInfo {
    pub name: &'static str,
    pub kind: NodeKind,
    pub parent: Group,
    /// V3AstNode*.h header and 1-based line of the C++ class declaration.
    pub header: &'static str,
    pub line: u32,
    pub op_arity: [Arity; 4],
    /// Accessor name per slot, after derived-class `alias` renames.
    pub op_names: [&'static str; 4],
    /// Legal child classes per slot (`A` or `A|B`); empty for unused slots.
    pub op_types: [&'static str; 4],
    pub ptrs: &'static [PtrInfo],
    pub fields: &'static [FieldInfo],
    pub make_dfg_vertex: bool,
}

/// Static description of one abstract class.
#[derive(Clone, Copy, Debug)]
pub struct GroupInfo {
    pub name: &'static str,
    pub group: Group,
    pub parent: Option<Group>,
    /// First and last `NodeKind` id (inclusive) of the group's leaf range.
    pub first: u16,
    pub last: u16,
    pub header: &'static str,
    pub line: u32,
    pub op_arity: [Arity; 4],
    pub op_names: [&'static str; 4],
    pub op_types: [&'static str; 4],
}

include!(concat!(env!("OUT_DIR"), "/kind_gen.rs"));
