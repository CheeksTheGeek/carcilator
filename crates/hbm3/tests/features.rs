// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Feature scenarios of the HBM3 channel model: data rates, DBI, ECC and severity reporting, ECS, read data parity, WDQS-to-CK
//! training, temperature reporting, refresh streams, pseudo-channel independence.
#![allow(clippy::field_reassign_with_default)]
#[macro_use]
mod common;
use common::*;
use hbm3::generated::RATES;
use hbm3::memory::Fault;
use hbm3::{Bits, Config, Rule};

fn setup_rw(b: &mut Bench, pc: u8, col: u8, w: &WData, ecc_off: bool) -> (u64, u64) {
    let _ = ecc_off;
    let bk = bank(pc, 0, 3);
    let a = b.cur;
    b.act(a, bk, 5);
    let hw = a + 2 + lim(b, hbm3::Rule::tRCDWR);
    b.wr(hw, bk, col, false);
    b.write_data(pc as usize, hw, w);
    let hr = hw + 120;
    b.rd(hr, bk, col, false);
    let anchor = b.read_strobe(pc as usize, hr, 0, b.ch.mode_registers().rpar());
    fin(b, hr + 100);
    (hr, anchor)
}

#[test]
fn write_read_at_every_data_rate() {
    for r in RATES {
        let tck = r.tck_min_ps.div_ceil(4) * 4;
        let c = Config::new(r.gbps_x10, tck, 16, 8).unwrap();
        let mut b = Bench::new(c);
        b.mr.wr = (14_000u32.div_ceil(tck) + 1) as u8;
        b.mr.ras = (30_000u32.div_ceil(tck) + 1) as u8;
        b.init();
        let w = WData::pattern(r.gbps_x10);
        let (_, anchor) = setup_rw(&mut b, 0, 9, &w, false);
        b.assert_clean();
        for k in 0..8 {
            let u = b.read_ui(0, anchor, k);
            assert!(u.oe);
            assert_eq!(u.dq, w.dq[k], "rate {} UI {k}", r.gbps_x10);
        }
    }
}

#[test]
fn pseudo_channels_are_independent() {
    let mut b = rdy();
    let w0 = WData::pattern(1);
    let w1 = WData::pattern(2);
    let a = b.cur;
    let (k0, k1) = (bank(0, 0, 3), bank(1, 0, 3));
    b.act(a, k0, 5);
    b.act(a + 8, k1, 5);
    let hw = a + 40;
    b.wr(hw, k0, 2, false);
    b.write_data(0, hw, &w0);
    b.wr(hw + 6, k1, 2, false);
    b.write_data(1, hw + 6, &w1);
    let hr = hw + 140;
    b.rd(hr, k0, 2, false);
    let a0 = b.read_strobe(0, hr, 0, false);
    b.rd(hr + 8, k1, 2, false);
    let a1 = b.read_strobe(1, hr + 8, 0, false);
    fin(&mut b, hr + 100);
    b.assert_clean();
    for k in 0..8 {
        assert_eq!(b.read_ui(0, a0, k).dq, w0.dq[k]);
        assert_eq!(b.read_ui(1, a1, k).dq, w1.dq[k]);
    }
}

#[test]
fn unwritten_cells_read_unknown() {
    let mut b = rdy();
    let bk = bank(0, 0, 1);
    let a = b.cur;
    b.act(a, bk, 1);
    let hr = a + 60;
    b.rd(hr, bk, 0, false);
    let anchor = b.read_strobe(0, hr, 0, false);
    fin(&mut b, hr + 100);
    for k in 0..8 {
        assert_eq!(b.read_ui(0, anchor, k).dqx, u32::MAX);
    }
}

#[test]
fn write_dbi_inverts_marked_bytes() {
    let mut b = Bench::new(cfg_default());
    b.mr.mr0 |= 0b10;
    b.init();
    let mut w = WData::pattern(5);
    w.wdbi = true;
    for k in 0..8 {
        w.dbi[k] = (k as u8 * 3) & 0xf;
    }
    let (_, anchor) = setup_rw(&mut b, 0, 1, &w, false);
    b.assert_clean();
    for k in 0..8 {
        let mut want = w.dq[k];
        for byte in 0..4 {
            if w.dbi[k] >> byte & 1 == 1 {
                want ^= 0xff << (8 * byte);
            }
        }
        assert_eq!(b.read_ui(0, anchor, k).dq, want, "UI {k}");
    }
}

#[test]
fn read_dbi_follows_table29() {
    let mut b = Bench::new(cfg_default());
    b.mr.mr0 |= 0b01;
    b.init();
    let mut w = WData::pattern(9);
    w.dq = [0xffff_ffff, 0, 0xff00_ff00, 0x0f0f_0f0f, 0xffff_0000, 0x1234_5678, 0xffff_ffff, 0];
    let (_, anchor) = setup_rw(&mut b, 0, 1, &w, false);
    b.assert_clean();
    let (mut prev, mut pd) = (0u32, 0u8);
    for k in 0..8 {
        let u = b.read_ui(0, anchor, k);
        assert!(u.dbi_oe);
        let mut tx = 0u32;
        let mut dbi = 0u8;
        for byte in 0..4 {
            let raw = (w.dq[k] >> (8 * byte)) as u8;
            let (t, inv) = hbm3::datapath::DataPath::dbi_byte((prev >> (8 * byte)) as u8, pd >> byte & 1 == 1, raw);
            tx |= (t as u32) << (8 * byte);
            dbi |= (inv as u8) << byte;
        }
        assert_eq!((u.dq, u.dbi), (tx, dbi), "UI {k}");
        (prev, pd) = (tx, dbi);
    }
}

fn ecc_bench(th: u32) -> Bench {
    let mut o = hbm3::Options::default();
    o.err_th = th;
    let mut b = Bench::new(Config::with_options(64, 628, 16, 8, o).unwrap());
    b.mr.mr9 = 0b011; // MD and SEVR
    b.init();
    b
}

fn sev_of(b: &Bench, anchor: u64) -> Vec<u8> {
    (0..8).map(|k| b.read_ui(0, anchor, k).sev).collect()
}

#[test]
fn ecc_severity_on_sev_pins() {
    let cases: [(Fault, u8, bool); 4] = [
        (Fault::default(), 0b00, true),
        (Fault { d: [1 << 3, 0, 0, 0], m: 0 }, 0b01, true),
        (Fault { d: [0b101, 0, 0, 0], m: 0 }, 0b11, true),
        (Fault { d: [1, 1 << 40, 0, 0], m: 0 }, 0b10, false),
    ];
    for (f, sev, corrected) in cases {
        let mut b = ecc_bench(0);
        let mut w = WData::pattern(11);
        w.md = true;
        for k in 0..8 {
            w.ecc[k] = (k as u8) & 3;
        }
        let bk = bank(0, 0, 3);
        let a = b.cur;
        b.act(a, bk, 5);
        let hw = a + 34;
        b.wr(hw, bk, 4, false);
        b.write_data(0, hw, &w);
        b.run_to(hw + 80);
        b.flush();
        b.ch.memory_mut().set_fault((0, bk.index() as u16, 5, 4), f);
        let hr = hw + 120;
        b.rd(hr, bk, 4, false);
        let anchor = b.read_strobe(0, hr, 0, false);
        fin(&mut b, hr + 100);
        b.assert_clean();
        let s = sev_of(&b, anchor);
        assert_eq!(&s[..4], &[0, 0, 0, 0], "SEV only reports in UI 4-7");
        assert!(s[4..].iter().all(|x| *x == sev), "{s:?} want {sev:#04b}");
        for k in 0..8 {
            let u = b.read_ui(0, anchor, k);
            assert_eq!(u.ecc, w.ecc[k] & 3);
            if corrected {
                assert_eq!(u.dq, w.dq[k], "corrected data UI {k}");
            }
        }
        if !corrected {
            assert!((0..8).any(|k| b.read_ui(0, anchor, k).dq != w.dq[k]), "UE passes the error through");
        }
    }
}

#[test]
fn single_bit_errors_below_errth_are_not_reported() {
    let mut b = ecc_bench(1);
    let mut w = WData::pattern(12);
    w.md = true;
    let bk = bank(0, 0, 3);
    let a = b.cur;
    b.act(a, bk, 5);
    b.wr(a + 34, bk, 4, false);
    b.write_data(0, a + 34, &w);
    b.run_to(a + 120);
    b.flush();
    b.ch.memory_mut().set_fault((0, bk.index() as u16, 5, 4), Fault { d: [2, 0, 0, 0], m: 0 });
    let mut anchors = vec![];
    for i in 0..2u64 {
        let hr = a + 140 + i * 40;
        b.rd(hr, bk, 4, false);
        anchors.push(b.read_strobe(0, hr, 0, false));
    }
    b.run_to(a + 300);
    b.flush();
    let sevs: Vec<u8> = anchors.iter().map(|an| sev_of(&b, *an)[7]).collect();
    b.assert_clean();
    assert_eq!(sevs, vec![0b00, 0b01], "ERRCNT must exceed ERRTH before CEs is reported");
}

#[test]
fn ecs_scrubs_during_refab_and_logs() {
    let mut b = Bench::new(cfg_default());
    b.mr.mr9 = 0b0001_0011; // ECSREF, MD, SEVR
    b.init();
    let bk = bank(0, 0, 3);
    let a = b.cur;
    b.act(a, bk, 5);
    b.wr(a + 34, bk, 4, false);
    b.write_data(0, a + 34, &WData::pattern(4));
    b.pre(a + 34 + 80, bk);
    b.run_to(a + 34 + 100);
    b.flush();
    let addr = (0, bk.index() as u16, 5, 4);
    b.ch.memory_mut().set_fault(addr, Fault { d: [0, 0, 1 << 20, 0], m: 0 });
    assert!(!b.ch.memory().fault(addr).is_none());
    let r = a + 34 + 160;
    b.refab(r, 0);
    fin(&mut b, r + 40);
    assert!(b.ch.memory().fault(addr).is_none(), "ECS corrected and wrote back the codeword");
    assert_eq!(b.ch.ecs_log().ces, 1);
    assert!(b.ch.ecs_log().worst.is_some());
    b.assert_clean();
}

#[test]
fn read_data_parity_is_even_over_all_covered_pins() {
    let mut b = Bench::new(cfg_default());
    b.mr.mr0 |= 0b1_0001; // RPAR and RDBI
    b.mr.pl = 2;
    b.init();
    let w = WData::pattern(21);
    let (_, anchor) = setup_rw(&mut b, 0, 1, &w, false);
    b.assert_clean();
    for k in 0..8 {
        let u = b.read_ui(0, anchor, k);
        let o = b.out_at(anchor + (8 + 8 + k as u64) * b.ui);
        assert!(o.dpar_oe & 1 == 1, "DPAR driven PL clocks after the data (UI {k})");
        let ones = u.dq.count_ones() + (u.dbi & 0xf).count_ones() + (o.dpar.val & 1) as u32;
        assert_eq!(ones % 2, 0, "even parity UI {k}");
    }
}

#[test]
fn wdqs_to_ck_training_shows_the_divided_phase() {
    let mut b = Bench::new(cfg_default());
    b.mr.mr8 = 0b1000;
    b.init();
    let a = b.cur;
    let te = b.edge(a);
    // one WDQS rising edge before the CK rising edge at `a`: the WDQS/2 phase flips to 1
    let t2 = b.edge(a + 2);
    b.wdqs_toggle(0, te - 200, true);
    b.wdqs_toggle(0, te - 100, false);
    b.wdqs_toggle(0, t2 - 200, true);
    b.wdqs_toggle(0, t2 - 100, false);
    b.run_to(a + 1);
    assert_eq!(b.out_at(te + 10).derr.val & 1, 1);
    fin(&mut b, a + 6);
    assert_eq!(b.out_at(t2 + 10).derr.val & 1, 0);
    b.assert_clean();
}

#[test]
fn temperature_reporting_and_cattrip() {
    let mut b = rdy();
    assert_eq!(b.ch.temp_code(), 0b00);
    b.ch.set_temperature_c(90);
    assert_eq!(b.ch.temp_code(), 0b01);
    b.ch.set_temperature_c(100);
    assert_eq!(b.ch.temp_code(), 0b11);
    let a = b.cur;
    fin(&mut b, a + 4);
    let o = b.out_at(b.now);
    assert_eq!(o.temp.val, 0b11);
    assert_eq!(o.cattrip.val, 0);
    b.ch.set_temperature_c(125);
    b.ch.set_temperature_c(30);
    fin(&mut b, a + 8);
    let o = b.out_at(b.now);
    assert_eq!(o.cattrip.val, 1, "CATTRIP is sticky");
}

#[test]
fn refab_stream_over_many_trefi_is_clean() {
    let mut b = rdy();
    let a = b.cur;
    let step = 12_420u64; // one tREFI in half cycles
    for i in 0..20u64 {
        b.refab(a + i * step, 0);
        b.refab(a + i * step + 2, 1);
    }
    fin(&mut b, a + 20 * step + 10);
    b.assert_clean();
}

#[test]
fn refpb_stream_covers_all_banks_each_period() {
    let mut b = rdy();
    let a = b.cur;
    let gap = 60u64;
    // 32 banks per pseudo channel (two SIDs), a full set every 3000 hc, repeated until beyond 9 x tREFI would be exceeded without it
    let sets = 70u64;
    let per_set = 32 * gap + 40;
    for s in 0..sets {
        for i in 0..32u64 {
            let (sid, ba) = ((i / 16) as u8, (i % 16) as u8);
            b.refpb(a + s * per_set + i * gap, bank(0, sid, ba));
        }
    }
    // pseudo channel 1 uses REFab so only PC0 is in the per-bank regime
    for i in 0..12u64 {
        b.refab(a + i * 12_420 + 14, 1);
    }
    let end = a + sets * per_set;
    fin(&mut b, end);
    b.assert_clean();
    assert!(end - a > 9 * 12_420, "the run outlasts the 9 x tREFI limit");
}

#[test]
fn reset_clears_state_but_keeps_array() {
    let mut b = rdy();
    let bk = bank(0, 0, 3);
    let a = b.cur;
    b.act(a, bk, 5);
    b.wr(a + 34, bk, 4, false);
    b.write_data(0, a + 34, &WData::pattern(33));
    fin(&mut b, a + 100);
    b.assert_clean();
    assert_eq!(b.ch.bank(bk).state, hbm3::BankState::Active);
    let n = b.ch.memory().len();
    let mut kn = InitKnobs::default();
    kn.again = true;
    kn.reset_low_ps = 2_000_000;
    kn.ck_static_ps = 2_000_000;
    b.init_with(&kn);
    assert_eq!(b.ch.bank(bk).state, hbm3::BankState::Idle);
    assert_eq!(b.ch.memory().len(), n);
    assert!(!b.has(Rule::tPW_RESET));
}

#[test]
fn bits_are_four_state() {
    let x = Bits::x(4);
    assert_eq!(x.level(), None);
    assert_eq!(Bits::bit(true).level(), Some(true));
}

#[test]
fn seamless_writes_with_parity_sample_data_and_parity_of_both_bursts() {
    // PL 2: the DPAR bits of the first burst share strobe edges with the data of the second one
    let mut b = Bench::new(cfg_default());
    b.mr.pl = 2;
    b.mr.mr0 |= 0x20;
    b.init();
    let a = b.cur;
    let (k0, k1) = (bank(0, 0, 3), bank(0, 0, 4));
    b.act(a, k0, 5);
    b.act(a + 8, k1, 5);
    let h = a + 70;
    let (w0, w1) = (WData::pattern(41), WData::pattern(42));
    let mut w0p = w0.clone();
    w0p.parity = Some(0);
    let mut w1p = w1.clone();
    w1p.parity = Some(0);
    b.wr(h, k0, 1, false);
    b.write_data(0, h, &w0p);
    let g = lim(&b, hbm3::Rule::tCCDS);
    b.wr(h + g, k1, 2, false);
    b.write_data(0, h + g, &w1p);
    let hr = h + 160;
    b.rd(hr, k0, 1, false);
    let an0 = b.read_strobe(0, hr, 0, false);
    b.rd(hr + 20, k1, 2, false);
    let an1 = b.read_strobe(0, hr + 20, 0, false);
    fin(&mut b, hr + 140);
    b.assert_clean();
    for k in 0..8 {
        assert_eq!(b.read_ui(0, an0, k).dq, w0.dq[k]);
        assert_eq!(b.read_ui(0, an1, k).dq, w1.dq[k]);
    }
}
