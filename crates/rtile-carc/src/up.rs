// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The R-tile shell in TL BYPASS UPSTREAM mode (guide 683501 3.3, Tbl 42 "UP"): the user's logic is the Transaction Layer of an upstream port (a Function or a Switch
//! upstream port); the model is the link partner above it, a root complex. "When the TL Bypass feature is enabled, the R-Tile Avalon-ST IP does not process received TLPs
//! internally but outputs them to the user application (this includes the processing of Configuration TLPs, which are forwarded to the application logic)" (3.3.1) and "All
//! TLPs transmitted by the application through the TX streaming interface are sent out as-is, without any tracking for completion" (3.3.4.2): the TLPs of the two sides go
//! straight to each other here (there is no inner endpoint engine: the engine would answer the Configuration TLPs itself).
//!
//! * [`RcModel`] (`ptile_carc::bp`, shared with the P-tile) is the root complex: it enumerates the application with Type 0 Configuration TLPs (Vendor / Device ID, class code, BAR0 sizing and assignment, Command),
//!   writes and reads the application's BAR0 (PIO), serves its DMA reads from a host memory of 64 KiB, takes its DMA writes and its message-signalled interrupt (a memory
//!   write), and gives the verdict;
//! * the interfaces around it are those of every R-tile shell: segments, the RX / TX credit handshakes, `hip_reconfig` (here the Lite PCIe Configuration Space,
//!   [`crate::lite`]);
//! * the Avalon-ST checker runs with `bp` (no TLP semantics: the IP checks none; the credit and framing rules and RT-BP-01 apply).

use crate::core::{RtileCfg, RtileIn, RtileOut, PAR_STATUS_ADDR, RC_LATENCY, RC_WAIT};
use crate::rp::{partner_credits, CREDIT_RTT};
use rtile_axis::check::{CfgSnap, CheckCfg, Checker, Sample};
use rtile_axis::credit::{cost, RxGrant, TxGen};
use pcie4_axis::bypass::{Corr, Role};
use ptile_carc::bp::{LiteCfg, RcModel};
use ptile_carc::bpf::{BpCfg, BpRx, Probes};
use rtile_axis::{Cycle, RxPacker, Tlp, Unpacker};
use std::collections::VecDeque;

/// `coreclkout_hip` cycles from the release of PERST# to the link being up `[I]` (training is not modelled).
const LINK_UP_CYCLES: u64 = 200;

pub struct RtileUpCore {
    pub cfg: RtileCfg,
    check: Option<Checker>,
    tx_unpack: Unpacker,
    packer: RxPacker,
    grant: RxGrant,
    txgen: TxGen,
    tx_lim: [u32; 6],
    tx_back: VecDeque<(u64, usize, u32, u32)>,
    rc: RcModel,
    lite: LiteCfg,
    /// The receive filter of Appendix D (the link partner's TLPs go through it) and the link partner's probes of it.
    bpx: BpRx,
    probes: Probes,
    last: RtileOut,
    release: Option<u64>,
    cyc: u64,
    rc_state: Option<(u32, u8)>,
    rc_wait_left: u32,
    pub violations: usize,
    pub tx_tlps: u64,
    pub rx_tlps: u64,
    cfg_forwarded: u64,
    finished: bool,
}

impl RtileUpCore {
    pub fn new(cfg: RtileCfg) -> RtileUpCore {
        let mut ck = CheckCfg::new(cfg.mode);
        ck.funcs = 1;
        ck.credit_slack = [0, 0];
        ck.lanes = cfg.core.link_width as u8;
        ck.rp = true;
        ck.bp = true;
        ck.bp_role = Some(Role::Up);
        ck.bp_strip = cfg.strip_ecrc;
        if let Some(l) = cfg.wb_limit {
            ck.wb_limit = l;
        }
        let tx_lim = partner_credits(cfg.port, cfg.small_credits);
        RtileUpCore {
            check: cfg.check.then(|| Checker::new(ck)),
            tx_unpack: Unpacker::for_mode(cfg.mode, true),
            packer: RxPacker::new(cfg.mode),
            grant: RxGrant::default(),
            txgen: TxGen::default(),
            tx_lim,
            tx_back: VecDeque::new(),
            rc: RcModel::new_cfg(cfg.port, cfg.strip_ecrc),
            lite: LiteCfg::new(crate::lite::ERR_STATUS, crate::lite::ERR_EN),
            bpx: BpRx::new(BpCfg { role: Role::Up, strip: cfg.strip_ecrc, fault: cfg.bp_fault, serr_cycles: 2 }),
            probes: Probes::new(Role::Up, cfg.strip_ecrc),
            last: RtileOut::idle(cfg.mode),
            release: None,
            cyc: 0,
            rc_state: None,
            rc_wait_left: 0,
            violations: 0,
            tx_tlps: 0,
            rx_tlps: 0,
            cfg_forwarded: 0,
            finished: false,
            cfg,
        }
    }

    fn violation(&mut self, v: &rtile_axis::check::Violation, log: &mut Vec<String>) -> Option<String> {
        self.violations += 1;
        log.push(format!("RTILE-CHK: {v}"));
        (!(v.inferred && self.cfg.infer_warn)).then(|| format!("RTILE-CHK {}", v.rule))
    }

    pub fn tick(&mut self, i: &RtileIn) -> RtileOut {
        self.cyc += 1;
        let mut log: Vec<String> = Vec::new();
        let mut fatal: Option<String> = None;
        let mode = self.cfg.mode;
        let lanes = self.cfg.core.link_width as u8;
        if let Some(ck) = self.check.as_mut() {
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
                rc_read: i.rc_read,
                rc_write: i.rc_write,
                rc_wait: l.rc_wait,
                rc_valid: l.rc_valid,
                tx_par_bad: i.tx_par_bad && l.link_up,
                par_st: i.par_status,
                bp_arrivals: self.bpx.take_arrivals(),
                serr: l.serr,
                bp_status: l.bp_status,
                rc_wr: (i.rc_write && !l.rc_wait).then_some((i.rc_addr, i.rc_wdata)),
                cfg: CfgSnap { mps: 256, mrrs: 512, neg_width: lanes, ..Default::default() },
                ..Sample::idle(mode)
            };
            ck.edge(&s);
            for v in ck.take() {
                if let Some(f) = self.violation(&v, &mut log) {
                    fatal.get_or_insert(f);
                }
            }
        }
        // ---- TLPs the application completed this edge go as they are to the root complex
        let sent: Vec<Tlp> = match self.check.as_ref() {
            Some(ck) => ck.tx_done.clone(),
            None => self.tx_unpack.push(&i.tx),
        };
        for tl in sent {
            self.tx_tlps += 1;
            if let Some((c, h, d)) = cost(tl.hdr[0], tl.data.len()) {
                self.tx_back.push_back((self.cyc + CREDIT_RTT, c, h, d));
            }
            self.rc.on_tlp(&tl);
        }
        // ---- link
        if i.sys_reset_n {
            self.release.get_or_insert(self.cyc);
        } else {
            self.release = None;
        }
        let reset_status_n = self.release.is_some_and(|r| self.cyc - r >= 8);
        let lnk_up = self.release.is_some_and(|r| self.cyc - r >= LINK_UP_CYCLES);
        // ---- the root complex
        // the probes of the receive filter run first (the application's configuration space is enumerated behind them), every TLP goes through the filter of Appendix D
        let probing = self.cfg.bp_probes && !self.probes.done();
        if let Some(p) = if self.cfg.bp_probes { self.probes.step(self.cyc, lnk_up, self.lite.err_en()) } else { None } {
            if let Some(t) = self.bpx.accept(&mut self.lite, p.hdr, p.body, p.mism) {
                self.rx_tlps += 1;
                self.packer.push(t);
            }
        }
        self.rc.step(self.cyc, lnk_up && !probing);
        if let Some(t) = self.rc.out.pop_front() {
            if matches!(t.hdr[0] >> 24 & 0x1f, 0b00100 | 0b00101) {
                self.cfg_forwarded += 1;
            }
            if let Some(t) = self.bpx.accept(&mut self.lite, t.hdr, t.data, Corr::None) {
                self.rx_tlps += 1;
                self.packer.push(t);
            }
        }
        self.lite.set_link(4, self.cfg.core.link_width as u8, lnk_up);
        log.append(&mut self.rc.log);
        while self.tx_back.front().is_some_and(|b| b.0 <= self.cyc) {
            let (_, c, h, d) = self.tx_back.pop_front().expect("front");
            if self.tx_lim[c] != 0 {
                self.tx_lim[c] = self.tx_lim[c].wrapping_add(h);
            }
            if self.tx_lim[3 + c] != 0 {
                self.tx_lim[3 + c] = self.tx_lim[3 + c].wrapping_add(d);
            }
        }
        // ---- RX credits (the application is the sink) and the RX interface
        let rx_ack = self.grant.step(i.rx_init, i.rx_update, i.rx_cnt);
        let rx = if lnk_up {
            let grant = &mut self.grant;
            // the credits of a TLP: header and payload (a digest the IP leaves in the payload is covered by the header credit: "One header credit includes the TLP Header, 1DW prefix (if present) and the digest")
            self.packer.pop(&mut |t: &Tlp| grant.take(t.hdr[0], if rtile_axis::has_data(t.hdr[0]) { t.data.len().min(usize::from(rtile_axis::tlp::length_dw(t.hdr[0]))) } else { 0 }))
        } else {
            Cycle::idle(mode)
        };
        // ---- TX ready and credits
        let (period, low) = self.cfg.tx_stall;
        let stalled = period != 0 && (self.cyc % u64::from(period)) < u64::from(low);
        let tx_ready = lnk_up && !stalled;
        let t = self.txgen.step(lnk_up, self.tx_lim, i.tx_ack);
        // ---- Hard IP reconfiguration: the Lite PCIe configuration space, one byte per access, not pipelined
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
        let accepted = (i.rc_read || i.rc_write) && !self.last.rc_wait;
        let mut rc_wait = self.rc_wait_left > 0;
        self.rc_wait_left = self.rc_wait_left.saturating_sub(1);
        if accepted {
            if i.rc_write {
                self.lite.write(i.rc_addr, i.rc_wdata);
            } else if self.rc_state.is_none() && !rc_valid {
                let b = if i.rc_addr == PAR_STATUS_ADDR { i.par_status } else { self.lite.read(i.rc_addr) };
                self.rc_state = Some((RC_LATENCY, b));
            }
            self.rc_wait_left = RC_WAIT;
            rc_wait = true;
        }
        let done = self.rc.done;
        let mut res = RtileOut {
            rx,
            tx_ready,
            rx_ack,
            tx_init: t.init,
            tx_update: t.update,
            tx_cnt: t.cnt,
            link_up: lnk_up,
            dl_up: lnk_up,
            ltssm: if lnk_up { 0x11 } else if self.release.is_some() { 1 } else { 0 },
            reset_status_n,
            rc_wait,
            rc_valid,
            rc_data,
            serr: self.bpx.serr_level(),
            bp_status: self.lite.status(),
            log,
            done,
            fatal,
            ..RtileOut::idle(mode)
        };
        if let Some(d) = done {
            if !self.finished {
                self.finished = true;
                let r = &self.rc;
                res.log.push(format!(
                    "PCIE4: {} (bp_up: {} checks, {} error(s); host: {} configuration reads, {} configuration writes, {} PIO reads, {} PIO writes, {} DMA read DWs served, {} DMA write DWs, {} interrupt(s))",
                    if d { "PASS" } else { "FAIL" },
                    r.checks,
                    r.errors,
                    r.cfg_rd,
                    r.cfg_wr,
                    r.pio_rd,
                    r.pio_wr,
                    r.dma_rd_dw,
                    r.dma_wr_dw,
                    r.msi
                ));
                res.log.push(format!("RTILE: TL Bypass Upstream: {} Configuration request(s) forwarded to the application, {} TLP(s) from it, {} to it", self.cfg_forwarded, self.tx_tlps, self.rx_tlps));
                res.log.push(self.bpx.summary("RTILE"));
                res.log.push(format!(
                    "RTILE: TL Bypass probes (Up port): {} of {} sent, {} completion(s) of the application, TLPBYPASS_ERR_EN windows: malformed {} ECRC {}, hip_reconfig writes {}",
                    self.probes.sent, self.probes.total, r.probe_cpl, self.probes.windows[0], self.probes.windows[1], self.lite.writes
                ));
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
            } else {
                res.done = None;
            }
        }
        self.last = res.clone();
        res
    }
}
