// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The F-tile shell core, independent of any simulator: one [`FtileCore::tick`] per `coreclkout_hip` rising edge. Inside, the pcie4
//! transaction core (`pcie4_carc::core::Core`: the endpoint engine linked to a root-complex engine running the host program, composed
//! or fast path) runs behind the PG213 CQ/CC/RQ/RC streams, which this layer converts to and from the F-tile's Avalon-ST TLP interface
//! (`docs/ref/intel_ftile_ports.md`): segments, header/data split, readyLatency, the TDM credit limit, the `tl_cfg` bus.
//!
//! The Avalon-ST checker (`ftile-axis`, rules `docs/ref/intel_ftile_rules.md`) runs on every edge when enabled and its first violation
//! stops the run with the rule ID.

use crate::bridge::{trace_line, Bridge, FlrIn};
use crate::cii::{CiiOut, CiiPort};
use pcie4_carc::cfg::CoreCfg;
use pcie4_carc::cfgspace::MSIX_CAP;
use pcie4_carc::core::{Core, Outputs};
use ftile_axis::check::{CheckCfg, Checker, Sample};
use ftile_axis::credit::CdtsModel;
use ftile_axis::{Cycle, Mode, Packer, Tlp};
use std::collections::VecDeque;

pub use crate::bridge::LINK_UP_DELAY;

/// Shell configuration.
#[derive(Clone, Debug)]
pub struct FtileCfg {
    /// The inner transaction core's configuration (width 512/256 Dword-aligned, client tags: set by [`FtileCfg::new`]).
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
    /// `+FTILE_TRACE`: log every TLP at the Avalon-ST boundary (cycle, direction, header, data DWs).
    pub trace: bool,
    /// Device Serial Number (guide Tbl 99: DW2 << 32 | DW1), served when the DSN capability is enabled.
    pub dsn: u64,
    /// `+FTILE_FLR_LIMIT=<cycles>`: the checker's bound for an FLR completion (FT-FL-01 / FT-FL-06; default 100 ms at 250 MHz).
    pub flr_limit: Option<u64>,
    /// `+FTILE_CII_HALT_LIMIT=<cycles>`: the checker's bound for `cii_halt_i` (FT-CI-04).
    pub cii_halt_limit: Option<u64>,
    /// Which port of a bifurcated IP this core is (0 for a single-port IP).
    pub port: u8,
    /// The configuration intercept interface is enabled (`CII` parameter).
    pub cii: bool,
    /// Root Port: the hot plug interface (`sys_*`) is enabled (`HOT_PLUG` parameter): the Slot registers exist.
    pub hot_plug: bool,
    /// The byte parity ports are enabled (`PARITY` parameter).
    pub parity: bool,
    /// Root Port: the link partner has a tiny receive buffer (`+FTILE_PARTNER_CREDITS=small`, `rp::SMALL_PARTNER_CREDITS`) instead of the guide's Endpoint credits.
    pub small_credits: bool,
    /// TLP Bypass (guide 3.3): 0 off, 1 Upstream, 2 Downstream.
    pub bp: u8,
    /// TLP Bypass: the Strip ECRC option (`STRIP_ECRC` parameter: "Strip off the ECRC field from the TLP payload when the TD bit is set. Note that this option is only available in the TLP-Bypass mode"),
    /// the fault of the receive filter (`+FTILE_BP_FAULT`, `bpf::FAULTS`) and the probes switch (`+FTILE_BP_PROBES=0` off).
    pub strip_ecrc: bool,
    pub bp_fault: u8,
    pub bp_probes: bool,
    /// `+FTILE_WB_LIMIT=<cycles>`: the checker's bound for the write-back of a Configuration write (FT-BP-08).
    pub wb_limit: Option<u64>,
}

impl FtileCfg {
    pub fn new(mut core: CoreCfg, mode: Mode) -> FtileCfg {
        core.width = match mode {
            Mode::X16 => pcie4_axis::Width::W512,
            Mode::X8 => pcie4_axis::Width::W256,
            Mode::X4 => pcie4_axis::Width::W128,
        };
        core.cq_align = pcie4_axis::Alignment::DwordAligned;
        core.rq_align = pcie4_axis::Alignment::DwordAligned;
        core.straddle = 0;
        core.client_tag = true;
        FtileCfg { core, mode, rx_lat: 27, tx_stall: (0, 0), check: false, infer_warn: false, tx_backlog: 48, trace: false, dsn: 0, flr_limit: None, cii_halt_limit: None, port: 0, cii: false, hot_plug: false, parity: false, small_credits: false, bp: 0, strip_ecrc: false, bp_fault: 0, bp_probes: true, wb_limit: None }
    }
}

/// What the shell samples at one edge.
#[derive(Clone, Debug)]
pub struct FtileIn {
    pub sys_reset_n: bool,
    pub rx_ready: bool,
    pub tx: Cycle,
    pub app_int: u8,
    pub flr_completed_pf: u8,
    /// `flr_completed_vf_i` with `flr_completed_pf_num_i` and `flr_completed_vf_num_i`.
    pub flr_completed_vf: bool,
    pub flr_completed_pf_num: u8,
    pub flr_completed_vf_num: u16,
    /// `cii_halt_i`, `cii_override_en_i`, `cii_override_din_i`.
    pub cii_halt: bool,
    pub cii_override_en: bool,
    pub cii_override_din: u32,
    pub app_err_valid: bool,
    pub x_tx_ctl: bool,
    pub x_rx_ctl: bool,
    pub x_err: bool,
    /// Hard IP reconfiguration interface (Root Port mode: the Root Port's own configuration space; `rc_addr` the byte address).
    pub rc_read: bool,
    pub rc_write: bool,
    pub rc_addr: u32,
    pub rc_wdata: u8,
    /// Root Port hot plug interface (`sys_*`, guide 4.8 Tbl 70).
    pub hp: crate::rp::HotIn,
    /// A TX parity bit the application drove differs from the parity of its byte (byte parity ports enabled).
    pub tx_par_bad: bool,
    /// `rx_par_err_o` as driven on the previous edge (the IP-internal RX parity check of the injected fault, `+FTILE_RX_PAR_FAULT`).
    pub rx_par_err: bool,
}

impl FtileIn {
    pub fn idle(mode: Mode) -> FtileIn {
        FtileIn {
            sys_reset_n: true,
            rx_ready: false,
            tx: Cycle::idle(mode),
            app_int: 0,
            flr_completed_pf: 0,
            flr_completed_vf: false,
            flr_completed_pf_num: 0,
            flr_completed_vf_num: 0,
            cii_halt: false,
            cii_override_en: false,
            cii_override_din: 0,
            app_err_valid: false,
            x_tx_ctl: false,
            x_rx_ctl: false,
            x_err: false,
            rc_read: false,
            rc_write: false,
            rc_addr: 0,
            rc_wdata: 0,
            hp: Default::default(),
            tx_par_bad: false,
            rx_par_err: false,
        }
    }
}

/// The outputs for the next cycle.
#[derive(Clone, Debug)]
pub struct FtileOut {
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
    /// `flr_rcvd_vf_o` (a one-cycle pulse) with the parent PF and the VF number.
    pub flr_rcvd_vf: bool,
    pub flr_rcvd_pf_num: u8,
    pub flr_rcvd_vf_num: u16,
    /// `p0_10bits_tag_req_en_o`: Device Control 2 bit 12 of each PF.
    pub tag10_en: u8,
    /// `cii_*_o`.
    pub cii: CiiOut,
    /// `hip_reconfig_readdata_o`, `_readdatavalid_o`, `_waitrequest_o` (Root Port mode).
    pub rc_data: u8,
    pub rc_valid: bool,
    pub rc_wait: bool,
    /// `int_status_o` (Root Port mode: a hot plug event, an AER root error or a legacy interrupt of the device).
    pub int_status: bool,
    /// TLP Bypass: `serr_out_o` and the `TLPBYPASS_ERR_STATUS` register.
    pub serr: bool,
    pub bp_status: u32,
    pub log: Vec<String>,
    pub done: Option<bool>,
    pub fatal: Option<String>,
}

impl FtileOut {
    pub fn idle(mode: Mode) -> FtileOut {
        FtileOut {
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
            flr_rcvd_vf: false,
            flr_rcvd_pf_num: 0,
            flr_rcvd_vf_num: 0,
            tag10_en: 0,
            cii: CiiOut::default(),
            rc_data: 0,
            rc_valid: false,
            rc_wait: false,
            int_status: false,
            serr: false,
            bp_status: 0,
            log: Vec::new(),
            done: None,
            fatal: None,
        }
    }
}

pub struct FtileCore {
    pub cfg: FtileCfg,
    br: Bridge,
    check: Option<Checker>,
    tx_unpack: ftile_axis::Unpacker,
    packer: Packer,
    cdts: CdtsModel,
    cyc: u64,
    rx_hist: VecDeque<bool>,
    last: FtileOut,
    dl_obs: (u8, u8, u8),
    release: Option<u64>,
    /// Violations seen (for the summary).
    pub violations: usize,
    /// TLPs the application sent / the IP delivered.
    pub tx_tlps: u64,
    pub rx_tlps: u64,
    vf_flrs: u64,
    cii: Option<CiiPort>,
    finished: bool,
}

impl FtileCore {
    pub fn new(cfg: FtileCfg, core: Core) -> Result<FtileCore, String> {
        let c = &cfg.core;
        let mut ck = CheckCfg::new(cfg.mode);
        ck.bars = c.bars.iter().enumerate().fold(0u8, |m, (i, b)| if b.size != 0 { m | 1 << i } else { m });
        ck.funcs = 1;
        ck.port = cfg.port;
        ck.lanes = c.link_width as u8;
        // Completion buffer of the port (guide Tbl 59): Port 0 1144, Port 1 572, Ports 2 and 3 286 header credits
        ck.cpl_hdr_depth = match cfg.port {
            0 => 1144,
            1 => 572,
            _ => 286,
        };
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
        ck.credit_slack = [16, 1024];
        // the root-complex engine advertises finite Completion credits to the endpoint (a property of the partner, not of the IP)
        ck.infinite_cpl = false;
        let mut p = FtileCore {
            br: Bridge::new(c, core)?,
            check: cfg.check.then(|| Checker::new(ck)),
            tx_unpack: ftile_axis::Unpacker::for_mode(cfg.mode, true),
            packer: Packer::new(cfg.mode),
            cdts: CdtsModel::default(),
            cyc: 0,
            rx_hist: VecDeque::new(),
            last: FtileOut::idle(cfg.mode),
            dl_obs: (0, 0, 0),
            release: None,
            violations: 0,
            tx_tlps: 0,
            rx_tlps: 0,
            vf_flrs: 0,
            cii: None,
            finished: false,
            cfg,
        };
        if p.cfg.cii {
            p.cii = Some(CiiPort::new(p.br.core().host_mail().clone(), p.br.fm.clone()));
        }
        p.br.trace = p.cfg.trace;
        p.br.dsn = p.cfg.dsn;
        p.br.tag = "FTILE-TRACE";
        Ok(p)
    }

    pub fn core(&self) -> &Core {
        self.br.core()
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

    /// DW at byte offset `byte` of the configuration space of PF `f`.
    fn pf_word(&self, f: usize, byte: u32) -> u32 {
        match (f, self.br.core().multi_fn()) {
            (0, _) | (_, None) => self.br.core().cfg_word(byte),
            (f, Some(m)) => m.borrow().pf_word(f, byte),
        }
    }

    /// `tl_cfg_ctl_o` for address `add` of PF `func` (guide Tbl 74), from the PF's configuration space and the link state.
    fn tl_value(&self, add: u8, func: usize, o: &Outputs) -> u16 {
        let w = |byte| self.pf_word(func, byte);
        let (msix_en, msix_mask) = if func == 0 { (o.msix_enable, o.msix_mask) } else { (w(MSIX_CAP) >> 31 != 0, w(MSIX_CAP) >> 30 & 1 != 0) };
        let cmd = w(0x04);
        let devctl = w(0x68);
        let msi = w(0x48);
        let bit = |v: u32, i: u32| u16::from(v >> i & 1 != 0);
        match add {
            0x00 => {
                bit(cmd, 1) << 15 | bit(cmd, 6) << 13 | bit(cmd, 8) << 12 | bit(devctl, 2) << 11 | bit(devctl, 1) << 10 | bit(devctl, 0) << 9
                    | bit(devctl, 3) << 8 | bit(cmd, 2) << 7 | bit(devctl, 8) << 6 | ((devctl >> 12 & 7) as u16) << 3 | (devctl >> 5 & 7) as u16
            }
            0x01 => bit(devctl, 11) << 14 | bit(devctl, 4) << 13 | (self.br.core().cpl_id() >> 3 & 0x1f) << 8 | (o.bus_number as u16),
            0x02 => bit(cmd, 10) << 13 | bit(w(0x60 + 0x10), 3) << 14,
            0x05 => (1u16 << o.speed.min(3)) << 12,
            0x06 => w(0x4c) as u16,
            0x07 => (w(0x4c) >> 16) as u16,
            0x08 => w(0x50) as u16,
            0x09 => (w(0x50) >> 16) as u16,
            0x0c => {
                bit(msi, 16) | bit(msi, 23) << 1 | ((msi >> 20 & 7) as u16) << 2 | u16::from(msix_en) << 5 | u16::from(msix_mask) << 6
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

    fn violation(&mut self, v: &ftile_axis::check::Violation, log: &mut Vec<String>) -> Option<String> {
        self.violations += 1;
        log.push(format!("FTILE-CHK: {v}"));
        (!(v.inferred && self.cfg.infer_warn)).then(|| format!("FTILE-CHK {}", v.rule))
    }

    /// One `coreclkout_hip` edge.
    pub fn tick(&mut self, i: &FtileIn) -> FtileOut {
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
                tag10_en: l.tag10_en & 1 != 0,
                err_valid: i.app_err_valid,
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
                bp_arrivals: Vec::new(),
                serr: false,
                bp_status: 0,
                rc_wr: None,
                rp_sec_bus: 0,
                rp_mem_base: 0,
                rp_mem_limit: 0,
                irq_src: 0,
                rc_write: false,
                rc_wait: false,
                tx_par_bad: i.tx_par_bad && l.link_up,
                rx_par_err: i.rx_par_err,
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
                log.push(trace_line("FTILE-TRACE", self.br.cyc, "TX app", &t, &[]));
            }
            if t.err {
                log.push("ptile: a TLP with tx_st_err_i was nullified".to_string());
                continue;
            }
            if let Err(e) = self.br.queue_tx(&t, &mut log) {
                fatal.get_or_insert(format!("ptile: cannot send TLP {:08x?}: {e}", t.hdr));
            }
        }
        // ---- the inner core: handshakes, FLR, one edge
        let flr_in = FlrIn { pf: i.flr_completed_pf, vf: i.flr_completed_vf.then_some((i.flr_completed_pf_num, i.flr_completed_vf_num)) };
        let st = self.br.step_ex(i.sys_reset_n, i.app_int & 1 != 0, flr_in, self.packer.pending_slots(), &mut log, &mut fatal);
        let o = st.out;
        let (flr_pf, flr_vf) = (st.flr_pf, st.flr_vf);
        self.vf_flrs += u64::from(flr_vf.is_some());
        let backlog = st.backlog;
        for t in st.rx {
            self.rx_tlps += 1;
            self.packer.push(&t);
        }
        // ---- RX: segments, throttled by the application's ready 'rx_lat' cycles ago
        self.rx_hist.push_front(i.rx_ready);
        self.rx_hist.truncate(32);
        let lat = self.cfg.rx_lat.min(27) as usize;
        let allowed = self.rx_hist.get(lat.saturating_sub(1)).copied().unwrap_or(false) && o.lnk_up;
        let rx = self.packer.pop(if allowed { mode.segs() } else { 0 });
        // ---- TX ready, credits, configuration output, status
        let (period, low) = self.cfg.tx_stall;
        let stalled = period != 0 && (self.cyc % u64::from(period)) < u64::from(low);
        let tx_ready = o.lnk_up && backlog < self.cfg.tx_backlog && !stalled;
        self.cdts.set_engine(self.br.core().tx_fc());
        let (cdts_limit, cdts_idx) = self.cdts.step();
        // the configuration intercept interface
        let cii_out = match self.cii.as_mut() {
            Some(c) => c.tick(i.cii_halt, i.cii_override_en, i.cii_override_din),
            None => CiiOut::default(),
        };
        // tl_cfg: every address 0x00..0x1d of one PF, then the next PF (rule FT-CF-01)
        let npf = self.pfs() as u64;
        let sweep = self.cyc % (0x1e * npf);
        let (tl_add, tl_func) = ((sweep % 0x1e) as u8, (sweep / 0x1e) as u8);
        let tl_ctl = self.tl_value(tl_add, usize::from(tl_func), &o);
        let obs = ((self.br.core().cfg_word(0x68) >> 5 & 7) as u8, o.speed, o.neg_width);
        let dl_timer_update = obs != self.dl_obs;
        self.dl_obs = obs;
        let mut dstate = 0u32;
        let mut tag10 = 0u8;
        for f in 0..self.pfs() {
            let d = self.pf_word(f, 0x44) & 3;
            dstate |= (1u32 << d) << (4 * f);
            tag10 |= ((self.pf_word(f, 0x60 + 0x28) >> 12 & 1) as u8) << f;
        }
        if i.sys_reset_n {
            self.release.get_or_insert(self.cyc);
        } else {
            self.release = None;
        }
        let reset_status_n = self.release.is_some_and(|r| self.cyc - r >= 8);
        let mut res = FtileOut {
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
            tl_func,
            dl_timer_update,
            pm_state: 0,
            pm_dstate: dstate,
            flr_rcvd_pf: flr_pf,
            flr_rcvd_vf: flr_vf.is_some(),
            flr_rcvd_pf_num: flr_vf.map_or(0, |v| v.0),
            flr_rcvd_vf_num: flr_vf.map_or(0, |v| v.1),
            tag10_en: tag10,
            cii: cii_out,
            rc_data: 0,
            rc_valid: false,
            rc_wait: false,
            int_status: false,
            serr: false,
            bp_status: 0,
            log,
            done: o.done,
            fatal,
        };
        // ---- end of run: the checker's final pass and the summary line
        if res.done.is_some() && !self.finished {
            self.finished = true;
            if self.br.wide_tags + self.br.prefixes != 0 {
                res.log.push(format!("FTILE: bridge: {} request(s) with 10-bit tags (T9/T8 stripped and restored on the completions), {} TLP(s) with a prefix (prefix dropped)", self.br.wide_tags, self.br.prefixes));
            }
            if self.br.fm.is_multi() {
                res.log.push(format!(
                    "FTILE: SR-IOV: {} VF FLR notification(s), {} TLP(s) of functions in FLR dropped, {} request(s) answered Unsupported Request",
                    self.vf_flrs, self.br.flr_dropped, self.br.flr_ur
                ));
            }
            if let Some(c) = &self.cii {
                res.log.push(format!("FTILE: CII: {} configuration request(s) shown to the application, {} data override(s), {} cycle(s) held by cii_halt_i", c.requests, c.overrides, c.halted));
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
                    "FTILE-CHK: {} ({} cycles, {} rules, {} violation(s), {} TLPs from the application, {} to it)",
                    if n == 0 { "PASS" } else { "FAIL" },
                    self.cyc,
                    ftile_axis::check::RULES.len(),
                    n,
                    self.tx_tlps,
                    self.rx_tlps
                ));
                if n != 0 {
                    res.fatal.get_or_insert("FTILE-CHK: violations".to_string());
                }
            }
        }
        if self.cfg.trace {
            if res.flr_rcvd_pf != self.last.flr_rcvd_pf {
                res.log.push(format!("FTILE-TRACE: cyc {} flr_rcvd_pf_o -> {}", self.cyc, res.flr_rcvd_pf));
            }
            if i.flr_completed_pf != 0 {
                res.log.push(format!("FTILE-TRACE: cyc {} flr_completed_pf_i = {:#x}", self.cyc, i.flr_completed_pf));
            }
            for (s, g) in res.rx.0.iter().enumerate() {
                if g.valid && g.sop {
                    res.log.push(format!("FTILE-TRACE: cyc {} rx_st seg {s} sop hdr {:08x?}", self.cyc, g.hdr));
                }
            }
        }
        self.last = res.clone();
        res
    }
}
