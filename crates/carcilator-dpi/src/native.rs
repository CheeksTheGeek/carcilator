// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Marshalling between the native generator's values ([`BitVec`]) and the `svdpi.h` C layouts.
//!
//! The conversions are those of `carc-interp/src/dpi.rs` (`to_dpi_c` and `from_dpi`), which the
//! interpreter's DPI oracle uses: a value that holds X or Z is passed to a two-state C class as 0
//! in those bits, a four-state class carries `(aval, bval)` with `aval = val ^ unk`. They are
//! copied here (not shared) because `carc-interp` cannot be linked into a native binary.
//! Verilator reads: `V3Task.cpp` `dpiToSv`/`svToDpi` style conversions are done by the C++
//! compiler in Verilator (words of the model are `CData/SData/IData/QData/WData` and pass as the
//! DPI C type directly); the four-state vector layout is `svdpi.h:svLogicVecVal`.

use crate::svLogicVecVal;
use carcilator_rt::native::bitvec::{Bit, BitVec};

/// A SystemVerilog `chandle` as seen by a Rust DPI function: an opaque pointer-sized handle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Chandle(pub u64);

impl Chandle {
    /// The null handle.
    pub const NULL: Chandle = Chandle(0);
    /// True for the null handle.
    pub fn is_null(self) -> bool {
        self.0 == 0
    }
}

/// An integral DPI value as `i64`: sign-extended, or zero-extended when `unsigned`. X/Z bits read
/// as 0.
pub fn to_int(b: &BitVec, unsigned: bool) -> i64 {
    if unsigned {
        b.to_u64().unwrap_or(0) as i64
    } else {
        b.to_i64(true).unwrap_or(0)
    }
}

/// `svBit` of a one-bit value.
pub fn to_bit(b: &BitVec) -> u8 {
    u8::from(b.val_plane()[0] & 1 == 1 && b.unk_plane()[0] & 1 == 0)
}

/// `svLogic` of a one-bit value (0, 1, 2 = z, 3 = x).
pub fn to_logic(b: &BitVec) -> u8 {
    let (v, u) = (b.val_plane()[0], b.unk_plane()[0]);
    (((v ^ u) & 1) as u8) | (((u & 1) as u8) << 1)
}

fn words32(n: usize, plane: impl Fn(usize) -> u64) -> Vec<u32> {
    (0..n)
        .map(|i| (plane(i / 2) >> (32 * (i % 2))) as u32)
        .collect()
}

/// `svBitVecVal[(w + 31) / 32]`: X/Z bits read as 0.
pub fn to_words(b: &BitVec) -> Vec<u32> {
    let (v, u) = (b.val_plane(), b.unk_plane());
    words32(b.width().div_ceil(32) as usize, |i| v[i] & !u[i])
}

/// `svLogicVecVal[(w + 31) / 32]`.
pub fn to_lwords(b: &BitVec) -> Vec<svLogicVecVal> {
    let (v, u) = (b.val_plane(), b.unk_plane());
    let n = b.width().div_ceil(32) as usize;
    let a = words32(n, |i| v[i] ^ u[i]);
    let bv = words32(n, |i| u[i]);
    a.into_iter()
        .zip(bv)
        .map(|(aval, bval)| svLogicVecVal { aval, bval })
        .collect()
}

/// A `w`-bit value from a C integer, sign-extended (`unsigned`: the caller passes the
/// zero-extended `i64`).
pub fn from_int(w: u32, v: i64) -> BitVec {
    BitVec::from_i64(w, v)
}

/// A `w`-bit value from an `svBit`.
pub fn from_bit(w: u32, x: u8) -> BitVec {
    BitVec::from_u64(w, u64::from(x & 1))
}

/// A `w`-bit value from an `svLogic`.
pub fn from_logic(w: u32, x: u8) -> BitVec {
    let (a, b) = (u64::from(x & 1), u64::from((x >> 1) & 1));
    BitVec::from_planes(w, &[a ^ b], &[b])
}

fn limb(f: &dyn Fn(usize) -> u32, i: usize) -> u64 {
    u64::from(f(2 * i)) | (u64::from(f(2 * i + 1)) << 32)
}

fn from_pairs(w: u32, a: &dyn Fn(usize) -> u32, b: &dyn Fn(usize) -> u32) -> BitVec {
    let n = w.div_ceil(64) as usize;
    let (mut v, mut u) = (Vec::new(), Vec::new());
    for i in 0..n {
        let (aa, bb) = (limb(a, i), limb(b, i));
        v.push(aa ^ bb);
        u.push(bb);
    }
    BitVec::from_planes(w, &v, &u)
}

/// A `w`-bit two-state value from `svBitVecVal` words.
pub fn from_words(w: u32, words: &[u32]) -> BitVec {
    from_pairs(w, &|i| words.get(i).copied().unwrap_or(0), &|_| 0)
}

/// A `w`-bit value from `svLogicVecVal` words.
pub fn from_lwords(w: u32, words: &[svLogicVecVal]) -> BitVec {
    from_pairs(w, &|i| words.get(i).map_or(0, |p| p.aval), &|i| {
        words.get(i).map_or(0, |p| p.bval)
    })
}

/// The bytes of a SystemVerilog string up to its first NUL, as a C string.
pub fn to_cstring(s: &[u8]) -> std::ffi::CString {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    std::ffi::CString::new(&s[..end]).unwrap_or_default()
}

/// The bytes of a C string (empty for null).
///
/// # Safety
/// `p` is null or a valid NUL-terminated string.
pub unsafe fn from_cstr(p: *const std::ffi::c_char) -> Vec<u8> {
    if p.is_null() {
        Vec::new()
    } else {
        // SAFETY: by the contract above.
        unsafe { std::ffi::CStr::from_ptr(p) }.to_bytes().to_vec()
    }
}

/// A string an exported SV function hands back to C (`output`/`inout string`): C only borrows
/// the `const char*`, so the text is kept in slot `slot` (one per export argument) until the
/// next call that fills the same slot.
pub fn stash_cstr(slot: usize, s: &[u8]) -> *const std::ffi::c_char {
    thread_local! {
        static STASH: std::cell::RefCell<std::collections::HashMap<usize, std::ffi::CString>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    STASH.with(|m| {
        let c = to_cstring(s);
        let p = c.as_ptr();
        // The CString's heap buffer does not move when the map stores it.
        m.borrow_mut().insert(slot, c);
        p
    })
}

/// An `svLogic` (0, 1, 2 = Z, 3 = X) as the runtime's four-state [`Bit`].
pub fn u8_to_logic(x: u8) -> Bit {
    match x & 3 {
        0 => Bit::Zero,
        1 => Bit::One,
        2 => Bit::Z,
        _ => Bit::X,
    }
}

/// A runtime [`Bit`] as an `svLogic` (0, 1, 2 = Z, 3 = X).
pub fn logic_to_u8(b: Bit) -> u8 {
    match b {
        Bit::Zero => 0,
        Bit::One => 1,
        Bit::Z => 2,
        Bit::X => 3,
    }
}

#[cfg(target_os = "linux")]
unsafe extern "C" {
    static stdout: *mut core::ffi::c_void;
    fn setvbuf(
        f: *mut core::ffi::c_void,
        buf: *mut core::ffi::c_char,
        mode: core::ffi::c_int,
        size: usize,
    ) -> core::ffi::c_int;
}

/// Make C's `stdout` line buffered. The simulator prints through Rust's line-buffered stdout;
/// a DPI library's `printf` goes through libc's, which is fully buffered when stdout is a file or
/// pipe, so without this the two streams reach the output in a different order than the calls
/// (Verilator prints both through libc, so its order is the call order).
pub fn line_buffer_stdout() {
    #[cfg(target_os = "linux")]
    // SAFETY: `stdout` is libc's standard stream and `setvbuf` with a null buffer only changes
    // its mode; it is called before the first output of the process.
    unsafe {
        const IOLBF: core::ffi::c_int = 1;
        setvbuf(stdout, core::ptr::null_mut(), IOLBF, 0);
    }
}

// ---- open arrays (LRM H.12) ----

/// The shape of the array an open-array argument is bound to: the unpacked bounds of the actual
/// argument (outermost first), the bit width of an element and whether the elements are `real`.
#[derive(Clone, Copy, Debug)]
pub struct OpenSpec<'a> {
    /// `(left, right)` of each unpacked dimension.
    pub dims: &'a [(i32, i32)],
    /// Bits per element (the packed width, 64 for `real`).
    pub ent_bits: u32,
    /// The elements are `real`.
    pub real: bool,
}

/// A C-layout copy of an array value behind an `svOpenArrayHandle`: elements of up to 8, 16, 32
/// or 64 bits are one `u8`, `u16`, `u32` or `u64`, wider ones little-endian 32-bit words, in
/// row-major order from the lowest index of each dimension (`verilated_dpi.cpp`
/// `datapAdjustIndex`), whichever way the declared range runs. The model's own storage is
/// `Vec<BitVec>` (leftmost element first), so the callee gets a copy and `output`/`inout`
/// arguments are copied back by [`OpenBuf::write_back`].
pub struct OpenBuf {
    arr: Box<crate::open_array::OpenArray>,
    data: Vec<u64>,
    dims: Vec<(i32, i32)>,
    ent_bits: u32,
    ent_size: usize,
    real: bool,
}

fn ent_size(ent_bits: u32, real: bool) -> usize {
    if real {
        return 8;
    }
    match ent_bits {
        0..=8 => 1,
        9..=16 => 2,
        17..=32 => 4,
        33..=64 => 8,
        w => w.div_ceil(32) as usize * 4,
    }
}

impl OpenBuf {
    /// Copy `v`, the value of an array with the shape of `spec`, into a C-layout buffer.
    pub fn new(spec: &OpenSpec<'_>, v: &carcilator_rt::native::dynv::Value) -> OpenBuf {
        let mut b = Self::empty(spec.dims, spec.ent_bits, spec.real);
        b.walk(Some(v), None, 0, 0);
        b
    }

    fn empty(dims: &[(i32, i32)], ent_bits: u32, real: bool) -> OpenBuf {
        let dims = dims.to_vec();
        let es = ent_size(ent_bits, real);
        let count: usize = dims
            .iter()
            .map(|(l, r)| (l - r).unsigned_abs() as usize + 1)
            .product();
        let mut data = vec![0u64; (count * es).div_ceil(8).max(1)];
        let base = data.as_mut_ptr().cast::<u8>();
        // SAFETY: `data` has `count * es` bytes and is not moved while `arr` points into it
        // (the Vec's heap buffer is stable).
        let arr = if real {
            crate::open_array::OpenArray::new_real(base.cast(), &dims)
        } else {
            crate::open_array::OpenArray::new(base.cast(), ent_bits, &dims)
        };
        OpenBuf {
            arr: Box::new(arr),
            data,
            dims,
            ent_bits,
            ent_size: es,
            real,
        }
    }

    /// The C-index (row-major from the lowest index of every dimension) of the element at
    /// position `k` in storage order (leftmost element of every dimension first).
    fn c_index(&self, k: usize) -> usize {
        let mut rem = k;
        let mut at = 0;
        let mut stride = 1;
        for (l, r) in self.dims.iter().rev() {
            let len = (l - r).unsigned_abs() as usize + 1;
            let d = rem % len;
            rem /= len;
            at += if l >= r { len - 1 - d } else { d } * stride;
            stride *= len;
        }
        at
    }

    /// A buffer for an array of `dims` filled from `leaves` (one per element, in storage order):
    /// the interpreter's path, which has no `dynv::Value`.
    pub fn from_leaves(
        dims: &[(i32, i32)],
        ent_bits: u32,
        real: bool,
        leaves: &[carcilator_rt::cspec::Leaf],
    ) -> OpenBuf {
        use carcilator_rt::cspec::Leaf;
        let mut b = Self::empty(dims, ent_bits, real);
        for (k, l) in leaves.iter().enumerate() {
            let at = b.c_index(k);
            match l {
                Leaf::Bits { width, val, unk } => {
                    b.put(at, ElemIn::Bits(&BitVec::from_planes(*width, val, unk)));
                }
                Leaf::Real(f) => b.put(at, ElemIn::Real(*f)),
            }
        }
        b
    }

    /// The elements in storage order (the inverse of [`OpenBuf::from_leaves`]).
    pub fn to_leaves(&mut self) -> Vec<carcilator_rt::cspec::Leaf> {
        use carcilator_rt::cspec::Leaf;
        use carcilator_rt::native::dynv::Value;
        let count: usize = self
            .dims
            .iter()
            .map(|(l, r)| (l - r).unsigned_abs() as usize + 1)
            .product();
        (0..count)
            .map(|k| {
                let at = self.c_index(k);
                let mut v = Value::Void;
                self.get(at, &mut v);
                match v {
                    Value::Real(f) => Leaf::Real(f),
                    Value::Bits(b) => Leaf::Bits {
                        width: b.width(),
                        val: b.val_plane().to_vec(),
                        unk: b.unk_plane().to_vec(),
                    },
                    _ => Leaf::Real(0.0),
                }
            })
            .collect()
    }

    /// The handle to pass to the C function; valid while `self` is alive and not mutated.
    pub fn handle(&self) -> crate::svOpenArrayHandle {
        self.arr.handle()
    }

    /// Copy the buffer back into `v` (same shape as at [`OpenBuf::new`]).
    pub fn write_back(&mut self, v: &mut carcilator_rt::native::dynv::Value) {
        self.walk(None, Some(v), 0, 0);
    }

    /// Visit every element: `src` (when present) is stored into the buffer, `dst` (when present)
    /// is loaded from it. `at` is the element index of the slice being visited.
    fn walk(
        &mut self,
        src: Option<&carcilator_rt::native::dynv::Value>,
        dst: Option<&mut carcilator_rt::native::dynv::Value>,
        depth: usize,
        at: usize,
    ) {
        use carcilator_rt::native::dynv::Value;
        if depth == self.dims.len() {
            if let Some(Value::Bits(b)) = src {
                self.put(at, ElemIn::Bits(b));
            } else if let Some(Value::Real(f)) = src {
                self.put(at, ElemIn::Real(*f));
            }
            if let Some(d) = dst {
                self.get(at, d);
            }
            return;
        }
        let (l, r) = self.dims[depth];
        let len = (l - r).unsigned_abs() as usize + 1;
        let stride: usize = self.dims[depth + 1..]
            .iter()
            .map(|(l, r)| (l - r).unsigned_abs() as usize + 1)
            .product();
        let desc = l >= r;
        match (src, dst) {
            (Some(Value::Array(items)), None) => {
                for (p, it) in items.iter().enumerate().take(len) {
                    let c = if desc { len - 1 - p } else { p };
                    self.walk(Some(it), None, depth + 1, at + c * stride);
                }
            }
            (None, Some(Value::Array(items))) => {
                for (p, it) in items.iter_mut().enumerate().take(len) {
                    let c = if desc { len - 1 - p } else { p };
                    self.walk(None, Some(it), depth + 1, at + c * stride);
                }
            }
            _ => {}
        }
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: a `u64` buffer viewed as bytes.
        unsafe {
            std::slice::from_raw_parts_mut(self.data.as_mut_ptr().cast::<u8>(), self.data.len() * 8)
        }
    }

    fn put(&mut self, at: usize, e: ElemIn<'_>) {
        let es = self.ent_size;
        let raw: Vec<u8> = match e {
            ElemIn::Real(f) => f.to_le_bytes().to_vec(),
            ElemIn::Bits(b) => {
                let words = to_words(b);
                if es <= 8 {
                    let v = u64::from(words.first().copied().unwrap_or(0))
                        | u64::from(words.get(1).copied().unwrap_or(0)) << 32;
                    v.to_le_bytes()[..es].to_vec()
                } else {
                    let mut o = Vec::with_capacity(es);
                    for i in 0..es / 4 {
                        o.extend_from_slice(&words.get(i).copied().unwrap_or(0).to_le_bytes());
                    }
                    o
                }
            }
        };
        let off = at * es;
        self.bytes()[off..off + es].copy_from_slice(&raw[..es]);
    }

    fn get(&mut self, at: usize, d: &mut carcilator_rt::native::dynv::Value) {
        use carcilator_rt::native::dynv::Value;
        let es = self.ent_size;
        let (real, w) = (self.real, self.ent_bits);
        let off = at * es;
        let raw = self.bytes()[off..off + es].to_vec();
        if real {
            let mut a = [0u8; 8];
            a.copy_from_slice(&raw[..8]);
            *d = Value::Real(f64::from_le_bytes(a));
            return;
        }
        let words: Vec<u32> = raw
            .chunks(4)
            .map(|c| {
                let mut a = [0u8; 4];
                a[..c.len()].copy_from_slice(c);
                u32::from_le_bytes(a)
            })
            .collect();
        *d = Value::Bits(from_words(w, &words));
    }
}

enum ElemIn<'a> {
    Bits(&'a BitVec),
    Real(f64),
}

/// A C-layout copy of an unpacked structure or fixed-size unpacked array behind the `void*` a DPI
/// argument of such a type is (LRM H.7.8, `carcilator_rt::cspec`). `spec` is the text form of the C
/// type that the generator derives from the SystemVerilog type. The model's own value is a nested
/// `Value::Array`, so the callee gets a copy and `output`/`inout` arguments are copied back by
/// [`CompBuf::write_back`].
pub struct CompBuf {
    spec: carcilator_rt::cspec::CSpec,
    data: Vec<u64>,
}

impl CompBuf {
    /// Copy `v` into a buffer laid out as the C type `spec`.
    pub fn new(spec: &str, v: &carcilator_rt::native::dynv::Value) -> CompBuf {
        let spec = carcilator_rt::cspec::CSpec::parse(spec).expect("generated C layout parses");
        let mut leaves = Vec::new();
        flatten(v, &mut leaves);
        let img = spec.encode(&mut leaves.into_iter());
        let mut data = vec![0u64; img.len().div_ceil(8).max(1)];
        // SAFETY: `data` has at least `img.len()` bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(img.as_ptr(), data.as_mut_ptr().cast::<u8>(), img.len());
        }
        CompBuf { spec, data }
    }

    /// The pointer to pass to the C function; valid while `self` is alive.
    pub fn ptr(&mut self) -> *mut std::ffi::c_void {
        self.data.as_mut_ptr().cast()
    }

    /// Copy the buffer back into `v` (same shape as at [`CompBuf::new`]).
    pub fn write_back(&mut self, v: &mut carcilator_rt::native::dynv::Value) {
        let n = self.spec.size_align().0;
        // SAFETY: `data` holds at least `n` bytes.
        let bytes = unsafe { std::slice::from_raw_parts(self.data.as_ptr().cast::<u8>(), n) };
        let mut it = self.spec.decode(bytes).into_iter();
        unflatten(v, &mut it);
    }
}

fn flatten(v: &carcilator_rt::native::dynv::Value, out: &mut Vec<carcilator_rt::cspec::Leaf>) {
    use carcilator_rt::cspec::Leaf;
    use carcilator_rt::native::dynv::Value;
    match v {
        Value::Array(a) => a.iter().for_each(|e| flatten(e, out)),
        Value::Bits(b) => out.push(Leaf::Bits {
            width: b.width(),
            val: b.val_plane().to_vec(),
            unk: b.unk_plane().to_vec(),
        }),
        Value::Real(r) => out.push(Leaf::Real(*r)),
        _ => {}
    }
}

fn unflatten(
    v: &mut carcilator_rt::native::dynv::Value,
    it: &mut dyn Iterator<Item = carcilator_rt::cspec::Leaf>,
) {
    use carcilator_rt::cspec::Leaf;
    use carcilator_rt::native::dynv::Value;
    match v {
        Value::Array(a) => a.iter_mut().for_each(|e| unflatten(e, it)),
        Value::Bits(b) => {
            if let Some(Leaf::Bits { val, unk, .. }) = it.next() {
                // a four-state member keeps its state; a two-state one gets only 0/1 from a
                // two-state C class
                *b = BitVec::from_planes(b.width(), &val, &unk);
            }
        }
        Value::Real(r) => {
            if let Some(Leaf::Real(x)) = it.next() {
                *r = x;
            }
        }
        _ => {}
    }
}
