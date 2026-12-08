// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DDR5 memory controller core of `crates/ddr5-mc` as a Carcilator foreign module (`rtl/ddr5_mc/ddr5_mc_core.sv`).
//!
//! The DFI side faces the PHY module of `crates/dfi-phy-carc` (`rtl/dfi_ref/dfi_phy.sv`); the user side is a pulse request port with an
//! ack / nak answer and a response pulse per completed request. The model is CLOCKED on the DFI clock: it samples the PHY outputs and the request
//! port at the edge, and everything it drives appears in the next DFI clock (registered outputs, nonblocking).
//!
//! The wire adds one DFI clock in each direction to the closed loop the library tests run (`ddr5-mc/tests/common`): the PHY module samples what the
//! controller drove one clock earlier, and the controller samples what the PHY drove one clock earlier. The controller's view of the link is
//! corrected the way `dfi-phy-carc` corrects the checker's: `tphy_rdlat` plus one clock, and the PHY update response time minus the two clocks of the
//! registered round trip (a controller's budget is what is left of `tphyupd_resp` after its own output stage).
//!
//! Parameters: `WIDTH`, `DENSITY_GB`, `GRADE`, `BIN` (device, as `dfi_phy`), `DW`, `REFSB` (1 = same-bank refresh), `MAX_POSTPONE`, `RFM`.
//! Plusargs: `+MCFAULT=<fault>` (`short:<lim>`, `bg:<lim>`, `refskip:<n>`, `refburst:<at>:<extra>`; `<lim>` is the `ddr5_mc::Lim` variant name, case
//! insensitive), `+MC_QUIET`. At the end: `DDR5MC STATS ...`, `DDR5MC FAULT <name>`.

pub mod agilex;
pub use agilex::AgxDdr5Core;

use carcilator_rt::foreign::{Foreign, Init, Io};
use ddr5::{Config, Width};
use ddr5_mc::{Ddr5Mc, Fault, Lim, McConfig, RefreshMode, Request};
use dfi::MAXP;
use dfi_phy::ddr5::Ddr5Phy;
use dfi_phy::{DfiIn, DfiOut, DfiPhyModel};

/// Phases the ports carry.
const NP: usize = 4;

struct Ports {
    // inputs
    init_complete: usize,
    rddata_valid: usize,
    rddata: usize,
    ctrlupd_ack: usize,
    phyupd_req: usize,
    lp_ctrl_ack: usize,
    lp_data_ack: usize,
    req_valid: usize,
    req_write: usize,
    req_bg: usize,
    req_ba: usize,
    req_row: usize,
    req_col: usize,
    req_id: usize,
    req_wdata: usize,
    // outputs
    init_start: usize,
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
    req_ack: usize,
    req_nak: usize,
    rsp_valid: usize,
    rsp_write: usize,
    rsp_id: usize,
    rsp_rdata: usize,
    init_done: usize,
}

pub struct Ddr5McCore {
    mc: Ddr5Mc,
    p: Ports,
    dw: usize,
    fault_name: String,
    last: DfiOut,
    rsp: std::collections::VecDeque<ddr5_mc::Response>,
    submitted: u64,
    naks: u64,
    finished: bool,
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("ddr5_mc_core: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("ddr5_mc_core: instance {} has no output port `{n}`", init.instance))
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

fn parse_lim(s: &str) -> Lim {
    let want = s.to_ascii_lowercase();
    Lim::ALL.into_iter().find(|l| format!("{l:?}").to_ascii_lowercase() == want).unwrap_or_else(|| panic!("ddr5_mc_core: +MCFAULT: unknown limit `{s}`"))
}

/// `short:trcd`, `bg:tccdl`, `refskip:3`, `refburst:2:5`.
fn parse_fault(s: &str) -> Fault {
    let mut it = s.split(':');
    let num = |x: Option<&str>| x.and_then(|v| v.parse::<u32>().ok()).unwrap_or_else(|| panic!("ddr5_mc_core: +MCFAULT={s}: number expected"));
    match it.next() {
        Some("none") | Some("") | None => Fault::None,
        Some("short") => Fault::Short(parse_lim(it.next().unwrap_or(""))),
        Some("bg") => Fault::BgConfuse(parse_lim(it.next().unwrap_or(""))),
        Some("refskip") => Fault::RefSkip { after: num(it.next()) },
        Some("refburst") => {
            let at = num(it.next());
            Fault::RefBurst { at, extra: num(it.next()) }
        }
        Some(k) => panic!("ddr5_mc_core: +MCFAULT={s}: unknown kind `{k}`"),
    }
}

/// The DFI outputs of the controller (shared with the AXI4 shell core).
fn drive_dfi(io: &mut Io<'_>, p: &Ports, dw: usize, d: &DfiIn) {
        let (mut cs, mut ca, mut wen, mut wcs, mut ren, mut rcs) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
        let (mut wck_en, mut wck_cs, mut wck_t) = (0u64, 0u64, 0u64);
        let mut data = [0u64; 2 * NP];
        for q in 0..NP.min(MAXP) {
            let c = &d.mc.cmd[q];
            cs |= (c.cs as u64 & 3) << (2 * q);
            ca |= (c.cmdaddr as u64 & 0x3fff) << (14 * q);
            let x = &d.mc.data[q];
            wen |= (x.wrdata_en as u64) << q;
            wcs |= (x.wrdata_cs as u64 & 3) << (2 * q);
            ren |= (x.rddata_en as u64) << q;
            rcs |= (x.rddata_cs as u64 & 3) << (2 * q);
            wck_en |= (x.wck_en as u64) << q;
            wck_cs |= (x.wck_cs as u64 & 3) << (2 * q);
            wck_t |= (x.wck_toggle as u64 & 3) << (2 * q);
            let w = d.wrdata[q][0] as u64 | (d.wrdata[q][1] as u64) << 16;
            let lo = q * dw;
            for k in 0..dw.min(32) {
                let b = lo + k;
                data[b / 64] |= (w >> k & 1) << (b % 64);
            }
        }
        io.set_output(p.init_start, d.mc.init_start as u64);
        io.set_output(p.cmd_ratio, d.mc.cmd_freq_ratio as u64);
        io.set_output(p.data_ratio, d.mc.data_freq_ratio as u64);
        io.set_output(p.cs, cs);
        io.set_output(p.cmdaddr, ca);
        io.set_output(p.wrdata_en, wen);
        io.set_output(p.wrdata_cs, wcs);
        io.set_output(p.rddata_en, ren);
        io.set_output(p.rddata_cs, rcs);
        io.set_output(p.wck_en, wck_en);
        io.set_output(p.wck_cs, wck_cs);
        io.set_output(p.wck_toggle, wck_t);
        io.set_output_planes(p.wrdata, &data, &[]);
        io.set_output(p.ctrlupd_req, d.mc.ctrlupd_req as u64);
        io.set_output(p.phyupd_ack, d.mc.phyupd_ack as u64);
        io.set_output(p.lp_ctrl_req, d.mc.lp_ctrl_req as u64);
        io.set_output(p.lp_ctrl_wakeup, d.mc.lp_ctrl_wakeup as u64);
        io.set_output(p.lp_data_req, d.mc.lp_data_req as u64);
        io.set_output(p.lp_data_wakeup, d.mc.lp_data_wakeup as u64);
}

fn ports(init: &Init<'_>, req: bool) -> Ports {
    let idx_in = |init: &Init<'_>, n: &str| if !req && n.starts_with("req_") { usize::MAX } else { idx_in(init, n) };
    let idx_out = |init: &Init<'_>, n: &str| if !req && (n.starts_with("req_") || n.starts_with("rsp_")) { usize::MAX } else { idx_out(init, n) };
    Ports {
            init_complete: idx_in(init, "dfi_init_complete"),
            rddata_valid: idx_in(init, "dfi_rddata_valid"),
            rddata: idx_in(init, "dfi_rddata"),
            ctrlupd_ack: idx_in(init, "dfi_ctrlupd_ack"),
            phyupd_req: idx_in(init, "dfi_phyupd_req"),
            lp_ctrl_ack: idx_in(init, "dfi_lp_ctrl_ack"),
            lp_data_ack: idx_in(init, "dfi_lp_data_ack"),
            req_valid: idx_in(init, "req_valid"),
            req_write: idx_in(init, "req_write"),
            req_bg: idx_in(init, "req_bg"),
            req_ba: idx_in(init, "req_ba"),
            req_row: idx_in(init, "req_row"),
            req_col: idx_in(init, "req_col"),
            req_id: idx_in(init, "req_id"),
            req_wdata: idx_in(init, "req_wdata"),
            init_start: idx_out(init, "dfi_init_start"),
            cmd_ratio: idx_out(init, "dfi_cmd_freq_ratio"),
            data_ratio: idx_out(init, "dfi_data_freq_ratio"),
            cs: idx_out(init, "dfi_cs"),
            cmdaddr: idx_out(init, "dfi_cmdaddr"),
            wrdata_en: idx_out(init, "dfi_wrdata_en"),
            wrdata_cs: idx_out(init, "dfi_wrdata_cs"),
            rddata_en: idx_out(init, "dfi_rddata_en"),
            rddata_cs: idx_out(init, "dfi_rddata_cs"),
            wck_en: idx_out(init, "dfi_wck_en"),
            wck_cs: idx_out(init, "dfi_wck_cs"),
            wck_toggle: idx_out(init, "dfi_wck_toggle"),
            wrdata: idx_out(init, "dfi_wrdata"),
            ctrlupd_req: idx_out(init, "dfi_ctrlupd_req"),
            phyupd_ack: idx_out(init, "dfi_phyupd_ack"),
            lp_ctrl_req: idx_out(init, "dfi_lp_ctrl_req"),
            lp_ctrl_wakeup: idx_out(init, "dfi_lp_ctrl_wakeup"),
            lp_data_req: idx_out(init, "dfi_lp_data_req"),
            lp_data_wakeup: idx_out(init, "dfi_lp_data_wakeup"),
            req_ack: idx_out(init, "req_ack"),
            req_nak: idx_out(init, "req_nak"),
            rsp_valid: idx_out(init, "rsp_valid"),
            rsp_write: idx_out(init, "rsp_write"),
            rsp_id: idx_out(init, "rsp_id"),
            rsp_rdata: idx_out(init, "rsp_rdata"),
            init_done: idx_out(init, "mc_init_done"),
        }
}

impl Foreign for Ddr5McCore {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let width = match init.param_int("WIDTH").unwrap_or(8) {
            4 => Width::X4,
            8 => Width::X8,
            16 => Width::X16,
            w => panic!("ddr5_mc_core: {inst}: WIDTH {w} (want 4, 8 or 16)"),
        };
        let cfg = Config::new(width, init.param_int("DENSITY_GB").unwrap_or(16) as u32, init.param_int("GRADE").unwrap_or(4800) as u32, init.param_int("BIN").unwrap_or('B' as i64) as u8 as char)
            .unwrap_or_else(|e| panic!("ddr5_mc_core: {inst}: {e:?}"));
        let mut link = Ddr5Phy::new(cfg).link();
        // the registered round trip of this wiring (see the module docs)
        link.timing.tphy_rdlat += link.data_ratio.phases() as u32;
        link.timing.tphyupd_resp = link.timing.tphyupd_resp.saturating_sub(2);
        let mut mcfg = McConfig::new(cfg);
        mcfg.refresh = if init.param_int("REFSB").unwrap_or(0) == 1 { RefreshMode::SameBank } else { RefreshMode::AllBank };
        mcfg.max_postpone = init.param_int("MAX_POSTPONE").unwrap_or(2) as u32;
        mcfg.rfm = init.param_int("RFM").unwrap_or(1) == 1;
        let fault_name = init.plusarg("MCFAULT=").unwrap_or("none").to_string();
        mcfg.fault = parse_fault(&fault_name);
        Ddr5McCore {
            mc: Ddr5Mc::new(mcfg, &link),
            p: ports(init, true),
            dw: init.param_int("DW").unwrap_or(32) as usize,
            fault_name,
            last: DfiOut::default(),
            rsp: Default::default(),
            submitted: 0,
            naks: 0,
            finished: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive(io, &DfiIn::default(), None, None);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let p = &self.p;
        // what the PHY drove in the DFI clock that just ended
        let mut o = DfiOut::default();
        o.phy.init_complete = bit(io, p.init_complete);
        for q in 0..NP.min(MAXP) {
            o.phy.rddata_valid[q] = bits(io, p.rddata_valid, q, 1) == 1;
            let w = bits(io, p.rddata, q * self.dw, self.dw.min(32)) as u32;
            o.rddata[q] = [w as u16, (w >> 16) as u16];
        }
        o.phy.ctrlupd_ack = bit(io, p.ctrlupd_ack);
        o.phy.phyupd_req = bit(io, p.phyupd_req);
        o.phy.lp_ctrl_ack = bit(io, p.lp_ctrl_ack);
        o.phy.lp_data_ack = bit(io, p.lp_data_ack);
        self.last = o;
        // the request port: one pulse, answered with ack or nak in the next clock
        let mut answer = None;
        if bit(io, p.req_valid) {
            let mut data = [0u16; 16];
            for (k, d) in data.iter_mut().enumerate() {
                *d = bits(io, p.req_wdata, 16 * k, 16) as u16;
            }
            let r = Request {
                id: bits(io, p.req_id, 0, 16) as u32,
                write: bit(io, p.req_write),
                bg: bits(io, p.req_bg, 0, 3) as u8,
                ba: bits(io, p.req_ba, 0, 2) as u8,
                row: bits(io, p.req_row, 0, 18) as u32,
                col: bits(io, p.req_col, 0, 11) as u32,
                data,
            };
            match self.mc.submit(r) {
                Ok(()) => {
                    self.submitted += 1;
                    answer = Some(true);
                }
                Err(_) => {
                    self.naks += 1;
                    answer = Some(false);
                }
            }
        }
        let d = self.mc.step(&self.last);
        while let Some(r) = self.mc.pop_response() {
            self.rsp.push_back(r);
        }
        let r = self.rsp.pop_front();
        self.drive(io, &d, answer, r);
    }
}

impl Ddr5McCore {
    fn drive(&mut self, io: &mut Io<'_>, d: &DfiIn, answer: Option<bool>, rsp: Option<ddr5_mc::Response>) {
        drive_dfi(io, &self.p, self.dw, d);
        let p = &self.p;
        io.set_output(p.req_ack, (answer == Some(true)) as u64);
        io.set_output(p.req_nak, (answer == Some(false)) as u64);
        io.set_output(p.rsp_valid, rsp.is_some() as u64);
        io.set_output(p.rsp_write, rsp.is_some_and(|r| r.write) as u64);
        io.set_output(p.rsp_id, rsp.map_or(0, |r| r.id as u64));
        let mut rd = [0u64; 4];
        if let Some(r) = rsp {
            for (k, w) in r.data.iter().enumerate() {
                rd[k / 4] |= (*w as u64) << (16 * (k % 4));
            }
        }
        io.set_output_planes(p.rsp_rdata, &rd, &[]);
        io.set_output(p.init_done, self.mc.init_done as u64);
    }
}

impl Drop for Ddr5McCore {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        let s = &self.mc.stats;
        println!(
            "DDR5MC STATS acts {} reads {} writes {} pres {} preabs {} presbs {} refabs {} refsbs {} rfmabs {} rfmsbs {} mode {} submitted {} naks {}",
            s.acts, s.reads, s.writes, s.pres, s.preabs, s.presbs, s.refabs, s.refsbs, s.rfmabs, s.rfmsbs, s.mode_cmds, self.submitted, self.naks
        );
        println!("DDR5MC FAULT {}", self.fault_name);
    }
}
