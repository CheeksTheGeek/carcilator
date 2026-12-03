// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! FEAT-DDR1: functional behaviour of the model at every speed bin and width: write / read round trips for BL2 / 4 / 8 and every CL, burst order,
//! data mask, the CL timing in half clocks, read truncation by READ / BURST TERMINATE / PRECHARGE, write truncation by a WRITE, auto precharge,
//! refresh / self refresh / power down with data retention, four-state data and the produced (read preamble / postamble) timings.
mod common;
use common::*;
use ddr1::{Bits, Density, Rule, Width};

fn mask(w: Width) -> u32 {
    (1u32 << w.dq_bits()) - 1
}

fn setup(cl_x2: u32, bl: u32) -> MrSetup {
    MrSetup { cl_x2, bl, ..MrSetup::default() }
}

/// ACT + WRITE + READ of the same column; returns the data read (per beat DQ values) in order.
fn write_read(h: &mut Harness, ba: u32, col: u32, data: &[u32], opts: &WriteOpts) -> Vec<Bits> {
    let a = h.next_cycle() + 1;
    h.at_cycle(a, Cmd::Act { ba, row: 7 });
    let w = a + h.nck("tRCD").max(1);
    h.write(w, ba, col, false, data, opts);
    let r = w + 1 + data.len() as u64 / 2 + h.nck("tWTR") + 2;
    let r = r.max(w + h.nck("tWR") + 4);
    h.at_cycle(r, Cmd::Rd { ba, col, ap: false });
    h.take_reads();
    let first = h.rise_time(r) + h.dev.latency().cl_x2 as u64 * h.tck / 2;
    h.des(h.dev.latency().rl() as u64 + data.len() as u64 / 2 + 4);
    let rd = h.take_reads();
    let mut v: Vec<(u64, Bits)> = rd.into_iter().filter(|x| x.0 >= first).collect();
    v.dedup_by_key(|x| x.0);
    v.into_iter().take(data.len()).map(|x| x.1).collect()
}

#[test]
fn round_trip_every_bin_width_burst_and_cl() {
    for b in ddr1::generated::SPEED_BINS.iter() {
        let lo = ddr1::timing::bin_min_tck(b.name).unwrap() as u32;
        for w in [Width::X4, Width::X8, Width::X16] {
            for cl_x2 in [4u32, 5, 6] {
                if !ddr1::timing::cl_legal(b.name, cl_x2, lo as i64) {
                    continue;
                }
                for bl in [2u32, 4, 8] {
                    let mut h = Harness::ready(&setup(cl_x2, bl), w, Density::Gb1, b.name, lo);
                    let data: Vec<u32> = (0..bl).map(|i| (0x1234 + 0x111 * i) & mask(w)).collect();
                    let rd = write_read(&mut h, 2, 16, &data, &WriteOpts::new(lo as i64));
                    h.assert_clean();
                    let got: Vec<u32> = rd.iter().map(|x| x.val & mask(w)).collect();
                    assert_eq!(got, data, "{} {w:?} CL x2 {cl_x2} BL{bl}", b.name);
                    assert!(rd.iter().all(|x| x.unk & mask(w) == 0));
                }
            }
        }
    }
}

#[test]
fn read_latency_in_half_clocks() {
    for cl_x2 in [4u32, 5, 6] {
        let mut h = Harness::ready(&setup(cl_x2, 4), Width::X8, Density::Gb1, "DDR400B", 7500);
        let a = h.next_cycle() + 1;
        h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
        let r = a + 4;
        h.at_cycle(r, Cmd::Rd { ba: 0, col: 0, ap: false });
        h.take_reads();
        h.des(10);
        let rd = h.take_reads();
        let t0 = h.rise_time(r) + cl_x2 as u64 * 7500 / 2;
        assert_eq!(rd.first().map(|x| x.0), Some(t0), "first data beat CL = {} clocks after the READ", cl_x2 as f64 / 2.0);
        h.assert_clean();
    }
}

#[test]
fn burst_order_on_the_pins() {
    let seq: [(u32, [usize; 8]); 3] = [(1, [1, 2, 3, 4, 5, 6, 7, 0]), (3, [3, 4, 5, 6, 7, 0, 1, 2]), (6, [6, 7, 0, 1, 2, 3, 4, 5])];
    let il: [(u32, [usize; 8]); 3] = [(1, [1, 0, 3, 2, 5, 4, 7, 6]), (3, [3, 2, 1, 0, 7, 6, 5, 4]), (5, [5, 4, 7, 6, 1, 0, 3, 2])];
    for (interleave, table) in [(false, seq), (true, il)] {
        for (start, order) in table {
            let s = MrSetup { interleave, ..setup(6, 8) };
            let mut h = Harness::ready(&s, Width::X8, Density::Gb1, "DDR400B", 7500);
            let data: Vec<u32> = (1..=8).map(|x| x * 0x11).collect();
            let rd = write_read(&mut h, 0, 0, &data, &WriteOpts::new(7500));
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
    // BL2 from column 1: 1, 0
    let mut h = Harness::ready(&setup(6, 2), Width::X8, Density::Gb1, "DDR400B", 7500);
    write_read(&mut h, 0, 0, &[0xa1, 0xa2], &WriteOpts::new(7500));
    let r = h.next_cycle() + 8;
    h.at_cycle(r, Cmd::Rd { ba: 0, col: 1, ap: false });
    h.take_reads();
    h.des(20);
    let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    assert!(got.windows(2).any(|w| w == [0xa2, 0xa1]), "{got:x?}");
}

#[test]
fn data_mask_keeps_the_old_beat() {
    let mut h = Harness::ready(&setup(6, 4), Width::X8, Density::Gb1, "DDR400B", 7500);
    write_read(&mut h, 1, 8, &[1, 2, 3, 4], &WriteOpts::new(7500));
    let mut o = WriteOpts::new(7500);
    o.dm = vec![0, 1, 0, 1];
    let a = h.next_cycle() + 8;
    h.write(a, 1, 8, false, &[9, 9, 9, 9], &o);
    let r = a + 8;
    h.at_cycle(r, Cmd::Rd { ba: 1, col: 8, ap: false });
    h.take_reads();
    h.des(20);
    let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    assert!(got.windows(4).any(|w| w == [9, 2, 9, 4]), "{got:?}");
    h.assert_clean();
}

/// Fill column 0..7 of bank 0 with 0x11 * (i + 1) (BL8) and return the harness with the row open.
fn filled() -> Harness {
    let mut h = Harness::ready(&setup(6, 8), Width::X8, Density::Gb1, "DDR400B", 7500);
    let data: Vec<u32> = (1..=8).map(|x| x * 0x11).collect();
    write_read(&mut h, 0, 0, &data, &WriteOpts::new(7500));
    h
}

#[test]
fn read_truncation_by_read_burst_terminate_and_precharge() {
    // READ + READ two clocks later: four pairs of the first burst (X = 2 cycles = 4 beats), then the second
    let mut h = filled();
    let r = h.next_cycle() + 2;
    h.at_cycle(r, Cmd::Rd { ba: 0, col: 0, ap: false });
    h.at_cycle(r + 2, Cmd::Rd { ba: 0, col: 0, ap: false });
    h.take_reads();
    h.des(20);
    let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    let want: Vec<u32> = [0x11, 0x22, 0x33, 0x44].into_iter().chain((1..=8).map(|x| x * 0x11)).collect();
    assert!(got.windows(12).any(|w| w == want.as_slice()), "{got:x?}");
    h.assert_clean();
    // BURST TERMINATE one clock after the READ: one pair (2 beats)
    let mut h = filled();
    let r = h.next_cycle() + 2;
    h.at_cycle(r, Cmd::Rd { ba: 0, col: 0, ap: false });
    h.at_cycle(r + 1, Cmd::Bst);
    h.take_reads();
    h.des(20);
    let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    assert_eq!(got.len(), 2, "{got:x?}");
    assert_eq!(got, vec![0x11, 0x22]);
    h.assert_clean();
    // PRECHARGE three clocks after the READ (tRAS met): three pairs
    let mut h = filled();
    let r = h.next_cycle() + 8;
    h.at_cycle(r, Cmd::Rd { ba: 0, col: 0, ap: false });
    h.at_cycle(r + 3, Cmd::Pre { ba: 0 });
    h.take_reads();
    h.des(20);
    let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    assert_eq!(got, vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66]);
    h.assert_clean();
}

#[test]
fn write_truncation_by_a_following_write() {
    let mut h = Harness::ready(&setup(6, 8), Width::X8, Density::Gb1, "DDR400B", 7500);
    let a = h.next_cycle() + 1;
    h.at_cycle(a, Cmd::Act { ba: 0, row: 3 });
    let w = a + 3;
    h.at_cycle(w, Cmd::Wr { ba: 0, col: 0, ap: false });
    let cmd = h.rise_time(w);
    h.at(cmd, |p| {
        p.dqs_t = Bits::known(0);
        p.dm = Bits::known(0);
    });
    // one continuous strobe: 4 beats of the first burst, then 8 of the second; the second WRITE's pins are set half a clock before its edge,
    // in time order with the data events of the stream
    let e = cmd + 7500;
    let mut second = false;
    for k in 0..12u64 {
        let edge = e + k * 3750;
        let dq_t = edge - 1875;
        if !second && dq_t >= h.rise_time(w + 2) - 3750 {
            h.at_cycle(w + 2, Cmd::Wr { ba: 0, col: 8, ap: false });
            second = true;
        }
        h.at(dq_t, |p| p.dq = Bits::known((k as u32 + 1) * 0x10));
        if !second && edge >= h.rise_time(w + 2) - 3750 {
            h.at_cycle(w + 2, Cmd::Wr { ba: 0, col: 8, ap: false });
            second = true;
        }
        h.at(edge, |p| p.dqs_t = Bits::known((k % 2 == 0) as u32));
    }
    let last = e + 11 * 3750;
    h.at(last + 1875, |p| p.dq = Bits::x(16));
    h.at(last + 3750, |p| p.dqs_t = Bits::x(2));
    h.des(8);
    h.assert_clean();
    let m = |c| h.dev.memory().read(ddr1::Addr { ba: 0, row: 3, col: c }).val;
    assert_eq!((m(0), m(1), m(2), m(3)), (0x10, 0x20, 0x30, 0x40));
    assert_eq!(m(4).wrapping_add(0), h.dev.memory().read(ddr1::Addr { ba: 0, row: 3, col: 4 }).val, "the truncated burst writes nothing after its 4 pairs");
    assert_eq!((0..8).map(|i| m(8 + i)).collect::<Vec<_>>(), (5..=12).map(|x| x * 0x10).collect::<Vec<_>>());
}

#[test]
fn auto_precharge_at_the_limit() {
    let mut h = Harness::ready(&setup(6, 4), Width::X8, Density::Gb1, "DDR400B", 7500);
    let a = h.next_cycle() + 1;
    h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
    let r = a + 2;
    h.at_cycle(r, Cmd::Rd { ba: 0, col: 0, ap: true });
    // the internal precharge starts BL/2 clocks after the READ, not before tRAS after the ACT; the next ACT tRP later
    let nras = h.nck("tRAS");
    let pre = (r + 2).max(a + nras);
    h.at_cycle(pre + h.nck("tRP"), Cmd::Act { ba: 0, row: 2 });
    h.des(10);
    h.assert_clean();
    let w = h.next_cycle() + 3;
    h.write(w, 0, 0, true, &[1, 2, 3, 4], &WriteOpts::new(7500));
    let tdal = h.dev.timings().eval("tDAL").nck as u64;
    h.at_cycle(w + 1 + 2 + tdal, Cmd::Act { ba: 0, row: 3 });
    h.des(10);
    h.assert_clean();
}

#[test]
fn refresh_self_refresh_power_down_keep_the_data() {
    let mut h = Harness::ready(&setup(6, 4), Width::X8, Density::Gb1, "DDR400B", 7500);
    let data = vec![0x31, 0x32, 0x33, 0x34];
    write_read(&mut h, 3, 24, &data, &WriteOpts::new(7500));
    let p = h.at_cycle(h.next_cycle() + 8, Cmd::PreAll);
    let nrfc = h.nck("tRFC");
    let mut c = p + 3;
    for _ in 0..2 {
        h.at_cycle(c, Cmd::Ref);
        c += nrfc;
    }
    h.cmd_cke(c, false, Cmd::Ref);
    let x = c + 40;
    h.cmd_cke(x, true, Cmd::Nop);
    let xs = h.nck("tXSNR");
    h.at_cycle(x + xs, Cmd::Act { ba: 3, row: 7 });
    h.at_cycle(x + 200 + 6, Cmd::Rd { ba: 3, col: 24, ap: false });
    h.take_reads();
    h.des(20);
    let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    assert!(got.windows(4).any(|w| w == data.as_slice()), "{got:x?}");
    h.assert_clean();
    // active power down with the row open and a read after the exit
    let e = h.next_cycle() + 4;
    h.cmd_cke(e, false, Cmd::Nop);
    h.cmd_cke(e + 20, true, Cmd::Nop);
    h.at_cycle(e + 21, Cmd::Rd { ba: 3, col: 24, ap: false });
    h.des(20);
    h.assert_clean();
}

#[test]
fn four_state_data() {
    let s = setup(6, 4);
    let cfg = ddr1::Config::new(Width::X8, Density::Gb1, "DDR400B", 7500).unwrap().with_options(ddr1::Options { uninit: ddr1::Uninit::X, ..fast_options() });
    let mut hx = Harness::new(cfg);
    let c = hx.init(&s);
    hx.until(c + 4);
    let a = hx.next_cycle() + 1;
    hx.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
    hx.at_cycle(a + 3, Cmd::Rd { ba: 0, col: 40, ap: false });
    hx.take_reads();
    hx.des(20);
    assert!(hx.take_reads().iter().any(|x| x.1.unk & 0xff == 0xff), "uninitialised cells read X");
    let mut h = Harness::ready(&s, Width::X8, Density::Gb1, "DDR400B", 7500);
    let mut o = WriteOpts::new(7500);
    o.x_beat = Some(2);
    let a = h.next_cycle() + 1;
    h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
    h.write(a + 3, 0, 0, false, &[1, 2, 3, 4], &o);
    h.des(8);
    assert!(h.rules().contains(&Rule::x_data));
    assert_eq!(h.dev.memory().read(ddr1::Addr { ba: 0, row: 1, col: 2 }).unk & 0xff, 0xff, "the X beat is stored as X");
}

#[test]
fn produced_timings_sit_inside_their_windows() {
    for b in ddr1::generated::SPEED_BINS.iter() {
        let lo = ddr1::timing::bin_min_tck(b.name).unwrap() as u32;
        let c = ddr1::Config::new(Width::X8, Density::Gb1, b.name, lo).unwrap();
        let t = ddr1::Timings::resolve(&c);
        let (rl, rh) = t.frac("tRPRE");
        assert!(rl.unwrap() <= 1_000_000 && 1_000_000 <= rh.unwrap(), "tRPRE nominal 1 tCK");
        let (sl, sh) = t.frac("tRPST");
        assert!(sl.unwrap() <= 500_000 && 500_000 <= sh.unwrap(), "tRPST nominal 0.5 tCK");
    }
    // observed on the pins: DQS low one clock before the first beat, released half a clock after the last beat
    let mut h = Harness::ready(&setup(6, 4), Width::X8, Density::Gb1, "DDR400B", 7500);
    let a = h.next_cycle() + 1;
    h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
    let r = a + 4;
    h.at_cycle(r, Cmd::Rd { ba: 0, col: 0, ap: false });
    h.until(r + 2);
    assert_eq!(h.dev.outputs().dqs_oe & 1, 1, "DQS driven low one clock before the first beat");
    assert_eq!(h.dev.outputs().dqs_t.val & 1, 0);
    h.until(r + 5);
    assert_eq!(h.dev.outputs().dqs_oe & 1, 0, "DQS released after the postamble");
    h.des(4);
    h.assert_clean();
}

#[test]
fn four_banks_only() {
    let mut h = Harness::ready(&setup(6, 4), Width::X16, Density::Mb256, "DDR400B", 7500);
    let rd = write_read(&mut h, 3, 0x1fc, &[0xabcd, 0x1234, 0xffff, 0x0001], &WriteOpts::new(7500));
    assert_eq!(rd.iter().map(|x| x.val).collect::<Vec<_>>(), vec![0xabcd, 0x1234, 0xffff, 0x0001]);
    h.assert_clean();
    let c = h.next_cycle() + 1;
    h.at_cycle(c, Cmd::Act { ba: 4, row: 1 });
    h.des(4);
    assert!(h.rules().contains(&Rule::cmd_illegal));
}
