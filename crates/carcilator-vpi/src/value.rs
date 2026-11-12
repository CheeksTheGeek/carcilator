// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
#![allow(non_upper_case_globals)]
//! Reading and writing variable values: the one implementation behind both the C ABI
//! (`vpi_get_value`, `vpi_put_value`, `VerilatedVpi::doInertialPuts`) and the Rust API
//! ([`crate::sim`]).
//!
//! `vl_vpi_get_value` (`verilated_vpi.cpp:3580-3700`) and the `vpi_put_value` body
//! (`:3737-3990`). Departure from Verilator: the value is a Rust enum, not a union the caller
//! pre-fills; the C ABI marshals it to and from `s_vpi_value` (`api.rs`), and errors are
//! returned as [`VpiError`] values (the C ABI turns them into `vpi_error`, which is fatal unless
//! `fatalOnVpiError(false)`; the Rust API just returns them).

use crate::core::*;
use crate::ffi::*;
use crate::names::val_name;
use carcilator_rt::native::bitvec::BitVec;
use carcilator_rt::native::vpi::{self, VarInfo, VarKind};
use std::cell::{Cell, RefCell};
use std::fmt;

/// A diagnostic from the VPI layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VpiError {
    /// `vpiWarning`: the operation was skipped.
    Warning(String),
    /// `vpiError` with Verilator's source location.
    Error(String),
    /// `vpiError` with no source location (`VL_VPI_ERROR_("", 0, ...)`).
    ErrorNoLoc(String),
}

impl VpiError {
    /// The message text.
    pub fn message(&self) -> &str {
        match self {
            VpiError::Warning(m) | VpiError::Error(m) | VpiError::ErrorNoLoc(m) => m,
        }
    }

    /// True for a warning (the operation did nothing but is not a failure).
    pub fn is_warning(&self) -> bool {
        matches!(self, VpiError::Warning(_))
    }

    /// Report through the C ABI error channel (`vpi_chk_error`; fatal for errors by default).
    pub(crate) fn emit(self) {
        match self {
            VpiError::Warning(m) => vpi_warning(m),
            VpiError::Error(m) => vpi_error(m),
            VpiError::ErrorNoLoc(m) => vpi_error_at_nowhere(m),
        }
    }
}

impl fmt::Display for VpiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for VpiError {}

/// A `vpiXxxVal` format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// `vpiSuppressVal`: read nothing.
    Suppress,
    /// `vpiVectorVal`.
    Vector,
    /// `vpiBinStrVal`.
    BinStr,
    /// `vpiOctStrVal`.
    OctStr,
    /// `vpiHexStrVal`.
    HexStr,
    /// `vpiDecStrVal` (at most 64 bits).
    DecStr,
    /// `vpiStringVal`.
    Str,
    /// `vpiIntVal`.
    Int,
    /// `vpiRealVal`.
    Real,
    /// `vpiScalarVal`.
    Scalar,
}

impl Format {
    /// The `vpi*Val` number.
    pub fn to_vpi(self) -> i32 {
        match self {
            Format::Suppress => vpiSuppressVal,
            Format::Vector => vpiVectorVal,
            Format::BinStr => vpiBinStrVal,
            Format::OctStr => vpiOctStrVal,
            Format::HexStr => vpiHexStrVal,
            Format::DecStr => vpiDecStrVal,
            Format::Str => vpiStringVal,
            Format::Int => vpiIntVal,
            Format::Real => vpiRealVal,
            Format::Scalar => vpiScalarVal,
        }
    }

    /// The format for a `vpi*Val` number, if this layer supports it.
    pub fn from_vpi(v: i32) -> Option<Format> {
        Some(match v {
            vpiSuppressVal => Format::Suppress,
            vpiVectorVal => Format::Vector,
            vpiBinStrVal => Format::BinStr,
            vpiOctStrVal => Format::OctStr,
            vpiHexStrVal => Format::HexStr,
            vpiDecStrVal => Format::DecStr,
            vpiStringVal => Format::Str,
            vpiIntVal => Format::Int,
            vpiRealVal => Format::Real,
            vpiScalarVal => Format::Scalar,
            _ => return None,
        })
    }
}

/// One `s_vpi_vecval` (two-state storage: `bval` reads 0).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vecval {
    /// Value bits.
    pub aval: u32,
    /// Unknown bits.
    pub bval: u32,
}

/// A value in one of the VPI formats.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `vpiSuppressVal`.
    Suppress,
    /// `vpiVectorVal`: 32-bit words, least significant first.
    Vector(Vec<Vecval>),
    /// `vpiBinStrVal`.
    BinStr(String),
    /// `vpiOctStrVal`.
    OctStr(String),
    /// `vpiHexStrVal`.
    HexStr(String),
    /// `vpiDecStrVal`.
    DecStr(String),
    /// `vpiStringVal`: bytes, most significant first (a variable's bytes need not be UTF-8;
    /// see [`Value::text`]).
    Str(Vec<u8>),
    /// `vpiIntVal`.
    Int(i32),
    /// `vpiRealVal`.
    Real(f64),
    /// `vpiScalarVal`: `vpi0`, `vpi1`, `vpiZ` or `vpiX`.
    Scalar(i32),
}

impl Value {
    /// A `vpiStringVal` holding `s`.
    pub fn text(s: &str) -> Value {
        Value::Str(s.as_bytes().to_vec())
    }

    /// The format this value is in.
    pub fn format(&self) -> Format {
        match self {
            Value::Suppress => Format::Suppress,
            Value::Vector(_) => Format::Vector,
            Value::BinStr(_) => Format::BinStr,
            Value::OctStr(_) => Format::OctStr,
            Value::HexStr(_) => Format::HexStr,
            Value::DecStr(_) => Format::DecStr,
            Value::Str(_) => Format::Str,
            Value::Int(_) => Format::Int,
            Value::Real(_) => Format::Real,
            Value::Scalar(_) => Format::Scalar,
        }
    }
}

/// How a put takes effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delay {
    /// `vpiNoDelay`: now.
    NoDelay,
    /// `vpiInertialDelay`: held until [`do_inertial_puts`].
    Inertial,
}

fn words_of(b: &BitVec) -> Vec<u32> {
    let n = (b.width() as usize).div_ceil(32).max(1);
    let (val, unk) = (b.val_plane(), b.unk_plane());
    (0..n)
        .map(|i| {
            let w = val.get(i / 2).copied().unwrap_or(0) & !unk.get(i / 2).copied().unwrap_or(0);
            (w >> ((i % 2) * 32)) as u32
        })
        .collect()
}

/// The 32-bit `aval`/`bval` words of `b` (clause 38.15, Figure 38-8: `ab` 00 is 0, 10 is 1,
/// 11 is x, 01 is z). `BitVec` keeps x as (val 0, unk 1) and z as (val 1, unk 1).
fn planes32(b: &BitVec) -> Vec<Vecval> {
    let n = (b.width() as usize).div_ceil(32).max(1);
    let (val, unk) = (b.val_plane(), b.unk_plane());
    (0..n)
        .map(|i| {
            let v = val.get(i / 2).copied().unwrap_or(0);
            let u = unk.get(i / 2).copied().unwrap_or(0);
            let sh = (i % 2) * 32;
            Vecval {
                aval: ((v ^ u) >> sh) as u32,
                bval: (u >> sh) as u32,
            }
        })
        .collect()
}

/// One digit of a radix-2^`k` string over bits `lo..lo+k` of `bits` (width `w`): `0-f`, or
/// `x`/`z` when all of the bits are, `X`/`Z` when some are (Table 38-3).
fn digit_char(bits: &BitVec, lo: u32, k: u32, w: u32) -> char {
    use carcilator_rt::native::Bit;
    let (mut v, mut nx, mut nz, mut n) = (0usize, 0, 0, 0);
    for j in 0..k {
        let i = lo + j;
        if i >= w {
            break;
        }
        n += 1;
        match bits.bit(i) {
            Bit::One if j < 8 => v |= 1 << j,
            Bit::One => {}
            Bit::Zero => {}
            Bit::X => nx += 1,
            Bit::Z => nz += 1,
        }
    }
    if nx + nz == 0 {
        char::from(b"0123456789abcdef"[v & 15])
    } else if nx == n {
        'x'
    } else if nz == n {
        'z'
    } else if nx > 0 {
        'X'
    } else {
        'Z'
    }
}

/// Is `fmt` usable on `info` for a read (`put` false) or a write?
pub fn format_ok(info: &VarInfo, fmt: i32, put: bool) -> bool {
    match info.kind {
        VarKind::Bits => match fmt {
            vpiVectorVal | vpiBinStrVal | vpiOctStrVal | vpiHexStrVal | vpiStringVal
            | vpiIntVal | vpiScalarVal | vpiSuppressVal => true,
            vpiDecStrVal => info.width <= 64,
            _ => false,
        },
        VarKind::Real => matches!(fmt, vpiRealVal | vpiSuppressVal),
        VarKind::Str => {
            matches!(fmt, vpiStringVal | vpiSuppressVal) && !(put && (info.readonly || info.param))
        }
        VarKind::Struct => false,
    }
}

/// `vl_vpi_get_value` on the bits `bits` the handle `vh` selects.
fn bits_to_value(vh: &VarH, info: &VarInfo, bits: &BitVec, fmt: Format) -> Value {
    bits_to_value_w(vh.bit_w, info.kind, bits, fmt)
}

/// [`bits_to_value`] for a `w`-bit object of storage kind `kind` (a system task argument).
pub fn bits_to_value_w(w: u32, kind: VarKind, bits: &BitVec, fmt: Format) -> Value {
    match fmt {
        Format::Suppress => Value::Suppress,
        Format::Vector => {
            let mut v = planes32(bits);
            let n = v.len();
            if !w.is_multiple_of(32)
                && let Some(l) = v.get_mut(n - 1)
            {
                let m = (1u32 << (w % 32)) - 1;
                l.aval &= m;
                l.bval &= m;
            }
            Value::Vector(v)
        }
        Format::BinStr => Value::BinStr((0..w).rev().map(|i| bits.bit(i).to_char()).collect()),
        Format::OctStr => Value::OctStr(
            (0..w.div_ceil(3))
                .rev()
                .map(|d| digit_char(bits, d * 3, 3, w))
                .collect(),
        ),
        Format::HexStr => Value::HexStr(
            (0..w.div_ceil(4))
                .rev()
                .map(|d| digit_char(bits, d * 4, 4, w))
                .collect(),
        ),
        Format::DecStr if bits.has_unknown() => {
            // As `%d` prints it (21.2.1.2): x/z when every bit is, X/Z when some are.
            Value::DecStr(digit_char(bits, 0, w, w).to_string())
        }
        Format::DecStr => {
            let v = words_of(bits);
            let q = u64::from(v[0]) | v.get(1).map_or(0, |&x| u64::from(x) << 32);
            let q = if w < 64 { q & ((1u64 << w) - 1) } else { q };
            Value::DecStr(q.to_string())
        }
        Format::Str => {
            let bytes: Vec<u8> = if kind == VarKind::Str {
                (0..bits.width() / 8)
                    .rev()
                    .map(|i| bits.sel(i64::from(i) * 8, 8).low_u64() as u8)
                    .collect()
            } else {
                (0..w.div_ceil(8))
                    .rev()
                    .map(|i| {
                        let c = bits.sel(i64::from(i) * 8, 8.min(w - i * 8)).low_u64() as u8;
                        if c == 0 { b' ' } else { c }
                    })
                    .collect()
            };
            Value::Str(bytes)
        }
        Format::Int => Value::Int(words_of(bits)[0] as i32),
        Format::Real => Value::Real(f64::from_bits(bits.low_u64())),
        Format::Scalar => Value::Scalar(match bits.bit(0) {
            carcilator_rt::native::Bit::Zero => vpi0,
            carcilator_rt::native::Bit::One => vpi1,
            carcilator_rt::native::Bit::Z => vpiZ,
            carcilator_rt::native::Bit::X => vpiX,
        }),
    }
}

/// `vpi_get_value`: the variable's value in format `fmt`.
pub fn get(vh: &VarH, fmt: Format) -> Result<Value, VpiError> {
    let Some(t) = vpi::table() else {
        return Err(VpiError::Error("vpi_get_value: no model".into()));
    };
    let info = &t.vars[vh.var];
    if !format_ok(info, fmt.to_vpi(), false) {
        return Err(VpiError::Error(format!(
            "vpi_get_value: Unsupported format ({}) for '{}'",
            val_name(fmt.to_vpi()),
            var_fullname(vh)
        )));
    }
    match read_bits(vh) {
        Some(bits) => Ok(bits_to_value(vh, info, &bits, fmt)),
        None => Err(VpiError::Error("vpi_get_value: no running model".into())),
    }
}

/// The bits `value` stands for on the handle `vh`, `None` if it is not representable.
fn value_to_bits(vh: &VarH, info: &VarInfo, value: &Value) -> Option<BitVec> {
    value_to_bits_w(vh.bit_w, info.kind, &|| var_fullname(vh), value)
}

/// [`value_to_bits`] for a `w`-bit object of storage kind `kind` called `name` (a system task
/// argument or return has no variable behind it).
pub fn value_to_bits_w(
    w: u32,
    kind: VarKind,
    name: &dyn Fn() -> String,
    value: &Value,
) -> Option<BitVec> {
    Some(match value {
        Value::Vector(v) => {
            // aval/bval per bit (Figure 38-8): 00 is 0, 10 is 1, 11 is x, 01 is z. A two-state
            // target drops the unknown planes when the value is stored.
            let n = (w as usize).div_ceil(32).max(1);
            let (mut val, mut unk) = (vec![0u64; n.div_ceil(2)], vec![0u64; n.div_ceil(2)]);
            for (i, e) in v.iter().take(n).enumerate() {
                let (a, b) = (u64::from(e.aval), u64::from(e.bval));
                val[i / 2] |= (a ^ b) << ((i % 2) * 32);
                unk[i / 2] |= b << ((i % 2) * 32);
            }
            BitVec::from_planes(n as u32 * 32, &val, &unk).resize(w)
        }
        Value::BinStr(s) | Value::OctStr(s) | Value::HexStr(s) | Value::DecStr(s) => {
            let s = s.trim();
            let (radix, bpd) = match value {
                Value::BinStr(_) => (2, 1),
                Value::OctStr(_) => (8, 3),
                Value::HexStr(_) => (16, 4),
                _ => (10, 0),
            };
            if radix == 10 {
                let q: u64 = s.parse().unwrap_or(0);
                BitVec::from_u64(64, q).resize(w)
            } else if radix == 2 {
                // `verilated_vpi.cpp:3986`: only '1' sets a bit; any other character, a '_'
                // included, is a 0 in its position.
                let b = s.as_bytes();
                // x and z (either case) put an unknown bit (clause 38.34 Table 38-4).
                let mut acc = BitVec::zero(w);
                for i in 0..w {
                    let c = if (i as usize) < b.len() {
                        b[b.len() - i as usize - 1]
                    } else {
                        b'0'
                    };
                    match c {
                        b'1' => acc.set_bit(i, carcilator_rt::native::Bit::One),
                        b'x' | b'X' => acc.set_bit(i, carcilator_rt::native::Bit::X),
                        b'z' | b'Z' => acc.set_bit(i, carcilator_rt::native::Bit::Z),
                        _ => {}
                    }
                }
                acc
            } else {
                let s = if radix == 16 {
                    s.strip_prefix("0x").or(s.strip_prefix("0X")).unwrap_or(s)
                } else {
                    s
                };
                let mut acc = BitVec::zero(w);
                let mut pos: i64 = 0;
                for c in s.chars().rev() {
                    if c == '_' {
                        continue;
                    }
                    if matches!(c, 'x' | 'X' | 'z' | 'Z') {
                        let bit = if matches!(c, 'x' | 'X') {
                            carcilator_rt::native::Bit::X
                        } else {
                            carcilator_rt::native::Bit::Z
                        };
                        for j in 0..bpd as i64 {
                            if pos + j < i64::from(w) {
                                acc.set_bit((pos + j) as u32, bit);
                            }
                        }
                        pos += i64::from(bpd);
                        continue;
                    }
                    let d = c.to_digit(radix).unwrap_or_else(|| {
                        vpi_warning(format!(
                            "vpi_put_value: Non-{} character '{}' in '{}' as value {} for '{}'",
                            match radix {
                                2 => "binary",
                                8 => "octal",
                                _ => "hex",
                            },
                            c,
                            s,
                            val_name(value.format().to_vpi()),
                            name()
                        ));
                        0
                    });
                    if pos < i64::from(w) {
                        let take = (bpd as i64).min(i64::from(w) - pos) as u32;
                        acc.set_slice(pos, &BitVec::from_u64(take, u64::from(d)));
                    }
                    pos += i64::from(bpd);
                }
                acc
            }
        }
        Value::Str(s) if kind == VarKind::Str => {
            // A string variable takes the whole text (the NUL-free bytes, first character most
            // significant), whatever its present length.
            let n = s.len();
            if n == 0 {
                return Some(BitVec::zero(8));
            }
            let mut acc = BitVec::zero(n as u32 * 8);
            for (k, &c) in s.iter().rev().enumerate() {
                acc.set_slice(k as i64 * 8, &BitVec::from_u64(8, u64::from(c)));
            }
            acc
        }
        Value::Str(s) => {
            let mut acc = BitVec::zero(w);
            for (k, &c) in s.iter().rev().enumerate() {
                let pos = (k as i64) * 8;
                if pos >= i64::from(w) {
                    break;
                }
                let take = 8.min(i64::from(w) - pos) as u32;
                acc.set_slice(pos, &BitVec::from_u64(take, u64::from(c)));
            }
            acc
        }
        Value::Int(i) => BitVec::from_i64(64, i64::from(*i)).resize(w),
        Value::Scalar(b) => {
            let mut acc = BitVec::zero(w);
            let bit = match *b {
                vpi1 | vpiH => carcilator_rt::native::Bit::One,
                vpiZ => carcilator_rt::native::Bit::Z,
                vpiX => carcilator_rt::native::Bit::X,
                _ => carcilator_rt::native::Bit::Zero,
            };
            acc.set_bit(0, bit);
            acc
        }
        Value::Real(r) => {
            if kind == VarKind::Real {
                BitVec::from_u64(64, r.to_bits())
            } else {
                BitVec::from_i64(64, *r as i64).resize(w)
            }
        }
        Value::Suppress => return None,
    })
}

/// A `vpi_put_value` with `vpiInertialDelay` waiting for `doInertialPuts`
/// (`VerilatedVpiPutHolder`, `verilated_vpi.cpp:1011`).
struct Held {
    var: VarH,
    value: Value,
}

thread_local! {
    static INERTIAL: RefCell<Vec<Held>> = const { RefCell::new(Vec::new()) };
    static EVAL_NEEDED: Cell<bool> = const { Cell::new(false) };
}

/// A put changed the model: it needs an `eval` (`VerilatedVpiImp::evalNeeded`).
pub fn set_eval_needed() {
    EVAL_NEEDED.with(|c| c.set(true));
}

/// `VerilatedVpi::evalNeeded()`.
pub fn eval_needed() -> bool {
    EVAL_NEEDED.with(Cell::get)
}

/// `VerilatedVpi::clearEvalNeeded()`.
pub fn clear_eval_needed() {
    EVAL_NEEDED.with(|c| c.set(false));
}

/// `VerilatedVpi::doInertialPuts`: apply the puts held by `vpiInertialDelay`.
pub fn do_inertial_puts() {
    let held = INERTIAL.with(|i| std::mem::take(&mut *i.borrow_mut()));
    for h in held {
        if let Err(e) = put(&h.var, &h.value, Delay::NoDelay) {
            e.emit();
        }
    }
}

/// `vpi_put_value` without a force flag. `Ok` also covers the silently ignored cases
/// (`vpiSuppressVal`); a write to a parameter is [`VpiError::Warning`].
pub fn put(vh: &VarH, value: &Value, delay: Delay) -> Result<(), VpiError> {
    let Some(t) = vpi::table() else {
        return Err(VpiError::Error("vpi_put_value: no model".into()));
    };
    let info = &t.vars[vh.var];
    if info.param {
        return Err(VpiError::Warning(format!(
            "vpi_put_value: Ignoring vpi_put_value to vpiParameter '{}'",
            var_fullname(vh)
        )));
    }
    if info.readonly {
        return Err(VpiError::Error(format!(
            "vpi_put_value was used on signal marked read-only, use public_flat_rw instead for '{}'",
            var_fullname(vh)
        )));
    }
    if !format_ok(info, value.format().to_vpi(), true) {
        return Err(VpiError::Error(format!(
            "vpi_put_value: Unsupported format ({}) for '{}'",
            val_name(value.format().to_vpi()),
            var_fullname(vh)
        )));
    }
    if *value == Value::Suppress {
        return Ok(());
    }
    if delay == Delay::Inertial {
        // `VerilatedVpiPutHolder`: copy the value; `doInertialPuts` applies it later.
        INERTIAL.with(|i| {
            i.borrow_mut().push(Held {
                var: vh.clone(),
                value: value.clone(),
            });
        });
        return Ok(());
    }
    set_eval_needed();
    if let Some(bits) = value_to_bits(vh, info, value) {
        write_bits(vh, &bits);
    }
    Ok(())
}

/// `vpi_put_value` with `vpiForceFlag` (`value` is `Some`) or `vpiReleaseFlag` (`None`).
pub fn force(vh: &VarH, value: Option<&Value>) -> Result<(), VpiError> {
    let Some(t) = vpi::table() else {
        return Err(VpiError::Error("vpi_put_value: no model".into()));
    };
    let info = &t.vars[vh.var];
    if info.param {
        return Err(VpiError::Warning(format!(
            "vpi_put_value: Ignoring vpi_put_value to vpiParameter '{}'",
            var_fullname(vh)
        )));
    }
    if info.readonly {
        return Err(VpiError::Error(format!(
            "vpi_put_value was used on signal marked read-only, use public_flat_rw instead for '{}'",
            var_fullname(vh)
        )));
    }
    let ok = if info.force.is_none() {
        false
    } else if let Some(v) = value {
        if !format_ok(info, v.format().to_vpi(), true) || *v == Value::Suppress {
            false
        } else if let Some(bits) = value_to_bits(vh, info, v) {
            force_bits(vh, Some(&bits))
        } else {
            false
        }
    } else {
        force_bits(vh, None)
    };
    if ok {
        return Ok(());
    }
    // `verilated_vpi.cpp:3793`; here also a variable that cannot be forced from VPI (a net,
    // port, array or real).
    Err(VpiError::ErrorNoLoc(format!(
        "vpi_put_value used with {} on non-forceable signal '{}'",
        if value.is_none() {
            "vpiReleaseFlag"
        } else {
            "vpiForceFlag"
        },
        var_fullname(vh)
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_numbers_round_trip() {
        for f in [
            Format::Suppress,
            Format::Vector,
            Format::BinStr,
            Format::OctStr,
            Format::HexStr,
            Format::DecStr,
            Format::Str,
            Format::Int,
            Format::Real,
            Format::Scalar,
        ] {
            assert_eq!(Format::from_vpi(f.to_vpi()), Some(f));
        }
        // A number that is no vpi*Val format.
        assert_eq!(Format::from_vpi(99), None);
    }

    #[test]
    fn value_knows_its_format() {
        assert_eq!(Value::text("ab").format(), Format::Str);
        assert_eq!(Value::Str(b"ab".to_vec()), Value::text("ab"));
        assert_eq!(Value::Vector(vec![]).format(), Format::Vector);
        assert_eq!(Value::Scalar(1).format(), Format::Scalar);
    }

    #[test]
    fn errors_are_values_with_a_level() {
        let w = VpiError::Warning("w".into());
        assert!(w.is_warning());
        assert_eq!(w.to_string(), "w");
        assert!(!VpiError::Error("e".into()).is_warning());
    }
}
