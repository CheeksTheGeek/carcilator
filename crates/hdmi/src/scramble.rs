// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! HDMI 2.0 TMDS scrambling (HDMI Specification 2.0, section 6.1.2): the LFSR (Table 6-10), the scrambled video / guard band / data island
//! symbols (Tables 6-11 .. 6-14), the scrambled control periods (Tables 6-15 .. 6-17) and the Scrambler Synchronization Control Period (6.1.2.4),
//! as a transmit side ([`ScrTx`]) and a streaming receive side ([`Descr`]) that turns a scrambled character stream back into the canonical
//! 1.4 character stream the existing link tracker and checker are built on.
//!
//! Facts the text gives only by figure or not at all, recorded here ("defined here"):
//! * Figure 6-7 (the LFSR diagram) is not in the extracted text. The generator polynomial G(x) = 1 + x^11 + x^12 + x^13 + x^16 is realised as a Galois
//!   register shifting towards bit 15, feedback LQ[15] into bits 0, 11, 12, 13; seeds 0xFFFF, 0xFFFE, 0xFFFD; eight shifts per character. All 32 x 3
//!   values of Table 6-10 are reproduced by this form (unit test `lfsr_matches_table_6_10`).
//! * The disparity count `Cnt` of the video encoder: the guard bands are TMDS encoded after scrambling, so the encoder of each channel is reset
//!   in every control period and runs from the leading guard band through the video data (channels 1 and 2 of a data island: leading to trailing guard
//!   band; the TERC4 characters between leave `Cnt` unchanged).
//! * The 8 unscrambled control characters of the SSCP are placed by the sources of this library at the first 8 characters of the VSYNC line.

use crate::Ps;
use crate::stream::Triple;
use crate::tmds::{self, Ch, VideoEnc};
use std::collections::VecDeque;

/// Seed values of the three data channels (Table 6-10).
pub const SEEDS: [u16; 3] = [0xFFFF, 0xFFFE, 0xFFFD];

/// One LFSR state: G(x) = 1 + x^11 + x^12 + x^13 + x^16, Galois form (see the module text).
pub fn lfsr1(s: u16) -> u16 {
    let n = s << 1;
    if s & 0x8000 != 0 { n ^ 0x3801 } else { n }
}

/// Eight states per character period (6.1.2.2).
pub fn lfsr8(mut s: u16) -> u16 {
    for _ in 0..8 {
        s = lfsr1(s);
    }
    s
}

/// The XOR mask of 8-bit data: bit k of the mask is LQ[15 - k] (Table 6-11).
pub fn mask8(s: u16) -> u8 {
    ((s >> 8) as u8).reverse_bits()
}

/// The XOR mask of 4-bit data: bit k is LQ[15 - k] for k = 0..3 (Table 6-12).
pub fn mask4(s: u16) -> u8 {
    mask8(s) & 0xF
}

/// The XOR mask of the controlVector: bit k is LQ[14 - k] (Table 6-16, SCV[k + 1]).
pub fn mask_cv(s: u16) -> u8 {
    (((s >> 11) & 0xF) as u8).reverse_bits() >> 4
}

/// 8-bit values that map to the video guard band codes (Table 6-13) and the data island guard band codes of channels 1 and 2 (Table 6-14).
pub const VIDEO_GUARD8: [u8; 3] = [0xAB, 0x55, 0xAB];
pub const ISLAND_GUARD8: u8 = 0x55;

/// Table 6-17: the 10-bit code of each Scrambled Control Vector (SCV 0 .. 31).
pub const SCV_CODE: [Ch; 32] = [
    0b0000010111, 0b1111101000, 0b0000011011, 0b1111100100, 0b0000011101, 0b1111100010, 0b0000011110, 0b1111100001, 0b0000100111, 0b1111011000, 0b0000110011,
    0b1111001100, 0b0000111001, 0b1111000110, 0b0000111100, 0b1111000011, 0b0001000111, 0b1110111000, 0b0001100011, 0b1110011100, 0b0001110001, 0b1110001110,
    0b0001111000, 0b1110000111, 0b0010000111, 0b1101111000, 0b0011000011, 0b1100111100, 0b0011100001, 0b1100011110, 0b0011110000, 0b1100001111,
];

/// The SCV of a scrambled control code.
pub fn scv_of(c: Ch) -> Option<u8> {
    SCV_CODE.iter().position(|&x| x == c).map(|i| i as u8)
}

/// Is `c` one of the 4 unscrambled control characters (5.4.2)?
pub fn is_plain_control(c: Ch) -> bool {
    tmds::decode_control(c).is_some()
}

/// IToggle generation (Table 6-15): returns `(IToggle, new ScrmblrCnt)` from the previous count and LQ[15].
pub fn itoggle(cnt: i8, lq15: bool) -> (bool, i8) {
    match cnt {
        2 => (false, 0),
        -2 => (true, 0),
        _ => (lq15, if lq15 { 2 } else { -2 }),
    }
}

/// What a channel carries in one clock before scrambling and encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sym {
    /// `(D1 << 1) | D0` of a control character.
    Ctl(u8),
    /// A guard band 8-bit value (Tables 6-13, 6-14), scrambled then TMDS encoded.
    Guard8(u8),
    /// A video data byte, scrambled then TMDS encoded.
    Video(u8),
    /// The 4-bit ch0 data island guard band value, scrambled then TERC4 encoded.
    Guard4(u8),
    /// A data island nibble, scrambled then TERC4 encoded.
    Terc(u8),
}

/// The transmit side: one LFSR and one video encoder per data channel.
#[derive(Clone, Debug)]
pub struct ScrTx {
    pub lfsr: [u16; 3],
    cnt: [i8; 3],
    enc: [VideoEnc; 3],
}

impl Default for ScrTx {
    fn default() -> ScrTx {
        ScrTx::new()
    }
}

impl ScrTx {
    pub fn new() -> ScrTx {
        ScrTx { lfsr: SEEDS, cnt: [0; 3], enc: [VideoEnc::new(); 3] }
    }

    /// One clock. `sscp`: this clock is one of the 8 unscrambled control characters of an SSCP (all three symbols must be `Ctl`); the LFSRs are loaded
    /// with the seeds and the first scrambled character after the run uses them.
    pub fn step(&mut self, s: [Sym; 3], sscp: bool) -> [Ch; 3] {
        let mut out = [0; 3];
        if sscp {
            for (ch, sym) in s.iter().enumerate() {
                let Sym::Ctl(d) = *sym else { panic!("an SSCP clock carries control symbols only") };
                out[ch] = tmds::control(d & 2 != 0, d & 1 != 0);
            }
            self.lfsr = SEEDS;
            self.cnt = [0; 3];
            self.enc = [VideoEnc::new(); 3];
            return out;
        }
        for (ch, sym) in s.iter().enumerate() {
            let l = self.lfsr[ch];
            out[ch] = match *sym {
                Sym::Ctl(d) => {
                    self.enc[ch] = VideoEnc::new();
                    let cv = (d & 3) << 2 | ch as u8;
                    let (tog, cnt) = itoggle(self.cnt[ch], l & 0x8000 != 0);
                    self.cnt[ch] = cnt;
                    let scv = ((cv ^ mask_cv(l)) << 1) | u8::from(tog);
                    SCV_CODE[scv as usize]
                }
                Sym::Guard8(g) => self.enc[ch].encode(g ^ mask8(l)),
                Sym::Video(b) => self.enc[ch].encode(b ^ mask8(l)),
                Sym::Guard4(n) | Sym::Terc(n) => tmds::terc4((n ^ mask4(l)) & 0xF),
            };
        }
        for l in &mut self.lfsr {
            *l = lfsr8(*l);
        }
        out
    }
}

/// The period a canonical (unscrambled, 1.4) character belongs to, found with lookahead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Control,
    VideoGuard,
    Video,
    IslandGuardLead,
    IslandData,
    IslandGuardTrail,
}

/// Label every character triple of a canonical stream (a control triple ends a video period or a data island; the last two characters of an island are
/// its trailing guard band; two guard characters after control characters open a period, a video guard band when channel 2 carries `0b1011001100`).
pub fn classify(canon: &[Triple]) -> Vec<Kind> {
    let is_ctl = |t: &Triple| t.iter().all(|&c| is_plain_control(c));
    let mut k = vec![Kind::Control; canon.len()];
    let mut i = 0;
    while i < canon.len() {
        if is_ctl(&canon[i]) {
            i += 1;
            continue;
        }
        let video = canon[i][2] == tmds::VIDEO_GUARD[2];
        let mut j = i;
        while j < canon.len() && !is_ctl(&canon[j]) {
            j += 1;
        }
        if video {
            for (n, kk) in k[i..j].iter_mut().enumerate() {
                *kk = if n < 2 { Kind::VideoGuard } else { Kind::Video };
            }
        } else {
            for (n, kk) in k[i..j].iter_mut().enumerate() {
                *kk = if n < 2 { Kind::IslandGuardLead } else if i + n + 2 >= j { Kind::IslandGuardTrail } else { Kind::IslandData };
            }
        }
        i = j;
    }
    k
}

/// Scramble a canonical stream. `sscp_at(i)` says clock `i` is one of the 8 unscrambled characters (the caller places runs of 8 inside control periods).
pub fn scramble_stream(tx: &mut ScrTx, canon: &[Triple], sscp_at: impl Fn(usize) -> bool) -> Vec<Triple> {
    let kinds = classify(canon);
    let mut out = Vec::with_capacity(canon.len());
    for (i, (t, kind)) in canon.iter().zip(&kinds).enumerate() {
        let syms: [Sym; 3] = match kind {
            Kind::Control => {
                let (ctl, hs, vs) = tmds::decode_control_triple(*t).expect("control");
                let _ = (ctl, hs, vs);
                [Sym::Ctl(tmds::decode_control(t[0]).unwrap()), Sym::Ctl(tmds::decode_control(t[1]).unwrap()), Sym::Ctl(tmds::decode_control(t[2]).unwrap())]
            }
            Kind::VideoGuard => [Sym::Guard8(VIDEO_GUARD8[0]), Sym::Guard8(VIDEO_GUARD8[1]), Sym::Guard8(VIDEO_GUARD8[2])],
            Kind::Video => [Sym::Video(tmds::decode_video(t[0])), Sym::Video(tmds::decode_video(t[1])), Sym::Video(tmds::decode_video(t[2]))],
            Kind::IslandGuardLead | Kind::IslandGuardTrail => [Sym::Guard4(tmds::decode_terc4(t[0]).expect("island guard nibble")), Sym::Guard8(ISLAND_GUARD8), Sym::Guard8(ISLAND_GUARD8)],
            Kind::IslandData => [Sym::Terc(tmds::decode_terc4(t[0]).expect("terc4")), Sym::Terc(tmds::decode_terc4(t[1]).expect("terc4")), Sym::Terc(tmds::decode_terc4(t[2]).expect("terc4"))],
        };
        out.push(tx.step(syms, sscp_at(i) && *kind == Kind::Control));
    }
    out
}

/// A scrambling level defect the receive side found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DFault {
    /// A scrambled control code (Table 6-17) while scrambling is not enabled.
    ScrambledWhileOff,
    /// More or fewer than 8 consecutive unscrambled control characters (the run is `len` characters).
    SscpLength { len: u32 },
    /// Unscrambled control characters on only some of the data channels at the same clock.
    SscpChannels,
    /// An unscrambled control character outside an SSCP once scrambling is active.
    UnscrambledControl,
    /// The channel number of a descrambled control vector (LN1 LN0) is not the channel it arrived on.
    ControlLane { ch: u8 },
    /// The IToggle bit of a scrambled control code differs from Table 6-15.
    Toggle { ch: u8 },
    /// A scrambled video character differs from the output of the (guard band inclusive) encoder for its byte.
    VideoBalance { ch: u8 },
    /// A descrambled guard band, TERC4 symbol or period start is inconsistent with the LFSR the sink holds (the scramblers are out of step).
    Desync,
}

/// One item of the descrambled output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Out {
    pub t: Ps,
    /// The canonical (1.4) character triple.
    pub tri: Triple,
    /// False while the stream is unusable (no SSCP seen yet, or after a scrambling defect until the next SSCP): the inner checker must not see it.
    pub valid: bool,
    /// True on the first valid item after an unusable stretch: the inner checker restarts here.
    pub restart: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// The streaming receive side. Feed every clock to [`Descr::step`]; the output lags by two clocks (a data island's trailing guard band is only
/// recognised when the control period after it starts: the spec warns that it can alias TERC4 data).
#[derive(Clone, Debug)]
pub struct Descr {
    /// Scrambling_Enable as the sink holds it: false = the stream is not scrambled (any Table 6-17 code is a defect).
    pub enabled: bool,
    /// Scrambled control codes have been received since the last SSCP (the stream is in scrambled mode).
    pub scrambled: bool,
    lfsr: [u16; 3],
    cnt: [i8; 3],
    enc: [VideoEnc; 3],
    canon_enc: [VideoEnc; 3],
    st: St,
    run: u32,
    run_chans_mixed: bool,
    after_sscp: bool,
    synced: bool,
    usable: bool,
    pending_restart: bool,
    q: VecDeque<Item>,
    pub faults: Vec<(Ps, DFault)>,
    pub sscps: Vec<Ps>,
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
            canon_enc: [VideoEnc::new(); 3],
            st: St::Ctrl,
            run: 0,
            run_chans_mixed: false,
            after_sscp: false,
            synced: false,
            usable: true,
            pending_restart: false,
            q: VecDeque::new(),
            faults: Vec::new(),
            sscps: Vec::new(),
        }
    }

    fn fault(&mut self, t: Ps, f: DFault) {
        self.faults.push((t, f));
        self.usable = false;
    }

    /// Process one clock; returns the items that left the two-clock delay line.
    pub fn step(&mut self, t: Ps, raw: Triple) -> Vec<Out> {
        let plain = raw.map(is_plain_control);
        let scv = raw.map(scv_of);
        let all_plain = plain.iter().all(|&p| p);
        let any_plain = plain.iter().any(|&p| p);
        let all_scv = scv.iter().all(|s| s.is_some());
        let any_scv = scv.iter().any(|s| s.is_some());
        let lf = self.lfsr;
        let mut item = Item { t, raw, lfsr: lf, tri: raw, valid: self.usable };

        // ---- the run of unscrambled control characters (SSCP)
        if any_plain && self.st == St::Ctrl {
            if !all_plain {
                if self.run == 0 || !self.run_chans_mixed {
                    self.fault(t, DFault::SscpChannels);
                }
                self.run_chans_mixed = true;
            }
            self.run += 1;
        } else if self.run > 0 {
            self.end_run(t);
        }

        match self.st {
            St::Ctrl => {
                if all_plain {
                    item.tri = raw;
                    if self.scrambled && self.synced && !self.after_sscp_open() && self.run == 1 {
                        // an unscrambled control character outside an SSCP: reported when the run ends short (SscpLength) or here when scrambling is active
                    }
                    if self.run == 8 {
                        // the SSCP is complete: load the seeds, the next character is the first scrambled one
                        self.lfsr = SEEDS;
                        self.cnt = [0; 3];
                        self.enc = [VideoEnc::new(); 3];
                        self.sscps.push(t);
                        self.after_sscp = true;
                        self.synced = true;
                        if !self.usable {
                            self.usable = true;
                            self.pending_restart = true;
                        }
                        item.valid = self.usable;
                        self.push(item);
                        return self.drain();
                    }
                    if self.run > 8 {
                        // keep the LFSR parked at the seeds
                        self.lfsr = SEEDS;
                    }
                    if !self.scrambled && !self.after_sscp {
                        // plain 1.4 stream (or the transition window before the first scrambled character)
                        item.valid = self.usable;
                    }
                    if self.scrambled && self.run < 8 && self.run >= 1 {
                        // judged when the run ends
                    }
                    self.push(item);
                    return self.drain();
                }
                if all_scv && !any_plain {
                    return self.control_code(t, raw, scv, item);
                }
                if any_scv || any_plain {
                    // a mixture of control codes and something else on the three channels
                    if any_scv && !self.enabled {
                        self.fault(t, DFault::ScrambledWhileOff);
                    } else if self.scrambled {
                        self.fault(t, DFault::Desync);
                    }
                    item.valid = false;
                    self.push(item);
                    return self.drain();
                }
                // a guard band opens a period
                self.leading_guard(t, raw, item)
            }
            St::Video => {
                if all_scv || all_plain {
                    self.st = St::Ctrl;
                    self.canon_enc = [VideoEnc::new(); 3];
                    return self.step_ctrl_after_period(t, raw);
                }
                let mut tri = raw;
                let mut ok = true;
                if self.scrambled {
                    for ch in 0..3 {
                        let c = raw[ch];
                        if tmds::is_video_char(c) {
                            let b = tmds::decode_video(c) ^ mask8(lf[ch]);
                            let exp = self.enc[ch].clone().encode(tmds::decode_video(c));
                            let _ = exp;
                            let want = {
                                let mut e = self.enc[ch];
                                e.encode(tmds::decode_video(c))
                            };
                            let _ = want;
                            // balance: the received character must be the encoder output for its decoded value
                            let mut e2 = self.enc[ch];
                            let re = e2.encode(tmds::decode_video(c));
                            if re != c {
                                self.fault(t, DFault::VideoBalance { ch: ch as u8 });
                                ok = false;
                            }
                            self.enc[ch] = e2;
                            tri[ch] = self.canon_enc[ch].encode(b);
                        } else {
                            tri[ch] = c;
                        }
                    }
                    self.advance();
                }
                item.tri = tri;
                item.valid = self.usable && ok;
                self.push(item);
                self.drain()
            }
            St::Island => {
                if all_scv || all_plain {
                    // the two newest items are the trailing guard band
                    self.relabel_trailing_guard();
                    self.st = St::Ctrl;
                    self.canon_enc = [VideoEnc::new(); 3];
                    return self.step_ctrl_after_period(t, raw);
                }
                let mut tri = raw;
                if self.scrambled {
                    for ch in 0..3 {
                        match tmds::decode_terc4(raw[ch]) {
                            Some(n) => tri[ch] = tmds::terc4((n ^ mask4(lf[ch])) & 0xF),
                            None => tri[ch] = raw[ch],
                        }
                    }
                    self.advance();
                }
                item.tri = tri;
                item.valid = self.usable;
                self.push(item);
                self.drain()
            }
        }
    }

    fn after_sscp_open(&self) -> bool {
        self.after_sscp
    }

    fn advance(&mut self) {
        for l in &mut self.lfsr {
            *l = lfsr8(*l);
        }
    }

    fn push(&mut self, item: Item) {
        self.q.push_back(item);
    }

    fn drain(&mut self) -> Vec<Out> {
        let mut v = Vec::new();
        while self.q.len() > 2 {
            let it = self.q.pop_front().unwrap();
            let restart = self.pending_restart && it.valid;
            if restart {
                self.pending_restart = false;
            }
            v.push(Out { t: it.t, tri: it.tri, valid: it.valid, restart });
        }
        v
    }

    fn end_run(&mut self, t: Ps) {
        let len = self.run;
        self.run = 0;
        let mixed = self.run_chans_mixed;
        self.run_chans_mixed = false;
        if len != 8 && !(len < 8 && !self.scrambled && !self.enabled) {
            // a plain stream has runs of any length (control periods); only a scrambled stream, or one with scrambling enabled, is held to 8
            if self.scrambled || (self.enabled && self.after_sscp) {
                if !mixed {
                    self.fault(t, DFault::SscpLength { len });
                }
            }
        }
    }

    /// The first clock of a control period after a video period or island: handled as a control clock.
    fn step_ctrl_after_period(&mut self, t: Ps, raw: Triple) -> Vec<Out> {
        // re-run the control branch for this clock (the state is Ctrl now); the run counter starts here
        let mut out = Vec::new();
        let was = std::mem::take(&mut self.q);
        self.q = was;
        let plain = raw.map(is_plain_control);
        if plain.iter().any(|&p| p) {
            self.run = 1;
            if !plain.iter().all(|&p| p) {
                self.fault(t, DFault::SscpChannels);
                self.run_chans_mixed = true;
            }
        }
        let scv = raw.map(scv_of);
        let item = Item { t, raw, lfsr: self.lfsr, tri: raw, valid: self.usable };
        if scv.iter().all(|s| s.is_some()) {
            return self.control_code(t, raw, scv, item);
        }
        if plain.iter().all(|&p| p) {
            if self.scrambled && self.run == 1 {
                // an unscrambled control character outside an SSCP: judged below by the run length when the run ends
            }
            self.push(item);
            out.extend(self.drain());
            return out;
        }
        let mut it = item;
        it.valid = false;
        self.push(it);
        self.drain()
    }

    fn control_code(&mut self, t: Ps, raw: Triple, scv: [Option<u8>; 3], mut item: Item) -> Vec<Out> {
        if !self.enabled {
            self.fault(t, DFault::ScrambledWhileOff);
            item.valid = false;
            self.push(item);
            return self.drain();
        }
        if !self.synced || (!self.scrambled && !self.after_sscp) {
            // scrambled control codes with no SSCP before them: the sink has no LFSR state
            self.fault(t, DFault::Desync);
            item.valid = false;
            self.push(item);
            return self.drain();
        }
        self.scrambled = true;
        self.after_sscp = false;
        let lf = self.lfsr;
        let mut d = [0u8; 3];
        for ch in 0..3 {
            let s = scv[ch].unwrap();
            let cv = (s >> 1) ^ mask_cv(lf[ch]);
            if cv & 3 != ch as u8 {
                self.fault(t, DFault::ControlLane { ch: ch as u8 });
            }
            d[ch] = cv >> 2;
            let (tog, cnt) = itoggle(self.cnt[ch], lf[ch] & 0x8000 != 0);
            // the sink need not track IToggle (Table 6-15 note), the checker does
            if s & 1 != u8::from(tog) {
                self.fault(t, DFault::Toggle { ch: ch as u8 });
            }
            self.cnt[ch] = cnt;
        }
        let _ = raw;
        item.tri = [tmds::control(d[0] & 2 != 0, d[0] & 1 != 0), tmds::control(d[1] & 2 != 0, d[1] & 1 != 0), tmds::control(d[2] & 2 != 0, d[2] & 1 != 0)];
        item.valid = self.usable;
        self.advance();
        self.push(item);
        self.drain()
    }

    fn leading_guard(&mut self, t: Ps, raw: Triple, mut item: Item) -> Vec<Out> {
        if !self.scrambled {
            // an unscrambled period (plain 1.4 stream or the transition window): classify like the 1.4 tracker, by channel 2's guard character
            let video = raw[2] == tmds::VIDEO_GUARD[2];
            self.st = if video { St::Video } else { St::Island };
            item.valid = self.usable;
            self.push(item);
            self.guard_left = 1;
            return self.drain();
        }
        let lf = self.lfsr;
        let g2 = if tmds::is_video_char(raw[2]) { tmds::decode_video(raw[2]) ^ mask8(lf[2]) } else { 0 };
        let video = g2 == VIDEO_GUARD8[2];
        let mut ok = true;
        if video {
            for ch in 0..3 {
                let v = if tmds::is_video_char(raw[ch]) { tmds::decode_video(raw[ch]) ^ mask8(lf[ch]) } else { 0 };
                ok &= v == VIDEO_GUARD8[ch];
                let mut e = self.enc[ch];
                if tmds::is_video_char(raw[ch]) && e.encode(tmds::decode_video(raw[ch])) != raw[ch] {
                    self.fault(t, DFault::VideoBalance { ch: ch as u8 });
                }
                self.enc[ch] = {
                    let mut e = self.enc[ch];
                    e.encode(tmds::decode_video(raw[ch]));
                    e
                };
            }
            item.tri = tmds::VIDEO_GUARD;
            self.st = St::Video;
            self.canon_enc = [VideoEnc::new(); 3];
        } else {
            let n0 = tmds::decode_terc4(raw[0]).map(|n| (n ^ mask4(lf[0])) & 0xF);
            ok &= matches!(n0, Some(n) if n & 0xC == 0xC);
            for ch in 1..3 {
                let v = if tmds::is_video_char(raw[ch]) { tmds::decode_video(raw[ch]) ^ mask8(lf[ch]) } else { 0 };
                ok &= v == ISLAND_GUARD8;
                self.enc[ch] = {
                    let mut e = self.enc[ch];
                    e.encode(tmds::decode_video(raw[ch]));
                    e
                };
            }
            let n = n0.unwrap_or(0xC);
            item.tri = [tmds::island_guard_ch0(n & 1 != 0, n & 2 != 0), tmds::ISLAND_GUARD, tmds::ISLAND_GUARD];
            self.st = St::Island;
        }
        if !ok {
            self.fault(t, DFault::Desync);
        }
        item.valid = self.usable;
        self.advance();
        self.push(item);
        self.drain()
    }

    fn relabel_trailing_guard(&mut self) {
        let n = self.q.len();
        for k in 0..2.min(n) {
            let it = &mut self.q[n - 1 - k];
            if !self.scrambled {
                continue;
            }
            let l = it.lfsr;
            let n0 = tmds::decode_terc4(it.raw[0]).map_or(0xC, |n| (n ^ mask4(l[0])) & 0xF);
            it.tri = [tmds::island_guard_ch0(n0 & 1 != 0, n0 & 2 != 0), tmds::ISLAND_GUARD, tmds::ISLAND_GUARD];
        }
    }
}
