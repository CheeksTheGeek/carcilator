// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DFI 6.0.1 PHY models of `crates/dfi-phy` (DRAM pin waveform to the device model inside) with the generic DFI protocol checker of `crates/dfi`
//! as a Carcilator foreign module (docs/design/dfi.md, "Carcilator E2E").
//!
//! `rtl/dfi_ref/dfi_phy_shell.sv` declares `(* carc_foreign = "dfi_phy_carc::DfiPhy", carc_clock = "clk" *) module dfi_phy_core`: the DFI side faces an SV
//! controller, the DRAM side is inside (the device model is driven at the pins by the Rust PHY, and its own checker runs there). The model is CLOCKED on the
//! DFI clock: the inputs it reads at an edge are the controller's values of the DFI clock that just ended, the outputs it sets appear in the next DFI clock
//! (nonblocking, as a PHY with registered outputs). The generic checker watches the wire: at every edge it gets the controller values sampled now and the
//! PHY outputs that were on the wire during the same clock (the ones the previous evaluation set). The link it is configured with therefore carries
//! `tphy_rdlat` plus one DFI clock (defined here: the registered output stage; docs/design/dfi.md).
//!
//! Parameters: `MEM` (0 DDR5, 1 LPDDR5, 2 LPDDR6, 3 LPDDR4 (`RC` the ratio 1 / 2, `GRADE` the rate in Mbps, `DENSITY_GB`, `TCK_PS`; DFI 4.0 / 5.2); `RC` / `RD` the command / data ratio), `MRA` (the mode register whose value is reported at the end), `WIDTH` (device width 4 / 8 / 16), `DENSITY_GB`, `GRADE`, `BIN` (character code), `TCK_PS` / `ORG` (LPDDR5: CK period, 0 = the PHY default of 1250 ps and the ratio's bank architecture; `GRADE` 5500 / 6400; `ORG` 1 BG, 2 16B, 3 8B), `DW` (bits of one data phase of
//! `dfi_wrdata` / `dfi_rddata`: two beats of 16 bits for DDR5 = 32). Plusargs: `+DFIPHY_QUIET`, `+DFIPHY_STRICT` (the first DFI violation is fatal).
//! Output lines: `DFIPHY VIOLATION [inst] <rule> ...`, `DFIPHY RULE-COUNT [inst] <rule>: n`, `DFIPHY DEVICE-VIOLATION [inst] ...`,
//! `DFIPHY DEVICE-RULE-COUNT [inst] <rule>: n`, `DFIPHY STATS [inst] commands N writes N reads N`, `DFIPHY MR [inst] <n> = 0x..`, and from the last instance
//! `DFI VIOLATIONS: n`, `DFI DEVICE VIOLATIONS: n`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use ddr5::{Config, Width};
use dfi::{Checker, MAXP, McCycle};
use dfi_phy::ddr5::Ddr5Phy;
use dfi_phy::lpddr4::Lpddr4Phy;
use dfi_phy::lpddr5::Lpddr5Phy;
use dfi_phy::lpddr6::Lpddr6Phy;
use dfi_phy::{DfiIn, DfiOut, DfiPhyModel};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE: AtomicU64 = AtomicU64::new(0);
static TOTAL_DFI: AtomicU64 = AtomicU64::new(0);
static TOTAL_DEV: AtomicU64 = AtomicU64::new(0);

const PRINT_PER_RULE: u64 = 3;
/// Phases the ports carry (the largest ratio of the supported links is 1:4).
const NP: usize = 4;

/// Port indices of the DFI side.
struct Ports {
    init_start: usize,
    reset_n: usize,
    cke: usize,
    cmd_ratio: usize,
    data_ratio: usize,
    cs: usize,
    cmdaddr: usize,
    wrdata_en: usize,
    wrdata_cs: usize,
    rddata_en: usize,
    rddata_cs: usize,
    wck_en: usize,
    wck_cs: usize,
    wck_toggle: usize,
    wrdata: usize,
    ctrlupd_req: usize,
    phyupd_ack: usize,
    lp_ctrl_req: usize,
    lp_ctrl_wakeup: usize,
    lp_data_req: usize,
    lp_data_wakeup: usize,
    phyupd_go: usize,
    init_complete: usize,
    rddata_valid: usize,
    rddata: usize,
    ctrlupd_ack: usize,
    phyupd_req: usize,
    lp_ctrl_ack: usize,
    lp_data_ack: usize,
}

pub struct DfiPhy {
    phy: Box<dyn DfiPhyModel + Send>,
    chk: Checker,
    p: Ports,
    dw: usize,
    mra: u8,
    name: String,
    quiet: bool,
    strict: bool,
    prev: DfiOut,
    go_prev: bool,
    printed: std::collections::BTreeMap<String, u64>,
    count: std::collections::BTreeMap<String, u64>,
    dev_printed: usize,
    dfi_viol: u64,
    finished: bool,
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("dfi_phy: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("dfi_phy: instance {} has no output port `{n}`", init.instance))
}

/// `n` bits (at most 64) of input `i` from bit `lo`; unknown bits read as 0.
fn bits(io: &Io<'_>, i: usize, lo: usize, n: usize) -> u64 {
    let b = io.input(i);
    let (v, u) = (b.val_plane(), b.unk_plane());
    let mut r = 0u64;
    for k in 0..n {
        let bit = lo + k;
        let (w, o) = (bit / 64, bit % 64);
        let val = v.get(w).copied().unwrap_or(0) >> o & 1;
        let unk = u.get(w).copied().unwrap_or(0) >> o & 1;
        r |= (val & !unk & 1) << k;
    }
    r
}

fn bit(io: &Io<'_>, i: usize) -> bool {
    bits(io, i, 0, 1) == 1
}

impl Foreign for DfiPhy {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let mem = init.param_int("MEM").unwrap_or(0);
        let phy: Box<dyn DfiPhyModel + Send> = match mem {
            0 => {
                let width = match init.param_int("WIDTH").unwrap_or(8) {
                    4 => Width::X4,
                    8 => Width::X8,
                    16 => Width::X16,
                    w => panic!("dfi_phy: {inst}: WIDTH {w} (want 4, 8 or 16)"),
                };
                let cfg = Config::new(width, init.param_int("DENSITY_GB").unwrap_or(16) as u32, init.param_int("GRADE").unwrap_or(4800) as u32, init.param_int("BIN").unwrap_or('B' as i64) as u8 as char)
                    .unwrap_or_else(|e| panic!("dfi_phy: {inst}: {e:?}"));
                Box::new(Ddr5Phy::new(cfg))
            }
            1 => {
                let (rc, rd) = (init.param_int("RC").unwrap_or(1) as usize, init.param_int("RD").unwrap_or(4) as usize);
                let tck = init.param_int("TCK_PS").unwrap_or(0);
                if tck == 0 {
                    Box::new(Lpddr5Phy::new(rc, rd))
                } else {
                    // `ORG`: 0 = the default of the ratio, 1 = BG, 2 = 16B, 3 = 8B
                    let org = match init.param_int("ORG").unwrap_or(0) {
                        0 => None,
                        1 => Some(lpddr5::Org::Bg),
                        2 => Some(lpddr5::Org::B16),
                        3 => Some(lpddr5::Org::B8),
                        o => panic!("dfi_phy: {inst}: ORG {o} (want 0..3)"),
                    };
                    Box::new(Lpddr5Phy::with_cfg(rc, rd, tck as u64, init.param_int("GRADE").unwrap_or(6400) as u32, org))
                }
            }
            3 => {
                // LPDDR4 (DFI 4.0 / 5.2): `RC` is the frequency ratio (1 or 2, data = command), `GRADE` the data rate (Mbps), `DENSITY_GB`, `TCK_PS`
                let (rate, den, tck) = (init.param_int("GRADE").unwrap_or(3200) as u32, init.param_int("DENSITY_GB").unwrap_or(8) as u32, init.param_int("TCK_PS").unwrap_or(625));
                let mut cfg = lpddr4::Config::new(rate, den, 1, tck as i64).unwrap_or_else(|e| panic!("dfi_phy: {inst}: {e:?}"));
                cfg.opts = lpddr4::Options { t_init1_ps: 50_000, t_init3_ps: 100_000, ..lpddr4::Options::default() };
                Box::new(Lpddr4Phy::new(cfg, init.param_int("RC").unwrap_or(2) as usize))
            }
            2 => Box::new(Lpddr6Phy::new(init.param_int("RC").unwrap_or(2) as usize, init.param_int("RD").unwrap_or(4) as usize)),
            m => panic!("dfi_phy: {inst}: MEM {m} unknown"),
        };
        let mut link = phy.link();
        // the registered output stage of this module: every PHY response is one DFI clock later on the wire
        link.timing.tphy_rdlat += link.data_ratio.phases() as u32;
        let chk = Checker::new(link, phy.classifier()).unwrap_or_else(|e| panic!("dfi_phy: {inst}: {e}"));
        LIVE.fetch_add(1, Ordering::SeqCst);
        DfiPhy {
            phy,
            chk,
            p: Ports {
                init_start: idx_in(init, "dfi_init_start"),
                reset_n: idx_in(init, "dfi_reset_n"),
                cke: idx_in(init, "dfi_cke"),
                cmd_ratio: idx_in(init, "dfi_cmd_freq_ratio"),
                data_ratio: idx_in(init, "dfi_data_freq_ratio"),
                cs: idx_in(init, "dfi_cs"),
                cmdaddr: idx_in(init, "dfi_cmdaddr"),
                wrdata_en: idx_in(init, "dfi_wrdata_en"),
                wrdata_cs: idx_in(init, "dfi_wrdata_cs"),
                rddata_en: idx_in(init, "dfi_rddata_en"),
                rddata_cs: idx_in(init, "dfi_rddata_cs"),
                wck_en: idx_in(init, "dfi_wck_en"),
                wck_cs: idx_in(init, "dfi_wck_cs"),
                wck_toggle: idx_in(init, "dfi_wck_toggle"),
                wrdata: idx_in(init, "dfi_wrdata"),
                ctrlupd_req: idx_in(init, "dfi_ctrlupd_req"),
                phyupd_ack: idx_in(init, "dfi_phyupd_ack"),
                lp_ctrl_req: idx_in(init, "dfi_lp_ctrl_req"),
                lp_ctrl_wakeup: idx_in(init, "dfi_lp_ctrl_wakeup"),
                lp_data_req: idx_in(init, "dfi_lp_data_req"),
                lp_data_wakeup: idx_in(init, "dfi_lp_data_wakeup"),
                phyupd_go: idx_in(init, "x_phyupd_go"),
                init_complete: idx_out(init, "dfi_init_complete"),
                rddata_valid: idx_out(init, "dfi_rddata_valid"),
                rddata: idx_out(init, "dfi_rddata"),
                ctrlupd_ack: idx_out(init, "dfi_ctrlupd_ack"),
                phyupd_req: idx_out(init, "dfi_phyupd_req"),
                lp_ctrl_ack: idx_out(init, "dfi_lp_ctrl_ack"),
                lp_data_ack: idx_out(init, "dfi_lp_data_ack"),
            },
            dw: init.param_int("DW").unwrap_or(32) as usize,
            mra: init.param_int("MRA").unwrap_or(10) as u8,
            quiet: init.test_plusarg("DFIPHY_QUIET"),
            strict: init.test_plusarg("DFIPHY_STRICT"),
            name: inst,
            prev: DfiOut::default(),
            go_prev: false,
            printed: Default::default(),
            count: Default::default(),
            dev_printed: 0,
            dfi_viol: 0,
            finished: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive(io, &DfiOut::default());
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let p = &self.p;
        let mut mc = McCycle::default();
        let mut i = DfiIn::default();
        mc.init_start = bit(io, p.init_start);
        mc.cmd_freq_ratio = bits(io, p.cmd_ratio, 0, 3) as u8;
        mc.data_freq_ratio = bits(io, p.data_ratio, 0, 3) as u8;
        for q in 0..NP.min(MAXP) {
            mc.reset_n[q] = bits(io, p.reset_n, q, 1) == 1;
            mc.cke[q] = bits(io, p.cke, q, 1) == 1;
            mc.cmd[q].cs = bits(io, p.cs, 2 * q, 2) as u32;
            mc.cmd[q].cmdaddr = bits(io, p.cmdaddr, q * 14, 14) as u32;
            let d = &mut mc.data[q];
            d.wrdata_en = bits(io, p.wrdata_en, q, 1) == 1;
            d.wrdata_cs = bits(io, p.wrdata_cs, 2 * q, 2) as u32;
            d.rddata_en = bits(io, p.rddata_en, q, 1) == 1;
            d.rddata_cs = bits(io, p.rddata_cs, 2 * q, 2) as u32;
            d.wck_en = bits(io, p.wck_en, q, 1) == 1;
            d.wck_cs = bits(io, p.wck_cs, 2 * q, 2) as u32;
            d.wck_toggle = bits(io, p.wck_toggle, 2 * q, 2) as u8;
            let w = bits(io, p.wrdata, q * self.dw, self.dw.min(32)) as u32;
            i.wrdata[q] = [w as u16, (w >> 16) as u16];
        }
        mc.ctrlupd_req = bit(io, p.ctrlupd_req);
        mc.phyupd_ack = bit(io, p.phyupd_ack);
        mc.lp_ctrl_req = bit(io, p.lp_ctrl_req);
        mc.lp_ctrl_wakeup = bits(io, p.lp_ctrl_wakeup, 0, 5) as u8;
        mc.lp_data_req = bit(io, p.lp_data_req);
        mc.lp_data_wakeup = bits(io, p.lp_data_wakeup, 0, 5) as u8;
        let go = bit(io, p.phyupd_go);
        i.mc = mc;
        // the wire view of this clock: the controller values just sampled and the PHY outputs the previous evaluation drove
        let before = self.chk.violations().len();
        self.chk.step(&mc, &self.prev.phy);
        if go && !self.go_prev {
            self.phy.request_phyupd();
        }
        self.go_prev = go;
        let out = self.phy.step(&i);
        self.prev = out;
        self.drive(io, &out);
        let new: Vec<(&'static str, u64, String)> = self.chk.violations()[before..].iter().map(|v| (v.rule, v.cycle, v.detail.clone())).collect();
        for (rule, cycle, detail) in new {
            self.dfi_viol += 1;
            *self.count.entry(rule.to_string()).or_insert(0) += 1;
            let n = self.printed.entry(rule.to_string()).or_insert(0);
            if !self.quiet && *n < PRINT_PER_RULE {
                *n += 1;
                io.print(&format!("DFIPHY VIOLATION [{}] {rule} at DFI clock {cycle}: {detail}\n", self.name));
            }
            if self.strict {
                io.fatal(&format!("DFIPHY FATAL [{}] (+DFIPHY_STRICT) {rule}", self.name));
            }
        }
        let dv = self.phy.device_violations();
        if dv.len() > self.dev_printed {
            for (rule, text) in &dv[self.dev_printed..] {
                if !self.quiet && self.dev_printed < 40 {
                    io.print(&format!("DFIPHY DEVICE-VIOLATION [{}] {rule}: {text}\n", self.name));
                }
                self.dev_printed += 1;
            }
        }
    }
}

impl DfiPhy {
    fn drive(&mut self, io: &mut Io<'_>, o: &DfiOut) {
        let p = &self.p;
        let mut valid = 0u64;
        let mut data = [0u64; 2 * NP];
        for q in 0..NP {
            valid |= (o.phy.rddata_valid[q] as u64) << q;
            let w = o.rddata[q][0] as u64 | (o.rddata[q][1] as u64) << 16;
            let lo = q * self.dw;
            for k in 0..self.dw.min(32) {
                let bit = lo + k;
                data[bit / 64] |= (w >> k & 1) << (bit % 64);
            }
        }
        io.set_output(p.init_complete, o.phy.init_complete as u64);
        io.set_output(p.rddata_valid, valid);
        io.set_output_planes(p.rddata, &data, &[]);
        io.set_output(p.ctrlupd_ack, o.phy.ctrlupd_ack as u64);
        io.set_output(p.phyupd_req, o.phy.phyupd_req as u64);
        io.set_output(p.lp_ctrl_ack, o.phy.lp_ctrl_ack as u64);
        io.set_output(p.lp_data_ack, o.phy.lp_data_ack as u64);
    }
}

impl Drop for DfiPhy {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        for (rule, n) in &self.count {
            println!("DFIPHY RULE-COUNT [{}] {rule}: {n}", self.name);
        }
        let mut dev: std::collections::BTreeMap<String, u64> = Default::default();
        for (rule, _) in self.phy.device_violations() {
            *dev.entry(rule).or_insert(0) += 1;
        }
        for (rule, n) in &dev {
            println!("DFIPHY DEVICE-RULE-COUNT [{}] {rule}: {n}", self.name);
        }
        let (c, w, r) = self.chk.counts();
        println!("DFIPHY STATS [{}] commands {c} writes {w} reads {r}", self.name);
        println!("DFIPHY MR [{}] {} = {:#04x}", self.name, self.mra, self.phy.mode_register(self.mra));
        TOTAL_DFI.fetch_add(self.dfi_viol, Ordering::SeqCst);
        TOTAL_DEV.fetch_add(self.dev_printed as u64, Ordering::SeqCst);
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("DFI VIOLATIONS: {}", TOTAL_DFI.load(Ordering::SeqCst));
            println!("DFI DEVICE VIOLATIONS: {}", TOTAL_DEV.load(Ordering::SeqCst));
        }
    }
}
