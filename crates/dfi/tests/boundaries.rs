// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Every numeric limit of the checker at its exact value: the run that meets the limit is clean, the run that misses it by one clock reports the
//! rule. "Within N cycles" is read as: the first clock in which the signal has its new level is at most N clocks after the clock of the cause
//! (docs/ref/dfi/rules-dfi6.md, "Unit conventions"). These runs are what the mutation gate (tools/dfi/mutate.sh) offsets the limits against.

mod common;

use common::*;
use dfi::{LinkCfg, MemType, Ratio};

fn lp5() -> LinkCfg {
    cfg(MemType::Lpddr5, Ratio::R1, Ratio::R4, false)
}

fn bare(c: LinkCfg) -> Tl {
    Tl::bare(c, 800)
}

fn expect(name: &str, rule: &str, ok: Tl, bad: Tl) {
    let a = ok.rules();
    assert!(a.is_empty(), "{name}: the run at the limit reports {a:?}");
    let b = bad.rules();
    assert!(b.contains(&rule), "{name}: the run one past the limit reports {b:?}, not {rule}");
}

#[test]
fn read_valid_latency() {
    let mk = |l: u64| {
        let mut t = bare(lp5());
        t.wck(0, 3000);
        t.cmd(40, 1, OP_READ);
        let j = t.en_start(false, 40);
        t.en(false, j, 4, 1);
        t.valid(j + l, 4);
        t
    };
    expect("tphy_rdlat", "DFI6-RD-4", mk(12), mk(13));
}

/// s4.8.4: with the rolling order a read whose enable starts in data phase 2 comes back on words 0 and 1 of the same DFI clock (the word pointer is 0);
/// valid words are paired with enables in order, not by the position of the word in the DFI clock (DFI6-RD-4 / RD-5).
#[test]
fn rolling_read_words_may_precede_the_phase_of_the_enable_in_the_same_clock() {
    let mut c = lp5();
    c.rolling_read = true;
    let mut t = bare(c);
    t.wck(0, 3000);
    let k = (40..48).find(|&k| t.en_start(false, k) % 4 == 2).unwrap();
    t.cmd(k, 1, OP_READ);
    let j = t.en_start(false, k);
    t.en(false, j, 4, 1);
    let b = (j / 4) as usize;
    for w in [0, 1] {
        t.phy[b].rddata_valid[w] = true;
    }
    for w in [2, 3] {
        t.phy[b + 1].rddata_valid[w] = true;
    }
    assert!(t.rules().is_empty(), "{:?}", t.rules());
    // one valid word too many is still a valid with no enable behind it
    t.phy[b + 1].rddata_valid[0] = true;
    assert!(t.rules().contains(&"DFI6-RD-5"), "{:?}", t.rules());
}

/// DFI6-WCK-3 (defined here): the WCK must be on in the data clock in which the enabled data is at the pins, `wck_wr_lead` / `wck_rd_lead` data clocks after
/// the enable clock. The clock before is not required, the clock itself is.
#[test]
fn wck_at_the_pins() {
    for write in [true, false] {
        let lead = if write { 5u64 } else { 3 };
        let mk = |from: u64| {
            let mut c = lp5();
            c.timing.wck_wr_lead = 5;
            c.timing.wck_rd_lead = 3;
            let mut t = bare(c);
            let k = 40;
            if write {
                t.cmd(k, 1, OP_WRITE);
            } else {
                t.cmd(k, 1, OP_READ);
            }
            let j = t.en_start(write, k);
            t.en(write, j, 4, 1);
            if !write {
                t.valid(j + 2, 4);
            }
            t.wck(j + from, j + lead + 4);
            t
        };
        expect(if write { "wck_wr_lead" } else { "wck_rd_lead" }, "DFI6-WCK-3", mk(lead), mk(lead + 1));
    }
}

#[test]
fn frequency_change_and_sleep_windows() {
    for sleep in [false, true] {
        let (rs, rc, name) = if sleep { ("tsleep_start", "tsleep_complete", "sleep") } else { ("tinit_start", "tinit_complete", "freq change") };
        let n = 8;
        let mk = |fall: usize, rise: usize| {
            let mut t = bare(lp5());
            t.mc_set(10, 30, |m| {
                m.init_start = true;
                m.sleep = sleep;
            });
            t.phy_set(fall, rise, |p| p.init_complete = false);
            t
        };
        expect(&format!("{rs} ({name})"), "DFI6-INIT-3", mk(10 + n, 30 + n), mk(10 + n + 1, 30 + n));
        expect(&format!("{rc} ({name})"), "DFI6-INIT-6", mk(10 + n, 30 + n), mk(10 + n, 30 + n + 1));
    }
}

#[test]
fn low_power_windows() {
    for data in [false, true] {
        let p = if data { "DFI6-LPD-" } else { "DFI6-LPC-" };
        let rule = |n: u32| -> &'static str { Box::leak(format!("{p}{n}").into_boxed_str()) };
        let mk = |req: (usize, usize), ack: Option<(usize, usize)>, wake: u8| {
            let mut t = Tl::bare(lp5(), 900);
            t.mc_set(req.0, req.1, |m| {
                if data {
                    m.lp_data_req = true;
                    m.lp_data_wakeup = wake;
                } else {
                    m.lp_ctrl_req = true;
                    m.lp_ctrl_wakeup = wake;
                }
            });
            if let Some((a, b)) = ack {
                t.phy_set(a, b, |p| {
                    if data {
                        p.lp_data_ack = true
                    } else {
                        p.lp_ctrl_ack = true
                    }
                });
            }
            t
        };
        // tlp_resp = 7: the acknowledge in the 8th clock of the request is the last legal one
        expect("tlp_resp (ack)", rule(3), mk((10, 40), Some((17, 41)), 0), mk((10, 40), Some((18, 41)), 0));
        // an unacknowledged request is asserted for at least tlp_resp clocks
        expect("tlp_resp (request length)", rule(2), mk((10, 17), None, 0), mk((10, 16), None, 0));
        // the wakeup option: the acknowledge is low at the clock `option` after the first clock of the low request
        let opts = if data { lp5().timing.tlp_data_wakeup_option } else { lp5().timing.tlp_ctrl_wakeup_option };
        for (w, o) in opts.iter().enumerate() {
            let o = *o as usize;
            expect(&format!("wakeup option {w}"), rule(5), mk((10, 30), Some((12, 30 + o)), w as u8), mk((10, 30), Some((12, 30 + o + 1)), w as u8));
        }
    }
}

#[test]
fn update_windows() {
    let mk = |len: usize| {
        let mut t = bare(lp5());
        t.mc_set(10, 10 + len, |m| m.ctrlupd_req = true);
        t
    };
    let (mn, mx) = (lp5().timing.tctrlupd_min as usize, lp5().timing.tctrlupd_max as usize);
    expect("tctrlupd_min", "DFI6-UPD-3", mk(mn), mk(mn - 1));
    expect("tctrlupd_max", "DFI6-UPD-4", mk(mx), mk(mx + 1));
    let r = lp5().timing.tphyupd_resp as usize;
    let pu = |ack: usize| {
        let mut t = bare(lp5());
        t.phy_set(10, ack + 3, |p| p.phyupd_req = true);
        t.mc_set(ack, ack + 3, |m| m.phyupd_ack = true);
        t
    };
    expect("tphyupd_resp", "DFI6-UPD-5", pu(10 + r), pu(10 + r + 1));
}

#[test]
fn phy_managed_windows() {
    let t0 = lp5().timing;
    let mk = |ack: usize, ty: u8, req_end: usize| {
        let mut tl = bare(lp5());
        tl.phy_set(10, req_end, |p| {
            p.phymngd_req = true;
            p.phymngd_type = ty;
        });
        tl.mc_set(ack, req_end + 1, |m| m.phymngd_ack = true);
        tl
    };
    let r = t0.tphymngd_resp as usize;
    expect("tphymngd_resp", "DFI6-PHM-1", mk(10 + r, 0, 10 + r + 5), mk(10 + r + 1, 0, 10 + r + 6));
    for (ty, lim) in t0.tphymngd_type.iter().enumerate() {
        let lim = *lim as usize;
        // acknowledge at 12; the request may stay asserted through clock 12 + tphymngd_typeX
        expect(&format!("tphymngd_type{ty}"), "DFI6-PHM-3", mk(12, ty as u8, 12 + lim + 1), mk(12, ty as u8, 12 + lim + 2));
    }
}

#[test]
fn message_windows() {
    let t0 = lp5().timing;
    let mk = |ack_at: usize, ack_len: usize| {
        let mut t = bare(lp5());
        t.mc_set(10, ack_at + ack_len + 2, |m| m.ctrlmsg_req = true);
        t.phy_set(ack_at, ack_at + ack_len, |p| p.ctrlmsg_ack = true);
        t
    };
    let (r, m) = (t0.tctrlmsg_resp as usize, t0.tctrlmsg_max as usize);
    expect("tctrlmsg_resp", "DFI6-MSG-1", mk(10 + r, 2), mk(10 + r + 1, 2));
    expect("tctrlmsg_max", "DFI6-MSG-3", mk(12, m), mk(12, m + 1));
}

#[test]
fn command_bus_enable_lead() {
    for lead in [0u32, 2] {
        let mut c = lp5();
        c.cmd_en = Some(lead);
        let mk = |en_at: usize| {
            let mut t = bare(c.clone());
            t.mc[en_at].cmd_en[0] = true;
            t.cmd(20, 1, OP_OTHER);
            t
        };
        expect(&format!("tphy_cmd_en {lead}"), "DFI6-CMDEN-1", mk(20 - lead as usize), mk(20 - lead as usize + 1));
        if lead > 0 {
            let late = mk(20 - lead as usize - 1);
            assert!(late.rules().contains(&"DFI6-CMDEN-1"), "an enable that is early is not the enable of tphy_cmd_en");
        }
    }
}
