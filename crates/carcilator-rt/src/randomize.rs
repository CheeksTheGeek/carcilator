// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `randomize()` glue (IEEE 1800-2023 18.6): decodes the packed operands of a call, runs the
//! constraint solver ([`crate::solve`]) on the object's (or the thread's) RNG and encodes the
//! result.
//!
//! Encoding of a packed value list: every value is `ceil(w / 8)` little-endian bytes of its
//! two's-complement bits, in the order of the program's argument (or variable) table.
//!
//! The result of [`Context::rand_solve`] is `[ok:1][nvals:4][rnglen:4][rclen:4]`, then the
//! packed values of the variables (class variables first), the new RNG state string and the new
//! randc history (`[var:4][n:4][n * u64]` per randc variable).

use crate::context::Context;
use crate::rand::VlRng;
use crate::solve::{ARG_ARRAY, Input, MAXW, Prog, Rng64, Val, wrap};
use std::sync::Arc;

fn nbytes(w: u32) -> usize {
    (w as usize).div_ceil(8).max(1)
}

/// Append the `w`-bit value held in the little-endian words `words` to `out`.
pub fn rand_pack_into(out: &mut Vec<u8>, words: &[u64], w: u32) {
    for i in 0..nbytes(w) {
        let word = words.get(i / 8).copied().unwrap_or(0);
        out.push((word >> ((i % 8) * 8)) as u8);
    }
}

fn val_from_bytes(b: &[u8], w: u32, s: bool) -> Val {
    let mut v: u128 = 0;
    for (i, &x) in b.iter().take(16).enumerate() {
        v |= u128::from(x) << (i * 8);
    }
    if w >= 128 {
        return v as i128;
    }
    wrap((v & ((1u128 << w) - 1)) as i128, w, s)
}

fn val_to_bytes(v: Val, w: u32, out: &mut Vec<u8>) {
    let bytes = (v as u128).to_le_bytes();
    for i in 0..nbytes(w) {
        out.push(match bytes.get(i) {
            Some(b) => *b,
            None if v < 0 => 0xff,
            None => 0,
        });
    }
}

/// The values, byte spans and array elements of the packed arguments of `p`.
#[allow(clippy::type_complexity)]
fn unpack(
    p: &Prog,
    packed: &[u8],
) -> (Vec<Val>, Vec<(usize, usize)>, Vec<Vec<Val>>, Vec<Vec<u64>>) {
    let mut wide: Vec<Vec<u64>> = Vec::new();
    let mut vals = Vec::new();
    let mut spans = Vec::new();
    let mut arrs = Vec::new();
    let mut off = 0;
    for &(w, s) in &p.args {
        if w & ARG_ARRAY != 0 {
            // [len: u32][elements]
            let ew = w & !ARG_ARRAY;
            let n = packed
                .get(off..off + 4)
                .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
            let eb = nbytes(ew);
            let elems: Vec<Val> = (0..n)
                .map(|i| {
                    let at = off + 4 + i * eb;
                    let b = packed.get(at..at + eb).unwrap_or(&[]);
                    if ew > MAXW {
                        0
                    } else {
                        val_from_bytes(b, ew, s)
                    }
                })
                .collect();
            vals.push(0);
            wide.push(Vec::new());
            spans.push((off, 4 + n * eb));
            off += 4 + n * eb;
            arrs.push(elems);
            continue;
        }
        let n = nbytes(w);
        let b = packed.get(off..off + n).unwrap_or(&[]);
        vals.push(if w > MAXW { 0 } else { val_from_bytes(b, w, s) });
        wide.push(if w > MAXW {
            let mut l = vec![0u64; (w as usize).div_ceil(64)];
            for (i, &x) in b.iter().enumerate() {
                l[i / 8] |= u64::from(x) << ((i % 8) * 8);
            }
            // sign-extend a signed value into the limb tail
            if s && w % 64 != 0 && b.len() * 8 >= w as usize {
                let top = l.len() - 1;
                if (l[top] >> ((w - 1) % 64)) & 1 == 1 {
                    l[top] |= !0u64 << (w % 64);
                }
            }
            l
        } else {
            Vec::new()
        });
        spans.push((off, n));
        off += n;
        arrs.push(Vec::new());
    }
    (vals, spans, arrs, wide)
}

fn decode_rc(b: &[u8]) -> Vec<(u32, Vec<u64>)> {
    let mut out = Vec::new();
    let mut i = 0;
    let rd = |i: usize, n: usize| b.get(i..i + n).map(|x| x.to_vec());
    while let (Some(v), Some(n)) = (rd(i, 4), rd(i + 4, 4)) {
        let var = u32::from_le_bytes(v.try_into().unwrap());
        let n = u32::from_le_bytes(n.try_into().unwrap()) as usize;
        i += 8;
        let mut used = Vec::with_capacity(n);
        for _ in 0..n {
            let Some(x) = rd(i, 8) else { break };
            used.push(u64::from_le_bytes(x.try_into().unwrap()));
            i += 8;
        }
        out.push((var, used));
    }
    out
}

fn encode_rc(h: &[(u32, Vec<u64>)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (v, used) in h {
        if used.is_empty() {
            continue;
        }
        out.extend_from_slice(&v.to_le_bytes());
        out.extend_from_slice(&(used.len() as u32).to_le_bytes());
        for u in used {
            out.extend_from_slice(&u.to_le_bytes());
        }
    }
    out
}

struct CtxRng<'a>(&'a mut Context);
impl Rng64 for CtxRng<'_> {
    fn next64(&mut self) -> u64 {
        self.0.rand64()
    }
}

impl Context {
    /// Run the constraints of `class_text` and `inl_text` (a [`Prog`] each, either may be empty).
    /// `rng` is the state string of the object's RNG (empty: use the thread RNG); `rc` is the
    /// randc history; `args` / `iargs` the packed operands of the two programs.
    pub fn rand_solve(
        &mut self,
        class_text: &str,
        inl_text: &str,
        rng: &[u8],
        rc: &[u8],
        args: &[u8],
        iargs: &[u8],
    ) -> Vec<u8> {
        let mut progs: Vec<Arc<Prog>> = Vec::new();
        let mut packed: Vec<&[u8]> = Vec::new();
        for (t, a) in [(class_text, args), (inl_text, iargs)] {
            if t.is_empty() {
                continue;
            }
            match self.prog_cache.get(t) {
                Ok(p) => {
                    progs.push(p);
                    packed.push(a);
                }
                Err(e) => {
                    self.print(format!("%Error: bad constraint program: {e}\n").as_bytes());
                }
            }
        }
        let mut vals_unpacked = Vec::new();
        let mut spans = Vec::new();
        let mut arr_args = Vec::new();
        let mut wide_args = Vec::new();
        for (p, a) in progs.iter().zip(&packed) {
            let (v, s, ar, wd) = unpack(p, a);
            wide_args.push(wd);
            vals_unpacked.push(v);
            spans.push(s);
            arr_args.push(ar);
        }
        // `inside {array}` becomes one item per element
        let progs: Vec<Arc<Prog>> = progs
            .iter()
            .zip(&arr_args)
            .map(|(p, ar)| match crate::solve::expand_arr_items(p, ar) {
                Some(q) => Arc::new(q),
                None => p.clone(),
            })
            .collect();
        let hist = decode_rc(rc);
        let refs: Vec<&Prog> = progs.iter().map(|p| p.as_ref()).collect();
        let input = Input {
            progs: &refs,
            args: &vals_unpacked,
            randc: &hist,
            nvars: 0,
            skip: &[],
            arr_args: &arr_args,
            wide_args: &wide_args,
        };
        let obj_rng = if rng.is_empty() {
            None
        } else {
            let mut r = VlRng::new(0);
            std::str::from_utf8(rng)
                .ok()
                .filter(|t| r.set_randstate(t))
                .map(|_| r)
        };
        let mut obj_rng = obj_rng;
        let outcome = match obj_rng.as_mut() {
            Some(r) => crate::solve::randomize(&input, r),
            None => crate::solve::randomize(&input, &mut CtxRng(self)),
        };
        if !outcome.ok && !self.no_unsatconstr {
            let labels: Vec<&str> = progs
                .iter()
                .flat_map(|p| p.blocks.iter())
                .map(|b| b.label.as_deref().unwrap_or(""))
                .collect();
            for &i in &outcome.core {
                let msg = format!("%Warning-UNSATCONSTR: {}\n", labels[i]);
                self.print(msg.as_bytes());
            }
        }
        // values, class variables first
        let mut vals_bytes: Vec<u8> = Vec::new();
        let mut k = 0;
        for (pi, p) in progs.iter().enumerate() {
            for d in &p.vars {
                let raw_cur = packed[pi]
                    .get(
                        spans[pi][d.cur as usize].0
                            ..spans[pi][d.cur as usize].0 + spans[pi][d.cur as usize].1,
                    )
                    .unwrap_or(&[]);
                if d.w > MAXW {
                    if let Some((_, limbs)) = outcome.wvals.iter().find(|(i, _)| *i == k)
                        && outcome.ok
                    {
                        for i in 0..nbytes(d.w) {
                            vals_bytes.push(
                                (limbs.get(i / 8).copied().unwrap_or(0) >> ((i % 8) * 8)) as u8,
                            );
                        }
                    } else if outcome.ok && outcome.wide.contains(&k) {
                        for _ in 0..nbytes(d.w) {
                            let b = match obj_rng.as_mut() {
                                Some(r) => r.rand64(),
                                None => self.rand64(),
                            } as u8;
                            vals_bytes.push(b);
                        }
                        // trim the top byte to the width
                        let last = vals_bytes.len() - 1;
                        let rem = d.w % 8;
                        if rem != 0 {
                            vals_bytes[last] &= (1u8 << rem) - 1;
                        }
                    } else {
                        let mut v = raw_cur.to_vec();
                        v.resize(nbytes(d.w), 0);
                        vals_bytes.extend_from_slice(&v);
                    }
                } else {
                    val_to_bytes(outcome.vals[k], d.w, &mut vals_bytes);
                }
                k += 1;
            }
        }
        let rng_out: Vec<u8> = match &obj_rng {
            Some(r) => r.get_randstate().into_bytes(),
            None => Vec::new(),
        };
        let rc_out = if outcome.ok {
            encode_rc(&outcome.randc)
        } else {
            rc.to_vec()
        };
        // the arrays, after the variables: [len][elements] each
        let mut arr_bytes: Vec<u8> = Vec::new();
        let mut k = 0;
        for p in progs.iter() {
            for a in &p.arrays {
                let elems = outcome.arrays.get(k).map_or(&[][..], |v| v.as_slice());
                arr_bytes.extend_from_slice(&(elems.len() as u32).to_le_bytes());
                arr_bytes.extend_from_slice(&(nbytes(a.w) as u32).to_le_bytes());
                for &e in elems {
                    val_to_bytes(e, a.w, &mut arr_bytes);
                }
                k += 1;
            }
        }
        let mut out = Vec::with_capacity(
            HDR + vals_bytes.len() + arr_bytes.len() + rng_out.len() + rc_out.len(),
        );
        out.push(u8::from(outcome.ok));
        out.extend_from_slice(&(vals_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&(rng_out.len() as u32).to_le_bytes());
        out.extend_from_slice(&(rc_out.len() as u32).to_le_bytes());
        out.extend_from_slice(&(arr_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&vals_bytes);
        out.extend_from_slice(&arr_bytes);
        out.extend_from_slice(&rng_out);
        out.extend_from_slice(&rc_out);
        out
    }
}

/// Size of the result header: `[ok:1][vals:4][rng:4][rc:4][arrays:4]`.
const HDR: usize = 17;

fn header(out: &[u8]) -> (usize, usize, usize, usize) {
    let g = |i: usize| {
        out.get(i..i + 4)
            .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()) as usize)
    };
    (g(1), g(5), g(9), g(13))
}

/// Whether the call succeeded.
pub fn rand_out_ok(out: &[u8]) -> bool {
    out.first() == Some(&1)
}

/// The new object RNG state (`which` 0) or randc history (`which` 1).
pub fn rand_out_state(out: &[u8], which: u8) -> Vec<u8> {
    let (nv, nr, nc, na) = header(out);
    let base = HDR + nv + na;
    let r = if which == 0 {
        base..base + nr
    } else {
        base + nr..base + nr + nc
    };
    out.get(r).unwrap_or(&[]).to_vec()
}

/// The `w`-bit value at byte offset `off` of the value region, as little-endian words.
pub fn rand_out_val(out: &[u8], off: usize, w: u32) -> Vec<u64> {
    let mut words = vec![0u64; (w as usize).div_ceil(64).max(1)];
    for i in 0..nbytes(w) {
        let b = out.get(HDR + off + i).copied().unwrap_or(0);
        words[i / 8] |= u64::from(b) << ((i % 8) * 8);
    }
    words
}

/// The elements (`w` bits each, little-endian words) of the `k`-th array of the result
/// (each array is `[len: u32][element bytes: u32][elements]`).
pub fn rand_out_arr(out: &[u8], k: usize, w: u32) -> Vec<Vec<u64>> {
    let (nv, _, _, na) = header(out);
    let end = HDR + nv + na;
    let rd = |at: usize| {
        out.get(at..at + 4)
            .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()) as usize)
    };
    let mut at = HDR + nv;
    for i in 0.. {
        if at + 8 > end {
            break;
        }
        let (n, eb) = (rd(at), rd(at + 4));
        at += 8;
        if i == k {
            return (0..n)
                .map(|j| {
                    let mut words = vec![0u64; (w as usize).div_ceil(64).max(1)];
                    for t in 0..eb {
                        let b = out.get(at + j * eb + t).copied().unwrap_or(0);
                        words[t / 8] |= u64::from(b) << ((t % 8) * 8);
                    }
                    words
                })
                .collect();
        }
        at += n * eb;
    }
    Vec::new()
}

/// The `rand_mode`/`constraint_mode` index meaning "every bit".
pub const MODE_ALL: usize = 0xFFFF_FFFE;

/// `rand_mode` / `constraint_mode` bit `idx` of `state`. The state is `[fill][bytes...]`: the
/// fill byte (1 = disabled) applies to every bit without an override byte (1 = enabled, 2 =
/// disabled) at `1 + idx`; the empty state enables everything.
pub fn rand_mode_get(state: &[u8], idx: usize) -> bool {
    match state.get(1 + idx).copied().unwrap_or(0) {
        1 => true,
        2 => false,
        _ => state.first().copied().unwrap_or(0) == 0,
    }
}

/// `state` with the mode bit `idx` (or all of them, [`MODE_ALL`]) set to `on`.
pub fn rand_mode_set(state: &[u8], idx: usize, on: bool) -> Vec<u8> {
    if idx == MODE_ALL {
        return vec![u8::from(!on)];
    }
    let mut v = state.to_vec();
    if v.is_empty() {
        v.push(0);
    }
    if v.len() <= 1 + idx {
        v.resize(2 + idx, 0);
    }
    v[1 + idx] = if on { 1 } else { 2 };
    v
}

/// Append a native array value (`[len: u32][elements]`).
pub fn rand_pack_native_arr(out: &mut Vec<u8>, v: &crate::native::dynv::Value) {
    use crate::native::dynv::Value;
    if let Value::Array(a) = v {
        out.extend_from_slice(&(a.len() as u32).to_le_bytes());
        for e in a {
            if let Value::Bits(b) = e {
                rand_pack_into(out, b.val_plane(), b.width());
            }
        }
    }
}

/// The `k`-th array of a result as a native array value.
pub fn rand_out_arr_native(out: &[u8], k: usize, w: u32) -> crate::native::dynv::Value {
    use crate::native::bitvec::BitVec;
    use crate::native::dynv::Value;
    Value::Array(
        rand_out_arr(out, k, w)
            .iter()
            .map(|e| Value::Bits(BitVec::from_planes(w, e, &[])))
            .collect(),
    )
}
