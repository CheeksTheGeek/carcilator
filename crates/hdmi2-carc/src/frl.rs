// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `Hdmi2FrlSink`: the FRL end of the end-to-end testbench (`rtl/hdmi2_ref/tb_frl.sv`). CLOCKED on the FRL character clock (`carc_clock = "clk"`): one rising edge = one
//! character period; the lanes are parallel 18 bit words `ch0 .. ch3` (no serialisation, no lane skew). It is
//! * the SCDC target: a byte register bus (`req`, `we`, `addr`, `wdata` from the source, `ack`, `rdata` back, `ACC_CYC` clock cycles per access, "defined here": the I2C time is not
//!   modelled; consecutive accesses less than `2 * ACC_CYC + 8` cycles apart are one I2C transaction for the "cleared on read" counters) backed by the register file of
//!   `hdmi::scdc::Scdc`, driven by the sink side machine of `hdmi::frl::train::SinkFsm` and by the link receiver (lock bits, character errors, RS corrections),
//! * the FRL receiver (`FrlSink`): descrambling, 16b18b decoding, lane lock, character errors, Super Blocks, RS correction, packets -> Tri-Bytes, compared bit-exactly with the Tri-Byte
//!   stream the source is specified to send (the generator described in `rtl/hdmi2_ref/frl_src.sv`, implemented independently here: [`Expected`]),
//! * the rule checker (`hdmi::frl::check::Checker`), fed with the characters, every SCDC access and the transmitter's announcements derived from `ltp`, `ffe`, `phase`, `rate`.
//!
//! Time scale: the SCDC timers of the source run `SCALE` times faster than the specification's; the checker's training limits are divided by the same `SCALE` (reported in the PASS line).
//! Parameters: `LANES` (3 / 4), `TCLK_PS`, `SCALE`, `HACT`, `NLINES`, `ACC_CYC`, `SINK_PASS_MAX` (highest FRL_Rate at which the sink's link trains), `SINK_FFE` (TxFFE update requests the sink
//! needs at the highest rate), `SINK_ENDLESS`, `MIN_LINES`, `TIME_UNIT_FS`, `WAKE_PS`. Plusargs: `+SEED=n` (the PRNG of the video stream, as the source's), `+SINK_FAULT=n` (a defect of the SINK
//! side: 1 answers too late, 2 FRL_start too late, 3 lock bits never set, 4 RS corrections not counted, 5 RS_C_Valid never set, 6 character errors not counted), `+HDMI_QUIET`.

use crate::common::{Reporter, finish, idx_in, idx_out, param};
use carcilator_rt::foreign::{Foreign, Init, Io};
use hdmi::frl::check::{CheckCfg, Checker};
use hdmi::frl::lanes::Lanes;
use hdmi::frl::packet::Tb;
use hdmi::frl::stream::{Ev, FrlSink};
use hdmi::frl::train::{Access, ScdcPort, SinkCfg, SinkFsm, TxAct, Who, st};
use hdmi::scdc::{Scdc, off, upd};
use hdmi::{MS, Ps, US};

/// The Tri-Byte stream of the source (the description at the top of `frl_src.sv`), item by item.
pub struct Expected {
    px: u32,
    line: usize,
    next_active: bool,
    hact: usize,
    nlines: usize,
}

impl Expected {
    pub fn new(seed: u32, hact: usize, nlines: usize) -> Expected {
        Expected { px: if seed == 0 { 1 } else { seed }, line: 0, next_active: false, hact, nlines }
    }
    fn byte(&mut self) -> u8 {
        self.px ^= self.px << 13;
        self.px ^= self.px >> 17;
        self.px ^= self.px << 5;
        (self.px >> 16) as u8
    }
    /// The Tri-Bytes of the next item (a blanking period, then the active line, then the next line's ...).
    pub fn item(&mut self) -> Vec<Tb> {
        let ln = self.line;
        let mut v = Vec::new();
        if !self.next_active {
            let vs0 = ln == 0;
            v.extend(std::iter::repeat_n(Tb::Ctl { hs: false, vs: vs0, ctl: 0 }, 12 + ln % 4));
            if ln.is_multiple_of(2) {
                v.extend(std::iter::repeat_n(Tb::Ctl { hs: false, vs: vs0, ctl: 0b0101 }, 8));
                v.extend(std::iter::repeat_n(Tb::IGuard { hs: false, vs: vs0 }, 2));
                for _ in 0..1 + ln % 3 {
                    for c in 0..32 {
                        let n0 = if c != 0 { 8 } else { 0 } | (self.byte() & 1) << 2;
                        let n1 = self.byte() & 15;
                        let n2 = self.byte() & 15;
                        v.push(Tb::Island { hs: false, vs: vs0, n: [n0, n1, n2] });
                    }
                }
                v.extend(std::iter::repeat_n(Tb::IGuard { hs: false, vs: vs0 }, 2));
            }
            v.extend(std::iter::repeat_n(Tb::Ctl { hs: true, vs: false, ctl: 0 }, 12));
            v.extend(std::iter::repeat_n(Tb::Ctl { hs: true, vs: false, ctl: 0b0001 }, 8));
            self.next_active = true;
        } else {
            v.push(Tb::VGuard);
            v.push(Tb::VGuard);
            for _ in 0..self.hact {
                let (a, b, c) = (self.byte(), self.byte(), self.byte());
                v.push(Tb::Video([a, b, c]));
            }
            self.next_active = false;
            self.line = (self.line + 1) % self.nlines;
        }
        v
    }
}

/// The register file as the training machines' port: Source accesses go to the register file, the sink's own updates merge into the bits the sink machine owns, and every access
/// is logged for the checker.
struct Port<'a> {
    scdc: &'a mut Scdc,
    log: &'a mut Vec<Access>,
}

impl ScdcPort for Port<'_> {
    fn read(&mut self, t: Ps, o: u8) -> u8 {
        let v = self.scdc.read(t, o);
        self.log.push(Access { t, who: Who::Source, write: false, off: o, val: v });
        v
    }
    fn write(&mut self, t: Ps, o: u8, v: u8) {
        self.scdc.write(t, o, v);
        self.log.push(Access { t, who: Who::Source, write: true, off: o, val: v });
    }
    fn sink_set(&mut self, t: Ps, o: u8, v: u8) {
        let cur = self.scdc.raw(o);
        let merged = match o {
            off::STATUS_0 => cur & !st::FLT_READY | v & st::FLT_READY,
            off::UPDATE_0 => cur & !(upd::FRL_START | upd::FLT_UPDATE) | v & (upd::FRL_START | upd::FLT_UPDATE),
            _ => v,
        };
        self.scdc.sink_set(o, merged);
        // the checker sees the register as the Source would
        self.log.push(Access { t, who: Who::Sink, write: true, off: o, val: merged });
    }
}

pub struct Hdmi2FrlSink {
    rep: Reporter,
    tb: crate::common::TimeBase,
    lanes: Lanes,
    nl: usize,
    scale: u64,
    scdc: Scdc,
    fsm: SinkFsm,
    chk: Checker,
    frl: FrlSink,
    exp: Expected,
    hact: usize,
    min_lines: usize,
    sink_fault: u8,
    ch: [usize; 4],
    i_rst: usize,
    i_valid: usize,
    i_ltp: usize,
    i_ffe: usize,
    i_phase: usize,
    i_rate: usize,
    i_done: usize,
    i_req: usize,
    i_we: usize,
    i_addr: usize,
    i_wdata: usize,
    o_ack: usize,
    o_rdata: usize,
    o_viol: usize,
    acc_cyc: u32,
    // bus
    serving: Option<(u32, u8)>,
    need_low: bool,
    rdata: u8,
    idle: u32,
    in_txn: bool,
    // pin history
    prev_phase: u64,
    prev_ltp: [u8; 4],
    prev_ffe: [u8; 4],
    printed: usize,
    started: bool,
    ended: bool,
    // counters
    cycles: u64,
    accesses: u64,
    rs_first: bool,
    trained_rate: u8,
    tbs_checked: usize,
}

impl Foreign for Hdmi2FrlSink {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let lanes = if param(init, "LANES", 4) == 3 { Lanes::L3 } else { Lanes::L4 };
        let scale = param(init, "SCALE", 1000).max(1) as u64;
        let tclk = param(init, "TCLK_PS", 2000) as Ps;
        let hact = param(init, "HACT", 12) as usize;
        let mut cc = CheckCfg::new(lanes);
        cc.char_ps = tclk;
        cc.hc_bytes = Some(3 * hact);
        cc.data = false;
        cc.scale = scale;
        let sink_fault = init.plusarg("SINK_FAULT=").and_then(|v| v.parse().ok()).unwrap_or(0u8);
        let mut sc = SinkCfg::new();
        sc.ready_ps = MS / scale;
        sc.respond_ps = 500 * US / scale;
        sc.start_ps = 100 * US / scale;
        if sink_fault == 1 {
            sc.respond_ps = 25 * MS / scale;
        }
        if sink_fault == 2 {
            sc.start_ps = 250 * MS / scale;
        }
        let pass_max = param(init, "SINK_PASS_MAX", 6) as usize;
        for r in 1..7 {
            sc.passes[r] = r <= pass_max;
        }
        sc.ffe_needed[6] = param(init, "SINK_FFE", 0) as u8;
        sc.endless = param(init, "SINK_ENDLESS", 0) != 0;
        let seed = init.plusarg("SEED=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(1);
        Hdmi2FrlSink {
            rep: Reporter::new(init),
            tb: crate::common::TimeBase::new(init),
            lanes,
            nl: lanes.n(),
            scale,
            scdc: Scdc::new(),
            fsm: SinkFsm::new(sc),
            chk: Checker::new(cc),
            frl: FrlSink::new(lanes),
            exp: Expected::new(seed, hact, param(init, "NLINES", 4) as usize),
            hact,
            min_lines: param(init, "MIN_LINES", 6) as usize,
            sink_fault,
            ch: [idx_in(init, "ch0"), idx_in(init, "ch1"), idx_in(init, "ch2"), idx_in(init, "ch3")],
            i_rst: idx_in(init, "rst_n"),
            i_valid: idx_in(init, "tx_valid"),
            i_ltp: idx_in(init, "ltp"),
            i_ffe: idx_in(init, "ffe"),
            i_phase: idx_in(init, "phase"),
            i_rate: idx_in(init, "rate"),
            i_done: idx_in(init, "done"),
            i_req: idx_in(init, "req"),
            i_we: idx_in(init, "we"),
            i_addr: idx_in(init, "addr"),
            i_wdata: idx_in(init, "wdata"),
            o_ack: idx_out(init, "ack"),
            o_rdata: idx_out(init, "rdata"),
            o_viol: idx_out(init, "viol"),
            acc_cyc: param(init, "ACC_CYC", 12) as u32,
            serving: None,
            need_low: false,
            rdata: 0,
            idle: 0,
            in_txn: false,
            prev_phase: 0,
            prev_ltp: [0; 4],
            prev_ffe: [0; 4],
            printed: 0,
            started: false,
            ended: false,
            cycles: 0,
            accesses: 0,
            rs_first: true,
            trained_rate: 0,
            tbs_checked: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_ack, 0);
        io.set_output(self.o_rdata, 0);
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let mut ack = 0u64;
        let known = !io.input_has_x(self.i_rst) && io.input_u64(self.i_rst) & 1 != 0 && !io.input_has_x(self.i_phase);
        if known && !self.ended {
            if !self.started {
                self.started = true;
                self.fsm.start(self.tb.ps(io));
            }
            let now = self.tb.ps(io);
            self.cycles += 1;
            ack = self.step(io, now);
        }
        io.set_output(self.o_ack, ack);
        io.set_output(self.o_rdata, u64::from(self.rdata));
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
    }
}

impl Hdmi2FrlSink {
    fn pin(&self, io: &Io<'_>, i: usize) -> u64 {
        if io.input_has_x(i) { 0 } else { io.input_u64(i) }
    }

    fn step(&mut self, io: &mut Io<'_>, now: Ps) -> u64 {
        // ---- the transmitter's announcements, from the debug pins
        let phase = self.pin(io, self.i_phase);
        let ltp = self.pin(io, self.i_ltp);
        let ffe = self.pin(io, self.i_ffe);
        let rate = self.pin(io, self.i_rate) as u8;
        let mut log: Vec<Access> = Vec::new();
        if phase != self.prev_phase {
            match phase {
                2 => {
                    self.chk.tx(now, TxAct::Stop);
                    self.chk.tx(now, TxAct::FrlGaps { rate });
                    self.trained_rate = rate;
                }
                3 => self.chk.tx(now, TxAct::Video),
                4 => self.chk.tx(now, TxAct::Tmds),
                1 if self.prev_phase >= 2 => self.chk.tx(now, TxAct::Stop),
                _ => {}
            }
            self.prev_phase = phase;
        }
        for l in 0..4 {
            let p = (ltp >> (4 * l) & 0xF) as u8;
            if p != self.prev_ltp[l] {
                self.prev_ltp[l] = p;
                if p != 0 && phase == 1 {
                    self.chk.tx(now, TxAct::Ltp { lane: l, pat: p });
                }
            }
            let f = (ffe >> (2 * l) & 3) as u8;
            if f != self.prev_ffe[l] {
                self.prev_ffe[l] = f;
                self.chk.tx(now, TxAct::Ffe { lane: l, level: f });
            }
        }
        // ---- the SCDC bus
        let mut ack = 0u64;
        let req = self.pin(io, self.i_req) & 1 != 0;
        if !req {
            self.need_low = false;
        }
        if let Some((n, _)) = self.serving.as_mut() {
            if *n <= 1 {
                self.serving = None;
                ack = 1;
            } else {
                *n -= 1;
            }
        } else if req && !self.need_low {
            let (we, addr, wdata) = (self.pin(io, self.i_we) & 1 != 0, self.pin(io, self.i_addr) as u8, self.pin(io, self.i_wdata) as u8);
            self.accesses += 1;
            self.in_txn = true;
            self.idle = 0;
            let mut port = Port { scdc: &mut self.scdc, log: &mut log };
            if we {
                port.write(now, addr, wdata);
                self.fsm.source_wrote(now, addr, wdata);
            } else {
                self.rdata = port.read(now, addr);
            }
            self.serving = Some((self.acc_cyc.max(1), 0));
            self.need_low = true;
        } else {
            self.idle += 1;
            if self.in_txn && self.idle > 2 * self.acc_cyc + 8 {
                self.in_txn = false;
                self.scdc.stop(now);
            }
        }
        // ---- the sink side machine and the register file's own clock
        self.scdc.tick(now);
        {
            let mut port = Port { scdc: &mut self.scdc, log: &mut log };
            self.fsm.tick(now, &mut port);
        }
        // ---- the link
        let encs: Vec<u32> = (0..self.nl).map(|l| (self.pin(io, self.ch[l]) & 0x3FFFF) as u32).collect();
        let valid = self.pin(io, self.i_valid) & 1 != 0;
        for a in log.drain(..) {
            self.chk.access(a);
        }
        if valid {
            let mut padded = [0u32; 4];
            padded[..self.nl].copy_from_slice(&encs);
            self.chk.chars(now, &padded);
            if phase >= 2 {
                let evs = self.frl.step(now, &encs);
                self.link_events(now, evs);
                if self.frl.frl_detected() {
                    self.fsm.set_frl_detected(now);
                }
            }
        } else {
            self.chk.tick(now);
        }
        // ---- violations
        while self.printed < self.chk.violations.len() {
            let v = &self.chk.violations[self.printed];
            let (id, line) = (v.rule.id(), format!("{v}"));
            self.printed += 1;
            self.rep.violation(io, "HDMI", id, &line);
        }
        if self.pin(io, self.i_done) & 1 != 0 {
            self.ended = true;
            self.conclude(io, now);
        }
        ack
    }

    fn link_events(&mut self, now: Ps, evs: Vec<Ev>) {
        for e in evs {
            match e {
                Ev::Lock { lane, locked, .. } => {
                    if self.sink_fault != 3 {
                        self.scdc.set_status(st::LOCKED[lane], locked);
                        // the checker sees the status register as the Source would read it
                        let val = self.scdc.raw(off::STATUS_0);
                        self.chk.access(Access { t: now, who: Who::Sink, write: true, off: off::STATUS_0, val });
                    }
                    if locked && self.sink_fault != 6 {
                        self.scdc.set_ced_valid(lane, true);
                    }
                }
                Ev::Ced { lane, .. } => {
                    if self.sink_fault != 6 {
                        self.scdc.ced_error(now, lane);
                    }
                }
                Ev::Sb(sb) => {
                    if self.rs_first {
                        self.rs_first = false;
                        if self.sink_fault != 5 {
                            self.scdc.set_rs_valid(true);
                        }
                    }
                    if self.sink_fault != 4 {
                        for _ in 0..sb.rs.corrected {
                            self.scdc.rs_correction(now);
                        }
                    }
                }
                Ev::StrayMarker { .. } => {}
            }
        }
    }

    fn conclude(&mut self, io: &mut Io<'_>, now: Ps) {
        self.chk.finish(now);
        while self.printed < self.chk.violations.len() {
            let v = &self.chk.violations[self.printed];
            let (id, line) = (v.rule.id(), format!("{v}"));
            self.printed += 1;
            self.rep.violation(io, "HDMI", id, &line);
        }
        // the received Tri-Byte stream against the specified one
        let got = std::mem::take(&mut self.frl.tb);
        let mut why: Vec<String> = Vec::new();
        let mut pos = 0usize;
        let mut lines = 0usize;
        let mut mismatch = String::new();
        'outer: while pos < got.len() {
            let item = self.exp.item();
            for t in &item {
                if pos >= got.len() {
                    break 'outer;
                }
                if got[pos] != *t {
                    mismatch = format!("Tri-Byte {pos}: got {:?}, expected {:?}", got[pos], t);
                    break 'outer;
                }
                pos += 1;
            }
            if matches!(item[0], Tb::VGuard) {
                lines += 1;
            }
        }
        self.tbs_checked = pos;
        if !mismatch.is_empty() {
            why.push(mismatch);
        }
        if self.trained_rate == 0 {
            why.push("the link never reached LTS:P".into());
        }
        if lines < self.min_lines {
            why.push(format!("only {lines} complete video lines received, {} wanted", self.min_lines));
        }
        if self.frl.bad_lines + self.frl.bad_blank > 0 {
            why.push(format!("{} bad active lines, {} bad blanking packets", self.frl.bad_lines, self.frl.bad_blank));
        }
        let locked = self.frl.rx.locked.iter().filter(|x| **x).count();
        let counters = format!(
            "sbs={} lines={} tribytes={} rate={} lanes={} locked={} accesses={} corrected={} ced={} uncorrectable={} gaps={} scale={}",
            self.frl.super_blocks,
            lines,
            self.tbs_checked,
            self.trained_rate,
            self.nl,
            locked,
            self.accesses,
            self.frl.corrected,
            self.frl.ced.iter().sum::<u64>(),
            self.frl.uncorrectable,
            self.frl.gaps,
            self.scale
        );
        let _ = (self.lanes, self.hact);
        let name = self.rep.name.clone();
        finish(io, "HDMI", &name, if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) });
    }
}
