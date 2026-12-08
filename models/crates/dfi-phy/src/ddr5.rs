// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DDR5 (JESD79-5, one rank, 1N command timing, no RCD) behind DFI 6.0.1 with command and data frequency ratio 1:2 (DFI 6.0.1 s2.1: "the command
//! ratio and data ratio would both be 1:2" for DDR5). One DFI clock = two memory clocks: command phase `p` of DFI clock `n` is memory clock
//! `2n + p`, data phase `q` is data clock `2n + q`, one data clock carries two beats (`dfi_wrdata_pN`: DQ words of UI 0 and UI 1).
//!
//! Timing of this PHY (all "defined here": the specification leaves them to the PHY): `tctrl_delay` 0 (a command phase reaches the pins in its own
//! memory clock), `tphy_wrlat = WL - 16` data clocks from the clock of CMD2 (DFI 6.0.1 T54) to `dfi_wrdata_en`, `tphy_wrdata` 0 (the data words
//! travel with the enable and the PHY holds them until the pin time `CMD1 + WL`), `trddata_en = RL - 1` (the enable then coincides with the
//! first data clock at the pins), `tphy_rdlat` 3 (read words are returned in pairs, so the pointer of s4.8.4 stays at word 0; 3 is the largest latency of the reads of the E2E traffic: with 2 the run fails, tools/dfi/mutate.sh), `dfirw_length` 8
//! (BL16, no CRC).

use std::collections::VecDeque;

use ddr5::bench::Bench;
use ddr5::command::{First, decode_first, mpc};
use ddr5::{Config, Options, Violation};
use dfi::{CmdKind, LinkCfg, MemType, Ratio};

use crate::{DfiIn, DfiOut};

/// DFI clocks `dfi_init_complete` stays low after reset (the PHY has already run the boot sequence in zero model time).
pub const INIT_CYCLES: u64 = 6;

/// The classifier of the DDR5 command encoding (JESD79-5 Table 241) for the generic checker.
pub fn classify(_m: MemType, words: &[u32]) -> CmdKind {
    match decode_first(words[0] as u16) {
        First::Wr { .. } | First::Wrp { .. } => CmdKind::Write,
        First::Rd { .. } => CmdKind::Read,
        First::RefAb { .. } | First::RefSb { .. } => CmdKind::Refresh,
        _ => CmdKind::Other,
    }
}

struct RdCmd {
    tcmd: i64,
    word: usize,
}

#[derive(Default)]
struct Hs {
    req_prev: bool,
}

pub struct Ddr5Phy {
    pub bench: Bench,
    n: u64,
    wl: i64,
    rl: i64,
    pend1: Option<(i64, u16)>,
    wr_cmds: VecDeque<i64>,
    wr_buf: Vec<u16>,
    rd_cmds: VecDeque<RdCmd>,
    rd_hold: Option<[u16; 2]>,
    lpc: Hs,
    lpd: Hs,
    cu: Hs,
    /// Write data that arrived too late to be driven, or without a WRITE command / with a wrong length (a DFI fault; the DFI checker names it).
    pub dropped_writes: u64,
    /// DFI cycle at which the PHY raises `dfi_phyupd_req` (once).
    pub phyupd_at: Option<u64>,
    pu_state: u8,
}

impl Ddr5Phy {
    /// Power up the memory model and program it (DLL reset, ZQ calibration, CL / WR / tRTP / tCCD_L, 1N mode), as the PHY independent boot
    /// sequence (DFI 6.0.1 s4.2) does before `dfi_init_complete`.
    pub fn new(cfg: Config) -> Ddr5Phy {
        let mut b = Bench::with_options(cfg, Options { init_div: 1000, ..Options::default() });
        b.power_up();
        b.mpc(mpc::DLL_RESET);
        b.idle(50);
        b.mpc(mpc::ZQ_START);
        let n = b.dev.nck("tZQCAL") + 4;
        b.idle(n);
        b.mpc(mpc::ZQ_LATCH);
        let n = b.dev.nck("tZQLAT") + 4;
        b.idle(n);
        let cl = cfg.bin_cl() as u8;
        b.mrw(0, ((cl - 22) / 2) << 2);
        b.idle(50);
        let wr = b.dev.nck("tWR");
        let rtp = b.dev.nck("tRTP");
        let wrc = ddr5::mr::WR_CODES.iter().position(|&c| c >= wr).unwrap() as u8;
        let rtc = ddr5::mr::RTP_CODES.iter().position(|&c| c >= rtp).unwrap() as u8;
        b.mrw(6, wrc | (rtc << 4));
        b.idle(50);
        let c13 = ddr5::mr::MR13_TABLE.iter().position(|&(l, _, _)| l >= b.dev.nck("tCCD_L")).unwrap() as u8;
        b.mrw(13, c13);
        b.idle(50);
        b.mrw(2, 0x10);
        b.idle(50);
        b.mpc(mpc::SET_1N);
        b.idle(50);
        // the DFI starts on an even memory clock
        if b.cyc % 2 == 1 {
            b.idle(1);
        }
        let (wl, rl) = (b.dev.wl(), b.dev.rl());
        b.keep_log = true;
        Ddr5Phy {
            bench: b,
            n: 0,
            wl,
            rl,
            pend1: None,
            wr_cmds: VecDeque::new(),
            wr_buf: Vec::new(),
            rd_cmds: VecDeque::new(),
            rd_hold: None,
            lpc: Hs::default(),
            lpd: Hs::default(),
            cu: Hs::default(),
            dropped_writes: 0,
            phyupd_at: None,
            pu_state: 0,
        }
    }

    /// The link the checker is configured with for this PHY.
    pub fn link(&self) -> LinkCfg {
        let mut c = LinkCfg::new(MemType::Ddr5 { rcd: false }, Ratio::R2, Ratio::R2);
        c.timing.tphy_wrlat = (self.wl - 16) as u32;
        c.timing.trddata_en = (self.rl - 1) as u32;
        c.timing.tphy_rdlat = 3;
        c.timing.dfirw_length = 8;
        // the PHY waits for `dfi_phyupd_ack` as long as the controller needs: the controller has to let every data enable already scheduled go out
        // first (DFI6-UPD-6), which takes up to one command-to-enable latency plus one burst (defined here)
        c.timing.tphyupd_resp = ((self.wl.max(self.rl) + 8) / 2) as u32 + 8;
        c.timing.tinit_start = 8;
        c.timing.tinit_complete = 8;
        c.rolling_read = true;
        c
    }

    pub fn wl(&self) -> i64 {
        self.wl
    }
    pub fn rl(&self) -> i64 {
        self.rl
    }

    /// Device violations reported so far.
    pub fn device_violations(&self) -> Vec<Violation> {
        self.bench.dev.violations().to_vec()
    }

    /// Process one DFI clock.
    pub fn step(&mut self, i: &DfiIn) -> DfiOut {
        let n = self.n;
        self.n += 1;
        let mut out = DfiOut::default();
        let mc = &i.mc;
        out.phy.init_complete = n >= INIT_CYCLES;

        // command interface: both phases reach the pins in their own memory clocks
        for p in 0..2 {
            let ph = mc.cmd[p];
            let cs = ph.cs != 0;
            let t = self.bench.rise(self.bench.cyc);
            self.bench.cycle(cs, Some(ph.cmdaddr as u16));
            if cs {
                self.pend1 = Some((t, ph.cmdaddr as u16));
            } else if let Some((t1, w)) = self.pend1.take() {
                match decode_first(w) {
                    First::Wr { .. } | First::Wrp { .. } => self.wr_cmds.push_back(t1),
                    First::Rd { .. } => self.rd_cmds.push_back(RdCmd { tcmd: t1, word: 0 }),
                    _ => {}
                }
            }
        }

        // write data: 16 UIs per write, gathered from the enabled data clocks
        for q in 0..2 {
            if mc.data[q].wrdata_en {
                self.wr_buf.push(i.wrdata[q][0]);
                self.wr_buf.push(i.wrdata[q][1]);
                if self.wr_buf.len() == 16 {
                    self.finish_write();
                }
            } else if !self.wr_buf.is_empty() {
                self.wr_buf.clear();
                self.dropped_writes += 1;
            }
        }

        // read data: words that the device has driven by now, returned in pairs
        let t_ev = self.bench.rise(self.bench.cyc - 1) - self.bench.tck / 2 - 1;
        let mut pair: Vec<[u16; 2]> = Vec::new();
        if let Some(h) = self.rd_hold.take() {
            pair.push(h);
        }
        while pair.len() < 2 {
            let Some(r) = self.rd_cmds.front_mut() else { break };
            let t0 = r.tcmd + self.rl * self.bench.tck + r.word as i64 * self.bench.tck;
            if t0 + self.bench.tck / 2 > t_ev {
                break;
            }
            let w = [self.sample(t0), self.sample(t0 + self.bench.tck / 2)];
            let r = self.rd_cmds.front_mut().unwrap();
            r.word += 1;
            if r.word == 8 {
                self.rd_cmds.pop_front();
            }
            pair.push(w);
        }
        if pair.len() == 2 {
            for (q, w) in pair.iter().enumerate() {
                out.phy.rddata_valid[q] = true;
                out.rddata[q] = *w;
            }
        } else if let Some(w) = pair.pop() {
            self.rd_hold = Some(w);
        }

        // handshakes
        out.phy.lp_ctrl_ack = mc.lp_ctrl_req && self.lpc.req_prev;
        out.phy.lp_data_ack = mc.lp_data_req && self.lpd.req_prev;
        out.phy.ctrlupd_ack = mc.ctrlupd_req && self.cu.req_prev;
        self.lpc.req_prev = mc.lp_ctrl_req;
        self.lpd.req_prev = mc.lp_data_req;
        self.cu.req_prev = mc.ctrlupd_req;
        match self.pu_state {
            0 if self.phyupd_at == Some(n) => self.pu_state = 1,
            1 if mc.phyupd_ack => self.pu_state = 2,
            2 => self.pu_state = 3,
            _ => {}
        }
        out.phy.phyupd_req = self.pu_state == 1 || self.pu_state == 2;

        // keep the sample log short
        let keep_from = self.bench.rise(self.bench.cyc) - 600 * self.bench.tck;
        if self.bench.log.len() > 4000 {
            self.bench.log.retain(|(t, _)| *t >= keep_from);
        }
        out
    }

    fn sample(&self, t: i64) -> u16 {
        match self.bench.log.iter().rev().find(|(tt, _)| (*tt - t).abs() <= 1) {
            Some((_, o)) => (o.dq.val & !o.dq.unk) as u16,
            None => 0xdead,
        }
    }

    fn finish_write(&mut self) {
        let Some(tcmd) = self.wr_cmds.pop_front() else {
            self.wr_buf.clear();
            self.dropped_writes += 1;
            return;
        };
        let ui = self.bench.tck / 2;
        let start = tcmd + self.wl * self.bench.tck;
        // everything scheduled must lie after the time the bench has already simulated
        if start - 10 * ui < self.bench.rise(self.bench.cyc) - self.bench.tck {
            self.dropped_writes += 1;
        } else {
            let uis = std::mem::take(&mut self.wr_buf);
            self.bench.drive_write(tcmd, &uis, None, 0);
        }
        self.wr_buf.clear();
    }
}

impl crate::DfiPhyModel for Ddr5Phy {
    fn mem(&self) -> MemType {
        MemType::Ddr5 { rcd: false }
    }
    fn link(&self) -> LinkCfg {
        Ddr5Phy::link(self)
    }
    fn classifier(&self) -> Box<dyn dfi::Classifier> {
        Box::new(classify)
    }
    fn step(&mut self, i: &DfiIn) -> DfiOut {
        Ddr5Phy::step(self, i)
    }
    fn request_phyupd(&mut self) {
        self.phyupd_at = Some(self.n);
    }
    fn device_violations(&self) -> Vec<(String, String)> {
        Ddr5Phy::device_violations(self).iter().map(|v| (v.rule.name().to_string(), v.to_string())).collect()
    }
    fn mode_register(&self, ma: u8) -> u8 {
        self.bench.dev.mr.r[ma as usize]
    }
}
