// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test harness of the HDMI 2.0 checker (`Link20`): a time line of events, scrambled stream builders and the clean scenario every negative differs from by one defect.
#![allow(dead_code)]
use hdmi::checker::LinkMode;
use hdmi::descr::Descr;
use hdmi::hf_vsdb::HfVsdb;
use hdmi::infoframe::Avi;
use hdmi::link20::{Cfg20, Link20};
use hdmi::scramble::{ScrTx, scramble_stream};
use hdmi::source::{Raster, Source, SourceCfg};
use hdmi::stream::Triple;
use hdmi::tmds;
use hdmi::{MS, Ps};

pub const CLK: Ps = 39_683;

#[derive(Clone, Debug)]
pub enum Ev {
    Chars(Triple),
    Clock,
    Write(u8, u8),
    Read(u8, u8),
    Stop,
    Hpd(bool),
    P5v(bool),
    Bus(bool, bool, bool),
    Raise(u8),
    CedErr(usize),
    StatusChange,
    Tick,
}

#[derive(Clone, Debug, Default)]
pub struct Tl {
    pub ev: Vec<(Ps, usize, Ev)>,
    pub end: Ps,
}

impl Tl {
    pub fn at(&mut self, t: Ps, e: Ev) -> &mut Tl {
        let n = self.ev.len();
        self.ev.push((t, n, e));
        self.end = self.end.max(t);
        self
    }
    /// A character stream, character `i` at `t0 + i * step`.
    pub fn chars(&mut self, t0: Ps, step: Ps, c: &[Triple]) -> &mut Tl {
        for (i, x) in c.iter().enumerate() {
            self.at(t0 + i as u64 * step, Ev::Chars(*x));
        }
        self
    }
    /// Characters with an explicit time function.
    pub fn chars_f(&mut self, c: &[Triple], f: impl Fn(usize) -> Ps) -> &mut Tl {
        for (i, x) in c.iter().enumerate() {
            self.at(f(i), Ev::Chars(*x));
        }
        self
    }
    /// A read of the update flags (value 0) every `step` from `from` to `to`.
    pub fn poll(&mut self, from: Ps, to: Ps, step: Ps) -> &mut Tl {
        let mut t = from;
        while t <= to {
            self.at(t, Ev::Read(0x10, 0));
            self.at(t, Ev::Stop);
            t += step;
        }
        self
    }
    pub fn clocks(&mut self, t0: Ps, period: Ps, n: usize) -> &mut Tl {
        for i in 0..n {
            self.at(t0 + i as u64 * period, Ev::Clock);
        }
        self
    }

    pub fn run(&self, cfg: Cfg20) -> Link20 {
        let mut l = Link20::new(cfg);
        let mut ev = self.ev.clone();
        ev.sort_by_key(|e| (e.0, e.1));
        for (t, _, e) in ev {
            match e {
                Ev::Chars(c) => {
                    l.chars(t, c);
                }
                Ev::Clock => l.clock_edge(t),
                Ev::Write(o, v) => l.scdc_write(t, o, v),
                Ev::Read(o, v) => l.scdc_read(t, o, v),
                Ev::Stop => l.scdc_stop(t),
                Ev::Hpd(b) => l.hpd(t, b),
                Ev::P5v(b) => l.p5v(t, b),
                Ev::Bus(scl, sda, lo) => l.bus(t, scl, sda, lo),
                Ev::Raise(m) => l.sink_raise(t, m),
                Ev::CedErr(n) => l.ced_error(t, n),
                Ev::StatusChange => l.status_change(t),
                Ev::Tick => l.tick(t),
            }
        }
        l.finish(self.end);
        l
    }
}

pub fn cfg() -> Cfg20 {
    let mut c = Cfg20::new(25_200_000);
    c.inner.mode = LinkMode::Hdmi;
    let mut h = HfVsdb::scdc();
    h.rr_capable = true;
    h.lte_340_scramble = true;
    h.dc_30_420 = true;
    h.dc_36_420 = true;
    h.max_tmds_char_rate = 120;
    c.hf = Some(h);
    c
}

/// `n` canonical frames of the small raster with an AVI InfoFrame (and `avi`).
pub fn frames(n: usize, avi: Avi) -> Vec<Triple> {
    let mut cfg = SourceCfg::new(Raster::tiny());
    cfg.avi = Some(avi);
    let mut s = Source::new(cfg);
    (0..n).flat_map(|_| s.next_frame()).collect()
}

/// `n` canonical frames of the small raster after `f` changed the source configuration.
pub fn frames_cfg(n: usize, f: impl Fn(&mut SourceCfg)) -> Vec<Triple> {
    let mut cfg = SourceCfg::new(Raster::tiny());
    f(&mut cfg);
    let mut s = Source::new(cfg);
    (0..n).flat_map(|_| s.next_frame()).collect()
}

/// Indices at which an SSCP may start: the first position of a run of 8 control characters inside each field's VSYNC period (negative polarity: ch0 D1 = 0).
pub fn sscp_starts(canon: &[Triple]) -> Vec<usize> {
    let ctl = |t: &Triple| t.iter().all(|c| tmds::decode_control(*c).is_some());
    let vs_active = |t: &Triple| tmds::decode_control(t[0]).is_some_and(|d| d & 2 == 0);
    let mut v = Vec::new();
    let mut level: Option<bool> = None;
    let mut i = 0;
    while i + 8 <= canon.len() {
        if ctl(&canon[i]) {
            let act = vs_active(&canon[i]);
            if act && level == Some(false) && canon[i..i + 8].iter().all(|t| ctl(t) && vs_active(t)) {
                v.push(i);
            }
            level = Some(act);
        }
        i += 1;
    }
    v
}

/// The scrambled version of `canon` with an SSCP in each field listed in `fields` (indices into `sscp_starts`).
pub fn scramble(canon: &[Triple], fields: &[usize]) -> Vec<Triple> {
    let starts = sscp_starts(canon);
    let mut tx = ScrTx::new();
    // the stream starts with the lfsr at the seeds only after an SSCP: put one at the very beginning (the first 8 characters are control characters)
    let ctl = |t: &Triple| t.iter().all(|c| tmds::decode_control(*c).is_some());
    let first = (0..canon.len().saturating_sub(8)).find(|&i| canon[i..i + 8].iter().all(ctl)).unwrap_or(0);
    let mut sel: Vec<usize> = vec![first];
    sel.extend(fields.iter().filter_map(|f| starts.get(*f).copied()));
    scramble_stream(&mut tx, canon, |i| sel.iter().any(|s| i >= *s && i < *s + 8))
}

/// Scramble with SSCPs given as `(start, length)` runs.
pub fn scramble_runs(canon: &[Triple], runs: &[(usize, usize)]) -> Vec<Triple> {
    let mut tx = ScrTx::new();
    scramble_stream(&mut tx, canon, |i| runs.iter().any(|(s, l)| i >= *s && i < *s + *l))
}

/// The first run of 8 control characters (where the stream's first SSCP goes).
pub fn first_run(canon: &[Triple]) -> usize {
    let ctl = |t: &Triple| t.iter().all(|c| tmds::decode_control(*c).is_some());
    (0..canon.len().saturating_sub(8)).find(|&i| canon[i..i + 8].iter().all(ctl)).unwrap_or(0)
}

/// Number of characters in one canonical frame of the tiny raster.
pub fn frame_len() -> usize {
    frames(1, Avi::default()).len()
}

pub fn descr_ok(raw: &[Triple]) -> bool {
    let mut d = Descr::new();
    d.set_enabled(true);
    for (i, t) in raw.iter().enumerate() {
        d.step(i as u64, *t);
    }
    d.faults.is_empty()
}

/// The clean scenario: scrambling enabled at the 25.2 Mcsc test raster (ratio 1/10), three fields of scrambled video with one SSCP each, flag polling, scrambler status read 1
/// after the second SSCP. Returns the timeline and the time of the first character.
pub fn clean() -> (Tl, Ps) {
    let canon = frames(4, Avi::default());
    let raw = scramble(&canon, &[0, 1, 2, 3]);
    (base(&raw, true, 1), MS)
}

/// The skeleton around a character stream: version write, `cfgv` written to Scrambling_Enable / ratio (`None`: not written), clocks, polling every 100 ms and the scrambler
/// status read 1 (when `enable`) at the end of the stream.
pub fn base(raw: &[Triple], enable: bool, cfgv: u8) -> Tl {
    let mut tl = Tl::default();
    tl.at(0, Ev::Write(0x02, 1));
    if enable {
        tl.at(0, Ev::Write(0x20, cfgv));
    }
    tl.at(0, Ev::Stop);
    let t0 = MS;
    tl.chars(t0, CLK, raw);
    tl.clocks(t0, CLK, 64);
    let end = t0 + raw.len() as u64 * CLK;
    if enable {
        tl.at(end, Ev::Read(0x21, 1));
        tl.at(end, Ev::Stop);
    }
    tl.poll(10 * MS, end, 100 * MS);
    tl
}
