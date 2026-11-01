// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Places: addressable storage (spec section 4.1).

use crate::body::{LocalId, ValueId};
use crate::design::{PkgId, VarId};
use crate::types::FieldId;

/// Direction of a part-select as written (`[a:b]`, `[a+:w]`, `[a-:w]`).
///
/// The `lsb` operand of `Slice` is already the zero-based bit offset from the LSB, whatever the
/// written form; the direction is kept for printing and tracing.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SliceDir {
    /// Constant bounds `[msb:lsb]`.
    Fixed,
    /// `[base +: width]`.
    Up,
    /// `[base -: width]`.
    Down,
}

/// Where a hierarchical path starts.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum HierRoot {
    /// `up` instances above the instance that executes the body (0 = the instance itself).
    Up(u32),
    /// The `n`th element of `Design::tops`.
    Top(u32),
}

/// A resolved instance path: a root and then child indices (`Instance::children` positions).
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
pub struct HierPath {
    /// Starting point.
    pub root: HierRoot,
    /// Child positions from the root downwards.
    pub steps: Vec<u32>,
}

impl HierPath {
    /// The executing instance itself.
    pub fn here() -> Self {
        HierPath {
            root: HierRoot::Up(0),
            steps: vec![],
        }
    }
    /// A child of the executing instance.
    pub fn child(idx: u32) -> Self {
        HierPath {
            root: HierRoot::Up(0),
            steps: vec![idx],
        }
    }
}

/// A variable of another instance: used by `PortBinding::Alias`.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
pub struct HierPlace {
    /// Instance path (relative to the instance that owns the binding, i.e. the parent).
    pub path: HierPath,
    /// Variable in that instance's definition.
    pub var: VarId,
    /// A constant bit range `(lsb, width)` of that variable: the port is a name for those bits
    /// only (`.io(bus[3])`, `.io(bus[5:4])`); `None`: the whole variable.
    pub sel: Option<(u32, u32)>,
}

/// An addressable location.
///
/// Index conventions: `Index` on an `Unpacked`/`Queue`/`Dynamic`/`Assoc` base takes the declared SV
/// index; on a packed array view it takes the declared index of the packed dimension; on a plain
/// `Bits` base it is a zero-based bit offset from the LSB. `Slice` always takes a zero-based offset.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Place {
    /// This definition's storage.
    Var(VarId),
    /// Body-local storage.
    Local(LocalId),
    /// Cross-module reference.
    Hier(HierPath, VarId),
    /// Package variable.
    Pkg(PkgId, VarId),
    /// Field of a class object.
    ClassField(ValueId, FieldId),
    /// Static property of a class: `(class, index into Class::statics)`.
    ClassStatic(crate::types::ClassId, u32),
    /// Unpacked element, or packed dimension / bit select.
    Index(Box<Place>, ValueId),
    /// Part-select with a variable LSB offset and constant width.
    Slice(Box<Place>, ValueId, u32, SliceDir),
    /// Struct/union member (by position).
    Field(Box<Place>, u32),
    /// `{a, b} = ...` lvalue concatenation (first element is most significant).
    Concat(Vec<Place>),
}

impl Place {
    /// Values this place computes its address from.
    pub fn values(&self, f: &mut impl FnMut(ValueId)) {
        match self {
            Place::Var(_)
            | Place::Local(_)
            | Place::Hier(..)
            | Place::Pkg(..)
            | Place::ClassStatic(..) => {}
            Place::ClassField(v, _) => f(*v),
            Place::Index(b, v) => {
                b.values(f);
                f(*v);
            }
            Place::Slice(b, v, _, _) => {
                b.values(f);
                f(*v);
            }
            Place::Field(b, _) => b.values(f),
            Place::Concat(ps) => ps.iter().for_each(|p| p.values(f)),
        }
    }
    /// Mutable visitor over the values this place computes its address from.
    pub fn values_mut(&mut self, f: &mut impl FnMut(&mut ValueId)) {
        match self {
            Place::Var(_)
            | Place::Local(_)
            | Place::Hier(..)
            | Place::Pkg(..)
            | Place::ClassStatic(..) => {}
            Place::ClassField(v, _) => f(v),
            Place::Index(b, v) => {
                b.values_mut(f);
                f(v);
            }
            Place::Slice(b, v, _, _) => {
                b.values_mut(f);
                f(v);
            }
            Place::Field(b, _) => b.values_mut(f),
            Place::Concat(ps) => ps.iter_mut().for_each(|p| p.values_mut(f)),
        }
    }
    /// The innermost base place (through `Index`/`Slice`/`Field`); `None` for `Concat`.
    pub fn root(&self) -> Option<&Place> {
        match self {
            Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => b.root(),
            Place::Concat(_) => None,
            p => Some(p),
        }
    }
}
