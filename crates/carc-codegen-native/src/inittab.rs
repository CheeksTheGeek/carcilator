//! Constant initial storage as data (docs/spikes/v8-cold.md).
//!
//! A big design's storage structs (`World`, `WI<i>`) are built field by field in `#[inline(never)]`
//! chunk functions, one `write(BitVec::..)` statement per field: OpenTitan's `wi0_init_*` are 20 MB
//! of source (16 % of the generated text) that runs once. The `BitVec` fields of a group struct
//! whose initialiser is a constant are written from a table instead: the group struct is
//! `#[repr(C)]` with its `BitVec` fields first (so field `k` is slot `k` of a `[BitVec; n]`), and
//! `carcilator_rt::native::ops::init_bitvecs` builds the values with the constructors the
//! statements called. `CARC_NO_INIT_TABLE=1` keeps the statements.

use std::collections::HashMap;

/// Is the table form on?
pub(crate) fn enabled() -> bool {
    std::env::var_os("CARC_NO_INIT_TABLE").is_none()
}

/// A constant `BitVec` initialiser.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Rec {
    Zero(u32),
    /// `ops::fit(BitVec::from_planes(w, val, unk), w2, four)`: `four` keeps the unknown bits of a
    /// two-plane value (a four-state type), else they are dropped.
    Planes {
        w: u32,
        w2: u32,
        four: bool,
        val: Vec<u64>,
        unk: Vec<u64>,
    },
    AllX(u32),
    AllZ(u32),
    Ones(u32),
}

fn limbs(w: u32) -> usize {
    (w as usize).div_ceil(64).max(1)
}

fn call_arg<'a>(e: &'a str, head: &str) -> Option<&'a str> {
    e.strip_prefix(head)?.strip_suffix(')')
}

fn u32_of(s: &str) -> Option<u32> {
    let s = s.trim();
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?
}

fn plane(s: &str) -> Option<Vec<u64>> {
    let inner = s.trim().strip_prefix("&[")?.strip_suffix(']')?;
    let mut v = Vec::new();
    if inner.trim().is_empty() {
        return Some(v);
    }
    for x in inner.split(',') {
        let h = x.trim().strip_prefix("0x")?;
        if h.is_empty() || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        v.push(u64::from_str_radix(h, 16).ok()?);
    }
    Some(v)
}

/// The record of a constant initialiser expression, `None` for any other text.
pub(crate) fn parse(e: &str) -> Option<Rec> {
    let e = e.trim();
    for (head, mk) in [
        ("BitVec::zero(", Rec::Zero as fn(u32) -> Rec),
        ("BitVec::all_x(", Rec::AllX),
        ("BitVec::all_z(", Rec::AllZ),
        ("BitVec::ones(", Rec::Ones),
    ] {
        if let Some(a) = call_arg(e, head) {
            return Some(mk(u32_of(a)?));
        }
    }
    // ops::fit(BitVec::from_planes(W, &[..], &[..]), W2, false | true)
    let r = e.strip_prefix("ops::fit(BitVec::from_planes(")?;
    let (r, four) = match r.strip_suffix(", false)") {
        Some(r) => (r, false),
        None => (r.strip_suffix(", true)")?, true),
    };
    let (inner, w2) = r.rsplit_once("), ")?;
    let w2 = u32_of(w2)?;
    let (w, planes) = inner.split_once(", ")?;
    let w = u32_of(w)?;
    let (v, u) = planes.split_once("], &[")?;
    let val = plane(&format!("{v}]"))?;
    let unk = plane(&format!("&[{u}"))?;
    (val.len() == limbs(w) && unk.len() == limbs(w)).then_some(Rec::Planes {
        w,
        w2,
        four,
        val,
        unk,
    })
}

fn var(out: &mut Vec<u8>, mut x: u64) {
    loop {
        let b = (x & 0x7f) as u8;
        x >>= 7;
        if x == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

/// The table of `recs` (`(slot, record)`, ascending, unique slots) in the hex form
/// `ops::init_bitvecs` reads.
pub(crate) fn encode(recs: &[(usize, Rec)]) -> String {
    let mut b = Vec::new();
    let mut next = 0usize;
    for (idx, r) in recs {
        var(&mut b, (*idx - next) as u64);
        next = idx + 1;
        match r {
            Rec::Zero(w) => {
                var(&mut b, 0);
                var(&mut b, u64::from(*w));
            }
            Rec::Planes {
                w, w2, val, unk, ..
            } if w == w2 && *w <= 64 && unk == &[0] => {
                var(&mut b, 6);
                var(&mut b, u64::from(*w));
                var(&mut b, val[0]);
            }
            Rec::Planes {
                w,
                w2,
                four,
                val,
                unk,
            } => {
                // a value without unknown bits is the same under both fits
                let keep = *four && unk.iter().any(|u| *u != 0);
                var(
                    &mut b,
                    match (keep, w == w2) {
                        (false, true) => 1,
                        (false, false) => 2,
                        (true, true) => 7,
                        (true, false) => 8,
                    },
                );
                var(&mut b, u64::from(*w));
                if w != w2 {
                    var(&mut b, u64::from(*w2));
                }
                for x in val.iter().chain(unk) {
                    var(&mut b, *x);
                }
            }
            Rec::AllX(w) => {
                var(&mut b, 3);
                var(&mut b, u64::from(*w));
            }
            Rec::AllZ(w) => {
                var(&mut b, 4);
                var(&mut b, u64::from(*w));
            }
            Rec::Ones(w) => {
                var(&mut b, 5);
                var(&mut b, u64::from(*w));
            }
        }
    }
    const H: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push(H[(x >> 4) as usize] as char);
        s.push(H[(x & 15) as usize] as char);
    }
    s
}

/// A group struct body (`    pub s<k>: <ty>,` per line) with its `BitVec` fields first, and the
/// slot of each of them. `None` when the table form is off or the group has no `BitVec` field.
pub(crate) fn prepare_group(body: &str) -> Option<(String, HashMap<String, usize>)> {
    if !enabled() {
        return None;
    }
    let mut bv = String::new();
    let mut rest = String::new();
    let mut slots = HashMap::new();
    for l in body.lines() {
        let f = l
            .trim()
            .strip_prefix("pub ")
            .and_then(|r| r.strip_suffix(": BitVec,"));
        match f {
            Some(name) if !name.contains(' ') => {
                slots.insert(name.to_string(), slots.len());
                bv.push_str(l);
                bv.push('\n');
            }
            _ => {
                rest.push_str(l);
                rest.push('\n');
            }
        }
    }
    if slots.is_empty() {
        return None;
    }
    bv.push_str(&rest);
    Some((bv, slots))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressions_parse_to_records() {
        assert_eq!(parse("BitVec::zero(7)"), Some(Rec::Zero(7)));
        assert_eq!(parse("BitVec::all_x(70)"), Some(Rec::AllX(70)));
        assert_eq!(
            parse("ops::fit(BitVec::from_planes(70, &[0x1, 0x3f], &[0x0, 0x2]), 70, false)"),
            Some(Rec::Planes {
                w: 70,
                w2: 70,
                four: false,
                val: vec![1, 0x3f],
                unk: vec![0, 2]
            })
        );
        // limb count that is not the width's, a signed fit, any other text
        assert_eq!(
            parse("ops::fit(BitVec::from_planes(70, &[0x1], &[0x0]), 70, false)"),
            None
        );
        assert_eq!(
            parse("ops::fit(BitVec::from_planes(8, &[0x1], &[0x2]), 9, true)"),
            Some(Rec::Planes {
                w: 8,
                w2: 9,
                four: true,
                val: vec![1],
                unk: vec![2]
            })
        );
        assert_eq!(parse("Vec::new()"), None);
    }

    #[test]
    fn encoding_is_hex_varints_with_gaps() {
        let t = encode(&[
            (0, Rec::Zero(1)),
            (
                3,
                Rec::Planes {
                    w: 8,
                    w2: 8,
                    four: false,
                    val: vec![0x14],
                    unk: vec![0],
                },
            ),
            (
                4,
                Rec::Planes {
                    w: 8,
                    w2: 9,
                    four: false,
                    val: vec![0x80],
                    unk: vec![0],
                },
            ),
            (
                5,
                Rec::Planes {
                    w: 8,
                    w2: 8,
                    four: false,
                    val: vec![0x1],
                    unk: vec![0x2],
                },
            ),
        ]);
        // (skip 0, kind 0, w 1) (skip 2, kind 6, w 8, 0x14) (skip 0, kind 2, w 8, w2 9, 0x80 0x01, 0)
        // (skip 0, kind 1, w 8, val 1, unk 2)
        assert_eq!(
            t,
            "000001".to_string()
                + "020608"
                + "14"
                + "000208"
                + "09"
                + "8001"
                + "00"
                + "00010801"
                + "02"
        );
    }

    #[test]
    fn group_bodies_put_bitvecs_first() {
        let (b, m) = prepare_group(
            "    pub s1: Vec<u8>,\n    pub s2: BitVec,\n    pub s5: f64,\n    pub s7: BitVec,\n",
        )
        .expect("group");
        assert_eq!(
            b,
            "    pub s2: BitVec,\n    pub s7: BitVec,\n    pub s1: Vec<u8>,\n    pub s5: f64,\n"
        );
        assert_eq!((m["s2"], m["s7"], m.len()), (0, 1, 2));
        assert!(prepare_group("    pub s1: f64,\n").is_none());
    }
}

#[cfg(test)]
mod roundtrip {
    use super::*;
    use carcilator_rt::native::bitvec::BitVec;
    use carcilator_rt::native::ops;

    fn rng(s: &mut u64) -> u64 {
        *s ^= *s << 13;
        *s ^= *s >> 7;
        *s ^= *s << 17;
        *s
    }

    /// The loader builds exactly the values the statements would: random widths (0 to 300),
    /// values with bits above the width and unknown bits, gaps between slots, every record kind.
    #[test]
    fn the_loaded_values_are_the_constructors_values() {
        let mut s = 0x9e37_79b9_7f4a_7c15u64;
        let mut recs: Vec<(usize, Rec)> = Vec::new();
        let mut want: Vec<(usize, BitVec)> = Vec::new();
        let mut slot = 0usize;
        for i in 0..4000 {
            slot += (rng(&mut s) % 3) as usize;
            let w = if i % 7 == 0 {
                1
            } else {
                (rng(&mut s) % 301) as u32
            };
            let n = limbs(w);
            let kind = rng(&mut s) % 8;
            let mut plane = |zero_unk: bool| -> Vec<u64> {
                (0..n)
                    .map(|_| match rng(&mut s) % 4 {
                        0 => 0,
                        1 => !0,
                        _ if zero_unk => rng(&mut s) & 0xff,
                        _ => rng(&mut s),
                    })
                    .collect()
            };
            let val = plane(true);
            let unk = plane(false);
            let w2_rand = (rng(&mut s) % 301) as u32;
            let (rec, bv) = match kind {
                0 => (Rec::Zero(w), BitVec::zero(w)),
                1 => (Rec::AllX(w), BitVec::all_x(w)),
                2 => (Rec::AllZ(w), BitVec::all_z(w)),
                3 => (Rec::Ones(w), BitVec::ones(w)),
                k => {
                    let unk = if k < 6 { vec![0; n] } else { unk };
                    let w2 = if k == 7 { w2_rand } else { w };
                    let four = i % 2 == 0;
                    let bv = ops::fit(BitVec::from_planes(w, &val, &unk), w2, four);
                    (
                        Rec::Planes {
                            w,
                            w2,
                            four,
                            val,
                            unk,
                        },
                        bv,
                    )
                }
            };
            recs.push((slot, rec));
            want.push((slot, bv));
            slot += 1;
        }
        let tab = encode(&recs);
        let mut got: Vec<std::mem::MaybeUninit<BitVec>> =
            (0..slot).map(|_| std::mem::MaybeUninit::uninit()).collect();
        // SAFETY: `got` has a slot for every record and none holds a live value
        unsafe { ops::init_bitvecs(got.as_mut_ptr().cast(), &tab) };
        for (k, bv) in want {
            // SAFETY: the table wrote slot `k`
            let g = unsafe { got[k].assume_init_ref() };
            assert_eq!(g, &bv, "slot {k}");
            assert_eq!(
                (g.width(), g.val_plane(), g.unk_plane()),
                (bv.width(), bv.val_plane(), bv.unk_plane())
            );
        }
    }
}
