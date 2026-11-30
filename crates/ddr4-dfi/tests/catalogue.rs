// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Catalogue gate + one negative test per DFI rule (docs/ref/dfi/rules.md <-> the checker's registry) and positive tests at the
//! exact limits.

use ddr4_dfi::dfi::{Cmd, CtlCycle, MAX_PH, PhyCycle};
use ddr4_dfi::dfi::Crc;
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
    /// This case on a link with a modified configuration.
    fn cfg_mut(mut self, f: impl FnOnce(&mut DfiCfg)) -> Seq {
        f(&mut self.cfg);
        self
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
    // ---- status: initialization and frequency change
    let mut s = Seq::new(30);
    for i in 0..30 {
        s.c[i].init_start = i < 2;
        s.r[i].init_complete = i >= 3;
    }
    add("DFI-INIT-2", &[], s);
    let mut s = Seq::new(30);
    s.r[1].init_complete = false;
    s.r[0].init_complete = false;
    s.cmd(4, Cmd::act(0, 0, 5));
    add("DFI-INIT-3", &[], s);
    let mut s = Seq::new(30);
    s.r[3].init_complete = false;
    add("DFI-INIT-4", &[], s);
    // a frequency change request at cycle 20 (init_start rises with init_complete high)
    let fc = |n: usize| {
        let mut s = Seq::new(n);
        for i in 0..n {
            s.c[i].init_start = !(10..20).contains(&i);
        }
        s
    };
    let mut s = fc(40);
    for i in 28..40 {
        s.r[i].init_complete = false;
    }
    add("DFI-INIT-5", &[], s);
    let mut s = fc(40);
    for i in 22..25 {
        s.r[i].init_complete = false;
    }
    add("DFI-INIT-6", &[], s);
    let mut s = fc(50);
    for i in 26..50 {
        s.c[i].init_start = false;
    }
    for i in 22..50 {
        s.r[i].init_complete = false;
    }
    add("DFI-INIT-7", &[], s);
    let mut s = fc(40);
    for i in 25..40 {
        s.c[i].init_start = false;
    }
    add("DFI-INIT-8", &[], s);
    let mut s = Seq::new(30);
    for i in 0..30 {
        s.c[i].init_start = false;
        s.r[i].init_complete = true;
    }
    s.cmd(80, Cmd::act(0, 0, 5));
    add("DFI-INIT-9", &[], s);
    let mut s = Seq::new(30).cfg_mut(|c| c.freq_range = 32);
    s.c[10].frequency = 3;
    add("DFI-INIT-10", &[], s);
    let mut s = Seq::new(30).cfg_mut(|c| c.freq_ratio_signal = true);
    for c in &mut s.c {
        c.freq_ratio = 1;
    }
    add("DFI-FRQ-1", &[], s);
    let mut s = Seq::new(30).cfg_mut(|c| c.freq_ratio_signal = true);
    for c in &mut s.c {
        c.freq_ratio = 2;
    }
    for i in [20usize, 21] {
        s.c[i].freq_ratio = 1;
        s.c[i].init_start = false;
    }
    add("DFI-FRQ-2", &[], s);
    // ---- commands (DRAM rules) and CA parity
    let mut s = Seq::new(30);
    s.cmd(20, Cmd { reset_n: false, ..Cmd::act(0, 0, 5) });
    add("DFI-CMD-1", &[], s);
    let mut s = Seq::new(30);
    s.cmd(20, reserved());
    add("DFI-CMD-2", &[], s);
    let mut s = Seq::new(30).cfg_mut(|c| c.ca_parity = true);
    s.cmd(20, Cmd { parity: true, ..Cmd::act(0, 0, 5) });
    add("DFI-PAR-1", &[], s);
    let mut s = Seq::new(40).cfg_mut(|c| c.ca_parity = true);
    s.r[30].ph[0].alert_n = false;
    add("DFI-ALERT-1", &[], s);
    // ---- write data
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
    let mut s = Seq::with_ranks(40, 2);
    s.cmd(8, Cmd::wr(0, 0, 8, false).on(2));
    for i in 0..4 {
        s.wr_en(8 + TW + i);
    }
    add("DFI-WR-5", &[], s);
    // ---- read data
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
    let mut s = Seq::with_ranks(50, 2);
    s.cmd(8, Cmd::rd(0, 0, 8, false).on(1));
    for i in 0..4 {
        s.rd_en_on(8 + RL as usize + i, 2);
        s.valid(8 + RL as usize + i + s.cfg.timing.tphy_rdlat as usize);
    }
    add("DFI-RD-6", &[], s);
    // read data starting on word 1 instead of the rolling pointer 0 (1:4)
    let mut s = Seq::new(60).cfg_mut(|c| c.rolling_read = true);
    s.read(34);
    s.read(51);
    add("DFI-RD-7", &[], s);
    // ---- update interface
    let mut s = Seq::new(40);
    for i in 10..15 {
        s.c[i].ctrlupd_req = true;
    }
    for i in 11..16 {
        s.r[i].ctrlupd_ack = true;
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
    for i in 10..60 {
        s.r[i].phyupd_req = true;
    }
    add("DFI-UPD-4", &[], s);
    let mut s = Seq::new(40);
    for i in 11..14 {
        s.r[i].phyupd_req = true;
    }
    s.c[12].phyupd_ack = true;
    s.c[13].phyupd_ack = true;
    s.cmd(52, Cmd::act(0, 0, 1));
    add("DFI-UPD-5", &[], s);
    let mut s = Seq::new(100);
    for i in 10..80 {
        s.c[i].ctrlupd_req = true;
    }
    add("DFI-UPD-6", &[], s);
    let mut s = Seq::new(40);
    for i in 10..20 {
        s.c[i].ctrlupd_req = true;
    }
    s.r[16].ctrlupd_ack = true;
    add("DFI-UPD-7", &[], s);
    let mut s = Seq::new(100);
    for i in 10..74 {
        s.c[i].ctrlupd_req = true;
    }
    for i in 11..74 {
        s.r[i].ctrlupd_ack = true;
    }
    add("DFI-UPD-8", &[], s);
    let mut s = Seq::new(40);
    for i in 10..16 {
        s.c[i].ctrlupd_req = true;
    }
    s.r[11].ctrlupd_ack = true;
    s.r[12].ctrlupd_ack = true;
    s.cmd(48, Cmd::act(0, 0, 1));
    add("DFI-UPD-9", &[], s);
    let mut s = Seq::new(40);
    for i in 10..15 {
        s.c[i].ctrlupd_req = true;
    }
    for i in 11..14 {
        s.r[i].phyupd_req = true;
    }
    s.c[12].phyupd_ack = true;
    s.c[13].phyupd_ack = true;
    add("DFI-UPD-10", &[], s);
    let mut s = Seq::new(40);
    s.r[10].phyupd_req = true;
    s.r[11].phyupd_req = true;
    add("DFI-UPD-11", &[], s);
    let mut s = Seq::new(70);
    for i in 10..70 {
        s.r[i].phyupd_req = true;
    }
    for i in 12..70 {
        s.c[i].phyupd_ack = true;
    }
    add("DFI-UPD-12", &[], s);
    let mut s = Seq::new(40);
    for i in 10..16 {
        s.r[i].phyupd_req = true;
        s.r[i].phyupd_type = (i >= 12) as u8;
    }
    for i in 11..16 {
        s.c[i].phyupd_ack = true;
    }
    add("DFI-UPD-13", &[], s);
    let mut s = Seq::new(40);
    for i in 10..13 {
        s.r[i].phyupd_req = true;
    }
    for i in 11..16 {
        s.c[i].phyupd_ack = true;
    }
    add("DFI-UPD-15", &[], s);
    let mut s = Seq::new(40);
    s.write(40);
    for i in 11..15 {
        s.c[i].ctrlupd_req = true;
    }
    add("DFI-UPD-16", &[], s);
    // ---- low power
    let mut s = Seq::new(40);
    s.r[10].lp_ack = true;
    add("DFI-LP-1", &[], s);
    let mut s = Seq::new(40);
    s.c[10].lp_ctrl_req = true;
    s.c[11].lp_ctrl_req = true;
    add("DFI-LP-2", &[], s);
    let mut s = Seq::new(60);
    for i in 10..31 {
        s.c[i].lp_ctrl_req = true;
    }
    for i in 25..31 {
        s.r[i].lp_ack = true;
    }
    add("DFI-LP-3", &[], s);
    let mut s = Seq::new(40);
    for i in 10..16 {
        s.c[i].lp_ctrl_req = true;
        s.r[i].lp_ack = true;
    }
    s.c[12].ph[1].cmd = Cmd::act(0, 0, 1);
    add("DFI-LP-4", &[], s);
    let mut s = Seq::new(40);
    for i in 10..16 {
        s.c[i].lp_data_req = true;
        s.r[i].lp_ack = true;
    }
    s.write(48);
    add("DFI-LP-5", &[], s);
    let mut s = Seq::new(60);
    for i in 10..31 {
        s.c[i].lp_ctrl_req = true;
        s.c[i].lp_wakeup = if i < 12 { 3 } else { 5 };
    }
    add("DFI-LP-6", &[], s);
    let mut s = Seq::new(60);
    for i in 10..31 {
        s.c[i].lp_ctrl_req = true;
        s.c[i].lp_wakeup = if i < 14 {
            4
        } else if i < 16 {
            6
        } else {
            5
        };
    }
    for i in 12..31 {
        s.r[i].lp_ack = true;
    }
    add("DFI-LP-7", &[], s);
    let mut s = Seq::new(60);
    for i in 10..21 {
        s.c[i].lp_ctrl_req = true;
        s.c[i].lp_data_req = i < 15;
    }
    for i in 12..21 {
        s.r[i].lp_ack = true;
    }
    add("DFI-LP-8", &[], s);
    let mut s = Seq::new(60);
    for i in 10..31 {
        s.c[i].lp_ctrl_req = true;
    }
    for i in 12..17 {
        s.r[i].lp_ack = true;
    }
    add("DFI-LP-10", &[], s);
    // ---- training
    let mut s = Seq::new(40);
    for i in 0..40 {
        s.c[i].wrlvl_en = true;
    }
    for i in 2..40 {
        s.r[i].wrlvl_resp = 0xff;
    }
    add("DFI-TRN-1", &[], s);
    let mut s = Seq::new(40);
    s.r[20].wrlvl_resp = 0xff;
    add("DFI-TRN-2", &[], s);
    let mut s = Seq::new(40);
    s.r[20].rdlvl_resp = 0xff;
    add("DFI-TRN-3", &[], s);
    let mut s = Seq::new(40);
    for i in 20..26 {
        s.c[i].wrlvl_en = true;
    }
    add("DFI-TRN-6", &[], s);
    let mut s = Seq::new(40).cfg_mut(|c| c.timing.twrlvl_max = 5);
    for i in 10..40 {
        s.c[i].wrlvl_en = true;
    }
    add("DFI-TRN-7", &[], s);
    let mut s = Seq::new(40);
    s.c[20].wrlvl_strobe = true;
    add("DFI-TRN-8", &[], s);
    let mut s = Seq::new(40);
    for i in 20..31 {
        s.c[i].wrlvl_en = true;
    }
    s.c[21].wrlvl_strobe = true;
    s.r[25].wrlvl_resp = 0xff;
    s.r[26].wrlvl_resp = 0xff;
    add("DFI-TRN-9", &[], s);
    let mut s = Seq::new(60);
    for i in 20..31 {
        s.c[i].rdlvl_en = true;
    }
    s.read(80);
    s.r[27].rdlvl_resp = 0xff;
    s.r[28].rdlvl_resp = 0xff;
    add("DFI-TRN-11", &[], s);
    let mut s = Seq::new(70);
    for i in 20..41 {
        s.c[i].rdlvl_en = true;
    }
    s.read(84);
    s.read(88);
    for i in 38..41 {
        s.r[i].rdlvl_resp = 0xff;
    }
    add("DFI-TRN-12", &[], s);
    let mut s = Seq::new(60);
    for i in 20..31 {
        s.c[i].rdlvl_en = true;
        s.c[i].lvl_pattern = if i >= 25 { 3 } else { 0 };
    }
    s.r[28].rdlvl_resp = 0xff;
    s.r[29].rdlvl_resp = 0xff;
    add("DFI-TRN-13", &[], s);
    let mut s = Seq::new(40);
    s.r[20].err = true;
    s.r[20].err_info = 3;
    add("DFI-ERR-1", &[], s);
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
    // the last column is the version applicability (docs/ref/dfi/versions.md) and equals the registry's `vers`
    for r in RULES {
        let row = md.lines().find(|l| l.starts_with(&format!("| {} |", r.id))).unwrap();
        let cols: Vec<&str> = row.split('|').map(str::trim).collect();
        assert_eq!(cols[5], r.vers, "{}: versions column", r.id);
        assert!(!r.vers.is_empty());
    }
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
    // update handshake held exactly tctrlupd_min, acknowledged at once, the acknowledge ends before the request
    for i in 70..74 {
        s.c[i].ctrlupd_req = true;
    }
    s.r[71].ctrlupd_ack = true;
    s.r[72].ctrlupd_ack = true;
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

#[test]
fn frequency_change_acknowledged_and_ignored_are_clean() {
    // acknowledged: init_start rises at 20 with init_complete high, complete falls at 22, start falls at 30, complete back at 36
    let mut s = Seq::new(120);
    for i in 0..120 {
        s.c[i].init_start = !(10..20).contains(&i) && !(30..60).contains(&i);
    }
    for i in 22..36 {
        s.r[i].init_complete = false;
    }
    // ignored: init_start held for exactly tinit_start (8) cycles at 60 while complete stays high
    for i in 60..68 {
        s.c[i].init_start = true;
    }
    for i in 68..100 {
        s.c[i].init_start = false;
    }
    for i in 100..120 {
        s.c[i].init_start = true;
    }
    for i in 100..120 {
        s.c[i].init_start = i < 108;
    }
    let got = s.run();
    assert!(got.is_empty(), "{got:?}");
}

#[test]
fn legal_phy_update_ctrl_update_and_low_power_are_clean() {
    let mut s = Seq::new(200);
    // PHY update type 2: request at 20, acknowledged at 25, request ends 40 clocks after (limit 64)
    for i in 20..66 {
        s.r[i].phyupd_req = true;
        s.r[i].phyupd_type = 2;
    }
    for i in 25..66 {
        s.c[i].phyupd_ack = true;
    }
    // control update that the PHY ignores, held exactly tctrlupd_max
    for i in 80..80 + s.cfg.timing.tctrlupd_max as usize {
        s.c[i].ctrlupd_req = true;
    }
    // data and control low power requests together, acknowledged late, wakeup raised after the acknowledge, released together
    for i in 150..170 {
        s.c[i].lp_ctrl_req = true;
        s.c[i].lp_data_req = true;
        s.c[i].lp_wakeup = if i < 156 { 2 } else { 5 };
    }
    for i in 156..170 {
        s.r[i].lp_ack = true;
    }
    // a request the PHY ignores, withdrawn after tlp_resp
    for i in 180..180 + s.cfg.timing.tlp_resp as usize {
        s.c[i].lp_ctrl_req = true;
    }
    let got = s.run();
    assert!(got.is_empty(), "{got:?}");
}

#[test]
fn parity_crc_and_rolling_reads_are_clean() {
    let mut s = Seq::new(120).cfg_mut(|c| {
        c.ca_parity = true;
        c.crc = Crc::Mc;
        c.rolling_read = true;
    });
    // ACT at (row 5): address ones 2, act_n 0: even; WR col 8 BL8: A12, A3 plus the RAS/CAS/WE bits 1/0/0 (A16): odd count
    let act = Cmd::act(0, 0, 5);
    s.cmd(8, act);
    let wr = Cmd::wr(0, 0, 8, false);
    let par = |c: &Cmd| ((c.address & 0x3ffff).count_ones() + c.act_n as u32 + (c.bg & 3).count_ones() + (c.ba & 3).count_ones() + (c.cid & 7).count_ones()) & 1 == 1;
    s.cmd(12, Cmd { parity: par(&wr), ..wr });
    // a CRC write: the enable lasts BL/2 + 1 clocks
    for i in 0..5 {
        s.wr_en(12 + TW + i);
    }
    // reads starting on word 0 (valid on phase 0)
    s.read(34);
    s.read(50);
    for c in &mut s.c {
        for ph in c.ph.iter_mut() {
            if ph.cmd.cs != 0 {
                ph.cmd.parity = par(&ph.cmd);
            }
        }
    }
    // an alert for the command, inside the window
    s.r[5].ph[2].alert_n = false;
    s.r[6].ph[2].alert_n = false;
    let got = s.run();
    assert!(got.is_empty(), "{got:?}");
}

#[test]
fn legal_default_configuration_gates_stay_off() {
    // the new rules that need a feature are silent without it: alerts, parity, a ratio signal, a frequency signal, rolling order
    let mut s = Seq::new(60);
    s.r[30].ph[0].alert_n = false;
    s.cmd(20, Cmd { parity: true, ..Cmd::act(0, 0, 5) });
    s.c[10].frequency = 7;
    s.c[11].freq_ratio = 3;
    let got = s.run();
    assert!(got.is_empty(), "{got:?}");
}

#[test]
fn spec_parameter_ranges() {
    let c = cfg();
    assert!(c.validate().is_ok());
    let mut bad = c;
    bad.timing.tlp_resp = 8;
    assert!(bad.validate().is_err());
    let mut bad = c;
    bad.timing.tctrlupd_min = 0;
    assert!(bad.validate().is_err());
    let mut bad = c;
    bad.timing.tphy_paritylat = 3;
    assert!(bad.validate().is_err());
}
