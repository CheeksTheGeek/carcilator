// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Positive runs on every memory type and one negative run per rule: a fault run counts only if its own rule ID is reported.

mod common;

use common::*;
use dfi::{MemType, RULES, Ratio};

fn lp5() -> dfi::LinkCfg {
    cfg(MemType::Lpddr5, Ratio::R1, Ratio::R4, false)
}
fn ddr5() -> dfi::LinkCfg {
    cfg(MemType::Ddr5 { rcd: false }, Ratio::R2, Ratio::R4, false)
}

fn bare(c: dfi::LinkCfg) -> Tl {
    Tl::bare(c, 200)
}

/// One faulty timeline per rule.
fn cases() -> Vec<(&'static str, Tl)> {
    let mut v: Vec<(&'static str, Tl)> = Vec::new();
    // initialization, frequency change, sleep
    let mut t = bare(lp5());
    t.phy_set(10, 14, |p| p.init_complete = false);
    t.cmd(11, 1, OP_OTHER);
    v.push(("DFI6-INIT-1", t));
    let mut t = bare(lp5());
    t.mc_set(10, 14, |m| {
        m.init_start = true;
        m.cmd_freq_ratio = 7;
    });
    v.push(("DFI6-INIT-2", t));
    let mut t = bare(lp5());
    t.mc_set(10, 40, |m| m.init_start = true);
    v.push(("DFI6-INIT-3", t));
    let mut t = bare(lp5());
    t.phy_set(10, 200, |p| p.init_complete = false);
    v.push(("DFI6-INIT-4", t));
    let mut t = bare(lp5());
    t.mc_set(10, 30, |m| m.init_start = true);
    t.phy_set(12, 20, |p| p.init_complete = false);
    v.push(("DFI6-INIT-5", t));
    let mut t = bare(lp5());
    t.mc_set(10, 14, |m| m.init_start = true);
    t.phy_set(12, 100, |p| p.init_complete = false);
    v.push(("DFI6-INIT-6", t));
    let mut t = bare(lp5());
    t.mc_set(10, 30, |m| m.init_start = true);
    t.mc_set(20, 30, |m| m.frequency = 3);
    v.push(("DFI6-INIT-7", t));
    let mut t = bare(lp5());
    t.mc_set(10, 14, |m| m.init_start = true);
    t.cmd(11, 1, OP_OTHER);
    v.push(("DFI6-INIT-8", t));
    // command interface
    let mut t = bare(ddr5());
    t.cmd(20, 1, OP_OTHER);
    t.mc[10].cmd[1].cs = 1;
    v.push(("DFI6-CA-1", t));
    // LPDDR6: the chip select is driven in both clocks of a DDR command (F31 to F34); dropping it in the second one is the violation
    let mut t = bare(cfg(MemType::Lpddr6 { sdr: false }, Ratio::R2, Ratio::R4, false));
    t.cmd(20, 1, OP_OTHER);
    t.mc[10].cmd[1].cs = 0;
    v.push(("DFI6-CA-1", t));
    // and in the SDR mode (F35 to F38) in the second to fourth clock of the four
    let mut t = bare(cfg(MemType::Lpddr6 { sdr: true }, Ratio::R2, Ratio::R4, false));
    t.cmd(20, 1, OP_OTHER);
    t.mc[11].cmd[0].cs = 0;
    v.push(("DFI6-CA-1", t));
    let mut t = bare(cfg(MemType::Ddr5 { rcd: false }, Ratio::R2, Ratio::R4, true));
    t.put_cmd(20, 1, &[OP_OTHER, 0x11, 0x12, 0x13]);
    v.push(("DFI6-CA-2", t));
    let mut t = bare(cfg(MemType::Ddr5 { rcd: true }, Ratio::R2, Ratio::R4, true));
    t.put_cmd(20, 1, &[OP_OTHER, 0x10, 0x11, 0x12]);
    v.push(("DFI6-CA-3", t));
    let mut c = ddr5();
    c.cmd_en = Some(2);
    let mut t = bare(c);
    t.cmd(20, 1, OP_OTHER);
    v.push(("DFI6-CMDEN-1", t));
    // write data (WCK held so that only the rule under test fires)
    for (rule, kind) in [("DFI6-WR-1", 1), ("DFI6-WR-2", 2), ("DFI6-WR-3", 3), ("DFI6-WR-4", 4)] {
        let mut t = bare(lp5());
        t.wck(0, 800);
        match kind {
            1 => {
                t.cmd(40, 1, OP_WRITE);
                let j = t.en_start(true, 40) + 1;
                t.en(true, j, 4, 1);
            }
            2 => t.en(true, 200, 4, 1),
            3 => {
                t.cmd(40, 1, OP_WRITE);
                let j = t.en_start(true, 40);
                t.en(true, j, 3, 1);
            }
            _ => {
                t.cmd(40, 1, OP_WRITE);
                let j = t.en_start(true, 40);
                t.en(true, j, 4, 2);
            }
        }
        v.push((rule, t));
    }
    for (rule, kind) in [("DFI6-RD-1", 1), ("DFI6-RD-2", 2), ("DFI6-RD-3", 3), ("DFI6-RD-4", 4), ("DFI6-RD-5", 5), ("DFI6-RD-6", 6)] {
        let mut t = bare(lp5());
        t.wck(0, 800);
        let j = t.en_start(false, 40);
        match kind {
            1 => {
                t.cmd(40, 1, OP_READ);
                t.en(false, j + 1, 4, 1);
                t.valid(j + 9, 4);
            }
            2 => {
                t.en(false, 200, 4, 1);
                t.valid(208, 4);
            }
            3 => {
                t.cmd(40, 1, OP_READ);
                t.en(false, j, 3, 1);
                t.valid(j + 8, 3);
            }
            4 => {
                t.cmd(40, 1, OP_READ);
                t.en(false, j, 4, 1);
                t.valid(j + 30, 4);
            }
            5 => {
                t.valid(300, 2);
            }
            _ => {
                t.cmd(40, 1, OP_READ);
                t.en(false, j, 4, 2);
                t.valid(j + 8, 4);
            }
        }
        v.push((rule, t));
    }
    let mut c = lp5();
    c.rolling_read = true;
    let mut t = bare(c);
    t.wck(0, 800);
    t.valid(40 * 4, 1);
    t.valid(40 * 4 + 2, 1);
    v.push(("DFI6-RD-7", t));
    // WCK
    let mut t = bare(ddr5());
    t.mc[10].data[0].wck_en = true;
    v.push(("DFI6-WCK-1", t));
    let mut t = bare(lp5());
    t.mc_set(10, 14, |m| m.init_start = true);
    t.mc[11].data[0].wck_en = true;
    v.push(("DFI6-WCK-2", t));
    let mut t = bare(lp5());
    t.write(40, 1);
    v.push(("DFI6-WCK-3", t));
    // low power: the same eight faults on the control and the data interface
    for data in [false, true] {
        let p = if data { "DFI6-LPD-" } else { "DFI6-LPC-" };
        let name = |n: u32| -> &'static str { Box::leak(format!("{p}{n}").into_boxed_str()) };
        let req = move |t: &mut Tl, a: usize, b: usize, w: u8| {
            t.mc_set(a, b, |m| {
                if data {
                    m.lp_data_req = true;
                    m.lp_data_wakeup = w;
                } else {
                    m.lp_ctrl_req = true;
                    m.lp_ctrl_wakeup = w;
                }
            })
        };
        let ack = move |t: &mut Tl, a: usize, b: usize| {
            t.phy_set(a, b, |p| {
                if data {
                    p.lp_data_ack = true
                } else {
                    p.lp_ctrl_ack = true
                }
            })
        };
        let mut t = bare(lp5());
        ack(&mut t, 10, 12);
        v.push((name(1), t));
        let mut t = bare(lp5());
        req(&mut t, 10, 12, 0);
        v.push((name(2), t));
        let mut t = bare(lp5());
        req(&mut t, 10, 30, 0);
        ack(&mut t, 25, 31);
        v.push((name(3), t));
        let mut t = bare(lp5());
        req(&mut t, 10, 30, 0);
        ack(&mut t, 12, 15);
        v.push((name(4), t));
        let mut t = bare(lp5());
        req(&mut t, 10, 30, 0);
        ack(&mut t, 12, 60);
        v.push((name(5), t));
        let mut t = bare(lp5());
        req(&mut t, 10, 12, 0);
        req(&mut t, 12, 30, 1);
        v.push((name(6), t));
        let mut t = bare(lp5());
        req(&mut t, 10, 20, 3);
        req(&mut t, 20, 30, 1);
        ack(&mut t, 12, 31);
        v.push((name(7), t));
        let mut t = bare(lp5());
        req(&mut t, 10, 30, 0);
        if data {
            t.en(false, 15 * 4, 1, 1);
        } else {
            t.cmd(15, 1, OP_OTHER);
        }
        v.push((name(8), t));
    }
    // updates
    let mut t = bare(lp5());
    t.phy_set(10, 12, |p| p.ctrlupd_ack = true);
    v.push(("DFI6-UPD-1", t));
    let mut t = bare(lp5());
    t.mc_set(10, 16, |m| m.ctrlupd_req = true);
    t.phy_set(11, 14, |p| p.ctrlupd_ack = true);
    t.cmd(12, 1, OP_OTHER);
    v.push(("DFI6-UPD-2", t));
    let mut t = bare(lp5());
    t.mc_set(10, 12, |m| m.ctrlupd_req = true);
    v.push(("DFI6-UPD-3", t));
    let mut t = bare(lp5());
    t.mc_set(10, 90, |m| m.ctrlupd_req = true);
    v.push(("DFI6-UPD-4", t));
    let mut t = bare(lp5());
    t.phy_set(10, 60, |p| p.phyupd_req = true);
    v.push(("DFI6-UPD-5", t));
    let mut t = bare(lp5());
    t.phy_set(10, 30, |p| p.phyupd_req = true);
    t.mc_set(12, 30, |m| m.phyupd_ack = true);
    t.cmd(15, 1, OP_OTHER);
    v.push(("DFI6-UPD-6", t));
    // PHY managed interface
    let mut t = bare(lp5());
    t.phy_set(10, 60, |p| p.phymngd_req = true);
    v.push(("DFI6-PHM-1", t));
    let mut t = bare(lp5());
    t.phy_set(10, 30, |p| p.phymngd_req = true);
    t.phy_set(15, 30, |p| p.phymngd_type = 1);
    t.mc_set(11, 40, |m| m.phymngd_ack = true);
    v.push(("DFI6-PHM-2", t));
    let mut t = bare(lp5());
    t.phy_set(10, 100, |p| p.phymngd_req = true);
    t.mc_set(12, 100, |m| m.phymngd_ack = true);
    v.push(("DFI6-PHM-3", t));
    let mut t = bare(lp5());
    t.phy_set(10, 30, |p| p.phymngd_req = true);
    t.mc_set(10, 30, |m| m.phymngd_ack = true);
    t.cmd(12, 1, OP_OTHER);
    v.push(("DFI6-PHM-4", t));
    // MC to PHY message
    let mut t = bare(lp5());
    t.mc_set(10, 60, |m| m.ctrlmsg_req = true);
    t.phy_set(40, 42, |p| p.ctrlmsg_ack = true);
    v.push(("DFI6-MSG-1", t));
    let mut t = bare(lp5());
    t.mc_set(10, 14, |m| m.ctrlmsg_req = true);
    t.phy_set(12, 16, |p| p.ctrlmsg_ack = true);
    v.push(("DFI6-MSG-2", t));
    let mut t = bare(lp5());
    t.mc_set(10, 60, |m| m.ctrlmsg_req = true);
    t.phy_set(12, 40, |p| p.ctrlmsg_ack = true);
    v.push(("DFI6-MSG-3", t));
    v
}

#[test]
fn positive_runs_are_clean_on_every_memory_type() {
    for c in configs() {
        let name = format!("{} {}:{} 2n={}", c.mem.name(), c.cmd_ratio.phases(), c.data_ratio.phases(), c.two_n);
        let t = base(c);
        let (v, counts) = t.run();
        assert!(v.is_empty(), "{name}: {:#?}", v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        assert_eq!(counts, (7, 3, 3), "{name}: commands, writes, reads");
    }
}

#[test]
fn every_rule_has_a_negative_run_that_reports_it() {
    let cs = cases();
    for r in RULES {
        assert!(cs.iter().any(|(id, _)| *id == r.id), "no negative run for {}", r.id);
    }
    for (id, _) in &cs {
        assert!(RULES.iter().any(|r| r.id == *id), "negative run for unknown rule {id}");
    }
    for (id, t) in &cs {
        let got = t.rules();
        assert!(got.contains(id), "{id}: reported {got:?}");
    }
}

#[test]
fn negatives_do_not_fire_on_the_clean_run_of_their_memory() {
    // the same rule on the clean base of every memory type must stay silent (the checker has no false positive that the fault run could hide behind)
    for c in configs() {
        let t = base(c);
        assert!(t.rules().is_empty());
    }
}

#[test]
fn wck_exists_only_on_lpddr() {
    for s in dfi::signal_defs() {
        assert_eq!(s.applies(MemType::Ddr5 { rcd: false }), !s.name.starts_with("dfi_wck"), "{}", s.name);
        assert!(s.applies(MemType::Lpddr5) && s.applies(MemType::Lpddr6 { sdr: false }));
    }
}

#[test]
fn ratios_and_phases() {
    for (code, ph) in [(0u8, 1usize), (1, 2), (2, 4), (3, 8), (4, 3), (5, 6)] {
        let r = Ratio::from_code(code).unwrap();
        assert_eq!((r.code(), r.phases()), (code, ph));
    }
    assert!(Ratio::from_code(6).is_none() && Ratio::from_code(7).is_none());
    assert_eq!(dfi::ratio::lcm(3, 4), 12);
}

#[test]
fn mixed_ratio_grid_uses_the_common_tick() {
    // command 1:3, data 1:4: a command clock is 4 ticks, a data clock 3 ticks of a 12 tick DFI clock. A write at cycle 6 phase 0 (tick 72, reference
    // offset 0) with tphy_wrlat 2 enables at tick 72 + 6 = 78 = data clock 26; data clock 25 (tick 75) is early, the checker reports WR-1.
    use dfi::{Checker, McCycle, PhyCycle};
    let mut c = cfg(MemType::Lpddr5, Ratio::R3, Ratio::R4, false);
    c.timing.tphy_wrlat = 2;
    c.timing.dfirw_length = 1;
    for (j, ok) in [(26u64, true), (25, false)] {
        let mut chk = Checker::new(c.clone(), Box::new(classify)).unwrap();
        let mut mcs = vec![McCycle::default(); 12];
        let mut phys = vec![PhyCycle::default(); 12];
        for m in mcs.iter_mut() {
            m.cmd_freq_ratio = Ratio::R3.code();
            m.data_freq_ratio = Ratio::R4.code();
        }
        for p in phys.iter_mut() {
            p.init_complete = true;
        }
        mcs[6].cmd[0].cs = 1;
        mcs[6].cmd[0].cmdaddr = OP_WRITE;
        mcs[(j / 4) as usize].data[(j % 4) as usize].wrdata_en = true;
        mcs[(j / 4) as usize].data[(j % 4) as usize].wrdata_cs = 1;
        mcs.iter_mut().for_each(|m| m.data.iter_mut().for_each(|d| d.wck_en = true));
        for (m, p) in mcs.iter().zip(&phys) {
            chk.step(m, p);
        }
        let got: Vec<_> = chk.violations().iter().map(|v| v.rule).collect();
        if ok {
            assert!(got.is_empty(), "{got:?}");
        } else {
            assert!(got.contains(&"DFI6-WR-1"), "{got:?}");
        }
    }
}

/// A negative run is caught by its own rule and, where the fault necessarily breaks a second rule of the same protocol, by the listed ones only.
const SHADOWS: &[(&str, &[&str])] = &[
    // the PHY dropping dfi_init_complete without a request is also not an acknowledge
    ("DFI6-INIT-1", &["DFI6-INIT-4"]),
    // a request the PHY never acknowledges is a missed tinit_start whatever else is wrong with it
    ("DFI6-INIT-2", &["DFI6-INIT-3"]),
    ("DFI6-INIT-7", &["DFI6-INIT-3"]),
    ("DFI6-INIT-8", &["DFI6-INIT-3"]),
    ("DFI6-WCK-2", &["DFI6-INIT-3"]),
    // a valid with no enable behind it, and a late valid whose enable then counts as unanswered
    ("DFI6-RD-4", &["DFI6-RD-5"]),
    ("DFI6-RD-7", &["DFI6-RD-5"]),
    // a data enable with no read command behind it (the data request test needs a data enable)
    ("DFI6-LPD-8", &["DFI6-RD-2", "DFI6-RD-3", "DFI6-RD-4", "DFI6-WCK-3"]),
    // the request that changes its state also never ends in time / acknowledge held longer than the type allows
    ("DFI6-PHM-2", &["DFI6-PHM-3"]),
    ("DFI6-PHM-4", &["DFI6-PHM-3"]),
];

#[test]
fn each_negative_run_is_caught_by_its_rule_and_only_documented_shadows() {
    for (id, t) in cases() {
        let mut got: Vec<&str> = t.rules();
        got.sort();
        got.dedup();
        let allowed: &[&str] = SHADOWS.iter().find(|(i, _)| *i == id).map_or(&[], |(_, a)| a);
        assert!(got.contains(&id), "{id}: reported {got:?}");
        for g in got {
            assert!(g == id || allowed.contains(&g), "{id}: also reports {g}");
        }
    }
}
