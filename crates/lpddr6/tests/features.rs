// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Functional behaviour of the model (data paths and training), at three data rates.
mod common;
use common::*;
use lpddr6::packet::{self, Beats, Side};
use lpddr6::{link_ecc, Bits, Cmd};

fn pay() -> [u8; 32] {
    let mut p = [0u8; 32];
    for (i, b) in p.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(29).wrapping_add(5);
    }
    p
}

/// Write `beats` to (bank, col) at R1 cycle `w` (the bank must be open) and read the column back at `r`; returns the 24 beats read.
fn write_read(t: &mut Tb, w: u64, r: u64, beats: &Beats) -> Beats {
    t.wr(w, 0, 3, false, false);
    let m = t.tm();
    let d = (w + 1 + m.lat.wl as u64) * t.tck;
    for (k, b) in beats.iter().enumerate() {
        t.dq_beat(d + k as u64 * t.ui, Bits::known(*b as u32));
    }
    t.rd(r, 0, 3, false, false);
    let rt = (r + 1 + m.lat.rl as u64) * t.tck;
    t.run_to(r + m.lat.rl as u64 + 40);
    assert!(t.viol.is_empty(), "{:?}", t.viol);
    let mut got = [0u16; 24];
    for (k, g) in got.iter_mut().enumerate() {
        let (v, oe) = t.reads.get(&((rt + k as u64 * t.ui) / t.ui)).copied().unwrap_or_else(|| panic!("read beat {k} not driven; first reads {:?} expected {} rl {}", t.reads.keys().take(3).collect::<Vec<_>>(), (rt + k as u64 * t.ui) / t.ui, m.lat.rl));
        assert_eq!(oe, 0xfff);
        *g = v.val as u16;
        if v.unk != 0 {
            *g = 0xdead;
        }
    }
    got
}

fn setup(tck: u32, band: u8, mrs: &[(u8, u8)]) -> (Tb, u64, u64) {
    let mut t = Tb::boot(tck, band, 16, Tb::opt());
    let mut b = (t.cur + 4) & !1;
    for (ma, op) in mrs {
        t.mrw(b, *ma, *op);
        b += 40;
    }
    t.run_to(b);
    let m = t.tm();
    let r = t.open_banks(b, &[0]);
    let w = r;
    let rd = (w + 1 + (m.lat.wl + 6 + m.twtr_l + 8) as u64 + 2) & !1;
    (t, w, rd)
}

#[test]
fn plain_roundtrip_and_uninit() {
    for (tck, band) in RATES {
        let (mut t, w, r) = setup(tck, band, &[]);
        let beats = packet::pack(&pay(), Side::default());
        let got = write_read(&mut t, w, r, &beats);
        assert_eq!(packet::unpack(&got).0, pay());
        assert!(t.viol.is_empty(), "{:?}", t.viol);
    }
}

#[test]
fn read_dbi_inverts_heavy_groups() {
    for (tck, band) in RATES {
        let (mut t, w, r) = setup(tck, band, &[(3, 0x01)]);
        let beats = packet::pack(&[0xff; 32], Side::default());
        let got = write_read(&mut t, w, r, &beats);
        let (wire, _, tail) = packet::unpack(&got);
        assert_eq!(tail, 0xffff, "all 16 groups inverted");
        assert_eq!(wire, [0u8; 32]);
        assert!(t.viol.is_empty(), "{:?}", t.viol);
    }
}

#[test]
fn system_meta_roundtrip() {
    for (tck, band) in RATES {
        let (mut t, w, r) = setup(tck, band, &[(92, 0x80)]);
        let beats = packet::pack(&pay(), Side { meta: Some(0x6BD2), tail: None });
        let got = write_read(&mut t, w, r, &beats);
        let (p, m, _) = packet::unpack(&got);
        assert_eq!((p, m), (pay(), 0x6BD2));
        assert!(t.viol.is_empty(), "{:?}", t.viol);
    }
}

#[test]
fn write_link_ecc_corrects_and_edc_drops() {
    for (tck, band) in RATES {
        for (mr23, corrects) in [(0x01u8, true), (0x02, false)] {
            let (mut t, w, r) = setup(tck, band, &[(92, 0x80), (23, mr23)]);
            let meta = 0x1357;
            let cb = link_ecc::check_bits(&pay(), meta);
            let mut bad = pay();
            bad[7] ^= 0x10; // single-bit error on the wire
            let beats = packet::pack(&bad, Side { meta: Some(meta), tail: Some(cb) });
            let got = write_read(&mut t, w, r, &beats);
            assert!(t.viol.is_empty(), "{:?}", t.viol);
            let (link, _) = t.dev.detected();
            assert_eq!(link, 2, "one detected link error per sub-channel (the bench drives both identically)");
            if corrects {
                assert_eq!(packet::unpack(&got).0, pay(), "ECC corrects the stored data");
                assert_ne!(t.dev.mode_registers(0).raw(97, 0) & 4, 0, "MR97 OP[2] corrected");
            } else {
                assert_ne!(t.dev.mode_registers(0).raw(97, 0) & 2, 0, "MR97 OP[1] fault");
                assert!(got.iter().all(|b| *b == 0xdead), "an EDC-rejected write leaves the column unknown");
            }
        }
    }
}

#[test]
fn rdc_pattern_and_mrr() {
    for (tck, band) in RATES {
        let mut t = Tb::boot(tck, band, 16, Tb::opt());
        let b = (t.cur + 4) & !1;
        t.mrw(b, 32, 0xA5);
        t.mrw(b + 40, 33, 0x0F);
        t.mrw(b + 80, 34, 0x81);
        t.mrw(b + 120, 31, 0x01); // invert DQ0
        let m = t.tm();
        t.rdc(b + 160);
        let rt = (b + 161 + m.lat.rl as u64) * t.tck;
        t.mrr(b + 160 + 2 * ((m.lat.rl as u64 + 12) / 2 + 4), 2);
        let mrr_t = (b + 160 + 2 * ((m.lat.rl as u64 + 12) / 2 + 4) + 1 + m.lat.rl as u64) * t.tck;
        t.run_to(b + 400);
        assert!(t.viol.is_empty(), "{:?}", t.viol);
        let pat = [0xA5u8, 0x0F, 0x81];
        for k in 0..24usize {
            let (v, _) = t.reads[&((rt + k as u64 * t.ui) / t.ui)];
            let bit = (pat[k / 8] >> (k % 8)) & 1;
            assert_eq!(v.val & 1, (bit ^ 1) as u32, "DQ0 beat {k} is inverted");
            assert_eq!((v.val >> 1) & 1, bit as u32, "DQ1 beat {k} is not");
        }
        let mr2 = t.dev.mode_registers(0).raw(2, 0) as u32;
        for k in 0..12u64 {
            let (v, _) = t.reads[&((mrr_t + k * t.ui) / t.ui)];
            assert_eq!(v.val & 0xff, mr2, "MRR data on DQ[7:0] over the first 12 UI");
        }
    }
}

#[test]
fn fifo_training_roundtrip() {
    for (tck, band) in RATES {
        let mut t = Tb::boot(tck, band, 16, Tb::opt());
        let b = (t.cur + 4) & !1;
        let m = t.tm();
        t.wff(b);
        let (_, _, _, mx) = lpddr6::config::bl_n(band as usize, false);
        let r = (b + 1 + (m.lat.wl + mx) as u64 + 16) & !1;
        t.rff(r);
        t.run_to(r + m.lat.rl as u64 + 40);
        assert!(t.viol.is_empty(), "{:?}", t.viol);
        let rt = (r + 1 + m.lat.rl as u64) * t.tck;
        for k in 0..24u64 {
            let (v, _) = t.reads[&((rt + k * t.ui) / t.ui)];
            assert_eq!(v.val, (0x5a5 ^ (k as u32 * 37)) & 0xfff, "beat {k}");
        }
    }
}

#[test]
fn bl48_uses_two_columns() {
    for (tck, band) in RATES {
        let mut t = Tb::boot(tck, band, 16, Tb::opt());
        let b = (t.cur + 4) & !1;
        let r = t.open_banks(b, &[0]);
        let m = t.tm();
        t.cmd(r, Cmd::Wr { long: true, ws: false, ap: false, col: 4, bank: 0, sc: 0, target: true });
        let d = (r + 1 + m.lat.wl as u64) * t.tck;
        t.wck_window(r + 1 + m.lat.wl as u64 - 2, r + 1 + m.lat.wl as u64 + 14);
        let (a, bq) = (pay(), {
            let mut q = pay();
            q.reverse();
            q
        });
        let mut all = packet::pack(&a, Side::default()).to_vec();
        all.extend(packet::pack(&bq, Side::default()));
        for (k, v) in all.iter().enumerate() {
            t.dq_beat(d + k as u64 * t.ui, Bits::known(*v as u32));
        }
        t.run_to(r + m.lat.wl as u64 + 40);
        assert!(t.viol.is_empty(), "{:?}", t.viol);
        let mem = t.dev.memory();
        let c0 = mem.read(lpddr6::memory::Addr { sc: 0, bank: 0, row: 0x10, col: 4 });
        let c1 = mem.read(lpddr6::memory::Addr { sc: 0, bank: 0, row: 0x10, col: 5 });
        assert_eq!((c0.data, c1.data), (a, bq));
    }
}
