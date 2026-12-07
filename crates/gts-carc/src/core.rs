// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The GTS AXI Streaming IP shell core, independent of any simulator: one [`GtsCore::tick`] per `p0_axi_st_clk` rising edge. Inside, the pcie4 transaction core (through
//! `ptile_carc::bridge::Bridge`, shared with the P-tile / R-tile / F-tile shells) runs behind the PG213 streams, which this layer converts to and from the AXI4-Stream interface of
//! `docs/ref/intel_gts_ports.md`: the TLPs as a 32-byte header plus payload stream (`gts_axis::pack`), the transmit flow control credit interface, the FLR received / completion
//! interfaces, the AXI4-Lite CSR responder serving the PF 0 configuration space, the status and the reset handshake outputs.
//!
//! The checker (`gts-axis`, rules `docs/ref/intel_gts_rules.md`) runs on every edge when enabled; its first violation stops the run with the rule ID.

use gts_axis::check::{csr_in_map, Axi, CheckCfg, Checker, Csr, Sample};
use gts_axis::credit::CdtsModel;
use gts_axis::{pack, Beat, Side, Tlp, Unpacker};
use pcie4_carc::cfg::CoreCfg;
use pcie4_carc::core::{Core, Outputs};
use ptile_carc::bridge::{trace_line, Bridge, FlrIn};
use std::collections::VecDeque;

/// Cycles from an accepted CSR read to `rvalid` `[I]` (the guide gives no latency).
pub const CSR_LATENCY: u32 = 3;
/// Cycles a reset input is low before its acknowledgement asserts, and the acknowledgement stays low after the reset is released `[I]`.
pub const RST_ACK: u32 = 3;

#[derive(Clone, Debug)]
pub struct GtsCfg {
    pub core: CoreCfg,
    /// Bytes per beat of the AXI4-Stream interface (`a/8`).
    pub abytes: usize,
    /// TX backpressure injection: `(period, low)`: `tready` low for `low` cycles of every `period` (0 = never).
    pub tx_stall: (u32, u32),
    /// RX backpressure the model applies to itself: `valid` is low for `low` cycles of every `period` (jitter on the IP's own output).
    pub rx_gap: (u32, u32),
    pub check: bool,
    pub infer_warn: bool,
    pub tx_backlog: usize,
    pub trace: bool,
    pub dsn: u64,
    /// `+GTS_FLR_LIMIT=<cycles>`: the checker's bound for an FLR completion (GT-FL-03).
    pub flr_limit: Option<u64>,
    pub link_gen: u8,
}

impl GtsCfg {
    pub fn new(mut core: CoreCfg, abytes: usize) -> GtsCfg {
        core.tag10_req = false;
        GtsCfg { core, abytes, tx_stall: (0, 0), rx_gap: (0, 0), check: false, infer_warn: false, tx_backlog: 48, trace: false, dsn: 0, flr_limit: None, link_gen: 4 }
    }
}

/// What the application (and the testbench's reset controller) drives at one edge.
#[derive(Clone, Debug, Default)]
pub struct GtsIn {
    pub sys_reset_n: bool,
    pub perst_n: bool,
    pub ninit_done: bool,
    pub cold_rst_n: bool,
    pub warm_rst_n: bool,
    pub syspll_locked: bool,
    pub rx_ready: bool,
    pub tx_valid: bool,
    pub tx_beat: Beat,
    pub flr_cmpl_valid: bool,
    pub flr_cmpl_data: u32,
    pub csr: Csr,
    pub csr_wdata: u32,
    pub x_tx: bool,
    pub x_rx: bool,
}

#[derive(Clone, Debug, Default)]
pub struct GtsOut {
    pub rx_valid: bool,
    pub rx_beat: Beat,
    pub tx_ready: bool,
    pub crdt_valid: bool,
    pub crdt_data: u32,
    pub flr_rcvd_valid: bool,
    pub flr_rcvd_data: u32,
    pub flr_cmpl_ready: bool,
    pub csr: Csr,
    /// The control shadow interface (guide 6.6): one cycle with the new field values when a monitored configuration field of PF 0 changed.
    pub shadow_valid: bool,
    pub shadow_data: u64,
    pub link_up: bool,
    pub dl_up: bool,
    pub ltssm: u8,
    pub reset_status_n: bool,
    pub cold_ack_n: bool,
    pub warm_ack_n: bool,
    pub rst_rdy: bool,
    pub log: Vec<String>,
    pub done: Option<bool>,
    pub fatal: Option<String>,
}

pub struct GtsCore {
    cfg: GtsCfg,
    br: Bridge,
    check: Option<Checker>,
    last: GtsOut,
    cyc: u64,
    tx_un: Unpacker,
    rxq: VecDeque<(Tlp, Side)>,
    rx_beats: VecDeque<Beat>,
    cdts: CdtsModel,
    crdt_last: [Option<u32>; 6],
    crdt_next: usize,
    rd_pending: Option<(u32, u32)>,
    rd_latency: u32,
    wr_aw: Option<u32>,
    wr_w: bool,
    release: Option<u64>,
    cold_low: u32,
    warm_low: u32,
    cold_hold: u32,
    warm_hold: u32,
    flr_prev: u8,
    /// Cycles after an FLR during which the application may still act on the configuration it had before the reset (Max Payload / Read Request Size are not checked).
    flr_hold: u32,
    shadow_last: Option<u64>,
    tx_tlps: u64,
    rx_tlps: u64,
    violations: u64,
    finished: bool,
}

impl GtsCore {
    pub fn new(cfg: GtsCfg, core: Core) -> Result<GtsCore, String> {
        let mut br = Bridge::new(&cfg.core, core)?;
        br.trace = cfg.trace;
        br.dsn = cfg.dsn;
        br.tag = "GTS-TRACE";
        let check = cfg.check.then(|| {
            let mut ck = CheckCfg::new(cfg.abytes);
            ck.bars = cfg.core.bars.iter().enumerate().fold(0u8, |m, (i, b)| if b.size != 0 { m | 1 << i } else { m });
            if let Some(l) = cfg.flr_limit {
                ck.flr_limit = l;
            }
            Checker::new(ck)
        });
        Ok(GtsCore {
            cfg,
            br,
            check,
            last: GtsOut { cold_ack_n: true, warm_ack_n: true, ..Default::default() },
            cyc: 0,
            tx_un: Unpacker::new(),
            rxq: VecDeque::new(),
            rx_beats: VecDeque::new(),
            cdts: CdtsModel::default(),
            crdt_last: [None; 6],
            crdt_next: 0,
            rd_pending: None,
            rd_latency: 0,
            wr_aw: None,
            wr_w: false,
            release: None,
            cold_low: 0,
            warm_low: 0,
            cold_hold: 0,
            warm_hold: 0,
            flr_prev: 0,
            flr_hold: 0,
            shadow_last: None,
            tx_tlps: 0,
            rx_tlps: 0,
            violations: 0,
            finished: false,
        })
    }

    pub fn core(&self) -> &Core {
        self.br.core()
    }

    fn ltssm_map(o: &Outputs) -> u8 {
        if o.lnk_up {
            return 0x11;
        }
        match o.phy_link_status {
            0 => 0x00,
            1 => 0x01,
            _ => 0x04,
        }
    }

    /// The configuration the checker holds the application to (Device Control of PF 0).
    fn mps_mrrs(&self) -> (usize, usize) {
        let dc = self.br.core().cfg_word(0x68);
        (128usize << (dc >> 5 & 7).min(5), 128usize << (dc >> 12 & 7).min(5))
    }

    /// A read of the CSR address space (Tbl 89): PF 0 configuration space from 0x8_0000, every other register of the map reads 0.
    fn csr_read(&self, addr: u32) -> (u32, u8) {
        if !csr_in_map(addr) {
            return (0, 3);
        }
        if (0x8_0000..0x8_1000).contains(&addr) {
            return (self.gts_cfg_word(addr & 0xffc), 0);
        }
        (0, 0)
    }

    /// The PF 0 configuration space in the guide's layout (Tbl 90): the header at 0x00, Power Management 0x40, MSI 0x50, PCI Express capability 0x70, MSI-X 0xB0; the inner core keeps them at
    /// 0x40 / 0x48 / 0x60 / 0xA0, so the words are moved and the capability pointers (the header's 0x34 and the next-pointer byte of each capability) follow. The extended space (AER 0x100,
    /// virtual channel, DSN) is not modelled and reads 0.
    fn gts_cfg_word(&self, off: u32) -> u32 {
        let w = |b: u32| self.br.core().cfg_word(b);
        let xl = |p: u32| match p {
            0x40 => 0x40,
            0x48 => 0x50,
            0x60 => 0x70,
            0xa0 => 0xb0,
            x => x,
        };
        let cap = |inner: u32| (w(inner) & !0xff00) | xl(w(inner) >> 8 & 0xff) << 8;
        match off {
            0x34 => xl(w(0x34) & 0xff),
            0x00..=0x3c => w(off),
            0x40 => cap(0x40),
            0x44 => w(0x44),
            0x50 => cap(0x48),
            0x54..=0x64 => w(off - 8),
            0x70 => cap(0x60),
            0x74..=0xa0 => w(off - 0x10),
            0xb0 => cap(0xa0),
            0xb4..=0xb8 => w(off - 0x10),
            _ => 0,
        }
    }

    fn violation(&mut self, v: &gts_axis::check::Violation, log: &mut Vec<String>) -> Option<String> {
        self.violations += 1;
        log.push(format!("GTS-CHK: {v}"));
        (!(v.inferred && self.cfg.infer_warn)).then(|| format!("GTS-CHK {}", v.rule))
    }

    /// One `p0_axi_st_clk` edge.
    pub fn tick(&mut self, i: &GtsIn) -> GtsOut {
        self.cyc += 1;
        let mut log: Vec<String> = Vec::new();
        let mut fatal: Option<String> = None;
        self.flr_hold = self.flr_hold.saturating_sub(1);
        let abytes = self.cfg.abytes;
        let l = self.last.clone();
        // ---- the checker on what is on the wires now
        if self.check.is_some() {
            let (mps, mrrs) = self.mps_mrrs();
            let mut csr = i.csr.clone();
            csr.awready = l.csr.awready;
            csr.wready = l.csr.wready;
            csr.bvalid = l.csr.bvalid;
            csr.bresp = l.csr.bresp;
            csr.arready = l.csr.arready;
            csr.rvalid = l.csr.rvalid;
            csr.rdata = l.csr.rdata;
            csr.rresp = l.csr.rresp;
            let s = Sample {
                rx: Axi { valid: l.rx_valid, ready: i.rx_ready, beat: l.rx_beat.clone() },
                tx: Axi { valid: i.tx_valid, ready: l.tx_ready, beat: i.tx_beat.clone() },
                x_rx: i.x_rx && l.link_up,
                x_tx: i.x_tx && l.link_up,
                crdt_valid: l.crdt_valid,
                crdt_data: l.crdt_data,
                link_up: l.link_up,
                dl_up: l.dl_up,
                ltssm: l.ltssm,
                reset_status_n: l.reset_status_n,
                perst_n: i.perst_n,
                ninit_done: i.ninit_done,
                cold_rst_n: i.cold_rst_n,
                cold_ack_n: l.cold_ack_n,
                warm_rst_n: i.warm_rst_n,
                warm_ack_n: l.warm_ack_n,
                syspll_locked: i.syspll_locked,
                flr_rcvd_valid: l.flr_rcvd_valid,
                flr_rcvd_data: l.flr_rcvd_data,
                flr_cmpl_valid: i.flr_cmpl_valid,
                flr_cmpl_data: i.flr_cmpl_data,
                flr_cmpl_ready: l.flr_cmpl_ready,
                csr,
                mps: (self.flr_hold == 0).then_some(mps),
                mrrs: (self.flr_hold == 0).then_some(mrrs),
                shadow_valid: l.shadow_valid,
                shadow_data: l.shadow_data,
            };
            let ck = self.check.as_mut().expect("checker");
            ck.edge(&s);
            for v in ck.take() {
                if let Some(f) = self.violation(&v, &mut log) {
                    fatal.get_or_insert(f);
                }
            }
        }
        // ---- TX: a beat the application drove while tready was high is accepted
        if i.tx_valid && l.tx_ready && let Some((mut t, side)) = self.tx_un.push(&i.tx_beat) {
            self.tx_tlps += 1;
            if self.cfg.trace {
                log.push(trace_line("GTS-TRACE", self.br.cyc, "TX app", &t, &[]));
            }
            // the function of the requester / completer ID field: the inner core takes it from `hdr[1][31:16]` as the Intel shells (`{vf, vf_active, pf}`)
            let id = u32::from(side.vf) << 4 | u32::from(side.vf_active) << 3 | u32::from(side.pf);
            t.hdr[1] = t.hdr[1] & 0xffff | id << 16;
            if let Err(e) = self.br.queue_tx(&t, &mut log) {
                fatal.get_or_insert(format!("gts: cannot send TLP {:08x?}: {e}", t.hdr));
            }
        } else if i.tx_valid && l.tx_ready {
            // (a beat of a TLP that is not complete yet)
        }
        // ---- FLR completion: accepted in the cycle it is valid (flrcmpl_tready high)
        let flr_in = if i.flr_cmpl_valid {
            let d = i.flr_cmpl_data;
            let (pf, vf, isvf) = ((d & 7) as u8, (d >> 3 & 0x7ff) as u16, d >> 14 & 1 != 0);
            FlrIn { pf: if isvf { 0 } else { 1 << pf }, vf: isvf.then_some((pf, vf)) }
        } else {
            FlrIn::default()
        };
        // ---- the inner core
        let st = self.br.step_ex(i.sys_reset_n, false, flr_in, 0, &mut log, &mut fatal);
        let o = st.out;
        self.rx_tlps += st.rx.len() as u64;
        for t in st.rx {
            if self.cfg.trace {
                log.push(trace_line("GTS-TRACE", self.br.cyc, "RX app", &t, &[]));
            }
            let side = Side { prefix: 0, prefix_present: false, pf: t.func & 7, vf: t.vf_num & 0x7ff, vf_active: t.vf_active, bar: t.bar & 0xf, slot: 0 };
            self.rxq.push_back((t, side));
        }
        // ---- RX channel: a beat that was presented and accepted (tready high at this edge) is gone; the next one is presented until accepted
        if l.rx_valid && i.rx_ready {
            self.rx_beats.pop_front();
        }
        if self.rx_beats.is_empty() && let Some((t, side)) = self.rxq.pop_front() {
            self.rx_beats = pack(&t, &side, abytes).into();
        }
        let gap = self.cfg.rx_gap.0 != 0 && self.cyc % u64::from(self.cfg.rx_gap.0) < u64::from(self.cfg.rx_gap.1);
        let rx_valid = o.lnk_up && !self.rx_beats.is_empty() && (l.rx_valid || !gap);
        let rx_beat = if rx_valid { self.rx_beats.front().cloned().unwrap_or_default() } else { Beat { tdata: vec![0; abytes], tkeep: 0, tlast: false } };
        // ---- TX ready, credits
        self.cdts.set_engine(self.br.core().tx_fc());
        let mut crdt_valid = false;
        let mut crdt_data = 0;
        if o.lnk_up {
            // one category per cycle, in TDM order; an update only when the limit has increased since the last one
            for _ in 0..6 {
                let k = self.crdt_next;
                self.crdt_next = (self.crdt_next + 1) % 6;
                let v = self.cdts.value(k);
                if self.crdt_last[k] != Some(v) {
                    self.crdt_last[k] = Some(v);
                    crdt_valid = true;
                    crdt_data = u32::from(gts_axis::credit::TDM_IDX[k]) << 16 | v;
                    break;
                }
            }
        } else {
            self.crdt_last = [None; 6];
        }
        let stalled = self.cfg.tx_stall.0 != 0 && self.cyc % u64::from(self.cfg.tx_stall.0) < u64::from(self.cfg.tx_stall.1);
        let all_credits = self.crdt_last.iter().all(|c| c.is_some()) && !crdt_valid;
        let tx_ready = o.lnk_up && all_credits && st.backlog < self.cfg.tx_backlog && !stalled;
        // ---- FLR received: one-cycle pulses
        let (mut flr_rcvd_valid, mut flr_rcvd_data) = (false, 0u32);
        let rising = st.flr_pf & !self.flr_prev;
        self.flr_prev = st.flr_pf;
        if rising != 0 {
            flr_rcvd_valid = true;
            self.flr_hold = 24;
            flr_rcvd_data = u32::from(rising.trailing_zeros() as u8);
        } else if let Some((pf, vf)) = st.flr_vf {
            flr_rcvd_valid = true;
            flr_rcvd_data = u32::from(pf & 7) | u32::from(vf & 0x7ff) << 3 | 1 << 14;
        }
        // ---- CSR responder (AXI4-Lite)
        let mut csr = Csr::default();
        if l.csr.rvalid && i.csr.rready {
            self.rd_pending = None;
        }
        if l.csr.bvalid && i.csr.bready {
            self.wr_aw = None;
            self.wr_w = false;
        }
        if self.rd_pending.is_none() && i.csr.arvalid && !l.csr.rvalid && !l.csr.arready {
            csr.arready = true;
            let (d, r) = self.csr_read(i.csr.araddr);
            self.rd_pending = Some((d, u32::from(r)));
            self.rd_latency = CSR_LATENCY;
        } else if let Some((d, r)) = self.rd_pending {
            if self.rd_latency > 0 {
                self.rd_latency -= 1;
            }
            if self.rd_latency == 0 {
                csr.rvalid = true;
                csr.rdata = d;
                csr.rresp = r as u8;
            }
        }
        if l.csr.rvalid && !i.csr.rready {
            csr.rvalid = true;
            csr.rdata = l.csr.rdata;
            csr.rresp = l.csr.rresp;
        }
        if self.wr_aw.is_none() && i.csr.awvalid && !l.csr.awready {
            csr.awready = true;
            self.wr_aw = Some(i.csr.awaddr);
        }
        if !self.wr_w && i.csr.wvalid && !l.csr.wready {
            csr.wready = true;
            self.wr_w = true;
        }
        if self.wr_aw.is_some() && self.wr_w && !l.csr.awready && !l.csr.wready {
            csr.bvalid = true;
            csr.bresp = if csr_in_map(self.wr_aw.unwrap_or(0)) { 0 } else { 3 };
        }
        if l.csr.bvalid && !i.csr.bready {
            csr.bvalid = true;
            csr.bresp = l.csr.bresp;
        }
        // ---- control shadow: the monitored fields of PF 0 (Tbl 74 [39:20]) as the configuration space has them now; the reset values are the baseline, a pulse (while the link is reported up) when
        // they differ from the last report: a change made before the link-up report is told at the first edge after it
        let (mut shadow_valid, mut shadow_data) = (false, 0u64);
        let w = |b: u32| u64::from(self.br.core().cfg_word(b));
        let (cmd, dc, dc2, msi, msix) = (w(0x04), w(0x68), w(0x88), w(0x48), w(0xa0));
        let fields = (cmd >> 2 & 1) << 20 | (msix >> 30 & 1) << 21 | (msix >> 31 & 1) << 22 | (cmd >> 1 & 1) << 23 | (msi >> 16 & 1) << 27 | (msi >> 24 & 1) << 28 | (dc >> 8 & 1) << 29
            | (dc2 >> 12 & 1) << 30 | (dc >> 5 & 7) << 32 | (dc >> 12 & 7) << 35;
        if self.shadow_last.is_none() {
            self.shadow_last = Some(fields);
        } else if o.lnk_up && self.shadow_last != Some(fields) {
            shadow_valid = true;
            shadow_data = fields;
            self.shadow_last = Some(fields);
        }
        // ---- resets: the acknowledgements (active low) follow the resets
        self.cold_low = if i.cold_rst_n { 0 } else { self.cold_low + 1 };
        self.warm_low = if i.warm_rst_n { 0 } else { self.warm_low + 1 };
        if self.cold_low >= RST_ACK {
            self.cold_hold = RST_ACK;
        } else {
            self.cold_hold = self.cold_hold.saturating_sub(1);
        }
        if self.warm_low >= RST_ACK {
            self.warm_hold = RST_ACK;
        } else {
            self.warm_hold = self.warm_hold.saturating_sub(1);
        }
        let cold_ack_n = !(self.cold_low >= RST_ACK || self.cold_hold > 0);
        let warm_ack_n = !(self.warm_low >= RST_ACK || self.warm_hold > 0);
        if i.sys_reset_n {
            self.release.get_or_insert(self.cyc);
        } else {
            self.release = None;
        }
        let reset_status_n = self.release.is_some_and(|r| self.cyc - r >= 8);
        let mut res = GtsOut {
            rx_valid,
            rx_beat,
            tx_ready,
            crdt_valid,
            crdt_data,
            flr_rcvd_valid,
            flr_rcvd_data,
            flr_cmpl_ready: true,
            csr,
            shadow_valid,
            shadow_data,
            link_up: o.lnk_up,
            dl_up: o.lnk_up,
            ltssm: Self::ltssm_map(&o),
            reset_status_n,
            cold_ack_n,
            warm_ack_n,
            rst_rdy: true,
            log,
            done: o.done,
            fatal,
        };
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
                let line = format!("GTS-CHK: {} ({} cycles, {} rules, {} violation(s), {} TLPs from the application, {} to it)", if self.violations == 0 { "PASS" } else { "FAIL" }, self.cyc, gts_axis::check::RULES.len(), self.violations, self.tx_tlps, self.rx_tlps);
                res.log.push(line);
                if self.violations > 0 {
                    res.fatal.get_or_insert("GTS-CHK: violations".to_string());
                }
            }
        }
        self.last = res.clone();
        res
    }
}
