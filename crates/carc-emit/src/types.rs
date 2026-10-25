// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Rust types for AST data types (the analogue of `EmitCBase::cType` / `emitIQW`).
//!
//! Storage follows `width`: CData=u8, SData=u16, IData=u32, QData=u64, wider values are
//! `[u32; N]` (`VlWide<N>`'s `EData` words). One-bit values are `u8` in storage; `Ty::Bool`
//! only ever describes the result of a comparison or a `bool` function.

use carc_ast::{Ast, NodeId, NodeKind, VBasicDTypeKwd};

/// A Rust type of generated code.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Ty {
    Bool,
    U8,
    U16,
    U32,
    U64,
    /// `[u32; N]`
    Wide(usize),
    F64,
    Str,
    /// `VlDelayScheduler`
    Sched,
    /// `VlTriggerScheduler`
    TrigSched,
    Void,
    /// Unpacked array `[T; N]`
    Arr(Box<Ty>, usize),
}

impl Ty {
    /// The Rust spelling.
    pub fn rust(&self) -> String {
        match self {
            Ty::Bool => "bool".into(),
            Ty::U8 => "u8".into(),
            Ty::U16 => "u16".into(),
            Ty::U32 => "u32".into(),
            Ty::U64 => "u64".into(),
            Ty::Wide(n) => format!("[u32; {n}]"),
            Ty::F64 => "f64".into(),
            Ty::Str => "String".into(),
            Ty::Sched => "timing::DelayScheduler".into(),
            Ty::TrigSched => "timing::TriggerScheduler".into(),
            Ty::Void => "()".into(),
            Ty::Arr(e, n) => format!("[{}; {n}]", e.rust()),
        }
    }

    /// An all-zero value (arrays of non-`Copy` elements use `std::array::from_fn`).
    pub fn zero(&self) -> String {
        match self {
            Ty::Bool => "false".into(),
            Ty::U8 => "0u8".into(),
            Ty::U16 => "0u16".into(),
            Ty::U32 => "0u32".into(),
            Ty::U64 => "0u64".into(),
            Ty::Wide(n) => format!("[0u32; {n}]"),
            Ty::F64 => "0.0f64".into(),
            Ty::Str => "String::new()".into(),
            Ty::Sched => "timing::DelayScheduler::new()".into(),
            Ty::TrigSched => "timing::TriggerScheduler::new()".into(),
            Ty::Void => "()".into(),
            Ty::Arr(e, n) => {
                if e.is_copy() {
                    format!("[{}; {n}]", e.zero())
                } else {
                    format!("std::array::from_fn::<_, {n}, _>(|_| {})", e.zero())
                }
            }
        }
    }

    /// Plain machine integer (not `Bool`).
    pub fn is_int(&self) -> bool {
        matches!(self, Ty::U8 | Ty::U16 | Ty::U32 | Ty::U64)
    }

    /// `Copy` in Rust.
    pub fn is_copy(&self) -> bool {
        match self {
            Ty::Str | Ty::Sched | Ty::TrigSched => false,
            Ty::Arr(e, _) => e.is_copy(),
            _ => true,
        }
    }
}

/// Storage type for a width (`VL_*DATASIZE` classes).
pub fn ty_of_width(w: i32) -> Ty {
    match w {
        i32::MIN..=8 => Ty::U8,
        9..=16 => Ty::U16,
        17..=32 => Ty::U32,
        33..=64 => Ty::U64,
        _ => Ty::Wide(((w + 31) / 32) as usize),
    }
}

/// Follow `Ref`/`Enum` dtypes to the underlying one (`skipRefp`).
pub fn skip_refp(ast: &Ast, mut dt: NodeId) -> NodeId {
    loop {
        match ast.kind(dt) {
            NodeKind::RefDType => match ast.ref_d_type_data(dt).ref_d_typep {
                Some(n) => dt = n,
                None => return dt,
            },
            NodeKind::EnumDType => match ast.enum_d_type_data(dt).ref_d_typep {
                Some(n) => dt = n,
                None => return dt,
            },
            _ => return dt,
        }
    }
}

/// `(width, widthMin)` of a dtype node.
pub fn dtype_widths(ast: &Ast, dt: NodeId) -> (i32, i32) {
    let dt = skip_refp(ast, dt);
    match ast.kind(dt) {
        NodeKind::BasicDType => {
            let d = ast.basic_d_type_data(dt);
            (d.width, d.width_min)
        }
        NodeKind::UnpackArrayDType => {
            let d = ast.unpack_array_d_type_data(dt);
            (d.width, d.width_min)
        }
        _ => (0, 0),
    }
}

/// Number of elements of an unpacked array dtype (`|left-right|+1` of its RANGE).
pub fn array_len(ast: &Ast, dt: NodeId) -> usize {
    if let Some(r) = ast.op2p(dt) {
        if let (Some(l), Some(h)) = (ast.op1p(r), ast.op2p(r)) {
            if ast.kind(l) == NodeKind::Const && ast.kind(h) == NodeKind::Const {
                let a = i64::from(ast.const_data(l).num.to_uint() as i32);
                let b = i64::from(ast.const_data(h).num.to_uint() as i32);
                return ((a - b).abs() + 1) as usize;
            }
        }
    }
    1
}

/// Storage type of a dtype node.
pub fn ty_of_dtype(ast: &Ast, dt: Option<NodeId>) -> Ty {
    let Some(dt) = dt else { return Ty::U32 };
    let dt = skip_refp(ast, dt);
    match ast.kind(dt) {
        NodeKind::BasicDType => {
            let d = ast.basic_d_type_data(dt);
            match d.keyword {
                VBasicDTypeKwd::DELAY_SCHEDULER => Ty::Sched,
                VBasicDTypeKwd::TRIGGER_SCHEDULER => Ty::TrigSched,
                VBasicDTypeKwd::DOUBLE => Ty::F64,
                VBasicDTypeKwd::STRING => Ty::Str,
                _ => ty_of_width(d.width.max(1)),
            }
        }
        NodeKind::UnpackArrayDType => {
            let d = ast.unpack_array_d_type_data(dt);
            Ty::Arr(
                Box::new(ty_of_dtype(ast, d.ref_d_typep)),
                array_len(ast, dt),
            )
        }
        NodeKind::VoidDType => Ty::Void,
        _ => Ty::U32,
    }
}

/// Rust keywords that cannot be used as identifiers.
const KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "else", "enum", "extern", "false", "fn", "for", "if",
    "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "static",
    "struct", "trait", "true", "type", "unsafe", "use", "where", "while", "async", "await", "dyn",
    "abstract", "become", "box", "do", "final", "macro", "override", "priv", "typeof", "unsized",
    "virtual", "yield", "try", "gen",
];

/// A legal Rust identifier for a Verilator name.
pub fn ident(name: &str) -> String {
    if matches!(name, "self" | "Self" | "super" | "crate") || name.is_empty() {
        return format!("{name}_");
    }
    if KEYWORDS.contains(&name) {
        return format!("r#{name}");
    }
    name.to_string()
}
