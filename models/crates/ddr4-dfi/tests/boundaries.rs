// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Every numeric limit of the DFI 4.0 checker at its exact value, as implemented: the run that meets the limit does not report the rule, the run that
//! misses it by one clock does. "Within N cycles" is read as: the first clock in which the signal has its new level is at most N clocks after the
//! clock of the cause (docs/ref/dfi/rules.md). The mutation gate (tools/dfi/mutate.sh, MODE=ddr4) offsets every limit by one against these runs.

mod seq;

use ddr4_dfi::dfi::{Cmd, Crc};
use seq::*;

fn has(s: &Seq, rule: &str) -> bool {
    s.run().contains(rule)
}

fn pair(name: &str, rule: &str, ok: Seq, bad: Seq) {
    assert!(!has(&ok, rule), "{name}: the run at the limit reports {rule}: {:?}", ok.run());
    assert!(has(&bad, rule), "{name}: the run one past the limit does not report {rule}: {:?}", bad.run());
}

/// A frequency change request rising at cycle 20 (init_start low in 10..20).
fn fc(n: usize) -> Seq {
    let mut s = Seq::new(n);
    for i in 0..n {
        s.c[i].init_start = !(10..20).contains(&i);
    }
    s
}

#[test]
fn frequency_change_windows() {
    let t = Seq::new(1).cfg.timing;
    let (ts, tc) = (t.tinit_start as usize, t.tinit_complete as usize);
    // DFI-INIT-5: dfi_init_complete falls k clocks after the request, k < tinit_start
    let mk = |k: usize| {
        let mut s = fc(80);
        for i in 20 + k..80 {
            s.r[i].init_complete = false;
        }
        s
    };
    pair("tinit_start (INIT-5)", "DFI-INIT-5", mk(ts - 1), mk(ts));
    // DFI-INIT-8: an unacknowledged request is held tinit_start clocks
    let mk = |l: usize| {
        let mut s = fc(80);
        for i in 20 + l..80 {
            s.c[i].init_start = false;
        }
        s
    };
    pair("tinit_start (INIT-8)", "DFI-INIT-8", mk(ts), mk(ts - 1));
    // DFI-INIT-7: dfi_init_complete back within tinit_complete of dfi_init_start falling (cycle 30)
    let mk = |k: usize| {
        let mut s = fc(120);
        for i in 30..120 {
            s.c[i].init_start = false;
        }
        for i in 22..30 + k {
            s.r[i].init_complete = false;
        }
        s
    };
    pair("tinit_complete", "DFI-INIT-7", mk(tc), mk(tc + 1));
}

#[test]
fn update_windows() {
    let t = Seq::new(1).cfg.timing;
    // DFI-UPD-3
    let mk = |len: usize| {
        let mut s = Seq::new(60);
        for i in 10..10 + len {
            s.c[i].ctrlupd_req = true;
        }
        s
    };
    let m = t.tctrlupd_min as usize;
    pair("tctrlupd_min", "DFI-UPD-3", mk(m), mk(m - 1));
    // DFI-UPD-4: dfi_phyupd_ack within tphyupd_resp of dfi_phyupd_req (cycle 10)
    let mk = |a: usize| {
        let mut s = Seq::new(80);
        for i in 10..a + 3 {
            s.r[i].phyupd_req = true;
        }
        for i in a..a + 3 {
            s.c[i].phyupd_ack = true;
        }
        s
    };
    let r = t.tphyupd_resp as usize;
    pair("tphyupd_resp", "DFI-UPD-4", mk(10 + r), mk(10 + r + 1));
    // DFI-UPD-12: dfi_phyupd_req de-asserts within tphyupd_typeX of the acknowledge (cycle 12)
    for ty in 0..4usize {
        let n = t.tphyupd_type[ty] as usize;
        let mk = |end: usize| {
            let mut s = Seq::new(12 + n + 10);
            for i in 10..end {
                s.r[i].phyupd_req = true;
                s.r[i].phyupd_type = ty as u8;
            }
            for i in 12..end + 1 {
                s.c[i].phyupd_ack = true;
            }
            s
        };
        pair(&format!("tphyupd_type{ty}"), "DFI-UPD-12", mk(12 + n), mk(12 + n + 1));
    }
    // DFI-UPD-16: the bus is idle when an update opens: the command must be `tctrl_delay` clocks old
    // a command at phase 0 and at phase 1 of cycle 10, so that the limit is not hidden by the four phases of a DFI clock
    let d = t.tctrl_delay as usize;
    for g in [40usize, 41] {
        let mk = |c: usize| {
            let mut s = Seq::new(40);
            s.cmd(g, Cmd::act(0, 0, 5));
            for i in c..c + 6 {
                s.c[i].ctrlupd_req = true;
            }
            s
        };
        pair("tctrl_delay", "DFI-UPD-16", mk((g + d).div_ceil(4)), mk((g + d).div_ceil(4) - 1));
    }
    // the last write enable (phase 22) must be twrdata_delay DFI clocks (x4 phases) old
    let mk = |c: usize| {
        let mut s = Seq::new(60);
        s.write(8);
        for i in c..c + 6 {
            s.c[i].ctrlupd_req = true;
        }
        s
    };
    let w = (22 + t.twrdata_delay as usize * 4).div_ceil(4);
    pair("twrdata_delay", "DFI-UPD-16", mk(w), mk(w - 1));
}

#[test]
fn read_latency_and_alert_windows() {
    let t = Seq::new(1).cfg.timing;
    // DFI-RD-4
    let mk = |d: usize| {
        let mut s = Seq::new(80);
        s.cmd(8, Cmd::rd(0, 0, 8, false));
        for i in 0..4 {
            s.rd_en(8 + RL as usize + i);
            s.valid(8 + RL as usize + i + t.tphy_rdlat as usize + d);
        }
        s
    };
    pair("tphy_rdlat", "DFI-RD-4", mk(0), mk(1));
    // DFI-ALERT-1, CA parity: dfi_alert_n within tphy_paritylat clocks (DFI clocks) of the command (cycle 10)
    let mk = |a: usize| {
        let mut s = Seq::new(60).cfg_mut(|c| c.ca_parity = true);
        s.cmd(40, Cmd::act(0, 0, 5));
        s.r[a].ph[0].alert_n = false;
        s
    };
    let l = t.tphy_paritylat as usize;
    pair("tphy_paritylat", "DFI-ALERT-1", mk(10 + l), mk(10 + l + 1));
    // DFI-ALERT-1, write CRC: the window [enable + tphy_crcmin_lat, enable + tphy_crcmax_lat]; the write enables are in cycles 4 and 5
    let mk = |a: usize| {
        let mut s = Seq::new(80).cfg_mut(|c| c.crc = Crc::Mc);
        s.write(8);
        s.r[a].ph[0].alert_n = false;
        s
    };
    let (lo, hi) = (t.tphy_crcmin_lat as usize, t.tphy_crcmax_lat as usize);
    pair("tphy_crcmax_lat", "DFI-ALERT-1", mk(5 + hi), mk(5 + hi + 1));
    pair("tphy_crcmin_lat", "DFI-ALERT-1", mk(4 + lo), mk(3 + lo));
}

#[test]
fn training_windows() {
    let t = Seq::new(1).cfg.timing;
    // DFI-TRN-9: the first write leveling strobe twrlvl_en clocks after the enable (cycle 20)
    let mk = |k: usize| {
        let mut s = Seq::new(60);
        for i in 20..40 {
            s.c[i].wrlvl_en = true;
        }
        s.c[20 + k].wrlvl_strobe = true;
        s
    };
    let e = t.twrlvl_en as usize;
    pair("twrlvl_en", "DFI-TRN-9", mk(e), mk(e - 1));
    // DFI-TRN-7: the response within twrlvl_max / trdlvl_max of the enable (cycle 10), on a link with small limits
    let mk = |k: usize| {
        let mut s = Seq::new(60).cfg_mut(|c| c.timing.twrlvl_max = 5);
        for i in 10..40 {
            s.c[i].wrlvl_en = true;
        }
        s.r[10 + k].wrlvl_resp = 0xff;
        s.r[11 + k].wrlvl_resp = 0xff;
        s
    };
    pair("twrlvl_max", "DFI-TRN-7", mk(5), mk(6));
    let mk = |k: usize| {
        let mut s = Seq::new(60).cfg_mut(|c| c.timing.trdlvl_max = 5);
        for i in 10..40 {
            s.c[i].rdlvl_en = true;
        }
        s.r[10 + k].rdlvl_resp = 0xff;
        s.r[11 + k].rdlvl_resp = 0xff;
        s
    };
    pair("trdlvl_max", "DFI-TRN-7", mk(5), mk(6));
    // DFI-TRN-12: READs at least trdlvl_rr DFI clocks (x4 phases) apart during read leveling
    let rr = t.trdlvl_rr as usize * 4;
    let mk = |gap: usize| {
        let mut s = Seq::new(90);
        for i in 20..60 {
            s.c[i].rdlvl_en = true;
        }
        s.read(80);
        s.read(80 + gap);
        s
    };
    pair("trdlvl_rr", "DFI-TRN-12", mk(rr), mk(rr - 1));
}
