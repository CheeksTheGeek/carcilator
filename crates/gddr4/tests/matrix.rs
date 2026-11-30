// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Configuration matrix: every speed bin x every density / page option runs initialization and a write / read round trip at the extreme
//! row, column and bank addresses of the configuration with no violation; plus DLL-off clocks and 4-bank behaviour.
#![allow(clippy::needless_range_loop, clippy::too_many_arguments)]
mod common;
use common::*;
use gddr4::{Addr, Bits, Density, Geometry, Page, Rule};

const CONFIGS: [(Density, Page); 5] = [
    (Density::Mb256, Page::Kb2),
    (Density::Mb512, Page::Kb4),
    (Density::Mb512, Page::Kb2),
    (Density::Gb1, Page::Kb4),
    (Density::Gb1, Page::Kb2),
];

fn pat(seed: u32) -> [u32; 8] {
    let mut d = [0u32; 8];
    for (k, v) in d.iter_mut().enumerate() {
        *v = seed
            .wrapping_mul(0x9e37_79b1)
            .wrapping_add(k as u32 * 0x0101_0101)
            ^ (k as u32) << 24;
    }
    d
}

#[test]
fn matrix_init_and_roundtrip() {
    for (bin, tck) in [
        ("GDDR4-2000", 1000u32),
        ("GDDR4-2400", 833),
        ("GDDR4-2800", 714),
        ("GDDR4-3200", 625),
    ] {
        for (density, page) in CONFIGS {
            let g = Geometry::of(density, page);
            let m = modes_for(bin, tck);
            let mut b = Bench::new(cfg_with(density, page, bin, tck), 10_000);
            b.keep_log = true;
            let c = b.init(&m) + 2;
            assert!(
                b.viol.is_empty(),
                "{bin} {density:?} {page:?} init: {}",
                b.report()
            );
            let now = b.now;
            b.idle_write_pins(now);
            let t = tm(&b);
            let last_bank = g.banks - 1;
            let row = (1u32 << g.row_bits) - 1;
            let col = ((1u32 << g.col_bits) - 1) & !7;
            let mut cyc = c;
            let mut cases = Vec::new();
            for (i, (bank, r, cl)) in [
                (0u32, 0u32, 0u32),
                (last_bank, row, col),
                (1, row / 2, (col / 2) & !7),
            ]
            .into_iter()
            .enumerate()
            {
                let data = pat(1 + i as u32 + bank);
                b.act(cyc, bank as u8, r);
                let w = cyc + t.trcdwr as u64 + 2;
                b.write(w, bank as u8, cl, false, &data);
                let rd = w + (b.wl + 4 + t.twtr) as u64 + 2;
                b.rd(rd, bank as u8, cl, false);
                let p = (rd + (b.cl + 4 + 6) as u64).max(cyc + t.tras as u64 + 20);
                b.pre(p, bank as u8);
                cases.push((rd, data, bank, r, cl));
                cyc = p + t.trp as u64 + 4;
            }
            b.run_cycles(cyc + 4);
            assert!(
                b.viol.is_empty(),
                "{bin} {density:?} {page:?}: {}",
                b.report()
            );
            for (rd, data, bank, r, cl) in cases {
                for k in 0..8usize {
                    let o = b.out_edge(rd, 2 * b.cl as i64 + k as i64);
                    assert_eq!(
                        o.dq,
                        Bits::known(data[k]),
                        "{bin} {density:?} {page:?} bank {bank} row {r:#x} col {cl:#x} beat {k}"
                    );
                    assert_eq!(
                        b.dev.memory().read(Addr {
                            bank,
                            row: r,
                            col: cl + k as u32
                        }),
                        Bits::known(data[k])
                    );
                }
            }
        }
    }
}

#[test]
fn four_bank_device_has_no_tfaw_eight_bank_has() {
    let m = modes_for("GDDR4-3200", 625);
    let mut b = Bench::new(
        cfg_with(Density::Mb256, Page::Kb2, "GDDR4-3200", 625),
        10_000,
    );
    b.keep_log = false;
    let c = b.init(&m) + 2;
    let t = tm(&b);
    for i in 0..4u64 {
        b.act(c + i * t.trrd as u64, i as u8, 1);
    }
    b.run_cycles(c + 4 * t.trrd as u64);
    assert!(b.viol.is_empty(), "{}", b.report());
    // five ACTIVE commands tRRD apart on an eight-bank device: the fifth is a tFAW violation
    let mut b = Bench::new(cfg_with(Density::Gb1, Page::Kb2, "GDDR4-3200", 625), 10_000);
    b.keep_log = false;
    let c = b.init(&m) + 2;
    for i in 0..5u64 {
        b.act(c + i * t.trrd as u64, i as u8, 1);
    }
    b.run_cycles(c + 6 * t.trrd as u64);
    assert!(b.only(Rule::tFAW), "{}", b.report());
}

fn dll_off_init(tck: u32) -> Bench {
    let mut b = Bench::new(cfg("GDDR4-3200", tck), 100_000);
    b.keep_log = false;
    let (_, first) = b.power_up(2_000_000, 2_000_000, 10_000, 10_000, false, true);
    let t = b.dev.timings().clone();
    let mut c = first + 4;
    b.pre_all(c);
    c += 2 + t.trp as u64 + 2;
    let emr = gddr4::mr::emr_opcode(1, 2, false, false, false, false);
    for (reg, op) in [
        (0u8, gddr4::mr::mr_opcode(7, 3, 6, false)),
        (1, emr),
        (2, 0),
        (3, 0),
    ] {
        b.mrs(c, reg, op);
        c += 2 + t.tmrd as u64;
    }
    b.aref(c);
    c += 2 + t.trfc as u64 + 2;
    b.aref(c);
    c += 2 + t.trfc as u64 + 2;
    b.run_cycles(c + 10);
    b
}

#[test]
fn dll_off_clock_range() {
    // DLL off: 6..20 ns clocks, CL 7; the DLL-on range check does not apply
    for tck in [6000u32, 10_000, 20_000] {
        let b = dll_off_init(tck);
        assert!(b.viol.is_empty(), "tck {tck}: {}", b.report());
        assert!(!b.dev.dll_on());
        assert!(b.dev.init_done());
    }
    // below the floor / above the ceiling (+-90 ps of jitter): a period change at run time
    for (start, p, bad) in [
        (6000u32, 5910u64, false),
        (6000, 5909, true),
        (20_000, 20_090, false),
        (20_000, 20_091, true),
    ] {
        let mut b = dll_off_init(start);
        let c = b.dev.clock_period_ps();
        assert_eq!(c, start as u64);
        let n = (b.now - b.base) / b.tck + 2;
        b.run_cycles(n);
        b.set_period(p);
        b.run_cycles(n + 8);
        assert_eq!(b.has(Rule::tCK), bad, "{start} -> {p}: {}", b.report());
        if !bad {
            assert!(b.viol.is_empty(), "{}", b.report());
        }
    }
    // the configuration itself rejects a clock outside both ranges
    assert!(gddr4::Config::new(Density::Gb1, Page::Kb2, "GDDR4-3200", 5800).is_err());
}
