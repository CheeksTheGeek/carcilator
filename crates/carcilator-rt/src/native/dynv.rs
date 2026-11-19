// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Dynamic values of natively generated models: class handles, queues, dynamic and associative
//! arrays, unpacked structs, named events.
//!
//! This is a port of `carc-interp`'s `value.rs` (`Value`, `Step`, `get_steps`, `set_steps`,
//! `cmp_keys`, `map_find`) and `agg.rs` (the `Op::Agg` intrinsics, LRM 7.8 - 7.12), minus the
//! interpreter's scheduling: the generated code resolves a place to a list of [`Step`]s exactly
//! as `Interp::resolve` does and calls the functions below. Every function here mirrors the
//! interpreter line for line; a change to one needs the same change to the other
//! (`carc-codegen-native/tests/dynamic.rs` runs both).
//!
//! Bit-typed storage stays a plain `BitVec`; only types that have no flat representation use
//! [`Value`].

use super::bitvec::{Bit, BitVec};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

/// A runtime value. Signedness is not stored: it comes from the static type of the producer.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// No value.
    Void,
    /// A packed four-state vector.
    Bits(BitVec),
    /// `real` / `shortreal` / `realtime`.
    Real(f64),
    /// `string` (bytes).
    Str(Vec<u8>),
    /// A named event: number of triggers so far and the time of the last one.
    Event {
        /// Triggers so far.
        count: u64,
        /// Time of the last trigger.
        time: u64,
    },
    /// Unpacked array, queue, dynamic array or unpacked struct members.
    Array(Vec<Value>),
    /// Associative array: entries sorted by key.
    Map(AMap),
    /// A class handle (`None` is `null`).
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

/// A class instance.
pub struct Object {
    /// Class id (`ClassId` index).
    pub class: usize,
    /// Field storage.
    pub fields: Rc<RefCell<Vec<Value>>>,
    /// A one-field box standing in for a queue, dynamic-array or associative-array element while a
    /// `ref` formal holds a reference to it (LRM 13.5.2, `box_elem`): it moves with the element, a read
    /// or write of the element goes through it, and it outlives the element's removal.
    pub boxed: bool,
    /// References held to an element box (`box_elem` calls not yet matched by `unbox_elem`).
    pub refs: std::cell::Cell<u32>,
}

/// Element boxes in existence: zero for a model that never passes an element by reference.
pub static LIVE_BOXES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Is any element box in existence?
#[inline(always)]
pub fn boxes_live() -> bool {
    LIVE_BOXES.load(std::sync::atomic::Ordering::Relaxed) != 0
}

/// `v` with every element box replaced by the value in it (containers are copied only below a box).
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

/// The container `cur` for an operation that looks at the elements' values: boxes replaced by their
/// values while any exists.
#[inline]
pub fn unbox_for_read(cur: Value) -> Value {
    if boxes_live() { unbox_deep(&cur) } else { cur }
}

/// Replace the element box `b` inside `v` by the value it holds; true if it was found.
fn unbox_in(v: &mut Value, b: &Rc<Object>) -> bool {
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

fn make_box(class: usize, inner: Value, refs: u32) -> Value {
    Value::Handle(Some(Rc::new(Object {
        class,
        fields: Rc::new(RefCell::new(vec![inner])),
        boxed: true,
        refs: std::cell::Cell::new(refs),
    })))
}

/// `AggOp::BoxElem`: the element at `steps` inside `base` becomes a box of class `class` (kept, if it
/// already is one), and the box is the result. `dflt` is the value of a box for an element that does
/// not exist.
pub fn box_elem(base: &mut Value, steps: &[Step], class: usize, dflt: Value) -> Value {
    LIVE_BOXES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    match get_steps_in(base, steps, false) {
        Some(Value::Handle(Some(o))) if o.boxed => {
            o.refs.set(o.refs.get() + 1);
            Value::Handle(Some(o))
        }
        Some(v) => {
            let b = make_box(class, v, 1);
            set_steps_in(base, steps, b.clone(), true);
            b
        }
        None => make_box(class, dflt, 1),
    }
}

/// A box for an element that does not exist (the place did not resolve).
pub fn new_box(class: usize, dflt: Value) -> Value {
    LIVE_BOXES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    make_box(class, dflt, 1)
}

/// `AggOp::UnboxElem`: one reference to the box `b` ends; the last one puts the value back in the
/// container at `steps` inside `base`.
pub fn unbox_elem(base: &mut Value, steps: &[Step], b: &Value) {
    let Value::Handle(Some(b)) = b else { return };
    let _ = LIVE_BOXES.fetch_update(
        std::sync::atomic::Ordering::Relaxed,
        std::sync::atomic::Ordering::Relaxed,
        |n| n.checked_sub(1),
    );
    b.refs.set(b.refs.get().saturating_sub(1));
    if b.refs.get() > 0 {
        return;
    }
    if let Some(mut cont) = get_steps_in(base, steps, false)
        && unbox_in(&mut cont, b)
    {
        set_steps_in(base, steps, cont, true);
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
    /// The bit vector fitted to `w`/`four`; a non-vector is the all-X value (never happens for a
    /// well-typed design).
    pub fn to_bits(&self, w: u32, four: bool) -> BitVec {
        match self {
            Value::Bits(b) => super::ops::fit(b.clone(), w, four),
            _ => super::ops::unknown(w, four),
        }
    }
    /// The real.
    pub fn to_real(&self) -> f64 {
        match self {
            Value::Real(r) => *r,
            _ => 0.0,
        }
    }
    /// Bytes of a string value (a bit vector is rendered as characters).
    pub fn to_str(&self) -> Vec<u8> {
        match self {
            Value::Str(s) => s.clone(),
            Value::Bits(b) => bits_to_string(b),
            _ => Vec::new(),
        }
    }
    /// True for [`Value::Void`].
    pub fn is_void(&self) -> bool {
        matches!(self, Value::Void)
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

/// Conversion of typed storage to a [`Value`] (a whole-array read).
pub trait ToVal {
    /// The value.
    fn to_val(&self) -> Value;
    /// Tell the waiters of `cell` that element `idx` of this (array) variable changed.
    fn notify_elem<W>(&self, k: &mut super::kernel::Kernel<W>, cell: u32, _idx: usize) {
        k.notify_val(cell, &self.to_val());
    }
}

/// Conversion of a [`Value`] to typed storage (a whole-array write).
pub trait SetVal {
    /// Replace the contents with `v`, keeping the shape of `self`.
    fn set_val(&mut self, v: &Value);
}

impl ToVal for BitVec {
    fn to_val(&self) -> Value {
        Value::Bits(self.clone())
    }
}
impl ToVal for f64 {
    fn to_val(&self) -> Value {
        Value::Real(*self)
    }
}
impl ToVal for Vec<u8> {
    fn to_val(&self) -> Value {
        Value::Str(self.clone())
    }
}
impl ToVal for Value {
    fn to_val(&self) -> Value {
        self.clone()
    }
}
impl<T> ToVal for Vec<Vec<T>>
where
    Vec<T>: ToVal,
{
    fn to_val(&self) -> Value {
        Value::Array(self.iter().map(|e| e.to_val()).collect())
    }
}
impl ToVal for Vec<BitVec> {
    fn to_val(&self) -> Value {
        Value::Array(self.iter().map(|e| e.to_val()).collect())
    }
    fn notify_elem<W>(&self, k: &mut super::kernel::Kernel<W>, cell: u32, idx: usize) {
        match self.get(idx) {
            Some(e) => k.notify_arr_elem(cell, idx, e, &|| self.to_val()),
            None => k.notify_val(cell, &self.to_val()),
        }
    }
}
impl ToVal for Vec<Value> {
    fn to_val(&self) -> Value {
        Value::Array(self.clone())
    }
}
impl ToVal for Vec<f64> {
    fn to_val(&self) -> Value {
        Value::Array(self.iter().map(|e| e.to_val()).collect())
    }
}

impl SetVal for BitVec {
    fn set_val(&mut self, v: &Value) {
        if let Value::Bits(b) = v {
            *self = super::ops::fit(b.clone(), self.width(), true);
        }
    }
}
impl SetVal for f64 {
    fn set_val(&mut self, v: &Value) {
        if let Value::Real(r) = v {
            *self = *r;
        }
    }
}
impl SetVal for Vec<u8> {
    fn set_val(&mut self, v: &Value) {
        *self = v.to_str();
    }
}
impl SetVal for Value {
    fn set_val(&mut self, v: &Value) {
        *self = v.clone();
    }
}
impl SetVal for Vec<BitVec> {
    fn set_val(&mut self, v: &Value) {
        if let Value::Array(a) = v {
            for (d, s) in self.iter_mut().zip(a) {
                d.set_val(s);
            }
        }
    }
}
impl SetVal for Vec<Value> {
    fn set_val(&mut self, v: &Value) {
        if let Value::Array(a) = v {
            for (d, s) in self.iter_mut().zip(a) {
                *d = s.clone();
            }
        }
    }
}
impl SetVal for Vec<f64> {
    fn set_val(&mut self, v: &Value) {
        if let Value::Array(a) = v {
            for (d, s) in self.iter_mut().zip(a) {
                d.set_val(s);
            }
        }
    }
}
impl<T> SetVal for Vec<Vec<T>>
where
    Vec<T>: SetVal,
{
    fn set_val(&mut self, v: &Value) {
        if let Value::Array(a) = v {
            for (d, s) in self.iter_mut().zip(a) {
                d.set_val(s);
            }
        }
    }
}

/// Order two associative-array keys: strings lexicographically, integral keys numerically
/// regardless of width (`signed` from the key type; wildcard keys are unsigned, LRM 7.8.1).
pub fn cmp_keys(a: &Value, b: &Value, signed: bool) -> Ordering {
    match (a, b) {
        (Value::Bits(x), Value::Bits(y)) => {
            // Two-state keys of at most 64 bits (every `[7:0] mem[bit [31:0]]` model): compared as
            // machine integers, as the numbers the extended vectors would be (zero-extended
            // unsigned, sign-extended signed), with no vector built.
            let (wx, wy) = (x.width(), y.width());
            if (1..=64).contains(&wx)
                && (1..=64).contains(&wy)
                && !x.has_unknown()
                && !y.has_unknown()
            {
                let (a, b) = (x.val_plane()[0], y.val_plane()[0]);
                return if signed {
                    let sx = |v: u64, w: u32| ((v << (64 - w)) as i64) >> (64 - w);
                    sx(a, wx).cmp(&sx(b, wy))
                } else {
                    a.cmp(&b)
                };
            }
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

/// Read the element of an associative array with an integral key of at most 64 bits and a
/// two-state element of at most 64 bits (the typed static path, `[7:0] mem[bit [31:0]]` models):
/// the value of the entry `key`, or zero when there is none (LRM 7.9.6, the default of a
/// two-state element). Equals `get_steps` with a `Step::Key`, with no `Rc` and no clone.
pub fn assoc_get(m: &Value, key: u64, kw: u32, signed: bool) -> u64 {
    let Value::Map(entries) = m else {
        return 0;
    };
    let k = Value::Bits(BitVec::from_u64(kw, key));
    match map_find(entries, &k, signed) {
        Ok(i) => match &entries[i].1 {
            Value::Bits(b) => b.low_u64(),
            _ => 0,
        },
        Err(_) => match &entries.default {
            Some(d) => match &**d {
                Value::Bits(b) => b.low_u64(),
                _ => 0,
            },
            None => 0,
        },
    }
}

/// Write the element `key` of an associative array (see [`assoc_get`]), creating the entry in key
/// order as `set_steps` does.
pub fn assoc_set(m: &mut Value, key: u64, kw: u32, signed: bool, val: u64, ew: u32) {
    let Value::Map(entries) = m else {
        return;
    };
    let k = Value::Bits(BitVec::from_u64(kw, key));
    let v = Value::Bits(BitVec::from_u64(ew, val));
    match map_find(entries, &k, signed) {
        Ok(i) => entries[i].1 = v,
        Err(i) => entries.insert(i, (k, v)),
    }
}

/// One step into a composite.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Array element / struct member / class field.
    Elem(usize),
    /// Queue element: like `Elem`, but a write at index `len` appends (LRM 7.10.1, `Q[$+1]`).
    QElem(usize),
    /// Associative-array entry. `default` is what a write creates the entry from.
    Key {
        /// The key.
        key: Rc<Value>,
        /// Signedness of the key type.
        signed: bool,
        /// The value a new entry starts as.
        default: Rc<Value>,
    },
    /// Bit range `[lsb +: width]` of a packed value.
    Bits(i64, u32),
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

/// Run `f` on the value `steps` reach inside `v` without cloning it (`get_steps` clones the leaf);
/// `None` when a step does not apply.
pub fn peek_steps<R>(v: &Value, steps: &[Step], f: impl FnOnce(&Value) -> R) -> Option<R> {
    if steps.is_empty() {
        return Some(f(v));
    }
    peek_in(v, steps, f)
}

fn peek_in<R>(v: &Value, steps: &[Step], f: impl FnOnce(&Value) -> R) -> Option<R> {
    let Some((s, rest)) = steps.split_first() else {
        return Some(f(v));
    };
    // the element `c` of a container: a box is looked through
    fn child<R>(c: &Value, rest: &[Step], f: impl FnOnce(&Value) -> R) -> Option<R> {
        match c {
            Value::Handle(Some(o)) if o.boxed => peek_in(o.fields.borrow().first()?, rest, f),
            c => peek_in(c, rest, f),
        }
    }
    match (s, v) {
        (Step::Elem(i), Value::Handle(Some(o))) => peek_in(o.fields.borrow().get(*i)?, rest, f),
        (Step::Elem(i) | Step::QElem(i), Value::Array(a)) => child(a.get(*i)?, rest, f),
        (Step::Key { key, signed, .. }, Value::Map(m)) => {
            child(m.read(key, *signed)?, rest, f)
        }
        (Step::Bits(l, w), Value::Bits(b)) => {
            let sel = Value::Bits(b.sel(*l, *w));
            peek_in(&sel, rest, f)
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

/// A fresh object of class `class` with the given field values.
pub fn new_object(class: usize, fields: Vec<Value>) -> Value {
    Value::Handle(Some(Rc::new(Object {
        class,
        fields: Rc::new(RefCell::new(fields)),
        boxed: false,
        refs: std::cell::Cell::new(0),
    })))
}

/// `new h` (LRM 8.12): a new object of the same class with copied property values.
pub fn copy_object(v: &Value) -> Result<Value, &'static str> {
    let o = live(v)?;
    let fields = o.fields.borrow().clone();
    Ok(new_object(o.class, fields))
}

/// The class of a handle, or `None` for `null` and non-handles.
pub fn class_of(v: &Value) -> Option<usize> {
    match v {
        Value::Handle(Some(o)) => Some(o.class),
        _ => None,
    }
}

/// `Op::InstanceOf`: is the handle live and of one of `classes` (the subclasses of the target)?
pub fn instance_of(v: &Value, classes: &[usize]) -> BitVec {
    BitVec::from_u64(
        1,
        u64::from(class_of(v).is_some_and(|c| classes.contains(&c))),
    )
}

/// `Op::DownCast`: the same handle when it is an instance of one of `classes`, else `null`.
pub fn down_cast(v: &Value, classes: &[usize]) -> Value {
    if class_of(v).is_some_and(|c| classes.contains(&c)) {
        v.clone()
    } else {
        Value::Handle(None)
    }
}

/// `Op::HandleEq`.
pub fn handle_eq(a: &Value, b: &Value, ne: bool) -> BitVec {
    BitVec::from_u64(1, u64::from((a == b) != ne))
}

/// The object behind a handle for a field access, or the interpreter's error text.
pub fn live(v: &Value) -> Result<Rc<Object>, &'static str> {
    match v {
        Value::Handle(Some(o)) => Ok(o.clone()),
        Value::Handle(None) => Err("null object dereference"),
        _ => Err("expected a class handle"),
    }
}

/// LRM 7.10.5: elements beyond a bounded queue's upper bound are discarded.
pub fn bound_queue(v: Value, bound: usize) -> Value {
    match v {
        Value::Array(mut a) => {
            a.truncate(bound + 1);
            Value::Array(a)
        }
        o => o,
    }
}

/// `Op::Trigger`: the value after one more trigger at `time`.
pub fn trigger(prev: &Value, time: u64) -> Value {
    let count = match prev {
        Value::Event { count, .. } => *count,
        _ => 0,
    };
    Value::Event {
        count: count + 1,
        time,
    }
}

/// `Op::Triggered`: fired at this time step.
pub fn triggered(v: &Value, time: u64) -> BitVec {
    let hit = matches!(v, Value::Event { count, time: t } if *count > 0 && *t == time);
    BitVec::from_u64(1, u64::from(hit))
}

/// `Op::Mux` on a non-vector: the selected operand, the first one when the condition is X.
pub fn mux(c: &BitVec, a: &Value, b: &Value) -> Value {
    match c.truth() {
        Bit::Zero => b.clone(),
        _ => a.clone(),
    }
}

fn int_value(n: usize) -> BitVec {
    BitVec::from_i64(32, n as i64)
}

fn idx_of(v: &BitVec, signed: bool) -> Option<i64> {
    v.to_i64(signed)
}

fn seq_len(v: &Value) -> usize {
    match v {
        Value::Array(a) => a.len(),
        Value::Map(m) => m.len(),
        _ => 0,
    }
}

/// `size()` / `num()`.
pub fn agg_size(cur: &Value) -> BitVec {
    int_value(seq_len(cur))
}

/// `push_back` / `push_front`: the new container.
pub fn agg_push(cur: Value, e: Value, back: bool) -> Value {
    let Value::Array(mut a) = cur else {
        return cur;
    };
    if back {
        a.push(e);
    } else {
        a.insert(0, e);
    }
    Value::Array(a)
}

/// `pop_back` / `pop_front`: `(new container if it changed, element)`. An empty queue yields
/// `dflt` (LRM 7.10.2.4: the value of reading a nonexistent element).
pub fn agg_pop(cur: Value, back: bool, dflt: Value) -> (Option<Value>, Value) {
    let Value::Array(mut a) = cur else {
        return (None, dflt);
    };
    if a.is_empty() {
        return (None, dflt);
    }
    let e = if back {
        a.pop().unwrap_or(Value::Void)
    } else {
        a.remove(0)
    };
    // the popped element leaves its box behind
    let e = if boxes_live() { unbox_deep(&e) } else { e };
    (Some(Value::Array(a)), e)
}

/// `insert(i, v)`: the new container, or `None` (LRM 7.10.2.2: no effect).
pub fn agg_insert(cur: Value, idx: &BitVec, signed: bool, e: Value) -> Option<Value> {
    let Value::Array(mut a) = cur else {
        return None;
    };
    match idx_of(idx, signed) {
        Some(i) if i >= 0 && i as usize <= a.len() => {
            a.insert(i as usize, e);
            Some(Value::Array(a))
        }
        _ => None,
    }
}

/// `delete()`.
pub fn agg_delete_all(is_assoc: bool) -> Value {
    if is_assoc {
        Value::Map(Default::default())
    } else {
        Value::Array(Vec::new())
    }
}

/// The associative array with `d` as its default (LRM 7.9.11).
pub fn agg_set_default(cur: Value, d: Value) -> Value {
    match cur {
        Value::Map(mut m) => {
            m.default = Some(Box::new(d));
            Value::Map(m)
        }
        other => other,
    }
}

/// `delete(k)`: the new container, or `None` when nothing changes.
pub fn agg_delete(cur: Value, arg: &Value, signed: bool, key_signed: bool) -> Option<Value> {
    match cur {
        Value::Map(mut m) => {
            if let Ok(at) = map_find(&m, arg, key_signed) {
                m.remove(at);
                return Some(Value::Map(m));
            }
            None
        }
        Value::Array(mut a) => {
            let Value::Bits(b) = arg else { return None };
            match idx_of(b, signed) {
                Some(i) if i >= 0 && (i as usize) < a.len() => {
                    a.remove(i as usize);
                    Some(Value::Array(a))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// `exists(k)`.
pub fn agg_exists(cur: &Value, arg: &Value, signed: bool, key_signed: bool) -> BitVec {
    let hit = match cur {
        Value::Map(m) => {
            !matches!(arg, Value::Bits(b) if b.has_unknown())
                && map_find(m, arg, key_signed).is_ok()
        }
        Value::Array(a) => match arg {
            Value::Bits(b) => idx_of(b, signed).is_some_and(|i| i >= 0 && (i as usize) < a.len()),
            _ => false,
        },
        _ => false,
    };
    BitVec::from_u64(1, u64::from(hit))
}

/// Which key traversal.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyOp {
    /// `first`
    First,
    /// `last`
    Last,
    /// `next`
    Next,
    /// `prev`
    Prev,
}

/// `first(k)` / `last(k)` / `next(k)` / `prev(k)`.
pub fn agg_key(cur: &Value, op: KeyOp, k: &Value, key_signed: bool) -> Value {
    let Value::Map(m) = cur else {
        return k.clone();
    };
    let pick = match op {
        KeyOp::First => m.first(),
        KeyOp::Last => m.last(),
        KeyOp::Next => {
            let at = match map_find(m, k, key_signed) {
                Ok(i) => i + 1,
                Err(i) => i,
            };
            m.get(at)
        }
        KeyOp::Prev => {
            let at = match map_find(m, k, key_signed) {
                Ok(i) | Err(i) => i,
            };
            at.checked_sub(1).and_then(|i| m.get(i))
        }
    };
    pick.map_or_else(|| k.clone(), |e| e.0.clone())
}

/// `q[lo:hi]` (LRM 7.10.1).
pub fn agg_slice(cur: &Value, lo: &BitVec, s0: bool, hi: &BitVec, s1: bool) -> Value {
    let Value::Array(a) = cur else {
        return Value::Array(Vec::new());
    };
    let out = match (idx_of(lo, s0), idx_of(hi, s1)) {
        (Some(lo), Some(hi)) if lo <= hi => {
            let lo = lo.max(0);
            let hi = hi.min(a.len() as i64 - 1);
            if lo > hi {
                Vec::new()
            } else {
                a[lo as usize..=hi as usize].to_vec()
            }
        }
        _ => Vec::new(),
    };
    Value::Array(out)
}

/// `reverse()`.
pub fn agg_reverse(cur: Value) -> Value {
    match cur {
        Value::Array(mut a) => {
            a.reverse();
            Value::Array(a)
        }
        o => o,
    }
}

/// `shuffle()`; `rnd(hi, lo)` is `Context::urandom_range_i`.
pub fn agg_shuffle(cur: Value, rnd: &mut dyn FnMut(u32, u32) -> u32) -> Value {
    match cur {
        Value::Array(mut a) => {
            for i in (1..a.len()).rev() {
                let j = rnd(i as u32, 0) as usize;
                a.swap(i, j);
            }
            Value::Array(a)
        }
        o => o,
    }
}

/// `(index, element)` pairs of a container in index order (`range` is the unpacked array range).
pub fn agg_items(cur: &Value, range: Option<(i32, i32)>) -> Vec<(Value, Value)> {
    match cur {
        Value::Map(m) => m.entries.clone(),
        Value::Array(a) => a
            .iter()
            .enumerate()
            .map(|(p, e)| {
                let idx = match range {
                    Some((l, r)) if l >= r => i64::from(l) - p as i64,
                    Some((l, _)) => i64::from(l) + p as i64,
                    None => p as i64,
                };
                (Value::Bits(BitVec::from_i64(32, idx)), e.clone())
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Array manipulation methods with an optional `with` clause (LRM 7.12).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WOp {
    /// `find`
    Find,
    /// `find_index`
    FindIndex,
    /// `find_first`
    FindFirst,
    /// `find_first_index`
    FindFirstIndex,
    /// `find_last`
    FindLast,
    /// `find_last_index`
    FindLastIndex,
    /// `min`
    Min,
    /// `max`
    Max,
    /// `unique`
    Unique,
    /// `unique_index`
    UniqueIndex,
    /// `sum`
    Sum,
    /// `product`
    Product,
    /// `and`
    And,
    /// `or`
    Or,
    /// `xor`
    Xor,
    /// `sort`
    Sort,
    /// `rsort`
    Rsort,
    /// `map`
    Map,
}

/// The result of a `with`-clause method: `(new container if it changed, result)`.
///
/// `items` is [`agg_items`] of `cur`, `keys` the `with` value (or the element) of each item,
/// `signed` the signedness of the keys and `w` the width of a reduction result.
pub fn agg_with(
    op: WOp,
    cur: &Value,
    is_assoc: bool,
    items: &[(Value, Value)],
    keys: Vec<Value>,
    signed: bool,
    w: u32,
) -> (Option<Value>, Value) {
    let truth = |v: &Value| matches!(v, Value::Bits(b) if b.is_nonzero_known());
    let n = items.len();
    let pick = |ix: &[usize], want_index: bool| -> Value {
        Value::Array(
            ix.iter()
                .map(|&i| {
                    if want_index {
                        items[i].0.clone()
                    } else {
                        items[i].1.clone()
                    }
                })
                .collect(),
        )
    };
    let out = match op {
        WOp::Find | WOp::FindIndex => {
            let ix: Vec<usize> = (0..n).filter(|&i| truth(&keys[i])).collect();
            pick(&ix, op == WOp::FindIndex)
        }
        WOp::FindFirst | WOp::FindFirstIndex => {
            let ix: Vec<usize> = (0..n).find(|&i| truth(&keys[i])).into_iter().collect();
            pick(&ix, op == WOp::FindFirstIndex)
        }
        WOp::FindLast | WOp::FindLastIndex => {
            let ix: Vec<usize> = (0..n)
                .rev()
                .find(|&i| truth(&keys[i]))
                .into_iter()
                .collect();
            pick(&ix, op == WOp::FindLastIndex)
        }
        WOp::Min | WOp::Max => {
            let mut best: Option<usize> = None;
            for i in 0..n {
                best = match best {
                    None => Some(i),
                    Some(b) => {
                        let c = cmp_keys(&keys[i], &keys[b], signed);
                        let better = if op == WOp::Min {
                            c == Ordering::Less
                        } else {
                            c == Ordering::Greater
                        };
                        Some(if better { i } else { b })
                    }
                };
            }
            pick(&best.into_iter().collect::<Vec<_>>(), false)
        }
        WOp::Unique | WOp::UniqueIndex => {
            let mut seen: Vec<usize> = Vec::new();
            for i in 0..n {
                if !seen
                    .iter()
                    .any(|&j| cmp_keys(&keys[i], &keys[j], signed) == Ordering::Equal)
                {
                    seen.push(i);
                }
            }
            pick(&seen, op == WOp::UniqueIndex)
        }
        WOp::Sum | WOp::Product | WOp::And | WOp::Or | WOp::Xor => {
            let mut acc: Option<BitVec> = None;
            for k in &keys {
                let b = match k {
                    Value::Bits(b) => b.resize(w),
                    _ => BitVec::zero(w),
                };
                acc = Some(match (acc, op) {
                    (None, _) => b,
                    (Some(a), WOp::Sum) => a.add(&b),
                    (Some(a), WOp::Product) => a.mul(&b),
                    (Some(a), WOp::And) => a.and(&b),
                    (Some(a), WOp::Or) => a.or(&b),
                    (Some(a), _) => a.xor(&b),
                });
            }
            // Verilator returns 0 for every reduction of an empty array.
            return (None, Value::Bits(acc.unwrap_or_else(|| BitVec::zero(w))));
        }
        WOp::Sort | WOp::Rsort => {
            let mut order: Vec<usize> = (0..n).collect();
            order.sort_by(|&a, &b| {
                let c = cmp_keys(&keys[a], &keys[b], signed);
                if op == WOp::Sort { c } else { c.reverse() }
            });
            let Value::Array(a) = cur else {
                return (None, Value::Void);
            };
            let v = Value::Array(order.into_iter().map(|i| a[i].clone()).collect());
            return (Some(v.clone()), v);
        }
        WOp::Map => {
            if is_assoc {
                Value::Map(
                    items
                        .iter()
                        .zip(keys)
                        .map(|((k, _), v)| (k.clone(), v))
                        .collect(),
                )
            } else {
                Value::Array(keys)
            }
        }
    };
    (None, out)
}

/// `Op::Build` items: spread items are flattened.
pub fn build(items: Vec<(Value, bool)>) -> Vec<Value> {
    let mut out = Vec::new();
    for (val, spread) in items {
        match (spread, val) {
            (true, Value::Array(a)) => out.extend(a),
            (_, v) => out.push(v),
        }
    }
    out
}

/// `new[n]` / `new[n](src)` of a dynamic array.
pub fn new_dynamic(n: Option<&BitVec>, src: Option<&Value>, dflt: Value) -> Value {
    let n = n.map_or(0, |b| b.to_i64(true).unwrap_or(0).max(0) as usize);
    let mut v = vec![dflt; n];
    if let Some(Value::Array(src)) = src {
        for (d, s) in v.iter_mut().zip(src) {
            *d = s.clone();
        }
    }
    Value::Array(v)
}

/// A throw-away value of a type, returned after a runtime error has ended the run (the generated
/// function must still produce something; the kernel stops before it is used).
pub trait Ph {
    /// The value.
    fn ph() -> Self;
}

impl Ph for BitVec {
    fn ph() -> Self {
        BitVec::placeholder()
    }
}

impl Ph for f64 {
    fn ph() -> Self {
        0.0
    }
}

impl Ph for Vec<u8> {
    fn ph() -> Self {
        Vec::new()
    }
}

impl Ph for Value {
    fn ph() -> Self {
        Value::Void
    }
}

impl Ph for () {
    fn ph() -> Self {}
}

/// Step into element `idx` of a queue (`queue`: a write at `len` appends) or dynamic array;
/// a negative or unknown index selects nothing.
pub fn elem_step(idx: Option<i64>, queue: bool) -> Option<Step> {
    let i = idx?;
    if i < 0 {
        return None;
    }
    Some(if queue {
        Step::QElem(i as usize)
    } else {
        Step::Elem(i as usize)
    })
}

/// Step into the entry `key` of an associative array: the key is coerced to the key type
/// `kw = (width, four-state)` (`None` for a string or wildcard key); an unknown key selects
/// nothing (`carc-interp` `resolve`).
pub fn key_step(key: Value, kw: Option<(u32, bool)>, signed: bool, default: Value) -> Option<Step> {
    let k = match (&key, kw) {
        (Value::Bits(b), _) if b.has_unknown() => return None,
        (Value::Bits(b), Some((w, f))) => Value::Bits(super::ops::fit(b.clone(), w, f)),
        _ => key,
    };
    Some(Step::Key {
        key: Rc::new(k),
        signed,
        default: Rc::new(default),
    })
}

/// `carc-interp` `coerce` of a value to a bit-vector type: only `Value::Bits` is fitted.
pub fn fit_val(v: Value, w: u32, four: bool) -> Value {
    match v {
        Value::Bits(b) => Value::Bits(super::ops::fit(b, w, four)),
        o => o,
    }
}

#[cfg(test)]
mod key_order_tests {
    use super::*;

    /// The order the extended vectors give (the code `cmp_keys` had before its machine-integer
    /// path), the reference of the fast path.
    fn reference(a: &Value, b: &Value, signed: bool) -> Ordering {
        match (a, b) {
            (Value::Bits(x), Value::Bits(y)) => {
                let w = x.width().max(y.width());
                x.extend(w, signed)
                    .cmp_known(&y.extend(w, signed), signed)
                    .unwrap_or(Ordering::Equal)
            }
            _ => unreachable!(),
        }
    }

    /// Two-state integral keys of 1..=64 bits order as the extended vectors do, signed or not, for
    /// equal and unequal widths; a key with an unknown bit keeps the vector path.
    #[test]
    fn integral_keys_order_like_the_extended_vectors() {
        let widths = [1u32, 2, 7, 8, 31, 32, 33, 63, 64];
        let vals = [
            0u64,
            1,
            2,
            0x7f,
            0x80,
            0xff,
            0x7fff_ffff,
            0x8000_0000,
            u64::MAX,
            1 << 62,
            1 << 63,
        ];
        let mut n = 0;
        for &wa in &widths {
            for &wb in &widths {
                for &va in &vals {
                    for &vb in &vals {
                        let (a, b) = (
                            Value::Bits(BitVec::from_u64(wa, va)),
                            Value::Bits(BitVec::from_u64(wb, vb)),
                        );
                        for signed in [false, true] {
                            assert_eq!(
                                cmp_keys(&a, &b, signed),
                                reference(&a, &b, signed),
                                "w{wa}={va:#x} vs w{wb}={vb:#x}, signed={signed}"
                            );
                            n += 1;
                        }
                    }
                }
            }
        }
        assert!(n > 1000);
        // an unknown bit: the vector path (unknown keys compare equal)
        let mut u = BitVec::from_u64(8, 3);
        u.set_bit(0, Bit::X);
        let (a, b) = (Value::Bits(u), Value::Bits(BitVec::from_u64(8, 9)));
        assert_eq!(cmp_keys(&a, &b, false), reference(&a, &b, false));
    }
}
