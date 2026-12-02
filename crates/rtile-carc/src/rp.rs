// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The R-tile shell in ROOT PORT mode (guide 683501 Tbl 2: every R-tile topology is EP / RP / BP, the Port Mode parameter selects it): the user's logic is the
//! root port, this model is the device behind it. The device, the Root Port's own configuration space and the tunnel that carries the application's TLPs to the
//! device are the P-tile's (`ptile_carc::rp`, PS10); this layer is the R-tile's interface around them: segments with separate header / data / prefix valids,
//! the credit handshakes of both directions, and the Hard IP reconfiguration interface (read AND write: "In Root Port mode, the application logic uses this
//! interface to access its PCIe configuration space", guide 4.3.5).
//!
//! * the application's TX TLPs go onto the link through the root-complex engine of the inner core (host program `rp_tunnel`); the requester / completer ID
//!   field the application sends is 0 and the IP translates it to the port's fixed B:D.F (00:00.0, 00:01.0, 00:02.0, 00:03.0: guide 4.3.1.4), so a
//!   bifurcated IP's device sees a different requester per port;
//! * RX: the application is the sink, the IP delivers a TLP only when its credits were granted (`RxGrant`), `rx_st_ready_i` is tied high;
//! * TX: the IP is the sink; the credits it reports are infinite (one `update` with count 0 per counter during initialisation, Tbl 2: completion credits are
//!   infinite in RP mode; the model does not track the device's receive credits `[I]`: the engines flow-control the link);
//! * the verdict comes from the device: the application ends the test by writing the TEST_DONE register.

use crate::core::{RtileCfg, RtileIn, RtileOut, RC_LATENCY, RC_WAIT};
use crate::lite::LiteCfg;
use pcie4_carc::core::Core;
use pcie4_carc::host::HostMail;
use pcie4_axis::bypass::{Corr, Role};
use ptile_carc::bpf::{BpCfg, BpRx, Probes};
use ptile_carc::bridge::{trace_line, Bridge, FlrIn};
use ptile_carc::rp::{RpCfg, RpDevice};
use rtile_axis::check::{CfgSnap, CheckCfg, Checker, Sample};
use rtile_axis::credit::{cost, RxGrant, TxGen};
use std::collections::VecDeque;
use rtile_axis::{Cycle, RxPacker, Tlp, Unpacker};
use std::cell::RefCell;
use std::rc::Rc;

/// Wire-order payload DWs (byte 0 in bits 31:24) <-> the interface's (byte 0 in bits 7:0).
fn swap(v: &[u32]) -> Vec<u32> {
    v.iter().map(|d| d.swap_bytes()).collect()
}

/// The link-side requester / completer ID of port `p` (guide 4.3.1.4: B:D.F 00:0<p>.0).
pub fn link_id(port: u8) -> u32 {
    u32::from(port) << 3
}

/// The TX credits the IP gets from the link partner in Root Port mode: header P / NP / Cpl, data P / NP / Cpl (16-byte units), 0 = infinite. The guide gives no number for the
/// partner's receive buffer (it depends on the partner); the model's device is read as an R-Tile Endpoint of the same port, whose advertised credits are the guide's Table 52
/// ("Credits Advertised by the R-Tile Avalon-ST IP for PCIe to the Link Partner", Endpoint rows: Port 0 PH 784 PD 1456 NPH 784 NPD 392, Port 1 392 / 760 / 392 / 196,
/// Ports 2 and 3 224 / 444 / 224 / 112, completion credits "0 (infinite)"). `small`: a link partner with a tiny receive buffer ([`SMALL_PARTNER_CREDITS`], `+RTILE_PARTNER_CREDITS=small`),
/// which makes the credit limit reachable in a run (RT-CR-10 fault run, the credit gating of the application).
pub fn partner_credits(port: u8, small: bool) -> [u32; 6] {
    if small {
        return SMALL_PARTNER_CREDITS;
    }
    match port {
        0 => [784, 784, 0, 1456, 392, 0],
        1 => [392, 392, 0, 760, 196, 0],
        _ => [224, 224, 0, 444, 112, 0],
    }
}
/// A link partner with a tiny receive buffer `[I]` (defined here, not from the guide): header P / NP 4, data P 32 (512 B) / NP 4.
pub const SMALL_PARTNER_CREDITS: [u32; 6] = [4, 4, 0, 32, 4, 0];
/// `coreclkout_hip` cycles from the device taking a TLP to the credits coming back (UpdateFC round trip): defined here `[I]`. The guide and PCIe Base 6.0 bound it from above only:
/// "Update FCPs ... for each enabled type of non-infinite FC credit must be scheduled for transmission at least once every 30 us (-0%/+50%)" (Base 6.0 2.6.1), the guide's
/// flow control protocol error is "not receiv[ing] updated flow control credits with[in] the 200 us limit" (683501, Troubleshooting); 48 cycles is far below both.
pub const CREDIT_RTT: u64 = 48;
/// `coreclkout_hip` cycles the link is down after `app_init_rst_i` (the hot reset): defined here `[I]`. PCIe Base 6.0 4.2.7.11 gives only the Hot Reset state's 2 ms timeout when the
/// partner does not answer (it leaves for Detect as soon as two consecutive TS1 with the Hot Reset bit come back); neither guide gives a link-down time.
pub const HOT_RESET_CYCLES: u32 = 400;
/// `coreclkout_hip` cycles a PME_Turn_Off message takes from the pulse to being transmitted on the link: defined here `[I]` (the guide only says the application must not pulse again
/// "until the previous message has been transmitted"; neither guide nor Base 6.0 5.3.3.2.1 gives a transmit latency).
pub const PM_TX_CYCLES: u64 = 24;

pub struct RtileRpCore {
    pub cfg: RtileCfg,
    br: Bridge,
    mail: Rc<RefCell<HostMail>>,
    dev: RpDevice,
    rpcfg: RpCfg,
    /// TL Bypass Downstream (`cfg.bp == 2`): the Lite PCIe configuration space behind `hip_reconfig` instead of the Root Port's own configuration space.
    lite: LiteCfg,
    /// TL Bypass Downstream: the receive filter of Appendix D (the TLPs of the device and the probes go through it), Retrain Link / Link Disable of the Lite space act on the link.
    bpx: BpRx,
    probes: Probes,
    retrain_left: u32,
    link_resets: u64,
    /// The cycle the probes were all delivered (the run ends a few cycles later).
    probes_end: Option<u64>,
    check: Option<Checker>,
    tx_unpack: Unpacker,
    packer: RxPacker,
    grant: RxGrant,
    txgen: TxGen,
    /// The limits the IP reports (absolute) and the credits on their way back (due cycle, counter, header credits, data credits).
    tx_lim: [u32; 6],
    /// The limits at reset / hot reset (the link partner's receive buffer, [`partner_credits`]).
    credits0: [u32; 6],
    tx_back: VecDeque<(u64, usize, u32, u32)>,
    /// The costs of the TLPs queued for the link, in order (they leave the tunnel's queue when the link takes them).
    tx_pend: VecDeque<Option<(usize, u32, u32)>>,
    last: RtileOut,
    release: Option<u64>,
    cyc: u64,
    rc_state: Option<(u32, u8)>,
    rc_wait_left: u32,
    rc_writes: u64,
    /// PME_Turn_Off: the TLPs queued for the link / taken by it (counts), the message not yet taken (its position), messages sent, `apps_pm_xmt_turnoff_i` / `app_init_rst_i` of the last edge;
    /// hot reset: cycles left of the link being down, resets done.
    tx_pushed: u64,
    tx_taken: u64,
    pm_msg: Option<u64>,
    pm_due: u64,
    turnoffs: u64,
    pm_prev: bool,
    rst_prev: bool,
    hot_rst_left: u32,
    hot_resets: u64,
    neg_w: u8,
    pub violations: usize,
    pub tx_tlps: u64,
    pub rx_tlps: u64,
    finished: bool,
}

impl RtileRpCore {
    pub fn new(cfg: RtileCfg, core: Core) -> Result<RtileRpCore, String> {
        let c = &cfg.core;
        let mut ck = CheckCfg::new(cfg.mode);
        ck.funcs = 1;
        ck.credit_slack = [0, 0];
        ck.lanes = c.link_width as u8;
        ck.rp = true;
        ck.bp = cfg.bp == 2;
        if cfg.bp == 2 {
            ck.bp_role = Some(Role::Dn);
            ck.bp_strip = cfg.strip_ecrc;
        }
        let mail = core.host_mail().clone();
        let mut p = RtileRpCore {
            br: Bridge::new(c, core)?,
            mail,
            dev: RpDevice::new(cfg.port),
            rpcfg: {
                let mut c = RpCfg::new(cfg.port);
                if cfg.hot_plug {
                    c.enable_slot(cfg.port);
                }
                c
            },
            lite: LiteCfg::new(crate::lite::ERR_STATUS, crate::lite::ERR_EN).downstream(),
            bpx: BpRx::new(BpCfg { role: Role::Dn, strip: cfg.strip_ecrc, fault: cfg.bp_fault, serr_cycles: 2 }),
            probes: Probes::new(Role::Dn, cfg.strip_ecrc),
            retrain_left: 0,
            link_resets: 0,
            probes_end: None,
            check: cfg.check.then(|| Checker::new(ck)),
            tx_unpack: Unpacker::for_mode(cfg.mode, true),
            packer: RxPacker::new(cfg.mode),
            grant: RxGrant::default(),
            txgen: TxGen::default(),
            tx_lim: partner_credits(cfg.port, cfg.small_credits),
            credits0: partner_credits(cfg.port, cfg.small_credits),
            tx_back: VecDeque::new(),
            tx_pend: VecDeque::new(),
            last: RtileOut::idle(cfg.mode),
            release: None,
            cyc: 0,
            rc_state: None,
            rc_wait_left: 0,
            rc_writes: 0,
            tx_pushed: 0,
            tx_taken: 0,
            pm_msg: None,
            pm_due: 0,
            turnoffs: 0,
            pm_prev: false,
            rst_prev: false,
            hot_rst_left: 0,
            hot_resets: 0,
            neg_w: 0,
            violations: 0,
            tx_tlps: 0,
            rx_tlps: 0,
            finished: false,
            cfg,
        };
        p.br.trace = p.cfg.trace;
        p.br.tag = "RTILE-TRACE";
        Ok(p)
    }

    fn violation(&mut self, v: &rtile_axis::check::Violation, log: &mut Vec<String>) -> Option<String> {
        self.violations += 1;
        log.push(format!("RTILE-CHK: {v}"));
        (!(v.inferred && self.cfg.infer_warn)).then(|| format!("RTILE-CHK {}", v.rule))
    }

    fn mps_mrrs(&self) -> (u64, u64) {
        let dc = self.br.core().cfg_word(0x68);
        (128u64 << (dc >> 5 & 7).min(5), 128u64 << (dc >> 12 & 7).min(5))
    }

    /// What the checker holds the application to: the Root Port's own Device Control (MPS / MRRS) and the negotiated width.
    fn cfg_snap(&self) -> CfgSnap {
        let dc = self.rpcfg.word(0x68);
        CfgSnap { mps: 128usize << (dc >> 5 & 7).min(5), mrrs: 128usize << (dc >> 12 & 7).min(5), neg_width: self.neg_w, ..Default::default() }
    }

    pub fn tick(&mut self, i: &RtileIn) -> RtileOut {
        self.cyc += 1;
        let mut log: Vec<String> = Vec::new();
        let mut fatal: Option<String> = None;
        let mode = self.cfg.mode;
        let (sec, (mb, ml)) = (self.rpcfg.sec_bus(), self.rpcfg.mem_window());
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
                rc_read: i.rc_read,
                rc_write: i.rc_write,
                rc_wait: l.rc_wait,
                rc_valid: l.rc_valid,
                rp_sec_bus: sec,
                irq_src: l.irq_src,
                rp_mem_base: mb,
                rp_mem_limit: ml,
                cmd_pending: self.rpcfg.cmd_pending(),
                pm_turnoff: i.pm_turnoff,
                pm_pending: self.pm_msg.is_some(),
                init_rst: i.init_rst,
                hot_reset: self.hot_rst_left > 0,
                tx_par_bad: i.tx_par_bad && l.link_up,
                par_st: i.par_status,
                bp_arrivals: self.bpx.take_arrivals(),
                serr: l.serr,
                bp_status: l.bp_status,
                rc_wr: (i.rc_write && !l.rc_wait).then_some((i.rc_addr, i.rc_wdata)),
                cfg: self.cfg_snap(),
                ..Sample::idle(mode)
            };
            let ck = self.check.as_mut().expect("checker");
            ck.edge(&s);
            for v in ck.take() {
                if let Some(f) = self.violation(&v, &mut log) {
                    fatal.get_or_insert(f);
                }
            }
        }
        // ---- TLPs the application completed this edge go to the link through the tunnel, with the port's ID
        let sent: Vec<Tlp> = match self.check.as_ref() {
            Some(ck) => ck.tx_done.clone(),
            None => self.tx_unpack.push(&i.tx),
        };
        for mut tl in sent {
            self.tx_tlps += 1;
            if self.cfg.trace {
                log.push(trace_line("RTILE-TRACE", self.cyc, "TX app", &tl, &[]));
            }
            if tl.hdr.len() >= 2 && self.cfg.bp == 0 {
                tl.hdr[1] = tl.hdr[1] & 0xffff | link_id(self.cfg.port) << 16; // (TL Bypass: the application's own ID goes on the link as it is)
            }
            self.tx_pend.push_back(cost(tl.hdr[0], tl.data.len()));
            self.tx_pushed += 1;
            if self.cfg.bp == 0 {
                self.rpcfg.track_request(&tl.hdr);
            }
            self.mail.borrow_mut().rp.tx.push_back((tl.hdr.clone(), swap(&tl.data)));
        }
        // ---- what the link delivered to the root port goes to the application
        let arrived: Vec<(Vec<u32>, Vec<u32>)> = self.mail.borrow_mut().rp.rx.drain(..).collect();
        for (h, p) in arrived {
            if self.cfg.bp == 0 && !self.rpcfg.on_arrival(&h) {
                continue; // error messages, INTx, PME_TO_Ack and unexpected completions terminate in the Root Port (logged in its AER / interrupt registers)
            }
            if self.cfg.bp == 2 {
                // TL Bypass: every TLP of the link goes through the receive filter of Appendix D
                if let Some(t) = self.bpx.accept(&mut self.lite, h, swap(&p), Corr::None) {
                    self.rx_tlps += 1;
                    self.packer.push(t);
                }
                continue;
            }
            self.rx_tlps += 1;
            self.packer.push(Tlp { hdr: h, data: swap(&p), ..Default::default() });
        }
        if self.cfg.bp == 2 && self.cfg.bp_probes {
            if let Some(p) = self.probes.step(self.cyc, self.last.link_up, self.lite.err_en()) {
                if let Some(t) = self.bpx.accept(&mut self.lite, p.hdr, p.body, p.mism) {
                    self.rx_tlps += 1;
                    self.packer.push(t);
                }
            }
        }
        // ---- hot reset: `app_init_rst_i` (a pulse) takes the link down for `HOT_RESET_CYCLES`; the device is reset, what was queued is lost, the credits start over
        // TL Bypass Downstream: Retrain Link / Link Disable written back into the Link Control register of the Lite space take the link down too (Retrain Link: `RETRAIN_CYCLES`, Link Disable:
        // until it is cleared); the device keeps its state, what was queued is lost and the credit handshakes start again
        let (retrain, disabled) = if self.cfg.bp == 2 { (self.lite.take_retrain(), self.lite.link_disabled()) } else { (false, false) };
        if retrain {
            self.retrain_left = ptile_carc::lite::RETRAIN_CYCLES;
        }
        if (retrain || disabled) && self.hot_rst_left == 0 {
            self.hot_rst_left = if retrain { ptile_carc::lite::RETRAIN_CYCLES } else { 2 };
            self.link_resets += 1;
            self.tx_pend.clear();
            self.tx_back.clear();
            self.tx_lim = self.credits0;
            self.mail.borrow_mut().rp.tx.clear();
            self.mail.borrow_mut().rp.rx.clear();
            self.grant = RxGrant::default();
            self.txgen = TxGen::default();
            self.packer = RxPacker::new(mode);
        } else if disabled && self.hot_rst_left < 2 {
            self.hot_rst_left = 2;
        }
        if i.init_rst && !self.rst_prev && self.hot_rst_left == 0 {
            self.hot_rst_left = HOT_RESET_CYCLES;
            self.hot_resets += 1;
            self.dev.hot_reset();
            self.tx_pend.clear();
            self.tx_back.clear();
            self.tx_lim = self.credits0;
            self.mail.borrow_mut().rp.tx.clear();
            self.mail.borrow_mut().rp.rx.clear();
            self.grant = RxGrant::default();
            self.txgen = TxGen::default();
            self.packer = RxPacker::new(mode);
            self.pm_msg = None;
        }
        self.rst_prev = i.init_rst;
        // ---- PME_Turn_Off: a pulse of `apps_pm_xmt_turnoff_i` sends the message (Msg, Type 10011: routed from the Root Complex, code 0x19) down the link
        if i.pm_turnoff && !self.pm_prev && self.pm_msg.is_none() && self.hot_rst_left == 0 {
            let hdr = vec![0x3300_0000u32, 0x19, 0, 0];
            self.tx_pend.push_back(cost(hdr[0], 0));
            self.tx_pushed += 1;
            self.pm_msg = Some(self.tx_pushed);
            self.pm_due = self.cyc + PM_TX_CYCLES;
            self.turnoffs += 1;
            self.mail.borrow_mut().rp.tx.push_back((hdr, Vec::new()));
        }
        self.pm_prev = i.pm_turnoff;
        let sys_reset_n = i.sys_reset_n; // (the hot reset is the shell's: the link is reported down and the device reset; the engines keep running)
        self.hot_rst_left = self.hot_rst_left.saturating_sub(1);
        // ---- the device behind the link
        let st = self.br.step_ex(sys_reset_n, false, FlrIn::default(), 0, &mut log, &mut fatal);
        let mut o = st.out;
        self.retrain_left = self.retrain_left.saturating_sub(1);
        self.lite.set_training(self.retrain_left);
        o.lnk_up = o.lnk_up && self.hot_rst_left == 0;
        self.lite.set_link(o.speed.min(4), o.neg_width, o.lnk_up);
        self.neg_w = o.neg_width;
        let mut cpl = Vec::new();
        for tl in st.rx {
            self.dev.on_tlp(&tl, &mut cpl);
        }
        // the link took the TLPs that left the tunnel's queue: their credits come back one round trip later
        let queued = self.mail.borrow().rp.tx.len();
        while self.tx_pend.len() > queued {
            self.tx_taken += 1;
            if let Some(Some((c, h, d))) = self.tx_pend.pop_front() {
                self.tx_back.push_back((self.cyc + CREDIT_RTT, c, h, d));
            }
        }
        // the PME_Turn_Off message left the queue: the link transmitted it, the device receives it and acknowledges (PME_TO_Ack)
        if self.pm_msg.is_some_and(|id| self.tx_taken >= id) && self.cyc >= self.pm_due {
            self.dev.pme_turn_off();
            self.pm_msg = None;
        }
        while self.tx_back.front().is_some_and(|b| b.0 <= self.cyc) {
            let (_, c, h, d) = self.tx_back.pop_front().expect("front");
            if self.tx_lim[c] != 0 {
                self.tx_lim[c] = self.tx_lim[c].wrapping_add(h);
            }
            if self.tx_lim[3 + c] != 0 {
                self.tx_lim[3 + c] = self.tx_lim[3 + c].wrapping_add(d);
            }
        }
        let (mps, mrrs) = self.mps_mrrs();
        let bme = self.br.core().cfg_word(0x04) & 4 != 0;
        let room = st.backlog < 16 && o.lnk_up;
        self.dev.step(mps, mrrs, bme, room);
        for tl in cpl.into_iter().chain(self.dev.out.drain(..)) {
            if let Err(e) = self.br.queue_tx(&tl, &mut log) {
                fatal.get_or_insert(format!("rp device: cannot send TLP {:08x?}: {e}", tl.hdr));
            }
        }
        // ---- RX credits (the application is the sink) and the RX interface
        let rx_ack = self.grant.step(i.rx_init, i.rx_update, i.rx_cnt);
        let rx = if o.lnk_up {
            let grant = &mut self.grant;
            // the credits of a TLP: header and payload (a digest the IP leaves in the payload is covered by the header credit)
            self.packer.pop(&mut |t: &Tlp| grant.take(t.hdr[0], if rtile_axis::has_data(t.hdr[0]) { t.data.len().min(usize::from(rtile_axis::tlp::length_dw(t.hdr[0]))) } else { 0 }))
        } else {
            Cycle::idle(mode)
        };
        // ---- TX ready and credits (finite: `partner_credits`, returned `CREDIT_RTT` cycles after the device took a TLP; completion credits are infinite)
        let (period, low) = self.cfg.tx_stall;
        let stalled = period != 0 && (self.cyc % u64::from(period)) < u64::from(low);
        let tx_ready = o.lnk_up && self.mail.borrow().rp.tx.len() < self.cfg.tx_backlog && !stalled;
        let t = self.txgen.step(o.lnk_up, self.tx_lim, i.tx_ack);
        // ---- Hard IP reconfiguration: the Root Port's configuration space, one byte per access, not pipelined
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
        self.rpcfg.set_link(o.speed, o.neg_width);
        self.rpcfg.step_hot(&i.hp, o.lnk_up);
        let irq = self.rpcfg.irq_src();
        let accepted = (i.rc_read || i.rc_write) && !self.last.rc_wait;
        let mut rc_wait = self.rc_wait_left > 0;
        self.rc_wait_left = self.rc_wait_left.saturating_sub(1);
        if accepted {
            if i.rc_write {
                if self.cfg.bp != 0 {
                    self.lite.write(i.rc_addr, i.rc_wdata);
                } else {
                    self.rpcfg.write(i.rc_addr, i.rc_wdata);
                }
                self.rc_writes += 1;
            } else if self.rc_state.is_none() && !rc_valid {
                let b = if i.rc_addr == crate::core::PAR_STATUS_ADDR {
                    i.par_status
                } else if self.cfg.bp != 0 {
                    self.lite.read(i.rc_addr)
                } else {
                    self.rpcfg.read(i.rc_addr)
                };
                self.rc_state = Some((RC_LATENCY, b));
            }
            self.rc_wait_left = RC_WAIT;
            rc_wait = true;
        }
        if i.sys_reset_n {
            self.release.get_or_insert(self.cyc);
        } else {
            self.release = None;
        }
        let reset_status_n = self.release.is_some_and(|r| self.cyc - r >= 8);
        // TL Bypass Downstream: the run ends once the probes of the receive filter are all sent (they take longer than the application's own test)
        if self.cfg.bp == 2 && self.cfg.bp_probes && self.probes.done() && self.packer.is_empty() {
            self.probes_end.get_or_insert(self.cyc);
        }
        let probes_over = !(self.cfg.bp == 2 && self.cfg.bp_probes) || self.probes_end.is_some_and(|c| self.cyc >= c + 16);
        let done = if !probes_over { None } else { self.dev.done.map(|(e, _)| e == 0) };
        let mut res = RtileOut {
            rx,
            tx_ready,
            rx_ack,
            tx_init: t.init,
            tx_update: t.update,
            tx_cnt: t.cnt,
            link_up: o.lnk_up,
            dl_up: o.lnk_up,
            ltssm: if o.lnk_up { 0x11 } else if o.phy_link_status == 0 { 0 } else { 1 },
            reset_status_n,
            rc_wait,
            rc_valid,
            rc_data,
            serr: self.bpx.serr_level(),
            bp_status: self.lite.status(),
            irq_status: irq.any(),
            irq_src: u8::from(irq.hot_plug) | u8::from(irq.aer) << 1 | u8::from(irq.intx) << 2,
            log,
            done,
            fatal,
            ..RtileOut::idle(mode)
        };
        if let Some(d) = done {
            if !self.finished {
                self.finished = true;
                let (errs, checks) = self.dev.done.unwrap_or((0, 0));
                res.log.push(format!(
                    "PCIE4: {} (rp_ref: {checks} checks, {errs} error(s); device: {} PIO reads, {} PIO writes, {} DMA reads, {} DMA writes, {} interrupt(s))",
                    if d { "PASS" } else { "FAIL" },
                    self.dev.pio_reads,
                    self.dev.pio_writes,
                    self.dev.dma_reads,
                    self.dev.dma_writes,
                    self.dev.irqs
                ));
                if self.cfg.bp != 0 {
                    res.log.push(format!(
                        "RTILE: TL Bypass Downstream: {} write(s) through hip_reconfig (Lite configuration space), {} TLP(s) from the application sent as they are, {} to it, hot resets {}, link downs by Link Control {}",
                        self.rc_writes, self.tx_tlps, self.rx_tlps, self.hot_resets, self.link_resets
                    ));
                    res.log.push(self.bpx.summary("RTILE"));
                    res.log.push(format!(
                        "RTILE: TL Bypass probes (Dn port): {} of {} sent, TLPBYPASS_ERR_EN windows: malformed {} ECRC {}, hip_reconfig writes {}",
                        self.probes.sent, self.probes.total, self.probes.windows[0], self.probes.windows[1], self.lite.writes
                    ));
                } else {
                    res.log.push(format!("RTILE: Root Port: {} configuration write(s) through hip_reconfig, requester ID on the link {:#06x}", self.rc_writes, link_id(self.cfg.port)));
                }
                if self.cfg.bp == 0 && (self.cfg.hot_plug || self.rpcfg.err_rx != [0; 3]) {
                    res.log.push(format!(
                        "RTILE: Root Port: error messages received ERR_COR {} ERR_NONFATAL {} ERR_FATAL {}, hot plug interface {}",
                        self.rpcfg.err_rx[0],
                        self.rpcfg.err_rx[1],
                        self.rpcfg.err_rx[2],
                        if self.cfg.hot_plug { "on" } else { "off" }
                    ));
                }
                if self.cfg.bp == 0 {
                    res.log.push(format!(
                    "RTILE: Root Port events: PME_Turn_Off sent {} acknowledged {}, hot resets {}, hot plug commands {} (Slot Control {:#06x}), uncorrectable errors logged {}, correctable {}",
                    self.turnoffs,
                    self.rpcfg.pme_acks,
                    self.hot_resets,
                    self.rpcfg.slot_cmds,
                    self.rpcfg.slot_ctl(),
                    self.rpcfg.ue_logged,
                    self.rpcfg.ce_logged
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
            } else {
                res.done = None;
            }
        }
        self.last = res.clone();
        res
    }
}
