// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! C-layout marshalling of unpacked aggregates for DPI-C (LRM 35.5.6, H.7.3, H.7.8).
//!
//! An unpacked structure or a fixed-size unpacked array crosses the DPI as a pointer to memory that
//! has the layout the C compiler gives the matching C type. A [`CSpec`] describes that C type; it
//! is built from the SystemVerilog type by `carc_ir::dpi_cspec` and travels as a short text (the
//! native generator embeds it in the generated code, the interpreter's `DpiArg::Mem` carries it).
//! The engines flatten their own aggregate values to a list of [`Leaf`]s in storage order (the
//! `left` element of every dimension first); [`CSpec::encode`] writes the C image and
//! [`CSpec::decode`] reads one back.
//!
//! Grammar of the text: `b` svBit, `l` svLogic, `i1 i2 i4 i8` / `u1 u2 u4 u8` signed / unsigned
//! integers of that many bytes, `v<w>` an `svBitVecVal[(w+31)/32]`, `x<w>` an
//! `svLogicVecVal[(w+31)/32]`, `d` double, `f` float, `p` pointer, `A<n><r|f>(<elem>)` an array of
//! `n` elements (`r`: storage order is the reverse of the C order, i.e. the range is descending),
//! `S(<m>,<m>,...)` a struct.
//!
//! LRM H.7.3: for the range `[L:R]` the element with the lower index has C index 0.

/// One scalar of an aggregate, in the engine's representation.
#[derive(Clone, Debug, PartialEq)]
pub enum Leaf {
    /// A packed four-state value: bit planes, `val` and `unk` (`(1,1)` is z, `(0,1)` is x).
    Bits {
        /// Width in bits.
        width: u32,
        /// Value plane.
        val: Vec<u64>,
        /// Unknown plane.
        unk: Vec<u64>,
    },
    /// A `real` or `shortreal`.
    Real(f64),
}

impl Leaf {
    fn limb(v: &[u64], i: usize) -> u64 {
        v.get(i).copied().unwrap_or(0)
    }
}

/// The C type of one element of an aggregate.
#[derive(Clone, Debug, PartialEq)]
pub enum CSpec {
    /// `svBit`.
    Bit,
    /// `svLogic`.
    Logic,
    /// `char` / `short` / `int` / `long long`, signed or not.
    Int {
        /// 1, 2, 4 or 8.
        bytes: u8,
        /// Sign-extend when read back.
        signed: bool,
    },
    /// `svBitVecVal[]` of this many bits.
    BitVec(u32),
    /// `svLogicVecVal[]` of this many bits.
    LogicVec(u32),
    /// `double`.
    Double,
    /// `float`.
    Float,
    /// `void *` (a `chandle`).
    Ptr,
    /// `T[len]`.
    Array {
        /// Number of elements.
        len: usize,
        /// Storage order is the reverse of the C order.
        rev: bool,
        /// The element.
        elem: Box<CSpec>,
    },
    /// A struct: members in declaration order.
    Struct(Vec<CSpec>),
}

fn round_up(n: usize, a: usize) -> usize {
    n.div_ceil(a) * a
}

impl CSpec {
    /// Parse the text form (see the module documentation).
    pub fn parse(s: &str) -> Result<CSpec, String> {
        let b = s.as_bytes();
        let mut at = 0;
        let r = Self::parse_at(b, &mut at)?;
        if at != b.len() {
            return Err(format!("trailing text in C layout `{s}`"));
        }
        Ok(r)
    }

    fn num(b: &[u8], at: &mut usize) -> Result<usize, String> {
        let s = *at;
        while *at < b.len() && b[*at].is_ascii_digit() {
            *at += 1;
        }
        std::str::from_utf8(&b[s..*at])
            .ok()
            .and_then(|t| t.parse().ok())
            .ok_or_else(|| "number expected in C layout".to_string())
    }

    fn parse_at(b: &[u8], at: &mut usize) -> Result<CSpec, String> {
        let c = *b.get(*at).ok_or("unexpected end of C layout")?;
        *at += 1;
        Ok(match c {
            b'b' => CSpec::Bit,
            b'l' => CSpec::Logic,
            b'i' | b'u' => CSpec::Int {
                bytes: Self::num(b, at)? as u8,
                signed: c == b'i',
            },
            b'v' => CSpec::BitVec(Self::num(b, at)? as u32),
            b'x' => CSpec::LogicVec(Self::num(b, at)? as u32),
            b'd' => CSpec::Double,
            b'f' => CSpec::Float,
            b'p' => CSpec::Ptr,
            b'A' => {
                let len = Self::num(b, at)?;
                let rev = match b.get(*at) {
                    Some(b'r') => true,
                    Some(b'f') => false,
                    _ => return Err("`r` or `f` expected after an array length".into()),
                };
                *at += 1;
                if b.get(*at) != Some(&b'(') {
                    return Err("`(` expected in C layout".into());
                }
                *at += 1;
                let elem = Box::new(Self::parse_at(b, at)?);
                if b.get(*at) != Some(&b')') {
                    return Err("`)` expected in C layout".into());
                }
                *at += 1;
                CSpec::Array { len, rev, elem }
            }
            b'S' => {
                if b.get(*at) != Some(&b'(') {
                    return Err("`(` expected in C layout".into());
                }
                *at += 1;
                let mut m = Vec::new();
                if b.get(*at) == Some(&b')') {
                    *at += 1;
                    return Ok(CSpec::Struct(m));
                }
                loop {
                    m.push(Self::parse_at(b, at)?);
                    match b.get(*at) {
                        Some(b',') => *at += 1,
                        Some(b')') => {
                            *at += 1;
                            break;
                        }
                        _ => return Err("`,` or `)` expected in C layout".into()),
                    }
                }
                CSpec::Struct(m)
            }
            _ => return Err(format!("unknown C layout code `{}`", c as char)),
        })
    }

    /// `(size, alignment)` in bytes under the LP64 C ABI.
    pub fn size_align(&self) -> (usize, usize) {
        match self {
            CSpec::Bit | CSpec::Logic => (1, 1),
            CSpec::Int { bytes, .. } => (*bytes as usize, *bytes as usize),
            CSpec::BitVec(w) => ((*w as usize).div_ceil(32) * 4, 4),
            CSpec::LogicVec(w) => ((*w as usize).div_ceil(32) * 8, 4),
            CSpec::Double | CSpec::Ptr => (8, 8),
            CSpec::Float => (4, 4),
            CSpec::Array { len, elem, .. } => {
                let (s, a) = elem.size_align();
                (s * len, a)
            }
            CSpec::Struct(m) => {
                let (mut off, mut al) = (0, 1);
                for f in m {
                    let (s, a) = f.size_align();
                    off = round_up(off, a) + s;
                    al = al.max(a);
                }
                (round_up(off, al), al)
            }
        }
    }

    /// Offsets of the members of a struct.
    fn offsets(m: &[CSpec]) -> Vec<usize> {
        let mut off = 0;
        m.iter()
            .map(|f| {
                let (s, a) = f.size_align();
                off = round_up(off, a);
                let at = off;
                off += s;
                at
            })
            .collect()
    }

    /// The C image of the leaves `it` yields in storage order. A missing or mismatched leaf is
    /// written as zero.
    pub fn encode(&self, it: &mut dyn Iterator<Item = Leaf>) -> Vec<u8> {
        let mut buf = vec![0u8; self.size_align().0];
        self.enc(it, &mut buf, 0);
        buf
    }

    fn enc(&self, it: &mut dyn Iterator<Item = Leaf>, buf: &mut [u8], off: usize) {
        match self {
            CSpec::Array { len, rev, elem } => {
                let es = elem.size_align().0;
                for k in 0..*len {
                    let slot = if *rev { len - 1 - k } else { k };
                    elem.enc(it, buf, off + slot * es);
                }
            }
            CSpec::Struct(m) => {
                for (f, o) in m.iter().zip(Self::offsets(m)) {
                    f.enc(it, buf, off + o);
                }
            }
            _ => {
                let Some(leaf) = it.next() else { return };
                self.put_leaf(&leaf, &mut buf[off..]);
            }
        }
    }

    fn put_leaf(&self, leaf: &Leaf, out: &mut [u8]) {
        match (self, leaf) {
            (CSpec::Double, Leaf::Real(r)) => out[..8].copy_from_slice(&r.to_le_bytes()),
            (CSpec::Float, Leaf::Real(r)) => out[..4].copy_from_slice(&(*r as f32).to_le_bytes()),
            (CSpec::Bit, Leaf::Bits { val, unk, .. }) => {
                out[0] = u8::from(Leaf::limb(val, 0) & !Leaf::limb(unk, 0) & 1 == 1);
            }
            (CSpec::Logic, Leaf::Bits { val, unk, .. }) => {
                let (v, u) = (Leaf::limb(val, 0), Leaf::limb(unk, 0));
                out[0] = (((v ^ u) & 1) as u8) | (((u & 1) as u8) << 1);
            }
            (CSpec::Int { bytes, .. }, Leaf::Bits { val, unk, .. }) => {
                let v = Leaf::limb(val, 0) & !Leaf::limb(unk, 0);
                out[..*bytes as usize].copy_from_slice(&v.to_le_bytes()[..*bytes as usize]);
            }
            (CSpec::Ptr, Leaf::Bits { val, unk, .. }) => {
                let v = Leaf::limb(val, 0) & !Leaf::limb(unk, 0);
                out[..8].copy_from_slice(&v.to_le_bytes());
            }
            (CSpec::BitVec(w), Leaf::Bits { val, unk, .. }) => {
                for i in 0..(*w as usize).div_ceil(32) {
                    let l = Leaf::limb(val, i / 2) & !Leaf::limb(unk, i / 2);
                    out[i * 4..i * 4 + 4]
                        .copy_from_slice(&((l >> (32 * (i % 2))) as u32).to_le_bytes());
                }
            }
            (CSpec::LogicVec(w), Leaf::Bits { val, unk, .. }) => {
                for i in 0..(*w as usize).div_ceil(32) {
                    let (v, u) = (Leaf::limb(val, i / 2), Leaf::limb(unk, i / 2));
                    let sh = 32 * (i % 2);
                    out[i * 8..i * 8 + 4].copy_from_slice(&(((v ^ u) >> sh) as u32).to_le_bytes());
                    out[i * 8 + 4..i * 8 + 8].copy_from_slice(&((u >> sh) as u32).to_le_bytes());
                }
            }
            _ => {}
        }
    }

    /// The leaves of the C image `bytes`, in storage order.
    pub fn decode(&self, bytes: &[u8]) -> Vec<Leaf> {
        let mut out = Vec::new();
        let mut buf = bytes.to_vec();
        buf.resize(self.size_align().0, 0);
        self.dec(&buf, 0, &mut out);
        out
    }

    fn dec(&self, buf: &[u8], off: usize, out: &mut Vec<Leaf>) {
        let mask = |w: u32, v: &mut [u64], u: &mut [u64]| {
            for (i, (a, b)) in v.iter_mut().zip(u.iter_mut()).enumerate() {
                let lo = i as u32 * 64;
                if w <= lo {
                    *a = 0;
                    *b = 0;
                } else if w - lo < 64 {
                    let m = (1u64 << (w - lo)) - 1;
                    *a &= m;
                    *b &= m;
                }
            }
        };
        let u32_at = |i: usize| u32::from_le_bytes(buf[i..i + 4].try_into().unwrap());
        match self {
            CSpec::Array { len, rev, elem } => {
                let es = elem.size_align().0;
                for k in 0..*len {
                    let slot = if *rev { len - 1 - k } else { k };
                    elem.dec(buf, off + slot * es, out);
                }
            }
            CSpec::Struct(m) => {
                for (f, o) in m.iter().zip(Self::offsets(m)) {
                    f.dec(buf, off + o, out);
                }
            }
            CSpec::Double => out.push(Leaf::Real(f64::from_le_bytes(
                buf[off..off + 8].try_into().unwrap(),
            ))),
            CSpec::Float => out.push(Leaf::Real(f64::from(f32::from_le_bytes(
                buf[off..off + 4].try_into().unwrap(),
            )))),
            CSpec::Bit => out.push(Leaf::Bits {
                width: 1,
                val: vec![u64::from(buf[off] & 1)],
                unk: vec![0],
            }),
            CSpec::Logic => {
                let (a, b) = (u64::from(buf[off] & 1), u64::from((buf[off] >> 1) & 1));
                out.push(Leaf::Bits {
                    width: 1,
                    val: vec![a ^ b],
                    unk: vec![b],
                });
            }
            CSpec::Int { bytes, signed } => {
                let n = *bytes as usize;
                let mut raw = [0u8; 8];
                raw[..n].copy_from_slice(&buf[off..off + n]);
                let mut v = u64::from_le_bytes(raw);
                if *signed && n < 8 && (v >> (8 * n - 1)) & 1 == 1 {
                    v |= u64::MAX << (8 * n);
                }
                let w = 8 * n as u32;
                out.push(Leaf::Bits {
                    width: w,
                    val: vec![if w < 64 { v & ((1 << w) - 1) } else { v }],
                    unk: vec![0],
                });
            }
            CSpec::Ptr => out.push(Leaf::Bits {
                width: 64,
                val: vec![u64::from_le_bytes(buf[off..off + 8].try_into().unwrap())],
                unk: vec![0],
            }),
            CSpec::BitVec(w) => {
                let n = (*w as usize).div_ceil(64);
                let mut v = vec![0u64; n];
                for i in 0..(*w as usize).div_ceil(32) {
                    v[i / 2] |= u64::from(u32_at(off + i * 4)) << (32 * (i % 2));
                }
                let mut u = vec![0u64; n];
                mask(*w, &mut v, &mut u);
                out.push(Leaf::Bits {
                    width: *w,
                    val: v,
                    unk: u,
                });
            }
            CSpec::LogicVec(w) => {
                let n = (*w as usize).div_ceil(64);
                let (mut a, mut u) = (vec![0u64; n], vec![0u64; n]);
                for i in 0..(*w as usize).div_ceil(32) {
                    a[i / 2] |= u64::from(u32_at(off + i * 8)) << (32 * (i % 2));
                    u[i / 2] |= u64::from(u32_at(off + i * 8 + 4)) << (32 * (i % 2));
                }
                let mut v: Vec<u64> = a.iter().zip(&u).map(|(a, u)| a ^ u).collect();
                mask(*w, &mut v, &mut u);
                out.push(Leaf::Bits {
                    width: *w,
                    val: v,
                    unk: u,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int(v: u64, w: u32) -> Leaf {
        Leaf::Bits {
            width: w,
            val: vec![v],
            unk: vec![0],
        }
    }

    #[test]
    fn struct_layout_has_c_padding() {
        // struct { char c; int i; double d; }
        let s = CSpec::parse("S(i1,i4,d)").unwrap();
        assert_eq!(s.size_align(), (16, 8));
        let mut it = vec![int(0xff, 8), int(7, 32), Leaf::Real(1.5)].into_iter();
        let img = s.encode(&mut it);
        assert_eq!(img[0], 0xff);
        assert_eq!(&img[4..8], &7u32.to_le_bytes());
        assert_eq!(&img[8..16], &1.5f64.to_le_bytes());
        let back = s.decode(&img);
        // a signed char reads back sign-extended and masked to its width
        assert_eq!(back[0], int(0xff, 8));
        assert_eq!(back[2], Leaf::Real(1.5));
    }

    #[test]
    fn descending_range_reverses_storage_order() {
        // int a[2:0]: storage is [a[2], a[1], a[0]]; C index 0 is SV index 0
        let s = CSpec::parse("A3r(i4)").unwrap();
        let mut it = vec![int(30, 32), int(20, 32), int(10, 32)].into_iter();
        let img = s.encode(&mut it);
        assert_eq!(&img[0..4], &10u32.to_le_bytes());
        assert_eq!(&img[8..12], &30u32.to_le_bytes());
        assert_eq!(s.decode(&img)[0], int(30, 32));
    }

    #[test]
    fn four_state_vectors_use_aval_bval_pairs() {
        let s = CSpec::parse("x40").unwrap();
        // value 0x1_0000_0003 with bit 1 = x and bit 33 = z
        let leaf = Leaf::Bits {
            width: 40,
            val: vec![0x2_0000_0003],
            unk: vec![0x2_0000_0002],
        };
        let img = s.encode(&mut vec![leaf.clone()].into_iter());
        assert_eq!(s.size_align().0, 16);
        assert_eq!(s.decode(&img), vec![leaf]);
    }
}
