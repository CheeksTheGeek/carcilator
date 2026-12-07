// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! FEAT-HBM4: data bus inversion, parity, metadata, output drive.
use super::*;
use crate::common::extra::*;

/// DBIac of Figure 13 / §6.2.1: byte-wise, previous DQ and DBI state `prev`; returns (transmitted DQ, DBI nibble).
fn dbi_ref(beats: &[u32; 8], mut prev: (u32, u8)) -> Vec<(u32, u8)> {
    let mut out = vec![];
    for &b in beats {
        let (mut dq, mut dbi) = (0u32, 0u8);
        for j in 0..4 {
            let (cur, p) = ((b >> (8 * j)) & 0xff, (prev.0 >> (8 * j)) & 0xff);
            let toggles = (cur ^ p).count_ones();
            let was = (prev.1 >> j) & 1;
            if toggles > 4 || (toggles == 4 && was == 1) {
                dq |= (!cur & 0xff) << (8 * j);
                dbi |= 1 << j;
            } else {
                dq |= cur << (8 * j);
            }
        }
        out.push((dq, dbi));
        prev = (dq, dbi);
    }
    out
}

fn write_p(c: &mut Ctx, pc: u64, bank: u64, p: &WrP) -> u64 {
    c.act(2, pc, bank);
    let w = 2 + c.t.trcdwr;
    c.wr_p(w, pc, bank, p);
    w + 2 * (c.wl + 2) + c.t.twtrl + 4
}

#[test]
fn read_dbi_matches_the_algorithm_of_figure_13() {
    let data = [0x0000_0000, 0xffff_ffff, 0x0f0f_0f0f, 0x0f0f_0f0f, 0x00ff_00ff, 0x1234_5678, 0x8765_4321, 0xfefe_0101];
    let mut c = ctx_full(hbm4::Stack::G24H8, 6400, WL, RL, 0, 0x01);
    let r = write_p(&mut c, 0, 3, &WrP { data: Some(data), ..Default::default() });
    let r = even(r);
    let b1 = read_beats(&mut c, r, 0, 3);
    // a write-to-read turnaround resets the internal DBI state LOW (bus preconditioned LOW)
    let want = dbi_ref(&data, (0, 0));
    for k in 0..8 {
        assert_eq!((b1[k].dq, b1[k].dbi), want[k], "beat {k}");
    }
    // a second read continues from the last transmitted state
    let r2 = r + 2 * (c.rl + 24);
    let b2 = read_beats(&mut c, r2, 0, 3);
    let want2 = dbi_ref(&data, want[7]);
    for k in 0..8 {
        assert_eq!((b2[k].dq, b2[k].dbi), want2[k], "second read beat {k}");
    }
    assert!(c.h.viol.is_empty(), "{:?}", c.violations());
}

#[test]
fn write_dbi_stores_the_logical_data() {
    let stored = [0x1111_1111, 0xfefe_fefe, 0x0000_ffff, 0xdead_beef, 1, 2, 3, 4];
    let dbi = [0b0101u8, 0b1111, 0b0011, 0b1000, 0, 0b0110, 0b1001, 0b0001];
    let mut pins = [0u32; 8];
    for k in 0..8 {
        for j in 0..4 {
            let byte = (stored[k] >> (8 * j)) & 0xff;
            pins[k] |= (if (dbi[k] >> j) & 1 == 1 { !byte & 0xff } else { byte }) << (8 * j);
        }
    }
    let mut c = ctx_full(hbm4::Stack::G24H8, 6400, WL, RL, 0, 0x02);
    let r = write_p(&mut c, 0, 3, &WrP { data: Some(pins), dbi: Some(dbi), ..Default::default() });
    let b = read_beats(&mut c, even(r), 0, 3);
    for k in 0..8 {
        assert_eq!((b[k].dq, b[k].unk), (stored[k], 0), "beat {k}");
    }
    assert!(c.h.viol.is_empty(), "{:?}", c.violations());
}

#[test]
fn metadata_round_trips_when_enabled() {
    let ecc = [0u8, 1, 2, 3, 3, 2, 1, 0];
    let mut c = ctx();
    c.mrs(2, 9, 0x01); // MD
    let x = even(2 + c.t.tmod + 8);
    c.finish(x);
    c.b += x;
    let r = write_p(&mut c, 0, 3, &WrP { ecc: Some(ecc), ..Default::default() });
    let b = read_beats(&mut c, even(r), 0, 3);
    assert_eq!(b.iter().map(|x| x.ecc).collect::<Vec<_>>(), ecc.to_vec());
    assert!(c.h.viol.is_empty(), "{:?}", c.violations());
}

fn parity_bit(dq: u32, dbi: u8, ecc: u8) -> bool {
    (dq.count_ones() + dbi.count_ones() + ecc.count_ones()) % 2 == 1
}

#[test]
fn write_data_parity_error_raises_derr_and_is_a_detection() {
    for bad_beat in [None, Some(5usize)] {
        let mut c = ctx_full(hbm4::Stack::G24H8, 6400, WL, RL, 0, 0x20);
        let data = [1u32, 2, 3, 4, 5, 6, 7, 8];
        let mut dpar = [false; 8];
        for k in 0..8 {
            dpar[k] = parity_bit(data[k], 0, 0);
        }
        if let Some(k) = bad_beat {
            dpar[k] = !dpar[k];
        }
        c.h.keep_outs = true;
        c.act(2, 0, 3);
        let w = 2 + c.t.trcdwr;
        c.wr_p(w, 0, 3, &WrP { data: Some(data), dpar: Some(dpar), ..Default::default() });
        // DERR: one tCK pulse for the erroneous half of the burst, tPARDQ after the data cycle
        let cyc = (c.b + w) / 2;
        let t_cmd = c.h.edge(2 * cyc);
        let probe = t_cmd + (c.wl + c.t.tpardq / 2 + 1) * c.h.tck + c.h.tck / 2;
        c.h.at(probe, Chg::Arfu(false));
        c.finish(w + 120);
        let derr = c.h.out_at(probe).unwrap().derr.val & 1;
        match bad_beat {
            None => {
                assert_eq!(derr, 0);
                assert!(c.h.det.is_empty(), "{:?}", c.h.det);
            }
            Some(_) => {
                assert_eq!(derr, 1, "DERR[0] must pulse for the second half of the burst");
                assert!(c.h.det.iter().any(|v| v.rule == Rule::data_parity));
            }
        }
        assert!(c.h.viol.is_empty(), "{:?}", c.violations());
    }
}

#[test]
fn read_data_parity_is_even_over_data() {
    let mut c = ctx_full(hbm4::Stack::G24H8, 6400, WL, RL, 0, 0x10);
    let r = write_p(&mut c, 0, 3, &WrP::default());
    let b = read_beats(&mut c, even(r), 0, 3);
    for (k, x) in b.iter().enumerate() {
        assert_eq!(x.dpar, parity_bit(x.dq, 0, 0), "beat {k}");
    }
}

#[test]
fn ca_parity_error_raises_aerr_and_is_a_detection() {
    let mut c = ctx_full(hbm4::Stack::G24H8, 6400, WL, RL, 0, 0x40);
    c.h.det.clear();
    c.h.parity = true;
    c.h.keep_outs = true;
    c.act(4, 0, 3);
    c.finish(30);
    assert!(c.h.det.is_empty(), "a valid parity stream is silent: {:?}", c.h.det);
    let hc = c.b + 40;
    c.h.bad_par.push(hc);
    let probe = c.h.edge(hc) + (c.t.tparac / 2) * c.h.tck + c.h.tck / 2;
    c.h.at(probe, Chg::Arfu(false));
    c.finish(80);
    assert!(c.h.det.iter().any(|v| v.rule == Rule::ca_parity), "{:?}", c.h.det);
    assert_eq!(c.h.out_at(probe).unwrap().aerr.val & 1, 1, "AERR high tPARAC after the erroneous cycle");
    assert!(c.h.viol.iter().all(|v| v.rule != Rule::ca_parity));
}

#[test]
fn outputs_are_unknown_until_tinit6() {
    let mut h = H::new(cfg(hbm4::Stack::G24H8, 6400));
    let c = h.init();
    h.run_to_hc(2 * c);
    let o = h.dev.eval(h.now + 1000, &h.p);
    assert!(o.ctl_drv && o.aerr.unk == 0 && o.cattrip.unk == 0, "driven after RESET_n low >= tINIT6");
    let mut h2 = H::new(cfg(hbm4::Stack::G24H8, 6400));
    h2.at(0, Chg::Reset(false));
    h2.advance_to(50_000_000);
    let o2 = h2.dev.eval(50_000_000, &h2.p);
    assert!(!o2.ctl_drv && o2.aerr.unk != 0, "undefined before tINIT6 = 100 ns");
}
