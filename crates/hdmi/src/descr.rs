// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The receive side of HDMI 2.0 scrambling (H20 6.1.2, 6.1.3.1): a streaming descrambler that turns a scrambled character stream back into the
//! canonical 1.4 stream the existing link tracker and checker are built on, and reports scrambling level defects ([`DFault`]). Only the first defect after a
//! good SSCP is recorded: the stream is unusable (the inner checker is not fed) until the next SSCP, so one defect gives one report. The output lags two
//! clocks: the trailing guard band of an island is only known when the control period after it starts (the spec warns it can alias TERC4 data).

use crate::Ps;
use crate::scramble::*;
use crate::stream::Triple;
use crate::tmds::{self, VideoEnc};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DFault {
    /// A scrambled control code (Table 6-17) while scrambling is not enabled.
    ScrambledWhileOff,
    /// An unscrambled run of `len` characters, not 8, in a scrambled stream.
    SscpLength { len: u32 },
    /// Unscrambled control characters on only some of the data channels at the same clock.
    SscpChannels,
    /// The channel number of a descrambled control vector is not the channel it arrived on.
    ControlLane { ch: u8 },
    /// The IToggle bit of a scrambled control code differs from Table 6-15.
    Toggle { ch: u8 },
    /// A scrambled video character differs from the encoder output for its byte.
    VideoBalance { ch: u8 },
    /// A guard band, or a scrambled control code without an SSCP before it: the scramblers are out of step.
    Desync,
}

/// One item of the descrambled output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Out {
    pub t: Ps,
    pub tri: Triple,
    /// False while the stream is unusable: the inner checker must not see it.
    pub valid: bool,
    /// First valid item after an unusable stretch: the inner checker restarts here.
    pub restart: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum St {
    Ctrl,
    Video,
    Island,
}

#[derive(Clone, Copy, Debug)]
struct Item {
    t: Ps,
    raw: Triple,
    lfsr: [u16; 3],
    tri: Triple,
    valid: bool,
}

#[derive(Clone, Copy)]
enum Cls {
    Plain,
    Scv([u8; 3]),
    MixedCtl,
    Data,
}

#[derive(Clone, Debug)]
pub struct Descr {
    /// Scrambling_Enable as the sink holds it.
    pub enabled: bool,
    /// Scrambled control codes have been received (scrambled mode).
    pub scrambled: bool,
    lfsr: [u16; 3],
    cnt: [i8; 3],
    enc: [VideoEnc; 3],
    canon: [VideoEnc; 3],
    st: St,
    run: u32,
    after_sscp: bool,
    /// Characters of the current island seen so far (the second leading guard band character is a TMDS character, not TERC4 data).
    isl_n: u32,
    synced: bool,
    usable: bool,
    restart: bool,
    q: VecDeque<Item>,
    pub faults: Vec<(Ps, DFault)>,
    /// Completion times of every SSCP (the 8th unscrambled character).
    pub sscps: Vec<Ps>,
    /// Time of the first scrambled control code.
    pub first_scrambled: Option<Ps>,
}

impl Default for Descr {
    fn default() -> Descr {
        Descr::new()
    }
}

impl Descr {
    pub fn new() -> Descr {
        Descr {
            enabled: false,
            scrambled: false,
            lfsr: SEEDS,
            cnt: [0; 3],
            enc: [VideoEnc::new(); 3],
            canon: [VideoEnc::new(); 3],
            st: St::Ctrl,
            run: 0,
            after_sscp: false,
            isl_n: 0,
            synced: false,
            usable: true,
            restart: false,
            q: VecDeque::new(),
            faults: Vec::new(),
            sscps: Vec::new(),
            first_scrambled: None,
        }
    }

    /// Scrambling_Enable written by the source.
    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        if !on {
            self.scrambled = false;
            self.synced = false;
            self.after_sscp = false;
        }
    }

    /// False between a defect and the next SSCP (the stream is unusable).
    pub fn usable(&self) -> bool {
        self.usable
    }

    fn fault(&mut self, t: Ps, f: DFault) {
        if self.usable {
            self.faults.push((t, f));
            self.usable = false;
        }
    }

    fn advance(&mut self) {
        for l in &mut self.lfsr {
            *l = lfsr8(*l);
        }
    }

    fn drain(&mut self) -> Vec<Out> {
        let mut v = Vec::new();
        while self.q.len() > 2 {
            let it = self.q.pop_front().unwrap();
            let restart = self.restart && it.valid;
            if restart {
                self.restart = false;
            }
            v.push(Out { t: it.t, tri: it.tri, valid: it.valid, restart });
        }
        v
    }

    fn end_run(&mut self, t: Ps) {
        let len = self.run;
        self.run = 0;
        if self.scrambled && len != 0 && len < 8 {
            self.fault(t, DFault::SscpLength { len });
        }
    }

    /// Process one clock; returns the items that left the two-clock delay line.
    pub fn step(&mut self, t: Ps, raw: Triple) -> Vec<Out> {
        let plain = raw.map(is_plain_control);
        let scv = raw.map(scv_of);
        let cls = if plain.iter().all(|&p| p) {
            Cls::Plain
        } else if scv.iter().all(Option::is_some) {
            Cls::Scv([scv[0].unwrap(), scv[1].unwrap(), scv[2].unwrap()])
        } else if plain.iter().any(|&p| p) || scv.iter().any(Option::is_some) {
            Cls::MixedCtl
        } else {
            Cls::Data
        };
        let mut item = Item { t, raw, lfsr: self.lfsr, tri: raw, valid: self.usable };
        if self.st != St::Ctrl && matches!(cls, Cls::Plain | Cls::Scv(_)) {
            if self.st == St::Island {
                self.relabel_trailing_guard();
            }
            self.st = St::Ctrl;
            self.run = 0;
        }
        match self.st {
            St::Ctrl => match cls {
                Cls::Plain => {
                    self.run += 1;
                    self.enc = [VideoEnc::new(); 3];
                    if self.enabled && self.run == 8 {
                        self.lfsr = SEEDS;
                        self.cnt = [0; 3];
                        self.after_sscp = true;
                        self.synced = true;
                        self.sscps.push(t);
                        if !self.usable {
                            self.usable = true;
                            self.restart = true;
                        }
                    } else if self.scrambled && self.run == 9 {
                        self.fault(t, DFault::SscpLength { len: 9 });
                    } else if self.enabled && self.run > 8 {
                        self.lfsr = SEEDS;
                    }
                    item.valid = self.usable;
                }
                Cls::Scv(s) => {
                    self.end_run(t);
                    self.enc = [VideoEnc::new(); 3];
                    self.control_code(t, s, &mut item);
                }
                Cls::MixedCtl => {
                    self.end_run(t);
                    if self.scrambled || self.enabled {
                        self.fault(t, DFault::SscpChannels);
                    }
                    item.valid = false;
                }
                Cls::Data => {
                    self.end_run(t);
                    self.leading_guard(t, &mut item);
                }
            },
            St::Video => {
                let mut tri = raw;
                if self.scrambled {
                    let lf = self.lfsr;
                    for ch in 0..3 {
                        let c = raw[ch];
                        if tmds::is_video_char(c) {
                            let d = tmds::decode_video(c);
                            let mut e = self.enc[ch];
                            if e.encode(d) != c {
                                self.fault(t, DFault::VideoBalance { ch: ch as u8 });
                            }
                            self.enc[ch] = e;
                            tri[ch] = self.canon[ch].encode(d ^ mask8(lf[ch]));
                        }
                    }
                    self.advance();
                }
                item.tri = tri;
                item.valid = self.usable;
            }
            St::Island => {
                let mut tri = raw;
                if self.scrambled {
                    let lf = self.lfsr;
                    if self.isl_n == 1 {
                        // the second leading guard band character: ch0 TERC4 of the guard nibble, ch1 / ch2 TMDS characters of 0x55
                        let n0 = tmds::decode_terc4(raw[0]).map_or(0xC, |n| (n ^ mask4(lf[0])) & 0xF);
                        tri = [tmds::island_guard_ch0(n0 & 1 != 0, n0 & 2 != 0), tmds::ISLAND_GUARD, tmds::ISLAND_GUARD];
                        self.track(1, raw[1]);
                        self.track(2, raw[2]);
                    } else {
                        for ch in 0..3 {
                            if let Some(n) = tmds::decode_terc4(raw[ch]) {
                                tri[ch] = tmds::terc4((n ^ mask4(lf[ch])) & 0xF);
                            }
                        }
                    }
                    self.advance();
                }
                self.isl_n += 1;
                item.tri = tri;
                item.valid = self.usable;
            }
        }
        self.q.push_back(item);
        self.drain()
    }

    fn control_code(&mut self, t: Ps, s: [u8; 3], item: &mut Item) {
        if !self.enabled {
            self.fault(t, DFault::ScrambledWhileOff);
            item.valid = false;
            return;
        }
        if (!self.scrambled && !self.after_sscp) || !self.synced {
            self.fault(t, DFault::Desync);
            item.valid = false;
            return;
        }
        self.scrambled = true;
        self.after_sscp = false;
        self.first_scrambled.get_or_insert(t);
        let lf = self.lfsr;
        let mut d = [0u8; 3];
        for ch in 0..3 {
            let cv = (s[ch] >> 1) ^ mask_cv(lf[ch]);
            if cv & 3 != ch as u8 {
                self.fault(t, DFault::ControlLane { ch: ch as u8 });
            }
            d[ch] = cv >> 2;
            let (tog, cnt) = itoggle(self.cnt[ch], lf[ch] & 0x8000 != 0);
            if s[ch] & 1 != u8::from(tog) {
                self.fault(t, DFault::Toggle { ch: ch as u8 });
            }
            self.cnt[ch] = cnt;
        }
        item.tri = d.map(|v| tmds::control(v & 2 != 0, v & 1 != 0));
        item.valid = self.usable;
        self.advance();
    }

    fn leading_guard(&mut self, t: Ps, item: &mut Item) {
        let raw = item.raw;
        self.after_sscp = false;
        if !self.scrambled {
            self.st = if raw[2] == tmds::VIDEO_GUARD[2] { St::Video } else { St::Island };
            self.canon = [VideoEnc::new(); 3];
            item.valid = self.usable;
            return;
        }
        let lf = self.lfsr;
        let dec = |ch: usize| if tmds::is_video_char(raw[ch]) { tmds::decode_video(raw[ch]) ^ mask8(lf[ch]) } else { 0 };
        let video = dec(2) == VIDEO_GUARD8[2];
        let mut ok = true;
        if video {
            for ch in 0..3 {
                ok &= dec(ch) == VIDEO_GUARD8[ch];
                self.track(ch, raw[ch]);
            }
            item.tri = tmds::VIDEO_GUARD;
            self.st = St::Video;
            self.canon = [VideoEnc::new(); 3];
        } else {
            let n0 = tmds::decode_terc4(raw[0]).map(|n| (n ^ mask4(lf[0])) & 0xF);
            ok &= matches!(n0, Some(n) if n & 0xC == 0xC);
            for (ch, &c) in raw.iter().enumerate().skip(1) {
                ok &= dec(ch) == ISLAND_GUARD8;
                self.track(ch, c);
            }
            let n = n0.unwrap_or(0xC);
            item.tri = [tmds::island_guard_ch0(n & 1 != 0, n & 2 != 0), tmds::ISLAND_GUARD, tmds::ISLAND_GUARD];
            self.st = St::Island;
            self.isl_n = 1;
        }
        if !ok {
            self.fault(t, DFault::Desync);
        }
        item.valid = self.usable;
        self.advance();
    }

    fn track(&mut self, ch: usize, c: tmds::Ch) {
        if tmds::is_video_char(c) {
            let mut e = self.enc[ch];
            e.encode(tmds::decode_video(c));
            self.enc[ch] = e;
        }
    }

    fn relabel_trailing_guard(&mut self) {
        if !self.scrambled {
            return;
        }
        let n = self.q.len();
        for k in 0..2.min(n) {
            let it = &mut self.q[n - 1 - k];
            let n0 = tmds::decode_terc4(it.raw[0]).map_or(0xC, |v| (v ^ mask4(it.lfsr[0])) & 0xF);
            it.tri = [tmds::island_guard_ch0(n0 & 1 != 0, n0 & 2 != 0), tmds::ISLAND_GUARD, tmds::ISLAND_GUARD];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first 32 LFSR output values of Table 6-10 (channel 0, 1, 2).
    const T610: [[u16; 3]; 32] = [
        [0xFFFF, 0xFFFE, 0xFFFD], [0x77EB, 0x76EB, 0x75EB], [0x4B7C, 0x737D, 0x3B7E], [0xA445, 0x3D78, 0xAE3E], [0xDDBD, 0x3838, 0x2EB6], [0xEDCE, 0xA03D, 0x7628],
        [0xFEFA, 0x45B9, 0xB07D], [0x4AEA, 0x094A, 0xCDAA], [0x0A44, 0x8A08, 0x32DD], [0xCC0B, 0x5095, 0xCD36], [0xABDC, 0x355C, 0xAEDD], [0x14B3, 0xE431, 0xCDB6],
        [0x9B17, 0xC1F2, 0x2EDD], [0xBF87, 0x72D0, 0x1D28], [0x67A4, 0xA879, 0xC01F], [0xCC6F, 0xF9B0, 0xA7D1], [0xCFDC, 0xA8ED, 0x01BE], [0x34DF, 0x6DB0, 0x8601],
        [0x5F30, 0x5064, 0x4198], [0xC052, 0xC45C, 0xC84E], [0xEAD1, 0x04D5, 0x0ED8], [0x49FD, 0x3504, 0xB00F], [0x5547, 0xBC31, 0xBFAA], [0x3F59, 0x99A7, 0x4AA4],
        [0x693A, 0x7F85, 0x4444], [0x3A60, 0xDD75, 0xCC4B], [0x883F, 0x25CE, 0xEBDC], [0x1797, 0xBE22, 0x7CFC], [0xF714, 0xFAA5, 0xEC76], [0x64E2, 0xF5EE, 0x7EFB],
        [0xC26C, 0xEEE0, 0x9B74], [0xA4D3, 0x98F9, 0xDC87],
    ];

    #[test]
    fn lfsr_matches_table_6_10() {
        let mut s = SEEDS;
        for (i, row) in T610.iter().enumerate() {
            assert_eq!(s, *row, "output value {i}");
            s = s.map(lfsr8);
        }
    }

    #[test]
    fn control_codes_are_disjoint_from_video_and_terc4_characters() {
        for c in SCV_CODE {
            assert!(!tmds::is_video_char(c) && tmds::decode_terc4(c).is_none() && !is_plain_control(c), "{c:010b}");
        }
        for (i, c) in SCV_CODE.iter().enumerate() {
            assert_eq!(SCV_CODE[i ^ 1], !c & 0x3FF, "odd SCV is the complement (IToggle)");
        }
    }

    #[test]
    fn scrambled_period_roundtrips_through_the_descrambler() {
        let mut tx = ScrTx::new();
        let mut canon: Vec<Triple> = Vec::new();
        let ctl = tmds::control_triple(false, false, 0);
        canon.extend(std::iter::repeat_n(ctl, 20));
        canon.extend(std::iter::repeat_n(tmds::control_triple(false, false, tmds::CTL_VIDEO), 8));
        canon.extend([tmds::VIDEO_GUARD; 2]);
        let mut e = [VideoEnc::new(); 3];
        for i in 0..40u8 {
            canon.push([e[0].encode(i * 3), e[1].encode(i ^ 0x5A), e[2].encode(255 - i)]);
        }
        canon.extend(std::iter::repeat_n(ctl, 20));
        let out = scramble_stream(&mut tx, &canon, |i| i < 8);
        let mut d = Descr::new();
        d.set_enabled(true);
        let mut got: Vec<Out> = Vec::new();
        for (i, t) in out.iter().enumerate() {
            got.extend(d.step(i as Ps, *t));
        }
        assert!(d.faults.is_empty(), "{:?}", d.faults);
        assert_eq!(d.sscps.len(), 1);
        for (i, o) in got.iter().enumerate() {
            assert_eq!(o.tri, canon[i], "clock {i}");
        }
    }

    #[test]
    fn a_short_sscp_is_one_fault_and_gates_the_rest() {
        let mut tx = ScrTx::new();
        let ctl = tmds::control_triple(false, false, 0);
        let canon: Vec<Triple> = vec![ctl; 60];
        let out = scramble_stream(&mut tx, &canon, |i| i < 8 || (30..37).contains(&i));
        let mut d = Descr::new();
        d.set_enabled(true);
        for (i, t) in out.iter().enumerate() {
            d.step(i as Ps, *t);
        }
        assert_eq!(d.faults.len(), 1, "{:?}", d.faults);
        assert!(matches!(d.faults[0].1, DFault::SscpLength { len: 7 }));
    }
}
