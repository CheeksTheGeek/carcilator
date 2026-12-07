// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! FEAT-HBM4: behaviour of the device model at the pins: data round trips, DBI, parity, ECC, refresh bookkeeping, power states.

mod common;
use common::ctx::*;
use common::*;
use hbm4::{Bits, Rule, Severity};

#[path = "feat/data.rs"]
mod data;
#[path = "feat/refresh.rs"]
mod refresh;

/// What a READ at offset `o` drives: per beat (DQ value of the pseudo channel, unknown mask, DBI nibble, ECC pair, SEV pair).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Beat {
    dq: u32,
    unk: u32,
    dbi: u8,
    ecc: u8,
    sev: u8,
    dpar: bool,
}

fn read_beats(c: &mut Ctx, o: u64, pc: u64, bank: u64) -> Vec<Beat> {
    c.h.keep_outs = true;
    let cyc = (c.b + o) / 2;
    c.h.rd(cyc, pc, bank, 1, false);
    let ui = c.h.ui;
    let rl = c.rl;
    let t0 = c.h.edge(2 * cyc) + rl * c.h.tck;
    c.h.wdqs(pc as usize, t0 - 32 * ui, 48);
    for k in 0..8 {
        c.h.at(t0 + k * ui + ui / 2, Chg::Arfu(false));
    }
    c.finish(o + 2 * (rl + 20));
    (0..8)
        .map(|k| {
            let out = c.h.out_at(t0 + k * ui + ui / 2).expect("probe");
            let sh = 32 * pc as u32;
            Beat {
                dq: ((out.dq.val >> sh) & 0xffff_ffff) as u32,
                unk: ((out.dq.unk >> sh) & 0xffff_ffff) as u32,
                dbi: ((out.dbi.val >> (4 * pc)) & 0xf) as u8,
                ecc: ((out.ecc.val >> (2 * pc)) & 3) as u8,
                sev: ((out.sev.val >> (2 * pc)) & 3) as u8,
                dpar: (out.dpar.val >> pc) & 1 == 1,
            }
        })
        .collect()
}

/// Open bank (pc, bank) and write the eight test beats at column 1; returns the first offset where a command may follow.
fn write_word(c: &mut Ctx, pc: u64, bank: u64) -> u64 {
    c.act(2, pc, bank);
    let w = 2 + c.t.trcdwr;
    c.wr(w, pc, bank, false);
    w + 2 * (c.wl + 2) + c.t.twtrl + 4
}

#[test]
fn write_then_read_round_trip_on_both_pseudo_channels() {
    for pc in 0..2u64 {
        let mut c = ctx();
        let r = write_word(&mut c, pc, 3);
        let beats = read_beats(&mut c, even(r), pc, 3);
        assert!(c.h.viol.is_empty(), "{:?}", c.violations());
        for (k, b) in beats.iter().enumerate() {
            assert_eq!((b.dq, b.unk), (k as u32 + 1, 0), "PC{pc} beat {k}");
        }
    }
}

#[test]
fn unwritten_memory_reads_x() {
    let mut c = ctx();
    c.act(2, 0, 3);
    let r = even(2 + c.t.trcdrd);
    let beats = read_beats(&mut c, r, 0, 3);
    assert!(beats.iter().all(|b| b.unk == 0xffff_ffff), "{beats:?}");
}

#[test]
fn different_banks_rows_and_columns_do_not_alias() {
    let mut c = ctx();
    // two writes to different banks of PC0, read back both
    c.act(2, 0, 3);
    c.act(2 + c.t.trrds, 0, 8);
    let w = even(2 + c.t.trrds + c.t.trcdwr);
    c.wr(w, 0, 3, false);
    // second write: different data pattern through the raw harness helper
    c.h.wr((c.b + w + c.t.tccds) / 2, 0, 8, 1, false);
    c.h.write_data((c.b + w + c.t.tccds) / 2, 0, c.wl, [11, 12, 13, 14, 15, 16, 17, 18], None);
    let r = even(w + c.t.tccds + 2 * (c.wl + 2) + c.t.twtrl + 4);
    let b3 = read_beats(&mut c, r, 0, 3);
    let r2 = r + 2 * (c.rl + 20);
    let b8 = read_beats(&mut c, r2, 0, 8);
    assert!(c.h.viol.is_empty(), "{:?}", c.violations());
    assert_eq!(b3.iter().map(|b| b.dq).collect::<Vec<_>>(), (1..=8).collect::<Vec<_>>());
    assert_eq!(b8.iter().map(|b| b.dq).collect::<Vec<_>>(), (11..=18).collect::<Vec<_>>());
}

#[test]
fn ecc_severity_on_sev_pins_and_detection_counters() {
    // inject faults into the stored word: one bit -> CEs, two bits in one symbol -> CEm, bits in two symbols -> UE
    let cases = [(vec![5usize], Severity::Ces), (vec![5, 6], Severity::Cem), (vec![5, 40], Severity::Ue)];
    for (bits, want) in cases {
        let mut c = ctx_full(hbm4::Stack::G24H8, 6400, WL, RL, 0, 0);
        c.mrs(2, 9, 0x02); // SEVR
        let x = even(2 + c.t.tmod + 8);
        c.finish(x);
        c.b += x;
        let r = write_word(&mut c, 0, 3);
        let r = even(r + c.t.tmod);
        // backdoor: the word is in memory only after the write resolved; run to it first
        c.finish(r);
        c.h.dev.set_errcnt(1);
        for b in &bits {
            c.h.dev.memory_mut().inject((0, 3, 5, 1), *b);
        }
        let beats = read_beats(&mut c, r, 0, 3);
        let sev = beats[7].sev;
        let code = match want {
            Severity::Ne => 0,
            Severity::Ces => 1,
            Severity::Cem => 3,
            Severity::Ue => 2,
        };
        assert_eq!(sev, code, "bits {bits:?}: SEV beat 7 = {sev}");
        let det: Vec<Rule> = c.h.det.iter().map(|v| v.rule).collect();
        match want {
            Severity::Ue => assert!(det.contains(&Rule::ecc_uncorrectable), "{det:?}"),
            _ => assert!(det.contains(&Rule::ecc_correctable), "{det:?}"),
        }
        assert!(c.h.viol.is_empty(), "ECC events are detections, not violations: {:?}", c.violations());
        let _ = Bits::default();
    }
}
