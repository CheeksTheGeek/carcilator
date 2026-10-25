// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! slang types and constants to CIR types and constants.
//!
//! slang is authoritative for widths, signedness and four-stateness (`docs/lane-rules.md` 2), so
//! this module only maps: every integral type (packed arrays, packed structs, enums, `int`, ...)
//! becomes a plain `Bits` type with no view. Packed element and field offsets are computed here at
//! elaboration (see `expr.rs`), which keeps the interpreter's packed-view logic out of the path.

use carc_ir::{Const, ConstBits, Range, TypeId, TypeTable};
use sv_lang::{ConstantValue, SVInt, Type};

/// Map a slang type to a CIR type. `Err` carries the construct name for `%Error-UNSUPPORTED`.
pub(crate) fn lower_type(types: &mut TypeTable, t: &Type<'_>) -> Result<TypeId, String> {
    let t = t.canonical();
    if t.is_floating() {
        return Ok(types.real());
    }
    if t.is_string() {
        return Ok(types.string());
    }
    if t.is_event() {
        return Ok(types.event());
    }
    if t.is_void() {
        return Ok(types.void());
    }
    if t.is_integral() {
        let w = t.bit_width();
        if w == 0 || w > u64::from(u32::MAX) {
            return Err(format!("integral type of width {w}"));
        }
        return Ok(types.bits(w as u32, t.is_signed(), t.is_four_state()));
    }
    if t.is_unpacked_array() {
        if t.is_dynamically_sized_array() || t.is_queue() || t.is_associative_array() {
            return Err("dynamic array, queue or associative array".into());
        }
        let Some(el) = t.element_type() else {
            return Err("unpacked array without element type".into());
        };
        let elem = lower_type(types, &el)?;
        let r = t.fixed_unpacked_array_range();
        return Ok(types.unpacked(
            elem,
            Range {
                left: r.left,
                right: r.right,
            },
        ));
    }
    Err(format!("type '{}'", t.to_sv_string()))
}

/// A zero value of `ty` (used after an error so lowering can go on).
pub(crate) fn zero_const(types: &TypeTable, ty: TypeId) -> Const {
    use carc_ir::Type as T;
    match types.get(ty) {
        T::Bits { width, .. } => Const::Bits(ConstBits::zero(*width)),
        T::Real(_) => Const::Real(0.0),
        T::String => Const::Str(String::new()),
        _ => Const::Bits(ConstBits::zero(1)),
    }
}

/// An SVInt as `ConstBits` (value plane, unknown plane: `x = (0,1)`, `z = (1,1)`).
pub(crate) fn svint_bits(sv: &SVInt) -> ConstBits {
    let w = sv.bit_width();
    let mut c = ConstBits::zero(w);
    c.signed = sv.is_signed();
    if !sv.has_unknown()
        && w <= 64
        && let Some(v) = sv.as_u64()
    {
        c.value[0] = v;
        c.normalize();
        return c;
    }
    for (i, b) in sv.bits().iter().enumerate() {
        let (v, u) = match b {
            sv_lang::Bit::Zero => (false, false),
            sv_lang::Bit::One => (true, false),
            sv_lang::Bit::X => (false, true),
            sv_lang::Bit::Z => (true, true),
        };
        if v {
            c.value[i / 64] |= 1u64 << (i % 64);
        }
        if u {
            c.unknown[i / 64] |= 1u64 << (i % 64);
        }
    }
    c
}

/// A slang constant as a CIR constant of the (already lowered) slang type `t`, or `None` when the
/// shapes disagree (the caller then lowers the expression instead).
pub(crate) fn const_of(cv: &ConstantValue, t: &Type<'_>) -> Option<Const> {
    let t = t.canonical();
    if t.is_floating() {
        return cv.as_f64().map(Const::Real);
    }
    if t.is_string() {
        return cv.as_str().map(|s| Const::Str(s.to_string()));
    }
    if t.is_integral() {
        let sv = cv.as_integer()?;
        if u64::from(sv.bit_width()) != t.bit_width() {
            return None;
        }
        let mut c = svint_bits(sv);
        c.signed = t.is_signed();
        return Some(Const::Bits(c));
    }
    None
}

/// Merge the types a worker added to its copy of the table (ids `>= seed`) into `main`; returns
/// the remap for those ids (`map[id - seed]`).
pub(crate) fn merge_types(main: &mut TypeTable, worker: &TypeTable, seed: usize) -> Vec<TypeId> {
    use carc_ir::{Idx, Type as T};
    let mut map: Vec<TypeId> = Vec::new();
    let fix = |t: TypeId, map: &[TypeId]| -> TypeId {
        if t.index() < seed {
            t
        } else {
            map[t.index() - seed]
        }
    };
    for (id, ty) in worker.iter_enumerated() {
        if id.index() < seed {
            continue;
        }
        let ty = match ty.clone() {
            T::Unpacked { elem, range } => T::Unpacked {
                elem: fix(elem, &map),
                range,
            },
            T::Dynamic { elem } => T::Dynamic {
                elem: fix(elem, &map),
            },
            T::Queue { elem, bound } => T::Queue {
                elem: fix(elem, &map),
                bound,
            },
            other => other,
        };
        map.push(main.intern(ty));
    }
    map
}
