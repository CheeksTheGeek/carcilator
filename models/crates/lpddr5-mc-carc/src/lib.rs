// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The LPDDR5 memory controller core of `crates/lpddr5-mc` as a Carcilator foreign module (`rtl/lpddr5_mc/lpddr5_mc_core.sv`).
//!
//! The DFI side faces the LPDDR5 PHY module of `crates/dfi-phy-carc` (`rtl/dfi_ref/dfi_phy.sv`, MEM 1); the user side is a pulse request port with an
//! ack / nak answer and a response pulse per completed request (a burst request is BL16 = 16 UIs of 16 bits, BL32 = 32 UIs in the 8B architecture). The model is
//! CLOCKED on the DFI clock: it samples the PHY outputs and the request port at the edge, and everything it drives appears in the next DFI clock (registered
//! outputs). The registered round trip of the wire is corrected as in `ddr5-mc-carc`: `tphy_rdlat` plus the data phases, and the PHY update response time minus 2.
//!
//! Parameters: `RC` / `RD` (DFI ratios 1:2, 1:4, 2:4 as `dfi_phy`), `TCK_PS`, `GRADE` (5500 / 6400), `ORG` (1 BG, 2 16B, 3 8B), `REFPB` (1 = per-bank refresh),
//! `MAX_POSTPONE`, `PB_BATCH`, `DW`. Plusargs: `+REFPB=` / `+MAXPOST=` / `+PBBATCH=` (override those three parameters), `+MCFAULT=<fault>` (`short:<lim>` with the `lpddr5_mc::Lim` variant name, case insensitive; `nocas`, `dupcas`,
//! `casgap`, `lateact2`, `mrwgap`, `refskip:<after>`, `refburst:<at>:<extra>`, `refopen`, `rdclosed`), `+MC_QUIET`. At the end: `LPDDR5MC STATS ...`,
//! `LPDDR5MC FAULT <name>`.

pub mod agilex;
pub use agilex::AgxLpddr5Core;

use carcilator_rt::foreign::{Foreign, Init, Io};
use dfi::MAXP;
use dfi_phy::lpddr5::Lpddr5Phy;
use dfi_phy::{DfiIn, DfiOut};
use lpddr5::{Config, Kind, Org, Width};
use lpddr5_mc::{Fault, Lim, Lpddr5Mc, McConfig, RefreshMode, Request};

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
    req_bank: usize,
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

pub struct Lpddr5McCore {
    mc: Lpddr5Mc,
    p: Ports,
    dw: usize,
    fault_name: String,
    last: DfiOut,
    rsp: std::collections::VecDeque<lpddr5_mc::Response>,
    submitted: u64,
    naks: u64,
    finished: bool,
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("lpddr5_mc_core: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("lpddr5_mc_core: instance {} has no output port `{n}`", init.instance))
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
    Lim::ALL.into_iter().find(|l| format!("{l:?}").to_ascii_lowercase() == want).unwrap_or_else(|| panic!("lpddr5_mc_core: +MCFAULT: unknown limit `{s}`"))
}

/// `short:trcd`, `nocas`, `refskip:3`, `refburst:2:5`.
fn parse_fault(s: &str) -> Fault {
    let mut it = s.split(':');
    let num = |x: Option<&str>| x.and_then(|v| v.parse::<u32>().ok()).unwrap_or_else(|| panic!("lpddr5_mc_core: +MCFAULT={s}: number expected"));
    match it.next() {
        Some("none") | Some("") | None => Fault::None,
        Some("short") => Fault::Short(parse_lim(it.next().unwrap_or(""))),
        Some("nocas") => Fault::NoCas,
        Some("dupcas") => Fault::DupCas,
        Some("casgap") => Fault::CasGap,
        Some("lateact2") => Fault::LateAct2,
        Some("mrwgap") => Fault::MrwGap,
        Some("refopen") => Fault::RefOpen,
        Some("rdclosed") => Fault::RdClosed,
        Some("refskip") => Fault::RefSkip { after: num(it.next()) },
        Some("refburst") => {
            let at = num(it.next());
            Fault::RefBurst { at, extra: num(it.next()) }
        }
        Some(k) => panic!("lpddr5_mc_core: +MCFAULT={s}: unknown kind `{k}`"),
    }
}

/// The controller of the module parameters; its link is the PHY's with the registered round trip of this wiring.
fn build_mc(init: &Init<'_>, fault: Fault) -> Lpddr5Mc {
    let inst = init.instance.to_string();
    let (rc, rd) = (init.param_int("RC").unwrap_or(1) as usize, init.param_int("RD").unwrap_or(4) as usize);
    let tck = init.param_int("TCK_PS").unwrap_or(1250) as u64;
    let grade = init.param_int("GRADE").unwrap_or(6400) as u32;
    let org = match init.param_int("ORG").unwrap_or(1) {
        1 => Org::Bg,
        2 => Org::B16,
        3 => Org::B8,
        o => panic!("lpddr5_mc_core: {inst}: ORG {o} (want 1 BG, 2 16B, 3 8B)"),
    };
    let mut link = Lpddr5Phy::with_cfg(rc, rd, tck, grade, Some(org)).link();
    link.timing.tphy_rdlat += link.data_ratio.phases() as u32;
    link.timing.tphyupd_resp = link.timing.tphyupd_resp.saturating_sub(2);
    let cfg = Config::new(Kind::L5, Width::X16, 16, tck, grade).unwrap_or_else(|e| panic!("lpddr5_mc_core: {inst}: {e:?}"));
    let mut mcfg = McConfig::new(cfg, org);
    // refresh policy: plusargs (so that one build serves every policy), else the module parameters
    let arg = |name: &str, par: &str, def: i64| init.plusarg(&format!("{name}=")).and_then(|v| v.parse::<i64>().ok()).unwrap_or_else(|| init.param_int(par).unwrap_or(def));
    mcfg.refresh = if arg("REFPB", "REFPB", 0) == 1 { RefreshMode::PerBank } else { RefreshMode::AllBank };
    mcfg.max_postpone = arg("MAXPOST", "MAX_POSTPONE", 2) as u32;
    mcfg.pb_batch = arg("PBBATCH", "PB_BATCH", 1);
    mcfg.fault = fault;
    Lpddr5Mc::new(mcfg, &link)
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
        req_bank: idx_in(init, "req_bank"),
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

/// What the PHY drove in the DFI clock that just ended.
fn read_phy(io: &Io<'_>, p: &Ports, dw: usize) -> DfiOut {
    let mut o = DfiOut::default();
    o.phy.init_complete = bit(io, p.init_complete);
    for q in 0..NP.min(MAXP) {
        o.phy.rddata_valid[q] = bits(io, p.rddata_valid, q, 1) == 1;
        let w = bits(io, p.rddata, q * dw, dw.min(32)) as u32;
        o.rddata[q] = [w as u16, (w >> 16) as u16];
    }
    o.phy.ctrlupd_ack = bit(io, p.ctrlupd_ack);
    o.phy.phyupd_req = bit(io, p.phyupd_req);
    o.phy.lp_ctrl_ack = bit(io, p.lp_ctrl_ack);
    o.phy.lp_data_ack = bit(io, p.lp_data_ack);
    o
}

impl Foreign for Lpddr5McCore {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let fault_name = init.plusarg("MCFAULT=").unwrap_or("none").to_string();
        let fault = parse_fault(&fault_name);
        Lpddr5McCore {
            mc: build_mc(init, fault),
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
        self.last = read_phy(io, p, self.dw);
        // the request port: one pulse, answered with ack or nak in the next clock
        let mut answer = None;
        if bit(io, p.req_valid) {
            let mut data = [0u16; 32];
            for (k, d) in data.iter_mut().enumerate() {
                *d = bits(io, p.req_wdata, 16 * k, 16) as u16;
            }
            let r = Request {
                id: bits(io, p.req_id, 0, 16) as u32,
                write: bit(io, p.req_write),
                bank: bits(io, p.req_bank, 0, 4) as u8,
                row: bits(io, p.req_row, 0, 18) as u32,
                col: bits(io, p.req_col, 0, 6) as u8,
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

impl Lpddr5McCore {
    fn drive(&mut self, io: &mut Io<'_>, d: &DfiIn, answer: Option<bool>, rsp: Option<lpddr5_mc::Response>) {
        drive_dfi(io, &self.p, self.dw, d);
        let p = &self.p;
        io.set_output(p.req_ack, (answer == Some(true)) as u64);
        io.set_output(p.req_nak, (answer == Some(false)) as u64);
        io.set_output(p.rsp_valid, rsp.is_some() as u64);
        io.set_output(p.rsp_write, rsp.is_some_and(|r| r.write) as u64);
        io.set_output(p.rsp_id, rsp.map_or(0, |r| r.id as u64));
        let mut rd = [0u64; 8];
        if let Some(r) = rsp {
            for (k, w) in r.data.iter().enumerate() {
                rd[k / 4] |= (*w as u64) << (16 * (k % 4));
            }
        }
        io.set_output_planes(p.rsp_rdata, &rd, &[]);
        io.set_output(p.init_done, self.mc.init_done as u64);
    }
}

impl Drop for Lpddr5McCore {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        let s = &self.mc.stats;
        println!(
            "LPDDR5MC STATS acts {} reads {} writes {} pres {} preabs {} refabs {} refpbs {} submitted {} naks {}",
            s.acts, s.reads, s.writes, s.pres, s.preabs, s.refabs, s.refpbs, self.submitted, self.naks
        );
        println!("LPDDR5MC FAULT {}", self.fault_name);
    }
}
