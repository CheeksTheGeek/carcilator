// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Type mapping from CIR types to generated Rust types.

use crate::GenError;
use carc_ir::{ConstBits, Type, TypeId, TypeTable};

pub(crate) type Res<T> = Result<T, GenError>;

/// Report a construct the native generator does not emit yet.
pub(crate) fn unsup<T>(msg: impl Into<String>) -> Res<T> {
    Err(GenError::Unsupported(msg.into()))
}

/// How a value of a CIR type is represented in generated code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rt {
    /// A `BitVec` of this shape.
    Bits { w: u32, signed: bool, four: bool },
    /// An `f64`.
    Real,
    /// A `Vec<u8>` string.
    Str,
    /// No value.
    Void,
}

pub(crate) fn rt(t: &TypeTable, ty: TypeId) -> Res<Rt> {
    if let Some(i) = t.bits_info(ty) {
        return Ok(Rt::Bits {
            w: i.width,
            signed: i.signed,
            four: i.four_state,
        });
    }
    match t.get(ty) {
        Type::Real(_) => Ok(Rt::Real),
        Type::String => Ok(Rt::Str),
        Type::Void => Ok(Rt::Void),
        other => unsup(format!("value of type {other:?}")),
    }
}

/// Rust expression building the `BitVec` of a constant (planes exactly as stored).
pub(crate) fn bits_expr(c: &ConstBits) -> String {
    let f = |p: &[u64]| {
        p.iter()
            .map(|x| format!("{x:#x}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "BitVec::from_planes({}, &[{}], &[{}])",
        c.width,
        f(&c.value),
        f(&c.unknown)
    )
}

/// Rust type and default-value expression of a storage type (a variable or local).
pub(crate) fn storage(t: &TypeTable, ty: TypeId) -> Res<(String, String)> {
    if let Some(i) = t.bits_info(ty) {
        return Ok(("BitVec".into(), format!("BitVec::zero({})", i.width)));
    }
    match t.get(ty) {
        Type::Real(_) => Ok(("f64".into(), "0.0f64".into())),
        Type::String => Ok(("Vec<u8>".into(), "Vec::new()".into())),
        Type::Unpacked { elem, range } => {
            let (ety, edef) = storage(t, *elem)?;
            Ok((
                format!("Vec<{ety}>"),
                format!("vec![{edef}; {}]", range.len()),
            ))
        }
        other => unsup(format!("storage of type {other:?}")),
    }
}
