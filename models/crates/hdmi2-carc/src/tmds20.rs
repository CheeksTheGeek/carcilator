// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The HDMI 2.0 TMDS link end to end: two foreign modules that share ONE `Hub` (the SCDC register file at I2C 0x54 and the 2.0 link checker `Link20`) through a process wide
//! handle, because the SCDC is shared state between the DDC pins, the link receiver and the Read Request driver.
//!
//! * [`Hdmi2DdcSink`] (combinational, `wake` clock): the E-DDC target with an E-EDID that carries the HF-VSDB, the SCDC target at 0x54, the Read Request driver, Hot Plug Detect,
//!   the 1.4 DDC / HPD / I2C checkers, and it feeds the bus, the SCDC accesses and the TMDS clock pin edges (`tmds_pin`, exact time) to `Link20`.
//! * [`Hdmi2LinkSink`] (clocked on the character clock): the characters go through `Link20` (descrambling, the 1.4 checker, the 2.0 rules) and a `Sink` (frames, pixels); it reports
//!   Clock_Detected / lock status and TMDS_Scrambler_Status to the SCDC and ends the run when the source side is `done` and `FRAMES` frames arrived.
//!
//! Ports of `hdmi2_ddc_sink`: inputs `wake scl sda p5v tmds_pin`, outputs `scl_lo sda_lo hpd viol[31:0]`. Ports of `hdmi2_link_sink`: inputs `char_clk epoch[3:0] ch0 ch1 ch2 done_in`,
//! outputs `viol frames`.
//! Parameters (both modules read the same ones where they overlap): `SCDC` (HF-VSDB SCDC_Present), `RRCAP` (RR_Capable), `MAXRATE` (Max_TMDS_Character_Rate), `LTE` (LTE_340Mcsc_scramble),
//! `HF` (1: the E-EDID has an HF-VSDB), `TMDS_PS` (character period in ps), `SCR` (the run is scrambled), `RATIO40`, `FRAMES`, `HACT`, `VACT`, `Y420`, `DEPTH`.
//! Plusargs: `+SINK_BUG=n` (1 FlagStuck: HDMI2-S6, 2 NoStatusUpdate: HDMI2-S14), `+RR_FAULT=n` (1 request before tBUF: HDMI2-Q1, 2 time-out 1.5 ms: HDMI2-Q3, 3 hold-off 5 ms: HDMI2-Q4),
//! `+DDC_FAULT=nack`.

use crate::common::{Reporter, TimeBase, bit, finish, idx_in, idx_out, param};
use carcilator_rt::foreign::{Foreign, Init, Io};
use hdmi::checker::LinkMode;
use hdmi::ddc::{DdcChecker, DdcSink, HpdSink};
use hdmi::edid::{CeaExt, EdidBuilder, Vsdb};
use hdmi::hf_vsdb::{self, HfVsdb};
use hdmi::link20::{Cfg20, Link20};
use hdmi::rev::Rev;
use hdmi::scdc::{ReadRequest, SCDC_ADDR, Scdc, ScdcTarget, Shared, SinkBug, upd};
use hdmi::sink::Sink;
use hdmi::source::default_pixel;
use periph::i2c::controller::Bus;
use periph::i2c::target::{Target, TargetCfg};
use std::sync::{Arc, Mutex};

/// The state both modules share.
pub struct Hub {
    pub scdc: Shared,
    pub link: Link20,
    pub printed: usize,
    pub printed_inner: usize,
}

static HUB: Mutex<Option<Arc<Mutex<Hub>>>> = Mutex::new(None);

/// DC_30bit_420 / DC_36bit_420 of the sink's HF-VSDB: DC420 = 0 / 1 sets them, the default (2) declares them whenever the sink declares a character rate above 340 Mcsc.
fn dc420(init: &Init<'_>) -> bool {
    match param(init, "DC420", 2) {
        2 => param(init, "MAXRATE", 0) != 0,
        v => v != 0,
    }
}

fn hf_of(init: &Init<'_>) -> HfVsdb {
    HfVsdb {
        version: 1,
        scdc_present: param(init, "SCDC", 1) != 0,
        rr_capable: param(init, "RRCAP", 0) != 0,
        // 10.3.2: LTE_340Mcsc_scramble is 0 without SCDC_Present (rule E3 caught the sink EDID of the `nosc` config declaring it)
        lte_340_scramble: param(init, "SCDC", 1) != 0 && param(init, "LTE", 1) != 0,
        max_tmds_char_rate: param(init, "MAXRATE", 0) as u8,
        dc_30_420: dc420(init),
        dc_36_420: dc420(init),
        ..Default::default()
    }
}

fn hub(init: &Init<'_>) -> Arc<Mutex<Hub>> {
    let mut g = HUB.lock().unwrap();
    if let Some(h) = g.as_ref() {
        return h.clone();
    }
    let tmds_ps = param(init, "TMDS_PS", 40_000) as u64;
    let mut cfg = Cfg20::new(1_000_000_000_000 / tmds_ps);
    cfg.inner.mode = LinkMode::Hdmi;
    cfg.inner.avi_required = true;
    cfg.hf = if param(init, "HF", 1) != 0 { Some(hf_of(init)) } else { None };
    cfg.sends_420 = param(init, "Y420", 0) != 0;
    cfg.depth_bits = param(init, "DEPTH", 24) as u32;
    // the source RTL has no interlaced raster: +INTERLACED=1 declares what the testbench configured the source to send (Cfg20.interlaced), it only exercises HDMI2-Y6 end to end
    cfg.interlaced = init.plusarg("INTERLACED=").is_some_and(|v| v != "0");
    let scdc = Scdc::shared();
    if let Some(n) = init.plusarg("SINK_BUG=").and_then(|v| v.parse::<i64>().ok()) {
        scdc.lock().unwrap().bug = match n {
            1 => SinkBug::FlagStuck,
            2 => SinkBug::NoStatusUpdate,
            _ => SinkBug::None,
        };
    }
    scdc.lock().unwrap().set_manufacturer([0x00, 0x1A, 0x2B], "CARCSNK", (1, 0), (1, 0));
    let h = Arc::new(Mutex::new(Hub { scdc, link: Link20::new(cfg), printed: 0, printed_inner: 0 }));
    *g = Some(h.clone());
    h
}

fn build_edid(init: &Init<'_>) -> Vec<u8> {
    let phys = param(init, "PHYS", 0x1000) as u16;
    let p = [(phys >> 12) as u8 & 0xF, (phys >> 8) as u8 & 0xF, (phys >> 4) as u8 & 0xF, phys as u8 & 0xF];
    let vsdb = Vsdb { phys: p, max_tmds: if param(init, "MAXRATE", 0) != 0 { 34 } else { 0 }, ..Default::default() };
    let mut cea = CeaExt { vsdb: Some(vsdb), ..Default::default() };
    if param(init, "HF", 1) != 0 {
        cea.extra_blocks.push(hf_of(init).block());
    }
    EdidBuilder { cea: Some(cea), ..Default::default() }.build()
}

fn print_new(h: &mut Hub, rep: &mut Reporter, io: &mut Io<'_>) {
    while h.printed < h.link.reports.len() {
        let v = h.link.reports[h.printed].clone();
        h.printed += 1;
        rep.violation(io, "HDMI", v.id, &format!("{} t={} ps: {}", v.id, v.t, v.msg));
    }
    while h.printed_inner < h.link.inner.violations.len() {
        let v = &h.link.inner.violations[h.printed_inner];
        let (id, line) = (v.rule.id(), format!("{v}"));
        h.printed_inner += 1;
        rep.violation(io, "HDMI", id, &line);
    }
}

/// A sink without SCDC: it does not acknowledge 0xA8 / 0xA9 (10.4.3) but the attempt is logged for the checker (a marker access to offset 0).
struct AbsentScdc {
    s: Shared,
}

impl periph::i2c::target::Behavior for AbsentScdc {
    fn select(&mut self, t: u64, _a7: u8, read: bool) -> bool {
        self.s.lock().unwrap().log.push((t, !read, 0, 0));
        false
    }
    fn write(&mut self, _t: u64, _b: u8) -> bool {
        false
    }
    fn read(&mut self, _t: u64) -> u8 {
        0xFF
    }
}

// ---- the DDC / SCDC side ----------------------------------------------------------------------------------------------------------------------------------

pub struct Hdmi2DdcSink {
    hub: Arc<Mutex<Hub>>,
    ddc: DdcSink,
    scdc_t: Target<ScdcTarget>,
    absent_t: Target<AbsentScdc>,
    rr: ReadRequest,
    hpd: HpdSink,
    chk: DdcChecker,
    rep: Reporter,
    tb: TimeBase,
    nack: bool,
    scdc_present: bool,
    printed_d: usize,
    printed_i: usize,
    log_pos: usize,
    set_pos: usize,
    status_pos: usize,
    last_pin: bool,
    last_bus: Bus,
    pending_edid: Vec<(String, String)>,
    wake: usize,
    scl: usize,
    sda: usize,
    p5v: usize,
    pin: usize,
    o_scl: usize,
    o_sda: usize,
    o_hpd: usize,
    o_viol: usize,
}

impl Foreign for Hdmi2DdcSink {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let h = hub(init);
        let edid = build_edid(init);
        let mut pending = Vec::new();
        for v in hdmi::edid::check(&edid, true) {
            pending.push((v.rule.id().to_string(), format!("{v}")));
        }
        for v in hf_vsdb::check(&edid, Rev::V20) {
            pending.push((v.rule.id().to_string(), format!("{v}")));
        }
        let scdc = h.lock().unwrap().scdc.clone();
        let mut rr = ReadRequest::new();
        match init.plusarg("RR_FAULT=").and_then(|v| v.parse::<i64>().ok()) {
            Some(1) => rr.tbuf = 1_500_000,
            Some(2) => rr.timeout = 1_500_000_000,
            Some(3) => rr.holdoff = 5_000_000_000,
            _ => {}
        }
        Hdmi2DdcSink {
            hub: h,
            ddc: DdcSink::new(&edid),
            scdc_t: Target::new(TargetCfg::seven(SCDC_ADDR), ScdcTarget::new(scdc.clone())),
            absent_t: Target::new(TargetCfg::seven(SCDC_ADDR), AbsentScdc { s: scdc }),
            rr,
            hpd: HpdSink::new(param(init, "HPD_DELAY_PS", 200_000_000) as u64, 100_000_000_000),
            chk: DdcChecker::new(),
            rep: Reporter::new(init),
            tb: TimeBase::new(init),
            nack: init.plusarg("DDC_FAULT=") == Some("nack"),
            scdc_present: param(init, "SCDC", 1) != 0,
            printed_d: 0,
            printed_i: 0,
            log_pos: 0,
            set_pos: 0,
            status_pos: 0,
            last_pin: false,
            last_bus: Bus { scl: true, sda: true },
            pending_edid: pending,
            wake: idx_in(init, "wake"),
            scl: idx_in(init, "scl"),
            sda: idx_in(init, "sda"),
            p5v: idx_in(init, "p5v"),
            pin: idx_in(init, "tmds_pin"),
            o_scl: idx_out(init, "scl_lo"),
            o_sda: idx_out(init, "sda_lo"),
            o_hpd: idx_out(init, "hpd"),
            o_viol: idx_out(init, "viol"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        for o in [self.o_scl, self.o_sda, self.o_hpd, self.o_viol] {
            io.set_output(o, 0);
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        let name = self.rep.name.clone();
        self.tb.guard(io, &format!("HDMI 2 DDC sink {name}"), w);
        let t = self.tb.ps(io);
        for (id, line) in std::mem::take(&mut self.pending_edid) {
            self.rep.violation(io, "HDMI", &id, &line);
        }
        let bus = Bus { scl: bit(io, self.scl, true), sda: bit(io, self.sda, true) };
        let p5v = bit(io, self.p5v, false);
        let pin = bit(io, self.pin, false);
        let hpd = self.hpd.eval(t, p5v);
        let mut hub = self.hub.lock().unwrap();
        let scdc = hub.scdc.clone();
        {
            let mut s = scdc.lock().unwrap();
            s.set_p5v(t, p5v);
            s.set_hpd(t, hpd);
        }
        if pin && !self.last_pin {
            hub.link.clock_edge(t);
        }
        self.last_pin = pin;
        let d = if self.nack { Default::default() } else { self.ddc.eval(t, bus) };
        let sc = if self.nack {
            Default::default()
        } else if self.scdc_present {
            self.scdc_t.eval(t, bus)
        } else {
            self.absent_t.eval(t, bus)
        };
        let rr_lo = self.rr.eval(t, bus.scl, bus.sda, &scdc);
        // STOP: end of an SCDC transaction for the checker
        if bus.scl && bus.sda && !self.last_bus.sda {
            hub.link.scdc_stop(t);
        }
        self.last_bus = bus;
        hub.link.p5v(t, p5v);
        hub.link.hpd(t, hpd);
        hub.link.bus(t, bus.scl, bus.sda, rr_lo);
        // forward the register accesses and the sink's own events to the checker
        let (log, sets, stats) = {
            let s = scdc.lock().unwrap();
            (s.log[self.log_pos..].to_vec(), s.set_log[self.set_pos..].to_vec(), s.status_log[self.status_pos..].to_vec())
        };
        self.log_pos += log.len();
        self.set_pos += sets.len();
        self.status_pos += stats.len();
        for (ts, mask) in sets {
            hub.link.sink_raise(ts, mask);
        }
        for ts in stats {
            hub.link.status_change(ts);
        }
        for (ts, wr, off, v) in log {
            if wr {
                hub.link.scdc_write(ts, off, v);
            } else {
                hub.link.scdc_read(ts, off, v);
            }
        }
        self.chk.eval(t, bus.scl, bus.sda, p5v, hpd);
        while self.printed_d < self.chk.violations.len() {
            let v = &self.chk.violations[self.printed_d];
            let (id, line) = (v.rule.id(), format!("{v}"));
            self.printed_d += 1;
            self.rep.violation(io, "HDMI", id, &line);
        }
        while self.printed_i < self.chk.i2c_violations.len() {
            let v = &self.chk.i2c_violations[self.printed_i];
            let (id, line) = (v.rule.id(), format!("{v}"));
            self.printed_i += 1;
            self.rep.violation(io, "I2C", id, &line);
        }
        io.set_output(self.o_scl, u64::from(d.scl_lo || sc.scl_lo));
        io.set_output(self.o_sda, u64::from(d.sda_lo || sc.sda_lo || rr_lo));
        io.set_output(self.o_hpd, u64::from(hpd));
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
    }
}

// ---- the link receiver --------------------------------------------------------------------------------------------------------------------------------------

pub struct Hdmi2LinkSink {
    hub: Arc<Mutex<Hub>>,
    sink: Sink,
    rep: Reporter,
    done: bool,
    started: bool,
    ch: [usize; 3],
    i_done: usize,
    o_viol: usize,
    o_frames: usize,
    frames_wanted: usize,
    hact: usize,
    vact: usize,
    scr: bool,
    y420: bool,
    depth_bits: u32,
    pix_rep: u32,
    clocks: u64,
    clock_detected: bool,
    locked: bool,
    status_on: bool,
    err_chars: u64,
    trace: bool,
}

impl Foreign for Hdmi2LinkSink {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        Hdmi2LinkSink {
            hub: hub(init),
            sink: Sink::new(),
            rep: Reporter::new(init),
            done: false,
            started: false,
            ch: [idx_in(init, "ch0"), idx_in(init, "ch1"), idx_in(init, "ch2")],
            i_done: idx_in(init, "done_in"),
            o_viol: idx_out(init, "viol"),
            o_frames: idx_out(init, "frames"),
            frames_wanted: param(init, "FRAMES", 6) as usize,
            hact: param(init, "HACT", 32) as usize,
            vact: param(init, "VACT", 8) as usize,
            scr: param(init, "SCR", 1) != 0 && !matches!(init.plusarg("FAULT=").and_then(|v| v.parse::<i64>().ok()), Some(1 | 3)),
            y420: param(init, "Y420", 0) != 0,
            depth_bits: param(init, "DEPTH", 24) as u32,
            pix_rep: param(init, "PR", 0) as u32 + 1,
            clocks: 0,
            clock_detected: false,
            locked: false,
            status_on: false,
            err_chars: 0,
            trace: init.test_plusarg("SCDC_TRACE"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_frames, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if self.done {
            return;
        }
        let x = self.ch.iter().any(|&i| io.input_has_x(i));
        if !x {
            self.started = true;
        }
        if !self.started {
            return;
        }
        let tri = if x { [0x155, 0x155, 0x155] } else { [(io.input_u64(self.ch[0]) & 0x3FF) as u16, (io.input_u64(self.ch[1]) & 0x3FF) as u16, (io.input_u64(self.ch[2]) & 0x3FF) as u16] };
        let t = io.time();
        let hub_arc = self.hub.clone();
        let mut hub = hub_arc.lock().unwrap();
        let canon = hub.link.chars(t, tri);
        for c in canon {
            self.sink.step(c);
        }
        self.clocks += 1;
        let scdc = hub.scdc.clone();
        {
            let mut s = scdc.lock().unwrap();
            s.tick(t);
            if !self.clock_detected {
                self.clock_detected = true;
                s.set_status(0x01, true);
            }
            if !self.locked && self.clocks > 64 {
                self.locked = true;
                s.set_status(0x0E, true);
            }
            let on = hub.link.descr.scrambled && hub.link.descr.sscps.len() >= 2;
            if on != self.status_on {
                self.status_on = on;
                s.set_scrambler_status(on);
            }
        }
        print_new(&mut hub, &mut self.rep, io);
        let src_done = io.input_u64(self.i_done) & 1 != 0;
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_frames, self.sink.frames_done() as u64);
        if self.sink.frames_done() >= self.frames_wanted && src_done {
            self.done = true;
            hub.link.finish(t);
            print_new(&mut hub, &mut self.rep, io);
            drop(hub);
            self.conclude(io);
        }
        let _ = self.err_chars;
    }
}

impl Hdmi2LinkSink {
    fn conclude(&mut self, io: &mut Io<'_>) {
        let hub = self.hub.lock().unwrap();
        let s = &self.sink;
        let mut why: Vec<String> = Vec::new();
        let (mut bad, mut cmp) = (0u64, 0u64);
        let mut first_bad = String::new();
        for k in 0..self.frames_wanted.min(s.frames.len()).min(4) {
            let f = &s.frames[k];
            if f.lines.len() != self.vact {
                why.push(format!("frame {k} has {} lines, expected {}", f.lines.len(), self.vact));
                continue;
            }
            for (y, line) in f.lines.iter().enumerate() {
                if line.len() != self.hact {
                    bad += 1;
                    continue;
                }
                for (x, p) in line.iter().enumerate() {
                    cmp += 1;
                    let want = if self.y420 {
                        // the 4:2:0 test picture: 4:2:0 pixels 2 x and 2 x + 1 of line y in one mapped 4:4:4 pixel (7.1), `depth / 3` bits per component
                        hdmi::ycc420::mapped_pixel(x as u32 / self.pix_rep, y as u32, k as u32, self.depth_bits / 3)
                    } else {
                        let e = default_pixel(x as u32 / self.pix_rep, y as u32, k as u32);
                        [e[0] & 0xFF, e[1] & 0xFF, e[2] & 0xFF]
                    };
                    if *p != want {
                        bad += 1;
                        if first_bad.is_empty() {
                            first_bad = format!("frame {k} ({x},{y}) got {p:?} want {want:?}");
                        }
                    }
                }
            }
        }
        if bad > 0 {
            why.push(format!("{bad} pixel mismatches, first: {first_bad}"));
        }
        if self.scr != hub.link.descr.scrambled {
            why.push(format!("scrambled stream: {} but the run expects {}", hub.link.descr.scrambled, self.scr));
        }
        if self.scr && hub.link.descr.sscps.len() < self.frames_wanted.saturating_sub(2) {
            why.push(format!("only {} SSCPs for {} frames", hub.link.descr.sscps.len(), self.frames_wanted));
        }
        let scdc = hub.scdc.lock().unwrap();
        if self.trace {
            for e in scdc.log.iter().filter(|e| e.2 == 0x10 || e.2 == 0x21) {
                io.print(&format!("SCDC TRACE t={} {} off={:#04x} v={:#04x}\n", e.0, if e.1 { "W" } else { "R" }, e.2, e.3));
            }
        }
        let counters = format!(
            "frames={} pix_compared={} pix_mismatch={} sscps={} scrambled={} scdc_reads={} scdc_writes={} flags_cleared={} rr_serviced={} char_rate={} clocks={} rules=[{}]",
            s.frames_done(),
            cmp,
            bad,
            hub.link.descr.sscps.len(),
            u8::from(hub.link.descr.scrambled),
            scdc.log.iter().filter(|e| !e.1).count(),
            scdc.log.iter().filter(|e| e.1).count(),
            scdc.log.iter().filter(|e| e.1 && e.2 == 0x10 && e.3 != 0).count(),
            scdc.rr_events,
            hub.link.char_rate_hz.unwrap_or(0),
            self.clocks,
            self.rep.counts()
        );
        let _ = upd::ALL;
        let name = self.rep.name.clone();
        let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
        finish(io, "HDMI", &name, res);
    }
}
