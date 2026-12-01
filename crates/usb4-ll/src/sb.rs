// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB4 Sideband Channel (USB4 4.1): the 10-bit Start/Stop Symbol encoding, LT / ELT / AT / RT Transactions, the DLE stuffing and 16-bit CRC, the receive
//! state machine of Figure 4-4 / Table 4-14 and the SB Register Space with the processing of Table 4-17 (registers 0 .. 18 of Tables 4-18 / 4-20 .. 4-23).

pub const DLE: u8 = 0xFE;
pub const ETX: u8 = 0x40;
/// A Transaction carries at most 66 Data Symbols (AT, Addressed RT); the receiver's `Max Transaction Size` is 69 Symbols (STX + 66 + 2 CRC), 5 for a Broadcast RT.
pub const MAX_DATA: usize = 66;
pub const MAX_TXN_ADDRESSED: usize = 69;
pub const MAX_TXN_BROADCAST: usize = 5;

/// CRC-16 of the Sideband Channel: width 16, poly 8005h, init FFFFh, RefIn / RefOut true, XorOut 0 (USB4 4.1.1.2.5); the result of the App. A.3 examples
/// (A6h A1h and 27h 88h) fixes the bit order to reflected processing (bit 0 of each Symbol first).
pub fn crc16(data: &[u8]) -> u16 {
    let mut c = 0xFFFFu16;
    for &b in data {
        c ^= b as u16;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xA001 } else { c >> 1 };
        }
    }
    c
}

/// LT Transaction types (Table 4-3 LSESymbol).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LtKind {
    Fall = 0,
    Resume = 2,
    LrOff = 3,
    SwitchRx2Tx = 4,
    SwitchAck = 7,
}

impl LtKind {
    pub fn from_bits(b: u8) -> Option<LtKind> {
        Some(match b {
            0 => LtKind::Fall,
            2 => LtKind::Resume,
            3 => LtKind::LrOff,
            4 => LtKind::SwitchRx2Tx,
            7 => LtKind::SwitchAck,
            _ => return None,
        })
    }
}

/// ELT types (Table 4-5 ELTtype).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EltKind {
    OpDone = 0,
    Recovery = 2,
}

/// The LSE Symbol of an LT Transaction (Table 4-3): [2:0] type, [3] ELT = 0, [5] lane, [7:6] = 10b.
pub fn lse(kind: LtKind, lane: u8) -> u8 {
    0x80 | ((lane & 1) << 5) | kind as u8
}

/// The ELSE Symbol of an ELT Transaction (Table 4-5): [3] ELT = 1, [5:4] type, [7:6] = 10b.
pub fn else_sym(kind: EltKind) -> u8 {
    0x80 | 0x08 | ((kind as u8) << 4)
}

/// The STX of an AT Command / Response (Table 4-7): CmdNotResp, Recipient = 1, the rest 0, StartAT = 00b.
pub fn stx_at(cmd: bool) -> u8 {
    0x04 | cmd as u8
}

/// The STX of a Broadcast RT Transaction (Table 4-9): StartRT 01b, Broadcast 1, Index 0, CmdNotResp 1.
pub const STX_RT_BROADCAST: u8 = 0x40 | 0x20 | 0x01;

/// The STX of an Addressed RT Transaction (Table 4-13).
pub fn stx_rt(index: u8, cmd: bool) -> u8 {
    0x40 | ((index & 0xF) << 1) | cmd as u8
}

/// A decoded Transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Txn {
    /// LT with the LSE value.
    Lt { lse: u8 },
    Elt { els: u8 },
    /// AT Command / Response: `stx` and `data` (REG, LEN/WnR, ... exactly as sent, DLE stuffing removed).
    At { stx: u8, data: Vec<u8> },
    /// RT (Broadcast when `stx` bit 5 is set).
    Rt { stx: u8, data: Vec<u8> },
}

impl Txn {
    pub fn lt(kind: LtKind, lane: u8) -> Txn {
        Txn::Lt { lse: lse(kind, lane) }
    }
    pub fn elt(kind: EltKind) -> Txn {
        Txn::Elt { els: else_sym(kind) }
    }
    pub fn at_read(reg: u8, len: u8) -> Txn {
        Txn::At { stx: stx_at(true), data: vec![reg, len & 0x7F] }
    }
    pub fn at_write(reg: u8, bytes: &[u8]) -> Txn {
        let mut d = vec![reg, 0x80 | bytes.len() as u8];
        d.extend_from_slice(bytes);
        Txn::At { stx: stx_at(true), data: d }
    }
    pub fn rt_broadcast(b2: u8, b3: u8) -> Txn {
        Txn::Rt { stx: STX_RT_BROADCAST, data: vec![b2, b3] }
    }
    pub fn rt_read(index: u8, reg: u8, len: u8) -> Txn {
        Txn::Rt { stx: stx_rt(index, true), data: vec![reg, len & 0x7F] }
    }
    pub fn rt_write(index: u8, reg: u8, bytes: &[u8]) -> Txn {
        let mut d = vec![reg, 0x80 | bytes.len() as u8];
        d.extend_from_slice(bytes);
        Txn::Rt { stx: stx_rt(index, true), data: d }
    }

    /// The Symbols as sent: DLE, STX, data (a Symbol equal to DLE is preceded by an extra DLE), LCRC, HCRC (also stuffed), DLE, ETX; or DLE, LSE, ~LSE.
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Txn::Lt { lse } => vec![DLE, *lse, !*lse],
            Txn::Elt { els } => vec![DLE, *els, !*els],
            Txn::At { stx, data } | Txn::Rt { stx, data } => {
                let mut crcin = vec![*stx];
                crcin.extend_from_slice(data);
                let c = crc16(&crcin);
                let mut v = vec![DLE, *stx];
                for &b in data.iter().chain([(c & 0xFF) as u8, (c >> 8) as u8].iter()) {
                    if b == DLE {
                        v.push(DLE);
                    }
                    v.push(b);
                }
                v.extend([DLE, ETX]);
                v
            }
        }
    }
}

/// What the receive state machine reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RxEvent {
    /// A complete LT / ELT whose CLSE / CELSE is the complement.
    Txn(Txn),
    /// LT / ELT whose complement Symbol did not match: dropped (4.1.1.2.1).
    BadComplement,
    /// AT / RT with a CRC that does not match, or with no data: ignored and discarded (4.1.1.2.5).
    BadCrc,
    /// Symbols discarded (overlong, unrecognised).
    Discard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Idle,
    Dle1,
    Lt,
    AtRt,
    Dle2,
}

/// The Sideband Channel receive Transaction state machine (Figure 4-4, Table 4-14).
#[derive(Clone, Debug)]
pub struct SbRx {
    st: St,
    stored: Vec<u8>, // LSE / ELSE (len 1) or STX + Symbols
    count: usize,
}

impl SbRx {
    pub fn new() -> SbRx {
        SbRx { st: St::Idle, stored: Vec::new(), count: 0 }
    }

    /// Whether a Transaction is open (Symbols received after a DLE and not yet complete).
    pub fn in_txn(&self) -> bool {
        self.st != St::Idle
    }

    fn max(&self) -> usize {
        if self.stored.first().map_or(false, |&s| s & 0xE0 == 0x60) { MAX_TXN_BROADCAST } else { MAX_TXN_ADDRESSED }
    }

    fn start_atrt(&mut self, stx: u8) {
        self.stored.clear();
        self.stored.push(stx);
        self.count = 1;
        self.st = St::AtRt;
    }

    fn finish(&mut self) -> RxEvent {
        let stx = self.stored[0];
        let n = self.stored.len();
        self.st = St::Idle;
        // a Transaction with no data and no CRC field is ignored (4.1.1.2.5)
        if n < 3 {
            return RxEvent::BadCrc;
        }
        let body = &self.stored[..n - 2];
        let got = self.stored[n - 2] as u16 | ((self.stored[n - 1] as u16) << 8);
        if crc16(body) != got {
            return RxEvent::BadCrc;
        }
        let data = self.stored[1..n - 2].to_vec();
        if stx & 0xC0 == 0 { RxEvent::Txn(Txn::At { stx, data }) } else { RxEvent::Txn(Txn::Rt { stx, data }) }
    }

    /// Feed one received Symbol.
    pub fn push(&mut self, b: u8) -> Option<RxEvent> {
        let is_stx = |b: u8| b & 0xC0 == 0x00 || b & 0xC0 == 0x40;
        match self.st {
            St::Idle => {
                if b == DLE {
                    self.st = St::Dle1;
                }
                None
            }
            St::Dle1 => {
                if b == DLE {
                    None // extra leading DLE Symbols are discarded (4.1.1.2.5)
                } else if b & 0xC0 == 0x80 {
                    self.stored.clear();
                    self.stored.push(b);
                    self.st = St::Lt;
                    None
                } else if is_stx(b) {
                    self.start_atrt(b);
                    None
                } else {
                    self.st = St::Idle;
                    None
                }
            }
            St::Lt => {
                if b == DLE {
                    self.st = St::Dle1;
                    return Some(RxEvent::Discard);
                }
                self.st = St::Idle;
                let l = self.stored[0];
                if b == !l {
                    if l & 0x08 != 0 { Some(RxEvent::Txn(Txn::Elt { els: l })) } else { Some(RxEvent::Txn(Txn::Lt { lse: l })) }
                } else {
                    Some(RxEvent::BadComplement)
                }
            }
            St::AtRt => {
                if b == DLE {
                    self.st = St::Dle2;
                    None
                } else if self.count < self.max() {
                    self.stored.push(b);
                    self.count += 1;
                    None
                } else {
                    self.st = St::Idle;
                    self.stored.clear();
                    Some(RxEvent::Discard)
                }
            }
            St::Dle2 => {
                if b == DLE && self.count < self.max() {
                    self.stored.push(DLE);
                    self.count += 1;
                    self.st = St::AtRt;
                    None
                } else if b == ETX {
                    Some(self.finish())
                } else if is_stx(b) {
                    self.start_atrt(b);
                    None
                } else {
                    self.st = St::Idle;
                    self.stored.clear();
                    Some(RxEvent::Discard)
                }
            }
        }
    }
}

// ---- SB register space -------------------------------------------------------------------------------------------------------------------------------

/// Size in bytes of a defined SB register (Table 4-18), `None` for an undefined one. Vendor-specific registers (16, 17, 19 .. 127) are modelled as undefined
/// (a Router may add its own; the Logical Layer defines none).
pub fn reg_size(r: u8) -> Option<usize> {
    Some(match r {
        0 | 1 | 5 | 7 | 8 | 9 | 13 | 14 | 15 => 4,
        6 => 54,
        12 => 3,
        18 => 64,
        _ => return None,
    })
}

/// Link Configuration register (12) bits (Table 4-20).
pub mod lc {
    pub const EN_DEC_L0: u32 = 1 << 0;
    pub const EN_DEC_L1: u32 = 1 << 1;
    pub const ASYM_DEC_TX: u32 = 1 << 2;
    pub const ASYM_DEC_RX: u32 = 1 << 3;
    pub const EN_REQ_L0: u32 = 1 << 8;
    pub const EN_REQ_L1: u32 = 1 << 9;
    pub const BONDING: u32 = 1 << 12;
    pub const GEN3: u32 = 1 << 13;
    pub const RSFEC_G2: u32 = 1 << 14;
    pub const RSFEC_G3: u32 = 1 << 15;
    pub const SB_SUPPORT: u32 = 1 << 16;
    pub const TBT3: u32 = 1 << 17;
    pub const GEN4: u32 = 1 << 18;
    pub const ASYM3TX: u32 = 1 << 19;
    pub const ASYM3RX: u32 = 1 << 20;
    pub const REQ_ASYM_TX: u32 = 1 << 21;
    pub const REQ_ASYM_RX: u32 = 1 << 22;
}

/// The asymmetric mapping in force for the Gen 4 TxFFE register (Table 4-21).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Map14 {
    Symmetric,
    ThreeRx,
    ThreeTx,
}

/// Outcome of processing one AT / RT Command (Table 4-17).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    /// Response data symbols: REG, LEN|WnR<<7, RESPONSE_DATA...
    pub data: Vec<u8>,
}

/// The SB Register Space of one USB4 Port.
#[derive(Clone, Debug)]
pub struct SbRegs {
    mem: Vec<Vec<u8>>, // by register number, empty = undefined
    /// Per-byte write masks (bits that are RW).
    wmask: Vec<Vec<u8>>,
    pub map14: Map14,
}

impl SbRegs {
    pub fn new(vendor: u16, product: u16, link_cfg: u32) -> SbRegs {
        let mut mem = vec![Vec::new(); 128];
        let mut wmask = vec![Vec::new(); 128];
        for r in 0..128u8 {
            if let Some(n) = reg_size(r) {
                mem[r as usize] = vec![0u8; n];
                wmask[r as usize] = vec![0u8; n];
            }
        }
        for r in [6usize, 8, 9, 18] {
            wmask[r] = vec![0xFF; mem[r].len()];
        }
        wmask[7] = vec![0xFF; 4];
        wmask[5] = vec![0xF0, 0xFF, 0xFF, 0xFF]; // byte 0 bits 5:4 and 7:6 (ESRS) are RW; the rest RO
        mem[0][..2].copy_from_slice(&vendor.to_le_bytes());
        mem[1][..2].copy_from_slice(&product.to_le_bytes());
        mem[12].copy_from_slice(&link_cfg.to_le_bytes()[..3]);
        wmask[14] = vec![0xBF, 0xBF, 0xFF, 0xFF]; // symmetric mapping: Rx 0, Rx 1 (bit 6 reserved RO), Tx 0, Tx 1
        SbRegs { mem, wmask, map14: Map14::Symmetric }
    }

    pub fn read(&self, r: u8) -> Option<&[u8]> {
        self.mem.get(r as usize).filter(|v| !v.is_empty()).map(|v| v.as_slice())
    }

    pub fn link_cfg(&self) -> u32 {
        let m = &self.mem[12];
        m[0] as u32 | (m[1] as u32) << 8 | (m[2] as u32) << 16
    }

    pub fn set_link_cfg(&mut self, v: u32) {
        self.mem[12].copy_from_slice(&v.to_le_bytes()[..3]);
    }

    /// Local (non-AT) update of a register byte, used by the Logical Layer for its own status bytes.
    pub fn set_byte(&mut self, r: u8, i: usize, v: u8) {
        self.mem[r as usize][i] = v;
    }

    /// Switch the Gen 4 TxFFE register mapping (Table 4-21, 4.2.2.5): the new bytes take their default values (4.1.1.3.3.1).
    pub fn set_map14(&mut self, m: Map14) {
        if m != self.map14 {
            self.map14 = m;
            self.mem[14] = vec![0u8; 4];
            let rx = 0xBFu8;
            self.wmask[14] = match m {
                Map14::Symmetric => vec![rx, rx, 0xFF, 0xFF],
                Map14::ThreeRx => vec![rx, 0xFF, 0xFF, 0xFF],
                Map14::ThreeTx => vec![rx, rx, rx, 0xFF],
            };
        }
    }

    /// Process an AT / Addressed RT Command's data Symbols (Table 4-17, in the order listed) and return the Response data Symbols.
    pub fn process(&mut self, d: &[u8]) -> Response {
        let resp = |reg: u8, len: u8, wnr: bool, extra: &[u8]| {
            let mut v = vec![reg, (len & 0x7F) | ((wnr as u8) << 7)];
            v.extend_from_slice(extra);
            Response { data: v }
        };
        // "Operation with a single Data Symbol": a response with no RESPONSE_DATA and no LEN (reported as LEN 0, WnR 0)
        if d.len() < 2 {
            return Response { data: vec![d.first().copied().unwrap_or(0)] };
        }
        let (reg, len, wnr) = (d[0], (d[1] & 0x7F) as usize, d[1] & 0x80 != 0);
        if !wnr {
            // read
            let Some(m) = self.read(reg) else { return resp(reg, 0, false, &[]) };
            if d.len() > 2 {
                return resp(reg, 0, false, &[]);
            }
            let n = len.min(m.len());
            let out = m[..n].to_vec();
            return resp(reg, n as u8, false, &out);
        }
        // write
        let payload = &d[2..];
        let Some(size) = reg_size(reg) else { return resp(reg, 0, true, &[1]) };
        let all_ro = self.wmask[reg as usize].iter().all(|&m| m == 0);
        if payload.len() != len || all_ro || len > size {
            return resp(reg, 0, true, &[1]);
        }
        for (i, &b) in payload.iter().enumerate() {
            let m = self.wmask[reg as usize][i];
            let cur = self.mem[reg as usize][i];
            self.mem[reg as usize][i] = (cur & !m) | (b & m);
        }
        resp(reg, size as u8, true, &[0])
    }
}
