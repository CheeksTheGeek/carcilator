// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Type mapping from CIR types to generated Rust types.

use crate::GenError;
use carc_ir::{ConstBits, Type, TypeId, TypeTable};

pub(crate) type Res<T> = Result<T, GenError>;

thread_local! {
    /// `Design::x_initial` of the design being emitted: four-state storage starts as X, not 0.
    static X_INIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    /// `--x-initial-edge` of the design being emitted: every sensitivity fires once at time 0.
    static X_INIT_EDGE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Record the initial-value rules of the design about to be emitted (`design::emit`).
pub(crate) fn set_x_init(x: bool, edge: bool) {
    X_INIT.set(x);
    X_INIT_EDGE.set(edge);
}

/// Does every sensitivity fire once at time 0 (`--x-initial-edge`)?
pub(crate) fn x_init_edge() -> bool {
    X_INIT_EDGE.get()
}

/// Do four-state variables nothing wrote start as X (LRM 6.8)?
pub(crate) fn x_init() -> bool {
    X_INIT.get()
}

/// Report a construct the native generator does not emit yet.
pub(crate) fn unsup<T>(msg: impl Into<String>) -> Res<T> {
    let msg = msg.into();
    // `CARC_UNSUP_BT=<text>[|<text>..]`: print the call stack of every refusal whose message holds one of the texts
    // (a debugging aid: which emitter path refused a construct)
    if let Some(pat) = std::env::var_os("CARC_UNSUP_BT")
        && pat.to_string_lossy().split('|').any(|p| msg.contains(p))
    {
        eprintln!(
            "unsupported: {msg}\n{}",
            std::backtrace::Backtrace::force_capture()
        );
    }
    Err(GenError::Unsupported(msg))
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
    /// A `Value` (`carcilator_rt::native::dynv`): class handles, queues, dynamic and
    /// associative arrays, unpacked structs, named events, whole unpacked arrays.
    Dyn,
    /// No value.
    Void,
}

impl Rt {
    /// The Rust type of a value of this representation.
    pub(crate) fn rust(self) -> &'static str {
        match self {
            Rt::Bits { .. } => "BitVec",
            Rt::Real => "f64",
            Rt::Str => "Vec<u8>",
            Rt::Dyn => "Value",
            Rt::Void => "()",
        }
    }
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
        _ => Ok(Rt::Dyn),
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
        let init = if i.four_state && x_init() {
            format!("BitVec::all_x({})", i.width)
        } else {
            format!("BitVec::zero({})", i.width)
        };
        return Ok(("BitVec".into(), init));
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
        Type::Struct { .. }
        | Type::Union { .. }
        | Type::Dynamic { .. }
        | Type::Queue { .. }
        | Type::Assoc { .. }
        | Type::Event
        | Type::Chandle
        | Type::Class(_)
        | Type::Null => Ok(("Value".into(), dflt(t, ty, x_init()))),
        other => unsup(format!("storage of type {other:?}")),
    }
}

/// Is a variable of this type stored as a `Value` (rather than a `BitVec`, `f64`, `Vec<u8>` or
/// a `Vec` of those)?
pub(crate) fn is_val(t: &TypeTable, ty: TypeId) -> bool {
    t.bits_info(ty).is_none()
        && matches!(
            t.get(ty),
            Type::Struct { .. }
                | Type::Union { .. }
                | Type::Dynamic { .. }
                | Type::Queue { .. }
                | Type::Assoc { .. }
                | Type::Event
                | Type::Chandle
                | Type::Class(_)
                | Type::Null
        )
}

/// Rust expression of `carc-interp`'s `default_value` for a type. `x` selects the all-X value of
/// four-state vectors (`unknown_value`: what an out-of-range read yields); otherwise zero, the
/// initial value of generated storage.
pub(crate) fn dflt(t: &TypeTable, ty: TypeId, x: bool) -> String {
    if let Some(i) = t.bits_info(ty) {
        return if i.four_state && x {
            format!("Value::Bits(BitVec::all_x({}))", i.width)
        } else {
            format!("Value::Bits(BitVec::zero({}))", i.width)
        };
    }
    match t.get(ty) {
        Type::Real(_) => "Value::Real(0.0)".into(),
        Type::String => "Value::Str(Vec::new())".into(),
        Type::Event => "Value::Event { count: 0, time: 0 }".into(),
        Type::Unpacked { elem, range } => {
            format!("Value::Array(vec![{}; {}])", dflt(t, *elem, x), range.len())
        }
        Type::Struct { fields } | Type::Union { fields } => format!(
            "Value::Array(vec![{}])",
            fields
                .iter()
                .map(|f| dflt(t, f.1, x))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Type::Dynamic { .. } | Type::Queue { .. } => "Value::Array(Vec::new())".into(),
        Type::Assoc { .. } => "Value::Map(Default::default())".into(),
        Type::Chandle => "Value::Bits(BitVec::zero(64))".into(),
        Type::Class(_) | Type::Null => "Value::Handle(None)".into(),
        _ => "Value::Void".into(),
    }
}
