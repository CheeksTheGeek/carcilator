// SPDX-License-Identifier: GPL-3.0-or-later
//! 128b/130b ordered sets (PCIe Base 6.0 4.2.5, 4.2.8.2): TS1/TS2 (Tables 4-25, 4-26), EIOS (4-32), EIEOS (4-35..4-37), FTS (4-40),
//! SDS (4-41, 4-42), Standard and Control SKP (4-52, 4-53), and the DC Balance symbols of p.411.

/// 128b/130b data rates: 8.0, 16.0, 32.0 GT/s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rate {
    G3,
    G4,
    G5,
}

impl Rate {
    /// Rate of the model's generation number (3, 4, 5).
    pub fn from_gen(g: u32) -> Option<Rate> {
        match g {
            3 => Some(Rate::G3),
            4 => Some(Rate::G4),
            5 => Some(Rate::G5),
            _ => None,
        }
    }

    /// SKP symbol value (Table 4-52): AAh at 8 and 16 GT/s, 99h at 32 GT/s.
    pub fn skp_symbol(self) -> u8 {
        if self == Rate::G5 { 0x99 } else { 0xAA }
    }
}

/// TS1 identifier symbol 0.
pub const TS1_ID: u8 = 0x1E;
/// TS2 identifier symbol 0.
pub const TS2_ID: u8 = 0x2D;
/// TS1 body identifier (symbols 10..15).
pub const TS1_BODY: u8 = 0x4A;
/// TS2 body identifier.
pub const TS2_BODY: u8 = 0x45;
/// PAD in the link / lane number symbols.
pub const PAD: u8 = 0xF7;
/// EIOS: 16 x 66h.
pub const EIOS: [u8; 16] = [0x66; 16];
/// FTS (Table 4-40).
pub const FTS: [u8; 16] = [0x55, 0x47, 0x4E, 0xC7, 0xCC, 0xC6, 0xC9, 0x25, 0x6E, 0xEC, 0x88, 0x7F, 0x80, 0x8D, 0x8B, 0x8E];
/// SKP_END symbol of the Standard SKP OS.
pub const SKP_END: u8 = 0xE1;
/// SKP_END_CTL symbol of the Control SKP OS.
pub const SKP_END_CTL: u8 = 0x78;

/// EIEOS (Tables 4-35, 4-36, 4-37): alternating runs of 8, 16, 32 zero / one bits.
pub fn eieos(r: Rate) -> [u8; 16] {
    let run = match r {
        Rate::G3 => 1,
        Rate::G4 => 2,
        Rate::G5 => 4,
    };
    let mut s = [0u8; 16];
    for (i, b) in s.iter_mut().enumerate() {
        *b = if (i / run) % 2 == 0 { 0x00 } else { 0xFF };
    }
    s
}

/// SDS (Tables 4-41, 4-42): E1h then fifteen 55h (87h at 32 GT/s).
pub fn sds(r: Rate) -> [u8; 16] {
    let mut s = [if r == Rate::G5 { 0x87 } else { 0x55 }; 16];
    s[0] = 0xE1;
    s
}

/// The class of an Ordered Set block, from the unscrambled symbol 0 (and the rest for EIEOS).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsKind {
    Ts1,
    Ts2,
    Eieos,
    Eios,
    Fts,
    Sds,
    Skp,
    Unknown,
}

/// Classify an OS block of 16 symbols (SKP: any length, first symbol).
pub fn classify(s: &[u8], r: Rate) -> OsKind {
    match s.first() {
        Some(&TS1_ID) => OsKind::Ts1,
        Some(&TS2_ID) => OsKind::Ts2,
        Some(&0x66) => OsKind::Eios,
        Some(&0x55) => OsKind::Fts,
        Some(&0xE1) => OsKind::Sds,
        Some(&b) if b == r.skp_symbol() => OsKind::Skp,
        Some(&0x00) if s.len() == 16 && s[..] == eieos(r) => OsKind::Eieos,
        _ => OsKind::Unknown,
    }
}

/// TS1 / TS2 content (all fields the training state machines use; EQ fields stay raw bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ts {
    /// TS2 when true.
    pub ts2: bool,
    /// Symbol 1: link number (PAD = F7h).
    pub link: u8,
    /// Symbol 2: lane number (PAD).
    pub lane: u8,
    /// Symbol 3: N_FTS.
    pub n_fts: u8,
    /// Symbol 4: data rate identifier.
    pub rate_id: u8,
    /// Symbol 5: training control.
    pub ctl: u8,
    /// Symbols 6..9: TS1 equalization bytes (symbol 9 bit 7 is replaced by the parity); for a TS2, `eq[0]` is symbol 6 (request EQ
    /// bits) and `eq[1]` symbol 7 (EQ TS2: preset byte, standard: 45h); symbols 8, 9 are 45h.
    pub eq: [u8; 4],
}

impl Ts {
    /// A standard TS1 / TS2 with PAD link and lane numbers and the given speed identifier.
    pub fn new(ts2: bool, rate_id: u8) -> Ts {
        Ts { ts2, link: PAD, lane: PAD, n_fts: 0, rate_id, ctl: 0, eq: if ts2 { [0, TS2_BODY, TS2_BODY, TS2_BODY] } else { [0; 4] } }
    }

    /// The 16 unscrambled symbols; `dc` = (symbol 14, symbol 15) DC Balance Symbols when needed.
    pub fn symbols(&self, dc: (Option<u8>, Option<u8>)) -> [u8; 16] {
        let body = if self.ts2 { TS2_BODY } else { TS1_BODY };
        let mut s = [body; 16];
        s[0] = if self.ts2 { TS2_ID } else { TS1_ID };
        s[1] = self.link;
        s[2] = self.lane;
        s[3] = self.n_fts;
        s[4] = self.rate_id;
        s[5] = self.ctl;
        s[6..10].copy_from_slice(&self.eq);
        if !self.ts2 {
            let mut p = 0u32;
            for x in [s[6], s[7], s[8], s[9] & 0x7F] {
                p ^= x.count_ones();
            }
            s[9] = (s[9] & 0x7F) | (((p & 1) as u8) << 7);
        }
        if let Some(d) = dc.0 {
            s[14] = d;
        }
        if let Some(d) = dc.1 {
            s[15] = d;
        }
        s
    }
}

/// Why a TS block is not valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TsError {
    /// Symbol 0 is neither 1Eh nor 2Dh.
    NotTs,
    /// Even parity of TS1 symbols 6, 7, 8, 9[6:0] does not match symbol 9 bit 7.
    Parity,
    /// A TS identifier symbol (10..13, or 14, 15 without a DC Balance Symbol) is wrong.
    Identifier,
}

/// Decode a descrambled TS block (symbols 14/15 may be DC Balance Symbols).
pub fn parse_ts(s: &[u8; 16]) -> Result<Ts, TsError> {
    let ts2 = match s[0] {
        TS1_ID => false,
        TS2_ID => true,
        _ => return Err(TsError::NotTs),
    };
    let body = if ts2 { TS2_BODY } else { TS1_BODY };
    if s[10..14].iter().any(|&b| b != body) {
        return Err(TsError::Identifier);
    }
    if !(s[14] == body || s[14] == 0xDF || s[14] == 0x20) || !(s[15] == body || s[15] == 0xF7 || s[15] == 0x08) {
        return Err(TsError::Identifier);
    }
    if !ts2 {
        let p = [s[6], s[7], s[8], s[9] & 0x7F].iter().fold(0u32, |a, x| a ^ x.count_ones()) & 1;
        if p as u8 != s[9] >> 7 {
            return Err(TsError::Parity);
        }
    }
    let mut eq = [s[6], s[7], s[8], s[9]];
    if !ts2 {
        eq[3] &= 0x7F;
    }
    Ok(Ts { ts2, link: s[1], lane: s[2], n_fts: s[3], rate_id: s[4], ctl: s[5], eq })
}

/// DC Balance Symbols for TS1/TS2 symbols 14 and 15 from the running balance at the end of symbol 11 (p.411): `> 31`: both,
/// `> 15`: symbol 15 only; positive balance means too many 1s (20h / 08h), negative too many 0s (DFh / F7h).
pub fn dc_symbols(balance: i32) -> (Option<u8>, Option<u8>) {
    let (s14, s15) = if balance > 0 { (0x20, 0x08) } else { (0xDF, 0xF7) };
    if balance.abs() > 31 {
        (Some(s14), Some(s15))
    } else if balance.abs() > 15 {
        (None, Some(s15))
    } else {
        (None, None)
    }
}

/// The Standard SKP OS (Table 4-52): `groups` (1..=5) x 4 SKP symbols, SKP_END, then {parity/LFSR[22:16]}, LFSR[15:8], LFSR[7:0].
/// `after_data`: the previous block was a Data Block (bit 7 = Data Parity), else bit 7 = ~LFSR[22].
pub fn skp_std(r: Rate, groups: usize, lfsr: u32, parity: u8, after_data: bool) -> Vec<u8> {
    let mut v = vec![r.skp_symbol(); 4 * groups];
    v.push(SKP_END);
    let b7 = if after_data { parity & 1 } else { (!((lfsr >> 22) as u8)) & 1 };
    v.push((b7 << 7) | ((lfsr >> 16) as u8 & 0x7F));
    v.push((lfsr >> 8) as u8);
    v.push(lfsr as u8);
    v
}

/// The 5-bit Margin CRC of Table 4-53 over d[14:0] (p.534).
pub fn margin_crc(d: u16) -> u8 {
    let b = |i: u32| ((d >> i) & 1) as u8;
    let c0 = b(0) ^ b(3) ^ b(5) ^ b(6) ^ b(9) ^ b(10) ^ b(11) ^ b(12) ^ b(13);
    let c1 = b(1) ^ b(4) ^ b(6) ^ b(7) ^ b(10) ^ b(11) ^ b(12) ^ b(13) ^ b(14);
    let c2 = b(0) ^ b(2) ^ b(3) ^ b(6) ^ b(7) ^ b(8) ^ b(9) ^ b(10) ^ b(14);
    let c3 = b(1) ^ b(3) ^ b(4) ^ b(7) ^ b(8) ^ b(9) ^ b(10) ^ b(11);
    let c4 = b(2) ^ b(4) ^ b(5) ^ b(8) ^ b(9) ^ b(10) ^ b(11) ^ b(12);
    c0 | (c1 << 1) | (c2 << 2) | (c3 << 3) | (c4 << 4)
}

/// The Control SKP OS (Table 4-53). `margin` is the 15-bit d[14:0] (symbol 4N+2 bits 6:0 = d[6:0], symbol 4N+3 = d[14:7]).
pub fn skp_ctl(r: Rate, groups: usize, parity: u8, r1: u8, r2: u8, margin: u16) -> Vec<u8> {
    let mut v = vec![r.skp_symbol(); 4 * groups];
    v.push(SKP_END_CTL);
    let crc = margin_crc(margin & 0x7FFF);
    let mpar = ((crc.count_ones() + (margin & 0x7FFF).count_ones()) & 1) as u8;
    v.push(((parity & 1) << 7) | ((r1 & 1) << 6) | ((r2 & 1) << 5) | crc);
    v.push((mpar << 7) | (margin & 0x7F) as u8);
    v.push((margin >> 7) as u8);
    v
}

/// What a received SKP OS says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkpInfo {
    /// 4-symbol groups of SKP symbols.
    pub groups: usize,
    /// Control SKP (SKP_END_CTL) vs Standard.
    pub control: bool,
    /// Standard: bit 7 of symbol 4N+1 (Data Parity or ~LFSR[22]); Control: Data Parity.
    pub bit7: u8,
    /// Standard: LFSR[22:0] as sent (bit 22 recovered from `bit7` is NOT possible after data, so only [21:0]+... see `lfsr_low`).
    pub lfsr_hi7: u8,
    /// Standard: LFSR[15:0].
    pub lfsr_low: u16,
    /// Control: first / second retimer parity, margin CRC, margin parity and margin bits d[14:0].
    pub r1: u8,
    pub r2: u8,
    pub crc: u8,
    pub margin_parity: u8,
    pub margin: u16,
}

/// Why a SKP OS is malformed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkpError {
    /// Length not 8, 12, 16, 20 or 24 (a received SKP OS may be 8..24).
    Length,
    /// Symbol 0 / the run before SKP_END is not the SKP symbol of the rate.
    SkpRun,
    /// No SKP_END / SKP_END_CTL at 4N.
    NoEnd,
    /// Polling.Compliance style trailer not handled / margin CRC mismatch.
    MarginCrc,
}

/// Parse a received SKP OS (any of the 8..24 symbol lengths).
pub fn parse_skp(s: &[u8], r: Rate) -> Result<SkpInfo, SkpError> {
    if s.len() < 8 || s.len() > 24 || !s.len().is_multiple_of(4) {
        return Err(SkpError::Length);
    }
    let n = s.len() / 4 - 1;
    if s[..4 * n].iter().any(|&b| b != r.skp_symbol()) {
        return Err(SkpError::SkpRun);
    }
    let control = match s[4 * n] {
        SKP_END => false,
        SKP_END_CTL => true,
        _ => return Err(SkpError::NoEnd),
    };
    let t = &s[4 * n + 1..];
    let mut i = SkpInfo { groups: n, control, bit7: t[0] >> 7, lfsr_hi7: 0, lfsr_low: 0, r1: 0, r2: 0, crc: 0, margin_parity: 0, margin: 0 };
    if control {
        i.r1 = (t[0] >> 6) & 1;
        i.r2 = (t[0] >> 5) & 1;
        i.crc = t[0] & 0x1F;
        i.margin_parity = t[1] >> 7;
        i.margin = (t[1] & 0x7F) as u16 | ((t[2] as u16) << 7);
        let par = ((i.crc.count_ones() + i.margin.count_ones()) & 1) as u8;
        if margin_crc(i.margin) != i.crc || par != i.margin_parity {
            return Err(SkpError::MarginCrc);
        }
    } else {
        i.lfsr_hi7 = t[0] & 0x7F;
        i.lfsr_low = ((t[1] as u16) << 8) | t[2] as u16;
    }
    Ok(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eieos_patterns_per_rate() {
        // Table 4-35: even symbols 00h, odd FFh
        assert_eq!(eieos(Rate::G3)[..4], [0x00, 0xFF, 0x00, 0xFF]);
        // Table 4-36: 0,1,4,5,8,9,12,13 = 00h
        let e = eieos(Rate::G4);
        for i in [0, 1, 4, 5, 8, 9, 12, 13] {
            assert_eq!(e[i], 0x00);
        }
        for i in [2, 3, 6, 7, 10, 11, 14, 15] {
            assert_eq!(e[i], 0xFF);
        }
        // Table 4-37: 0-3, 8-11 = 00h; 4-7, 12-15 = FFh
        let e = eieos(Rate::G5);
        assert_eq!(e[..8], [0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF]);
        assert_eq!(e[8..], [0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF]);
        for r in [Rate::G3, Rate::G4, Rate::G5] {
            assert_eq!(classify(&eieos(r), r), OsKind::Eieos);
        }
    }

    #[test]
    fn fixed_ordered_sets() {
        assert_eq!(sds(Rate::G3)[..3], [0xE1, 0x55, 0x55]);
        assert_eq!(sds(Rate::G4)[15], 0x55);
        assert_eq!(sds(Rate::G5)[..3], [0xE1, 0x87, 0x87]);
        assert_eq!(FTS[0], 0x55);
        assert_eq!(FTS[15], 0x8E);
        assert_eq!(classify(&EIOS, Rate::G3), OsKind::Eios);
        assert_eq!(classify(&FTS, Rate::G3), OsKind::Fts);
        assert_eq!(classify(&sds(Rate::G5), Rate::G5), OsKind::Sds);
    }

    #[test]
    fn ts_round_trip_and_parity() {
        let mut t = Ts::new(false, 0x0F << 1 | 1);
        t.link = 3;
        t.lane = 2;
        t.n_fts = 0x40;
        t.eq = [0x08, 0x88, 0x12, 0x00];
        let s = t.symbols((None, None));
        assert_eq!((s[0], s[10], s[15]), (0x1E, 0x4A, 0x4A));
        assert_eq!(parse_ts(&s), Ok(t));
        let mut bad = s;
        bad[7] ^= 1;
        assert_eq!(parse_ts(&bad), Err(TsError::Parity));
        let t2 = Ts::new(true, 0x1F << 1);
        let s2 = t2.symbols((Some(0x20), Some(0x08)));
        assert_eq!((s2[0], s2[14], s2[15], s2[7]), (0x2D, 0x20, 0x08, 0x45));
        assert_eq!(parse_ts(&s2), Ok(t2));
    }

    #[test]
    fn dc_balance_rule() {
        assert_eq!(dc_symbols(0), (None, None));
        assert_eq!(dc_symbols(15), (None, None));
        assert_eq!(dc_symbols(16), (None, Some(0x08)));
        assert_eq!(dc_symbols(-16), (None, Some(0xF7)));
        assert_eq!(dc_symbols(32), (Some(0x20), Some(0x08)));
        assert_eq!(dc_symbols(-40), (Some(0xDF), Some(0xF7)));
    }

    #[test]
    fn standard_skp_layout() {
        // after a data block: bit 7 = parity, [6:0] = LFSR[22:16]
        let s = skp_std(Rate::G3, 1, 0x1DBFBC, 1, true);
        assert_eq!(s, [0xAA, 0xAA, 0xAA, 0xAA, 0xE1, 0x80 | 0x1D, 0xBF, 0xBC]);
        // otherwise bit 7 = ~LFSR[22] (LFSR[22] = 0 here)
        assert_eq!(skp_std(Rate::G4, 5, 0x1DBFBC, 1, false)[20..], [0xE1, 0x80 | 0x1D, 0xBF, 0xBC]);
        assert_eq!(skp_std(Rate::G5, 1, 0x5DBFBC, 0, false)[0], 0x99);
        assert_eq!(skp_std(Rate::G5, 1, 0x5DBFBC, 0, false)[5], 0x5D & 0x7F);
        let i = parse_skp(&s, Rate::G3).unwrap();
        assert_eq!((i.groups, i.control, i.bit7, i.lfsr_hi7, i.lfsr_low), (1, false, 1, 0x1D, 0xBFBC));
        assert_eq!(parse_skp(&s[..6], Rate::G3), Err(SkpError::Length));
    }

    #[test]
    fn control_skp_margin_crc() {
        // CRC is linear and the single-bit values follow Table 4-53's equations
        assert_eq!(margin_crc(1), 0b00101); // d0 appears in C0, C2
        assert_eq!(margin_crc(1 << 14), 0b00110); // d14 appears in C1, C2
        for m in [0u16, 0x1234, 0x7FFF, 0x4001] {
            let s = skp_ctl(Rate::G4, 2, 1, 0, 1, m);
            assert_eq!(s[8], 0x78);
            let i = parse_skp(&s, Rate::G4).unwrap();
            assert_eq!((i.control, i.bit7, i.r1, i.r2, i.margin), (true, 1, 0, 1, m));
            let mut bad = s.clone();
            bad[10] ^= 0x01;
            assert_eq!(parse_skp(&bad, Rate::G4), Err(SkpError::MarginCrc));
        }
    }
}
