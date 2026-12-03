// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CXL.cachemem 256B flit (CXL 4.0 4.3, 6.2.3): flit header, G / H / HS slot formats (HBR), credit return field, Empty flits, packing, and a link layer endpoint.
//! The flit body is 242 bytes: FlitHdr (2 B), 240 B of flit data (the 14-byte H-slot, fourteen 16-byte G-slots), and the 2-byte CRD field is the last two bytes of the data;
//! CRC (8 B, or 6 B per half in the Latency-Optimized flit) and FEC (6 B) belong to the physical layer (README KNOWN_GAPS), as in `pcie-flit`'s `FlitPhy`.

use crate::flex::Dir;
use crate::msg::{Bits, Kind, Msg, Pack, bits as msg_bits};
use std::collections::VecDeque;

pub const BODY: usize = 242;

/// Flit Type (Table 6-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlitType {
    /// Physical layer IDLE / NOP flit or CXL.io NOP flit.
    Nop,
    IoPayload,
    /// CXL.cachemem payload flit or CXL.cachemem Empty flit.
    CacheMem,
    Almp,
}

impl FlitType {
    pub fn code(self) -> u8 {
        match self {
            FlitType::Nop => 0,
            FlitType::IoPayload => 1,
            FlitType::CacheMem => 2,
            FlitType::Almp => 3,
        }
    }
    pub fn from_code(c: u8) -> FlitType {
        match c & 3 {
            0 => FlitType::Nop,
            1 => FlitType::IoPayload,
            2 => FlitType::CacheMem,
            _ => FlitType::Almp,
        }
    }
}

/// The 2-byte flit header (Table 6-5): Flit Type [7:6], Prior Flit Type [5], DLLP type [4], Replay Command [3:2], Sequence Number {[1:0], [15:8]}.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hdr {
    pub ty: FlitType,
    /// Prior flit was a payload / Empty flit (allocated into the replay buffer).
    pub prior_payload: bool,
    pub dllp_type: bool,
    pub replay_cmd: u8,
    pub seq: u16,
}

impl Hdr {
    pub fn new(ty: FlitType) -> Hdr {
        Hdr { ty, prior_payload: false, dllp_type: false, replay_cmd: 0, seq: 0 }
    }
    pub fn pack(&self) -> [u8; 2] {
        [self.ty.code() << 6 | (self.prior_payload as u8) << 5 | (self.dllp_type as u8) << 4 | (self.replay_cmd & 3) << 2 | ((self.seq >> 8) & 3) as u8, self.seq as u8]
    }
    pub fn unpack(b: &[u8]) -> Hdr {
        Hdr { ty: FlitType::from_code(b[0] >> 6), prior_payload: b[0] & 0x20 != 0, dllp_type: b[0] & 0x10 != 0, replay_cmd: (b[0] >> 2) & 3, seq: ((b[0] & 3) as u16) << 8 | b[1] as u16 }
    }
}

/// Slot format of an HBR G-slot / H-slot: the message kinds (Tables 4-14, 4-15). H and G share the format number; an H-slot is the subset that fits 108 bits.
pub fn format(dir: Dir, f: u8, h: bool) -> Option<&'static [Kind]> {
    use Kind::*;
    Some(match (dir, f, h) {
        (Dir::Dn, 0, false) => &[H2dReq, H2dRsp],
        (Dir::Dn, 0, true) => &[H2dReq],
        (Dir::Dn, 1, false) => &[H2dRsp, H2dRsp, H2dRsp],
        (Dir::Dn, 1, true) => &[H2dRsp, H2dRsp],
        (Dir::Up, 2, false) => &[D2hReq, D2hRsp, D2hRsp],
        (Dir::Up, 2, true) => &[D2hReq, D2hRsp],
        (Dir::Up, 3, _) => &[D2hRsp, D2hRsp, D2hRsp, D2hRsp],
        (Dir::Dn, 4, _) => &[M2sReq],
        (Dir::Dn, 5, false) => &[M2sBirsp, M2sBirsp, M2sBirsp],
        (Dir::Dn, 5, true) => &[M2sBirsp, M2sBirsp],
        (Dir::Up, 6, false) => &[S2mBisnp, S2mNdr],
        (Dir::Up, 6, true) => &[S2mBisnp],
        (Dir::Up, 7, false) => &[S2mNdr, S2mNdr, S2mNdr],
        (Dir::Up, 7, true) => &[S2mNdr, S2mNdr],
        (Dir::Dn, 12, false) => &[H2dDh, H2dDh, H2dDh, H2dDh],
        (Dir::Dn, 12, true) => &[H2dDh, H2dDh, H2dDh],
        (Dir::Up, 13, _) => &[D2hDh, D2hDh, D2hDh, D2hDh],
        (Dir::Dn, 14, _) => &[M2sRwd],
        (Dir::Up, 15, false) => &[S2mDrs, S2mDrs, S2mDrs],
        (Dir::Up, 15, true) => &[S2mDrs, S2mDrs],
        _ => return None,
    })
}

/// HS-slot formats (slot 8 of a Latency-Optimized flit, 92 bits, Table 4-16); the zero-extended HS4 and HS14 are not supported (README KNOWN_GAPS).
pub fn format_hs(dir: Dir, f: u8) -> Option<&'static [Kind]> {
    use Kind::*;
    match (dir, f) {
        (Dir::Up, 2) => Some(&[D2hReq]),
        (Dir::Up, 3) => Some(&[D2hRsp, D2hRsp, D2hRsp]),
        (Dir::Dn, 4) | (Dir::Dn, 14) => None,
        (Dir::Up, 13) => Some(&[D2hDh, D2hDh, D2hDh]),
        _ => format(dir, f, true),
    }
}

/// The message kinds of slot  in format : the H-slot subset in slot 0, the HS subset in slot 8 of a Latency-Optimized flit, the G-slot formats elsewhere.
pub fn slot_format(dir: Dir, f: u8, s: usize, lopt: bool) -> Option<&'static [Kind]> {
    if lopt && s == 8 { format_hs(dir, f) } else { format(dir, f, s == 0) }
}

pub const FMT_LLCTRL: u8 = 8;

/// A format an empty slot (all valid bits clear) uses: G0 downstream, G2 upstream.
pub fn empty_fmt(dir: Dir) -> u8 {
    if dir == Dir::Dn { 0 } else { 2 }
}
pub const G_BITS: u32 = 124;
pub const H_BITS: u32 = 108;

/// Does the format carry data headers (formats 12 to 15)?
pub fn is_dh_format(f: u8) -> bool {
    f >= 12
}

/// A slot of a decoded flit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slot {
    /// Message format and the messages per position.
    Msgs(u8, Vec<Option<Msg>>),
    Data([u8; 16]),
    /// H8 LLCTRL: sub-type and a 96-bit payload.
    LlCtrl(u8, u128),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flit {
    pub hdr: Hdr,
    pub slots: Vec<Slot>,
    /// The 16-bit CRD field.
    pub crd: u16,
}

/// Credit return channels: one field per class, one of four channels per field (Table 4-19).
pub fn crd_chan(class: usize, idx: usize) -> Kind {
    use Kind::*;
    [[H2dReq, D2hReq, M2sReq, S2mBisnp], [H2dDh, D2hDh, M2sRwd, S2mDrs], [H2dRsp, D2hRsp, M2sBirsp, S2mNdr]][class][idx]
}

/// Credit class of a channel: (class 0 request / 1 data / 2 response, index into the four channels).
pub fn crd_class(k: Kind) -> Option<(usize, usize)> {
    use Kind::*;
    Some(match k {
        H2dReq => (0, 0),
        D2hReq => (0, 1),
        M2sReq => (0, 2),
        S2mBisnp => (0, 3),
        H2dDh => (1, 0),
        D2hDh => (1, 1),
        M2sRwd => (1, 2),
        S2mDrs => (1, 3),
        H2dRsp => (2, 0),
        D2hRsp => (2, 1),
        M2sBirsp => (2, 2),
        S2mNdr => (2, 3),
    })
}

pub const CRD_COUNTS: [u32; 5] = [1, 4, 8, 12, 16];

/// Encode one 5-bit CRD field: channel index and a count (one of 1, 4, 8, 12, 16).
pub fn crd_enc(idx: usize, count: u32) -> Option<u8> {
    let n = CRD_COUNTS.iter().position(|c| *c == count)? as u8;
    // cache H2D 04h-08h, cache D2H 09h-0Dh, memory 14h-18h (request side), 19h-1Dh
    let base = [0x04u8, 0x09, 0x14, 0x19][idx];
    Some(base + n)
}

/// Decode a 5-bit CRD field: (channel index, count); `None` for 00h, 01h (Empty marker in the request field) and reserved encodings.
pub fn crd_dec(v: u8) -> Option<(usize, u32)> {
    for (idx, base) in [0x04u8, 0x09, 0x14, 0x19].into_iter().enumerate() {
        if v >= base && v < base + 5 {
            return Some((idx, CRD_COUNTS[(v - base) as usize]));
        }
    }
    None
}

pub fn crd_valid(v: u8, req_field: bool) -> bool {
    v == 0 || (v == 1 && req_field) || crd_dec(v).is_some()
}

/// Packs a flit to its 242-byte body.
impl Flit {
    pub fn empty(dir: Dir, prior_payload: bool) -> Flit {
        let mut h = Hdr::new(FlitType::CacheMem);
        h.prior_payload = prior_payload;
        Flit { hdr: h, slots: (0..15).map(|_| Slot::Msgs(empty_fmt(dir), vec![])).collect(), crd: 1 }
    }

    pub fn encode(&self, dir: Dir, lopt: bool) -> [u8; BODY] {
        let mut b = [0u8; BODY];
        b[..2].copy_from_slice(&self.hdr.pack());
        for (s, sl) in self.slots.iter().enumerate() {
            let start = if s == 0 { 2 } else { 16 * s };
            let end = 16 * (s + 1);
            let room = if lopt && s == 8 { 12 } else { end - start };
            match sl {
                Slot::Data(d) => b[start..start + 16].copy_from_slice(d),
                Slot::Msgs(f, ms) => {
                    let mut w = Bits::new(&mut b[start..start + room], 0);
                    w.put(*f as u128, 4);
                    if let Some(fmt) = slot_format(dir, *f, s, lopt) {
                        for (pos, k) in fmt.iter().enumerate() {
                            match ms.get(pos).copied().flatten() {
                                Some(m) => {
                                    let (v, n) = m.pack(Pack::F256);
                                    w.put(v, n);
                                }
                                None => w.pos += msg_bits(*k, Pack::F256) as usize,
                            }
                        }
                    }
                }
                Slot::LlCtrl(sub, p) => {
                    let mut w = Bits::new(&mut b[start..start + room], 0);
                    w.put(FMT_LLCTRL as u128, 4);
                    w.put(0, 4);
                    w.put(*sub as u128, 4);
                    w.put(0, 4);
                    w.put(*p & ((1u128 << 96) - 1), 96.min((room * 8 - 16) as u32));
                }
            }
        }
        b[240] = self.crd as u8;
        b[241] = (self.crd >> 8) as u8;
        b
    }

    /// Decode a body. `roll`: data slots owed from previous flits. Returns the flit and the data slots still owed after it.
    pub fn decode(b: &[u8; BODY], dir: Dir, lopt: bool, roll: usize) -> (Flit, usize) {
        let hdr = Hdr::unpack(&b[..2]);
        let crd = b[240] as u16 | (b[241] as u16) << 8;
        let mut slots = vec![];
        let mut owed = roll;
        let mut buf = *b;
        for s in 0..15 {
            let start = if s == 0 { 2 } else { 16 * s };
            let room = if lopt && s == 8 { 12 } else { 16 * (s + 1) - start };
            if s >= 1 && owed > 0 {
                let mut d = [0u8; 16];
                d.copy_from_slice(&b[start..start + 16]);
                slots.push(Slot::Data(d));
                owed -= 1;
                continue;
            }
            let mut r = Bits::new(&mut buf[start..start + room], 0);
            let f = r.get(4) as u8;
            if f == FMT_LLCTRL && (s == 0 || (lopt && s == 8)) {
                r.get(4);
                let sub = r.get(4) as u8;
                r.get(4);
                let p = r.get(96.min((room * 8 - 16) as u32));
                slots.push(Slot::LlCtrl(sub, p));
                continue;
            }
            match slot_format(dir, f, s, lopt) {
                Some(fmt) => {
                    let mut ms = vec![];
                    for k in fmt {
                        let n = msg_bits(*k, Pack::F256);
                        let v = r.get(n);
                        let m = Msg::unpack(*k, Pack::F256, v);
                        if m.is_some_and(|m| m.kind.is_dh()) {
                            owed += 4;
                        }
                        ms.push(m);
                    }
                    slots.push(Slot::Msgs(f, ms));
                }
                None => slots.push(Slot::Msgs(f, vec![])),
            }
        }
        (Flit { hdr, slots, crd }, owed)
    }
}

// ------------------------------------------------------------------------------------------------------------------------------
// Link layer endpoint
// ------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct L2Faults {
    /// Send a message without credit.
    pub ignore_credits: bool,
    /// Use a reserved CRD encoding.
    pub bad_crd: bool,
    /// Mark a flit that returns credits as Empty (CRD[4:0] = 01h).
    pub empty_with_crd: bool,
    /// Wrong Prior Flit Type bit.
    pub bad_prior: bool,
    /// Flit Type CXL.io payload for a cachemem flit.
    pub bad_type: bool,
    /// Use an H-slot format with a data header while more than 16 data slots are still to be sent.
    pub dh_in_h_overload: bool,
    /// Leave the data slots out after a data header (messages in the slot after).
    pub no_data_slots: bool,
    /// More messages of a kind than the 128B group maximum.
    pub over_max: bool,
}

#[derive(Clone, Debug)]
pub struct Ll256 {
    pub dir: Dir,
    pub lopt: bool,
    pub faults: L2Faults,
    q: Vec<VecDeque<(Msg, Option<[u8; 64]>)>>,
    /// Credits held per channel kind.
    pub credits: [u32; 12],
    pub to_return: [u32; 12],
    roll_tx: VecDeque<[u8; 16]>,
    roll_rx: usize,
    rx_pend: VecDeque<(Msg, Vec<[u8; 16]>)>,
    pub rx_out: VecDeque<(Msg, Option<[u8; 64]>)>,
    prior_payload: bool,
    pub seq: u16,
    pub stats: (u64, u64, u64),
    /// Messages per kind in slots 12 to 14 of the previous flit (the DA window of Table 4-18).
    prev_d: [usize; 12],
}

/// Max messages of a kind per 128B group (Table 4-18).
pub fn max_group(k: Kind) -> usize {
    match k {
        Kind::D2hReq => 4,
        Kind::D2hRsp => 4,
        Kind::D2hDh => 4,
        Kind::S2mBisnp => 2,
        Kind::S2mNdr => 6,
        Kind::S2mDrs => 3,
        Kind::H2dReq => 2,
        Kind::H2dRsp => 6,
        Kind::H2dDh => 4,
        Kind::M2sReq => 4,
        Kind::M2sRwd => 2,
        Kind::M2sBirsp => 3,
    }
}

/// Slots of group `g` (A: 0-3, B: 4-7, C: 8-11, D: 12-14).
pub fn group_of(slot: usize) -> usize {
    slot / 4
}

impl Ll256 {
    pub fn new(dir: Dir, lopt: bool, rx_credits: [u32; 12]) -> Ll256 {
        let mut to_return = [0u32; 12];
        for k in Kind::ALL {
            // the channels this endpoint receives
            if k.upstream() != (dir == Dir::Up) {
                to_return[k as usize] = rx_credits[k as usize];
            }
        }
        Ll256 {
            dir,
            lopt,
            faults: L2Faults::default(),
            q: vec![VecDeque::new(); 12],
            credits: [0; 12],
            to_return,
            roll_tx: VecDeque::new(),
            roll_rx: 0,
            rx_pend: VecDeque::new(),
            rx_out: VecDeque::new(),
            prior_payload: false,
            seq: 0,
            stats: (0, 0, 0),
            prev_d: [0; 12],
        }
    }

    pub fn send(&mut self, m: Msg, data: Option<[u8; 64]>) {
        assert!(m.kind.upstream() == (self.dir == Dir::Up));
        assert!(m.kind.is_dh() == data.is_some());
        self.q[m.kind as usize].push_back((m, data));
    }

    pub fn recv(&mut self) -> Option<(Msg, Option<[u8; 64]>)> {
        let r = self.rx_out.pop_front()?;
        self.to_return[r.0.kind as usize] += 1;
        Some(r)
    }

    /// Is there anything worth a flit: a message with a credit, data rolling over, credits to return?
    pub fn has_work(&self) -> bool {
        !self.roll_tx.is_empty() || self.to_return.iter().any(|x| *x > 0) || Kind::ALL.iter().any(|k| self.avail(*k, 0))
    }

    fn avail(&self, k: Kind, already: usize) -> bool {
        self.q[k as usize].len() > already && (self.faults.ignore_credits || self.credits[k as usize] as usize > already)
    }

    /// May one more message of kind  go into group  without exceeding the maximum of any rolling 128B window containing it (AB, BC, CD, DA)?
    fn window_room(&self, k: Kind, g: usize, counts: &[[usize; 12]; 4], taken: usize) -> bool {
        let ki = k as usize;
        let before = if g > 0 { counts[g - 1][ki] } else { self.prev_d[ki] };
        before + counts[g][ki] + taken < max_group(k)
    }

    fn crd_field(&mut self, class: usize) -> u8 {
        let mut best: Option<(usize, u32)> = None;
        for idx in 0..4 {
            let k = crd_chan(class, idx);
            // channels this endpoint transmits are credited by the peer, not returned here
            if k.upstream() == (self.dir == Dir::Up) {
                continue;
            }
            let n = self.to_return[k as usize];
            if n > 0 && best.is_none_or(|b| n > b.1) {
                best = Some((idx, n));
            }
        }
        let Some((idx, n)) = best else { return 0 };
        let c = CRD_COUNTS.into_iter().rev().find(|c| *c <= n).expect("count");
        let k = crd_chan(class, idx);
        self.to_return[k as usize] -= c;
        crd_enc(idx, c).expect("enc")
    }

    /// The next CXL.cachemem flit (an Empty flit when there is nothing to send: the caller may also leave the slot to CXL.io).
    pub fn tx_flit(&mut self) -> Flit {
        let dir = self.dir;
        let mut slots: Vec<Slot> = (0..15).map(|_| Slot::Msgs(empty_fmt(dir), vec![])).collect();
        let mut counts = [[0usize; 12]; 4];
        let mut any = false;
        let mut s = 0usize;
        let mut dh_sent = false;
        // rollover data slots: slot 1 on
        let mut next_free = 1usize;
        let mut pending_chunks: VecDeque<[u8; 16]> = std::mem::take(&mut self.roll_tx);
        while s < 15 {
            if s >= 1 && !pending_chunks.is_empty() && next_free == s {
                slots[s] = Slot::Data(pending_chunks.pop_front().expect("chunk"));
                next_free += 1;
                any = true;
                s += 1;
                continue;
            }
            let h = s == 0 || (self.lopt && s == 8);
            // choose a format: the one carrying the most queued messages
            let order: &[u8] = &[12, 13, 14, 15, 0, 1, 2, 3, 4, 5, 6, 7];
            let mut best: Option<(u8, usize)> = None;
            for f in order {
                let Some(fmt) = slot_format(dir, *f, s, self.lopt) else { continue };
                let mut n = 0;
                let mut take = [0usize; 12];
                for k in fmt {
                    let g = group_of(s);
                    if self.avail(*k, take[*k as usize]) && self.window_room(*k, g, &counts, take[*k as usize]) {
                        take[*k as usize] += 1;
                        n += 1;
                    }
                }
                let has_dh = fmt.iter().any(|k| k.is_dh());
                if has_dh && (dh_sent || (h && pending_chunks.len() + 4 > 16 && !self.faults.dh_in_h_overload)) {
                    continue;
                }
                if n > 0 && best.is_none_or(|b| n > b.1) {
                    best = Some((*f, n));
                }
            }
            let Some((f, _)) = best else {
                s += 1;
                continue;
            };
            let fmt = slot_format(dir, f, s, self.lopt).expect("fmt");
            let mut ms = vec![];
            let mut dh_here: Option<[u8; 64]> = None;
            for (pos, k) in fmt.iter().enumerate() {
                let g = group_of(s);
                if self.avail(*k, 0) && self.window_room(*k, g, &counts, 0) && !(k.is_dh() && (dh_sent || dh_here.is_some() || (pos > 0 && is_dh_format(f)))) {
                    let (m, d) = self.q[*k as usize].pop_front().expect("msg");
                    if !self.faults.ignore_credits {
                        self.credits[*k as usize] -= 1;
                    }
                    counts[g][*k as usize] += 1;
                    if let Some(d) = d {
                        dh_here = Some(d);
                    }
                    ms.push(Some(m));
                } else {
                    ms.push(None);
                }
            }
            slots[s] = Slot::Msgs(f, ms);
            any = true;
            if let Some(d) = dh_here {
                dh_sent = true;
                if !self.faults.no_data_slots {
                    for c in 0..4 {
                        let mut x = [0u8; 16];
                        x.copy_from_slice(&d[16 * c..16 * c + 16]);
                        pending_chunks.push_back(x);
                    }
                }
                next_free = s + 1;
            }
            s += 1;
        }
        // data that did not fit rolls over
        self.roll_tx = pending_chunks;
        self.prev_d = counts[3];
        let mut crd = self.crd_field(0) as u16 | (self.crd_field(1) as u16) << 5 | (self.crd_field(2) as u16) << 10;
        if !any && crd == 0 {
            // Empty flit
            let mut f = Flit::empty(dir, self.prior_payload);
            self.prior_payload = true;
            f.hdr.seq = self.seq;
            self.seq = (self.seq + 1) & 0x3FF;
            self.stats.2 += 1;
            return f;
        }
        if crd & 0x1F == 0 && self.faults.empty_with_crd && crd != 0 {
            crd |= 1;
        }
        if self.faults.bad_crd {
            crd = (crd & !0x1F) | 0x02;
        }
        let mut hdr = Hdr::new(if self.faults.bad_type { FlitType::IoPayload } else { FlitType::CacheMem });
        hdr.prior_payload = self.prior_payload ^ self.faults.bad_prior;
        self.prior_payload = true;
        hdr.seq = self.seq;
        self.seq = (self.seq + 1) & 0x3FF;
        self.stats.0 += 1;
        Flit { hdr, slots, crd }
    }

    pub fn rx_flit(&mut self, f: &Flit) {
        // credits
        for (class, shift) in [(0usize, 0u32), (1, 5), (2, 10)] {
            let v = ((f.crd >> shift) & 0x1F) as u8;
            if let Some((idx, n)) = crd_dec(v) {
                let k = crd_chan(class, idx);
                if k.upstream() == (self.dir == Dir::Up) {
                    self.credits[k as usize] += n;
                }
            }
        }
        for s in &f.slots {
            match s {
                Slot::Msgs(_, ms) => {
                    for m in ms.iter().flatten() {
                        if m.kind.is_dh() {
                            self.rx_pend.push_back((*m, vec![]));
                        } else {
                            self.stats.1 += 1;
                            self.rx_out.push_back((*m, None));
                        }
                    }
                }
                Slot::Data(d) => {
                    if let Some(p) = self.rx_pend.front_mut() {
                        p.1.push(*d);
                        if p.1.len() == 4 {
                            let (m, ch) = self.rx_pend.pop_front().expect("pend");
                            let mut data = [0u8; 64];
                            for (i, c) in ch.iter().enumerate() {
                                data[16 * i..16 * i + 16].copy_from_slice(c);
                            }
                            self.stats.1 += 1;
                            self.rx_out.push_back((m, Some(data)));
                        }
                    }
                }
                Slot::LlCtrl(..) => {}
            }
        }
        let _ = self.roll_rx;
    }
}
