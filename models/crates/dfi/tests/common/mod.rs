// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test timeline builder: places commands, data enables, read valids and the status / LP / update handshakes onto cycles. Configurations used
//! here have the data ratio a multiple of the command ratio (then a data clock is one tick and a command clock `Rd / Rc` ticks).
#![allow(dead_code)]

use dfi::{Checker, CmdKind, LinkCfg, McCycle, MemType, PhyCycle, Ratio, Violation};

pub const OP_READ: u32 = 1;
pub const OP_WRITE: u32 = 2;
pub const OP_OTHER: u32 = 3;
pub const OP_REFRESH: u32 = 4;

pub fn classify(_m: MemType, w: &[u32]) -> CmdKind {
    match w[0] & 0xf {
        OP_READ => CmdKind::Read,
        OP_WRITE => CmdKind::Write,
        OP_REFRESH => CmdKind::Refresh,
        _ => CmdKind::Other,
    }
}

pub fn cfg(mem: MemType, rc: Ratio, rd: Ratio, two_n: bool) -> LinkCfg {
    let mut c = LinkCfg::new(mem, rc, rd);
    c.two_n = two_n;
    c.timing.tphy_wrlat = 4;
    c.timing.trddata_en = 6;
    c.timing.tphy_rdlat = 12;
    c.timing.dfirw_length = 4;
    c
}

/// The configurations the positive run covers: every memory type, both DDR5 modes, three ratio pairs.
pub fn configs() -> Vec<LinkCfg> {
    use Ratio::*;
    vec![
        cfg(MemType::Ddr5 { rcd: false }, R2, R2, false),
        cfg(MemType::Ddr5 { rcd: false }, R2, R4, true),
        cfg(MemType::Ddr5 { rcd: true }, R2, R4, false),
        cfg(MemType::Ddr5 { rcd: true }, R2, R4, true),
        cfg(MemType::Lpddr5, R1, R4, false),
        cfg(MemType::Lpddr5, R1, R2, false),
        cfg(MemType::Lpddr6 { sdr: false }, R2, R4, false),
        cfg(MemType::Lpddr6 { sdr: true }, R2, R4, false),
    ]
}

pub struct Tl {
    pub cfg: LinkCfg,
    pub mc: Vec<McCycle>,
    pub phy: Vec<PhyCycle>,
}

impl Tl {
    /// Idle link, initialization done: ratio codes driven, `dfi_init_complete` high from cycle 1.
    pub fn bare(cfg: LinkCfg, n: usize) -> Tl {
        let mut mc = vec![McCycle::default(); n];
        let mut phy = vec![PhyCycle::default(); n];
        for m in mc.iter_mut() {
            m.cmd_freq_ratio = cfg.cmd_ratio.code();
            m.data_freq_ratio = cfg.data_ratio.code();
        }
        for p in phy.iter_mut().skip(1) {
            p.init_complete = true;
        }
        Tl { cfg, mc, phy }
    }

    pub fn rc(&self) -> u64 {
        self.cfg.cmd_ratio.phases() as u64
    }
    pub fn rd(&self) -> u64 {
        self.cfg.data_ratio.phases() as u64
    }
    /// Data clocks per command clock.
    pub fn cc(&self) -> u64 {
        self.rd() / self.rc()
    }

    /// The command words of a command of kind `op`, satisfying the command interface rules of the memory.
    pub fn words(&self, op: u32) -> Vec<u32> {
        let span = self.cfg.mem.cmd_phases(self.cfg.two_n) as usize;
        let mut w: Vec<u32> = (0..span).map(|i| if i == 0 { op } else { 0x10 + i as u32 }).collect();
        match (self.cfg.mem, self.cfg.two_n) {
            (MemType::Ddr5 { rcd: false }, true) => {
                w[1] = w[0];
                w[3] = w[2];
            }
            (MemType::Ddr5 { rcd: true }, true) => {
                for x in w.iter_mut() {
                    *x = (*x & 0x7f) | ((*x & 0x7f) << 7);
                }
            }
            _ => {}
        }
        w
    }

    /// A command at command clock `k` with the given words.
    pub fn put_cmd(&mut self, k: u64, cs: u32, words: &[u32]) {
        let rc = self.rc();
        for (i, w) in words.iter().enumerate() {
            let kk = k + i as u64;
            let ph = &mut self.mc[(kk / rc) as usize].cmd[(kk % rc) as usize];
            ph.cmdaddr = *w;
            // DDR5: `dfi_cs` in the first clock only; LPDDR6: in every clock of the command (s4.3.5.2)
            if i == 0 || matches!(self.cfg.mem, MemType::Lpddr6 { .. }) {
                ph.cs = cs;
            }
        }
    }

    pub fn cmd(&mut self, k: u64, cs: u32, op: u32) {
        let w = self.words(op);
        self.put_cmd(k, cs, &w);
    }

    /// `dfi_wrdata_en` / `dfi_rddata_en` for data clocks `j .. j+n`.
    pub fn en(&mut self, write: bool, j: u64, n: u64, cs: u32) {
        let rd = self.rd();
        for x in j..j + n {
            let d = &mut self.mc[(x / rd) as usize].data[(x % rd) as usize];
            if write {
                d.wrdata_en = true;
                d.wrdata_cs = cs;
            } else {
                d.rddata_en = true;
                d.rddata_cs = cs;
            }
        }
    }

    pub fn valid(&mut self, j: u64, n: u64) {
        let rd = self.rd();
        for x in j..j + n {
            self.phy[(x / rd) as usize].rddata_valid[(x % rd) as usize] = true;
        }
    }

    /// First data clock of the enable of a command at command clock `k`.
    pub fn en_start(&self, write: bool, k: u64) -> u64 {
        let t = &self.cfg.timing;
        (k + self.cfg.mem.cmd_ref_offset(self.cfg.two_n) as u64) * self.cc() + if write { t.tphy_wrlat } else { t.trddata_en } as u64
    }

    pub fn write(&mut self, k: u64, cs: u32) {
        self.cmd(k, cs, OP_WRITE);
        let j = self.en_start(true, k);
        self.en(true, j, self.cfg.timing.dfirw_length as u64, cs);
    }

    pub fn read(&mut self, k: u64, cs: u32) {
        self.cmd(k, cs, OP_READ);
        let j = self.en_start(false, k);
        let n = self.cfg.timing.dfirw_length as u64;
        self.en(false, j, n, cs);
        self.valid(j + 8, n);
    }

    /// `dfi_wck_en` for data clocks `j0 .. j1` (LPDDR5 / LPDDR6).
    pub fn wck(&mut self, j0: u64, j1: u64) {
        let rd = self.rd();
        for x in j0..j1 {
            let d = &mut self.mc[(x / rd) as usize].data[(x % rd) as usize];
            d.wck_en = true;
            d.wck_toggle = 3;
        }
    }

    pub fn run(&self) -> (Vec<Violation>, (u64, u64, u64)) {
        let mut c = Checker::new(self.cfg.clone(), Box::new(classify)).unwrap();
        for (m, p) in self.mc.iter().zip(&self.phy) {
            c.step(m, p);
        }
        (c.violations().to_vec(), c.counts())
    }

    pub fn rules(&self) -> Vec<&'static str> {
        self.run().0.iter().map(|v| v.rule).collect()
    }

    /// Levels over cycles `a..b`.
    pub fn mc_set(&mut self, a: usize, b: usize, f: impl Fn(&mut McCycle)) {
        for m in &mut self.mc[a..b] {
            f(m);
        }
    }
    pub fn phy_set(&mut self, a: usize, b: usize, f: impl Fn(&mut PhyCycle)) {
        for p in &mut self.phy[a..b] {
            f(p);
        }
    }
}

/// A clean run exercising every interface: an initialization, three writes (the last two back to back), three reads, a frequency change, a
/// control and a data low power cycle, a controller update and a PHY update.
pub fn base(cfg: LinkCfg) -> Tl {
    let rc = cfg.cmd_ratio.phases() as u64;
    let span = cfg.mem.cmd_phases(cfg.two_n) as u64;
    let len = cfg.timing.dfirw_length as u64;
    let mut t = Tl::bare(cfg, 300);
    // initialization: init_start 2..8, complete from 5 (the PHY may assert it independently of init_start, s4.1)
    t.phy[0].init_complete = false;
    t.phy_set(1, 5, |p| p.init_complete = false);
    t.mc_set(2, 8, |m| m.init_start = true);
    // traffic: cycles 20..
    let k0 = 20 * rc;
    t.write(k0, 1);
    t.write(k0 + 8 * rc, 1);
    let gap = span.max(len / t.cc());
    t.write(k0 + 8 * rc + gap, 1);
    t.read(k0 + 40 * rc, 1);
    t.read(k0 + 60 * rc, 1);
    t.read(k0 + 80 * rc, 2);
    if t.cfg.mem.has_wck() {
        let rd = t.rd();
        t.wck(18 * rd, 140 * rd);
    }
    // frequency change: request at 150, acknowledge 152, release 156, complete again 158
    t.mc_set(150, 157, |m| m.init_start = true);
    t.phy_set(152, 158, |p| p.init_complete = false);
    // control low power: request 170..180, acknowledge 172..182
    t.mc_set(170, 180, |m| {
        m.lp_ctrl_req = true;
        m.lp_ctrl_wakeup = 2;
    });
    t.phy_set(172, 182, |p| p.lp_ctrl_ack = true);
    // data low power, ignored by the PHY (no acknowledge is legal): request 190..200
    t.mc_set(190, 200, |m| {
        m.lp_data_req = true;
        m.lp_data_wakeup = 1;
    });
    // controller update acknowledged: request 210..216, acknowledge 211..214
    t.mc_set(210, 216, |m| m.ctrlupd_req = true);
    t.phy_set(211, 214, |p| p.ctrlupd_ack = true);
    // PHY update: request 230..238, acknowledge 232..238
    t.phy_set(230, 238, |p| p.phyupd_req = true);
    t.mc_set(232, 238, |m| m.phyupd_ack = true);
    // PHY managed: request 250..262 (type 1), acknowledge 252..260 with a refresh command (the only command allowed) at 254
    t.phy_set(250, 262, |p| {
        p.phymngd_req = true;
        p.phymngd_type = 1;
        p.phymngd_cs_state = 1;
    });
    t.mc_set(252, 260, |m| m.phymngd_ack = true);
    t.cmd(254 * rc, 1, OP_REFRESH);
    // MC to PHY message: request 270..278, acknowledge 272..274
    t.mc_set(270, 278, |m| m.ctrlmsg_req = true);
    t.phy_set(272, 274, |p| p.ctrlmsg_ack = true);
    t
}
