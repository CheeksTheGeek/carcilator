// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command decode (JESD79-5 2020 Jul 4.1 Table 241) and the encoders the bench and the reference controller use.
//! A frame is the 14 CA bits of one CK cycle (bit i = CAi). Two-cycle commands have a first and a second frame.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BankAddr {
    pub bg: u8,
    pub ba: u8,
}

/// Burst selector from CA5 (`BL*`): `Default` = BL16, `Alt` = the MR0[1:0] alternate (BC8 OTF / BL32 OTF).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlSel {
    Default,
    Alt,
}

/// First-cycle decode (everything the first frame carries).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum First {
    Act { bank: BankAddr, row_lo: u32 },
    Wr { bank: BankAddr, bl: BlSel },
    Rd { bank: BankAddr, bl: BlSel },
    Wrp { bank: BankAddr },
    Mrw { ma: u8 },
    Mrr { ma: u8 },
    Rfu2,
    VrefCa { op: u8 },
    VrefCs { op: u8 },
    RefAb { rir: bool, rm: bool },
    RfmAb,
    RefSb { ba: u8, rir: bool, rm: bool },
    RfmSb { ba: u8 },
    PreAb,
    PreSb { ba: u8 },
    PrePb { bank: BankAddr },
    Sre,
    Sref,
    Pde { odt_persist: bool },
    Mpc { op: u8 },
    Nop,
    Rfu1,
}

impl First {
    pub fn two_cycle(&self) -> bool {
        matches!(self, First::Act { .. } | First::Wr { .. } | First::Rd { .. } | First::Wrp { .. } | First::Mrw { .. } | First::Mrr { .. } | First::Rfu2)
    }
}

fn b(f: u16, i: u32) -> bool {
    (f >> i) & 1 == 1
}
fn f(f_: u16, lo: u32, n: u32) -> u32 {
    ((f_ >> lo) as u32) & ((1 << n) - 1)
}

pub fn decode_first(fr: u16) -> First {
    let bank = |bg_lo: u32| BankAddr { bg: f(fr, bg_lo, 3) as u8, ba: f(fr, bg_lo - 2, 2) as u8 };
    if !b(fr, 0) {
        // ACT: CA0 = L (CA1 = L); R0..R3 on CA2..CA5, BA on CA6..7, BG on CA8..10.
        return First::Act { bank: bank(8), row_lo: f(fr, 2, 4) };
    }
    // v = CA2 CA3 CA4 with CA2 as the most significant bit.
    let v = (f(fr, 2, 1) << 2) | (f(fr, 3, 1) << 1) | f(fr, 4, 1);
    if !b(fr, 1) {
        return match v {
            2 if b(fr, 5) => First::Wrp { bank: bank(8) },
            4 => First::Mrw { ma: f(fr, 5, 8) as u8 },
            5 => First::Mrr { ma: f(fr, 5, 8) as u8 },
            6 => First::Wr { bank: bank(8), bl: if b(fr, 5) { BlSel::Default } else { BlSel::Alt } },
            7 => First::Rd { bank: bank(8), bl: if b(fr, 5) { BlSel::Default } else { BlSel::Alt } },
            _ => First::Rfu2,
        };
    }
    match v {
        0 => {
            let op = f(fr, 5, 7) as u8;
            if b(fr, 12) { First::VrefCs { op } } else { First::VrefCa { op } }
        }
        1 => {
            let rir = b(fr, 8);
            let rm = b(fr, 9);
            let sb = b(fr, 10);
            let ba = f(fr, 6, 2) as u8;
            match (sb, rm) {
                (false, true) => First::RefAb { rir, rm },
                (false, false) => First::RfmAb,
                (true, true) => First::RefSb { ba, rir, rm },
                (true, false) => First::RfmSb { ba },
            }
        }
        2 => {
            if b(fr, 10) { First::PreSb { ba: f(fr, 6, 2) as u8 } } else { First::PreAb }
        }
        3 => First::PrePb { bank: bank(8) },
        4 => First::Rfu1,
        5 => {
            if b(fr, 10) {
                First::Pde { odt_persist: !b(fr, 11) }
            } else if b(fr, 9) {
                First::Sre
            } else {
                First::Sref
            }
        }
        6 => First::Mpc { op: f(fr, 5, 8) as u8 },
        _ => First::Nop,
    }
}

/// Second-cycle fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Second {
    pub raw: u16,
}

impl Second {
    /// ACT: R4..R17 on CA0..CA13.
    pub fn row_hi(&self) -> u32 {
        (self.raw & 0x3fff) as u32
    }
    /// WR/WRA/WRP: C3..C10 on CA1..CA8 (returned as the column address with C0..C2 = 0).
    pub fn wr_col(&self) -> u32 {
        f(self.raw, 1, 8) << 3
    }
    /// RD/RDA: C2..C10 on CA0..CA8.
    pub fn rd_col(&self) -> u32 {
        f(self.raw, 0, 9) << 2
    }
    /// CA10: for WR/RD it is H without auto-precharge; for WRA/RDA it is AP = L.
    pub fn ap(&self) -> bool {
        !b(self.raw, 10)
    }
    /// WR CA11 = WR_Partial; L = partial write.
    pub fn partial(&self) -> bool {
        !b(self.raw, 11)
    }
    /// WRP/WRPA CA11 must be H.
    pub fn wrp_marker(&self) -> bool {
        b(self.raw, 11)
    }
    /// MRW opcode OP[7:0] on CA0..CA7.
    pub fn mrw_op(&self) -> u8 {
        f(self.raw, 0, 8) as u8
    }
    /// MRW CW (CA10): L executes.
    pub fn cw(&self) -> bool {
        b(self.raw, 10)
    }
    /// MRR CA0:1 = L:L.
    pub fn mrr_ok(&self) -> bool {
        f(self.raw, 0, 2) == 0
    }
}

// ----------------------------------------------------------------- encoders
fn put(v: u32, lo: u32) -> u16 {
    (v << lo) as u16
}

pub fn enc_act(bank: BankAddr, row: u32) -> (u16, u16) {
    let c1 = put(0, 0) | put(row & 0xf, 2) | put(bank.ba as u32, 6) | put(bank.bg as u32, 8);
    let c2 = ((row >> 4) & 0x3fff) as u16;
    (c1, c2)
}

fn pre2(code: u32) -> u16 {
    // CA0 = H, CA1 = L (two-cycle) or H (one-cycle), CA2..CA4 = code with CA2 the MSB.
    put(1, 0) | put((code >> 2) & 1, 2) | put((code >> 1) & 1, 3) | put(code & 1, 4)
}

pub fn enc_wr(bank: BankAddr, col: u32, ap: bool, alt_bl: bool, partial: bool) -> (u16, u16) {
    let c1 = pre2(6) | put(!alt_bl as u32, 5) | put(bank.ba as u32, 6) | put(bank.bg as u32, 8);
    let c2 = put((col >> 3) & 0xff, 1) | put(!ap as u32, 10) | put(!partial as u32, 11);
    (c1, c2)
}

pub fn enc_rd(bank: BankAddr, col: u32, ap: bool, alt_bl: bool) -> (u16, u16) {
    let c1 = pre2(7) | put(!alt_bl as u32, 5) | put(bank.ba as u32, 6) | put(bank.bg as u32, 8);
    let c2 = put((col >> 2) & 0x1ff, 0) | put(!ap as u32, 10);
    (c1, c2)
}

pub fn enc_wrp(bank: BankAddr, col: u32, ap: bool) -> (u16, u16) {
    let c1 = pre2(2) | put(1, 5) | put(bank.ba as u32, 6) | put(bank.bg as u32, 8);
    let c2 = put((col >> 3) & 0xff, 1) | put(!ap as u32, 10) | put(1, 11);
    (c1, c2)
}

pub fn enc_mrw(ma: u8, op: u8, cw: bool) -> (u16, u16) {
    (pre2(4) | put(ma as u32, 5), put(op as u32, 0) | put(cw as u32, 10))
}

pub fn enc_mrr(ma: u8) -> (u16, u16) {
    (pre2(5) | put(ma as u32, 5), 0)
}

fn one(code: u32) -> u16 {
    put(1, 0) | put(1, 1) | put((code >> 2) & 1, 2) | put((code >> 1) & 1, 3) | put(code & 1, 4)
}

pub fn enc_mpc(op: u8) -> u16 {
    one(6) | put(op as u32, 5)
}
pub fn enc_nop() -> u16 {
    one(7)
}
pub fn enc_vref_ca(op: u8) -> u16 {
    one(0) | put((op & 0x7f) as u32, 5)
}
pub fn enc_vref_cs(op: u8) -> u16 {
    one(0) | put((op & 0x7f) as u32, 5) | put(1, 12)
}
pub fn enc_refab(rir: bool, rm: bool) -> u16 {
    one(1) | put(rir as u32, 8) | put(rm as u32, 9)
}
pub fn enc_refsb(ba: u8, rir: bool, rm: bool) -> u16 {
    one(1) | put(ba as u32, 6) | put(rir as u32, 8) | put(rm as u32, 9) | put(1, 10)
}
pub fn enc_rfmab() -> u16 {
    one(1)
}
/// RFMsb (Table 377): CA9 = L (RFM), CA10 = H (same bank), BA on CA6/CA7.
pub fn enc_rfmsb(ba: u8) -> u16 {
    one(1) | put(ba as u32, 6) | put(1, 10)
}
pub fn enc_preab() -> u16 {
    one(2)
}
pub fn enc_presb(ba: u8) -> u16 {
    one(2) | put(ba as u32, 6) | put(1, 10)
}
pub fn enc_prepb(bank: BankAddr) -> u16 {
    one(3) | put(bank.ba as u32, 6) | put(bank.bg as u32, 8)
}
pub fn enc_sre() -> u16 {
    one(5) | put(1, 9)
}
pub fn enc_sref() -> u16 {
    one(5)
}
pub fn enc_pde(odt_persist: bool) -> u16 {
    one(5) | put(1, 10) | put(!odt_persist as u32, 11)
}

/// MPC opcodes of Table 290.
pub mod mpc {
    pub const EXIT_CSTM: u8 = 0x00;
    pub const ENTER_CSTM: u8 = 0x01;
    pub const DLL_RESET: u8 = 0x02;
    pub const ENTER_CATM: u8 = 0x03;
    pub const ZQ_LATCH: u8 = 0x04;
    pub const ZQ_START: u8 = 0x05;
    pub const STOP_OSC: u8 = 0x06;
    pub const START_OSC: u8 = 0x07;
    pub const SET_2N: u8 = 0x08;
    pub const SET_1N: u8 = 0x09;
    pub const EXIT_PDA_ENUM: u8 = 0x0a;
    pub const ENTER_PDA_ENUM: u8 = 0x0b;
    pub const MANUAL_ECS: u8 = 0x0c;
    pub const APPLY_VREF: u8 = 0x1f;
    pub const PDA_ENUM_ID: u8 = 0x60;
    pub const PDA_SELECT_ID: u8 = 0x70;
    pub const CFG_TCCD: u8 = 0x80;
}
