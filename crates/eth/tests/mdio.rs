// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! MDIO (Clause 22.2.4.5, Clause 45.3 / 45.4): the monitor's rules at the limit and one picosecond outside, the frame decoder, and the PHY / MMD register models driven
//! over a simulated bus (station and PHY delays, MDC high and low time).
use eth::mdio::{Drv, MdioMon, MdioPhy, Mgmt, script, sta_bits};
use eth::rules::{MdioRule, PinRule};

#[derive(Clone, Copy)]
struct Bus {
    hi: u64,
    lo: u64,
    sta_d: u64,
    phy_d: u64,
}

const NOMINAL: Bus = Bus { hi: 200_000, lo: 200_000, sta_d: 100_000, phy_d: 150_000 };

/// Run `bits` (the station's bit times, one per rising edge) against `phy` on a bus with the given timing; returns the monitor.
fn run(bits: &[Drv], phy: &mut MdioPhy, b: Bus) -> MdioMon {
    run_mon(MdioMon::new(), bits, phy, b)
}

fn run_mon(mut mon: MdioMon, bits: &[Drv], phy: &mut MdioPhy, b: Bus) -> MdioMon {
    #[derive(Clone, Copy)]
    enum E {
        Rise(usize),
        Fall,
        Sta(Option<bool>),
        Phy(Option<bool>),
    }
    // the schedule is built as the simulation runs: a rising edge at time t samples the bus, the PHY answers for the next bit time
    let mut queue: Vec<(u64, u8, E)> = Vec::new();
    let mut t = 1_000_000u64;
    for i in 0..bits.len() + 2 {
        queue.push((t, 0, E::Rise(i)));
        t += b.hi + b.lo;
    }
    // the bit sampled at rising edge i is bits[i]: bits[0] is on the bus before the first edge, the station launches bits[i + 1] after edge i
    let first = |d: Option<&Drv>| match d {
        Some(Drv::Sta(x)) => Some(*x),
        _ => None,
    };
    let (mut sta, mut phy_o): (Option<bool>, Option<bool>) = (first(bits.first()), None);
    let mut mdc = false;
    let bus = |s: Option<bool>, p: Option<bool>| s.or(p).unwrap_or(true);
    mon.eval(0, false, bus(sta, phy_o), sta.is_some(), false, true);
    while !queue.is_empty() {
        queue.sort_by_key(|e| (e.0, e.1));
        let (t, _, e) = queue.remove(0);
        match e {
            E::Rise(i) => {
                mdc = true;
                // sample first, then react: the bus value at the edge is the one launched after the previous edge
                let v = bus(sta, phy_o);
                mon.eval(t, mdc, v, sta.is_some(), phy_o.is_some(), true);
                let d = phy.edge(v);
                queue.push((t + b.phy_d, 2, E::Phy(d)));
                queue.push((t + b.sta_d, 2, E::Sta(first(bits.get(i + 1)))));
                queue.push((t + b.hi, 1, E::Fall));
                continue;
            }
            E::Fall => mdc = false,
            E::Sta(s) => sta = s,
            E::Phy(p) => phy_o = p,
        }
        let v = bus(sta, phy_o);
        mon.eval(t, mdc, v, sta.is_some(), phy_o.is_some(), true);
    }
    mon
}

fn ids(m: &MdioMon) -> Vec<&'static str> {
    m.log.ids()
}

fn idle(n: usize) -> Vec<Drv> {
    vec![Drv::Z; n]
}

/// Frames back to back with 2 idle bit times between.
fn seq(frames: &[(bool, u8, u8, u8, u16)]) -> Vec<Drv> {
    let mut v = idle(4);
    for &(c45, op, phy, reg, data) in frames {
        v.extend(sta_bits(32, c45, op, phy, reg, data));
        v.extend(idle(2));
    }
    v.extend(idle(40));
    v
}

#[test]
fn the_script_runs_clean_and_every_read_is_answered() {
    let sc = script();
    let frames: Vec<_> = sc.iter().map(|m| (m.c45, m.op, m.phy, m.reg, m.data)).collect();
    let mut phy = MdioPhy::new(5);
    let m = run(&seq(&frames), &mut phy, NOMINAL);
    assert!(m.log.is_empty() && m.pins.is_empty(), "{:?}", m.log.v);
    assert_eq!(m.frames, sc, "the decoded frames (reads show what the PHY drove) equal the script");
    assert!(sc.iter().any(|f| f.c45) && sc.iter().any(|f| !f.c45));
}

#[test]
fn preamble_of_32_ones_is_required() {
    // the ones are counted from the bus: the frame starts the run, so exactly `pre` ones precede the start of frame
    for (pre, want) in [(32usize, vec![]), (31, vec!["ETH-D1"]), (0, vec!["ETH-D1"])] {
        let mut v = sta_bits(pre, false, 1, 5, 16, 0x1234);
        v.extend(idle(40));
        let mut phy = MdioPhy::new(5);
        let m = run(&v, &mut phy, NOMINAL);
        assert_eq!(ids(&m), want, "preamble {pre}: {:?}", m.log.v);
    }
    // a station that suppresses the preamble (22.2.4.5.2) is accepted when the monitor is told so
    let mut v = sta_bits(32, false, 1, 5, 16, 1);
    v.extend(sta_bits(0, false, 1, 5, 16, 2));
    v.extend(idle(40));
    let mut phy = MdioPhy::new(5);
    let m = run(&v, &mut phy, NOMINAL);
    assert_eq!(ids(&m), ["ETH-D1"], "a frame that follows another directly has one preamble bit (the idle bit time)");
    let mut mon = MdioMon::new();
    mon.allow_suppressed_preamble = true;
    let mut phy = MdioPhy::new(5);
    let m = run_mon(mon, &v, &mut phy, NOMINAL);
    assert!(m.log.is_empty(), "{:?}", m.log.v);
}

#[test]
fn opcode_and_turnaround() {
    // ST = 01 with OP 00 or 11 is not a Clause 22 frame
    for (op, want) in [(1u8, vec![]), (2, vec![]), (0, vec!["ETH-D2"]), (3, vec!["ETH-D2"])] {
        let mut phy = MdioPhy::new(5);
        let m = run(&seq(&[(false, op, 5, 16, 0xFFFF)]), &mut phy, NOMINAL);
        // for OP 11 the station's bits are those of a write: nothing to answer
        assert_eq!(ids(&m), want, "op {op}: {:?}", m.log.v);
    }
    // a write whose turnaround is 11 or 01 or 00
    for (ta, want) in [((true, false), vec![]), ((true, true), vec!["ETH-D3"]), ((false, false), vec!["ETH-D3"]), ((false, true), vec!["ETH-D3"])] {
        let mut v = seq(&[(false, 1, 5, 16, 0x1234)]);
        let i = 4 + 32 + 2 + 2 + 5 + 5;
        v[i] = Drv::Sta(ta.0);
        v[i + 1] = Drv::Sta(ta.1);
        let mut phy = MdioPhy::new(5);
        let m = run(&v, &mut phy, NOMINAL);
        assert_eq!(ids(&m), want, "ta {ta:?}: {:?}", m.log.v);
    }
    // a station that drives the first turnaround bit of a read (it should float)
    let mut v = seq(&[(false, 2, 5, 16, 0)]);
    let i = 4 + 32 + 2 + 2 + 5 + 5;
    v[i] = Drv::Sta(true);
    let mut phy = MdioPhy::new(5);
    assert_eq!(ids(&run(&v, &mut phy, NOMINAL)), ["ETH-D3"]);
}

#[test]
fn station_setup_hold_and_phy_delay_are_exact() {
    let frames = [(false, 2u8, 5u8, 2u8, 0u16), (true, 3, 5, 3, 0)];
    let cases: [(&str, Bus, Vec<&str>); 8] = [
        ("hold 10 ns", Bus { sta_d: 10_000, ..NOMINAL }, vec![]),
        ("hold 9999 ps", Bus { sta_d: 9_999, ..NOMINAL }, vec!["ETH-D5"]),
        ("setup 10 ns", Bus { sta_d: 390_000, ..NOMINAL }, vec![]),
        ("setup 9999 ps", Bus { sta_d: 390_001, ..NOMINAL }, vec!["ETH-D4"]),
        ("PHY 300 ns", Bus { phy_d: 300_000, ..NOMINAL }, vec![]),
        ("PHY 300001 ps", Bus { phy_d: 300_001, ..NOMINAL }, vec!["ETH-D6"]),
        ("PHY 0 ns", Bus { phy_d: 1, ..NOMINAL }, vec![]),
        ("MDC high 160 ns", Bus { hi: 160_000, lo: 240_000, ..NOMINAL }, vec![]),
    ];
    for (name, b, want) in cases {
        let mut phy = MdioPhy::new(5);
        let m = run(&seq(&frames), &mut phy, b);
        assert_eq!(ids(&m), want, "{name}: {:?}", m.log.v);
    }
}

#[test]
fn mdc_period_high_and_low_time_are_exact() {
    let frames = [(false, 2u8, 5u8, 2u8, 0u16)];
    let cases: [(&str, Bus, Vec<&str>); 6] = [
        ("period 400 ns", NOMINAL, vec![]),
        ("period 399999 ps", Bus { lo: 199_999, ..NOMINAL }, vec!["ETH-D7"]),
        ("high 159999 ps", Bus { hi: 159_999, lo: 240_001, ..NOMINAL }, vec!["ETH-D8"]),
        ("low 160 ns", Bus { hi: 240_000, lo: 160_000, ..NOMINAL }, vec![]),
        ("low 159999 ps", Bus { hi: 240_001, lo: 159_999, ..NOMINAL }, vec!["ETH-D8"]),
        ("slow clock", Bus { hi: 1_000_000, lo: 1_000_000, sta_d: 500_000, phy_d: 500_000 }, vec!["ETH-D6"]),
    ];
    for (name, b, want) in cases {
        let mut phy = MdioPhy::new(5);
        let m = run(&seq(&frames), &mut phy, b);
        // the last case: the PHY's 500 ns delay is beyond its 300 ns although the period is long: the rule is absolute
        assert_eq!(ids(&m), want, "{name}: {:?}", m.log.v);
    }
}

#[test]
fn every_rule_is_covered_and_unknown_pins_are_reported() {
    for &r in MdioRule::ALL {
        match r {
            MdioRule::Preamble | MdioRule::Opcode | MdioRule::Turnaround | MdioRule::StaSetup | MdioRule::StaHold | MdioRule::PhyDelay | MdioRule::MdcPeriod | MdioRule::MdcHighLow => {}
        }
    }
    let mut m = MdioMon::new();
    m.eval(1000, false, true, false, false, true);
    m.eval(2000, true, true, false, false, false);
    assert_eq!(m.pins.ids(), [PinRule::Unknown.id()]);
}

fn read22(phy: &mut MdioPhy, reg: u8) -> u16 {
    let m = run(&seq(&[(false, 2, phy.phyad, reg, 0)]), phy, NOMINAL);
    m.frames[0].data
}
fn write22(phy: &mut MdioPhy, reg: u8, v: u16) {
    run(&seq(&[(false, 1, phy.phyad, reg, v)]), phy, NOMINAL);
}
fn read45(phy: &mut MdioPhy, dev: u8, addr: u16, op: u8) -> u16 {
    let m = run(&seq(&[(true, 0, phy.phyad, dev, addr), (true, op, phy.phyad, dev, 0)]), phy, NOMINAL);
    m.frames[1].data
}

#[test]
fn clause_22_registers() {
    let mut p = MdioPhy::new(5);
    assert_eq!(read22(&mut p, 2), 0x4554);
    assert_eq!(read22(&mut p, 3), 0x4801);
    assert_eq!(read22(&mut p, 0), 0x2100);
    // 0.9 restart AN is self-clearing and the reserved bits 4:0 read zero; 0.15 resets and clears itself
    write22(&mut p, 0, 0x0200 | 0x001F | 0x1000);
    assert_eq!(read22(&mut p, 0), 0x1000);
    write22(&mut p, 16, 0xBEEF);
    assert_eq!(read22(&mut p, 16), 0xBEEF);
    write22(&mut p, 0, 0x8000 | 0x4000);
    assert_eq!(read22(&mut p, 0), 0x2100);
    assert_eq!(read22(&mut p, 16), 0);
    // read-only registers ignore writes
    write22(&mut p, 2, 0xFFFF);
    assert_eq!(read22(&mut p, 2), 0x4554);
    // the link status bit 1.2 latches low (22.2.4.2.13): a dropped link reads 0 once, then follows the link
    assert_eq!(read22(&mut p, 1) & 4, 4);
    p.status(false, true, false);
    p.status(true, true, false);
    assert_eq!(read22(&mut p, 1) & 4, 0);
    assert_eq!(read22(&mut p, 1) & 4, 4);
    // another PHY address does not answer: the station reads all ones (the pull-up) with the bus floating
    let mut q = MdioPhy::new(6);
    let m = run(&seq(&[(false, 2, 5, 2, 0)]), &mut q, NOMINAL);
    assert_eq!(m.frames[0].data, 0xFFFF);
    // a frame with fewer than 32 preamble ones is not answered (22.2.4.5.2)
    let mut v = sta_bits(31, false, 2, 5, 2, 0);
    v.extend(idle(40));
    let mut p = MdioPhy::new(5);
    let m = run(&v, &mut p, NOMINAL);
    assert_eq!(m.frames[0].data, 0xFFFF);
}

#[test]
fn clause_45_address_and_indirect_access() {
    let mut p = MdioPhy::new(5);
    // 3.2 / 3.3 identifier, 3.8 status 2 (device present), 3.4 speed ability
    assert_eq!(read45(&mut p, 3, 2, 3), 0x4554);
    assert_eq!(read45(&mut p, 3, 3, 3), 0x4801);
    assert_eq!(read45(&mut p, 3, 8, 3), 0x8001);
    assert_eq!(read45(&mut p, 3, 4, 3), 0x0001);
    // a plain read does not move the address register; post-read-increment-address does, by one, and never past 65535
    let m = run(&seq(&[(true, 0, 5, 3, 2), (true, 3, 5, 3, 0), (true, 3, 5, 3, 0)]), &mut p, NOMINAL);
    assert_eq!((m.frames[1].data, m.frames[2].data), (0x4554, 0x4554));
    let m = run(&seq(&[(true, 0, 5, 3, 2), (true, 2, 5, 3, 0), (true, 3, 5, 3, 0)]), &mut p, NOMINAL);
    assert_eq!((m.frames[1].data, m.frames[2].data), (0x4554, 0x4801));
    let m = run(&seq(&[(true, 0, 5, 3, 0xFFFF), (true, 2, 5, 3, 0), (true, 0, 5, 3, 0x0000)]), &mut p, NOMINAL);
    assert_eq!(m.frames[1].data, 0);
    // the address registers of different devices are independent (45.3)
    let m = run(&seq(&[(true, 0, 5, 3, 2), (true, 0, 5, 1, 3), (true, 3, 5, 3, 0), (true, 3, 5, 1, 0)]), &mut p, NOMINAL);
    assert_eq!((m.frames[2].data, m.frames[3].data), (0x4554, 0x4801));
    // C45 frames are not answered by a Clause 22 read of the same bit positions, and vice versa: OP 11 means read in Clause 45
    assert_eq!(read45(&mut p, 3, 0, 3), 0x2040);
}

#[test]
fn pcs_status_registers_follow_the_pcs() {
    let mut p = MdioPhy::new(5);
    // 3.32: bit 12 link, bit 1 high BER, bit 0 block lock
    assert_eq!(read45(&mut p, 3, 32, 3), 0x1001);
    p.status(true, false, false);
    assert_eq!(read45(&mut p, 3, 32, 3), 0x0000);
    p.status(true, true, true);
    assert_eq!(read45(&mut p, 3, 32, 3), 0x0003);
    // 3.33: latched block lock (latches low), latched high BER (latches high), the counters are read as they are
    p.ber_cnt = 5;
    p.err_blocks = 7;
    let v = read45(&mut p, 3, 33, 3);
    assert_eq!(v, 0x4000 | 5 << 8 | 7, "block lock was lost: bit 15 low; high BER seen: bit 14 high");
    p.status(true, true, false);
    let v = read45(&mut p, 3, 33, 3);
    assert_eq!(v & 0xC000, 0xC000, "the latches restart from the values current at the first read: high BER was still set then, block lock was back");
    assert_eq!(read45(&mut p, 3, 33, 3) & 0xC000, 0x8000);
    // 3.0 reset is self-clearing and restores the defaults; 3.0 writes keep the writable bits
    let m = run(&seq(&[(true, 0, 5, 3, 0), (true, 1, 5, 3, 0x6040), (true, 3, 5, 3, 0)]), &mut p, NOMINAL);
    assert_eq!(m.frames[2].data, 0x6040);
    let m = run(&seq(&[(true, 0, 5, 3, 0), (true, 1, 5, 3, 0x8000), (true, 3, 5, 3, 0)]), &mut p, NOMINAL);
    assert_eq!(m.frames[2].data, 0x2040);
    let _ = Mgmt { c45: true, op: 0, phy: 0, reg: 0, data: 0 };
}

#[test]
fn timesync_pcs_registers_report_the_data_delay() {
    // 45.2.3.67: bits 1 and 0 say the transmit and receive path delays are reported; 3.1801 .. 3.1808: max (lower, upper) then min (lower, upper), transmit then receive
    let mut p = MdioPhy::new(5);
    assert_eq!(read45(&mut p, 3, 1800, 3), 0x0003);
    let v: Vec<u16> = (1801..=1808).map(|a| read45(&mut p, 3, a, 3)).collect();
    assert_eq!(v, [7, 0, 6, 0, 7, 0, 6, 0]);
    // read only: a write is ignored
    run(&seq(&[(true, 0, 5, 3, 1801), (true, 1, 5, 3, 99)]), &mut p, NOMINAL);
    assert_eq!(read45(&mut p, 3, 1801, 3), 7);
}
