// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 256B flit checker (CXL-XF*): flit header, CRD field, Empty flits, slot formats, packing rules and the Latency-Optimized half consumption rule.

use crate::flex::Dir;
use crate::flit256::*;
use crate::msg::Kind;
use crate::mutation::{skip, th};
use crate::report::Reporter;
use crate::rules::Rule;

/// Which path of the port a flit came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
    CacheMem,
    Io,
    Almp,
    Nop,
}

#[derive(Clone, Copy, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum X2Ev {
    Flit(Dir, Src, [u8; BODY]),
    /// A retransmitted flit: its content was judged when it was first sent, only the Prior Flit Type bookkeeping applies.
    Replay(Dir, [u8; BODY]),
    /// A Latency-Optimized flit half (0 even, 1 odd) of the flit with this sequence number was consumed; `crc_ok`: its CRC passed (after FEC if corrected);
    /// `replayed`: the consumption happened from a retransmitted flit.
    Consume { dir: Dir, seq: u16, half: u8, crc_ok: bool, replayed: bool },
    /// The 256 bytes of a flit as a transmitter sent them (CRC, FEC included).
    Wire(Dir, [u8; crate::phy256::WIRE]),
}

#[derive(Debug)]
pub struct Chk256 {
    pub r: Reporter,
    pub lopt: bool,
    prev_payload: [Option<bool>; 2],
    owed: [usize; 2],
    credits: [[i64; 12]; 2],
    prev_d: [[usize; 12]; 2],
    consumed: Vec<(Dir, u16, u8)>,
    /// The valid messages of the cachemem flits seen so far (drained by the monitor).
    pub msgs: Vec<(Dir, crate::msg::Msg)>,
    /// Flits whose CRC field was inverted for containment (6.2.3.2).
    pub containment: u64,
}

fn group_slots(lopt: bool) -> [(usize, usize); 4] {
    // inclusive-exclusive slot ranges of A, B, C, D
    if lopt { [(0, 4), (4, 8), (7, 12), (12, 15)] } else { [(0, 4), (4, 8), (8, 12), (12, 15)] }
}

impl Chk256 {
    pub fn new(lopt: bool) -> Chk256 {
        Chk256 { r: Reporter::new(), lopt, prev_payload: [None; 2], owed: [0; 2], credits: [[0; 12]; 2], prev_d: [[0; 12]; 2], consumed: vec![], msgs: vec![], containment: 0 }
    }

    pub fn feed(&mut self, ev: X2Ev) {
        match ev {
            X2Ev::Flit(d, src, body) => self.flit(d, src, &body),
            X2Ev::Replay(d, body) => {
                let i = d.idx();
                let hdr = Hdr::unpack(&body[..2]);
                if let Some(p) = self.prev_payload[i] {
                    self.r.chk(Rule::PriorFlitType, hdr.prior_payload == p, || format!("{d:?} Prior Flit Type {} but the previous flit was {}", hdr.prior_payload as u8, if p { "a payload flit" } else { "NOP / IDLE" }));
                }
                self.prev_payload[i] = Some(true);
            }
            X2Ev::Wire(d, w) => self.wire(d, &w),
            X2Ev::Consume { dir, seq, half, crc_ok, replayed } => {
                let dup = self.consumed.contains(&(dir, seq, half)) && !replayed;
                self.r.chk(Rule::LoptConsume, crc_ok && !dup, || format!("{dir:?} half {half} of flit {seq} consumed with crc_ok={crc_ok}, duplicate={dup}"));
                if replayed && self.consumed.contains(&(dir, seq, half)) {
                    self.r.fail(Rule::LoptConsume, || format!("{dir:?} half {half} of flit {seq} consumed again from the retransmission"));
                }
                if half == 1 && !self.consumed.contains(&(dir, seq, 0)) && !replayed {
                    // the odd half before the even half: only legal if the even half is consumed in the same instant (not modelled): report
                    self.r.fail(Rule::LoptConsume, || format!("{dir:?} odd half of flit {seq} consumed before the even half"));
                }
                self.consumed.push((dir, seq, half));
            }
        }
    }

    /// CRC and FEC of a flit as sent (6.2.3.1, 6.2.3.2). An inverted CRC field (every bit) is the legal containment marker: the FEC is then computed over the inverted CRC.
    fn wire(&mut self, d: Dir, w: &[u8; crate::phy256::WIRE]) {
        use crate::phy256::{crc_ok, fec};
        let lopt = self.lopt;
        let crc_span: [std::ops::Range<usize>; 2] = if lopt { [122..128, 250..256] } else { [242..250, 242..250] };
        let (a, b) = crc_ok(w, lopt);
        let mut bad = [!a, !b];
        if !lopt {
            bad[1] = false;
        }
        for h in 0..2 {
            if bad[h] {
                // an inverted CRC field is accepted (the receiver rejects the flit: that is the point)
                let mut t = *w;
                for i in crc_span[h].clone() {
                    t[i] = !t[i];
                }
                let (ta, tb) = crc_ok(&t, lopt);
                let inv_ok = if h == 0 { ta } else { tb };
                if inv_ok && !skip("CXL-XF13", 0) {
                    bad[h] = false;
                    self.containment += 1;
                }
            }
        }
        self.r.chk(Rule::FlitCrc256, !(bad[0] || bad[1]), || format!("{d:?} 256B flit: CRC does not match the flit (even half bad {}, odd half bad {})", bad[0], bad[1]));
        let mut pre = [0u8; 250];
        let (fr, got): (std::ops::Range<usize>, [u8; 6]) = if lopt {
            pre[..244].copy_from_slice(&w[..244]);
            pre[244..].copy_from_slice(&w[250..]);
            (244..250, w[244..250].try_into().expect("6"))
        } else {
            pre.copy_from_slice(&w[..250]);
            (250..256, w[250..256].try_into().expect("6"))
        };
        let _ = fr;
        self.r.chk(Rule::FlitFec256, fec(&pre) == got, || format!("{d:?} 256B flit: the FEC bytes are not the ECC of the other 250 bytes"));
    }

    fn flit(&mut self, d: Dir, src: Src, b: &[u8; BODY]) {
        let i = d.idx();
        let hdr = Hdr::unpack(&b[..2]);
        let want_ty = match src {
            Src::CacheMem => FlitType::CacheMem,
            Src::Io => FlitType::IoPayload,
            Src::Almp => FlitType::Almp,
            Src::Nop => FlitType::Nop,
        };
        self.r.chk(Rule::FlitType256, hdr.ty == want_ty, || format!("{d:?} flit from the {src:?} path carries Flit Type {:?}", hdr.ty));
        if let Some(p) = self.prev_payload[i] {
            self.r.chk(Rule::PriorFlitType, hdr.prior_payload == p, || format!("{d:?} Prior Flit Type {} but the previous flit was {}", hdr.prior_payload as u8, if p { "a payload flit" } else { "NOP / IDLE" }));
        }
        self.prev_payload[i] = Some(src != Src::Nop);
        match src {
            Src::Almp => {
                let zero = b[6..].iter().all(|x| *x == 0);
                self.r.chk(Rule::AlmpPlacement256, zero && b[0] >> 6 == 3, || format!("{d:?} ALMP flit has data outside bytes 2 to 5"));
            }
            Src::CacheMem => self.cachemem(d, b, hdr),
            _ => {}
        }
    }

    fn cachemem(&mut self, d: Dir, b: &[u8; BODY], hdr: Hdr) {
        let i = d.idx();
        let (fl, owed_out) = Flit::decode(b, d, self.lopt, self.owed[i]);
        let owed_in = self.owed[i];
        let crd = fl.crd;
        // CRD encodings
        let f0 = (crd & 0x1F) as u8;
        let f1 = ((crd >> 5) & 0x1F) as u8;
        let f2 = ((crd >> 10) & 0x1F) as u8;
        let ok = crd_valid(f0, true) && crd_valid(f1, false) && crd_valid(f2, false) && crd >> 15 == 0;
        self.r.chk(Rule::CrdEncoding, ok, || format!("{d:?} CRD field {crd:#06x} uses a reserved encoding"));
        // slot formats
        let mut msgs = 0;
        let mut data_slots = 0;
        let mut ctl = 0;
        let mut counts = [[0usize; 12]; 15];
        let mut owed_run = owed_in;
        let mut first_free: [[Option<usize>; 12]; 4] = [[None; 12]; 4];
        for (s, sl) in fl.slots.iter().enumerate() {
            let h = s == 0 || (self.lopt && s == 8);
            match sl {
                Slot::Data(_) => {
                    data_slots += 1;
                    owed_run = owed_run.saturating_sub(1);
                }
                Slot::LlCtrl(..) => {
                    ctl += 1;
                    if !h {
                        self.r.fail(Rule::SlotFormat256, || format!("{d:?} slot {s} uses the LLCTRL format outside an H-slot"));
                    }
                }
                Slot::Msgs(f, ms) => {
                    let valid_fmt = slot_format(d, *f, s, self.lopt).is_some() && !((*f == 8 || (9..=11).contains(f)) && !h);
                    if !valid_fmt {
                        self.r.fail(Rule::SlotFormat256, || format!("{d:?} slot {s} format {f} is not defined for this direction / slot"));
                        continue;
                    }
                    let fmt = slot_format(d, *f, s, self.lopt).expect("fmt");
                    if let Some(lay) = crate::slots::fmt256(*f) {
                        let start = if s == 0 { 2 } else { 16 * s };
                        let room = if self.lopt && s == 8 { 12 } else { 16 * (s + 1) - start };
                        let mut raw = [0u8; 16];
                        raw[..room].copy_from_slice(&b[start..start + room]);
                        if let Some(bit) = crate::slots::reserved_bit_set(lay, fmt.len(), 4, room * 8, &raw) {
                            self.r.fail(Rule::SlotReserved, || format!("{d:?} slot {s} (format {f}) has the reserved bit {bit} set"));
                        }
                    }
                    let g = s / 4;
                    let owed_before = owed_run;
                    for (pos, k) in fmt.iter().enumerate() {
                        let m = ms.get(pos).copied().flatten();
                        match m {
                            Some(m) => {
                                self.msgs.push((d, m));
                                msgs += 1;
                                counts[s][*k as usize] += 1;
                                if let Some(fs) = first_free[g][*k as usize] {
                                    self.r.fail(Rule::TightPacking256, || format!("{d:?} slot {s}: {} packed though slot {fs} of the group had a free position for it", k.name()));
                                }
                                if k.is_dh() {
                                    if h {
                                        self.r.chk(Rule::DhInHSlot, owed_before <= th("CXL-XF6", 0, 16) as usize, || format!("{d:?} data header in H-slot {s} with {owed_before} data slots still to send"));
                                    }
                                    owed_run += 4;
                                }
                                if let Some((p, c)) = crd_class(m.kind).map(|x| (0usize, x)) {
                                    let _ = (p, c);
                                }
                                let e = &mut self.credits[i][m.kind as usize];
                                *e -= 1;
                                if *e < 0 {
                                    let kk = m.kind;
                                    self.r.fail(Rule::CreditAccounting256, || format!("{d:?} {} sent without a credit", kk.name()));
                                    *e = 0;
                                }
                            }
                            None => {
                                if first_free[g][*k as usize].is_none() {
                                    first_free[g][*k as usize] = Some(s);
                                }
                                if pos == 0 && is_dh_format(*f) {
                                    self.r.fail(Rule::DhFirstValid, || format!("{d:?} slot {s} data header format {f} with the first message invalid"));
                                }
                            }
                        }
                    }
                }
            }
        }
        // slot-7 split of the LOpt flit
        // Empty flit
        let empty_marker = f0 == 1;
        let nothing = msgs == 0 && data_slots == 0 && ctl == 0 && (crd >> 5) == 0 && f0 == 0;
        if empty_marker {
            self.r.chk(Rule::EmptyFlit, msgs == 0 && data_slots == 0 && ctl == 0 && (crd >> 5) == 0, || format!("{d:?} Empty flit with content: {msgs} messages, {data_slots} data slots, CRD {crd:#06x}"));
        }
        if nothing {
            self.r.fail(Rule::EmptyFlit, || format!("{d:?} flit without messages, data or credit return is not marked Empty"));
        }
        // max messages per rolling 128B group
        let ranges = group_slots(self.lopt);
        let win = |a: usize, c: usize, counts: &[[usize; 12]; 15], k: usize| -> usize {
            let mut seen = [false; 15];
            let mut n = 0;
            for g in [a, c] {
                for s in ranges[g].0..ranges[g].1 {
                    if !seen[s] {
                        seen[s] = true;
                        n += counts[s][k];
                    }
                }
            }
            n
        };
        for k in Kind::ALL {
            let ki = k as usize;
            let mx = th("CXL-XF7", ki as u32, max_group(k) as i64) as usize;
            let mut worst = 0;
            for (a, c) in [(0, 1), (1, 2), (2, 3)] {
                worst = worst.max(win(a, c, &counts, ki));
            }
            // DA: slots 12..14 of the previous flit and 0..3 of this one
            let da = self.prev_d[i][ki] + (0..4).map(|s| counts[s][ki]).sum::<usize>();
            worst = worst.max(da);
            self.r.chk(Rule::MaxMessages128, worst <= mx, || format!("{d:?} {worst} {} messages in a 128B group, maximum {mx}", k.name()));
            self.prev_d[i][ki] = (12..15).map(|s| counts[s][ki]).sum();
        }
        // credit returns of this flit apply to the peer's transmit channels
        for (class, shift) in [(0usize, 0u32), (1, 5), (2, 10)] {
            if let Some((idx, n)) = crd_dec(((crd >> shift) & 0x1F) as u8) {
                let k = crd_chan(class, idx);
                self.credits[d.other().idx()][k as usize] += n as i64;
            }
        }
        let _ = hdr;
        self.owed[i] = owed_out;
    }
}
