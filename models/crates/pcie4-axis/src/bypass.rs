// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The receive path of the Intel R-tile / P-tile Hard IP in TL / TLP Bypass mode (R-tile guide 683501 3.3 and Appendix D, P-tile guide 683059 3.3 and Appendix D): which of the
//! TLPs that arrive from the link the IP hands to the application and which it does not, the ECRC option, and what it does with a malformed TLP. Pure functions of a received TLP;
//! the shells (`ptile_carc::bp`) apply them and the protocol checkers (`ptile-axis`, `rtile-axis`) recompute them to judge what the shell did.
//!
//! * [`classify`] names the TLP the way Appendix D does (type, routing) from its header; message codes are those of PCIe Base 6.0 Appendix F (Table F-1, F-2).
//! * [`malformed`] is the Hard IP's malformed-TLP test: the conditions PCIe Base 6.0 2.3.1 lists that need nothing but the TLP itself (an undefined Fmt / Type, TD against the size of
//!   the TLP, Length against the data, Configuration / I/O requests of other than one DW, a memory request across a 4 KB boundary, a message that must have TC 0). `[I]` which
//!   conditions the IP tests is not listed by the guides ("Refer to the PCI Express Base Specification for the definition of a malformed TLP", 3.3.4.4): this is the set the model tests.
//! * [`ecrc`] is the TLP digest of PCIe Base 6.0 2.7.1 (polynomial 04C1 1DB7h, seed FFFF FFFFh, Type bit 0 and EP set, bit 0 of each byte first, complemented and bit-mapped by Table 2-51).
//! * [`decide`] puts them together with the forwarding table ([`crate::bypass_table`], generated from Appendix D by `tools/bypass/gen_table.py`).

use crate::bypass_table::ROWS;
use crate::tlp;

/// The role of the Bypass port: the Upstream or the Downstream column of Appendix D.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Up,
    Dn,
}

/// The "TLP corruption" column of Appendix D.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corr {
    None = 0,
    Poisoned = 1,
    Ecrc = 2,
    Malformed = 3,
    IdMismatch = 4,
    AddrMismatch = 5,
    LutMismatch = 6,
    CaStatus = 7,
    UrStatus = 8,
    CrsStatus = 9,
}

impl Corr {
    pub const ALL: [Corr; 10] = [Corr::None, Corr::Poisoned, Corr::Ecrc, Corr::Malformed, Corr::IdMismatch, Corr::AddrMismatch, Corr::LutMismatch, Corr::CaStatus, Corr::UrStatus, Corr::CrsStatus];
    pub fn name(self) -> &'static str {
        ["None", "Poisoned", "Ecrc_err", "Malformed", "ID_mismatch", "Addr_mismatch", "LUT_mismatch", "CA_status", "UR_status", "CRS_status"][self as usize]
    }
    pub fn from_name(n: &str) -> Option<Corr> {
        Corr::ALL.iter().copied().find(|c| c.name() == n)
    }
}

/// Why a TLP is malformed (the first test that fails).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Malformed {
    /// Fmt / Type is not a defined TLP (or a message with a Fmt that is not Msg / MsgD).
    UndefinedType,
    /// TD is set and the TLP has no digest.
    DigestMissing,
    /// TD is clear and the TLP has a DW more than header and payload.
    ExtraDw,
    /// The payload does not have `Length` DWs (or a TLP without data has payload).
    LengthMismatch,
    /// A Configuration or I/O request of other than one DW.
    CfgIoLength,
    /// A memory request that crosses a 4 KB boundary.
    Crosses4K,
    /// A message that must have TC 0 (INTx, PM, ERR, Unlock, Set_Slot_Power_Limit, LTR, OBFF) with another TC.
    MessageTc,
}

impl Malformed {
    pub const ALL: [Malformed; 7] = [Malformed::UndefinedType, Malformed::DigestMissing, Malformed::ExtraDw, Malformed::LengthMismatch, Malformed::CfgIoLength, Malformed::Crosses4K, Malformed::MessageTc];
    pub fn name(self) -> &'static str {
        match self {
            Malformed::UndefinedType => "undefined Fmt / Type",
            Malformed::DigestMissing => "TD set without a digest",
            Malformed::ExtraDw => "a DW beyond the TLP (TD clear)",
            Malformed::LengthMismatch => "payload does not match Length",
            Malformed::CfgIoLength => "Configuration / I/O request of other than 1 DW",
            Malformed::Crosses4K => "memory request across a 4 KB boundary",
            Malformed::MessageTc => "message with TC other than 0",
        }
    }
}

/// The TLP digest (ECRC) of a TLP whose header is `hdr` (3 or 4 DWs, DW0 first) and whose payload is `payload`: PCIe Base 6.0 2.7.1. The result is the digest DW as it is
/// read from the wire (first byte in bits 31:24).
pub fn ecrc(hdr: &[u32], payload: &[u32]) -> u32 {
    let mut crc: u32 = 0xffff_ffff;
    let mut feed = |b: u8| {
        for i in 0..8 {
            let fb = (crc >> 31) ^ u32::from(b >> i & 1);
            crc <<= 1;
            if fb & 1 != 0 {
                crc ^= 0x04c1_1db7;
            }
        }
    };
    for (k, dw) in hdr.iter().enumerate() {
        for (j, b) in dw.to_be_bytes().into_iter().enumerate() {
            // variant fields are treated as set: bit 0 of the Type field (DW0 bits 24) and the EP bit (DW0 bit 14)
            let m = if k == 0 && j == 0 { 0x01 } else if k == 0 && j == 2 { 0x40 } else { 0 };
            feed(b | m);
        }
    }
    for dw in payload {
        for b in dw.to_be_bytes() {
            feed(b);
        }
    }
    let mut out = [0u8; 4];
    for (j, o) in out.iter_mut().enumerate() {
        *o = ((crc >> (24 - 8 * j) & 0xff) as u8).reverse_bits() ^ 0xff;
    }
    u32::from_be_bytes(out)
}

/// The routing name of Appendix D for the r[2:0] of a message.
fn msg_routing(r: u32) -> &'static str {
    match r {
        0 => "Route_to_RC",
        1 => "Address",
        2 => "Route_by_ID",
        3 => "Broadcast",
        4 => "Local",
        _ => "Gather",
    }
}

/// The type name and routing of a TLP as Appendix D has them (`None` when Appendix D has no such TLP: CplLk, a TLP prefix, an undefined type).
pub fn classify(hdr: &[u32]) -> Option<(&'static str, &'static str)> {
    let h0 = *hdr.first()?;
    let (fmt, ty) = (u32::from(tlp::fmt(h0)), u32::from(tlp::typ(h0)));
    let data = fmt & 2 != 0;
    let pick = |a: &'static str, b: &'static str| if data { b } else { a };
    Some(match ty {
        0b00000 if fmt < 4 => (pick("MEM_RD_32/64", "MEM_WR_32/64"), "Address"),
        0b00001 if fmt < 2 => ("MEM_RD_LK_32/64", "Address"),
        0b00010 if fmt == 0 || fmt == 2 => (pick("IO_RD", "IO_WR"), "Address"),
        0b00100 if fmt == 0 || fmt == 2 => (pick("CFG_RD_0", "CFG_WR_0"), "Route_by_ID"),
        0b00101 if fmt == 0 || fmt == 2 => (pick("CFG_RD_1", "CFG_WR_1"), "Route_by_ID"),
        0b01010 if fmt == 0 || fmt == 2 => (pick("CPL", "CPLD"), "Route_by_ID"),
        0b01100 if data && fmt < 4 => ("ATOMIC_FETCH_ADD_32/64", "Address"),
        0b01101 if data && fmt < 4 => ("ATOMIC_SWAP_32/64", "Address"),
        0b01110 if data && fmt < 4 => ("ATOMIC_CAS_32/64/128", "Address"),
        t if t >> 3 == 0b10 && (fmt == 1 || fmt == 3) => {
            let r = t & 7;
            let code = (*hdr.get(1)? & 0xff) as u8;
            let name = match code {
                0x20..=0x27 => "ASSERT/DEASSERT INTx",
                0x14 => "PM_ACTIVE_STATE_NAK",
                0x18 => "PM_PME",
                0x19 => "PME_TURN_OFF",
                0x1b => "PME_TO_ACK",
                0x30 => "ERR_COR",
                0x31 => "ERR_NONFATAL",
                0x33 => "ERR_FATAL",
                0x00 => "UNLOCK",
                0x50 => "SET_SLOT_POWER_LIMIT",
                0x40 => "IGNORED_MSG_ATT_OFF",
                0x41 => "IGNORED_MSG_ATT_ON",
                0x43 => "IGNORED_MSG_ATT_BLINK",
                0x44 => "IGNORED_MSG_IND_OFF",
                0x45 => "IGNORED_MSG_IND_ON",
                0x47 => "IGNORED_MSG_IND_BLINK",
                0x48 => "IGNORED_MSG_ATT_BT_PRESS",
                0x10 => "LTR_MESSAGE",
                0x12 => "OBFF_MESSAGE",
                0x52 => "PTM_REQUEST",
                0x53 => if data { "PTM_RESPONSE_D" } else { "PTM_RESPONSE" },
                0x01 => "INVALIDATE_REQUEST",
                0x02 => "INVALIDATE_COMPLETION",
                0x7e => "VENDOR_MESSAGE_0/1",
                0x7f => {
                    // Vendor_Defined Type 1: the PCI-SIG-defined VDMs have the PCI-SIG Vendor ID (DW2 [15:0] = 0001h) and a Subtype (DW3 [31:24])
                    let (v, sub) = (*hdr.get(2)? & 0xffff, *hdr.get(3)? >> 24);
                    if v == 1 {
                        match sub {
                            0x00 => "LN_MESSAGE",
                            0x01 => "HIERARCHY_ID_MSG",
                            0x08 => "DRS_MESSAGE",
                            0x09 => "FRS_MESSAGE",
                            _ => "VENDOR_MESSAGE_0/1",
                        }
                    } else {
                        "VENDOR_MESSAGE_0/1"
                    }
                }
                _ => return None,
            };
            (name, msg_routing(r))
        }
        _ => return None,
    })
}

/// DW count of the header from Fmt.
fn hdr_len(h0: u32) -> usize {
    if tlp::fmt(h0) & 1 != 0 { 4 } else { 3 }
}

/// The Hard IP's malformed-TLP test. `hdr` is the header (3 or 4 DWs), `body` every DW after it as the link carries them: payload, then the digest if there is one.
pub fn malformed(hdr: &[u32], body: &[u32]) -> Option<Malformed> {
    let Some(&h0) = hdr.first() else { return Some(Malformed::UndefinedType) };
    let (fmt, ty) = (u32::from(tlp::fmt(h0)), u32::from(tlp::typ(h0)));
    if hdr.len() < hdr_len(h0) {
        return Some(Malformed::UndefinedType);
    }
    let is_msg = ty >> 3 == 0b10;
    let defined = match ty {
        0b00000 | 0b01100..=0b01110 => fmt < 4 && (ty == 0 || fmt >= 2),
        0b00001 => fmt < 2,
        0b00010 | 0b00100 | 0b00101 | 0b01010 | 0b01011 => fmt == 0 || fmt == 2,
        _ if is_msg => fmt == 1 || fmt == 3,
        _ => false,
    };
    if !defined {
        return Some(Malformed::UndefinedType);
    }
    let data = fmt & 2 != 0;
    let want = if data { usize::from(tlp::length_dw(h0)) } else { 0 };
    let td = tlp::td(h0);
    let have = body.len();
    if td && have < want + 1 {
        return Some(Malformed::DigestMissing);
    }
    if !td && have > want {
        return Some(if have == want + 1 { Malformed::ExtraDw } else { Malformed::LengthMismatch });
    }
    if have != want + usize::from(td) {
        return Some(Malformed::LengthMismatch);
    }
    if matches!(ty, 0b00010 | 0b00100 | 0b00101) && tlp::length_dw(h0) != 1 {
        return Some(Malformed::CfgIoLength);
    }
    if matches!(ty, 0b00000 | 0b00001 | 0b01100..=0b01110) {
        let a = if hdr_len(h0) == 4 { u64::from(hdr[2]) << 32 | u64::from(hdr[3]) } else { u64::from(hdr[2]) };
        let len = u64::from(tlp::length_dw(h0)) * 4;
        if (a & 0xffc) + len > 0x1000 {
            return Some(Malformed::Crosses4K);
        }
    }
    if is_msg && tlp::tc(h0) != 0 {
        let code = (hdr.get(1).copied().unwrap_or(0) & 0xff) as u8;
        if matches!(code, 0x20..=0x27 | 0x14 | 0x10 | 0x12 | 0x18 | 0x19 | 0x1b | 0x30 | 0x31 | 0x33 | 0x00 | 0x50) {
            return Some(Malformed::MessageTc);
        }
    }
    None
}

/// What the IP does with one received TLP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// Handed to the application.
    pub forward: bool,
    /// The corruption the IP saw (the row of Appendix D that decided).
    pub corr: Corr,
    pub malformed: Option<Malformed>,
    /// An ECRC error the IP detected (only with Strip ECRC: the IP checks the digest then).
    pub ecrc_bad: bool,
    /// The payload that goes to the application: the body, without the digest when `strip` and TD.
    pub payload: Vec<u32>,
    /// Appendix D has a row for this (type, routing) in this role.
    pub known: bool,
}

/// Every row of Appendix D: (TLP type, routing, direction, corruption).
pub fn table_rows() -> impl Iterator<Item = (&'static str, &'static str, &'static str, Corr)> {
    ROWS.iter().map(|r| (r.0, r.1, r.2, Corr::ALL[usize::from(r.3)]))
}

/// The forwarding column of Appendix D for `role`: `Some(forward)`, `None` when the table has no such row. `vendor1`: VENDOR_MESSAGE_1 (message code 0x7f).
pub fn row(role: Role, kind: &str, routing: &str, corr: Corr, vendor1: bool) -> Option<bool> {
    let col = |r: &(&str, &str, &str, u8, u8, u8)| if role == Role::Up { r.4 } else { r.5 };
    let v = ROWS.iter().find(|r| r.0 == kind && r.1 == routing && r.3 == corr as u8).map(col)?;
    match v {
        0 => Some(false),
        1 => Some(true),
        2 => Some(vendor1),
        _ => None,
    }
}

/// The Hard IP's decision for a TLP that arrived from the link: `hdr`, `body` as [`malformed`]; `strip`: the Strip ECRC option (the IP then checks the digest and removes it
/// from the payload when TD is set); `mism`: the context mismatch the sender provoked (ID / address / LUT: Appendix D forwards all of them, the IP decodes none `[I]`).
pub fn decide(role: Role, strip: bool, hdr: &[u32], body: &[u32], mism: Corr) -> Verdict {
    let td = hdr.first().is_some_and(|&h| tlp::td(h));
    let mal = malformed(hdr, body);
    let digest = td && mal.is_none();
    let payload: Vec<u32> = if strip && digest { body[..body.len() - 1].to_vec() } else { body.to_vec() };
    let ecrc_bad = strip && digest && body.last().copied() != Some(ecrc(hdr, &body[..body.len() - 1]));
    // a Completion's status (DW1 [15:13]): Unsupported Request 001, Configuration Request Retry Status 010, Completer Abort 100
    let cpl_status = if tlp::typ(hdr[0]) == 0b01010 && hdr.len() > 1 {
        match hdr[1] >> 13 & 7 {
            1 => Corr::UrStatus,
            2 => Corr::CrsStatus,
            4 => Corr::CaStatus,
            _ => Corr::None,
        }
    } else {
        Corr::None
    };
    let corr = if mal.is_some() {
        Corr::Malformed
    } else if ecrc_bad {
        Corr::Ecrc
    } else if tlp::ep(hdr[0]) {
        Corr::Poisoned
    } else if cpl_status != Corr::None {
        cpl_status
    } else {
        mism
    };
    let vendor1 = hdr.get(1).is_some_and(|&d| d & 0xff == 0x7f);
    let (forward, known) = match classify(hdr) {
        // a TLP Appendix D does not list is not malformed per se: ALL TLPs are forwarded except the malformed ones (3.3.4.3) `[I]`
        None => (mal.is_none(), false),
        Some((k, r)) => match row(role, k, r, corr, vendor1).or_else(|| if corr == Corr::Malformed { Some(false) } else { row(role, k, r, Corr::None, vendor1) }) {
            Some(f) => (f, true),
            None => (mal.is_none(), false),
        },
    };
    Verdict { forward, corr, malformed: mal, ecrc_bad, payload, known }
}

/// The Lite PCIe Configuration Space behind the Hard IP reconfiguration interface (register offsets `[I]`: see `ptile_carc::lite`): the offsets and the write-back table the model and the checkers share.
pub mod lite {
    /// The Power Management capability.
    pub const PM_CAP: u32 = 0x40;
    /// The PCI Express capability: Link Capabilities, Link Control and Link Status are in the Lite space.
    pub const PCIE_CAP: u32 = 0x60;
    pub const LNK_CAP: u32 = PCIE_CAP + 0x0c;
    pub const LNK_CTL: u32 = PCIE_CAP + 0x10;
    pub const LNK_STS: u32 = PCIE_CAP + 0x12;
    /// The Advanced Error Reporting capability.
    pub const AER_CAP: u32 = 0x100;
    pub const AER_UE_STATUS: u32 = AER_CAP + 0x04;
    pub const AER_UE_MASK: u32 = AER_CAP + 0x08;
    pub const AER_UE_SEV: u32 = AER_CAP + 0x0c;
    pub const AER_CE_STATUS: u32 = AER_CAP + 0x10;
    pub const AER_CE_MASK: u32 = AER_CAP + 0x14;
    pub const AER_CTL: u32 = AER_CAP + 0x18;
    pub const AER_HDR_LOG: u32 = AER_CAP + 0x1c;
    /// AER Uncorrectable Error Status bits (PCIe Base 6.0 Table 7-?): Malformed TLP 18, ECRC Error 19.
    pub const UE_MALFORMED: u32 = 18;
    pub const UE_ECRC: u32 = 19;
    /// The store for the Secondary PCI Express, Data Link Feature, Physical Layer 16.0 / 32.0 GT/s and Lane Margining capabilities (read and written back, no effect).
    pub const EXT_LO: u32 = 0x140;
    pub const EXT_HI: u32 = 0x240;
    /// The writable bits of the PMCSR (Power State [1:0], PME_En [8]), of Link Control (all but the reserved bits 2 and 3 and 12..15), the implemented bits of the AER status registers.
    pub const PMCSR_W: u16 = 0x0103;
    pub const LNK_CTL_W: u16 = 0x0ff3;
    pub const UE_IMPL: u32 = 0x007f_f030;
    pub const CE_IMPL: u32 = 0x0000_f1c1;

    /// The registers of the write-back flow: (address, bytes, name) of the registers whose value the application's configuration space and the Lite space must agree on once the
    /// application wrote a Configuration request to it back (the checkers' RT-BP-08 / PT-BP-08).
    pub const WRITE_BACK: [(u32, u32, &str); 7] = [
        (PM_CAP + 4, 2, "Power Management Control / Status (Power State)"),
        (LNK_CTL, 2, "Link Control"),
        (AER_UE_STATUS, 4, "AER Uncorrectable Error Status"),
        (AER_UE_MASK, 4, "AER Uncorrectable Error Mask"),
        (AER_UE_SEV, 4, "AER Uncorrectable Error Severity"),
        (AER_CE_STATUS, 4, "AER Correctable Error Status"),
        (AER_CE_MASK, 4, "AER Correctable Error Mask"),
    ];

    /// The bits of byte `k` (0..) of the register at `addr` that a write-back has to carry (the register's writable bits).
    pub fn mask_byte(addr: u32, k: u32) -> u8 {
        let w = match addr {
            a if a == PM_CAP + 4 => u32::from(PMCSR_W),
            a if a == LNK_CTL => u32::from(LNK_CTL_W),
            a if a == AER_UE_STATUS || a == AER_UE_MASK || a == AER_UE_SEV => UE_IMPL,
            a if a == AER_CE_STATUS || a == AER_CE_MASK => CE_IMPL,
            _ => 0xffff_ffff,
        };
        (w >> (8 * k)) as u8
    }

    /// The write-back byte a Configuration write of `data` byte lane `lane` to the register at byte offset `off` (first byte enables `be`) obliges: (Lite address, masked value).
    pub fn write_back_bytes(off: u32, be: u8, data: u32) -> Vec<(u32, u8)> {
        let mut v = Vec::new();
        for k in 0..4u32 {
            if be >> k & 1 == 0 {
                continue;
            }
            let a = off + k;
            if let Some(&(base, _, _)) = WRITE_BACK.iter().find(|&&(b, n, _)| (b..b + n).contains(&a)) {
                let m = mask_byte(base, a - base);
                if m != 0 {
                    v.push((a, (data >> (8 * k)) as u8 & m));
                }
            }
        }
        v
    }
}

/// A TLP that arrived from the link at the Bypass port, as the link partner put it on the wire, and the IP's `TLPBYPASS_ERR_EN` at that moment (what the checkers judge the IP by).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrival {
    pub hdr: Vec<u32>,
    /// Every DW after the header: payload, then the digest if TD is set.
    pub body: Vec<u32>,
    /// The context mismatch the sender provoked (none of them is decoded by the IP: Appendix D forwards every such row).
    pub mism: Corr,
    /// `TLPBYPASS_ERR_EN` when the TLP arrived.
    pub en: u32,
}

/// The `TLPBYPASS_ERR_STATUS` / `_EN` bit of a malformed TLP (`cfg_mlf_tlp_err_sts`, Tbl 43 / 44) and of an ECRC error (`cfg_ecrc_err_sts`).
pub const ERR_BIT_MALFORMED: u32 = 15;
pub const ERR_BIT_ECRC: u32 = 0;

/// Cycles a status bit / `serr_out_o` pulse may take after the TLP that causes it (the guide gives no number `[I]`).
pub const REPORT_WINDOW: u64 = 200;
/// Cycles a forwarded TLP may take to reach the application (its RX credits are the application's `[I]`).
pub const FORWARD_WINDOW: u64 = 20_000;

/// A finding of [`BpTrack`]: the rule's number within the family (2..7, 8 for the abort output of the P-tile), what was seen.
pub type Finding = (u8, String);

#[derive(Debug)]
struct Pend {
    hdr: Vec<u32>,
    fwd: bool,
    payload: Vec<u32>,
    td: bool,
    ecrc_bad: bool,
    since: u64,
}

#[derive(Debug)]
struct Exp {
    bit: u32,
    since: u64,
    report: bool,
    status_seen: bool,
    serr_seen: bool,
}

/// The judge of the Bypass receive path: it recomputes [`decide`] for every [`Arrival`] and holds what the IP does (the TLPs on the RX interface, `serr_out_o`, the status register)
/// against it. The rule numbers (the suffix of RT-BP-nn / PT-BP-nn): 2 a TLP that is not forwarded reached the application; 3 a forwarded TLP was lost, overtaken or altered;
/// 4 an error was not reported (status bit or `serr_out_o`); 5 an error was reported that did not happen (or while its enable is clear); 6 the digest of a TLP was not stripped
/// (Strip ECRC on); 7 the digest was stripped (Strip ECRC off).
#[derive(Debug)]
pub struct BpTrack {
    role: Role,
    strip: bool,
    cycle: u64,
    pend: Vec<Pend>,
    exp: Vec<Exp>,
    prev_status: u32,
    prev_serr: bool,
    fwd_window: u64,
    report_window: u64,
}

impl BpTrack {
    pub fn new(role: Role, strip: bool) -> BpTrack {
        BpTrack { role, strip, cycle: 0, pend: Vec::new(), exp: Vec::new(), prev_status: 0, prev_serr: false, fwd_window: FORWARD_WINDOW, report_window: REPORT_WINDOW }
    }

    /// The cycles a forwarded TLP may take to reach the application and an error may take to be reported (the defaults are [`FORWARD_WINDOW`] and [`REPORT_WINDOW`]).
    pub fn windows(mut self, fwd: u64, report: u64) -> BpTrack {
        self.fwd_window = fwd;
        self.report_window = report;
        self
    }

    /// One edge: the TLPs that arrived from the link (`arrivals`, since the last edge), the TLPs that completed on the RX interface (`rx`: header, data), `serr_out_o` and the
    /// `TLPBYPASS_ERR_STATUS` register. Findings in the order they are certain.
    pub fn edge(&mut self, arrivals: &[Arrival], rx: &[(Vec<u32>, Vec<u32>)], serr: bool, status: u32) -> Vec<Finding> {
        self.arrive(arrivals);
        let mut out = Vec::new();
        for (h, d) in rx {
            out.extend(self.rx_tlp(h, d, None));
        }
        out.extend(self.tick(serr, status));
        out
    }

    /// The first part of an edge: the TLPs that arrived from the link.
    pub fn arrive(&mut self, arrivals: &[Arrival]) {
        self.cycle += 1;
        for a in arrivals {
            let v = decide(self.role, self.strip, &a.hdr, &a.body, a.mism);
            self.pend.push(Pend { hdr: a.hdr.clone(), fwd: v.forward, payload: v.payload.clone(), td: tlp::td(a.hdr[0]), ecrc_bad: v.ecrc_bad, since: self.cycle });
            for (hit, bit) in [(v.malformed.is_some(), ERR_BIT_MALFORMED), (v.ecrc_bad, ERR_BIT_ECRC)] {
                if hit {
                    self.exp.push(Exp { bit, since: self.cycle, report: a.en >> bit & 1 != 0, status_seen: false, serr_seen: false });
                }
            }
        }
    }

    /// A TLP completed on the RX interface (header, data as the application sees them); `abort`: `rx_st_tlp_abort_o` was asserted with its valid cycles (the P-tile has the output, `None`:
    /// the R-tile has none).
    pub fn rx_tlp(&mut self, hdr: &[u32], data: &[u32], abort: Option<bool>) -> Vec<Finding> {
        let mut out = Vec::new();
        {
            match self.pend.iter().position(|p| p.hdr == hdr) {
                None => out.push((2, format!("the TLP {hdr:08x?} reached the application and the link partner never sent it"))),
                Some(i) => {
                    for p in self.pend.drain(..i) {
                        if p.fwd {
                            out.push((3, format!("the forwarded TLP {:08x?} was overtaken by a later TLP on the RX interface", p.hdr)));
                        }
                    }
                    let p = self.pend.remove(0);
                    if p.fwd && abort.is_some_and(|a| a != p.ecrc_bad) {
                        out.push((8, format!("the TLP {hdr:08x?} reached the application with rx_st_tlp_abort_o {} although its digest was {}", if p.ecrc_bad { "low" } else { "high" }, if p.ecrc_bad { "bad (an ECRC error)" } else { "good or not checked" })));
                    }
                    if !p.fwd {
                        out.push((2, format!("the TLP {hdr:08x?} reached the application although Appendix D does not forward it ({:?} port)", self.role)));
                    } else if data != p.payload.as_slice() {
                        if self.strip && p.td && data.len() == p.payload.len() + 1 {
                            out.push((6, format!("the TLP {hdr:08x?} reached the application with its digest: Strip ECRC is on ({} DWs, {} expected)", data.len(), p.payload.len())));
                        } else if !self.strip && p.td && data.len() + 1 == p.payload.len() {
                            out.push((7, format!("the TLP {hdr:08x?} lost its digest: Strip ECRC is off ({} DWs, {} expected)", data.len(), p.payload.len())));
                        } else {
                            out.push((3, format!("the forwarded TLP {hdr:08x?} reached the application altered ({data:08x?}, expected {:08x?})", p.payload)));
                        }
                    }
                }
            }
        }
        out
    }

    /// The end of an edge: forwarded TLPs that never came, `serr_out_o`, the status register.
    pub fn tick(&mut self, serr: bool, status: u32) -> Vec<Finding> {
        let mut out = Vec::new();
        let now = self.cycle;
        let (late, keep): (Vec<Pend>, Vec<Pend>) = std::mem::take(&mut self.pend).into_iter().partition(|p| p.fwd && now - p.since > self.fwd_window);
        self.pend = keep;
        for p in late {
            out.push((3, format!("the forwarded TLP {:08x?} did not reach the application in {} cycles", p.hdr, self.fwd_window)));
        }
        // not-forwarded TLPs the application never sees are forgotten once they are old
        let fw = self.fwd_window;
        self.pend.retain(|p| p.fwd || now - p.since <= fw);
        // error reporting
        let new_bits = status & !self.prev_status;
        for bit in [ERR_BIT_MALFORMED, ERR_BIT_ECRC] {
            if new_bits >> bit & 1 != 0 {
                match self.exp.iter_mut().find(|e| e.bit == bit && e.report && !e.status_seen) {
                    Some(e) => e.status_seen = true,
                    None => out.push((5, format!("TLPBYPASS_ERR_STATUS bit {bit} was set and no (enabled) error of that kind happened"))),
                }
            }
        }
        for e in self.exp.iter_mut().filter(|e| e.report && status >> e.bit & 1 != 0) {
            e.status_seen = true;
        }
        if serr && !self.prev_serr {
            match self.exp.iter_mut().find(|e| e.report && !e.serr_seen) {
                Some(e) => e.serr_seen = true,
                None => out.push((5, "serr_out_o was asserted and no (enabled) error happened".to_string())),
            }
        }
        let mut missed = Vec::new();
        let rw = self.report_window;
        self.exp.retain(|e| {
            if !e.report {
                return now - e.since <= rw; // an error whose enable is clear is reported nowhere: forgotten after its window
            }
            if e.status_seen && e.serr_seen {
                return false;
            }
            if now - e.since > rw {
                missed.push((
                    4,
                    format!(
                        "the {} error of the TLP that arrived at cycle {} was not reported: TLPBYPASS_ERR_STATUS bit {} {}, serr_out_o {}",
                        if e.bit == ERR_BIT_MALFORMED { "malformed TLP" } else { "ECRC" },
                        e.since,
                        e.bit,
                        if e.status_seen { "set" } else { "NOT set" },
                        if e.serr_seen { "pulsed" } else { "NOT pulsed" }
                    ),
                ));
                return false;
            }
            true
        });
        out.extend(missed);
        self.prev_status = status;
        self.prev_serr = serr;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mwr64(addr: u64, data: &[u32]) -> (Vec<u32>, Vec<u32>) {
        (vec![0x6000_0000 | data.len() as u32, 0x0000_00ff, (addr >> 32) as u32, addr as u32], data.to_vec())
    }

    #[test]
    fn ecrc_matches_the_pcie_vhost_reference_vector() {
        // the C reference's MWr64 with digest: header 60008002 0000007c 00000012 34567898, payload 0000a0a1 a2a3a400, digest ca aeh e5 0f (pcievhost utils.rs, `mwr64_digest_template_ecrc_and_lcrc_match_c`)
        let hdr = [0x6000_8002, 0x0000_007c, 0x0000_0012, 0x3456_7898];
        assert_eq!(ecrc(&hdr, &[0x0000_a0a1, 0xa2a3_a400]), 0xcaae_e50f);
        // the variant bits do not matter: Type bit 0 and EP
        let mut h2 = hdr;
        h2[0] |= 1 << 14;
        assert_eq!(ecrc(&h2, &[0x0000_a0a1, 0xa2a3_a400]), 0xcaae_e50f);
    }

    #[test]
    fn classification_of_the_table_rows() {
        let msg = |ty: u32, code: u32, fmt: u32| vec![fmt << 29 | ty << 24, code, 0, 0];
        assert_eq!(classify(&msg(0b10100, 0x20, 1)), Some(("ASSERT/DEASSERT INTx", "Local")));
        assert_eq!(classify(&msg(0b10011, 0x19, 1)), Some(("PME_TURN_OFF", "Broadcast")));
        assert_eq!(classify(&msg(0b10101, 0x1b, 1)), Some(("PME_TO_ACK", "Gather")));
        assert_eq!(classify(&msg(0b10000, 0x30, 1)), Some(("ERR_COR", "Route_to_RC")));
        assert_eq!(classify(&msg(0b10100, 0x53, 3)), Some(("PTM_RESPONSE_D", "Local")));
        assert_eq!(classify(&msg(0b10100, 0x53, 1)), Some(("PTM_RESPONSE", "Local")));
        assert_eq!(classify(&[1 << 29 | 0b10100 << 24, 0x7f, 1, 0x0800_0000]), Some(("DRS_MESSAGE", "Local")));
        assert_eq!(classify(&[1 << 29 | 0b10000 << 24, 0x7f, 1, 0x0900_0000]), Some(("FRS_MESSAGE", "Route_to_RC")));
        assert_eq!(classify(&[1 << 29 | 0b10011 << 24, 0x7f, 1, 0x0100_0000]), Some(("HIERARCHY_ID_MSG", "Broadcast")));
        assert_eq!(classify(&[1 << 29 | 0b10010 << 24, 0x7f, 1, 0x0000_0000]), Some(("LN_MESSAGE", "Route_by_ID")));
        assert_eq!(classify(&[1 << 29 | 0b10010 << 24, 0x7e, 0x1234, 0]), Some(("VENDOR_MESSAGE_0/1", "Route_by_ID")));
        assert_eq!(classify(&[0x0000_0001, 0, 0]), Some(("MEM_RD_32/64", "Address")));
        assert_eq!(classify(&[0x4400_0001, 0, 0]), Some(("CFG_WR_0", "Route_by_ID")));
        assert_eq!(classify(&[0x0a00_0000, 0, 0]), Some(("CPL", "Route_by_ID")));
        assert_eq!(classify(&[0x4a00_0001, 0, 0]), Some(("CPLD", "Route_by_ID")));
        assert_eq!(classify(&[0x0b00_0000, 0, 0]), None, "CplLk is not in Appendix D");
    }

    #[test]
    fn every_row_of_the_table_is_reachable_by_name() {
        // every (type, routing) that classify can produce is a row of the table and the other way round
        let mut names: Vec<(&str, &str)> = ROWS.iter().map(|r| (r.0, r.1)).collect();
        names.dedup();
        assert!(names.len() >= 47, "{} distinct (type, routing) rows", names.len());
        for r in ROWS.iter() {
            assert!(Corr::ALL.iter().any(|c| *c as u8 == r.3));
        }
    }

    #[test]
    fn malformed_conditions() {
        let (h, d) = mwr64(0x1000, &[1, 2]);
        assert_eq!(malformed(&h, &d), None);
        assert_eq!(malformed(&h, &d[..1]), Some(Malformed::LengthMismatch));
        let mut long = d.clone();
        long.push(9);
        assert_eq!(malformed(&h, &long), Some(Malformed::ExtraDw));
        let mut td = h.clone();
        td[0] |= 1 << 15;
        assert_eq!(malformed(&td, &d), Some(Malformed::DigestMissing));
        long[2] = ecrc(&td, &d);
        assert_eq!(malformed(&td, &long), None);
        let (h4k, d4k) = mwr64(0xffc, &[1, 2]);
        assert_eq!(malformed(&h4k, &d4k), Some(Malformed::Crosses4K));
        assert_eq!(malformed(&[0x4400_0002, 0, 0], &[1, 2]), Some(Malformed::CfgIoLength));
        assert_eq!(malformed(&[0x0300_0000, 0, 0], &[]), Some(Malformed::UndefinedType));
        assert_eq!(malformed(&[0xa000_0000, 0, 0], &[]), Some(Malformed::UndefinedType), "Fmt 101");
        assert_eq!(malformed(&[1 << 29 | 0b10100 << 24 | 1 << 20, 0x20, 0, 0], &[]), Some(Malformed::MessageTc));
        assert_eq!(malformed(&[1 << 29 | 0b10100 << 24 | 1 << 20, 0x7f, 0, 0], &[]), None, "a vendor message may have another TC");
        assert_eq!(malformed(&[0x0000_0001, 0, 0], &[5]), Some(Malformed::ExtraDw), "a read with payload");
    }

    #[test]
    fn appendix_d_rows() {
        assert_eq!(row(Role::Up, "ASSERT/DEASSERT INTx", "Local", Corr::None, false), Some(false));
        assert_eq!(row(Role::Dn, "ASSERT/DEASSERT INTx", "Local", Corr::None, false), Some(true));
        assert_eq!(row(Role::Up, "PM_PME", "Route_to_RC", Corr::None, false), Some(false));
        assert_eq!(row(Role::Up, "PM_PME", "Route_to_RC", Corr::Ecrc, false), Some(true), "the Ecrc_err row of PM_PME is Yes while its None row is No");
        assert_eq!(row(Role::Up, "VENDOR_MESSAGE_0/1", "Route_to_RC", Corr::None, false), Some(false));
        assert_eq!(row(Role::Up, "VENDOR_MESSAGE_0/1", "Route_to_RC", Corr::None, true), Some(true));
        assert_eq!(row(Role::Dn, "MEM_RD_LK_32/64", "Address", Corr::None, false), None, "the Downstream table has no MRdLk rows");
        assert_eq!(row(Role::Up, "CPL", "Route_by_ID", Corr::CrsStatus, false), Some(true));
        assert_eq!(row(Role::Up, "MEM_WR_32/64", "Address", Corr::Malformed, false), Some(false));
    }

    /// An ideal IP around [`BpTrack`]: forwards what [`decide`] says, reports errors as the guide describes; `bend` lets a test bend one thing.
    fn run(role: Role, strip: bool, en: u32, arrs: &[(Vec<u32>, Vec<u32>)], bend: &dyn Fn(&str) -> bool) -> Vec<Finding> {
        let mut t = BpTrack::new(role, strip);
        let mut out = Vec::new();
        let mut status = 0u32;
        let mut serr_left = 0;
        for (n, (h, b)) in arrs.iter().enumerate() {
            let a = Arrival { hdr: h.clone(), body: b.clone(), mism: Corr::None, en };
            let v = decide(role, strip, h, b, Corr::None);
            out.extend(t.edge(&[a], &[], serr_left > 0, status));
            let mut rx = Vec::new();
            let mut fwd = v.forward;
            let mut payload = v.payload.clone();
            if bend("leak") && v.malformed.is_some() {
                fwd = true;
            }
            if bend("lose") && v.forward && n % 2 == 1 {
                fwd = false;
            }
            if bend("nostrip") && v.forward && !v.payload.eq(b) {
                payload = b.clone();
            }
            if bend("strip") && !strip && tlp::td(h[0]) && fwd {
                payload.pop();
            }
            if fwd {
                rx.push((h.clone(), payload));
            }
            let report = |bit: u32, status: &mut u32, serr_left: &mut i32| {
                if (en >> bit & 1 != 0 || bend("ignore_en")) && !bend("silent") {
                    *status |= 1 << bit;
                    *serr_left = 2;
                }
            };
            if v.malformed.is_some() {
                report(ERR_BIT_MALFORMED, &mut status, &mut serr_left);
            }
            if v.ecrc_bad {
                report(ERR_BIT_ECRC, &mut status, &mut serr_left);
            }
            if bend("spurious") && n == 0 {
                serr_left = 2;
            }
            out.extend(t.edge(&[], &rx, serr_left > 0, status));
            for _ in 0..3 {
                serr_left = (serr_left - 1).max(0);
                out.extend(t.edge(&[], &[], serr_left > 0, status));
            }
        }
        for _ in 0..REPORT_WINDOW + 5 {
            out.extend(t.edge(&[], &[], false, status));
        }
        out
    }

    fn corpus() -> Vec<(Vec<u32>, Vec<u32>)> {
        let (mut h, d) = mwr64(0x2000, &[7, 8, 9]);
        h[0] |= 1 << 15;
        let mut good = d.clone();
        good.push(ecrc(&h, &d));
        let mut bad = d.clone();
        bad.push(ecrc(&h, &d) ^ 0x100);
        let (h2, d2) = mwr64(0x3000, &[1]);
        let mut tdm = h2.clone();
        tdm[0] |= 1 << 15; // TD without digest: malformed
        let vm = vec![1 << 29 | 0b10000 << 24, 0x7e, 0, 0]; // a Vendor_Defined Type 0 message to the root: not forwarded Upstream
        let ph = vec![0x0000_0001, 0, 0x4000]; // a 32-bit read
        let und = vec![0x0300_0000, 0, 0]; // undefined type
        vec![(h.clone(), good), (h.clone(), bad), (h2.clone(), d2), (tdm, vec![5]), (vm, vec![]), (ph, vec![]), (und, vec![]), (h.clone(), vec![1, 2, 3, 4])]
    }

    #[test]
    fn the_track_accepts_an_ideal_ip_and_catches_each_bend() {
        let c = corpus();
        for (role, strip) in [(Role::Up, true), (Role::Up, false), (Role::Dn, true), (Role::Dn, false)] {
            assert_eq!(run(role, strip, 0x000f_ff01, &c, &|_| false), vec![], "{role:?} strip {strip}");
        }
        let rule = |bend: &'static str, strip: bool, en: u32| -> Vec<u8> {
            let mut r: Vec<u8> = run(Role::Up, strip, en, &c, &|n| n == bend).into_iter().map(|f| f.0).collect();
            r.sort();
            r.dedup();
            r
        };
        assert_eq!(rule("leak", true, 0x000f_ff01), vec![2]);
        assert_eq!(rule("lose", true, 0x000f_ff01), vec![3]);
        assert_eq!(rule("silent", true, 0x000f_ff01), vec![4]);
        assert_eq!(rule("ignore_en", true, 0), vec![5]);
        assert_eq!(rule("spurious", true, 0x000f_ff01), vec![5]);
        assert_eq!(rule("nostrip", true, 0x000f_ff01), vec![6]);
        assert_eq!(rule("strip", false, 0x000f_ff01), vec![7]);
        // with the enable bits clear nothing is reported and the ideal IP is still clean
        assert_eq!(run(Role::Up, true, 0, &c, &|_| false), vec![]);
    }

    #[test]
    fn decide_strips_and_checks_the_digest() {
        let (mut h, d) = mwr64(0x2000, &[7, 8, 9]);
        h[0] |= 1 << 15;
        let mut body = d.clone();
        body.push(ecrc(&h, &d));
        let v = decide(Role::Up, true, &h, &body, Corr::None);
        assert!(v.forward && !v.ecrc_bad && v.payload == d && v.corr == Corr::None);
        let v = decide(Role::Up, false, &h, &body, Corr::None);
        assert!(v.forward && v.payload == body, "without Strip ECRC the digest stays in the payload");
        body[3] ^= 1;
        let v = decide(Role::Up, true, &h, &body, Corr::None);
        assert!(v.forward && v.ecrc_bad && v.corr == Corr::Ecrc && v.payload == d);
        let v = decide(Role::Up, false, &h, &body, Corr::None);
        assert!(!v.ecrc_bad, "the IP does not check the digest without Strip ECRC");
        let v = decide(Role::Up, true, &[0x0300_0000, 0, 0], &[], Corr::None);
        assert!(!v.forward && v.malformed == Some(Malformed::UndefinedType));
        // a poisoned VENDOR_MESSAGE_0 in the Upstream column is not forwarded, VENDOR_MESSAGE_1 is
        let vm = |code: u32| vec![1 << 29 | 0b10000 << 24 | 1 << 14, code, 0, 0];
        assert!(!decide(Role::Up, false, &vm(0x7e), &[], Corr::None).forward);
        assert!(decide(Role::Up, false, &vm(0x7f), &[], Corr::None).forward);
        assert!(decide(Role::Dn, false, &vm(0x7e), &[], Corr::None).forward);
    }
}
