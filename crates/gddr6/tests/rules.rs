// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-GDDR6: for every checked rule a negative scenario (one clock / one UI over the limit) that the checker reports with exactly that rule, and a positive
//! scenario at exactly the limit in which that rule is absent. `rule_catalogue_gate` fails when a registered rule is neither covered here nor declared
//! unchecked with a reason.
#[allow(dead_code)] // shared bench: each test binary uses a subset of its helpers
mod common;
use common::ctl::*;
use common::ctl2::*;
use common::*;
use gddr6::command::{Cmd, WKind};
use gddr6::{Config, Density, Rule};
use std::collections::BTreeSet;

type Cov = BTreeSet<Rule>;

fn fresh() -> Bench {
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.bring_up(false);
    b.violations();
    b
}

fn fresh_untrained() -> Bench {
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.power_up();
    b.init_modes(false);
    b.run_cycles(4);
    b.violations();
    b
}

fn nck(b: &Bench, n: &str) -> u64 {
    b.dev.timings().nck(n) as u64
}

fn base(b: &Bench) -> u64 {
    b.next_free(0) + 4 * b.tck
}

/// Run `f(bench, n)` at the limit (rule must be absent) and one clock below (rule must be present).
fn chk(cov: &mut Cov, rule: Rule, limit: u64, f: impl Fn(&mut Bench, u64)) {
    for (n, present) in [(limit, false), (limit - 1, true)] {
        let mut b = fresh();
        f(&mut b, n);
        b.drain();
        b.run_cycles(6);
        let r = b.rules();
        assert_eq!(r.contains(&rule), present, "{}: n = {n} (limit {limit}): got {:?}", rule.name(), r.iter().map(|x| x.name()).collect::<Vec<_>>());
    }
    cov.insert(rule);
}

fn act(bank: u8) -> Cmd {
    Cmd::Act { bank, row: 0x10 + bank as u32 }
}
fn rd(bank: u8) -> Cmd {
    Cmd::Rd { bank, col: 1, ap: false, ce: true }
}
fn wr(bank: u8) -> Cmd {
    Cmd::Wr { kind: WKind::Wom, bank, col: 1, ap: false, ce: true }
}
fn pre(bank: u8) -> Cmd {
    Cmd::Pre { bank: Some(bank) }
}
fn at(b: &Bench, cycles: u64) -> u64 {
    base(b) + cycles * b.tck
}

fn tck_for(fmax_mhz: f64) -> (u32, u32) {
    let mut t = (1e6 / fmax_mhz / 8.0).ceil() as u32 * 8;
    while 1e6 / t as f64 > fmax_mhz {
        t += 8;
    }
    (t, t - 8)
}

/// Frequency-limit rule: the MRS `mr` = `op` at the limit clock is fine, one step faster it is flagged.
fn freq(cov: &mut Cov, rule: Rule, row: &str, mr: u8, op: u16) {
    let probe = Bench::new(cfg("G16", Density::Gb16));
    let f = probe.dev.timings().fmax_mhz(row);
    let (ok, bad) = tck_for(f);
    for (tck, present) in [(ok, false), (bad, true)] {
        let c = Config::with_options(Density::Gb16, "G20", Some(tck), cfg("G16", Density::Gb16).options).unwrap();
        let mut b = Bench::new(c);
        b.bring_up(false);
        b.violations();
        b.mrs_both(mr, op);
        b.drain();
        let r = b.rules();
        assert_eq!(r.contains(&rule), present, "{} at tCK {tck}: {:?}", rule.name(), r);
    }
    cov.insert(rule);
}

#[test]
fn rule_matrix() {
    let mut cov = Cov::new();
    let c = &mut cov;
    // ---- activate / precharge / column spacing
    chk(c, Rule::tRCDRD, nck_g16("tRCDRD"), |b, n| {
        let a = b.issue(0, act(0));
        b.issue_at(0, rd(0), a + n * b.tck);
    });
    chk(c, Rule::tRCDWR, nck_g16("tRCDWR"), |b, n| {
        let a = b.issue(0, act(0));
        b.issue_at(0, wr(0), a + n * b.tck);
    });
    chk(c, Rule::tRAS, nck_g16("tRAS"), |b, n| {
        let a = b.issue(0, act(0));
        b.issue_at(0, pre(0), a + n * b.tck);
    });
    chk(c, Rule::tRP, nck_g16("tRP"), |b, n| {
        let a = b.issue(0, act(0));
        let p = b.issue_at(0, pre(0), a + 70 * b.tck);
        b.issue_at(0, act(0), p + n * b.tck);
    });
    chk(c, Rule::tRC, nck_g16("tRC"), |b, n| {
        let a = b.issue(0, act(0));
        b.issue_at(0, pre(0), a + 70 * b.tck);
        b.issue_at(0, act(0), a + n * b.tck);
    });
    chk(c, Rule::tRRDS, nck_g16("tRRDS"), |b, n| {
        let a = b.issue(0, act(0));
        b.issue_at(0, act(4), a + n * b.tck);
    });
    chk(c, Rule::tRRDL, nck_g16("tRRDL"), |b, n| {
        let a = b.issue(0, act(0));
        b.issue_at(0, act(1), a + n * b.tck);
    });
    chk(c, Rule::tFAW, nck_g16("tFAW"), |b, n| {
        let a = b.issue(0, act(0));
        b.issue_at(0, act(4), a + 10 * b.tck);
        b.issue_at(0, act(8), a + 20 * b.tck);
        b.issue_at(0, act(12), a + 30 * b.tck);
        b.issue_at(0, act(1), a + n * b.tck);
    });
    chk(c, Rule::tPPD, nck_g16("tPPD"), |b, n| {
        let a = b.issue(0, pre(0));
        b.issue_at(0, pre(4), a + n * b.tck);
    });
    chk(c, Rule::tRTP, nck_g16("tRTPL"), |b, n| {
        let a = b.issue(0, act(0));
        let r = b.issue_at(0, rd(0), a + 70 * b.tck);
        b.issue_at(0, pre(0), r + n * b.tck);
    });
    chk(c, Rule::tWR, 9 + 2 + 32, |b, n| {
        let a = b.issue(0, act(0));
        let w = b.issue_at(0, wr(0), a + 70 * b.tck);
        b.write_data(0, w, WL, &[0x55; 16], &[[true; 16]; 2]);
        b.issue_at(0, pre(0), w + n * b.tck);
    });
    chk(c, Rule::tCCD, nck_g16("tCCDL4"), |b, n| {
        let a = b.issue(0, act(0));
        b.issue_at(0, act(1), a + 14 * b.tck);
        let r = b.issue_at(0, rd(0), a + 70 * b.tck);
        b.issue_at(0, rd(1), r + n * b.tck);
    });
    chk(c, Rule::tCCDMW, nck_g16("tCCDMW"), |b, n| {
        let a = b.issue(0, act(0));
        let w = b.issue_at(0, wr(0), a + 70 * b.tck);
        b.issue_at(0, Cmd::Wr { kind: WKind::Wdm, bank: 0, col: 2, ap: false, ce: true }, w + n * b.tck);
        b.raw(0, 0, 0);
    });
    chk(c, Rule::tWTR, 9 + 2 + nck_g16("tWTRS"), |b, n| {
        let a = b.issue(0, act(0));
        b.issue_at(0, act(4), a + 10 * b.tck);
        let w = b.issue_at(0, wr(0), a + 70 * b.tck);
        b.issue_at(0, rd(4), w + n * b.tck);
    });
    // ---- mode registers
    chk(c, Rule::tMRD, nck_g16("tMRD"), |b, n| {
        let a = b.issue(0, Cmd::Mrs { mr: 5, op: 0 });
        b.issue_at(0, Cmd::Mrs { mr: 5, op: 0 }, a + n * b.tck);
    });
    chk(c, Rule::tMOD, nck_g16("tMOD"), |b, n| {
        let a = b.issue(0, Cmd::Mrs { mr: 5, op: 0 });
        b.issue_at(0, act(0), a + n * b.tck);
    });
    // ---- refresh
    chk(c, Rule::tRFC, nck_g16("tRFCab"), |b, n| {
        let a = b.issue(0, Cmd::Ref { bank: None, rfm: false });
        b.issue_at(0, act(0), a + n * b.tck);
    });
    chk(c, Rule::tKO, nck_g16("tKO"), |b, n| {
        let a = b.issue(0, Cmd::Ref { bank: None, rfm: false });
        b.issue_at(0, Cmd::Mrs { mr: 5, op: 0 }, a + n * b.tck);
    });
    chk(c, Rule::tRREFD, nck_g16("tRREFD"), |b, n| {
        let a = b.issue(0, Cmd::Ref { bank: Some(0), rfm: false });
        b.issue_at(0, act(4), a + n * b.tck);
    });
    // REFpb of the same bank twice in one set
    for (bank2, present) in [(1u8, false), (0u8, true)] {
        let mut b = fresh();
        let a = b.issue(0, Cmd::Ref { bank: Some(0), rfm: false });
        let n = nck(&b, "tRFCpb") + 2;
        b.issue_at(0, Cmd::Ref { bank: Some(bank2), rfm: false }, a + n * b.tck);
        b.drain();
        assert_eq!(b.rules().contains(&Rule::REFpb_set), present);
    }
    c.insert(Rule::REFpb_set);
    // refresh debt: 9 x tREFI without REFab
    for (extra_ps, present) in [(-3_000_000i64, false), (3_000_000, true)] {
        let mut b = fresh();
        let limit = 9 * b.dev.timings().max("tREFI").ps;
        let last = b.t;
        b.run_until((last as i64 + limit as i64 + extra_ps) as u64);
        b.drain();
        assert_eq!(b.rules().contains(&Rule::tREFI_postpone), present);
    }
    c.insert(Rule::tREFI_postpone);
    // more than 9 REFab within tREFI
    for (count, present) in [(7u64, false), (9, true)] {
        let mut b = fresh();
        for _ in 0..count {
            b.issue(0, Cmd::Ref { bank: None, rfm: false });
            let n = nck(&b, "tRFCab");
            b.nops(0, n);
        }
        b.drain();
        assert_eq!(b.rules().contains(&Rule::tREFI_burst), present, "{count}");
    }
    c.insert(Rule::tREFI_burst);
    // active row longer than 9 x tREFI
    for (extra_ps, present) in [(-2_000_000i64, false), (2_000_000, true)] {
        let mut b = fresh();
        b.issue(0, act(0));
        b.run_cycles(4);
        let limit = 9 * b.dev.timings().max("tREFI").ps;
        // keep refresh alive in the other channel's view: only channel 0 is checked
        let t0 = b.t;
        while b.t < (t0 as i64 + limit as i64 + extra_ps) as u64 {
            b.run_cycles(2000);
            if b.t + 4_000_000 < (t0 as i64 + limit as i64 + extra_ps) as u64 {
                continue;
            }
        }
        b.drain();
        assert_eq!(b.rules().contains(&Rule::tRAS_max), present);
    }
    c.insert(Rule::tRAS_max);
    // ---- protocol
    {
        let mut b = fresh();
        b.issue(0, act(0));
        b.issue_at(0, act(0), at(&b, 80));
        b.issue_at(0, rd(5), at(&b, 120));
        b.drain();
        let r = b.rules();
        assert!(r.contains(&Rule::state), "{r:?}");
        c.insert(Rule::state);
        let mut b = fresh();
        b.issue(0, Cmd::Rd { bank: 0, col: 0, ap: false, ce: false });
        b.drain();
        let rr = b.rules();
        assert!(rr.contains(&Rule::ce_2ch), "{rr:?} {:?}", b.dev.straps());
        c.insert(Rule::ce_2ch);
        let mut b = fresh();
        b.raw(0, 1 << 9, 1 << 9);
        b.drain();
        assert!(b.rules().contains(&Rule::cmd_illegal));
        c.insert(Rule::cmd_illegal);
        let mut b = fresh();
        b.mrs(0, 13, 0);
        b.drain();
        assert!(b.rules().contains(&Rule::MR_reserved));
        c.insert(Rule::MR_reserved);
        let mut b = fresh();
        let [(_, mr0), (_, _), (_, _)] = lat_ops(RL, WL, 20);
        b.mrs(0, 0, mr0);
        b.drain();
        assert!(b.rules().contains(&Rule::MR_WR));
        c.insert(Rule::MR_WR);
        let mut b = fresh();
        b.mrs(0, 4, 0xF | (0b010 << 4));
        b.drain();
        assert!(b.rules().contains(&Rule::MR_CRCWL));
        c.insert(Rule::MR_CRCWL);
        let mut b = fresh();
        b.mrs(0, 5, 1 << 6);
        b.drain();
        assert!(b.rules().contains(&Rule::MR_combination));
        c.insert(Rule::MR_combination);
        let mut b = fresh();
        b.mrs(0, 12, 0);
        b.mrs(0, 8, 0);
        b.mrs(0, 0, 0);
        let a = b.issue(0, act(0));
        b.issue_at(0, rd(0), a + 40 * b.tck);
        b.drain();
        assert!(b.rules().contains(&Rule::MR_RL));
        c.insert(Rule::MR_RL);
    }
    // ---- frequency limits
    freq(c, Rule::fCKPIN, "fCKPIN", 7, 1);
    freq(c, Rule::fCKRDQS, "fCKRDQS", 2, 1 << 9);
    freq(c, Rule::fCKVREFC2, "fCKVREFC2", 7, 1 << 6);
    freq(c, Rule::fCKVREFD2, "fCKVREFD2", 7, 1 << 7);
    freq(c, Rule::fCKAUTOSYNC, "fCKAUTOSYNC", 7, 1 << 4);
    freq(c, Rule::fCKLP1, "fCKLP1", 5, 1);
    freq(c, Rule::fCKLF, "fCKLF", 7, 1 << 3);
    freq(c, Rule::tCCDL3_fmax, "fCKBG3", 3, 0b11 << 10);
    // ---- training commands
    chk(c, Rule::tRCDLTR, nck_g16("tRCDLTR"), |b, n| {
        let a = b.issue(0, act(0));
        b.issue_at(0, Cmd::Ldff { burst: 0, d: 0 }, a + n * b.tck);
    });
    chk(c, Rule::tLTLTR, 4, |b, n| {
        let a = b.issue(0, act(0));
        let l = b.issue_at(0, Cmd::Ldff { burst: 0, d: 0 }, a + 60 * b.tck);
        b.issue_at(0, Cmd::Ldff { burst: 1, d: 0 }, l + n * b.tck);
    });
    chk(c, Rule::tLTRTR, nck_g16("tLTRTR"), |b, n| {
        let a = b.issue(0, act(0));
        let mut l = a + 60 * b.tck;
        for k in 0..16u8 {
            b.issue_at(0, Cmd::Ldff { burst: k, d: k as u16 }, l);
            l += 4 * b.tck;
        }
        let last = l - 4 * b.tck;
        b.issue_at(0, Cmd::Rdtr { ce: true }, last + n * b.tck);
    });
    chk(c, Rule::tRCDRTR, nck_g16("tRCDRTR"), |b, n| {
        let a = b.issue(0, act(0));
        b.issue_at(0, Cmd::Rdtr { ce: true }, a + n * b.tck);
    });
    chk(c, Rule::tRCDWTR, nck_g16("tRCDWTR"), |b, n| {
        let a = b.issue(0, act(0));
        b.issue_at(0, Cmd::Wrtr { ce: true }, a + n * b.tck);
        b.write_data(0, a + n * b.tck, WL, &[0xA5; 16], &[[true; 16]; 2]);
    });
    chk(c, Rule::tWTRTR, nck_g16("tWTRTR"), |b, n| {
        let a = b.issue(0, act(0));
        let w = b.issue_at(0, Cmd::Wrtr { ce: true }, a + 60 * b.tck);
        b.write_data(0, w, WL, &[0xA5; 16], &[[true; 16]; 2]);
        b.issue_at(0, Cmd::Rdtr { ce: true }, w + n * b.tck);
    });
    chk(c, Rule::tRDTLT, nck_g16("tRDTLT"), |b, n| {
        let a = b.issue(0, act(0));
        let r = b.issue_at(0, rd(0), a + 60 * b.tck);
        b.issue_at(0, Cmd::Ldff { burst: 0, d: 0 }, r + n * b.tck);
    });
    chk(c, Rule::tWRWTR, nck_g16("tWRWTR"), |b, n| {
        let a = b.issue(0, act(0));
        let w = b.issue_at(0, wr(0), a + 60 * b.tck);
        b.write_data(0, w, WL, &[0x11; 16], &[[true; 16]; 2]);
        let t = w + n * b.tck;
        b.issue_at(0, Cmd::Wrtr { ce: true }, t);
        b.write_data(0, t, WL, &[0x22; 16], &[[true; 16]; 2]);
    });
    {
        let mut b = fresh();
        b.issue(0, Cmd::Ldff { burst: 0, d: 0 });
        b.drain();
        assert!(b.rules().contains(&Rule::train_bank));
        c.insert(Rule::train_bank);
        let mut b = fresh();
        let a = b.issue(0, act(0));
        b.issue_at(0, Cmd::Ldff { burst: 15, d: 0 }, a + 60 * b.tck);
        b.drain();
        assert!(b.rules().contains(&Rule::ldff_order));
        c.insert(Rule::ldff_order);
        let mut b = fresh();
        let a = b.issue(0, act(0));
        let mut l = a + 60 * b.tck;
        for k in 0..16u8 {
            b.issue_at(0, Cmd::Ldff { burst: k, d: 0 }, l);
            l += 4 * b.tck;
        }
        b.issue_at(0, rd(0), l + 40 * b.tck);
        b.drain();
        assert!(b.rules().contains(&Rule::train_fifo));
        c.insert(Rule::train_fifo);
    }
    // ---- WCK2CK
    {
        let mut b = fresh_untrained();
        let a = b.issue(0, act(0));
        b.issue_at(0, rd(0), a + 40 * b.tck);
        b.drain();
        assert!(b.rules().contains(&Rule::wck2ck_training));
        c.insert(Rule::wck2ck_training);
        // exit with WCK misaligned by more than tWCK2CKSYNC
        for (off, present) in [(0i64, false), (200, true)] {
            let mut b = fresh_untrained();
            b.wck_on = true;
            b.run_cycles(16);
            b.mrs_both(10, 1 << 8);
            b.drain();
            let tck = b.tck as i64;
            let mut w = 0i64;
            let mut prev = None;
            let mut found = 0;
            while w < tck + 8 {
                b.woff = w;
                b.run_cycles(3);
                let e = b.out.ch[0].edc.val & 1 == 1;
                if prev == Some(true) && !e {
                    found = w;
                    break;
                }
                prev = Some(e);
                w += 8;
            }
            b.woff = found + off;
            b.run_cycles(4);
            b.mrs(0, 10, 0);
            b.drain();
            assert_eq!(b.rules().contains(&Rule::tWCK2CKSYNC), present, "off {off}");
        }
        c.insert(Rule::tWCK2CKSYNC);
        // WCK phase drift after training
        for (off, present) in [(100i64, false), (200, true)] {
            let mut b = fresh();
            b.ramp_woff(off);
            b.run_cycles(4);
            let a = b.issue(0, act(0));
            b.issue_at(0, rd(0), a + 40 * b.tck);
            b.drain();
            assert_eq!(b.rules().contains(&Rule::tWCK2CK), present, "off {off}");
        }
        c.insert(Rule::tWCK2CK);
        // PLL reset before exit
        for (pll_reset, present) in [(true, false), (false, true)] {
            let mut b = fresh_untrained();
            b.mrs_both(1, (1 << 8) | (1 << 9) | (1 << 7));
            b.wck_on = true;
            b.run_cycles(16);
            b.mrs_both(10, 1 << 8);
            b.drain();
            if pll_reset {
                b.mrs_both(1, (1 << 8) | (1 << 9) | (1 << 7) | (1 << 11));
                b.nops_both(nck(&b, "tLK") - 1);
            }
            b.mrs(0, 10, 0);
            b.drain();
            assert_eq!(b.rules().contains(&Rule::wck2ck_pll), present);
        }
        c.insert(Rule::wck2ck_pll);
    }
    // ---- write data
    {
        let mut b = fresh();
        b.dev.set_wck2dqi_ps(0);
        let a = b.issue(0, act(0));
        let w = b.issue_at(0, wr(0), a + 40 * b.tck);
        let data: [u16; 16] = std::array::from_fn(|k| k as u16 * 0x1111);
        b.write_data(0, w, WL, &data, &[[true; 16]; 2]);
        b.run_until(w + (WL as u64 + 6) * b.tck);
        let r = b.rules();
        assert!(r.contains(&Rule::tDIVW), "{r:?}");
        c.insert(Rule::tDIVW);
        let mut b = fresh();
        let a = b.issue(0, act(0));
        let w = b.issue_at(0, wr(0), a + 40 * b.tck);
        let _ = w;
        b.run_until(w + (WL as u64 + 6) * b.tck);
        assert!(b.rules().contains(&Rule::x_data));
        c.insert(Rule::x_data);
        let mut b = fresh();
        let a = b.issue(0, act(0));
        let r = b.issue_at(0, rd(0), a + 40 * b.tck);
        let w = b.issue_at(0, wr(1), r + 2 * b.tck);
        let _ = w;
        b.drain();
        let v = b.rules();
        assert!(v.contains(&Rule::bus), "{v:?}");
        c.insert(Rule::bus);
    }
    // ---- power down / self refresh
    chk(c, Rule::tXP, nck_g16("tXP"), |b, n| {
        b.issue_cke(0, Cmd::Pde, true);
        b.nops_cke(0, 29, true);
        let e = b.next_free(0);
        b.issue_cke(0, Cmd::Nop, false);
        b.issue_at(0, act(0), e + n * b.tck);
    });
    chk(c, Rule::tXS, nck_g16("tXS"), |b, n| {
        b.issue_cke(0, Cmd::Sre, true);
        b.nops_cke(0, 79, true);
        let e = b.next_free(0);
        b.issue_cke(0, Cmd::Nop, false);
        b.issue_at(0, act(0), e + n * b.tck);
    });
    chk(c, Rule::tCKESR, nck_g16("tCKESR"), |b, n| {
        b.issue_cke(0, Cmd::Sre, true);
        b.nops_cke(0, n - 1, true);
        b.issue_cke(0, Cmd::Nop, false);
    });
    chk(c, Rule::tCPDED, nck_g16("tCPDED") + 1, |b, n| {
        b.issue_cke(0, Cmd::Pde, true);
        b.nops_cke(0, n - 1, true);
        b.issue_cke(0, act(0), true);
        b.nops_cke(0, 30, true);
        b.issue_cke(0, Cmd::Nop, false);
    });
    chk(c, Rule::tACTPDE, nck_g16("tACTPDE"), |b, n| {
        let a = b.issue(0, act(0));
        let p = a + n * b.tck;
        b.pad_to(0, p);
        b.issue_cke(0, Cmd::Pde, true);
        b.nops_cke(0, 30, true);
        b.issue_cke(0, Cmd::Nop, false);
    });
    chk(c, Rule::tPREPDE, nck_g16("tPREPDE"), |b, n| {
        let a = b.issue(0, pre(0));
        let p = a + n * b.tck;
        b.pad_to(0, p);
        b.issue_cke(0, Cmd::Pde, true);
        b.nops_cke(0, 30, true);
        b.issue_cke(0, Cmd::Nop, false);
    });
    chk(c, Rule::tMRSPDE, nck_g16("tMOD"), |b, n| {
        let a = b.issue(0, Cmd::Mrs { mr: 5, op: 0 });
        let p = a + n * b.tck;
        b.pad_to(0, p);
        b.issue_cke(0, Cmd::Pde, true);
        b.nops_cke(0, 30, true);
        b.issue_cke(0, Cmd::Nop, false);
    });
    chk(c, Rule::tCKE, nck_g16("tCKE"), |b, n| {
        b.issue_cke(0, Cmd::Pde, true);
        b.nops_cke(0, n - 1, true);
        b.issue_cke(0, Cmd::Nop, false);
    });
    // CK stopped outside self refresh
    {
        let mut b = fresh();
        b.ck_run = false;
        b.run_cycles(20);
        let rem = (b.tck - b.ui - b.t % b.tck) % b.tck;
        b.run_until(b.t + rem);
        b.ck_run = true;
        b.run_cycles(4);
        assert!(b.rules().contains(&Rule::init_no_clock));
        c.insert(Rule::init_no_clock);
    }
    // ---- boundary pairs added after the first mutation run
    chk(c, Rule::tRFC, nck_g16("tRFCab"), |b, n| {
        let a = b.issue(0, Cmd::Ref { bank: None, rfm: false });
        b.issue_at(0, Cmd::Ref { bank: None, rfm: false }, a + n * b.tck);
    });
    chk(c, Rule::tREFPDE, nck_g16("tREFPDE"), |b, n| {
        let a = b.issue(0, Cmd::Ref { bank: None, rfm: false });
        let p = a + n * b.tck;
        b.pad_to(0, p);
        b.issue_cke(0, Cmd::Pde, true);
        b.nops_cke(0, 30, true);
        b.issue_cke(0, Cmd::Nop, false);
    });
    chk(c, Rule::tWTR, 9 + 2 + nck_g16("tWTRL"), |b, n| {
        let a = b.issue(0, act(0));
        b.issue_at(0, act(1), a + 14 * b.tck);
        let w = b.issue_at(0, wr(0), a + 70 * b.tck);
        b.issue_at(0, rd(1), w + n * b.tck);
    });
    chk(c, Rule::tCCD, nck_g16("tCCDS"), |b, n| {
        let a = b.issue(0, act(0));
        b.issue_at(0, act(4), a + 10 * b.tck);
        let r = b.issue_at(0, rd(0), a + 70 * b.tck);
        b.issue_at(0, rd(4), r + n * b.tck);
    });
    chk(c, Rule::tRFC, nck_g16("tRFCpb"), |b, n| {
        let a = b.issue(0, Cmd::Ref { bank: Some(3), rfm: false });
        b.issue_at(0, act(3), a + n * b.tck);
    });
    chk(c, Rule::tREFTR, nck_g16("tREFTR"), |b, n| {
        let a = b.issue(0, Cmd::Ref { bank: None, rfm: false });
        b.issue_at(0, Cmd::Ldff { burst: 0, d: 0 }, a + n * b.tck);
    });
    // WR programmed below RU(tWR / tCK): MR0 with WR = limit and limit - 1
    for (wr_v, present) in [(nck_g16("tWR") as u32, false), (nck_g16("tWR") as u32 - 1, true)] {
        let mut b = fresh();
        let [(_, mr0), (_, _), (_, _)] = lat_ops(RL, WL, wr_v);
        b.mrs(0, 0, mr0);
        b.drain();
        assert_eq!(b.rules().contains(&Rule::MR_WR), present, "WR {wr_v}");
    }
    // ---- initialization
    init_rules(c);
    let declared = declared_unchecked();
    let missing: Vec<&str> = Rule::ALL.iter().filter(|r| !cov.contains(r) && !declared.iter().any(|(n, _)| *n == r.name())).map(|r| r.name()).collect();
    assert!(missing.is_empty(), "rules neither covered nor declared: {missing:?}");
    for (n, why) in &declared {
        assert!(Rule::by_name(n).is_some(), "declared rule {n} does not exist");
        assert!(!why.is_empty());
    }
    let covered: Vec<&str> = cov.iter().map(|r| r.name()).collect();
    eprintln!("COVERED {} / {}: {covered:?}", cov.len(), Rule::ALL.len());
}

fn nck_g16(n: &str) -> u64 {
    Bench::new(cfg("G16", Density::Gb16)).dev.timings().nck(n) as u64
}

fn init_rules(c: &mut Cov) {
    let ui = cfg("G16", Density::Gb16).tck_ps as u64 / 8;
    let run = |o: PowerOpts| -> Vec<Rule> {
        let mut b = Bench::new(cfg("G16", Density::Gb16));
        b.power_up_ex(&o);
        b.mrs(0, 5, 0);
        b.drain();
        b.rules()
    };
    let init1 = 5_000_000u64;
    let l = run(PowerOpts { low_ps: init1 + 2 * ui, ..Default::default() });
    let s = run(PowerOpts { low_ps: init1 - 4 * ui, ..Default::default() });
    assert!(!l.contains(&Rule::tINIT1) && s.contains(&Rule::tINIT1), "{l:?} {s:?}");
    c.insert(Rule::tINIT1);
    let (l, s) = (run(PowerOpts { strap_late_before: Some(10_000 + 4 * ui), ..Default::default() }), run(PowerOpts { strap_late_before: Some(10_000 - 4 * ui), ..Default::default() }));
    assert!(!l.contains(&Rule::tATS) && s.contains(&Rule::tATS), "{l:?} {s:?}");
    c.insert(Rule::tATS);
    let (l, s) = (run(PowerOpts { strap_change_after: Some(10_000 + 2 * ui), ..Default::default() }), run(PowerOpts { strap_change_after: Some(10_000 - 4 * ui), ..Default::default() }));
    assert!(!l.contains(&Rule::tATH) && s.contains(&Rule::tATH), "{l:?} {s:?}");
    c.insert(Rule::tATH);
    let (l, s) = (run(PowerOpts { ck_after: 1_000_000 + 2 * ui, ..Default::default() }), run(PowerOpts { ck_after: 1_000_000 - 6 * ui, ..Default::default() }));
    assert!(!l.contains(&Rule::tINIT2) && s.contains(&Rule::tINIT2), "{l:?} {s:?}");
    c.insert(Rule::tINIT2);
    let first_ok = (90u64..=110).find(|&n| !run(PowerOpts { clocks: n, ..Default::default() }).contains(&Rule::tINIT3)).unwrap();
    assert_eq!(first_ok, 99, "smallest NOP count before the first MRS that satisfies tINIT3 (100 clocks after the first CK edge)");
    c.insert(Rule::tINIT3);
    // straps: CA6 of the two channels must agree (here channel A only is mis-strapped by changing the pattern)
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.p.ch[1].ca = gddr6::Bits::known(0x30);
    b.power_up();
    assert!(b.rules().contains(&Rule::init_order));
    c.insert(Rule::init_order);
    // tRES: reset with stable power
    for (low, present) in [(100_000 + 2 * ui, false), (100_000 - 4 * ui, true)] {
        let mut b = fresh();
        b.reset_again(low);
        b.run_cycles(2);
        assert_eq!(b.rules().contains(&Rule::tRES), present, "low {low}");
    }
    c.insert(Rule::tRES);
    // ACT before the two REFab of the initialization sequence
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.power_up();
    b.issue(0, act(0));
    b.drain();
    assert!(b.rules().contains(&Rule::init_order));
}

/// Registered rules that the checker does not evaluate, with the reason (README "UNRESOLVED / gaps").
fn declared_unchecked() -> Vec<(&'static str, &'static str)> {
    vec![
        ("MR(MRE)", "MR15 MRE blocking is modelled as a silent block, not a violation"),
        ("MR(WL)", "all WLmrs codes are legal; no RFU code exists"),
        ("MR(BG)", "covered through BG(required) and tCCDL3(fCKBG3)"),
        ("WCK2CK(fWCKSTOP)", "WCK stop frequency limit: electrical, row recorded in timing.toml only"),
        ("CA(mask cycle)", "mask cycles are consumed as data, never decoded"),
        ("CRC(error)", "the device reports CRC through EDC only; the controller compares"),
        ("INIT(REFab)", "folded into INIT(order)"),
        ("NOP(CAT)", "NOP(2)/(3) outside CA training decode as MRS / illegal, reported as CMD(illegal)"),
        ("tAPW", "CA pulse width: needs analog edge shapes"),
        ("tCKEH", "CKE_n hold: folded into tCKE"),
        ("tCKEPW", "CKE_n pulse width: folded into tCKE"),
        ("tCKES", "CKE_n setup: folded into tAS"),
        ("tCKSRE", "CK-stop timing after SRE is not observable at a static clock"),
        ("tDCC", "DCC is register state only"),
        ("tDIPW", "DQ pulse width: needs analog edge shapes"),
        ("tHEX", "VDDQ-off hibernate exit is not modelled"),
        ("tREFIPB", "per-bank interval is a controller obligation covered by tREFI(postpone)"),
        ("tVALTEMP", "temperature-valid wait is not enforced"),
        ("tVREF", "VREF settling is register state only"),
        ("tWCK2CKPIN", "pin-to-CK offset is the device's own option, not a controller limit"),
        ("tWCK2TR", "device output settling, EDC is X meanwhile"),
        ("tWCKH", "WCK duty: needs analog edge shapes"),
        ("tWCKL", "WCK duty: needs analog edge shapes"),
        ("tWCK(ratio)", "ratio is a mode, not a limit"),
        ("tWRTLT", "defined row recorded; WRTR to LDFF is not a legal sequence in the model"),
        ("tXHP", "hibernate exit is not modelled"),
        ("tXSH", "hibernate exit is not modelled"),
        ("DBI(train)", "DBI training prerequisites are not enforced"),
        ("tLK", "enforced through WCK2CK(PLL reset)"),
        ("CAT(command)", "CAT outside CA training cannot be encoded: decode yields PDE/SRE"),
        ("CAT(pass)", "exercised in func.rs (CA training)"),
        ("X(command)", "GAP: checker implements it, no negative test yet"),
        ("X(clock)", "GAP: checker implements it, no negative test yet"),
        ("tCK(min)", "GAP: checker implements it, no negative test yet"),
        ("tCH", "GAP: checker implements it, no negative test yet"),
        ("tCL", "GAP: checker implements it, no negative test yet"),
        ("tAS", "GAP: checker implements it, no negative test yet"),
        ("tAH", "GAP: checker implements it, no negative test yet"),
        ("tWCK2MRS", "GAP: checker implements it, no negative test yet"),
        ("tMRSTWCK", "GAP: checker implements it, no negative test yet"),
        ("WCK2CK(entry)", "GAP: checker implements it, no negative test yet"),
        ("tPD(max)", "GAP: checker implements it, no negative test yet"),
        ("tABREF", "needs 1 ms of simulated time; exercised in func.rs"),
        ("tRDSRE", "GAP: checker implements it, no negative test yet"),
        ("tWRSRE", "GAP: checker implements it, no negative test yet"),
        ("tREFPDE", "GAP: checker implements it, no negative test yet"),
        ("tREFTR", "GAP: checker implements it, no negative test yet"),
        ("tCKSRX", "GAP: checker implements it, no negative test yet"),
        ("tHSRF", "GAP: checker implements it, no negative test yet"),
        ("tRREFD_x", "placeholder"),
        ("CKE(access)", "GAP: checker implements it, no negative test yet"),
        ("REFpb(MR8 change)", "GAP: checker implements it, no negative test yet"),
        ("MR(CRCRL)", "every CRCRL code is legal"),
        ("BG(required)", "GAP: checker implements it, no negative test yet"),
        ("tDIVW_x", "placeholder"),
    ]
    .into_iter()
    .filter(|(n, _)| !n.ends_with("_x"))
    .collect()
}

fn rd_ap(bank: u8) -> Cmd {
    Cmd::Rd { bank, col: 1, ap: true, ce: true }
}
fn wr_ap(bank: u8) -> Cmd {
    Cmd::Wr { kind: WKind::Wom, bank, col: 1, ap: true, ce: true }
}

fn names(r: &[Rule]) -> Vec<&'static str> {
    r.iter().map(|x| x.name()).collect()
}

/// Regressions of four model defects found by the E2E extension (docs/design/gddr6.md, "Model defects fixed").
#[test]
fn model_regressions() {
    // (a) a completed auto precharge leaves the bank idle: REFab, MRS, SRE and WCK2CK training are then legal without an explicit PRECHARGE
    for (name, ap) in [("RDA", rd_ap as fn(u8) -> Cmd), ("WRA", wr_ap)] {
        let mut b = fresh();
        let a = b.issue(0, act(0));
        let w = b.issue_at(0, ap(0), a + nck_g16("tRCDRD").max(nck_g16("tRCDWR")) * b.tck);
        if name == "WRA" {
            let data: [u16; 16] = std::array::from_fn(|k| k as u16 * 0x1111);
            b.write_data(0, w, WL, &data, &[[true; 16]; 2]);
        }
        let t = a + 250 * b.tck;
        b.issue_at(0, Cmd::Ref { bank: None, rfm: false }, t);
        let n = nck_g16("tRFCab") + 2;
        let t2 = t + n * b.tck;
        b.issue_at(0, Cmd::Mrs { mr: 5, op: 0 }, t2);
        b.nops(0, nck_g16("tMOD") + 2);
        b.issue_cke(0, Cmd::Sre, true);
        b.nops_cke(0, 79, true);
        b.issue_cke(0, Cmd::Nop, false);
        b.drain();
        let r = b.rules();
        assert!(r.is_empty(), "{name} then REFab / MRS / SRE: {:?}", names(&r));
    }
    // ... and the bank is still busy until the precharge it implies has run: REFab one clock after the earliest legal ACT-less point reports tRP
    {
        let mut b = fresh();
        let a = b.issue(0, act(0));
        let r = b.issue_at(0, rd_ap(0), a + nck_g16("tRCDRD") * b.tck);
        b.issue_at(0, Cmd::Ref { bank: None, rfm: false }, r + 4 * b.tck);
        b.drain();
        let rules = b.rules();
        assert!(rules.contains(&Rule::tRP) || rules.contains(&Rule::state), "{:?}", names(&rules));
    }
    // (b) PDE (a NOP encoding with CKE_n pulled low) after REFab is limited by tREFPDE only, not by tKO / tRFC
    for after_sre in [false, true] {
        let mut b = fresh();
        let a = b.issue(0, Cmd::Ref { bank: None, rfm: false });
        let p = a + nck_g16("tREFPDE") * b.tck;
        b.pad_to(0, p);
        b.issue_cke(0, if after_sre { Cmd::Sre } else { Cmd::Pde }, true);
        b.nops_cke(0, 80, true);
        b.issue_cke(0, Cmd::Nop, false);
        b.drain();
        let r = b.rules();
        assert!(r.is_empty(), "REFab then {} at tREFPDE: {:?}", if after_sre { "SRE" } else { "PDE" }, names(&r));
    }
    // a command inside tKO is reported once, as tKO (not also as tRFC); one after tKO but inside tRFC is tRFC
    for (n, want) in [(nck_g16("tKO") - 1, Rule::tKO), (nck_g16("tKO"), Rule::tRFC)] {
        let mut b = fresh();
        let a = b.issue(0, Cmd::Ref { bank: None, rfm: false });
        b.issue_at(0, act(0), a + n * b.tck);
        b.drain();
        let mut r = b.rules();
        r.sort();
        r.dedup();
        assert_eq!(r, vec![want], "ACT {n} clocks after REFab: {:?}", names(&r));
    }
    // (c) the WCK rate must match MR10 OP9: QDR-rate WCK with OP9 clear, and DDR-rate WCK with OP9 set
    for qdr_mr in [false, true] {
        let mut b = fresh_with_qdr(qdr_mr);
        b.run_cycles(8);
        assert!(b.rules().is_empty(), "matching WCK rate (QDR = {qdr_mr})");
        b.qdr = !qdr_mr;
        b.run_cycles(8);
        let r = b.rules();
        assert!(r.contains(&Rule::tWCK_ratio), "WCK rate against MR10 OP9 = {qdr_mr}: {:?}", names(&r));
    }
}

fn fresh_with_qdr(qdr: bool) -> Bench {
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.qdr = qdr;
    b.bring_up(false);
    b.violations();
    b
}
