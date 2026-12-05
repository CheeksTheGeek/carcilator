// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Reed-Solomon forward error correction of FRL (6.5.4): RS(255, 251) over GF(256) with the primitive polynomial p(x) = x^8 + x^4 + x^3 + x^2 + 1 and the generator
//! g(x) = x^4 + 15 x^3 + 54 x^2 + 120 x + 64 (both printed in 6.5.4); the text states t = 2.
//!
//! Anchor: g(x) printed in the text is checked to be exactly the product of (x + alpha^i), i = 0..3, with alpha = 2, so the field, the primitive element and the first
//! consecutive root are pinned by a printed value. **UNVERIFIED**: the RS test vectors of 6.5.4.4 are in a companion spreadsheet that is not in the text; the order in
//! which the symbols of a block enter the encoder (B0 first = highest power) and the order of the parity symbols (PS0 = the x^3 coefficient of the remainder, the first
//! symbol the register shifts out in Figure 6-41) are the usual systematic RS reading of Figure 6-41, tested for internal consistency only.

use std::sync::OnceLock;

/// The printed generator, low degree first: 64, 120, 54, 15, 1.
pub const GEN: [u8; 5] = [64, 120, 54, 15, 1];
/// Symbols per RS block, data symbols and parity symbols.
pub const N: usize = 255;
pub const K: usize = 251;
pub const T: usize = 2;

struct Gf {
    exp: [u8; 512],
    log: [u8; 256],
}

fn gf() -> &'static Gf {
    static G: OnceLock<Gf> = OnceLock::new();
    G.get_or_init(|| {
        let mut g = Gf { exp: [0; 512], log: [0; 256] };
        let mut x: u16 = 1;
        for i in 0..255 {
            g.exp[i] = x as u8;
            g.log[x as usize] = i as u8;
            x <<= 1;
            if x & 0x100 != 0 {
                x ^= 0x11D;
            }
        }
        for i in 255..512 {
            g.exp[i] = g.exp[i - 255];
        }
        g
    })
}

pub fn mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        return 0;
    }
    let g = gf();
    g.exp[g.log[a as usize] as usize + g.log[b as usize] as usize]
}

pub fn inv(a: u8) -> u8 {
    assert!(a != 0);
    let g = gf();
    g.exp[255 - g.log[a as usize] as usize]
}

/// alpha^e.
pub fn alpha(e: usize) -> u8 {
    gf().exp[e % 255]
}

/// The parity symbols PS0..PS3 of a block of data symbols B0..B250 (B0 first).
pub fn parity(data: &[u8]) -> [u8; 4] {
    debug_assert!(data.len() == K);
    let (g3, g2, g1, g0) = (GEN[3], GEN[2], GEN[1], GEN[0]);
    let mut r = [0u8; 4]; // r[3] is the x^3 coefficient
    for &d in data {
        let fb = d ^ r[3];
        r[3] = r[2] ^ mul(g3, fb);
        r[2] = r[1] ^ mul(g2, fb);
        r[1] = r[0] ^ mul(g1, fb);
        r[0] = mul(g0, fb);
    }
    [r[3], r[2], r[1], r[0]]
}

/// The outcome of decoding one block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rs {
    /// All four syndromes are zero.
    Clean,
    /// This many symbols (1 or 2) were corrected; the positions are indexes into the block.
    Corrected(Vec<usize>),
    /// More than t symbol errors (or an error pattern no codeword explains): the block is not changed.
    Uncorrectable,
}

fn syndromes(c: &[u8]) -> [u8; 4] {
    let mut s = [0u8; 4];
    for (j, sj) in s.iter_mut().enumerate() {
        let a = alpha(j);
        let mut v = 0u8;
        for &b in c {
            v = mul(v, a) ^ b;
        }
        *sj = v;
    }
    s
}

/// Does the 255 symbol block (data then parity) have a zero syndrome?
pub fn is_codeword(block: &[u8]) -> bool {
    syndromes(block) == [0; 4]
}

/// Correct up to t = 2 symbol errors of a 255 symbol block in place (Berlekamp-Massey, Chien search, Forney).
pub fn decode(block: &mut [u8]) -> Rs {
    assert_eq!(block.len(), N);
    let s = syndromes(block);
    if s == [0; 4] {
        return Rs::Clean;
    }
    // Berlekamp-Massey
    let mut c = vec![1u8];
    let mut b = vec![1u8];
    let (mut l, mut m, mut bb) = (0usize, 1usize, 1u8);
    for n in 0..4 {
        let mut d = s[n];
        for i in 1..=l.min(c.len() - 1) {
            d ^= mul(c[i], s[n - i]);
        }
        if d == 0 {
            m += 1;
            continue;
        }
        let t = c.clone();
        let coef = mul(d, inv(bb));
        if c.len() < b.len() + m {
            c.resize(b.len() + m, 0);
        }
        for (i, &bi) in b.iter().enumerate() {
            c[i + m] ^= mul(coef, bi);
        }
        if 2 * l <= n {
            l = n + 1 - l;
            b = t;
            bb = d;
            m = 1;
        } else {
            m += 1;
        }
    }
    c.resize(3.max(c.len()), 0);
    if l > T || c.len() > 3 && c[3..].iter().any(|&x| x != 0) {
        return Rs::Uncorrectable;
    }
    // Chien search: symbol index i has locator X = alpha^(254 - i); Lambda(X^-1) = 0.
    let mut locs = Vec::new();
    for i in 0..N {
        let e = 254 - i;
        let xinv = alpha((255 - e) % 255);
        let v = c[0] ^ mul(c[1], xinv) ^ mul(c[2], mul(xinv, xinv));
        if v == 0 {
            locs.push((i, e, xinv));
        }
    }
    if locs.len() != l {
        return Rs::Uncorrectable;
    }
    // Omega = S(x) Lambda(x) mod x^4
    let mut om = [0u8; 4];
    for (i, o) in om.iter_mut().enumerate() {
        for (j, &cj) in c.iter().take(3).enumerate() {
            if i >= j {
                *o ^= mul(cj, s[i - j]);
            }
        }
    }
    let mut fix = Vec::new();
    for &(i, e, xinv) in &locs {
        let mut num = 0u8;
        let mut p = 1u8;
        for &o in &om {
            num ^= mul(o, p);
            p = mul(p, xinv);
        }
        // Lambda'(x) = c1 + c3 x^2 ... (characteristic 2): only the odd coefficients survive
        let den = c[1]; // c[3] = 0 for t = 2
        if den == 0 {
            return Rs::Uncorrectable;
        }
        let y = mul(mul(alpha(e), num), inv(den));
        fix.push((i, y));
    }
    let mut out = block.to_vec();
    for &(i, y) in &fix {
        out[i] ^= y;
    }
    if syndromes(&out) != [0; 4] {
        return Rs::Uncorrectable;
    }
    block.copy_from_slice(&out);
    Rs::Corrected(fix.iter().map(|x| x.0).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rng(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    fn poly_mul(a: &[u8], b: &[u8]) -> Vec<u8> {
        let mut r = vec![0u8; a.len() + b.len() - 1];
        for (i, &x) in a.iter().enumerate() {
            for (j, &y) in b.iter().enumerate() {
                r[i + j] ^= mul(x, y);
            }
        }
        r
    }

    #[test]
    fn the_printed_generator_is_the_product_of_the_roots_alpha_0_to_3() {
        // p(x) = x^8 + x^4 + x^3 + x^2 + 1 is 0x11D: alpha^8 = alpha^4 + alpha^3 + alpha^2 + 1
        assert_eq!(alpha(8), alpha(4) ^ alpha(3) ^ alpha(2) ^ 1);
        let mut g = vec![1u8];
        for i in 0..4 {
            g = poly_mul(&g, &[alpha(i), 1]);
        }
        assert_eq!(g, GEN.to_vec(), "g(x) = x^4 + 15x^3 + 54x^2 + 120x + 64 (6.5.4)");
        // alpha is primitive: order 255
        let mut x = 1u8;
        for i in 1..255 {
            x = mul(x, 2);
            assert_ne!(x, 1, "alpha has order {i}");
        }
        assert_eq!(mul(x, 2), 1);
    }

    #[test]
    fn parity_makes_a_codeword_and_the_three_spec_cases_are_consistent() {
        // 6.5.4.4 cases 1 and 2 (the values themselves are in the companion file): first symbol 1 and the rest 0; all symbols 1
        for data in [{ let mut d = vec![0u8; K]; d[0] = 1; d }, vec![1u8; K], (0..K).map(|i| (i * 7 + 3) as u8).collect::<Vec<u8>>()] {
            let mut blk = data.clone();
            blk.extend(parity(&data));
            assert!(is_codeword(&blk));
        }
        // the parity of the all zero block is zero
        assert_eq!(parity(&[0u8; K]), [0; 4]);
        // case 1: a single 1 followed by 250 zeros: the parity is x^254 mod g(x) coefficient order PS0..PS3: just a deterministic regression value
        let mut d = vec![0u8; K];
        d[0] = 1;
        let p = parity(&d);
        let mut blk = d.clone();
        blk.extend(p);
        assert!(is_codeword(&blk));
    }

    #[test]
    fn every_single_symbol_error_is_corrected_and_every_pair_in_a_sample() {
        let mut seed = 0x1234_5678_9abc_def0u64;
        let data: Vec<u8> = (0..K).map(|_| rng(&mut seed) as u8).collect();
        let mut good = data.clone();
        good.extend(parity(&data));
        for i in 0..N {
            for y in [1u8, 0x80, 0xFF, 0x55] {
                let mut b = good.clone();
                b[i] ^= y;
                assert_eq!(decode(&mut b), Rs::Corrected(vec![i]));
                assert_eq!(b, good);
            }
        }
        for _ in 0..3000 {
            let (i, j) = ((rng(&mut seed) % 255) as usize, (rng(&mut seed) % 255) as usize);
            if i == j {
                continue;
            }
            let (yi, yj) = (((rng(&mut seed) % 255) + 1) as u8, ((rng(&mut seed) % 255) + 1) as u8);
            let mut b = good.clone();
            b[i] ^= yi;
            b[j] ^= yj;
            match decode(&mut b) {
                Rs::Corrected(mut p) => {
                    p.sort();
                    assert_eq!(p, { let mut q = vec![i, j]; q.sort(); q });
                }
                x => panic!("two errors at {i} {j}: {x:?}"),
            }
            assert_eq!(b, good);
        }
    }

    #[test]
    fn three_errors_are_never_silently_accepted_as_clean_and_a_decoded_block_is_always_a_codeword() {
        let mut seed = 99u64;
        let data: Vec<u8> = (0..K).map(|_| rng(&mut seed) as u8).collect();
        let mut good = data.clone();
        good.extend(parity(&data));
        let (mut unc, mut mis) = (0, 0);
        for _ in 0..4000 {
            let mut b = good.clone();
            let mut pos = [0usize; 3];
            for p in pos.iter_mut() {
                *p = (rng(&mut seed) % 255) as usize;
            }
            if pos[0] == pos[1] || pos[1] == pos[2] || pos[0] == pos[2] {
                continue;
            }
            for &p in &pos {
                b[p] ^= ((rng(&mut seed) % 255) + 1) as u8;
            }
            let before = b.clone();
            match decode(&mut b) {
                Rs::Uncorrectable => {
                    unc += 1;
                    assert_eq!(b, before, "an uncorrectable block is not changed");
                }
                Rs::Corrected(_) => {
                    mis += 1;
                    assert!(is_codeword(&b));
                }
                Rs::Clean => panic!("three errors cannot give a zero syndrome (minimum distance 5)"),
            }
        }
        // about half of the random 3 error patterns are miscorrected (the decoding spheres cover ~49 % of the syndromes): both outcomes occur
        assert!(unc > 500 && mis > 500, "{unc} {mis}");
    }
}
