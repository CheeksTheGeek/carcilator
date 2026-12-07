// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Descriptor + payload <-> AXI4-Stream beats for the four interfaces. Non-straddle packets (`pack`/`push`) and, with
//! `AxiConfig::straddle`, continuous straddled streams (`pack_stream`/`push_all`; rules in `STRADDLE.md`).
//!
//! Layout rules (`docs/ref/pg213-axis.md` section 3.1, 3.2): a TLP is one packet; the descriptor starts at DW0 of the first
//! beat. DWORD_Aligned: the payload follows the descriptor's last DW immediately. Address_Aligned: below 512 bits the
//! payload starts in the next beat at DW `A mod w`; at 512 bits (128-bit address-aligned) it starts at DW `4 + (A mod 16)/4`
//! of the same beat. Gap DWs are null (zero) and covered by `tkeep`. `tkeep[i]` = DW i valid, contiguous, partial only in
//! the last beat. DW i of a beat is `tdata[32*i+31 : 32*i]`; the payload DWs are the AXI-side values (lowest-address byte in
//! bits 7:0 of each DW).

use crate::bits::{get_bits, set_bits};
use crate::straddle::{self, Decoder, Geo, StTlp};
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

/// The straddle geometry when the configuration enables straddle (validating it), else `None`.
fn straddle_geo(cfg: &AxiConfig, iface: Interface) -> Result<Option<Geo>, Error> {
    if cfg.straddle { straddle::geo(cfg, iface).map(Some) } else { Ok(None) }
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

pub(crate) fn parity_bits(tdata: &[u64], bytes: usize) -> u64 {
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

/// Write `per` bits of `val` into the `slot`-th `per`-bit group of field `name` (second-TLP fields of straddled beats).
fn put_slot(tuser: &mut [u64], iface: Interface, w: Width, name: &str, per: usize, slot: usize, val: u64) {
    let (lo, width) = fl(iface, w, name);
    if (slot + 1) * per <= width {
        set_bits(tuser, lo + slot * per, per, val & ((1u64 << per) - 1));
    }
}

fn get(tuser: &[u64], iface: Interface, w: Width, name: &str) -> u64 {
    let (lo, width) = fl(iface, w, name);
    get_bits(tuser, lo, width)
}

fn get_slot(tuser: &[u64], iface: Interface, w: Width, name: &str, per: usize, slot: usize) -> u64 {
    let (lo, _) = fl(iface, w, name);
    get_bits(tuser, lo + slot * per, per)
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

/// Pack a straddled stream: `tlps` in order, `fill(tuser, slot, tlp_index)` writes the per-TLP tuser fields of the TLP
/// that is the `slot`-th start of its beat.
fn straddle_pack(
    cfg: &AxiConfig,
    g: &Geo,
    tlps: &[StTlp],
    fill: &dyn Fn(&mut [u64], usize, usize),
) -> Vec<Beat> {
    let (mut beats, lay) = straddle::pack(cfg, g, tlps);
    for (bi, bl) in lay.iter().enumerate() {
        for (slot, &(_, ti)) in bl.starts.iter().enumerate() {
            fill(&mut beats[bi].tuser, slot, ti);
        }
    }
    beats
}

fn st_tlp(desc: &[u32], payload: &[u32], disc: bool, mask: &dyn Fn(usize) -> u8) -> Result<StTlp, Error> {
    if payload.len() > 1024 {
        return Err(Error::BadField("payload longer than 1024 DWs"));
    }
    let mut dws = desc.to_vec();
    dws.extend_from_slice(payload);
    let mut bm = vec![0u8; desc.len()];
    bm.extend((0..payload.len()).map(mask));
    Ok(StTlp { dws, bm, disc })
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
    #[allow(dead_code)]
    bm: Vec<u8>,
    /// Non-straddle: the tuser of every beat. Straddle: the tuser of the start beat only.
    tusers: Vec<Vec<u64>>,
    /// Ordinal of the TLP among the starts of its start beat (always 0 without straddle).
    slot: usize,
    disc: bool,
}

impl Collector {
    fn new(cfg: AxiConfig, iface: Interface) -> Self {
        Collector { cfg, iface, dws: Vec::new(), bm: Vec::new(), tusers: Vec::new() }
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
        shape_check(&self.cfg, iface, b)?;
        let k = b.tkeep.count_ones() as usize;
        if k == 0 || k > wdw || u64::from(b.tkeep) != (1u64 << k) - 1 {
            return Err(Error::BadBeat("tkeep is not a contiguous low run within the width"));
        }
        if !b.tlast && k != wdw {
            return Err(Error::BadBeat("partial tkeep before the last beat"));
        }
        parity_check(&self.cfg, iface, b, self.tusers.len())?;
        let be = field(iface, w, "byte_en").map(|f| get_bits(&b.tuser, f.lo, 4 * wdw));
        for j in 0..k {
            self.dws.push((b.tdata[j / 2] >> (32 * (j % 2))) as u32);
            self.bm.push(be.map_or(0, |v| ((v >> (4 * j)) & 0xf) as u8));
        }
        self.tusers.push(b.tuser.clone());
        if b.tlast {
            let tusers = std::mem::take(&mut self.tusers);
            let disc = tusers.iter().any(|t| get(t, iface, w, "discontinue") != 0);
            Ok(Some(Packet { dws: std::mem::take(&mut self.dws), bm: std::mem::take(&mut self.bm), tusers, slot: 0, disc }))
        } else {
            Ok(None)
        }
    }
}

fn shape_check(cfg: &AxiConfig, iface: Interface, b: &Beat) -> Result<(), Error> {
    let w = cfg.width;
    if b.tdata.len() != w.bits() / 64 || b.tuser.len() != tuser_words(iface, w) {
        return Err(Error::BadBeat("tdata/tuser vector length does not match the width"));
    }
    Ok(())
}

fn parity_check(cfg: &AxiConfig, iface: Interface, b: &Beat, beat: usize) -> Result<(), Error> {
    if cfg.parity {
        let (lo, _) = fl(iface, cfg.width, "parity");
        let n = cfg.width.bits() / 8;
        if get_bits(&b.tuser, lo, n) != parity_bits(&b.tdata, n) {
            return Err(Error::ParityError { beat });
        }
    }
    Ok(())
}

/// The beat-to-packet front end shared by the four unpackers: packets (non-straddle) or the straddle deframer.
#[derive(Clone, Debug)]
struct Unp {
    cfg: AxiConfig,
    iface: Interface,
    pkt: Collector,
    dec: Option<Decoder>,
}

impl Unp {
    fn new(cfg: AxiConfig, iface: Interface) -> Result<Self, Error> {
        let dec = if cfg.straddle { Some(Decoder::new(&cfg, iface)?) } else { None };
        Ok(Unp { cfg, iface, pkt: Collector::new(cfg, iface), dec })
    }

    /// Non-straddle only.
    fn push_one(&mut self, b: &Beat) -> Result<Option<Packet>, Error> {
        if self.dec.is_some() {
            return Err(Error::BadBeat("straddle is enabled: use push_all"));
        }
        self.pkt.push(b)
    }

    fn push_many(&mut self, b: &Beat) -> Result<Vec<Packet>, Error> {
        let (cfg, iface) = (self.cfg, self.iface);
        let Some(dec) = self.dec.as_mut() else {
            return Ok(self.pkt.push(b)?.into_iter().collect());
        };
        shape_check(&cfg, iface, b)?;
        let full = ((1u64 << cfg.width.dws()) - 1) as u32;
        if matches!(iface, Interface::Cq | Interface::Rc) && (b.tkeep != full || b.tlast) {
            return Err(Error::BadBeat("straddle: a core-driven interface needs tkeep all ones and tlast 0"));
        }
        parity_check(&cfg, iface, b, dec.beats_in())?;
        let closed = dec.push(b).map_err(|e| Error::BadBeat(e.msg))?;
        Ok(closed
            .into_iter()
            .map(|c| Packet { dws: c.dws, bm: c.bm, tusers: vec![c.tuser], slot: c.slot, disc: c.disc })
            .collect())
    }

    /// True when no TLP is partially received.
    fn is_idle(&self) -> bool {
        self.dec.as_ref().map_or(self.pkt.dws.is_empty(), |d| !d.is_open())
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

fn set_tph(tuser: &mut [u64], iface: Interface, w: Width, tph: Option<Tph>, slot: usize) {
    if let Some(t) = tph {
        put_slot(tuser, iface, w, "tph_present", 1, slot, 1);
        put_slot(tuser, iface, w, "tph_type", 2, slot, u64::from(t.ty));
        put_slot(tuser, iface, w, "tph_st_tag", 8, slot, u64::from(t.st_tag));
        if iface == Interface::Rq {
            put_slot(tuser, iface, w, "tph_indirect_tag_en", 1, slot, u64::from(t.indirect));
        }
    }
}

fn get_tph(tuser: &[u64], iface: Interface, w: Width, slot: usize) -> Option<Tph> {
    if get_slot(tuser, iface, w, "tph_present", 1, slot) == 0 {
        return None;
    }
    let ind = iface == Interface::Rq && get_slot(tuser, iface, w, "tph_indirect_tag_en", 1, slot) != 0;
    Some(Tph {
        ty: get_slot(tuser, iface, w, "tph_type", 2, slot) as u8,
        st_tag: get_slot(tuser, iface, w, "tph_st_tag", 8, slot) as u8,
        indirect: ind,
    })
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
    geo: Option<Geo>,
}

impl CqPacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        Ok(CqPacker { cfg, geo: straddle_geo(&cfg, Interface::Cq)? })
    }

    /// One TLP. With straddle this is a one-TLP stream: the beats are not terminated by `tlast`.
    pub fn pack(&self, it: &CqItem) -> Result<Vec<Beat>, Error> {
        if self.geo.is_some() {
            return self.pack_stream(std::slice::from_ref(it));
        }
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
        set_tph(first, i, w, it.tph, 0);
        if it.discontinue {
            put(&mut beats[n - 1].tuser, i, w, "discontinue", 1, 1);
        }
        Ok(beats)
    }

    /// A sequence of TLPs as one continuous stream: packed into the minimum number of beats under the straddle rules
    /// (`STRADDLE.md` S11) when straddle is enabled, else the concatenation of the packets.
    pub fn pack_stream(&self, items: &[CqItem]) -> Result<Vec<Beat>, Error> {
        let Some(g) = &self.geo else {
            return items.iter().try_fold(Vec::new(), |mut v, it| {
                v.extend(self.pack(it)?);
                Ok(v)
            });
        };
        let tlps = items
            .iter()
            .map(|it| st_tlp(&it.desc, &it.payload, it.discontinue, &be_mask(it.payload.len(), it.first_be, it.last_be)))
            .collect::<Result<Vec<_>, _>>()?;
        let (w, i) = (self.cfg.width, Interface::Cq);
        Ok(straddle_pack(&self.cfg, g, &tlps, &|tu, slot, ti| {
            let it = &items[ti];
            put_slot(tu, i, w, "first_be", 4, slot, u64::from(it.first_be & 0xf));
            put_slot(tu, i, w, "last_be", 4, slot, u64::from(it.last_be & 0xf));
            set_tph(tu, i, w, it.tph, slot);
        }))
    }
}

fn cq_item(cfg: &AxiConfig, p: &Packet) -> Result<CqItem, Error> {
    let i = Interface::Cq;
    let desc: [u32; 4] = arr(&p.dws)?;
    let rt = RequestType::from_bits(((desc[2] >> 11) & 0xf) as u8);
    let off = addr_off_dw(cfg, desc[0], rt.is_some_and(RequestType::has_address));
    let start = payload_start(cfg.width, cfg.align, 4, off)?;
    let (t0, w) = (&p.tusers[0], cfg.width);
    Ok(CqItem {
        desc,
        payload: payload_from(&p.dws, start),
        first_be: get_slot(t0, i, w, "first_be", 4, p.slot) as u8,
        last_be: get_slot(t0, i, w, "last_be", 4, p.slot) as u8,
        tph: get_tph(t0, i, w, p.slot),
        discontinue: p.disc,
    })
}

/// User-side view of CQ: beats -> TLP.
#[derive(Clone, Debug)]
pub struct CqUnpacker {
    u: Unp,
}

impl CqUnpacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        Ok(CqUnpacker { u: Unp::new(cfg, Interface::Cq)? })
    }

    /// Non-straddle: one beat, at most one TLP (on `tlast`). With straddle use [`CqUnpacker::push_all`].
    pub fn push(&mut self, beat: &Beat) -> Result<Option<CqItem>, Error> {
        let cfg = self.u.cfg;
        self.u.push_one(beat)?.map(|p| cq_item(&cfg, &p)).transpose()
    }

    /// One beat, every TLP that ends in it (works with and without straddle).
    pub fn push_all(&mut self, beat: &Beat) -> Result<Vec<CqItem>, Error> {
        let cfg = self.u.cfg;
        self.u.push_many(beat)?.iter().map(|p| cq_item(&cfg, p)).collect()
    }

    /// True when no TLP is partially received.
    pub fn is_idle(&self) -> bool {
        self.u.is_idle()
    }
}

// ---------------------------------------------------------------- CC

/// User-driven CC: TLP -> beats (the testbench side).
#[derive(Clone, Debug)]
pub struct CcPacker {
    cfg: AxiConfig,
    geo: Option<Geo>,
}

impl CcPacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        Ok(CcPacker { cfg, geo: straddle_geo(&cfg, Interface::Cc)? })
    }

    pub fn pack(&self, it: &CcItem) -> Result<Vec<Beat>, Error> {
        if self.geo.is_some() {
            return self.pack_stream(std::slice::from_ref(it));
        }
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

    /// See [`CqPacker::pack_stream`]. The core ignores `tkeep`/`tlast` here; they are driven all ones / 0 (S2).
    pub fn pack_stream(&self, items: &[CcItem]) -> Result<Vec<Beat>, Error> {
        let Some(g) = &self.geo else {
            return items.iter().try_fold(Vec::new(), |mut v, it| {
                v.extend(self.pack(it)?);
                Ok(v)
            });
        };
        let tlps =
            items.iter().map(|it| st_tlp(&it.desc, &it.payload, it.discontinue, &|_| 0)).collect::<Result<Vec<_>, _>>()?;
        Ok(straddle_pack(&self.cfg, g, &tlps, &|_, _, _| {}))
    }
}

fn cc_item(cfg: &AxiConfig, p: &Packet) -> Result<CcItem, Error> {
    let desc: [u32; 3] = arr(&p.dws)?;
    let off = addr_off_dw(cfg, desc[0] & 0x7f, true);
    let start = payload_start(cfg.width, cfg.align, 3, off)?;
    Ok(CcItem { desc, payload: payload_from(&p.dws, start), discontinue: p.disc })
}

/// Core-side view of CC: beats -> descriptor + payload.
#[derive(Clone, Debug)]
pub struct CcUnpacker {
    u: Unp,
}

impl CcUnpacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        Ok(CcUnpacker { u: Unp::new(cfg, Interface::Cc)? })
    }

    pub fn push(&mut self, beat: &Beat) -> Result<Option<CcItem>, Error> {
        let cfg = self.u.cfg;
        self.u.push_one(beat)?.map(|p| cc_item(&cfg, &p)).transpose()
    }

    /// One beat, every TLP that ends in it (works with and without straddle).
    pub fn push_all(&mut self, beat: &Beat) -> Result<Vec<CcItem>, Error> {
        let cfg = self.u.cfg;
        self.u.push_many(beat)?.iter().map(|p| cc_item(&cfg, p)).collect()
    }

    pub fn is_idle(&self) -> bool {
        self.u.is_idle()
    }
}

// ---------------------------------------------------------------- RQ

/// User-driven RQ: TLP -> beats (the testbench side).
#[derive(Clone, Debug)]
pub struct RqPacker {
    cfg: AxiConfig,
    geo: Option<Geo>,
}

impl RqPacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        Ok(RqPacker { cfg, geo: straddle_geo(&cfg, Interface::Rq)? })
    }

    pub fn pack(&self, it: &RqItem) -> Result<Vec<Beat>, Error> {
        if self.geo.is_some() {
            return self.pack_stream(std::slice::from_ref(it));
        }
        let (w, i) = (self.cfg.width, Interface::Rq);
        let mut beats = frame(&self.cfg, i, &it.desc, &it.payload, usize::from(it.addr_offset), &|_| 0xf)?;
        set_sop_eop(&mut beats, i, w);
        let n = beats.len();
        let first = &mut beats[0].tuser;
        put(first, i, w, "first_be", 4, u64::from(it.first_be & 0xf));
        put(first, i, w, "last_be", 4, u64::from(it.last_be & 0xf));
        put(first, i, w, "addr_offset", 4, u64::from(it.addr_offset));
        set_tph(first, i, w, it.tph, 0);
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

    /// See [`CqPacker::pack_stream`]. `addr_offset` must be 0 (Dword-aligned only). tkeep/tlast: as CC.
    pub fn pack_stream(&self, items: &[RqItem]) -> Result<Vec<Beat>, Error> {
        let Some(g) = &self.geo else {
            return items.iter().try_fold(Vec::new(), |mut v, it| {
                v.extend(self.pack(it)?);
                Ok(v)
            });
        };
        if items.iter().any(|it| it.addr_offset != 0) {
            return Err(Error::OffsetOutOfRange);
        }
        let tlps =
            items.iter().map(|it| st_tlp(&it.desc, &it.payload, it.discontinue, &|_| 0)).collect::<Result<Vec<_>, _>>()?;
        let (w, i) = (self.cfg.width, Interface::Rq);
        Ok(straddle_pack(&self.cfg, g, &tlps, &|tu, slot, ti| {
            let it = &items[ti];
            put_slot(tu, i, w, "first_be", 4, slot, u64::from(it.first_be & 0xf));
            put_slot(tu, i, w, "last_be", 4, slot, u64::from(it.last_be & 0xf));
            set_tph(tu, i, w, it.tph, slot);
            let name = if slot == 0 { "seq_num0" } else { "seq_num1" };
            put_slot(tu, i, w, name, 6, 0, u64::from(it.seq_num & 0x3f));
        }))
    }
}

fn rq_item(cfg: &AxiConfig, p: &Packet) -> Result<RqItem, Error> {
    let (i, w) = (Interface::Rq, cfg.width);
    let desc: [u32; 4] = arr(&p.dws)?;
    let t0 = &p.tusers[0];
    let addr_offset = if cfg.straddle { 0 } else { get(t0, i, w, "addr_offset") as u8 };
    let start = payload_start(w, cfg.align, 4, usize::from(addr_offset))?;
    let seq_num = if w == Width::W512 {
        get(t0, i, w, if p.slot == 0 { "seq_num0" } else { "seq_num1" }) as u8
    } else {
        (get(t0, i, w, "seq_num_lo") | get(t0, i, w, "seq_num_hi") << 4) as u8
    };
    Ok(RqItem {
        desc,
        payload: payload_from(&p.dws, start),
        first_be: get_slot(t0, i, w, "first_be", 4, p.slot) as u8,
        last_be: get_slot(t0, i, w, "last_be", 4, p.slot) as u8,
        addr_offset,
        tph: get_tph(t0, i, w, p.slot),
        seq_num,
        discontinue: p.disc,
    })
}

/// Core-side view of RQ: beats -> descriptor + payload + tuser items.
#[derive(Clone, Debug)]
pub struct RqUnpacker {
    u: Unp,
}

impl RqUnpacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        Ok(RqUnpacker { u: Unp::new(cfg, Interface::Rq)? })
    }

    pub fn push(&mut self, beat: &Beat) -> Result<Option<RqItem>, Error> {
        let cfg = self.u.cfg;
        self.u.push_one(beat)?.map(|p| rq_item(&cfg, &p)).transpose()
    }

    /// One beat, every TLP that ends in it (works with and without straddle).
    pub fn push_all(&mut self, beat: &Beat) -> Result<Vec<RqItem>, Error> {
        let cfg = self.u.cfg;
        self.u.push_many(beat)?.iter().map(|p| rq_item(&cfg, p)).collect()
    }

    pub fn is_idle(&self) -> bool {
        self.u.is_idle()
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
    geo: Option<Geo>,
}

impl RcPacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        Ok(RcPacker { cfg, geo: straddle_geo(&cfg, Interface::Rc)? })
    }

    pub fn pack(&self, it: &RcItem) -> Result<Vec<Beat>, Error> {
        if self.geo.is_some() {
            return self.pack_stream(std::slice::from_ref(it));
        }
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

    /// See [`CqPacker::pack_stream`]. `payload_dw_offset` must be 0 (Dword-aligned only).
    pub fn pack_stream(&self, items: &[RcItem]) -> Result<Vec<Beat>, Error> {
        let Some(g) = &self.geo else {
            return items.iter().try_fold(Vec::new(), |mut v, it| {
                v.extend(self.pack(it)?);
                Ok(v)
            });
        };
        if items.iter().any(|it| it.payload_dw_offset != 0) {
            return Err(Error::OffsetOutOfRange);
        }
        let mut tlps = Vec::with_capacity(items.len());
        for it in items {
            let mask = rc_mask(&it.desc, it.payload.len())?;
            tlps.push(st_tlp(&it.desc, &it.payload, it.discontinue, &mask)?);
        }
        Ok(straddle_pack(&self.cfg, g, &tlps, &|_, _, _| {}))
    }
}

fn rc_item(cfg: &AxiConfig, p: &Packet) -> Result<RcItem, Error> {
    let desc: [u32; 3] = arr(&p.dws)?;
    let base = payload_start(cfg.width, cfg.align, 3, 0)?;
    let start = match cfg.align {
        Alignment::DwordAligned => base,
        Alignment::AddressAligned => (base..p.dws.len()).find(|&k| p.bm[k] != 0).unwrap_or(p.dws.len()),
    };
    Ok(RcItem {
        desc,
        payload: payload_from(&p.dws, start),
        payload_dw_offset: start.saturating_sub(base),
        discontinue: p.disc,
    })
}

/// User-side view of RC: beats -> descriptor + payload. In address-aligned mode the payload start is found from `byte_en`.
#[derive(Clone, Debug)]
pub struct RcUnpacker {
    u: Unp,
}

impl RcUnpacker {
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        Ok(RcUnpacker { u: Unp::new(cfg, Interface::Rc)? })
    }

    pub fn push(&mut self, beat: &Beat) -> Result<Option<RcItem>, Error> {
        let cfg = self.u.cfg;
        self.u.push_one(beat)?.map(|p| rc_item(&cfg, &p)).transpose()
    }

    /// One beat, every TLP that ends in it (works with and without straddle; up to four at RC 512).
    pub fn push_all(&mut self, beat: &Beat) -> Result<Vec<RcItem>, Error> {
        let cfg = self.u.cfg;
        self.u.push_many(beat)?.iter().map(|p| rc_item(&cfg, p)).collect()
    }

    pub fn is_idle(&self) -> bool {
        self.u.is_idle()
    }
}
