// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Runtime values and storage locations.

use crate::bitvec::{Bit, BitVec};
use carc_ir::{ClassId, Const, Type, TypeId, TypeTable};
use std::cell::RefCell;
use std::rc::Rc;

/// A runtime value. Signedness is not stored: it comes from the static type of the producer.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// No value (statements, void calls).
    Void,
    /// A packed four-state vector.
    Bits(BitVec),
    /// `real` / `shortreal` / `realtime`.
    Real(f64),
    /// SystemVerilog `string` (bytes).
    Str(Vec<u8>),
    /// A named event: number of triggers so far and the time of the last one.
    Event { count: u64, time: u64 },
    /// Unpacked array or unpacked struct members.
    Array(Vec<Value>),
    /// A class handle (`None` is `null`). Reference counted: the object lives while any handle does.
    Handle(Option<Rc<Object>>),
}

/// A class instance. The field storage is shared with `Loc` roots so that places inside the object
/// resolve like any local storage.
pub struct Object {
    pub class: ClassId,
    pub fields: Rc<RefCell<Vec<Value>>>,
}

impl PartialEq for Object {
    fn eq(&self, o: &Object) -> bool {
        Rc::ptr_eq(&self.fields, &o.fields)
    }
}

impl std::fmt::Debug for Object {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "object({})", self.class)
    }
}

impl Value {
    /// One-bit value.
    pub fn bit(b: Bit) -> Value {
        Value::Bits(BitVec::splat(1, b))
    }
    /// Unsigned 32/64-bit helper.
    pub fn u(w: u32, v: u64) -> Value {
        Value::Bits(BitVec::from_u64(w, v))
    }
    /// The bit vector, or an error.
    pub fn bits(&self) -> Result<&BitVec, String> {
        match self {
            Value::Bits(b) => Ok(b),
            o => Err(format!("expected a bit vector, found {o:?}")),
        }
    }
    /// The real, or an error.
    pub fn real(&self) -> Result<f64, String> {
        match self {
            Value::Real(r) => Ok(*r),
            o => Err(format!("expected a real, found {o:?}")),
        }
    }
    /// Bytes of a string value (a bit vector is rendered as characters).
    pub fn string_bytes(&self) -> Vec<u8> {
        match self {
            Value::Str(s) => s.clone(),
            Value::Bits(b) => bits_to_string(b),
            _ => Vec::new(),
        }
    }
}

/// Characters of an integral value, MSB first, dropping leading NULs.
pub fn bits_to_string(b: &BitVec) -> Vec<u8> {
    let n = b.width().div_ceil(8);
    let mut out = Vec::new();
    for i in (0..n).rev() {
        let byte = b.sel(i as i64 * 8, 8).low_u64() as u8;
        if byte != 0 || !out.is_empty() {
            out.push(byte);
        }
    }
    out
}

/// What `--x-initial` (and 4-state default initialisation) does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum XInitial {
    /// IEEE: four-state variables start as X.
    #[default]
    X,
    /// Start as 0 (Verilator's default `--x-initial unique` with `+verilator+rand+reset+0`).
    Zero,
}

/// The default (uninitialised) value of a type.
pub fn default_value(types: &TypeTable, ty: TypeId, xi: XInitial) -> Value {
    match types.get(ty) {
        Type::Bits {
            width, four_state, ..
        } => {
            if *four_state && xi == XInitial::X {
                Value::Bits(BitVec::all_x(*width))
            } else {
                Value::Bits(BitVec::zero(*width))
            }
        }
        Type::Enum { base, .. } => default_value(types, *base, xi),
        Type::Real(_) => Value::Real(0.0),
        Type::String => Value::Str(Vec::new()),
        Type::Event => Value::Event { count: 0, time: 0 },
        Type::Unpacked { elem, range } => {
            Value::Array(vec![default_value(types, *elem, xi); range.len() as usize])
        }
        Type::Struct { fields } | Type::Union { fields } => Value::Array(
            fields
                .iter()
                .map(|f| default_value(types, f.1, xi))
                .collect(),
        ),
        Type::Dynamic { .. } | Type::Queue { .. } | Type::Assoc { .. } => Value::Array(Vec::new()),
        Type::Class(_) | Type::Null => Value::Handle(None),
        _ => Value::Void,
    }
}

/// The all-X (or all-0 for two-state) value of a type: what an out-of-range read yields.
pub fn unknown_value(types: &TypeTable, ty: TypeId) -> Value {
    default_value(types, ty, XInitial::X)
}

/// Convert a constant.
pub fn from_const(c: &Const) -> Value {
    match c {
        Const::Bits(b) => Value::Bits(BitVec::from_const(b)),
        Const::Real(r) => Value::Real(*r),
        Const::Str(s) => Value::Str(s.as_bytes().to_vec()),
        Const::Null => Value::Handle(None),
        Const::Aggregate(v) => Value::Array(v.iter().map(from_const).collect()),
    }
}

/// Fit a value to a stored type: width, and two-state types lose X/Z.
pub fn coerce_bits(mut b: BitVec, width: u32, four_state: bool) -> BitVec {
    if b.width() != width {
        b = b.resize(width);
    }
    if !four_state && b.has_unknown() {
        let (v, u) = (b.val_plane().to_vec(), b.unk_plane().to_vec());
        let v: Vec<u64> = v.iter().zip(&u).map(|(v, u)| v & !u).collect();
        b = BitVec::from_planes(width, &v, &vec![0; u.len()]);
    }
    b
}

/// Fit a value to a declared type.
pub fn coerce(types: &TypeTable, ty: TypeId, v: Value) -> Value {
    match (types.bits_info(ty), v) {
        (Some(i), Value::Bits(b)) => Value::Bits(coerce_bits(b, i.width, i.four_state)),
        (_, v) => v,
    }
}

/// Where a location lives.
#[derive(Clone, Debug)]
pub enum Root {
    /// A global cell.
    Cell(usize),
    /// A slot of a frame's local storage.
    Local(Rc<RefCell<Vec<Value>>>, usize),
}

/// One step into a composite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Array element / struct member.
    Elem(usize),
    /// Bit range `[lsb +: width]` of a packed value.
    Bits(i64, u32),
}

/// A resolved place.
#[derive(Clone, Debug)]
pub struct Loc {
    pub root: Root,
    pub steps: Vec<Step>,
}

/// Read through the steps.
pub fn get_steps(v: &Value, steps: &[Step]) -> Option<Value> {
    let Some((s, rest)) = steps.split_first() else {
        return Some(v.clone());
    };
    match (s, v) {
        (Step::Elem(i), Value::Handle(Some(o))) => get_steps(o.fields.borrow().get(*i)?, rest),
        (Step::Elem(i), Value::Array(a)) => get_steps(a.get(*i)?, rest),
        (Step::Bits(l, w), Value::Bits(b)) => {
            let sel = Value::Bits(b.sel(*l, *w));
            get_steps(&sel, rest)
        }
        _ => None,
    }
}

/// Write through the steps; out-of-range bits are dropped.
pub fn set_steps(v: &mut Value, steps: &[Step], new: Value) {
    let Some((s, rest)) = steps.split_first() else {
        *v = new;
        return;
    };
    match (s, v) {
        (Step::Elem(i), Value::Handle(Some(o))) => {
            if let Some(e) = o.fields.borrow_mut().get_mut(*i) {
                set_steps(e, rest, new);
            }
        }
        (Step::Elem(i), Value::Array(a)) => {
            if let Some(e) = a.get_mut(*i) {
                set_steps(e, rest, new);
            }
        }
        (Step::Bits(l, w), Value::Bits(b)) => {
            if rest.is_empty() {
                if let Value::Bits(n) = new {
                    b.set_slice(*l, &n.resize(*w));
                }
            } else {
                let mut sub = Value::Bits(b.sel(*l, *w));
                set_steps(&mut sub, rest, new);
                if let Value::Bits(n) = sub {
                    b.set_slice(*l, &n);
                }
            }
        }
        _ => {}
    }
}
