// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! EXACT-LP4NVM: picosecond-exact limits of the command-to-command rules. The command spacing is a whole number of clocks, so the
//! boundary is crossed by moving tCK itself: with the gap fixed at `n` clocks the limit `L` ps is met at tCK = ceil(L / n) and missed,
//! by exactly `n` ps in total, at tCK one picosecond less (every rule below has its nCK arm below `n`, so only the ps arm decides).
mod common;
use common::*;
use lpddr4x_nvm::{BlSupport, ReadProto, Rule};

const RATE: u32 = 4266;

fn bench(tck: u32) -> Bench {
    let mut c = cfg_for(ReadProto::Modified, BlSupport::Bl16, 256, RATE, tck);
    c.msv.trcd_ns = 30;
    c.msv.trc_ns = 40;
    Bench::up(c)
}

/// `n` clocks from the first edge of `first` (`cycles` long) to the first edge of the next command.
fn gap(b: &mut Bench, n: u32, cycles: u32) {
    b.des(n - cycles);
}

type Build = fn(&mut Bench, u32);

fn t_rcd(b: &mut Bench, n: u32) {
    b.act_plain(0, 5);
    gap(b, n, 4);
    b.rd(0, 5, 0);
}
fn t_rc(b: &mut Bench, n: u32) {
    b.act_plain(0, 5);
    gap(b, n, 4);
    b.act_plain(0, 6);
}
fn t_mrw(b: &mut Bench, n: u32) {
    b.mrw(32, 0x5A);
    gap(b, n, 4);
    b.mrw(32, 0x5A);
}
fn t_mrd(b: &mut Bench, n: u32) {
    b.mrw(32, 0x5A);
    gap(b, n, 4);
    b.mrr(8);
}
fn t_zqlat(b: &mut Bench, n: u32) {
    b.mpc(0b100_1111);
    b.idle(1_100_000);
    b.mpc(0b101_0001);
    gap(b, n, 2);
    b.mpc(0);
}
fn t_zqreset(b: &mut Bench, n: u32) {
    b.mrw(10, 0x01);
    gap(b, n, 4);
    b.mpc(0);
}
fn t_zqcal(b: &mut Bench, n: u32) {
    b.mpc(0b100_1111);
    gap(b, n, 2);
    b.mpc(0b101_0001);
}

#[test]
fn ps_arm_limits_are_exact_to_one_picosecond() {
    // (rule, limit in ps, clocks in the gap, builder); the tRCD / tRC cases need the row to be activated first and so use a gap that
    // is also at least as long as the command
    let cases: &[(Rule, u64, u32, Build)] = &[
        (Rule::tRCD, 30_000, 40, t_rcd),
        (Rule::tRC, 40_000, 50, t_rc),
        (Rule::tMRW, 10_000, 14, t_mrw),
        (Rule::tMRD, 14_000, 20, t_mrd),
        (Rule::tZQLAT, 30_000, 40, t_zqlat),
        (Rule::tZQRESET, 50_000, 64, t_zqreset),
        (Rule::tZQCAL, 1_000_000, 1000, t_zqcal),
    ];
    for (rule, l, n, f) in cases {
        let tck_ok = l.div_ceil(*n as u64) as u32;
        assert!(tck_ok >= 468, "{rule:?}: tCK {tck_ok} is below the 4266 grade");
        let mut b = bench(tck_ok);
        f(&mut b, *n);
        b.des(20);
        assert!(b.viol.is_empty(), "{rule:?} at tCK {tck_ok} ({} ps): {:#?}", tck_ok as u64 * *n as u64, b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
        let tck_bad = tck_ok - 1;
        assert!((tck_bad as u64) * (*n as u64) < *l, "{rule:?}: tCK {tck_bad} still meets the limit");
        let mut b = bench(tck_bad);
        f(&mut b, *n);
        b.des(20);
        assert_eq!(b.rules(), vec![*rule], "{rule:?} at tCK {tck_bad}: {:#?}", b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    }
}
