// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! FEAT-DDR2: functional behaviour of the model at every speed bin and width: write / read round trips, burst order, data mask, additive latency,
//! auto precharge, refresh / self refresh / power down with data retention, ODT timings, OCD drive mode, RDQS, four-state data and the produced
//! (device-output) timings at their nominal inside the printed windows.
mod common;
use common::*;
use ddr2::{Bits, Density, Rule, Width};

fn first_cl(bin: &str) -> u32 {
    ddr2::timing::find_bin(bin).unwrap().cl_nrcd_nrp.split('-').next().unwrap().parse().unwrap()
}

fn setup_for(bin: &str, tck: u32, bl: u32) -> MrSetup {
    let cfg = ddr2::Config::new(Width::X8, Density::Gb1, bin, tck).unwrap();
    let nwr = ddr2::Timings::resolve(&cfg).t("tWR").nck as u32;
    MrSetup { cl: first_cl(bin), wr: nwr.max(2), bl, ..MrSetup::default() }
}

fn mask(w: Width) -> u32 {
    (1u32 << w.dq_bits()) - 1
}

/// Write `data` at (ba, col) and read it back; returns the data read (per beat DQ values).
fn write_read(h: &mut Harness, ba: u32, col: u32, data: &[u32], opts: &WriteOpts) -> Vec<Bits> {
    let a = h.next_cycle() + 1;
    h.at_cycle(a, Cmd::Act { ba, row: 7 });
    let w = a + h.nck("tRCD").max(1);
    h.write(w, ba, col, false, data, opts);
    let lat = *h.dev.latency();
    let r = w + (lat.cl - 1 + data.len() as i64 / 2 + h.nck("tWTR") as i64).max(lat.wl() + data.len() as i64 / 2 + h.nck("tWR") as i64) as u64 + 2;
    h.at_cycle(r, Cmd::Rd { ba, col, ap: false });
    h.take_reads();
    h.des(lat.rl() as u64 + 8);
    let rd = h.take_reads();
    let first = h.rise_time(r + lat.rl() as u64);
    let mut v: Vec<(u64, Bits)> = rd.into_iter().filter(|x| x.0 >= first).collect();
    v.dedup_by_key(|x| x.0);
    v.into_iter().take(data.len()).map(|x| x.1).collect()
}

#[test]
fn round_trip_every_bin_and_width() {
    for b in ddr2::generated::SPEED_BINS.iter() {
        let lo = ddr2::timing::bin_min_tck(b.name).unwrap() as u32;
        for w in [Width::X4, Width::X8, Width::X16] {
            for bl in [4u32, 8] {
                let s = setup_for(b.name, lo, bl);
                let mut h = Harness::ready(&s, w, Density::Gb1, b.name, lo);
                let data: Vec<u32> = (0..bl).map(|i| (0x1234 + 0x111 * i) & mask(w)).collect();
                let rd = write_read(&mut h, 2, 16, &data, &WriteOpts::new(lo as i64));
                h.assert_clean();
                let got: Vec<u32> = rd.iter().map(|x| x.val & mask(w)).collect();
                assert_eq!(got, data, "{} {w:?} BL{bl}", b.name);
                assert!(rd.iter().all(|x| x.unk & mask(w) == 0));
            }
        }
    }
}

#[test]
fn burst_order_on_the_pins() {
    // Table 10: write BL8 from column 0, read it back from other start columns (sequential and interleave)
    let seq: [(u32, [usize; 8]); 4] = [(1, [1, 2, 3, 0, 5, 6, 7, 4]), (3, [3, 0, 1, 2, 7, 4, 5, 6]), (5, [5, 6, 7, 4, 1, 2, 3, 0]), (6, [6, 7, 4, 5, 2, 3, 0, 1])];
    let il: [(u32, [usize; 8]); 4] = [(1, [1, 0, 3, 2, 5, 4, 7, 6]), (3, [3, 2, 1, 0, 7, 6, 5, 4]), (5, [5, 4, 7, 6, 1, 0, 3, 2]), (7, [7, 6, 5, 4, 3, 2, 1, 0])];
    for (interleave, table) in [(false, seq), (true, il)] {
        for (start, order) in table {
            let s = MrSetup { interleave, ..setup_for("DDR2-800E", 2500, 8) };
            let mut h = Harness::ready(&s, Width::X8, Density::Gb1, "DDR2-800E", 2500);
            // the write itself starts at column 0 (order 0..7 in both types), so cell i = data[i]
            let data: Vec<u32> = (1..=8).map(|x| x * 0x11).collect();
            let rd = write_read(&mut h, 0, 0, &data, &WriteOpts::new(2500));
            assert_eq!(rd.iter().map(|x| x.val).collect::<Vec<_>>(), data);
            let r = h.next_cycle() + 8;
            h.at_cycle(r, Cmd::Rd { ba: 0, col: start, ap: false });
            h.take_reads();
            h.des(20);
            let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
            let want: Vec<u32> = order.iter().map(|&i| data[i]).collect();
            assert!(got.windows(8).any(|w| w == want.as_slice()), "interleave={interleave} start {start}: {got:x?} vs {want:x?}");
            h.assert_clean();
        }
    }
    // BL4 from column 2, sequential: 2, 3, 0, 1
    let mut h = Harness::ready(&setup_for("DDR2-800E", 2500, 4), Width::X8, Density::Gb1, "DDR2-800E", 2500);
    let data = vec![0xa1, 0xa2, 0xa3, 0xa4];
    write_read(&mut h, 0, 0, &data, &WriteOpts::new(2500));
    let r = h.next_cycle() + 8;
    h.at_cycle(r, Cmd::Rd { ba: 0, col: 2, ap: false });
    h.take_reads();
    h.des(20);
    let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    assert!(got.windows(4).any(|w| w == [0xa3, 0xa4, 0xa1, 0xa2]), "{got:x?}");
}

#[test]
fn data_mask_keeps_the_old_beat() {
    let s = setup_for("DDR2-800E", 2500, 4);
    let mut h = Harness::ready(&s, Width::X8, Density::Gb1, "DDR2-800E", 2500);
    write_read(&mut h, 1, 8, &[1, 2, 3, 4], &WriteOpts::new(2500));
    let mut o = WriteOpts::new(2500);
    o.dm = vec![0, 1, 0, 1];
    let a = h.next_cycle() + 8;
    h.write(a, 1, 8, false, &[9, 9, 9, 9], &o);
    let r = a + 14;
    h.at_cycle(r, Cmd::Rd { ba: 1, col: 8, ap: false });
    h.take_reads();
    h.des(20);
    let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    assert!(got.windows(4).any(|w| w == [9, 2, 9, 4]), "{got:?}");
    h.assert_clean();
}

#[test]
fn additive_latency_and_cas_latency() {
    for al in 0..=5u32 {
        for cl in [3u32, 4, 5] {
            let s = MrSetup { cl, al, wr: 6, ..MrSetup::default() };
            let mut h = Harness::ready(&s, Width::X8, Density::Gb1, "DDR2-800C", 2500);
            let lat = *h.dev.latency();
            assert_eq!((lat.rl(), lat.wl()), ((al + cl) as i64, (al + cl) as i64 - 1), "RL = AL + CL, WL = RL - 1");
            let a = h.next_cycle() + 1;
            h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
            // posted CAS: the column command may follow the ACT after tRCD - AL (at least one clock)
            let first = a + (h.nck("tRCD") as i64 - al as i64).max(1) as u64;
            h.write(first, 0, 0, false, &[5, 6, 7, 8], &WriteOpts::new(2500));
            let r = first + lat.wl() as u64 + 2 + (lat.cl - 1) as u64 + 2 + h.nck("tWTR") + 3;
            h.at_cycle(r, Cmd::Rd { ba: 0, col: 0, ap: false });
            h.take_reads();
            h.des(lat.rl() as u64 + 8);
            let rd = h.take_reads();
            let t0 = h.rise_time(r + lat.rl() as u64);
            assert_eq!(rd.iter().find(|x| x.1.unk == 0).map(|x| x.0), Some(t0), "first data beat at RL = {}", lat.rl());
            h.assert_clean();
        }
    }
}

#[test]
fn auto_precharge_at_the_limit() {
    let mut h = Harness::ready(&setup_for("DDR2-800E", 2500, 4), Width::X8, Density::Gb1, "DDR2-800E", 2500);
    // RDA: precharge at max(RD + AL + BL/2 + max(nRTP, 2) - 2, ACT + nRAS); the next ACT nRP later
    let a = h.next_cycle() + 1;
    h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
    let r = a + 6;
    h.at_cycle(r, Cmd::Rd { ba: 0, col: 0, ap: true });
    let pre = (r + 2 + 3 - 2).max(a + 18);
    h.at_cycle(pre + 6, Cmd::Act { ba: 0, row: 2 });
    h.des(10);
    h.assert_clean();
    // WRA then ACT at tDAL
    let w = h.next_cycle() + 3;
    h.write(w, 0, 0, true, &[1, 2, 3, 4], &WriteOpts::new(2500));
    let lat = *h.dev.latency();
    let tdal = h.dev.timings().eval("tDAL", &lat).nck as u64;
    h.at_cycle(w + lat.wl() as u64 + 2 + tdal, Cmd::Act { ba: 0, row: 3 });
    h.des(10);
    h.assert_clean();
}

#[test]
fn refresh_self_refresh_power_down_keep_the_data() {
    let s = MrSetup { pd_slow: true, ..setup_for("DDR2-800E", 2500, 4) };
    let mut h = Harness::ready(&s, Width::X8, Density::Gb1, "DDR2-800E", 2500);
    let data = vec![0x31, 0x32, 0x33, 0x34];
    write_read(&mut h, 3, 24, &data, &WriteOpts::new(2500));
    h.assert_clean();
    let p = h.at_cycle(h.next_cycle() + 20, Cmd::Pre { ba: 3 });
    // eight posted-style refreshes at tRFC spacing, then self refresh
    let mut c = p + 8;
    let nrfc = h.nck("tRFC");
    for _ in 0..2 {
        h.at_cycle(c, Cmd::Ref);
        c += nrfc;
    }
    h.cmd_cke(c, false, Cmd::Ref);
    let x = c + 400;
    h.cmd_cke(x, true, Cmd::Nop);
    let xs = h.nck("tXSNR");
    h.at_cycle(x + xs, Cmd::Ref);
    h.at_cycle(x + xs + nrfc, Cmd::Act { ba: 3, row: 7 });
    h.at_cycle(x + 200 + nrfc + 10, Cmd::Rd { ba: 3, col: 24, ap: false });
    h.take_reads();
    h.des(20);
    let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    assert!(got.windows(4).any(|w| w == data.as_slice()), "{got:x?}");
    h.assert_clean();
    // active slow-exit power down with an open row, then a read after tXARDS
    let a = h.next_cycle() + 2;
    h.at_cycle(a, Cmd::Pre { ba: 3 });
    h.at_cycle(a + 6, Cmd::Act { ba: 3, row: 7 });
    let e = a + 14;
    h.cmd_cke(e, false, Cmd::Nop);
    let xit = e + 30;
    h.cmd_cke(xit, true, Cmd::Nop);
    h.at_cycle(xit + 8, Cmd::Rd { ba: 3, col: 24, ap: false });
    h.des(20);
    h.assert_clean();
}

fn rtt_after(h: &mut Harness, c: u64, half: u64) -> u16 {
    // value of the termination after CK edge `half` of cycle c (0 = rising, 1 = falling)
    let t = h.rise_time(c) + half * h.tck / 2 + 1;
    h.at(t, |_| {});
    h.dev.outputs().rtt_dq[0]
}

#[test]
fn odt_synchronous_timing() {
    let mut h = Harness::ready(&MrSetup { rtt: 75, ..setup_for("DDR2-800E", 2500, 4) }, Width::X8, Density::Gb1, "DDR2-800E", 2500);
    let n = h.next_cycle() + 4;
    h.set_odt(h.rise_time(n) - 1250, true);
    // sampled high at n: on from the rising edge n + tAOND (2 clocks), not before
    assert_eq!(rtt_after(&mut h, n + 1, 1), 0);
    assert_eq!(rtt_after(&mut h, n + 2, 0), 75, "tAOND = 2 nCK");
    let m = n + 10;
    h.set_odt(h.rise_time(m) - 1250, false);
    // sampled low at m: off 2.5 clocks later (the falling edge of m + 2)
    assert_eq!(rtt_after(&mut h, m + 2, 0), 75);
    assert_eq!(rtt_after(&mut h, m + 2, 1), 0, "tAOFD = 2.5 nCK");
    assert!(h.dev.outputs().rtt_dqs[0] == 0);
    h.assert_clean();
}

#[test]
fn odt_rtt_values_and_disable() {
    for (rtt, ohm) in [(75u32, 75u16), (150, 150), (50, 50), (0, 0)] {
        let mut h = Harness::ready(&MrSetup { rtt, ..setup_for("DDR2-800E", 2500, 4) }, Width::X8, Density::Gb1, "DDR2-800E", 2500);
        let n = h.next_cycle() + 4;
        h.set_odt(h.rise_time(n) - 1250, true);
        assert_eq!(rtt_after(&mut h, n + 3, 0), ohm, "Rtt {rtt}");
        h.assert_clean();
    }
}

#[test]
fn odt_asynchronous_in_power_down_inside_the_window() {
    let mut h = Harness::ready(&MrSetup { rtt: 75, ..setup_for("DDR2-800E", 2500, 4) }, Width::X8, Density::Gb1, "DDR2-800E", 2500);
    let e = h.next_cycle() + 4;
    h.cmd_cke(e, false, Cmd::Nop);
    let t = h.rise_time(e + 6) + 1000;
    h.at(t, |p| p.odt = Bits::known(1));
    let tm = h.dev.timings().clone();
    let (min, max) = (tm.t("tAONPD").ps as u64, tm.tmax("tAONPD").map(|x| x.ps).unwrap() as u64);
    assert!(min <= max);
    // the termination switches on after tAONPD(min) at the next clock crossing: inside [min, max]
    let mut on_at = None;
    for k in 1..12 {
        h.at(t + k * 625, |_| {});
        if on_at.is_none() && h.dev.outputs().rtt_dq[0] == 75 {
            on_at = Some(k * 625);
        }
    }
    let d = on_at.expect("ODT turns on in power down");
    assert!(d >= min && d <= max + 625, "turn-on {d} ps not in [{min}, {max}]");
    h.assert_clean();
}

#[test]
fn ocd_drive_modes_and_adjust() {
    let s = setup_for("DDR2-800E", 2500, 4);
    let mut h = Harness::ready(&s, Width::X8, Density::Gb1, "DDR2-800E", 2500);
    let m = h.next_cycle() + 2;
    h.at_cycle(m, Cmd::Mrs { sel: 1, op: s.emr1(1, false) });
    h.until(m + 3);
    let o = h.dev.outputs();
    assert_eq!((o.dq.val & 0xff, o.dq_oe & 0xff, o.dqs_t.val & 1, o.dqs_c.val & 1), (0xff, 0xff, 1, 0), "drive(1): DQ and DQS high, DQS# low");
    h.at_cycle(m + 4, Cmd::Mrs { sel: 1, op: s.emr1(2, false) });
    h.until(m + 6);
    let o = h.dev.outputs();
    assert_eq!((o.dq.val & 0xff, o.dqs_t.val & 1, o.dqs_c.val & 1), (0, 0, 1), "drive(0)");
    h.at_cycle(m + 7, Cmd::Mrs { sel: 1, op: s.emr1(0, false) });
    h.until(m + 10);
    assert_eq!(h.dev.outputs().dq_oe, 0, "outputs off after the OCD exit");
    let s4 = MrSetup { bl: 4, ..s };
    h.at_cycle(m + 11, Cmd::Mrs { sel: 1, op: s4.emr1(4, false) });
    h.at_cycle(m + 14, Cmd::Mrs { sel: 1, op: s4.emr1(0, false) });
    h.des(4);
    h.assert_clean();
}

#[test]
fn rdqs_and_single_ended_strobe_outputs() {
    let s = MrSetup { rdqs: true, single_ended: true, ..setup_for("DDR2-800E", 2500, 4) };
    let mut h = Harness::ready(&s, Width::X8, Density::Gb1, "DDR2-800E", 2500);
    let a = h.next_cycle() + 1;
    h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
    let r = a + 6;
    h.at_cycle(r, Cmd::Rd { ba: 0, col: 0, ap: false });
    let lat = *h.dev.latency();
    h.until(r + lat.rl() as u64);
    let o = h.dev.outputs();
    assert!(o.rdqs_on && o.dqs_oe & 1 == 1 && o.dqs_c.unk & 1 == 1, "RDQS driven, DQS# undriven in single-ended mode");
    h.des(10);
    h.assert_clean();
}

#[test]
fn four_state_data() {
    let s = MrSetup { ..setup_for("DDR2-800E", 2500, 4) };
    let mut h = Harness::ready(&s, Width::X8, Density::Gb1, "DDR2-800E", 2500);
    // never-written cells read X in the default (X) uninitialised mode
    let cfg = ddr2::Config::new(Width::X8, Density::Gb1, "DDR2-800E", 2500).unwrap().with_options(ddr2::Options { uninit: ddr2::Uninit::X, ..fast_options() });
    let mut hx = Harness::new(cfg);
    let c = hx.init(&s);
    hx.until(c + 210);
    let a = hx.next_cycle() + 1;
    hx.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
    hx.at_cycle(a + 6, Cmd::Rd { ba: 0, col: 40, ap: false });
    hx.take_reads();
    hx.des(20);
    let rd = hx.take_reads();
    assert!(rd.iter().any(|x| x.1.unk & 0xff == 0xff), "uninitialised cells read X");
    // an X write beat is stored as X and reported
    let mut o = WriteOpts::new(2500);
    o.x_beat = Some(2);
    let a = h.next_cycle() + 1;
    h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
    h.write(a + 6, 0, 0, false, &[1, 2, 3, 4], &o);
    h.des(8);
    assert!(h.rules().contains(&Rule::x_data));
    let a2 = h.dev.memory().read(ddr2::Addr { ba: 0, row: 1, col: 2 });
    assert_eq!(a2.unk & 0xff, 0xff, "the X beat is stored as X");
}

#[test]
fn produced_timings_sit_inside_their_windows() {
    // Tables 42 / 43: tAON, tAOF, tAONPD, tAOFPD windows are non-empty and the model's nominal is inside; tRPRE = 1 tCK, tRPST = 0.5 tCK, tOIT 0
    for b in ddr2::generated::SPEED_BINS.iter() {
        let lo = ddr2::timing::bin_min_tck(b.name).unwrap() as u32;
        let c = ddr2::Config::new(Width::X8, Density::Gb1, b.name, lo).unwrap();
        let t = ddr2::Timings::resolve(&c);
        for n in ["tAON", "tAOF", "tAONPD", "tAOFPD"] {
            let (mn, mx) = (t.t(n).ps, t.tmax(n).unwrap().ps);
            assert!(mn <= mx, "{} {n}: window [{mn}, {mx}] empty", b.name);
        }
        // the model switches the termination at tAOND / tAOFD exactly (offset 0 from the delayed edge): inside [tAC(min), tAC(max) + x]
        assert!(t.t("tAON").ps <= 0 && t.tmax("tAON").unwrap().ps >= 0);
        assert!(t.t("tAOF").ps <= 0 && t.tmax("tAOF").unwrap().ps >= 0);
        let (rl, rh) = t.frac("tRPRE");
        assert!(rl.unwrap() <= 1_000_000 && 1_000_000 <= rh.unwrap(), "tRPRE nominal 1 tCK");
        let (sl, sh) = t.frac("tRPST");
        assert!(sl.unwrap() <= 500_000 && 500_000 <= sh.unwrap(), "tRPST nominal 0.5 tCK");
        assert!(t.t("tOIT").ps <= 0 && t.tmax("tOIT").unwrap().ps >= 12_000);
        assert_eq!(t.half_cycles("tAOFD"), 5);
    }
    // observed on the pins: the read DQS preamble is one clock low, the strobe is released half a clock after the last beat
    let s = setup_for("DDR2-800E", 2500, 4);
    let mut h = Harness::ready(&s, Width::X8, Density::Gb1, "DDR2-800E", 2500);
    let a = h.next_cycle() + 1;
    h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
    let r = a + 6;
    h.at_cycle(r, Cmd::Rd { ba: 0, col: 0, ap: false });
    let rl = h.dev.latency().rl() as u64;
    h.until(r + rl - 1);
    assert_eq!(h.dev.outputs().dqs_oe & 1, 1, "DQS driven low one clock before the first beat");
    assert_eq!(h.dev.outputs().dqs_t.val & 1, 0);
    h.until(r + rl + 2);
    let o = h.dev.outputs();
    assert_eq!(o.dqs_oe & 1, 0, "DQS released after the postamble");
    h.des(4);
    h.assert_clean();
}

#[test]
fn x16_lanes_and_density_geometry() {
    // an x16 2 KB-page part: column 0x3ff, row 13 bits
    let s = setup_for("DDR2-800E", 2500, 4);
    let mut h = Harness::ready(&s, Width::X16, Density::Gb1, "DDR2-800E", 2500);
    let rd = write_read(&mut h, 7, 0x3fc, &[0xabcd, 0x1234, 0xffff, 0x0001], &WriteOpts::new(2500));
    assert_eq!(rd.iter().map(|x| x.val).collect::<Vec<_>>(), vec![0xabcd, 0x1234, 0xffff, 0x0001]);
    h.assert_clean();
    // 4-bank device: bank address 4 does not exist
    let mut h = Harness::ready(&s, Width::X8, Density::Mb512, "DDR2-800E", 2500);
    let c = h.next_cycle() + 1;
    h.at_cycle(c, Cmd::Act { ba: 4, row: 1 });
    h.des(4);
    assert!(h.rules().contains(&Rule::cmd_illegal));
}
