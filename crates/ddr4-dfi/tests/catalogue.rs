// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Catalogue gate + one negative test per DFI rule (docs/ref/dfi/rules.md <-> the checker's registry) and positive tests at the
//! exact limits.

use ddr4_dfi::dfi::{Cmd, CtlCycle, MAX_PH, PhyCycle};
use ddr4_dfi::{DfiCfg, DfiChecker, RULES};
use std::collections::BTreeSet;

const WL: u32 = 12;
const RL: u32 = 18;
/// tphy_wrlat of the 1:4 link: WL + tctrl_delay - wr_path = WL - 1
const TW: usize = 11;

fn cfg() -> DfiCfg {
    DfiCfg::new(4, 8, WL, RL)
}

/// A list of DFI cycles (what the controller and the PHY drove), legal and idle until a case edits it.
struct Seq {
    cfg: DfiCfg,
    c: Vec<CtlCycle>,
    r: Vec<PhyCycle>,
}

impl Seq {
    fn new(n: usize) -> Seq {
        Seq::with_ranks(n, 1)
    }
    fn with_ranks(n: usize, ranks: usize) -> Seq {
        let cfg = cfg().with_ranks(ranks);
        let mut s = Seq {
            cfg,
            c: vec![CtlCycle::idle(true, true); n],
            r: vec![PhyCycle::default(); n],
        };
        for i in 0..n {
            s.c[i].init_start = true;
            s.r[i].init_complete = i >= 2;
        }
        s
    }
    fn cmd(&mut self, g: usize, cmd: Cmd) {
        self.c[g / 4].ph[g % 4].cmd = cmd;
    }
    fn wr_en(&mut self, g: usize) {
        let p = &mut self.c[g / 4].ph[g % 4];
        p.wrdata_en = true;
        p.wrdata_cs = 1;
    }
    fn rd_en(&mut self, g: usize) {
        let p = &mut self.c[g / 4].ph[g % 4];
        p.rddata_en = true;
        p.rddata_cs = 1;
    }
    fn rd_en_on(&mut self, g: usize, cs: u8) {
        let p = &mut self.c[g / 4].ph[g % 4];
        p.rddata_en = true;
        p.rddata_cs = cs;
    }
    fn valid(&mut self, g: usize) {
        self.r[g / 4].ph[g % 4].rddata_valid = true;
    }
    /// A legal write at `g`: command, enables at +tphy_wrlat for BL/2 clocks.
    fn write(&mut self, g: usize) {
        self.cmd(g, Cmd::wr(0, 0, 8, false));
        for i in 0..4 {
            self.wr_en(g + TW + i);
        }
    }
    fn read(&mut self, g: usize) {
        self.cmd(g, Cmd::rd(0, 0, 8, false));
        for i in 0..4 {
            self.rd_en(g + RL as usize + i);
            self.valid(g + RL as usize + i + self.cfg.timing.tphy_rdlat as usize);
        }
    }
    fn run(&self) -> BTreeSet<&'static str> {
        let mut chk = DfiChecker::new(self.cfg);
        let mut got = BTreeSet::new();
        for (c, r) in self.c.iter().zip(&self.r) {
            for v in chk.check(c, r) {
                got.insert(v.rule);
            }
        }
        got
    }
}

fn set(ids: &[&'static str]) -> BTreeSet<&'static str> {
    ids.iter().copied().collect()
}

fn reserved() -> Cmd {
    Cmd {
        cs: 1,
        act_n: true,
        address: 0b011 << 14,
        ..Cmd::idle(true, true)
    }
}

/// (rule, expected set of reported rules, case builder)
fn negatives() -> Vec<(&'static str, BTreeSet<&'static str>, Seq)> {
    let mut v: Vec<(&'static str, BTreeSet<&'static str>, Seq)> = Vec::new();
    let mut add = |id: &'static str, extra: &[&'static str], s: Seq| {
        let mut e = set(extra);
        e.insert(id);
        v.push((id, e, s));
    };
    // status
    let mut s = Seq::new(30);
    for c in &mut s.c {
        c.init_start = false;
    }
    add("DFI-INIT-1", &[], s);
    let mut s = Seq::new(30);
    for i in 4..30 {
        s.c[i].init_start = false;
        s.r[i].init_complete = i >= 12;
    }
    for i in 0..4 {
        s.r[i].init_complete = false;
    }
    add("DFI-INIT-2", &[], s);
    let mut s = Seq::new(30);
    s.r[3].init_complete = false;
    s.r[4].init_complete = false;
    for i in 5..30 {
        s.r[i].init_complete = true;
    }
    add("DFI-INIT-4", &[], s);
    let mut s = Seq::new(30);
    s.r[1].init_complete = false;
    s.r[0].init_complete = false;
    s.cmd(4, Cmd::act(0, 0, 5));
    add("DFI-INIT-3", &[], s);
    // commands
    let mut s = Seq::new(30);
    s.cmd(20, Cmd { reset_n: false, ..Cmd::act(0, 0, 5) });
    add("DFI-CMD-1", &[], s);
    let mut s = Seq::new(30);
    s.cmd(20, reserved());
    add("DFI-CMD-2", &[], s);
    let mut s = Seq::new(30);
    s.cmd(20, Cmd::act(0, 0, 5));
    s.c[5].ph[0].dram_clk_disable = true;
    add("DFI-CMD-3", &[], s);
    // write data
    let mut s = Seq::new(40);
    s.cmd(8, Cmd::wr(0, 0, 8, false));
    for i in 0..4 {
        s.wr_en(8 + TW - 2 + i);
    }
    add("DFI-WR-1", &[], s);
    let mut s = Seq::new(40);
    for i in 0..4 {
        s.wr_en(20 + i);
    }
    add("DFI-WR-2", &[], s);
    let mut s = Seq::new(40);
    s.cmd(8, Cmd::wr(0, 0, 8, false));
    for i in 0..3 {
        s.wr_en(8 + TW + i);
    }
    add("DFI-WR-3", &[], s);
    let mut s = Seq::new(40);
    s.write(8);
    s.c[(8 + TW + 1) / 4].ph[(8 + TW + 1) % 4].wrdata_cs = 0;
    add("DFI-WR-4", &[], s);
    // read data
    let mut s = Seq::new(50);
    s.cmd(8, Cmd::rd(0, 0, 8, false));
    for i in 0..4 {
        s.rd_en(8 + RL as usize - 2 + i);
        s.valid(8 + RL as usize - 2 + i + s.cfg.timing.tphy_rdlat as usize);
    }
    add("DFI-RD-1", &[], s);
    let mut s = Seq::new(50);
    for i in 0..4 {
        s.rd_en(20 + i);
        s.valid(20 + i + s.cfg.timing.tphy_rdlat as usize);
    }
    add("DFI-RD-2", &[], s);
    let mut s = Seq::new(50);
    s.cmd(8, Cmd::rd(0, 0, 8, false));
    for i in 0..3 {
        s.rd_en(8 + RL as usize + i);
        s.valid(8 + RL as usize + i + s.cfg.timing.tphy_rdlat as usize);
    }
    add("DFI-RD-3", &[], s);
    let mut s = Seq::new(60);
    s.cmd(8, Cmd::rd(0, 0, 8, false));
    for i in 0..4 {
        s.rd_en(8 + RL as usize + i);
        s.valid(8 + RL as usize + i + s.cfg.timing.tphy_rdlat as usize + 3);
    }
    add("DFI-RD-4", &[], s);
    let mut s = Seq::new(50);
    s.valid(30);
    add("DFI-RD-5", &[], s);
    // two ranks: the data enable names another rank than the command
    let mut s = Seq::with_ranks(40, 2);
    s.cmd(8, Cmd::wr(0, 0, 8, false).on(2));
    for i in 0..4 {
        s.wr_en(8 + TW + i);
    }
    add("DFI-WR-5", &[], s);
    let mut s = Seq::with_ranks(50, 2);
    s.cmd(8, Cmd::rd(0, 0, 8, false).on(1));
    for i in 0..4 {
        s.rd_en_on(8 + RL as usize + i, 2);
        s.valid(8 + RL as usize + i + s.cfg.timing.tphy_rdlat as usize);
    }
    add("DFI-RD-6", &[], s);
    // update
    let mut s = Seq::new(40);
    for i in 10..15 {
        s.c[i].ctrlupd_req = true;
    }
    add("DFI-UPD-1", &[], s);
    let mut s = Seq::new(40);
    s.r[10].ctrlupd_ack = true;
    add("DFI-UPD-2", &[], s);
    let mut s = Seq::new(40);
    s.c[10].ctrlupd_req = true;
    s.c[11].ctrlupd_req = true;
    s.r[11].ctrlupd_ack = true;
    add("DFI-UPD-3", &[], s);
    let mut s = Seq::new(60);
    for i in 10..40 {
        s.r[i].phyupd_req = true;
    }
    add("DFI-UPD-4", &[], s);
    let mut s = Seq::new(40);
    s.c[12].phyupd_ack = true;
    s.cmd(48, Cmd::act(0, 0, 1));
    s.c[12].ph[0].cmd = Cmd::act(0, 0, 1);
    s.r[11].phyupd_req = true;
    s.r[12].phyupd_req = true;
    add("DFI-UPD-5", &[], s);
    // low power
    let mut s = Seq::new(40);
    s.r[10].lp_ack = true;
    add("DFI-LP-1", &[], s);
    let mut s = Seq::new(40);
    s.c[10].lp_ctrl_req = true;
    s.c[11].lp_ctrl_req = true;
    add("DFI-LP-2", &[], s);
    let mut s = Seq::new(60);
    for i in 10..40 {
        s.c[i].lp_ctrl_req = true;
    }
    add("DFI-LP-3", &[], s);
    let mut s = Seq::new(40);
    for i in 10..16 {
        s.c[i].lp_ctrl_req = true;
        s.r[i].lp_ack = true;
    }
    s.c[12].ph[1].cmd = Cmd::act(0, 0, 1);
    add("DFI-LP-4", &[], s);
    // training
    let mut s = Seq::new(40);
    s.c[0].wrlvl_en = true;
    add("DFI-TRN-1", &[], s);
    let mut s = Seq::new(40);
    s.r[20].wrlvl_resp = 0xff;
    add("DFI-TRN-2", &[], s);
    let mut s = Seq::new(40);
    s.r[20].rdlvl_resp = 0xff;
    add("DFI-TRN-3", &[], s);
    let mut s = Seq::new(40);
    s.c[20].rdlvl_en = true;
    s.c[20].ph[1].wrdata_en = true;
    s.c[20].ph[1].wrdata_cs = 1;
    add("DFI-TRN-4", &["DFI-WR-2"], s);
    let mut s = Seq::new(40);
    s.c[20].wrlvl_en = true;
    s.c[20].rdlvl_en = true;
    add("DFI-TRN-5", &[], s);
    let mut s = Seq::new(40);
    s.c[20].ctl_unknown = true;
    add("DFI-X-1", &[], s);
    v
}

#[test]
fn registry_matches_catalogue() {
    let md = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/dfi/rules.md")).unwrap();
    let doc: Vec<&str> = md
        .lines()
        .filter_map(|l| l.strip_prefix("| DFI-"))
        .map(|l| l.split(" |").next().unwrap())
        .map(|id| &*Box::leak(format!("DFI-{id}").into_boxed_str()))
        .collect();
    let reg: Vec<&str> = RULES.iter().map(|r| r.id).collect();
    assert_eq!(doc, reg, "docs/ref/dfi/rules.md and rules::RULES differ");
    let n = md.lines().find(|l| l.ends_with(" rules.")).unwrap();
    assert!(n.starts_with(&format!("{} rules", RULES.len())), "rule count line: {n}");
}

#[test]
fn every_rule_has_a_negative_test() {
    let cases = negatives();
    for r in RULES {
        assert!(cases.iter().any(|c| c.0 == r.id), "no negative test for {}", r.id);
    }
    assert_eq!(cases.len(), RULES.len());
}

#[test]
fn each_negative_reports_its_rule() {
    for (id, expect, seq) in negatives() {
        let got = seq.run();
        assert!(got.contains(id), "{id}: not reported, got {got:?}");
        assert_eq!(got, expect, "{id}: reported set");
    }
}

#[test]
fn legal_traffic_is_clean() {
    let mut s = Seq::new(120);
    s.write(8);
    s.write(12);
    s.read(40);
    s.read(44);
    s.read(48);
    // update handshake held exactly tctrlupd_min, acknowledged at once
    for i in 70..74 {
        s.c[i].ctrlupd_req = true;
    }
    s.r[71].ctrlupd_ack = true;
    s.r[72].ctrlupd_ack = true;
    s.r[73].ctrlupd_ack = true;
    // PHY update acknowledged at exactly tphyupd_resp
    let resp = s.cfg.timing.tphyupd_resp as usize;
    for i in 80..80 + resp + 1 {
        s.r[i].phyupd_req = true;
    }
    s.c[80 + resp].phyupd_ack = true;
    // low power acknowledged at exactly tlp_resp
    let lr = s.cfg.timing.tlp_resp as usize;
    for i in 90..90 + lr + 3 {
        s.c[i].lp_ctrl_req = true;
    }
    for i in 90 + lr..90 + lr + 3 {
        s.r[i].lp_ack = true;
    }
    // leveling
    for i in 100..106 {
        s.c[i].wrlvl_en = true;
    }
    s.r[104].wrlvl_resp = 0xff;
    s.r[105].wrlvl_resp = 0xff;
    s.r[106].wrlvl_resp = 0xff;
    let got = s.run();
    assert!(got.is_empty(), "{got:?}");
    let _ = MAX_PH;
}

#[test]
fn two_rank_traffic_is_clean() {
    // writes and reads on both ranks with the matching data-enable rank
    let mut s = Seq::with_ranks(120, 2);
    for (k, rk) in [(8usize, 1u8), (24, 2), (40, 1)] {
        s.cmd(k, Cmd::wr(0, 0, 8, false).on(rk));
        for i in 0..4 {
            let p = &mut s.c[(k + TW + i) / 4].ph[(k + TW + i) % 4];
            p.wrdata_en = true;
            p.wrdata_cs = rk;
        }
    }
    for (k, rk) in [(60usize, 2u8), (76, 1)] {
        s.cmd(k, Cmd::rd(0, 0, 8, false).on(rk));
        for i in 0..4 {
            s.rd_en_on(k + RL as usize + i, rk);
            s.valid(k + RL as usize + i + s.cfg.timing.tphy_rdlat as usize);
        }
    }
    assert!(s.run().is_empty(), "{:?}", s.run());
}
