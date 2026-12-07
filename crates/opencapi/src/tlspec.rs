// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Transaction layer tables (OpenCAPI TL 3.0 / 3.1 / 4.0, version 1.0 each): operation table (opcode, slot count, virtual channel, data credit pool; generated into `tl_ops.rs`
//! from the specifications), VC / DCP sets, control flit templates (Tables 6-2 .. 6-4, read from the PDFs) and the credit return packet layouts.
//!
//! A control flit carries 448 bits of TL content = sixteen 28-bit slots (TL 5.1.2); a packet occupies 1, 2, 4 or 6 contiguous slots starting at one of the locations its
//! template defines. The host (TL) stream carries the `TlCmd` / `TlResp` groups, the device (TLX) stream the `TlxCmd` / `TlxResp` groups.

pub use crate::tl_ops::OPS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rev {
    Tl30,
    Tl31,
    Tl40,
}

impl Rev {
    pub const ALL: [Rev; 3] = [Rev::Tl30, Rev::Tl31, Rev::Tl40];
    pub fn name(self) -> &'static str {
        match self {
            Rev::Tl30 => "TL 3.0",
            Rev::Tl31 => "TL 3.1",
            Rev::Tl40 => "TL 4.0",
        }
    }
    /// The DL category the revision runs on.
    pub fn cat(self) -> crate::flit::Cat {
        match self {
            Rev::Tl30 => crate::flit::Cat::Dl30,
            Rev::Tl31 => crate::flit::Cat::Dl31,
            Rev::Tl40 => crate::flit::Cat::Dl40,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    /// host commands (CAPP commands)
    TlCmd,
    /// device commands (AP commands)
    TlxCmd,
    /// host responses
    TlResp,
    /// device responses
    TlxResp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Op {
    pub group: Group,
    pub name: &'static str,
    pub opcode: u8,
    pub slots: u8,
    /// virtual channel (-1: none, the packet needs no credit)
    pub vc: i8,
    /// data credit pool (-1: no immediate data)
    pub dcp: i8,
    pub since: Rev,
}

impl Op {
    pub fn present(&self, rev: Rev) -> bool {
        rev >= self.since
    }
    pub fn is_credit_return(&self) -> bool {
        self.name == "return_tlx_credits" || self.name == "return_tl_credits"
    }
    pub fn is_nop(&self) -> bool {
        self.opcode == 0
    }
}

/// The two flit streams of a link.
pub const HOST: usize = 0;
pub const DEV: usize = 1;

pub fn stream_groups(stream: usize) -> [Group; 2] {
    if stream == HOST { [Group::TlCmd, Group::TlResp] } else { [Group::TlxCmd, Group::TlxResp] }
}

/// The operation with this opcode in the stream's groups of the revision (`None`: undefined opcode). Opcode 0 is the nop.
pub fn find(rev: Rev, stream: usize, opcode: u8) -> Option<&'static Op> {
    let g = stream_groups(stream);
    OPS.iter().find(|o| o.opcode == opcode && g.contains(&o.group) && o.present(rev))
}

pub fn by_name(rev: Rev, name: &str) -> Option<&'static Op> {
    OPS.iter().find(|o| o.name == name && o.present(rev) && !(o.is_nop() && o.group != Group::TlCmd))
}

/// The nop of a stream.
pub fn nop(stream: usize) -> &'static Op {
    let g = stream_groups(stream)[0];
    OPS.iter().find(|o| o.opcode == 0 && o.group == g).unwrap()
}

pub fn count(rev: Rev, g: Group) -> usize {
    OPS.iter().filter(|o| o.group == g && o.present(rev)).count()
}

/// Maximum credit count of every VC and DCP (Tables 3-1, 3-2): 64K - 1, a 16-bit counter.
pub const MAX_CREDITS: u32 = 65_535;

/// The VCs / DCPs a stream's packets use: TLX (device) VC {0, 3} in TL 3.0 / 3.1 and {0, 2, 3} in TL 4.0, TL (host) VC {0, 1} and {0, 1, 2}; DCP TLX {0, 3} / {0, 2, 3}, TL {0, 1}.
pub fn vc_set(rev: Rev, stream: usize) -> &'static [u8] {
    match (rev, stream) {
        (Rev::Tl40, DEV) => &[0, 2, 3],
        (Rev::Tl40, _) => &[0, 1, 2],
        (_, DEV) => &[0, 3],
        (_, _) => &[0, 1],
    }
}

pub fn dcp_set(rev: Rev, stream: usize) -> &'static [u8] {
    match (rev, stream) {
        (Rev::Tl40, DEV) => &[0, 2, 3],
        (_, DEV) => &[0, 3],
        (_, _) => &[0, 1],
    }
}

// ---------------------------------------------------------------- templates

pub const SLOTS: usize = 16;
pub const SLOT_BITS: u32 = 28;

/// Template layouts as 16 characters, one per slot: a digit starts a packet location of that many slots, `C` the 2-slot location of template x'00' that holds only a nop or a
/// credit return, `.` continues the location, `r` is a reserved slot (zero), `M` a slot of inline data / metadata of the data-carrying templates.
pub const TEMPLATES: [(&str, Rev); 12] = [
    ("C.rr6.....rrrrrr", Rev::Tl30),
    ("4...4...4...4...", Rev::Tl30),
    ("2.2.2.2.2.2.2.2.", Rev::Tl30),
    ("4...6.....6.....", Rev::Tl30),
    ("2.MM4...4...4...", Rev::Tl31),
    ("2.MM111111114...", Rev::Tl31),
    ("2.MM6.....6.....", Rev::Tl31),
    ("MMMMMMMMMM2.4...", Rev::Tl31),
    ("MMMMMM2.4...4...", Rev::Tl31),
    ("MMMMMMMMMM2.1111", Rev::Tl31),
    ("MMMMMMMMMMMM4...", Rev::Tl31),
    ("MMMMMMMMMMMM2.11", Rev::Tl31),
];

/// Template numbers defined in a revision: x'00' .. x'03' in TL 3.0, x'00' .. x'0B' in TL 3.1 and 4.0 (the TL 3.1 and 4.0 tables are identical).
pub fn template_ids(rev: Rev) -> Vec<u8> {
    (0..12u8).filter(|&i| rev >= TEMPLATES[i as usize].1).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocKind {
    Pkt,
    /// template x'00' slots 1:0: only a nop or a credit return
    Credit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loc {
    pub start: u8,
    pub size: u8,
    pub kind: LocKind,
}

pub fn locs(id: u8) -> Vec<Loc> {
    let l = TEMPLATES[id as usize].0.as_bytes();
    let mut v = vec![];
    for (i, &c) in l.iter().enumerate() {
        match c {
            b'1' | b'2' | b'4' | b'6' => v.push(Loc { start: i as u8, size: c - b'0', kind: LocKind::Pkt }),
            b'C' => v.push(Loc { start: i as u8, size: 2, kind: LocKind::Credit }),
            _ => {}
        }
    }
    v
}

/// Slots that must be zero (reserved) in a template.
pub fn reserved_slots(id: u8) -> Vec<u8> {
    TEMPLATES[id as usize].0.bytes().enumerate().filter(|(_, c)| *c == b'r').map(|(i, _)| i as u8).collect()
}

/// Data (and metadata) slots of the data-carrying templates.
pub fn inline_slots(id: u8) -> usize {
    TEMPLATES[id as usize].0.bytes().filter(|c| *c == b'M').count()
}

// ---------------------------------------------------------------- credit return packets

/// Credits returned by a `return_tlx_credits` (to the device: TLX.vc.{0, 2, 3}, TLX.dcp.{0, 2, 3}) or `return_tl_credits` (to the host: TL.vc.{0, 1, 2}, TL.dcp.{0, 1}) packet.
/// VC fields are 4 bits wide, DCP fields 6 bits (read from the packet figures); fields of VCs / DCPs a revision does not have are reserved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Credits {
    pub vc: [u8; 4],
    pub dcp: [u8; 4],
}

/// Bit positions (lowest bit, width) of the VC and DCP fields of the two return packets.
fn credit_pos(tlx: bool) -> ([u32; 4], [u32; 4]) {
    if tlx { ([8, 0, 16, 20], [32, 0, 44, 50]) } else { ([8, 12, 16, 0], [32, 38, 0, 0]) }
}

pub fn credit_slots() -> u8 {
    2
}

impl Credits {
    /// Encode the packet (opcode included) as 56 bits.
    pub fn encode(&self, tlx: bool) -> u128 {
        let (vc, dcp) = credit_pos(tlx);
        let mut b: u128 = if tlx { 0x01 } else { 0x08 };
        for i in 0..4 {
            if vc[i] != 0 {
                b |= ((self.vc[i] & 0xF) as u128) << vc[i];
            }
            if dcp[i] != 0 {
                b |= ((self.dcp[i] & 0x3F) as u128) << dcp[i];
            }
        }
        b
    }

    pub fn decode(bits: u128, tlx: bool) -> Credits {
        let (vc, dcp) = credit_pos(tlx);
        let mut c = Credits::default();
        for i in 0..4 {
            if vc[i] != 0 {
                c.vc[i] = (bits >> vc[i] & 0xF) as u8;
            }
            if dcp[i] != 0 {
                c.dcp[i] = (bits >> dcp[i] & 0x3F) as u8;
            }
        }
        c
    }
}

/// Bits 55:8 of a credit return packet (shifted down by 8) that a revision defines as credit fields: the VC and DCP fields of the pools its direction has.
pub fn credit_fields(rev: Rev, tlx: bool) -> u128 {
    let (vc, dcp) = credit_pos(tlx);
    let pool = if tlx { DEV } else { HOST };
    let (vcs, dcps) = (vc_set(rev, pool), dcp_set(rev, pool));
    let mut m: u128 = 0;
    for i in 0..4 {
        if vc[i] != 0 && vcs.contains(&(i as u8)) {
            m |= 0xF << vc[i];
        }
        if dcp[i] != 0 && dcps.contains(&(i as u8)) {
            m |= 0x3F << dcp[i];
        }
    }
    m >> 8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_counts_per_revision() {
        let n = |r| [Group::TlCmd, Group::TlxCmd, Group::TlResp, Group::TlxResp].map(|g| count(r, g));
        assert_eq!(n(Rev::Tl30), [10, 23, 9, 6]);
        assert_eq!(n(Rev::Tl31), [13, 23, 11, 9]);
        assert_eq!(n(Rev::Tl40), [22, 55, 17, 14]);
    }

    #[test]
    fn opcode_lookup() {
        assert_eq!(find(Rev::Tl30, HOST, 0x20).unwrap().name, "rd_mem");
        assert_eq!(find(Rev::Tl30, HOST, 0xEF), None);
        assert_eq!(find(Rev::Tl31, HOST, 0xEF).unwrap().name, "mem_cntl");
        assert_eq!(find(Rev::Tl30, DEV, 0x04).unwrap().name, "mem_wr_response");
        assert_eq!(find(Rev::Tl30, HOST, 0x04).unwrap().name, "read_response");
        assert_eq!(find(Rev::Tl40, DEV, 0x01).unwrap().name, "mem_rd_response");
        assert_eq!(find(Rev::Tl40, HOST, 0x01).unwrap().name, "return_tlx_credits");
        assert_eq!(find(Rev::Tl40, DEV, 0x08).unwrap().name, "return_tl_credits");
        assert_eq!(nop(HOST).opcode, 0);
    }

    #[test]
    fn templates_cover_16_slots() {
        for id in 0..12u8 {
            let l = TEMPLATES[id as usize].0;
            assert_eq!(l.len(), 16, "template {id}");
            let loc_slots: u8 = locs(id).iter().map(|x| x.size).sum();
            let other = l.bytes().filter(|c| matches!(c, b'r' | b'M')).count() as u8;
            assert_eq!(loc_slots + other, 16, "template {id}");
        }
        assert_eq!(template_ids(Rev::Tl30), vec![0, 1, 2, 3]);
        assert_eq!(template_ids(Rev::Tl31).len(), 12);
    }

    #[test]
    fn credit_round_trip() {
        let c = Credits { vc: [3, 0, 7, 15], dcp: [63, 0, 9, 21] };
        assert_eq!(Credits::decode(c.encode(true), true), c);
        let d = Credits { vc: [1, 2, 3, 0], dcp: [4, 5, 0, 0] };
        assert_eq!(Credits::decode(d.encode(false), false), d);
        assert_eq!(c.encode(true) & 0xFF, 0x01);
        assert_eq!(d.encode(false) & 0xFF, 0x08);
    }
}
