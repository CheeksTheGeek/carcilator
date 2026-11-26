// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Descriptor + payload <-> AXI4-Stream beats for the four interfaces, non-straddle forms only (straddle returns
//! [`Error::StraddleUnsupported`]; README KNOWN_GAPS).
//!
//! Layout rules (`docs/ref/pg213-axis.md` section 3.1, 3.2): a TLP is one packet; the descriptor starts at DW0 of the first
//! beat. DWORD_Aligned: the payload follows the descriptor's last DW immediately. Address_Aligned: below 512 bits the
//! payload starts in the next beat at DW `A mod w`; at 512 bits (128-bit address-aligned) it starts at DW `4 + (A mod 16)/4`
//! of the same beat. Gap DWs are null (zero) and covered by `tkeep`. `tkeep[i]` = DW i valid, contiguous, partial only in
//! the last beat. DW i of a beat is `tdata[32*i+31 : 32*i]`; the payload DWs are the AXI-side values (lowest-address byte in
//! bits 7:0 of each DW).

use crate::bits::{get_bits, set_bits};
use crate::tuser::{field, fl, tuser_width};
use crate::{Alignment, AxiConfig, Error, Interface, RequestType, Width};

/// One AXI4-Stream transfer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Beat {
    /// `width/64` words; word k holds DWs 2k (low half) and 2k+1.
    pub tdata: Vec<u64>,
    /// One bit per DW.
    pub tkeep: u32,
    pub tlast: bool,
    /// The tuser bit vector, `ceil(width_of_tuser/64)` words, bit 0 = LSB of word 0.
    pub tuser: Vec<u64>,
}

/// TPH fields (Present is the `Option` being `Some`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tph {
    pub ty: u8,
    pub st_tag: u8,
    /// RQ only: `tph_indirect_tag_en`.
    pub indirect: bool,
}

/// A CQ TLP: 128-bit descriptor, payload, and the `first_be`/`last_be` of the tuser.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CqItem {
    pub desc: [u32; 4],
    pub payload: Vec<u32>,
    pub first_be: u8,
    pub last_be: u8,
    pub tph: Option<Tph>,
    pub discontinue: bool,
}

/// A CC TLP: 96-bit descriptor and payload.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CcItem {
    pub desc: [u32; 3],
    pub payload: Vec<u32>,
    pub discontinue: bool,
}

/// An RQ TLP.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RqItem {
    pub desc: [u32; 4],
    pub payload: Vec<u32>,
    pub first_be: u8,
    pub last_be: u8,
    /// Address-aligned: DW offset (in DWs, see KNOWN_GAPS) where the payload starts; must be 0 when Dword-aligned.
    pub addr_offset: u8,
    pub tph: Option<Tph>,
    /// 6 bits.
    pub seq_num: u8,
    pub discontinue: bool,
}

/// An RC TLP: 96-bit descriptor and payload.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RcItem {
    pub desc: [u32; 3],
    pub payload: Vec<u32>,
    /// Address-aligned: DW offset of the payload within its start beat/128-bit sub-beat (from the matching RQ address).
    pub payload_dw_offset: usize,
    pub discontinue: bool,
}

fn no_straddle(cfg: &AxiConfig, iface: Interface) -> Result<(), Error> {
    if cfg.straddle { Err(Error::StraddleUnsupported(iface)) } else { Ok(()) }
}

fn tuser_words(iface: Interface, w: Width) -> usize {
    tuser_width(iface, w).div_ceil(64)
}

/// Offsets are taken modulo this many DWs in address-aligned mode.
fn offset_mod(w: Width) -> usize {
    if w == Width::W512 { 4 } else { w.dws() }
}

/// First DW of the payload in the packet, given the descriptor size and the payload DW offset.
pub fn payload_start(w: Width, align: Alignment, desc_dws: usize, off: usize) -> Result<usize, Error> {
    match align {
        Alignment::DwordAligned => {
            if off != 0 {
                return Err(Error::OffsetOutOfRange);
            }
            Ok(desc_dws)
        }
        Alignment::AddressAligned => {
            if off >= offset_mod(w) {
                return Err(Error::OffsetOutOfRange);
            }
            if w == Width::W512 { Ok(4 + off) } else { Ok(desc_dws.div_ceil(w.dws()) * w.dws() + off) }
        }
    }
}

fn parity_bits(tdata: &[u64], bytes: usize) -> u64 {
    let mut p = 0u64;
    for i in 0..bytes {
        let b = (tdata[i / 8] >> (8 * (i % 8))) & 0xff;
        p |= u64::from(b.count_ones().is_multiple_of(2)) << i;
    }
    p
}

fn put(tuser: &mut [u64], iface: Interface, w: Width, name: &str, n: usize, val: u64) {
    let (lo, width) = fl(iface, w, name);
    set_bits(tuser, lo, n.min(width), val);
}

fn get(tuser: &[u64], iface: Interface, w: Width, name: &str) -> u64 {
    let (lo, width) = fl(iface, w, name);
    get_bits(tuser, lo, width)
}

/// Lay out `desc` + `payload` into beats. `mask(i)` is the byte-valid nibble of payload DW `i` (used when the interface
/// has a `byte_en` field). tuser fields other than `byte_en` and `parity` are the caller's business.
fn frame(
    cfg: &AxiConfig,
    iface: Interface,
    desc: &[u32],
    payload: &[u32],
    off: usize,
    mask: &dyn Fn(usize) -> u8,
) -> Result<Vec<Beat>, Error> {
    if payload.len() > 1024 {
        return Err(Error::BadField("payload longer than 1024 DWs"));
    }
    let w = cfg.width;
    let wdw = w.dws();
    let start = if payload.is_empty() { desc.len() } else { payload_start(w, cfg.align, desc.len(), off)? };
    let mut stream = desc.to_vec();
    stream.resize(start, 0);
    stream.extend_from_slice(payload);
    let mut masks = vec![0u8; start];
    masks.extend((0..payload.len()).map(mask));
    let byte_en = field(iface, w, "byte_en");
    let nbeats = stream.len().div_ceil(wdw);
    let mut beats = Vec::with_capacity(nbeats);
    for (bi, chunk) in stream.chunks(wdw).enumerate() {
        let mut tdata = vec![0u64; w.bits() / 64];
        let mut be = 0u64;
        for (j, dw) in chunk.iter().enumerate() {
            tdata[j / 2] |= u64::from(*dw) << (32 * (j % 2));
            be |= u64::from(masks[bi * wdw + j]) << (4 * j);
        }
        let mut tuser = vec![0u64; tuser_words(iface, w)];
        if let Some(f) = byte_en {
            set_bits(&mut tuser, f.lo, 4 * wdw, be);
        }
        if cfg.parity {
            put(&mut tuser, iface, w, "parity", w.bits() / 8, parity_bits(&tdata, w.bits() / 8));
        }
        beats.push(Beat {
            tdata,
            tkeep: ((1u64 << chunk.len()) - 1) as u32,
            tlast: bi + 1 == nbeats,
            tuser,
        });
    }
    Ok(beats)
}

/// Collects beats of one packet.
#[derive(Clone, Debug)]
struct Collector {
    cfg: AxiConfig,
    iface: Interface,
    dws: Vec<u32>,
    bm: Vec<u8>,
    tusers: Vec<Vec<u64>>,
}

struct Packet {
    dws: Vec<u32>,
    /// Byte-valid nibble per DW (all 0 when the interface has no `byte_en`).
    bm: Vec<u8>,
    tusers: Vec<Vec<u64>>,
}

impl Collector {
    fn new(cfg: AxiConfig, iface: Interface) -> Result<Self, Error> {
        no_straddle(&cfg, iface)?;
        Ok(Collector { cfg, iface, dws: Vec::new(), bm: Vec::new(), tusers: Vec::new() })
    }

    fn reset(&mut self) {
        self.dws.clear();
        self.bm.clear();
        self.tusers.clear();
    }

    fn push(&mut self, b: &Beat) -> Result<Option<Packet>, Error> {
        let r = self.try_push(b);
        if r.is_err() {
            self.reset();
        }
        r
    }

    fn try_push(&mut self, b: &Beat) -> Result<Option<Packet>, Error> {
        let (w, iface) = (self.cfg.width, self.iface);
        let wdw = w.dws();
        if b.tdata.len() != w.bits() / 64 || b.tuser.len() != tuser_words(iface, w) {
            return Err(Error::BadBeat("tdata/tuser vector length does not match the width"));
        }
        let k = b.tkeep.count_ones() as usize;
        if k == 0 || k > wdw || u64::from(b.tkeep) != (1u64 << k) - 1 {
            return Err(Error::BadBeat("tkeep is not a contiguous low run within the width"));
        }
        if !b.tlast && k != wdw {
            return Err(Error::BadBeat("partial tkeep before the last beat"));
        }
        if self.cfg.parity {
            let (lo, _) = fl(iface, w, "parity");
            let n = w.bits() / 8;
            if get_bits(&b.tuser, lo, n) != parity_bits(&b.tdata, n) {
                return Err(Error::ParityError { beat: self.tusers.len() });
            }
        }
        let be = field(iface, w, "byte_en").map(|f| get_bits(&b.tuser, f.lo, 4 * wdw));
        for j in 0..k {
            self.dws.push((b.tdata[j / 2] >> (32 * (j % 2))) as u32);
            self.bm.push(be.map_or(0, |v| ((v >> (4 * j)) & 0xf) as u8));
        }
        self.tusers.push(b.tuser.clone());
        if b.tlast {
            let p = Packet {
                dws: std::mem::take(&mut self.dws),
                bm: std::mem::take(&mut self.bm),
                tusers: std::mem::take(&mut self.tusers),
            };
            Ok(Some(p))
        } else {
            Ok(None)
        }
    }
}

fn arr<const N: usize>(dws: &[u32]) -> Result<[u32; N], Error> {
    dws.get(..N)
        .and_then(|s| s.try_into().ok())
        .ok_or(Error::BadBeat("packet shorter than its descriptor"))
}

fn payload_from(dws: &[u32], start: usize) -> Vec<u32> {
    dws.get(start..).map(<[u32]>::to_vec).unwrap_or_default()
}

fn any_discontinue(p: &Packet, iface: Interface, w: Width) -> bool {
    p.tusers.iter().any(|t| get(t, iface, w, "discontinue") != 0)
}

fn set_sop_eop(beats: &mut [Beat], iface: Interface, w: Width) {
    if w != Width::W512 {
        return;
    }
    let last_dw = beats.last().map_or(0, |b| b.tkeep.count_ones() as usize - 1);
    let n = beats.len();
    put(&mut beats[0].tuser, iface, w, "is_sop", 1, 1);
    put(&mut beats[n - 1].tuser, iface, w, "is_eop", 1, 1);
    put(&mut beats[n - 1].tuser, iface, w, "is_eop0_ptr", 4, last_dw as u64);
}

fn set_tph(tuser: &mut [u64], iface: Interface, w: Width, tph: Option<Tph>) {
    if let Some(t) = tph {
        put(tuser, iface, w, "tph_present", 1, 1);
        put(tuser, iface, w, "tph_type", 2, u64::from(t.ty));
        put(tuser, iface, w, "tph_st_tag", 8, u64::from(t.st_tag));
        if iface == Interface::Rq {
            put(tuser, iface, w, "tph_indirect_tag_en", 1, u64::from(t.indirect));
        }
    }
}

fn get_tph(tuser: &[u64], iface: Interface, w: Width) -> Option<Tph> {
    let (lo, _) = fl(iface, w, "tph_present");
    if get_bits(tuser, lo, 1) == 0 {
        return None;
    }
    let ind = if iface == Interface::Rq {
        let (lo, _) = fl(iface, w, "tph_indirect_tag_en");
        get_bits(tuser, lo, 1) != 0
    } else {
        false
    };
    let (tl, _) = fl(iface, w, "tph_type");
    let (sl, _) = fl(iface, w, "tph_st_tag");
    Some(Tph { ty: get_bits(tuser, tl, 2) as u8, st_tag: get_bits(tuser, sl, 8) as u8, indirect: ind })
}

fn addr_off_dw(cfg: &AxiConfig, desc0: u32, uses_address: bool) -> usize {
    if cfg.align == Alignment::DwordAligned || !uses_address {
        0
    } else {
        (desc0 >> 2) as usize % offset_mod(cfg.width)
    }
}

fn be_mask(n: usize, first: u8, last: u8) -> impl Fn(usize) -> u8 {
    move |i| {
        if i == 0 {
            first & 0xf
        } else if i + 1 == n {
            last & 0xf
        } else {
            0xf
        }
    }
}

// ---------------------------------------------------------------- CQ

/// Core-driven CQ: TLP -> beats.
#[derive(Clone, Debug)]
pub struct CqPacker {
    cfg: AxiConfig,
}

impl CqPacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        no_straddle(&cfg, Interface::Cq)?;
        Ok(CqPacker { cfg })
    }

    pub fn pack(&self, it: &CqItem) -> Result<Vec<Beat>, Error> {
        let (w, i) = (self.cfg.width, Interface::Cq);
        let rt = RequestType::from_bits(((it.desc[2] >> 11) & 0xf) as u8);
        let off = addr_off_dw(&self.cfg, it.desc[0], rt.is_some_and(RequestType::has_address));
        let mask = be_mask(it.payload.len(), it.first_be, it.last_be);
        let mut beats = frame(&self.cfg, i, &it.desc, &it.payload, off, &mask)?;
        set_sop_eop(&mut beats, i, w);
        let n = beats.len();
        let first = &mut beats[0].tuser;
        put(first, i, w, "first_be", 4, u64::from(it.first_be & 0xf));
        put(first, i, w, "last_be", 4, u64::from(it.last_be & 0xf));
        if w != Width::W512 {
            put(first, i, w, "sop", 1, 1);
        }
        set_tph(first, i, w, it.tph);
        if it.discontinue {
            put(&mut beats[n - 1].tuser, i, w, "discontinue", 1, 1);
        }
        Ok(beats)
    }
}

/// User-side view of CQ: beats -> TLP.
#[derive(Clone, Debug)]
pub struct CqUnpacker {
    c: Collector,
}

impl CqUnpacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        Ok(CqUnpacker { c: Collector::new(cfg, Interface::Cq)? })
    }

    pub fn push(&mut self, beat: &Beat) -> Result<Option<CqItem>, Error> {
        let (cfg, i) = (self.c.cfg, Interface::Cq);
        let Some(p) = self.c.push(beat)? else { return Ok(None) };
        let desc: [u32; 4] = arr(&p.dws)?;
        let rt = RequestType::from_bits(((desc[2] >> 11) & 0xf) as u8);
        let off = addr_off_dw(&cfg, desc[0], rt.is_some_and(RequestType::has_address));
        let start = payload_start(cfg.width, cfg.align, 4, off)?;
        let t0 = &p.tusers[0];
        Ok(Some(CqItem {
            desc,
            payload: payload_from(&p.dws, start),
            first_be: get(t0, i, cfg.width, "first_be") as u8 & 0xf,
            last_be: get(t0, i, cfg.width, "last_be") as u8 & 0xf,
            tph: get_tph(t0, i, cfg.width),
            discontinue: any_discontinue(&p, i, cfg.width),
        }))
    }
}

// ---------------------------------------------------------------- CC

/// User-driven CC: TLP -> beats (the testbench side).
#[derive(Clone, Debug)]
pub struct CcPacker {
    cfg: AxiConfig,
}

impl CcPacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        no_straddle(&cfg, Interface::Cc)?;
        Ok(CcPacker { cfg })
    }

    pub fn pack(&self, it: &CcItem) -> Result<Vec<Beat>, Error> {
        let (w, i) = (self.cfg.width, Interface::Cc);
        let off = addr_off_dw(&self.cfg, it.desc[0] & 0x7f, true);
        let mut beats = frame(&self.cfg, i, &it.desc, &it.payload, off, &|_| 0xf)?;
        set_sop_eop(&mut beats, i, w);
        if it.discontinue {
            let n = beats.len();
            put(&mut beats[n - 1].tuser, i, w, "discontinue", 1, 1);
        }
        Ok(beats)
    }
}

/// Core-side view of CC: beats -> descriptor + payload.
#[derive(Clone, Debug)]
pub struct CcUnpacker {
    c: Collector,
}

impl CcUnpacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        Ok(CcUnpacker { c: Collector::new(cfg, Interface::Cc)? })
    }

    pub fn push(&mut self, beat: &Beat) -> Result<Option<CcItem>, Error> {
        let (cfg, i) = (self.c.cfg, Interface::Cc);
        let Some(p) = self.c.push(beat)? else { return Ok(None) };
        let desc: [u32; 3] = arr(&p.dws)?;
        let off = addr_off_dw(&cfg, desc[0] & 0x7f, true);
        let start = payload_start(cfg.width, cfg.align, 3, off)?;
        Ok(Some(CcItem {
            desc,
            payload: payload_from(&p.dws, start),
            discontinue: any_discontinue(&p, i, cfg.width),
        }))
    }
}

// ---------------------------------------------------------------- RQ

/// User-driven RQ: TLP -> beats (the testbench side).
#[derive(Clone, Debug)]
pub struct RqPacker {
    cfg: AxiConfig,
}

impl RqPacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        no_straddle(&cfg, Interface::Rq)?;
        Ok(RqPacker { cfg })
    }

    pub fn pack(&self, it: &RqItem) -> Result<Vec<Beat>, Error> {
        let (w, i) = (self.cfg.width, Interface::Rq);
        let mut beats = frame(&self.cfg, i, &it.desc, &it.payload, usize::from(it.addr_offset), &|_| 0xf)?;
        set_sop_eop(&mut beats, i, w);
        let n = beats.len();
        let first = &mut beats[0].tuser;
        put(first, i, w, "first_be", 4, u64::from(it.first_be & 0xf));
        put(first, i, w, "last_be", 4, u64::from(it.last_be & 0xf));
        put(first, i, w, "addr_offset", 4, u64::from(it.addr_offset));
        set_tph(first, i, w, it.tph);
        if w == Width::W512 {
            put(first, i, w, "seq_num0", 6, u64::from(it.seq_num & 0x3f));
        } else {
            put(first, i, w, "seq_num_lo", 4, u64::from(it.seq_num & 0xf));
            put(first, i, w, "seq_num_hi", 2, u64::from((it.seq_num >> 4) & 3));
        }
        if it.discontinue {
            put(&mut beats[n - 1].tuser, i, w, "discontinue", 1, 1);
        }
        Ok(beats)
    }
}

/// Core-side view of RQ: beats -> descriptor + payload + tuser items.
#[derive(Clone, Debug)]
pub struct RqUnpacker {
    c: Collector,
}

impl RqUnpacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        Ok(RqUnpacker { c: Collector::new(cfg, Interface::Rq)? })
    }

    pub fn push(&mut self, beat: &Beat) -> Result<Option<RqItem>, Error> {
        let (cfg, i) = (self.c.cfg, Interface::Rq);
        let w = cfg.width;
        let Some(p) = self.c.push(beat)? else { return Ok(None) };
        let desc: [u32; 4] = arr(&p.dws)?;
        let t0 = &p.tusers[0];
        let addr_offset = get(t0, i, w, "addr_offset") as u8;
        let start = payload_start(w, cfg.align, 4, usize::from(addr_offset))?;
        let seq_num = if w == Width::W512 {
            get(t0, i, w, "seq_num0") as u8
        } else {
            (get(t0, i, w, "seq_num_lo") | get(t0, i, w, "seq_num_hi") << 4) as u8
        };
        Ok(Some(RqItem {
            desc,
            payload: payload_from(&p.dws, start),
            first_be: get(t0, i, w, "first_be") as u8,
            last_be: get(t0, i, w, "last_be") as u8,
            addr_offset,
            tph: get_tph(t0, i, w),
            seq_num,
            discontinue: any_discontinue(&p, i, w),
        }))
    }
}

// ---------------------------------------------------------------- RC

/// Valid-byte nibble of RC payload DW `i`: bytes `[lower, lower + min(byte_count, 4*dc - lower))` of the payload.
fn rc_mask(desc: &[u32; 3], dc: usize) -> Result<impl Fn(usize) -> u8 + use<>, Error> {
    let lower = (desc[0] & 3) as usize;
    let bc = ((desc[0] >> 16) & 0x1fff) as usize;
    if lower > dc * 4 {
        return Err(Error::BadField("lower address beyond the payload"));
    }
    let n = bc.min(dc * 4 - lower);
    Ok(move |i: usize| {
        let mut m = 0u8;
        for b in 0..4 {
            let pos = 4 * i + b;
            if pos >= lower && pos < lower + n {
                m |= 1 << b;
            }
        }
        m
    })
}

/// Core-driven RC: completion -> beats.
#[derive(Clone, Debug)]
pub struct RcPacker {
    cfg: AxiConfig,
}

impl RcPacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        no_straddle(&cfg, Interface::Rc)?;
        Ok(RcPacker { cfg })
    }

    pub fn pack(&self, it: &RcItem) -> Result<Vec<Beat>, Error> {
        let (w, i) = (self.cfg.width, Interface::Rc);
        let mask = rc_mask(&it.desc, it.payload.len())?;
        let mut beats = frame(&self.cfg, i, &it.desc, &it.payload, it.payload_dw_offset, &mask)?;
        let n = beats.len();
        if w == Width::W512 {
            put(&mut beats[0].tuser, i, w, "is_sop", 1, 1);
        } else {
            put(&mut beats[0].tuser, i, w, "is_sof_0", 1, 1);
        }
        if it.discontinue {
            put(&mut beats[n - 1].tuser, i, w, "discontinue", 1, 1);
        }
        Ok(beats)
    }
}

/// User-side view of RC: beats -> descriptor + payload. In address-aligned mode the payload start is found from `byte_en`.
#[derive(Clone, Debug)]
pub struct RcUnpacker {
    c: Collector,
}

impl RcUnpacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        Ok(RcUnpacker { c: Collector::new(cfg, Interface::Rc)? })
    }

    pub fn push(&mut self, beat: &Beat) -> Result<Option<RcItem>, Error> {
        let (cfg, i) = (self.c.cfg, Interface::Rc);
        let Some(p) = self.c.push(beat)? else { return Ok(None) };
        let desc: [u32; 3] = arr(&p.dws)?;
        let base = payload_start(cfg.width, cfg.align, 3, 0)?;
        let start = match cfg.align {
            Alignment::DwordAligned => base,
            Alignment::AddressAligned => (base..p.dws.len()).find(|&k| p.bm[k] != 0).unwrap_or(p.dws.len()),
        };
        Ok(Some(RcItem {
            desc,
            payload: payload_from(&p.dws, start),
            payload_dw_offset: start.saturating_sub(base),
            discontinue: any_discontinue(&p, i, cfg.width),
        }))
    }
}
