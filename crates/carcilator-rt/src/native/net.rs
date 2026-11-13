// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Net resolution for generated models: `carc-interp`'s `resolve_net` (`sched.rs`), which follows
//! IEEE 1800-2023 section 28.12, including drive strengths on continuous assignments (the
//! generator emits the non-default ones as a `(driver, strength0, strength1)` table). A user
//! resolution function is refused by the generator.

use super::bitvec::{Bit, BitVec};

/// Resolution kinds, numbered as the generator emits them.
pub const WIRE: u8 = 0;
/// `wand`/`triand`.
pub const WAND: u8 = 1;
/// `wor`/`trior`.
pub const WOR: u8 = 2;
/// `tri0`.
pub const TRI0: u8 = 3;
/// `tri1`.
pub const TRI1: u8 = 4;
/// `trireg`.
pub const TRIREG: u8 = 5;

/// Strength levels of a `(driver, strength0, strength1)` table entry, weakest first.
pub const ST_HIGHZ: u8 = 0;
/// `weak`.
pub const ST_WEAK: u8 = 1;
/// `pull`.
pub const ST_PULL: u8 = 2;
/// `strong`, the default.
pub const ST_STRONG: u8 = 3;
/// `supply`.
pub const ST_SUPPLY: u8 = 4;

/// Non-default drive strengths by driver id: `(driver, strength0, strength1)`.
pub type Strengths = [(usize, u8, u8)];

/// Flag or-ed into the kind of a net of a two-state design (Verilator's model, not LRM
/// four-state): drivers that disagree resolve to 1, the OR of the enabled drivers, which is what
/// Verilator's tristate lowering computes (`(en0 & d0) | (en1 & d1)`).
pub const TWO_STATE: u8 = 0x80;

/// [`drive`] without the re-resolution: a wholly forced net keeps its value but the driver's
/// stays current.
#[inline]
pub fn drive_only(
    drivers: &mut Vec<(usize, BitVec)>,
    dr: usize,
    width: u32,
    lb: Option<i64>,
    nv: &BitVec,
) {
    let pos = match drivers.iter().position(|d| d.0 == dr) {
        Some(p) => p,
        None => {
            drivers.push((dr, BitVec::all_z(width)));
            drivers.len() - 1
        }
    };
    match lb {
        Some(l) => drivers[pos].1.set_slice(l, nv),
        None => drivers[pos].1 = nv.clone(),
    }
}

/// A driver's store into a net, as the generator used to spell it out per store (about 500
/// bytes): keep `nv` as driver `dr`'s value (the whole value, or the bits at `lb`), re-resolve the
/// net into `base`.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn drive(
    drivers: &mut Vec<(usize, BitVec)>,
    dr: usize,
    width: u32,
    lb: Option<i64>,
    nv: &BitVec,
    res: u8,
    strengths: &Strengths,
    base: &mut BitVec,
    four_state: bool,
) {
    drive_impl(
        drivers,
        dr,
        width,
        lb,
        nv,
        res,
        strengths,
        base,
        four_state,
        net_full(),
    );
}

#[allow(clippy::too_many_arguments)]
fn drive_impl(
    drivers: &mut Vec<(usize, BitVec)>,
    dr: usize,
    width: u32,
    lb: Option<i64>,
    nv: &BitVec,
    res: u8,
    strengths: &Strengths,
    base: &mut BitVec,
    four_state: bool,
    full: bool,
) {
    let first = drivers.is_empty();
    let pos = match drivers.iter().position(|d| d.0 == dr) {
        Some(p) => p,
        None => {
            drivers.push((dr, BitVec::all_z(width)));
            drivers.len() - 1
        }
    };
    match lb {
        Some(l) => drivers[pos].1.set_slice(l, nv),
        None => drivers[pos].1 = nv.clone(),
    }
    // A store to a slice of a net with many drivers (a wide bus built from per-lane assigns)
    // changes only the limbs the slice covers: re-resolving every limb for every driver made each
    // store O(drivers x width) (HammerBlade 16x8: a 107 520-bit net). Bits are independent in
    // every resolution kind, so the limbs of the slice resolve alone and the rest of `base`,
    // resolved by an earlier store, stays. `CARC_NET_FULL=1` keeps the full resolution.
    if let Some(l) = lb
        && !first
        && l >= 0
        && nv.width() > 0
        && l as u64 + nv.width() as u64 <= width as u64
        && base.width() == width
        && strengths.is_empty()
        && !full
        && drivers.iter().all(|d| d.1.width() >= width)
    {
        let (k0, k1) = (l as usize / 64, (l as usize + nv.width() as usize - 1) / 64);
        let two = res & TWO_STATE != 0;
        let res = res & !TWO_STATE;
        for k in k0..=k1 {
            let (mut v, mut u) = resolve_limb(res, two, drivers, base, k);
            if !four_state {
                v &= !u;
                u = 0;
            }
            base.set_limb(k, v, u);
        }
        return;
    }
    let r = resolve_net(res, drivers, strengths, base);
    *base = super::ops::fit(r, width, four_state);
}

/// `CARC_NET_FULL=1`: every store re-resolves the whole net (A/B switch).
fn net_full() -> bool {
    static FULL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FULL.get_or_init(|| std::env::var_os("CARC_NET_FULL").is_some())
}

/// The strength of every bit of a net (`SysFn::NetStrength`): one byte per bit, packed into a
/// `8 * width`-bit vector; `drivers` empty means the net's own value drives strong.
pub fn net_strength_bits(
    res: u8,
    drivers: &[(usize, BitVec)],
    strengths: &Strengths,
    cur: &BitVec,
    charge: u8,
) -> BitVec {
    use super::strength as st;
    let w = cur.width();
    let code = |b: Bit| match b {
        Bit::Zero => st::B0,
        Bit::One => st::B1,
        Bit::X => st::BX,
        Bit::Z => st::BZ,
    };
    let curc: Vec<u8> = (0..w).map(|i| code(cur.bit(i))).collect();
    let sigs: Vec<u8> = if drivers.is_empty() && res & !TWO_STATE != TRIREG {
        curc.iter().map(|c| st::driver_sig(*c, 6, 6)).collect()
    } else {
        let drv: Vec<(usize, Vec<u8>)> = drivers
            .iter()
            .map(|(id, v)| (*id, (0..w).map(|i| code(v.bit(i))).collect()))
            .collect();
        // the table numbers strengths as `ST_*`; the signal model uses the LRM levels (28.11)
        let lvl = |s: u8| [0u8, 3, 5, 6, 7][usize::from(s).min(4)];
        let lrm: Vec<(usize, u8, u8)> = strengths
            .iter()
            .map(|d| (d.0, lvl(d.1), lvl(d.2)))
            .collect();
        st::net_strengths(res, w as usize, &drv, &lrm, &curc, charge)
    };
    let mut out = BitVec::zero(w * 8);
    for (i, sg) in sigs.iter().enumerate() {
        for k in 0..8u32 {
            if sg >> k & 1 == 1 {
                out.set_bit(i as u32 * 8 + k, Bit::One);
            }
        }
    }
    out
}

/// The bytes of a strength vector (byte `i` is the signal of bit `i`).
fn sig_bytes(v: &BitVec) -> Vec<u8> {
    (0..v.width() / 8)
        .map(|i| {
            (0..8).fold(0u8, |a, k| {
                a | (u8::from(v.bit(i * 8 + k) == Bit::One) << k)
            })
        })
        .collect()
}

/// `SysFn::SwitchSolve`: `args` are the strength vectors of the `n` members, then the controls.
pub fn switch_solve_bits(
    n: usize,
    member: usize,
    edges: &[(u8, u8, u8, bool, u8, bool)],
    args: &[&BitVec],
) -> BitVec {
    use super::strength as st;
    let ext: Vec<Vec<u8>> = args.iter().take(n).map(|v| sig_bytes(v)).collect();
    let ctl: Vec<u8> = args
        .iter()
        .skip(n)
        .map(|v| match v.bit(0) {
            Bit::Zero => st::B0,
            Bit::One => st::B1,
            Bit::X => st::BX,
            Bit::Z => st::BZ,
        })
        .collect();
    let es: Vec<st::SwEdge> = edges
        .iter()
        .map(|&(a, b, sense, resistive, c, directed)| st::SwEdge {
            a,
            b,
            sense,
            resistive,
            ctl: c,
            directed,
        })
        .collect();
    let sigs = st::switch_solve(&ext, &es, &ctl, member);
    let mut out = BitVec::zero(sigs.len() as u32 * 8);
    for (i, sg) in sigs.iter().enumerate() {
        for k in 0..8u32 {
            if sg >> k & 1 == 1 {
                out.set_bit(i as u32 * 8 + k, Bit::One);
            }
        }
    }
    out
}

/// `SysFn::StrValue`: the four-state value of a strength vector.
pub fn str_value_bits(v: &BitVec) -> BitVec {
    use super::strength as st;
    let sv = sig_bytes(v);
    let mut out = BitVec::zero(sv.len() as u32);
    for (i, sg) in sv.iter().enumerate() {
        out.set_bit(
            i as u32,
            match st::value(*sg) {
                st::B0 => Bit::Zero,
                st::B1 => Bit::One,
                st::BX => Bit::X,
                _ => Bit::Z,
            },
        );
    }
    out
}

/// Resolve the drivers of a net bit by bit; `prev` is the net's current value (the width, and
/// the held value of a `trireg`). `strengths` lists the drivers with a non-default strength.
pub fn resolve_net(
    res: u8,
    drivers: &[(usize, BitVec)],
    strengths: &Strengths,
    prev: &BitVec,
) -> BitVec {
    // A design with drive strengths keeps the LRM X: a pull crossing an output port reaches the
    // parent net as a strong driver (the connection drives the resolved value), so a conflict
    // there is not a real one and the OR would read it as a 1.
    let two = res & TWO_STATE != 0;
    let res = res & !TWO_STATE;
    let graded = !strengths.is_empty()
        && res != WAND
        && res != WOR
        && drivers.iter().any(|d| strengths.iter().any(|s| s.0 == d.0));
    if graded {
        return resolve_graded(res, two, drivers, strengths, prev);
    }
    let w = prev.width();
    if drivers.iter().all(|d| d.1.width() >= w) {
        return resolve_planes(res, two, drivers, prev);
    }
    resolve_bits(res, two, drivers, prev)
}

/// LRM 28.12 with strengths: per bit the strongest contribution wins, equal strengths that
/// disagree (or an unknown) give X, a `highz` side contributes nothing. Same as the interpreter.
fn resolve_graded(
    res: u8,
    two: bool,
    drivers: &[(usize, BitVec)],
    strengths: &Strengths,
    prev: &BitVec,
) -> BitVec {
    let w = prev.width();
    let mut out = BitVec::zero(w);
    for i in 0..w {
        let mut best: Option<(u8, Bit)> = None;
        for (id, v) in drivers {
            let (s0, s1) = strengths
                .iter()
                .find(|s| s.0 == *id)
                .map_or((ST_STRONG, ST_STRONG), |s| (s.1, s.2));
            let (st, val) = match v.bit(i) {
                Bit::Zero => (s0, Bit::Zero),
                Bit::One => (s1, Bit::One),
                Bit::X => (s0.max(s1), Bit::X),
                Bit::Z => continue,
            };
            if st == ST_HIGHZ {
                continue;
            }
            best = match best {
                Some((bs, _)) if bs > st => best,
                // Equal strengths that disagree: X by the LRM; Verilator's two-state domain ORs
                // the drivers of one strength (V3Tristate `aggregateTriSameStrength`).
                Some((bs, bv)) if bs == st => Some((
                    bs,
                    if bv == val {
                        bv
                    } else if two && bv != Bit::X && val != Bit::X {
                        Bit::One
                    } else {
                        Bit::X
                    },
                )),
                _ => Some((st, val)),
            };
        }
        let b = best.map_or(Bit::Z, |b| b.1);
        let b = match (res, b) {
            (TRI0, Bit::Z) => Bit::Zero,
            (TRI1, Bit::Z) => Bit::One,
            (TRIREG, Bit::Z) => prev.bit(i),
            (_, b) => b,
        };
        out.set_bit(i, b);
    }
    out
}

/// [`resolve_net`] one bit at a time (also the reference of the limb-parallel path).
fn resolve_bits(res: u8, two: bool, drivers: &[(usize, BitVec)], prev: &BitVec) -> BitVec {
    let w = prev.width();
    let mut out = BitVec::zero(w);
    for i in 0..w {
        let bits: Vec<Bit> = drivers.iter().map(|d| d.1.bit(i)).collect();
        let has = |b: Bit| bits.contains(&b);
        let any_unknown = has(Bit::X);
        let b = match res {
            WAND => {
                if has(Bit::Zero) {
                    Bit::Zero
                } else if any_unknown {
                    Bit::X
                } else if has(Bit::One) {
                    Bit::One
                } else {
                    Bit::Z
                }
            }
            WOR => {
                if has(Bit::One) {
                    Bit::One
                } else if any_unknown {
                    Bit::X
                } else if has(Bit::Zero) {
                    Bit::Zero
                } else {
                    Bit::Z
                }
            }
            _ => {
                let known: Vec<Bit> = bits.iter().copied().filter(|b| *b != Bit::Z).collect();
                if known.is_empty() {
                    Bit::Z
                } else if known.iter().all(|b| *b == known[0]) && known[0] != Bit::X {
                    known[0]
                } else if two && !known.contains(&Bit::X) {
                    Bit::One
                } else {
                    Bit::X
                }
            }
        };
        let b = match (res, b) {
            (TRI0, Bit::Z) => Bit::Zero,
            (TRI1, Bit::Z) => Bit::One,
            (TRIREG, Bit::Z) => prev.bit(i),
            (_, b) => b,
        };
        out.set_bit(i, b);
    }
    out
}

/// [`resolve_net`] a limb at a time: per bit position, which of 0/1/X/Z occur among the drivers.
/// Requires every driver to be at least as wide as the net (the caller checks); the per-bit
/// loop above handles narrower drivers (their missing bits read X).
fn resolve_planes(res: u8, two: bool, drivers: &[(usize, BitVec)], prev: &BitVec) -> BitVec {
    let w = prev.width();
    let n = (w as usize).div_ceil(64).max(1);
    let mut val = vec![0u64; n];
    let mut unk = vec![0u64; n];
    for k in 0..n {
        (val[k], unk[k]) = resolve_limb(res, two, drivers, prev, k);
    }
    BitVec::from_planes(w, &val, &unk)
}

/// Limb `k` of [`resolve_planes`] (bits past the width are not cleared).
#[inline]
fn resolve_limb(
    res: u8,
    two: bool,
    drivers: &[(usize, BitVec)],
    prev: &BitVec,
    k: usize,
) -> (u64, u64) {
    let (mut h0, mut h1, mut hx) = (0u64, 0u64, 0u64);
    for d in drivers {
        let v = d.1.val_plane().get(k).copied().unwrap_or(0);
        let u = d.1.unk_plane().get(k).copied().unwrap_or(0);
        h0 |= !v & !u;
        h1 |= v & !u;
        hx |= !v & u;
    }
    let z = !(h0 | h1 | hx);
    let (one, x) = match res {
        WAND => (h1 & !h0 & !hx, hx & !h0),
        WOR => (h1, hx & !h1),
        _ if two => (h1 & !hx, hx),
        _ => (h1 & !h0 & !hx, hx | (h0 & h1)),
    };
    let (pv, pu) = (prev.val_plane()[k], prev.unk_plane()[k]);
    let (zv, zu) = match res {
        TRI0 => (0, 0),
        TRI1 => (!0, 0),
        TRIREG => (pv, pu),
        _ => (!0, !0),
    };
    (one | (z & zv), x | (z & zu))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strengths_match_interpreter_rules() {
        let one = BitVec::from_planes(1, &[1], &[0]);
        let zero = BitVec::zero(1);
        let prev = BitVec::zero(1);
        // strong 1 against pull 0: the strong driver wins
        let d = [(1, one.clone()), (2, zero.clone())];
        let st = [(2usize, ST_PULL, ST_PULL)];
        assert_eq!(resolve_net(WIRE, &d, &st, &prev), one);
        // equal strengths that disagree give X
        let st = [(2usize, ST_STRONG, ST_STRONG)];
        assert_eq!(resolve_net(WIRE, &d, &st, &prev).bit(0), Bit::X);
        // a highz side contributes nothing
        let d = [(1, one.clone()), (2, zero)];
        let st = [(1usize, ST_HIGHZ, ST_HIGHZ)];
        assert_eq!(resolve_net(WIRE, &d, &st, &prev).bit(0), Bit::Zero);
    }

    #[test]
    fn limb_parallel_equals_per_bit() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..400 {
            let w = [1u32, 7, 64, 65, 129, 200][round % 6];
            let nd = 1 + (next() % 5) as usize;
            let mk = |n: &mut dyn FnMut() -> u64| {
                let mut b = BitVec::zero(w);
                for i in 0..w {
                    let bit = [Bit::Zero, Bit::One, Bit::X, Bit::Z][(n() % 4) as usize];
                    b.set_bit(i, bit);
                }
                b
            };
            let drivers: Vec<(usize, BitVec)> = (0..nd).map(|i| (i, mk(&mut next))).collect();
            let prev = mk(&mut next);
            for (res, two) in [WIRE, WAND, WOR, TRI0, TRI1, TRIREG]
                .into_iter()
                .flat_map(|r| [(r, false), (r, true)])
            {
                assert_eq!(
                    resolve_planes(res, two, &drivers, &prev),
                    resolve_bits(res, two, &drivers, &prev),
                    "res {res} two {two} w {w}"
                );
            }
        }
    }

    /// A slice store re-resolves only the limbs it covers: the result equals the full
    /// resolution after every store (limb-parallel kinds, 4- and 2-state), and a limb outside the
    /// slice is left alone (`CARC_NET_FULL=1` rewrites it).
    #[test]
    fn slice_drive_resolves_only_its_limbs() {
        let mut seed = 0x1234_5678_9abc_def1u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let width = 400u32;
        for (res, four) in [
            (WIRE, true),
            (WIRE, false),
            (WAND, true),
            (WOR, true),
            (TRI0, true),
            (TRIREG, true),
        ] {
            let nd = 6usize;
            let mut d_inc: Vec<(usize, BitVec)> = Vec::new();
            let mut d_full: Vec<(usize, BitVec)> = Vec::new();
            let (mut b_inc, mut b_full) = (BitVec::zero(width), BitVec::zero(width));
            for step in 0..300 {
                let dr = (next() % nd as u64) as usize;
                let lw = 1 + (next() % 90) as u32;
                let lsb = (next() % (width - lw + 1) as u64) as i64;
                let mut nv = BitVec::zero(lw);
                for i in 0..lw {
                    let bit = [Bit::Zero, Bit::One, Bit::X, Bit::Z][(next() % 4) as usize];
                    nv.set_bit(i, bit);
                }
                let lb = if step % 7 == 0 { None } else { Some(lsb) };
                let nv = if lb.is_none() {
                    BitVec::all_z(width)
                } else {
                    nv
                };
                drive_impl(
                    &mut d_inc,
                    dr,
                    width,
                    lb,
                    &nv,
                    res,
                    &[],
                    &mut b_inc,
                    four,
                    false,
                );
                drive_impl(
                    &mut d_full,
                    dr,
                    width,
                    lb,
                    &nv,
                    res,
                    &[],
                    &mut b_full,
                    four,
                    true,
                );
                assert_eq!(b_inc, b_full, "res {res} four {four} step {step}");
            }
        }
        // a limb the slice does not cover keeps its (stale) value
        let mut drivers: Vec<(usize, BitVec)> = Vec::new();
        let mut base = BitVec::zero(width);
        let one = BitVec::from_planes(8, &[0xff], &[0]);
        drive_impl(
            &mut drivers,
            1,
            width,
            Some(0),
            &one,
            WIRE,
            &[],
            &mut base,
            true,
            false,
        );
        let poison = BitVec::from_planes(width, &[0, 0, 0, 0, 0, 0, 0], &[0; 7]);
        base = poison.clone();
        drive_impl(
            &mut drivers,
            2,
            width,
            Some(8),
            &one,
            WIRE,
            &[],
            &mut base,
            true,
            false,
        );
        assert_eq!(base.val_plane()[3], 0, "limb 3 was rewritten");
        drive_impl(
            &mut drivers,
            2,
            width,
            Some(8),
            &one,
            WIRE,
            &[],
            &mut base,
            true,
            true,
        );
        assert_ne!(
            base.val_plane()[3],
            0,
            "full resolution rewrites every limb"
        );
    }
}
