// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The P-tile shell in TLP BYPASS UPSTREAM mode (guide 683059 3.3, Tbl 41 "UP"): the user's logic is the Transaction Layer of an upstream port; the model is the root complex above
//! it ([`crate::bp::RcModel`], shared with the R-tile). "When the TLP Bypass feature is enabled, the P-Tile does not process received TLPs internally" (3.3.1): the Configuration TLPs
//! are forwarded to the application, which completes them; what it sends goes as it is. There is no inner endpoint engine (it would answer the Configuration TLPs itself): the TLPs of
//! the two sides go straight to each other. The interfaces around the model are the P-tile's: segments with one valid, the TDM credit limits (`tx_cdts_limit_o`), the RX ready
//! with its latency, the Hard IP reconfiguration interface (the "User Avalon-MM interface" of 3.3.3: the Lite PCIe configuration space [`crate::bp::LiteCfg`]); the checker runs
//! with `bp` (PT-BP-01).

use crate::bp::{LiteCfg, RcModel, P_ERR_EN, P_ERR_STATUS};
use crate::bpf::{BpCfg, BpRx, Probes};
use pcie4_axis::bypass::{Corr, Role};
use crate::core::{PtileCfg, PtileIn, PtileOut};
use crate::rp::{partner_credits, CREDIT_RTT};
use ptile_axis::check::{CheckCfg, Checker, Sample};
use ptile_axis::credit::{cost, CdtsModel};
use ptile_axis::{Cycle, Packer, Tlp, Unpacker};
use std::collections::VecDeque;

/// `coreclkout_hip` cycles from the release of PERST# to the link being up `[I]` (training is not modelled).
const LINK_UP_CYCLES: u64 = 200;
/// `coreclkout_hip` cycles from an accepted `hip_reconfig` access to its data / the end of waitrequest `[I]` (as the Root Port's).
const RC_LATENCY: u32 = 4;
const RC_WAIT: u32 = 2;

pub struct PtileUpCore {
    pub cfg: PtileCfg,
    check: Option<Checker>,
    tx_unpack: Unpacker,
    packer: Packer,
    cdts: CdtsModel,
    /// The limits the IP reports (the root complex's receive buffer, [`partner_credits`]), what the application consumed and the credits on their way back.
    tx_lim: [u32; 6],
    cons: [[u32; 4]; 3],
    tx_back: VecDeque<(u64, usize, u32, u32)>,
    rx_hist: VecDeque<bool>,
    rc: RcModel,
    lite: LiteCfg,
    /// The receive filter of Appendix D (the link partner's TLPs go through it) and the link partner's probes of it.
    bpx: BpRx,
    probes: Probes,
    last: PtileOut,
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

impl PtileUpCore {
    pub fn new(cfg: PtileCfg) -> PtileUpCore {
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
        ck.port = cfg.port;
        PtileUpCore {
            check: cfg.check.then(|| Checker::new(ck)),
            tx_unpack: Unpacker::for_mode(cfg.mode, true),
            packer: Packer::new(cfg.mode),
            cdts: CdtsModel::default(),
            tx_lim: partner_credits(cfg.port, cfg.small_credits),
            cons: [[0; 4]; 3],
            tx_back: VecDeque::new(),
            rx_hist: VecDeque::new(),
            rc: RcModel::new_cfg(cfg.port, cfg.strip_ecrc),
            lite: LiteCfg::new(P_ERR_STATUS, P_ERR_EN),
            bpx: BpRx::new(BpCfg { role: Role::Up, strip: cfg.strip_ecrc, fault: cfg.bp_fault, serr_cycles: 1 }),
            probes: Probes::new(Role::Up, cfg.strip_ecrc),
            last: PtileOut::idle(cfg.mode),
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

    fn violation(&mut self, v: &ptile_axis::check::Violation, log: &mut Vec<String>) -> Option<String> {
        self.violations += 1;
        log.push(format!("PTILE-CHK: {v}"));
        (!(v.inferred && self.cfg.infer_warn)).then(|| format!("PTILE-CHK {}", v.rule))
    }

    pub fn tick(&mut self, i: &PtileIn) -> PtileOut {
        self.cyc += 1;
        let mut log: Vec<String> = Vec::new();
        let mut fatal: Option<String> = None;
        let mode = self.cfg.mode;
        if self.check.is_some() {
            let l = &self.last;
            let mut s = Sample::idle(mode);
            s.rx = l.rx.clone();
            s.rx_ready = i.rx_ready;
            s.tx = i.tx.clone();
            s.tx_ready = l.tx_ready;
            s.x_tx_ctl = i.x_tx_ctl && l.link_up;
            s.x_rx_ctl = i.x_rx_ctl && l.link_up;
            s.cdts_limit = l.cdts_limit;
            s.cdts_idx = l.cdts_idx;
            s.link_up = l.link_up;
            s.dl_up = l.dl_up;
            s.reset_n = l.reset_status_n;
            s.perst_n = i.sys_reset_n;
            s.ltssm = l.ltssm;
            s.rc_write = i.rc_write;
            s.rc_wait = l.rc_wait;
            s.tx_par_bad = i.tx_par_bad && l.link_up;
            s.rx_par_err = i.rx_par_err;
            s.bp_arrivals = self.bpx.take_arrivals();
            s.serr = l.serr;
            s.bp_status = l.bp_status;
            s.rc_wr = (i.rc_write && !l.rc_wait).then_some((i.rc_addr, i.rc_wdata));
            let ck = self.check.as_mut().expect("checker");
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
            None => {
                let mut u = std::mem::take(&mut self.tx_unpack);
                let v = u.push(&i.tx);
                self.tx_unpack = u;
                v
            }
        };
        for tl in sent {
            self.tx_tlps += 1;
            if tl.err {
                continue;
            }
            if let Some((c, h, d)) = cost(tl.hdr[0], tl.data.len()) {
                self.cons[c][1] = self.cons[c][1].wrapping_add(h);
                self.cons[c][3] = self.cons[c][3].wrapping_add(d);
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
                self.packer.push(&t);
            }
        }
        self.rc.step(self.cyc, lnk_up && !probing);
        if let Some(t) = self.rc.out.pop_front() {
            if matches!(t.hdr[0] >> 24 & 0x1f, 0b00100 | 0b00101) {
                self.cfg_forwarded += 1;
            }
            if let Some(t) = self.bpx.accept(&mut self.lite, t.hdr, t.data, Corr::None) {
                self.rx_tlps += 1;
                self.packer.push(&t);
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
        // ---- RX: segments, throttled by the application's ready
        self.rx_hist.push_front(i.rx_ready);
        self.rx_hist.truncate(32);
        let lat = self.cfg.rx_lat.min(27) as usize;
        let allowed = self.rx_hist.get(lat.saturating_sub(1)).copied().unwrap_or(false) && lnk_up;
        let rx = self.packer.pop(if allowed { mode.segs() } else { 0 });
        // ---- TX ready, the credit limits
        let (period, low) = self.cfg.tx_stall;
        let stalled = period != 0 && (self.cyc % u64::from(period)) < u64::from(low);
        let tx_ready = lnk_up && !stalled;
        let l = self.tx_lim;
        self.cdts.set_engine([[l[0], self.cons[0][1], l[3], self.cons[0][3]], [l[1], self.cons[1][1], l[4], self.cons[1][3]], [l[2], self.cons[2][1], l[5], self.cons[2][3]]]);
        let (cdts_limit, cdts_idx) = self.cdts.step();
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
                self.rc_state = Some((RC_LATENCY, self.lite.read(i.rc_addr)));
            }
            self.rc_wait_left = RC_WAIT;
            rc_wait = true;
        }
        let done = self.rc.done;
        let mut res = PtileOut {
            rx,
            tx_ready,
            cdts_limit,
            cdts_idx,
            link_up: lnk_up,
            dl_up: lnk_up,
            ltssm: if lnk_up { 0x11 } else if self.release.is_some() { 1 } else { 0 },
            reset_status_n,
            pm_state: 0,
            pm_dstate: 1,
            rc_data,
            rc_valid,
            rc_wait,
            serr: self.bpx.serr_level(),
            bp_status: self.lite.status(),
            log,
            done,
            fatal,
            ..PtileOut::idle(mode)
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
                res.log.push(format!("PTILE: TLP Bypass Upstream: {} Configuration request(s) forwarded to the application, {} TLP(s) from it, {} to it", self.cfg_forwarded, self.tx_tlps, self.rx_tlps));
                res.log.push(self.bpx.summary("PTILE"));
                res.log.push(format!(
                    "PTILE: TLP Bypass probes (Up port): {} of {} sent, {} completion(s) of the application, TLPBYPASS_ERR_EN windows: malformed {} ECRC {}, hip_reconfig writes {}",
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
            } else {
                res.done = None;
            }
        }
        self.last = res.clone();
        res
    }
}

#[allow(dead_code)]
fn _cycle_is_used(_: &Cycle) {}
