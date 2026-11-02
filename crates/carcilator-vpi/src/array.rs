// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `vpi_get_value_array` / `vpi_put_value_array` (IEEE 1800-2023 38.15): many elements of an
//! unpacked array in one call. Port of `vl_get_value_array`, `vl_put_value_array`,
//! `vl_check_array_format` and the two `vpi_*_value_array` entry points
//! (`verilated_vpi.cpp:4117-4745`). The C ABI ([`crate::api`]) and the Rust API
//! ([`crate::sim::Vpi::get_array`], [`crate::sim::Vpi::put_array`]) both call [`prepare`] and
//! then the plan's `get` / `put`, so the checks and their messages are shared.
//!
//! Semantics kept from Verilator: elements are read or written starting at the user index and
//! step toward the right bound, wrapping around at the end of the array; element `i` of a raw
//! four-state result is the value bytes followed by as many zero (`bval`) bytes; a vector
//! element is `ceil(bits/32)` words of `{aval, bval}`.
//!
//! Positions: element `p` of the storage is the declared index `p + low`, so a descending array
//! (`[3:0]`) read from user index 0 starts at position `left - 0 = 3`, which is declared index 3
//! (Verilator's own arithmetic, kept).
//!
//! Departure: a put masks to the element's width (Verilator masks to its storage type's bytes
//! and keeps the stray upper bits of an odd-width element in storage).

#![allow(non_upper_case_globals)]

use crate::core::{VarH, read_bits, var_fullname, var_range, var_size, var_type, write_bits};
use crate::ffi::*;
use crate::names::{obj_type_name, val_name};
use crate::value::{Vecval, VpiError};
use carcilator_rt::native::bitvec::BitVec;
use carcilator_rt::native::vpi::{self, VarKind};

/// `vpiUserAllocFlag`.
pub const USER_ALLOC_FLAG: u32 = 0x2000;
/// `vpiOneValue`.
pub const ONE_VALUE_FLAG: u32 = 0x4000;
/// `vpiPropagateOff`.
pub const PROPAGATE_OFF_FLAG: u32 = 0x8000;

const SHORT_INT_VAL: i32 = 14;
const LONG_INT_VAL: i32 = 15;
const RAW_TWO_STATE_VAL: i32 = 17;
const RAW_FOUR_STATE_VAL: i32 = 18;

/// The `vpi*Val` formats an array value can be in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrayFormat {
    /// `vpiShortIntVal`: 16-bit integers (elements of up to 16 bits).
    ShortInt,
    /// `vpiIntVal`: 32-bit integers (elements of up to 32 bits).
    Int,
    /// `vpiLongIntVal`: 64-bit integers (elements of up to 64 bits).
    LongInt,
    /// `vpiVectorVal`: `ceil(bits/32)` `{aval, bval}` words per element.
    Vector,
    /// `vpiRawTwoStateVal`: `ceil(bits/8)` bytes per element, least significant first.
    RawTwoState,
    /// `vpiRawFourStateVal`: the value bytes, then as many zero bytes, per element.
    RawFourState,
}

impl ArrayFormat {
    /// The `vpi*Val` number.
    pub fn to_vpi(self) -> i32 {
        match self {
            ArrayFormat::ShortInt => SHORT_INT_VAL,
            ArrayFormat::Int => vpiIntVal,
            ArrayFormat::LongInt => LONG_INT_VAL,
            ArrayFormat::Vector => vpiVectorVal,
            ArrayFormat::RawTwoState => RAW_TWO_STATE_VAL,
            ArrayFormat::RawFourState => RAW_FOUR_STATE_VAL,
        }
    }

    /// The format for a `vpi*Val` number, if arrays support it at all.
    pub fn from_vpi(v: i32) -> Option<ArrayFormat> {
        Some(match v {
            SHORT_INT_VAL => ArrayFormat::ShortInt,
            vpiIntVal => ArrayFormat::Int,
            LONG_INT_VAL => ArrayFormat::LongInt,
            vpiVectorVal => ArrayFormat::Vector,
            RAW_TWO_STATE_VAL => ArrayFormat::RawTwoState,
            RAW_FOUR_STATE_VAL => ArrayFormat::RawFourState,
            _ => return None,
        })
    }
}

/// Elements of an array in one of the [`ArrayFormat`]s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArrayValue {
    /// `vpiShortIntVal`: one entry per element.
    ShortInt(Vec<i16>),
    /// `vpiIntVal`: one entry per element.
    Int(Vec<i32>),
    /// `vpiLongIntVal`: one entry per element.
    LongInt(Vec<i64>),
    /// `vpiVectorVal`: `ceil(bits/32)` entries per element.
    Vector(Vec<Vecval>),
    /// `vpiRawTwoStateVal`: `ceil(bits/8)` bytes per element.
    RawTwoState(Vec<u8>),
    /// `vpiRawFourStateVal`: `2 * ceil(bits/8)` bytes per element (value, then unknown).
    RawFourState(Vec<u8>),
}

impl ArrayValue {
    /// The format this value is in.
    pub fn format(&self) -> ArrayFormat {
        match self {
            ArrayValue::ShortInt(_) => ArrayFormat::ShortInt,
            ArrayValue::Int(_) => ArrayFormat::Int,
            ArrayValue::LongInt(_) => ArrayFormat::LongInt,
            ArrayValue::Vector(_) => ArrayFormat::Vector,
            ArrayValue::RawTwoState(_) => ArrayFormat::RawTwoState,
            ArrayValue::RawFourState(_) => ArrayFormat::RawFourState,
        }
    }

    /// Entries held (integers, vector words or bytes).
    pub fn len(&self) -> usize {
        match self {
            ArrayValue::ShortInt(v) => v.len(),
            ArrayValue::Int(v) => v.len(),
            ArrayValue::LongInt(v) => v.len(),
            ArrayValue::Vector(v) => v.len(),
            ArrayValue::RawTwoState(v) | ArrayValue::RawFourState(v) => v.len(),
        }
    }

    /// True when no entry is held.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// An all-zero value of `format` for `num` elements of `bits` bits.
    pub fn zeroed(format: ArrayFormat, bits: u32, num: usize) -> ArrayValue {
        let words = bits.div_ceil(32).max(1) as usize;
        let bytes = bits.div_ceil(8).max(1) as usize;
        match format {
            ArrayFormat::ShortInt => ArrayValue::ShortInt(vec![0; num]),
            ArrayFormat::Int => ArrayValue::Int(vec![0; num]),
            ArrayFormat::LongInt => ArrayValue::LongInt(vec![0; num]),
            ArrayFormat::Vector => ArrayValue::Vector(vec![Vecval::default(); num * words]),
            ArrayFormat::RawTwoState => ArrayValue::RawTwoState(vec![0; num * bytes]),
            ArrayFormat::RawFourState => ArrayValue::RawFourState(vec![0; num * bytes * 2]),
        }
    }

    /// How many elements of `bits` bits this value holds.
    pub fn elements(&self, bits: u32) -> usize {
        let words = bits.div_ceil(32).max(1) as usize;
        let bytes = bits.div_ceil(8).max(1) as usize;
        match self {
            ArrayValue::ShortInt(v) => v.len(),
            ArrayValue::Int(v) => v.len(),
            ArrayValue::LongInt(v) => v.len(),
            ArrayValue::Vector(v) => v.len() / words,
            ArrayValue::RawTwoState(v) => v.len() / bytes,
            ArrayValue::RawFourState(v) => v.len() / (bytes * 2),
        }
    }

    /// The bytes a C caller sees (`value.integers`, `.rawvals`, ...), in native order.
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        match self {
            ArrayValue::ShortInt(v) => v.iter().flat_map(|x| x.to_ne_bytes()).collect(),
            ArrayValue::Int(v) => v.iter().flat_map(|x| x.to_ne_bytes()).collect(),
            ArrayValue::LongInt(v) => v.iter().flat_map(|x| x.to_ne_bytes()).collect(),
            ArrayValue::Vector(v) => v
                .iter()
                .flat_map(|x| x.aval.to_ne_bytes().into_iter().chain(x.bval.to_ne_bytes()))
                .collect(),
            ArrayValue::RawTwoState(v) | ArrayValue::RawFourState(v) => v.clone(),
        }
    }
}

/// What [`prepare`] checked: the array and the elements a get or put will touch.
#[derive(Clone, Debug)]
pub struct ArrayPlan {
    /// The format of the value.
    pub format: ArrayFormat,
    /// Elements to move.
    pub num: u32,
    /// Bits per element.
    pub bits: u32,
    size: u32,
    start: u32,
    left_is_low: bool,
}

/// The storage type Verilator keeps an element of `bits` bits in (`VLVT_*`): the width of
/// the integer it is held in, 0 for a wide value.
fn storage_bits(bits: u32) -> u32 {
    match bits {
        0..=8 => 8,
        9..=16 => 16,
        17..=32 => 32,
        33..=64 => 64,
        _ => 0,
    }
}

/// `vl_check_array_format`.
fn check_format(info: &vpi::VarInfo, format: i32, fullname: &str) -> Result<ArrayFormat, VpiError> {
    let st = if info.kind == VarKind::Bits {
        storage_bits(info.width)
    } else {
        u32::MAX
    };
    let fmt = ArrayFormat::from_vpi(format);
    let ok = match fmt {
        Some(ArrayFormat::Vector | ArrayFormat::RawTwoState | ArrayFormat::RawFourState) => {
            st != u32::MAX
        }
        Some(ArrayFormat::Int) => matches!(st, 8 | 16 | 32),
        Some(ArrayFormat::ShortInt) => matches!(st, 8 | 16),
        Some(ArrayFormat::LongInt) => matches!(st, 8 | 16 | 32 | 64),
        None => false,
    };
    match fmt {
        Some(f) if ok => Ok(f),
        _ => Err(VpiError::Error(format!(
            "vl_check_array_format: Unsupported format ({}) as requested for '{}'",
            val_name(format),
            fullname
        ))),
    }
}

/// The checks of `vpi_get_value_array` / `vpi_put_value_array` and of `vl_get_value_array`,
/// in Verilator's order, with its messages. `Ok(None)`: nothing to do (a put of no elements).
/// `index` is the user-level index of the first element.
pub fn prepare(
    vh: &VarH,
    format: i32,
    flags: u32,
    index: i32,
    num: u32,
    put: bool,
) -> Result<Option<ArrayPlan>, VpiError> {
    let func = if put {
        "vpi_put_value_array"
    } else {
        "vpi_get_value_array"
    };
    let Some(t) = vpi::table() else {
        return Err(VpiError::Error(format!("{func}: no model")));
    };
    let info = &t.vars[vh.var];
    let fullname = var_fullname(vh);
    let name = info
        .name
        .rsplit_once('.')
        .map_or(info.name.as_str(), |(_, m)| m);
    let ty = var_type(vh);
    if ty != vpiRegArray {
        return Err(VpiError::Error(if put {
            format!(
                "{func}: Unsupported vpiHandle type '{}' for '{name}'",
                obj_type_name(ty)
            )
        } else {
            format!(
                "{func}: Unsupported type '{}' for '{name}'",
                obj_type_name(ty)
            )
        }));
    }
    let (left, right) = var_range(vh).unwrap_or((0, 0));
    let (low, high) = (left.min(right), left.max(right));
    if index > high || index < low {
        return Err(VpiError::Error(format!(
            "{func}: Index {} for object '{fullname}' is out of bounds [{},{}]",
            index as u32, low as u32, high as u32
        )));
    }
    if put {
        if info.readonly {
            return Err(VpiError::Error(format!(
                "Ignoring vpi_put_value_array to signal marked read-only, use public_flat_rw instead: '{fullname}'"
            )));
        }
        if flags & (PROPAGATE_OFF_FLAG | ONE_VALUE_FLAG) != 0 {
            return Err(VpiError::Error(format!(
                "{func}: Unsupported flags ({flags:x})"
            )));
        }
    } else if flags & USER_ALLOC_FLAG != 0 {
        return Err(VpiError::Error(format!(
            "{func}: Unsupported vpiUserAllocFlag ({flags:x})"
        )));
    }
    let fmt = check_format(info, format, &fullname)?;
    let size = var_size(vh).max(0) as u32;
    if num > size {
        return Err(VpiError::Error(if put {
            format!("{func}: Requested elements to set ({num}) exceed array size ({size})")
        } else {
            format!("vl_get_value_array: Requested elements ({num}) exceed array size ({size})")
        }));
    }
    if put && num == 0 {
        return Ok(None);
    }
    let left_is_low = left == low;
    let start = if left_is_low {
        index - left
    } else {
        left - index
    } as u32;
    Ok(Some(ArrayPlan {
        format: fmt,
        num,
        bits: info.width,
        size,
        start,
        left_is_low,
    }))
}

impl ArrayPlan {
    /// Entries of the value for this plan's elements (what a put must supply).
    pub fn entries(&self) -> usize {
        let n = self.num as usize;
        match self.format {
            ArrayFormat::ShortInt | ArrayFormat::Int | ArrayFormat::LongInt => n,
            ArrayFormat::Vector => n * self.bits.div_ceil(32).max(1) as usize,
            ArrayFormat::RawTwoState => n * self.bits.div_ceil(8).max(1) as usize,
            ArrayFormat::RawFourState => n * self.bits.div_ceil(8).max(1) as usize * 2,
        }
    }

    /// The array positions (0-based from the left bound) of the elements, in order.
    fn positions(&self) -> impl Iterator<Item = u32> + '_ {
        let mut at = self.start;
        (0..self.num).map(move |_| {
            let cur = at;
            at = if self.left_is_low {
                if at == self.size - 1 { 0 } else { at + 1 }
            } else if at == 0 {
                self.size - 1
            } else {
                at - 1
            };
            cur
        })
    }

    /// The handle of the element at storage position `pos`. Verilator stores declared index `d`
    /// at `d - low` whichever way the range runs, and the model here numbers elements from
    /// the left bound, so a descending array is mirrored.
    fn element(&self, vh: &VarH, pos: u32) -> VarH {
        let mut e = vh.clone();
        let slot = if self.left_is_low {
            pos
        } else {
            self.size - 1 - pos
        };
        e.elem += slot as usize;
        e.prev = None;
        e
    }

    /// `vl_get_value_array`: read the elements.
    pub fn get(&self, vh: &VarH) -> ArrayValue {
        let bytes = self.bits.div_ceil(8).max(1) as usize;
        let words = self.bits.div_ceil(32).max(1) as usize;
        let mut out = ArrayValue::zeroed(self.format, self.bits, self.num as usize);
        for (i, pos) in self.positions().enumerate() {
            let limbs =
                read_bits(&self.element(vh, pos)).map_or_else(Vec::new, |b| b.val_plane().to_vec());
            let limb = |k: usize| limbs.get(k).copied().unwrap_or(0);
            let low = limb(0);
            match &mut out {
                ArrayValue::ShortInt(v) => v[i] = low as u16 as i16,
                ArrayValue::Int(v) => v[i] = low as u32 as i32,
                ArrayValue::LongInt(v) => v[i] = low as i64,
                ArrayValue::Vector(v) => {
                    for j in 0..words {
                        v[i * words + j] = Vecval {
                            aval: (limb(j / 2) >> (32 * (j % 2))) as u32,
                            bval: 0,
                        };
                    }
                }
                ArrayValue::RawTwoState(v) => {
                    for j in 0..bytes {
                        v[i * bytes + j] = (limb(j / 8) >> (8 * (j % 8))) as u8;
                    }
                }
                ArrayValue::RawFourState(v) => {
                    for j in 0..bytes {
                        v[i * bytes * 2 + j] = (limb(j / 8) >> (8 * (j % 8))) as u8;
                    }
                }
            }
        }
        out
    }

    /// `vl_put_value_array`: write the elements from `val`, which must be of this plan's format
    /// and hold [`Self::entries`] entries.
    pub fn put(&self, vh: &VarH, val: &ArrayValue) -> Result<(), VpiError> {
        if val.format() != self.format || val.len() < self.entries() {
            return Err(VpiError::Error(format!(
                "vpi_put_value_array: value of {} entries in format {} for {} elements",
                val.len(),
                val_name(val.format().to_vpi()),
                self.num
            )));
        }
        let bytes = self.bits.div_ceil(8).max(1) as usize;
        let words = self.bits.div_ceil(32).max(1) as usize;
        // The element's value as limbs, `bytes` bytes of it.
        let from_bytes = |b: &[u8]| -> Vec<u64> {
            let mut l = vec![0u64; bytes.div_ceil(8)];
            for (j, x) in b.iter().take(bytes).enumerate() {
                l[j / 8] |= u64::from(*x) << (8 * (j % 8));
            }
            l
        };
        for (i, pos) in self.positions().enumerate() {
            let limbs: Vec<u64> = match val {
                ArrayValue::ShortInt(v) => from_bytes(&(v[i] as u16).to_le_bytes()),
                ArrayValue::Int(v) => from_bytes(&(v[i] as u32).to_le_bytes()),
                ArrayValue::LongInt(v) => from_bytes(&(v[i] as u64).to_le_bytes()),
                ArrayValue::Vector(v) => {
                    let b: Vec<u8> = v[i * words..(i + 1) * words]
                        .iter()
                        .flat_map(|x| x.aval.to_le_bytes())
                        .collect();
                    from_bytes(&b)
                }
                ArrayValue::RawTwoState(v) => from_bytes(&v[i * bytes..(i + 1) * bytes]),
                ArrayValue::RawFourState(v) => from_bytes(&v[i * bytes * 2..i * bytes * 2 + bytes]),
            };
            let unk = vec![0u64; limbs.len()];
            let bv = BitVec::from_planes(limbs.len() as u32 * 64, &limbs, &unk);
            write_bits(&self.element(vh, pos), &bv);
        }
        Ok(())
    }
}

/// `vpi_get_value_array` on a handle: the checks, then the read.
pub fn get(
    vh: &VarH,
    format: i32,
    flags: u32,
    index: i32,
    num: u32,
) -> Result<ArrayValue, VpiError> {
    match prepare(vh, format, flags, index, num, false)? {
        Some(plan) => Ok(plan.get(vh)),
        None => Ok(ArrayValue::Int(Vec::new())),
    }
}

/// `vpi_put_value_array` on a handle: the checks, then the write.
pub fn put(vh: &VarH, flags: u32, index: i32, val: &ArrayValue, num: u32) -> Result<(), VpiError> {
    match prepare(vh, val.format().to_vpi(), flags, index, num, true)? {
        Some(plan) => plan.put(vh, val),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use carcilator_rt::native::vpi::{Access, Dir, ScopeInfo, ScopeKind, Table, VarInfo};
    use std::cell::RefCell;

    thread_local! {
        /// The fake model: variable 0 is `[7:0] asc [0:3]`, 1 is `[7:0] desc [3:0]`, 2 is
        /// `[68:0] wide [0:1]`, 3 is `[7:0] ro [0:1]` (read-only), 4 is `[7:0] scalar`.
        static MEM: RefCell<Vec<Vec<BitVec>>> = const { RefCell::new(Vec::new()) };
    }

    macro_rules! accessors {
        ($get:ident, $put:ident, $var:expr, $w:expr) => {
            unsafe fn $get(_w: *const (), e: usize) -> BitVec {
                MEM.with(|m| m.borrow()[$var][e].clone())
            }
            unsafe fn $put(_w: *mut (), _k: *mut (), e: usize, v: &BitVec) {
                MEM.with(|m| m.borrow_mut()[$var][e] = v.resize($w));
            }
        };
    }
    accessors!(get0, put0, 0, 8);
    accessors!(get1, put1, 1, 8);
    accessors!(get2, put2, 2, 69);
    accessors!(get3, put3, 3, 8);
    accessors!(get4, put4, 4, 8);

    fn var(
        name: &str,
        w: u32,
        unpacked: (i32, i32),
        ro: bool,
        get: vpi::GetFn,
        put: vpi::PutFn,
    ) -> VarInfo {
        VarInfo {
            scope: 0,
            name: name.into(),
            kind: VarKind::Bits,
            width: w,
            signed: false,
            four: false,
            bit_var: false,
            param: false,
            readonly: ro,
            dir: Dir::None,
            packed: vec![(w as i32 - 1, 0)],
            unpacked: if name == "scalar" {
                vec![]
            } else {
                vec![unpacked]
            },
            get,
            put,
            force: None,
        }
    }

    fn setup() -> Vec<VarH> {
        let mut t = Table::default();
        t.scopes.push(ScopeInfo {
            name: "t".into(),
            defname: "t".into(),
            timeunit: -12,
            kind: ScopeKind::Module,
        });
        t.vars.push(var("asc", 8, (0, 3), false, get0, put0));
        t.vars.push(var("desc", 8, (3, 0), false, get1, put1));
        t.vars.push(var("wide", 69, (0, 1), false, get2, put2));
        t.vars.push(var("ro", 8, (0, 1), true, get3, put3));
        t.vars.push(var("scalar", 8, (0, 0), false, get4, put4));
        carcilator_rt::native::vpi::register_table(t);
        MEM.with(|m| {
            let bytes = |n: usize| {
                (0..n)
                    .map(|i| BitVec::from_u64(8, 0xa0 + i as u64))
                    .collect::<Vec<_>>()
            };
            *m.borrow_mut() = vec![
                bytes(4),
                bytes(4),
                vec![BitVec::zero(69), BitVec::zero(69)],
                bytes(2),
                bytes(1),
            ];
        });
        (0..5)
            .map(|v| {
                let t = carcilator_rt::native::vpi::table().unwrap();
                let i = &t.vars[v];
                VarH {
                    var: v,
                    elem: 0,
                    n_idx: 0,
                    idx: vec![],
                    bit_off: 0,
                    bit_w: i.width,
                    part: false,
                    prev: None,
                }
            })
            .collect()
    }

    fn run<R>(f: impl FnOnce(&[VarH]) -> R) -> R {
        let vars = setup();
        let a = Access {
            w: std::ptr::null_mut(),
            k: std::ptr::null_mut(),
            ctx: std::ptr::null_mut(),
        };
        carcilator_rt::native::vpi::with_access(a, || f(&vars))
    }

    fn msg(r: Result<ArrayValue, VpiError>) -> String {
        r.expect_err("an error").message().to_owned()
    }

    #[test]
    fn reads_wrap_and_step_toward_the_right_bound() {
        run(|v| {
            // [0:3]: from index 2, three elements wrap to element 0.
            let r = get(&v[0], vpiIntVal, 0, 2, 3).unwrap();
            assert_eq!(r, ArrayValue::Int(vec![0xa2, 0xa3, 0xa0]));
            // [3:0] stores declared index d at d - low and starts at left - index: reading from
            // user index 0 starts at declared index 3 (element 0 of the model) and steps down.
            let r = get(&v[1], vpiShortIntVal_(), 0, 0, 2).unwrap();
            assert_eq!(r, ArrayValue::ShortInt(vec![0xa0, 0xa1]));
            let r = get(&v[1], vpiIntVal, 0, 2, 3).unwrap();
            // From user index 2: position 3 - 2 = 1, then 0, then wrapping to 3.
            assert_eq!(r, ArrayValue::Int(vec![0xa2, 0xa3, 0xa0]));
        });
    }

    #[allow(non_snake_case)]
    fn vpiShortIntVal_() -> i32 {
        ArrayFormat::ShortInt.to_vpi()
    }

    #[test]
    fn vector_and_raw_layouts() {
        run(|v| {
            let w = BitVec::from_planes(69, &[0xdead_beef_cafe_f00d, 0x1f], &[0, 0]);
            MEM.with(|m| m.borrow_mut()[2][1] = w);
            let r = get(&v[2], vpiVectorVal, 0, 1, 1).unwrap();
            assert_eq!(
                r,
                ArrayValue::Vector(vec![
                    Vecval {
                        aval: 0xcafe_f00d,
                        bval: 0
                    },
                    Vecval {
                        aval: 0xdead_beef,
                        bval: 0
                    },
                    Vecval {
                        aval: 0x1f,
                        bval: 0
                    },
                ])
            );
            let r = get(&v[2], ArrayFormat::RawFourState.to_vpi(), 0, 1, 1).unwrap();
            let ArrayValue::RawFourState(b) = r else {
                panic!()
            };
            assert_eq!(b.len(), 18, "9 value bytes then 9 unknown bytes");
            assert_eq!(
                b[..9],
                [0x0d, 0xf0, 0xfe, 0xca, 0xef, 0xbe, 0xad, 0xde, 0x1f]
            );
            assert!(b[9..].iter().all(|x| *x == 0));
            let r = get(&v[2], ArrayFormat::RawTwoState.to_vpi(), 0, 1, 1).unwrap();
            assert_eq!(r.len(), 9);
        });
    }

    #[test]
    fn put_round_trips_masks_and_wraps() {
        run(|v| {
            put(&v[0], 0, 3, &ArrayValue::Int(vec![0x1ff, 0x22]), 2).unwrap();
            let r = get(&v[0], vpiIntVal, 0, 0, 4).unwrap();
            assert_eq!(
                r,
                ArrayValue::Int(vec![0x22, 0xa1, 0xa2, 0xff]),
                "masked to the 8-bit element"
            );
            put(
                &v[2],
                0,
                0,
                &ArrayValue::Vector(vec![
                    Vecval { aval: 1, bval: 0 },
                    Vecval { aval: 2, bval: 0 },
                    Vecval {
                        aval: 0xffff_ffff,
                        bval: 0,
                    },
                ]),
                1,
            )
            .unwrap();
            let r = get(&v[2], vpiVectorVal, 0, 0, 1).unwrap();
            let ArrayValue::Vector(w) = r else { panic!() };
            assert_eq!(
                (w[0].aval, w[1].aval, w[2].aval),
                (1, 2, 0x1f),
                "69 bits kept"
            );
            put(&v[0], 0, 0, &ArrayValue::RawFourState(vec![7, 0, 8, 0]), 2).unwrap();
            assert_eq!(
                get(&v[0], vpiIntVal, 0, 0, 2).unwrap(),
                ArrayValue::Int(vec![7, 8])
            );
        });
    }

    #[test]
    fn errors_carry_verilators_messages() {
        run(|v| {
            assert_eq!(
                msg(get(&v[4], vpiIntVal, 0, 0, 1)),
                "vpi_get_value_array: Unsupported type 'vpiReg' for 'scalar'"
            );
            assert_eq!(
                msg(get(&v[0], vpiIntVal, 0, 4, 1)),
                "vpi_get_value_array: Index 4 for object 't.asc' is out of bounds [0,3]"
            );
            assert_eq!(
                msg(get(&v[0], vpiIntVal, USER_ALLOC_FLAG, 0, 1)),
                "vpi_get_value_array: Unsupported vpiUserAllocFlag (2000)"
            );
            assert_eq!(
                msg(get(&v[0], vpiRealVal, 0, 0, 1)),
                "vl_check_array_format: Unsupported format (vpiRealVal) as requested for 't.asc'"
            );
            assert_eq!(
                msg(get(&v[2], vpiIntVal, 0, 0, 1)),
                "vl_check_array_format: Unsupported format (vpiIntVal) as requested for 't.wide'"
            );
            assert_eq!(
                msg(get(&v[0], vpiIntVal, 0, 0, 5)),
                "vl_get_value_array: Requested elements (5) exceed array size (4)"
            );
            let e = put(&v[3], 0, 0, &ArrayValue::Int(vec![1]), 1).unwrap_err();
            assert_eq!(
                e.message(),
                "Ignoring vpi_put_value_array to signal marked read-only, use public_flat_rw instead: 't.ro'"
            );
            let e = put(&v[0], ONE_VALUE_FLAG, 0, &ArrayValue::Int(vec![1]), 1).unwrap_err();
            assert_eq!(e.message(), "vpi_put_value_array: Unsupported flags (4000)");
            let e = put(&v[0], 0, 0, &ArrayValue::Int(vec![1; 5]), 5).unwrap_err();
            assert_eq!(
                e.message(),
                "vpi_put_value_array: Requested elements to set (5) exceed array size (4)"
            );
            assert!(
                put(&v[0], 0, 0, &ArrayValue::Int(vec![]), 0).is_ok(),
                "no elements, no work"
            );
        });
    }
}
