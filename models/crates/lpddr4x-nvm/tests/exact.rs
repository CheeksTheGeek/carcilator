// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! EXACT-LP4NVM: picosecond-exact limits of the command-to-command rules. The command spacing is a whole number of clocks, so the
//! boundary is crossed by moving tCK itself: with the gap fixed at `n` clocks the limit `L` ps is met at tCK = ceil(L / n) and missed,
//! by exactly `n` ps in total, at tCK one picosecond less (every rule below has its nCK arm below `n`, so only the ps arm decides).
mod common;
use common::*;
use lpddr4x_nvm::{BlSupport, Bits, ReadProto, Rule};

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

// ---------------------------------------------------------------------------------------------------------------- ps-exact by stretched cycles
/// The gap of `n` clocks from the first edge of a command of `cycles` clocks, lengthened by `extra` ps spread over stretched cycles (the high
/// phase of a cycle is widened by at most 6 % of tCK, inside tCH(abs) 0.43 .. 0.57): elapsed = n x tCK + extra, to the picosecond.
fn gap_stretched(b: &mut Bench, n: u32, cycles: u32, extra: u64) {
    let tck = b.tck;
    let m = extra.div_ceil((tck * 6 / 100).max(1)) as u32;
    let normal = n - cycles - m;
    b.des(normal);
    for i in 0..m {
        let e = extra / m as u64 + u64::from((i as u64) < extra % m as u64);
        b.cycle_duty(false, 0, tck / 2 + e, tck - tck / 2);
    }
}

type BuildX = fn(&mut Bench, u32, u64);

fn x_rcd(b: &mut Bench, n: u32, x: u64) {
    b.act_plain(0, 5);
    gap_stretched(b, n, 4, x);
    b.rd(0, 5, 0);
}
fn x_rc(b: &mut Bench, n: u32, x: u64) {
    b.act_plain(0, 5);
    gap_stretched(b, n, 4, x);
    b.act_plain(0, 6);
}
fn x_mrw(b: &mut Bench, n: u32, x: u64) {
    b.mrw(32, 0x5A);
    gap_stretched(b, n, 4, x);
    b.mrw(32, 0x5A);
}
fn x_mrd(b: &mut Bench, n: u32, x: u64) {
    b.mrw(32, 0x5A);
    gap_stretched(b, n, 4, x);
    b.mrr(8);
}
fn x_zqlat(b: &mut Bench, n: u32, x: u64) {
    b.mpc(0b100_1111);
    b.idle(1_100_000);
    b.mpc(0b101_0001);
    gap_stretched(b, n, 2, x);
    b.mpc(0);
}
fn x_zqreset(b: &mut Bench, n: u32, x: u64) {
    b.mrw(10, 0x01);
    gap_stretched(b, n, 4, x);
    b.mpc(0);
}
fn x_zqcal(b: &mut Bench, n: u32, x: u64) {
    b.mpc(0b100_1111);
    gap_stretched(b, n, 2, x);
    b.mpc(0b101_0001);
}
fn x_vrcg(b: &mut Bench, n: u32, x: u64) {
    b.mrw(13, 0x08);
    gap_stretched(b, n, 4, x);
    b.mpc(0);
}

#[test]
fn ps_arm_limits_are_exact_to_one_picosecond_with_stretched_cycles() {
    // (rule, limit ps, clocks in the gap); tCK = floor(limit / n) and the rest of the limit is the stretch, so the elapsed time is the limit
    // exactly (clean) and the limit - 1 ps (exactly that rule)
    let cases: &[(Rule, u64, u32, BuildX)] = &[
        (Rule::tRCD, 30_000, 40, x_rcd),
        (Rule::tRC, 40_000, 50, x_rc),
        (Rule::tMRW, 10_000, 14, x_mrw),
        (Rule::tMRD, 14_000, 20, x_mrd),
        (Rule::tZQLAT, 30_000, 40, x_zqlat),
        (Rule::tZQRESET, 50_000, 64, x_zqreset),
        (Rule::tZQCAL, 1_000_000, 1000, x_zqcal),
        (Rule::tVRCG_ENABLE, 200_000, 200, x_vrcg),
    ];
    for (rule, l, n, f) in cases {
        let tck = (l / *n as u64) as u32 - 1;
        assert!(tck >= 468);
        let extra = l - tck as u64 * *n as u64;
        for (ok, extra) in [(true, extra), (false, extra - 1)] {
            let mut b = bench(tck);
            f(&mut b, *n, extra);
            b.des(20);
            if ok {
                assert!(b.viol.is_empty(), "{rule:?} at the limit: {:#?}", b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
            } else {
                assert_eq!(b.rules(), vec![*rule], "{rule:?} one ps short: {:#?}", b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------- more ps-exact limits
fn bench_proto(proto: ReadProto, bl: BlSupport, tck: u32) -> Bench {
    let mut c = cfg_for(proto, bl, 256, RATE, tck);
    c.msv.trcd_ns = 30;
    c.msv.trc_ns = 40;
    Bench::up(c)
}

fn x_vrcg_dis(b: &mut Bench, n: u32, x: u64) {
    b.mrw(13, 0x08);
    b.idle(400_000);
    b.mrw(13, 0x00);
    gap_stretched(b, n, 4, x);
    b.mpc(0);
}
fn x_vref(b: &mut Bench, v1: u8, n: u32, x: u64) {
    b.mrw(12, v1);
    gap_stretched(b, n, 4, x);
    b.mrw(12, 0x5D);
}
fn x_vref_short(b: &mut Bench, n: u32, x: u64) {
    x_vref(b, 0x5E, n, x);
}
fn x_vref_middle(b: &mut Bench, n: u32, x: u64) {
    x_vref(b, 0x5F, n, x);
}
fn x_vref_long(b: &mut Bench, n: u32, x: u64) {
    x_vref(b, 0x1D, n, x);
}
fn x_tfc(b: &mut Bench, other: u8, n: u32, x: u64) {
    b.mrw(13, 0x40);
    b.idle(100_000);
    b.mrw(12, other);
    b.idle(400_000);
    b.mrw(13, 0x00);
    b.idle(100_000);
    b.mrw(13, 0x80);
    gap_stretched(b, n, 4, x);
    b.mpc(0);
}
fn x_tfc_short(b: &mut Bench, n: u32, x: u64) {
    x_tfc(b, 0x5E, n, x);
}
fn x_tfc_middle(b: &mut Bench, n: u32, x: u64) {
    x_tfc(b, 0x5F, n, x);
}
fn x_tfc_long(b: &mut Bench, n: u32, x: u64) {
    x_tfc(b, 0x1D, n, x);
}

#[test]
fn settling_windows_are_exact_with_stretched_cycles() {
    let cases: &[(Rule, u64, u32, BuildX)] = &[
        (Rule::tVRCG_DISABLE, 100_000, 100, x_vrcg_dis),
        (Rule::VREF_time_Short, 100_000, 100, x_vref_short),
        (Rule::VREF_time_Middle, 200_000, 200, x_vref_middle),
        (Rule::VREF_time_Long, 250_000, 250, x_vref_long),
        (Rule::tFC_Short, 200_000, 200, x_tfc_short),
        (Rule::tFC_Middle, 200_000, 200, x_tfc_middle),
        (Rule::tFC_Long, 250_000, 250, x_tfc_long),
    ];
    run_x(cases);
}

fn run_x(cases: &[(Rule, u64, u32, BuildX)]) {
    for (rule, l, n, f) in cases {
        let tck = (l / *n as u64) as u32 - 1;
        let extra = l - tck as u64 * *n as u64;
        for (ok, extra) in [(true, extra), (false, extra - 1)] {
            let mut b = bench(tck);
            f(&mut b, *n, extra);
            b.des(20);
            if ok {
                assert!(b.viol.is_empty(), "{rule:?} at the limit: {:#?}", b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
            } else {
                assert_eq!(b.rules(), vec![*rule], "{rule:?} one ps short: {:#?}", b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
            }
        }
    }
}

#[test]
fn tsdo_is_exact_from_the_last_edge_of_the_mrw() {
    // elapsed from the last edge of MRW-2 (3 clocks after its first edge): 3 clocks fewer than the gap
    let (l, n) = (20_000u64, 20u32);
    let tck = (l / (n as u64 - 3)) as u32 - 1;
    let extra = l + 3 * tck as u64 - n as u64 * tck as u64;
    for (ok, extra) in [(true, extra), (false, extra - 1)] {
        let mut b = bench(tck);
        b.mrw(13, 0x02);
        gap_stretched(&mut b, n, 4, extra);
        b.mpc_dqcal();
        b.des(30);
        if ok {
            assert!(b.viol.is_empty(), "{:#?}", b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
        } else {
            assert_eq!(b.rules(), vec![Rule::tSDO]);
        }
    }
}

#[test]
fn tckfspe_is_exact() {
    let (l, n) = (7_500u64, 10u32);
    let tck = (l / n as u64) as u32 - 1;
    let extra = l - tck as u64 * n as u64;
    for (ok, extra) in [(true, extra), (false, extra - 1)] {
        let mut b = bench(tck);
        b.mrw(13, 0x80);
        gap_stretched(&mut b, n, 4, extra);
        b.des(1); // the last rise of the old clock
        b.set_period(tck as u64 * 5 / 4);
        b.des(8);
        b.idle(400_000);
        b.mpc(0);
        b.des(10);
        if ok {
            assert!(b.viol.is_empty(), "{:#?}", b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
        } else {
            assert_eq!(b.rules(), vec![Rule::tCKFSPE], "{:#?}", b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
        }
    }
}

fn dqs_idle(b: &mut Bench) {
    b.p.dqs_t = Bits::new(0, 0b10);
    b.p.dqs_c = Bits::new(1, 0b10);
    b.ev();
}

/// Command bus training entered, VREFCA set and settled: returns at a rise.
fn cbt_ready(tck: u32) -> Bench {
    let mut b = bench(tck);
    dqs_idle(&mut b);
    b.idle(50_000);
    b.mrw(13, 0x01);
    b.idle(60_000);
    b.quiet(3);
    let f = b.t + b.tck / 8;
    b.advance_to(f);
    b.cke_set(false);
    b.advance_to(f + 300_000);
    b.p.dq = Bits::new(0x1D, 0xFF80);
    b.ev();
    b.advance_to(f + 310_000);
    b.p.dqs_t = Bits::new(1, 0b10);
    b.p.dqs_c = Bits::new(0, 0b10);
    b.ev();
    b.advance_to(f + 700_000);
    b.quiet(1);
    b
}

#[test]
fn clock_validity_around_a_ca_capture_is_exact() {
    // (n - 2) tCK + extra = 7500 ps: the restart edge to the capture edge (tCKPRECS = 7.5 ns + 2 tCK) and the capture edge to the last good edge
    // (tCKPSTCS = 7.5 ns) are checked to the picosecond
    let n = 12u32;
    let tck = (7_500 / (n as u64 - 2)) as u32 - 1;
    let extra = 7_500 - (n as u64 - 2) * tck as u64;
    for (ok, extra) in [(true, extra), (false, extra - 1)] {
        let mut b = cbt_ready(tck);
        b.flush_half();
        b.wait_ps(100_000);
        b.cycle(false, 0);
        gap_stretched(&mut b, n, 1, extra);
        b.cycle(true, 0b10_1010);
        b.des(4);
        if ok {
            assert!(b.viol.is_empty(), "tCKPRECS at the limit: {:#?}", b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
        } else {
            assert_eq!(b.rules(), vec![Rule::tCKPRECS]);
        }
    }
    let n = 10u32;
    let tck = (7_500 / n as u64) as u32 - 1;
    let extra = 7_500 - n as u64 * tck as u64;
    for (ok, extra) in [(true, extra), (false, extra - 1)] {
        let mut b = cbt_ready(tck);
        b.cycle(true, 0b10_1010);
        gap_stretched(&mut b, n, 1, extra);
        b.des(1);
        b.wait_ps(100_000);
        b.des(8);
        if ok {
            assert!(b.viol.is_empty(), "tCKPSTCS at the limit: {:#?}", b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
        } else {
            assert_eq!(b.rules(), vec![Rule::tCKPSTCS]);
        }
    }
}

#[test]
fn clock_restart_window_is_exact() {
    // CK(change): 2 tCK + tXP after the first edge of a restarted clock
    let n = 12u32;
    let tck = (7_500 / (n as u64 - 2)) as u32 - 1;
    let extra = 7_500 - (n as u64 - 2) * tck as u64;
    for (ok, extra) in [(true, extra), (false, extra - 1)] {
        let mut b = bench(tck);
        b.idle(200_000);
        b.wait_ps(500_000);
        b.cycle(false, 0);
        gap_stretched(&mut b, n, 1, extra);
        b.mpc(0);
        b.des(10);
        if ok {
            assert!(b.viol.is_empty(), "{:#?}", b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
        } else {
            assert_eq!(b.rules(), vec![Rule::CK_change]);
        }
    }
}

#[test]
fn tck_abs_is_exact_at_the_grade_minimum() {
    let mut b = bench(468);
    b.set_period(468);
    b.des(8);
    assert!(b.viol.is_empty());
    let mut b = bench(468);
    b.set_period(467);
    b.des(8);
    assert_eq!(b.rules(), vec![Rule::tCK_abs]);
}

/// SPI duty: pulses of a WREN transaction, (high, low) of the first two clocks given.
fn spi_duty(h0: u64, l0: u64, h1: u64) -> Vec<Rule> {
    let mut b = bench(625);
    b.t += 1_000_000;
    let mut t = b.t;
    let ev = |b: &mut Bench, t: u64, f: &dyn Fn(&mut Bench)| {
        b.t = t;
        f(b);
        b.ev();
    };
    ev(&mut b, t, &|b| b.p.spi_cs_n = Bits::known(0));
    let bits = [0u32, 0, 0, 0, 0, 1, 1, 0];
    let pulses: Vec<(u64, u64)> = (0..8).map(|i| match i { 0 => (h0, l0), 1 => (h1, 100_000 - h1), _ => (50_000, 50_000) }).collect();
    t += 100_000;
    for (i, (h, l)) in pulses.iter().enumerate() {
        let bit = bits[i];
        ev(&mut b, t - 5_000, &|b| b.p.spi_dq = Bits::new(bit, 0xE));
        ev(&mut b, t, &|b| b.p.spi_ck = Bits::known(1));
        ev(&mut b, t + h, &|b| b.p.spi_ck = Bits::known(0));
        t += h + l;
    }
    ev(&mut b, t + 20_000, &|b| b.p.spi_cs_n = Bits::known(1));
    b.rules()
}

#[test]
fn spi_duty_is_exact_in_thousandths_of_a_percent() {
    // periods of 100 ns: the duty in thousandths of a percent is the pulse in ps / 100 ... compared against 45000 / 55000
    assert!(spi_duty(45_000, 55_000, 50_000).is_empty());
    assert_eq!(spi_duty(44_999, 55_001, 50_000), vec![Rule::tSPI_CKH]);
    assert!(spi_duty(55_000, 45_000, 50_000).is_empty());
    assert_eq!(spi_duty(55_003, 45_000, 50_000), vec![Rule::tSPI_CKH]);
    // low pulse against the period it starts (fall to fall)
    assert!(spi_duty(50_000, 45_000, 55_000).is_empty());
    assert_eq!(spi_duty(50_000, 44_999, 55_000), vec![Rule::tSPI_CKL]);
    assert!(spi_duty(50_000, 55_000, 45_000).is_empty());
    assert_eq!(spi_duty(50_000, 55_003, 45_000), vec![Rule::tSPI_CKL]);
}

#[test]
fn nvr_same_bank_spacing_is_exact() {
    // tRCN = max(8 nCK, MSV tRC): 40 ns
    let (l, n) = (40_000u64, 50u32);
    let tck = (l / n as u64) as u32 - 1;
    let extra = l - tck as u64 * n as u64;
    for (ok, extra) in [(true, extra), (false, extra - 1)] {
        let mut b = bench_proto(ReadProto::Nvr, BlSupport::Bl16, tck);
        b.nvr(1);
        gap_stretched(&mut b, n, 4, extra);
        b.nvr(2);
        b.des(10);
        if ok {
            assert!(b.viol.is_empty(), "{:#?}", b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
        } else {
            assert_eq!(b.rules(), vec![Rule::tRCN]);
        }
    }
}
