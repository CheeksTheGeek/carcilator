// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device-level scenarios at the pins (KAT-GDDR7 device): data paths, CRC, poison and ECC reporting, NRZ, CA training echo, DQ map mode,
//! FIFO data training, Info Read, power state round trips, reset re-initialisation, the channel pair.
#![allow(clippy::needless_range_loop)]

use gddr7::bench::*;
use gddr7::ca::*;
use gddr7::pam3::*;
use gddr7::*;

fn up(twck: u32, extra: &[(u8, u16)]) -> (Bench, Lats) {
    let mut b = Bench::new(Config::new(twck, Density::Gb16).unwrap());
    let l = Bench::default_lats(b.dev.timings());
    b.bring_up(&l, extra);
    let v = b.take_violations();
    assert!(v.is_empty(), "{:?}", v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    (b, l)
}

fn data(seed: u32) -> [u32; 8] {
    std::array::from_fn(|i| seed.wrapping_mul(2654435761).rotate_left(i as u32 * 5) ^ (i as u32 * 0x01010101))
}

fn write(b: &mut Bench, l: &Lats, bank: u8, row: u32, col: u8, w: &Pam3Wire) -> i64 {
    let tm = b.dev.timings().clone();
    let c0 = b.cyc + 2;
    b.row(c0 + 1, RowCmd::Act { bank, row });
    let cw = c0 + 1 + tm.trcdwr + 2;
    b.col(cw, ColCmd::Wr { bank, col, ap: false });
    b.plan_pam3(cw + l.wl as i64, w);
    b.idle_to(cw + l.wl as i64 + 4);
    cw
}

fn read(b: &mut Bench, l: &Lats, bank: u8, col: u8, after: i64) -> Option<Rx> {
    let cr = after + 4;
    b.col(cr, ColCmd::Rd { bank, col, ap: false });
    b.idle_to(cr + (l.rl + l.dqerl) as i64 + 6);
    b.read_pam3(cr + l.rl as i64, l.dqerl as i64)
}

fn clean(b: &mut Bench) {
    let v = b.take_violations();
    assert!(v.is_empty(), "{:?}", v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
}

#[test]
fn pam3_read_crc_and_data_roundtrip_every_rate() {
    for twck in [143u32, 200, 250, 333, 500] {
        let (mut b, l) = up(twck, &[(0, 1 << 3)]);
        let d = data(twck);
        let w = encode_pam3(&d, Md::default(), false);
        let cw = write(&mut b, &l, 5, 0x77, 9, &w);
        let tm = b.dev.timings().clone();
        let rx = read(&mut b, &l, 5, 9, cw + l.wl as i64 + 2 + tm.twtrsb + 2).expect("driven");
        assert_eq!(rx.data, d, "tWCK {twck}");
        assert!(rx.crc_ok(), "read CRC (MR0 OP3) must match at tWCK {twck}");
        clean(&mut b);
    }
}

#[test]
fn poison_and_ecc_reporting() {
    // MR0: POISON (OP10) + SEVERITY (OP9)
    let (mut b, l) = up(250, &[(0, 1 << 9 | 1 << 10)]);
    let d = data(1);
    let w = encode_pam3(&d, Md { sev: false, psn: true }, false);
    let cw = write(&mut b, &l, 1, 3, 0, &w);
    let tm = b.dev.timings().clone();
    let t = cw + l.wl as i64 + 2 + tm.twtrsb + 2;
    let rx = read(&mut b, &l, 1, 0, t).unwrap();
    assert_eq!(rx.data, d);
    assert_eq!(rx.md, Some(Md { sev: false, psn: true }), "the poison flag comes back on the DQE symbol");
    // one flipped bit is corrected, two are reported uncorrectable (SEV)
    b.dev.memory_mut().inject(1, 3, 0, 1);
    let t = b.cyc;
    let rx = read(&mut b, &l, 1, 0, t).unwrap();
    assert_eq!(rx.data, d);
    assert_eq!(b.dev.take_events(), vec![Event::EccCorrected]);
    b.dev.memory_mut().inject(1, 3, 0, 1);
    let t = b.cyc;
    let rx = read(&mut b, &l, 1, 0, t).unwrap();
    assert_ne!(rx.data, d);
    assert!(rx.md.unwrap().sev, "uncorrectable data is flagged with the severity symbol");
    assert_eq!(b.dev.take_events(), vec![Event::EccUncorrectable]);
    clean(&mut b);
}

#[test]
fn uninitialised_and_absent_rows_read_unknown() {
    let (mut b, l) = up(250, &[]);
    let tm = b.dev.timings().clone();
    let c0 = b.cyc + 2;
    b.row(c0 + 1, RowCmd::Act { bank: 2, row: 9 });
    let rd = c0 + 1 + tm.trcdrd + 2;
    let rx = read(&mut b, &l, 2, 4, rd - 4).unwrap();
    assert!(!rx.data_ok, "a never-written burst is unknown on the wire");
    // a 12 Gb channel has no rows with both top row bits set (Table 2 note 3)
    let mut c = Config::new(250, Density::Gb12).unwrap();
    c.options.uninit = Uninit::Zero;
    let mut b = Bench::new(c);
    let l = Bench::default_lats(b.dev.timings());
    b.bring_up(&l, &[]);
    b.take_violations();
    let top = (1u32 << b.dev.config().density.row_bits()) - 1;
    assert!(!b.dev.config().density.row_exists(top));
    let c0 = b.cyc + 2;
    b.row(c0 + 1, RowCmd::Act { bank: 0, row: top });
    let rd = c0 + 1 + tm.trcdrd + 2;
    let rx = read(&mut b, &l, 0, 0, rd - 4).unwrap();
    assert!(!rx.data_ok, "reads from a row that does not exist carry no useful data");
}

#[test]
fn nrz_mode_write_read() {
    let mut b = Bench::new(Config::new(500, Density::Gb16).unwrap());
    let l = Bench::default_lats(b.dev.timings());
    b.bring_up(&l, &[]);
    // leave PAM3 (MR0 OP8 = 0): NRZ, 8 DQ + DQE, 32 beats
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 0, op: 0 });
    b.nop_frames(12);
    b.take_violations();
    let tm = b.dev.timings().clone();
    let c0 = b.cyc + 2;
    b.row(c0 + 1, RowCmd::Act { bank: 3, row: 5 });
    let cw = c0 + 1 + tm.trcdwr + 2;
    b.col(cw, ColCmd::Wr { bank: 3, col: 1, ap: false });
    let d = data(9);
    b.plan_nrz(cw + l.wl as i64, &encode_nrz(&d, Md::default(), false));
    b.idle_to(cw + l.wl as i64 + 6);
    let cr = cw + l.wl as i64 + 4 + tm.twtrsb + 4;
    b.col(cr, ColCmd::Rd { bank: 3, col: 1, ap: false });
    b.idle_to(cr + (l.rl + l.dqerl) as i64 + 10);
    let ui = b.read_ui(cr + l.rl as i64, 32, l.dqerl as i64);
    let mut got = [0u32; 8];
    for u in 0..32 {
        for p in 0..8 {
            if ui[u][p] == Some(Level::P1) {
                got[p] |= 1 << u;
            }
        }
    }
    assert_eq!(got, d);
    clean(&mut b);
}

#[test]
fn ca_training_echo_and_catx() {
    // after tINIT3 the device echoes CA[4:0] on DQ[9:0], even DQ = first phase of the pair (Table 56); DQE high selects cycles 0 / 1
    let mut b = Bench::new(Config::new(143, Density::Gb16).unwrap());
    b.power_to_rise();
    b.twck = 1000;
    b.advance(55_000);
    for _ in 0..407 {
        b.cycle([Level::P1; 5]);
    }
    assert_eq!(b.dev.state(), St::CaTrain);
    let pat = [[true, false, true, true, false], [false, true, true, false, true], [true; 5], [true; 5]];
    b.pins.dq[10] = Level::P1;
    for k in 0..2 {
        for c in 0..4 {
            b.pins.dq[10] = Level::P1;
            b.cycle(pat[c].map(Level::from_bit));
        }
        let _ = k;
    }
    for _ in 0..12 {
        b.cycle([Level::P1; 5]);
    }
    // the echo is static NRZ: CAk of cycle 0 on DQ2k, of cycle 1 on DQ2k+1
    let o = b.out;
    for k in 0..5 {
        assert_eq!(o.dq[2 * k], Level::from_bit(pat[0][k]), "DQ{} = CA{k} of cycle 0", 2 * k);
        assert_eq!(o.dq[2 * k + 1], Level::from_bit(pat[1][k]), "DQ{} = CA{k} of cycle 1", 2 * k + 1);
        assert_ne!(o.dq_oe >> (2 * k) & 1, 0);
    }
    assert!(b.take_violations().is_empty());
}

#[test]
fn dq_map_mode_drives_one_low_the_rest_high() {
    let (mut b, _) = up(250, &[(29, 0b1_0011)]);
    b.nop_frames(8);
    let o = b.out;
    for p in 0..10 {
        assert_eq!(o.dq[p], if p == 3 { Level::M1 } else { Level::P1 }, "DQ{p}");
        assert_ne!(o.dq_oe >> p & 1, 0);
    }
}

#[test]
fn fifo_data_training_ldff_rdtr_wrtr() {
    let (mut b, l) = up(250, &[]);
    let tm = b.dev.timings().clone();
    let c0 = b.cyc + 2;
    b.row(c0 + 1, RowCmd::Act { bank: 0, row: 1 });
    let mut c = c0 + 1 + tm.trcdtr + 4;
    // LDFF: 32 beat positions of 11 bits, burst 31 completes the entry
    let pat: Vec<u16> = (0..32).map(|i| ((i * 37 + 5) & 0x7ff) as u16).collect();
    for i in 0..32u8 {
        b.row(c, RowCmd::Ldff { b: i, d: pat[i as usize] });
        c += tm.tltltr + 1;
    }
    let cr = c + 2;
    b.col(cr, ColCmd::Rdtr);
    b.idle_to(cr + (l.rl + l.dqerl) as i64 + 6);
    let ui = b.read_ui(cr + l.rl as i64, 16, l.dqerl as i64);
    for u in 0..16 {
        for p in 0..11 {
            let code = ((pat[2 * u] >> p & 1) | ((pat[2 * u + 1] >> p & 1) << 1)) as u8;
            assert_eq!(ui[u][p], Some(Level::from_code2(code)), "pin {p} UI {u}");
        }
    }
    clean(&mut b);
    // WRTR writes a burst into the FIFO, RDTR reads it back (the FIFO pointers advance together)
    let w = encode_pam3(&data(3), Md::default(), false);
    let cw = b.cyc + 4;
    b.col(cw, ColCmd::Wrtr);
    b.plan_pam3(cw + l.wl as i64, &w);
    let cr2 = cw + l.wl as i64 + 2 + tm.twtr + 6;
    b.col(cr2, ColCmd::Rdtr);
    b.idle_to(cr2 + (l.rl + l.dqerl) as i64 + 6);
    let ui = b.read_ui(cr2 + l.rl as i64, 16, l.dqerl as i64);
    for u in 0..16 {
        for p in 0..11 {
            assert_eq!(ui[u][p], Some(w[p][u]), "pin {p} UI {u}");
        }
    }
}

#[test]
fn info_read_returns_fifo_depth() {
    let (mut b, l) = up(250, &[]);
    let c = b.cyc + 3;
    b.col(c, ColCmd::Ird { ira: 1 });
    b.idle_to(c + (l.rl + l.dqerl) as i64 + 6);
    let ui = b.read_ui(c + l.rl as i64, 16, l.dqerl as i64);
    let mut w = 0u16;
    for u in 0..16 {
        if ui[u][0] == Some(Level::P1) {
            w |= 1 << u;
        }
    }
    assert_eq!(w & 0xff, Device::FIFO_DEPTH as u16);
}

#[test]
fn power_down_self_refresh_and_reset_reinit() {
    let (mut b, l) = up(250, &[]);
    let tm = b.dev.timings().clone();
    let d = data(4);
    let w = encode_pam3(&d, Md::default(), false);
    let cw = write(&mut b, &l, 4, 4, 4, &w);
    // precharge, power down, self refresh, then read back (self refresh keeps the array)
    let tp = cw + l.wl as i64 + 2 + tm.twr + 4;
    b.row(tp, RowCmd::Preab);
    b.row(tp + tm.trp + 4, RowCmd::Pde);
    b.row(tp + tm.trp + 12, RowCmd::PdxSrx);
    let ts = tp + tm.trp + 12 + tm.txp + 4;
    b.row(ts, RowCmd::Sre { tr: false });
    b.row(ts + tm.tsr + 14, RowCmd::PdxSrx);
    let ta = ts + tm.tsr + 14 + tm.trfcab + 4;
    b.row(ta, RowCmd::Act { bank: 4, row: 4 });
    let rx = read(&mut b, &l, 4, 4, ta + tm.trcdrd + 4).unwrap();
    assert_eq!(rx.data, d);
    clean(&mut b);
    // a second reset: the device goes through the whole bring-up again and the array content is gone
    b.pins.reset_n = Some(false);
    b.eval();
    assert_eq!(b.dev.state(), St::Reset);
    assert!(b.dev.memory().is_empty());
}

#[test]
fn channels_are_independent() {
    let cfg = Config::new(250, Density::Gb16).unwrap();
    let mut chip = Chip::new(&cfg, 2);
    let mut pins = [PinsIn::default(), PinsIn::default()];
    for p in pins.iter_mut() {
        p.reset_n = Some(false);
        p.wck_t = Some(false);
        p.wck_c = Some(true);
        p.ca = [Level::P1; 5];
    }
    chip.eval(0, &pins);
    pins[0].reset_n = Some(true);
    chip.eval(100_000_000_000, &pins);
    assert_eq!(chip.channels[0].state(), St::Init);
    assert_eq!(chip.channels[1].state(), St::Reset);
}

#[test]
fn x_wck_and_reset_state_outputs_are_quiet() {
    let mut d = Device::new(Config::new(250, Density::Gb16).unwrap());
    let o = d.eval(0, &PinsIn::default());
    assert_eq!(o.dq_oe, 0);
    assert!(!o.err_oe);
}
