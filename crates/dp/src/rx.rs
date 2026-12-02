// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 8b/10b main-link receiver and its rule checks (DP2 2.2, 3.1.6, 3.5.1.2): per lane pattern classification, descrambling, inter-lane alignment from the pattern start
//! symbols, and the SST parser (BS sequences, VB-ID, transfer units, lines, MSA packets, secondary data packets, Idle Pattern). It produces the received frames and the violations
//! of the main-link rules (`M*`, `L15`).

use crate::ml::{BPP, Video, msa_lane_syms};
use crate::rules::Rule;
use crate::sink::Pat;
use crate::sym::*;
use std::collections::{HashMap, VecDeque};

/// D10.2 symbols in a row that make a lane TPS1 (the longest run inside TPS2 / TPS3 is 8, defined here).
const RUN: u32 = 12;
const D10_2: u8 = 0x4a;
const D11_6: u8 = 0xcb;
const D30_3: u8 = 0x7e;

#[derive(Clone, Debug)]
struct LaneRx {
    hist: VecDeque<Sym>,
    run: u32,
    pat: Pat,
    scr: Scr8,
    valid: bool,
}

impl LaneRx {
    fn new() -> LaneRx {
        LaneRx { hist: VecDeque::new(), run: 0, pat: Pat::None, scr: Scr8::default(), valid: false }
    }

    /// The raw symbol `back` symbols ago (1 = the previous one).
    fn h(&self, back: usize) -> Option<Sym> {
        if back <= self.hist.len() { Some(self.hist[self.hist.len() - back]) } else { None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Active,
    Blank,
}

#[derive(Clone, Debug)]
enum St {
    Train,
    Seq { first: u8, idx: u8 },
    Vbid { n: usize, cyc: Vec<[Sym; 4]> },
    Blank,
    Active,
    Sdp { rows: Vec<[Sym; 4]>, msa: bool },
}

/// A reconstructed frame: `rows[y][x]` = RGB.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub msa: Video,
    pub rows: Vec<Vec<[u8; 3]>>,
    /// Interlaced stream: the field the rows belong to (0 top, 1 bottom; row `k` is frame line `2 k + field`), `None` for progressive video.
    pub field: Option<u8>,
}

/// What the Panel Replay rules need of the stream (`pr.rs`): a complete VSC SDP (time of its SE, whether the line it follows is in the vertical blanking period) and the BE of an
/// active line (index of the line in the frame). Times are the picosecond time of the symbol cycle the receiver handles when it sees the symbol (the lane de-skew delay is the same
/// for every event, so differences are exact).
#[derive(Clone, Debug, PartialEq)]
pub enum PrEv {
    Vsc { t: u64, vblank: bool, sdp: crate::sdp::Sdp },
    Be { t: u64, line: u32 },
}

pub struct LinkRx {
    pub lanes: usize,
    /// ENHANCED_FRAME_EN (DPCD 00101h bit 7, DP 1.1 2.2.1.2): the BS / SR sequences are the four symbols BS BF BF BS; clear (the default framing mode of DP 1.1 Table 2-1) they are the single symbol BS
    /// or SR. Set from the DPCD by whoever owns the link configuration (the sink model, the checker); true until told otherwise.
    pub enhanced: bool,
    /// TRAINING_PATTERN_SET was written to 00h: the symbols that follow are not a training pattern. Only the default framing needs it (a lone BS is a comma of TPS2 / TPS3 too: it ends the
    /// training pattern only when it is not followed by D11.6 / D30.3).
    pub train_over: bool,
    /// Expected inter-lane skew in symbols (2, DP2 2.2.1.6).
    pub skew: usize,
    n: u64,
    lane: [LaneRx; 4],
    pos: [Option<u64>; 4],
    buf: [VecDeque<Sym>; 4],
    pub aligned: bool,
    /// Measured pattern start offsets against lane 0 (symbols).
    pub offs: [i64; 4],
    /// The spread of the offsets is within the receiver's tolerance (16 symbols, defined here).
    pub align_ok: bool,
    viol: Vec<(u64, Rule, String)>,
    pub frames: Vec<Frame>,
    pub msa: Option<Video>,
    st: St,
    prev: [Sym; 4],
    kind: Kind,
    a_idx: usize,
    b_idx: usize,
    seq_n: u64,
    t: u64,
    seq_start: u64,
    last_seq_start: Option<u64>,
    line_bytes: Vec<Vec<u8>>,
    cur_rows: Vec<Vec<[u8; 3]>>,
    tu_len: usize,
    in_stuff: bool,
    last_fe: bool,
    line_bad: bool,
    msa_seen_blank: bool,
    prev_blank: bool,
    pub lines: u64,
    pub sdps: u64,
    /// The secondary data packets received on a 4-lane link, decoded from the Figure 2-42 lane mapping (header, its parity, payload groups of 16 bytes with 4 parity bytes).
    pub sdp_out: Vec<crate::sdp::Sdp>,
    /// The SDPs of every frame with the scan line they were sent in, for the schedule rules (`sdps::check_frame`): a frame starts at its first vertical blanking line and ends with its
    /// last active line; line 0 is the first blanking line, the entry's first element the line of the first active line (`active_start`). Derived from the stream: a line is
    /// one BS sequence, an SDP belongs to the line whose BS sequence it follows.
    pub frame_sdps: Vec<(u32, Vec<(u32, crate::sdp::Sdp)>)>,
    fr_lines: u32,
    fr_active_start: Option<u32>,
    fr_sdps: Vec<(u32, crate::sdp::Sdp)>,
    pub idle_seqs: u64,
    /// The picosecond time of the cycle being pushed (set by the checker), whether the events for the Panel Replay rules are recorded, the recorded events, and whether the
    /// VB-ID of the last line had VerticalBlanking set.
    pub now_ps: u64,
    pub record_ev: bool,
    pub pr_ev: Vec<PrEv>,
    last_vb: bool,
    /// Interlaced video: the Interlace_Flag of the stream (None before the first video line or after an Idle Pattern) and the field of the current or last active run (1 before
    /// the first one: the blanking that ends a frame comes after the bottom field).
    pub il_stream: Option<bool>,
    field: usize,
    /// The link cycle accounting of the 97.6 % cap (`fecbw`).
    pub bw: crate::fecbw::FecBw,
    /// Number of symbols the descrambler of lane 0 considers valid data (statistics).
    pub data_checked: u64,
    quiet: u32,
}

fn probe() -> Video {
    Video { hw: 0x7172, vh: 0x8182, htotal: 0x1112, vtotal: 0x2122, hstart: 0x3132, vstart: 0x4142, hsw: 0x5152, vsw: 0x6162, hsp: false, vsp: false, misc0: 0x91, misc1: 0xa1, mvid: 0x01_0203, nvid: 0x0a_0b0c }
}

/// Field positions (lane, index) in an MSA packet of `lanes` lanes, found by encoding a probe video with distinct bytes.
fn msa_fields(lanes: usize) -> HashMap<&'static str, (usize, usize)> {
    let m = msa_lane_syms(&probe(), lanes);
    let find = |v: u8| -> (usize, usize) {
        for (l, lane) in m.iter().enumerate() {
            for (i, s) in lane.iter().enumerate() {
                if !s.k && s.d == v {
                    return (l, i);
                }
            }
        }
        panic!("probe byte {v:02x} not in the packet")
    };
    let mut h = HashMap::new();
    for (n, v) in [("mvid2", 0x01), ("mvid1", 0x02), ("mvid0", 0x03), ("nvid2", 0x0a), ("nvid1", 0x0b), ("nvid0", 0x0c), ("htotal1", 0x11), ("htotal0", 0x12), ("vtotal1", 0x21), ("vtotal0", 0x22),
        ("hstart1", 0x31), ("hstart0", 0x32), ("vstart1", 0x41), ("vstart0", 0x42), ("hsw1", 0x51), ("hsw0", 0x52), ("vsw1", 0x61), ("vsw0", 0x62), ("hw1", 0x71), ("hw0", 0x72), ("vh1", 0x81),
        ("vh0", 0x82), ("misc0", 0x91), ("misc1", 0xa1)] {
        h.insert(n, find(v));
    }
    h
}

impl LinkRx {
    pub fn new(lanes: usize) -> LinkRx {
        LinkRx {
            lanes,
            enhanced: true,
            train_over: false,
            skew: 2,
            n: 0,
            lane: std::array::from_fn(|_| LaneRx::new()),
            pos: [None; 4],
            buf: Default::default(),
            aligned: false,
            offs: [0; 4],
            align_ok: false,
            viol: vec![],
            frames: vec![],
            msa: None,
            st: St::Train,
            prev: [Sym::default(); 4],
            kind: Kind::Blank,
            a_idx: 0,
            b_idx: 0,
            seq_n: 0,
            t: 0,
            seq_start: 0,
            last_seq_start: None,
            line_bytes: vec![vec![]; 4],
            cur_rows: vec![],
            tu_len: 0,
            in_stuff: false,
            last_fe: false,
            line_bad: false,
            msa_seen_blank: false,
            prev_blank: true,
            lines: 0,
            sdps: 0,
            sdp_out: vec![],
            now_ps: 0,
            record_ev: false,
            pr_ev: vec![],
            last_vb: false,
            il_stream: None,
            field: 1,
            bw: crate::fecbw::FecBw::new(),
            frame_sdps: vec![],
            fr_lines: 0,
            fr_active_start: None,
            fr_sdps: vec![],
            idle_seqs: 0,
            data_checked: 0,
            quiet: 0,
        }
    }

    /// The pattern lane `l` is receiving.
    pub fn pattern(&self, l: usize) -> Pat {
        self.lane[l].pat
    }

    fn v(&mut self, r: Rule, m: String) {
        if matches!(r, Rule::BsSequence | Rule::VbidTriplet) {
            // the symbols that follow a broken framing sequence are not read as dummy data
            self.quiet = 16;
        }
        self.viol.push((self.t, r, m));
    }

    /// Violations at least 16 aligned cycles old (a restart of the training discards the younger ones: the first symbols of a new TPS1 run are still read as data).
    pub fn take_viol(&mut self) -> Vec<(Rule, String)> {
        let t = self.t;
        let mut out = vec![];
        self.viol.retain(|(vt, r, m)| {
            if vt + 16 <= t {
                out.push((*r, m.clone()));
                false
            } else {
                true
            }
        });
        out
    }

    /// All remaining violations (end of the run).
    pub fn flush_viol(&mut self) -> Vec<(Rule, String)> {
        self.viol.drain(..).map(|(_, r, m)| (r, m)).collect()
    }

    fn all_valid(&self) -> bool {
        (0..self.lanes).all(|l| self.lane[l].valid)
    }

    /// Restart (a new TPS1 run began).
    fn restart(&mut self) {
        let t = self.t;
        self.viol.retain(|(vt, _, _)| vt + 16 <= t);
        self.pos = [None; 4];
        self.buf = Default::default();
        self.aligned = false;
        self.align_ok = false;
        self.st = St::Train;
        self.prev = [Sym::default(); 4];
        self.seq_n = 0;
        self.last_seq_start = None;
        self.msa = None;
        self.a_idx = 0;
        self.b_idx = 0;
        self.cur_rows.clear();
        self.prev_blank = true;
        self.msa_seen_blank = false;
        self.il_stream = None;
        self.field = 1;
        for l in &mut self.lane {
            l.valid = false;
        }
    }

    /// One raw symbol cycle (lane `l` = `c[l]`, lanes beyond `self.lanes` ignored).
    pub fn push(&mut self, c: [Sym; 4]) {
        self.n += 1;
        let mut restart = false;
        let (enh, train_over) = (self.enhanced, self.train_over);
        for (l, &s) in c.iter().enumerate().take(self.lanes) {
            let ln = &mut self.lane[l];
            let was_run = ln.run;
            if !s.k && s.d == D10_2 {
                ln.run += 1;
                if ln.run == RUN && ln.pat != Pat::Tps1 {
                    ln.pat = Pat::Tps1;
                    restart = true;
                }
            } else {
                ln.run = 0;
            }
            let in_train = ln.pat != Pat::Normal;
            if in_train && !s.k && s.d == D11_6 && ln.h(1) == Some(Sym::k(BS)) {
                ln.pat = Pat::Tps2;
            }
            if in_train && !s.k && s.d == D30_3 && ln.h(1) == Some(Sym::k(BS)) {
                ln.pat = Pat::Tps3;
            }
            if in_train && s == Sym::k(SR) && ln.h(3) == Some(Sym::k(SR)) && ln.h(2) == Some(Sym::k(BS)) && ln.h(1) == Some(Sym::k(BS)) {
                ln.pat = Pat::Tps4;
            }
            if s == Sym::k(BF) && matches!(ln.h(1), Some(x) if x == Sym::k(BS) || x == Sym::k(SR)) {
                ln.pat = Pat::Normal;
            }
            // default framing: the first BS / SR after the training pattern was switched off that is followed by a data symbol other than the D11.6 / D30.3 of the TPS2 / TPS3 comma (a BS is never followed by a
            // control symbol in the default framing mode: a K28.5 before a control symbol is the last comma of a training pattern that was cut off)
            if !enh
                && train_over
                && ln.pat != Pat::Normal
                && matches!(ln.h(1), Some(x) if x == Sym::k(BS) || x == Sym::k(SR))
                && !s.k && s.d != D11_6 && s.d != D30_3
            {
                ln.pat = Pat::Normal;
            }
            // descrambling: off for TPS1..3; the LFSR advances on every symbol
            let scr_on = !matches!(ln.pat, Pat::Tps1 | Pat::Tps2 | Pat::Tps3);
            let mask = ln.scr.next_mask();
            let ds = if !s.k && scr_on { Sym::d(s.d ^ mask) } else { s };
            if s == Sym::k(SR) && (if enh { ln.h(3) == Some(Sym::k(SR)) && scr_on } else { train_over || scr_on }) {
                ln.scr.reset();
                ln.valid = true;
            }
            // pattern start: the first symbol that is not D10.2 after a TPS1 run
            if was_run >= RUN && (s.k || s.d != D10_2) && self.pos[l].is_none() {
                self.pos[l] = Some(self.n);
            }
            ln.hist.push_back(s);
            if ln.hist.len() > 8 {
                ln.hist.pop_front();
            }
            if self.pos[l].is_some() {
                self.buf[l].push_back(ds);
            }
        }
        if restart {
            self.restart();
            return;
        }
        if !self.aligned && (0..self.lanes).all(|l| self.pos[l].is_some()) {
            let p0 = self.pos[0].unwrap() as i64;
            for l in 0..self.lanes {
                self.offs[l] = self.pos[l].unwrap() as i64 - p0;
            }
            let hi = (0..self.lanes).map(|l| self.offs[l]).max().unwrap();
            let lo = (0..self.lanes).map(|l| self.offs[l]).min().unwrap();
            self.align_ok = hi - lo <= 16;
            self.aligned = true;
            if !(0..self.lanes).all(|l| self.offs[l] == (self.skew * l) as i64) {
                let m = format!("pattern start offsets {:?} (expected {} per lane)", &self.offs[..self.lanes], self.skew);
                self.v(Rule::LaneSkew, m);
            }
        }
        while self.aligned && self.align_ok && (0..self.lanes).all(|l| !self.buf[l].is_empty()) {
            let mut out = [Sym::default(); 4];
            for (l, o) in out.iter_mut().enumerate().take(self.lanes) {
                *o = self.buf[l].pop_front().unwrap();
            }
            self.t += 1;
            self.parse(out);
        }
    }

    fn lanes_same(&self, c: &[Sym; 4]) -> bool {
        (1..self.lanes).all(|i| c[i] == c[0])
    }

    fn parse(&mut self, c: [Sym; 4]) {
        let n = self.lanes;
        for (i, s) in c.iter().enumerate().take(n) {
            if s.k && !k_defined(s.d) {
                self.v(Rule::SymbolSet, format!("reserved special symbol K{}.{} on lane {i}", s.d & 31, s.d >> 5));
            }
        }
        let has_k = c.iter().take(n).any(|s| s.k);
        let framing = has_k && matches!(c[0].d, BE | BS | SR | SS | SE);
        let counted = match &self.st {
            St::Train => false,
            St::Seq { .. } | St::Vbid { .. } | St::Sdp { .. } => true,
            St::Blank => framing,
            St::Active => if has_k { framing } else { !self.in_stuff },
        };
        self.bw.cycle(counted);
        let st = std::mem::replace(&mut self.st, St::Blank);
        let prev = self.prev;
        self.prev = c;
        match st {
            St::Train => {
                self.st = St::Train;
                if self.enhanced && c[0] == Sym::k(BF) && self.lanes_same(&c) && (prev[0] == Sym::k(BS) || prev[0] == Sym::k(SR)) && self.lanes_same(&prev) {
                    // the sequence began one cycle ago (its second symbol is this BF)
                    self.seq_start = self.t - 2;
                    self.st = St::Seq { first: prev[0].d, idx: 2 };
                } else if !self.enhanced && self.train_over && (prev[0] == Sym::k(BS) || prev[0] == Sym::k(SR)) && self.lanes_same(&prev) && c[0] == Sym::k(BF) {
                    self.v(Rule::BsSequence, "BF symbol in the default framing mode (ENHANCED_FRAME_EN = 0): BS and SR are single symbols".into());
                } else if !self.enhanced
                    && self.train_over
                    && (prev[0] == Sym::k(BS) || prev[0] == Sym::k(SR))
                    && self.lanes_same(&prev)
                    && !c[0].k && c[0].d != D11_6 && c[0].d != D30_3
                {
                    // default framing: the lone BS / SR of the first sequence after the training pattern; this cycle is the first VB-ID symbol
                    self.seq_start = self.t - 2;
                    self.seq_done(prev[0].d);
                    self.st = St::Vbid { n: 3 * (4 / n), cyc: vec![c] };
                }
            }
            St::Seq { first, idx } => {
                let want = if idx < 3 { Sym::k(BF) } else { Sym::k(first) };
                if !self.lanes_same(&c) {
                    self.v(Rule::LaneAlign, format!("lanes differ inside a BS sequence: {:?}", &c[..n]));
                    self.resync();
                } else if c[0] != want {
                    self.v(Rule::BsSequence, format!("expected {want:?} at position {idx} of a BS/SR sequence, got {:?}", c[0]));
                    self.resync();
                } else if idx < 3 {
                    self.st = St::Seq { first, idx: idx + 1 };
                } else {
                    self.seq_done(first);
                    self.st = St::Vbid { n: 3 * (4 / n), cyc: vec![] };
                }
            }
            St::Vbid { n: need, mut cyc } => {
                if !self.enhanced && c.iter().take(n).any(|x| x.k && x.d == BF) {
                    self.v(Rule::BsSequence, "BF symbol in the default framing mode (ENHANCED_FRAME_EN = 0): BS and SR are single symbols".into());
                    self.resync();
                    return;
                }
                cyc.push(c);
                if cyc.len() < need {
                    self.st = St::Vbid { n: need, cyc };
                } else {
                    self.vbid_done(&cyc);
                }
            }
            St::Blank => self.blank(c),
            St::Active => self.active(c),
            St::Sdp { mut rows, mut msa } => {
                if rows.len() == 1 && c[0] == Sym::k(SS) && self.lanes_same(&c) {
                    msa = true;
                }
                if c.iter().take(n).any(|s| s.k) {
                    if c[0] == Sym::k(SE) && self.lanes_same(&c) {
                        rows.push(c);
                        if msa {
                            self.msa_done(&rows);
                        } else {
                            self.sdps += 1;
                            if let Some(s) = decode_sdp(n, &rows) {
                                if self.record_ev && s.header[1] == 0x07 {
                                    self.pr_ev.push(PrEv::Vsc { t: self.now_ps, vblank: self.last_vb, sdp: s.clone() });
                                }
                                self.fr_sdps.push((self.fr_lines.saturating_sub(1), s.clone()));
                                self.sdp_out.push(s);
                            }
                        }
                        self.st = St::Blank;
                    } else if c[0] == Sym::k(SS) && rows.len() == 1 {
                        rows.push(c);
                        self.st = St::Sdp { rows, msa };
                    } else {
                        self.v(Rule::SdpFraming, format!("{:?} inside a secondary data packet", c[0]));
                        self.st = St::Blank;
                        self.blank(c);
                    }
                } else {
                    rows.push(c);
                    self.st = St::Sdp { rows, msa };
                }
            }
        }
    }

    /// After a broken framing sequence: forget the frame position and wait for the next BS sequence.
    fn resync(&mut self) {
        self.st = St::Train;
        self.msa = None;
        self.a_idx = 0;
        self.b_idx = 0;
        self.cur_rows.clear();
    }

    /// A line ended (its BS sequence and VB-ID were received): the frame bookkeeping of the SDP schedule.
    fn frame_line(&mut self) {
        match self.kind {
            Kind::Blank => {
                if self.fr_active_start.is_some() {
                    // the first blanking line after the active lines: the frame is complete
                    let a = self.fr_active_start.take().unwrap_or(0);
                    self.frame_sdps.push((a, std::mem::take(&mut self.fr_sdps)));
                    self.fr_lines = 0;
                }
            }
            Kind::Active => {
                if self.fr_active_start.is_none() {
                    self.fr_active_start = Some(self.fr_lines);
                }
            }
        }
        self.fr_lines += 1;
    }

    fn vbid_done(&mut self, cyc: &[[Sym; 4]]) {
        self.st = St::Blank;
        self.prev_blank = self.kind == Kind::Blank;
        self.frame_line();
        if !self.all_valid() {
            return;
        }
        let n = self.lanes;
        let reps = 4 / n;
        let mut bad = false;
        for (i, c) in cyc.iter().enumerate() {
            if !(1..n).all(|l| c[l] == c[0]) || *c != cyc[i % 3] {
                bad = true;
            }
        }
        if bad {
            self.v(Rule::VbidTriplet, format!("VB-ID / Mvid / Maud copies differ ({reps} per lane expected)"));
        }
        let (vb, mv) = (cyc[0][0].d, cyc[1][0].d);
        self.last_vb = vb & 1 != 0;
        let nvs = vb & 8 != 0;
        let mut m5 = vec![];
        if vb & 0x80 != 0 {
            m5.push("reserved bit 7 set");
        }
        if nvs && vb & 1 == 0 {
            m5.push("NoVideoStream without VerticalBlanking");
        }
        if nvs && mv != 0 {
            m5.push("Mvid not 0 with NoVideoStream");
        }
        if !nvs && let Some(m) = self.msa {
            let (vh, vt) = (m.vh as usize, m.vtotal as usize);
            let mut must: Option<bool> = match self.kind {
                Kind::Active => {
                    self.a_idx += 1;
                    self.b_idx = 0;
                    if self.a_idx == 1 || vh == 1 { None } else { Some(self.a_idx >= vh) }
                }
                Kind::Blank => {
                    self.b_idx += 1;
                    if self.b_idx == vt - vh { None } else { Some(true) }
                }
            };
            if self.il_stream == Some(true) && self.kind == Kind::Blank {
                // the blanking after field `f` has the lines of that field: Vertical Total, one more after the bottom field of a frame with an odd number of lines
                let odd = m.misc1 & 1 == 0;
                let n = vt - vh + self.odd_extra(odd);
                must = if self.b_idx == n { None } else { Some(true) };
            }
            if let Some(f) = must
                && (vb & 1 != 0) != f
                && !self.line_bad
            {
                m5.push(if f { "VerticalBlanking clear where the blanking period is" } else { "VerticalBlanking set in the display period" });
            }
        } else if !nvs {
            if self.kind == Kind::Blank { self.b_idx += 1 } else { self.a_idx += 1 }
        }
        // interlaced video (DP2 2.2.4.2, Table 2-6): Interlace_Flag and FieldID_Flag
        if nvs {
            if vb & 4 != 0 {
                self.v(Rule::InterlaceFlag, format!("VB-ID {vb:02x}: Interlace_Flag set while no video stream is transported"));
            }
            self.il_stream = None;
            self.field = 1;
        } else if !bad {
            let il = vb & 4 != 0;
            match self.il_stream {
                Some(s) if s != il => {
                    self.v(Rule::InterlaceFlag, format!("VB-ID {vb:02x}: Interlace_Flag {} where the stream had it {}", u8::from(il), u8::from(s)));
                }
                None => self.il_stream = Some(il),
                _ => {}
            }
            // the stream's mode decides the FieldID reading (a line with a stray Interlace_Flag is reported once, by DP-I1)
            let il = self.il_stream == Some(true);
            let fid = vb & 2 != 0;
            if !il {
                if fid {
                    self.v(Rule::FieldId, format!("VB-ID {vb:02x}: FieldID_Flag set in progressive video"));
                }
            } else if let Some(m) = self.msa {
                // the VB-ID follows its line: after the last active line of field f (and in the blanking after it) FieldID is f, in the other active lines of field f it is 1 - f
                let last = self.kind == Kind::Active && self.a_idx >= m.vh as usize;
                let want = match self.kind {
                    Kind::Active if !last => self.field == 0,
                    _ => self.field == 1,
                };
                if fid != want && !self.line_bad {
                    self.v(Rule::FieldId, format!("VB-ID {vb:02x}: FieldID_Flag {} in the {} of the {} field, {} expected", u8::from(fid), if last { "last active line" } else if self.kind == Kind::Active { "active line" } else { "blanking" }, if self.field == 0 { "top" } else { "bottom" }, u8::from(want)));
                }
            }
        }
        if !m5.is_empty() && !bad {
            self.v(Rule::VbidBits, format!("VB-ID {vb:02x}: {}", m5.join(", ")));
        }
        if nvs {
            // the Idle Pattern: no frame is under way
            self.fr_lines = 0;
            self.fr_active_start = None;
            self.fr_sdps.clear();
            self.idle_seqs += 1;
            self.a_idx = 0;
            self.b_idx = 0;
            self.prev_blank = true;
            if let Some(p) = self.last_seq_start
                && self.seq_start - p != crate::mutation::limu("M_idle_period", 8192)
            {
                self.v(Rule::IdlePattern, format!("Idle Pattern BS sequences {} symbols apart (8192)", self.seq_start - p));
            }
            self.last_seq_start = Some(self.seq_start);
        } else {
            self.last_seq_start = None;
        }
        self.line_bad = false;
    }

    /// The lines the bottom field has more than the top field: one in a frame with an odd number of lines (Figure 2-20: 25 lines, 12 + 13).
    fn odd_extra(&self, odd: bool) -> usize {
        if self.field == 1 && odd { crate::mutation::limu("I_odd_extra", 1) as usize } else { 0 }
    }

    fn end_line_seq(&mut self, first: u8) {
        self.seq_start = self.t - 1;
        if self.enhanced {
            self.st = St::Seq { first, idx: 1 };
        } else {
            // default framing: the sequence is this one symbol, the VB-ID follows
            self.seq_done(first);
            self.st = St::Vbid { n: 3 * (4 / self.lanes), cyc: vec![] };
        }
    }

    /// A BS / SR sequence is complete: the SR cadence (every 512th is SR, DP2 3.1.6).
    fn seq_done(&mut self, first: u8) {
        let want_sr = self.seq_n.is_multiple_of(crate::mutation::limu("M_sr_period", 512));
        if (first == SR) != want_sr {
            self.v(Rule::ScramblerReset, format!("BS sequence {} is {}", self.seq_n, if first == SR { "SR" } else { "BS" }));
        }
        self.seq_n += 1;
    }

    fn blank(&mut self, c: [Sym; 4]) {
        let n = self.lanes;
        self.st = St::Blank;
        if !c.iter().take(n).any(|s| s.k) {
            if self.quiet > 0 {
                self.quiet -= 1;
            } else if self.all_valid() {
                self.data_checked += 1;
                if c.iter().take(n).any(|s| s.d != 0) {
                    self.v(Rule::DummyData, format!("dummy symbols {:?} (00h expected)", c.iter().take(n).map(|s| s.d).collect::<Vec<_>>()));
                }
            }
            return;
        }
        let mut c = c;
        if !self.lanes_same(&c) {
            self.v(Rule::LaneAlign, format!("control symbols differ between lanes: {:?}", &c[..n]));
            c = [c[0]; 4];
        }
        match c[0].d {
            BE => {
                self.start_active();
            }
            BS | SR => {
                self.kind = Kind::Blank;
                self.end_line_seq(c[0].d);
            }
            SS => self.st = St::Sdp { rows: vec![c], msa: false },
            FS | FE => self.v(Rule::TuStuffing, "FS / FE outside an active line".into()),
            SE => self.v(Rule::SdpFraming, "SE without SS".into()),
            _ => {}
        }
    }

    fn start_active(&mut self) {
        let mut m9 = None;
        if self.prev_blank && self.il_stream == Some(true) {
            // interlaced: the blanking after the bottom field ends the frame and carries the MSA packet, the next active run is the top field
            if let Some(m) = self.msa {
                let odd = m.misc1 & 1 == 0;
                let want = m.vtotal as usize - m.vh as usize + self.odd_extra(odd);
                if self.b_idx != want {
                    self.v(Rule::FieldLines, format!("{} blanking lines after the {} field, {} expected (Vertical Total {}, VHeight {}, {} lines per frame)", self.b_idx, if self.field == 0 { "top" } else { "bottom" }, want, m.vtotal, m.vh, if odd { "an odd number of" } else { "an even number of" }));
                }
            }
            if self.field == 1 {
                if !self.msa_seen_blank {
                    self.v(Rule::MsaPacket, "no MSA packet in the vertical blanking period before the frame".into());
                }
                self.msa_seen_blank = false;
            }
            self.field = 1 - self.field;
            self.a_idx = 0;
        } else if self.prev_blank {
            let early = self.msa.is_some_and(|m| self.b_idx < m.vtotal as usize - m.vh as usize);
            if early {
                m9 = Some(format!("BE after {} blank lines", self.b_idx));
                self.a_idx = 0;
            } else {
                if !self.msa_seen_blank {
                    self.v(Rule::MsaPacket, "no MSA packet in the vertical blanking period before the frame".into());
                }
                self.a_idx = 0;
                self.msa_seen_blank = false;
            }
        } else if let Some(m) = self.msa
            && self.a_idx >= m.vh as usize
        {
            m9 = Some(format!("BE for active line {} of {}", self.a_idx + 1, m.vh));
            self.a_idx = 0;
        }
        if let Some(s) = m9 {
            self.v(Rule::LineFraming, s);
            self.line_bad = true;
        }
        for b in &mut self.line_bytes {
            b.clear();
        }
        self.tu_len = 0;
        self.in_stuff = false;
        self.last_fe = false;
        self.st = St::Active;
        if !self.bw.running() {
            self.bw.start();
            self.bw.cycle(true);
        }
        if self.record_ev {
            self.pr_ev.push(PrEv::Be { t: self.now_ps, line: self.a_idx as u32 });
        }
    }

    fn active(&mut self, c: [Sym; 4]) {
        let n = self.lanes;
        self.st = St::Active;
        if !c.iter().take(n).any(|s| s.k) {
            self.tu_len += 1;
            self.last_fe = false;
            if self.in_stuff {
                if self.all_valid() && c.iter().take(n).any(|s| s.d != 0) {
                    self.v(Rule::DummyData, "stuffing symbol not 00h".into());
                }
            } else {
                for (b, s) in self.line_bytes.iter_mut().zip(c.iter()).take(n) {
                    b.push(s.d);
                }
            }
            return;
        }
        let mut c = c;
        if !self.lanes_same(&c) {
            self.v(Rule::LaneAlign, format!("control symbols differ between lanes: {:?}", &c[..n]));
            c = [c[0]; 4];
        }
        match c[0].d {
            FS => {
                self.in_stuff = true;
                self.tu_len += 1;
            }
            FE => {
                self.tu_len += 1;
                if !(crate::mutation::limu("M_tu_min", 32) as usize..=crate::mutation::limu("M_tu_max", 64) as usize).contains(&self.tu_len) {
                    self.v(Rule::TuStuffing, format!("transfer unit of {} symbols (32..64)", self.tu_len));
                }
                self.tu_len = 0;
                self.in_stuff = false;
                self.last_fe = true;
            }
            BS | SR => {
                self.finish_line();
                self.kind = Kind::Active;
                self.end_line_seq(c[0].d);
            }
            BE => {
                self.v(Rule::LineFraming, "BE inside an active line".into());
                self.line_bad = true;
            }
            SS => {
                self.v(Rule::SdpFraming, "SS inside an active line".into());
            }
            _ => {}
        }
    }

    fn finish_line(&mut self) {
        let n = self.lanes;
        if self.last_fe {
            self.v(Rule::TuStuffing, "the last transfer unit of a line ends with FE".into());
        }
        let Some(m) = self.msa else {
            return;
        };
        let hw = m.hw as usize;
        let per = hw.div_ceil(n) * BPP;
        if !self.line_bad && (0..n).any(|l| self.line_bytes[l].len() != per) {
            self.v(Rule::LineLength, format!("line carries {:?} bytes per lane, {} expected for HWidth {hw}", (0..n).map(|l| self.line_bytes[l].len()).collect::<Vec<_>>(), per));
        }
        let mut row = Vec::with_capacity(hw);
        for x in 0..hw {
            let (l, i) = (x % n, (x / n) * BPP);
            let b = &self.line_bytes[l];
            row.push([*b.get(i).unwrap_or(&0), *b.get(i + 1).unwrap_or(&0), *b.get(i + 2).unwrap_or(&0)]);
        }
        self.cur_rows.push(row);
        self.lines += 1;
        if self.cur_rows.len() == m.vh as usize {
            let field = (self.il_stream == Some(true)).then_some(self.field as u8);
            self.frames.push(Frame { msa: m, rows: std::mem::take(&mut self.cur_rows), field });
        }
    }

    fn msa_done(&mut self, rows: &[[Sym; 4]]) {
        let n = self.lanes;
        self.msa_seen_blank = true;
        if !self.all_valid() {
            return;
        }
        let want = msa_lane_syms(&probe(), n)[0].len();
        if rows.len() != want {
            self.v(Rule::MsaPacket, format!("MSA packet of {} cycles ({want} expected)", rows.len()));
            return;
        }
        let f = msa_fields(n);
        let get = |k: &str| -> u8 {
            let (l, i) = f[k];
            rows[i][l].d
        };
        let w16 = |a: &str, b: &str| u16::from(get(a)) << 8 | u16::from(get(b));
        let v = Video {
            hw: w16("hw1", "hw0"),
            vh: w16("vh1", "vh0"),
            htotal: w16("htotal1", "htotal0"),
            vtotal: w16("vtotal1", "vtotal0"),
            hstart: w16("hstart1", "hstart0"),
            vstart: w16("vstart1", "vstart0"),
            hsw: w16("hsw1", "hsw0") & 0x7fff,
            vsw: w16("vsw1", "vsw0") & 0x7fff,
            hsp: get("hsw1") & 0x80 != 0,
            vsp: get("vsw1") & 0x80 != 0,
            misc0: get("misc0"),
            misc1: get("misc1"),
            mvid: u32::from(get("mvid2")) << 16 | u32::from(get("mvid1")) << 8 | u32::from(get("mvid0")),
            nvid: u32::from(get("nvid2")) << 16 | u32::from(get("nvid1")) << 8 | u32::from(get("nvid0")),
        };
        // the packet must be exactly what the encoding of these fields is (K positions, padding, copies of Mvid)
        let exp = msa_lane_syms(&v, n);
        let same = (0..n).all(|l| (0..rows.len()).all(|i| rows[i][l] == exp[l][i]));
        let sane = v.hw > 0 && v.vh > 0 && u32::from(v.hstart) + u32::from(v.hw) <= u32::from(v.htotal) && u32::from(v.vstart) + u32::from(v.vh) <= u32::from(v.vtotal);
        if !same || !sane {
            self.v(Rule::MsaPacket, format!("MSA packet inconsistent ({})", if same { "fields do not fit the totals" } else { "layout" }));
        } else {
            match self.il_stream {
                Some(true) if v.misc1 & (crate::mutation::lim("I_stereo", 6) as u8) != 0 => self.v(Rule::InterlaceMsa, format!("MISC1 {:02x}: stereo attribute (bits 2:1) not 00b in an interlaced stream", v.misc1)),
                Some(false) if v.misc1 & 1 != 0 => self.v(Rule::InterlaceMsa, format!("MISC1 {:02x}: bit 0 (Interlaced Vertical Total Even) set in a progressive stream", v.misc1)),
                _ => {}
            }
            self.msa = Some(v);
        }
    }
}

/// Decode a secondary data packet of `n` lanes from its symbol rows: the SS row, the header bytes (`4 / n` rows, byte `n j + l` on lane `l` of row `j`), the header parity bytes
/// (the same layout), groups of four data rows and one parity row (lane `l` carries payload bytes `4 n g + 4 l .. +3` of group `g` and the parity byte of those four), the SE
/// row (DP2 Figure 2-42 for four lanes; the 2 and 1 lane rows are the same layout with fewer lanes, defined here), after the nibble de-interleave of Figures 2-48 .. 2-51.
/// `None` if the rows do not have that shape.
pub fn decode_sdp(n: usize, rows: &[[Sym; 4]]) -> Option<crate::sdp::Sdp> {
    let nh = 4 / n.max(1);
    if n == 0 || n > 4 || rows.len() < 2 + 2 * nh + 5 || !(rows.len() - 2 - 2 * nh).is_multiple_of(5) {
        return None;
    }
    // undo the nibble interleave of Figures 2-48 .. 2-51 first
    let mut plain = rows[1..rows.len() - 1].to_vec();
    crate::sdp::interleave(n, &mut plain, true);
    let body = &plain[..];
    let (mut hdr, mut hp) = ([0u8; 4], [0u8; 4]);
    for j in 0..nh {
        for l in 0..n {
            hdr[n * j + l] = body[j][l].d;
            hp[n * j + l] = body[nh + j][l].d;
        }
    }
    let (mut payload, mut ppar) = (vec![], vec![]);
    for g in body[2 * nh..].chunks(5) {
        for l in 0..n {
            for r in &g[..4] {
                payload.push(r[l].d);
            }
            ppar.push(g[4][l].d);
        }
    }
    Some(crate::sdp::Sdp { header: hdr, hpar: hp, payload, ppar })
}
