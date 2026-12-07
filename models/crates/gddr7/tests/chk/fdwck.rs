// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-GDDR7: the WCK frequency change outside sleep (§3.1 step 7, §6.17), FD_FLAG and the postponed MR10 - MR15 (§4), Self Refresh with TR = H
//! (§6.14 Table 103, Figure 112, Table 150 tSRE2LDFF / tSRE2RDTR / tSRE2WRTR). Every rule: one step on the violating side is reported, exactly at the limit not.

use crate::Cover;
use crate::other::{bad_parity, csp_frame, fresh, idle_training, mr9, rules, uniq};
use gddr7::bench::*;
use gddr7::ca::*;
use gddr7::pam3::*;
use gddr7::*;

fn cfg(twck: u32) -> Config {
    Config::new(twck, Density::Gb16).unwrap()
}

/// WCK(fchange): one WCK period of 1000 + `step` ps among periods of 1000 ps (the tolerance is 1000 / 32 = 31 ps, defined here); the rising edge is placed exactly.
fn wck_step(step: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(1000, &[]);
    b.nop_frames(4);
    b.take_violations();
    b.head_ps = Some(((b.twck / 4) as i64 + step) as u64);
    b.nop_frames(1);
    b.nop_frames(3);
    rules(&mut b)
}

/// A sustained WCK frequency change outside sleep in normal operation.
fn wck_sustained(new_tw: u64) -> Vec<Rule> {
    let (mut b, _) = fresh(1000, &[]);
    b.nop_frames(4);
    b.take_violations();
    b.twck = new_tw;
    b.nop_frames(4);
    rules(&mut b)
}

/// MR15 CAPAR enable then a frame with a parity error: was the error reported (CAPAR active)? `fd`: FD_FLAG = 1B; `sleep`: a sleep (frequency change sequence) follows the MRS.
fn fd_capar_seen(fd: bool, sleep: bool) -> bool {
    let (mut b, _) = fresh(250, &[(0, (fd as u16) << 11 | 1 << 5)]);
    let tm = b.dev.timings().clone();
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 15, op: 1 | 3 << 8 });
    b.par_en = true;
    b.idle_to(c + 2 * tm.tmod + 4);
    if sleep {
        let tw = b.twck;
        b.sleep_retune(tw);
        b.nop_frames(tm.tcsp_post + 2);
    }
    bad_parity(&mut b, &RowCmd::Preab, &ColCmd::Cnop { two: true });
    b.nop_frames(8);
    rules(&mut b).contains(&Rule::capar_error)
}

/// The MR12 code the device holds after `writes` (MRS to MR12 with FD_FLAG = 0B) and, when `sleep`, a sleep with the frequency change sequence.
fn fd_mr12_after(writes: &[u16], sleep: bool) -> (u16, Vec<Rule>) {
    let (mut b, _) = fresh(250, &[(0, 1 << 5)]);
    let tm = b.dev.timings().clone();
    for &w in writes {
        let c = b.cyc + 3;
        b.row(c, RowCmd::Mrs { mr: 12, op: w });
        b.idle_to(c + tm.tmod + 4);
    }
    let before = b.dev.mode_regs().r[12];
    if sleep {
        let tw = b.twck;
        b.sleep_retune(tw);
        b.nop_frames(tm.tcsp_post + 2);
    }
    let after = b.dev.mode_regs().r[12];
    (if sleep { after } else { before }, rules(&mut b))
}

/// FD_FLAG rules: a list of MRS (mr, op) after a bring-up with the MR0 extra `mr0`; returns the rules reported by the list.
fn fd_mrs(mr0: u16, list: &[(u8, u16)]) -> Vec<Rule> {
    let (mut b, _) = fresh(250, &[(0, mr0)]);
    let tm = b.dev.timings().clone();
    for &(mr, op) in list {
        let c = b.cyc + 3;
        b.row(c, RowCmd::Mrs { mr, op });
        if mr == 15 && mr0 >> 11 & 1 != 0 {
            b.par_en = op & 1 != 0;
        }
        b.idle_to(c + 2 * tm.tmod + 6);
    }
    rules(&mut b)
}

pub fn fd_wck(cov: &mut Cover) {
    // the legal frequency change of the bring-up (SLE, WCK restart at the operating rate, tSLX, tSLXFC, CSP): nothing reported
    for tw in [143u32, 250, 500, 1000] {
        let mut b = Bench::new(cfg(tw));
        let l = Bench::default_lats(b.dev.timings());
        b.bring_up(&l, &[]);
        b.nop_frames(8);
        assert!(b.take_violations().is_empty(), "the legal bring-up at tWCK {tw} ps reports violations");
    }
    // WCK(fchange): a period 31 ps (= 1000 / 32) off is within the tolerance in both directions, 32 ps off is reported
    for up in [1i64, -1] {
        let at = wck_step(31 * up);
        assert!(at.is_empty(), "WCK period {} ps off at the limit: {:?}", 31 * up, uniq(at));
        let neg = wck_step(32 * up);
        assert!(neg.contains(&Rule::WCK_fchange), "WCK period {} ps off: not reported", 32 * up);
        assert!(neg.iter().all(|r| *r == Rule::WCK_fchange), "only WCK(fchange): {:?}", uniq(neg));
    }
    cov.pos(Rule::WCK_fchange);
    cov.neg(Rule::WCK_fchange);
    // sustained changes of the clock outside sleep, up and down: one report per change
    for tw in [500u64, 2000, 143] {
        let r = wck_sustained(tw);
        assert!(r.contains(&Rule::WCK_fchange), "tWCK 1000 -> {tw} ps outside sleep");
    }
    // a change takes one transitional period (between the last old and the first new edge) and the first full new period: at most two reports, none after
    let n = wck_sustained(500).iter().filter(|r| **r == Rule::WCK_fchange).count();
    assert!((1..=2).contains(&n), "{n} reports for one change");
    assert!(wck_step(0).is_empty());

    // FD_FLAG = 0B postpones MR10 - MR15 until the sleep exit: CAPAR is not active before it, active after it; FD_FLAG = 1B applies it after tMOD15
    assert!(!fd_capar_seen(false, false), "CAPAR enable postponed (FD_FLAG = 0B): no parity check before the sleep");
    assert!(fd_capar_seen(false, true), "the postponed CAPAR enable takes effect at the sleep exit");
    assert!(fd_capar_seen(true, false), "FD_FLAG = 1B: CAPAR enabled after tMOD15");
    // only the last code written to an FDMR is kept; writing the current code back cancels the change
    let cur = (cfg(250).mr12_code() as u16) << 4;
    let (m, r) = fd_mr12_after(&[cur | 1 << 10, cur | 1 << 11], true);
    assert_eq!(m, cur | 1 << 11, "the last MR12 code wins at the sleep exit: {:?}", uniq(r));
    let (m, _) = fd_mr12_after(&[cur | 1 << 10, cur | 1 << 11], false);
    assert_eq!(m, cur, "before the sleep MR12 keeps its code");
    let (m, _) = fd_mr12_after(&[cur | 1 << 10, cur], true);
    assert_eq!(m, cur, "writing the current code back cancels the change");

    // FD_FLAG(pending): FD_FLAG 0B -> 1B while an FDMR change is pending; cancelled by the old code, or none pending: legal
    let fd1 = 1 << 11;
    let pend = fd_mrs(1 << 5, &[(14, 0x30), (0, fd1 | 1 << 8 | 1 << 5)]);
    assert!(pend.contains(&Rule::FD_FLAG_pending), "FD_FLAG 1B with MR14 pending");
    cov.neg(Rule::FD_FLAG_pending);
    let cancel = fd_mrs(1 << 5, &[(14, 0x30), (14, 0x2f), (0, fd1 | 1 << 8 | 1 << 5)]);
    assert!(!cancel.contains(&Rule::FD_FLAG_pending), "the old code written back cancels the pending change: {:?}", uniq(cancel));
    assert!(!fd_mrs(1 << 5, &[(0, fd1 | 1 << 8 | 1 << 5)]).contains(&Rule::FD_FLAG_pending));
    cov.pos(Rule::FD_FLAG_pending);
    // FD_FLAG(MR12): MR12 written with FD_FLAG = 1B
    let c12 = (cfg(250).mr12_code() as u16) << 4;
    assert!(fd_mrs(fd1, &[(12, c12)]).contains(&Rule::FD_FLAG_mr12));
    cov.neg(Rule::FD_FLAG_mr12);
    assert!(!fd_mrs(0, &[(12, c12)]).contains(&Rule::FD_FLAG_mr12));
    cov.pos(Rule::FD_FLAG_mr12);
    // FD_FLAG(CAPAR): with FD_FLAG = 1B CAPAR2ERR does not change while CAPAR is on, CAPARBLK_LAT not while CAPAR and CAPARBLK are on
    let on = 1 | 3 << 8;
    assert!(fd_mrs(fd1, &[(15, on), (15, 1 | 4 << 8)]).contains(&Rule::FD_FLAG_capar), "CAPAR2ERR changed with CAPAR on");
    assert!(!fd_mrs(fd1, &[(15, 3 << 8), (15, 4 << 8)]).contains(&Rule::FD_FLAG_capar), "CAPAR off: CAPAR2ERR may change");
    assert!(!fd_mrs(fd1, &[(15, on), (15, on)]).contains(&Rule::FD_FLAG_capar), "no change");
    let blk = 1 | 1 << 1 | 3 << 8;
    assert!(fd_mrs(fd1, &[(15, on), (15, blk), (15, blk | 1 << 3)]).contains(&Rule::FD_FLAG_capar), "CAPARBLK_LAT changed with CAPAR and CAPARBLK on");
    assert!(!fd_mrs(fd1, &[(15, on), (15, on | 1 << 3)]).contains(&Rule::FD_FLAG_capar), "CAPARBLK off: the latency may change");
    cov.neg(Rule::FD_FLAG_capar);
    cov.pos(Rule::FD_FLAG_capar);
    // tMOD15 only for the immediate (FD_FLAG = 1B) update; the postponed one costs nothing at the MRS
    let r = fd_mrs(0, &[(15, 1 | 3 << 8)]);
    assert!(!r.contains(&Rule::tMOD15), "{:?}", uniq(r));
}

/// Self Refresh entry with `tr`, one command at SRE + limit + `delta` nCK4 (cmd: 0 LDFF, 1 RDTR, 2 WRTR, 3 MRS, 4 IRD, 5 RCKSTRT, 6 RDWTEC, 7 RCKSTOP); commands without a tSRE2
/// delay are issued after tCPDED.
fn sr_cmd(tw: u32, tr: bool, cmd: u8, delta: i64) -> Vec<Rule> {
    let (mut b, l) = fresh(tw, &[(9, mr9(2, 2))]);
    let tm = b.dev.timings().clone();
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sre { tr });
    let at = match cmd {
        0 => t0 + tm.tsre2ldff + delta,
        1 | 6 => t0 + tm.tsre2rdtr + delta,
        2 => t0 + tm.tsre2wrtr + delta,
        _ => t0 + 14 + delta,
    };
    match cmd {
        0 => b.row(at, RowCmd::Ldff { b: 0, d: 5 }),
        1 => b.col(at, ColCmd::Rdtr),
        2 => {
            b.col(at, ColCmd::Wrtr);
            b.plan_pam3(at + l.wl as i64, &encode_pam3(&[0x55aa_55aa; 8], Md::default(), false));
        }
        3 => b.row(at, RowCmd::Mrs { mr: 3, op: l.ras as u16 }),
        4 => b.col(at, ColCmd::Ird { ira: 0 }),
        5 => b.col(at, ColCmd::Rckstrt),
        6 => b.col(at, ColCmd::Rdwtec),
        _ => b.col(at, ColCmd::Rckstop),
    }
    b.idle_to(at + 60);
    rules(&mut b)
}

/// The commands the channel accepts in Self Refresh with TR = H, back to back at their limits, then SRX, tXS and a bank command: nothing is reported.
fn sr_clean() -> Vec<Rule> {
    let (mut b, l) = fresh(143, &[]);
    let tm = b.dev.timings().clone();
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sre { tr: true });
    let mut c = t0 + 14;
    b.row(c, RowCmd::Mrs { mr: 3, op: l.ras as u16 });
    c += tm.tmod + 4;
    b.col(c, ColCmd::Ird { ira: 0 });
    c = (c + 40).max(t0 + tm.tsre2ldff);
    b.row(c, RowCmd::Ldff { b: 0, d: 5 });
    c = (c + 60).max(t0 + tm.tsre2wrtr);
    b.col(c, ColCmd::Wrtr);
    b.plan_pam3(c + l.wl as i64, &encode_pam3(&[0x55aa_55aa; 8], Md::default(), false));
    c = (c + l.wl as i64 + 2 + tm.twtr + 20).max(t0 + tm.tsre2rdtr);
    b.col(c, ColCmd::Rdtr);
    c += (l.rl + l.dqerl) as i64 + 20;
    let x = c.max(t0 + tm.tsr + 2);
    b.row(x, RowCmd::PdxSrx);
    b.row(x + tm.trfcab + 4, RowCmd::Act { bank: 1, row: 3 });
    b.nop_frames(4);
    rules(&mut b)
}

/// A CA training round trip started by CATE issued in Self Refresh (`tr`), the channel returns to Self Refresh: an ACT is a STATE violation, SRX + tXS and an ACT is legal.
fn sr_cate(tr: bool) -> (Vec<Rule>, bool) {
    let (mut b, _) = fresh(143, &[]);
    let tm = b.dev.timings().clone();
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sre { tr });
    b.row(t0 + 14, RowCmd::Cate);
    idle_training(&mut b, 120);
    b.ca_train_and_catx();
    b.nop2_and_csp();
    b.nop_frames(tm.tcsp_post + 4);
    let back_in_sr = b.dev.state() == St::Sr;
    let c = b.cyc + 3;
    b.row(c, RowCmd::Act { bank: 0, row: 1 });
    let probe = rules(&mut b);
    let c = (b.cyc + 3).max(t0 + tm.tsr + 4);
    b.row(c, RowCmd::PdxSrx);
    b.row(c + tm.trfcab + 4, RowCmd::Act { bank: 0, row: 1 });
    b.nop_frames(4);
    let r = rules(&mut b);
    (r, back_in_sr && probe == vec![Rule::state])
}

/// SLE in Self Refresh (`from_sr`) or SRSE: the exit returns the channel to Self Refresh with TR = H (an MRS is legal, an ACT is a STATE violation), SRX and tXS follow.
fn sr_sleep(from_sr: bool) -> (Vec<Rule>, bool) {
    let (mut b, l) = fresh(143, &[(0, 1 << 5 | 1 << 6)]);
    let tm = b.dev.timings().clone();
    let t0 = b.cyc + 4;
    if from_sr {
        b.row(t0, RowCmd::Sre { tr: false });
        b.row(t0 + tm.tsr + 2, RowCmd::Sle);
    } else {
        b.row(t0, RowCmd::Srse);
    }
    b.nop_frames(24);
    let enter = b.dev.sleep_entered_at();
    b.advance((enter + tm.tsrfslp_ps as u64).saturating_sub(b.t) + 1000);
    b.pins.ca[0] = Level::M1;
    b.eval();
    b.advance(tm.tslx as u64 * tm.tck4_ps);
    b.pins.ca[0] = Level::P1;
    b.eval();
    for _ in 0..((tm.tcsp_pre as u64 * tm.tck4_ps) / b.twck + 8) {
        b.cycle([Level::P1; 5]);
    }
    while b.n % 4 != 0 {
        b.cycle([Level::P1; 5]);
    }
    csp_frame(&mut b);
    b.cyc = b.n / 4;
    b.nop_frames(tm.tcsp_post + 4);
    let in_sr = b.dev.state() == St::Sr;
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 3, op: l.ras as u16 });
    let c2 = c + tm.tmod + 4;
    b.row(c2, RowCmd::Act { bank: 0, row: 1 });
    let probe = rules(&mut b);
    let c3 = c2 + 4;
    b.row(c3, RowCmd::PdxSrx);
    b.row(c3 + tm.trfcab + 4, RowCmd::Act { bank: 0, row: 1 });
    b.nop_frames(4);
    let r = rules(&mut b);
    (r, in_sr && probe == vec![Rule::state])
}

pub fn sr_tr(cov: &mut Cover) {
    // the legal TR = H flow
    let r = sr_clean();
    assert!(r.is_empty(), "Self Refresh with TR = H, every command at its limit: {:?}", uniq(r));
    // SR(TR): every command of Table 103 note 1 with TR = L is reported, with TR = H it is not
    for cmd in 0..8u8 {
        let neg = sr_cmd(143, false, cmd, 40);
        assert!(neg.contains(&Rule::SR_tr), "command {cmd} in Self Refresh with TR = L: {:?}", uniq(neg));
        let pos = sr_cmd(143, true, cmd, 40);
        assert!(!pos.contains(&Rule::SR_tr), "command {cmd} with TR = H: {:?}", uniq(pos));
    }
    cov.neg(Rule::SR_tr);
    cov.pos(Rule::SR_tr);
    // tSRE2LDFF / tSRE2RDTR / tSRE2WRTR: one nCK4 short is reported, exactly at the limit not; RDWTEC shares tSRE2RDTR
    // (at four data rates; the limit in ps is the profile's ns value rounded up to whole nCK4: at the limit it is met, one nCK4 earlier it is not)
    for tw in [143u32, 167, 250, 500] {
        let tm = Bench::new(cfg(tw)).dev.timings().clone();
        for (cmd, rule, ns) in [(0u8, Rule::tSRE2LDFF, 50_000i64), (1, Rule::tSRE2RDTR, 60_000), (2, Rule::tSRE2WRTR, 70_000), (6, Rule::tSRE2RDTR, 60_000)] {
            let lim = match cmd {
                0 => tm.tsre2ldff,
                2 => tm.tsre2wrtr,
                _ => tm.tsre2rdtr,
            };
            assert!(lim * tm.tck4_ps as i64 >= ns && (lim - 1) * (tm.tck4_ps as i64) < ns, "{} nCK4 of {} ps is not the ceiling of {ns} ps", lim, tm.tck4_ps);
            let neg = sr_cmd(tw, true, cmd, -1);
            assert!(neg.contains(&rule), "{} at tWCK {tw}: not reported one nCK4 early: {:?}", rule.name(), uniq(neg));
            let at = sr_cmd(tw, true, cmd, 0);
            assert!(!at.contains(&rule), "{} at tWCK {tw}: reported at the limit: {:?}", rule.name(), uniq(at));
            cov.neg(rule);
            cov.pos(rule);
        }
    }
    // CATE regardless of TR, the channel returns to Self Refresh after the CSP; SLE in Self Refresh and SRSE exit to Self Refresh with TR = H
    for tr in [false, true] {
        let (r, ok) = sr_cate(tr);
        assert!(ok, "CATE in Self Refresh (TR = {tr}): the CSP returns the channel to Self Refresh");
        assert!(r.is_empty(), "CATE in Self Refresh (TR = {tr}): {:?}", uniq(r));
    }
    for from_sr in [true, false] {
        let (r, ok) = sr_sleep(from_sr);
        assert!(ok, "sleep from Self Refresh {from_sr}: the exit returns to Self Refresh TR = H (MRS legal, ACT a STATE violation)");
        assert!(r.is_empty(), "sleep from Self Refresh {from_sr}: {:?}", uniq(r));
    }
}
