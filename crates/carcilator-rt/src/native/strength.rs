// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Per-bit signal strength (IEEE 1800-2023 28.11-28.14, 21.2.1.4), shared by the interpreter and
//! generated models. Used only for nets that need it (`%v` of a net with several drivers, charge
//! storage, bidirectional switch networks); ordinary nets never reach this module.
//!
//! A signal bit is an interval `[lo, hi]` on the scale of Figure 28-2 / Table 28-7: position `-7`
//! is `Su0`, `-1` is `Sm0`, `0` is `HiZ`, `+1` is `Sm1`, `+7` is `Su1`. A known 0 sits on the
//! negative side, a known 1 on the positive side, `z` is `[0,0]`, an unknown spans both sides
//! (`[-6,5]` is `65X`), `L` is `[-s,0]` and `H` is `[0,s]`. A signal is encoded in one byte,
//! `((lo + 7) << 4) | (hi + 7)`, so a vector of `w` bits is `w` bytes.

/// One signal bit: see the module documentation for the encoding.
pub type Sig = u8;

/// A four-state bit as the byte code the callers convert to: 0, 1, X, Z.
pub const B0: u8 = 0;
/// Logic 1.
pub const B1: u8 = 1;
/// Unknown.
pub const BX: u8 = 2;
/// High impedance.
pub const BZ: u8 = 3;

/// The signal `[lo, hi]`.
#[inline]
pub fn mk(lo: i8, hi: i8) -> Sig {
    (((lo + 7) as u8) << 4) | ((hi + 7) as u8)
}

/// Lowest position.
#[inline]
pub fn lo(s: Sig) -> i8 {
    (s >> 4) as i8 - 7
}

/// Highest position.
#[inline]
pub fn hi(s: Sig) -> i8 {
    (s & 15) as i8 - 7
}

/// No drive at all.
pub const Z: Sig = 0x77;

/// A driver's bit `v` (a `B*` code) with the strengths `s0`, `s1` of its drive (levels 0..=7; 0 is
/// `highz`): the side whose strength is `highz` contributes nothing, an unknown spans both sides.
pub fn driver_sig(v: u8, s0: u8, s1: u8) -> Sig {
    match v {
        B0 if s0 > 0 => mk(-(s0 as i8), -(s0 as i8)),
        B1 if s1 > 0 => mk(s1 as i8, s1 as i8),
        BX => mk(-(s0 as i8), s1 as i8),
        _ => Z,
    }
}

/// The signal of a known value at one strength level (a charge-storage or reduced signal).
pub fn level_sig(v: u8, level: u8) -> Sig {
    driver_sig(v, level, level)
}

/// How two signals of equal strength and opposite value combine.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wired {
    /// Not wired: an unknown with both strengths (28.12.2).
    None,
    /// `wand`/`triand`: 0 (28.12.4).
    And,
    /// `wor`/`trior`: 1 (28.12.4).
    Or,
}

/// The result of two single strength levels `p`, `q` (signed positions) meeting (28.12.1).
fn pair(p: i8, q: i8, wired: Wired) -> (i8, i8) {
    if p == 0 {
        return (q, q);
    }
    if q == 0 {
        return (p, p);
    }
    let (ap, aq) = (p.abs(), q.abs());
    if (p > 0) == (q > 0) {
        let r = if ap >= aq { p } else { q };
        return (r, r);
    }
    if ap > aq {
        (p, p)
    } else if aq > ap {
        (q, q)
    } else {
        match wired {
            Wired::None => (-ap, ap),
            Wired::And => (-ap, -ap),
            Wired::Or => (ap, ap),
        }
    }
}

/// The combination of two signals (28.12): every level of one meets every level of the other as
/// two unambiguous signals do, and the result spans all the outcomes, so a range that two
/// opposite values leave open is filled (28.12.3 rule c).
pub fn combine(a: Sig, b: Sig, wired: Wired) -> Sig {
    if a == Z {
        return b;
    }
    if b == Z {
        return a;
    }
    let (mut l, mut h) = (i8::MAX, i8::MIN);
    for p in lo(a)..=hi(a) {
        for q in lo(b)..=hi(b) {
            let (x, y) = pair(p, q, wired);
            l = l.min(x);
            h = h.max(y);
        }
    }
    mk(l, h)
}

/// The strength reduction of a signal passing a switch (28.13: supply to strong; 28.14 Table 28-8
/// for a resistive device).
pub fn reduce(s: Sig, resistive: bool) -> Sig {
    let f = |p: i8| -> i8 {
        let l = p.abs();
        let r = if resistive {
            match l {
                7 | 6 => 5,
                5 => 3,
                4 => 2,
                3 => 2,
                2 => 1,
                other => other,
            }
        } else if l == 7 {
            6
        } else {
            l
        };
        if p < 0 { -r } else { r }
    };
    mk(f(lo(s)), f(hi(s)))
}

/// The four-state value a signal reads as: known sides give 0 or 1, `z` is `z`, everything
/// ambiguous (including `L` and `H`) is unknown.
pub fn value(s: Sig) -> u8 {
    let (l, h) = (lo(s), hi(s));
    if l == 0 && h == 0 {
        BZ
    } else if h < 0 {
        B0
    } else if l > 0 {
        B1
    } else {
        BX
    }
}

fn mnemonic(level: i8) -> &'static str {
    match level {
        7 => "Su",
        6 => "St",
        5 => "Pu",
        4 => "La",
        3 => "We",
        2 => "Me",
        1 => "Sm",
        _ => "Hi",
    }
}

/// The three characters of `%v` (21.2.1.4, Table 21-4/21-5) of one signal.
pub fn format_v(s: Sig) -> String {
    let (l, h) = (lo(s), hi(s));
    let digit = |x: i8| char::from(b'0' + x as u8);
    if l == 0 && h == 0 {
        return "HiZ".to_string();
    }
    if h < 0 {
        // a known 0: a mnemonic without a range, else the greatest and least levels
        return if l == h {
            format!("{}0", mnemonic(-l))
        } else {
            format!("{}{}0", digit(-l), digit(-h))
        };
    }
    if l > 0 {
        return if l == h {
            format!("{}1", mnemonic(h))
        } else {
            format!("{}{}1", digit(h), digit(l))
        };
    }
    if h == 0 {
        return format!("{}L", mnemonic(-l));
    }
    if l == 0 {
        return format!("{}H", mnemonic(h));
    }
    if -l == h {
        format!("{}X", mnemonic(h))
    } else {
        format!("{}{}X", digit(-l), digit(h))
    }
}

/// Resolve the drivers of one bit: each is `(bit code, strength0, strength1)`. `charge` is the
/// level of a `trireg`'s stored charge and `prev` its previous value (28.15.2), `pull` the level
/// a `tri0` (`Some(-5)` as a position) or `tri1` net pulls an undriven bit to.
pub fn resolve_bit<I: IntoIterator<Item = (u8, u8, u8)>>(
    drivers: I,
    wired: Wired,
    pull: Option<i8>,
    charge: Option<(u8, u8)>,
) -> Sig {
    let mut r = Z;
    for (v, s0, s1) in drivers {
        r = combine(r, driver_sig(v, s0, s1), wired);
    }
    if r == Z {
        if let Some(p) = pull {
            return mk(p, p);
        }
        if let Some((prev, level)) = charge {
            return level_sig(prev, level);
        }
    }
    r
}

/// The strength of every bit of a net (28.12). `res` is a `net::` resolution kind, `drivers` the
/// per-driver bit codes (`B0`..`BZ`, a missing bit is `z`) by driver id, `strengths` the drivers
/// with a non-default drive `(id, strength0, strength1)` (the others drive strong), `prev` the
/// net's current bit codes (the charge a `trireg` holds, kept at `charge` level).
pub fn net_strengths(
    res: u8,
    w: usize,
    drivers: &[(usize, Vec<u8>)],
    strengths: &[(usize, u8, u8)],
    prev: &[u8],
    charge: u8,
) -> Vec<Sig> {
    use super::net::{TRI0, TRI1, TRIREG, TWO_STATE, WAND, WOR};
    let res = res & !TWO_STATE;
    let wired = match res {
        WAND => Wired::And,
        WOR => Wired::Or,
        _ => Wired::None,
    };
    let pull = match res {
        TRI0 => Some(-5),
        TRI1 => Some(5),
        _ => None,
    };
    (0..w)
        .map(|i| {
            let drv = drivers.iter().map(|(id, v)| {
                let (s0, s1) = strengths
                    .iter()
                    .find(|s| s.0 == *id)
                    .map_or((6, 6), |s| (s.1, s.2));
                (v.get(i).copied().unwrap_or(BZ), s0, s1)
            });
            let ch = (res == TRIREG).then(|| (prev.get(i).copied().unwrap_or(BX), charge));
            resolve_bit(drv, wired, pull, ch)
        })
        .collect()
}

/// The text of `%v` for the bytes of a strength vector (bit `i` at byte `i`), most significant
/// bit first, separated by spaces.
pub fn format_vector(bytes: &[u8]) -> String {
    bytes
        .iter()
        .rev()
        .map(|b| format_v(*b))
        .collect::<Vec<_>>()
        .join(" ")
}

/// One bidirectional switch of a network: `a` and `b` are member indices, `sense` is 0 for a switch
/// that always conducts (`tran`, `rtran`), 1 when control 1 turns it on (`tranif1`), 2 when
/// control 0 does (`tranif0`); `resistive` marks `rtran*`; `ctl` indexes the control values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwEdge {
    /// First terminal.
    pub a: u8,
    /// Second terminal.
    pub b: u8,
    /// Conduction sense.
    pub sense: u8,
    /// Resistive device (28.14).
    pub resistive: bool,
    /// Index of the control value; ignored for sense 0.
    pub ctl: u8,
    /// Passes the signal of `a` to `b` only (a unidirectional resistive MOS device).
    pub directed: bool,
}

/// The signals of one bit of every member of a switch network (28.8, 28.13, 28.14): `ext` are the
/// signals the members' own drivers give, `ctl` the control values (`B*` codes). Every member
/// sees its own signal combined with what reaches it through the conducting switches, each hop
/// reducing the strength; a switch whose control is unknown passes the signal or high impedance
/// (the hull of the signal and `z`). Solved by relaxation (the combination of signals is
/// monotone), so a network with loops settles.
pub fn switch_solve_bit(ext: &[Sig], edges: &[SwEdge], ctl: &[u8]) -> Vec<Sig> {
    let n = ext.len();
    let mut v: Vec<Sig> = ext.to_vec();
    for _ in 0..(8 * n + 8) {
        let mut next: Vec<Sig> = ext.to_vec();
        for e in edges {
            let state = match e.sense {
                0 => 1,
                s => match ctl.get(e.ctl as usize).copied().unwrap_or(BX) {
                    B1 => u8::from(s == 1),
                    B0 => u8::from(s == 2),
                    _ => 2,
                },
            };
            if state == 0 {
                continue;
            }
            let both = [(e.a as usize, e.b as usize), (e.b as usize, e.a as usize)];
            for &(from, to) in &both[..if e.directed { 1 } else { 2 }] {
                let mut c = reduce(v[from], e.resistive);
                if state == 2 {
                    c = mk(lo(c).min(0), hi(c).max(0));
                }
                next[to] = combine(next[to], c, Wired::None);
            }
        }
        if next == v {
            break;
        }
        v = next;
    }
    v
}

/// [`switch_solve_bit`] for whole vectors: `ext[i]` are the signal bytes of member `i`, bit by bit;
/// the result is the signal bytes of `member`.
pub fn switch_solve(ext: &[Vec<u8>], edges: &[SwEdge], ctl: &[u8], member: usize) -> Vec<Sig> {
    let w = ext.first().map_or(0, Vec::len);
    (0..w)
        .map(|j| {
            let e: Vec<Sig> = ext.iter().map(|m| m.get(j).copied().unwrap_or(Z)).collect();
            switch_solve_bit(&e, edges, ctl)[member]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(s: Sig) -> String {
        format_v(s)
    }

    #[test]
    fn lrm_28_12_examples() {
        // 28.12.1: pull1 against strong0 gives strong0; Su1 beats St0
        assert_eq!(
            f(combine(
                driver_sig(B1, 5, 5),
                driver_sig(B0, 6, 6),
                Wired::None
            )),
            "St0"
        );
        assert_eq!(
            f(combine(
                driver_sig(B1, 7, 7),
                driver_sig(B0, 6, 6),
                Wired::None
            )),
            "Su1"
        );
        // like values: the greater strength
        assert_eq!(
            f(combine(
                driver_sig(B1, 3, 3),
                driver_sig(B1, 5, 5),
                Wired::None
            )),
            "Pu1"
        );
        // Figure 28-4: weak1 against weak0 is WeX
        assert_eq!(
            f(combine(
                driver_sig(B1, 3, 3),
                driver_sig(B0, 3, 3),
                Wired::None
            )),
            "WeX"
        );
        // Figure 28-9: PuH against WeL is 35X
        let puh = mk(0, 5);
        let wel = mk(-3, 0);
        assert_eq!(f(puh), "PuH");
        assert_eq!(f(wel), "WeL");
        assert_eq!(f(combine(puh, wel, Wired::None)), "35X");
        // Figure 28-11: a range 6..5 of 1 and a range 5..3 of 0 give 56X? the extremes: 6 and 5
        assert_eq!(f(mk(5, 6)), "651");
        assert_eq!(f(mk(-5, -3)), "530");
        assert_eq!(f(combine(mk(5, 6), mk(-5, -3), Wired::None)), "56X");
        // Figure 28-16: StH against We0 is 36X
        assert_eq!(
            f(combine(mk(0, 6), driver_sig(B0, 3, 3), Wired::None)),
            "36X"
        );
        // 28.12.3: Pu1 against a 6/3 unknown keeps the greater 0 extreme: 65X
        assert_eq!(
            f(combine(driver_sig(B1, 5, 5), mk(-6, 3), Wired::None)),
            "65X"
        );
        // 28.12.3: weaker levels of an ambiguous signal disappear
        assert_eq!(
            f(combine(driver_sig(B1, 5, 5), mk(-3, 3), Wired::None)),
            "Pu1"
        );
    }

    #[test]
    fn z_and_value_reads() {
        assert_eq!(f(Z), "HiZ");
        assert_eq!(
            combine(Z, driver_sig(B0, 5, 5), Wired::None),
            driver_sig(B0, 5, 5)
        );
        assert_eq!(value(mk(0, 5)), BX);
        assert_eq!(value(mk(-3, -3)), B0);
        assert_eq!(value(Z), BZ);
    }

    #[test]
    fn wired_logic() {
        // Figure 28-25: strengths 6/5 of 0 against 5 of 1: wand keeps the 0, wor takes the 1 at 5
        let a = mk(-6, -5);
        let b = driver_sig(B1, 5, 5);
        assert_eq!(f(combine(a, b, Wired::And)), "650");
        assert_eq!(
            value(combine(
                driver_sig(B0, 3, 3),
                driver_sig(B1, 3, 3),
                Wired::Or
            )),
            B1
        );
        assert_eq!(
            value(combine(
                driver_sig(B0, 3, 3),
                driver_sig(B1, 3, 3),
                Wired::And
            )),
            B0
        );
    }

    #[test]
    fn reduction() {
        // 28.13: supply passes as strong; Table 28-8 for resistive devices
        assert_eq!(f(reduce(driver_sig(B1, 7, 7), false)), "St1");
        assert_eq!(f(reduce(driver_sig(B1, 6, 6), false)), "St1");
        assert_eq!(f(reduce(driver_sig(B0, 7, 7), true)), "Pu0");
        assert_eq!(f(reduce(driver_sig(B0, 6, 6), true)), "Pu0");
        assert_eq!(f(reduce(driver_sig(B1, 5, 5), true)), "We1");
        assert_eq!(f(reduce(driver_sig(B1, 4, 4), true)), "Me1");
        assert_eq!(f(reduce(driver_sig(B1, 3, 3), true)), "Me1");
        assert_eq!(f(reduce(driver_sig(B1, 2, 2), true)), "Sm1");
        assert_eq!(f(reduce(driver_sig(B1, 1, 1), true)), "Sm1");
        assert_eq!(f(reduce(Z, true)), "HiZ");
    }

    #[test]
    fn switch_networks() {
        let e = |a, b, sense, resistive, ctl| SwEdge {
            a,
            b,
            sense,
            resistive,
            ctl,
            directed: false,
        };
        // tranif1 on: a strong 1 reaches the floating side; off: it does not
        let ext = [driver_sig(B1, 6, 6), Z];
        let on = switch_solve_bit(&ext, &[e(0, 1, 1, false, 0)], &[B1]);
        assert_eq!(f(on[1]), "St1");
        let off = switch_solve_bit(&ext, &[e(0, 1, 1, false, 0)], &[B0]);
        assert_eq!(f(off[1]), "HiZ");
        // supply passes as strong; a resistive device gives pull
        let sup = [driver_sig(B0, 7, 7), Z];
        assert_eq!(
            f(switch_solve_bit(&sup, &[e(0, 1, 0, false, 0)], &[])[1]),
            "St0"
        );
        assert_eq!(
            f(switch_solve_bit(&sup, &[e(0, 1, 0, true, 0)], &[])[1]),
            "Pu0"
        );
        // contention across a conducting tran: both sides unknown; the strong side wins over a weak one
        let c = [driver_sig(B1, 6, 6), driver_sig(B0, 6, 6)];
        assert_eq!(
            f(switch_solve_bit(&c, &[e(0, 1, 0, false, 0)], &[])[0]),
            "StX"
        );
        let w = [driver_sig(B1, 6, 6), driver_sig(B0, 3, 3)];
        assert_eq!(
            f(switch_solve_bit(&w, &[e(0, 1, 0, false, 0)], &[])[1]),
            "St1"
        );
        // an unknown control passes the signal or high impedance: strong 1 becomes StH
        let u = switch_solve_bit(&ext, &[e(0, 1, 1, false, 0)], &[BX]);
        assert_eq!(f(u[1]), "StH");
        // a chain of two resistive hops: strong, pull, weak
        let ch = [driver_sig(B1, 6, 6), Z, Z];
        let r = switch_solve_bit(&ch, &[e(0, 1, 0, true, 0), e(1, 2, 0, true, 0)], &[]);
        assert_eq!(f(r[1]), "Pu1");
        assert_eq!(f(r[2]), "We1");
    }

    #[test]
    fn net_kinds() {
        // an undriven tri1 bit pulls to Pu1; a charged trireg keeps its value at the charge level
        assert_eq!(
            f(resolve_bit([(BZ, 6, 6)], Wired::None, Some(5), None)),
            "Pu1"
        );
        assert_eq!(
            f(resolve_bit([(BZ, 6, 6)], Wired::None, None, Some((B1, 2)))),
            "Me1"
        );
        assert_eq!(f(resolve_bit([(B0, 0, 6)], Wired::None, None, None)), "HiZ");
        assert_eq!(f(resolve_bit([(BX, 0, 6)], Wired::None, None, None)), "StH");
        assert_eq!(f(resolve_bit([(B0, 6, 0)], Wired::None, None, None)), "St0");
    }
}
