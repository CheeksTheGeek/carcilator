// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CXL.cache and CXL.mem messages (CXL 4.0 3.2, 3.3) as the link layers carry them, and their packing into slots.
//!
//! Field set, widths and the slot formats that carry each message are those of Tables 4-7, 4-8 (68B) and 4-14, 4-15 (256B). The bit POSITIONS of the fields inside a
//! slot are defined here: the fields of a message are packed contiguously in the order of [`layout`], LSB first, starting at the first payload bit of the slot (bit 32
//! of a 68B header slot, bit 4 of a 256B slot) and messages follow each other. The figures of the specification (4-8 to 4-36, 4-46 to 4-75) interleave the fields of
//! neighbouring messages at the bit level in several formats; a device that is compared at bit level against those figures needs the figure-exact tables (README
//! KNOWN_GAPS 1). The slot FORMAT of a slot (which messages, how many, in which order), every size and every capacity are the specification's.

/// The channel / message kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    D2hReq,
    D2hRsp,
    D2hDh,
    H2dReq,
    H2dRsp,
    H2dDh,
    M2sReq,
    M2sRwd,
    S2mNdr,
    S2mDrs,
    M2sBirsp,
    S2mBisnp,
}

impl Kind {
    pub const ALL: [Kind; 12] = [Kind::D2hReq, Kind::D2hRsp, Kind::D2hDh, Kind::H2dReq, Kind::H2dRsp, Kind::H2dDh, Kind::M2sReq, Kind::M2sRwd, Kind::S2mNdr, Kind::S2mDrs, Kind::M2sBirsp, Kind::S2mBisnp];

    /// A data header: it announces data chunks in following slots (D2H DH, H2D DH, M2S RwD, S2M DRS).
    pub fn is_dh(self) -> bool {
        matches!(self, Kind::D2hDh | Kind::H2dDh | Kind::M2sRwd | Kind::S2mDrs)
    }

    /// Upstream (device to host) message kind?
    pub fn upstream(self) -> bool {
        matches!(self, Kind::D2hReq | Kind::D2hRsp | Kind::D2hDh | Kind::S2mNdr | Kind::S2mDrs | Kind::S2mBisnp)
    }

    /// Belongs to CXL.cache (else CXL.mem).
    pub fn cache(self) -> bool {
        matches!(self, Kind::D2hReq | Kind::D2hRsp | Kind::D2hDh | Kind::H2dReq | Kind::H2dRsp | Kind::H2dDh)
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::D2hReq => "D2H Req",
            Kind::D2hRsp => "D2H Rsp",
            Kind::D2hDh => "D2H DH",
            Kind::H2dReq => "H2D Req",
            Kind::H2dRsp => "H2D Rsp",
            Kind::H2dDh => "H2D DH",
            Kind::M2sReq => "M2S Req",
            Kind::M2sRwd => "M2S RwD",
            Kind::S2mNdr => "S2M NDR",
            Kind::S2mDrs => "S2M DRS",
            Kind::M2sBirsp => "M2S BIRsp",
            Kind::S2mBisnp => "S2M BISnp",
        }
    }
}

/// Field identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum F {
    Val,
    Op,
    Id,
    Addr,
    RspData,
    RspPre,
    Mf,
    Mv,
    Snp,
    LdId,
    Tc,
    DevLoad,
    Nt,
    Poison,
    Bogus,
    Ch,
    GoE,
    Bep,
    CacheId,
    Ckid,
    BiId,
    BiTag,
    LowAddr,
    Trp,
}

/// A message. `id` is CQID, UQID, Tag or BITag as the kind says; `addr` is a byte address (the bits below the message's address granularity are not carried).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Msg {
    pub kind: Kind,
    pub op: u8,
    pub id: u16,
    pub addr: u64,
    pub rsp_data: u16,
    pub rsp_pre: u8,
    pub mf: u8,
    pub mv: u8,
    pub snp: u8,
    pub ld_id: u8,
    pub tc: u8,
    pub dev_load: u8,
    pub nt: bool,
    pub poison: bool,
    pub bogus: bool,
    pub ch: bool,
    pub goe: bool,
    pub bep: bool,
    pub cache_id: u8,
    pub ckid: u16,
    pub bi_id: u16,
    pub bi_tag: u16,
    pub low_addr: u8,
    pub trp: bool,
}

impl Msg {
    pub fn new(kind: Kind) -> Msg {
        Msg {
            kind,
            op: 0,
            id: 0,
            addr: 0,
            rsp_data: 0,
            rsp_pre: 0,
            mf: 0,
            mv: 0,
            snp: 0,
            ld_id: 0,
            tc: 0,
            dev_load: 0,
            nt: false,
            poison: false,
            bogus: false,
            ch: false,
            goe: false,
            bep: false,
            cache_id: 0,
            ckid: 0,
            bi_id: 0,
            bi_tag: 0,
            low_addr: 0,
            trp: false,
        }
    }

    fn get(&self, f: F) -> u64 {
        match f {
            F::Val => 1,
            F::Op => self.op as u64,
            F::Id => self.id as u64,
            F::Addr => match self.kind {
                Kind::M2sReq => self.addr >> 5,
                _ => self.addr >> 6,
            },
            F::RspData => self.rsp_data as u64,
            F::RspPre => self.rsp_pre as u64,
            F::Mf => self.mf as u64,
            F::Mv => self.mv as u64,
            F::Snp => self.snp as u64,
            F::LdId => self.ld_id as u64,
            F::Tc => self.tc as u64,
            F::DevLoad => self.dev_load as u64,
            F::Nt => self.nt as u64,
            F::Poison => self.poison as u64,
            F::Bogus => self.bogus as u64,
            F::Ch => self.ch as u64,
            F::GoE => self.goe as u64,
            F::Bep => self.bep as u64,
            F::CacheId => self.cache_id as u64,
            F::Ckid => self.ckid as u64,
            F::BiId => self.bi_id as u64,
            F::BiTag => self.bi_tag as u64,
            F::LowAddr => self.low_addr as u64,
            F::Trp => self.trp as u64,
        }
    }

    fn set(&mut self, f: F, v: u64) {
        match f {
            F::Val => {}
            F::Op => self.op = v as u8,
            F::Id => self.id = v as u16,
            F::Addr => self.addr = if self.kind == Kind::M2sReq { v << 5 } else { v << 6 },
            F::RspData => self.rsp_data = v as u16,
            F::RspPre => self.rsp_pre = v as u8,
            F::Mf => self.mf = v as u8,
            F::Mv => self.mv = v as u8,
            F::Snp => self.snp = v as u8,
            F::LdId => self.ld_id = v as u8,
            F::Tc => self.tc = v as u8,
            F::DevLoad => self.dev_load = v as u8,
            F::Nt => self.nt = v != 0,
            F::Poison => self.poison = v != 0,
            F::Bogus => self.bogus = v != 0,
            F::Ch => self.ch = v != 0,
            F::GoE => self.goe = v != 0,
            F::Bep => self.bep = v != 0,
            F::CacheId => self.cache_id = v as u8,
            F::Ckid => self.ckid = v as u16,
            F::BiId => self.bi_id = v as u16,
            F::BiTag => self.bi_tag = v as u16,
            F::LowAddr => self.low_addr = v as u8,
            F::Trp => self.trp = v != 0,
        }
    }
}

/// Which flit mode the message is packed for (the 256B messages carry CacheID, CKID and the BEP / TRP bits).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pack {
    F68,
    F256,
}

/// The fields of a message in packing order with their widths.
pub fn layout(kind: Kind, pack: Pack) -> &'static [(F, u32)] {
    use F::*;
    match (pack, kind) {
        (Pack::F68, Kind::D2hReq) => &[(Val, 1), (Op, 5), (Id, 12), (Nt, 1), (Addr, 46)],
        (Pack::F68, Kind::D2hRsp) => &[(Val, 1), (Op, 5), (Id, 12)],
        (Pack::F68, Kind::D2hDh) => &[(Val, 1), (Id, 12), (Poison, 1), (Bogus, 1), (Ch, 1)],
        (Pack::F68, Kind::H2dReq) => &[(Val, 1), (Op, 3), (Addr, 46), (Id, 12)],
        (Pack::F68, Kind::H2dRsp) => &[(Val, 1), (Op, 4), (RspData, 12), (RspPre, 2), (Id, 12)],
        (Pack::F68, Kind::H2dDh) => &[(Val, 1), (Id, 12), (GoE, 1), (Poison, 1), (Ch, 1)],
        (Pack::F68, Kind::M2sReq) => &[(Val, 1), (Op, 4), (Snp, 3), (Mf, 2), (Mv, 2), (Id, 16), (Addr, 47), (LdId, 4), (Tc, 2)],
        (Pack::F68, Kind::M2sRwd) => &[(Val, 1), (Op, 4), (Snp, 3), (Mf, 2), (Mv, 2), (Id, 16), (Addr, 46), (Poison, 1), (LdId, 4), (Tc, 2)],
        (Pack::F68, Kind::S2mNdr) => &[(Val, 1), (Op, 3), (Mf, 2), (Mv, 2), (Id, 16), (LdId, 4), (DevLoad, 2)],
        (Pack::F68, Kind::S2mDrs) => &[(Val, 1), (Op, 3), (Mf, 2), (Mv, 2), (Id, 16), (Poison, 1), (LdId, 4), (DevLoad, 2)],
        (Pack::F68, Kind::M2sBirsp | Kind::S2mBisnp) => &[(Val, 1)],
        (Pack::F256, Kind::D2hReq) => &[(Val, 1), (Op, 5), (Id, 12), (Nt, 1), (CacheId, 4), (Addr, 46)],
        (Pack::F256, Kind::D2hRsp) => &[(Val, 1), (Op, 5), (Id, 12)],
        (Pack::F256, Kind::D2hDh) => &[(Val, 1), (Id, 12), (Bep, 1), (Poison, 1), (Bogus, 1)],
        (Pack::F256, Kind::H2dReq) => &[(Val, 1), (Op, 3), (Addr, 46), (Id, 12), (CacheId, 4)],
        (Pack::F256, Kind::H2dRsp) => &[(Val, 1), (Op, 4), (RspData, 12), (RspPre, 2), (Id, 12), (CacheId, 4)],
        (Pack::F256, Kind::H2dDh) => &[(Val, 1), (Id, 12), (GoE, 1), (Poison, 1), (CacheId, 4)],
        (Pack::F256, Kind::M2sReq) => &[(Val, 1), (Op, 4), (Snp, 3), (Mf, 2), (Mv, 2), (Id, 16), (Addr, 46), (LdId, 4), (Ckid, 13), (Tc, 2)],
        (Pack::F256, Kind::M2sRwd) => &[(Val, 1), (Op, 4), (Snp, 3), (Mf, 2), (Mv, 2), (Id, 16), (Addr, 46), (Trp, 1), (Poison, 1), (LdId, 4), (Ckid, 13), (Tc, 2)],
        (Pack::F256, Kind::S2mNdr) => &[(Val, 1), (Op, 3), (Mf, 2), (Mv, 2), (Id, 12), (LdId, 4), (DevLoad, 2)],
        (Pack::F256, Kind::S2mDrs) => &[(Val, 1), (Op, 3), (Mf, 2), (Mv, 2), (Id, 12), (Poison, 1), (Trp, 1), (LdId, 4), (DevLoad, 2)],
        (Pack::F256, Kind::M2sBirsp) => &[(Val, 1), (Op, 4), (BiId, 12), (BiTag, 12), (LowAddr, 2)],
        (Pack::F256, Kind::S2mBisnp) => &[(Val, 1), (Op, 4), (BiId, 12), (BiTag, 12), (Addr, 46)],
    }
}

/// Size of a message in bits.
pub fn bits(kind: Kind, pack: Pack) -> u32 {
    layout(kind, pack).iter().map(|x| x.1).sum()
}

impl Msg {
    /// The packed bits of the message (Val first, bit 0) and their count.
    pub fn pack(&self, pack: Pack) -> (u128, u32) {
        let mut v: u128 = 0;
        let mut at = 0;
        for (f, w) in layout(self.kind, pack) {
            let x = (self.get(*f) as u128) & ((1u128 << w) - 1);
            v |= x << at;
            at += w;
        }
        (v, at)
    }

    /// Unpack a message of `kind`; `None` if the Val bit is clear.
    pub fn unpack(kind: Kind, pack: Pack, v: u128) -> Option<Msg> {
        if v & 1 == 0 {
            return None;
        }
        let mut m = Msg::new(kind);
        let mut at = 0;
        for (f, w) in layout(kind, pack) {
            let x = ((v >> at) & ((1u128 << w) - 1)) as u64;
            m.set(*f, x);
            at += w;
        }
        Some(m)
    }
}

/// A bit writer / reader over a byte buffer (LSB first).
pub struct Bits<'a> {
    pub buf: &'a mut [u8],
    pub pos: usize,
}

impl<'a> Bits<'a> {
    pub fn new(buf: &'a mut [u8], pos: usize) -> Self {
        Bits { buf, pos }
    }
    pub fn put(&mut self, v: u128, n: u32) {
        for i in 0..n as usize {
            let bit = ((v >> i) & 1) as u8;
            let p = self.pos + i;
            self.buf[p / 8] = (self.buf[p / 8] & !(1 << (p % 8))) | (bit << (p % 8));
        }
        self.pos += n as usize;
    }
    pub fn get(&mut self, n: u32) -> u128 {
        let mut v = 0u128;
        for i in 0..n as usize {
            let p = self.pos + i;
            v |= (((self.buf[p / 8] >> (p % 8)) & 1) as u128) << i;
        }
        self.pos += n as usize;
        v
    }
}
