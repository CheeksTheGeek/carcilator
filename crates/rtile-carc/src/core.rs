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
use ptile_carc::bridge::{trace_line, Bridge, FlrIn};
use ptile_carc::cii::{CiiOut, CiiPort};
use std::collections::VecDeque;
use rtile_axis::check::{CfgSnap, CheckCfg, Checker, Sample};
use rtile_axis::credit::{RxGrant, TxGen};
use rtile_axis::{Cycle, Mode, RxPacker, Unpacker};

/// `coreclkout_hip` cycles from an accepted `hip_reconfig` read to `readdatavalid` `[I]`.
pub const RC_LATENCY: u32 = 4;
/// Cycles `hip_reconfig_waitrequest_o` is high after a read was accepted `[I]`.
pub const RC_WAIT: u32 = 2;
/// Cycles after link-up until the first PTM context is valid, and the length of a PTM dialogue (`[I]`: the guide gives no numbers).
/// PTM (guide 4.3.2 Tbl 63, PCIe Base 6.0 6.21): the Requester's local clock reads the simulation time plus `PTM_LOCAL_OFFSET_NS`, the PTM Root's master time (the host's responder) the simulation time plus
/// `PTM_MASTER_BASE_NS`; the dialogues over the link make `ptm_local_clock_o` the master time. The common clock scheme's accuracy is +-50 ns (guide 4.3.2).
const PTM_MASTER_BASE_NS: u64 = 5_000_000;
const PTM_LOCAL_OFFSET_NS: u64 = 123_456_789;
pub const PTM_ACCURACY_NS: u64 = 50;
/// `hip_reconfig` address of the parity error status register (guide 4.3.1.3: "read address 0x1319").
pub const PAR_STATUS_ADDR: u32 = 0x1319;
/// Cycles one PTM dialogue takes at least in the IP (`ptm_context_valid_o` stays low) `[I]`.
const PTM_DIALOGUE: u64 = 96;
/// The least time between a PTM Response and the next PTM Request, ps (PCIe Base 6.0 6.21.3.1: "must wait at least 1 us").
const PTM_SPACING_PS: u64 = 1_000_000;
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
    /// Which port of a bifurcated IP this core is (0 for a single-port IP).
    pub port: u8,
    /// The configuration intercept interface is enabled (`CII` parameter).
    pub cii: bool,
    /// `+RTILE_CII_HALT_LIMIT=<cycles>` (RT-CI-04) and `+RTILE_FLR_LIMIT=<cycles>` (RT-FL-01 / RT-FL-06): the checker's bounds.
    pub cii_halt_limit: Option<u64>,
    pub flr_limit: Option<u64>,
    /// Root Port mode (`RP` parameter, the guide's Port Mode = Root Port): see [`crate::rp::RtileRpCore`].
    pub rp: bool,
    /// Root Port mode: the hot plug interface (guide 4.3.3, `Enable hot plug`) is generated and the Slot registers of the Root Port are implemented.
    pub hot_plug: bool,
    /// Precision Time Measurement ports (Endpoint, Ports 0 and 1) and the clock period in ps for the local clock.
    pub ptm: bool,
    pub clk_ps: u64,
    /// Root Port: the link partner has a tiny receive buffer (`+RTILE_PARTNER_CREDITS=small`, `rp::SMALL_PARTNER_CREDITS`) instead of the guide's Endpoint credits.
    pub small_credits: bool,
    /// TL Bypass (guide 3.3): 0 off, 1 Upstream, 2 Downstream.
    pub bp: u8,
    /// TL Bypass: the Strip ECRC option (`STRIP_ECRC` parameter, 3.3.4.5), the fault of the receive filter (`+RTILE_BP_FAULT`, `bpf::FAULTS`) and the probes switch (`+RTILE_BP_PROBES=0` off).
    pub strip_ecrc: bool,
    pub bp_fault: u8,
    pub bp_probes: bool,
    /// `+RTILE_WB_LIMIT=<cycles>`: the checker's bound for the write-back of a Configuration write (RT-BP-08).
    pub wb_limit: Option<u64>,
}

impl RtileCfg {
    pub fn new(mut core: CoreCfg, mode: Mode) -> RtileCfg {
        core.width = match mode {
            Mode::X4 => pcie4_axis::Width::W128,
            Mode::X8 | Mode::X4W => pcie4_axis::Width::W256,
            _ => pcie4_axis::Width::W512,
        };
        core.cq_align = pcie4_axis::Alignment::DwordAligned;
        core.rq_align = pcie4_axis::Alignment::DwordAligned;
        core.straddle = 0;
        core.client_tag = true;
        core.tag10_req = true; // RT-ID-04: 10-bit tags are requested with Device Control 2 bit 12
        RtileCfg { core, mode, tx_stall: (0, 0), check: false, infer_warn: false, tx_backlog: 48, trace: false, dsn: 0, port: 0, cii: false, cii_halt_limit: None, flr_limit: None, rp: false, hot_plug: false, ptm: false, clk_ps: 2500, small_credits: false, bp: 0, strip_ecrc: false, bp_fault: 0, bp_probes: true, wb_limit: None }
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
    /// `hip_reconfig_write_i` / `hip_reconfig_writedata_i` (a Root Port programs its own configuration space through them).
    pub rc_write: bool,
    pub rc_wdata: u8,
    pub x_tx_ctl: bool,
    /// `flr_completed_vf_i` with `flr_completed_pf_num_i` and `flr_completed_vf_num_i`.
    pub flr_completed_vf: bool,
    pub flr_completed_pf_num: u8,
    pub flr_completed_vf_num: u16,
    /// `cii_halt_i`, `cii_override_en_i`, `cii_override_din_i`.
    pub cii_halt: bool,
    pub cii_override_en: bool,
    pub cii_override_din: u32,
    /// Root Port hot plug inputs `sys_*` (R-tile Tbl 64).
    pub hp: ptile_carc::rp::HotIn,
    /// A TX parity bit differs from the XOR of its 32 bits; `ptm_manual_update_i`.
    pub tx_par_bad: bool,
    pub ptm_manual: bool,
    /// Root Port: `apps_pm_xmt_turnoff_i` and `app_init_rst_i`.
    pub pm_turnoff: bool,
    pub init_rst: bool,
    /// The parity status register the IP keeps (`hip_reconfig` address 0x1319, guide 4.3.1.3: bit 2 rx_parity_err, bit 5 tx_parity_err front end, bit 6 back end).
    pub par_status: u8,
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
            rc_write: false,
            rc_wdata: 0,
            x_tx_ctl: false,
            flr_completed_vf: false,
            flr_completed_pf_num: 0,
            flr_completed_vf_num: 0,
            cii_halt: false,
            cii_override_en: false,
            cii_override_din: 0,
            hp: Default::default(),
            tx_par_bad: false,
            ptm_manual: false,
            pm_turnoff: false,
            init_rst: false,
            par_status: 0,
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
    /// `flr_rcvd_vf_o` (a pulse of [`FLR_PULSE`] cycles) with the parent PF and the VF number.
    pub flr_rcvd_vf: bool,
    pub flr_rcvd_pf_num: u8,
    pub flr_rcvd_vf_num: u16,
    /// `cii_*_o`.
    pub cii: CiiOut,
    /// `irq_status_o` (Root Port mode) and its causes (bit 0 hot plug, bit 1 AER, bit 2 legacy interrupt).
    pub irq_status: bool,
    pub irq_src: u8,
    /// TL Bypass: `serr_out_o` and the `TLPBYPASS_ERR_STATUS` register.
    pub serr: bool,
    pub bp_status: u32,
    /// PTM: `ptm_context_valid_o`, the `clk_updated_o` pulse and `ptm_local_clock_o` (ns).
    pub ptm_valid: bool,
    pub ptm_updated: bool,
    pub ptm_clock: u64,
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
            flr_rcvd_vf: false,
            flr_rcvd_pf_num: 0,
            flr_rcvd_vf_num: 0,
            cii: CiiOut::default(),
            irq_status: false,
            irq_src: 0,
            serr: false,
            bp_status: 0,
            ptm_valid: false,
            ptm_updated: false,
            ptm_clock: 0,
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
    // PTM: a request is outstanding, the context valid flag, the manual update input of the last edge, the clock of the last update, dialogues completed, t1 of the request in flight,
    // (t1, t4) of the previous dialogue, the master time at t1 of the last context with that t1, the largest error of the master time against the true one (ns), the PTM Enable bit of the last edge
    ptm_wait: bool,
    par_status: u8,
    ptm_hold: Option<(bool, u64, u32, u64, u64)>,
    ptm_req_cyc: u64,
    ptm_valid: bool,
    ptm_updated: bool,
    ptm_prev: bool,
    ptm_clock: u64,
    ptm_n: u64,
    ptm_t1: u64,
    ptm_prev_t: Option<(u64, u64)>,
    ptm_base: Option<(u64, u64)>,
    ptm_err_max: u64,
    ptm_err_last: u32,
    ptm_en: bool,
    /// The cycle the last PTM Response / ResponseD arrived (0: none yet) and a manual update request that waits for the 1 us spacing.
    ptm_last_resp: u64,
    ptm_manual_pending: bool,
    // FLR pulses: the inner core's per-PF levels (bit = PF), notifications waiting for the link, the remaining cycles of each PF's pulse
    flr_prev: u8,
    flr_pulse: [u64; 8],
    flr_pending: u8,
    // VF FLR pulses: queued, the one in progress (PF, VF, cycles left), the idle cycle between two
    vf_q: VecDeque<(u8, u16)>,
    vf_cur: Option<(u8, u16, u64)>,
    vf_gap: bool,
    vf_flrs: u64,
    /// TLPs the application started in segment 1 (double-width bifurcated ports).
    st1_starts: u64,
    cii: Option<CiiPort>,
    neg_w: u8,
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
        ck.lanes = c.link_width as u8;
        ck.ptm = cfg.ptm;
        if let Some(m) = &c.multi {
            ck.funcs = m.pfs;
            ck.sriov = m.total_vfs() > 0;
            for (k, v) in m.vf_counts().iter().enumerate() {
                ck.vfs[k] = *v;
            }
            ck.flr_discard = true;
        }
        ck.cii = cfg.cii;
        if let Some(l) = cfg.cii_halt_limit {
            ck.cii_halt_limit = l;
        }
        if let Some(l) = cfg.flr_limit {
            ck.flr_limit = l;
            ck.flr_limit_vf = l;
        }
        let br = Bridge::new(c, core)?;
        let mut p = RtileCore {
            br,
            check: cfg.check.then(|| Checker::new(ck)),
            tx_unpack: Unpacker::for_mode(cfg.mode, true),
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
            ptm_wait: false,
            par_status: 0,
            ptm_hold: None,
            ptm_req_cyc: 0,
            ptm_valid: false,
            ptm_updated: false,
            ptm_prev: false,
            ptm_clock: 0,
            ptm_n: 0,
            ptm_t1: 0,
            ptm_prev_t: None,
            ptm_base: None,
            ptm_err_max: 0,
            ptm_err_last: 0,
            ptm_en: false,
            ptm_last_resp: 0,
            ptm_manual_pending: false,
            flr_prev: 0,
            flr_pulse: [0; 8],
            flr_pending: 0,
            vf_q: VecDeque::new(),
            vf_cur: None,
            vf_gap: false,
            vf_flrs: 0,
            st1_starts: 0,
            cii: None,
            neg_w: 0,
            violations: 0,
            tx_tlps: 0,
            rx_tlps: 0,
            finished: false,
            cfg,
        };
        if p.cfg.cii {
            // the CII runs on slow_clk = coreclkout_hip / 2 [I]: twice the cycle counts of the P-tile's
            p.cii = Some(CiiPort::with_scale(p.br.core().host_mail().clone(), p.br.fm.clone(), 2));
        }
        p.br.trace = p.cfg.trace;
        p.br.dsn = p.cfg.dsn;
        p.br.tag = "RTILE-TRACE";
        Ok(p)
    }

    /// Number of PFs of the configuration (1 without `multi`).
    fn pfs(&self) -> usize {
        self.cfg.core.multi.as_ref().map_or(1, |m| usize::from(m.pfs))
    }

    /// VFs enabled per PF now.
    fn vf_enabled(&self) -> [u16; 8] {
        let mut v = [0u16; 8];
        if let Some(m) = self.br.core().multi_fn() {
            let m = m.borrow();
            for (pf, n) in v.iter_mut().enumerate().take(self.pfs()) {
                *n = m.vfs_enabled(pf) as u16;
            }
        }
        v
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
            neg_width: self.neg_w,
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

    /// One byte of the configuration space for a `hip_reconfig` address: `[31:21]` VF number, `[19:17]` PF number, `[16]` VF active, `[15:0]` offset
    /// (guide Tbl 69). A function that does not exist (a VF that is not enabled) reads 0.
    fn cfg_byte(&self, addr: u32) -> u8 {
        if addr == PAR_STATUS_ADDR {
            return self.par_status;
        }
        let (vfa, pf, vf) = (addr >> 16 & 1 != 0, (addr >> 17 & 7) as u8, (addr >> 21) as u16);
        let off = addr & 0xffff;
        let word = match self.br.core().multi_fn() {
            None => {
                if vfa || pf != 0 {
                    return 0;
                }
                self.br.core().cfg_word(off & !3)
            }
            Some(m) => match self.br.fm.join(pf, vfa, vf) {
                Some(0) => self.br.core().cfg_word(off & !3),
                Some(f) => m.borrow().fn_word(usize::from(f), off & !3),
                None => 0,
            },
        };
        (word >> (8 * (off & 3))) as u8
    }

    /// One `coreclkout_hip` edge.
    pub fn tick(&mut self, i: &RtileIn) -> RtileOut {
        self.cyc += 1;
        self.par_status = i.par_status;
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
                irq_src: 0,
                rc_read: i.rc_read,
                rc_write: i.rc_write,
                rc_wait: l.rc_wait,
                rc_valid: l.rc_valid,
                bp_arrivals: Vec::new(),
                serr: false,
                bp_status: 0,
                rc_wr: None,
                flr_rcvd: l.flr_rcvd_pf,
                flr_completed: i.flr_completed_pf,
                vf_enabled: self.vf_enabled(),
                flr_rcvd_vf: l.flr_rcvd_vf,
                flr_rcvd_pf_num: l.flr_rcvd_pf_num,
                flr_rcvd_vf_num: l.flr_rcvd_vf_num,
                flr_completed_vf: i.flr_completed_vf,
                flr_completed_pf_num: i.flr_completed_pf_num,
                flr_completed_vf_num: i.flr_completed_vf_num,
                cii_req: l.cii.req,
                cii_first_be: l.cii.first_be,
                cii_func: l.cii.func,
                cii_vf_active: l.cii.vf_active,
                cii_vf_num: l.cii.vf_num,
                cii_wr: l.cii.wr,
                cii_addr: l.cii.addr,
                cii_dout: l.cii.dout,
                cii_halt: i.cii_halt,
                cii_override_en: i.cii_override_en,
                tx_par_bad: i.tx_par_bad && l.link_up,
                par_st: i.par_status,
                ptm_manual: i.ptm_manual,
                ptm_en: self.ptm_en,
                ptm_valid: l.ptm_valid,
                ptm_updated: l.ptm_updated,
                ptm_err: self.ptm_err_last,
                rp_sec_bus: 0,
                rp_mem_base: 0,
                rp_mem_limit: 0,
                cfg: self.cfg_snap(),
                cmd_pending: false,
                pm_turnoff: false,
                pm_pending: false,
                init_rst: false,
                hot_reset: false,
            };
            let ck = self.check.as_mut().expect("checker");
            ck.edge(&s);
            for v in ck.take() {
                if let Some(f) = self.violation(&v, &mut log) {
                    fatal.get_or_insert(f);
                }
            }
        }
        if self.cfg.mode.bif_wide() && i.tx.0.get(1).is_some_and(|g| g.sop && g.valid()) {
            self.st1_starts += 1;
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
        // ---- PTM (guide 4.3.2): the first context becomes valid PTM_FIRST cycles after the link came up; a manual update request makes it invalid for PTM_DIALOGUE cycles (a dialogue
        // with the upstream port `[I]`), then `clk_updated_o` pulses for one cycle with the local clock (ns) valid again
        if self.cfg.ptm {
            self.ptm_updated = false;
            let now_ns = self.cyc * self.cfg.clk_ps / 1000;
            let ptm_cap = pcie4_carc::cfgspace::ptm_cap(&self.cfg.core);
            self.ptm_en = self.br.core().cfg_word(ptm_cap + 8) & pcie4_carc::cfgspace::PTM_CTL_ENABLE != 0;
            // the root complex's master time: the PTM responder of the host answers with it
            self.br.core().host_mail().borrow_mut().ptm_now_ns = now_ns + PTM_MASTER_BASE_NS;
            // a dialogue starts when software enabled PTM and the link is up (the first context), and at every manual update request; one request is in flight at a time
            // PCIe Base 6.0 6.21.3.1: "Upon receiving a PTM Response, the Upstream Port must wait at least 1 us before issuing another PTM Request Message": a request that comes sooner is
            // held (the context is invalid from the manual update on: "Hardware deasserts this bit whenever a PTM dialogue is requested")
            let manual = i.ptm_manual && !self.ptm_prev;
            if manual && self.ptm_en {
                self.ptm_manual_pending = true;
                self.ptm_valid = false;
            }
            let spaced = self.ptm_last_resp == 0 || self.cyc >= self.ptm_last_resp + PTM_SPACING_PS / self.cfg.clk_ps;
            if self.ptm_en && self.last.link_up && !self.ptm_wait && spaced && (self.ptm_n == 0 && self.ptm_t1 == 0 || self.ptm_manual_pending) {
                self.ptm_manual_pending = false;
                self.ptm_wait = true;
                self.ptm_req_cyc = self.cyc;
                self.ptm_t1 = now_ns + PTM_LOCAL_OFFSET_NS;
                if self.cfg.trace {
                    log.push(format!("RTILE-TRACE: cyc {} PTM request (manual {manual})", self.cyc));
                }
                self.ptm_valid = false;
                self.br.ptm_req = true;
            }
            self.ptm_prev = i.ptm_manual;
        }
        let app_int_ready = if self.int_busy > 0 { 0 } else { 0xff };
        self.int_busy = self.int_busy.saturating_sub(1);
        // ---- the inner core: handshakes, FLR, one edge
        let flr_in = FlrIn { pf: i.flr_completed_pf, vf: i.flr_completed_vf.then_some((i.flr_completed_pf_num, i.flr_completed_vf_num)) };
        self.br.intx_pf = i.app_int & 0xfe;
        let st = self.br.step_ex(i.sys_reset_n, i.app_int & 1 != 0, flr_in, self.packer.queued() * 4, &mut log, &mut fatal);
        let o = st.out;
        if self.cfg.ptm {
            // a PTM Response / ResponseD arrived: t4 = now; with timing (ResponseD) and a previous dialogue the master time at that dialogue's t1 is t2' - ((t4' - t1') - (t3' - t2')) / 2
            // (PCIe Base 6.0 Equation 6-2); a Response without timing (the root has no previous dialogue yet) only stores this dialogue's timestamps and asks for the next one at once
            let now_ns = self.cyc * self.cfg.clk_ps / 1000;
            if let Some((data, master, delay)) = o.ptm_resp {
                self.ptm_last_resp = self.cyc;
                // (the IP spends PTM_DIALOGUE cycles per dialogue `[I]`: the result is published when they are over; t4 is the arrival)
                self.ptm_hold = Some((data, master, delay, now_ns + PTM_LOCAL_OFFSET_NS, self.ptm_req_cyc + PTM_DIALOGUE));
            }
            if let Some((data, master, delay, t4, due)) = self.ptm_hold.filter(|h| self.cyc >= h.4) {
                self.ptm_hold = None;
                if self.cfg.trace {
                    log.push(format!("RTILE-TRACE: cyc {} PTM response data {data} master {master} delay {delay}", self.cyc));
                }
                let _ = due;
                if data && let Some((t1p, t4p)) = self.ptm_prev_t {
                    let link = (t4p.saturating_sub(t1p).saturating_sub(u64::from(delay))) / 2;
                    self.ptm_base = Some((master.saturating_sub(link), t1p));
                    self.ptm_valid = true;
                    self.ptm_updated = true;
                    self.ptm_n += 1;
                    let est = self.ptm_base.map_or(0, |(m, l)| m + (t4 - l));
                    let truth = t4 - PTM_LOCAL_OFFSET_NS + PTM_MASTER_BASE_NS;
                    self.ptm_err_last = est.abs_diff(truth) as u32;
                    self.ptm_err_max = self.ptm_err_max.max(est.abs_diff(truth));
                }
                self.ptm_prev_t = Some((self.ptm_t1, t4));
                self.ptm_wait = false;
                if !data {
                    self.ptm_t1 = 0;
                    self.ptm_n = 0;
                }
            }
            if let Some((m, l)) = self.ptm_base.filter(|_| self.ptm_valid) {
                self.ptm_clock = m + (now_ns + PTM_LOCAL_OFFSET_NS - l);
            }
        }
        self.neg_w = o.neg_width;
        self.vf_flrs += u64::from(st.flr_vf.is_some());
        if let Some(v) = st.flr_vf {
            self.vf_q.push_back(v);
        }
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
        // ---- FLR: flr_rcvd_pf_o[pf] is a pulse at the start of the PF's FLR
        // (the host may reset the function before the application has seen link-up: the pulse waits until it can be seen)
        self.flr_pending |= st.flr_pf & !self.flr_prev;
        self.flr_prev = st.flr_pf;
        let mut flr_rcvd = 0u8;
        for f in 0..8 {
            if self.flr_pending >> f & 1 != 0 && o.lnk_up {
                self.flr_pending &= !(1 << f);
                self.flr_pulse[f] = FLR_PULSE;
            }
            flr_rcvd |= u8::from(self.flr_pulse[f] > 0) << f;
            self.flr_pulse[f] = self.flr_pulse[f].saturating_sub(1);
        }
        // a VF's notification: a pulse of FLR_PULSE cycles with the numbers, one idle cycle between two
        let mut vf_out: Option<(u8, u16)> = None;
        match self.vf_cur {
            Some((pf, vf, left)) => {
                vf_out = Some((pf, vf));
                self.vf_cur = (left > 1).then_some((pf, vf, left - 1));
                self.vf_gap = left <= 1;
            }
            None if self.vf_gap => self.vf_gap = false,
            None => {
                if o.lnk_up && let Some((pf, vf)) = self.vf_q.pop_front() {
                    vf_out = Some((pf, vf));
                    self.vf_cur = Some((pf, vf, FLR_PULSE - 1));
                }
            }
        }
        // the configuration intercept interface
        let cii_out = match self.cii.as_mut() {
            Some(c) => c.tick(i.cii_halt, i.cii_override_en, i.cii_override_din),
            None => CiiOut::default(),
        };
        if self.cfg.trace && cii_out.req && !self.last.cii.req {
            log.push(format!(
                "RTILE-TRACE: cyc {} cii_req_o func {} vf_active {} vf {} {} dword {:#x} be {:#x} data {:#010x}",
                self.cyc, cii_out.func, cii_out.vf_active, cii_out.vf_num, if cii_out.wr { "write" } else { "read" }, cii_out.addr, cii_out.first_be, cii_out.dout
            ));
        }
        if self.cfg.trace {
            if flr_rcvd != self.last.flr_rcvd_pf {
                log.push(format!("RTILE-TRACE: cyc {} flr_rcvd_pf_o -> {flr_rcvd:#x}", self.cyc));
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
            irq_status: false,
            irq_src: 0,
            serr: false,
            bp_status: 0,
            ptm_valid: self.ptm_valid,
            ptm_updated: self.ptm_updated,
            ptm_clock: self.ptm_clock,
            rc_wait,
            rc_valid,
            rc_data,
            flr_rcvd_pf: flr_rcvd,
            flr_rcvd_vf: vf_out.is_some(),
            flr_rcvd_pf_num: vf_out.map_or(0, |v| v.0),
            flr_rcvd_vf_num: vf_out.map_or(0, |v| v.1),
            cii: cii_out,
            log,
            done: o.done,
            fatal,
        };
        // ---- end of run: the checker's final pass and the summary line
        if res.done.is_some() && !self.finished {
            self.finished = true;
            if self.cfg.ptm {
                res.log.push(format!(
                    "RTILE: PTM: enabled {}, {} dialogue(s) with a valid result, {} PTM Request(s) answered by the root, largest error of the master time {} ns (the guide: +-{} ns)",
                    self.ptm_en,
                    self.ptm_n,
                    self.br.core().host_mail().borrow().ptm_dialogs,
                    self.ptm_err_max,
                    PTM_ACCURACY_NS
                ));
            }
            if self.br.wide_tags + self.br.prefixes != 0 {
                res.log.push(format!(
                    "RTILE: bridge: {} request(s) with 10-bit tags (T9/T8 stripped and restored on the completions), {} TLP(s) with a prefix (prefix dropped)",
                    self.br.wide_tags, self.br.prefixes
                ));
            }
            if self.cfg.mode.bif_wide() {
                res.log.push(format!("RTILE: double-width bifurcated port {}: {} TLP(s) started in segment 1 (Tbl 60)", self.cfg.port, self.st1_starts));
            }
            if self.br.fm.is_multi() {
                res.log.push(format!(
                    "RTILE: SR-IOV: {} VF FLR notification(s), {} TLP(s) of functions in FLR dropped, {} request(s) answered Unsupported Request",
                    self.vf_flrs, self.br.flr_dropped, self.br.flr_ur
                ));
            }
            if let Some(c) = &self.cii {
                res.log.push(format!("RTILE: CII: {} configuration request(s) shown to the application, {} data override(s), {} cycle(s) held by cii_halt_i", c.requests, c.overrides, c.halted));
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
