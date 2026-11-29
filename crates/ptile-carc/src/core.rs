// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The P-tile shell core, independent of any simulator: one [`PtileCore::tick`] per `coreclkout_hip` rising edge. Inside, the pcie4
//! transaction core (`pcie4_carc::core::Core`: the endpoint engine linked to a root-complex engine running the host program, composed
//! or fast path) runs behind the PG213 CQ/CC/RQ/RC streams, which this layer converts to and from the P-tile's Avalon-ST TLP interface
//! (`docs/ref/intel_ptile_ports.md`): segments, header/data split, readyLatency, the TDM credit limit, the `tl_cfg` bus.
//!
//! The Avalon-ST checker (`ptile-axis`, rules `docs/ref/intel_ptile_rules.md`) runs on every edge when enabled and its first violation
//! stops the run with the rule ID.

use crate::conv;
use pcie4_axis::{tuser_width, Beat, CcPacker, CqUnpacker, Interface, RcUnpacker, RqPacker};
use pcie4_carc::cfg::CoreCfg;
use pcie4_carc::core::{Core, Inputs, Outputs, StreamIn};
use ptile_axis::check::{CheckCfg, Checker, Sample};
use ptile_axis::credit::CdtsModel;
use ptile_axis::{Cycle, Mode, Packer, Tlp};
use std::collections::VecDeque;

/// `coreclkout_hip` cycles between the inner link coming up and the shell reporting `link_up_o` / `dl_up_o` (flow-control initialisation: the
/// credit limits are meaningful from then on; the guide does not say how long after link-up they are, `[I]`).
pub const LINK_UP_DELAY: u64 = 128;

/// Shell configuration.
#[derive(Clone, Debug)]
pub struct PtileCfg {
    /// The inner transaction core's configuration (width 512/256 Dword-aligned, client tags: set by [`PtileCfg::new`]).
    pub core: CoreCfg,
    pub mode: Mode,
    /// RX readyLatency of the model: the IP sends in a cycle only if `rx_st_ready_i` was high this many cycles earlier (0..=27; the guide's
    /// worst case is 27, guide 4.4.3).
    pub rx_lat: u32,
    /// TX backpressure injection: `(period, low)`: `tx_st_ready_o` is low for `low` cycles of every `period` (0 = never).
    pub tx_stall: (u32, u32),
    /// Run the Avalon-ST protocol checker.
    pub check: bool,
    /// Findings that rest on an open point of the guide (`[I]`) are reported but do not stop the run.
    pub infer_warn: bool,
    /// Beats of CC/RQ the shell queues before `tx_st_ready_o` drops.
    pub tx_backlog: usize,
    /// `+PTILE_TRACE`: log every TLP at the Avalon-ST boundary (cycle, direction, header, data DWs).
    pub trace: bool,
    /// Device Serial Number (guide Tbl 99: DW2 << 32 | DW1), served when the DSN capability is enabled.
    pub dsn: u64,
}

impl PtileCfg {
    pub fn new(mut core: CoreCfg, mode: Mode) -> PtileCfg {
        core.width = match mode {
            Mode::X16 => pcie4_axis::Width::W512,
            Mode::X8 => pcie4_axis::Width::W256,
        };
        core.cq_align = pcie4_axis::Alignment::DwordAligned;
        core.rq_align = pcie4_axis::Alignment::DwordAligned;
        core.straddle = 0;
        core.client_tag = true;
        PtileCfg { core, mode, rx_lat: 27, tx_stall: (0, 0), check: false, infer_warn: false, tx_backlog: 48, trace: false, dsn: 0 }
    }
}

/// What the shell samples at one edge.
#[derive(Clone, Debug)]
pub struct PtileIn {
    pub sys_reset_n: bool,
    pub rx_ready: bool,
    pub tx: Cycle,
    pub app_int: u8,
    pub flr_completed_pf: u8,
    pub app_err_valid: bool,
    pub x_tx_ctl: bool,
    pub x_rx_ctl: bool,
    pub x_err: bool,
}

impl PtileIn {
    pub fn idle(mode: Mode) -> PtileIn {
        PtileIn {
            sys_reset_n: true,
            rx_ready: false,
            tx: Cycle::idle(mode),
            app_int: 0,
            flr_completed_pf: 0,
            app_err_valid: false,
            x_tx_ctl: false,
            x_rx_ctl: false,
            x_err: false,
        }
    }
}

/// The outputs for the next cycle.
#[derive(Clone, Debug)]
pub struct PtileOut {
    pub rx: Cycle,
    pub tx_ready: bool,
    pub cdts_limit: u16,
    pub cdts_idx: u8,
    pub link_up: bool,
    pub dl_up: bool,
    pub ltssm: u8,
    pub reset_status_n: bool,
    pub tl_add: u8,
    pub tl_ctl: u16,
    pub tl_func: u8,
    pub dl_timer_update: bool,
    pub pm_state: u8,
    pub pm_dstate: u32,
    pub flr_rcvd_pf: u8,
    pub log: Vec<String>,
    pub done: Option<bool>,
    pub fatal: Option<String>,
}

impl PtileOut {
    pub fn idle(mode: Mode) -> PtileOut {
        PtileOut {
            rx: Cycle::idle(mode),
            tx_ready: false,
            cdts_limit: 0,
            cdts_idx: 0,
            link_up: false,
            dl_up: false,
            ltssm: 0,
            reset_status_n: false,
            tl_add: 0,
            tl_ctl: 0,
            tl_func: 0,
            dl_timer_update: false,
            pm_state: 0,
            pm_dstate: 1,
            flr_rcvd_pf: 0,
            log: Vec::new(),
            done: None,
            fatal: None,
        }
    }
}

fn stream(b: Option<&Beat>, words: usize, uw: usize) -> StreamIn {
    match b {
        Some(b) => StreamIn { tvalid: true, tdata: b.tdata.clone(), tkeep: b.tkeep, tlast: b.tlast, tuser: b.tuser.clone() },
        None => StreamIn { tvalid: false, tdata: vec![0; words], tkeep: 0, tlast: false, tuser: vec![0; uw] },
    }
}

fn trace_line(cyc: u64, what: &str, t: &Tlp, desc: &[u32]) -> String {
    let d: Vec<String> = t.data.iter().take(4).map(|x| format!("{x:08x}")).collect();
    format!("PTILE-TRACE: cyc {cyc} {what} hdr {:08x?} data[{}]({}) bar {} desc {:08x?}", t.hdr, t.data.len(), d.join(" "), t.bar, desc)
}

pub struct PtileCore {
    pub cfg: PtileCfg,
    core: Core,
    check: Option<Checker>,
    cqu: CqUnpacker,
    rcu: RcUnpacker,
    ccp: CcPacker,
    rqp: RqPacker,
    rx_q: VecDeque<Tlp>,
    tx_unpack: ptile_axis::Unpacker,
    packer: Packer,
    cc_q: VecDeque<Beat>,
    rq_q: VecDeque<Beat>,
    next_in: Inputs,
    core_out: Outputs,
    words: usize,
    uwords: [usize; 2],
    cdts: CdtsModel,
    cyc: u64,
    rx_hist: VecDeque<bool>,
    last: PtileOut,
    flr_latch: bool,
    flr_acked: bool,
    flr_done_hold: u8,
    dl_obs: (u8, u8, u8),
    release: Option<u64>,
    /// `user_clk` cycle at which the inner core's link came up (the shell reports link-up a little later: flow-control initialisation).
    up_since: Option<u64>,
    seq: u8,
    /// Violations seen (for the summary).
    pub violations: usize,
    /// TLPs the application sent / the IP delivered.
    pub tx_tlps: u64,
    pub rx_tlps: u64,
    finished: bool,
}

impl PtileCore {
    pub fn new(cfg: PtileCfg, core: Core) -> Result<PtileCore, String> {
        let c = &cfg.core;
        let e = |x: pcie4_axis::Error| x.to_string();
        let words = c.width.bits() / 64;
        let uw = |i| tuser_width(i, c.width).div_ceil(64);
        let mut ck = CheckCfg::new(cfg.mode);
        ck.bars = c.bars.iter().enumerate().fold(0u8, |m, (i, b)| if b.size != 0 { m | 1 << i } else { m });
        ck.funcs = 1;
        ck.credit_slack = [16, 1024];
        // the root-complex engine advertises finite Completion credits to the endpoint (a property of the partner, not of the IP)
        ck.infinite_cpl = false;
        let mut p = PtileCore {
            core,
            check: cfg.check.then(|| Checker::new(ck)),
            cqu: CqUnpacker::new(c.axi(Interface::Cq)).map_err(e)?,
            rcu: RcUnpacker::new(c.axi(Interface::Rc)).map_err(e)?,
            ccp: CcPacker::new(c.axi(Interface::Cc)).map_err(e)?,
            rqp: RqPacker::new(c.axi(Interface::Rq)).map_err(e)?,
            rx_q: VecDeque::new(),
            tx_unpack: ptile_axis::Unpacker::tx(),
            packer: Packer::new(cfg.mode),
            cc_q: VecDeque::new(),
            rq_q: VecDeque::new(),
            next_in: Inputs::default(),
            core_out: Outputs::default(),
            words,
            uwords: [uw(Interface::Cc), uw(Interface::Rq)],
            cdts: CdtsModel::default(),
            cyc: 0,
            rx_hist: VecDeque::new(),
            last: PtileOut::idle(cfg.mode),
            flr_latch: false,
            flr_acked: false,
            flr_done_hold: 0,
            dl_obs: (0, 0, 0),
            release: None,
            up_since: None,
            seq: 0,
            violations: 0,
            tx_tlps: 0,
            rx_tlps: 0,
            finished: false,
            cfg,
        };
        p.next_in = p.idle_inputs();
        Ok(p)
    }

    fn idle_inputs(&self) -> Inputs {
        Inputs {
            cq_tready: true,
            rc_tready: true,
            cq_np_req: 3,
            cc: stream(None, self.words, self.uwords[0]),
            rq: stream(None, self.words, self.uwords[1]),
            ..Default::default()
        }
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    /// `tl_cfg_ctl_o` for address `add` of function 0 (guide Tbl 74), from the endpoint's configuration space and the link state.
    fn tl_value(&self, add: u8, o: &Outputs) -> u16 {
        let w = |byte| self.core.cfg_word(byte);
        let cmd = w(0x04);
        let devctl = w(0x68);
        let msi = w(0x48);
        let bit = |v: u32, i: u32| u16::from(v >> i & 1 != 0);
        match add {
            0x00 => {
                bit(cmd, 1) << 15 | bit(cmd, 6) << 13 | bit(cmd, 8) << 12 | bit(devctl, 2) << 11 | bit(devctl, 1) << 10 | bit(devctl, 0) << 9
                    | bit(devctl, 3) << 8 | bit(cmd, 2) << 7 | bit(devctl, 8) << 6 | ((devctl >> 12 & 7) as u16) << 3 | (devctl >> 5 & 7) as u16
            }
            0x01 => bit(devctl, 11) << 14 | bit(devctl, 4) << 13 | (self.core.cpl_id() >> 3 & 0x1f) << 8 | (o.bus_number as u16),
            0x02 => bit(cmd, 10) << 13 | bit(w(0x60 + 0x10), 3) << 14,
            0x05 => (1u16 << o.speed.min(3)) << 12,
            0x06 => w(0x4c) as u16,
            0x07 => (w(0x4c) >> 16) as u16,
            0x08 => w(0x50) as u16,
            0x09 => (w(0x50) >> 16) as u16,
            0x0c => {
                bit(msi, 16) | bit(msi, 23) << 1 | ((msi >> 20 & 7) as u16) << 2 | u16::from(o.msix_enable) << 5 | u16::from(o.msix_mask) << 6
            }
            0x0d => w(0x54) as u16,
            0x18 => 0x30, // infinite Completion header and data credits (EP)
            0x1c => 0x0100 | (1u16 << o.neg_width.min(4)),
            _ => 0,
        }
    }

    fn ltssm_map(o: &Outputs) -> u8 {
        if o.lnk_up {
            return 0x11; // S_L0
        }
        match o.phy_link_status {
            0 => 0x00, // S_DETECT_QUIET
            1 => 0x01, // S_DETECT_ACT
            _ => 0x04, // S_POLL_CONFIG [I: the shell does not map the engine's finer LTSSM states]
        }
    }

    fn violation(&mut self, v: &ptile_axis::check::Violation, log: &mut Vec<String>) -> Option<String> {
        self.violations += 1;
        log.push(format!("PTILE-CHK: {v}"));
        (!(v.inferred && self.cfg.infer_warn)).then(|| format!("PTILE-CHK {}", v.rule))
    }

    /// One `coreclkout_hip` edge.
    pub fn tick(&mut self, i: &PtileIn) -> PtileOut {
        self.cyc += 1;
        let mut log: Vec<String> = Vec::new();
        let mut fatal: Option<String> = None;
        let mode = self.cfg.mode;
        // ---- the Avalon-ST checker on what is on the wires now
        if self.check.is_some() {
            let l = &self.last;
            let s = Sample {
                rx: l.rx.clone(),
                rx_ready: i.rx_ready,
                tx: i.tx.clone(),
                tx_ready: l.tx_ready,
                // unknowns matter once the link is up (before that the application is still in reset)
                x_tx_ctl: i.x_tx_ctl && l.link_up,
                x_rx_ctl: i.x_rx_ctl && l.link_up,
                x_err: i.x_err && l.link_up,
                cdts_limit: l.cdts_limit,
                cdts_idx: l.cdts_idx,
                rx_buf_limit: 0,
                rx_buf_idx: 0,
                link_up: l.link_up,
                dl_up: l.dl_up,
                reset_n: l.reset_status_n,
                perst_n: i.sys_reset_n,
                ltssm: l.ltssm,
                app_int: i.app_int,
                tl_add: l.tl_add,
                tl_ctl: l.tl_ctl,
                tl_func: l.tl_func,
                dl_timer_update: l.dl_timer_update,
                flr_rcvd_pf: l.flr_rcvd_pf,
                flr_completed_pf: i.flr_completed_pf,
                err_valid: i.app_err_valid,
            };
            let ck = self.check.as_mut().expect("checker");
            ck.edge(&s);
            let vs = ck.take();
            for v in vs {
                if let Some(f) = self.violation(&v, &mut log) {
                    fatal.get_or_insert(f);
                }
            }
        }
        // ---- TLPs the application completed this edge: parse them (the checker's parser when enabled, else a local unpacker)
        let sent: Vec<Tlp> = match self.check.as_ref() {
            Some(ck) => ck.tx_done.clone(),
            None => {
                let mut u = std::mem::take(&mut self.tx_unpack);
                let v = u.push(&i.tx);
                self.tx_unpack = u;
                v
            }
        };
        for t in sent {
            self.tx_tlps += 1;
            if self.cfg.trace {
                log.push(trace_line(self.cyc, "TX app", &t, &[]));
            }
            if t.err {
                log.push("ptile: a TLP with tx_st_err_i was nullified".to_string());
                continue;
            }
            if let Err(e) = self.queue_tx(&t) {
                fatal.get_or_insert(format!("ptile: cannot send TLP {:08x?}: {e}", t.hdr));
            }
        }
        // ---- handshakes of the inner core's outputs of this cycle
        let out = self.core_out.clone();
        if let (Some(b), true) = (out.cq.as_ref(), self.next_in.cq_tready) {
            match self.cqu.push_all(b) {
                Ok(items) => {
                    for it in items {
                        match conv::tlp_from_cq(&it) {
                            Ok(t) => {
                                if self.cfg.trace {
                                    log.push(trace_line(self.cyc, "CQ->RX", &t, &it.desc));
                                }
                                self.rx_q.push_back(t)
                            }
                            Err(e) => log.push(format!("ptile: dropped a CQ item: {e}")),
                        }
                    }
                }
                Err(e) => {
                    fatal.get_or_insert(format!("ptile: CQ beat: {e}"));
                }
            }
        }
        if let (Some(b), true) = (out.rc.as_ref(), self.next_in.rc_tready) {
            match self.rcu.push_all(b) {
                Ok(items) => {
                    for it in &items {
                        let t = conv::tlp_from_rc(it);
                        if self.cfg.trace {
                            log.push(trace_line(self.cyc, "RC->RX", &t, &it.desc));
                        }
                        self.rx_q.push_back(t);
                    }
                }
                Err(e) => {
                    fatal.get_or_insert(format!("ptile: RC beat: {e}"));
                }
            }
        }
        if self.next_in.rq.tvalid && out.rq_tready {
            self.rq_q.pop_front();
        }
        if self.next_in.cc.tvalid && out.cc_tready {
            self.cc_q.pop_front();
        }
        // ---- FLR: flr_rcvd_pf_o stays high until the application pulses flr_completed_pf_i (guide Tbl 49). Only the first pulse of an FLR
        // counts: an application that holds flr_completed_pf_i high (the guide does not say how long the pulse is, [I]) must not keep the
        // handshake open; once the inner core has finished (`flr_in_process` low) the output drops and later pulses are ignored.
        if out.flr_in_process && !self.flr_latch {
            self.flr_latch = true;
            self.flr_acked = false;
        }
        if i.flr_completed_pf & 1 != 0 && self.flr_latch && !self.flr_acked {
            self.flr_acked = true;
            self.flr_done_hold = 2;
        }
        let flr_done = self.flr_done_hold > 0;
        self.flr_done_hold = self.flr_done_hold.saturating_sub(1);
        if !out.flr_in_process && self.flr_latch && self.flr_acked && !flr_done {
            self.flr_latch = false;
        }
        // ---- inputs for the next core edge
        let inp = Inputs {
            sys_reset_n: i.sys_reset_n,
            cq_tready: self.rx_q.len() < 64,
            rc_tready: self.rx_q.len() < 64,
            cq_np_req: 3,
            cc: stream(self.cc_q.front(), self.words, self.uwords[0]),
            rq: stream(self.rq_q.front(), self.words, self.uwords[1]),
            intx_int: i.app_int & 1,
            dsn: self.cfg.dsn,
            flr_done: u8::from(flr_done),
            ..Default::default()
        };
        let prev = std::mem::replace(&mut self.next_in, inp);
        self.core_out = self.core.tick(&prev);
        let mut o = self.core_out.clone();
        // the link is reported up once flow-control initialisation has certainly finished (LINK_UP_DELAY cycles after the engine's)
        if o.lnk_up {
            self.up_since.get_or_insert(self.cyc);
        } else {
            self.up_since = None;
        }
        let reported_up = self.up_since.is_some_and(|u| self.cyc - u >= LINK_UP_DELAY);
        o.lnk_up = reported_up;
        log.extend(o.log.iter().cloned());
        if let Some(f) = &o.fatal {
            fatal.get_or_insert(f.clone());
        }
        // ---- RX: segments, throttled by the application's ready 'rx_lat' cycles ago
        self.rx_hist.push_front(i.rx_ready);
        self.rx_hist.truncate(32);
        let lat = self.cfg.rx_lat.min(27) as usize;
        let allowed = self.rx_hist.get(lat.saturating_sub(1)).copied().unwrap_or(false) && o.lnk_up;
        while let Some(t) = self.rx_q.pop_front() {
            self.rx_tlps += 1;
            self.packer.push(&t);
        }
        let rx = self.packer.pop(if allowed { mode.segs() } else { 0 });
        // ---- TX ready, credits, configuration output, status
        let (period, low) = self.cfg.tx_stall;
        let stalled = period != 0 && (self.cyc % u64::from(period)) < u64::from(low);
        let backlog = self.cc_q.len() + self.rq_q.len();
        let tx_ready = o.lnk_up && backlog < self.cfg.tx_backlog && !stalled;
        self.cdts.set_engine(self.core.tx_fc());
        let (cdts_limit, cdts_idx) = self.cdts.step();
        let tl_add = (self.cyc % 0x1e) as u8;
        let tl_ctl = self.tl_value(tl_add, &o);
        let obs = ((self.core.cfg_word(0x68) >> 5 & 7) as u8, o.speed, o.neg_width);
        let dl_timer_update = obs != self.dl_obs;
        self.dl_obs = obs;
        let d = self.core.cfg_word(0x44) & 3;
        let dstate = match d {
            0 => 0b0001,
            1 => 0b0010,
            2 => 0b0100,
            _ => 0b1000,
        };
        if i.sys_reset_n {
            self.release.get_or_insert(self.cyc);
        } else {
            self.release = None;
        }
        let reset_status_n = self.release.is_some_and(|r| self.cyc - r >= 8);
        let mut res = PtileOut {
            rx,
            tx_ready,
            cdts_limit,
            cdts_idx,
            link_up: o.lnk_up,
            dl_up: o.lnk_up,
            ltssm: Self::ltssm_map(&o),
            reset_status_n,
            tl_add,
            tl_ctl,
            tl_func: 0,
            dl_timer_update,
            pm_state: 0,
            pm_dstate: dstate,
            flr_rcvd_pf: u8::from(self.flr_latch),
            log,
            done: o.done,
            fatal,
        };
        // ---- end of run: the checker's final pass and the summary line
        if res.done.is_some() && !self.finished {
            self.finished = true;
            if let Some(ck) = self.check.as_mut() {
                ck.finish();
                let vs = ck.take();
                for v in vs {
                    if let Some(f) = self.violation(&v, &mut res.log) {
                        res.fatal.get_or_insert(f);
                    }
                }
                let n = self.violations;
                res.log.push(format!(
                    "PTILE-CHK: {} ({} cycles, {} rules, {} violation(s), {} TLPs from the application, {} to it)",
                    if n == 0 { "PASS" } else { "FAIL" },
                    self.cyc,
                    ptile_axis::check::RULES.len(),
                    n,
                    self.tx_tlps,
                    self.rx_tlps
                ));
                if n != 0 {
                    res.fatal.get_or_insert("PTILE-CHK: violations".to_string());
                }
            }
        }
        if self.cfg.trace {
            if res.flr_rcvd_pf != self.last.flr_rcvd_pf {
                res.log.push(format!("PTILE-TRACE: cyc {} flr_rcvd_pf_o -> {}", self.cyc, res.flr_rcvd_pf));
            }
            if i.flr_completed_pf != 0 {
                res.log.push(format!("PTILE-TRACE: cyc {} flr_completed_pf_i = {:#x}", self.cyc, i.flr_completed_pf));
            }
            for (s, g) in res.rx.0.iter().enumerate() {
                if g.valid && g.sop {
                    res.log.push(format!("PTILE-TRACE: cyc {} rx_st seg {s} sop hdr {:08x?}", self.cyc, g.hdr));
                }
            }
        }
        self.last = res.clone();
        res
    }

    fn queue_tx(&mut self, t: &Tlp) -> Result<(), String> {
        let dw0 = t.hdr[0];
        if conv::is_completion(dw0) {
            let it = conv::cc_from_tlp(t)?;
            let beats = self.ccp.pack(&it).map_err(|e| e.to_string())?;
            self.cc_q.extend(beats);
        } else {
            self.seq = self.seq.wrapping_add(1);
            let it = conv::rq_from_tlp(t, self.seq)?;
            let tag = (t.hdr[1] >> 8 & 0xff) as u16;
            let _ = tag;
            if ptile_axis::tlp::typ(dw0) == 0 && (dw0 >> 23 & 1 != 0 || dw0 >> 19 & 1 != 0) {
                return Err("10-bit tags (tag >= 256) are not supported by the shell".to_string());
            }
            let beats = self.rqp.pack(&it).map_err(|e| e.to_string())?;
            self.rq_q.extend(beats);
        }
        Ok(())
    }
}
