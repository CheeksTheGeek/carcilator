// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! OC-DL-35 .. OC-DL-40: sync headers, per-lane parity, scrambler, lane multiplexing, lane skew. Every rule has a negative test, an at-limit test and a picosecond-exact
//! test; every fault knob of `PhyTx` is caught by exactly its own rule.
#![allow(clippy::needless_range_loop)]

use opencapi::flit::*;
use opencapi::phy::*;
use opencapi::phychk::*;
use opencapi::phyrules::PhyRule;
use opencapi::train::{Beat, TS1};
use periph::Ps;

fn data_flit(seed: u8) -> Flit {
    let mut f = Flit::zero(FLIT);
    for i in 0..64 {
        f.b[i] = seed.wrapping_mul(37).wrapping_add((i as u8).wrapping_mul(29)) ^ 0x5C;
    }
    f
}

struct P {
    tx: PhyTx,
    chk: PhyChk,
    t: Ps,
    d: usize,
}

impl P {
    fn new(cfg: PhyCfg, ccfg: PhyChkCfg, d: usize) -> P {
        P { tx: PhyTx::new(cfg), chk: PhyChk::new(ccfg), t: 0, d }
    }
    fn plain() -> P {
        P::new(PhyCfg::default(), PhyChkCfg::default(), 0)
    }
    fn send_with(&mut self, b: Beat, f: impl FnOnce(&mut Vec<Cycle>)) -> Ps {
        let t = self.t;
        let mut c = self.tx.beat(t, &b);
        f(&mut c);
        self.chk.beat(self.d, t, &b, &c);
        self.t += c.len() as Ps * CYCLE_PS;
        t
    }
    fn send(&mut self, b: Beat) -> Ps {
        self.send_with(b, |_| {})
    }
    fn train(&mut self) {
        self.send(Beat::A);
        self.send(Beat::Sync);
        for _ in 0..3 {
            self.send(Beat::Block(TS1));
        }
    }
    fn flits(&mut self, n: u8) {
        for s in 0..n {
            self.send(Beat::Flit(data_flit(s)));
        }
    }
    fn only(&self, r: PhyRule) -> bool {
        self.chk.rules() == vec![r]
    }
    fn none(&self) -> bool {
        self.chk.violations().is_empty()
    }
    fn first_t(&self, r: PhyRule) -> Ps {
        self.chk.violations().iter().find(|v| v.rule == r).map(|v| v.t).unwrap_or(u64::MAX)
    }
    fn dump(&self) -> String {
        format!("{:?}", self.chk.violations())
    }
}

// ---- OC-DL-35 SyncHdr ----

#[test]
fn sync_hdr_negative() {
    let mut p = P::plain();
    p.train();
    p.flits(3);
    p.send_with(Beat::Flit(data_flit(9)), |c| c[0].hdr[4] = HDR_CTL);
    p.flits(2);
    assert!(p.only(PhyRule::SyncHdr), "{}", p.dump());
    // '00' / '11' are not legal without error detection per lane
    let mut p = P::plain();
    p.train();
    p.send_with(Beat::Flit(data_flit(1)), |c| c[0].hdr[0] = 3);
    assert!(p.only(PhyRule::SyncHdr), "{}", p.dump());
    // a control block with a data header
    let mut p = P::plain();
    p.send(Beat::Block(TS1));
    p.send_with(Beat::Block(TS1), |c| c[0].hdr[7] = HDR_DATA);
    assert!(p.only(PhyRule::SyncHdr), "{}", p.dump());
}

#[test]
fn sync_hdr_at_limit() {
    // the legal set: '10' on control blocks, '01' on data blocks, nothing else on any lane, in every mode
    for (m, rev) in [(Mode::X8, false), (Mode::X8, true), (Mode::Outside, false), (Mode::Inside, true)] {
        let mut p = P::new(PhyCfg { mode: m, reverse: rev, ..Default::default() }, PhyChkCfg { mode: m, reverse: rev, ..Default::default() }, 1);
        p.train();
        p.flits(20);
        p.send(Beat::Block(TS1));
        p.flits(5);
        assert!(p.none(), "{m:?} {rev}: {}", p.dump());
    }
}

#[test]
fn sync_hdr_ps_exact() {
    let mut p = P::plain();
    p.train();
    p.flits(5);
    let t = p.send_with(Beat::Flit(data_flit(1)), |c| c[0].hdr[2] = 0);
    assert_eq!(p.first_t(PhyRule::SyncHdr), t);
    assert_eq!(t % SLOT_PS, 0);
}

// ---- OC-DL-36 LaneParity ----

fn par_p() -> P {
    P::new(PhyCfg { parity: true, ..Default::default() }, PhyChkCfg { parity: true, ..Default::default() }, 0)
}

#[test]
fn lane_parity_negative() {
    let mut p = par_p();
    p.train();
    p.flits(10);
    // find a block whose previous block had odd parity on lane 3 and send the wrong header
    p.send_with(Beat::Flit(data_flit(10)), |c| c[0].hdr[3] = if c[0].hdr[3] == HDR_DATA { 0 } else { HDR_DATA });
    p.flits(3);
    assert!(p.only(PhyRule::LaneParity), "{}", p.dump());
    // '00' and '11' must alternate: swap them
    let mut p = par_p();
    p.train();
    let mut hit = false;
    for s in 0..40 {
        p.send_with(Beat::Flit(data_flit(s)), |c| {
            for l in 0..8 {
                if !hit && (c[0].hdr[l] == 0 || c[0].hdr[l] == 3) {
                    c[0].hdr[l] ^= 3;
                    hit = true;
                }
            }
        });
    }
    assert!(hit && p.only(PhyRule::LaneParity), "{}", p.dump());
}

#[test]
fn lane_parity_at_limit() {
    // first header after training is '01'; long runs of odd and even blocks, retraining in the middle (the alternation restarts)
    let mut p = par_p();
    p.train();
    p.flits(60);
    p.send(Beat::Block(TS1));
    p.flits(60);
    assert!(p.none(), "{}", p.dump());
    // a block of all zeros has even parity on every lane: every following header is '01'
    let mut p = par_p();
    p.train();
    for _ in 0..8 {
        p.send(Beat::Flit(Flit::zero(FLIT)));
    }
    assert!(p.none(), "{}", p.dump());
    // a lane whose bytes have exactly one bit set per block is odd every time
    let mut f = Flit::zero(FLIT);
    f.b[0] = 1;
    let mut p = par_p();
    p.train();
    for _ in 0..8 {
        p.send(Beat::Flit(f));
    }
    assert!(p.none(), "{}", p.dump());
}

#[test]
fn lane_parity_ps_exact() {
    let mut p = par_p();
    p.train();
    p.flits(6);
    let t = p.send_with(Beat::Flit(data_flit(7)), |c| c[0].hdr[1] = if c[0].hdr[1] == HDR_DATA { 3 } else { HDR_DATA });
    assert_eq!(p.first_t(PhyRule::LaneParity), t);
}

// ---- OC-DL-37 Scrambler ----

#[test]
fn scrambler_negative() {
    // one wrong keystream bit pattern in one lane
    let mut p = P::plain();
    p.train();
    p.flits(4);
    p.send_with(Beat::Flit(data_flit(3)), |c| c[2].w[5] ^= 0x0040);
    assert!(p.only(PhyRule::Scrambler), "{}", p.dump());
    // an unscrambled TS1 does not carry a PRBS23 keystream: the lock fails
    let mut p = P::plain();
    p.send_with(Beat::Block(TS1), |c| {
        for (k, cy) in c.iter_mut().enumerate() {
            for l in 0..8 {
                cy.w[l] = (TS1 >> (16 * k)) as u16;
            }
        }
    });
    assert!(p.only(PhyRule::Scrambler), "{}", p.dump());
    // a keystream reset at retraining (10.3 note 1)
    let mut p = P::plain();
    p.tx.fault = PhyFault::ScramblerReset;
    p.train();
    p.flits(5);
    p.send(Beat::Block(TS1));
    p.flits(2);
    assert!(p.only(PhyRule::Scrambler), "{}", p.dump());
}

#[test]
fn scrambler_at_limit() {
    // 2000 flits and several retrains: the stream runs on (period 2^23 - 1 bits, no wrap inside a run this short, no reset)
    let mut p = P::plain();
    p.train();
    for r in 0..5 {
        p.flits(200);
        p.send(Beat::Block(TS1));
        p.send(Beat::Block(TS1));
        let _ = r;
    }
    assert!(p.none(), "{}", p.dump());
    // zeros, patterns and a new training from scratch relock the checker
    let mut p = P::plain();
    p.train();
    p.flits(3);
    p.send(Beat::Zeros);
    p.send(Beat::A);
    p.send(Beat::Sync);
    p.train();
    p.flits(3);
    assert!(p.none(), "{}", p.dump());
}

#[test]
fn scrambler_ps_exact() {
    let mut p = P::plain();
    p.train();
    p.flits(2);
    let t = p.send_with(Beat::Flit(data_flit(3)), |c| c[3].w[0] ^= 1);
    // the checker reports the time of the cycle with the wrong word: the last cycle of the beat
    assert_eq!(p.first_t(PhyRule::Scrambler), t + 3 * CYCLE_PS);
}

// ---- OC-DL-38 LaneMux ----

#[test]
fn lane_mux_negative() {
    // two lanes carry each other's bytes (injected before scrambling, like a wiring error in the multiplexer)
    let mut p = P::plain();
    p.train();
    p.flits(3);
    p.tx.fault = PhyFault::BadMux;
    p.flits(3);
    assert!(p.only(PhyRule::LaneMux), "{}", p.dump());
    // lanes reversed on the pins but the checker expects the table order (Table 2-21): every lane carries another lane's bytes
    let mut p = P::new(PhyCfg { reverse: true, ..Default::default() }, PhyChkCfg::default(), 0);
    p.train();
    p.flits(3);
    assert!(p.only(PhyRule::LaneMux), "{}", p.dump());
}

#[test]
fn lane_mux_at_limit() {
    for (m, rev) in [(Mode::X8, false), (Mode::X8, true), (Mode::Outside, false), (Mode::Outside, true), (Mode::Inside, false), (Mode::Inside, true)] {
        let mut p = P::new(PhyCfg { mode: m, reverse: rev, ..Default::default() }, PhyChkCfg { mode: m, reverse: rev, ..Default::default() }, 0);
        p.train();
        p.flits(30);
        assert!(p.none(), "{m:?} {rev}: {}", p.dump());
    }
}

#[test]
fn lane_mux_ps_exact() {
    let mut p = P::plain();
    p.train();
    p.flits(3);
    p.tx.fault = PhyFault::BadMux;
    let t = p.send(Beat::Flit(data_flit(8)));
    assert_eq!(p.first_t(PhyRule::LaneMux), t);
    assert_eq!(t % SLOT_PS, 0);
}

// ---- OC-DL-39 LaneSkew ----

fn skewed(d: usize, lane: usize, ps: Ps, ccfg: PhyChkCfg) -> P {
    let mut skew = [0; LANES];
    skew[lane] = ps;
    let mut p = P::new(PhyCfg { skew, ..Default::default() }, ccfg, d);
    p.train();
    p.flits(3);
    p
}

#[test]
fn lane_skew_negative() {
    assert!(skewed(0, 4, 400, PhyChkCfg::default()).only(PhyRule::LaneSkew));
    assert!(skewed(1, 4, 2600, PhyChkCfg::default()).only(PhyRule::LaneSkew));
    // a lane that is early by the same amount: the spread is what counts
    let mut skew = [0; LANES];
    skew[1] = 0;
    skew[6] = 1000;
    let mut p = P::new(PhyCfg { skew, ..Default::default() }, PhyChkCfg::default(), 0);
    p.train();
    assert!(p.only(PhyRule::LaneSkew), "{}", p.dump());
}

#[test]
fn lane_skew_at_limit() {
    // host: 10 UI = 387.87 ps, endpoint: 64 UI = 2482.4 ps, 32G host: 12.5 UI = 484.8 ps
    assert!(skewed(0, 4, 387, PhyChkCfg::default()).none());
    assert!(skewed(1, 4, 2482, PhyChkCfg::default()).none());
    assert!(skewed(0, 4, 484, PhyChkCfg { tx_skew_ui2: [25, 128], ..Default::default() }).none());
    assert!(skewed(0, 4, 0, PhyChkCfg::default()).none());
}

#[test]
fn lane_skew_ps_exact() {
    assert!(skewed(0, 4, 388, PhyChkCfg::default()).only(PhyRule::LaneSkew));
    assert!(skewed(1, 4, 2483, PhyChkCfg::default()).only(PhyRule::LaneSkew));
    assert!(skewed(0, 4, 485, PhyChkCfg { tx_skew_ui2: [25, 128], ..Default::default() }).only(PhyRule::LaneSkew));
    let mut p = P::new(PhyCfg { skew: [0, 0, 0, 0, 388, 0, 0, 0], ..Default::default() }, PhyChkCfg::default(), 0);
    let t = p.send(Beat::Block(TS1));
    assert_eq!(p.first_t(PhyRule::LaneSkew), t);
}

#[test]
fn lane_skew_equality_is_at_the_limit() {
    // 16.5 UI = 33 / 2 UI = 640 ps exactly (66 UI = 2560 ps): equality is within the limit, one ps more is not
    let cfg = PhyChkCfg { tx_skew_ui2: [33, 128], ..Default::default() };
    assert!(skewed(0, 4, 640, cfg.clone()).none());
    assert!(skewed(0, 4, 641, cfg).only(PhyRule::LaneSkew));
}

// ---- OC-DL-40 RxSkew ----

#[test]
fn rx_skew_negative_at_limit_and_exact() {
    let mut tx = PhyTx::new(PhyCfg::default());
    for (ps, bad) in [(0, false), (5120, false), (5121, true), (9000, true)] {
        let mut chk = PhyChk::new(PhyChkCfg::default());
        let mut cys = tx.beat(0, &Beat::Block(TS1));
        cys[0].skew[2] = ps;
        for cy in &cys {
            chk.rx_view(1, cy);
        }
        assert_eq!(chk.rules(), if bad { vec![PhyRule::RxSkew] } else { vec![] }, "{ps}");
        if bad {
            assert_eq!(chk.violations()[0].t, 0);
        }
    }
}

// ---- fault knobs: each caught by exactly its rule ----

fn fault_case(f: PhyFault, parity: bool, d: usize, want: PhyRule) {
    let ccfg = PhyChkCfg { parity, ..Default::default() };
    let mut p = P::new(PhyCfg { parity, ..Default::default() }, ccfg, d);
    p.tx.fault = f;
    p.tx.after = 20 * SLOT_PS;
    p.tx.skew_ps = if d == 0 { 400 } else { 2500 };
    p.train();
    p.flits(40);
    p.send(Beat::Block(TS1));
    p.flits(40);
    assert!(p.only(want), "{f:?}: {}", p.dump());
}

#[test]
fn every_phy_fault_is_caught_by_exactly_its_rule() {
    fault_case(PhyFault::BadHeader, false, 0, PhyRule::SyncHdr);
    fault_case(PhyFault::BadParity, true, 0, PhyRule::LaneParity);
    fault_case(PhyFault::BadScramble, false, 0, PhyRule::Scrambler);
    fault_case(PhyFault::ScramblerReset, false, 0, PhyRule::Scrambler);
    fault_case(PhyFault::BadMux, false, 0, PhyRule::LaneMux);
    fault_case(PhyFault::Skew, false, 0, PhyRule::LaneSkew);
    fault_case(PhyFault::Skew, false, 1, PhyRule::LaneSkew);
    // clean runs
    let mut p = P::plain();
    p.train();
    p.flits(100);
    assert!(p.none());
    for r in PhyRule::ALL {
        assert!(matches!(
            r,
            PhyRule::SyncHdr | PhyRule::LaneParity | PhyRule::Scrambler | PhyRule::LaneMux | PhyRule::LaneSkew | PhyRule::RxSkew
        ));
    }
}
