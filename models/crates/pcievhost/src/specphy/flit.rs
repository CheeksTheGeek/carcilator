// SPDX-License-Identifier: GPL-3.0-or-later
//! Flit-mode wire format (PCIe Base 6.0 4.2.3.3, Tables 4-10..4-14 pp.351-354) and the 1b/1b ordered sets (4.2.5, 4.2.8.3):
//! byte-interleaved striping over the lanes, the 64 GT/s TS1/TS2, EIOS, EIEOS, SDS and Control SKP, the OS insertion interval of
//! Table 4-21. The CRC / ECC arithmetic lives in [`crate::flit6_codec`] and is checked against Appendix J / K in the tests here.

/// Flit size on the wire.
pub const FLIT_BYTES: usize = 256;

/// Stripe one flit over `width` lanes: byte `k` goes to lane `k mod width` at symbol time `k div width`. `width` must divide 256
/// (1, 2, 4, 8, 16).
pub fn stripe(flit: &[u8; FLIT_BYTES], width: usize) -> Vec<Vec<u8>> {
    assert!(width > 0 && FLIT_BYTES.is_multiple_of(width), "flit does not stripe over {width} lanes");
    let mut lanes = vec![Vec::with_capacity(FLIT_BYTES / width); width];
    for (k, &b) in flit.iter().enumerate() {
        lanes[k % width].push(b);
    }
    lanes
}

/// The inverse of [`stripe`].
pub fn unstripe(lanes: &[Vec<u8>]) -> [u8; FLIT_BYTES] {
    let w = lanes.len();
    let mut f = [0u8; FLIT_BYTES];
    for (k, b) in f.iter_mut().enumerate() {
        *b = lanes[k % w][k / w];
    }
    f
}

/// Which ECC group (0, 1, 2) flit byte `b` (0..=249) belongs to (p.352: group 0 = 0, 3, 6, ..., DLP1, DLP4, CRC1, CRC4, CRC7).
pub fn ecc_group(b: usize) -> usize {
    b % 3
}

/// OS insertion interval in flits (Table 4-21 p.392) for a link of `width` lanes: `enc_1b` is 1b/1b (64 GT/s) vs 128b/130b flit
/// mode, `sris` the SRIS clocking mode.
pub fn os_interval_flits(width: usize, enc_1b: bool, sris: bool) -> Option<u32> {
    let col = match width {
        16 => 0,
        8 => 1,
        4 => 2,
        2 => 3,
        1 => 4,
        _ => return None,
    };
    let t: [[u32; 5]; 4] = [[748, 374, 187, 93, 46], [374, 187, 93, 46, 23], [74, 37, 18, 9, 4], [37, 18, 9, 4, 2]];
    let row = match (sris, enc_1b) {
        (false, true) => 0,
        (false, false) => 1,
        (true, true) => 2,
        (true, false) => 3,
    };
    Some(t[row][col])
}

/// 1b/1b TS1 / TS2 identifier symbols 0 and 8 (Table 4-28 p.423): 1Bh / 39h.
pub const TS1_ID_1B: u8 = 0x1B;
pub const TS2_ID_1B: u8 = 0x39;

/// A 1b/1b TS1/TS2: the same fields as the 128b/130b one, but each of the two 8-symbol halves repeats them (symbols 1..6 = symbols 9..14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ts1b {
    pub ts2: bool,
    /// Symbol 1: link number (PAD F7h) in Configuration, equalization byte 0 in Recovery.
    pub b1: u8,
    /// Symbol 2: lane number or equalization byte 1.
    pub b2: u8,
    /// Symbol 3: equalization byte 2.
    pub b3: u8,
    /// Symbol 4: equalization byte 3.
    pub b4: u8,
    /// Symbol 5: data rate identifier (bits 5:1 supported speeds, 1 0111b = up to 64 GT/s; bit 6 autonomous change; bit 7 speed_change).
    pub rate_id: u8,
    /// Symbol 6: training control (bits 3:0).
    pub ctl: u8,
}

impl Ts1b {
    /// 16 unscrambled symbols; `dc`: DC Balance Symbol (00h or FFh) for symbols 7 and 15 when needed, else the byte-wise even parity
    /// of symbols 0-6 and 8-14.
    pub fn symbols(&self, dc: Option<u8>) -> [u8; 16] {
        let id = if self.ts2 { TS2_ID_1B } else { TS1_ID_1B };
        let half = [id, self.b1, self.b2, self.b3, self.b4, self.rate_id, self.ctl];
        let par = half.iter().fold(0, |a, b| a ^ b);
        let mut s = [0u8; 16];
        for h in 0..2 {
            s[8 * h..8 * h + 7].copy_from_slice(&half);
            s[8 * h + 7] = dc.unwrap_or(par);
        }
        s
    }

    /// Parse (after descrambling; `dc7` / `dc15` true when symbol 7 / 15 was a DC Balance Symbol). Parity is checked when not.
    pub fn parse(s: &[u8; 16]) -> Option<Ts1b> {
        let ts2 = match s[0] {
            TS1_ID_1B => false,
            TS2_ID_1B => true,
            _ => return None,
        };
        if s[8] != s[0] || s[1..7] != s[9..15] {
            return None;
        }
        let par = s[..7].iter().fold(0, |a, b| a ^ b);
        if !matches!(s[7], 0x00 | 0xFF) && s[7] != par {
            return None;
        }
        Some(Ts1b { ts2, b1: s[1], b2: s[2], b3: s[3], b4: s[4], rate_id: s[5], ctl: s[6] })
    }
}

/// EIOS (Table 4-33): alternating 0Fh, F0h.
pub fn eios_1b() -> [u8; 16] {
    let mut s = [0u8; 16];
    for (i, b) in s.iter_mut().enumerate() {
        *b = if i % 2 == 0 { 0x0F } else { 0xF0 };
    }
    s
}

/// EIEOS (Table 4-38): symbols 0..7 = 00h, 8..15 = FFh.
pub fn eieos_1b() -> [u8; 16] {
    let mut s = [0u8; 16];
    s[8..].fill(0xFF);
    s
}

/// SDS (Table 4-43): B1h C6h C6h C6h repeated.
pub fn sds_1b() -> [u8; 16] {
    let mut s = [0xC6u8; 16];
    for i in (0..16).step_by(4) {
        s[i] = 0xB1;
    }
    s
}

/// The Control SKP OS of 1b/1b (Table 4-54 p.536): 24 bytes `F0 0F F0 0F`, 8 bytes SKP_END `FF F0 00 F0`, then `payload` (8 bytes).
pub fn skp_1b(payload: [u8; 8]) -> [u8; 40] {
    let mut s = [0u8; 40];
    for i in 0..24 {
        s[i] = if i % 2 == 0 { 0xF0 } else { 0x0F };
    }
    for i in (24..32).step_by(4) {
        s[i..i + 4].copy_from_slice(&[0xFF, 0xF0, 0x00, 0xF0]);
    }
    s[32..].copy_from_slice(&payload);
    s
}

/// The PHY Payload of a 1b/1b Control SKP OS (Table 4-55, Figures 4-57, 4-58): 64 bits as 8 bytes (bit i = byte i / 8, bit i % 8). Bits
/// 3:0 are {Retimer 2 Parity, Retimer 1 Parity, Port Parity, Phy Payload Type}, repeated at bits 23:20, 43:40 and 63:60; the 24-bit Payload
/// sits at bits {31:24, 19:4} and again at {59:44, 39:32} (Payload[23:16] / Payload[15:0], then Payload[23:8] / Payload[7:0]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkpPayload {
    /// Phy Payload Type: false = Margin Payload, true = LFSR.
    pub lfsr_type: bool,
    pub port_parity: u8,
    pub r1_parity: u8,
    pub r2_parity: u8,
    /// The 24-bit Payload (LFSR payload type: bit 23 = even parity of LFSR[22:0], bits 22:0 = LFSR[22:0]).
    pub payload: u32,
}

fn bit(p: u64, i: u32) -> u64 {
    (p >> i) & 1
}

impl SkpPayload {
    /// A LFSR payload (the type of every SKP outside lane margining and Polling.Compliance, 4.2.8.4).
    pub fn lfsr(lfsr: u32, port_parity: u8) -> SkpPayload {
        let l = lfsr & 0x7F_FFFF;
        SkpPayload { lfsr_type: true, port_parity: port_parity & 1, r1_parity: port_parity & 1, r2_parity: port_parity & 1, payload: l | ((l.count_ones() & 1) << 23) }
    }

    pub fn to_bytes(&self) -> [u8; 8] {
        let hdr = u64::from(self.lfsr_type) | u64::from(self.port_parity) << 1 | u64::from(self.r1_parity) << 2 | u64::from(self.r2_parity) << 3;
        let p = u64::from(self.payload & 0xFF_FFFF);
        let mut v = hdr | hdr << 20 | hdr << 40 | hdr << 60;
        v |= (p & 0xFFFF) << 4 | (p >> 16) << 24 | (p & 0xFF) << 32 | (p >> 8) << 44;
        v.to_le_bytes()
    }

    /// Decode; `Err` carries what disagreed (the replicated header groups, or the two copies of the Payload).
    pub fn from_bytes(b: &[u8; 8]) -> Result<SkpPayload, &'static str> {
        let v = u64::from_le_bytes(*b);
        let hdr = (v & 0xF) as u8;
        if [20, 40, 60].iter().any(|&s| ((v >> s) & 0xF) as u8 != hdr) {
            return Err("header bits not replicated");
        }
        let a = ((v >> 4) & 0xFFFF) | ((v >> 24) & 0xFF) << 16;
        let c = ((v >> 32) & 0xFF) | ((v >> 44) & 0xFFFF) << 8;
        if a != c {
            return Err("the two copies of the payload differ");
        }
        let _ = bit;
        Ok(SkpPayload { lfsr_type: hdr & 1 != 0, port_parity: (hdr >> 1) & 1, r1_parity: (hdr >> 2) & 1, r2_parity: (hdr >> 3) & 1, payload: a as u32 })
    }
}

/// What a 1b/1b ordered set position holds (the first-8-byte inference of 4.2.3.2 p.349: 5 of the 8 aligned bytes must match).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os1b {
    Skp,
    Eios,
    Eieos,
    Other,
}

/// Infer SKP / EIOS / EIEOS from the first 8 bytes (5 or more aligned matches, 4.2.3.2 p.349).
pub fn infer_os(first8: &[u8; 8]) -> Os1b {
    let m = |pat: &[u8; 8]| first8.iter().zip(pat).filter(|(a, b)| a == b).count() >= 5;
    let skp = [0xF0, 0x0F, 0xF0, 0x0F, 0xF0, 0x0F, 0xF0, 0x0F];
    let eios = [0x0F, 0xF0, 0x0F, 0xF0, 0x0F, 0xF0, 0x0F, 0xF0];
    let eieos = [0u8; 8];
    match (m(&skp), m(&eios), m(&eieos)) {
        (true, false, false) => Os1b::Skp,
        (false, true, false) => Os1b::Eios,
        (false, false, true) => Os1b::Eieos,
        _ => Os1b::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flit6_codec::{flit6_crc_calc, flit6_ecc_encode, FLIT6_CRC_LEN};

    #[test]
    fn striping_matches_tables_4_10_to_4_14() {
        let mut f = [0u8; FLIT_BYTES];
        for (i, b) in f.iter_mut().enumerate() {
            *b = i as u8;
        }
        for w in [1, 2, 4, 8, 16] {
            let l = stripe(&f, w);
            assert_eq!(l.len(), w);
            assert_eq!(l[0].len(), 256 / w);
            assert_eq!(unstripe(&l), f);
        }
        // x16 (Table 4-10): symbol time 1 is bytes 16..31; the last symbol time carries DLP2.. : lane 12 gets byte 252 (ECC1[0]... positions)
        let l = stripe(&f, 16);
        assert_eq!(l[3][1], 19);
        assert_eq!((l[0][15], l[12][15], l[15][15]), (240, 252, 255)); // DLP4 on lane 0, ECC0[0] at byte 252 (lane 12), ECC0[1] byte 255 (lane 15)
        // x4 (Table 4-12): 64 symbol times, ECC bytes in the last 6 positions
        let l = stripe(&f, 4);
        assert_eq!(l[2][63], 254);
        assert_eq!([ecc_group(0), ecc_group(3), ecc_group(237), ecc_group(240), ecc_group(243), ecc_group(246), ecc_group(249)], [0; 7]);
    }

    /// Appendix K.2 `pci_sig_8B_crc.sv`: data_out[242 + k] = CRC k. Vector evaluated from the appendix's mask lists
    /// (python outside git over the extracted text): data_in[i] = (7i + 3) mod 256 gives 3B 3D 5F 27 B8 05 CD E3; a single set
    /// bit data_in[0][0] gives 0B 3B C3 1A E9 A7 B9 61.
    #[test]
    fn flit_crc_matches_appendix_k2() {
        let mut m = [0u8; 242];
        for (i, b) in m.iter_mut().enumerate() {
            *b = (i * 7 + 3) as u8;
        }
        let mut crc = [0u8; FLIT6_CRC_LEN];
        flit6_crc_calc(&m, &mut crc);
        assert_eq!(crc, [0x3B, 0x3D, 0x5F, 0x27, 0xB8, 0x05, 0xCD, 0xE3]);
        let mut m = [0u8; 242];
        m[0] = 1;
        flit6_crc_calc(&m, &mut crc);
        assert_eq!(crc, [0x0B, 0x3B, 0xC3, 0x1A, 0xE9, 0xA7, 0xB9, 0x61]);
    }

    /// Appendix J: the 84B group encoder (Check = xor B_i * a^(84-i) over GF(2^8) mod 0x11D, Parity = xor B_i) and the 250B to 256B
    /// byte map re-implemented from the sample RTL; the model's encoder must agree for arbitrary flits.
    #[test]
    fn flit_ecc_matches_the_appendix_j_encoder() {
        fn gmul(mut a: u8, mut b: u8) -> u8 {
            let mut p = 0u8;
            while b != 0 {
                if b & 1 != 0 {
                    p ^= a;
                }
                let hi = a & 0x80;
                a <<= 1;
                if hi != 0 {
                    a ^= 0x1D;
                }
                b >>= 1;
            }
            p
        }
        fn apow(n: usize) -> u8 {
            let mut a = 1u8;
            for _ in 0..n % 255 {
                a = gmul(a, 2);
            }
            a
        }
        // Fig 4-35 spot checks: alpha^8 = 1D, alpha^0x20 = 9D, alpha^0x32 = 05, alpha^0xB2 = AB, alpha^0xFF = 01
        assert_eq!([apow(8), apow(0x20), apow(0x32), apow(0xB2), apow(0xFF)], [0x1D, 0x9D, 0x05, 0xAB, 0x01]);
        let enc = |g: &[u8; 84]| {
            let (mut c, mut p) = (0u8, 0u8);
            for (i, &d) in g.iter().enumerate() {
                p ^= d;
                c ^= gmul(d, apow(84 - i));
            }
            (c, p)
        };
        let mut seed = 0x1234_5678u32;
        for _ in 0..8 {
            let mut f = [0u8; FLIT_BYTES];
            for b in f.iter_mut().take(250) {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                *b = (seed >> 24) as u8;
            }
            let mut g = [[0u8; 84]; 3];
            for i in 0..83 {
                for k in 0..3 {
                    g[k][i] = f[3 * i + k];
                }
            }
            g[0][83] = f[249];
            let e: Vec<(u8, u8)> = g.iter().map(&enc).collect();
            let mut want = f;
            want[250] = e[1].0;
            want[251] = e[2].0;
            want[252] = e[0].0;
            want[253] = e[1].1;
            want[254] = e[2].1;
            want[255] = e[0].1;
            flit6_ecc_encode(&mut f);
            assert_eq!(f[..], want[..]);
        }
    }

    #[test]
    fn one_b_one_b_ordered_sets() {
        assert_eq!(eios_1b()[..4], [0x0F, 0xF0, 0x0F, 0xF0]);
        assert_eq!(eieos_1b()[7..9], [0x00, 0xFF]);
        assert_eq!(sds_1b()[..8], [0xB1, 0xC6, 0xC6, 0xC6, 0xB1, 0xC6, 0xC6, 0xC6]);
        let s = skp_1b([1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(s[..4], [0xF0, 0x0F, 0xF0, 0x0F]);
        assert_eq!(s[24..32], [0xFF, 0xF0, 0x00, 0xF0, 0xFF, 0xF0, 0x00, 0xF0]);
        assert_eq!(s[32..], [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(infer_os(s[..8].try_into().unwrap()), Os1b::Skp);
        assert_eq!(infer_os(eios_1b()[..8].try_into().unwrap()), Os1b::Eios);
        assert_eq!(infer_os(eieos_1b()[..8].try_into().unwrap()), Os1b::Eieos);
        // up to 3 of 8 bytes may be wrong
        let mut e: [u8; 8] = eieos_1b()[..8].try_into().unwrap();
        e[1] = 0x55;
        e[4] = 0x55;
        e[6] = 0x55;
        assert_eq!(infer_os(&e), Os1b::Eieos);
        e[2] = 0x55;
        assert_eq!(infer_os(&e), Os1b::Other);
    }

    #[test]
    fn ts_1b_halves_and_parity() {
        let t = Ts1b { ts2: false, b1: 0xF7, b2: 0xF7, b3: 0, b4: 0, rate_id: 0x2F, ctl: 0 };
        let s = t.symbols(None);
        assert_eq!((s[0], s[8], s[1], s[9]), (0x1B, 0x1B, 0xF7, 0xF7));
        assert_eq!(s[7], s[..7].iter().fold(0, |a, b| a ^ b));
        assert_eq!(Ts1b::parse(&s), Some(t));
        let mut bad = s;
        bad[3] ^= 0x10;
        assert_eq!(Ts1b::parse(&bad), None);
        assert_eq!(Ts1b::parse(&t.symbols(Some(0xFF))), Some(t));
        assert_eq!(Ts1b { ts2: true, ..t }.symbols(None)[0], 0x39);
    }

    #[test]
    fn table_4_21() {
        assert_eq!(os_interval_flits(16, true, false), Some(748));
        assert_eq!(os_interval_flits(1, false, true), Some(2));
        assert_eq!(os_interval_flits(4, true, true), Some(18));
        assert_eq!(os_interval_flits(3, true, true), None);
    }
}
