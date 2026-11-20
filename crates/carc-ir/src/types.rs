// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Names, source locations, time units, the interned type table and constants.

use crate::define_id;
use crate::index::{Idx, IndexVec};
use std::collections::HashMap;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

define_id!(
    /// Interned type.
    TypeId,
    "t"
);
define_id!(
    /// Class in `Design::classes`.
    ClassId,
    "cls"
);
define_id!(
    /// Struct/class field.
    FieldId,
    "fld"
);

/// A cheap-to-clone name.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Symbol(Arc<str>);

impl Symbol {
    /// New symbol.
    pub fn new(s: &str) -> Self {
        Symbol(Arc::from(s))
    }
    /// As str.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl serde::Serialize for Symbol {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}
impl<'de> serde::Deserialize<'de> for Symbol {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(Symbol::new(&s))
    }
}
impl Deref for Symbol {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}
impl From<&str> for Symbol {
    fn from(s: &str) -> Self {
        Symbol::new(s)
    }
}
impl From<String> for Symbol {
    fn from(s: String) -> Self {
        Symbol(Arc::from(s))
    }
}
impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl fmt::Debug for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", &*self.0)
    }
}

/// Source location: index into `SourceMap::files` (`u32::MAX` = none), 1-based line and column.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SrcLoc {
    /// File index.
    pub file: u32,
    /// Line (1-based, 0 = unknown).
    pub line: u32,
    /// Column (1-based, 0 = unknown).
    pub col: u32,
}

impl SrcLoc {
    /// No location.
    pub const NONE: SrcLoc = SrcLoc {
        file: u32::MAX,
        line: 0,
        col: 0,
    };
    /// A location.
    pub const fn new(file: u32, line: u32, col: u32) -> Self {
        SrcLoc { file, line, col }
    }
}

impl Default for SrcLoc {
    fn default() -> Self {
        SrcLoc::NONE
    }
}

/// File table for `SrcLoc`.
#[derive(serde::Serialize, serde::Deserialize, Clone, Default, Debug, PartialEq, Eq)]
pub struct SourceMap {
    /// File names.
    pub files: Vec<String>,
}

impl SourceMap {
    /// Add a file, returning its index.
    pub fn add(&mut self, name: &str) -> u32 {
        if let Some(i) = self.files.iter().position(|f| f == name) {
            return i as u32;
        }
        self.files.push(name.to_string());
        (self.files.len() - 1) as u32
    }
    /// File name of a location, or "".
    pub fn file_name(&self, loc: SrcLoc) -> &str {
        self.files.get(loc.file as usize).map_or("", |s| s.as_str())
    }
}

/// A time unit/precision as a power of ten of seconds: `-9` is 1ns.
#[derive(
    serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord,
)]
pub struct TimeUnit(pub i8);

impl TimeUnit {
    /// 1 ps.
    pub const PS: TimeUnit = TimeUnit(-12);
    /// 1 ns.
    pub const NS: TimeUnit = TimeUnit(-9);
    /// 1 s.
    pub const S: TimeUnit = TimeUnit(0);
}

/// Simulation ticks (units of the global `precision`) in one `unit`: `10^(unit - precision)`, 1 when
/// the unit is not coarser.
pub fn ticks_per_unit(unit: TimeUnit, precision: TimeUnit) -> u64 {
    let e = i32::from(unit.0) - i32::from(precision.0);
    if e > 0 {
        10u64.saturating_pow(e as u32)
    } else {
        1
    }
}

/// Global timescale of the design.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TimeScale {
    /// Default unit.
    pub unit: TimeUnit,
    /// Global simulation precision; one tick of simulation time is this long.
    pub precision: TimeUnit,
}

impl Default for TimeScale {
    fn default() -> Self {
        TimeScale {
            unit: TimeUnit::PS,
            precision: TimeUnit::PS,
        }
    }
}

/// A packed or unpacked dimension `[left:right]`.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Range {
    /// Left bound.
    pub left: i32,
    /// Right bound.
    pub right: i32,
}

impl Range {
    /// Number of elements.
    pub fn len(&self) -> u32 {
        (self.left - self.right).unsigned_abs() + 1
    }
    /// A range is never empty.
    pub fn is_empty(&self) -> bool {
        false
    }
    /// Unpacked storage position of index `i` (0 = the `left` element), or `None` when out of range.
    pub fn position(&self, i: i64) -> Option<u32> {
        let d = (i - self.left as i64) * if self.left >= self.right { -1 } else { 1 };
        if d < 0 || d >= self.len() as i64 {
            None
        } else {
            Some(d as u32)
        }
    }
    /// Packed element offset counted from the LSB end, or `None` when out of range.
    pub fn offset(&self, i: i64) -> Option<u32> {
        let (lo, hi, desc) = if self.left >= self.right {
            (self.right as i64, self.left as i64, true)
        } else {
            (self.left as i64, self.right as i64, false)
        };
        if i < lo || i > hi {
            return None;
        }
        // Element 0 of storage is the lowest-order (rightmost for descending) element.
        Some(if desc {
            (i - lo) as u32
        } else {
            (hi - i) as u32
        })
    }
}

/// Member of a packed struct/union view.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
pub struct PackedField {
    /// Member name.
    pub name: Symbol,
    /// Member type (a `Bits` type).
    pub ty: TypeId,
    /// Bit offset of the member's LSB inside the containing vector.
    pub lsb: u32,
}

/// Structured view of a packed type, kept for `Field`/`Index` places and tracing.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
pub enum PackedView {
    /// Packed struct; the first member is at the MSB end.
    Struct(Vec<PackedField>),
    /// Packed union; all members at `lsb == 0`.
    Union(Vec<PackedField>),
    /// One packed dimension of `elem`s; element 0 (storage) is at the LSB end.
    Array {
        /// The dimension.
        range: Range,
        /// Element type (a `Bits` type).
        elem: TypeId,
    },
}

/// Real-number flavours.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum RealKind {
    /// `real`
    Real,
    /// `shortreal`
    ShortReal,
    /// `realtime`
    RealTime,
}

/// A CIR type (spec section 3).
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Type {
    /// Every integral and packed type.
    Bits {
        /// Width in bits (at least 1).
        width: u32,
        /// Signed.
        signed: bool,
        /// Four-state (`logic`/`reg`/nets) rather than two-state.
        four_state: bool,
        /// Optional structured view.
        view: Option<PackedView>,
    },
    /// Floating-point.
    Real(RealKind),
    /// `string`
    String,
    /// `chandle`
    Chandle,
    /// `event`
    Event,
    /// Fixed-size unpacked array of one dimension (multi-dimensional arrays nest).
    Unpacked {
        /// Element type.
        elem: TypeId,
        /// The dimension.
        range: Range,
    },
    /// Dynamic array.
    Dynamic {
        /// Element type.
        elem: TypeId,
    },
    /// Queue.
    Queue {
        /// Element type.
        elem: TypeId,
        /// `$[N]` bound.
        bound: Option<u32>,
    },
    /// Associative array; `key == None` is the wildcard `[*]`.
    Assoc {
        /// Element type.
        elem: TypeId,
        /// Key type.
        key: Option<TypeId>,
    },
    /// Unpacked struct.
    Struct {
        /// Members.
        fields: Vec<(Symbol, TypeId)>,
    },
    /// Unpacked union.
    Union {
        /// Members.
        fields: Vec<(Symbol, TypeId)>,
    },
    /// Class handle.
    Class(ClassId),
    /// Enumeration.
    Enum {
        /// Base type (`Bits`).
        base: TypeId,
        /// Items.
        items: Vec<(Symbol, ConstBits)>,
    },
    /// No value.
    Void,
    /// The `null` type.
    Null,
}

/// Interned types, shared by all definitions.
#[derive(Clone, Debug, Default)]
pub struct TypeTable {
    types: IndexVec<TypeId, Type>,
    map: HashMap<Type, TypeId>,
}

impl serde::Serialize for TypeTable {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.types.serialize(s)
    }
}
impl<'de> serde::Deserialize<'de> for TypeTable {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let types = IndexVec::<TypeId, Type>::deserialize(d)?;
        let map = types
            .iter_enumerated()
            .map(|(i, t)| (t.clone(), i))
            .collect();
        Ok(TypeTable { types, map })
    }
}

impl TypeTable {
    /// Empty table.
    pub fn new() -> Self {
        Self::default()
    }
    /// Intern a type.
    pub fn intern(&mut self, t: Type) -> TypeId {
        if let Some(&id) = self.map.get(&t) {
            return id;
        }
        let id = self.types.push(t.clone());
        self.map.insert(t, id);
        id
    }
    /// Look a type up without interning.
    pub fn find(&self, t: &Type) -> Option<TypeId> {
        self.map.get(t).copied()
    }
    /// The type for an id.
    pub fn get(&self, id: TypeId) -> &Type {
        &self.types[id]
    }
    /// True if `id` exists.
    pub fn contains(&self, id: TypeId) -> bool {
        self.types.contains(id)
    }
    /// Number of types.
    pub fn len(&self) -> usize {
        self.types.len()
    }
    /// True if there are none.
    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }
    /// All types in id order.
    pub fn iter_enumerated(&self) -> impl Iterator<Item = (TypeId, &Type)> + '_ {
        self.types.iter_enumerated()
    }
    /// Rewrite every type in place, keeping its id (ids may then alias, which is harmless for
    /// readers; the intern map is rebuilt). For tools that need a variant of a whole design, such
    /// as testing the two-state view of a four-state design.
    pub fn rewrite_all(&mut self, mut f: impl FnMut(&Type) -> Type) {
        for t in self.types.iter_mut() {
            *t = f(t);
        }
        self.map = self
            .types
            .iter_enumerated()
            .map(|(i, t)| (t.clone(), i))
            .collect();
    }
    /// Plain `Bits` type without a view.
    pub fn bits(&mut self, width: u32, signed: bool, four_state: bool) -> TypeId {
        self.intern(Type::Bits {
            width,
            signed,
            four_state,
            view: None,
        })
    }
    /// 1-bit unsigned.
    pub fn bit(&mut self, four_state: bool) -> TypeId {
        self.bits(1, false, four_state)
    }
    /// `real`.
    pub fn real(&mut self) -> TypeId {
        self.intern(Type::Real(RealKind::Real))
    }
    /// `string`.
    pub fn string(&mut self) -> TypeId {
        self.intern(Type::String)
    }
    /// `void`.
    pub fn void(&mut self) -> TypeId {
        self.intern(Type::Void)
    }
    /// `event`.
    pub fn event(&mut self) -> TypeId {
        self.intern(Type::Event)
    }
    /// Unpacked array.
    pub fn unpacked(&mut self, elem: TypeId, range: Range) -> TypeId {
        self.intern(Type::Unpacked { elem, range })
    }
    /// `(width, signed, four_state)` of a `Bits` type.
    pub fn bits_info(&self, id: TypeId) -> Option<BitsInfo> {
        match self.get(id) {
            Type::Bits {
                width,
                signed,
                four_state,
                ..
            } => Some(BitsInfo {
                width: *width,
                signed: *signed,
                four_state: *four_state,
            }),
            Type::Enum { base, .. } => self.bits_info(*base),
            _ => None,
        }
    }
    /// Is this a `Bits` (or enum) type.
    pub fn is_bits(&self, id: TypeId) -> bool {
        self.bits_info(id).is_some()
    }

    /// The C layout of an unpacked structure or fixed-size unpacked array argument of a DPI
    /// import (LRM 35.5.6, H.7.3, H.7.8), in the text form of `carcilator_rt::cspec::CSpec`.
    /// `Err` names what cannot cross: strings, dynamic types, unions, classes.
    ///
    /// A member's class follows its CIR type: 2-state signed 8/16/32/64-bit values are
    /// `byte`/`shortint`/`int`/`longint`, other 2-state values `svBitVecVal[]`, 1-bit 4-state
    /// `svLogic`, wider 4-state values `svLogicVecVal[]`, `real` `double`, `shortreal` `float`,
    /// `chandle` a pointer. (The CIR does not keep whether a 2-state unsigned 8/16/64-bit member
    /// was declared `byte unsigned` or `bit [7:0]`; it is read as the vector.)
    pub fn dpi_cspec(&self, id: TypeId) -> Result<String, String> {
        Ok(match self.get(id) {
            Type::Enum { base, .. } => return self.dpi_cspec(*base),
            Type::Bits { .. } => {
                let i = self.bits_info(id).expect("bits type");
                match (i.four_state, i.width) {
                    (false, 1) => "b".into(),
                    (true, 1) => "l".into(),
                    (false, w @ (8 | 16 | 32 | 64)) if i.signed => format!("i{}", w / 8),
                    (false, w) => format!("v{w}"),
                    (true, w) => format!("x{w}"),
                }
            }
            Type::Real(RealKind::ShortReal) => "f".into(),
            Type::Real(_) => "d".into(),
            Type::Chandle => "p".into(),
            Type::Unpacked { elem, range } => format!(
                "A{}{}({})",
                range.len(),
                if range.left >= range.right { 'r' } else { 'f' },
                self.dpi_cspec(*elem)?
            ),
            Type::Struct { fields } => {
                let m: Result<Vec<String>, String> =
                    fields.iter().map(|(_, t)| self.dpi_cspec(*t)).collect();
                format!("S({})", m?.join(","))
            }
            t => return Err(format!("a {t:?} member cannot be part of a DPI aggregate")),
        })
    }
}

/// Shape of a `Bits` type.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct BitsInfo {
    /// Width.
    pub width: u32,
    /// Signed.
    pub signed: bool,
    /// Four-state.
    pub four_state: bool,
}

/// Number of 64-bit limbs for `width` bits.
pub const fn limbs(width: u32) -> usize {
    (width as usize).div_ceil(64)
}

/// A constant bit vector: value and unknown planes over `u64` limbs, LSB first.
///
/// Bit encoding (same as `V3Number`): `0 = (v0,u0)`, `1 = (v1,u0)`, `x = (v0,u1)`, `z = (v1,u1)`.
/// Bits at and above `width` are zero in both planes.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
pub struct ConstBits {
    /// Width in bits.
    pub width: u32,
    /// Signedness of the literal (informational; the type decides).
    pub signed: bool,
    /// Value plane.
    pub value: Vec<u64>,
    /// Unknown plane.
    pub unknown: Vec<u64>,
}

impl ConstBits {
    /// All-zero of `width`.
    pub fn zero(width: u32) -> Self {
        let n = limbs(width);
        ConstBits {
            width,
            signed: false,
            value: vec![0; n],
            unknown: vec![0; n],
        }
    }
    /// Zero-extended or truncated `v`.
    pub fn from_u64(width: u32, v: u64) -> Self {
        let mut c = Self::zero(width);
        if !c.value.is_empty() {
            c.value[0] = v;
        }
        c.normalize();
        c
    }
    /// Sign-extended or truncated `v` (flagged signed).
    pub fn from_i64(width: u32, v: i64) -> Self {
        let mut c = Self::zero(width);
        for (i, w) in c.value.iter_mut().enumerate() {
            *w = if i == 0 {
                v as u64
            } else if v < 0 {
                u64::MAX
            } else {
                0
            };
        }
        c.signed = true;
        c.normalize();
        c
    }
    /// Mask the bits at and above `width`.
    pub fn normalize(&mut self) {
        let rem = self.width % 64;
        if rem != 0 {
            let m = (1u64 << rem) - 1;
            if let Some(w) = self.value.last_mut() {
                *w &= m;
            }
            if let Some(w) = self.unknown.last_mut() {
                *w &= m;
            }
        }
    }
    /// True if any bit is x or z.
    pub fn has_unknown(&self) -> bool {
        self.unknown.iter().any(|&w| w != 0)
    }
    /// Low 64 bits of the value plane (two-state view).
    pub fn low_u64(&self) -> u64 {
        self.value.first().copied().unwrap_or(0)
    }
    /// Parse a Verilog literal such as `8'hff`, `4'sb10x1`, `16'd1000`, `'h1F` (32 bits) or
    /// a bare decimal `42` (32 bits, signed). Underscores are ignored.
    pub fn parse(lit: &str) -> Result<Self, String> {
        let s: String = lit.chars().filter(|&c| c != '_').collect();
        let Some(q) = s.find('\'') else {
            let v: i64 = s.parse().map_err(|_| format!("bad literal {lit:?}"))?;
            return Ok(Self::from_i64(32, v));
        };
        let width: u32 = if q == 0 {
            32
        } else {
            s[..q]
                .parse()
                .map_err(|_| format!("bad width in {lit:?}"))?
        };
        let rest = &s[q + 1..];
        let (signed, rest) = match rest.strip_prefix(['s', 'S']) {
            Some(r) => (true, r),
            None => (false, rest),
        };
        let mut chars = rest.chars();
        let base = chars
            .next()
            .ok_or_else(|| format!("missing base in {lit:?}"))?
            .to_ascii_lowercase();
        let digits: Vec<char> = chars.collect();
        let mut c = Self::zero(width);
        c.signed = signed;
        match base {
            'b' | 'o' | 'h' => {
                let bpd = match base {
                    'b' => 1,
                    'o' => 3,
                    _ => 4,
                };
                let mut pos = 0u32;
                // Digits are MSB first; walk from the LSB end.
                let mut last: Option<(bool, bool)> = None;
                for &d in digits.iter().rev() {
                    let (v, u): (u32, bool) = match d.to_ascii_lowercase() {
                        'x' => (0, true),
                        'z' | '?' => (0xf, true),
                        ch => (
                            ch.to_digit(16)
                                .filter(|x| *x < (1 << bpd))
                                .ok_or_else(|| format!("bad digit {d:?} in {lit:?}"))?,
                            false,
                        ),
                    };
                    let is_z = u && v == 0xf;
                    last = Some((u, is_z));
                    for b in 0..bpd {
                        if pos + b >= width {
                            break;
                        }
                        let idx = ((pos + b) / 64) as usize;
                        let bit = 1u64 << ((pos + b) % 64);
                        if (v >> b) & 1 == 1 {
                            c.value[idx] |= bit;
                        }
                        if u {
                            c.unknown[idx] |= bit;
                        }
                    }
                    pos += bpd;
                }
                // x/z in the leading digit extends to the full width.
                if let Some((true, is_z)) = last
                    && pos < width
                {
                    for p in pos..width {
                        let idx = (p / 64) as usize;
                        let bit = 1u64 << (p % 64);
                        c.unknown[idx] |= bit;
                        if is_z {
                            c.value[idx] |= bit;
                        }
                    }
                }
            }
            'd' => {
                if digits.len() == 1 && matches!(digits[0], 'x' | 'X' | 'z' | 'Z' | '?') {
                    for i in 0..c.unknown.len() {
                        c.unknown[i] = u64::MAX;
                        if digits[0] != 'x' && digits[0] != 'X' {
                            c.value[i] = u64::MAX;
                        }
                    }
                } else {
                    for &d in &digits {
                        let dv = d
                            .to_digit(10)
                            .ok_or_else(|| format!("bad digit {d:?} in {lit:?}"))?
                            as u64;
                        let mut carry = dv;
                        for w in c.value.iter_mut() {
                            let t = (*w as u128) * 10 + carry as u128;
                            *w = t as u64;
                            carry = (t >> 64) as u64;
                        }
                    }
                }
            }
            _ => return Err(format!("bad base in {lit:?}")),
        }
        c.normalize();
        Ok(c)
    }
}

/// A constant (spec section 4.2).
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
pub enum Const {
    /// Packed bit vector (two- or four-state; the op's type decides which).
    Bits(ConstBits),
    /// Floating-point.
    Real(f64),
    /// String.
    Str(String),
    /// `null` handle.
    Null,
    /// Aggregate literal: unpacked array/struct elements in storage order.
    Aggregate(Vec<Const>),
}

impl Const {
    /// Unsigned integer constant.
    pub fn uint(width: u32, v: u64) -> Self {
        Const::Bits(ConstBits::from_u64(width, v))
    }
    /// Signed integer constant.
    pub fn sint(width: u32, v: i64) -> Self {
        Const::Bits(ConstBits::from_i64(width, v))
    }
}

/// Convenience: build an id from a raw index.
pub fn id<I: Idx>(i: usize) -> I {
    I::new(i)
}
