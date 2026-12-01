// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-GDDR7 (command-to-command rules): for every rule of the delay matrix (JESD239F Table 90 and the command-delay rows of Table 150) a
//! negative run (the next command one nCK4 early: the rule must be reported) and a positive run at exactly the limit (the rule must not be
//! reported). The limits are written out here again from the printed formulas, independent of `gap.rs`.
//! A rule whose limit is a single nCK4 more than the CA bus needs for the two commands (two 8-cycle commands are 2 nCK4 apart at best)
//! cannot be violated by one early command at the pins; its negative run is listed in `UNREACHABLE` and only the positive run executes.

#![allow(clippy::needless_range_loop)]
use gddr7::bench::*;
use gddr7::ca::*;
use gddr7::*;

#[derive(Clone, Copy, Debug)]
enum C {
    Act(u8),
    Rd(u8),
    Rda(u8),
    Wr(u8),
    Wra(u8),
    Pre(u8),
    Preab,
    Refpb(u8),
    Refab(bool),
    Rfmpb(u8),
    Rfmab,
    Mrs,
    Ldff,
    Rdtr,
    Wrtr,
    Ird,
    Ird2,
    Pde,
    Sle,
    Rckstrt,
    Rckstop,
}

fn send(b: &mut Bench, c_last: i64, c: C) {
    match c {
        C::Act(bank) => b.row(c_last, RowCmd::Act { bank, row: 0x40 + bank as u32 }),
        C::Rd(bank) => b.col(c_last, ColCmd::Rd { bank, col: 1, ap: false }),
        C::Rda(bank) => b.col(c_last, ColCmd::Rd { bank, col: 1, ap: true }),
        C::Wr(bank) => b.col(c_last, ColCmd::Wr { bank, col: 1, ap: false }),
        C::Wra(bank) => b.col(c_last, ColCmd::Wr { bank, col: 1, ap: true }),
        C::Pre(bank) => b.row(c_last, RowCmd::Prepb { bank, drfm: false }),
        C::Preab => b.row(c_last, RowCmd::Preab),
        C::Refpb(bank) => b.row(c_last, RowCmd::Refpb { bank }),
        C::Refab(tr) => b.row(c_last, RowCmd::Refab { tr }),
        C::Rfmpb(bank) => b.row(c_last, RowCmd::Rfmpb { bank, drfm: false }),
        C::Rfmab => b.row(c_last, RowCmd::Rfmab),
        C::Mrs => b.row(c_last, RowCmd::Mrs { mr: 5, op: 0 }),
        C::Ldff => b.row(c_last, RowCmd::Ldff { b: 0, d: 0 }),
        C::Rdtr => b.col(c_last, ColCmd::Rdtr),
        C::Wrtr => b.col(c_last, ColCmd::Wrtr),
        C::Ird => b.col(c_last, ColCmd::Ird { ira: 1 }),
        C::Ird2 => b.col(c_last, ColCmd::Ird { ira: 2 }),
        C::Rckstrt => b.col(c_last, ColCmd::Rckstrt),
        C::Rckstop => b.col(c_last, ColCmd::Rckstop),
        C::Pde => b.row(c_last, RowCmd::Pde),
        C::Sle => b.row(c_last, RowCmd::Sle),
    }
}

/// MR9 of the RCK cases: RCKEN 8 (OP[7:3] = 2), RCK_LS 2 (OP2 = 1), RCKSTOP_LAT 12 (OP[11:9] = 1); the RCK mode is added per case.
const MR9_BASE: u16 = 1 << 2 | 2 << 3 | 1 << 9;

struct X {
    tm: Timings,
    l: Lats,
    bl8: i64,
    rcken: i64,
    rck_ls: i64,
    stop: i64,
}

impl X {
    fn rdlat(&self) -> i64 {
        (self.l.rl + self.l.dqerl) as i64 + self.bl8
    }
    fn wrlat(&self) -> i64 {
        self.l.wl as i64 + self.bl8
    }
}

struct Case {
    rule: Rule,
    open: &'static [u8],
    prev: C,
    next: C,
    gap: fn(&X) -> i64,
    /// RCK mode (MR9 OP[1:0]) programmed before the case; 0 = MR9 untouched.
    rck: u16,
}

macro_rules! case {
    ($r:ident, $open:expr, $p:expr, $n:expr, $g:expr) => {
        Case { rule: Rule::$r, open: $open, prev: $p, next: $n, gap: $g, rck: 0 }
    };
    ($r:ident, $open:expr, $m:expr, $p:expr, $n:expr, $g:expr) => {
        Case { rule: Rule::$r, open: $open, prev: $p, next: $n, gap: $g, rck: $m }
    };
}

fn cases() -> Vec<Case> {
    use C::*;
    vec![
        case!(tRCDRD, &[], Act(0), Rd(0), |x| x.tm.trcdrd),
        case!(tRCDWR, &[], Act(0), Wr(0), |x| x.tm.trcdwr),
        case!(tRCDLTR, &[], Act(0), Ldff, |x| x.tm.trcdtr),
        case!(tRCDRTR, &[], Act(0), Rdtr, |x| x.tm.trcdtr),
        case!(tRCDWTR, &[], Act(0), Wrtr, |x| x.tm.trcdtr),
        case!(tRAS, &[], Act(0), Pre(0), |x| x.l.ras as i64),
        case!(tRRD, &[], Act(0), Act(1), |x| x.tm.trrd),
        case!(tACTMRS, &[], Act(0), Mrs, |x| x.tm.tmrd),
        case!(tACTPDE, &[], Act(0), Pde, |_| 2),
        case!(tRTPSB, &[0], Rd(0), Pre(0), |x| x.tm.trtpsb),
        case!(tRDMRS, &[0], Rd(0), Mrs, |x| x.rdlat() + 2),
        case!(tRTW, &[0, 1], Rd(0), Wr(1), |x| x.rdlat() + 3 - x.l.wl as i64),
        case!(tCCDSB, &[0], Rd(0), Rd(0), |_| 4),
        case!(tCCD, &[0, 1], Rd(0), Rd(1), |x| x.bl8),
        case!(tRDRTR, &[0], Rd(0), Rdtr, |x| x.rdlat() + 2),
        case!(tRDTLT, &[0], Rd(0), Ldff, |x| x.rdlat() + 2),
        case!(tRDREFab, &[0], Rd(0), Refab(false), |x| x.rdlat() + 2),
        case!(tRDPDE, &[0], Rd(0), Pde, |x| x.rdlat() + 2),
        case!(tRP, &[0], Rda(0), Act(0), |x| x.l.rtpsb as i64 + x.tm.trp),
        case!(tRDASLE, &[0], Rda(0), Sle, |x| (x.rdlat() + 4).max(x.l.rtpsb as i64 + x.tm.trp)),
        case!(tWR, &[0], Wr(0), Pre(0), |x| x.wrlat() + x.tm.twr),
        case!(tWRMRS, &[0], Wr(0), Mrs, |x| x.wrlat() + x.l.wrcrc2err as i64 + 2),
        case!(tWRAMRS, &[0], Wra(0), Mrs, |x| x.wrlat() + x.l.wrcrc2err as i64 + 2 + x.tm.twr + x.tm.trp),
        case!(tCCDSB, &[0], Wr(0), Wr(0), |_| 4),
        case!(tCCD, &[0, 1], Wr(0), Wr(1), |x| x.bl8),
        case!(tWTR, &[0, 1], Wr(0), Rd(1), |x| x.wrlat() + x.tm.twtr),
        case!(tWTRSB, &[0], Wr(0), Rd(0), |x| x.wrlat() + x.tm.twtrsb),
        case!(tWTRSB, &[0], Wr(0), Rda(0), |x| x.wrlat() + (x.tm.twr - x.tm.trtpsb).max(x.tm.twtrsb)),
        case!(tWRTLT, &[0], Wr(0), Ldff, |x| x.wrlat() + x.tm.twtr),
        case!(tWRRTR, &[0], Wr(0), Rdtr, |x| x.wrlat() + x.tm.twtr),
        case!(tWRWTR, &[0], Wr(0), Wrtr, |x| x.wrlat() + 2),
        case!(tWRPDE, &[0], Wr(0), Pde, |x| x.wrlat() + 2 + x.l.wrcrc2err as i64),
        case!(tRP, &[0], Wra(0), Act(0), |x| x.wrlat() + x.l.wr as i64 + x.tm.trp),
        case!(tWRASLE, &[0], Wra(0), Sle, |x| x.wrlat() + 2 + (x.l.wrcrc2err as i64).max(x.l.wr as i64 + x.tm.trp)),
        case!(tRP, &[0], Pre(0), Act(0), |x| x.tm.trp),
        case!(tRP, &[0, 1], Preab, Act(1), |x| x.tm.trp),
        case!(tPPD, &[0, 1], Pre(0), Pre(1), |_| 2),
        case!(tPRESLE, &[0], Pre(0), Sle, |x| x.tm.trp + 2),
        case!(tPREPDE, &[0], Pre(0), Pde, |_| 2),
        case!(tRFCpb, &[], Refpb(0), Act(0), |x| x.tm.trfcpb),
        case!(tRREFD, &[], Refpb(0), Refpb(1), |x| x.tm.trrefd),
        case!(tRREFD, &[], Refpb(0), Act(1), |x| x.tm.trrefd),
        case!(tREFPDE, &[], Refpb(0), Pde, |_| 2),
        case!(tREFpbSLE, &[], Refpb(0), Sle, |x| x.tm.trfcpb + 2),
        case!(tRFMpb, &[], Rfmpb(0), Act(0), |x| x.tm.trfmpb),
        case!(tRFCab, &[], Refab(false), Act(0), |x| x.tm.trfcab),
        case!(tREFabSLE, &[], Refab(false), Sle, |x| x.tm.trfcab + 2),
        case!(tREFMRS, &[], Refab(true), Mrs, |x| x.tm.tko.max(x.tm.tmrd)),
        case!(tREFLDFF, &[], Refab(true), Ldff, |x| x.tm.tko.max(x.tm.trrefd)),
        case!(tKO, &[], Refab(true), Rdtr, |x| x.tm.tko),
        case!(tRFMab, &[], Rfmab, Act(0), |x| x.tm.trfmab),
        case!(tMRD, &[], Mrs, Mrs, |x| x.tm.tmrd),
        case!(tMOD, &[], Mrs, Act(0), |x| x.tm.tmod),
        case!(tMRSPDE, &[], Mrs, Pde, |x| x.tm.tmod),
        case!(tMRSSLE, &[], Mrs, Sle, |x| x.tm.tmod),
        case!(tLTLTR, &[0], Ldff, Ldff, |x| x.tm.tltltr),
        case!(tLTRTR, &[0], Ldff, Rdtr, |x| x.tm.tltrtr),
        case!(tLTRR, &[0], Ldff, Refpb(1), |x| x.tm.trrefd),
        case!(tRTRRD, &[0], Rdtr, Rd(0), |x| (x.l.rl as i64) + x.bl8 + 2),
        case!(tRTRRTR, &[0], Rdtr, Rdtr, |x| (x.l.rl as i64) + x.bl8 + 2),
        case!(tRTRTLT, &[0], Rdtr, Ldff, |x| (x.l.rl as i64) + x.bl8 + 2),
        case!(tRTRWR, &[0], Rdtr, Wr(0), |x| (x.l.rl as i64) + x.bl8 + 3 - x.l.wl as i64),
        case!(tRDMRS, &[0], Rdtr, Mrs, |x| (x.l.rl as i64) + x.bl8 + 2),
        case!(tRDPDE, &[0], Rdtr, Pde, |x| (x.l.rl as i64) + x.bl8 + 2),
        case!(tIRD2IRD, &[0], Ird, Ird2, |x| x.tm.tird2ird),
        case!(tIRD2IRDSA, &[0], Ird, Ird, |x| x.bl8),
        case!(tRPD, &[0], Pre(0), Refpb(1), |_| 2),
        case!(tRCKSTRT2RD, &[0], 2, Rckstrt, Rd(0), |_| 2),
        case!(tRCKSTRT2RD, &[0], 2, Rckstrt, Ird, |_| 2),
        case!(tRCKST2SP, &[], 2, Rckstrt, Rckstop, |x| x.rcken + x.rck_ls + x.tm.rck_hs_min),
        case!(tRD2RCKSTOP, &[0], 1, Rd(0), Rckstop, |x| x.rdlat() + 2 - x.stop),
        case!(tRD2RCKSTOP, &[0], 1, Rdtr, Rckstop, |x| x.rdlat() + 2 - x.stop),
        case!(tRD2RCKSTOP, &[0], 1, Ird, Rckstop, |x| x.rdlat() + 2 - x.stop),
        case!(tRCKSP2ST, &[], 2, Rckstop, Rckstrt, |x| x.tm.trcksp2st.max(x.stop - x.tm.rck_lz_ps / x.tm.tck4_ps as i64)),
        case!(tRCKSP2ST, &[0], 2, Rckstop, Rd(0), |x| x.tm.trcksp2st.max(x.stop - x.tm.rck_lz_ps / x.tm.tck4_ps as i64)),
        case!(tRCKSTOP2MRS, &[], 2, Rckstop, Mrs, |x| x.stop + 2),
        case!(tRCKSTRT2MRS, &[], 2, Rckstrt, Mrs, |x| x.rcken + 2),
        case!(tRCKSTOP2PDE, &[], 2, Rckstop, Pde, |x| x.stop + 2),
        case!(tRCKSTRT2PDE, &[], 2, Rckstrt, Pde, |x| x.rcken + x.rck_ls + 2),
        case!(tWTRTR, &[0], Wrtr, Rdtr, |x| x.wrlat() + 2),
        case!(tWTRWR, &[0], Wrtr, Wr(0), |x| x.wrlat() + 2),
        case!(tWRMRS, &[0], Wrtr, Mrs, |x| x.wrlat() + x.l.wrcrc2err as i64 + 2),
        case!(tWRPDE, &[0], Wrtr, Pde, |x| x.wrlat() + 2 + x.l.wrcrc2err as i64),
    ]
}

fn frames(c: C) -> i64 {
    match c {
        C::Act(_) | C::Rd(_) | C::Rda(_) | C::Wr(_) | C::Wra(_) | C::Mrs | C::Ldff | C::Ird | C::Ird2 | C::Rdtr | C::Wrtr | C::Rckstrt | C::Rckstop => 2,
        _ => 1,
    }
}

fn run(case: &Case, twck: u32, delta: i64) -> (Vec<Rule>, i64) {
    let mut b = Bench::new(Config::new(twck, Density::Gb16).unwrap());
    let lats = Bench::default_lats(b.dev.timings());
    let extra: Vec<(u8, u16)> = if case.rck != 0 { vec![(9, MR9_BASE | case.rck)] } else { vec![] };
    b.bring_up(&lats, &extra);
    b.take_violations();
    let x = X { tm: b.dev.timings().clone(), l: lats.clone(), bl8: 2, rcken: 8, rck_ls: 2, stop: 12 };
    // open the banks the case needs, far enough in the past that every row timing is met
    let mut c = b.cyc + 4;
    for &bank in case.open {
        c += 2 + x.tm.trrd;
        b.row(c, RowCmd::Act { bank, row: 0x40 + bank as u32 });
    }
    let t0 = c + 6 * (x.tm.trcdrd + x.tm.trcdwr + x.l.ras as i64) + 400;
    b.idle_to(t0 - 3);
    b.take_violations();
    let gap = (case.gap)(&x);
    send(&mut b, t0, case.prev);
    let tn = t0 + gap + delta;
    let need = tn + 1 - frames(case.next);
    if need < b.cyc {
        return (vec![], gap);
    }
    send(&mut b, tn, case.next);
    b.nop_frames(4);
    let v = b.take_violations();
    (v.iter().map(|v| v.rule).collect(), gap)
}

/// Pairs whose one-early command would overlap the previous one on the CA bus.
fn unreachable_neg(case: &Case, gap: i64) -> bool {
    let tn = gap - 1;
    tn + 1 - frames(case.next) < 1
}

pub fn check_all(twck: u32, cov: &mut crate::Cover) {
    for (i, case) in cases().iter().enumerate() {
        let (pos, gap) = run(case, twck, 0);
        assert!(!pos.contains(&case.rule), "case {i} {:?} -> {:?}: {} reported AT its limit ({gap}) at tWCK {twck}", case.prev, case.next, case.rule.name());
        cov.pos(case.rule);
        if unreachable_neg(case, gap) {
            continue;
        }
        let (neg, _) = run(case, twck, -1);
        assert!(neg.contains(&case.rule), "case {i} {:?} -> {:?}: {} NOT reported one nCK4 early (limit {gap}) at tWCK {twck}: got {:?}", case.prev, case.next, case.rule.name(), neg.iter().map(|r| r.name()).collect::<Vec<_>>());
        cov.neg(case.rule);
    }
}

/// tRC needs three commands: ACT, the earliest legal PRE, then ACT one nCK4 before ACT + tRC (tRP is reported as well; the rule that must
/// appear is tRC, the positive run must be clean of both).
pub fn chk_trc(cov: &mut crate::Cover) {
    for (delta, want) in [(-1i64, true), (0, false)] {
        let mut b = Bench::new(Config::new(143, Density::Gb16).unwrap());
        let lats = Bench::default_lats(b.dev.timings());
        b.bring_up(&lats, &[]);
        b.take_violations();
        let tm = b.dev.timings().clone();
        let t0 = b.cyc + 6;
        b.row(t0, RowCmd::Act { bank: 2, row: 0x10 });
        let tpre = t0 + lats.ras as i64;
        b.row(tpre, RowCmd::Prepb { bank: 2, drfm: false });
        let tr = t0 + lats.ras as i64 + tm.trp + delta;
        b.row(tr, RowCmd::Act { bank: 2, row: 0x11 });
        b.nop_frames(3);
        let v: Vec<Rule> = b.take_violations().iter().map(|v| v.rule).collect();
        assert_eq!(v.contains(&Rule::tRC), want, "{v:?}");
        assert_eq!(v.contains(&Rule::tRP), want, "{v:?}");
    }
    cov.pos(Rule::tRC);
    cov.neg(Rule::tRC);
}
