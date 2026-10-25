// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Four-state arbitrary-width constants (port of Verilator V3Number).
//!
//! Mirrors `src/V3Number.h` / `src/V3Number.cpp` of the reference Verilator: the data model,
//! setters, accessors and predicates live here (`V3Number.cpp:407-690` and `976-1375`, plus
//! the header's inline accessors); literal parsing is in [`parse`] (`V3Number.cpp:133-395`),
//! printing in `ascii` (`V3Number.cpp:542-1105`) and the `op*` family in `ops`
//! (`V3Number.cpp:1379-2852`).
//!
//! Bit encoding (as in Verilator): each bit is a `(value, value_x)` pair,
//! `00 = 0`, `10 = 1`, `01 = z`, `11 = x`.
//!
//! Conventions kept from the C++:
//! * `op_*(&mut self, lhs, rhs)` -- `self` is the *output*; its width is chosen by the caller
//!   before the call (Verilator: "`this` is the output, as we need the output width before
//!   some computations").
//! * Problems are reported through [`diag`] rather than aborting; a violated `UASSERT` panics.
//! * `v3Global.opt.*` is replaced by the thread-local [`opts`].
//!
//! Not ported: `toHash` (needs `V3Hash`), `displayedEnum*` (need the AST), `selfTest`,
//! the `AstNode`/`FileLine` error-location plumbing.

#![forbid(unsafe_op_in_unsafe_fn)]
// The ported code mirrors the C++ control flow one-to-one; keep that shape for reviewability.
#![allow(
    clippy::manual_ignore_case_cmp,
    clippy::if_same_then_else,
    clippy::should_implement_trait
)]

mod ascii;
mod cfmt;
mod ops;
mod parse;

pub mod diag;
pub mod opts;

pub use ascii::VFormatAttr;
use smallvec::{SmallVec, smallvec};

/// `VL_EDATASIZE`: bits per storage word.
pub(crate) const EDATASIZE: i32 = 32;

/// `VL_MASK_I(nbits)`: mask of the low `nbits & 31` bits, or all ones when that is zero.
pub(crate) fn mask_i(nbits: i32) -> u32 {
    let b = (nbits & 31) as u32;
    if b != 0 { (1u32 << b) - 1 } else { !0u32 }
}

/// `V3NumberData::V3NumberDataType` (without `UNINITIALIZED`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataType {
    /// Four-state vector.
    Logic,
    /// IEEE double stored in the low 64 bits.
    Double,
    /// SystemVerilog string.
    String,
}

/// A four-state, arbitrary-width constant (`V3Number`).
#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    pub(crate) width: i32,
    pub(crate) ty: DataType,
    pub(crate) value: SmallVec<[u32; 2]>,
    pub(crate) value_x: SmallVec<[u32; 2]>,
    pub(crate) string: Vec<u8>,
    pub(crate) sized: bool,
    pub(crate) signed: bool,
    pub(crate) is_1step: bool,
    pub(crate) is_null: bool,
    pub(crate) from_string: bool,
    pub(crate) auto_extend: bool,
    pub(crate) has_orig_param_name: bool,
}

/// x86-64 `cvttsd2si`: truncate, with the "integer indefinite" value on NaN or overflow.
pub(crate) fn x86_f64_to_i64(v: f64) -> i64 {
    if v.is_nan() || !(-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&v) {
        i64::MIN
    } else {
        v as i64
    }
}

/// GCC's x86-64 `static_cast<uint64_t>(double)` sequence (out of range values wrap, not saturate).
pub(crate) fn x86_f64_to_u64(v: f64) -> u64 {
    const TWO63: f64 = 9_223_372_036_854_775_808.0;
    if v.is_nan() || v < TWO63 {
        x86_f64_to_i64(v) as u64
    } else {
        (x86_f64_to_i64(v - TWO63) as u64) ^ (1u64 << 63)
    }
}

fn words_for(width: i32) -> usize {
    ((width + 31) / 32) as usize
}

/// A 32-bit zero, so AST payloads holding a `Number` can derive `Default`.
impl Default for Number {
    fn default() -> Number {
        Number::new(32)
    }
}

// CONSTRUCTORS  (V3Number.h:529-610)
impl Number {
    /// `AstAtoN::ATOREAL` marker for [`Number::op_ato_n`].
    pub const ATOREAL: i32 = -1;

    /// `V3Number::init(nodep, swidth, sized)`: zero-filled logic number.
    fn init(swidth: i32, sized: bool) -> Number {
        let (swidth, sized) = if swidth == 0 {
            (1, false)
        } else {
            (swidth, sized)
        };
        let words = words_for(swidth);
        Number {
            width: swidth,
            ty: DataType::Logic,
            value: smallvec![0; words],
            value_x: smallvec![0; words],
            string: Vec::new(),
            sized,
            signed: false,
            is_1step: false,
            is_null: false,
            from_string: false,
            auto_extend: false,
            has_orig_param_name: false,
        }
    }

    /// `V3Number(nodep, width)`: zeroed number; `width == 0` means unsized (1 bit).
    pub fn new(width: i32) -> Number {
        Number::init(width, width > 0)
    }

    /// `V3Number(nodep, width, value, sized)`.
    pub fn with_value(width: i32, value: u32, sized: bool) -> Number {
        let mut n = Number::init(width, sized);
        n.value[0] = value;
        n.op_clean_this(false);
        n
    }

    /// `V3Number(nodep, width, value)` for a 64-bit value (the C++ constructor takes 32 bits).
    pub fn from_u64(width: i32, value: u64) -> Number {
        let mut n = Number::init(width, width > 0);
        n.set_quad(value);
        n
    }

    /// `V3Number(nodep, width, const V3Number& value)`: new width, value via `op_assign`.
    pub fn with_width_of(width: i32, value: &Number) -> Number {
        let mut n = Number::init(width, width > 0);
        n.op_assign(value);
        n
    }

    /// `V3Number(nodep, Double, value)`.
    pub fn from_f64(value: f64) -> Number {
        let mut n = Number::init(64, true);
        n.set_double(value);
        n
    }

    /// `V3Number(nodep, String, value)`.
    pub fn from_str(value: &str) -> Number {
        Number::from_bytes_string(value.as_bytes())
    }

    /// `V3Number(nodep, String, value)` for arbitrary bytes.
    pub fn from_bytes_string(value: &[u8]) -> Number {
        let mut n = Number::init(1, false);
        n.set_string(value);
        n.from_string = true;
        n
    }

    /// `V3Number(nodep, VerilogStringLiteral, str)`: 8 bits per character (`V3Number.cpp:100`).
    pub fn from_string_literal(s: &[u8]) -> Number {
        let mut n;
        if s.is_empty() {
            n = Number::init(8, true);
        } else {
            n = Number::init((s.len() as i32 * 8).max(1), true);
            for (pos, &ch) in s.iter().enumerate() {
                let topos = s.len() - 1 - pos;
                for bit in 0..8 {
                    if u32::from(ch) & (1 << bit) != 0 {
                        n.value[topos / 4] |= 1u32 << (bit + (topos % 4) * 8);
                    }
                }
            }
        }
        n.from_string = true;
        n.op_clean_this(true);
        n
    }

    /// `V3Number(nodep, OneStep)`.
    pub fn one_step() -> Number {
        let mut n = Number::init(64, true);
        n.is_1step = true;
        n
    }

    /// `V3Number(nodep, Null)`.
    pub fn null() -> Number {
        let mut n = Number::init(1, false);
        n.is_null = true;
        n.auto_extend = true;
        n
    }

    /// `V3Number(const V3Number* nump, int width)`: sibling zero number of the given width.
    pub fn new_like(&self, width: i32) -> Number {
        Number::new(width)
    }

    /// `V3Number(const V3Number* nump, int width, uint32_t value)`.
    pub fn new_like_value(&self, width: i32, value: u32) -> Number {
        Number::with_value(width, value, true)
    }

    /// `V3Number::width(int width, bool sized)`: set sizedness and resize (zero-filled growth).
    pub fn set_width(&mut self, width: i32, sized: bool) {
        self.sized = sized;
        self.resize(width);
    }

    /// `V3NumberData::resize`.
    fn resize(&mut self, bits: i32) {
        if self.width == bits {
            return;
        }
        let words = words_for(bits);
        self.value.resize(words, 0);
        self.value_x.resize(words, 0);
        self.width = bits;
    }
}

// ACCESSORS  (V3Number.h:420-520, 660-745)
impl Number {
    /// Width in bits.
    pub fn width(&self) -> i32 {
        self.width
    }
    /// Number of 32-bit storage words.
    pub fn words(&self) -> usize {
        words_for(self.width)
    }
    pub(crate) fn hi_word_mask(&self) -> u32 {
        mask_i(self.width)
    }
    /// True if the width was given explicitly (`sized()`).
    pub fn sized(&self) -> bool {
        self.sized
    }
    /// `autoExtend()`: set for `'0 '1 'x 'z`.
    pub fn auto_extend(&self) -> bool {
        self.auto_extend
    }
    /// `isFromString()`.
    pub fn is_from_string(&self) -> bool {
        self.from_string
    }
    /// `hasOrigParamName()`.
    pub fn has_orig_param_name(&self) -> bool {
        self.has_orig_param_name
    }
    /// `hasOrigParamName(bool)`.
    pub fn set_has_orig_param_name(&mut self, flag: bool) {
        self.has_orig_param_name = flag;
    }
    /// `dataType()`.
    pub fn data_type(&self) -> DataType {
        self.ty
    }
    /// `isSigned()`: only meaningful for numbers parsed from text.
    pub fn is_signed(&self) -> bool {
        self.signed
    }
    /// `isSigned(bool)`.
    pub fn set_signed(&mut self, signed: bool) {
        self.signed = signed;
    }
    /// `isDouble()`.
    pub fn is_double(&self) -> bool {
        self.ty == DataType::Double
    }
    /// `isString()`.
    pub fn is_string(&self) -> bool {
        self.ty == DataType::String
    }
    /// `isOpaque()`.
    pub fn is_opaque(&self) -> bool {
        self.is_double() || self.is_string()
    }
    /// `isNumber()`: logic or double.
    pub fn is_number(&self) -> bool {
        self.ty != DataType::String
    }
    /// `is1Step()`.
    pub fn is_1step(&self) -> bool {
        self.is_1step
    }
    /// `isNull()`.
    pub fn is_null(&self) -> bool {
        self.is_null
    }
    /// `isNegative()`: the MSB is 1.
    pub fn is_negative(&self) -> bool {
        !self.is_string() && self.bit_is1(self.width - 1)
    }
    /// `isMsbXZ()`.
    pub fn is_msb_xz(&self) -> bool {
        self.bit_is_xz(self.width - 1)
    }

    /// Word `i` of the value plane; words past the storage read as 0.
    pub(crate) fn wv(&self, i: usize) -> u32 {
        self.value.get(i).copied().unwrap_or(0)
    }
    /// Word `i` of the X plane; words past the storage read as 0.
    pub(crate) fn wx(&self, i: usize) -> u32 {
        self.value_x.get(i).copied().unwrap_or(0)
    }
    pub(crate) fn set_w(&mut self, i: usize, v: u32, x: u32) {
        self.value[i] = v;
        self.value_x[i] = x;
    }

    /// `setBit`: bits at or past the width are ignored.  `value`: `0/'0'`, `1/'1'`, `2/'z'`,
    /// anything else is X.
    pub fn set_bit(&mut self, bit: i32, value: u8) {
        if bit >= self.width || bit < 0 {
            return;
        }
        let mask = 1u32 << (bit & 31);
        let w = (bit / 32) as usize;
        match value {
            b'0' | 0 => {
                self.value[w] &= !mask;
                self.value_x[w] &= !mask;
            }
            b'1' | 1 => {
                self.value[w] |= mask;
                self.value_x[w] &= !mask;
            }
            b'z' | 2 => {
                self.value[w] &= !mask;
                self.value_x[w] |= mask;
            }
            _ => {
                self.value[w] |= mask;
                self.value_x[w] |= mask;
            }
        }
    }

    /// `bitIs`: one of `b'0'`, `b'1'`, `b'z'`, `b'x'`; never sign extends (out of range is 0).
    pub(crate) fn bit_is(&self, bit: i32) -> u8 {
        if bit >= self.width || bit < 0 {
            return b'0';
        }
        let w = (bit / 32) as usize;
        let m = 1u32 << (bit & 31);
        let idx =
            usize::from(self.value[w] & m != 0) | (usize::from(self.value_x[w] & m != 0) << 1);
        b"01zx"[idx]
    }

    /// `bitIs0`: past the MSB is 0 unless the MSB is X/Z.
    pub fn bit_is0(&self, bit: i32) -> bool {
        if !self.is_number() || bit < 0 {
            return false;
        }
        if bit >= self.width {
            return !self.bit_is_xz(self.width - 1);
        }
        let w = (bit / 32) as usize;
        (self.value[w] | self.value_x[w]) & (1u32 << (bit & 31)) == 0
    }
    /// `bitIs1`.
    pub fn bit_is1(&self, bit: i32) -> bool {
        if !self.is_number() || bit < 0 || bit >= self.width {
            return false;
        }
        let w = (bit / 32) as usize;
        let m = 1u32 << (bit & 31);
        self.value[w] & m != 0 && self.value_x[w] & m == 0
    }
    /// `bitIs1Extend`: sign extends.
    pub fn bit_is1_extend(&self, bit: i32) -> bool {
        if !self.is_number() || bit < 0 {
            return false;
        }
        if bit >= self.width {
            return self.bit_is1_extend(self.width - 1);
        }
        let w = (bit / 32) as usize;
        let m = 1u32 << (bit & 31);
        self.value[w] & m != 0 && self.value_x[w] & m == 0
    }
    /// `bitIsX`.  Quirk kept from the C++: past the MSB it answers `bitIsZ(width-1)`.
    pub fn bit_is_x(&self, bit: i32) -> bool {
        if !self.is_number() || bit < 0 {
            return false;
        }
        if bit >= self.width {
            return self.bit_is_z(self.width - 1);
        }
        let w = (bit / 32) as usize;
        let m = 1u32 << (bit & 31);
        self.value[w] & m != 0 && self.value_x[w] & m != 0
    }
    /// `bitIsXZ`.
    pub fn bit_is_xz(&self, bit: i32) -> bool {
        if !self.is_number() || bit < 0 {
            return false;
        }
        if bit >= self.width {
            return self.bit_is_xz(self.width - 1);
        }
        let w = (bit / 32) as usize;
        self.value_x[w] & (1u32 << (bit & 31)) != 0
    }
    /// `bitIsZ`.
    pub fn bit_is_z(&self, bit: i32) -> bool {
        if !self.is_number() || bit < 0 {
            return false;
        }
        if bit >= self.width {
            return self.bit_is_z(self.width - 1);
        }
        let w = (bit / 32) as usize;
        let m = 1u32 << (bit & 31);
        self.value[w] & m == 0 && self.value_x[w] & m != 0
    }

    /// `bitsValue`: `nbits` bits starting at `lsb`, X/Z read as 0.
    pub(crate) fn bits_value(&self, lsb: i32, nbits: i32) -> u32 {
        let mut v = 0u32;
        for bitn in 0..nbits {
            v |= u32::from(self.bit_is1(lsb + bitn)) << bitn;
        }
        v
    }

    pub(crate) fn count_x(&self, lsb: i32, nbits: i32) -> i32 {
        let mut count = 0;
        for bitn in 0..nbits {
            if lsb + bitn >= self.width {
                return count;
            }
            if self.bit_is_x(lsb + bitn) {
                count += 1;
            }
        }
        count
    }
    pub(crate) fn count_z(&self, lsb: i32, nbits: i32) -> i32 {
        let mut count = 0;
        for bitn in 0..nbits {
            if lsb + bitn >= self.width {
                return count;
            }
            if self.bit_is_z(lsb + bitn) {
                count += 1;
            }
        }
        count
    }
}

// SETTERS  (V3Number.cpp:437-537)
impl Number {
    /// `setString`: make this a string number.
    pub fn set_string(&mut self, s: &[u8]) -> &mut Self {
        self.ty = DataType::String;
        self.string = s.to_vec();
        self
    }
    /// `setZero`.
    pub fn set_zero(&mut self) -> &mut Self {
        for i in 0..self.words() {
            self.set_w(i, 0, 0);
        }
        self
    }
    /// `setQuad`.
    pub fn set_quad(&mut self, value: u64) -> &mut Self {
        self.set_zero();
        self.value[0] = (value & 0xffff_ffff) as u32;
        if self.width > 32 {
            self.value[1] = ((value >> 32) & 0xffff_ffff) as u32;
        }
        self.op_clean_this(false);
        self
    }
    /// `setLong`.
    pub fn set_long(&mut self, value: u32) -> &mut Self {
        self.set_zero();
        self.value[0] = value;
        self.op_clean_this(false);
        self
    }
    /// `setLongS`.
    pub fn set_long_s(&mut self, value: i32) -> &mut Self {
        self.set_long(value as u32)
    }
    /// `setDouble`: width must be 64.
    pub fn set_double(&mut self, value: f64) -> &mut Self {
        assert!(self.width == 64, "Real operation on wrong sized number");
        self.ty = DataType::Double;
        let bits = value.to_bits();
        for i in 2..self.words() {
            self.set_w(i, 0, 0);
        }
        self.value[0] = (bits & 0xffff_ffff) as u32;
        self.value[1] = (bits >> 32) as u32;
        self
    }
    /// `setSingleBits` (private in C++): word 0 gets the 1-bit state, upper words are cleared.
    pub(crate) fn set_single_bits(&mut self, value: u8) -> &mut Self {
        for i in 1..self.words() {
            self.set_w(i, 0, 0);
        }
        let v = u32::from(matches!(value, b'1' | b'x' | 1 | 3));
        let x = u32::from(matches!(value, b'z' | b'x' | 2 | 3));
        self.set_w(0, v, x);
        self
    }
    /// `setAllBits0`.
    pub fn set_all_bits0(&mut self) -> &mut Self {
        self.set_zero()
    }
    /// `setAllBits1`.
    pub fn set_all_bits1(&mut self) -> &mut Self {
        for i in 0..self.words() {
            self.set_w(i, !0, 0);
        }
        self.op_clean_this(false);
        self
    }
    /// `setAllBitsX`.
    pub fn set_all_bits_x(&mut self) -> &mut Self {
        for i in 0..self.words() {
            self.set_w(i, !0, !0);
        }
        self.op_clean_this(false);
        self
    }
    /// `setAllBitsZ`.
    pub fn set_all_bits_z(&mut self) -> &mut Self {
        for i in 0..self.words() {
            self.set_w(i, 0, !0);
        }
        self.op_clean_this(false);
        self
    }
    /// `setAllBitsXRemoved`: X, or after V3Unknown the `--x-assign` replacement.
    pub fn set_all_bits_x_removed(&mut self) -> &mut Self {
        if !opts::const_remove_xs() {
            self.set_all_bits_x()
        } else if opts::get().x_assign == "1" {
            self.set_all_bits1()
        } else {
            self.set_all_bits0()
        }
    }
    /// `setValue1`.
    pub fn set_value1(&mut self) -> &mut Self {
        self.set_w(0, 1, 0);
        for i in 1..self.words() {
            self.set_w(i, 0, 0);
        }
        self
    }
    /// `setBitX0`.
    pub fn set_bit_x0(&mut self, bit: i32) {
        self.set_bit(bit, if opts::const_remove_xs() { 0 } else { b'x' });
    }
    /// `setMask`: `nbits` ones starting at `lsb`.
    pub fn set_mask(&mut self, nbits: i32, lsb: i32) -> &mut Self {
        self.set_zero();
        assert!(lsb >= 0, "Negative destination bit range");
        self.fill_bits(lsb, 0.max(nbits.min(self.width - lsb)), 1);
        self
    }

    /// `fillBits` (`V3Number.cpp:1625`): set `width` bits from `dest_lsb` to `value`.
    pub(crate) fn fill_bits(&mut self, dest_lsb: i32, width: i32, value: u8) {
        assert!(dest_lsb >= 0 && width >= 0, "Negative bit range");
        if width == 0 {
            return;
        }
        assert!(
            width <= self.width - dest_lsb,
            "Destination bit range exceeds number width"
        );
        let value_word = if matches!(value, b'1' | b'x' | 1 | 3) {
            !0u32
        } else {
            0
        };
        let x_word = if matches!(value, b'z' | b'x' | 2 | 3) {
            !0u32
        } else {
            0
        };
        let first_word = (dest_lsb >> 5) as usize;
        let last_word = ((dest_lsb + width - 1) >> 5) as usize;
        for word in first_word..=last_word {
            let word_lsb = if word == first_word { dest_lsb & 31 } else { 0 };
            let word_msb = if word == last_word {
                (dest_lsb + width - 1) & 31
            } else {
                31
            };
            let mask = mask_i(word_msb - word_lsb + 1) << word_lsb;
            self.value[word] = (self.value[word] & !mask) | (value_word & mask);
            self.value_x[word] = (self.value_x[word] & !mask) | (x_word & mask);
        }
    }

    /// `copyBits` (`V3Number.cpp:1644`).
    pub(crate) fn copy_bits(
        &mut self,
        dest_lsb: i32,
        source: &Number,
        source_lsb: i32,
        width: i32,
    ) {
        assert!(
            dest_lsb >= 0 && source_lsb >= 0 && width >= 0,
            "Negative bit range"
        );
        if width == 0 {
            return;
        }
        assert!(
            width <= self.width - dest_lsb,
            "Destination bit range exceeds number width"
        );
        assert!(
            width <= source.width - source_lsb,
            "Source bit range exceeds number width"
        );
        let first_word = (dest_lsb >> 5) as usize;
        let last_word = ((dest_lsb + width - 1) >> 5) as usize;
        for dest_word in first_word..=last_word {
            let dest_bit = dest_lsb.max(dest_word as i32 * EDATASIZE);
            let dest_offset = dest_bit & 31;
            let source_bit = source_lsb + dest_bit - dest_lsb;
            let source_word = (source_bit >> 5) as usize;
            let source_offset = source_bit & 31;
            let copy_width = (width - (dest_bit - dest_lsb)).min(EDATASIZE - dest_offset);
            let mask = mask_i(copy_width) << dest_offset;

            let mut value = source.wv(source_word) >> source_offset;
            let mut value_x = source.wx(source_word) >> source_offset;
            if source_offset != 0 && copy_width > EDATASIZE - source_offset {
                value |= source.wv(source_word + 1) << (EDATASIZE - source_offset);
                value_x |= source.wx(source_word + 1) << (EDATASIZE - source_offset);
            }
            self.value[dest_word] =
                (self.value[dest_word] & !mask) | ((value << dest_offset) & mask);
            self.value_x[dest_word] =
                (self.value_x[dest_word] & !mask) | ((value_x << dest_offset) & mask);
        }
    }

    /// `opCleanThis` (`V3Number.cpp:2582`): clear bits above the width.
    pub(crate) fn op_clean_this(&mut self, warn_on_truncation: bool) {
        assert!(
            self.ty == DataType::Logic,
            "Number operation called with non-logic argument"
        );
        let last = self.words() - 1;
        let (v, x) = (self.value[last], self.value_x[last]);
        let new_v = v & self.hi_word_mask();
        let new_x = x & self.hi_word_mask();
        if warn_on_truncation && (new_v != v || new_x != x) {
            // Displaying in decimal avoids hiWordMask truncation
            let shown =
                String::from_utf8_lossy(&self.displayed("%d", VFormatAttr::Unsigned)).into_owned();
            diag::warn(
                diag::Code::WidthTrunc,
                format!("Value too large for {} bit number: {}", self.width, shown),
            );
        }
        self.value[last] = new_v;
        self.value_x[last] = new_x;
    }
}

// STATICS  (V3Number.cpp:410-432)
impl Number {
    /// `epsilonEqual`.
    pub fn epsilon_equal(a: f64, b: f64) -> bool {
        (a - b).abs() <= f64::EPSILON * 1.0f64.max(a.max(b))
    }
    /// `epsilonIntegral`.
    pub fn epsilon_integral(a: f64) -> bool {
        let dint = (a as i64) as f64;
        Number::epsilon_equal(a, dint)
            || Number::epsilon_equal(a, dint - 1.0)
            || Number::epsilon_equal(a, dint + 1.0)
    }
    /// `log2b`.
    pub fn log2b(num: u32) -> i32 {
        for bit in (1..=31).rev() {
            if u64::from(num) & (1u64 << bit) != 0 {
                return bit;
            }
        }
        0
    }
    /// `log2bQuad`.
    pub fn log2b_quad(num: u64) -> i32 {
        if num >> 32 != 0 {
            return 32 + Number::log2b((num >> 32) as u32);
        }
        Number::log2b(num as u32)
    }
}

// PREDICATES AND CONVERSIONS  (V3Number.cpp:1110-1375)
impl Number {
    /// `hasZ`.
    pub fn has_z(&self) -> bool {
        if self.is_string() {
            return false;
        }
        (0..self.words()).any(|i| !self.value[i] & self.value_x[i] != 0)
    }
    /// `isAllZ`.
    pub fn is_all_z(&self) -> bool {
        if self.is_double() || self.is_string() {
            return false;
        }
        for i in 0..self.words() {
            let mask = if i == self.words() - 1 {
                self.hi_word_mask()
            } else {
                !0u32
            };
            if ((!self.value[i] & self.value_x[i]) & mask) != mask {
                return false;
            }
        }
        true
    }
    /// `isAllX`.
    pub fn is_all_x(&self) -> bool {
        if self.is_double() || self.is_string() {
            return false;
        }
        let mut mask = self.hi_word_mask();
        for i in (0..self.words()).rev() {
            if (self.value[i] & self.value_x[i]) ^ mask != 0 {
                return false;
            }
            mask = !0;
        }
        true
    }
    /// `isEqZero`.
    pub fn is_eq_zero(&self) -> bool {
        if self.is_string() {
            return self.string.is_empty();
        }
        (0..self.words()).all(|i| self.value[i] == 0 && self.value_x[i] == 0)
    }
    /// `isNeqZero`.
    pub fn is_neq_zero(&self) -> bool {
        if self.is_string() {
            return !self.string.is_empty();
        }
        (0..self.words()).any(|i| self.value[i] & !self.value_x[i] != 0)
    }
    /// `isBitsZero`.
    pub fn is_bits_zero(&self, msb: i32, lsb: i32) -> bool {
        (lsb..=msb).all(|i| self.bit_is0(i))
    }
    /// `isEqOne`.
    pub fn is_eq_one(&self) -> bool {
        if self.value[0] != 1 || self.value_x[0] != 0 {
            return false;
        }
        (1..self.words()).all(|i| self.value[i] == 0 && self.value_x[i] == 0)
    }
    /// `isEqAllOnes(optwidth)`; `0` means the full width.
    pub fn is_eq_all_ones(&self, optwidth: i32) -> bool {
        let optwidth = if optwidth == 0 { self.width } else { optwidth };
        (0..optwidth).all(|bit| self.bit_is1(bit))
    }
    /// `isFourState`: any X or Z bit.
    pub fn is_four_state(&self) -> bool {
        if self.is_double() || self.is_string() {
            return false;
        }
        (0..self.words()).any(|i| self.value_x[i] != 0)
    }
    /// `isAnyX`.
    pub fn is_any_x(&self) -> bool {
        if self.is_double() || self.is_string() {
            return false;
        }
        (0..self.words()).any(|i| self.value[i] & self.value_x[i] != 0)
    }
    /// `isAnyXZ`.
    pub fn is_any_xz(&self) -> bool {
        if self.is_double() || self.is_string() {
            return false;
        }
        (0..self.words()).any(|i| self.value_x[i] != 0)
    }
    /// `isAnyZ`.
    pub fn is_any_z(&self) -> bool {
        if self.is_double() || self.is_string() {
            return false;
        }
        (0..self.words()).any(|i| !self.value[i] & self.value_x[i] != 0)
    }
    /// `isLtXZ`: `operator<` including X/Z for sort ordering.
    pub fn is_lt_xz(&self, rhs: &Number) -> bool {
        if self.is_string() {
            return self.to_string_bytes() < rhs.to_string_bytes();
        }
        if self.is_double() {
            return self.to_double() < rhs.to_double();
        }
        for bit in 0..self.width.max(rhs.width) {
            if self.bit_is1(bit) && rhs.bit_is0(bit) {
                return true;
            }
            if rhs.bit_is1(bit) && self.bit_is0(bit) {
                return false;
            }
            if self.bit_is_xz(bit) {
                return true;
            }
            if rhs.bit_is_xz(bit) {
                return false;
            }
        }
        false
    }
    /// `isCaseEq`: `===` on the representation (width, value and X planes).
    pub fn is_case_eq(&self, rhs: &Number) -> bool {
        if self.is_string() {
            return self.to_string_bytes() == rhs.to_string_bytes();
        }
        if self.is_double() {
            return self.to_double() == rhs.to_double();
        }
        if self.width != rhs.width {
            return false;
        }
        (0..self.words()).all(|i| self.value[i] == rhs.wv(i) && self.value_x[i] == rhs.wx(i))
    }
    /// `widthToFit`: minimum width that can represent this number.
    pub fn width_to_fit(&self) -> i32 {
        for bit in (1..self.width).rev() {
            if !self.bit_is0(bit) {
                return bit + 1;
            }
        }
        1
    }
    /// `fitsInUInt`.
    pub fn fits_in_uint(&self) -> bool {
        if self.is_four_state() {
            return false;
        }
        (1..self.words()).all(|i| self.value[i] == 0)
    }
    /// `toUInt`.  A value too wide raises a [`diag`] error (as `v3error` does) and the low word
    /// is returned.  Panics on four-state input (`UASSERT`).
    pub fn to_uint(&self) -> u32 {
        assert!(
            !self.is_four_state(),
            "toUInt with 4-state {}",
            self.ascii()
        );
        if !self.fits_in_uint() {
            diag::error(format!(
                "Value too wide for 32-bits expected in this context {}",
                self.ascii()
            ));
        }
        self.value[0]
    }
    /// `toDouble`.
    pub fn to_double(&self) -> f64 {
        assert!(
            self.is_double() && self.width == 64,
            "Real operation on wrong sized/non-real number"
        );
        f64::from_bits(u64::from(self.value[0]) | (u64::from(self.value[1]) << 32))
    }
    /// `toSInt`.
    pub fn to_sint(&self) -> i32 {
        if self.signed {
            let v = self.to_uint();
            // `1UL << (width-1)` is a 64-bit shift (x86 masks the count to 6 bits).
            let sign_bit = 1u64.wrapping_shl((self.width - 1) as u32);
            let sign_extend = (u64::from(v) & sign_bit).wrapping_neg() as u32;
            (v | sign_extend) as i32
        } else {
            self.to_uint() as i32
        }
    }
    /// `toUQuad`.
    pub fn to_uquad(&self) -> u64 {
        assert!(
            !self.is_four_state(),
            "toUQuad with 4-state {}",
            self.ascii()
        );
        if self.is_double() {
            return x86_f64_to_u64(self.to_double());
        }
        for i in 2..self.words() {
            if self.value[i] != 0 {
                diag::error(format!(
                    "Value too wide for 64-bits expected in this context {}",
                    self.ascii()
                ));
                break;
            }
        }
        if self.width <= 32 {
            return u64::from(self.to_uint());
        }
        (u64::from(self.value[1]) << 32) | u64::from(self.value[0])
    }
    /// `toSQuad`.
    pub fn to_squad(&self) -> i64 {
        if self.is_double() {
            return x86_f64_to_i64(self.to_double());
        }
        let v = self.to_uquad();
        let sign_bit = 1u64.wrapping_shl((self.width - 1) as u32);
        let sign_extend = (v & sign_bit).wrapping_neg();
        (v | sign_extend) as i64
    }
    /// `toString` as raw bytes: NUL bytes are dropped (IEEE says `\000` are removed).
    pub fn to_string_bytes(&self) -> Vec<u8> {
        assert!(
            !self.is_four_state(),
            "toString with 4-state {}",
            self.ascii()
        );
        if self.is_string() {
            return self.string.clone();
        }
        let mut bit = self.width - 1;
        while bit % 8 != 7 {
            bit += 1;
        }
        let mut out = Vec::new();
        while bit >= 0 {
            let v = self.bits_value(bit - 7, 8);
            if v != 0 {
                out.push(v as u8);
            }
            bit -= 8;
        }
        out
    }
    /// `edataWord`.
    pub fn edata_word(&self, eword: i32) -> u32 {
        assert!(
            !self.is_four_state(),
            "edataWord with 4-state {}",
            self.ascii()
        );
        self.value[eword as usize]
    }
    /// `dataByte`.
    pub fn data_byte(&self, byte: i32) -> u8 {
        ((self.edata_word(byte / (EDATASIZE / 8)) >> ((byte * 8) % EDATASIZE)) & 0xff) as u8
    }
    /// `countBits(ctrl)`.
    pub fn count_bits(&self, ctrl: &Number) -> u32 {
        let mut n = 0;
        for bit in 0..self.width {
            match ctrl.bit_is(0) {
                b'0' if self.bit_is0(bit) => n += 1,
                b'1' if self.bit_is1(bit) => n += 1,
                b'x' if self.bit_is_x(bit) => n += 1,
                b'z' if self.bit_is_z(bit) => n += 1,
                _ => {}
            }
        }
        n
    }
    /// `countBits(ctrl1, ctrl2, ctrl3)`.
    pub fn count_bits3(&self, ctrl1: &Number, ctrl2: &Number, ctrl3: &Number) -> u32 {
        let mut n = self.count_bits(ctrl1);
        if ctrl2.bit_is(0) != ctrl1.bit_is(0) {
            n += self.count_bits(ctrl2);
        }
        if ctrl3.bit_is(0) != ctrl1.bit_is(0) && ctrl3.bit_is(0) != ctrl2.bit_is(0) {
            n += self.count_bits(ctrl3);
        }
        n
    }
    /// `countOnes`.
    pub fn count_ones(&self) -> u32 {
        (0..self.width).filter(|&bit| self.bit_is1(bit)).count() as u32
    }
    /// `mostSetBitP1`: highest non-zero bit plus one (X/Z count as set); 0 for zero.
    pub fn most_set_bit_p1(&self) -> u32 {
        for bit in (0..self.width).rev() {
            if !self.bit_is0(bit) {
                return (bit + 1) as u32;
            }
        }
        0
    }
    /// `leastSetBitP1`.
    pub fn least_set_bit_p1(&self) -> u32 {
        for bit in 0..self.width {
            if !self.bit_is0(bit) {
                return (bit + 1) as u32;
            }
        }
        0
    }
}
