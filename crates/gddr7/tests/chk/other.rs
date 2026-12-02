// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-GDDR7 (everything that is not a command-to-command delay): initialisation, CA training exit and CSP, power states, refresh budgets,
//! parity / CRC reporting, mode register legality, data coding and training sequences. Every function states its rule, runs the case one
//! step on the violating side (rule must be reported) and exactly at the limit / with a legal control (rule must not be reported).

#![allow(clippy::needless_range_loop)]
use crate::Cover;
use gddr7::bench::*;
use gddr7::ca::*;
use gddr7::pam3::*;
use gddr7::*;

fn cfg(twck: u32) -> Config {
    Config::new(twck, Density::Gb16).unwrap()
}

pub fn fresh(twck: u32, extra: &[(u8, u16)]) -> (Bench, Lats) {
    let mut b = Bench::new(cfg(twck));
    let lats = Bench::default_lats(b.dev.timings());
    b.bring_up(&lats, extra);
    b.take_violations();
    (b, lats)
}

pub fn rules(b: &mut Bench) -> Vec<Rule> {
    b.take_violations().iter().map(|v| v.rule).collect()
}

/// Run `f(delta)` for the violating side (`neg_delta`) and the limit (0); `f` returns the rules reported.
fn pair(cov: &mut Cover, rule: Rule, neg_delta: i64, f: &dyn Fn(i64) -> Vec<Rule>) {
    let n = f(neg_delta);
    assert!(n.contains(&rule), "{}: NOT reported at delta {neg_delta}: {:?}", rule.name(), n.iter().map(|r| r.name()).collect::<Vec<_>>());
    cov.neg(rule);
    let p = f(0);
    assert!(!p.contains(&rule), "{}: reported AT the limit: {:?}", rule.name(), p.iter().map(|r| r.name()).collect::<Vec<_>>());
    cov.pos(rule);
}

// ---------------------------------------------------------------------------------------------------------------------- initialisation

fn init_reset_low(delta: i64) -> Vec<Rule> {
    let mut b = Bench::new(cfg(143));
    b.pins.reset_n = Some(false);
    b.pins.wck_t = Some(false);
    b.pins.wck_c = Some(true);
    b.pins.ca = [Level::P1; 5];
    b.eval();
    b.advance((50_000 + delta) as u64);
    b.pins.reset_n = Some(true);
    b.eval();
    rules(&mut b)
}

fn tres(delta: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(143, &[]);
    b.pins.reset_n = Some(false);
    b.eval();
    b.advance((100_000 + delta) as u64);
    b.pins.reset_n = Some(true);
    b.eval();
    rules(&mut b)
}

fn tats(delta: i64) -> Vec<Rule> {
    let mut b = Bench::new(cfg(143));
    b.pins.reset_n = Some(false);
    b.pins.wck_t = Some(false);
    b.pins.wck_c = Some(true);
    b.pins.ca = [Level::P1; 5];
    b.eval();
    b.advance(60_000);
    b.pins.ca[1] = Level::M1;
    b.eval();
    b.advance((10_000 + delta) as u64);
    b.pins.reset_n = Some(true);
    b.eval();
    rules(&mut b)
}

fn tath(delta: i64) -> Vec<Rule> {
    let mut b = Bench::new(cfg(143));
    b.power_to_rise();
    b.advance((10_000 + delta) as u64);
    b.pins.ca[2] = Level::M1;
    b.eval();
    rules(&mut b)
}

fn tinit2(delta: i64) -> Vec<Rule> {
    let mut b = Bench::new(cfg(143));
    b.power_to_rise();
    b.twck = 1000;
    b.advance((50_000 + delta - 250) as u64);
    b.cycle([Level::P1; 5]);
    rules(&mut b)
}

fn tinit3(delta: i64) -> Vec<Rule> {
    let mut b = Bench::new(cfg(143));
    b.power_to_rise();
    b.twck = 1000;
    b.advance(50_000);
    let n = 384 + delta;
    for i in 0..n {
        let mut ca = [Level::M1; 5];
        ca[(i % 5) as usize] = Level::P1;
        ca[((i + 2) % 5) as usize] = Level::P1;
        b.cycle(ca);
    }
    for _ in 0..16 {
        b.cycle([Level::M1; 5]);
    }
    b.cycle([Level::P1; 5]);
    rules(&mut b)
}

fn init_wck(delta: i64) -> Vec<Rule> {
    let mut b = Bench::new(cfg(143));
    b.power_to_rise();
    b.advance(50_000);
    b.twck = (500 + delta) as u64;
    for _ in 0..6 {
        b.cycle([Level::P1; 5]);
    }
    rules(&mut b)
}

fn tcatx(delta: i64) -> Vec<Rule> {
    let mut b = Bench::new(cfg(143));
    b.power_to_catx();
    let tc = b.dev.timings().tcatx;
    let since = 4 * tc + delta;
    for _ in 0..(since - 1) {
        b.cycle([Level::P1; 5]);
    }
    csp_frame(&mut b);
    rules(&mut b)
}

pub fn csp_frame(b: &mut Bench) {
    let csp = [[true, false, true, false, true], [true; 5], [true; 5], [true; 5]];
    for c in 0..4 {
        b.cycle(csp[c].map(Level::from_bit));
    }
}

fn csp_phase(delta: i64) -> Vec<Rule> {
    let mut b = Bench::new(cfg(143));
    b.power_to_catx();
    let tc = b.dev.timings().tcatx;
    for _ in 0..(4 * tc + 4) {
        b.cycle([Level::P1; 5]);
    }
    if delta != 0 {
        b.cycle([Level::M1, Level::P1, Level::P1, Level::P1, Level::P1]);
    }
    csp_frame(&mut b);
    rules(&mut b)
}

fn csp_tail(delta: i64) -> Vec<Rule> {
    let mut b = Bench::new(cfg(143));
    b.power_to_catx();
    let tc = b.dev.timings().tcatx;
    for _ in 0..(4 * tc + 4) {
        b.cycle([Level::P1; 5]);
    }
    b.cycle([Level::P1, Level::M1, Level::P1, Level::M1, Level::P1]);
    if delta != 0 {
        b.cycle([Level::M1, Level::P1, Level::P1, Level::P1, Level::P1]);
    } else {
        b.cycle([Level::P1; 5]);
    }
    b.cycle([Level::P1; 5]);
    b.cycle([Level::P1; 5]);
    rules(&mut b)
}

fn tcsp_post(delta: i64) -> Vec<Rule> {
    let mut b = Bench::new(cfg(143));
    let csp = b.to_csp();
    let tp = b.dev.timings().tcsp_post;
    b.row(csp + tp + delta, RowCmd::Act { bank: 0, row: 1 });
    b.nop_frames(2);
    rules(&mut b)
}

pub fn init(cov: &mut Cover) {
    pair(cov, Rule::tINIT1, -1, &init_reset_low);
    pair(cov, Rule::tRES, -1, &tres);
    pair(cov, Rule::tATS, -1, &tats);
    pair(cov, Rule::tATH, -1, &tath);
    pair(cov, Rule::tINIT2, -1, &tinit2);
    pair(cov, Rule::tINIT3, -1, &tinit3);
    pair(cov, Rule::init_wck, -1, &init_wck);
    pair(cov, Rule::tCATX, -1, &tcatx);
    pair(cov, Rule::csp_phase, 1, &csp_phase);
    let n = csp_tail(1);
    assert!(n.contains(&Rule::csp_phase));
    assert!(!csp_tail(0).contains(&Rule::csp_phase));
    pair(cov, Rule::tCSP_POST, -1, &tcsp_post);
}

// ---------------------------------------------------------------------------------------------------------------------- power states

fn txp(delta: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(250, &[]);
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Pde);
    b.row(t0 + 4, RowCmd::PdxSrx);
    let tx = b.dev.timings().txp;
    b.row(t0 + 4 + tx + delta, RowCmd::Preab);
    b.nop_frames(2);
    rules(&mut b)
}

fn tpd_max(delta: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(500, &[]);
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Pde);
    let m = b.dev.timings().tpd_max;
    b.row(t0 + m + delta, RowCmd::PdxSrx);
    b.nop_frames(2);
    rules(&mut b)
}

fn tsr(delta: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(250, &[]);
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sre { tr: false });
    let tsr = b.dev.timings().tsr;
    b.row(t0 + tsr + delta, RowCmd::PdxSrx);
    b.nop_frames(2);
    rules(&mut b)
}

fn txs(delta: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(250, &[]);
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sre { tr: false });
    let tm = b.dev.timings().clone();
    let p = t0 + tm.tsr + 2;
    b.row(p, RowCmd::PdxSrx);
    b.row(p + tm.trfcab + delta, RowCmd::Preab);
    b.nop_frames(2);
    rules(&mut b)
}

fn tcpded(delta: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(250, &[]);
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sre { tr: false });
    b.row(t0 + 1 + 10 + delta, RowCmd::PdxSrx);
    b.nop_frames(2);
    rules(&mut b)
}

/// Sleep entry, WCK stopped, CA0 pulse; `ds` offsets the pulse width, `dsl` the sleep time, `dp` the CSP position.
fn sleep(ds: i64, dsl: i64, dp: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(250, &[(0, 1 << 5)]);
    let tm = b.dev.timings().clone();
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sle);
    b.nop_frames(12);
    let enter = b.dev.sleep_entered_at();
    let tck4 = tm.tck4_ps;
    let at = enter + tm.tsleep as u64 * tck4;
    let start = (at as i64 + dsl) as u64;
    assert!(start > b.t);
    b.advance(start - b.t);
    b.pins.ca[0] = Level::M1;
    b.eval();
    b.advance((tm.tslx * tck4 as i64 + ds) as u64);
    b.pins.ca[0] = Level::P1;
    b.eval();
    let lim = tm.tcsp_pre as u64 * tck4;
    b.advance((lim as i64 + dp - (b.twck / 4) as i64) as u64);
    csp_frame(&mut b);
    rules(&mut b)
}

/// tCPDED with a large CAPAR2ERR: MAX(10, CAPAR2ERR + 2) (Table 150 note 68).
fn tcpded_capar(delta: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(250, &[(15, 1 | 15 << 8)]);
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sre { tr: false });
    b.row(t0 + 1 + 17 + delta, RowCmd::PdxSrx);
    b.nop_frames(2);
    rules(&mut b)
}

pub fn power(cov: &mut Cover) {
    pair(cov, Rule::tCPDED, -1, &tcpded_capar);
    pair(cov, Rule::tXP, -1, &txp);
    pair(cov, Rule::tPD_max, 1, &tpd_max);
    pair(cov, Rule::tSR, -1, &tsr);
    pair(cov, Rule::tXS, -1, &txs);
    pair(cov, Rule::tCPDED, -1, &tcpded);
    pair(cov, Rule::tSLX, -1, &|d| sleep(d, 0, 0));
    pair(cov, Rule::tSLEEP, -1, &|d| sleep(0, d, 0));
    pair(cov, Rule::tCSP_PRE, -1, &|d| sleep(0, 0, d));
}

// ---------------------------------------------------------------------------------------------------------------------- refresh / bank budgets

fn tras_max(delta: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(500, &[]);
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Act { bank: 4, row: 3 });
    let m = b.dev.timings().tras_max;
    b.idle_to(t0 + m + delta + 1);
    rules(&mut b)
}

fn trefi(delta: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(500, &[]);
    let m = 9 * b.dev.timings().tref_i;
    let base = refresh_base(&mut b);
    b.idle_to(base + m + delta + 1);
    rules(&mut b)
}

/// The cycle the refresh interval counts from: issue a REFab now.
fn refresh_base(b: &mut Bench) -> i64 {
    let c = b.cyc + 3;
    b.row(c, RowCmd::Refab { tr: false });
    b.take_violations();
    c
}

fn refpb_order(delta: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(250, &[]);
    let tm = b.dev.timings().clone();
    let mut c = b.cyc + 4;
    let step = tm.trfcpb.max(tm.trrefd) + 2;
    for bank in 0..16u8 {
        b.row(c, RowCmd::Refpb { bank });
        c += step;
    }
    // a complete set was issued: bank 0 again is legal; in a partial set it is not
    if delta != 0 {
        b.row(c, RowCmd::Refpb { bank: 5 });
        c += step;
        b.row(c, RowCmd::Refpb { bank: 5 });
    } else {
        b.row(c, RowCmd::Refpb { bank: 0 });
    }
    b.nop_frames(2);
    rules(&mut b)
}

pub fn refresh(cov: &mut Cover) {
    pair(cov, Rule::tRAS_max, 1, &tras_max);
    pair(cov, Rule::tREFI_postpone, 1, &trefi);
    pair(cov, Rule::refpb_order, 1, &refpb_order);
}

// ---------------------------------------------------------------------------------------------------------------------- CA parity, CRC, ERR

pub fn bad_parity(b: &mut Bench, row: &RowCmd, col: &ColCmd) -> i64 {
    let mut fr = compose_pair(row, col, b.cabi_en, b.par_en);
    let last = fr.len() - 1;
    fr[last][3][4] = if fr[last][3][4] == Level::P1 { Level::M1 } else { Level::P1 };
    for f in &fr {
        b.frame(f);
    }
    b.cyc - 1
}

fn capar(blocking: bool) -> (Bench, Lats) {
    let op = 1 | (blocking as u16) << 1 | 3 << 8;
    fresh(250, &[(15, op)])
}

fn capar_error(delta: i64) -> Vec<Rule> {
    let (mut b, _) = capar(false);
    let t0 = b.cyc + 4;
    b.idle_to(t0);
    if delta != 0 {
        let c = bad_parity(&mut b, &RowCmd::Preab, &ColCmd::Cnop { two: true });
        b.nop_frames(8);
        // ERR pulse: -1 at CAPAR2ERR nCK4 after the frame
        let hh = 8 * (c + 3);
        assert_eq!(b.err_at(hh + 2), Some(Level::M1), "ERR must pulse -1");
        assert_eq!(b.err_at(hh - 2), Some(Level::P1));
        assert_eq!(b.err_at(hh + 10), Some(Level::P1));
    } else {
        b.row(t0, RowCmd::Preab);
        b.nop_frames(8);
    }
    rules(&mut b)
}

fn capar_blocked(delta: i64) -> Vec<Rule> {
    let (mut b, _) = capar(true);
    let t0 = b.cyc + 4;
    b.idle_to(t0 - 2);
    if delta != 0 {
        bad_parity(&mut b, &RowCmd::Preab, &ColCmd::Cnop { two: true });
        let c = b.cyc + 3;
        b.row(c, RowCmd::Act { bank: 0, row: 3 });
    } else {
        b.row(t0, RowCmd::Act { bank: 0, row: 3 });
    }
    b.nop_frames(2);
    rules(&mut b)
}

fn capar_unlock(delta: i64) -> Vec<Rule> {
    let (mut b, _) = capar(true);
    let t0 = b.cyc + 4;
    b.idle_to(t0);
    let c = bad_parity(&mut b, &RowCmd::Preab, &ColCmd::Cnop { two: true });
    let tm = b.dev.timings().clone();
    b.row(c + tm.trfcab + tm.trp + delta, RowCmd::Cate);
    b.nop_frames(2);
    rules(&mut b)
}

fn crc_case(corrupt: bool) -> (Vec<Rule>, bool) {
    let (mut b, lats) = fresh(250, &[(0, 1 << 4)]);
    let tm = b.dev.timings().clone();
    let c0 = b.cyc + 2;
    b.row(c0 + 1, RowCmd::Act { bank: 1, row: 7 });
    let cw = c0 + 1 + tm.trcdwr + 2;
    b.col(cw, ColCmd::Wr { bank: 1, col: 2, ap: false });
    let data: [u32; 8] = std::array::from_fn(|i| 0x0f0f_1234u32.rotate_left(i as u32 * 3));
    let mut w = encode_pam3(&data, Md::default(), true);
    if corrupt {
        let l = w[PIN_DQE][5];
        w[PIN_DQE][5] = if l == Level::P1 { Level::M1 } else { Level::P1 };
    }
    b.plan_pam3(cw + lats.wl as i64, &w);
    b.idle_to(cw + lats.wrcrc2err as i64 + 6);
    let hh = 8 * (cw + lats.wrcrc2err as i64);
    let err = b.err_at(hh + 2) == Some(Level::Z0);
    (rules(&mut b), err)
}

/// tCAPAR_UNLOCK with DRFM on: RU(tDRFM / tCK4) + RU(tRP / tCK4), tDRFM = 2 x BRC x tRRF (Table 150 / MR8).
fn capar_unlock_drfm(delta: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(250, &[(15, 1 | 1 << 1 | 3 << 8), (8, 1 << 2)]);
    let t0 = b.cyc + 4;
    b.idle_to(t0);
    let c = bad_parity(&mut b, &RowCmd::Preab, &ColCmd::Cnop { two: true });
    let tm = b.dev.timings().clone();
    b.row(c + tm.tdrfm_per_brc + tm.trp + delta, RowCmd::Cate);
    b.nop_frames(2);
    rules(&mut b)
}

pub fn parity_crc(cov: &mut Cover) {
    pair(cov, Rule::tCAPAR_UNLOCK, -1, &capar_unlock_drfm);
    pair(cov, Rule::capar_error, 1, &capar_error);
    pair(cov, Rule::capar_blocked, 1, &capar_blocked);
    pair(cov, Rule::tCAPAR_UNLOCK, -1, &capar_unlock);
    let (n, err) = crc_case(true);
    assert!(n.contains(&Rule::crc_error) && err, "{n:?} err pulse {err}");
    cov.neg(Rule::crc_error);
    let (p, err) = crc_case(false);
    assert!(!p.contains(&Rule::crc_error) && !err && p.is_empty(), "{p:?}");
    cov.pos(Rule::crc_error);
}

// ---------------------------------------------------------------------------------------------------------------------- encodings, MRs, sequences

fn illegal_frame() -> [[bool; 5]; 4] {
    for v in 0..32u32 {
        let mut l = [[true; 5]; 4];
        for p in 0..5 {
            l[0][p] = v >> p & 1 != 0;
        }
        let (r, c) = CaDecoder::new().frame(&l);
        if matches!(r, Slot::Illegal) || matches!(c, Slot::Illegal) {
            return l;
        }
    }
    panic!("no illegal single-frame encoding found");
}

pub fn encodings(cov: &mut Cover) {
    // cmd_illegal
    {
        let (mut b, _) = fresh(250, &[]);
        let f = compose(&illegal_frame(), b.cabi_en, b.par_en);
        b.frame(&f);
        b.nop_frames(2);
        assert!(rules(&mut b).contains(&Rule::cmd_illegal));
        cov.neg(Rule::cmd_illegal);
        let f = compose(&[[true; 5]; 4], b.cabi_en, b.par_en);
        b.frame(&f);
        assert!(!rules(&mut b).contains(&Rule::cmd_illegal));
        cov.pos(Rule::cmd_illegal);
    }
    // cmd_pair: PDE needs CNOP on the column bus
    {
        let (mut b, _) = fresh(250, &[]);
        for f in compose_pair(&RowCmd::Pde, &ColCmd::Rd { bank: 0, col: 0, ap: false }, b.cabi_en, b.par_en) {
            b.frame(&f);
        }
        b.nop_frames(2);
        assert!(rules(&mut b).contains(&Rule::cmd_pair));
        cov.neg(Rule::cmd_pair);
        let (mut b, _) = fresh(250, &[]);
        let c = b.cyc + 3;
        b.row(c, RowCmd::Mrs { mr: 5, op: 0 });
        b.nop_frames(2);
        assert!(!rules(&mut b).contains(&Rule::cmd_pair));
        cov.pos(Rule::cmd_pair);
    }
    // x_ca
    {
        let (mut b, _) = fresh(250, &[]);
        let mut f = compose(&[[true; 5]; 4], b.cabi_en, b.par_en);
        f[1][2] = Level::X;
        b.frame(&f);
        assert!(rules(&mut b).contains(&Rule::x_ca));
        cov.neg(Rule::x_ca);
        b.nop_frames(2);
        assert!(!rules(&mut b).contains(&Rule::x_ca));
        cov.pos(Rule::x_ca);
    }
    // x_data / wr_data_enc / severity on a write
    {
        let wr = |plan: Option<Pam3Wire>| -> Vec<Rule> {
            let (mut b, lats) = fresh(250, &[]);
            let tm = b.dev.timings().clone();
            let c0 = b.cyc + 2;
            b.row(c0 + 1, RowCmd::Act { bank: 1, row: 7 });
            let cw = c0 + 1 + tm.trcdwr + 2;
            b.col(cw, ColCmd::Wr { bank: 1, col: 2, ap: false });
            if let Some(w) = plan {
                b.plan_pam3(cw + lats.wl as i64, &w);
            }
            b.idle_to(cw + lats.wl as i64 + 6);
            rules(&mut b)
        };
        let good = encode_pam3(&[0x55aa_55aa; 8], Md::default(), false);
        assert!(wr(None).contains(&Rule::x_data));
        cov.neg(Rule::x_data);
        assert!(wr(Some(good)).is_empty());
        cov.pos(Rule::x_data);
        let mut bad = good;
        let mut found = false;
        'f: for p in 0..10 {
            for l in [Level::Z0, Level::M1, Level::P1] {
                let mut w = good;
                w[p] = [l; PAM3_UI];
                if !decode_pam3(&w).data_ok {
                    bad = w;
                    found = true;
                    break 'f;
                }
            }
        }
        assert!(found);
        assert!(wr(Some(bad)).contains(&Rule::wr_data_enc));
        let sev = encode_pam3(&[0x55aa_55aa; 8], Md { sev: true, psn: false }, false);
        assert!(wr(Some(sev)).contains(&Rule::wr_data_enc));
        cov.neg(Rule::wr_data_enc);
        assert!(!wr(Some(good)).contains(&Rule::wr_data_enc));
        cov.pos(Rule::wr_data_enc);
    }
}

fn mrs_rules(extra: &[(u8, u16)], mr: u8, op: u16, open: bool) -> Vec<Rule> {
    let (mut b, _) = fresh(143, extra);
    let mut c = b.cyc + 3;
    if open {
        b.row(c, RowCmd::Act { bank: 2, row: 5 });
        c += 40;
    }
    b.row(c, RowCmd::Mrs { mr, op });
    b.nop_frames(2);
    rules(&mut b)
}

pub fn mode_registers(cov: &mut Cover) {
    let lats = {
        let b = Bench::new(cfg(143));
        Bench::default_lats(b.dev.timings())
    };
    // mr_reserved
    assert!(mrs_rules(&[], 33, 0, false).contains(&Rule::mr_reserved));
    assert!(mrs_rules(&[], 1, ((lats.rl) | lats.dqerl << 8 | 3 << 6) as u16, false).contains(&Rule::mr_reserved));
    cov.neg(Rule::mr_reserved);
    assert!(!mrs_rules(&[], 5, 0, false).contains(&Rule::mr_reserved));
    cov.pos(Rule::mr_reserved);
    // mr_latency: RL one below the minimum of this rate
    let rl_op = |rl: u32| (rl | lats.dqerl << 8) as u16;
    assert!(mrs_rules(&[], 1, rl_op(lats.rl - 1), false).contains(&Rule::mr_latency));
    assert!(mrs_rules(&[], 2, ((lats.wl - 1) | (lats.wrcrc2err << 7)) as u16, false).contains(&Rule::mr_latency));
    assert!(mrs_rules(&[], 3, (lats.ras - 1) as u16, false).contains(&Rule::mr_latency));
    cov.neg(Rule::mr_latency);
    assert!(!mrs_rules(&[], 1, rl_op(lats.rl), false).contains(&Rule::mr_latency));
    assert!(!mrs_rules(&[], 1, rl_op(lats.rl + 1), false).contains(&Rule::mr_latency));
    cov.pos(Rule::mr_latency);
    // mr_state: MR1 while a bank is active
    assert!(mrs_rules(&[], 1, rl_op(lats.rl), true).contains(&Rule::mr_state));
    cov.neg(Rule::mr_state);
    assert!(!mrs_rules(&[], 5, 0, true).contains(&Rule::mr_state));
    cov.pos(Rule::mr_state);
    // mr_wck: MR12 code of another rate, seen at the first ACT
    {
        let wrong = (cfg(143).mr12_code() as u16 - 1) << 4;
        let run = |extra: &[(u8, u16)]| {
            let (mut b, _) = fresh(143, extra);
            let c = b.cyc + 3;
            b.row(c, RowCmd::Act { bank: 2, row: 5 });
            b.nop_frames(2);
            rules(&mut b)
        };
        assert!(run(&[(12, wrong)]).contains(&Rule::mr_wck));
        cov.neg(Rule::mr_wck);
        assert!(!run(&[]).contains(&Rule::mr_wck));
        cov.pos(Rule::mr_wck);
    }
    // poison_mode: POISON (OP10) needs SEVERITY (OP9)
    assert!(mrs_rules(&[], 0, 1 << 8 | 1 << 10, false).contains(&Rule::poison_mode));
    cov.neg(Rule::poison_mode);
    assert!(!mrs_rules(&[], 0, 1 << 8 | 1 << 10 | 1 << 9, false).contains(&Rule::poison_mode));
    cov.pos(Rule::poison_mode);
    // mr_combination: SEV2ERR (MR5 OP9) on a device without the option
    {
        let mut c = cfg(143);
        c.options.opt_sev2err = false;
        let run = |c: Config, op: u16| {
            let mut b = Bench::new(c);
            let l = Bench::default_lats(b.dev.timings());
            b.bring_up(&l, &[]);
            b.take_violations();
            let cy = b.cyc + 3;
            b.row(cy, RowCmd::Mrs { mr: 5, op });
            b.nop_frames(2);
            rules(&mut b)
        };
        assert!(run(c.clone(), 1 << 9).contains(&Rule::mr_combination));
        cov.neg(Rule::mr_combination);
        // the control: a supporting device in NRZ mode with Severity on, no CRC / poison (MR5 note 5)
        let ok = {
            let mut b = Bench::new(cfg(143));
            let l = Bench::default_lats(b.dev.timings());
            b.bring_up(&l, &[]);
            b.take_violations();
            let cy = b.cyc + 3;
            b.row(cy, RowCmd::Mrs { mr: 0, op: 1 << 9 });
            b.row(cy + 40, RowCmd::Mrs { mr: 5, op: 1 << 9 });
            b.nop_frames(2);
            rules(&mut b)
        };
        assert!(!ok.contains(&Rule::mr_combination), "SEV2ERR with its prerequisites: {:?}", ok.iter().map(|r| r.name()).collect::<Vec<_>>());
        // and the prerequisites are checked: SEV2ERR in PAM3 mode with CRC on
        assert!(run(cfg(143), 1 << 9).contains(&Rule::mr_combination));
        cov.pos(Rule::mr_combination);
    }
}

pub fn sequences(cov: &mut Cover) {
    // rck_mode: RCKSTRT needs MR9 mode 2
    {
        let run = |extra: &[(u8, u16)]| {
            let (mut b, _) = fresh(143, extra);
            let c = b.cyc + 3;
            b.col(c, ColCmd::Rckstrt);
            b.nop_frames(2);
            rules(&mut b)
        };
        assert!(run(&[]).contains(&Rule::rck_mode));
        cov.neg(Rule::rck_mode);
        assert!(!run(&[(9, 2)]).contains(&Rule::rck_mode));
        cov.pos(Rule::rck_mode);
    }
    // train_seq: LDFF needs an open bank (FIFO mode); lfsr_mode: LDFF is not allowed with DT_LFSR = 1, RDWTEC not with DT_LFSR = 0
    {
        let run = |open: bool, lfsr: bool| {
            let (mut b, _) = fresh(143, &[(23, lfsr as u16)]);
            let mut c = b.cyc + 3;
            if open {
                b.row(c, RowCmd::Act { bank: 0, row: 1 });
                c += 60;
            }
            b.row(c, RowCmd::Ldff { b: 0, d: 5 });
            b.nop_frames(2);
            rules(&mut b)
        };
        assert!(run(false, false).contains(&Rule::train_seq));
        cov.neg(Rule::train_seq);
        assert!(!run(true, false).contains(&Rule::train_seq));
        cov.pos(Rule::train_seq);
        assert!(run(true, true).contains(&Rule::lfsr_mode));
        assert!(!run(true, false).contains(&Rule::lfsr_mode));
        cov.neg(Rule::lfsr_mode);
        cov.pos(Rule::lfsr_mode);
        // RDWTEC: legal with DT_LFSR = 1 (all seeds programmed), not with DT_LFSR = 0
        let rd = |lfsr: bool| {
            let (mut b, _) = fresh(143, &[]);
            let mut c = b.cyc + 3;
            b.row(c, RowCmd::Act { bank: 0, row: 1 });
            c += 60;
            if lfsr {
                b.row(c, RowCmd::Mrs { mr: 23, op: 1 });
                c += 60;
            }
            b.col(c, ColCmd::Rdwtec);
            b.nop_frames(2);
            rules(&mut b)
        };
        assert!(rd(false).contains(&Rule::lfsr_mode));
        assert!(!rd(true).contains(&Rule::lfsr_mode));
    }
    // lfsr_seed: RDTR before the seeds of all three LFSRs (MR24 low and MR25 high half each) were programmed; PRBS11 seed bits [14:11] are 0
    {
        let run = |halves: u16, prbs11: bool, hi: u16| {
            let (mut b, _) = fresh(143, &[]);
            let mut c = b.cyc + 3;
            b.row(c, RowCmd::Act { bank: 0, row: 1 });
            c += 60;
            b.row(c, RowCmd::Mrs { mr: 23, op: 1 | (prbs11 as u16) << 1 });
            c += 60;
            for g in 0..3u16 {
                if halves & 1 != 0 || g < 2 {
                    b.row(c, RowCmd::Mrs { mr: 24, op: g << 10 | 0x11 });
                    c += 60;
                }
                if halves & 2 != 0 || g < 2 {
                    b.row(c, RowCmd::Mrs { mr: 25, op: g << 10 | hi });
                    c += 60;
                }
            }
            b.col(c, ColCmd::Rdtr);
            b.nop_frames(2);
            rules(&mut b)
        };
        assert!(run(0, false, 0).contains(&Rule::lfsr_seed), "group 2 not programmed");
        assert!(run(1, false, 0).contains(&Rule::lfsr_seed), "group 2 high half missing");
        assert!(run(2, false, 0).contains(&Rule::lfsr_seed), "group 2 low half missing");
        cov.neg(Rule::lfsr_seed);
        assert!(!run(3, false, 0).contains(&Rule::lfsr_seed));
        assert!(!run(3, true, 0).contains(&Rule::lfsr_seed));
        assert!(!run(3, false, 0xf).contains(&Rule::lfsr_seed), "PRBS15 uses all 15 seed bits");
        assert!(!run(3, true, 0x1).contains(&Rule::lfsr_seed), "PRBS11 uses seed bit 10 (MR25 OP0)");
        assert!(run(3, true, 0x2).contains(&Rule::lfsr_seed), "PRBS11 seed bit 11 set");
        assert!(run(3, true, 0x10).contains(&Rule::lfsr_seed), "PRBS11 seed bit 14 set");
        cov.pos(Rule::lfsr_seed);
    }
    // lfsr_eye: dual 6-bit counters need DT_EYE_MASK = 00B
    {
        let run = |op: u16| {
            let (mut b, _) = fresh(143, &[]);
            let c = b.cyc + 3;
            b.row(c, RowCmd::Mrs { mr: 23, op });
            b.nop_frames(2);
            rules(&mut b)
        };
        assert!(run(1 << 7 | 1 << 4).contains(&Rule::lfsr_eye));
        assert!(run(1 << 7 | 2 << 4).contains(&Rule::lfsr_eye));
        cov.neg(Rule::lfsr_eye);
        assert!(!run(1 << 7).contains(&Rule::lfsr_eye));
        assert!(!run(1 << 4).contains(&Rule::lfsr_eye), "single 12-bit counters accept eye masks");
        cov.pos(Rule::lfsr_eye);
    }
    // state: ACT to an open bank, RD to a closed bank
    {
        let run = |second_act: bool| {
            let (mut b, _) = fresh(143, &[]);
            let c = b.cyc + 3;
            b.row(c, RowCmd::Act { bank: 6, row: 1 });
            if second_act {
                b.row(c + 200, RowCmd::Act { bank: 6, row: 2 });
            } else {
                b.row(c + 200, RowCmd::Prepb { bank: 6, drfm: false });
                b.row(c + 300, RowCmd::Act { bank: 6, row: 2 });
            }
            b.nop_frames(2);
            rules(&mut b)
        };
        assert!(run(true).contains(&Rule::state));
        {
            let (mut b, _) = fresh(143, &[]);
            let c = b.cyc + 3;
            b.col(c, ColCmd::Rd { bank: 1, col: 0, ap: false });
            b.nop_frames(2);
            assert!(rules(&mut b).contains(&Rule::state));
        }
        cov.neg(Rule::state);
        assert!(!run(false).contains(&Rule::state));
        cov.pos(Rule::state);
    }
}

// ---------------------------------------------------------------------------------------------------------------------- RCK and MR settle times

/// MR9 RCK fields: RCK_LS = 2 (OP2), RCKEN code `en` (RCKEN = 6 + en), RCKSTOP_LAT = 12 (OP[11:9] = 1), plus the RCK mode.
pub fn mr9(mode: u16, en: u16) -> u16 {
    mode | 1 << 2 | en << 3 | 1 << 9
}

pub fn rck(cov: &mut Cover) {
    // tRCK_ST: the static preamble RCKEN - tRCK2LZ is at least 4 nCK4 (checked at RCKSTRT in mode 10B); one nCK4 short / at the limit
    {
        let run = |delta: i64| {
            let tm = Bench::new(cfg(143)).dev.timings().clone();
            let rcken = 4 + tm.rck2lz + delta;
            let (mut b, _) = fresh(143, &[(9, mr9(2, (rcken - 6) as u16))]);
            let c = b.cyc + 3;
            b.col(c, ColCmd::Rckstrt);
            b.nop_frames(3);
            rules(&mut b)
        };
        pair(cov, Rule::tRCK_ST, -1, &run);
    }
    // tRCK_HS: RL - RCKEN - RCK_LS >= tRCK_HS(min) at the first Read of mode 01B
    {
        let run = |delta: i64| {
            let tm = Bench::new(cfg(143)).dev.timings().clone();
            let lats = Bench::default_lats(&tm);
            let rcken = lats.rl as i64 - 2 - tm.rck_hs_min + delta;
            let (mut b, _) = fresh(143, &[(9, mr9(1, (rcken - 6) as u16))]);
            let c = b.cyc + 3;
            b.col(c, ColCmd::Ird { ira: 1 });
            b.nop_frames(3);
            rules(&mut b)
        };
        pair(cov, Rule::tRCK_HS, 1, &run);
        // mode 10B: the RCKSTRT to Read delay counts: tRCK_HS = RL + gap - RCKEN - RCK_LS
        let run2 = |delta: i64| {
            let tm = Bench::new(cfg(143)).dev.timings().clone();
            let lats = Bench::default_lats(&tm);
            let gap = 6;
            let rcken = lats.rl as i64 + gap - 2 - tm.rck_hs_min + delta;
            let (mut b, _) = fresh(143, &[(9, mr9(2, (rcken - 6) as u16))]);
            let c = b.cyc + 3;
            b.col(c, ColCmd::Rckstrt);
            b.col(c + gap, ColCmd::Ird { ira: 1 });
            b.nop_frames(3);
            rules(&mut b)
        };
        let n = run2(1);
        assert!(n.contains(&Rule::tRCK_HS), "{n:?}");
        assert!(!run2(0).contains(&Rule::tRCK_HS));
    }
    // tRCKSTOP2MR9_12: MR9 / MR12 write after RCKSTOP_LAT + 4 + tRCK2HZ(max)
    {
        let run = |delta: i64| {
            let tm = Bench::new(cfg(143)).dev.timings().clone();
            let (mut b, _) = fresh(143, &[(9, mr9(2, 2))]);
            let c = b.cyc + 3;
            b.col(c, ColCmd::Rckstrt);
            let cs = c + 100;
            b.col(cs, ColCmd::Rckstop);
            let lim = 12 + 4 + tm.rck2hz;
            b.row(cs + lim + delta, RowCmd::Mrs { mr: 9, op: 0 });
            b.nop_frames(3);
            rules(&mut b)
        };
        pair(cov, Rule::tRCKSTOP2MR9_12, -1, &run);
    }
    // tMODRCK: RCKMODE 00B -> 11B takes tMODRCK (a longer wait than tMOD); a change between two other modes does not
    {
        let run = |delta: i64| {
            let tm = Bench::new(cfg(143)).dev.timings().clone();
            let (mut b, _) = fresh(143, &[]);
            let c = b.cyc + 3;
            b.row(c, RowCmd::Mrs { mr: 9, op: mr9(3, 2) });
            b.row(c + tm.tmodrck + delta, RowCmd::Act { bank: 0, row: 1 });
            b.nop_frames(3);
            rules(&mut b)
        };
        pair(cov, Rule::tMODRCK, -1, &run);
        let (mut b, _) = fresh(143, &[]);
        let tm = b.dev.timings().clone();
        let c = b.cyc + 3;
        b.row(c, RowCmd::Mrs { mr: 9, op: mr9(2, 2) });
        b.row(c + tm.tmod, RowCmd::Act { bank: 0, row: 1 });
        b.nop_frames(3);
        assert!(!rules(&mut b).contains(&Rule::tMODRCK), "00B -> 10B needs only tMOD");
    }
    // tMOD15: a CAPAR / CAPARBLK / CAPAR2ERR update takes 2 x tMOD, any command before it is reported
    {
        let run = |delta: i64| {
            let (mut b, _) = fresh(143, &[(0, 1 << 11)]);
            let tm = b.dev.timings().clone();
            let c = b.cyc + 3;
            b.row(c, RowCmd::Mrs { mr: 15, op: 3 << 8 });
            b.row(c + 2 * tm.tmod + delta, RowCmd::Act { bank: 0, row: 1 });
            b.nop_frames(3);
            rules(&mut b)
        };
        pair(cov, Rule::tMOD15, -1, &run);
        // CSP_FB (OP2) is not one of the fields: only tMOD
        let (mut b, _) = fresh(143, &[(0, 1 << 11)]);
        let tm = b.dev.timings().clone();
        let c = b.cyc + 3;
        b.row(c, RowCmd::Mrs { mr: 15, op: 1 << 2 });
        b.row(c + tm.tmod, RowCmd::Act { bank: 0, row: 1 });
        b.nop_frames(3);
        assert!(!rules(&mut b).contains(&Rule::tMOD15));
    }
    // rck_mode (§6.9): RCKSTRT only in 10B, RCKSTOP in 01B and 10B, MR9 / MR12 not while the RCK runs, no direct switch between active modes,
    // no change of the RCK fields while always on
    {
        let seq = |mode: u16, cmd: ColCmd| {
            let (mut b, _) = fresh(143, &[(9, mr9(mode, 2))]);
            let c = b.cyc + 3;
            b.col(c, cmd);
            b.nop_frames(3);
            rules(&mut b)
        };
        assert!(seq(1, ColCmd::Rckstrt).contains(&Rule::rck_mode));
        assert!(seq(3, ColCmd::Rckstop).contains(&Rule::rck_mode));
        assert!(seq(0, ColCmd::Rckstop).contains(&Rule::rck_mode));
        assert!(!seq(1, ColCmd::Rckstop).contains(&Rule::rck_mode));
        assert!(!seq(2, ColCmd::Rckstop).contains(&Rule::rck_mode));
        assert!(!seq(2, ColCmd::Rckstrt).contains(&Rule::rck_mode));
        let mrs = |first: u16, second: Option<(u8, u16)>, start: bool| {
            let (mut b, _) = fresh(143, &[(9, first)]);
            let c = b.cyc + 3;
            if start {
                b.col(c, ColCmd::Rckstrt);
            }
            if let Some((mr, op)) = second {
                b.row(c + 200, RowCmd::Mrs { mr, op });
            }
            b.nop_frames(3);
            rules(&mut b)
        };
        assert!(mrs(mr9(2, 2), Some((9, 0)), true).contains(&Rule::rck_mode), "MR9 while the RCK runs");
        assert!(!mrs(mr9(2, 2), Some((9, 0)), false).contains(&Rule::rck_mode), "RCK not started: disabling is legal");
        assert!(mrs(mr9(1, 2), Some((9, mr9(2, 2))), false).contains(&Rule::rck_mode), "01B -> 10B directly");
        assert!(!mrs(mr9(1, 2), Some((9, 0)), false).contains(&Rule::rck_mode), "01B -> 00B");
        assert!(mrs(mr9(3, 2), Some((9, mr9(3, 3))), false).contains(&Rule::rck_mode), "RCKEN while always on");
        assert!(mrs(mr9(3, 2), Some((12, 1 << 10)), false).contains(&Rule::rck_mode), "MR12 RCKTYPE while always on");
        cov.neg(Rule::rck_mode);
        cov.pos(Rule::rck_mode);
    }
}

// ---------------------------------------------------------------------------------------------------------------------- RCK waveform (JESD239F §6.9)

use gddr7::rck::{RckDefect, RckPhase, RckSeg};

fn fresh_d(twck: u32, extra: &[(u8, u16)], d: Option<(RckDefect, i64)>) -> Bench {
    let mut c = cfg(twck);
    c.options.rck_defect = d;
    let mut b = Bench::new(c);
    let lats = Bench::default_lats(b.dev.timings());
    b.bring_up(&lats, extra);
    b.take_violations();
    b
}

pub fn uniq(v: Vec<Rule>) -> Vec<&'static str> {
    let mut n: Vec<&'static str> = v.iter().map(|r| r.name()).collect();
    n.sort();
    n.dedup();
    n
}

type RckRun = (Vec<Rule>, Vec<RckSeg>);

/// A command run (mode 10B): RCKSTRT, one Info Read, RCKSTOP at its limit; WCK 250 ps so that tRCK2LZ = 2 ns is a whole number of nCK4 and
/// of WCK edges and the static preamble sits exactly at 4 nCK4.
fn rck_cmd_run(d: Option<(RckDefect, i64)>) -> RckRun {
    let mut b = rck_cmd_bench(d);
    (rules(&mut b), b.dev.rck_segments().to_vec())
}

fn rck_cmd_bench(d: Option<(RckDefect, i64)>) -> Bench {
    rck_cmd_bench_mr12(d, 1 << 10)
}

/// `mr12_bits`: the RCKTYPE (OP10, 1 = differential) and RCKLEVEL (OP11, 1 = half swing) bits.
fn rck_cmd_bench_mr12(d: Option<(RckDefect, i64)>, mr12_bits: u16) -> Bench {
    let tm = Bench::new(cfg(250)).dev.timings().clone();
    let lats = Bench::default_lats(&tm);
    let rcken = 4 + tm.rck2lz + 1;
    let diff = (cfg(250).mr12_code() as u16) << 4 | mr12_bits;
    let mut b = fresh_d(250, &[(9, mr9(2, (rcken - 6) as u16)), (12, diff)], d);
    let c0 = b.cyc + 3;
    b.col(c0, ColCmd::Rckstrt);
    let gap = (rcken + 2 + tm.rck_hs_min - lats.rl as i64).max(2);
    let c1 = c0 + gap;
    b.col(c1, ColCmd::Ird { ira: 1 });
    let stop_lat = 12;
    let c2 = c1 + (lats.rl + lats.dqerl) as i64 + 2 + 2 - stop_lat;
    b.col(c2, ColCmd::Rckstop);
    b.nop_frames(stop_lat + 20);
    b
}

/// The time of the drive (High-Z -> static) of the command run: the segment before the first half-rate phase.
fn drive_t(segs: &[RckSeg]) -> u64 {
    let i = segs.iter().position(|s| s.phase == RckPhase::Half).expect("half-rate phase");
    assert_eq!(segs[i - 1].phase, RckPhase::Static);
    segs[i - 1].t_ps
}

fn last_hiz(segs: &[RckSeg]) -> u64 {
    segs.iter().rev().find(|s| s.phase == RckPhase::HiZ).expect("High-Z").t_ps
}

/// `n` WCK cycles of CA activity in CA training (a CA pin high at least every 12 cycles).
pub fn idle_training(b: &mut Bench, n: usize) {
    for i in 0..n {
        let mut ca = [Level::M1; 5];
        ca[i % 5] = Level::P1;
        ca[(i + 2) % 5] = Level::P1;
        b.cycle(ca);
    }
}

/// A CA training round trip started by CATE with the RCK mode `mode`; the run ends in normal operation.
fn rck_cate_run(mode: u16, d: Option<(RckDefect, i64)>) -> RckRun {
    let mut b = fresh_d(250, &[(9, mr9(mode, 0))], d);
    b.nop_frames(40);
    let c = b.cyc + 3;
    b.row(c, RowCmd::Cate);
    idle_training(&mut b, 120);
    b.ca_train_and_catx();
    b.nop2_and_csp();
    b.nop_frames(60);
    (rules(&mut b), b.dev.rck_segments().to_vec())
}

/// Sleep entry and exit with the RCK always on (`slx2cat`: the exit goes into CA training).
fn rck_sleep_run(slx2cat: bool, d: Option<(RckDefect, i64)>) -> RckRun {
    let mut b = fresh_d(250, &[(9, mr9(3, 0)), (0, if slx2cat { 0 } else { 1 << 5 })], d);
    b.nop_frames(40);
    let tm = b.dev.timings().clone();
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sle);
    b.nop_frames(12);
    let enter = b.dev.sleep_entered_at();
    let tck4 = tm.tck4_ps;
    let start = enter + tm.tsleep as u64 * tck4;
    assert!(start > b.t);
    b.advance(start - b.t);
    b.pins.ca[0] = Level::M1;
    b.eval();
    b.advance((tm.tslx * tck4 as i64) as u64);
    b.pins.ca[0] = Level::P1;
    b.eval();
    if slx2cat {
        // the exit goes into CA training: CA activity, CATX, NOP2, CSP
        idle_training(&mut b, 120);
        b.ca_train_and_catx();
        b.nop2_and_csp();
    } else {
        b.advance((tm.tcsp_pre as u64) * tck4 - (b.twck / 4));
        csp_frame(&mut b);
    }
    b.nop_frames(60);
    (rules(&mut b), b.dev.rck_segments().to_vec())
}

/// The pulses on the pins: static, 4 RCK cycles at half the WCK rate (8 runs of 2 half cycles), WCK rate (runs of 1), static, High-Z; RCK_c is the
/// complement of RCK_t whenever it is driven.
fn rck_pins() {
    let b = rck_cmd_bench(None);
    let mut hhs: Vec<i64> = b.outlog.keys().copied().collect();
    hhs.sort();
    let mut runs: Vec<(Option<Level>, usize)> = Vec::new();
    for hh in hhs {
        let o = b.outlog[&hh];
        let t = if o.rck_oe { Some(o.rck_t) } else { None };
        if o.rck_oe {
            assert!(o.rck_c_oe, "differential RCK");
            assert_eq!(o.rck_c.trit().map(|x| -x), o.rck_t.trit(), "RCK_c is the complement of RCK_t");
        }
        match runs.last_mut() {
            Some(l) if l.0 == t => l.1 += 1,
            _ => runs.push((t, 1)),
        }
    }
    // the part after the last initialisation-time RCK (CA training at CK4 rate ends before the command run): find the first static run followed by half rate
    let i = runs.iter().position(|r| r.0 == Some(Level::M1) && r.1 > 8).expect("static preamble");
    let half = &runs[i + 1..i + 9];
    assert!(half.iter().all(|r| r.1 == 2), "half rate: every level lasts one WCK cycle: {half:?}");
    assert_eq!(half[0].0, Some(Level::P1));
    let hs: Vec<_> = runs[i + 9..].iter().take_while(|r| r.0.is_some()).collect();
    let full: Vec<_> = hs.iter().filter(|r| r.1 == 1).collect();
    assert!(full.len() > 40, "WCK rate toggles every half cycle: {} runs", full.len());
    assert!(runs.last().unwrap().0.is_none(), "High-Z at the end");
}

/// RCKTYPE = single ended keeps RCK_c in High-Z; RCKLEVEL = half swing drives +1 / 0 instead of +1 / -1.
fn rck_pin_modes() {
    let levels = |bits: u16| {
        let b = rck_cmd_bench_mr12(None, bits);
        // after the CA training RCK of the power-up (always differential, full swing) has gone High-Z
        let mut hhs: Vec<i64> = b.outlog.keys().copied().collect();
        hhs.sort();
        let first_hiz = hhs.iter().position(|h| !b.outlog[h].rck_oe && hhs.iter().any(|g| g < h && b.outlog[g].rck_oe)).expect("CA training RCK ends");
        let v: Vec<PinsOut> = hhs[first_hiz..].iter().map(|h| b.outlog[h]).filter(|o| o.rck_oe).collect();
        assert!(!v.is_empty());
        v
    };
    let se = levels(0);
    assert!(se.iter().all(|o| !o.rck_c_oe), "single ended: RCK_c is High-Z");
    assert!(se.iter().any(|o| o.rck_t == Level::M1) && se.iter().any(|o| o.rck_t == Level::P1));
    let full = levels(1 << 10);
    assert!(full.iter().all(|o| o.rck_c_oe) && full.iter().any(|o| o.rck_t == Level::M1) && !full.iter().any(|o| o.rck_t == Level::Z0));
    let half = levels(1 << 10 | 1 << 11);
    assert!(half.iter().any(|o| o.rck_t == Level::Z0) && !half.iter().any(|o| o.rck_t == Level::M1), "half swing: +1 / 0");
}

/// RCKSTOP, then the next RCKSTRT at the minimum tRCKSP2ST: the static postamble of the first run overlaps the static preamble of the second (Figure 87
/// notes 2 / 3): no violation and no High-Z in between; one nCK4 earlier is tRCKSP2ST.
fn rck_restart(delta: i64) -> RckRun {
    let tm = Bench::new(cfg(250)).dev.timings().clone();
    let lats = Bench::default_lats(&tm);
    let rcken = 4 + tm.rck2lz + 1;
    let diff = (cfg(250).mr12_code() as u16) << 4 | 1 << 10;
    let mut b = fresh_d(250, &[(9, mr9(2, (rcken - 6) as u16)), (12, diff)], None);
    let stop_lat = 12;
    let gap = (rcken + 2 + tm.rck_hs_min - lats.rl as i64).max(2);
    let one = |b: &mut Bench, c0: i64| -> i64 {
        b.col(c0, ColCmd::Rckstrt);
        b.col(c0 + gap, ColCmd::Ird { ira: 1 });
        let c2 = c0 + gap + (lats.rl + lats.dqerl) as i64 + 4 - stop_lat;
        b.col(c2, ColCmd::Rckstop);
        c2
    };
    let c0 = b.cyc + 3;
    let c2 = one(&mut b, c0);
    let min = stop_lat - tm.rck_lz_ps / tm.tck4_ps as i64;
    one(&mut b, c2 + min + delta);
    b.nop_frames(stop_lat + 20);
    (rules(&mut b), b.dev.rck_segments().to_vec())
}

pub fn rck_wave(cov: &mut Cover) {
    rck_pins();
    let (r, segs) = rck_restart(0);
    assert!(r.is_empty(), "restart at tRCKSP2ST(min) reported {:?}", uniq(r));
    let first_half = segs.iter().position(|s| s.phase == RckPhase::Half).unwrap();
    assert_eq!(segs[first_half..].iter().filter(|s| s.phase == RckPhase::HiZ).count(), 1, "one High-Z only, after the second run: {segs:?}");
    assert_eq!(segs[first_half..].iter().filter(|s| s.phase == RckPhase::Half).count(), 2, "two runs");
    let (r, _) = rck_restart(-1);
    assert_eq!(uniq(r), vec!["tRCKSP2ST"], "one nCK4 earlier is tRCKSP2ST only");
    rck_pin_modes();
    // the nominal device sits at every limit and reports nothing
    let nominal: Vec<(&str, RckRun)> = vec![
        ("command run", rck_cmd_run(None)),
        ("CATE, mode 00B", rck_cate_run(0, None)),
        ("CATE, always on", rck_cate_run(3, None)),
        ("sleep, always on", rck_sleep_run(false, None)),
        ("sleep into CA training", rck_sleep_run(true, None)),
    ];
    for (name, (r, _)) in nominal {
        assert!(r.is_empty(), "nominal RCK waveform ({name}) reported {:?}", uniq(r));
    }
    // every defect: at its limit (delta 0) nothing, one step beyond it exactly its rule
    type Runner = Box<dyn Fn(Option<(RckDefect, i64)>) -> RckRun>;
    let runs: Vec<(RckDefect, Runner)> = vec![
        (RckDefect::Lz, Box::new(rck_cmd_run)),
        (RckDefect::StaticPre, Box::new(rck_cmd_run)),
        (RckDefect::LsLen, Box::new(rck_cmd_run)),
        (RckDefect::HsPre, Box::new(rck_cmd_run)),
        (RckDefect::Postamble, Box::new(rck_cmd_run)),
        (RckDefect::Hz, Box::new(rck_cmd_run)),
        (RckDefect::Cate2Rck, Box::new(|d| rck_cate_run(0, d))),
        (RckDefect::CatxStop, Box::new(|d| rck_cate_run(0, d))),
        (RckDefect::AonCatx, Box::new(|d| rck_cate_run(3, d))),
        (RckDefect::AonSlx, Box::new(|d| rck_sleep_run(false, d))),
        (RckDefect::SleepStop, Box::new(|d| rck_sleep_run(false, d))),
        (RckDefect::SlxCat2Rck, Box::new(|d| rck_sleep_run(true, d))),
    ];
    for (def, run) in &runs {
        let rule = def.rule();
        let (at, _) = run(Some((*def, 0)));
        assert!(at.is_empty(), "{def:?}: reported {:?} exactly AT the limit", uniq(at));
        let (neg, _) = run(Some((*def, def.violating_delta())));
        assert_eq!(uniq(neg), vec![rule.name()], "{def:?}: one step beyond the limit must report exactly {}", rule.name());
        cov.pos(rule);
        cov.neg(rule);
    }
    // tRCK2HZ is both "at least" (§6.9 item 4) and a Table 150 maximum: a shorter static postamble is reported too
    let (r, _) = rck_cmd_run(Some((RckDefect::Hz, -1)));
    assert_eq!(uniq(r), vec!["tRCK2HZ"], "a static postamble one ps short");
    // ps-exact: the defect moves the waveform by exactly its delta
    let (_, a) = rck_cmd_run(Some((RckDefect::Lz, 0)));
    let (_, b1) = rck_cmd_run(Some((RckDefect::Lz, 1)));
    assert_eq!(drive_t(&b1), drive_t(&a) + 1, "tRCK2LZ + 1 ps drives 1 ps later");
    let (_, a) = rck_cmd_run(Some((RckDefect::Hz, 0)));
    let (_, b1) = rck_cmd_run(Some((RckDefect::Hz, 1)));
    assert_eq!(last_hiz(&b1), last_hiz(&a) + 1, "tRCK2HZ + 1 ps leaves High-Z 1 ps later");
}

// ---------------------------------------------------------------------------------------------------------------------- DCC, DQE_POST, tCATE (JESD239F §5.6, §5.2)

/// tDCC (Table 72, Table 150 note 46): MR8 OP[6:5] = 01B starts the DCC, 11B holds it, at least tDCC nCK4 later.
fn tdcc(delta: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(143, &[]);
    let tm = b.dev.timings().clone();
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 8, op: 1 << 5 });
    b.row(c + tm.tdcc + delta, RowCmd::Mrs { mr: 8, op: 3 << 5 });
    b.nop_frames(3);
    rules(&mut b)
}

/// A CA training round after CATE (WCK 250 ps) in which DQE changes; the CA pins are unknown `10000 + delta` ps after the first sample that saw the new DQE
/// (tDQE_POST = MAX(10 ns, 10 nCK4) = 10 ns at this rate). The sample instants are 250 ps apart; the 249 ps + (delta + 1) pause makes 9999 / 10000 ps reachable.
fn tdqe_post(delta: i64) -> Vec<Rule> {
    let mut b = fresh_d(250, &[], None);
    b.nop_frames(10);
    let c = b.cyc + 3;
    b.row(c, RowCmd::Cate);
    b.take_violations();
    let dq = |dqe: Level| -> [Level; 11] {
        let mut d = [Level::X; 11];
        d[10] = dqe;
        d
    };
    // DQE high for a while, then low from cycle n0 on
    for _ in 0..10 {
        b.plan_dq(2 * b.n, dq(Level::P1));
        b.plan_dq(2 * b.n + 1, dq(Level::P1));
        let mut ca = [Level::M1; 5];
        ca[(b.n % 5) as usize] = Level::P1;
        ca[((b.n + 2) % 5) as usize] = Level::P1;
        b.cycle(ca);
    }
    let low_from = b.n;
    for k in 0..45 {
        b.plan_dq(2 * b.n, dq(Level::M1));
        b.plan_dq(2 * b.n + 1, dq(Level::M1));
        let mut ca = [Level::M1; 5];
        ca[(b.n % 5) as usize] = Level::P1;
        ca[((b.n + 2) % 5) as usize] = Level::P1;
        if k == 39 {
            b.advance((249 + delta + 1) as u64);
            ca = [Level::X; 5];
        } else if k == 40 {
            // after the X sample: the next samples are known again
        }
        b.cycle(ca);
    }
    let _ = low_from;
    rules(&mut b)
}

/// The echo of CA training starts tCATE after the entry (§5.2): the first echoed group of 4 CA samples comes from the idx = 3 sample at or after entry + tCATE.
/// `pause` shifts the sample phase so that a sample lands exactly on / one ps before the limit.
fn tcate_echo(pause: u64) -> Option<usize> {
    let mut b = fresh_d(250, &[], None);
    b.nop_frames(10);
    let c = b.cyc + 3;
    b.row(c, RowCmd::Cate);
    b.advance(pause);
    let start = b.n;
    for i in 0..80 {
        let mut ca = [Level::M1; 5];
        ca[i % 5] = Level::P1;
        ca[(i + 2) % 5] = Level::P1;
        b.cycle(ca);
    }
    // the cycle whose DQ pins are first driven (the echo appears tADR later than its sample)
    (0..80).find(|&i| b.outlog.get(&(2 * (start + i as i64))).is_some_and(|o| o.dq_oe & 0x3ff != 0))
}

/// The echo of CA training after a sleep exit with SLX2CAT (MR0 OP5 = 0B) starts tSLX_CAT after the exit (§5.2, Figure 25): the idx = 3 samples are at
/// exit + 62 ps (the first rising edge after the exit) + 250 ps x (4 j - 1) + `pause`.
fn tslx_cat_echo(pause: u64) -> Option<usize> {
    let mut b = fresh_d(250, &[], None);
    b.nop_frames(10);
    let tm = b.dev.timings().clone();
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sle);
    b.nop_frames(12);
    let enter = b.dev.sleep_entered_at();
    let tck4 = tm.tck4_ps;
    let start = enter + tm.tsleep as u64 * tck4;
    b.advance(start - b.t);
    b.pins.ca[0] = Level::M1;
    b.eval();
    b.advance((tm.tslx * tck4 as i64) as u64);
    b.pins.ca[0] = Level::P1;
    b.eval();
    b.advance(pause);
    let first = b.n;
    for i in 0..140 {
        let mut ca = [Level::M1; 5];
        ca[i % 5] = Level::P1;
        ca[(i + 2) % 5] = Level::P1;
        b.cycle(ca);
    }
    (0..140).find(|&i| b.outlog.get(&(2 * (first + i as i64))).is_some_and(|o| o.dq_oe & 0x3ff != 0))
}

pub fn item3(cov: &mut Cover) {
    pair(cov, Rule::tDCC, -1, &tdcc);
    pair(cov, Rule::tDQE_POST, -1, &tdqe_post);
    // tCATE: 10 ns = 40 cycles at 250 ps. A sample 1 ps before the limit must not be echoed, one exactly on it must (pause 999 / 0 shift the idx = 3 samples to 9999 / 10000 ps)
    let at = tcate_echo(0).expect("echo with the sample exactly at entry + tCATE");
    let before = tcate_echo(999).expect("echo");
    let tm = Bench::new(cfg(250)).dev.timings().clone();
    assert_eq!(tm.tcate_ps, 10_000);
    // the idx = 3 samples are at cycles 4 j - 1: j = 10 (cycle 39) is the first at or after 10000 ps; its echo appears 4 x tADR(nCK4) cycles later (+ 1 / + 2 of the output edge)
    let expect = 39 + 4 * 4;
    assert!((expect..=expect + 2).contains(&at), "first echoed cycle {at}, expected about {expect}");
    assert_eq!(before, at, "a sample 1 ps before tCATE is not echoed: the first echoed group is the same one");
    // tSLX_CAT = 20 ns: pause 188 puts the idx = 3 sample of j = 20 exactly on the limit (echoed), 187 one ps before it (not echoed: the next group is the first)
    assert_eq!(Bench::new(cfg(250)).dev.timings().tslx_cat_ps, 20_000);
    let (e187, e188, e189) = (tslx_cat_echo(187).unwrap(), tslx_cat_echo(188).unwrap(), tslx_cat_echo(189).unwrap());
    assert_eq!(e188, e189, "a sample on or after the limit is echoed");
    assert_eq!(e187, e188 + 4, "a sample 1 ps before tSLX_CAT is not echoed: the next group is the first");
    cov.pos(Rule::tDCC);
}

// ---------------------------------------------------------------------------------------------------------------------- Auto ECS (§7.2.6)

const ECS_ON: u16 = 1 << 11;
const TCSP2IRD_BOUNDARY: u64 = 250; // ps: the phase of the IRD sample against the guard (a quarter WCK cycle at 250 ps), so a +-1 ps limit moves it

/// 32 Gb channel (the shortest tECSint = 0.64 ms), tWCK 500 ps, Auto ECS on; 9 x tECSint after the last REFab with TR = L.
fn tecsint(delta: i64) -> Vec<Rule> {
    let mut c = cfg(500);
    c = Config::new(500, Density::Gb32).unwrap_or(c);
    let mut b = Bench::new(c);
    let lats = Bench::default_lats(b.dev.timings());
    b.bring_up(&lats, &[(22, ECS_ON)]);
    b.take_violations();
    let base = refresh_base(&mut b);
    let tm = b.dev.timings().clone();
    let m = 9 * tm.tecsint_ps / tm.tck4_ps as i64;
    b.idle_to(base + m + delta + 1);
    rules(&mut b)
}

/// A REFab with TR = H does not count as an ECS credit.
fn tecsint_tr_high() -> Vec<Rule> {
    let c = Config::new(500, Density::Gb32).unwrap();
    let mut b = Bench::new(c);
    let lats = Bench::default_lats(b.dev.timings());
    b.bring_up(&lats, &[(22, ECS_ON)]);
    b.take_violations();
    let tm = b.dev.timings().clone();
    let m = 9 * tm.tecsint_ps / tm.tck4_ps as i64;
    let base = b.cyc + 3;
    b.row(base + m - 4, RowCmd::Refab { tr: true });
    b.idle_to(base + m + 8);
    rules(&mut b)
}

/// MR22 written with a different ECS_ON after the first ECS operation: only legal together with the ECS reset.
fn ecs_mr(delta: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(250, &[(22, ECS_ON)]);
    let c = b.cyc + 3;
    b.row(c, RowCmd::Refab { tr: false });
    let trfc = b.dev.timings().trfcab;
    b.idle_to(c + trfc + 4);
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 22, op: if delta == 0 { 1 << 10 } else { 0 } });
    b.nop_frames(40);
    rules(&mut b)
}

/// SRSE with Auto ECS on and SRSLX2CAT = 1: the CSP comes tSLX_ECS (+ `dp` ps) after the first WCK edge of the CA0 low pulse.
fn srse_to_csp(dp: i64) -> Bench {
    let (mut b, _) = fresh(250, &[(22, ECS_ON), (0, 1 << 6)]);
    let tm = b.dev.timings().clone();
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Srse);
    b.nop_frames(12);
    let enter = b.dev.sleep_entered_at();
    let tck4 = tm.tck4_ps;
    let start = enter + tm.tsleep as u64 * tck4;
    b.advance(start - b.t);
    b.pins.ca[0] = Level::M1;
    b.eval();
    b.advance(tm.tslx as u64 * tck4);
    b.pins.ca[0] = Level::P1;
    b.eval();
    b.advance((tm.tslx_ecs_ps - tm.tslx * tck4 as i64 + dp - (b.twck / 4) as i64) as u64);
    let csp = [[true, false, true, false, true], [true; 5], [true; 5], [true; 5]];
    for c in 0..4 {
        b.cycle(csp[c].map(Level::from_bit));
    }
    b.cyc = b.n / 4;
    b
}

fn tslx_ecs(dp: i64) -> Vec<Rule> {
    let mut b = srse_to_csp(dp);
    b.nop_frames(4);
    rules(&mut b)
}

/// The IRD of an ECS log register `k` CK4 cycles after the CSP frame of an ECS enabled self refresh sleep exit.
fn tcsp2ird(k: i64) -> Vec<Rule> {
    tcsp2ird_shift(k, 0)
}

/// As `tcsp2ird`, with the bench time shifted by `shift` ps before the IRD frames (ps resolution of the guard).
fn tcsp2ird_shift(k: i64, shift: u64) -> Vec<Rule> {
    let mut b = srse_to_csp(0);
    let c_csp = b.cyc - 1;
    b.take_violations();
    b.advance(shift);
    b.col(c_csp + k, ColCmd::Ird { ira: 24 });
    b.nop_frames(40);
    rules(&mut b)
}

pub fn ecs(cov: &mut Cover) {
    pair(cov, Rule::tECSint, 1, &tecsint);
    let tr_high = tecsint_tr_high();
    assert!(tr_high.contains(&Rule::tECSint), "REFab with TR = H gives no ECS credit: {tr_high:?}");
    pair(cov, Rule::ECS_mr, 1, &ecs_mr);
    pair(cov, Rule::tSLX_ECS, -1, &tslx_ecs);
    // tCSP2IRD_ECS = 200 ns = 200 nCK4 at tWCK 250 ps: the first IRD that is not reported is the one at the limit (within the frame phase of the CSP)
    let first_ok = (150..260).find(|&k| !tcsp2ird(k).contains(&Rule::tCSP2IRD_ECS)).expect("an IRD far enough after the CSP");
    assert!(tcsp2ird(first_ok - 1).contains(&Rule::tCSP2IRD_ECS), "one cycle earlier is reported");
    let lim = Bench::new(cfg(250)).dev.timings().tcsp2ird_ecs_ps / 1000;
    assert!((lim..=lim + 2).contains(&first_ok), "first legal IRD {first_ok} cycles after the CSP, limit {lim} nCK4");
    // ps resolution: the smallest shift (within one cycle) at which the IRD one cycle before is not reported (binary search)
    let (mut lo, mut hi) = (0u64, 1000u64);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if tcsp2ird_shift(first_ok - 1, mid).contains(&Rule::tCSP2IRD_ECS) { lo = mid + 1 } else { hi = mid }
    }
    eprintln!("tCSP2IRD_ECS boundary shift {lo}");
    assert_eq!(lo, TCSP2IRD_BOUNDARY, "the guard boundary moved: tCSP2IRD_ECS changed");
    cov.neg(Rule::tCSP2IRD_ECS);
    cov.pos(Rule::tCSP2IRD_ECS);
    // tREF_ECS_PDE: REFab with TR = L and Auto ECS on, PDE 8 nCK4 later
    pair(cov, Rule::tREFPDE, -1, &|d| {
        let (mut b, _) = fresh(250, &[(22, ECS_ON)]);
        let c = b.cyc + 3;
        b.row(c, RowCmd::Refab { tr: false });
        let lim = b.dev.timings().tref_ecs_pde;
        b.row(c + lim + d, RowCmd::Pde);
        b.nop_frames(14);
        rules(&mut b)
    });
}

// ---------------------------------------------------------------------------------------------------------------------- hPPR (§7.7)

use gddr7::mgmt::{HPPR_KEYS, Feat};

/// Variants of the hPPR procedure; every field is the one deviation from the legal procedure.
#[derive(Clone, Copy, Default)]
struct Hp {
    /// ps added to the ACT -> PRE time (tPGM), the PRE -> exit time in nCK4 (tPGM_Exit), the exit -> next command time in ps (tPGMPST)
    d_pgm: i64,
    d_exit: i64,
    d_pst: i64,
    /// an REFab inside the guard key sequence
    interrupt: bool,
    /// a RD instead of the ACT after the guard key
    rd_after_key: bool,
    /// a bank open at the entry
    open_bank: bool,
    /// no hPPR resource in the bank
    no_resource: bool,
    /// a normal ACT after the exit instead of the next guard key (tPGMPST waited)
    act_after: bool,
    /// the wrong second key
    wrong_key: bool,
    /// WCK period (ps)
    twck: u32,
}

fn hppr_run(h: Hp) -> Vec<Rule> {
    let twck = if h.twck == 0 { 500 } else { h.twck };
    let mut c = cfg(twck);
    c.options.feat = Feat { hppr_mask: if h.no_resource { 0 } else { 0xffff }, ..Feat::default() };
    let mut b = Bench::new(c);
    let lats = Bench::default_lats(b.dev.timings());
    b.bring_up(&lats, &[]);
    b.take_violations();
    let tm = b.dev.timings().clone();
    let tck4 = tm.tck4_ps as i64;
    let mut cy = b.cyc + 4;
    if h.open_bank {
        b.row(cy, RowCmd::Act { bank: 2, row: 9 });
        cy += tm.trcdrd + 2;
    }
    for k in 0..4 {
        let op = if h.wrong_key && k == 1 { HPPR_KEYS[2] } else { HPPR_KEYS[k] };
        b.row(cy, RowCmd::Mrs { mr: 31, op });
        if h.interrupt && k == 1 {
            b.row(cy + tm.tmrd + 1, RowCmd::Refab { tr: false });
            cy += tm.trfcab;
        }
        cy += if k == 3 { tm.tmod } else { tm.tmrd } + 1;
        if h.interrupt && k == 1 || h.wrong_key && k == 1 {
            return rules(&mut b);
        }
    }
    if h.rd_after_key {
        b.col(cy, ColCmd::Rd { bank: 5, col: 0, ap: false });
        b.nop_frames(8);
        return rules(&mut b);
    }
    b.row(cy, RowCmd::Act { bank: 5, row: 0x123 });
    let m = 40;
    let x = tm.tpgm_ps as i64 - m * tck4 + h.d_pgm;
    b.advance(x as u64);
    let c_pre = cy + m;
    b.row(c_pre, RowCmd::Preab);
    let c_exit = c_pre + tm.trp + h.d_exit;
    b.row(c_exit, RowCmd::Mrs { mr: 31, op: 0 });
    // tPGMPST (500 us): the next command
    let m2 = 8;
    let x2 = tm.tpgmpst_ps as i64 - m2 * tck4 + h.d_pst;
    b.advance(x2 as u64);
    if h.act_after {
        b.row(c_exit + m2, RowCmd::Act { bank: 1, row: 4 });
    } else {
        b.row(c_exit + m2, RowCmd::Mrs { mr: 31, op: HPPR_KEYS[0] });
    }
    b.nop_frames(6);
    rules(&mut b)
}

pub fn hppr(cov: &mut Cover) {
    let legal = hppr_run(Hp::default());
    assert!(legal.is_empty(), "the legal hPPR procedure reports {:?}", legal.iter().map(|r| r.name()).collect::<Vec<_>>());
    let need = |name: &str, r: Rule, bad: Vec<Rule>, ok: Vec<Rule>, cov: &mut Cover| {
        assert!(bad.contains(&r), "{name}: not reported on the violating side: {:?}", bad.iter().map(|x| x.name()).collect::<Vec<_>>());
        assert!(!ok.contains(&r), "{name}: reported at the limit: {:?}", ok.iter().map(|x| x.name()).collect::<Vec<_>>());
        cov.neg(r);
        cov.pos(r);
    };
    need("tPGM", Rule::tPGM, hppr_run(Hp { d_pgm: -1, ..Hp::default() }), legal.clone(), cov);
    need("tPGM_Exit", Rule::tPGM_Exit, hppr_run(Hp { d_exit: -1, ..Hp::default() }), legal.clone(), cov);
    need("tPGMPST", Rule::tPGMPST, hppr_run(Hp { d_pst: -1, ..Hp::default() }), legal.clone(), cov);
    need("hPPR(guard) interrupt", Rule::hppr_guard, hppr_run(Hp { interrupt: true, ..Hp::default() }), legal.clone(), cov);
    need("hPPR(guard) key", Rule::hppr_guard, hppr_run(Hp { wrong_key: true, ..Hp::default() }), legal.clone(), cov);
    need("hPPR(seq)", Rule::hppr_seq, hppr_run(Hp { rd_after_key: true, ..Hp::default() }), legal.clone(), cov);
    need("hPPR(state)", Rule::hppr_state, hppr_run(Hp { open_bank: true, ..Hp::default() }), legal.clone(), cov);
    need("hPPR(resource)", Rule::hppr_resource, hppr_run(Hp { no_resource: true, ..Hp::default() }), legal.clone(), cov);
    need("hPPR(reset)", Rule::hppr_reset, hppr_run(Hp { act_after: true, ..Hp::default() }), legal.clone(), cov);
    // fWCKPGM: WCK at 250 ps (4 GHz) is outside 200 - 2000 MHz
    need("fWCKPGM", Rule::fWCKPGM, hppr_run(Hp { twck: 250, ..Hp::default() }), legal.clone(), cov);
}

// ---------------------------------------------------------------------------------------------------------------------- refresh management (§6.13)

fn act_pre_d(b: &mut Bench, bank: u8, row: u32, drfm_bit: bool) {
    let tm = b.dev.timings().clone();
    let c = b.cyc + 3;
    b.row(c, RowCmd::Act { bank, row });
    let c2 = c + tm.tras_min.max(20) + 4;
    b.row(c2, RowCmd::Prepb { bank, drfm: drfm_bit });
    b.idle_to(c2 + tm.trp + 4);
}

fn rfm_bench(feat: gddr7::mgmt::Feat, extra: &[(u8, u16)]) -> Bench {
    let mut c = cfg(250);
    c.options.feat = feat;
    let mut b = Bench::new(c);
    let lats = Bench::default_lats(b.dev.timings());
    b.bring_up(&lats, extra);
    b.take_violations();
    b
}

/// RAAMMT = 6 x 16 = 96 (generic device): the 96th ACT reaches it, the 97th would exceed it.
fn raammt(delta: i64) -> Vec<Rule> {
    let mut b = rfm_bench(Default::default(), &[]);
    for i in 0..(96 + delta) {
        act_pre_d(&mut b, 3, i as u32, true);
    }
    rules(&mut b)
}

/// The ARFM level changes only with all RAA counts at 0.
fn raa_arfm(delta: i64) -> Vec<Rule> {
    let mut b = rfm_bench(gddr7::mgmt::Feat::parse("arfm=0:0:0+3:1:1+6:3:0").unwrap(), &[]);
    act_pre_d(&mut b, 0, 1, true);
    if delta == 0 {
        let c = b.cyc + 3;
        b.row(c, RowCmd::Rfmab);
        b.idle_to(c + b.dev.timings().trfmab + 4);
    }
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 8, op: 2 });
    b.nop_frames(40);
    rules(&mut b)
}

/// tDRFM = 2 x BRC x tRRF = 4 x 60 ns after a DRFMpb: an ACT to another bank at tDRFM + `delta` nCK4.
fn tdrfm(delta: i64) -> Vec<Rule> {
    let mut b = rfm_bench(Default::default(), &[(8, 4)]);
    act_pre_d(&mut b, 6, 0x42, false);
    let tm = b.dev.timings().clone();
    let c = b.cyc + 3;
    b.row(c, RowCmd::Rfmpb { bank: 6, drfm: false });
    let lim = tm.tdrfm_per_brc * 2;
    b.row(c + lim + delta, RowCmd::Act { bank: 1, row: 1 });
    b.nop_frames(40);
    rules(&mut b)
}

/// At most 1024 DRFMpb to one bank / row within tREF.
fn drfm_rate(delta: i64) -> Vec<Rule> {
    let mut b = rfm_bench(Default::default(), &[(8, 4)]);
    let tm = b.dev.timings().clone();
    let mut all = Vec::new();
    for i in 0..(1024 + delta) {
        act_pre_d(&mut b, 6, 0x42, false);
        let c = b.cyc + 3;
        b.row(c, RowCmd::Rfmpb { bank: 6, drfm: false });
        b.idle_to(c + tm.tdrfm_per_brc * 2 + 2);
        if i % 8 == 7 {
            let c = b.cyc + 3;
            b.row(c, RowCmd::Rfmpb { bank: 6, drfm: true });
            b.idle_to(c + tm.trfmpb + 2);
        }
        all.extend(rules(&mut b));
    }
    all
}

/// REFab at least every tABREF = 1 ms while the auto calibration is on.
fn tabref(delta: i64) -> Vec<Rule> {
    let mut b = rfm_bench(Default::default(), &[]);
    let base = refresh_base(&mut b);
    let tm = b.dev.timings().clone();
    let m = 1_000_000_000 / tm.tck4_ps as i64;
    b.idle_to(base + m + delta + 1);
    rules(&mut b)
}

pub fn rfm(cov: &mut Cover) {
    pair(cov, Rule::RAAMMT, 1, &raammt);
    pair(cov, Rule::RAA_arfm, 1, &raa_arfm);
    pair(cov, Rule::tDRFM, -1, &tdrfm);
    pair(cov, Rule::DRFM_rate, 1, &drfm_rate);
    pair(cov, Rule::tABREF, 1, &tabref);
}

// ---------------------------------------------------------------------------------------------------------------------- ERR users, CSP feedback (§2.11, §7.6)

/// A CSP with a CA parity error after a sleep exit (CAPAR on, CAPAR2ERR = 3, CAPARBLK as given), then a retry `delta` ps after the limit
/// max(CAPAR2ERR + 1 tCK4, tCSP_ACK_POST).
fn csp_retry(delta: i64, blk: bool) -> Vec<Rule> {
    let op = 1 | (blk as u16) << 1 | 3 << 8 | 1 << 2;
    let (mut b, _) = fresh(250, &[(0, 1 << 5), (15, op)]);
    b.take_violations();
    let tm = b.dev.timings().clone();
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sle);
    b.nop_frames(12);
    let enter = b.dev.sleep_entered_at();
    let tck4 = tm.tck4_ps;
    let start = enter + tm.tsleep as u64 * tck4;
    b.advance(start - b.t);
    b.pins.ca[0] = Level::M1;
    b.eval();
    b.advance(tm.tslx as u64 * tck4);
    b.pins.ca[0] = Level::P1;
    b.eval();
    b.advance(tm.tcsp_pre as u64 * tck4 - (b.twck / 4) + 4 * tck4);
    // the CSP with a parity error: the last cycle carries CA4 low instead of high
    let bad = [[true, false, true, false, true], [true; 5], [true; 5], [true, true, true, true, false]];
    for c in 0..4 {
        b.cycle(bad[c].map(Level::from_bit));
    }
    if blk {
        assert_eq!(b.dev.state(), St::CaTrain, "CAPARBLK on: the CSP with the parity error sends the device into CA training");
        return vec![Rule::CSP_retry];
    }
    let lim = ((3 + 1) * tck4 as i64).max(tm.tcsp_ack_post_ps);
    b.advance((lim + delta - 4 * b.twck as i64) as u64);
    let good = [[true, false, true, false, true], [true; 5], [true; 5], [true; 5]];
    for c in 0..4 {
        b.cycle(good[c].map(Level::from_bit));
    }
    b.nop_frames(4);
    rules(&mut b)
}

/// A NOP2 frame with a CA parity error while waiting for the CSP, then the CSP `delta` ps from the limit CAPAR2ERR + 2 tCK4.
fn capar2csp(delta: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(250, &[(0, 1 << 5), (15, 1 | 3 << 8)]);
    b.take_violations();
    let tm = b.dev.timings().clone();
    let tck4 = tm.tck4_ps;
    let t0 = b.cyc + 4;
    b.row(t0, RowCmd::Sle);
    b.nop_frames(12);
    let enter = b.dev.sleep_entered_at();
    b.advance(enter + tm.tsleep as u64 * tck4 - b.t);
    b.pins.ca[0] = Level::M1;
    b.eval();
    b.advance(tm.tslx as u64 * tck4);
    b.pins.ca[0] = Level::P1;
    b.eval();
    b.advance(tm.tcsp_pre as u64 * tck4 + 8 * tck4);
    while b.n % 4 != 0 {
        b.cycle([Level::P1; 5]);
    }
    let bad = [[true; 5], [true; 5], [true; 5], [true, true, true, true, false]];
    for c in 0..4 {
        b.cycle(bad[c].map(Level::from_bit));
    }
    let t_err = b.t - b.twck + b.twck / 4; // the rising edge of the last cycle of the frame
    let lim = ((3 + 2) * tck4) as i64;
    let target = t_err as i64 + lim + delta;
    // the CSP samples its first cycle at the rising edge: the cycle of the CSP starts a quarter before it
    let wait = target - b.t as i64 - (b.twck / 4) as i64;
    b.advance(wait.max(0) as u64);
    let csp = [[true, false, true, false, true], [true; 5], [true; 5], [true; 5]];
    for c in 0..4 {
        b.cycle(csp[c].map(Level::from_bit));
    }
    b.nop_frames(4);
    rules(&mut b)
}

pub fn csp_fb(cov: &mut Cover) {
    pair(cov, Rule::tCAPAR2CSP, -1, &capar2csp);
    pair(cov, Rule::CSP_retry, -1, &|d| csp_retry(d, false));
    // CAPARBLK on: the device entered CA training itself, a retry is not allowed
    assert!(csp_retry(0, true).contains(&Rule::CSP_retry));
}

// ---------------------------------------------------------------------------------------------------------------------- ECC engine test mode (§7.3)

/// A bench in the test mode (Severity on).
fn ecctm_bench() -> (Bench, Lats) {
    let (mut b, l) = fresh(143, &[]);
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 0, op: (1 << 8) | (1 << 9) });
    b.idle_to(c + b.dev.timings().tmod + 2);
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 30, op: 1 });
    b.idle_to(c + b.dev.timings().tmod + 2);
    b.take_violations();
    (b, l)
}

/// One WR and one RD (column `rd_col`), optionally without the WR.
fn ecctm_run(with_wr: bool, rd_col: u8, act: bool) -> Vec<Rule> {
    let (mut b, l) = ecctm_bench();
    let tm = b.dev.timings().clone();
    if act {
        let c = b.cyc + 3;
        b.row(c, RowCmd::Act { bank: 1, row: 1 });
        b.idle_to(c + 30);
    }
    let mut cr = b.cyc + 3;
    if with_wr {
        let cw = b.cyc + 3;
        b.col(cw, ColCmd::Wr { bank: 2, col: 3, ap: false });
        b.plan_pam3(cw + l.wl as i64, &encode_pam3(&[0; 8], Md::default(), false));
        cr = cw + l.wl as i64 + 2 + tm.twtrsb + 4;
    }
    b.col(cr, ColCmd::Rd { bank: 2, col: rd_col, ap: false });
    b.idle_to(cr + (l.rl + l.dqerl) as i64 + 8);
    rules(&mut b)
}

pub fn ecctm(cov: &mut Cover) {
    pair(cov, Rule::ecctm_cmd, 1, &|d| ecctm_run(true, 3, d != 0));
    pair(cov, Rule::ecctm_seq, 1, &|d| ecctm_run(d == 0, 3, false));
    pair(cov, Rule::ecctm_addr, 1, &|d| ecctm_run(true, 3 + d as u8, false));
}

// ---------------------------------------------------------------------------------------------------------------------- CAOSC (§5.5.2)

fn caosc_run(second_start: bool, delta: i64) -> Vec<Rule> {
    let (mut b, _) = fresh(250, &[]);
    let lim = b.dev.timings().tcaosc_ps / b.dev.timings().tck4_ps as i64;
    let c0 = b.cyc + 3;
    b.row(c0, RowCmd::Mrs { mr: 23, op: 1 << 6 });
    let c1 = c0 + 60;
    b.row(c1, RowCmd::Mrs { mr: 23, op: 0 });
    if second_start {
        b.row(c1 + lim + delta, RowCmd::Mrs { mr: 23, op: 1 << 6 });
    } else {
        b.col(c1 + lim + delta, ColCmd::Ird { ira: 40 });
    }
    b.nop_frames(40);
    rules(&mut b)
}

pub fn caosc(cov: &mut Cover) {
    pair(cov, Rule::tCAOSCO, -1, &|d| caosc_run(false, d));
    pair(cov, Rule::tCAOSCINT, -1, &|d| caosc_run(true, d));
}

// ---------------------------------------------------------------------------------------------------------------------- hibernate, sleep exit refinements, DVS (§6.15, §6.18)

#[derive(Clone, Copy, Default)]
struct Sl {
    /// SRSE with the Hibernate bit / SLE issued in self refresh
    hib: bool,
    from_sr: bool,
    /// ps added to tHSLEEP (SRSE -> first CA0 low), tXHP (pulse width), tXSH (hibernate exit -> second CA0 low), tSRFSLP (plain SRSE exit), tSLXFC (CSP position), tVS
    d_hs: i64,
    d_xhp: i64,
    d_xsh: i64,
    d_srf: i64,
    d_fc: i64,
    d_vs: i64,
    /// a WCK frequency change (MR12 code) / a VDD range change before the entry
    fchange: bool,
    vchange: bool,
}

fn sleep_variant(v: Sl) -> Vec<Rule> {
    let (mut b, _) = fresh(250, &[(0, 1 << 6)]);
    if v.fchange {
        let c = b.cyc + 3;
        let code = b.dev.mode_regs().r[12] & 0xff0;
        b.row(c, RowCmd::Mrs { mr: 12, op: code + (1 << 4) });
        b.idle_to(c + b.dev.timings().tmod + 4);
    }
    if v.vchange {
        let c = b.cyc + 3;
        let cur = b.dev.mode_regs().r[12];
        b.row(c, RowCmd::Mrs { mr: 12, op: cur | 1 });
        b.idle_to(c + b.dev.timings().tmod + 4);
    }
    b.take_violations();
    let tm = b.dev.timings().clone();
    let tck4 = tm.tck4_ps;
    if v.hib {
        let c = b.cyc + 3;
        b.row(c, RowCmd::Mrs { mr: 8, op: 1 << 11 });
        b.idle_to(c + tm.tmod + 4);
    }
    let t0 = b.cyc + 4;
    if v.from_sr {
        b.row(t0, RowCmd::Sre { tr: true });
        b.row(t0 + tm.tsr + 2, RowCmd::Sle);
    } else {
        b.row(t0, RowCmd::Srse);
    }
    b.nop_frames(12);
    let enter = b.dev.sleep_entered_at();
    let pulse = |b: &mut Bench, at: u64, w: u64| {
        b.advance(at - b.t);
        b.pins.ca[0] = Level::M1;
        b.eval();
        b.advance(w);
        b.pins.ca[0] = Level::P1;
        b.eval();
    };
    if v.hib {
        let hs = tm.thsleep_ps;
        pulse(&mut b, (enter as i64 + hs + v.d_hs) as u64, (tm.txhp_ps + v.d_xhp) as u64);
        let t_hi = b.t;
        pulse(&mut b, (t_hi as i64 + tm.txsh_ps + v.d_xsh) as u64, tm.tslx as u64 * tck4);
    } else {
        let srf = tm.tsrfslp_ps;
        let vs = if v.vchange { b.dev.cpded_ps() + tm.tvs_ps } else { 0 };
        let at = (enter as i64 + srf.max(vs) + if v.vchange { v.d_vs } else { v.d_srf }) as u64;
        pulse(&mut b, at, tm.tslx as u64 * tck4);
    }
    let extra = if v.fchange { tm.tslxfc_ps + v.d_fc } else { 0 };
    b.advance((tm.tcsp_pre as u64 * tck4) + extra.max(0) as u64 - (b.twck / 4));
    let csp = [[true, false, true, false, true], [true; 5], [true; 5], [true; 5]];
    for c in 0..4 {
        b.cycle(csp[c].map(Level::from_bit));
    }
    b.nop_frames(4);
    rules(&mut b)
}

pub fn sleeps(cov: &mut Cover) {
    let hib = Sl { hib: true, ..Sl::default() };
    let legal = sleep_variant(hib);
    assert!(legal.is_empty(), "the legal hibernate sequence reports {:?}", legal.iter().map(|r| r.name()).collect::<Vec<_>>());
    let need = |r: Rule, bad: Vec<Rule>, cov: &mut Cover| {
        assert!(bad.contains(&r), "{}: not reported: {:?}", r.name(), bad.iter().map(|x| x.name()).collect::<Vec<_>>());
        cov.neg(r);
        cov.pos(r);
    };
    need(Rule::tHSLEEP, sleep_variant(Sl { d_hs: -1, ..hib }), cov);
    need(Rule::tXHP, sleep_variant(Sl { d_xhp: -1, ..hib }), cov);
    need(Rule::tXSH, sleep_variant(Sl { d_xsh: -1, ..hib }), cov);
    // SLE issued in self refresh also hibernates
    let from_sr = Sl { from_sr: true, ..hib };
    let fr = sleep_variant(from_sr);
    assert!(fr.is_empty(), "SLE in self refresh: {:?}", fr.iter().map(|r| r.name()).collect::<Vec<_>>());
    assert!(sleep_variant(Sl { d_xsh: -1, ..from_sr }).contains(&Rule::tXSH));
    // tSRFSLP of a plain self refresh sleep
    let plain = Sl::default();
    assert!(sleep_variant(plain).is_empty(), "{:?}", sleep_variant(plain).iter().map(|r| r.name()).collect::<Vec<_>>());
    need(Rule::tSRFSLP, sleep_variant(Sl { d_srf: -1, ..plain }), cov);
    // tSLXFC after a WCK frequency change
    let fc = Sl { fchange: true, ..plain };
    assert!(!sleep_variant(fc).contains(&Rule::tSLXFC));
    need(Rule::tSLXFC, sleep_variant(Sl { d_fc: -1, ..fc }), cov);
    // tVS after a supply range change
    let vs = Sl { vchange: true, ..plain };
    assert!(!sleep_variant(vs).contains(&Rule::tVS));
    need(Rule::tVS, sleep_variant(Sl { d_vs: -1, ..vs }), cov);
}

// ---------------------------------------------------------------------------------------------------------------------- Data Path Protection (§7.8)

fn dpp_write(bad: bool) -> Vec<Rule> {
    let mut c = cfg(143);
    c.options.feat = gddr7::mgmt::Feat::parse("dpp=1").unwrap();
    let mut b = Bench::new(c);
    let l = Bench::default_lats(b.dev.timings());
    b.bring_up(&l, &[]);
    b.take_violations();
    let tm = b.dev.timings().clone();
    let c0 = b.cyc + 3;
    b.row(c0, RowCmd::Mrs { mr: 0, op: (1 << 8) | (1 << 9) | (1 << 4) });
    b.row(c0 + tm.tmod + 2, RowCmd::Mrs { mr: 8, op: 1 << 8 });
    let c1 = c0 + 2 * tm.tmod + 6;
    b.row(c1, RowCmd::Act { bank: 3, row: 7 });
    let cw = c1 + tm.trcdwr + 2;
    b.col(cw, ColCmd::Wr { bank: 3, col: 5, ap: false });
    let d: [u32; 8] = std::array::from_fn(|i| 0x0f0f_1234u32.wrapping_mul(i as u32 + 3));
    let par = dpp_parity(&d, false, true) ^ bad;
    b.plan_pam3(cw + l.wl as i64, &encode_pam3_dpp(&d, false, false, Some(par), true));
    b.idle_to(cw + l.wl as i64 + 2 + l.wrcrc2err as i64 + 6);
    rules(&mut b)
}

pub fn dpp(cov: &mut Cover) {
    pair(cov, Rule::dpp_error, 1, &|d| dpp_write(d != 0));
}
