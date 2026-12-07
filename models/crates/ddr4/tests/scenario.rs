// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level scenarios: initialization, ACT/WR/RD/PRE at BL8/BC4/OTF for every width at 1600/2400/3200, bank-group
//! interleaving, auto precharge, refresh with postpone/pull-in, power-down, self refresh, DM/DBI, X propagation, and
//! the figure-checked anchors of features.md (Figs 98, 137, 141; RL examples).

mod common;
use common::*;
use ddr4::burst::read_order;
use ddr4::{BankState, Bits, Config, Density, Options, RankState, ReadDbiCl, Rule, Uninit, Width};
use std::collections::HashMap;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 as u32
    }
}

const BINS: [(&str, u32); 3] = [
    ("DDR4-1600K", 1250),
    ("DDR4-2400R", 833),
    ("DDR4-3200AA", 625),
];

/// Write bursts at several column groups and read them back from every start column, comparing against a model of
/// Table 37.
fn roundtrip(width: Width, bin: &str, tck: u32, s: MrSetup) {
    let mut h = Harness::fast_at(width, Density::Gb8, bin, tck);
    h.init(&s);
    let mask = (1u32 << width.dq_bits()) - 1;
    let nbg = width.bank_groups();
    let mut rng = Rng(0x1234_5678 ^ tck as u64);
    let modes: Vec<Option<bool>> = match s.bl {
        1 => vec![Some(false), Some(true)],
        _ => vec![None],
    };
    let mut model: HashMap<(u32, u32, u32, u32), u32> = HashMap::new();
    for (k, &bc4sel) in modes.iter().enumerate() {
        let bc4 = bc4sel == Some(true) || s.bl == 2;
        let n = if bc4 { 4 } else { 8 };
        let (bg, ba, row) = (k as u32 % nbg, 1 + k as u32, 0x155 + k as u32);
        let a = h.tick(Cmd::Act { bg, ba, row });
        h.until(a + h.dev.timings().core.trcd.nck as u64);
        for g in 0..4u32 {
            // Start columns: BL8 ignores the low bits; BC4 uses A2 for the half.
            let col = 8 * g + if bc4 { 4 * (g & 1) + 3 } else { 5 };
            let data: Vec<u32> = (0..n).map(|_| rng.next() & mask).collect();
            h.write(
                Cmd::Wr {
                    bg,
                    ba,
                    col,
                    ap: false,
                    bc4: bc4sel,
                },
                &data,
                &WriteOpts::default(),
            );
            let order = ddr4::burst::write_order(col & 7, bc4);
            for (i, d) in data.iter().enumerate() {
                model.insert((bg, ba, row, (col & !7) | order[i].unwrap()), *d);
            }
            h.des(10);
        }
        h.des(60);
        h.take_reads();
        for g in 0..4u32 {
            for start in [0u32, 1, 3, 4, 6, 7] {
                let col = 8 * g + start;
                h.tick(Cmd::Rd {
                    bg,
                    ba,
                    col,
                    ap: false,
                    bc4: bc4sel,
                });
                h.des(60);
                let got: Vec<Bits> = h.take_reads().iter().map(|x| x.1).collect();
                let want: Vec<Bits> = read_order(start, s.interleave, bc4)
                    .iter()
                    .flatten()
                    .map(|off| match model.get(&(bg, ba, row, 8 * g + off)) {
                        Some(v) => Bits::known(*v),
                        None => Bits::x(width.dq_bits()),
                    })
                    .collect();
                assert_eq!(
                    got,
                    want,
                    "{} {bin} bl{} il{} bc4 {bc4} col {col}\n{}",
                    width.name(),
                    s.bl,
                    s.interleave,
                    h.fmt_viol()
                );
            }
        }
        h.tick(Cmd::Pre { bg, ba });
        h.des(30);
    }
    h.assert_clean();
}

#[test]
fn read_write_every_width_grade_and_burst_mode() {
    for width in Width::ALL {
        for (bin, tck) in BINS {
            for bl in [0, 1, 2] {
                for interleave in [false, true] {
                    roundtrip(
                        width,
                        bin,
                        tck,
                        MrSetup {
                            bl,
                            interleave,
                            ..MrSetup::default()
                        },
                    );
                }
            }
        }
    }
}

#[test]
fn additive_latency_and_preambles() {
    roundtrip(
        Width::X8,
        "DDR4-2400R",
        833,
        MrSetup {
            al: 1,
            ..MrSetup::default()
        },
    );
    roundtrip(
        Width::X16,
        "DDR4-2400R",
        833,
        MrSetup {
            al: 2,
            rpre2: true,
            wpre2: true,
            ..MrSetup::default()
        },
    );
    roundtrip(
        Width::X4,
        "DDR4-3200AA",
        625,
        MrSetup {
            rpre2: true,
            wpre2: true,
            ..MrSetup::default()
        },
    );
}

/// Full power-up with the JESD79-4C waits (200 us RESET_n, 500 us to CKE).
#[test]
fn full_initialization_spec_waits() {
    let cfg = Config::new(Width::X16, Density::Gb16, "DDR4-1600K", 1250).unwrap();
    let mut h = Harness::new(cfg);
    assert_eq!(h.dev.rank_state(), RankState::PowerOn);
    h.init(&MrSetup::default());
    h.assert_clean();
    assert_eq!(h.dev.rank_state(), RankState::Idle);
    assert!(h.t > 700_000_000);
}

#[test]
fn init_state_progression() {
    let mut h = Harness::fast(Width::X8, Density::Gb4, "DDR4-2400R");
    h.at(0, |_| {});
    assert_eq!(h.dev.rank_state(), RankState::Reset);
    h.des(30);
    let t = h.t + 1;
    h.at(t, |p| p.reset_n = Bits::known(1));
    assert_eq!(h.dev.rank_state(), RankState::ResetReleased);
    h.des(30);
    h.cke = true;
    h.tick(Cmd::Des);
    assert_eq!(h.dev.rank_state(), RankState::Initialization);
    h.assert_clean();
}

/// Bank-group interleaving: four bank groups at tRRD_S, writes and reads at tCCD_S (seamless) and tCCD_L.
#[test]
fn bank_group_interleaving_tccd_s_and_l() {
    let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup {
        bl: 0,
        ..MrSetup::default()
    });
    let tm = h.dev.timings().clone();
    let (rrd_s, ccd_s, ccd_l) = (
        tm.t("tRRD_S").nck as u64,
        tm.t("tCCD_S").nck as u64,
        tm.t("tCCD_L").nck as u64,
    );
    let mut c = h.dev.cycle() + 1;
    for bg in 0..4 {
        h.at_cycle(c, Cmd::Act { bg, ba: 0, row: 7 });
        c += rrd_s;
    }
    c += tm.core.trcd.nck as u64;
    let data = |bg: u32, k: u32| {
        (0..8)
            .map(|i| (bg * 64 + k * 8 + i) & 0xff)
            .collect::<Vec<u32>>()
    };
    // tCCD_S across groups (seamless bus), then a second burst to each group at tCCD_L after its first.
    for k in 0..2 {
        for bg in 0..4 {
            h.until(c);
            h.write(
                Cmd::Wr {
                    bg,
                    ba: 0,
                    col: 8 * k,
                    ap: false,
                    bc4: None,
                },
                &data(bg, k),
                &WriteOpts::default(),
            );
            c += ccd_s;
        }
        c = c.max(h.dev.cycle() + ccd_l);
    }
    h.des(40);
    h.take_reads();
    let mut c = h.dev.cycle() + 1;
    for k in 0..2 {
        for bg in 0..4 {
            h.at_cycle(
                c,
                Cmd::Rd {
                    bg,
                    ba: 0,
                    col: 8 * k,
                    ap: false,
                    bc4: None,
                },
            );
            c += ccd_s;
        }
    }
    h.des(40);
    let r = h.take_reads();
    let got: Vec<u32> = r.iter().map(|x| x.1.val).collect();
    let want: Vec<u32> = (0..2)
        .flat_map(|k| (0..4).flat_map(move |bg| data(bg, k)))
        .collect();
    assert_eq!(
        got,
        want,
        "{:?}\n{}",
        r.iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(),
        h.fmt_viol()
    );
    // Seamless: 64 beats on 32 consecutive clocks.
    assert_eq!(
        r.last().unwrap().0 - r[0].0,
        31,
        "gapless read data at tCCD_S"
    );
    h.assert_clean();
    // Same bank group back-to-back at tCCD_L: clean.
    let c = h.tick(Cmd::Rd {
        bg: 2,
        ba: 0,
        col: 0,
        ap: false,
        bc4: None,
    });
    h.at_cycle(
        c + ccd_l,
        Cmd::Rd {
            bg: 2,
            ba: 0,
            col: 8,
            ap: false,
            bc4: None,
        },
    );
    h.des(30);
    h.assert_clean();
}

/// WRA / RDA: the next ACT at exactly tDAL / RTP + tRP is clean; bank states follow §3.1.
#[test]
fn auto_precharge() {
    let mut h = Harness::fast(Width::X16, Density::Gb4, "DDR4-2400R");
    h.init(&MrSetup {
        bl: 0,
        ..MrSetup::default()
    });
    let tm = h.dev.timings().clone();
    let lat = *h.dev.latency();
    let a = h.tick(Cmd::Act {
        bg: 1,
        ba: 3,
        row: 9,
    });
    assert_eq!(h.dev.bank_state(1, 3), BankState::Activating);
    h.until(a + tm.core.trcd.nck as u64 + 1);
    assert_eq!(h.dev.bank_state(1, 3), BankState::Active);
    let w = h.write(
        Cmd::Wr {
            bg: 1,
            ba: 3,
            col: 0,
            ap: true,
            bc4: None,
        },
        &[1, 2, 3, 4, 5, 6, 7, 8],
        &WriteOpts::default(),
    );
    assert_eq!(h.dev.bank_state(1, 3), BankState::AutoPrecharge);
    let tdal = tm.t_lat("tDAL(min)", &lat).nck as u64;
    let act = w + lat.wl() as u64 + 4 + tdal;
    h.until(act - 1);
    assert_eq!(h.dev.bank_state(1, 3), BankState::Precharging);
    h.at_cycle(
        act,
        Cmd::Act {
            bg: 1,
            ba: 3,
            row: 9,
        },
    );
    h.until(act + tm.core.trcd.nck as u64);
    h.take_reads();
    let r = h.tick(Cmd::Rd {
        bg: 1,
        ba: 3,
        col: 0,
        ap: true,
        bc4: None,
    });
    let begin = (r + lat.al as u64 + lat.rtp as u64).max(act + tm.core.tras.nck as u64);
    h.at_cycle(
        begin + tm.core.trp.nck as u64,
        Cmd::Act {
            bg: 1,
            ba: 3,
            row: 10,
        },
    );
    h.des(30);
    let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    assert_eq!(got, vec![1, 2, 3, 4, 5, 6, 7, 8]);
    h.assert_clean();
}

/// REF at tREFI; postponing 8 then catching up; pulling in 8 ahead.
#[test]
fn refresh_postpone_and_pull_in() {
    let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    let tm = h.dev.timings().clone();
    let trefi = (tm.t("tREFI1").ps as u64).div_ceil(h.tck);
    let trfc = tm.t("tRFC1(min)").nck as u64;
    let mut c = h.dev.cycle() + 1;
    for _ in 0..3 {
        h.at_cycle(c, Cmd::Ref { bg0: false });
        assert_eq!(h.dev.rank_state(), RankState::Refreshing);
        c += trefi;
    }
    h.assert_clean();
    // Postpone 8: nine tREFI without REF, then 9 REF at tRFC.
    let c0 = c + 8 * trefi - 10;
    let mut c = c0;
    for _ in 0..9 {
        h.at_cycle(c, Cmd::Ref { bg0: false });
        c += trfc;
    }
    h.assert_clean();
    // Pull in 8 extra (after the burst window), then 9 tREFI before the next.
    c += 2 * trefi;
    for _ in 0..8 {
        h.at_cycle(c, Cmd::Ref { bg0: false });
        c += trfc;
    }
    h.at_cycle(c + 9 * trefi, Cmd::Ref { bg0: false });
    h.assert_clean();
    // FGR fixed 2x: REF2x at tRFC2 / tREFI2.
    let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup {
        fgr: 1,
        ..MrSetup::default()
    });
    let trfc2 = tm.t("tRFC2(min)").nck as u64;
    let c = h.tick(Cmd::Ref { bg0: false });
    h.at_cycle(c + trfc2, Cmd::Ref { bg0: false });
    h.des(trfc2);
    h.assert_clean();
}

/// Active and precharge power-down entry/exit (§4.28).
#[test]
fn power_down() {
    let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    let tm = h.dev.timings().clone();
    let a = h.tick(Cmd::Act {
        bg: 0,
        ba: 0,
        row: 1,
    });
    h.until(a + tm.t("tACTPDEN").nck as u64);
    h.cke = false;
    let e = h.tick(Cmd::Des);
    assert_eq!(h.dev.rank_state(), RankState::ActivePowerDown);
    h.until(e + tm.t("tPD").nck as u64);
    h.cke = true;
    let x = h.tick(Cmd::Des);
    h.at_cycle(
        (x + tm.t("tXP").nck as u64).max(a + tm.core.tras.nck as u64),
        Cmd::Pre { bg: 0, ba: 0 },
    );
    let p = h.dev.cycle();
    h.until(p + (tm.t("tPRPDEN").nck as u64).max(tm.t("tCKE").nck as u64));
    h.cke = false;
    h.tick(Cmd::Des);
    assert_eq!(h.dev.rank_state(), RankState::PrechargePowerDown);
    h.des(50);
    h.cke = true;
    let x = h.tick(Cmd::Des);
    h.at_cycle(
        x + tm.t("tXP").nck as u64,
        Cmd::Act {
            bg: 0,
            ba: 0,
            row: 2,
        },
    );
    h.des(40);
    h.assert_clean();
}

/// Self refresh with the clock stopped (§4.27): data retained, extra REF after SRX, reads after tXSDLL.
#[test]
fn self_refresh_with_clock_stop() {
    let mut h = Harness::fast(Width::X16, Density::Gb8, "DDR4-3200AA");
    h.init(&MrSetup::default());
    let tm = h.dev.timings().clone();
    let a = h.tick(Cmd::Act {
        bg: 1,
        ba: 1,
        row: 3,
    });
    h.until(a + tm.core.trcd.nck as u64);
    let data: Vec<u32> = (0..8).map(|i| 0xa5a5 ^ i).collect();
    h.write(
        Cmd::Wr {
            bg: 1,
            ba: 1,
            col: 16,
            ap: true,
            bc4: None,
        },
        &data,
        &WriteOpts::default(),
    );
    h.des(80);
    h.cke = false;
    let e = h.tick(Cmd::Ref { bg0: false });
    assert_eq!(h.dev.rank_state(), RankState::SelfRefresh);
    h.des(tm.t("tCKSRE").nck as u64);
    h.stop_clock(2_000_000);
    h.des(tm.t("tCKSRX").nck as u64 + 1);
    h.cke = true;
    let x = h.tick(Cmd::Des);
    assert!(x > e);
    let r = h.at_cycle(x + tm.t("tXS").nck as u64, Cmd::Ref { bg0: false });
    h.until(r + tm.t("tRFC1(min)").nck as u64);
    h.until(x + tm.t("tXSDLL").nck as u64);
    let a = h.tick(Cmd::Act {
        bg: 1,
        ba: 1,
        row: 3,
    });
    h.until(a + tm.core.trcd.nck as u64);
    h.take_reads();
    h.tick(Cmd::Rd {
        bg: 1,
        ba: 1,
        col: 16,
        ap: false,
        bc4: None,
    });
    h.des(40);
    let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    assert_eq!(got, data);
    h.assert_clean();
}

/// DM masking, write DBI and read DBI on the pins (§4.11).
#[test]
fn data_mask_and_dbi() {
    // DM + read DBI, under both readings of the read-DBI CL (README "Resolved ambiguities" 2): either way the first
    // read data appears 19 clocks after RD at DDR4-2400R (CL 16 + tDBI 3 = the CL-with-DBI setting 19).
    for mode in [ReadDbiCl::ProgrammedDbiCl, ReadDbiCl::DeviceAddsTdbi] {
        let opts = Options {
            read_dbi_cl: mode,
            ..Options::fast_init(20_000, 20_000)
        };
        let mut h = Harness::new(
            Config::with_options(Width::X16, Density::Gb8, "DDR4-2400R", 833, opts).unwrap(),
        );
        h.init(&MrSetup {
            dm: true,
            read_dbi: true,
            ..MrSetup::default()
        });
        let lat = *h.dev.latency();
        match mode {
            ReadDbiCl::ProgrammedDbiCl => assert_eq!((lat.cl, lat.tdbi), (19, 0)),
            ReadDbiCl::DeviceAddsTdbi => assert_eq!((lat.cl, lat.tdbi), (16, 3)),
        }
        assert_eq!(lat.rl(), 19);
        let tm = h.dev.timings().clone();
        let a = h.tick(Cmd::Act {
            bg: 0,
            ba: 2,
            row: 4,
        });
        h.until(a + tm.core.trcd.nck as u64);
        let first: Vec<u32> = (0..8).map(|i| 0x0101 * i).collect();
        h.write(
            Cmd::Wr {
                bg: 0,
                ba: 2,
                col: 0,
                ap: false,
                bc4: None,
            },
            &first,
            &WriteOpts::default(),
        );
        h.des(30);
        let second: Vec<u32> = (0..8).map(|i| 0xff00 | i).collect();
        // Beat 1: upper lane masked; beat 2: lower lane masked; beat 3: both.
        let dm = vec![3, 1, 2, 0, 3, 3, 3, 3];
        h.write(
            Cmd::Wr {
                bg: 0,
                ba: 2,
                col: 0,
                ap: false,
                bc4: None,
            },
            &second,
            &WriteOpts {
                dm_n: Some(dm),
                ..WriteOpts::default()
            },
        );
        h.des(40);
        h.take_reads();
        let rd = h.tick(Cmd::Rd {
            bg: 0,
            ba: 2,
            col: 0,
            ap: false,
            bc4: None,
        });
        h.des(40);
        let r = h.take_reads();
        let want = [
            second[0],
            (first[1] & 0xff00) | (second[1] & 0xff),
            (second[2] & 0xff00) | (first[2] & 0xff),
            first[3],
            second[4],
            second[5],
            second[6],
            second[7],
        ];
        for (k, (cyc, dq, dbi)) in r.iter().enumerate() {
            let mut v = dq.val;
            for l in 0..2 {
                if dbi.val >> l & 1 == 0 {
                    v ^= 0xff << (8 * l);
                }
            }
            assert_eq!(v, want[k], "beat {k}");
            // After DBI no lane has more than four zeros.
            for l in 0..2 {
                assert!(8 - ((dq.val >> (8 * l)) & 0xff).count_ones() <= 4);
            }
            if k == 0 {
                assert_eq!(*cyc, rd + 19);
            }
        }
        h.assert_clean();
    }
    // The normal CL with read DBI is MR(CL) under the default reading.
    let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup {
        read_dbi: true,
        cl: Some(16),
        ..MrSetup::default()
    });
    assert_eq!(h.rules().into_iter().collect::<Vec<_>>(), vec![Rule::mr_cl]);
    // Write DBI: the controller sends inverted bytes with DBI_n low.
    let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup {
        write_dbi: true,
        ..MrSetup::default()
    });
    let a = h.tick(Cmd::Act {
        bg: 3,
        ba: 0,
        row: 1,
    });
    h.until(a + h.dev.timings().core.trcd.nck as u64);
    let data: Vec<u32> = (0..8).map(|i| 0x0f + i).collect();
    let sent: Vec<u32> = data.iter().map(|d| !d & 0xff).collect();
    h.write(
        Cmd::Wr {
            bg: 3,
            ba: 0,
            col: 8,
            ap: false,
            bc4: None,
        },
        &sent,
        &WriteOpts {
            dm_n: Some(vec![0; 8]),
            ..WriteOpts::default()
        },
    );
    h.des(40);
    h.take_reads();
    h.tick(Cmd::Rd {
        bg: 3,
        ba: 0,
        col: 8,
        ap: false,
        bc4: None,
    });
    h.des(40);
    let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    assert_eq!(got, data);
    h.assert_clean();
}

/// X propagation (DD4): uninitialised reads, X write beats, X addresses, timing-violating reads.
#[test]
fn x_propagation() {
    let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    let tm = h.dev.timings().clone();
    let a = h.tick(Cmd::Act {
        bg: 0,
        ba: 0,
        row: 0,
    });
    h.until(a + tm.core.trcd.nck as u64);
    h.take_reads();
    h.tick(Cmd::Rd {
        bg: 0,
        ba: 0,
        col: 0,
        ap: false,
        bc4: Some(false),
    });
    h.des(40);
    assert!(
        h.take_reads().iter().all(|x| x.1.unk == 0xff),
        "never-written cells read X"
    );
    // A write with one X beat stores X in that column only.
    let data: Vec<u32> = (0..8).collect();
    h.write(
        Cmd::Wr {
            bg: 0,
            ba: 0,
            col: 0,
            ap: false,
            bc4: Some(false),
        },
        &data,
        &WriteOpts {
            x_beat: Some(3),
            ..WriteOpts::default()
        },
    );
    h.des(40);
    assert_eq!(
        h.rules().into_iter().collect::<Vec<_>>(),
        vec![Rule::x_data]
    );
    h.clear();
    h.tick(Cmd::Rd {
        bg: 0,
        ba: 0,
        col: 0,
        ap: false,
        bc4: Some(false),
    });
    h.des(40);
    let r: Vec<Bits> = h.take_reads().iter().map(|x| x.1).collect();
    assert_eq!(r[3].unk, 0xff);
    assert!(
        r.iter()
            .enumerate()
            .all(|(i, b)| i == 3 || (b.unk == 0 && b.val == i as u32))
    );
    // An X column address on a read: reported, data X.
    h.tick_raw(
        Cmd::Rd {
            bg: 0,
            ba: 0,
            col: 0,
            ap: false,
            bc4: Some(false),
        },
        |p| p.a.unk |= 0x7,
    );
    h.des(40);
    assert!(h.rules().contains(&Rule::x_cmd));
    assert!(h.take_reads().iter().all(|x| x.1.unk == 0xff));
    h.clear();
    // A read violating tRCD returns X.
    let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    let a = h.tick(Cmd::Act {
        bg: 2,
        ba: 0,
        row: 5,
    });
    h.until(a + tm.core.trcd.nck as u64);
    h.write(
        Cmd::Wr {
            bg: 2,
            ba: 0,
            col: 0,
            ap: true,
            bc4: Some(false),
        },
        &data,
        &WriteOpts::default(),
    );
    h.des(80);
    let a = h.tick(Cmd::Act {
        bg: 2,
        ba: 0,
        row: 5,
    });
    h.take_reads();
    h.at_cycle(
        a + tm.core.trcd.nck as u64 - 1,
        Cmd::Rd {
            bg: 2,
            ba: 0,
            col: 0,
            ap: false,
            bc4: Some(false),
        },
    );
    h.des(40);
    assert_eq!(h.rules().into_iter().collect::<Vec<_>>(), vec![Rule::tRCD]);
    assert!(h.take_reads().iter().all(|x| x.1.unk == 0xff));
    // Uninitialised value options.
    for (u, want) in [
        (Uninit::Zero, Bits::known(0)),
        (Uninit::Pattern(0x5a), Bits::known(0x5a)),
    ] {
        let opts = Options {
            uninit: u,
            ..Options::fast_init(20_000, 20_000)
        };
        let mut h = Harness::new(
            Config::with_options(Width::X8, Density::Gb8, "DDR4-2400R", 833, opts).unwrap(),
        );
        h.init(&MrSetup::default());
        let a = h.tick(Cmd::Act {
            bg: 0,
            ba: 0,
            row: 0,
        });
        h.until(a + tm.core.trcd.nck as u64);
        h.take_reads();
        h.tick(Cmd::Rd {
            bg: 0,
            ba: 0,
            col: 0,
            ap: false,
            bc4: Some(false),
        });
        h.des(40);
        assert!(h.take_reads().iter().all(|x| x.1 == want));
    }
}

/// Backdoor load/dump (DD7).
#[test]
fn backdoor() {
    let mut h = Harness::fast(Width::X4, Density::Gb16, "DDR4-2400R");
    h.dev.memory_mut().backdoor_write(
        ddr4::Addr {
            bg: 3,
            ba: 2,
            row: 0x3ffff,
            col: 8,
        },
        &[1, 2, 3, 4, 5, 6, 7, 8],
    );
    h.init(&MrSetup::default());
    let tm = h.dev.timings().clone();
    let a = h.tick(Cmd::Act {
        bg: 3,
        ba: 2,
        row: 0x3ffff,
    });
    h.until(a + tm.core.trcd.nck as u64);
    h.take_reads();
    h.tick(Cmd::Rd {
        bg: 3,
        ba: 2,
        col: 8,
        ap: false,
        bc4: Some(false),
    });
    h.des(40);
    let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    assert_eq!(got, vec![1, 2, 3, 4, 5, 6, 7, 8]);
    let rows = h.dev.memory().rows();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].0, rows[0].1, rows[0].2), (3, 2, 0x3ffff));
    h.assert_clean();
}

/// Figure anchors from features.md (DDR4-1600, CL 11, CWL 9).
#[test]
fn figure_anchors() {
    let setup = MrSetup {
        cl: Some(11),
        cwl: Some(9),
        bl: 1,
        ..MrSetup::default()
    };
    let fresh = |s: &MrSetup| {
        let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-1600K");
        h.init(s);
        for bg in 0..4 {
            let a = h.tick(Cmd::Act { bg, ba: 0, row: 1 });
            h.des(4);
            let _ = a;
        }
        h.des(20);
        h
    };
    // Fig 98: READ T0 -> WRITE T8 (RL + BL/2 - WL + 2 = 11 + 4 - 9 + 2).
    for (gap, ok) in [(8, true), (7, false)] {
        let mut h = fresh(&setup);
        let r = h.tick(Cmd::Rd {
            bg: 0,
            ba: 0,
            col: 0,
            ap: false,
            bc4: Some(false),
        });
        h.until(r + gap);
        h.write(
            Cmd::Wr {
                bg: 1,
                ba: 0,
                col: 0,
                ap: false,
                bc4: Some(false),
            },
            &[0; 8],
            &WriteOpts::default(),
        );
        h.des(30);
        assert_eq!(
            h.rules().is_empty(),
            ok,
            "Fig 98 gap {gap}: {}",
            h.fmt_viol()
        );
        if !ok {
            assert!(h.rules().contains(&Rule::tRTW));
        }
    }
    // Fig 100: BC4 read -> write at T6.
    for (gap, ok) in [(6, true), (5, false)] {
        let mut h = fresh(&setup);
        let r = h.tick(Cmd::Rd {
            bg: 0,
            ba: 0,
            col: 0,
            ap: false,
            bc4: Some(true),
        });
        h.until(r + gap);
        h.write(
            Cmd::Wr {
                bg: 1,
                ba: 0,
                col: 0,
                ap: false,
                bc4: Some(true),
            },
            &[0; 4],
            &WriteOpts::default(),
        );
        h.des(30);
        assert_eq!(
            h.rules().is_empty(),
            ok,
            "Fig 100 gap {gap}: {}",
            h.fmt_viol()
        );
    }
    // Fig 137: WRITE T0 -> READ (other bank group) T15 = CWL + 4 + tWTR_S(2).
    for (gap, ok) in [(15, true), (14, false)] {
        let mut h = fresh(&setup);
        let w = h.write(
            Cmd::Wr {
                bg: 0,
                ba: 0,
                col: 0,
                ap: false,
                bc4: Some(false),
            },
            &[0; 8],
            &WriteOpts::default(),
        );
        h.at_cycle(
            w + gap,
            Cmd::Rd {
                bg: 1,
                ba: 0,
                col: 0,
                ap: false,
                bc4: Some(false),
            },
        );
        h.des(30);
        assert_eq!(
            h.rules().is_empty(),
            ok,
            "Fig 137 gap {gap}: {}",
            h.fmt_viol()
        );
        if !ok {
            assert_eq!(
                h.rules().into_iter().collect::<Vec<_>>(),
                vec![Rule::tWTR_S]
            );
        }
    }
    // Fig 141: BC4 fixed: WRITE T0 -> READ T13 = CWL + 2 + tWTR_S.
    for (gap, ok) in [(13, true), (12, false)] {
        let mut h = fresh(&MrSetup {
            bl: 2,
            ..setup.clone()
        });
        let w = h.write(
            Cmd::Wr {
                bg: 0,
                ba: 0,
                col: 0,
                ap: false,
                bc4: None,
            },
            &[0; 4],
            &WriteOpts::default(),
        );
        h.at_cycle(
            w + gap,
            Cmd::Rd {
                bg: 1,
                ba: 0,
                col: 0,
                ap: false,
                bc4: None,
            },
        );
        h.des(30);
        assert_eq!(
            h.rules().is_empty(),
            ok,
            "Fig 141 gap {gap}: {}",
            h.fmt_viol()
        );
    }
    // RL examples: CL 11 AL 0 -> 11; AL = CL-1 -> 21 (Fig 91); PL 4 -> 15 (Fig 118).
    for (al, pl, rl) in [(0, 0, 11), (1, 0, 21), (0, 1, 15)] {
        let mut h = fresh(&MrSetup {
            al,
            pl,
            ..setup.clone()
        });
        h.take_reads();
        let r = h.tick(Cmd::Rd {
            bg: 0,
            ba: 0,
            col: 0,
            ap: false,
            bc4: Some(false),
        });
        h.des(40);
        let beats = h.take_reads();
        assert_eq!(beats[0].0 - r, rl, "AL code {al} PL code {pl}");
        assert_eq!(h.dev.latency().rl(), rl as i64);
    }
}

/// Every scenario again under the stressed `eval` contract (split CK legs, repeated calls, output loopback).
#[test]
fn every_scenario_under_eval_stress() {
    set_stress(true);
    read_write_every_width_grade_and_burst_mode();
    additive_latency_and_preambles();
    init_state_progression();
    bank_group_interleaving_tccd_s_and_l();
    auto_precharge();
    refresh_postpone_and_pull_in();
    power_down();
    self_refresh_with_clock_stop();
    data_mask_and_dbi();
    x_propagation();
    backdoor();
    figure_anchors();
    set_stress(false);
}
