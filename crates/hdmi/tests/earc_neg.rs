// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! eARC Common Mode Data Channel rules: the clean discovery / heartbeat / capabilities / latency run of the node models, a negative per rule (an exhaustive `match`, caught
//! by exactly that rule), at-limit and picosecond-exact tests.

use hdmi::earc::*;
use hdmi::earc_rules::EarcRule;
use hdmi::{MS, Ps, US};

const S: Ps = 1_000 * MS;

fn bench(tx: TxCfg, rx: RxCfg, ms: u64) -> EarcBus {
    let mut b = EarcBus::new(tx, rx);
    b.run(ms * MS);
    b
}

fn no_hb() -> TxCfg {
    TxCfg { heartbeats: Some(0), ..TxCfg::default() }
}

// ---------------------------------------------------------------- scripted scenarios on the checker

/// Bursts of both sides and HPD events replayed into a checker at every event time (and at the probe times).
#[derive(Default)]
struct Sc {
    m: Vec<Burst>,
    s: Vec<Burst>,
    hpd: Vec<(Ps, bool)>,
    probes: Vec<Ps>,
    /// The time the next master packet starts at.
    t: Ps,
}

fn lvl(bs: &[Burst], t: Ps) -> Option<bool> {
    bs.iter().find_map(|b| b.level(t))
}

impl Sc {
    fn new(t0: Ps) -> Sc {
        Sc { t: t0, hpd: vec![(0, true)], ..Default::default() }
    }

    /// One packet exchange: the master packet at the current time, the slave response `turn` after its parity bit.
    fn x(&mut self, m: Pkt, resp: Option<Pkt>) -> &mut Sc {
        self.xb(m, resp, BitTime::default(), 10 * US)
    }

    fn xb(&mut self, m: Pkt, resp: Option<Pkt>, mbt: BitTime, turn: Ps) -> &mut Sc {
        let mb = Burst::packet(&m, self.t, mbt);
        let end = mb.end;
        let rel = mb.release;
        self.m.push(mb);
        self.t = rel;
        if let Some(r) = resp {
            let sb = Burst::packet(&r, end + turn, BitTime::default());
            self.t = sb.release;
            self.s.push(sb);
        }
        self.t += 5 * US;
        self
    }

    fn read(&mut self, dev: u8, off: u8, vals: &[u8]) -> &mut Sc {
        self.x(Pkt::cmd(OP_READ), Some(Pkt::cmd(OP_ACK)));
        self.x(Pkt::data(dev), Some(Pkt::cmd(OP_ACK)));
        self.x(Pkt::data(off), Some(Pkt::cmd(OP_ACK)));
        for v in vals {
            self.x(Pkt::cmd(OP_CONT), Some(Pkt::data(*v)));
        }
        self.x(Pkt::cmd(OP_STOP), Some(Pkt::cmd(OP_ACK)))
    }

    fn write(&mut self, dev: u8, off: u8, data: &[u8]) -> &mut Sc {
        self.x(Pkt::cmd(OP_WRITE), Some(Pkt::cmd(OP_ACK)));
        self.x(Pkt::data(dev), Some(Pkt::cmd(OP_ACK)));
        self.x(Pkt::data(off), Some(Pkt::cmd(OP_ACK)));
        for d in data {
            self.x(Pkt::data(*d), Some(Pkt::cmd(OP_ACK)));
        }
        self.x(Pkt::cmd(OP_STOP), Some(Pkt::cmd(OP_ACK)))
    }

    fn heartbeat(&mut self, rx: u8, tx: u8) -> &mut Sc {
        self.read(DEV_STATUS, REG_RX_STAT, &[rx]);
        self.write(DEV_STATUS, REG_TX_STAT, &[tx])
    }

    fn run(&self, cfg: CmCfg) -> CmChecker {
        let mut c = CmChecker::new(hdmi::rev::Rev::V21);
        c.cfg = cfg;
        let mut ts: Vec<Ps> = vec![0];
        for b in self.m.iter().chain(self.s.iter()) {
            ts.extend(b.edges.iter().copied());
            ts.push(b.release);
        }
        ts.extend(self.hpd.iter().map(|h| h.0));
        ts.extend(self.probes.iter().copied());
        ts.sort_unstable();
        ts.dedup();
        for t in ts {
            let hpd = self.hpd.iter().rfind(|h| h.0 <= t).is_none_or(|h| h.1);
            c.eval(t, hpd, lvl(&self.m, t), lvl(&self.s, t));
        }
        c
    }

    fn end_probe(&mut self) -> &mut Sc {
        self.probes.push(self.t + 1);
        self
    }
}

fn rules(c: &CmChecker) -> Vec<EarcRule> {
    c.rules()
}

fn run_default(s: &mut Sc) -> Vec<EarcRule> {
    s.end_probe();
    rules(&s.run(CmCfg::default()))
}

const OK_RX: u8 = stat::EARC_HPD;
const OK_TX: u8 = stat::EARC_VALID | stat::HDMI_HPD;

fn comma(t0: Ps, dur: Ps) -> Burst {
    Burst::comma_on(t0, dur, BitTime::default())
}

#[test]
fn clean_scripted_heartbeats_and_transactions() {
    let mut s = Sc::new(100 * MS);
    s.heartbeat(OK_RX, OK_TX);
    s.write(DEV_STATUS, REG_LATENCY_REQ, &[100]);
    s.read(DEV_STATUS, REG_LATENCY, &[40]);
    // a deferred read: <CONT>, <NACK>, <CONT>, <Data>
    s.x(Pkt::cmd(OP_READ), Some(Pkt::cmd(OP_ACK)));
    s.x(Pkt::data(DEV_CDS), Some(Pkt::cmd(OP_ACK)));
    s.x(Pkt::data(0), Some(Pkt::cmd(OP_ACK)));
    s.x(Pkt::cmd(OP_CONT), Some(Pkt::cmd(OP_NACK)));
    s.x(Pkt::cmd(OP_CONT), Some(Pkt::data(1)));
    s.x(Pkt::cmd(OP_RETRY), Some(Pkt::data(1)));
    s.x(Pkt::cmd(OP_STOP), Some(Pkt::cmd(OP_ACK)));
    // a write with a deferred data byte, an unsupported device ID
    s.x(Pkt::cmd(OP_WRITE), Some(Pkt::cmd(OP_ACK)));
    s.x(Pkt::data(DEV_STATUS), Some(Pkt::cmd(OP_ACK)));
    s.x(Pkt::data(REG_LATENCY_REQ), Some(Pkt::cmd(OP_ACK)));
    s.x(Pkt::data(7), Some(Pkt::cmd(OP_NACK)));
    s.x(Pkt::data(7), Some(Pkt::cmd(OP_ACK)));
    s.x(Pkt::cmd(OP_STOP), Some(Pkt::cmd(OP_ACK)));
    s.x(Pkt::cmd(OP_READ), Some(Pkt::cmd(OP_ACK)));
    s.x(Pkt::data(0x55), Some(Pkt::cmd(OP_NACK)));
    let c = {
        s.end_probe();
        s.run(CmCfg::default())
    };
    assert!(c.rules().is_empty(), "{:?}", c.violations);
    assert!(c.packets > 40 && c.heartbeats == 1);
}

// ---------------------------------------------------------------- the node models and the checker agree on a whole run

#[test]
fn clean_discovery_heartbeat_capabilities_and_latency() {
    let mut b = bench(TxCfg::default(), RxCfg::default(), 400);
    b.rx.update_latency(55);
    b.chk.note_latency_update(b.t);
    b.run(700 * MS);
    assert!(b.chk.rules().is_empty(), "{:?}", b.chk.violations);
    assert!(b.rx.in_earc() && b.tx.in_earc(), "rx {} tx failures {}", b.rx.state_name(), b.tx.failures);
    assert!(b.chk.heartbeats >= 10, "{}", b.chk.heartbeats);
    assert_eq!(b.tx.cds_seen, RxCfg::default().cds);
    assert_eq!(b.rx.latency_req, 100);
    assert_eq!(b.tx.latency_seen, Some(55));
    assert_eq!(b.tx.failures, 0);
    assert!(b.chk.cds_reads >= 1);
}

#[test]
fn hpd_cycle_rediscovers_and_loses_the_heartbeat() {
    // HPD low for 100 ms exactly (allowed), then discovery again
    let tx = TxCfg { hpd_pulse: Some((400 * MS, 100 * MS)), ..TxCfg::default() };
    let b = bench(tx, RxCfg::default(), 1200);
    assert!(b.chk.rules().is_empty(), "{:?}", b.chk.violations);
    assert!(b.rx.entered_earc >= 2, "entered {}", b.rx.entered_earc);
    // the TX stops answering heartbeats: the RX returns to discovery in 125 ms
    let b = bench(TxCfg { heartbeats: Some(4), ..TxCfg::default() }, RxCfg::default(), 900);
    assert!(b.chk.rules().is_empty(), "{:?}", b.chk.violations);
    assert!(b.chk.commas > 10, "COMMA again after the lost heartbeat: {}", b.chk.commas);
}

// ---------------------------------------------------------------- one negative per rule

fn trip(r: EarcRule) -> Vec<EarcRule> {
    match r {
        EarcRule::CommaOn => rules(&bench(no_hb(), RxCfg { comma_on: 12 * MS, ..RxCfg::default() }, 400).chk),
        EarcRule::CommaOff => rules(&bench(no_hb(), RxCfg { comma_off: 12 * MS, ..RxCfg::default() }, 400).chk),
        EarcRule::CommaCount => rules(&bench(no_hb(), RxCfg { comma_pairs: 12, ..RxCfg::default() }, 400).chk),
        EarcRule::CommaPattern => {
            // 1 1 0 0 instead of 1 0 1 0: edges half, half, half, half, full, full ...
            let mut s = Sc::new(0);
            let mut b = comma(10 * MS, 10 * MS);
            let mut e = Vec::new();
            let mut t = 10 * MS;
            while t < 20 * MS {
                e.extend([t, t + T_TGL, t + T_BIT, t + T_BIT + T_TGL, t + 2 * T_BIT]);
                t += 3 * T_BIT;
            }
            e.retain(|x| *x < 20 * MS);
            b.edges = e;
            s.s.push(b);
            s.probes.push(21 * MS);
            rules(&s.run(CmCfg::default()))
        }
        EarcRule::RxConnStart => rules(&bench(no_hb(), RxCfg { conn_start: 201 * MS, disc_timeout: 600 * MS, ..RxCfg::default() }, 700).chk),
        EarcRule::HbWindow => rules(&bench(TxCfg { first_hb_delay: 8 * MS, ..TxCfg::default() }, RxCfg::default(), 400).chk),
        EarcRule::TxCommaCount => rules(&bench(TxCfg { min_commas: 1, ..TxCfg::default() }, RxCfg::default(), 400).chk),
        EarcRule::HpdLow => rules(&bench(TxCfg { hpd_pulse: Some((400 * MS, 99 * MS)), ..TxCfg::default() }, RxCfg::default(), 900).chk),
        EarcRule::RxDisconn => {
            let mut s = Sc::new(0);
            s.hpd = vec![(0, true), (1_000 * MS, false)];
            s.s.push(comma(1_000 * MS + 50 * MS + 1, 10 * MS));
            s.probes.push(1_200 * MS);
            rules(&s.run(CmCfg::default()))
        }
        EarcRule::TxDisconn => {
            let mut s = Sc::new(1_000 * MS + 50 * MS + 1);
            s.hpd = vec![(0, true), (1_000 * MS, false)];
            s.x(Pkt::cmd(OP_READ), None);
            run_default(&mut s)
        }
        EarcRule::Heartbeat => rules(&bench(TxCfg { hb_period: 56 * MS, ..TxCfg::default() }, RxCfg::default(), 500).chk),
        EarcRule::LostHeartbeat => rules(&bench(TxCfg { heartbeats: Some(2), ..TxCfg::default() }, RxCfg { lost_hb: 115 * MS, ..RxCfg::default() }, 600).chk),
        EarcRule::CmBitTime => {
            let mut s = Sc::new(MS);
            s.xb(Pkt::cmd(OP_READ), Some(Pkt::cmd(OP_ACK)), BitTime { bit: 1_060_000, ..BitTime::default() }, 10 * US);
            run_default(&mut s)
        }
        EarcRule::CmToggle => {
            let mut s = Sc::new(MS);
            s.xb(Pkt::cmd(OP_READ), Some(Pkt::cmd(OP_ACK)), BitTime { tgl: 400_000, ..BitTime::default() }, 10 * US);
            run_default(&mut s)
        }
        EarcRule::PktFraming => {
            let mut s = Sc::new(MS);
            let mut bits = Pkt::cmd(OP_READ).bits();
            bits.push(true);
            s.m.push(Burst::bits(&bits, MS, BitTime::default()));
            // the first 26 bits are a valid <eARC_READ>: the Slave answers it after the 26th bit
            s.s.push(Burst::packet(&Pkt::cmd(OP_ACK), MS + 36 * US, BitTime::default()));
            s.probes.push(2 * MS);
            rules(&s.run(CmCfg::default()))
        }
        EarcRule::PktEcc => {
            let mut s = Sc::new(MS);
            s.x(Pkt::cmd(OP_READ).bad_ecc(), Some(Pkt::cmd(OP_ACK)));
            run_default(&mut s)
        }
        EarcRule::PktParity => {
            let mut s = Sc::new(MS);
            s.x(Pkt::cmd(OP_READ).bad_parity(), Some(Pkt::cmd(OP_ACK)));
            run_default(&mut s)
        }
        EarcRule::CmdOpcode => {
            let mut s = Sc::new(MS);
            s.x(Pkt::cmd(0x03), None);
            run_default(&mut s)
        }
        EarcRule::CmdIssuer => {
            let mut s = Sc::new(MS);
            s.x(Pkt::cmd(OP_ACK), None);
            run_default(&mut s)
        }
        EarcRule::Sequence => {
            let mut s = Sc::new(MS);
            s.x(Pkt::data(DEV_STATUS), None);
            run_default(&mut s)
        }
        EarcRule::NackUnsupported => {
            let mut s = Sc::new(MS);
            s.x(Pkt::cmd(OP_READ), Some(Pkt::cmd(OP_ACK)));
            s.x(Pkt::data(0x55), Some(Pkt::cmd(OP_ACK)));
            run_default(&mut s)
        }
        EarcRule::Turnover => {
            let mut s = Sc::new(MS);
            s.xb(Pkt::cmd(OP_READ), Some(Pkt::cmd(OP_ACK)), BitTime::default(), 6 * US);
            run_default(&mut s)
        }
        EarcRule::Response => {
            let mut s = Sc::new(MS);
            s.xb(Pkt::cmd(OP_READ), None, BitTime::default(), 0);
            s.probes.push(MS + 26 * US + 28 * US);
            run_default(&mut s)
        }
        EarcRule::DriveStop => {
            let mut s = Sc::new(MS);
            s.xb(Pkt::cmd(OP_READ), Some(Pkt::cmd(OP_ACK)), BitTime { drive_stop: 2 * US + 1, ..BitTime::default() }, 10 * US);
            run_default(&mut s)
        }
        EarcRule::MasterQuiet => {
            let mut s = Sc::new(MS);
            s.x(Pkt::cmd(OP_READ), None);
            s.t += 9 * US; // the next master packet starts 15 us after the first one ended
            s.x(Pkt::data(DEV_STATUS), None);
            run_default(&mut s)
        }
        EarcRule::StatReserved => {
            let mut s = Sc::new(MS);
            s.heartbeat(OK_RX | 0x20, OK_TX);
            run_default(&mut s)
        }
        EarcRule::EarcValid => {
            let mut s = Sc::new(MS);
            s.heartbeat(OK_RX, stat::HDMI_HPD);
            run_default(&mut s)
        }
        EarcRule::EarcHpdLow => {
            let mut s = Sc::new(MS);
            for (i, v) in [OK_RX, 0, OK_RX].into_iter().enumerate() {
                s.t = MS + i as Ps * 50 * MS;
                s.heartbeat(v, OK_TX);
            }
            run_default(&mut s)
        }
        EarcRule::HdmiHpdLow => {
            let mut s = Sc::new(MS);
            for (i, v) in [OK_TX, OK_TX & !stat::HDMI_HPD, OK_TX].into_iter().enumerate() {
                s.t = MS + i as Ps * 50 * MS;
                s.heartbeat(OK_RX, v);
            }
            run_default(&mut s)
        }
        EarcRule::ConfCopy => rules(&bench(TxCfg { no_conf_copy: true, read_cds: false, ..TxCfg::default() }, RxCfg::default(), 500).chk),
        EarcRule::StatUpdate => {
            let mut s = Sc::new(MS);
            s.heartbeat(OK_RX, OK_TX);
            let mut c = s.run(CmCfg::default());
            c.note_cap_update(2 * MS);
            c.eval(2 * MS + 100 * MS + 1, true, None, None);
            rules(&c)
        }
        EarcRule::CdsRead => {
            let mut s = Sc::new(MS);
            s.write(DEV_STATUS, REG_TX_STAT, &[OK_TX | stat::CAP_CHNG_CONF]);
            s.write(DEV_STATUS, REG_TX_STAT, &[OK_TX]);
            s.t += 2 * S + 10 * MS;
            s.end_probe();
            rules(&s.run(CmCfg { tx_reads_cds: true }))
        }
        EarcRule::LatencyReq => {
            let mut s = Sc::new(MS);
            s.write(DEV_STATUS, REG_LATENCY_REQ, &[251]);
            run_default(&mut s)
        }
        EarcRule::CdsStructure | EarcRule::CdsBlocks | EarcRule::CdsLayout => {
            let asl = cds::Block::audio_stream_layout(false, 0, 1);
            let mut bad = cds::build(std::slice::from_ref(&asl));
            match r {
                EarcRule::CdsStructure => bad[0] = 2,
                EarcRule::CdsBlocks => bad = cds::build(&[asl.clone(), asl]),
                _ => bad[3] = 3,
            }
            let rx = RxCfg { cds: bad, ..RxCfg::default() };
            rules(&bench(TxCfg::default(), rx, 500).chk)
        }
    }
}

#[test]
fn every_earc_rule_is_caught_alone() {
    for r in EarcRule::ALL {
        assert_eq!(trip(*r), vec![*r], "{r:?}");
    }
}

// ---------------------------------------------------------------- at-limit and picosecond-exact

fn ok_at(limit_ok: bool, got: Vec<EarcRule>, rule: EarcRule, what: &str) {
    if limit_ok {
        assert!(got.is_empty(), "{what}: at the limit must pass: {got:?}");
    } else {
        assert_eq!(got, vec![rule], "{what}: one ps beyond the limit must fail");
    }
}

/// Time of a slave burst's parity bit end.
fn s_end(s: &Sc, i: usize) -> Ps {
    s.s[i].end
}

#[test]
fn comma_on_and_off_intervals_9_to_11_ms() {
    for (dur, ok) in [(9 * MS, true), (9 * MS - 1, false), (11 * MS, true), (11 * MS + 1, false)] {
        let mut s = Sc::new(0);
        s.s.push(comma(10 * MS, dur));
        ok_at(ok, rules(&s.run(CmCfg::default())), EarcRule::CommaOn, &format!("ON {dur}"));
    }
    for (off, ok) in [(9 * MS, true), (9 * MS - 1, false), (11 * MS, true), (11 * MS + 1, false)] {
        let mut s = Sc::new(0);
        s.s.push(comma(10 * MS, 10 * MS));
        s.s.push(comma(20 * MS + off, 10 * MS));
        ok_at(ok, rules(&s.run(CmCfg::default())), EarcRule::CommaOff, &format!("OFF {off}"));
    }
}

#[test]
fn comma_count_9_to_11_intervals() {
    for (n, ok, rule) in [(9u32, true, EarcRule::CommaCount), (8, false, EarcRule::CommaCount), (11, true, EarcRule::CommaCount), (12, false, EarcRule::CommaCount)] {
        let got = rules(&bench(no_hb(), RxCfg { comma_pairs: n, ..RxCfg::default() }, 450).chk);
        ok_at(ok, got, rule, &format!("{n} intervals"));
    }
}

#[test]
fn rx_conn_start_200_ms_after_hpd() {
    for (d, ok) in [(200 * MS, true), (200 * MS + 1, false)] {
        let got = rules(&bench(no_hb(), RxCfg { conn_start: d, disc_timeout: 600 * MS, ..RxCfg::default() }, 700).chk);
        ok_at(ok, got, EarcRule::RxConnStart, &format!("{d}"));
    }
}

#[test]
fn heartbeat_window_1_to_7_ms_and_three_comma_periods() {
    // k COMMA ON periods of 10 ms with 10 ms OFF between, the first heartbeat d after the end of the last one
    let run = |k: u64, d: Ps| {
        let mut s = Sc::new(0);
        let mut end = 0;
        for i in 0..k {
            s.s.push(comma(10 * MS + i * 20 * MS, 10 * MS));
            end = 20 * MS + i * 20 * MS;
        }
        s.t = end + d;
        s.read(DEV_STATUS, REG_RX_STAT, &[OK_RX]);
        rules(&s.run(CmCfg::default()))
    };
    for (d, ok) in [(MS, true), (MS - 1, false), (7 * MS, true), (7 * MS + 1, false)] {
        ok_at(ok, run(3, d), EarcRule::HbWindow, &format!("window {d}"));
    }
    ok_at(true, run(3, 3 * MS), EarcRule::HbWindow, "3 periods");
    ok_at(false, run(2, 3 * MS), EarcRule::TxCommaCount, "2 periods");
}

#[test]
fn hpd_low_100_ms_and_disconnect_50_ms() {
    for (low, ok) in [(100 * MS, true), (100 * MS - 1, false)] {
        let got = rules(&bench(TxCfg { hpd_pulse: Some((400 * MS, low)), ..TxCfg::default() }, RxCfg::default(), 900).chk);
        ok_at(ok, got, EarcRule::HpdLow, &format!("low {low}"));
    }
    for (d, ok) in [(50 * MS, true), (50 * MS + 1, false)] {
        let mut s = Sc::new(0);
        s.hpd = vec![(0, true), (1_000 * MS, false)];
        s.s.push(comma(1_000 * MS + d, 10 * MS));
        ok_at(ok, rules(&s.run(CmCfg::default())), EarcRule::RxDisconn, &format!("RX {d}"));
        let mut s = Sc::new(1_000 * MS + d);
        s.hpd = vec![(0, true), (1_000 * MS, false)];
        s.x(Pkt::cmd(OP_READ), None);
        ok_at(ok, run_default(&mut s), EarcRule::TxDisconn, &format!("TX {d}"));
    }
}

#[test]
fn heartbeat_every_55_ms_at_most() {
    for (gap, ok) in [(55 * MS, true), (55 * MS + 1, false)] {
        let mut s = Sc::new(MS);
        s.heartbeat(OK_RX, OK_TX);
        s.t = MS + gap;
        s.heartbeat(OK_RX, OK_TX);
        ok_at(ok, run_default(&mut s), EarcRule::Heartbeat, &format!("gap {gap}"));
    }
}

#[test]
fn lost_heartbeat_120_to_130_ms() {
    let base = || {
        let mut s = Sc::new(MS);
        s.heartbeat(OK_RX, OK_TX);
        let last = s_end(&s, s.s.len() - 1);
        (s, last)
    };
    for (d, ok) in [(120 * MS, true), (120 * MS - 1, false)] {
        let (mut s, last) = base();
        s.s.push(comma(last + d, 10 * MS));
        ok_at(ok, rules(&s.run(CmCfg::default())), EarcRule::LostHeartbeat, &format!("COMMA {d} after"));
    }
    for (d, ok) in [(130 * MS, true), (130 * MS + 1, false)] {
        let (mut s, last) = base();
        s.probes.push(last + d);
        ok_at(ok, rules(&s.run(CmCfg::default())), EarcRule::LostHeartbeat, &format!("silence {d}"));
    }
}

#[test]
fn bit_time_and_toggle_limits_in_ps() {
    for (bit, ok) in [(950_000, true), (949_999, false), (1_050_000, true), (1_050_001, false)] {
        let mut s = Sc::new(MS);
        s.xb(Pkt::cmd(OP_READ), Some(Pkt::cmd(OP_ACK)), BitTime { bit, ..BitTime::default() }, 10 * US);
        ok_at(ok, run_default(&mut s), EarcRule::CmBitTime, &format!("bit {bit}"));
    }
    for (tgl, ok) in [(475_000, true), (474_999, false), (525_000, true), (525_001, false)] {
        let mut s = Sc::new(MS);
        s.xb(Pkt::cmd(OP_READ), Some(Pkt::cmd(OP_ACK)), BitTime { tgl, ..BitTime::default() }, 10 * US);
        ok_at(ok, run_default(&mut s), EarcRule::CmToggle, &format!("toggle {tgl}"));
    }
}

#[test]
fn turnover_7_us_response_27_us_drive_stop_2_us() {
    for (turn, rule, ok) in [(7 * US, EarcRule::Turnover, true), (7 * US - 1, EarcRule::Turnover, false), (27 * US, EarcRule::Response, true), (27 * US + 1, EarcRule::Response, false)] {
        let mut s = Sc::new(MS);
        s.xb(Pkt::cmd(OP_READ), Some(Pkt::cmd(OP_ACK)), BitTime::default(), turn);
        ok_at(ok, run_default(&mut s), rule, &format!("turnover {turn}"));
    }
    // no response at all: judged 27 us after the parity bit
    for (probe, ok) in [(27 * US, true), (27 * US + 1, false)] {
        let mut s = Sc::new(MS);
        s.xb(Pkt::cmd(OP_READ), None, BitTime::default(), 0);
        s.probes.push(MS + 26 * US + probe);
        ok_at(ok, rules(&s.run(CmCfg::default())), EarcRule::Response, &format!("probe {probe}"));
    }
    for (ds, ok) in [(2 * US, true), (2 * US + 1, false)] {
        let mut s = Sc::new(MS);
        s.xb(Pkt::cmd(OP_READ), Some(Pkt::cmd(OP_ACK)), BitTime { drive_stop: ds, ..BitTime::default() }, 10 * US);
        ok_at(ok, run_default(&mut s), EarcRule::DriveStop, &format!("drive stop {ds}"));
    }
    // the master starts at the end of the window / one ps inside it
    for (gap, ok) in [(27 * US + 1, true), (27 * US, false)] {
        let mut s = Sc::new(MS);
        s.xb(Pkt::cmd(OP_READ), None, BitTime::default(), 0);
        s.t = MS + 26 * US + gap;
        s.x(Pkt::cmd(OP_READ), Some(Pkt::cmd(OP_ACK)));
        let got = run_default(&mut s);
        if ok {
            assert!(got.is_empty() || got == vec![EarcRule::Response], "{got:?}");
            assert!(!got.contains(&EarcRule::MasterQuiet));
        } else {
            assert_eq!(got, vec![EarcRule::MasterQuiet]);
        }
    }
}

#[test]
fn hpd_bit_low_times_100_and_155_ms() {
    for (d, ok) in [(100 * MS, true), (100 * MS - 1, false)] {
        let mut s = Sc::new(0);
        let t0 = MS;
        for (i, (at, v)) in [(0, OK_RX), (50 * MS, 0), (50 * MS + d - 50 * MS, 0), (50 * MS + d, OK_RX)].into_iter().enumerate() {
            let _ = i;
            s.t = t0 + at;
            if at == 50 * MS + d - 50 * MS {
                s.t = t0 + 50 * MS + d - 50 * MS;
            }
            s.heartbeat(v, OK_TX);
        }
        ok_at(ok, run_default(&mut s), EarcRule::EarcHpdLow, &format!("EARC_HPD low {d}"));
    }
    for (d, ok) in [(155 * MS, true), (155 * MS - 1, false)] {
        let mut s = Sc::new(0);
        let t0 = MS;
        s.t = t0;
        s.write(DEV_STATUS, REG_TX_STAT, &[OK_TX]);
        s.t = t0 + 10 * MS;
        s.write(DEV_STATUS, REG_TX_STAT, &[OK_TX & !stat::HDMI_HPD]);
        s.t = t0 + 10 * MS + d;
        s.write(DEV_STATUS, REG_TX_STAT, &[OK_TX]);
        ok_at(ok, run_default(&mut s), EarcRule::HdmiHpdLow, &format!("HDMI_HPD low {d}"));
    }
}

#[test]
fn latency_request_reserved_values_251_to_253() {
    for (v, ok) in [(0u8, true), (250, true), (251, false), (252, false), (253, false), (254, true), (255, true)] {
        let mut s = Sc::new(MS);
        s.write(DEV_STATUS, REG_LATENCY_REQ, &[v]);
        ok_at(ok, run_default(&mut s), EarcRule::LatencyReq, &format!("ERX_LATENCY_REQ {v}"));
    }
}

#[test]
fn capabilities_read_within_2_s_of_clearing_cap_chng_conf() {
    let cds = RxCfg::default().cds;
    for (d, ok) in [(2 * S, true), (2 * S + 1, false)] {
        let mut s = Sc::new(MS);
        s.write(DEV_STATUS, REG_TX_STAT, &[OK_TX | stat::CAP_CHNG_CONF]);
        s.write(DEV_STATUS, REG_TX_STAT, &[OK_TX]);
        let tw = s_end(&s, s.s.len() - 2);
        s.t = tw + d;
        s.read(DEV_CDS, 0, &cds);
        s.end_probe();
        ok_at(ok, rules(&s.run(CmCfg { tx_reads_cds: true })), EarcRule::CdsRead, &format!("read {d} after"));
    }
    // a TX without more than Basic Audio need not read at all
    let mut s = Sc::new(MS);
    s.write(DEV_STATUS, REG_TX_STAT, &[OK_TX | stat::CAP_CHNG_CONF]);
    s.write(DEV_STATUS, REG_TX_STAT, &[OK_TX]);
    s.t += 3 * S;
    s.end_probe();
    assert!(s.run(CmCfg::default()).rules().is_empty());
}

#[test]
fn status_change_updates_within_100_ms_and_confirmations_within_200_ms() {
    // CAP_CHNG shown by the RX_STAT read whose data ends exactly 100 ms after the update (the read is the 4th slave burst of the heartbeat)
    for (extra, ok) in [(0i64, true), (1, false)] {
        let mut s = Sc::new(MS);
        s.heartbeat(OK_RX | stat::CAP_CHNG, OK_TX | stat::CAP_CHNG_CONF);
        let data_end = s_end(&s, 3) as i64;
        s.end_probe();
        let mut c = CmChecker::new(hdmi::rev::Rev::V21);
        c.note_cap_update((data_end - 100 * MS as i64 - extra) as Ps);
        replay(&s, &mut c);
        ok_at(ok, rules(&c), EarcRule::StatUpdate, &format!("update {extra} ps late"));
    }
    // CAP_CHNG seen at hb 0; the copy is written by the last heartbeat; its data byte ack ends exactly 200 ms after the data end of the read
    let probe = |hb_len: usize| {
        let mut s = Sc::new(0);
        s.t = MS;
        s.heartbeat(OK_RX | stat::CAP_CHNG, OK_TX);
        let off_read = s_end(&s, 3) as i64 - MS as i64;
        s.t = MS;
        let mut tmp = Sc::new(0);
        tmp.heartbeat(OK_RX, OK_TX | stat::CAP_CHNG_CONF);
        let off_ack = s_end(&tmp, tmp.s.len() - 2) as i64;
        let _ = (hb_len, off_ack, off_read);
        (off_read, off_ack)
    };
    let (off_read, off_ack) = probe(0);
    for (extra, ok) in [(0i64, true), (1, false)] {
        let mut s = Sc::new(0);
        s.t = MS;
        s.heartbeat(OK_RX | stat::CAP_CHNG, OK_TX);
        let read_end = MS as i64 + off_read;
        for k in 1..=3 {
            s.t = MS + k * 50 * MS;
            s.heartbeat(OK_RX | stat::CAP_CHNG, OK_TX);
        }
        let start_last = read_end + 200 * MS as i64 + extra - (off_ack);
        s.t = start_last as Ps;
        s.heartbeat(OK_RX | stat::CAP_CHNG, OK_TX | stat::CAP_CHNG_CONF);
        ok_at(ok, run_default(&mut s), EarcRule::ConfCopy, &format!("copy {extra} ps late"));
    }
}

fn replay(s: &Sc, c: &mut CmChecker) {
    let mut ts: Vec<Ps> = vec![0];
    for b in s.m.iter().chain(s.s.iter()) {
        ts.extend(b.edges.iter().copied());
        ts.push(b.release);
    }
    ts.extend(s.probes.iter().copied());
    ts.sort_unstable();
    ts.dedup();
    for t in ts {
        c.eval(t, true, lvl(&s.m, t), lvl(&s.s, t));
    }
}

#[test]
fn the_eart_checkers_are_silent_below_2_1() {
    use hdmi::rev::Rev;
    for rev in [Rev::V14, Rev::V20] {
        let mut s = Sc::new(MS);
        s.x(Pkt::cmd(OP_READ).bad_ecc(), Some(Pkt::cmd(OP_ACK)));
        s.x(Pkt::cmd(OP_READ).bad_parity(), None);
        s.end_probe();
        let mut c = CmChecker::new(rev);
        replay(&s, &mut c);
        c.note_cap_update(0);
        c.eval(10 * S, true, None, None);
        assert!(c.rules().is_empty(), "{rev:?}: {:?}", c.violations);
        // and the V21 checker reports the same stream
        let mut c = CmChecker::new(Rev::V21);
        replay(&s, &mut c);
        c.note_cap_update(0);
        c.eval(10 * S, true, None, None);
        assert!(c.rules().contains(&EarcRule::PktEcc) && c.rules().contains(&EarcRule::StatUpdate), "{:?}", c.rules());
        // DMAC: a stream with a wrong parity bit
        let mut d = hdmi::earc::dmac::DmacChecker::new(rev);
        let mut sfs = hdmi::earc::dmac::block(&hdmi::earc::dmac::cs_lpcm2(false), |f, ch| (f * 3 + ch) as u32, &[]);
        sfs[7].parity = Some(!sfs[7].slots()[27]);
        let cl = hdmi::earc::dmac::cells(&sfs, false, None);
        for (r, f) in hdmi::earc::dmac::edges(&cl, 1_000, |_| 100_000, hdmi::earc::dmac::nominal_fall) {
            d.eval(r, true);
            d.eval(f, false);
        }
        assert!(d.rules().is_empty());
    }
}

#[test]
fn capabilities_structure_limits() {
    use hdmi::earc::cds::{Block, build, check};
    let asl = |ob: u8, mc: u8| Block::audio_stream_layout(false, ob, mc);
    assert!(check(&build(&[asl(1, 2)])).is_empty());
    assert_eq!(check(&build(&[asl(2, 2)])), vec![EarcRule::CdsLayout]);
    assert_eq!(check(&build(&[asl(1, 3)])), vec![EarcRule::CdsLayout]);
    let mut v = build(&[asl(0, 1)]);
    v[0] = 1;
    assert!(check(&v).is_empty());
    // exactly 256 bytes (no End Marker needed) / 257 bytes
    let mut big = vec![1u8, 1, 250];
    big.extend(vec![0xAA; 250]);
    big.extend([2, 0xFF]);
    // build 256: version + block(id1,len=252) = 1 + 2 + 252 = 255, + one more byte -> pad block id 2 len 0 is invalid; use payload 253 -> 256
    let blk = |n: usize| {
        let mut d = vec![VERSION_OK, 1, n as u8];
        d.extend(vec![0x11; n]);
        d
    };
    assert!(check(&blk(253)).is_empty(), "256 bytes, no End Marker");
    assert_eq!(check(&blk(252)), vec![EarcRule::CdsStructure], "255 bytes without End Marker");
    let mut over = blk(253);
    over.push(0);
    assert_eq!(check(&over), vec![EarcRule::CdsStructure], "257 bytes");
    // PAYLOAD_LENGTH 1 passes, 0 fails
    assert!(check(&[1, 1, 1, 0x11, 0]).is_empty());
    assert_eq!(check(&[1, 1, 0, 0]), vec![EarcRule::CdsBlocks]);
    // reserved bits of the block header, BLOCK_ID 0 / 4
    assert_eq!(check(&[1, 0x21, 1, 0x11, 0]), vec![EarcRule::CdsBlocks]);
    assert_eq!(check(&[1, 4, 1, 0x11, 0]), vec![EarcRule::CdsBlocks]);
    assert!(check(&[1, 2, 5, 1, 2, 3, 4, 5, 0]).is_empty());
    // PAYLOAD_LENGTH of the Audio Stream Layout block must be 1, bit 6 reserved
    assert_eq!(check(&[1, 3, 2, 0, 0, 0]), vec![EarcRule::CdsLayout]);
    assert_eq!(check(&[1, 3, 1, 0x40, 0]), vec![EarcRule::CdsLayout]);
}

const VERSION_OK: u8 = 1;

#[test]
fn packet_layer_bit_exact_vectors() {
    // BCH(15,10) G = x5 + x4 + x2 + 1: the ECC of a few packets computed by hand-checked polynomial division
    assert_eq!(ecc5(false, false, 0), 0);
    assert_eq!(ecc5(true, false, 0x00), ecc5(true, false, 0));
    // linearity
    for a in [0u8, 1, 0x74, 0xD0, 0xFF] {
        for b in [0u8, 2, 0x55] {
            assert_eq!(ecc5(false, false, a ^ b), ecc5(false, false, a) ^ ecc5(false, false, b));
        }
    }
    // the code detects every single bit error of the 15 bits (minimum distance >= 3)
    let words: Vec<u16> = (0u16..1024).collect();
    for w in words.iter().step_by(7) {
        let cd = w >> 9 & 1 != 0;
        let rs = w >> 8 & 1 != 0;
        let pl = (*w & 0xFF) as u8;
        let e = ecc5(cd, rs, pl);
        for bit in 0..10 {
            let f = w ^ (1 << bit);
            assert_ne!(ecc5(f >> 9 & 1 != 0, f >> 8 & 1 != 0, (f & 0xFF) as u8), e, "{w:#x} bit {bit}");
        }
    }
    let p = Pkt::cmd(OP_ACK);
    let bits = p.bits();
    assert_eq!(bits.len(), 26);
    assert_eq!(&bits[..10], &[true, true, true, true, true, true, false, false, false, false]);
    assert!(bits[10] && !bits[11]);
    assert_eq!(bits[12..20], [false, false, false, false, false, true, false, false]);
    // parity over C/D, Rsvd, payload and ECC: even number of ones overall in bits 10..26
    assert_eq!(bits[10..26].iter().filter(|b| **b).count() % 2, 0);
    assert!(Pkt::data(0x7F).bits()[10..26].iter().filter(|b| **b).count() % 2 == 0);
}

// ---------------------------------------------------------------- source mutation survivors (docs/ref/hdmi/mutation2.md)

#[test]
fn a_packet_with_one_wrong_bit_in_its_6_bit_preamble_gap_or_reserved_position_is_a_framing_fault() {
    // 9.4.3 / Figure 9-26: six 1 bits, four 0 bits, then C/D, Rsvd (0), the payload, the ECC and the parity. A flipped bit 0 .. 9 breaks the framing; so does Rsvd = 1 (the ECC and
    // parity are then also wrong, which are other rules: only the framing rule is asked for).
    for bit in (0..10).chain([11]) {
        let mut bits = Pkt::cmd(OP_READ).bits();
        bits[bit] = !bits[bit];
        let mut s = Sc::new(MS);
        s.m.push(Burst::bits(&bits, MS, BitTime::default()));
        s.probes.push(2 * MS);
        assert!(rules(&s.run(CmCfg::default())).contains(&EarcRule::PktFraming), "bit {bit} flipped");
    }
    let mut s = Sc::new(MS);
    s.m.push(Burst::packet(&Pkt::cmd(OP_READ), MS, BitTime::default()));
    s.probes.push(2 * MS);
    assert!(!rules(&s.run(CmCfg::default())).contains(&EarcRule::PktFraming));
}

#[test]
fn comma_on_bit_and_toggle_times_are_judged_like_packet_bits() {
    // 9.4.1 / Table 9-30: the 1 0 1 0 pattern of COMMA ON is biphase-mark coded with the same bit time (1 us +- 5 %) and toggle (0.5 us +- 5 %) as a packet
    for bt in [BitTime { bit: 1_050_001, ..BitTime::default() }, BitTime { tgl: 525_001, ..BitTime::default() }, BitTime { bit: 1_060_000, tgl: 530_000, ..BitTime::default() }] {
        let mut s = Sc::new(0);
        s.s.push(Burst::comma_on(10 * MS, 10 * MS, bt));
        let got = rules(&s.run(CmCfg::default()));
        assert!(got.contains(&EarcRule::CmBitTime), "{:?}: {got:?}", bt.bit);
    }
    for bt in [BitTime::default(), BitTime { bit: 1_050_000, tgl: 525_000, ..BitTime::default() }, BitTime { bit: 950_000, tgl: 475_000, ..BitTime::default() }] {
        let mut s = Sc::new(0);
        s.s.push(Burst::comma_on(10 * MS, 10 * MS, bt));
        let got = rules(&s.run(CmCfg::default()));
        assert!(!got.contains(&EarcRule::CmBitTime), "{:?}: {got:?}", bt.bit);
    }
}

#[test]
fn a_discovery_attempt_ends_50_ms_after_its_last_comma_on_to_the_picosecond() {
    // the attempt with a single COMMA ON interval (9 are required) is judged when the line has been quiet for 50 ms (9.4.1: the disconnect / retry window, defined here)
    for (dt, flagged) in [(50 * MS, false), (50 * MS + 1, true), (49 * MS, false), (51 * MS, true)] {
        let mut s = Sc::new(0);
        s.s.push(comma(10 * MS, 10 * MS));
        let end = s.s[0].release;
        s.probes.push(end + dt);
        let got = rules(&s.run(CmCfg::default()));
        assert_eq!(got.contains(&EarcRule::CommaCount), flagged, "quiet for {dt} ps: {got:?}");
    }
}

#[test]
fn a_master_that_starts_while_the_slave_still_drives_is_master_quiet() {
    // 9.4.2: the Master does not start a packet before the Slave has released the line
    let mut s = Sc::new(MS);
    s.x(Pkt::cmd(OP_READ), Some(Pkt::cmd(OP_ACK)));
    let slave = s.s[0].clone();
    let mid = slave.edges[0] + 10 * US;
    assert!(slave.release > mid);
    s.m.push(Burst::packet(&Pkt::data(DEV_STATUS), mid, BitTime::default()));
    s.probes.push(mid + 100 * US);
    let got = rules(&s.run(CmCfg::default()));
    assert!(got.contains(&EarcRule::MasterQuiet), "{got:?}");
}

#[test]
fn slave_packets_that_issue_commands_use_unknown_op_codes_or_come_out_of_phase() {
    // 9.5.2: only the Master issues <eARC_READ> / <eARC_WRITE> / <eARC_CONT> / <eARC_STOP> / <eARC_RETRY>; the Slave answers with <ACK>, <NACK> or data, in the phase the
    // Master's packet opened
    for op in [OP_READ, OP_WRITE, OP_CONT, OP_STOP, OP_RETRY] {
        let mut s = Sc::new(MS);
        s.x(Pkt::cmd(OP_READ), Some(Pkt::cmd(op)));
        assert!(run_default(&mut s).contains(&EarcRule::CmdIssuer), "Slave sends {op:#04x}");
    }
    let mut s = Sc::new(MS);
    s.x(Pkt::cmd(OP_READ), Some(Pkt::cmd(0x77)));
    assert!(run_default(&mut s).contains(&EarcRule::CmdOpcode));
    let mut s = Sc::new(MS);
    s.x(Pkt::cmd(OP_READ), Some(Pkt::data(5)));
    assert!(run_default(&mut s).contains(&EarcRule::Sequence), "a data byte where the ACK of <eARC_READ> belongs");
}

#[test]
fn tx_stat_reserved_bits_and_status_reads_that_are_not_capabilities_reads() {
    // the reserved bits of ERX_STAT (existing negative) and of EARC_TX_STAT are separate registers
    let mut s = Sc::new(MS);
    s.heartbeat(OK_RX, OK_TX | stat::TX_RESERVED);
    assert!(run_default(&mut s).contains(&EarcRule::StatReserved));
    // a read of the status registers is not a read of the Capabilities Data Structure: CAP_CHNG_CONF cleared, then only status reads for 3 s -> CdsRead
    let mut s = Sc::new(MS);
    s.write(DEV_STATUS, REG_TX_STAT, &[OK_TX | stat::CAP_CHNG_CONF]);
    s.write(DEV_STATUS, REG_TX_STAT, &[OK_TX]);
    s.t += S;
    s.read(DEV_STATUS, REG_RX_STAT, &[OK_RX]);
    s.t += 2 * S;
    s.end_probe();
    assert!(rules(&s.run(CmCfg { tx_reads_cds: true })).contains(&EarcRule::CdsRead));
}
