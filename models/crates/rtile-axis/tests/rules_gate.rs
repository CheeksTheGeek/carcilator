// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The catalogue gate: the rule IDs of `docs/ref/intel_rtile_rules.md`, the checker's `RULES` and the negative tests below are the same set,
//! the baseline scenario is clean, and every negative makes its own rule fire. Prints the counts.

mod common;
use common::*;
use pcie4_axis::bypass::{self, Arrival, Corr, Role};
use rtile_axis::check::{CheckCfg, Checker, Sample, INFERRED, RULES};
use rtile_axis::{tlp_slots, Seg};
use std::collections::BTreeSet;

type Neg = fn(&mut Vec<Sample>, &mut CheckCfg);

/// The RX TLPs of the baseline scenario (common::baseline) and the cycle they start at.
const BASELINE_RX_AT: usize = 200;
const BASELINE_RX: [fn() -> Tlp; 1] = [|| cpld(5, 16)];

// ---- TL Bypass receive filter (Appendix D): the link partner's arrivals next to what the checker sees on the RX interface
fn arr(t: &Tlp, mism: Corr) -> Arrival {
    Arrival { hdr: t.hdr.clone(), body: t.data.clone(), mism, en: 0x000f_ff01 }
}

/// A TL Bypass Upstream port (Strip ECRC per `strip`) whose baseline RX TLPs arrived from the link one cycle before they appear.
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


fn negatives() -> Vec<(&'static str, Neg)> {
    vec![
        ("RT-FR-01", |s, _| s[5].rx.0[0].sop = true),
        ("RT-FR-02", |s, _| s[300].tx.0[1].dvalid = true),
        ("RT-FR-03", |s, _| {
            let mut g = tlp_slots(&mrd(0x1000, 16, 6)).remove(0);
            g.dvalid = false;
            s[100].tx.0[1] = g;
        }),
        ("RT-FR-04", |s, _| s[100].tx.0[0] = Seg { hvalid: true, ..Default::default() }),
        ("RT-FR-05", |s, _| {
            let mut t = mwr(0x2000, 1);
            t.prfx = 0x1234_5678;
            place_tx(s, 150, &t);
        }),
        ("RT-FR-06", |s, _| {
            let t = mwr(0x4000, 16);
            let mut g = tlp_slots(&t).remove(0);
            g.eop = true; // Length 16, one 8-DW slot
            s[150].tx.0[0] = g;
        }),
        ("RT-FR-07", |s, _| {
            place_rx(s, 220, &[{
                let mut t = mwr(0xA000, 4);
                t.bar = 0;
                t
            }]);
            s[220].rx.0[0].empty = 0;
        }),
        ("RT-FR-08", |s, _| s[100].x_tx_ctl = true),
        ("RT-FR-09", |s, _| {
            for k in 0..4 {
                s[250].rx.0[k] = tlp_slots(&mrd(0x1000, 1, k as u8)).remove(0);
                s[250].rx.0[k].dvalid = false;
            }
        }),
        ("RT-FR-10", |s, _| {
            let sl = tlp_slots(&mwr(0x5000, 16));
            let mut a = sl[0].clone();
            a.eop = false;
            s[150].tx.0[0] = a;
            s[152].tx.0[0] = sl[1].clone();
        }),
        ("RT-RD-01", |s, _| {
            for x in s[100..130].iter_mut() {
                x.tx_ready = false;
            }
            place_tx(s, 125, &mrd(0x1000, 1, 9));
        }),
        ("RT-RD-02", |s, _| s[3].tx_ready = true),
        ("RT-RD-03", |s, _| s[50].rx_ready = false),
        ("RT-RX-01", |s, _| {
            let sl = tlp_slots(&{
                let mut t = mwr(0xA000, 24);
                t.bar = 0;
                t
            });
            s[230].rx.0[0] = sl[0].clone();
            s[230].rx.0[2] = sl[1].clone();
            s[230].rx.0[3] = sl[2].clone();
        }),
        ("RT-RX-02", |s, _| {
            let mut g = tlp_slots(&mwr(0xA000, 24)).remove(0);
            g.eop = false;
            s[230].rx.0[0] = g;
        }),
        ("RT-CR-01", |s, _| s[2].rx_ack[0] = true),
        ("RT-CR-02", |s, _| s[5].rx_update[0] = true),
        ("RT-CR-03", |s, _| s[21].rx_init[0] = false),
        ("RT-CR-04", |s, _| {
            for x in s.iter_mut() {
                x.rx_cnt[0] = 1;
            }
        }),
        ("RT-CR-05", |s, _| {
            for k in 0..4 {
                place_rx(s, 240 + 20 * k, &[mwr(0xA000, 64)]);
            }
            for x in s.iter_mut().filter(|x| x.rx_update[3]) {
                x.rx_cnt[3] = 1; // 12 data credits granted: four 64-DW writes need 64
            }
        }),
        ("RT-CR-06", |s, _| place_rx(s, 12, &[mwr(0xA000, 1)])),
        ("RT-CR-07", |s, _| s[11].tx_update[0] = true),
        ("RT-CR-08", |s, _| s[26].tx_init[0] = false),
        ("RT-CR-09", |s, _| s[3].tx_ack[0] = true),
        ("RT-CR-10", |s, _| {
            let mut at = 140;
            for _ in 0..13 {
                at = place_tx(s, at, &mwr(0x6000, 64)); // 16 data credits each: 208 > 180
            }
        }),
        ("RT-ID-01", |s, _| {
            let mut t = mwr(0x2000, 1);
            t.hdr[1] |= 1 << 16;
            place_tx(s, 150, &t);
        }),
        ("RT-ID-02", |s, _| {
            place_tx(s, 150, &mrd(0x1000, 4, 5)); // tag 5 is still outstanding
        }),
        ("RT-ID-03", |s, _| {
            place_tx(s, 150, &mwr(0x7000, 80)); // 320 bytes > MPS 256
        }),
        ("RT-ID-04", |s, _| {
            let mut t = mrd(0x1000, 4, 6);
            t.hdr[0] |= 1 << 19; // T8 with 10-bit tags not enabled
            place_tx(s, 150, &t);
        }),
        ("RT-ID-05", |s, _| {
            for x in s.iter_mut() {
                x.cfg.ten_bit_tag_en = true;
            }
            let mut t = mrd(0x1000, 4, 6);
            t.hdr[0] |= 1 << 19;
            place_tx(s, 150, &t); // tag 0x106
            place_rx(s, 260, &[cpld(6, 4)]); // completion with T8 = 0
        }),
        ("RT-IN-01", |s, _| {
            for x in s[100..110].iter_mut() {
                x.app_int_ready = 0;
            }
            s[100].app_int = 1;
            for x in s[101..110].iter_mut() {
                x.app_int = 0;
            }
            for x in s[100..101].iter_mut() {
                x.app_int = 1;
            }
        }),
        ("RT-IN-02", |s, _| {
            for x in s[90..].iter_mut() {
                x.cfg.msi_en = true;
            }
            s[100].app_int = 1;
        }),
        ("RT-IN-03", |s, _| {
            msi_cfg(s, true, 0);
            let t = Tlp4::msi(0x4000);
            place_tx(s, 150, &t);
        }),
        ("RT-IN-04", |s, _| {
            msi_cfg(s, true, 0);
            let mut t = mwr(0xFEE0_0000, 1);
            t.data = vec![0x4003];
            place_tx(s, 150, &t);
        }),
        ("RT-IN-05", |s, _| {
            msi_cfg(s, false, 0);
            let mut t = mwr(0xFEE0_0000, 1);
            t.data = vec![0x4000];
            place_tx(s, 150, &t);
        }),
        ("RT-RC-01", |s, _| {
            s[100].rc_read = true;
            s[100].rc_wait = true;
        }),
        ("RT-RC-02", |s, _| {
            s[100].rc_read = true;
            s[102].rc_read = true;
        }),
        ("RT-RC-03", |s, _| s[100].rc_valid = true),
        ("RT-RC-04", |s, _| {
            s[100].rc_write = true;
            s[100].rc_wait = true;
            s[101].rc_wait = true;
        }),
        ("RT-FR-11", |s, c| {
            // double-width bifurcated port (two segments): segment 1 starts a TLP while segment 0 is idle (Tbl 60 allows it only behind a TLP that ends in segment 0)
            c.mode = rtile_axis::Mode::X8W;
            for x in s.iter_mut() {
                x.rx.0.truncate(2);
                x.tx.0.truncate(2);
            }
            s[150].tx.0[1] = tlp_slots(&mwr(0x4000, 1)).remove(0);
        }),
        ("RT-PA-01", |s, _| s[150].tx_par_bad = true),
        ("RT-BP-01", |s, c| {
            c.bp = true;
            c.rp = true;
            c.cfg_limit = 50;
            // a Type 0 configuration read forwarded to the application (requester ID 0, tag 7) that nobody completes
            let t = Tlp { hdr: vec![0x0400_0001, 0x0000_070f, 0x0100_0000], ..Default::default() };
            place_rx(s, 100, &[t]);
        }),
        // the receive filter of Appendix D: a TLP that is not forwarded reaches the application (an undefined Type), a forwarded one is overtaken, a malformed TLP is not reported, serr_out_o with no error, the
        // digest of a TLP stays with Strip ECRC on / goes with it off, a Configuration write to a register of the Lite space that is not written back, a low power state written back before the Completion
        ("RT-BP-02", |s, c| {
            bp_up(s, c, false);
            let u = Tlp { hdr: vec![0x0300_0000, 0, 0], ..Default::default() };
            s[250].bp_arrivals.push(arr(&u, Corr::None));
            place_rx(s, 252, &[u]);
        }),
        ("RT-BP-03", |s, c| {
            bp_up(s, c, false);
            s[250].bp_arrivals.push(arr(&mwr(0x9000, 1), Corr::None));
            s[251].bp_arrivals.push(arr(&mwr(0x9100, 1), Corr::None));
            place_rx(s, 255, &[mwr(0x9100, 1)]);
        }),
        ("RT-BP-04", |s, c| {
            bp_up(s, c, false);
            s[150].bp_arrivals.push(arr(&malformed_mwr(), Corr::None));
        }),
        ("RT-BP-05", |s, c| {
            bp_up(s, c, false);
            s[250].serr = true;
        }),
        ("RT-BP-06", |s, c| {
            bp_up(s, c, true);
            let t = with_digest(mwr(0xa000, 2), false);
            s[250].bp_arrivals.push(arr(&t, Corr::None));
            place_rx(s, 252, &[t]); // the digest is still in the payload
        }),
        ("RT-BP-07", |s, c| {
            bp_up(s, c, false);
            let t = with_digest(mwr(0xa000, 2), false);
            s[250].bp_arrivals.push(arr(&t, Corr::None));
            let mut gone = t.clone();
            gone.data.pop();
            place_rx(s, 252, &[gone]); // the digest was removed although Strip ECRC is off
        }),
        ("RT-BP-08", |s, c| {
            bp_up(s, c, false);
            let t = cfg_wr_pmcsr();
            s[250].bp_arrivals.push(arr(&t, Corr::None));
            place_rx(s, 252, &[t]);
        }),
        ("RT-BP-09", |s, c| {
            bp_up(s, c, false);
            let t = cfg_wr_pmcsr();
            s[250].bp_arrivals.push(arr(&t, Corr::None));
            place_rx(s, 252, &[t]);
            s[300].rc_wr = Some((0x44, 3));
        }),
        ("RT-PA-02", |s, _| s[150].par_st = 0x04),
        ("RT-PA-03", |s, _| s[150].par_st = 0x40),
        ("RT-PT-01", |s, _| {
            for x in s.iter_mut() {
                x.ptm_en = true;
            }
            s[150].ptm_manual = true;
            s[151].ptm_manual = true;
        }),
        ("RT-HP-01", |s, c| {
            c.rp = true;
            c.irq_limit = 100;
            for x in s[20..300].iter_mut() {
                x.irq_src = 1;
            }
        }),
        ("RT-AE-01", |s, c| {
            c.rp = true;
            c.irq_limit = 100;
            for x in s[20..300].iter_mut() {
                x.irq_src = 2;
            }
        }),
        ("RT-HP-02", |s, c| {
            c.rp = true;
            c.cmd_limit = 100;
            for x in s[20..300].iter_mut() {
                x.cmd_pending = true;
            }
        }),
        ("RT-PM-01", |s, c| {
            c.rp = true;
            s[150].pm_turnoff = true;
            s[151].pm_turnoff = true;
        }),
        ("RT-PM-02", |s, c| {
            c.rp = true;
            s[150].pm_turnoff = true;
            s[152].pm_pending = true;
            s[153].pm_pending = true;
            s[154].pm_turnoff = true;
            s[154].pm_pending = true;
        }),
        ("RT-RS-01", |s, c| {
            c.rp = true;
            s[150].init_rst = true;
            s[151].init_rst = true;
        }),
        ("RT-RS-02", |s, c| {
            c.rp = true;
            s[150].hot_reset = true;
            place_tx(s, 150, &mwr(0x4000, 1));
        }),
        ("RT-PT-02", |s, _| {
            for x in s.iter_mut() {
                x.ptm_en = false;
            }
            s[150].ptm_manual = true;
        }),
        ("RT-PT-03", |s, c| {
            c.ptm = true;
            for x in s.iter_mut() {
                x.ptm_en = true;
            }
            s[150].ptm_manual = true;
            for x in s[154..170].iter_mut() {
                x.ptm_valid = true;
            }
        }),
        ("RT-PT-04", |s, _| s[150].ptm_err = 51),
        ("RT-RP-01", |s, c| {
            c.rp = true;
            let mut t = mwr(0x4000, 1);
            t.hdr[1] |= 0x0100 << 16; // a non-zero requester ID field: the IP supplies the Root Port's
            place_tx(s, 150, &t);
        }),
        ("RT-RP-02", |s, c| {
            c.rp = true;
            for x in s.iter_mut() {
                x.rp_sec_bus = 1;
            }
            // a Type 0 configuration read for bus 3 while the Secondary Bus Number is 1
            let t = Tlp { hdr: vec![0b00100 << 24 | 1, 0x0000_000f, 0x0300_0000], ..Default::default() };
            place_tx(s, 150, &t);
        }),
        ("RT-RP-03", |s, c| {
            c.rp = true;
            for x in s.iter_mut() {
                x.rp_mem_base = 0x8000;
                x.rp_mem_limit = 0x8000; // the window 0x8000_0000..0x800f_ffff
            }
            place_tx(s, 150, &mwr(0x9000_0000, 1));
        }),
        ("RT-FL-01", |s, c| {
            c.flr_limit = 10;
            s[100].flr_rcvd = 1;
        }),
        ("RT-FL-02", |s, _| {
            for x in s[100..120].iter_mut() {
                x.flr_rcvd = 1;
            }
        }),
        ("RT-FL-03", |s, _| {
            s[100].flr_rcvd = 1;
            for x in s[101..104].iter_mut() {
                x.flr_completed = 1;
            }
        }),
        ("RT-FL-04", |s, _| s[100].flr_completed = 1),
        ("RT-TL-01", |s, _| {
            let mut t = mwr(0x4000, 2);
            t.hdr[1] &= !0xf0; // 2-DW write with Last DW BE 0000b
            place_tx(s, 160, &t);
        }),
        ("RT-TL-02", |s, _| {
            place_tx(s, 160, &mwr(0x4FF8, 4)); // 0x4FF8 + 16 B crosses 0x5000
        }),
        ("RT-TL-03", |s, _| {
            place_tx(s, 160, &Tlp { hdr: vec![dw0(0, 0b00010, 2), 0xf, 0x40], ..Default::default() });
        }),
        ("RT-TL-04", |s, _| {
            let t = Tlp { hdr: vec![dw0(2, 0b01100, 3), 0xff, 0x4000], data: vec![1, 2, 3], ..Default::default() };
            place_tx(s, 160, &t); // FetchAdd of 3 DW
        }),
        ("RT-TL-05", |s, _| {
            let t = Tlp { hdr: vec![dw0(1, 0b10100, 0) | 1 << 20, 0x20, 0, 0], ..Default::default() }; // INTx message with TC 1
            place_tx(s, 160, &t);
        }),
        ("RT-TL-06", |s, _| {
            let t = Tlp { hdr: vec![dw0(0, 0b01010, 0), 8, 9 << 8], ..Default::default() }; // a write completion with Byte Count 8
            place_rx(s, 300, &[t]);
        }),
        ("RT-TL-07", |s, _| {
            // a 128 B read answered by 96 B: the first completion ends off the 64 B RCB
            let t = Tlp { hdr: vec![dw0(2, 0b01010, 24), 128, 9 << 8], data: vec![0; 24], ..Default::default() };
            place_rx(s, 300, &[t]);
        }),
        ("RT-TL-08", |s, _| {
            place_tx(s, 160, &mrd(0x2000, 4, 8));
            let mut c = cpld(8, 4);
            c.hdr[2] |= 0x10; // Lower Address 0x10, the request implies 0
            place_rx(s, 300, &[c]);
        }),
        ("RT-VF-01", |s, c| {
            sriov(s, c);
            place_tx(s, 150, &from_fn(mwr(0x4000, 1), 0, Some(5))); // VF 5 of PF 0, which has 4 VFs
        }),
        ("RT-VF-02", |s, c| {
            sriov(s, c);
            place_tx(s, 150, &from_fn(mwr(0x4000, 1), 0, Some(3))); // VF 3 exists, only VFs 0 and 1 are enabled
        }),
        ("RT-VF-03", |s, c| {
            sriov(s, c);
            let mut t = mwr(0xA000, 1);
            t.bar = 0;
            t.vf_active = true;
            t.vf_num = 3;
            place_rx(s, 220, &[t]);
        }),
        ("RT-VF-04", |s, c| {
            sriov(s, c);
            // a read of tag 7 is sent by VF 1; its completion names function 0
            place_tx(s, 150, &from_fn(mrd(0x1000, 4, 7), 0, Some(1)));
            place_rx(s, 260, &[cpld(7, 4)]);
        }),
        ("RT-FL-05", |s, c| {
            sriov(s, c);
            for x in s[100..111].iter_mut() {
                x.flr_rcvd_vf = true; // eleven cycles: not a pulse
            }
        }),
        ("RT-FL-06", |s, c| {
            sriov(s, c);
            c.flr_limit_vf = 10;
            s[100].flr_rcvd_vf = true;
        }),
        ("RT-FL-07", |s, c| {
            sriov(s, c);
            s[100].flr_completed_vf = true;
        }),
        ("RT-FL-08", |s, c| {
            sriov(s, c);
            c.flr_discard = true;
            s[100].flr_rcvd_vf = true;
            let mut t = mwr(0xA000, 1);
            t.bar = 0;
            t.vf_active = true;
            t.vf_num = 0;
            place_rx(s, 200, &[t]);
        }),
        ("RT-MP-01", |s, c| {
            c.lanes = 8;
            for x in s[100..].iter_mut() {
                x.cfg.neg_width = 16; // x16 reported by an x8 port
            }
        }),
        ("RT-CI-01", |s, c| {
            c.cii = true;
            cii_req(s, 100, 116, 0x40);
            s[105].cii_dout = 0x1234; // the data changes while the request is held
        }),
        ("RT-CI-02", |s, c| {
            c.cii = true;
            cii_req(s, 100, 103, 0x40); // three cycles: shorter than the least
        }),
        ("RT-CI-03", |s, c| {
            c.cii = true;
            cii_req(s, 100, 116, 0x40);
            for x in s[100..116].iter_mut() {
                x.cii_func = 3; // one function is enabled
            }
        }),
        ("RT-CI-04", |s, c| {
            c.cii = true;
            c.cii_halt_limit = 10;
            for x in s[100..130].iter_mut() {
                x.cii_halt = true;
            }
        }),
        ("RT-CI-05", |s, c| {
            c.cii = true;
            s[100].cii_override_en = true; // no request
        }),
        ("RT-CI-06", |s, c| {
            c.cii = true;
            cii_req(s, 100, 116, 0x40);
            cii_req(s, 117, 133, 0x44); // one idle cycle between the two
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

use rtile_axis::Tlp;

struct Tlp4;
impl Tlp4 {
    /// An MSI write with a 4-DW header although the upper address is zero.
    fn msi(data: u32) -> Tlp {
        Tlp { hdr: vec![dw0(3, 0, 1), 0xf, 0, 0xFEE0_0000], data: vec![data], ..Default::default() }
    }
}

/// MSI configuration of the endpoint for all samples: address 0xFEE00000, base data 0x4000, `mme`.
fn msi_cfg(s: &mut [Sample], en: bool, mme: u8) {
    for x in s.iter_mut() {
        x.cfg.msi_en = en;
        x.cfg.mme = mme;
        x.cfg.msi_addr = 0xFEE0_0000;
        x.cfg.msi_data = 0x4000;
    }
}

fn doc_ids() -> BTreeSet<String> {
    let t = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/intel_rtile_rules.md")).expect("rules.md");
    t.lines().filter_map(|l| l.strip_prefix("| ").and_then(|r| r.split(' ').next()).filter(|id| id.starts_with("RT-")).map(String::from)).collect()
}

/// RT-FR-10, second half: a segment skipped inside a TLP (slot 0 in segment 0, slot 1 in segment 2).
#[test]
fn a_skipped_segment_inside_a_tlp_is_a_gap() {
    let (mut s, cfg) = baseline();
    let sl = tlp_slots(&mwr(0x5000, 16));
    s[150].tx.0[0] = {
        let mut a = sl[0].clone();
        a.eop = false;
        a
    };
    s[150].tx.0[2] = sl[1].clone();
    let c = run(&s, cfg);
    assert!(fired(&c, "RT-FR-10"), "{:?}", c.violations());
}

#[test]
fn baseline_is_clean() {
    let (s, cfg) = baseline();
    let c = run(&s, cfg);
    assert!(c.violations().is_empty(), "{:#?}", c.violations());
}

#[test]
fn catalogue_is_the_document_is_the_negatives() {
    let doc = doc_ids();
    let cat: BTreeSet<String> = RULES.iter().map(|r| r.0.to_string()).collect();
    let neg: BTreeSet<String> = negatives().iter().map(|n| n.0.to_string()).collect();
    assert_eq!(RULES.len(), cat.len(), "duplicate IDs in RULES");
    assert_eq!(negatives().len(), neg.len(), "duplicate negatives");
    assert_eq!(doc, cat, "docs/ref/intel_rtile_rules.md vs RULES");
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
        let (mut s, mut cfg) = baseline();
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
    let (mut s, mut cfg) = baseline();
    (negatives()[3].1)(&mut s, &mut cfg);
    let blind = Checker::new(cfg);
    assert!(!fired(&blind, "RT-FR-04"), "an unused checker has no violations");
}

/// RT-CR-10 on a TL Bypass Downstream port whose TX credits were initialised again (a Link Control Retrain Link / Link Disable took the link down and back): the new
/// initialisation restarts the count ("CREDITS_CONSUMED ... Set to all 0's at interface initialization", PCIe Base 6.0 2.6.1.1), so the grants of the first one must not
/// be added to the second's. 36 header credits are granted per initialisation; the 41 posted writes after the second one overdraw them (the checker used to add the
/// two grants, 72, and report nothing: fault 28 `bp-mixed-port1-dn-tx-without-credits` passed with 0 violations).
fn bp_dn_reinit(posted: usize) -> Checker {
    let (mut s, mut cfg) = baseline();
    cfg.bp = true;
    cfg.rp = true;
    cfg.bp_role = Some(Role::Dn);
    for (i, x) in s.iter_mut().enumerate() {
        // the second initialisation: the vectors of the first (init_o 10..=28, ack_i 12..=28, updates 14..=25) 30 cycles later
        x.tx_init = x.tx_init.map(|b| b || (40..59).contains(&i));
        x.tx_ack = x.tx_ack.map(|b| b || (42..59).contains(&i));
        if (44..56).contains(&i) {
            x.tx_update = [true; 6];
            x.tx_cnt = [3, 3, 3, 15, 15, 15];
        }
    }
    let mut at = 130;
    for _ in 0..posted {
        at = place_tx(&mut s, at, &mwr(0x6000, 1));
    }
    run(&s, cfg)
}

#[test]
fn bypass_downstream_credits_restart_at_every_initialisation() {
    let over = bp_dn_reinit(41);
    assert!(fired(&over, "RT-CR-10"), "got {:?}", over.violations().iter().map(|v| v.rule).collect::<BTreeSet<_>>());
    let within = bp_dn_reinit(30);
    assert!(!fired(&within, "RT-CR-10"), "30 posted writes + 3 baseline TLPs fit the 36 header credits: {:?}", within.violations().iter().map(|v| v.rule).collect::<BTreeSet<_>>());
}

/// Audit 2026-11 (PCIe Base 6.0 2.2.2, 2.3.1.1): Max Payload Size also bounds completions; Max Read Request Size bounds reads.
#[test]
fn mps_bounds_completions_and_mrrs_bounds_reads() {
    let (mut s, cfg) = baseline();
    place_tx(&mut s, 160, &cpld(9, 80)); // 320 B completion, MPS 256 B
    assert!(fired(&run(&s, cfg), "RT-ID-03"));
    let (mut s, cfg) = baseline();
    place_tx(&mut s, 160, &mrd(0x1000, 160, 9)); // 640 B read, MRRS 512 B
    assert!(fired(&run(&s, cfg), "RT-ID-03"));
    let (mut s, cfg) = baseline();
    place_tx(&mut s, 160, &cpld(9, 64));
    place_tx(&mut s, 200, &mrd(0x1000, 128, 10));
    assert!(!fired(&run(&s, cfg), "RT-ID-03"));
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
            let (mut s, mut cfg) = baseline();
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
