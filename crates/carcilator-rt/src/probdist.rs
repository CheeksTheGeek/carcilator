// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `$dist_*` (IEEE 1800-2023 20.15, Annex N `rtl_dist_*`), the algorithms and operation order of
//! Verilator's `verilated_probdist.cpp` (`VL_DIST_*`), so the sequences for a given seed match.

/// Which distribution function: the codes of `carc_ir::DistKind::code`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DistKind {
    Uniform,
    Normal,
    Exponential,
    Poisson,
    ChiSquare,
    T,
    Erlang,
}

impl DistKind {
    /// The kind for `code` (`carc_ir::DistKind::code`).
    pub fn from_code(code: u8) -> DistKind {
        match code {
            0 => DistKind::Uniform,
            1 => DistKind::Normal,
            2 => DistKind::Exponential,
            3 => DistKind::Poisson,
            4 => DistKind::ChiSquare,
            5 => DistKind::T,
            _ => DistKind::Erlang,
        }
    }
}

/// `$dist_*` as one pure operation for the backends: the seed in, the 64-bit value
/// `{new_seed, result}` out.
pub fn dist_packed(code: u8, seed: u32, a: u32, b: u32) -> u64 {
    let mut s = seed;
    let r = dist(DistKind::from_code(code), &mut s, a, b);
    (u64::from(s) << 32) | u64::from(r)
}

/// `_vl_dbase_uniform`: the LRM's `rtl_dist_uniform` base generator on a single-precision
/// mantissa trick; `seed` is updated.
fn dbase_uniform(seed: &mut u32, start: i32, end: i32) -> f64 {
    let d = 0.000_000_119_209_289_550_781_25_f64;
    if *seed == 0 {
        *seed = 259_341_593;
    }
    let (a, b) = if start >= end {
        (0.0, 2_147_483_647.0)
    } else {
        (f64::from(start), f64::from(end))
    };
    *seed = seed.wrapping_mul(69069).wrapping_add(1);
    let stemp = (*seed >> 9) | 0x3f80_0000;
    let mut c = f64::from(f32::from_bits(stemp));
    c += c * d;
    ((b - a) * (c - 1.0)) + a
}

fn dbase_normal(seed: &mut u32, mean: i32, deviation: i32) -> f64 {
    let (mut v1, mut s) = (0.0f64, 1.0f64);
    while s >= 1.0 || s == 0.0 {
        v1 = dbase_uniform(seed, -1, 1);
        let v2 = dbase_uniform(seed, -1, 1);
        s = v1 * v1 + v2 * v2;
    }
    s = v1 * (-2.0 * s.ln() / s).sqrt();
    s * f64::from(deviation) + f64::from(mean)
}

fn dbase_exponential(seed: &mut u32, mean: i32) -> f64 {
    let mut n = dbase_uniform(seed, 0, 1);
    if n != 0.0 {
        n = -n.ln() * f64::from(mean);
    }
    n
}

fn dbase_chi_square(seed: &mut u32, deg_of_free: i32) -> f64 {
    let mut x = if deg_of_free % 2 != 0 {
        let x = dbase_normal(seed, 0, 1);
        x * x
    } else {
        0.0
    };
    let mut k = 2;
    while k <= deg_of_free {
        x += 2.0 * dbase_exponential(seed, 1);
        k += 2;
    }
    x
}

fn round_to_int32(r: f64) -> u32 {
    if r >= 0.0 {
        (r + 0.5) as i32 as u32
    } else {
        (-((-r + 0.5) as i32)) as u32
    }
}

/// `VL_DIST_*`: returns the result and updates `seed`. `a` and `b` are the arguments after the
/// seed (unused ones are ignored): uniform `(start, end)`, normal `(mean, sd)`, exponential
/// `(mean)`, poisson `(mean)`, chi-square `(df)`, t `(df)`, erlang `(k, mean)`.
pub fn dist(kind: DistKind, seed: &mut u32, a: u32, b: u32) -> u32 {
    let (ia, ib) = (a as i32, b as i32);
    match kind {
        DistKind::ChiSquare => {
            if ia <= 0 {
                return 0;
            }
            round_to_int32(dbase_chi_square(seed, ia))
        }
        DistKind::Erlang => {
            if ia <= 0 {
                return 0;
            }
            let mut x = 1.0f64;
            for _ in 1..=ia {
                x *= dbase_uniform(seed, 0, 1);
            }
            round_to_int32(-f64::from(ib) * x.ln() / f64::from(ia))
        }
        DistKind::Exponential => {
            if ia <= 0 {
                return 0;
            }
            round_to_int32(dbase_exponential(seed, ia))
        }
        DistKind::Normal => round_to_int32(dbase_normal(seed, ia, ib)),
        DistKind::Poisson => {
            if ia <= 0 {
                return 0;
            }
            let mut i = 0i32;
            let p = (-f64::from(ia)).exp();
            let mut q = dbase_uniform(seed, 0, 1);
            while p < q {
                i += 1;
                q *= dbase_uniform(seed, 0, 1);
            }
            i as u32
        }
        DistKind::T => {
            if ia <= 0 {
                return 0;
            }
            let chi2 = dbase_chi_square(seed, ia);
            let root = (chi2 / f64::from(ia)).sqrt();
            round_to_int32(dbase_normal(seed, 0, 1) / root)
        }
        DistKind::Uniform => {
            let (mut start, mut end) = (ia, ib);
            if start >= end {
                return start as u32;
            }
            let i;
            if end != i32::MAX {
                end += 1;
                let r = dbase_uniform(seed, start, end);
                let mut v = if r >= 0.0 { r as i32 } else { (r - 1.0) as i32 };
                if v < start {
                    v = start;
                }
                if v >= end {
                    v = end - 1;
                }
                i = v;
            } else if start != i32::MIN {
                start -= 1;
                let r = dbase_uniform(seed, start, end) + 1.0;
                let mut v = if r >= 0.0 { r as i32 } else { (r - 1.0) as i32 };
                if v <= start {
                    v = start + 1;
                }
                if v > end {
                    v = end;
                }
                i = v;
            } else {
                let mut r = (dbase_uniform(seed, start, end) + 2_147_483_648.0) / 4_294_967_295.0;
                r = r * 4_294_967_296.0 - 2_147_483_648.0;
                i = if r >= 0.0 { r as i32 } else { (r - 1.0) as i32 };
            }
            i as u32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values produced by the reference `verilated_probdist.cpp` (`VL_DIST_*`) for seed 1234:
    /// (result, new seed).
    #[test]
    fn matches_verilated_probdist() {
        let run = |k, seed: u32, a, b| {
            let mut s = seed;
            let r = dist(k, &mut s, a, b);
            (r, s)
        };
        use DistKind::*;
        assert_eq!(run(Uniform, 1234, 0, 100), (2, 85231147));
        assert_eq!(
            run(Uniform, 1234, (-50i32) as u32, 50),
            (4294967248, 85231147)
        );
        assert_eq!(run(Normal, 1234, 0, 100), (4294967286, 2724896624));
        assert_eq!(run(Exponential, 1234, 100, 0), (392, 85231147));
        assert_eq!(run(Poisson, 1234, 10, 0), (6, 1711925773));
        assert_eq!(run(ChiSquare, 1234, 5, 0), (8, 923940542));
        assert_eq!(run(T, 1234, 5, 0), (0, 3497485884));
        assert_eq!(run(Erlang, 1234, 3, 100), (223, 418012337));
        assert_eq!(run(Uniform, 0, 0, 100), (57, 2450862598));
        assert_eq!(run(Uniform, 77, 5, 0x7fff_ffff), (2659333, 5318314));
        assert_eq!(
            run(Uniform, 77, 0x8000_0000, 0x7fff_ffff),
            (2152802304, 5318314)
        );
        assert_eq!(run(Uniform, 77, 0x8000_0000, 5), (2150142976, 5318314));
    }
}
