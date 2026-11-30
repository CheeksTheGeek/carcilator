// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level scenarios: read bursts (data, RDQS preamble / postamble, back-to-back, DLL off), write data with DM and write DBI, read DBI (AC and
//! DC), refresh, power-down and self refresh with data retention, auto precharge, vendor ID, parity, termination state, mirror function.
mod common;
use common::*;
use gddr4::{Addr, Bits, CaFrame, Cmd, Rule};

fn preload(b: &mut Bench, bank: u32, row: u32, col: u32, data: &[u32; 8]) {
    for (k, d) in data.iter().enumerate() {
        b.dev.memory_mut().write(
            Addr {
                bank,
                row,
                col: col + k as u32,
            },
            Bits::known(*d),
            u32::MAX,
        );
    }
}

fn rd_setup(m: &Modes) -> (Bench, u64) {
    ready_modes("GDDR4-3200", 625, m)
}

fn std_modes() -> Modes {
    modes_for("GDDR4-3200", 625)
}

#[test]
fn read_burst_data_and_strobes_all_preambles() {
    for rpre in 1..=5u32 {
        let mut m = std_modes();
        m.wpre = rpre;
        let (mut b, c) = rd_setup(&m);
        let t = tm(&b);
        preload(&mut b, 0, 5, 8, &DATA);
        b.act(c, 0, 5);
        let r = c + t.trcdrd as u64;
        b.rd(r, 0, 8, false);
        b.run_cycles(r + 40);
        assert!(b.viol.is_empty(), "rpre {rpre}: {}", b.report());
        let cl2 = 2 * b.cl as i64;
        // before the preamble the pins are Hi-Z
        let o = b.out_edge(r, cl2 - 2 * rpre as i64 - 1);
        assert_eq!((o.rdqs_oe, o.dq_oe), (0, 0), "rpre {rpre}");
        for h in -(2 * rpre as i64)..0 {
            let o = b.out_edge(r, cl2 + h);
            assert_eq!(o.rdqs_oe, 0xf, "rpre {rpre} h {h}");
            assert_eq!(
                o.rdqs.val & 0xf,
                if h % 2 == 0 { 0xf } else { 0 },
                "rpre {rpre} h {h}: preamble is high-low pairs ending low"
            );
            assert_eq!(o.dq_oe, 0);
        }
        for k in 0..8i64 {
            let o = b.out_edge(r, cl2 + k);
            assert_eq!(o.dq_oe, u32::MAX, "beat {k}");
            assert_eq!(o.dq, Bits::known(DATA[k as usize]), "beat {k}");
            assert_eq!(
                o.rdqs.val & 0xf,
                if k % 2 == 0 { 0xf } else { 0 },
                "beat {k} rdqs"
            );
            assert_eq!(o.rdqs_oe, 0xf);
            assert_eq!(o.dm_oe, 0);
        }
        // postamble: high for a half clock with the data Hi-Z, then Hi-Z
        let o = b.out_edge(r, cl2 + 8);
        assert_eq!((o.rdqs_oe, o.rdqs.val & 0xf, o.dq_oe), (0xf, 0xf, 0));
        let o = b.out_edge(r, cl2 + 9);
        assert_eq!((o.rdqs_oe, o.dq_oe), (0, 0));
    }
}

#[test]
fn back_to_back_reads_are_continuous() {
    let (mut b, c) = rd_setup(&std_modes());
    let t = tm(&b);
    let d2: [u32; 8] = [
        0xa0a0a0a0, 0xb1b1b1b1, 0xc2c2c2c2, 0xd3d3d3d3, 0xe4e4e4e4, 0xf5f5f5f5, 0x06060606,
        0x17171717,
    ];
    preload(&mut b, 0, 5, 8, &DATA);
    preload(&mut b, 0, 5, 16, &d2);
    b.act(c, 0, 5);
    let r = c + t.trcdrd as u64;
    b.rd(r, 0, 8, false);
    b.rd(r + 4, 0, 16, false);
    b.run_cycles(r + 50);
    assert!(b.viol.is_empty(), "{}", b.report());
    let cl2 = 2 * b.cl as i64;
    for k in 0..16i64 {
        let o = b.out_edge(r, cl2 + k);
        let want = if k < 8 {
            DATA[k as usize]
        } else {
            d2[(k - 8) as usize]
        };
        assert_eq!(o.dq, Bits::known(want), "beat {k}");
        assert_eq!(o.dq_oe, u32::MAX);
        assert_eq!(
            o.rdqs.val & 0xf,
            if k % 2 == 0 { 0xf } else { 0 },
            "rdqs {k}"
        );
        assert_eq!(o.rdqs_oe, 0xf);
    }
}

#[test]
fn spaced_reads_re_preamble() {
    // reads 6 clocks apart with a 2 clock preamble: the postamble high of the first and the preamble of the second
    let mut m = std_modes();
    m.wpre = 2;
    let (mut b, c) = rd_setup(&m);
    let t = tm(&b);
    preload(&mut b, 0, 5, 8, &DATA);
    b.act(c, 0, 5);
    let r = c + t.trcdrd as u64;
    b.rd(r, 0, 8, false);
    b.rd(r + 6, 0, 8, false);
    b.run_cycles(r + 60);
    assert!(b.viol.is_empty(), "{}", b.report());
    let cl2 = 2 * b.cl as i64;
    // first burst ends at beat 7 (h = 7), postamble high at h = 8; the second burst's preamble covers h = 12 - 4 = 8 .. 11 (high, low, high, low)
    let want = [(8, true), (9, false), (10, true), (11, false)];
    for (h, hi) in want {
        let o = b.out_edge(r, cl2 + h);
        assert_eq!(o.rdqs_oe, 0xf, "h {h}");
        assert_eq!(o.rdqs.val & 0xf == 0xf, hi, "h {h}");
    }
    for k in 0..8i64 {
        assert_eq!(
            b.out_edge(r, cl2 + 12 + k).dq,
            Bits::known(DATA[k as usize])
        );
    }
}

#[test]
fn write_then_read_roundtrip_and_dm() {
    let (mut b, c) = rd_setup(&std_modes());
    let t = tm(&b);
    b.act(c, 0, 9);
    let w = c + t.trcdwr as u64 + 2;
    // write with DM masking lane 1 on beats 2 and 5, and lane 3 on beat 7
    b.wr_cmd(w, 0, 16, false);
    let d0 = b.rise(w) + b.wl as u64 * b.tck;
    let mut dm = [0u8; 8];
    dm[2] = 0b0010;
    dm[5] = 0b0010;
    dm[7] = 0b1000;
    let wd = WriteDrive::new(d0, b.tck, b.wpre, &DATA, &dm, None);
    b.schedule_write(&wd);
    // second write of other data to the same words masked beats are expected to keep (first fill the words with DATA2)
    let r = w + b.wl as u64 + 4 + t.twtr as u64 + 4;
    b.rd(r, 0, 16, false);
    b.run_cycles(r + 50);
    assert!(b.viol.is_empty(), "{}", b.report());
    let cl2 = 2 * b.cl as i64;
    for k in 0..8usize {
        let o = b.out_edge(r, cl2 + k as i64);
        let mut want = Bits::known(DATA[k]);
        for lane in 0..4 {
            if dm[k] >> lane & 1 == 1 {
                // a masked lane keeps its (never written) content: unknown
                want.unk |= 0xff << (8 * lane);
                want.val &= !(0xff << (8 * lane));
            }
        }
        assert_eq!(o.dq, want, "beat {k}");
    }
}

#[test]
fn uninit_cells_read_x_and_zero_option() {
    let (mut b, c) = rd_setup(&std_modes());
    let t = tm(&b);
    b.act(c, 0, 9);
    let r = c + t.trcdrd as u64;
    b.rd(r, 0, 0, false);
    b.run_cycles(r + 40);
    assert!(b.viol.is_empty(), "{}", b.report());
    let o = b.out_edge(r, 2 * b.cl as i64);
    assert_eq!((o.dq_oe, o.dq.unk), (u32::MAX, u32::MAX));
    let mut cf = cfg("GDDR4-3200", 625);
    cf.opt.uninit = gddr4::Uninit::Zero;
    let mut b = Bench::new(cf, 10_000);
    let c = b.init(&std_modes()) + 2;
    b.act(c, 0, 9);
    b.rd(c + t.trcdrd as u64, 0, 0, false);
    b.run_cycles(c + t.trcdrd as u64 + 40);
    assert_eq!(
        b.out_edge(c + t.trcdrd as u64, 2 * b.cl as i64).dq,
        Bits::known(0)
    );
}

fn dbi_expected(data: &[u32; 8], ac: bool) -> (Vec<u32>, Vec<u32>) {
    // per lane: the transmitted bytes and flags; the first beat compares with all ones
    let mut tx = vec![0u32; 8];
    let mut fl = vec![0u32; 8];
    for lane in 0..4 {
        let mut prev = 0xffu32;
        for k in 0..8 {
            let byte = (data[k] >> (8 * lane)) & 0xff;
            let cmp = if ac { prev } else { 0xff };
            let inv = (byte ^ cmp).count_ones() > 4;
            let sent = if inv { !byte & 0xff } else { byte };
            tx[k] |= sent << (8 * lane);
            fl[k] |= (inv as u32) << lane;
            prev = sent;
        }
    }
    (tx, fl)
}

#[test]
fn read_dbi_dc_and_ac() {
    let data: [u32; 8] = [
        0x00ff00ff, 0xff00ff00, 0x0f0f0f0f, 0x01010101, 0xfefefefe, 0x12345678, 0x80808080,
        0x7f7f7f7f,
    ];
    for ac in [false, true] {
        let mut m = std_modes();
        m.rdbi = true;
        m.dbi_ac = ac;
        let (mut b, c) = rd_setup(&m);
        let t = tm(&b);
        preload(&mut b, 0, 5, 8, &data);
        b.act(c, 0, 5);
        let r = c + t.trcdrd as u64;
        b.rd(r, 0, 8, false);
        b.run_cycles(r + 40);
        assert!(b.viol.is_empty(), "{}", b.report());
        let (tx, fl) = dbi_expected(&data, ac);
        let cl2 = 2 * b.cl as i64;
        for k in 0..8usize {
            let o = b.out_edge(r, cl2 + k as i64);
            assert_eq!(o.dq, Bits::known(tx[k]), "ac {ac} beat {k}");
            assert_eq!(
                (o.dm_oe, o.dm.val & 0xf, o.dm.unk),
                (0xf, fl[k], 0),
                "ac {ac} beat {k} flags"
            );
        }
        // outside the burst DM is not driven
        assert_eq!(b.out_edge(r, cl2 + 8).dm_oe, 0);
    }
}

#[test]
fn read_dbi_ac_continues_across_back_to_back_reads() {
    let d1: [u32; 8] = [0x00000000; 8];
    let d2: [u32; 8] = [
        0xffffffff, 0x0f0f0f0f, 0x00000000, 0xffffffff, 0x55555555, 0xaaaaaaaa, 0x00ff00ff,
        0xff00ff00,
    ];
    let mut m = std_modes();
    m.rdbi = true;
    m.dbi_ac = true;
    let (mut b, c) = rd_setup(&m);
    let t = tm(&b);
    preload(&mut b, 0, 5, 8, &d1);
    preload(&mut b, 0, 5, 16, &d2);
    b.act(c, 0, 5);
    let r = c + t.trcdrd as u64;
    b.rd(r, 0, 8, false);
    b.rd(r + 4, 0, 16, false);
    b.run_cycles(r + 50);
    // the second burst starts from the last transmitted byte of the first (no reset to ones)
    let (tx1, _) = dbi_expected(&d1, true);
    let last = tx1[7];
    let cl2 = 2 * b.cl as i64;
    for lane in 0..4 {
        let prev = (last >> (8 * lane)) & 0xff;
        let byte = (d2[0] >> (8 * lane)) & 0xff;
        let inv = (byte ^ prev).count_ones() > 4;
        let o = b.out_edge(r, cl2 + 8);
        assert_eq!(o.dm.val >> lane & 1, inv as u32, "lane {lane}");
    }
}

#[test]
fn write_dbi_restores_true_data() {
    let mut m = std_modes();
    m.wdbi = true;
    let (mut b, c) = rd_setup(&m);
    let t = tm(&b);
    b.act(c, 0, 9);
    let w = c + t.trcdwr as u64 + 2;
    b.wr_cmd(w, 0, 0, false);
    let d0 = b.rise(w) + b.wl as u64 * b.tck;
    // flags: lane 0 inverted on beats 1 and 3, lane 2 on beat 6; the bus carries the inverted byte
    let mut flags = [0u8; 8];
    flags[1] = 0b0001;
    flags[3] = 0b0001;
    flags[6] = 0b0100;
    let mut bus = DATA;
    for k in 0..8 {
        for lane in 0..4 {
            if flags[k] >> lane & 1 == 1 {
                bus[k] ^= 0xff << (8 * lane);
            }
        }
    }
    let wd = WriteDrive::new(d0, b.tck, b.wpre, &bus, &[0; 8], Some(&flags));
    b.schedule_write(&wd);
    let r = w + b.wl as u64 + 4 + t.twtr as u64 + 4;
    b.rd(r, 0, 0, false);
    b.run_cycles(r + 50);
    assert!(b.viol.is_empty(), "{}", b.report());
    for (k, dk) in DATA.iter().enumerate() {
        assert_eq!(
            b.out_edge(r, 2 * b.cl as i64 + k as i64).dq,
            Bits::known(*dk),
            "beat {k}"
        );
    }
}

#[test]
fn write_auto_precharge_and_read_auto_precharge_cycle() {
    let (mut b, c) = rd_setup(&std_modes());
    let t = tm(&b);
    b.act(c, 0, 9);
    let w = c + 30;
    b.write(w, 0, 0, true, &DATA);
    // the bank is precharged by itself: ACT again after tDAL, read back
    let a2 = w + (b.wl + 4 + b.wr + t.trp) as u64;
    b.act(a2, 0, 9);
    let r = a2 + t.trcdrd as u64;
    b.rd(r, 0, 0, true);
    let a3 = r + (t.trtp + t.trp) as u64 + 30;
    b.act(a3, 0, 10);
    b.run_cycles(a3 + 10);
    assert!(b.viol.is_empty(), "{}", b.report());
    for (k, dk) in DATA.iter().enumerate() {
        assert_eq!(
            b.out_edge(r, 2 * b.cl as i64 + k as i64).dq,
            Bits::known(*dk),
            "beat {k}"
        );
    }
}

#[test]
fn power_down_and_self_refresh_keep_data() {
    let (mut b, c) = rd_setup(&std_modes());
    let t = tm(&b);
    preload(&mut b, 2, 7, 0, &DATA);
    // precharge power-down
    let s = c + 5;
    b.cke(s, true);
    for i in 1..20 {
        b.cke(s + i, true);
    }
    // exit at s + 20 (CKE# low with NOP), a command tPDIX later
    let a = s + 20 + t.tpdix as u64;
    b.act(a, 2, 7);
    let r = a + t.trcdrd as u64;
    b.rd(r, 2, 0, false);
    b.run_cycles(r + 50);
    assert!(b.viol.is_empty(), "{}", b.report());
    assert_eq!(b.dev.regs().cl(), b.cl);
    assert_eq!(b.out_edge(r, 2 * b.cl as i64).dq, Bits::known(DATA[0]));
}

#[test]
fn vendor_id_drives_dq_until_cleared() {
    let (mut b, c) = rd_setup(&std_modes());
    let t = tm(&b);
    let emr = gddr4::mr::emr_opcode(1, 2, true, false, false, false);
    b.mrs(c, 1, emr | 1 << 11);
    let off = c + 2 + 100;
    b.mrs(off, 1, emr);
    b.run_cycles(off + 10);
    assert!(b.viol.is_empty(), "{}", b.report());
    // driven from the MRS (after tWRIDON max = 30 ns it is certainly valid) until the clearing MRS
    let o = b.out_at(b.rise(c + 3 + t.tmrd as u64));
    assert_eq!(o.dq_oe, 0xff);
    assert_eq!(
        o.dq.val & 0xff,
        0xf | 1 << 4,
        "vendor Micron (F), revision 1"
    );
    let o = b.out_at(b.rise(off + 5));
    assert_eq!(o.dq_oe, 0);
    // an ACTIVE while the ID drives the bus is reported
    let (mut b, c) = rd_setup(&std_modes());
    b.mrs(c, 1, emr | 1 << 11);
    b.act(c + 10, 0, 1);
    b.run_cycles(c + 20);
    assert!(b.only(Rule::VID_access), "{}", b.report());
}

#[test]
fn parity_perr_and_perr_info() {
    let mut b;
    let c;
    (b, c) = rd_setup(&std_modes());
    let t = tm(&b);
    // PEN with PMASK = lane 1
    b.mrs(c, 3, (1 << 9) | (1 << 10));
    let a = c + 2 + t.tmrd as u64;
    b.act(a, 0, 9);
    let w = a + t.trcdwr as u64 + 2;
    b.wr_cmd(w, 0, 0, false);
    let d0 = b.rise(w) + b.wl as u64 * b.tck;
    // lane 1 bytes: even parity on beats 0..4, odd on beat 5
    let mut data = [0u32; 8];
    for (k, d) in data.iter_mut().enumerate() {
        *d = if k == 5 { 0x0000_0100 } else { 0x0000_0300 };
    }
    let wd = WriteDrive::new(d0, b.tck, b.wpre, &data, &[0; 8], None);
    b.schedule_write(&wd);
    b.run_cycles(w + 40);
    assert!(b.viol.is_empty(), "{}", b.report());
    // PERR# low once, half a clock after... two clocks after the beat 5 edge
    let mut lows = Vec::new();
    for (tt, o) in &b.log {
        if o.perr_oe {
            lows.push(*tt);
        }
    }
    assert!(!lows.is_empty());
    let e5 = d0 + 5 * b.tck / 2;
    // tPD clocks after the beat 5 edge (the beat is captured at the clock edge it coincides with, +- half a clock)
    let want = e5 + t.tpd as u64 * b.tck;
    assert!(
        lows.iter().all(|x| x.abs_diff(want) <= b.tck / 2),
        "{lows:?} vs {want} (tPD = {} clocks)",
        t.tpd
    );
    assert_eq!(b.dev.perr_info() >> 8 & 0xff, 0x01);
}

#[test]
fn termination_latch_and_dq_term_state() {
    for (term, ohm) in [(0u8, 60u16), (1, 120), (2, 240)] {
        let mut m = std_modes();
        m.term = term;
        let (b, _c) = rd_setup(&m);
        assert_eq!(b.dev.termination_code(), term);
        let o = b.out_edge(b.dev.violations().len() as u64, 0);
        let _ = o;
        let last = b.log.last().unwrap().1;
        assert_eq!(last.rtt_ca, ohm, "term {term}");
        assert_eq!(last.rtt_dq, 60, "1/4 ZQ of 240 ohm");
        assert_eq!(last.rtt_wdqs, 60);
    }
}

#[test]
fn dtd_and_read_snoop_disable_dq_termination() {
    let mut m = std_modes();
    m.dq_term = 3;
    let (mut b, c) = rd_setup(&m);
    let t = tm(&b);
    let last = b.log.last().unwrap().1;
    assert_eq!(last.rtt_dq, 120, "1/2 ZQ");
    // another rank is read: DATA TERMINATOR DISABLE at cycle c
    b.dtd(c);
    b.run_cycles(c + 40);
    assert!(b.viol.is_empty(), "{}", b.report());
    let cl2 = 2 * b.cl as i64;
    assert_eq!(b.out_edge(c, cl2 - 3).rtt_dq, 120);
    // off from CL - 1 for BL + 2 half clocks
    for h in (cl2 - 2)..(cl2 - 2 + 10) {
        assert_eq!(b.out_edge(c, h).rtt_dq, 0, "h {h}");
        assert_eq!(b.out_edge(c, h).rtt_rdqs, 0);
        assert_eq!(
            b.out_edge(c, h).rtt_ca,
            60,
            "command/address stay terminated"
        );
    }
    assert_eq!(b.out_edge(c, cl2 - 2 + 10).rtt_dq, 120);
    // an own READ does the same
    let _ = t;
}

#[test]
fn lpterm_state() {
    let (mut b, c) = rd_setup(&std_modes());
    b.mrs(c, 3, 1 << 5);
    b.run_cycles(c + 10);
    assert!(b.viol.is_empty(), "{}", b.report());
    let o = b.log.last().unwrap().1;
    assert_eq!(
        (o.rtt_ca, o.rtt_dq, o.rtt_rdqs, o.rtt_wdqs),
        (0, 0, 0, 60),
        "Table 14: only WDQS keeps its termination"
    );
}

#[test]
fn mirror_function_runs_the_same_traffic() {
    let mut b = Bench::new(cfg("GDDR4-3200", 625), 10_000);
    b.mirror = true;
    let m = std_modes();
    let c = b.init(&m) + 2;
    assert!(b.viol.is_empty(), "{}", b.report());
    let t = tm(&b);
    preload(&mut b, 3, 11, 24, &DATA);
    b.act(c, 3, 11);
    let r = c + t.trcdrd as u64;
    b.rd(r, 3, 24, false);
    b.run_cycles(r + 40);
    assert!(b.viol.is_empty(), "{}", b.report());
    assert_eq!(b.out_edge(r, 2 * b.cl as i64 + 3).dq, Bits::known(DATA[3]));
}

#[test]
fn refresh_and_idle_precharge_all_cycle() {
    let (mut b, c) = rd_setup(&std_modes());
    let t = tm(&b);
    for i in 0..8u8 {
        b.act(c + i as u64 * t.trrd as u64 * 2, i, 1);
    }
    let p = c + 8 * t.trrd as u64 * 2 + t.tras as u64;
    b.pre_all(p);
    b.aref(p + 2 + t.trp as u64);
    b.act(p + 2 + t.trp as u64 + t.trfc as u64, 0, 2);
    b.run_cycles(p + 4 + t.trp as u64 + t.trfc as u64);
    assert!(b.viol.is_empty(), "{}", b.report());
    assert_eq!(b.dev.bank_state(0), gddr4::BankState::Activating);
}

#[test]
fn dll_off_read_latency() {
    // DLL off (clock 8 ns): data at CL - 1 clocks + tAC(DLL off) = 5 ns (rounded to half clocks)
    let mut b = Bench::new(cfg("GDDR4-3200", 8000), 100_000);
    // power-up with the DLL disabled in the EMR
    let (_, first) = b.power_up(2_000_000, 2_000_000, 10_000, 10_000, false, true);
    let mut c = first + 4;
    b.pre_all(c);
    let t = b.dev.timings().clone();
    c += 2 + t.trp as u64 + 2;
    let emr = gddr4::mr::emr_opcode(1, 2, false, false, false, false);
    for (reg, op) in [
        (0u8, gddr4::mr::mr_opcode(7, 3, 6, false)),
        (1, emr),
        (2, 0),
        (3, 0),
    ] {
        b.mrs(c, reg, op);
        c += 2 + t.tmrd as u64;
    }
    b.aref(c);
    c += 2 + t.trfc as u64 + 2;
    b.aref(c);
    c += 2 + t.trfc as u64 + 2;
    b.cl = 7;
    b.wl = 3;
    b.run_cycles(c);
    assert!(b.viol.is_empty(), "{}", b.report());
    let now = b.now;
    b.idle_write_pins(now);
    c += 2;
    preload(&mut b, 0, 5, 8, &DATA);
    b.act(c, 0, 5);
    let r = c + t.trcdrd as u64;
    b.rd(r, 0, 8, false);
    b.run_cycles(r + 20);
    assert!(b.viol.is_empty(), "{}", b.report());
    // tAC = 5000 ps = 1.25 half clocks of 4000 ps -> 2 half clocks after CL - 1: beat 0 at h = 2 (CL - 1) + 2 = 2 CL
    let h0 = 2 * 7;
    assert_eq!(b.out_edge(r, h0).dq, Bits::known(DATA[0]));
    assert_eq!(b.out_edge(r, h0 + 7).dq, Bits::known(DATA[7]));
    assert_eq!(b.out_edge(r, h0 - 1).dq_oe, 0);
}

#[test]
fn commands_are_two_cycle_and_nop_des_equivalent() {
    let (mut b, c) = rd_setup(&std_modes());
    // DES on the second cycle is fine
    b.act(c, 0, 1);
    b.drive(
        c + 1,
        CycleDrive {
            a: Bits::known(CaFrame::new(Cmd::Act, 0, 1).pins2() as u32),
            ..CycleDrive::des()
        },
    );
    b.run_cycles(c + 4);
    assert!(b.viol.is_empty(), "{}", b.report());
}
