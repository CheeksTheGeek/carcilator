// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-HBM3 (a): row, column, refresh, RFM and mode-register rules. Each rule has a negative run one lattice step inside its limit
//! (the limit comes from `Channel::limit_hc`) and a positive run at the limit; `[..]` lists rules that necessarily fire with the
//! positive run (documented shadowing).
#![allow(clippy::field_reassign_with_default)]
#[macro_use]
mod common;
use common::*;
use hbm3::command::BankAddr;
use hbm3::{Config, Options, Rule};

fn k(pc: u8, sid: u8, ba: u8) -> BankAddr {
    bank(pc, sid, ba)
}

// ---------------------------------------------------------------------------------------------------- row timings
chk!(t_rc, Rule::tRC, [], |bad| {
    let mut b = rdy_with(|c| c.vendor.trc_ps = 60_000);
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let tras = lim(&b, Rule::tRAS);
    b.pre(a + 2 + tras, bk);
    let g = pick(lim(&b, Rule::tRC), bad, 0);
    b.act(a + g, bk, 2);
    fin(&mut b, a + g + 10);
    b
});

chk!(t_ras, Rule::tRAS, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let g = lim(&b, Rule::tRAS) - bad as u64;
    b.pre(a + 2 + g, bk);
    fin(&mut b, a + 2 + g + 60);
    b
});

chk!(t_ras_max, Rule::tRAS_max, [Rule::tREFI_postpone], |bad| {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let max = 9 * 3_900_000u64;
    let g = max / b.half + bad as u64;
    b.pre(a + 2 + g, bk);
    fin(&mut b, a + 2 + g + 60);
    b
});

chk!(t_rcdrd, Rule::tRCDRD, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let g = pick(lim(&b, Rule::tRCDRD), bad, 0);
    rd_full(&mut b, a + 2 + g, bk, 0, false);
    fin(&mut b, a + 2 + g + 80);
    b
});

chk!(t_rcdwr, Rule::tRCDWR, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let g = pick(lim(&b, Rule::tRCDWR), bad, 0);
    wr_full(&mut b, a + 2 + g, bk, 0, false);
    fin(&mut b, a + 2 + g + 80);
    b
});

fn act_pair(bad: bool, rule: Rule, second: BankAddr) -> Bench {
    let mut b = rdy();
    let a = b.cur;
    b.act(a, k(0, 0, 0), 1);
    let g = pick(lim(&b, rule), bad, 0);
    b.act(a + g, second, 1);
    fin(&mut b, a + g + 20);
    b
}
chk!(t_rrdl, Rule::tRRDL, [], |bad| act_pair(bad, Rule::tRRDL, k(0, 0, 1)));
chk!(t_rrds, Rule::tRRDS, [], |bad| act_pair(bad, Rule::tRRDS, k(0, 0, 4)));

chk!(t_faw, Rule::tFAW, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    let rs = lim(&b, Rule::tRRDS);
    for i in 0..4u64 {
        b.act(a + i * rs, k(0, 0, 4 * i as u8), 1);
    }
    let g = pick(lim(&b, Rule::tFAW), bad, 0);
    b.act(a + g, k(0, 1, 0), 1);
    fin(&mut b, a + g + 20);
    b
});

chk!(t_rtp, Rule::tRTP, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let r = a + 102;
    rd_full(&mut b, r, bk, 0, false);
    let g = lim(&b, Rule::tRTP) - bad as u64;
    b.pre(r + g, bk);
    fin(&mut b, r + g + 80);
    b
});

chk!(t_rp, Rule::tRP, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let p = a + 2 + 127; // a falling edge: the ACT lands on a rising edge for an odd gap
    b.pre(p, bk);
    let g = pick(lim(&b, Rule::tRP), bad, 1);
    b.act(p + g - 2, bk, 2);
    fin(&mut b, p + g + 20);
    b
});

chk!(t_rp_rising, Rule::tRP, [], |bad| {
    // the PRECHARGE on a rising edge: the ACT follows an even number of half cycles (0.5 nCK is added when tRP ends on a falling edge)
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let p = a + 2 + 126;
    b.pre(p, bk);
    let g = pick(lim(&b, Rule::tRP), bad, 0);
    b.act(p + g - 2, bk, 2);
    fin(&mut b, p + g + 20);
    b
});

chk!(t_wr, Rule::tWR, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let w = a + 52;
    wr_full(&mut b, w, bk, 0, false);
    let g = lim(&b, Rule::tWR) - bad as u64;
    b.pre(w + g, bk);
    fin(&mut b, w + g + 60);
    b
});

chk!(t_dal, Rule::tDAL, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let w = a + 52;
    wr_full(&mut b, w, bk, 0, true);
    let g = pick(lim(&b, Rule::tDAL), bad, 0);
    b.act(w + g - 2, bk, 2);
    fin(&mut b, w + g + 40);
    b
});

chk!(t_ppd, Rule::tPPD, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    b.act(a, k(0, 0, 0), 1);
    b.act(a + 8, k(0, 0, 4), 1);
    let p1 = a + 116;
    b.pre(p1, k(0, 0, 0));
    let g = lim(&b, Rule::tPPD) - bad as u64;
    b.pre(p1 + g, k(0, 0, 4));
    fin(&mut b, p1 + g + 60);
    b
});

// ---------------------------------------------------------------------------------------------------- column timings
fn two_banks_open(b: &mut Bench, x: BankAddr, y: BankAddr) -> u64 {
    let a = b.cur;
    b.act(a, x, 1);
    let g = if x.sid != y.sid || x.group() != y.group() { lim(b, Rule::tRRDS) } else { lim(b, Rule::tRRDL) };
    b.act(a + g, y, 1);
    a + 64 + g
}

fn ccd(bad: bool, rule: Rule, x: BankAddr, y: BankAddr) -> Bench {
    let mut b = rdy();
    let h = two_banks_open(&mut b, x, y);
    rd_full(&mut b, h, x, 0, false);
    let g = pick(lim(&b, rule), bad, 0);
    rd_full(&mut b, h + g, y, 1, false);
    fin(&mut b, h + g + 80);
    b
}
chk!(t_ccdl, Rule::tCCDL, [], |bad| ccd(bad, Rule::tCCDL, k(0, 0, 0), k(0, 0, 1)));
chk!(t_ccds, Rule::tCCDS, [], |bad| ccd(bad, Rule::tCCDS, k(0, 0, 0), k(0, 0, 4)));
chk!(t_ccdr, Rule::tCCDR, [], |bad| ccd(bad, Rule::tCCDR, k(0, 0, 0), k(0, 1, 0)));

#[test]
fn t_ccds_applies_to_writes_not_ccdr() {
    // WRITE to WRITE to a different SID keeps tCCDS (Table 93 note 17)
    let mut b = rdy();
    let h = two_banks_open(&mut b, k(0, 0, 0), k(0, 1, 0));
    wr_full(&mut b, h, k(0, 0, 0), 0, false);
    let g = lim(&b, Rule::tCCDS);
    wr_full(&mut b, h + g, k(0, 1, 0), 1, false);
    fin(&mut b, h + g + 80);
    b.assert_clean();
}

fn wtr(bad: bool, rule: Rule, y: BankAddr) -> Bench {
    let mut b = rdy();
    let x = k(0, 0, 0);
    let h = two_banks_open(&mut b, x, y);
    wr_full(&mut b, h, x, 0, false);
    let g = pick(lim(&b, rule), bad, 0);
    rd_full(&mut b, h + g, y, 1, false);
    fin(&mut b, h + g + 80);
    b
}
chk!(t_wtrl, Rule::tWTRL, [], |bad| wtr(bad, Rule::tWTRL, k(0, 0, 1)));
chk!(t_wtrs, Rule::tWTRS, [], |bad| wtr(bad, Rule::tWTRS, k(0, 0, 4)));

chk!(t_rtw, Rule::tRTW, [], |bad| {
    let mut b = rdy();
    let (x, y) = (k(0, 0, 0), k(0, 0, 4));
    let h = two_banks_open(&mut b, x, y);
    rd_full(&mut b, h, x, 0, false);
    let g = pick(lim(&b, Rule::tRTW), bad, 0);
    wr_full(&mut b, h + g, y, 1, false);
    fin(&mut b, h + g + 80);
    b
});

#[test]
fn t_ccd_both_pseudo_channels_independent() {
    // the two pseudo channels do not constrain each other (Table 3)
    let mut b = rdy();
    let a = b.cur;
    b.act(a, k(0, 0, 0), 1);
    b.act(a + 8, k(1, 0, 0), 1);
    let h = a + 70;
    rd_full(&mut b, h, k(0, 0, 0), 0, false);
    rd_full(&mut b, h + 2, k(1, 0, 0), 0, false);
    fin(&mut b, h + 100);
    b.assert_clean();
}

// ---------------------------------------------------------------------------------------------------- refresh
chk!(t_rfcab, Rule::tRFCab, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    b.refab(a, 0);
    let g = pick(lim(&b, Rule::tRFCab), bad, 0);
    b.act(a + g - 2, k(0, 0, 0), 1);
    fin(&mut b, a + g + 40);
    b
});

chk!(t_rfcpb, Rule::tRFCpb, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    b.refpb(a, k(0, 0, 0));
    let g = pick(lim(&b, Rule::tRFCpb), bad, 0);
    b.act(a + g - 2, k(0, 0, 0), 1);
    fin(&mut b, a + g + 40);
    b
});

chk!(t_rrefd, Rule::tRREFD, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    b.refpb(a, k(0, 0, 0));
    let g = pick(lim(&b, Rule::tRREFD), bad, 0);
    b.act(a + g - 2, k(0, 0, 4), 1);
    fin(&mut b, a + g + 40);
    b
});

fn refpb_two(second: u8) -> Bench {
    let mut b = rdy();
    let a = b.cur;
    b.refpb(a, k(0, 0, 0));
    let g = lim(&b, Rule::tRFCpb) + 20;
    b.refpb(a + g, k(0, 0, second));
    fin(&mut b, a + g + 40);
    b
}
chk!(refpb_order, Rule::refpb_order, [], |bad| refpb_two(if bad { 0 } else { 1 }));

#[test]
fn refpb_full_set_of_a_sid_is_clean() {
    let mut b = rdy();
    let a = b.cur;
    let step = lim(&b, Rule::tRREFD).max(lim(&b, Rule::tRRDL)).max(lim(&b, Rule::tFAW) / 4 + 2) + 2;
    for i in 0..16u64 {
        b.refpb(a + i * step, k(0, 0, i as u8));
    }
    let end = a + 16 * step + lim(&b, Rule::tRFCpb) + 20;
    fin(&mut b, end);
    b.assert_clean();
}

chk!(t_refi_burst, Rule::tREFI_burst, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    let g = lim(&b, Rule::tRFCab);
    let n = if bad { 10 } else { 9 };
    for i in 0..n {
        b.refab(a + i * g, 0);
    }
    fin(&mut b, a + n * g + 20);
    b
});

fn refresh_age(bad: bool, pb: bool) -> Bench {
    let mut b = rdy();
    let epoch = b.edges[25];
    let max = 9 * 3_900_000u64;
    if pb {
        let a = b.cur;
        b.refpb(a, k(0, 0, 0));
    }
    let mut h = 27;
    let mut last_ok = 27;
    while b.edge(h) <= epoch + max {
        last_ok = h;
        h += 2;
    }
    let target = if bad { h } else { last_ok };
    b.run_to(target);
    b.flush();
    b
}
chk!(t_refi_postpone, Rule::tREFI_postpone, [], |bad| refresh_age(bad, false));
chk!(t_refipb_max, Rule::tREFIpb_max, [Rule::tREFI_postpone], |bad| {
    let b = refresh_age(bad, true);
    if !bad {
        assert!(!b.has(Rule::tREFI_postpone));
    }
    b
});

// ---------------------------------------------------------------------------------------------------- RFM
fn rfm_cfg(arfm: bool, required: bool) -> Bench {
    let mut o = Options::default();
    o.rfm_required = required;
    o.arfm = arfm;
    let c = Config::with_options(64, 628, 16, 8, o).unwrap();
    Bench::new(c).ready()
}

chk!(rfm_raammt, Rule::rfm_raammt, [], |bad| {
    let mut b = rfm_cfg(false, true);
    let a = b.cur;
    let n = if bad { 97 } else { 96 };
    let bk = k(0, 0, 0);
    for i in 0..n {
        b.act(a + i * 160, bk, 1);
        b.pre(a + i * 160 + 108, bk);
    }
    fin(&mut b, a + n * 160 + 40);
    b
});

chk!(rfm_level, Rule::rfm_level, [], |bad: bool| {
    let mut b = rfm_cfg(!bad, false);
    let a = b.cur;
    b.mrs(a, 8, 0b0001_0000);
    fin(&mut b, a + 60);
    b
});

// ---------------------------------------------------------------------------------------------------- mode registers
chk!(t_mod, Rule::tMOD, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    b.mrs(a, 3, 24);
    let g = pick(lim(&b, Rule::tMOD), bad, 0);
    b.act(a + g, k(0, 0, 0), 1);
    fin(&mut b, a + g + 20);
    b
});

chk!(t_mrd, Rule::tMRD, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    b.mrs(a, 3, 24);
    let g = pick(lim(&b, Rule::tMRD), bad, 0);
    b.mrs(a + g, 3, 24);
    fin(&mut b, a + g + 60);
    b
});

chk!(t_rdmrs, Rule::tRDMRS, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let r = a + 102;
    rd_full(&mut b, r, bk, 0, false);
    b.pre(r + 8, bk);
    let g = pick(lim(&b, Rule::tRDMRS), bad, 0);
    b.mrs(r + g, 3, 24);
    fin(&mut b, r + g + 60);
    b
});

chk!(t_wrmrs, Rule::tWRMRS, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    let w = a + 52;
    wr_full(&mut b, w, bk, 0, false);
    b.pre(w + lim(&b, Rule::tWR), bk);
    let g = pick(lim(&b, Rule::tWRMRS), bad, 0);
    b.mrs(w + g, 3, 24);
    fin(&mut b, w + g + 60);
    b
});

fn mrs_case(bad: bool, ma: u8, good: u8, wrong: u8) -> Bench {
    let mut b = rdy();
    let a = b.cur;
    b.mrs(a, ma, if bad { wrong } else { good });
    fin(&mut b, a + 80);
    b
}
chk!(mr_reserved, Rule::mr_reserved, [], |bad| mrs_case(bad, 1, 6, 3));
chk!(mr_wr, Rule::mr_wr, [], |bad| mrs_case(bad, 3, 23, 22));
chk!(mr_ras, Rule::mr_ras, [], |bad| mrs_case(bad, 4, 48, 47));
chk!(mr_rtp, Rule::mr_rtp, [], |bad| mrs_case(bad, 5, 4, 3));
chk!(mr_latency, Rule::mr_latency, [], |bad| mrs_case(bad, 2, 6, 5));
chk!(mr_combination, Rule::mr_combination, [], |bad| mrs_case(bad, 9, 0b010, 0b100));

// ---------------------------------------------------------------------------------------------------- state and protocol
chk!(state, Rule::state, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    let bk = k(0, 0, 0);
    b.act(a, bk, 1);
    if bad {
        b.act(a + 200, bk, 2);
    } else {
        b.pre(a + 108, bk);
        b.act(a + 200, bk, 2);
    }
    fin(&mut b, a + 260);
    b
});

chk!(cmd_illegal, Rule::cmd_illegal, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    if bad {
        b.row_beat(a, 0b0111);
    }
    fin(&mut b, a + 20);
    b
});

chk!(act_slot, Rule::act_slot, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    b.refab(a, 0);
    b.pre(a + 1, k(if bad { 0 } else { 1 }, 0, 0));
    fin(&mut b, a + 30);
    b
});

chk!(addr_range, Rule::addr_range, [], |bad| {
    let mut b = rdy();
    let a = b.cur;
    b.act(a, k(0, 0, 0), if bad { 16384 } else { 16383 });
    fin(&mut b, a + 30);
    b
});

chk!(init_incomplete, Rule::init_incomplete, [], |bad| {
    let mut b = Bench::new(cfg_default());
    let mut kn = InitKnobs::default();
    if bad {
        kn.skip_mr = vec![3];
    }
    b.init_with(&kn);
    let a = b.cur;
    b.act(a, k(0, 0, 0), 1);
    fin(&mut b, a + 30);
    b
});

fn mode_gate(bad: bool, mr: u8, op: u8, name_ok_cmd: bool) -> Bench {
    let mut b = rdy();
    let a = b.cur;
    b.mrs(a, mr, op);
    let t = a + 60;
    if bad {
        b.act(t, k(0, 0, 0), 1);
    } else if name_ok_cmd {
        b.refab(t, 0);
    }
    fin(&mut b, t + 40);
    b
}
chk!(wdqs2ck_mode, Rule::wdqs2ck_mode, [], |bad| mode_gate(bad, 8, 0b1000, true));
chk!(ecctm_mode, Rule::ecctm_mode, [], |bad| mode_gate(bad, 9, 0b110, false));

#[test]
fn rule_catalogue_names_are_unique_and_cited() {
    let mut seen = std::collections::BTreeSet::new();
    for r in Rule::ALL {
        assert!(seen.insert(r.name()), "duplicate rule name {}", r.name());
        assert!(r.src().contains("JESD238B.01") || r.src().starts_with('§') || r.src().starts_with("DD"), "{} has no citation", r.name());
    }
}
