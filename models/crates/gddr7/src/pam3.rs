// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PAM3 / NRZ burst coding (JESD239F §2.9, §2.10, §7.1): the 3b2S / 2b1S / 11b7S symbol codes, the burst data mapping of Figure 7,
//! the CRC-9 even / odd blocks of Figures 121-125 and the static data scrambler of Figure 9.
//!
//! Burst conventions (docs/ref/gddr7/pam3.toml): the data of a burst is 8 lanes x 32 bits (`[u32; 8]`, bit b of lane l = beat b of DQ l);
//! the wire image of a PAM3 burst is 11 pins (DQ0..DQ9 = 0..9, DQE = 10) x 16 UI of [`Level`], that of an NRZ burst 8 DQ x 32 beats
//! plus DQE x 32 beats. A 14-bit word of a 7S code carries symbol s in bits [2s+1:2s]; symbol 0 is transmitted first.

use crate::level::Level;
use std::sync::OnceLock;

/// Pins of a burst: DQ0..DQ9 are 0..=9, DQE is 10.
pub const PIN_DQE: usize = 10;
pub const PAM3_UI: usize = 16;
pub const NRZ_BEATS: usize = 32;

// ---------------------------------------------------------------------------------------------------------------- 3b2S (Table 5)

/// (S1, S0) per 3-bit input b2 b1 b0, Table 5 (p.14).
const T3B2S: [(i8, i8); 8] = [(0, -1), (-1, 1), (1, -1), (0, 1), (-1, -1), (-1, 0), (1, 0), (1, 1)];

/// 3b2S: the two symbols [S0, S1] (S0 transmitted first).
pub fn enc3b2s(b: u8) -> [Level; 2] {
    let (s1, s0) = T3B2S[(b & 7) as usize];
    [Level::from_trit(s0), Level::from_trit(s1)]
}

/// 3b2S decode; None for the unused combination (S1 = 0, S0 = 0) and for unknown symbols.
pub fn dec3b2s(s: [Level; 2]) -> Option<u8> {
    let (s0, s1) = (s[0].trit()?, s[1].trit()?);
    T3B2S.iter().position(|&(a, b)| a == s1 && b == s0).map(|p| p as u8)
}

/// The 4-bit internal binary word of a 3b2S output (S1 code in [3:2], S0 code in [1:0]; Table 5), used by the CRC encoding.
pub fn word3b2s(b: u8) -> u8 {
    let s = enc3b2s(b);
    s[1].code2().unwrap() << 2 | s[0].code2().unwrap()
}

// ---------------------------------------------------------------------------------------------------------------- 2b1S (Table 6)

/// Severity / poison metadata of a burst (SEV prevails over PSN).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Md {
    pub sev: bool,
    pub psn: bool,
}

/// 2b1S symbol: SEV -> -1, PSN -> 0, none -> +1.
pub fn enc2b1s(md: Md) -> Level {
    if md.sev {
        Level::M1
    } else if md.psn {
        Level::Z0
    } else {
        Level::P1
    }
}

/// 2b1S decode (a symbol of an unknown level yields None). SEV = 1 leaves PSN false (don't care).
pub fn dec2b1s(l: Level) -> Option<Md> {
    match l {
        Level::M1 => Some(Md { sev: true, psn: false }),
        Level::Z0 => Some(Md { sev: false, psn: true }),
        Level::P1 => Some(Md::default()),
        Level::X => None,
    }
}

/// NRZ SEV / PSN beats of DQE beats 0 and 1 (Table 7, p.15): (S0, S1) = (SEV beat, PSN beat), H = true.
/// With SEV set the PSN beat is a valid but don't-care level: driven as the inverse of PSN here (defined here).
pub fn enc_nrz_md(md: Md) -> (bool, bool) {
    if md.sev { (false, !md.psn) } else if md.psn { (true, false) } else { (true, true) }
}

pub fn dec_nrz_md(s0: bool, s1: bool) -> Md {
    if !s0 { Md { sev: true, psn: false } } else if !s1 { Md { sev: false, psn: true } } else { Md::default() }
}

// ---------------------------------------------------------------------------------------------------------------- 11b7S (Tables 8-11, Figure 8)

/// The recommended 11b7S encoder of Figure 8 (p.24), written here from the 5b3S / 7b4S construction of §2.9.3: 11 bits -> the printed
/// 14-bit word (symbol s in bits [2s+1:2s]). Verified against all 2048 rows of Table 8 by the KAT.
pub fn enc11b7s_word(din: u16) -> u16 {
    let bi = |i: u32| (din >> i) & 1 != 0;
    let chk = (bi(0) && bi(1) && bi(3)) || (bi(0) && bi(1) && bi(2));
    // the 12-bit intermediate
    let b: u16 = if chk {
        // {b_i[10:7], 3'b001, b_i[6], b_i[5], b_i[4], ~b_i[3], b_i[2] & b_i[3]}
        (din >> 7 & 0xf) << 8
            | 0b001 << 5
            | (bi(6) as u16) << 4
            | (bi(5) as u16) << 3
            | (bi(4) as u16) << 2
            | (!bi(3) as u16) << 1
            | (bi(2) && bi(3)) as u16
    } else {
        // {b_i[10:5], 1'b0, b_i[4:0]}
        (din >> 5 & 0x3f) << 6 | (din & 0x1f)
    };
    let b = |i: u32| (b >> i) & 1 != 0;
    let n = |x: bool| !x;
    let t0_5: u16 = (((b(2) && b(4)) || (b(2) && b(3))) as u16) << 5
        | (((n(b(0)) && b(4)) || (n(b(1)) && b(4)) || b(2)) as u16) << 4
        | (((n(b(2)) && b(3)) || (b(3) && b(4))) as u16) << 3
        | (((n(b(0)) && n(b(2))) || (n(b(1)) && n(b(2))) || (b(2) && b(4))) as u16) << 2
        | (((b(0) && b(1) && b(4)) || (n(b(0)) && n(b(1)))) as u16) << 1
        | (n(b(0)) || b(1)) as u16;
    let t6: u16 = ((n(b(5)) && b(9) && b(11)) || (n(b(8)) && b(9) && b(11)) || (n(b(5)) && b(9) && b(10)) || (n(b(8)) && b(9) && b(10))) as u16;
    let t7: u16 = ((n(b(5)) && b(11)) || (n(b(8)) && b(11)) || (n(b(5)) && b(9)) || (n(b(8)) && b(9))) as u16;
    let t8: u16 = ((n(b(5)) && n(b(9)) && b(10)) || (n(b(8)) && n(b(9)) && b(10)) || (n(b(5)) && b(10) && b(11)) || (n(b(8)) && b(10) && b(11))) as u16;
    let t9: u16 = ((n(b(5)) && n(b(9))) || (n(b(8)) && n(b(9))) || (n(b(5)) && b(11)) || (n(b(8)) && b(11))) as u16;
    let t10: u16 = ((b(5) && b(8) && b(9) && b(11)) || (b(5) && b(8) && b(9) && b(10)) || (b(6) && b(8)) || (b(6) && b(7))) as u16;
    let t11: u16 = ((n(b(5)) && b(8)) || (b(8) && b(11)) || (b(8) && b(9)) || b(6)) as u16;
    let t12: u16 = ((b(5) && b(8) && n(b(9)) && b(10)) || (b(5) && b(8) && b(10) && b(11)) || (n(b(6)) && b(7)) || (b(7) && b(8))) as u16;
    let t13: u16 = ((n(b(5)) && n(b(6))) || (b(8) && n(b(9))) || (b(8) && b(11)) || (b(6) && b(8))) as u16;
    // the printed concatenation lists the terms MSB first: {t6, t7, t8, t9, t10, t11, t12, t13} = bits [7:0] of t6_13
    let t6_13 = t6 << 7 | t7 << 6 | t8 << 5 | t9 << 4 | t10 << 3 | t11 << 2 | t12 << 1 | t13;
    t6_13 << 6 | t0_5
}

/// The seven symbols of an 11-bit input, symbol 0 first.
pub fn enc11b7s(din: u16) -> [Level; 7] {
    let w = enc11b7s_word(din & 0x7ff);
    let mut s = [Level::X; 7];
    for (i, sym) in s.iter_mut().enumerate() {
        *sym = Level::from_code2(((w >> (2 * i)) & 3) as u8);
    }
    s
}

fn rev11() -> &'static [i16; 2187] {
    static R: OnceLock<[i16; 2187]> = OnceLock::new();
    R.get_or_init(|| {
        let mut t = [-1i16; 2187];
        for x in 0..2048u16 {
            let s = enc11b7s(x);
            t[tern7(&s).unwrap()] = x as i16;
        }
        t
    })
}

fn tern7(s: &[Level; 7]) -> Option<usize> {
    let mut v = 0usize;
    for l in s.iter().rev() {
        v = v * 3 + (l.trit()? + 1) as usize;
    }
    Some(v)
}

/// 11b7S decode; None for an unknown symbol or a seven-symbol word that no 11-bit input produces.
pub fn dec11b7s(s: &[Level; 7]) -> Option<u16> {
    let i = tern7(s)?;
    let v = rev11()[i];
    if v < 0 { None } else { Some(v as u16) }
}

// ---------------------------------------------------------------------------------------------------------------- burst layout (Figure 7)

/// Encoder ids: 1..=23 are the 11b7S encoders E_1..E_23, `R` the 3-bit data remainder (3b2S), `MD` the SEV/PSN 2b1S, `CRC` the 12 CRC symbols.
pub const R: u8 = 24;
pub const MD: u8 = 25;
pub const CRC: u8 = 26;

/// Data bit placement per lane: (encoder, first encoder bit, number of bits), lane bits b0.. in order (Figure 7, p.23).
pub const LANE_PARTS: [&[(u8, u8, u8)]; 8] = [
    &[(1, 0, 11), (2, 0, 11), (3, 0, 10)],
    &[(4, 0, 11), (5, 0, 11), (6, 0, 9), (3, 10, 1)],
    &[(7, 0, 11), (8, 0, 11), (9, 0, 8), (6, 9, 2)],
    &[(10, 0, 11), (11, 0, 11), (12, 0, 7), (9, 8, 3)],
    &[(13, 0, 11), (14, 0, 11), (R, 0, 3), (12, 7, 4), (15, 8, 3)],
    &[(16, 0, 11), (17, 0, 11), (15, 0, 8), (18, 9, 2)],
    &[(19, 0, 11), (20, 0, 11), (18, 0, 9), (21, 10, 1)],
    &[(22, 0, 11), (23, 0, 11), (21, 0, 10)],
];

/// Symbol placement per pin: (first UI, last UI, encoder, first symbol index).
pub const PIN_PARTS: [&[(u8, u8, u8, u8)]; 11] = [
    &[(0, 6, 1, 0), (7, 7, 3, 0), (8, 14, 2, 0), (15, 15, 3, 1)],
    &[(0, 6, 4, 0), (7, 7, 6, 0), (8, 14, 5, 0), (15, 15, 6, 1)],
    &[(0, 6, 7, 0), (7, 7, 9, 0), (8, 14, 8, 0), (15, 15, 9, 1)],
    &[(0, 6, 10, 0), (7, 7, 12, 0), (8, 14, 11, 0), (15, 15, 12, 1)],
    &[(0, 6, 13, 0), (7, 7, R, 0), (8, 14, 14, 0), (15, 15, R, 1)],
    &[(0, 6, 16, 0), (7, 7, 15, 0), (8, 14, 17, 0), (15, 15, 15, 1)],
    &[(0, 6, 19, 0), (7, 7, 18, 0), (8, 14, 20, 0), (15, 15, 18, 1)],
    &[(0, 6, 22, 0), (7, 7, 21, 0), (8, 14, 23, 0), (15, 15, 21, 1)],
    &[(0, 4, 3, 2), (5, 9, 6, 2), (10, 14, 9, 2), (15, 15, 12, 2)],
    &[(0, 4, 21, 2), (5, 9, 18, 2), (10, 14, 15, 2), (15, 15, 12, 3)],
    &[(0, 0, MD, 0), (1, 3, 12, 4), (4, 15, CRC, 0)],
];

struct Layout {
    /// per encoder id (index 1..=24): data bit k -> (lane, beat)
    bits: Vec<Vec<(u8, u8)>>,
    /// per encoder id (index 1..=26): symbol s -> (pin, ui)
    syms: Vec<Vec<(u8, u8)>>,
}

fn layout() -> &'static Layout {
    static L: OnceLock<Layout> = OnceLock::new();
    L.get_or_init(|| {
        let mut bits = vec![vec![(255u8, 255u8); 11]; 27];
        for (lane, parts) in LANE_PARTS.iter().enumerate() {
            let mut b = 0u8;
            for &(e, first, n) in parts.iter() {
                for k in 0..n {
                    bits[e as usize][(first + k) as usize] = (lane as u8, b);
                    b += 1;
                }
            }
            assert_eq!(b, 32);
        }
        let mut syms = vec![vec![(255u8, 255u8); 12]; 27];
        for (pin, parts) in PIN_PARTS.iter().enumerate() {
            for &(u0, u1, e, s0) in parts.iter() {
                for u in u0..=u1 {
                    syms[e as usize][(s0 + (u - u0)) as usize] = (pin as u8, u);
                }
            }
        }
        Layout { bits, syms }
    })
}

/// Data bits (lane, beat) of encoder `e` in encoder bit order (length 11, or 3 for [`R`]).
pub fn enc_bits(e: u8) -> Vec<(u8, u8)> {
    let n = if e == R { 3 } else { 11 };
    layout().bits[e as usize][..n].to_vec()
}

/// Symbol slots (pin, ui) of encoder `e` in symbol order (7 for 11b7S, 2 for R, 1 for MD, 12 for CRC, 4 symbols placed by E12 ...).
pub fn enc_syms(e: u8) -> Vec<(u8, u8)> {
    let n = match e {
        R => 2,
        MD => 1,
        CRC => 12,
        _ => 7,
    };
    layout().syms[e as usize][..n].to_vec()
}

fn gather(data: &[u32; 8], e: u8) -> u16 {
    let mut x = 0u16;
    for (k, &(lane, beat)) in layout().bits[e as usize].iter().enumerate() {
        if k >= if e == R { 3 } else { 11 } {
            break;
        }
        x |= (((data[lane as usize] >> beat) & 1) as u16) << k;
    }
    x
}

fn scatter(data: &mut [u32; 8], e: u8, x: u16) {
    let n = if e == R { 3 } else { 11 };
    for k in 0..n {
        let (lane, beat) = layout().bits[e as usize][k];
        let m = 1u32 << beat;
        if (x >> k) & 1 != 0 {
            data[lane as usize] |= m;
        } else {
            data[lane as usize] &= !m;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------- CRC-9 (§7.1)

/// CRC-9, polynomial x^9 + x^7 + x^4 + x^2 + x + 1 (printed 0x14b), zero start value, no final XOR; the 164 input bits are fed from
/// index 163 down to index 0 (this ordering reproduces the nine parallel XOR equations of Figure 124 exactly; verified when the
/// reference data was generated, tools/gddr7/gen_pam3.py).
pub fn crc9(bits: &[bool; 164]) -> u16 {
    let mut r = 0u16;
    for i in (0..164).rev() {
        let fb = ((r >> 8) & 1 != 0) ^ bits[i];
        r = (r << 1) & 0x1ff;
        if fb {
            r ^= 0x97;
        }
    }
    r
}

/// The even and odd CRC input streams of a PAM3 burst (Figure 122) and of an NRZ burst (Figure 123, DQ8 / DQ9 / remainder bits are ones).
fn streams_pam3(w: &[[Level; PAM3_UI]; 11]) -> Option<([bool; 164], [bool; 164])> {
    let mut e = [false; 164];
    let mut o = [false; 164];
    for p in 0..10 {
        for j in 0..16 {
            let c = w[p][j].code2()?;
            e[16 * p + j] = c & 1 != 0;
            o[16 * p + j] = c & 2 != 0;
        }
    }
    let c = w[PIN_DQE][0].code2()?;
    e[160] = c & 1 != 0;
    o[160] = c & 2 != 0;
    for k in 0..3 {
        let c = w[PIN_DQE][1 + k].code2()?;
        e[161 + k] = c & 1 != 0;
        o[161 + k] = c & 2 != 0;
    }
    Some((e, o))
}

fn streams_nrz(dq: &[[Level; NRZ_BEATS]; 8], dqe: &[Level; NRZ_BEATS]) -> Option<([bool; 164], [bool; 164])> {
    let mut e = [true; 164];
    let mut o = [true; 164];
    for l in 0..8 {
        for j in 0..16 {
            e[16 * l + j] = dq[l][2 * j].bit()?;
            o[16 * l + j] = dq[l][2 * j + 1].bit()?;
        }
    }
    e[160] = dqe[0].bit()?;
    o[160] = dqe[1].bit()?;
    Some((e, o))
}

/// The 12-symbol CRC field from the two 9-bit CRCs: even symbols then odd symbols (§7.1, Figure 122).
pub fn crc_symbols(even: u16, odd: u16) -> [Level; 12] {
    let mut s = [Level::P1; 12];
    for (half, c) in [even, odd].into_iter().enumerate() {
        for g in 0..3 {
            let two = enc3b2s(((c >> (3 * g)) & 7) as u8);
            s[6 * half + 2 * g] = two[0];
            s[6 * half + 2 * g + 1] = two[1];
        }
    }
    s
}

/// The CRC field of a burst as the 12 NRZ bits of each half (Enc_crc_even / Enc_crc_odd, bit i of the word = beat 8 + i / 20 + i of DQE).
pub fn crc_nrz_words(even: u16, odd: u16) -> (u16, u16) {
    let f = |c: u16| (0..3).fold(0u16, |a, g| a | (word3b2s(((c >> (3 * g)) & 7) as u8) as u16) << (4 * g));
    (f(even), f(odd))
}

// ---------------------------------------------------------------------------------------------------------------- scrambler (§2.10)

/// XOR the static scramble code into the 8 x 32 data bits (the same operation scrambles and descrambles).
pub fn scramble(data: &mut [u32; 8], code32: u32) {
    for d in data.iter_mut() {
        *d ^= code32;
    }
}

// ---------------------------------------------------------------------------------------------------------------- bursts

/// A PAM3 burst on the wire: 11 pins x 16 UI.
pub type Pam3Wire = [[Level; PAM3_UI]; 11];

/// Encode a burst for the PAM3 wire. `crc_en` off sends +1 in every CRC symbol (Figure 125: the CRC field is all ones when disabled).
pub fn encode_pam3(data: &[u32; 8], md: Md, crc_en: bool) -> Pam3Wire {
    let mut w = [[Level::X; PAM3_UI]; 11];
    for e in 1..=23u8 {
        let sy = enc11b7s(gather(data, e));
        for (s, &(p, u)) in layout().syms[e as usize][..7].iter().enumerate() {
            w[p as usize][u as usize] = sy[s];
        }
    }
    let r = enc3b2s(gather(data, R) as u8);
    for (s, &(p, u)) in layout().syms[R as usize][..2].iter().enumerate() {
        w[p as usize][u as usize] = r[s];
    }
    w[PIN_DQE][0] = enc2b1s(md);
    let (ce, co) = if crc_en {
        let (e, o) = streams_pam3(&w).unwrap();
        (crc9(&e), crc9(&o))
    } else {
        (0, 0)
    };
    let cs = if crc_en { crc_symbols(ce, co) } else { [Level::P1; 12] };
    for (i, &l) in cs.iter().enumerate() {
        w[PIN_DQE][4 + i] = l;
    }
    w
}

/// Result of decoding a PAM3 burst.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rx {
    pub data: [u32; 8],
    /// Every 11b7S word and the remainder decoded (false: at least one symbol unknown or not a codeword; `data` bits of those encoders are 0).
    pub data_ok: bool,
    /// The metadata symbol (None: unknown level).
    pub md: Option<Md>,
    /// The CRC the receiver computed over the received symbols (None when a symbol of the covered set is unknown).
    pub crc_calc: Option<(u16, u16)>,
    /// The CRC carried in the burst (None when it does not decode).
    pub crc_rx: Option<(u16, u16)>,
}

impl Rx {
    /// CRC check outcome: Ok when both CRCs were computed, carried and equal.
    pub fn crc_ok(&self) -> bool {
        matches!((self.crc_calc, self.crc_rx), (Some(a), Some(b)) if a == b)
    }
}

pub fn decode_pam3(w: &Pam3Wire) -> Rx {
    let mut data = [0u32; 8];
    let mut ok = true;
    for e in 1..=23u8 {
        let mut s = [Level::X; 7];
        for (i, &(p, u)) in layout().syms[e as usize][..7].iter().enumerate() {
            s[i] = w[p as usize][u as usize];
        }
        match dec11b7s(&s) {
            Some(x) => scatter(&mut data, e, x),
            None => ok = false,
        }
    }
    let mut r = [Level::X; 2];
    for (i, &(p, u)) in layout().syms[R as usize][..2].iter().enumerate() {
        r[i] = w[p as usize][u as usize];
    }
    match dec3b2s(r) {
        Some(x) => scatter(&mut data, R, x as u16),
        None => ok = false,
    }
    let md = dec2b1s(w[PIN_DQE][0]);
    let crc_calc = streams_pam3(w).map(|(e, o)| (crc9(&e), crc9(&o)));
    let mut crc_rx = None;
    let mut parts = [0u16; 2];
    let mut good = true;
    'h: for half in 0..2 {
        for g in 0..3 {
            let two = [w[PIN_DQE][4 + 6 * half + 2 * g], w[PIN_DQE][4 + 6 * half + 2 * g + 1]];
            match dec3b2s(two) {
                Some(x) => parts[half] |= (x as u16) << (3 * g),
                None => {
                    good = false;
                    break 'h;
                }
            }
        }
    }
    if good {
        crc_rx = Some((parts[0], parts[1]));
    }
    Rx { data, data_ok: ok, md, crc_calc, crc_rx }
}

/// An NRZ burst on the wire: 8 DQ x 32 beats and DQE x 32 beats.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NrzWire {
    pub dq: [[Level; NRZ_BEATS]; 8],
    pub dqe: [Level; NRZ_BEATS],
}

/// Encode a burst for the NRZ wire (DQE: beats 0-1 SEV/PSN, 2-7 unused (+1), 8-19 CRC even, 20-31 CRC odd; Figure 123).
pub fn encode_nrz(data: &[u32; 8], md: Md, crc_en: bool) -> NrzWire {
    let mut dq = [[Level::X; NRZ_BEATS]; 8];
    for l in 0..8 {
        for b in 0..NRZ_BEATS {
            dq[l][b] = Level::from_bit((data[l] >> b) & 1 != 0);
        }
    }
    let mut dqe = [Level::P1; NRZ_BEATS];
    let (s0, s1) = enc_nrz_md(md);
    dqe[0] = Level::from_bit(s0);
    dqe[1] = Level::from_bit(s1);
    if crc_en {
        let (e, o) = streams_nrz(&dq, &dqe).unwrap();
        let (we, wo) = crc_nrz_words(crc9(&e), crc9(&o));
        for i in 0..12 {
            dqe[8 + i] = Level::from_bit((we >> i) & 1 != 0);
            dqe[20 + i] = Level::from_bit((wo >> i) & 1 != 0);
        }
    }
    NrzWire { dq, dqe }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RxNrz {
    pub data: [u32; 8],
    pub data_ok: bool,
    pub md: Option<Md>,
    pub crc_calc: Option<(u16, u16)>,
    pub crc_rx: Option<(u16, u16)>,
}

impl RxNrz {
    pub fn crc_ok(&self) -> bool {
        matches!((self.crc_calc, self.crc_rx), (Some(a), Some(b)) if a == b)
    }
}

pub fn decode_nrz(w: &NrzWire) -> RxNrz {
    let mut data = [0u32; 8];
    let mut ok = true;
    for l in 0..8 {
        for b in 0..NRZ_BEATS {
            match w.dq[l][b].bit() {
                Some(true) => data[l] |= 1 << b,
                Some(false) => {}
                None => ok = false,
            }
        }
    }
    let md = match (w.dqe[0].bit(), w.dqe[1].bit()) {
        (Some(a), Some(b)) => Some(dec_nrz_md(a, b)),
        _ => None,
    };
    let crc_calc = streams_nrz(&w.dq, &w.dqe).map(|(e, o)| (crc9(&e), crc9(&o)));
    let mut crc_rx = None;
    let mut parts = [0u16; 2];
    let mut good = true;
    'h: for half in 0..2 {
        for g in 0..3 {
            let mut nib = 0u8;
            for i in 0..4 {
                match w.dqe[8 + 12 * half + 4 * g + i].bit() {
                    Some(b) => nib |= (b as u8) << i,
                    None => {
                        good = false;
                        break 'h;
                    }
                }
            }
            let two = [Level::from_code2(nib & 3), Level::from_code2(nib >> 2)];
            match dec3b2s(two) {
                Some(x) => parts[half] |= (x as u16) << (3 * g),
                None => {
                    good = false;
                    break 'h;
                }
            }
        }
    }
    if good {
        crc_rx = Some((parts[0], parts[1]));
    }
    RxNrz { data, data_ok: ok, md, crc_calc, crc_rx }
}

// ---------------------------------------------------------------------------------------------------------------- Data Path Protection (§7.8)

/// 2b1S encoder of a DPP transfer (Table 130): the severity prevails over the parity bit; parity 1 -> 0, parity 0 -> +1.
pub fn enc2b1s_dpp(sev: bool, parity: bool) -> Level {
    if sev {
        Level::M1
    } else if parity {
        Level::Z0
    } else {
        Level::P1
    }
}

/// Decode the DPP 2b1S symbol: (severity, parity bit); None for an unknown level. With the severity set the parity is not valid.
pub fn dec2b1s_dpp(l: Level) -> Option<(bool, bool)> {
    match l {
        Level::M1 => Some((true, false)),
        Level::Z0 => Some((false, true)),
        Level::P1 => Some((false, false)),
        Level::X => None,
    }
}

/// The three data bits of the remainder encoder (the poison transfer replaces them by 000B in the parity, Table 131 note 2).
fn zero_remainder(d: &mut [u32; 8]) {
    scatter(d, R, 0);
}

/// The DPP parity bit of a burst: the XOR of the 256 data bits and the poison bit; on a PAM3 poison transfer the 3 remainder bits are 000B (Table 131 note 2).
pub fn dpp_parity(data: &[u32; 8], psn: bool, pam3: bool) -> bool {
    let mut d = *data;
    if psn && pam3 {
        zero_remainder(&mut d);
    }
    (d.iter().map(|x| x.count_ones()).sum::<u32>() + psn as u32) & 1 != 0
}

/// Encode a DPP burst for the PAM3 wire (§7.8.1): the metadata symbol carries severity / the parity bit (Table 130), poison is the unused 3b2S pair of the remainder
/// encoder (Table 131). `parity` None = the correct parity.
pub fn encode_pam3_dpp(data: &[u32; 8], sev: bool, psn: bool, parity: Option<bool>, crc_en: bool) -> Pam3Wire {
    let mut d = *data;
    if psn {
        zero_remainder(&mut d);
    }
    let mut w = encode_pam3(&d, Md::default(), false);
    if psn {
        for (s, &(p, u)) in layout().syms[R as usize][..2].iter().enumerate() {
            let _ = s;
            w[p as usize][u as usize] = Level::Z0;
        }
    }
    let par = parity.unwrap_or_else(|| dpp_parity(data, psn, true));
    w[PIN_DQE][0] = enc2b1s_dpp(sev, par);
    let cs = if crc_en {
        let (e, o) = streams_pam3(&w).unwrap();
        crc_symbols(crc9(&e), crc9(&o))
    } else {
        [Level::P1; 12]
    };
    for (i, &l) in cs.iter().enumerate() {
        w[PIN_DQE][4 + i] = l;
    }
    w
}

/// A decoded DPP PAM3 burst.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RxDpp {
    pub rx: Rx,
    /// Poison (the remainder pair is the invalid state), the severity, the received parity bit (None: unknown metadata symbol).
    pub psn: bool,
    pub sev: Option<bool>,
    pub parity: Option<bool>,
}

pub fn decode_pam3_dpp(w: &Pam3Wire) -> RxDpp {
    let mut x = *w;
    let rs = layout().syms[R as usize][..2].to_vec();
    let psn = rs.iter().all(|&(p, u)| w[p as usize][u as usize] == Level::Z0);
    if psn {
        let two = enc3b2s(0);
        for (s, &(p, u)) in rs.iter().enumerate() {
            x[p as usize][u as usize] = two[s];
        }
    }
    let mut rx = decode_pam3(&x);
    if psn {
        // the CRC covers the symbols as transmitted
        rx.crc_calc = streams_pam3(w).map(|(e, o)| (crc9(&e), crc9(&o)));
    }
    let md = dec2b1s_dpp(w[PIN_DQE][0]);
    RxDpp { rx, psn, sev: md.map(|m| m.0), parity: md.map(|m| m.1) }
}

/// Encode a DPP burst for the NRZ wire (§7.8.2): DQE beat 0 = SEV (L = error), beat 1 = DPP parity (L = 1), beat 2 = PSN (L = poison); beats 3 - 7 stay +1.
pub fn encode_nrz_dpp(data: &[u32; 8], sev: bool, psn: bool, parity: Option<bool>, crc_en: bool) -> NrzWire {
    let mut w = encode_nrz(data, Md::default(), false);
    let par = parity.unwrap_or_else(|| dpp_parity(data, psn, false));
    w.dqe[0] = Level::from_bit(!sev);
    w.dqe[1] = Level::from_bit(!par);
    w.dqe[2] = Level::from_bit(!psn);
    if crc_en {
        let (e, o) = streams_nrz_dpp(&w.dq, &w.dqe).unwrap();
        let (we, wo) = crc_nrz_words(crc9(&e), crc9(&o));
        for i in 0..12 {
            w.dqe[8 + i] = Level::from_bit((we >> i) & 1 != 0);
            w.dqe[20 + i] = Level::from_bit((wo >> i) & 1 != 0);
        }
    }
    w
}

/// The CRC input streams of a DPP NRZ burst: as in normal NRZ plus the PSN beat as input 161 (Figure 159); beats 3 - 7 are fixed ones.
fn streams_nrz_dpp(dq: &[[Level; NRZ_BEATS]; 8], dqe: &[Level; NRZ_BEATS]) -> Option<([bool; 164], [bool; 164])> {
    let (mut e, o) = streams_nrz(dq, dqe)?;
    e[161] = dqe[2].bit()?;
    Some((e, o))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RxNrzDpp {
    pub rx: RxNrz,
    pub sev: Option<bool>,
    pub parity: Option<bool>,
    pub psn: Option<bool>,
}

pub fn decode_nrz_dpp(w: &NrzWire) -> RxNrzDpp {
    let mut rx = decode_nrz(w);
    rx.crc_calc = streams_nrz_dpp(&w.dq, &w.dqe).map(|(e, o)| (crc9(&e), crc9(&o)));
    RxNrzDpp { rx, sev: w.dqe[0].bit().map(|b| !b), parity: w.dqe[1].bit().map(|b| !b), psn: w.dqe[2].bit().map(|b| !b) }
}
