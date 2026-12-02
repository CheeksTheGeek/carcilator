// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TLP-level rules of the PCI Express Base Specification (Revision 6.0 section numbers, Non-Flit Mode), as pure functions on a
//! TLP header (`[u32]` DWs, DW0 first, the convention of [`crate::tlp`]). They are shared by the P-tile and R-tile Avalon-ST
//! checkers (`ptile-axis`, `rtile-axis`); the PG213 AXI4-Stream checker (`check.rs`) applies the same rules to descriptors and
//! uses the two table functions below.
//!
//! Every rule cites its clause. Quotes are the shortest that identify the rule; the specification text is not reproduced.

use std::collections::HashMap;

use crate::tlp;
use pcie_rev::SpecRev;

/// Which family of Base Specification rule a [`Finding`] belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    /// First/Last DW Byte Enables (2.2.5.1).
    Be,
    /// Address rules: 4 KB boundary, 32-bit format below 4 GB (2.2.4.1, 2.2.7.1).
    Addr,
    /// I/O and Configuration request restrictions (2.2.7.1).
    IoCfg,
    /// AtomicOp Length and alignment (2.2.7.1, Table 2-15).
    Atomic,
    /// Message request rules (2.2.8.x).
    Msg,
    /// Completion header fields on their own (2.2.9.1).
    CplFields,
    /// Split Completion chain: Byte Count, Lower Address, Length, RCB (2.3.1.1).
    Split,
    /// A completion against the request it answers (2.2.9.1, 2.3.1, 2.3.1.1).
    CplVsReq,
}

/// One rule violation found in a TLP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub class: Class,
    pub msg: String,
}

fn f(class: Class, msg: String) -> Finding {
    Finding { class, msg }
}

/// Table 2-40: the Byte Count of the first Completion of a Memory Read of `count` DW with these byte enables.
pub fn read_byte_count(count: usize, first: u8, last: u8) -> u32 {
    let (fb, lb) = (u32::from(first & 0xf), u32::from(last & 0xf));
    if count <= 1 {
        if fb == 0 { 1 } else { 32 - fb.leading_zeros() - fb.trailing_zeros() }
    } else {
        let lz = if lb == 0 { 0 } else { lb.leading_zeros() - 28 };
        (count as u32 * 4).saturating_sub(fb.trailing_zeros().min(3) + lz).max(1)
    }
}

/// Table 2-41: Lower Address[1:0] from First DW BE.
pub fn first_lower_bits(first: u8) -> u32 {
    if first & 0xf == 0 { 0 } else { (first & 0xf).trailing_zeros() }
}

/// First DW BE of a contiguous pattern that runs to the top of the DW (1111, 1110, 1100, 1000).
pub fn edge_first(be: u8) -> bool {
    matches!(be, 0b1111 | 0b1110 | 0b1100 | 0b1000)
}

/// Last DW BE of a contiguous pattern that starts at the bottom of the DW (1111, 0111, 0011, 0001).
pub fn edge_last(be: u8) -> bool {
    matches!(be, 0b1111 | 0b0111 | 0b0011 | 0b0001)
}

/// Message codes of PCIe Base 6.0 with a fixed routing and payload: (r[2:0], payload DWs). TC must be 0 for all of them.
pub fn msg_rule(code: u8) -> Option<(u8, usize)> {
    msg_rule_at(code, SpecRev::V6_0)
}

/// [`msg_rule`] at Base revision `rev`: LTR (10h) and OBFF (12h) are in the message code table from 3.0 only; below it they are not
/// fixed-definition messages and nothing is judged about them.
pub fn msg_rule_at(code: u8, rev: SpecRev) -> Option<(u8, usize)> {
    if !pcie_rev::msg_defined(code, rev) {
        return None;
    }
    match code {
        0x20..=0x27 | 0x14 | 0x10 | 0x12 => Some((4, 0)), // INTx (T2-21), PM_Active_State_Nak (T2-23), LTR (T2-33), OBFF
        0x18 | 0x30 | 0x31 | 0x33 => Some((0, 0)),         // PM_PME (T2-23), ERR_COR/NONFATAL/FATAL (T2-24)
        0x19 | 0x00 => Some((3, 0)),                        // PME_Turn_Off (T2-23), Unlock (T2-26)
        0x1b => Some((5, 0)),                               // PME_TO_Ack (T2-23)
        0x50 => Some((4, 1)),                               // Set_Slot_Power_Limit (T2-27)
        _ => None,
    }
}

/// 10-bit tag of a TLP header DW0/DW1: T9 = DW0 bit 23, T8 = DW0 bit 19, Tag[7:0] = DW1 bits 15:8 (Figure 2-26).
pub fn tag10(hdr: &[u32]) -> u16 {
    u16::from(hdr[0] >> 23 & 1 != 0) << 9 | u16::from(hdr[0] >> 19 & 1 != 0) << 8 | (hdr[1] >> 8 & 0xff) as u16
}

/// Rules of a request TLP; `hdr` is the header (3 or 4 DWs per Fmt). Completions, prefixes and unknown types return nothing.
pub fn check_request(hdr: &[u32]) -> Vec<Finding> {
    check_request_at(hdr, SpecRev::V6_0)
}

/// The rule id (of the P-tile catalogue; the R-tile ids have the same revision history) that a finding class belongs to.
pub fn class_rule_id(c: Class) -> &'static str {
    match c {
        Class::Be => "PT-TL-01",
        Class::Addr => "PT-TL-02",
        Class::IoCfg => "PT-TL-03",
        Class::Atomic => "PT-TL-04",
        Class::Msg => "PT-TL-05",
        Class::CplFields => "PT-TL-06",
        Class::Split => "PT-TL-07",
        Class::CplVsReq => "PT-TL-08",
    }
}

/// [`check_request`] at Base revision `rev`: a class whose rule did not exist yet is not judged (IoCfg restrictions from 2.0, AtomicOp
/// from 3.0) and LTR / OBFF messages are not fixed-definition messages below 3.0. At 6.0 identical to [`check_request`].
pub fn check_request_at(hdr: &[u32], rev: SpecRev) -> Vec<Finding> {
    let mut out = check_request_all(hdr, rev);
    if rev != SpecRev::V6_0 {
        out.retain(|f| pcie_rev::applies(class_rule_id(f.class), rev));
    }
    out
}

fn check_request_all(hdr: &[u32], rev: SpecRev) -> Vec<Finding> {
    let mut out = Vec::new();
    if hdr.len() < 3 {
        return out;
    }
    let (fmt, ty) = (tlp::fmt(hdr[0]), tlp::typ(hdr[0]));
    if fmt > 3 {
        return out;
    }
    let len = usize::from(tlp::length_dw(hdr[0]));
    let (first, last) = ((hdr[1] & 0xf) as u8, (hdr[1] >> 4 & 0xf) as u8);
    let wide = fmt & 1 != 0;
    let addr = match (wide, hdr.len()) {
        (true, n) if n >= 4 => u64::from(hdr[2]) << 32 | u64::from(hdr[3] & !3),
        _ => u64::from(hdr[2] & !3),
    };
    let th = hdr[0] >> 16 & 1 != 0;
    let (tc, attr) = (tlp::tc(hdr[0]), tlp::attr3(hdr[0]) & 3);
    match ty {
        // memory read/write, locked read
        0b00000 | 0b00001 => {
            let read = fmt & 2 == 0;
            if !(read && th) {
                // 2.2.5.1: Memory Read with TH repurposes the byte enable bits (ST), nothing to check there
                if len == 1 {
                    if last != 0 {
                        out.push(f(Class::Be, format!("1-DW request with Last DW BE {last:#06b}: must be 0000b")));
                    }
                } else {
                    if first == 0 {
                        out.push(f(Class::Be, format!("{len}-DW request with First DW BE 0000b")));
                    }
                    if last == 0 {
                        out.push(f(Class::Be, format!("{len}-DW request with Last DW BE 0000b")));
                    }
                    // (the contiguous Byte Enables rule is first written in Base 2.0: CHK-TL:BeNotContiguous / TL-11)
                    if rev >= SpecRev::V2_0 && first != 0 && last != 0 && (len >= 3 || addr & 4 != 0) && (!edge_first(first) || !edge_last(last)) {
                        out.push(f(Class::Be, format!("{len}-DW request at {addr:#x}: non-contiguous byte enables {first:#06b}/{last:#06b}")));
                    }
                }
            }
            let end = addr + 4 * len as u64;
            if addr >> 12 != (end - 1) >> 12 {
                out.push(f(Class::Addr, format!("{} B at {addr:#x} crosses a 4 KB boundary", 4 * len)));
            }
            if wide && addr >> 32 == 0 {
                out.push(f(Class::Addr, format!("64-bit format request to {addr:#x}: below 4 GB the 32-bit format must be used")));
            }
        }
        // I/O and Configuration
        0b00010 | 0b00100 | 0b00101 => {
            if len != 1 {
                out.push(f(Class::IoCfg, format!("Length {len}: must be 1")));
            }
            if last != 0 {
                out.push(f(Class::IoCfg, format!("Last DW BE {last:#06b}: must be 0000b")));
            }
            if tc != 0 || attr != 0 {
                out.push(f(Class::IoCfg, format!("TC {tc}, Attr[1:0] {attr:#04b}: must be 0")));
            }
            if wide {
                out.push(f(Class::IoCfg, "4-DW header: I/O and Configuration requests use 3 DW".into()));
            }
        }
        // AtomicOps
        0b01100..=0b01110 if fmt & 2 != 0 && rev >= SpecRev::V3_0 => {
            let cas = ty == 0b01110;
            if (cas && !matches!(len, 2 | 4 | 8)) || (!cas && !matches!(len, 1 | 2)) {
                out.push(f(Class::Atomic, format!("{} with Length {len} DW", if cas { "CAS" } else { "FetchAdd/Swap" })));
            } else {
                let op = if cas { len * 2 } else { len * 4 } as u64;
                if !addr.is_multiple_of(op) {
                    out.push(f(Class::Atomic, format!("{op}-byte operand at {addr:#x} is not naturally aligned")));
                }
            }
            if wide && addr >> 32 == 0 {
                out.push(f(Class::Addr, format!("64-bit format AtomicOp to {addr:#x}: below 4 GB the 32-bit format must be used")));
            }
        }
        // messages
        t if t >> 3 == 0b10 => {
            if !wide {
                out.push(f(Class::Msg, "message with a 3-DW header: Msg/MsgD use 4 DW".into()));
            }
            let code = (hdr[1] & 0xff) as u8;
            let route = t & 7;
            if let Some((want_route, want_dws)) = msg_rule_at(code, rev) {
                if tc != 0 {
                    out.push(f(Class::Msg, format!("message {code:#04x} with TC {tc}: must be TC0")));
                }
                if route != want_route {
                    out.push(f(Class::Msg, format!("message {code:#04x} routed r[2:0] = {route:#05b}, want {want_route:#05b}")));
                }
                let dws = if fmt & 2 != 0 { len } else { 0 };
                if dws != want_dws {
                    out.push(f(Class::Msg, format!("message {code:#04x} carries {dws} payload DW, want {want_dws}")));
                }
            }
        }
        _ => {}
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    MemRead,
    IoCfgRead,
    IoCfgWrite,
    Atomic,
}

#[derive(Clone, Copy, Debug)]
struct Pend {
    kind: Kind,
    total: u32,
    lower: u32,
    tc: u8,
    attr: u8,
}

#[derive(Clone, Copy, Debug)]
struct Chain {
    remaining: u32,
    next_lower: u32,
}

/// Follows non-posted requests and the completions that answer them, in one direction (requests one way, completions the
/// other). Keys are the 10-bit tag, plus the Requester ID when `with_rid` is set (use it where the Requester ID in the
/// request header is meaningful, i.e. for requests the application receives; the IP rewrites it on requests the application
/// sends).
#[derive(Clone, Debug)]
pub struct CplTracker {
    rcb: u32,
    with_rid: bool,
    pend: HashMap<(u16, u16), Pend>,
    chain: HashMap<(u16, u16), Chain>,
}

impl CplTracker {
    /// `rcb`: Read Completion Boundary in bytes, 64 or 128. 64 is the smallest legal value and so never reports a conforming
    /// completer.
    pub fn new(rcb: u32, with_rid: bool) -> Self {
        assert!(rcb == 64 || rcb == 128, "RCB is 64 or 128 bytes");
        CplTracker { rcb, with_rid, pend: HashMap::new(), chain: HashMap::new() }
    }

    fn key_req(&self, hdr: &[u32]) -> (u16, u16) {
        (if self.with_rid { (hdr[1] >> 16) as u16 } else { 0 }, tag10(hdr))
    }

    fn key_cpl(&self, hdr: &[u32]) -> (u16, u16) {
        (if self.with_rid { (hdr[2] >> 16) as u16 } else { 0 }, tag10(&[hdr[0], hdr[2]]))
    }

    /// Outstanding requests.
    pub fn pending(&self) -> usize {
        self.pend.len()
    }

    /// Record a request (any TLP; only non-posted kinds are remembered).
    pub fn on_request(&mut self, hdr: &[u32]) {
        if hdr.len() < 3 {
            return;
        }
        let (fmt, ty) = (tlp::fmt(hdr[0]), tlp::typ(hdr[0]));
        if fmt > 3 {
            return;
        }
        let len = usize::from(tlp::length_dw(hdr[0]));
        let (first, last) = ((hdr[1] & 0xf) as u8, (hdr[1] >> 4 & 0xf) as u8);
        let addr = if fmt & 1 != 0 && hdr.len() >= 4 { u64::from(hdr[3] & !3) } else { u64::from(hdr[2] & !3) };
        let write = fmt & 2 != 0;
        let (kind, total, lower) = match ty {
            0b00000 | 0b00001 if !write => {
                (Kind::MemRead, read_byte_count(len, first, last), ((addr as u32) & 0x7c) | first_lower_bits(first))
            }
            0b00010 | 0b00100 | 0b00101 => (if write { Kind::IoCfgWrite } else { Kind::IoCfgRead }, 4, 0),
            0b01100..=0b01110 if write => (Kind::Atomic, if ty == 0b01110 { len as u32 * 2 } else { len as u32 * 4 }, 0),
            _ => return,
        };
        let k = self.key_req(hdr);
        self.chain.remove(&k);
        self.pend.insert(k, Pend { kind, total, lower, tc: tlp::tc(hdr[0]), attr: tlp::attr3(hdr[0]) & 3 });
    }

    /// Check a completion TLP (Cpl, CplD, CplLk, CplDLk) and advance the request it answers.
    pub fn on_completion(&mut self, hdr: &[u32]) -> Vec<Finding> {
        let mut out = Vec::new();
        if hdr.len() < 3 {
            return out;
        }
        let (fmt, ty) = (tlp::fmt(hdr[0]), tlp::typ(hdr[0]));
        if !(fmt == 0 || fmt == 2) || !(ty == 0b01010 || ty == 0b01011) {
            return out;
        }
        let dc = if fmt == 2 { u32::from(tlp::length_dw(hdr[0])) } else { 0 };
        let status = (hdr[1] >> 13 & 7) as u8;
        let bcm = hdr[1] >> 12 & 1 != 0;
        let bc = match hdr[1] & 0xfff {
            0 => 4096,
            n => n,
        };
        let lower = hdr[2] & 0x7f;
        // ---- fields of the completion alone (2.2.9.1)
        if !matches!(status, 0 | 1 | 2 | 4) {
            out.push(f(Class::CplFields, format!("Completion Status {status:#05b} is Reserved")));
        }
        if bcm {
            out.push(f(Class::CplFields, "BCM set: PCI Express completers must not set it".into()));
        }
        if status == 0 && dc == 0 && (bc != 4 || lower != 0) {
            out.push(f(Class::CplFields, format!("completion without data: Byte Count {bc}, Lower Address {lower:#x}: must be 4 and 0")));
        }
        let key = self.key_cpl(hdr);
        let pend = self.pend.get(&key).copied();
        // ---- against the request, first completion only
        if let Some(p) = pend
            && !self.chain.contains_key(&key)
        {
            let (tc, attr) = (tlp::tc(hdr[0]), tlp::attr3(hdr[0]) & 3);
            if tc != p.tc || attr != p.attr {
                out.push(f(Class::CplVsReq, format!("completion TC {tc}, Attr[1:0] {attr:#04b}; the request had TC {}, {:#04b}", p.tc, p.attr)));
            }
            if status == 0 {
                let bad = match p.kind {
                    Kind::IoCfgWrite => dc != 0,
                    Kind::IoCfgRead => dc != 1,
                    Kind::Atomic | Kind::MemRead => dc == 0,
                };
                if bad {
                    out.push(f(Class::CplVsReq, format!("{:?} answered by a successful completion of {dc} DW", p.kind)));
                }
            }
            if p.kind == Kind::MemRead || status == 0 {
                if bc != p.total {
                    out.push(f(Class::CplVsReq, format!("first completion Byte Count {bc}, the request implies {}", p.total)));
                }
                if p.kind != Kind::Atomic && lower != p.lower {
                    out.push(f(Class::CplVsReq, format!("first completion Lower Address {lower:#x}, the request implies {:#x}", p.lower)));
                }
            }
        }
        // ---- Split Completion chain (2.3.1.1)
        let mut finished = true;
        if status == 0 && dc > 0 {
            let l2 = lower & 3;
            if dc * 4 >= l2 + bc && dc != (l2 + bc).div_ceil(4) {
                out.push(f(Class::Split, format!("Length {dc} DW, Byte Count {bc}, Lower Address {lower:#x}: the final completion needs {}", (l2 + bc).div_ceil(4))));
            }
            let valid = bc.min((dc * 4).saturating_sub(l2));
            if let Some(c) = self.chain.get(&key).copied() {
                if bc != c.remaining {
                    out.push(f(Class::Split, format!("Byte Count {bc}, the previous completion left {}", c.remaining)));
                }
                if lower != c.next_lower {
                    out.push(f(Class::Split, format!("Lower Address {lower:#x}, expected {:#x}", c.next_lower)));
                }
            }
            let rem = bc - valid;
            if rem != 0 {
                if (lower + valid) & (self.rcb - 1) != 0 {
                    out.push(f(Class::Split, format!("completion ends at offset {:#x}, not on an RCB ({} B) boundary, {rem} B still to come", (lower + valid) & 0x7f, self.rcb)));
                }
                self.chain.insert(key, Chain { remaining: rem, next_lower: (lower + valid) & 0x7f });
                finished = false;
            } else {
                self.chain.remove(&key);
            }
        } else {
            self.chain.remove(&key);
        }
        if finished {
            self.pend.remove(&key);
        }
        out
    }
}
