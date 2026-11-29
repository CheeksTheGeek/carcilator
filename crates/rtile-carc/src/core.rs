// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The R-tile shell core, independent of any simulator: one [`RtileCore::tick`] per `coreclkout_hip` rising edge. Inside, the pcie4
//! transaction core (through `ptile_carc::bridge::Bridge`, shared with the P-tile shell) runs behind the PG213 streams, which this layer
//! converts to and from the R-tile's Avalon-ST interface (`docs/ref/intel_rtile_ports.md`): segments with separate header / data / prefix
//! valids, the credit init / ack / update handshakes of both directions, the interrupt, FLR and Hard IP reconfiguration ports (sampled on every
//! `coreclkout_hip` edge: `slow_clk` is its divide-by-2 `[I]`).
//!
//! The Avalon-ST checker (`rtile-axis`, rules `docs/ref/intel_rtile_rules.md`) runs on every edge when enabled; its first violation stops the
//! run with the rule ID.

use pcie4_carc::cfg::CoreCfg;
use pcie4_carc::core::{Core, Outputs};
use ptile_axis::Tlp;
use ptile_carc::bridge::{trace_line, Bridge};
use rtile_axis::check::{CfgSnap, CheckCfg, Checker, Sample};
use rtile_axis::credit::{RxGrant, TxGen};
use rtile_axis::{Cycle, Mode, RxPacker, Unpacker};

/// `coreclkout_hip` cycles from an accepted `hip_reconfig` read to `readdatavalid` `[I]`.
pub const RC_LATENCY: u32 = 4;
/// Cycles `hip_reconfig_waitrequest_o` is high after a read was accepted `[I]`.
pub const RC_WAIT: u32 = 2;
/// Cycles `app_int_ready_o` stays low after a change of `app_int_i` `[I]`.
pub const INT_BUSY: u32 = 4;
/// Cycles `flr_rcvd_pf_o` is high (one `slow_clk` cycle).
pub const FLR_PULSE: u64 = 2;

#[derive(Clone, Debug)]
pub struct RtileCfg {
    pub core: CoreCfg,
    pub mode: Mode,
    /// TX backpressure injection: `(period, low)`: `tx_st_ready_o` is low for `low` cycles of every `period` (0 = never).
    pub tx_stall: (u32, u32),
    pub check: bool,
    pub infer_warn: bool,
    /// Beats of CC/RQ the shell queues before `tx_st_ready_o` drops.
    pub tx_backlog: usize,
    pub trace: bool,
    pub dsn: u64,
}

impl RtileCfg {
    pub fn new(mut core: CoreCfg, mode: Mode) -> RtileCfg {
        core.width = match mode {
            Mode::X8 => pcie4_axis::Width::W256,
            _ => pcie4_axis::Width::W512,
        };
        core.cq_align = pcie4_axis::Alignment::DwordAligned;
        core.rq_align = pcie4_axis::Alignment::DwordAligned;
        core.straddle = 0;
        core.client_tag = true;
        RtileCfg { core, mode, tx_stall: (0, 0), check: false, infer_warn: false, tx_backlog: 48, trace: false, dsn: 0 }
    }
}

/// What the shell samples at one edge.
#[derive(Clone, Debug)]
pub struct RtileIn {
    pub sys_reset_n: bool,
    pub rx_ready: bool,
    pub tx: Cycle,
    pub rx_init: [bool; 6],
    pub rx_update: [bool; 6],
    pub rx_cnt: [u32; 6],
    pub tx_ack: [bool; 6],
    pub app_int: u8,
    pub flr_completed_pf: u8,
    pub rc_read: bool,
    pub rc_addr: u32,
    pub x_tx_ctl: bool,
}

impl RtileIn {
    pub fn idle(mode: Mode) -> RtileIn {
        RtileIn {
            sys_reset_n: true,
            rx_ready: true,
            tx: Cycle::idle(mode),
            rx_init: [false; 6],
            rx_update: [false; 6],
            rx_cnt: [0; 6],
            tx_ack: [false; 6],
            app_int: 0,
            flr_completed_pf: 0,
            rc_read: false,
            rc_addr: 0,
            x_tx_ctl: false,
        }
    }
}

/// The outputs for the next cycle.
#[derive(Clone, Debug)]
pub struct RtileOut {
    pub rx: Cycle,
    pub tx_ready: bool,
    pub rx_ack: [bool; 6],
    pub tx_init: [bool; 6],
    pub tx_update: [bool; 6],
    pub tx_cnt: [u32; 6],
    pub link_up: bool,
    pub dl_up: bool,
    pub ltssm: u8,
    pub reset_status_n: bool,
    pub app_int_ready: u8,
    pub rc_wait: bool,
    pub rc_valid: bool,
    pub rc_data: u8,
    pub flr_rcvd_pf: u8,
    pub log: Vec<String>,
    pub done: Option<bool>,
    pub fatal: Option<String>,
}

impl RtileOut {
    pub fn idle(mode: Mode) -> RtileOut {
        RtileOut {
            rx: Cycle::idle(mode),
            tx_ready: false,
            rx_ack: [false; 6],
            tx_init: [false; 6],
            tx_update: [false; 6],
            tx_cnt: [0; 6],
            link_up: false,
            dl_up: false,
            ltssm: 0,
            reset_status_n: false,
            app_int_ready: 0xff,
            rc_wait: false,
            rc_valid: false,
            rc_data: 0,
            flr_rcvd_pf: 0,
            log: Vec::new(),
            done: None,
            fatal: None,
        }
    }
}

pub struct RtileCore {
    pub cfg: RtileCfg,
    br: Bridge,
    check: Option<Checker>,
    tx_unpack: Unpacker,
    packer: RxPacker,
    grant: RxGrant,
    txgen: TxGen,
    last: RtileOut,
    release: Option<u64>,
    cyc: u64,
    // reconfiguration
    rc_state: Option<(u32, u8)>,
    rc_wait_left: u32,
    // legacy interrupt
    int_prev: u8,
    int_busy: u32,
    // FLR pulse
    flr_prev: bool,
    flr_pulse: u64,
    flr_pending: bool,
    pub violations: usize,
    pub tx_tlps: u64,
    pub rx_tlps: u64,
    finished: bool,
}

impl RtileCore {
    pub fn new(cfg: RtileCfg, core: Core) -> Result<RtileCore, String> {
        let c = &cfg.core;
        let mut ck = CheckCfg::new(cfg.mode);
        ck.funcs = 1;
        ck.credit_slack = [0, 0];
        let br = Bridge::new(c, core)?;
        let mut p = RtileCore {
            br,
            check: cfg.check.then(|| Checker::new(ck)),
            tx_unpack: Unpacker::tx(),
            packer: RxPacker::new(cfg.mode),
            grant: RxGrant::default(),
            txgen: TxGen::default(),
            last: RtileOut::idle(cfg.mode),
            release: None,
            cyc: 0,
            rc_state: None,
            rc_wait_left: 0,
            int_prev: 0,
            int_busy: 0,
            flr_prev: false,
            flr_pulse: 0,
            flr_pending: false,
            violations: 0,
            tx_tlps: 0,
            rx_tlps: 0,
            finished: false,
            cfg,
        };
        p.br.trace = p.cfg.trace;
        p.br.dsn = p.cfg.dsn;
        p.br.tag = "RTILE-TRACE";
        Ok(p)
    }

    pub fn core(&self) -> &Core {
        self.br.core()
    }

    /// The configuration the checker holds the application to, from the endpoint's configuration space.
    fn cfg_snap(&self) -> CfgSnap {
        let w = |b: u32| self.br.core().cfg_word(b);
        let msi = w(0x48);
        let lo = u64::from(w(0x4c));
        let hi = u64::from(w(0x50));
        let ctl = msi >> 16;
        let dc = w(0x68);
        CfgSnap {
            msi_en: ctl & 1 != 0,
            mme: (ctl >> 4 & 7) as u8,
            msi_addr: hi << 32 | lo,
            msi_data: w(0x54) as u16,
            mps: 128usize << (dc >> 5 & 7).min(5),
            mrrs: 128usize << (dc >> 12 & 7).min(5),
            ten_bit_tag_en: w(0x60 + 0x28) >> 12 & 1 != 0,
        }
    }

    fn ltssm_map(o: &Outputs) -> u8 {
        if o.lnk_up {
            return 0x11; // S_L0
        }
        match o.phy_link_status {
            0 => 0x00,
            1 => 0x01,
            _ => 0x04,
        }
    }

    fn violation(&mut self, v: &rtile_axis::check::Violation, log: &mut Vec<String>) -> Option<String> {
        self.violations += 1;
        log.push(format!("RTILE-CHK: {v}"));
        (!(v.inferred && self.cfg.infer_warn)).then(|| format!("RTILE-CHK {}", v.rule))
    }

    /// One byte of the configuration space for a `hip_reconfig` address (PF 0 only).
    fn cfg_byte(&self, addr: u32) -> u8 {
        let pf_vf = (addr >> 17 & 7) != 0 || addr >> 16 & 1 != 0 || addr >> 21 != 0;
        if pf_vf {
            return 0;
        }
        let off = addr & 0xffff;
        (self.br.core().cfg_word(off & !3) >> (8 * (off & 3))) as u8
    }

    /// One `coreclkout_hip` edge.
    pub fn tick(&mut self, i: &RtileIn) -> RtileOut {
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
                x_tx_ctl: i.x_tx_ctl && l.link_up,
                rx_init: i.rx_init,
                rx_update: i.rx_update,
                rx_cnt: i.rx_cnt,
                rx_ack: l.rx_ack,
                tx_init: l.tx_init,
                tx_update: l.tx_update,
                tx_cnt: l.tx_cnt,
                tx_ack: i.tx_ack,
                link_up: l.link_up,
                reset_n: l.reset_status_n,
                app_int: i.app_int,
                app_int_ready: l.app_int_ready,
                rc_read: i.rc_read,
                rc_wait: l.rc_wait,
                rc_valid: l.rc_valid,
                flr_rcvd: l.flr_rcvd_pf,
                flr_completed: i.flr_completed_pf,
                cfg: self.cfg_snap(),
            };
            let ck = self.check.as_mut().expect("checker");
            ck.edge(&s);
            for v in ck.take() {
                if let Some(f) = self.violation(&v, &mut log) {
                    fatal.get_or_insert(f);
                }
            }
        }
        // ---- TLPs the application completed this edge
        let sent: Vec<Tlp> = match self.check.as_ref() {
            Some(ck) => ck.tx_done.clone(),
            None => self.tx_unpack.push(&i.tx),
        };
        for t in sent {
            self.tx_tlps += 1;
            if self.cfg.trace {
                log.push(trace_line("RTILE-TRACE", self.br.cyc, "TX app", &t, &[]));
            }
            if let Err(e) = self.br.queue_tx(&t, &mut log) {
                fatal.get_or_insert(format!("rtile: cannot send TLP {:08x?}: {e}", t.hdr));
            }
        }
        // ---- legacy interrupt: app_int_i[0] -> the inner core's INTx logic; app_int_ready_o drops for a while after a change
        if i.app_int != self.int_prev {
            self.int_busy = INT_BUSY;
        }
        self.int_prev = i.app_int;
        let app_int_ready = if self.int_busy > 0 { 0 } else { 0xff };
        self.int_busy = self.int_busy.saturating_sub(1);
        // ---- the inner core: handshakes, FLR, one edge
        let st = self.br.step(i.sys_reset_n, i.app_int & 1 != 0, i.flr_completed_pf & 1 != 0, self.packer.queued() * 4, &mut log, &mut fatal);
        let o = st.out;
        for t in st.rx {
            self.rx_tlps += 1;
            self.packer.push(t);
        }
        // ---- RX credits (the application is the sink) and the RX interface
        let rx_ack = self.grant.step(i.rx_init, i.rx_update, i.rx_cnt);
        let rx = if o.lnk_up {
            let grant = &mut self.grant;
            self.packer.pop(&mut |t: &Tlp| grant.take(t.hdr[0], t.data.len()))
        } else {
            Cycle::idle(mode)
        };
        // ---- TX ready and credits (the IP is the sink)
        let (period, low) = self.cfg.tx_stall;
        let stalled = period != 0 && (self.cyc % u64::from(period)) < u64::from(low);
        let tx_ready = o.lnk_up && st.backlog < self.cfg.tx_backlog && !stalled;
        let fc = self.br.core().tx_fc();
        let limits = [fc[0][0], fc[1][0], fc[2][0], fc[0][2], fc[1][2], fc[2][2]];
        let t = self.txgen.step(o.lnk_up, limits, i.tx_ack);
        // ---- Hard IP reconfiguration: Avalon-MM read, not pipelined
        let mut rc_valid = false;
        let mut rc_data = 0u8;
        if let Some((left, byte)) = self.rc_state {
            if left <= 1 {
                rc_valid = true;
                rc_data = byte;
                self.rc_state = None;
            } else {
                self.rc_state = Some((left - 1, byte));
            }
        }
        let accepted = i.rc_read && !self.last.rc_wait;
        let mut rc_wait = self.rc_wait_left > 0;
        self.rc_wait_left = self.rc_wait_left.saturating_sub(1);
        if accepted {
            if self.rc_state.is_none() && !rc_valid {
                self.rc_state = Some((RC_LATENCY, self.cfg_byte(i.rc_addr)));
            }
            self.rc_wait_left = RC_WAIT;
            rc_wait = true;
        }
        // ---- FLR: flr_rcvd_pf_o is a pulse at the start of the FLR
        // (the host may reset the function before the application has seen link-up: the pulse waits until it can be seen)
        if st.flr_rcvd && !self.flr_prev {
            self.flr_pending = true;
        }
        self.flr_prev = st.flr_rcvd;
        if self.flr_pending && o.lnk_up {
            self.flr_pending = false;
            self.flr_pulse = FLR_PULSE;
        }
        let flr_rcvd = u8::from(self.flr_pulse > 0);
        self.flr_pulse = self.flr_pulse.saturating_sub(1);
        if self.cfg.trace {
            if flr_rcvd != self.last.flr_rcvd_pf {
                log.push(format!("RTILE-TRACE: cyc {} flr_rcvd_pf_o -> {flr_rcvd}", self.cyc));
            }
            if i.flr_completed_pf != 0 {
                log.push(format!("RTILE-TRACE: cyc {} flr_completed_pf_i = {:#x}", self.cyc, i.flr_completed_pf));
            }
        }
        // ---- status
        if i.sys_reset_n {
            self.release.get_or_insert(self.cyc);
        } else {
            self.release = None;
        }
        let reset_status_n = self.release.is_some_and(|r| self.cyc - r >= 8);
        let mut res = RtileOut {
            rx,
            tx_ready,
            rx_ack,
            tx_init: t.init,
            tx_update: t.update,
            tx_cnt: t.cnt,
            link_up: o.lnk_up,
            dl_up: o.lnk_up,
            ltssm: Self::ltssm_map(&o),
            reset_status_n,
            app_int_ready,
            rc_wait,
            rc_valid,
            rc_data,
            flr_rcvd_pf: flr_rcvd,
            log,
            done: o.done,
            fatal,
        };
        // ---- end of run: the checker's final pass and the summary line
        if res.done.is_some() && !self.finished {
            self.finished = true;
            if self.br.wide_tags + self.br.prefixes != 0 {
                res.log.push(format!(
                    "RTILE: bridge: {} request(s) with 10-bit tags (T9/T8 stripped and restored on the completions), {} TLP(s) with a prefix (prefix dropped)",
                    self.br.wide_tags, self.br.prefixes
                ));
            }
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
                    "RTILE-CHK: {} ({} cycles, {} rules, {} violation(s), {} TLPs from the application, {} to it)",
                    if n == 0 { "PASS" } else { "FAIL" },
                    self.cyc,
                    rtile_axis::check::RULES.len(),
                    n,
                    self.tx_tlps,
                    self.rx_tlps
                ));
                if n != 0 {
                    res.fatal.get_or_insert("RTILE-CHK: violations".to_string());
                }
            }
        }
        self.last = res.clone();
        res
    }
}
