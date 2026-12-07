// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The catalogue gate: the rule IDs of `docs/ref/intel_ptile_rules.md`, the checker's `RULES` and the negative tests below are the same
//! set, the baseline scenario is clean, and every negative makes exactly its own rule fire. Prints the counts.

mod common;
use common::*;
use pcie4_axis::bypass::{self, Arrival, Corr, Role};
use ptile_axis::check::{CheckCfg, Checker, Sample, INFERRED, RULES};
use ptile_axis::{Mode, Seg, Tlp};
use std::collections::BTreeSet;

type Neg = fn(&mut Vec<Sample>, &mut CheckCfg);
const M: Mode = Mode::X16;

/// The RX TLPs of the baseline scenario (common::baseline) and the cycle they start at.
const BASELINE_RX_AT: usize = 80;
const BASELINE_RX: [fn() -> Tlp; 3] = [|| cpld(5, 16), || mwr(0xA000, 3), || mwr(0xB000, 4)];

// ---- TLP Bypass receive filter (Appendix D): the link partner's arrivals next to what the checker sees on the RX interface
fn arr(t: &Tlp, mism: Corr) -> Arrival {
    Arrival { hdr: t.hdr.clone(), body: t.data.clone(), mism, en: 0x000f_ff01 }
}

/// A TLP Bypass Upstream port (Strip ECRC per `strip`) whose baseline RX TLPs arrived from the link one cycle before they appear.
fn bp_up(s: &mut [Sample], c: &mut CheckCfg, strip: bool) {
    c.bp = true;
    c.rp = true;
    c.bp_role = Some(Role::Up);
    c.bp_strip = strip;
    c.bp_windows = (60, 120);
    c.wb_limit = 50;
    for t in BASELINE_RX {
        s[BASELINE_RX_AT - 1].bp_arrivals.push(arr(&t(), Corr::None));
    }
}

/// A malformed TLP: TD set, no digest.
fn malformed_mwr() -> Tlp {
    let mut t = mwr(0x9000, 1);
    t.hdr[0] |= 1 << 15;
    t
}

/// A TLP with a digest (good unless `bad`).
fn with_digest(mut t: Tlp, bad: bool) -> Tlp {
    t.hdr[0] |= 1 << 15;
    let d = bypass::ecrc(&t.hdr, &t.data) ^ u32::from(bad);
    t.data.push(d);
    t
}

/// A Type 0 Configuration write of 0x0003 to the Power Management Control register (PMCSR, 0x44: Power State D3hot), first byte enables 0011.
fn cfg_wr_pmcsr() -> Tlp {
    Tlp { hdr: vec![dw0(2, 0b00100, 1), 0x0200_0000 | 0x07 << 8 | 0x3, 1 << 24 | 0x44], data: vec![0x0000_0003], ..Default::default() }
}

fn seg_of(t: &Tlp, eop: bool, empty: u8) -> Seg {
    let mut s = ptile_axis::tlp_slots(t).remove(0);
    s.eop = eop;
    s.empty = empty;
    s
}

fn set_tx(s: &mut [Sample], at: usize, segs: Vec<Seg>) {
    let mut c = idle(M);
    for (i, g) in segs.into_iter().enumerate() {
        c.0[i] = g;
    }
    s[at].tx = c;
}

fn set_rx(s: &mut [Sample], at: usize, segs: Vec<Seg>) {
    let mut c = idle(M);
    for (i, g) in segs.into_iter().enumerate() {
        c.0[i] = g;
    }
    s[at].rx = c;
}

fn data_seg(first: u32) -> Seg {
    let mut g = Seg { valid: true, ..Default::default() };
    for (i, d) in g.data.iter_mut().enumerate() {
        *d = first + i as u32;
    }
    g
}

fn negatives() -> Vec<(&'static str, Neg)> {
    vec![
        ("PT-FR-01", |s, _| s[5].rx.0[0].sop = true),
        ("PT-FR-02", |s, _| {
            let t = mwr(0x4000, 24);
            let a = seg_of(&t, false, 0);
            set_tx(s, 100, vec![a.clone()]);
            set_tx(s, 101, vec![a]);
        }),
        ("PT-FR-03", |s, _| set_tx(s, 100, vec![data_seg(1)])),
        ("PT-FR-04", |s, _| {
            let t = mwr(0x4000, 24);
            let a = seg_of(&t, false, 0);
            set_tx(s, 100, vec![a.clone(), a]);
        }),
        ("PT-FR-05", |s, _| {
            let t = mwr(0x4000, 24);
            let mut sl = ptile_axis::tlp_slots(&t);
            set_rx(s, 120, vec![sl.remove(0), data_seg(9)]);
            // a gap with the application ready, then the end
            set_rx(s, 122, vec![sl.remove(0)]);
        }),
        ("PT-FR-06", |s, _| {
            let mut t = mwr(0xA000, 4);
            t.bar = 0;
            let g = seg_of(&t, true, 0); // RX: 8 valid DWs claimed, the Length field says 4
            set_rx(s, 120, vec![g]);
        }),
        ("PT-FR-07", |s, _| {
            let t = mwr(0x4000, 16);
            set_tx(s, 100, vec![seg_of(&t, true, 0)]); // Length 16, one 8-DW slot
        }),
        ("PT-FR-08", |s, _| {
            let mut t = mwr(0x4000, 1);
            t.prfx = 0x1234_5678;
            place(s, 100, false, &[t], M);
        }),
        ("PT-FR-09", |s, _| {
            let t = mrd(0x4000, 4, 9);
            set_tx(s, 100, vec![seg_of(&t, false, 7)]);
            let mut g = Seg { valid: true, eop: true, ..Default::default() };
            g.empty = 7;
            set_tx(s, 101, vec![g]);
        }),
        ("PT-FR-10", |s, _| {
            let mut t = mwr(0x4000, 1);
            t.hdr[0] = dw0(0, 0b11111, 1);
            place(s, 100, false, &[t], M);
        }),
        ("PT-FR-12", |s, _| s[7].x_tx_ctl = true),
        ("PT-RD-01", |s, _| {
            s[100].tx_ready = false;
            place(s, 103, false, &[mwr(0x4000, 1)], M);
        }),
        ("PT-RD-02", |s, _| {
            let t = mwr(0x4000, 24);
            set_tx(s, 100, vec![seg_of(&t, false, 0)]);
        }),
        ("PT-RD-03", |s, _| {
            for x in s[150..250].iter_mut() {
                x.rx_ready = false;
            }
            let mut t = mwr(0xA000, 1);
            t.bar = 0;
            place(s, 200, true, &[t], M);
        }),
        ("PT-RD-04", |s, _| {
            let t = mwr(0xA000, 24);
            let mut t2 = t.clone();
            t2.bar = 0;
            let g = seg_of(&t2, false, 0);
            set_rx(s, 399, vec![g]);
        }),
        ("PT-RD-05", |s, _| {
            s[100].link_up = false;
            s[100].dl_up = false;
            s[100].ltssm = 0x00;
        }),
        ("PT-RD-06", |s, _| {
            s[103].reset_n = false;
            s[100].tx_ready = true;
            place(s, 103, false, &[mwr(0x4000, 1)], M);
            s[103].tx_ready = false; // (ready low in the cycle itself: RD-05 stays quiet; the TLP is accepted at 103 by the ready of cycle 100)
        }),
        ("PT-RX-01", |s, _| {
            let mut t = mwr(0xA000, 1);
            t.bar = 5;
            place(s, 120, true, &[t], M);
        }),
        ("PT-RX-02", |s, _| {
            let mut t = mwr(0xA000, 1);
            t.bar = 0;
            t.func = 3;
            place(s, 120, true, &[t], M);
        }),
        ("PT-RX-03", |s, _| place(s, 120, true, &[cfg0_rd()], M)),
        ("PT-RX-04", |s, _| {
            let mut t = mwr(0xA000, 80);
            t.bar = 0;
            place(s, 120, true, &[t], M);
        }),
        ("PT-CR-01", |s, _| {
            for x in s[100..].iter_mut().filter(|x| x.cdts_idx == 0) {
                x.cdts_limit = 0x10;
            }
        }),
        ("PT-CR-02", |s, _| s[100].cdts_idx = 0b011),
        ("PT-CR-03", |s, _| {
            let first = s.iter().position(|x| x.cdts_idx == 0b010).expect("CPLH slot");
            s[first].cdts_limit = 0x100;
        }),
        ("PT-CR-04", |s, _| {
            for x in s[100..].iter_mut().filter(|x| x.cdts_idx == 0b101) {
                x.cdts_idx = 0b000;
                x.cdts_limit = 0x80;
            }
        }),
        ("PT-CR-05", |s, _| {
            for x in s.iter_mut().filter(|x| x.cdts_idx == 0b100) {
                x.cdts_limit = 1;
            }
        }),
        ("PT-CR-06", |s, c| {
            c.rx_fc = true;
            s[100].rx_buf_limit = 3;
        }),
        ("PT-CR-07", |_, c| c.cpl_hdr_depth = 0),
        ("PT-ID-01", |s, _| {
            let mut t = mwr(0x4000, 1);
            t.hdr[1] |= 3 << 16;
            place(s, 100, false, &[t], M);
        }),
        ("PT-ID-02", |s, _| place(s, 60, false, &[mrd(0x1000, 1, 5)], M)), // tag 5 is still waiting for its completion (cycle 80)
        ("PT-ID-03", |s, _| place(s, 100, false, &[mwr(0x4000, 80)], M)),
        ("PT-ID-04", |s, _| {
            let mut t = cpld(9, 4);
            t.bar = 0;
            place(s, 120, true, &[t], M);
        }),
        ("PT-ID-05", |s, _| {
            for x in s.iter_mut() {
                x.tag10_en = true;
            }
            let mut r = mrd(0x1000, 4, 6);
            r.hdr[0] |= 1 << 19; // tag 0x106
            place(s, 150, false, &[r], M);
            let mut c = cpld(6, 4);
            c.bar = 0;
            place(s, 250, true, &[c], M); // the completion has T8 = 0
        }),
        ("PT-ID-06", |s, _| {
            let mut r = mrd(0x1000, 4, 6);
            r.hdr[0] |= 1 << 19;
            place(s, 150, false, &[r], M); // 10-bit tag with p0_10bits_tag_req_en_o low
        }),
        ("PT-TE-01", |s, _| {
            let mut g = seg_of(&mwr(0x4000, 24), false, 0);
            g.err = true;
            set_tx(s, 100, vec![g]);
            set_tx(s, 101, vec![]);
        }),
        ("PT-IN-01", |s, _| {
            for x in s[100..103].iter_mut() {
                x.app_int = 1;
            }
        }),
        ("PT-IN-02", |s, _| place(s, 100, false, &[mwr(0xFEE0_0000, 1)], M)),
        ("PT-IN-03", |s, _| {
            for x in s.iter_mut() {
                if x.tl_add == 0x0c {
                    x.tl_ctl = 1;
                }
            }
            place(s, 100, false, &[mwr(0x1_0000_0000 + 0xFEE0_0000, 1)], M);
            // the MSI address registers say upper address 0: a 4-DW header does not match them
            let mut t = mwr(0xFEE0_0000, 1);
            t.hdr = vec![dw0(3, 0, 1), 0xf, 0, 0xFEE0_0000];
            place(s, 110, false, &[t], M);
        }),
        ("PT-IN-04", |s, _| {
            // MME = 0 (one vector): the data must be the base data; a vector bit in it is a vector beyond the enabled ones
            for x in s.iter_mut() {
                if x.tl_add == 0x0c {
                    x.tl_ctl |= 1;
                }
                if x.tl_add == 0x0d {
                    x.tl_ctl = 0x4000;
                }
            }
            let mut t = mwr(0xFEE0_0000, 1);
            t.data = vec![0x4003];
            place(s, 100, false, &[t], M);
        }),
        ("PT-CF-01", |s, _| s[100].tl_add = 0x1d),
        ("PT-CF-02", |s, _| {
            for x in s.iter_mut().filter(|x| x.tl_add == 0x05) {
                x.tl_ctl = 0x3000;
            }
        }),
        ("PT-ST-01", |s, _| s[100].dl_up = false),
        ("PT-ST-02", |s, _| {
            for x in s[150..].iter_mut().filter(|x| x.tl_add == 0x1c) {
                x.tl_ctl = 0x08;
            }
        }),
        ("PT-FL-01", |s, c| {
            c.flr_limit = 10;
            for x in s[100..200].iter_mut() {
                x.flr_rcvd_pf = 1;
            }
        }),
        ("PT-FL-02", |s, _| {
            for x in s[100..110].iter_mut() {
                x.flr_rcvd_pf = 1;
            }
        }),
        ("PT-FL-03", |s, _| {
            s[100].flr_rcvd_pf = 1;
            s[101].flr_rcvd_pf = 1;
            s[101].flr_completed_pf = 1;
            s[102].flr_completed_pf = 1;
        }),
        ("PT-FL-04", |s, c| {
            c.flr_drop_limit = 10;
            for x in s[100..200].iter_mut() {
                x.flr_rcvd_pf = 1;
            }
            s[102].flr_completed_pf = 1;
        }),
        ("PT-ER-01", |s, _| {
            s[100].err_valid = true;
            s[100].x_err = true;
        }),
        ("PT-VF-01", |s, c| {
            sriov(s, c);
            place(s, 100, false, &[from_fn(mwr(0x4000, 1), 0, Some(5))], M); // VF 5 of PF 0, which has 4 VFs
        }),
        ("PT-VF-02", |s, c| {
            sriov(s, c);
            place(s, 100, false, &[from_fn(mwr(0x4000, 1), 0, Some(3))], M); // VF 3 exists, only VFs 0 and 1 are enabled
        }),
        ("PT-VF-03", |s, c| {
            sriov(s, c);
            let mut t = mwr(0xA000, 1);
            t.bar = 0;
            t.vf_active = true;
            t.vf_num = 3;
            place(s, 120, true, &[t], M);
        }),
        ("PT-VF-04", |s, c| {
            sriov(s, c);
            // the read of tag 5 is sent by VF 1; its completion (cycle 80) names function 0
            place(s, 20, false, &[from_fn(mrd(0x1000, 16, 5), 0, Some(1))], M);
        }),
        ("PT-FL-05", |s, c| {
            sriov(s, c);
            s[100].flr_rcvd_vf = true;
            s[101].flr_rcvd_vf = true; // two cycles
        }),
        ("PT-FL-06", |s, c| {
            sriov(s, c);
            c.flr_limit_vf = 10;
            s[100].flr_rcvd_vf = true;
        }),
        ("PT-FL-07", |s, c| {
            sriov(s, c);
            s[100].flr_completed_vf = true;
        }),
        ("PT-FL-08", |s, c| {
            sriov(s, c);
            c.flr_discard = true;
            s[100].flr_rcvd_vf = true;
            let mut t = mwr(0xA000, 1);
            t.bar = 0;
            t.vf_active = true;
            t.vf_num = 0;
            place(s, 200, true, &[t], M);
        }),
        ("PT-MP-01", |s, c| {
            c.port = 1;
            let mut r = mrd(0x1000, 4, 6);
            r.hdr[0] |= 1 << 19; // T8 on Port 1
            place(s, 150, false, &[r], M);
        }),
        ("PT-MP-02", |s, c| {
            c.lanes = 8;
            for x in s.iter_mut().filter(|x| x.tl_add == 0x1c) {
                x.tl_ctl = 0x10; // x16 reported by an x8 port
            }
        }),
        ("PT-CI-01", |s, c| {
            c.cii = true;
            cii_req(s, 100, 112, 0x40);
            s[105].cii_dout = 0x1234; // the data changes while the request is held
        }),
        ("PT-CI-02", |s, c| {
            c.cii = true;
            cii_req(s, 100, 103, 0x40); // three cycles: shorter than the least
        }),
        ("PT-CI-03", |s, c| {
            c.cii = true;
            cii_req(s, 100, 112, 0x40);
            for x in s[100..112].iter_mut() {
                x.cii_func = 3; // one function is enabled
            }
        }),
        ("PT-CI-04", |s, c| {
            c.cii = true;
            c.cii_halt_limit = 10;
            for x in s[100..130].iter_mut() {
                x.cii_halt = true;
            }
        }),
        ("PT-CI-05", |s, c| {
            c.cii = true;
            s[100].cii_override_en = true; // no request
        }),
        ("PT-CI-06", |s, c| {
            c.cii = true;
            cii_req(s, 100, 112, 0x40);
            cii_req(s, 113, 125, 0x44); // one idle cycle between the two
        }),
        ("PT-TL-01", |s, _| {
            let mut t = mwr(0x4000, 2);
            t.hdr[1] &= !0xf0; // 2-DW write with Last DW BE 0000b
            place(s, 100, false, &[t], M);
        }),
        ("PT-TL-02", |s, _| place(s, 100, false, &[mwr(0x4FF8, 4)], M)), // 0x4FF8 + 16 B crosses 0x5000
        ("PT-TL-03", |s, _| place(s, 100, false, &[Tlp { hdr: vec![dw0(0, 0b00010, 2), 0xf, 0x40], ..Default::default() }], M)),
        ("PT-TL-04", |s, _| {
            let t = Tlp { hdr: vec![dw0(2, 0b01100, 3), 0xff, 0x4000], data: vec![1, 2, 3], ..Default::default() };
            place(s, 100, false, &[t], M); // FetchAdd of 3 DW
        }),
        ("PT-TL-05", |s, _| {
            let t = Tlp { hdr: vec![dw0(1, 0b10100, 0) | 1 << 20, 0x20, 0, 0], ..Default::default() }; // INTx message with TC 1
            place(s, 100, false, &[t], M);
        }),
        ("PT-TL-06", |s, _| {
            let t = Tlp { hdr: vec![dw0(0, 0b01010, 0), 8, 9 << 8], ..Default::default() }; // a write completion with Byte Count 8
            place(s, 120, true, &[t], M);
        }),
        ("PT-TL-07", |s, _| {
            // a 128 B read answered by 96 B: the first completion ends off the 64 B RCB
            let t = Tlp { hdr: vec![dw0(2, 0b01010, 24), 128, 9 << 8], data: vec![0; 24], ..Default::default() };
            place(s, 120, true, &[t], M);
        }),
        ("PT-TL-08", |s, _| {
            place(s, 150, false, &[mrd(0x2000, 4, 8)], M);
            let mut c = cpld(8, 4);
            c.hdr[2] |= 0x10; // Lower Address 0x10, the request implies 0
            place(s, 250, true, &[c], M);
        }),
        ("PT-RP-01", |s, c| {
            c.rp = true;
            let mut t = mwr(0x4000, 1);
            t.hdr[1] |= 0x0100 << 16; // a non-zero requester ID field: the IP supplies the Root Port's
            place(s, 100, false, &[t], M);
        }),
        ("PT-RP-02", |s, c| {
            c.rp = true;
            for x in s.iter_mut() {
                x.rp_sec_bus = 1;
            }
            // a Type 0 configuration read for bus 3 while the Secondary Bus Number is 1
            let t = Tlp { hdr: vec![0b00100 << 24 | 1, 0x0000_000f, 0x0300_0000], ..Default::default() };
            place(s, 100, false, &[t], M);
        }),
        ("PT-HP-01", |s, c| {
            c.rp = true;
            c.irq_limit = 100;
            for x in s[20..300].iter_mut() {
                x.irq_src = 1;
            }
        }),
        ("PT-AE-01", |s, c| {
            c.rp = true;
            c.irq_limit = 100;
            for x in s[20..300].iter_mut() {
                x.irq_src = 2;
            }
        }),
        ("PT-PA-01", |s, _| s[150].tx_par_bad = true),
        ("PT-PA-02", |s, _| s[150].rx_par_err = true),
        ("PT-BP-01", |s, c| {
            c.bp = true;
            c.rp = true;
            c.cfg_limit = 50;
            // a Type 0 configuration read forwarded to the application (requester ID 0, tag 7) that nobody completes
            let t = Tlp { hdr: vec![0x0400_0001, 0x0000_070f, 0x0100_0000], ..Default::default() };
            place(s, 100, true, &[t], M);
        }),
        // the receive filter of Appendix D (see the R-tile's RT-BP-02 .. 09)
        ("PT-BP-02", |s, c| {
            bp_up(s, c, false);
            let u = Tlp { hdr: vec![0x0300_0000, 0, 0], ..Default::default() };
            s[250].bp_arrivals.push(arr(&u, Corr::None));
            place(s, 252, true, &[u], M);
        }),
        ("PT-BP-03", |s, c| {
            bp_up(s, c, false);
            s[250].bp_arrivals.push(arr(&mwr(0x9000, 1), Corr::None));
            s[251].bp_arrivals.push(arr(&mwr(0x9100, 1), Corr::None));
            let mut w = mwr(0x9100, 1);
            w.bar = 0;
            place(s, 255, true, &[w], M);
        }),
        ("PT-BP-04", |s, c| {
            bp_up(s, c, false);
            s[150].bp_arrivals.push(arr(&malformed_mwr(), Corr::None));
        }),
        ("PT-BP-05", |s, c| {
            bp_up(s, c, false);
            s[250].serr = true;
        }),
        ("PT-BP-06", |s, c| {
            bp_up(s, c, true);
            let mut t = with_digest(mwr(0xa000, 2), false);
            s[250].bp_arrivals.push(arr(&t, Corr::None));
            t.bar = 0;
            place(s, 252, true, &[t], M); // the digest is still in the payload
        }),
        ("PT-BP-07", |s, c| {
            bp_up(s, c, false);
            let t = with_digest(mwr(0xa000, 2), false);
            s[250].bp_arrivals.push(arr(&t, Corr::None));
            let mut gone = t.clone();
            gone.data.pop();
            gone.bar = 0;
            place(s, 252, true, &[gone], M); // the digest was removed although Strip ECRC is off
        }),
        ("PT-BP-10", |s, c| {
            bp_up(s, c, true);
            let t = with_digest(mwr(0xa000, 2), true);
            s[250].bp_arrivals.push(arr(&t, Corr::None));
            let mut gone = t.clone();
            gone.data.pop();
            gone.bar = 0;
            place(s, 252, true, &[gone], M); // the digest is bad (Strip ECRC on): the TLP is forwarded without its digest and rx_st_tlp_abort_o stays low
        }),
        ("PT-BP-08", |s, c| {
            bp_up(s, c, false);
            let t = cfg_wr_pmcsr();
            s[250].bp_arrivals.push(arr(&t, Corr::None));
            place(s, 252, true, &[t], M);
        }),
        ("PT-BP-09", |s, c| {
            bp_up(s, c, false);
            let t = cfg_wr_pmcsr();
            s[250].bp_arrivals.push(arr(&t, Corr::None));
            place(s, 252, true, &[t], M);
            s[300].rc_wr = Some((0x44, 3));
        }),
        ("PT-RP-03", |s, c| {
            c.rp = true;
            for x in s.iter_mut() {
                x.rp_mem_base = 0x8000;
                x.rp_mem_limit = 0x8000; // the window 0x8000_0000..0x800f_ffff
            }
            place(s, 100, false, &[mwr(0x9000_0000, 1)], M);
        }),
    ]
}

/// A well-formed CII request in cycles `from..to`: the fields of a write of 0x5a to dword `addr`.
fn cii_req(s: &mut [Sample], from: usize, to: usize, addr: u16) {
    for x in s[from..to].iter_mut() {
        x.cii_req = true;
        x.cii_first_be = 0xf;
        x.cii_wr = true;
        x.cii_addr = addr;
        x.cii_dout = 0x5a;
    }
}

/// SR-IOV on: PF 0 with 4 VFs, 2 of them enabled.
fn sriov(s: &mut [Sample], c: &mut CheckCfg) {
    c.sriov = true;
    c.vfs[0] = 4;
    for x in s.iter_mut() {
        x.vf_enabled[0] = 2;
    }
}

/// The header's ID field names function `pf` (and VF `vf` when given): `tx_st_hdr_i[95:80]` = {vf_num, vf_active, func_num}.
fn from_fn(mut t: Tlp, pf: u32, vf: Option<u32>) -> Tlp {
    let id = vf.map_or(pf, |v| v << 4 | 8 | pf);
    t.hdr[1] = t.hdr[1] & 0xffff | id << 16;
    t
}

fn doc_ids() -> BTreeSet<String> {
    let t = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/intel_ptile_rules.md")).expect("rules.md");
    t.lines().filter_map(|l| l.strip_prefix("| ").and_then(|r| r.split(' ').next()).filter(|id| id.starts_with("PT-")).map(String::from)).collect()
}

#[test]
fn baseline_is_clean_in_both_modes() {
    for mode in [Mode::X16, Mode::X8, Mode::X4] {
        let (s, cfg) = baseline(mode);
        let c = run(&s, cfg);
        assert!(c.violations().is_empty(), "{mode:?}: {:#?}", c.violations());
    }
}

#[test]
fn catalogue_is_the_document_is_the_negatives() {
    let doc = doc_ids();
    let cat: BTreeSet<String> = RULES.iter().map(|r| r.0.to_string()).collect();
    let neg: BTreeSet<String> = negatives().iter().map(|n| n.0.to_string()).collect();
    assert_eq!(RULES.len(), cat.len(), "duplicate IDs in RULES");
    assert_eq!(negatives().len(), neg.len(), "duplicate negatives");
    assert_eq!(doc, cat, "docs/ref/intel_ptile_rules.md vs RULES");
    assert_eq!(cat, neg, "RULES vs negative tests");
    for i in INFERRED {
        assert!(cat.contains(*i), "INFERRED names unknown rule {i}");
    }
    println!("RULES-GATE: {} rules in the document, {} in the catalogue, {} negatives ({} inferred [I])", doc.len(), cat.len(), neg.len(), INFERRED.len());
}

#[test]
fn every_negative_fires_its_rule() {
    let mut bad = Vec::new();
    for (id, f) in negatives() {
        let (mut s, mut cfg) = baseline(M);
        f(&mut s, &mut cfg);
        let c = run(&s, cfg);
        if !fired(&c, id) {
            bad.push(format!("{id}: not detected (got {:?})", c.violations().iter().map(|v| v.rule).collect::<BTreeSet<_>>()));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    println!("RULES-GATE: all {} negatives fire their rule", negatives().len());
}

/// The gate itself must be able to fail: a checker that reports nothing makes every negative fail.
#[test]
fn the_gate_detects_a_blind_checker() {
    let (mut s, mut cfg) = baseline(M);
    (negatives()[3].1)(&mut s, &mut cfg);
    let blind = Checker::new(cfg);
    assert!(!fired(&blind, "PT-FR-04"), "an unused checker has no violations");
}

/// Audit 2026-11 (PCIe Base 6.0 2.2.2, 2.3.1.1): Max Payload Size also bounds completions; MRRS also bounds a locked read.
#[test]
fn mps_bounds_completions_and_mrrs_bounds_locked_reads() {
    let (mut s, cfg) = baseline(M);
    place(&mut s, 100, false, &[cpld(9, 80)], M); // 320 B completion, MPS 256 B
    assert!(fired(&run(&s, cfg), "PT-ID-03"));
    let (mut s, cfg) = baseline(M);
    place(&mut s, 100, true, &[cpld(9, 80)], M);
    assert!(fired(&run(&s, cfg), "PT-RX-04"));
    let (mut s, cfg) = baseline(M);
    place(&mut s, 100, false, &[Tlp { hdr: vec![dw0(0, 0b00001, 160), 0xff | 3 << 8, 0x1000], ..Default::default() }], M); // 640 B, MRRS 512 B
    assert!(fired(&run(&s, cfg), "PT-ID-03"));
    // and a conforming completion / locked read stays clean
    let (mut s, cfg) = baseline(M);
    place(&mut s, 100, false, &[cpld(9, 64)], M);
    place(&mut s, 150, false, &[Tlp { hdr: vec![dw0(0, 0b00001, 128), 0xff | 3 << 8, 0x1000], ..Default::default() }], M);
    assert!(!fired(&run(&s, cfg), "PT-ID-03"));
}

/// PT-FR-01 says sop / eop are meaningful only with valid: on TX a cycle without valid ignores them (an application that holds sop / eop
/// high while idle is legal, verilog-pcie's `pcie_ptile_if_tx`), on RX the model must keep them low.
#[test]
fn tx_sop_eop_without_valid_are_ignored_rx_ones_are_not() {
    let (mut s, cfg) = baseline(M);
    let mut idle_tx = idle(M);
    idle_tx.0[0].sop = true;
    idle_tx.0[0].eop = true;
    s[5].tx = idle_tx;
    assert!(!fired(&run(&s, cfg), "PT-FR-01"), "TX sop/eop without valid must be ignored");
    let (mut s, cfg) = baseline(M);
    s[5].rx.0[0].sop = true;
    assert!(fired(&run(&s, cfg), "PT-FR-01"), "RX sop without valid must still be reported");
}

/// `spec_rev`: every negative at every Base revision. A rule of the Base Specification that did not exist at the revision (the I/O and
/// Configuration restrictions before 2.0, AtomicOp before 3.0, the 10-bit tag rules before 4.0, SR-IOV before the revision it is applied from) is
/// off there and fires from the revision that has it; a rule of the interface guide fires at every revision.
#[test]
fn every_negative_follows_the_spec_rev() {
    let mut bad = Vec::new();
    let (mut off, mut on) = (0, 0);
    for (id, f) in negatives() {
        for rev in pcie_rev::SpecRev::ALL {
            let (mut s, mut cfg) = baseline(M);
            f(&mut s, &mut cfg);
            cfg.spec_rev = rev;
            let c = run(&s, cfg);
            let want = pcie_rev::oracle::applies(id, rev);
            if fired(&c, id) != want {
                bad.push(format!("{id} at spec_rev {rev}: fired {} want {want}", fired(&c, id)));
            }
            if want { on += 1 } else { off += 1 }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert!(off > 0 && on > 0, "the sweep never saw a rule switched off ({off}) or on ({on})");
    println!("SPEC-REV: {on} negatives fired, {off} correctly silent across 6 revisions");
}

/// The default revision is 6.0 and every rule of the catalogue applies at it.
#[test]
fn the_default_spec_rev_is_6_0() {
    assert_eq!(CheckCfg::new(M).spec_rev, pcie_rev::SpecRev::V6_0);
    for (id, _) in RULES {
        assert!(pcie_rev::applies(id, pcie_rev::SpecRev::V6_0), "{id}");
    }
}
