// SPDX-License-Identifier: GPL-3.0-or-later
//! Training sequences as one logical message ([`TsMsg`]) with the three wire codecs of PCI Express Base 6.0 4.2.5.1: 8b/10b and
//! 128b/130b (Tables 4-25, 4-26, 4-27) and 1b/1b (Tables 4-28, 4-29: TS0, TS1, TS2 with the first eight symbols replicated).
//! The field positions are cited per function; the Modified TS (Table 4-27, Table 4-30) is 8b/10b only.
//!
//! Symbol values returned here are unscrambled; the lane codec (`block.rs` for 128b/130b, the 1b/1b lane of `trainnode.rs`)
//! scrambles, adds DC Balance Symbols and maps to the wire.
#![allow(clippy::collapsible_if, clippy::field_reassign_with_default, clippy::manual_memcpy, clippy::needless_range_loop)]

use super::os::{self, Ts};

/// K23.7 (PAD) as an 8b/10b symbol (bit 8 = K flag), K28.5 (COM).
pub const K_PAD: u16 = 0x1F7;
pub const K_COM: u16 = 0x1BC;
/// TS identifiers D10.2 / D5.2 as 8b/10b symbols.
pub const D10_2: u16 = 0x4A;
pub const D5_2: u16 = 0x45;

/// TS0 / TS1 / TS2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TsKind {
    Ts0,
    #[default]
    Ts1,
    Ts2,
}

/// Modified TS1/TS2 (Table 4-27), 8b/10b only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModTs {
    /// Symbols 8, 9: Modified TS Usage in bits [2:0], Modified TS Information 1 in bits [15:3] (little endian).
    pub usage: u8,
    pub info1: u16,
    /// Symbols 10, 11: Training Set Message Vendor ID (usage 001b) / Alternate Protocol Vendor ID (usage 010b).
    pub vendor: u16,
    /// Symbols 12..14: Modified TS Information 2.
    pub info2: [u8; 3],
}

/// One TS as a logical message. Fields are only meaningful in the states the table names (the rest are zero on transmit).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct TsMsg {
    pub kind: TsKind,
    /// Symbols 1, 2 (Table 4-25): link number, lane number (`os::PAD` = PAD). Not carried by 1b/1b TS (flit mode trains the link at
    /// 2.5 GT/s first; the 1b/1b TS only appear in Recovery).
    pub link: u8,
    pub lane: u8,
    pub n_fts: u8,
    /// Data Rate Identifier (symbol 4): bit 0 Flit Mode Supported, bits 5:1 supported speeds, bit 6 Autonomous Change / Selectable
    /// De-emphasis, bit 7 speed_change.
    pub rate_id: u8,
    /// Training Control (symbol 5): bits 0..5 Hot Reset, Disable, Loopback, Disable Scrambling, Compliance Receive / Retimer
    /// present, bits 7:6 Enhanced Link Behavior Control.
    pub ctl: u8,
    // ---- TS0 / TS1 equalization information (symbols 6..9)
    /// Equalization Control, bits 1:0 of symbol 6.
    pub ec: u8,
    pub reset_eieos: bool,
    /// Use Preset (TS0/TS1 symbol 6 bit 7; "Equalization Redo" in Recovery.RcvrLock).
    pub use_preset: bool,
    /// Transmitter Preset, symbol 6 bits 6:3.
    pub preset: u8,
    /// Pre-cursor C-1 (symbol 7 bits 5:0) / second pre-cursor C-2 (1b/1b) / cursor C0 / post-cursor C+1.
    pub pre: u8,
    pub pre2: u8,
    pub cur: u8,
    pub post: u8,
    /// FS and LF (symbols 7, 8 when EC = 01b).
    pub fs: u8,
    pub lf: u8,
    pub reject: bool,
    /// Transmitter Precoding On (symbol 7 bit 6), Retimer Equalization Extend (symbol 7 bit 7).
    pub precode_on: bool,
    pub retimer_ext: bool,
    // ---- TS2 (Recovery.RcvrCfg)
    pub req_eq: bool,
    /// Equalization Request Data Rate: 0 = 8.0, 2 = 16.0, 1 = 32.0, 3 = 64.0 GT/s (Table 4-26 symbol 6 bits 5:4; non-sequential).
    pub req_rate: u8,
    pub quiesce: bool,
    /// EQ TS (8b/10b: symbol 6 bit 7) / 128b/130b EQ TS2 (symbol 7 bit 7) / 1b/1b: n/a (carried by `ts2_preset` != 0 flag below).
    pub eq_ts: bool,
    pub ts2_preset: u8,
    pub ts2_hint: u8,
    pub precode_req: bool,
    /// Modified TS1/TS2 (8b/10b, Configuration).
    pub modts: Option<ModTs>,
}

impl TsMsg {
    pub fn new(kind: TsKind) -> TsMsg {
        TsMsg { kind, link: os::PAD, lane: os::PAD, ..Default::default() }
    }

    pub fn is_ts2(&self) -> bool {
        self.kind == TsKind::Ts2
    }

    /// Symbol 6 of a TS0/TS1 (128b/130b layout).
    fn eq0(&self) -> u8 {
        (self.ec & 3) | (self.reset_eieos as u8) << 2 | (self.preset & 0xF) << 3 | (self.use_preset as u8) << 7
    }

    /// TS1 symbols 7, 8, 9 at 8.0 GT/s and above (Table 4-25): symbol 7 = FS (EC 01b) or pre-cursor, symbol 8 = LF or cursor, symbol 9
    /// = post-cursor and Reject Coefficient Values.
    fn eq_rest(&self) -> [u8; 3] {
        let (a, b) = if self.ec & 3 == 1 { (self.fs, self.lf) } else { (self.pre, self.cur) };
        [(a & 0x3F) | (self.precode_on as u8) << 6 | (self.retimer_ext as u8) << 7, b & 0x3F, (self.post & 0x3F) | (self.reject as u8) << 6]
    }

    /// The 16 unscrambled symbols of a 128b/130b TS1 / TS2 (symbols 14, 15 are identifiers; DC Balance is the lane codec's job).
    pub fn syms_128(&self) -> [u8; 16] {
        let mut t = Ts::new(self.kind == TsKind::Ts2, self.rate_id);
        t.link = self.link;
        t.lane = self.lane;
        t.n_fts = self.n_fts;
        t.rate_id = self.rate_id;
        t.ctl = self.ctl;
        if self.kind == TsKind::Ts2 {
            t.eq[0] = (self.req_eq as u8) << 7 | (self.quiesce as u8) << 6 | (self.req_rate & 3) << 4;
            t.eq[1] = if self.eq_ts { 0x80 | (self.ts2_preset & 0xF) << 3 | self.precode_req as u8 } else { os::TS2_BODY };
        } else {
            let r = self.eq_rest();
            t.eq = [self.eq0(), r[0], r[1], r[2]];
        }
        t.symbols((None, None))
    }

    /// Decode a descrambled 128b/130b TS block.
    pub fn from_syms_128(s: &[u8; 16]) -> Result<TsMsg, os::TsError> {
        let t = os::parse_ts(s)?;
        let mut m = TsMsg::new(if t.ts2 { TsKind::Ts2 } else { TsKind::Ts1 });
        m.link = t.link;
        m.lane = t.lane;
        m.n_fts = t.n_fts;
        m.rate_id = t.rate_id;
        m.ctl = t.ctl;
        if t.ts2 {
            m.req_eq = t.eq[0] & 0x80 != 0;
            m.quiesce = t.eq[0] & 0x40 != 0;
            m.req_rate = (t.eq[0] >> 4) & 3;
            if t.eq[1] != os::TS2_BODY && t.eq[1] & 0x80 != 0 {
                m.eq_ts = true;
                m.ts2_preset = (t.eq[1] >> 3) & 0xF;
                m.precode_req = t.eq[1] & 1 != 0;
            }
        } else {
            m.ec = t.eq[0] & 3;
            m.reset_eieos = t.eq[0] & 4 != 0;
            m.preset = (t.eq[0] >> 3) & 0xF;
            m.use_preset = t.eq[0] & 0x80 != 0;
            let (a, b) = (t.eq[1] & 0x3F, t.eq[2] & 0x3F);
            if m.ec == 1 {
                m.fs = a;
                m.lf = b;
            } else {
                m.pre = a;
                m.cur = b;
            }
            m.precode_on = t.eq[1] & 0x40 != 0;
            m.retimer_ext = t.eq[1] & 0x80 != 0;
            m.post = t.eq[3] & 0x3F;
            m.reject = t.eq[3] & 0x40 != 0;
        }
        Ok(m)
    }

    /// The 16 symbols of an 8b/10b TS (K flag in bit 8; Table 4-25/4-26 at 2.5 and 5.0 GT/s). EQ TS1 / EQ TS2: symbol 6 carries the
    /// preset in bits 6:3, the Receiver Preset Hint in bits 2:0 and bit 7 set; the 32 GT/s variant has the Transmitter Precode Request
    /// in bit 0 (same position, no hint). Symbol 6 of a standard TS is the identifier.
    pub fn syms_8b10b(&self) -> [u16; 16] {
        let id = if self.kind == TsKind::Ts2 { D5_2 } else { D10_2 };
        let mut s = [id; 16];
        s[0] = K_COM;
        let p = |x: u8| if x == os::PAD { K_PAD } else { x as u16 };
        s[1] = p(self.link);
        s[2] = p(self.lane);
        s[3] = self.n_fts as u16;
        s[4] = self.rate_id as u16;
        s[5] = self.ctl as u16;
        if let Some(m) = self.modts {
            return modts_syms(self, &m);
        }
        if self.eq_ts {
            s[6] = 0x80 | ((self.ts2_preset as u16 & 0xF) << 3) | (self.ts2_hint as u16 & 7) | self.precode_req as u16;
        }
        s
    }

    /// Decode an 8b/10b TS (any 16 symbols with COM first). A Modified TS is recognised by Enhanced Link Behavior Control = 11b in
    /// symbol 5 and the even parity of symbols 4..14 in symbol 15 (Table 4-27); symbol 6 of a standard TS may be EQ information.
    pub fn from_syms_8b10b(s: &[u16; 16]) -> Option<TsMsg> {
        if s[0] != K_COM {
            return None;
        }
        let ts2 = match s[7] {
            D10_2 => false,
            D5_2 => true,
            _ => return None,
        };
        let id = s[7];
        if s[5] >> 6 == 3 && s[6] == id && s[15] == (4..15).fold(0u16, |a, i| a ^ s[i]) {
            return modts_parse(s, ts2);
        }
        if (8..16).any(|i| s[i] != id) {
            return None;
        }
        let un = |x: u16| if x == K_PAD { os::PAD } else { x as u8 };
        let mut m = TsMsg::new(if ts2 { TsKind::Ts2 } else { TsKind::Ts1 });
        m.link = un(s[1]);
        m.lane = un(s[2]);
        m.n_fts = s[3] as u8;
        m.rate_id = s[4] as u8;
        m.ctl = s[5] as u8;
        if s[6] != id {
            if s[6] < 0x100 && s[6] & 0x80 != 0 {
                m.eq_ts = true;
                m.ts2_preset = ((s[6] >> 3) & 0xF) as u8;
                m.ts2_hint = (s[6] & 7) as u8;
                m.precode_req = s[6] & 1 != 0;
            } else {
                return None;
            }
        }
        Some(m)
    }

    /// Logical 1b/1b bytes before scrambling (Tables 4-28, 4-29): the first eight symbols, replicated into 8..15. Symbols 7 and
    /// 15 hold the byte-level even parity over symbols 0..6 (8..14) (the lane codec may replace them by a DC Balance Symbol).
    /// For TS0 every data bit sits in an odd bit position and the even bit below it repeats it (half scrambling).
    pub fn bytes_1b(&self) -> [u8; 16] {
        let mut h = [0u8; 8];
        match self.kind {
            TsKind::Ts1 => {
                h[0] = 0x1B;
                h[1] = self.eq0();
                h[2] = (self.cur & 0x3F) | (self.precode_on as u8) << 6 | (self.retimer_ext as u8) << 7;
                h[3] = (self.pre & 0xF) | (self.pre2 & 7) << 4 | (self.reject as u8) << 7;
                h[4] = self.post & 0x1F;
                if self.ec & 3 == 1 {
                    // EC 01b: FS and LF in place of the coefficients (the equalization bytes are interpreted by EC)
                    h[2] = (self.fs & 0x3F) | (self.precode_on as u8) << 6 | (self.retimer_ext as u8) << 7;
                    h[3] = self.lf & 0x3F | (self.reject as u8) << 7;
                    h[4] = 0;
                }
            }
            TsKind::Ts2 => {
                h[0] = 0x39;
                let eq0 = (self.req_eq as u8) << 7 | (self.quiesce as u8) << 6 | (self.req_rate & 7) << 3;
                // Symbol 1 is both the Link Number in Recovery.RcvrCfg and Equalization Byte 0 of a TS2 (Table 4-28 pp.423-424); the two share one
                // byte, see `LINK_PAD_1B`: PAD marks a Lane that leaves the Link, otherwise the byte is the EQ request (0 = Link 0, no request)
                h[1] = if self.link == os::PAD && eq0 == 0 { LINK_PAD_1B } else { eq0 };
                h[2] = (self.eq_ts as u8) | (self.ts2_preset & 0xF) << 3 | (self.precode_req as u8) << 1;
            }
            TsKind::Ts0 => {
                h[0] = 0x33;
                let phase01 = self.ec & 3 < 2;
                let nib = |v: u8| dup_nibble(v & 0xF);
                h[1] = nib((self.ec & 3) | (self.reset_eieos as u8) << 2 | (self.use_preset as u8) << 3);
                // bytes 2..4 (symbols 2..4): FS / LF in phases 0 and 1, coefficients in phase 2 (Use Preset clear)
                let (a, b, c) = if phase01 {
                    (self.fs & 0xF, (self.fs >> 4) & 3 | (self.lf & 3) << 2, (self.lf >> 2) & 1 | ((self.lf >> 3) & 7) << 1)
                } else {
                    (self.pre & 0xF, (self.post & 3) | ((self.post >> 2) & 3) << 2, ((self.post >> 4) & 1) | (self.pre2 & 7) << 1)
                };
                h[2] = nib(a);
                h[3] = nib(b);
                h[4] = nib(c);
                h[5] = if phase01 || self.use_preset { nib(self.preset & 0xF) } else { nib(self.cur & 0xF) };
                h[6] = nib(((self.cur >> 4) & 3) | (self.retimer_ext as u8) << 2);
            }
        }
        if self.kind != TsKind::Ts0 {
            // Data Rate Identifier (symbol 5, bit 0 reserved) and Training Control (symbol 6, bits 3:0): Table 4-28 p.425
            h[5] = self.rate_id & 0xFE;
            h[6] = ctl_to_1b(self.ctl);
        }
        let mut o = [0u8; 16];
        for i in 0..8 {
            o[i] = h[i];
            o[8 + i] = h[i];
        }
        o[7] = h[..7].iter().fold(0, |a, b| a ^ b);
        if self.kind == TsKind::Ts0 {
            o[7] = dup_nibble(nib_of(o[7]));
        }
        o[15] = o[7];
        o
    }

    /// Decode the logical bytes of one valid half (`h` = symbols 0..7 after descrambling).
    pub fn from_half_1b(h: &[u8; 8]) -> Option<TsMsg> {
        let parity: u8 = h[..7].iter().fold(0, |a, b| a ^ b);
        let mut m = match h[0] {
            0x1B => TsMsg::new(TsKind::Ts1),
            0x39 => TsMsg::new(TsKind::Ts2),
            0x33 => TsMsg::new(TsKind::Ts0),
            _ => return None,
        };
        if m.kind == TsKind::Ts0 {
            if nib_of(parity) != nib_of(h[7]) {
                return None;
            }
        } else if parity != h[7] {
            return None;
        }
        if m.kind != TsKind::Ts0 {
            m.rate_id = h[5];
            m.ctl = ctl_from_1b(h[6]);
        }
        match m.kind {
            TsKind::Ts1 => {
                m.ec = h[1] & 3;
                m.reset_eieos = h[1] & 4 != 0;
                m.preset = (h[1] >> 3) & 0xF;
                m.use_preset = h[1] & 0x80 != 0;
                m.precode_on = h[2] & 0x40 != 0;
                m.retimer_ext = h[2] & 0x80 != 0;
                if m.ec == 1 {
                    m.fs = h[2] & 0x3F;
                    m.lf = h[3] & 0x3F;
                } else {
                    m.cur = h[2] & 0x3F;
                    m.pre = h[3] & 0xF;
                    m.pre2 = (h[3] >> 4) & 7;
                    m.post = h[4] & 0x1F;
                }
                m.reject = h[3] & 0x80 != 0;
            }
            TsKind::Ts2 => {
                if h[1] == LINK_PAD_1B {
                    m.link = os::PAD;
                } else {
                    m.link = 0;
                    m.req_eq = h[1] & 0x80 != 0;
                    m.quiesce = h[1] & 0x40 != 0;
                    m.req_rate = (h[1] >> 3) & 7;
                }
                m.eq_ts = h[2] & 1 != 0;
                m.ts2_preset = (h[2] >> 3) & 0xF;
                m.precode_req = h[2] & 2 != 0;
            }
            TsKind::Ts0 => {
                let n = |i: usize| nib_of(h[i]);
                m.ec = n(1) & 3;
                m.reset_eieos = n(1) & 4 != 0;
                m.use_preset = n(1) & 8 != 0;
                if m.ec < 2 {
                    m.fs = n(2) | (n(3) & 3) << 4;
                    m.lf = (n(3) >> 2) & 3 | (n(4) & 1) << 2 | ((n(4) >> 1) & 7) << 3;
                    m.preset = n(5);
                } else {
                    m.pre = n(2);
                    m.post = (n(3) & 3) | ((n(3) >> 2) & 3) << 2 | (n(4) & 1) << 4;
                    m.pre2 = (n(4) >> 1) & 7;
                    if m.use_preset {
                        m.preset = n(5);
                    } else {
                        m.cur = n(5) | (n(6) & 3) << 4;
                    }
                }
                m.retimer_ext = n(6) & 4 != 0;
            }
        }
        Some(m)
    }
}

/// Symbol 1 of a 1b/1b TS2 that carries a PAD Link Number (F7h). Table 4-28 (pp.423-424) lists symbol 1 both as "Link Number in
/// Configuration, Hot Reset, or Recovery.RcvrCfg" and as "Equalization Byte 0 in Recovery for TS2" (bit 7 Request Equalization, bit 6 Quiesce
/// Guarantee, bits 5:3 Equalization Request Data Rate, bits 2:0 reserved), and 4.2.7.4.4 (p.503) says a Flit Mode TS2 carries the Link number
/// or PAD (PAD: the Lane leaves the Link in a width change through Configuration). The text extract could not say how both fit one byte;
/// the page images show them as two bullets of the same cell, so the byte is decoded by value (defined here): F7h is PAD (an EQ byte has
/// bits 2:0 clear, never F7h), anything else is the EQ byte and the Link number is the one negotiated (a nominal 0; 4.2.5 p.453 says an exact
/// match is assumed true in 1b/1b states that do not send it).
pub const LINK_PAD_1B: u8 = 0xF7;

/// Training Control, 128b/130b layout (bit 0 Hot Reset, 1 Disable Link, 2 Loopback, 4 Compliance Receive) to the 1b/1b encoding of
/// symbol 6 bits 3:0 (Table 4-28 p.425: 0001b Hot Reset, 0010b Disable, 0100b Loopback, 1000b Compliance Receive, 1100b both).
pub fn ctl_to_1b(ctl: u8) -> u8 {
    (ctl & 7) | (ctl >> 4 & 1) << 3
}

/// The inverse of [`ctl_to_1b`] (reserved codes are dropped).
pub fn ctl_from_1b(b: u8) -> u8 {
    (b & 7) | (b >> 3 & 1) << 4
}

/// A 4-bit value `n` placed in the odd bit positions 1, 3, 5, 7 with each even bit below repeating it (TS0 half scrambling).
pub fn dup_nibble(n: u8) -> u8 {
    let mut b = 0;
    for k in 0..4 {
        if n >> k & 1 != 0 {
            b |= 3 << (2 * k);
        }
    }
    b
}

/// The four data bits of a half-scrambled byte (odd positions).
pub fn nib_of(b: u8) -> u8 {
    (0..4).fold(0, |a, k| a | (b >> (2 * k + 1) & 1) << k)
}

fn modts_syms(t: &TsMsg, m: &ModTs) -> [u16; 16] {
    let id = if t.kind == TsKind::Ts2 { D5_2 } else { D10_2 };
    let mut s = [id; 16];
    s[0] = K_COM;
    let p = |x: u8| if x == os::PAD { K_PAD } else { x as u16 };
    s[1] = p(t.link);
    s[2] = p(t.lane);
    s[3] = t.n_fts as u16;
    s[4] = t.rate_id as u16;
    s[5] = t.ctl as u16;
    let v = (m.usage as u16 & 7) | (m.info1 << 3);
    s[8] = v & 0xFF;
    s[9] = v >> 8;
    s[10] = m.vendor & 0xFF;
    s[11] = m.vendor >> 8;
    for i in 0..3 {
        s[12 + i] = m.info2[i] as u16;
    }
    s[15] = (4..15).fold(0u16, |a, i| a ^ s[i]);
    s
}

fn modts_parse(s: &[u16; 16], ts2: bool) -> Option<TsMsg> {
    let un = |x: u16| if x == K_PAD { os::PAD } else { x as u8 };
    let mut m = TsMsg::new(if ts2 { TsKind::Ts2 } else { TsKind::Ts1 });
    m.link = un(s[1]);
    m.lane = un(s[2]);
    m.n_fts = s[3] as u8;
    m.rate_id = s[4] as u8;
    m.ctl = s[5] as u8;
    let v = s[8] | s[9] << 8;
    m.modts = Some(ModTs { usage: (v & 7) as u8, info1: v >> 3, vendor: s[10] | s[11] << 8, info2: [s[12] as u8, s[13] as u8, s[14] as u8] });
    Some(m)
}

impl TsMsg {
    /// A Modified TS1/TS2 (Table 4-27): symbols 6, 7 carry the identifier like a standard TS and symbols 8..14 the fields, so a
    /// receiver tells it from a standard TS by Enhanced Link Behavior Control = 11b (`ctl` bits 7:6) and the parity of symbol 15.
    pub fn with_modts(mut self, m: ModTs) -> TsMsg {
        self.modts = Some(m);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eq_ts1() -> TsMsg {
        let mut m = TsMsg::new(TsKind::Ts1);
        m.link = 3;
        m.lane = 5;
        m.n_fts = 0x40;
        m.rate_id = 0x1E;
        m.ec = 2;
        m.preset = 7;
        m.use_preset = true;
        m.pre = 9;
        m.cur = 0x21;
        m.post = 5;
        m.reject = true;
        m.precode_on = true;
        m
    }

    #[test]
    fn ts1_128_round_trip_and_field_positions() {
        let m = eq_ts1();
        let s = m.syms_128();
        // Table 4-25: symbol 6 = EC | reset << 2 | preset << 3 | use << 7, symbol 7 bit 6 = Transmitter Precoding On
        assert_eq!(s[6], 2 | 7 << 3 | 0x80);
        assert_eq!(s[7] & 0x40, 0x40);
        assert_eq!(s[9] & 0x40, 0x40, "reject bit");
        let back = TsMsg::from_syms_128(&s).unwrap();
        assert_eq!(back, m);
        // EC 01b carries FS / LF in symbols 7 and 8
        let mut f = TsMsg::new(TsKind::Ts1);
        f.ec = 1;
        f.fs = 0x3F;
        f.lf = 0x14;
        let s = f.syms_128();
        assert_eq!((s[7] & 0x3F, s[8] & 0x3F), (0x3F, 0x14));
        assert_eq!(TsMsg::from_syms_128(&s).unwrap(), f);
    }

    #[test]
    fn ts2_requests_round_trip() {
        let mut m = TsMsg::new(TsKind::Ts2);
        m.link = 0;
        m.lane = 1;
        m.rate_id = 0x1E | 0x80;
        m.req_eq = true;
        m.req_rate = 2;
        m.quiesce = true;
        m.eq_ts = true;
        m.ts2_preset = 5;
        m.precode_req = true;
        let s = m.syms_128();
        assert_eq!(s[6], 0x80 | 0x40 | 2 << 4);
        assert_eq!(s[7], 0x80 | 5 << 3 | 1);
        assert_eq!(TsMsg::from_syms_128(&s).unwrap(), m);
        // a standard TS2 keeps the identifier in symbol 7
        let mut std = m;
        std.eq_ts = false;
        std.ts2_preset = 0;
        std.precode_req = false;
        assert_eq!(std.syms_128()[7], 0x45);
    }

    #[test]
    fn ts_8b10b_round_trip_and_modified_ts() {
        let mut m = TsMsg::new(TsKind::Ts2);
        m.link = 1;
        m.rate_id = 0x0E;
        m.eq_ts = true;
        m.ts2_preset = 4;
        m.ts2_hint = 2;
        let s = m.syms_8b10b();
        assert_eq!(s[6], 0x80 | 4 << 3 | 2);
        assert_eq!(TsMsg::from_syms_8b10b(&s).unwrap(), m);
        let mut t = TsMsg::new(TsKind::Ts1);
        t.ctl = 0xC0;
        t.rate_id = 0x3E;
        let t = t.with_modts(ModTs { usage: 2, info1: 0x1AB, vendor: 0x1234, info2: [1, 2, 3] });
        let s = t.syms_8b10b();
        assert_eq!(s[15], (4..15).fold(0u16, |a, i| a ^ s[i]));
        assert_eq!(TsMsg::from_syms_8b10b(&s).unwrap(), t);
    }

    #[test]
    fn ts_1b1b_carries_rate_identifier_training_control_and_the_ts2_link_number() {
        for kind in [TsKind::Ts1, TsKind::Ts2] {
            let mut t = TsMsg::new(kind);
            t.rate_id = 0x2E | RATE_SC;
            t.ctl = 0b01_0100 | 1; // Loopback + Hot Reset + Compliance Receive in the 128b layout
            t.link = 0;
            let b = t.bytes_1b();
            assert_eq!((b[5], b[6], b[13], b[14]), (0xAE, 0b1101, 0xAE, 0b1101));
            let g = TsMsg::from_half_1b(&b[..8].try_into().unwrap()).unwrap();
            assert_eq!((g.rate_id, g.ctl), (0xAE, 0b01_0101));
        }
        // TS2 symbol 1: PAD, a request, or Link 0 without a request
        let mut t = TsMsg::new(TsKind::Ts2);
        t.rate_id = 0x2E;
        assert_eq!(t.bytes_1b()[1], LINK_PAD_1B);
        assert_eq!(TsMsg::from_half_1b(&t.bytes_1b()[..8].try_into().unwrap()).unwrap().link, os::PAD);
        t.link = 0;
        assert_eq!(t.bytes_1b()[1], 0);
        assert_eq!(TsMsg::from_half_1b(&t.bytes_1b()[..8].try_into().unwrap()).unwrap().link, 0);
        t.req_eq = true;
        t.req_rate = 2;
        t.link = os::PAD;
        let g = TsMsg::from_half_1b(&t.bytes_1b()[..8].try_into().unwrap()).unwrap();
        assert_eq!((g.req_eq, g.req_rate, g.link), (true, 2, 0), "a request wins the shared byte");
    }

    const RATE_SC: u8 = 0x80;

    #[test]
    fn ts_1b1b_round_trip_for_ts0_ts1_ts2() {
        let mut a = eq_ts1();
        a.pre2 = 3;
        a.link = os::PAD;
        a.lane = os::PAD;
        a.n_fts = 0;
        a.rate_id = 0;
        let b = a.bytes_1b();
        assert_eq!(b[..8], b[8..15].iter().copied().chain([b[15]]).take(8).collect::<Vec<_>>()[..]);
        let h: [u8; 8] = b[..8].try_into().unwrap();
        let got = TsMsg::from_half_1b(&h).unwrap();
        assert_eq!((got.ec, got.preset, got.cur, got.pre, got.pre2, got.post, got.reject, got.precode_on), (2, 7, 0x21, 9, 3, 5, true, true));
        // TS0: every data bit in an odd position, the even bit repeats it, phase 0/1 carry FS / LF
        let mut z = TsMsg::new(TsKind::Ts0);
        z.ec = 1;
        z.fs = 0x2B;
        z.lf = 0x15;
        z.preset = 6;
        let b = z.bytes_1b();
        for &x in &b {
            if x != 0x33 {
                for k in 0..4 {
                    assert_eq!(x >> (2 * k) & 1, x >> (2 * k + 1) & 1, "byte {x:02x}");
                }
            }
        }
        let g = TsMsg::from_half_1b(&b[..8].try_into().unwrap()).unwrap();
        assert_eq!((g.kind, g.ec, g.fs, g.lf, g.preset), (TsKind::Ts0, 1, 0x2B, 0x15, 6));
        let mut p = TsMsg::new(TsKind::Ts0);
        p.ec = 2;
        p.use_preset = false;
        p.pre = 0xA;
        p.post = 0x13;
        p.pre2 = 5;
        p.cur = 0x2C;
        let g = TsMsg::from_half_1b(&p.bytes_1b()[..8].try_into().unwrap()).unwrap();
        assert_eq!((g.ec, g.pre, g.post, g.pre2, g.cur), (2, 0xA, 0x13, 5, 0x2C));
        let mut s = TsMsg::new(TsKind::Ts2);
        s.req_eq = true;
        s.req_rate = 3;
        s.eq_ts = true;
        s.ts2_preset = 9;
        let g = TsMsg::from_half_1b(&s.bytes_1b()[..8].try_into().unwrap()).unwrap();
        assert_eq!((g.req_eq, g.req_rate, g.eq_ts, g.ts2_preset), (true, 3, true, 9));
    }
}
