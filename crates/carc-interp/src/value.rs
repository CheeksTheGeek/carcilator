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
    /// Associative array: entries sorted by key (LRM 7.8: ordered by the index type; numeric for
    /// integral keys, lexicographic for strings). The comparison needs the key signedness, which
    /// comes from the static key type (see `cmp_keys`).
    Map(AMap),
    /// A class handle (`None` is `null`). Reference counted: the object lives while any handle does.
    Handle(Option<Rc<Object>>),
}

/// The entries of an associative array, sorted by key, plus the array's default value (LRM 7.9.11: the
/// `default:` of an assignment pattern is a property of the array, returned by a read of a missing key).
/// Dereferences to the entry vector, so everything that only looks at entries is unchanged.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct AMap {
    /// Entries, sorted by key.
    pub entries: Vec<(Value, Value)>,
    /// Value read for a missing key; `None` is the element type's default.
    pub default: Option<Box<Value>>,
}

impl std::ops::Deref for AMap {
    type Target = Vec<(Value, Value)>;
    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}

impl std::ops::DerefMut for AMap {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.entries
    }
}

impl AMap {
    /// The element a read of `key` sees: the entry, else the array's default (`None`: the caller uses the
    /// element type's default).
    pub fn read(&self, key: &Value, signed: bool) -> Option<&Value> {
        match map_find(&self.entries, key, signed) {
            Ok(i) => Some(&self.entries[i].1),
            Err(_) => self.default.as_deref(),
        }
    }
}

impl From<Vec<(Value, Value)>> for AMap {
    fn from(entries: Vec<(Value, Value)>) -> Self {
        AMap {
            entries,
            default: None,
        }
    }
}

impl FromIterator<(Value, Value)> for AMap {
    fn from_iter<I: IntoIterator<Item = (Value, Value)>>(it: I) -> Self {
        it.into_iter().collect::<Vec<_>>().into()
    }
}

/// A class instance. The field storage is shared with `Loc` roots so that places inside the object
/// resolve like any local storage.
pub struct Object {
    pub class: ClassId,
    pub fields: Rc<RefCell<Vec<Value>>>,
    /// A one-field box that stands in for a queue, dynamic-array or associative-array element while a
    /// `ref` formal holds a reference to it (LRM 13.5.2, `AggOp::BoxElem`): the box moves with the
    /// element, a read or write of the element goes through it, and it outlives the element's removal.
    pub boxed: bool,
    /// References held to an element box (`BoxElem` calls not yet matched by `UnboxElem`).
    pub refs: std::cell::Cell<u32>,
}

/// Element boxes in existence (`AggOp::BoxElem` not yet followed by its `UnboxElem`): zero for a
/// design that never passes an element by reference, which is the only case the checks below see.
pub static LIVE_BOXES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Is any element box in existence?
pub fn boxes_live() -> bool {
    LIVE_BOXES.load(std::sync::atomic::Ordering::Relaxed) != 0
}

/// `v` with every element box replaced by the value in it (containers are copied only below a
/// box).
pub fn unbox_deep(v: &Value) -> Value {
    match v {
        Value::Handle(Some(o)) if o.boxed => {
            o.fields.borrow().first().map_or(Value::Void, unbox_deep)
        }
        Value::Array(a) if a.iter().any(has_box) => {
            Value::Array(a.iter().map(unbox_deep).collect())
        }
        Value::Map(m) if m.iter().any(|(_, e)| has_box(e)) => {
            Value::Map(m.iter().map(|(k, e)| (k.clone(), unbox_deep(e))).collect())
        }
        v => v.clone(),
    }
}

fn has_box(v: &Value) -> bool {
    match v {
        Value::Handle(Some(o)) => o.boxed,
        Value::Array(a) => a.iter().any(has_box),
        Value::Map(m) => m.iter().any(|(_, e)| has_box(e)),
        _ => false,
    }
}

/// Replace the element box `b` inside `v` by the value it holds; true if it was found.
pub fn unbox_in(v: &mut Value, b: &Rc<Object>) -> bool {
    match v {
        Value::Handle(Some(o)) if Rc::ptr_eq(o, b) => {
            let inner = o.fields.borrow().first().cloned().unwrap_or(Value::Void);
            *v = inner;
            true
        }
        // a box in the way (an element of an element)
        Value::Handle(Some(o)) if o.boxed => o
            .fields
            .borrow_mut()
            .first_mut()
            .is_some_and(|f| unbox_in(f, b)),
        Value::Array(a) => a.iter_mut().any(|e| unbox_in(e, b)),
        Value::Map(m) => m.iter_mut().any(|(_, e)| unbox_in(e, b)),
        _ => false,
    }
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
            o => {
                if std::env::var_os("CARC_PANIC_BITS").is_some() {
                    panic!("expected a bit vector, found {o:?}");
                }
                Err(format!("expected a bit vector, found {o:?}"))
            }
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
        Type::Dynamic { .. } | Type::Queue { .. } => Value::Array(Vec::new()),
        Type::Assoc { .. } => Value::Map(Default::default()),
        Type::Chandle => Value::Bits(BitVec::zero(64)),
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
        // LRM 7.10.5: elements beyond a bounded queue's upper bound are discarded.
        (None, Value::Array(mut a)) => {
            if let Type::Queue { bound: Some(n), .. } = types.get(ty) {
                a.truncate(*n as usize + 1);
            }
            Value::Array(a)
        }
        (_, v) => v,
    }
}

/// Order two associative-array keys: strings lexicographically, integral keys numerically
/// regardless of width (`signed` from the key type; wildcard keys are unsigned, LRM 7.8.1).
pub fn cmp_keys(a: &Value, b: &Value, signed: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a, b) {
        (Value::Bits(x), Value::Bits(y)) => {
            let w = x.width().max(y.width());
            x.extend(w, signed)
                .cmp_known(&y.extend(w, signed), signed)
                .unwrap_or(Ordering::Equal)
        }
        (Value::Str(x), Value::Str(y)) => x.cmp(y),
        (Value::Real(x), Value::Real(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        // Class-handle keys (LRM 7.8.3): `null` first, then the objects in address order.
        (Value::Handle(x), Value::Handle(y)) => {
            let addr = |h: &Option<Rc<Object>>| h.as_ref().map_or(0, |o| Rc::as_ptr(o) as usize);
            addr(x).cmp(&addr(y))
        }
        _ => Ordering::Equal,
    }
}

/// Position of `key` in a sorted map: `Ok(index)` if present, else `Err(insertion point)`.
pub fn map_find(m: &[(Value, Value)], key: &Value, signed: bool) -> Result<usize, usize> {
    m.binary_search_by(|(k, _)| cmp_keys(k, key, signed))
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
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Array element / struct member.
    Elem(usize),
    /// Queue element: like `Elem`, but a write at index `len` appends (LRM 7.10.1, `Q[$+1]`).
    QElem(usize),
    /// Associative-array entry. `default` is what a write creates the entry from.
    Key {
        key: Rc<Value>,
        signed: bool,
        default: Rc<Value>,
    },
    /// Bit range `[lsb +: width]` of a packed value.
    Bits(i64, u32),
}

/// A resolved place.
#[derive(Clone, Debug)]
pub struct Loc {
    pub root: Root,
    pub steps: Vec<Step>,
}

/// Read through the steps. An element box (`Object::boxed`) is looked through.
pub fn get_steps(v: &Value, steps: &[Step]) -> Option<Value> {
    if steps.is_empty() {
        // the variable itself (it may hold a box handle, which is no element)
        return Some(v.clone());
    }
    get_steps_in(v, steps, true)
}

/// [`get_steps`]; with `unbox_end` false, a box that is the final value is returned as it is. A box
/// reached as an element of a container is looked through.
pub fn get_steps_in(v: &Value, steps: &[Step], unbox_end: bool) -> Option<Value> {
    let Some((s, rest)) = steps.split_first() else {
        return Some(v.clone());
    };
    let child = |c: &Value| -> Option<Value> {
        match c {
            Value::Handle(Some(o)) if o.boxed && (unbox_end || !rest.is_empty()) => {
                get_steps_in(o.fields.borrow().first()?, rest, unbox_end)
            }
            c => get_steps_in(c, rest, unbox_end),
        }
    };
    match (s, v) {
        (Step::Elem(i), Value::Handle(Some(o))) => {
            get_steps_in(o.fields.borrow().get(*i)?, rest, unbox_end)
        }
        (Step::Elem(i) | Step::QElem(i), Value::Array(a)) => child(a.get(*i)?),
        (Step::Key { key, signed, .. }, Value::Map(m)) => {
            child(m.read(key, *signed)?)
        }
        (Step::Bits(l, w), Value::Bits(b)) => {
            let sel = Value::Bits(b.sel(*l, *w));
            get_steps_in(&sel, rest, unbox_end)
        }
        _ => None,
    }
}

/// Write through the steps; out-of-range bits are dropped. A write that lands on an element box
/// (`Object::boxed`) goes into the box.
pub fn set_steps(v: &mut Value, steps: &[Step], new: Value) {
    if steps.is_empty() {
        *v = new;
        return;
    }
    set_steps_in(v, steps, new, false);
}

/// [`set_steps`]; with `raw`, the value replaces a box that is the final element instead of going into
/// it (installing and removing boxes).
/// [`set_steps`]; with `raw`, the value replaces a box that is the final element instead of going into
/// it (installing and removing boxes). A box reached as an element of a container is written through.
pub fn set_steps_in(v: &mut Value, steps: &[Step], new: Value, raw: bool) {
    let Some((s, rest)) = steps.split_first() else {
        *v = new;
        return;
    };
    // the element `e` of a container
    let child = |e: &mut Value, new: Value| {
        if let Value::Handle(Some(o)) = &*e
            && o.boxed
            && (!raw || !rest.is_empty())
        {
            let o = o.clone();
            if let Some(f) = o.fields.borrow_mut().first_mut() {
                set_steps_in(f, rest, new, raw);
            }
        } else {
            set_steps_in(e, rest, new, raw);
        }
    };
    match (s, v) {
        (Step::Elem(i), Value::Handle(Some(o))) => {
            if let Some(e) = o.fields.borrow_mut().get_mut(*i) {
                set_steps_in(e, rest, new, raw);
            }
        }
        (Step::Elem(i), Value::Array(a)) => {
            if let Some(e) = a.get_mut(*i) {
                child(e, new);
            }
        }
        (Step::QElem(i), Value::Array(a)) => {
            if *i == a.len() && rest.is_empty() {
                a.push(new);
            } else if let Some(e) = a.get_mut(*i) {
                child(e, new);
            }
        }
        (
            Step::Key {
                key,
                signed,
                default,
            },
            Value::Map(m),
        ) => {
            let at = match map_find(m, key, *signed) {
                Ok(at) => at,
                Err(at) => {
                    m.insert(at, ((**key).clone(), (**default).clone()));
                    at
                }
            };
            child(&mut m[at].1, new);
        }
        (Step::Bits(l, w), Value::Bits(b)) => {
            if rest.is_empty() {
                if let Value::Bits(n) = new {
                    b.set_slice(*l, &n.resize(*w));
                }
            } else {
                let mut sub = Value::Bits(b.sel(*l, *w));
                set_steps_in(&mut sub, rest, new, raw);
                if let Value::Bits(n) = sub {
                    b.set_slice(*l, &n);
                }
            }
        }
        _ => {}
    }
}
