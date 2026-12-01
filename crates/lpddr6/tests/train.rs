// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-LPDDR6 training modes (JESD209-6 4.2.1 CS training, 4.2.3 command bus training, Tables 23 / the CBT table): the picosecond-exact margins of DQ[11] / DQ[10] / DQ[9] / DQ[6:0]
//! against the WCK sampling edges, the entry / reset / VREF / pattern ordering rules and the PRBS16 compare (KAT: Table 28). Every rule is run at three data rates one picosecond below
//! its limit (that run must report exactly this rule) and at the limit (no violation at all).
mod common;
use common::*;
use lpddr6::train::{ca_word, dq_flags, prbs_step, PRBS_SEED};
use lpddr6::{Bits, Cmd, Rule};

const CBT: u8 = 0x10; // MR16 OP[5:4] = 01
const CST: u8 = 0x50; // + OP[6]

/// Margins of Table 23 / the CBT table in ps at one clock: Max(5 ns, 12 nWCK) and friends (nWCK = tCK / 2).
fn m(tck: u64, ns: u64, n: u64) -> u64 {
    (ns * 1000).max(n * tck / 2)
}

struct S {
    t: Tb,
    tck: u64,
    dqv: u32,
    dqe: Vec<(u64, u32, bool)>,
    a: u64,
    armc: u64,
}

impl S {
    fn new(tck: u32, band: u8) -> S {
        let t = Tb::boot(tck, band, 16, Tb::opt());
        S { tck: tck as u64, t, dqv: 0, dqe: Vec::new(), a: 0, armc: 0 }
    }
    fn now(&self) -> u64 {
        self.t.step * self.t.ui
    }
    /// DQ and WCK driven to their idle levels, the entry MRW at the next free cycle; returns the time (ps) of the MRW-2 R2 edge.
    fn arm(&mut self, op: u8) -> u64 {
        let n = self.now() + self.t.ui;
        self.t.dq_at(n, Some(Bits::known(0)));
        self.t.wck_at(n, Some(false));
        let c = (self.t.cur + 4) & !1;
        self.t.mrw(c, 16, op);
        self.armc = c;
        self.a = (c + 3) * self.tck;
        self.a
    }
    fn dq(&mut self, at: u64, bit: u32, lvl: bool) {
        self.dqe.push((at, bit, lvl));
    }
    /// `n` WCK pulses, the first rising edge at `first`; returns the last rising edge.
    fn wck(&mut self, first: u64, n: u64) -> u64 {
        let p = self.tck / 2;
        for k in 0..n {
            self.t.wck_at(first + k * p, Some(true));
            self.t.wck_at(first + k * p + p / 2, Some(false));
        }
        first + (n - 1) * p
    }
    /// DQ[11] rises at `at`, sampled by a pulse `lim5 + extra` later; returns the sampling edge.
    fn dq11_up(&mut self, at: u64) -> u64 {
        self.dq(at, 11, true);
        self.wck(at + m(self.tck, 5, 12), 1)
    }
    fn viol(&mut self, end_ps: u64) -> Vec<Rule> {
        // the DQ changes in time order, each event carrying the value of all bits at that time
        let mut ev = std::mem::take(&mut self.dqe);
        ev.sort_by_key(|e| e.0);
        for (at, bit, lvl) in ev {
            if lvl {
                self.dqv |= 1 << bit;
            } else {
                self.dqv &= !(1 << bit);
            }
            let v = self.dqv;
            self.t.dq_at(at, Some(Bits::known(v)));
        }
        self.t.run_to(end_ps / self.tck + 4);
        self.t.rules()
    }
}

/// Run `f(tck, band, delta)` (it returns the violated rules) at three rates, delta = -1 (exactly `rule` must be reported) and 0 (nothing reported).
fn ps_rule(rule: Rule, f: impl Fn(u32, u8, i64) -> Vec<Rule>) {
    for (tck, band) in RATES {
        let neg = f(tck, band, -1);
        assert_eq!(neg, vec![rule], "{rule:?} at {tck} ps: one ps below the limit must report exactly this rule");
        let at = f(tck, band, 0);
        assert!(at.is_empty(), "{rule:?} at {tck} ps: at the limit nothing may be reported: {at:?}");
    }
}

fn pre(tck: u64) -> u64 {
    20_000.max(2 * tck)
}

#[test]
fn prbs16_kat_table_28() {
    // Table 28: the seed 4411 and the next eight CA words (the first pattern on the bus after the seed is 8300)
    let mut s = PRBS_SEED;
    assert_eq!(s, 0x4411);
    let want = [0x8300u16, 0x4180, 0x20c0, 0x1060, 0x0830, 0x0418, 0x020c, 0x0106];
    for w in want {
        s = prbs_step(s);
        assert_eq!(s, w);
    }
    // the CA word of Table 28 row 1: F2 = 0100, R2 = 0100, F1 = 0001, R1 = 0001
    assert_eq!(ca_word(1, 1, 4, 4), 0x4411);
    // Table 27: R1 / R2 error -> DQ[3:0], F1 / F2 error -> DQ[7:4]
    assert_eq!(dq_flags(0x0004), 0x04);
    assert_eq!(dq_flags(0x0400), 0x04);
    assert_eq!(dq_flags(0x0020), 0x20);
    assert_eq!(dq_flags(0x2000), 0x20);
}

#[test]
fn t_tcbtwckpre() {
    ps_rule(Rule::tCBTWCKPRE, |tck, band, d| {
        let mut s = S::new(tck, band);
        let a = s.arm(CBT);
        let t = (a + pre(tck as u64) as u64).wrapping_add(d as u64);
        s.wck(t, 1);
        s.viol(a + 100_000)
    });
}

#[test]
fn t_twck2dq11h_setup() {
    ps_rule(Rule::tWCK2DQ11H, |tck, band, d| {
        let mut s = S::new(tck, band);
        let a = s.arm(CBT);
        let t0 = a + 60_000;
        s.dq(t0, 11, true);
        s.wck((t0 + m(tck as u64, 5, 12)).wrapping_add(d as u64), 1);
        s.viol(t0 + 100_000)
    });
}

#[test]
fn t_tdq11hwck_hold() {
    ps_rule(Rule::tDQ11HWCK, |tck, band, d| {
        let mut s = S::new(tck, band);
        let a = s.arm(CBT);
        let t0 = a + 60_000;
        s.wck(t0, 1);
        s.dq(t0 + m(tck as u64, 5, 12).wrapping_add(d as u64), 11, true);
        s.viol(t0 + 100_000)
    });
}

/// DQ[11] sampled high at `e1 = t11 + S`; returns the state, the DQ[11] rise time and the sampling edge.
fn active(tck: u32, band: u8, mode: u8) -> (S, u64, u64) {
    let mut s = S::new(tck, band);
    let a = s.arm(mode);
    let t11 = a + 60_000;
    let e1 = s.dq11_up(t11);
    (s, t11, e1)
}

#[test]
fn t_tdq112dq() {
    ps_rule(Rule::tDQ112DQ, |tck, band, d| {
        let (mut s, t11, _) = active(tck, band, CBT);
        let x = (t11 + 250_000).wrapping_add(d as u64);
        s.dq(x, 10, true);
        s.wck(x + m(tck as u64, 5, 12), 1);
        s.viol(x + 200_000)
    });
}

#[test]
fn t_tdstrain_dq10_and_dq6_0() {
    let strobe = |dq6: bool| {
        move |tck: u32, band: u8, d: i64| {
            let (mut s, t11, _) = active(tck, band, CBT);
            let sm = m(tck as u64, 5, 12);
            let x = t11 + 300_000;
            let e = if dq6 { x + sm } else { (x + sm).wrapping_add(d as u64) };
            if dq6 {
                s.dq(e.wrapping_sub(sm).wrapping_sub(d as u64), 3, true);
            }
            s.dq(x, 10, true);
            s.wck(e, 1);
            s.viol(e + 200_000)
        }
    };
    ps_rule(Rule::tDStrain, strobe(false));
    ps_rule(Rule::tDStrain, strobe(true));
}

/// DQ[10] / DQ[9] hold after the last WCK edge
fn dq_hold(bit: u32) {
    ps_rule(Rule::tDHtrain, |tck, band, d| {
        let (mut s, t11, _) = active(tck, band, CBT);
        let sm = m(tck as u64, 5, 12);
        let e = s.wck(t11 + 300_000, 1);
        s.dq((e + sm).wrapping_add(d as u64), bit, true);
        s.viol(e + 200_000)
    });
}

#[test]
fn t_tdhtrain_dq10() {
    dq_hold(10);
}

#[test]
fn t_tdhtrain_dq9() {
    dq_hold(9);
}

#[test]
fn t_tdhtrain_dq6_0() {
    // DQ[6:0] hold after the DQ[10] strobe edge
    ps_rule(Rule::tDHtrain, |tck, band, d| {
        let (mut s, t11, _) = active(tck, band, CBT);
        let sm = m(tck as u64, 5, 12);
        let x = t11 + 300_000;
        s.dq(x, 10, true);
        let e = s.wck(x + sm, 1);
        s.dq((e + sm).wrapping_add(d as u64), 3, true);
        s.viol(e + 200_000)
    });
}

#[test]
fn t_tdq9pw() {
    ps_rule(Rule::tDQ9PW, |tck, band, d| {
        let (mut s, t11, _) = active(tck, band, CBT);
        let x = t11 + 300_000;
        s.dq(x, 9, true);
        s.dq((x + m(tck as u64, 10, 12)).wrapping_add(d as u64), 9, false);
        s.viol(x + 200_000)
    });
}

#[test]
fn t_tcbtrtw() {
    ps_rule(Rule::tCBTRTW, |tck, band, d| {
        let (mut s, t11, _) = active(tck, band, CBT);
        let sm = m(tck as u64, 5, 12);
        let x = t11 + 300_000;
        s.dq(x, 10, true);
        let e = s.wck(x + sm, 1);
        let fall = e + sm + sm; // the strobe edge sampled: DQ[10] low after the hold, sampled again
        s.dq(fall, 10, false);
        let rise = (fall + m(tck as u64, 20, 24)).wrapping_add(d as u64);
        s.dq(rise, 10, true);
        s.wck(rise + sm, 1);
        s.viol(rise + 200_000)
    });
}

/// A complete CBT bench: entry MRW, DQ[11] high, the CK sync NOP, a VREF(CA) update, the DQ[9] reset and three PRBS patterns, then DQ[10] low. The gaps the rules limit are parameters (ps).
struct Cbt {
    d_fsp: u64,   // sampling edge of DQ[11] to the sync NOP (tDQ11FSP, 20 ns)
    d_vref: u64,  // VREF strobe edge to the first pattern (tVREFCA, 250 ns + 0.5 tCK for a change of two or more codes)
    d_rst: u64,   // DQ[9] rise to the first pattern (tRST2CBT)
    d_ca2: u64,   // last pattern end to DQ[10] low (tCA2DQ10L)
    vref: bool,   // a VREF update at all
    bad: Option<usize>, // a wrong CA bit (index into the 16 bits of the second word)
}

impl Cbt {
    fn base(tck: u64) -> Cbt {
        let _ = tck;
        Cbt { d_fsp: 100_000, d_vref: 400_000, d_rst: 800_000, d_ca2: 300_000, vref: true, bad: None }
    }
}

fn cbt_run(tck: u32, band: u8, c: Cbt) -> (S, Vec<Rule>, u64) {
    let tk = tck as u64;
    let mut s = S::new(tck, band);
    if std::env::var("TR").is_ok() {
        s.t.dev.enable_trace();
    }
    let a = s.arm(CBT);
    let sm = m(tk, 5, 12);
    let cn = (a / tk) + 600; // the sync NOP cycle
    let cn = cn & !1;
    let rc = (cn + 3000) & !1; // the first pattern cycle
    let rp = rc * tk;
    let e1 = cn * tk - c.d_fsp;
    s.dq(e1 - sm, 11, true);
    s.wck(e1, 1);
    s.t.cmd(cn, Cmd::Nop);
    if c.vref {
        let e10 = rp - c.d_vref;
        // VREF code 0x2a (two or more codes from the default 0x50)
        for (b, v) in [(1u32, true), (3, true), (5, true)] {
            s.dq(e10 - sm - 40_000, b, v);
        }
        s.dq(e10 - sm, 10, true);
        s.wck(e10, 1);
    }
    let x9 = rp - c.d_rst;
    s.dq(x9, 9, true);
    s.wck(x9 + sm, 1);
    s.dq(x9 + 2 * sm, 9, false);
    s.wck(x9 + 3 * sm, 1);
    let mut w = PRBS_SEED;
    for k in 0..3u64 {
        w = prbs_step(w);
        let mut word = w;
        if k == 1 {
            if let Some(b) = c.bad {
                word ^= 1 << b;
            }
        }
        s.t.pat(rc + 2 * k, word);
    }
    let pat_end = (rc + 5) * tk + tk / 2;
    if c.vref {
        s.dq(pat_end + c.d_ca2, 10, false);
    }
    let end = pat_end + c.d_ca2 + 200_000;
    let v = s.viol(end);
    if std::env::var("TR").is_ok() {
        for l in s.t.dev.take_trace() {
            eprintln!("{l}");
        }
    }
    (s, v, rp)
}

#[test]
fn cbt_happy_path_is_clean() {
    for (tck, band) in RATES {
        let (_, v, _) = cbt_run(tck, band, Cbt::base(tck as u64));
        assert!(v.is_empty(), "{tck}: {v:?}");
    }
}

#[test]
fn t_tdq11fsp() {
    ps_rule(Rule::tDQ11FSP, |tck, band, d| {
        let mut c = Cbt::base(tck as u64);
        c.d_fsp = (20_000 + d) as u64;
        cbt_run(tck, band, c).1
    });
}

#[test]
fn t_tvrefca_train() {
    ps_rule(Rule::tVREFCA_trn, |tck, band, d| {
        let mut c = Cbt::base(tck as u64);
        c.d_vref = (250_000 + tck as i64 / 2 + d) as u64;
        cbt_run(tck, band, c).1
    });
}

#[test]
fn t_trst2cbt() {
    ps_rule(Rule::tRST2CBT, |tck, band, d| {
        let mut c = Cbt::base(tck as u64);
        c.d_rst = (m(tck as u64, 20, 24) as i64 + d) as u64;
        c.vref = false; // no DQ[10] events between the reset and the patterns
        let (_, v, _) = cbt_run(tck, band, c);
        // without a VREF update the TRAIN(sequence) rule is also reported: drop it here, it has its own test
        v.into_iter().filter(|r| *r != Rule::train_seq).collect()
    });
}

#[test]
fn t_tca2dq10l() {
    ps_rule(Rule::tCA2DQ10L, |tck, band, d| {
        let mut c = Cbt::base(tck as u64);
        let tk = tck as i64;
        c.d_ca2 = ((18_000 + 2 * tk).max(4 * tk) + d) as u64;
        cbt_run(tck, band, c).1
    });
}

#[test]
fn train_seq_pattern_without_vref() {
    for (tck, band) in RATES {
        let mut c = Cbt::base(tck as u64);
        c.vref = false;
        let (_, v, _) = cbt_run(tck, band, c);
        assert_eq!(v, vec![Rule::train_seq], "{tck}");
    }
}

#[test]
fn train_seq_exit_before_dq11_low() {
    // CS training only: commands are still processed there (4.2.1.2); in CBT every CS slot after the sync NOP is a CA pattern
    for (tck, band) in RATES {
        let (mut s, _, _) = active(tck, band, CST);
        // the CK sync NOP, then the exit MRW while DQ[11] is still high
        let c = (s.armc + 700) & !1;
        s.t.cmd(c, Cmd::Nop);
        s.t.mrw(c + 40, 16, 0);
        let v = s.viol((c + 80) * s.tck);
        assert_eq!(v, vec![Rule::train_seq], "{tck}");
    }
}

#[test]
fn cbt_flags_report_the_wrong_lane() {
    for (tck, band) in RATES {
        for (bit, dq) in [(1usize, 1u32), (6, 6), (9, 1), (14, 6)] {
            let mut c = Cbt::base(tck as u64);
            c.bad = Some(bit);
            let (s, v, rp) = cbt_run(tck, band, c);
            assert!(v.is_empty(), "{v:?}");
            // CA word bit: [3:0] R1, [7:4] F1, [11:8] R2, [15:12] F2: lane = bit % 4, phase 0 (rising) for R1 / R2, phase 1 for F1 / F2
            let lane = (bit % 4) as u32;
            let phase = if matches!(bit / 4, 0 | 2) { 0 } else { 4 };
            let want = 1u32 << (lane + phase);
            let _ = dq;
            let (val, oe) = s.t.dq_out(rp + 6 * s.tck + 1000);
            assert_eq!(oe, 0xff, "{tck}: DQ[7:0] drive");
            assert_eq!(val.val & 0xff, want, "{tck}: bit {bit}");
        }
    }
}

#[test]
fn cbt_exit_sequence_returns_to_commands() {
    for (tck, band) in RATES {
        let (mut s, v, rp) = cbt_run(tck, band, Cbt::base(tck as u64));
        assert!(v.is_empty());
        let sm = m(tck as u64, 5, 12);
        let now = s.now() + 10_000;
        // DQ[10] is low already; DQ[11] low (sampled), CK sync NOP, then the exit MRW and a command
        s.dq(now, 11, false);
        let e = s.wck(now + sm, 1);
        let cn = ((e + 20_000) / s.tck + 4) & !1;
        s.t.cmd(cn, Cmd::Nop);
        let cm = cn + 40;
        s.t.mrw(cm, 16, 0);
        s.t.act(cm + 60, 0, 5);
        let v = s.viol((cm + 120) * s.tck);
        assert!(v.is_empty(), "{tck}: {v:?} (rp {rp})");
    }
}

/// CS training: the toggle pattern 1010... on CS (CA low) for 32 CK edges after a VREF(CS) update and a counter reset.
fn cst_run(tck: u32, band: u8, bad_odd: Option<u64>, d_vref: u64) -> (S, Vec<Rule>, u64) {
    let tk = tck as u64;
    let mut s = S::new(tck, band);
    let a = s.arm(CST);
    let sm = m(tk, 5, 12);
    let cn = ((a / tk) + 600) & !1;
    let cs0 = (cn + 3000) & !1;
    let rp = cs0 * tk;
    let e1 = cn * tk - 100_000;
    s.dq(e1 - sm, 11, true);
    s.wck(e1, 1);
    s.t.cmd(cn, Cmd::Nop);
    let e10 = rp - d_vref;
    for b in [1u32, 3, 5] {
        s.dq(e10 - sm - 40_000, b, true);
    }
    s.dq(e10 - sm, 10, true);
    s.wck(e10, 1);
    let x9 = rp - 800_000;
    s.dq(x9, 9, true);
    s.wck(x9 + sm, 1);
    s.dq(x9 + 2 * sm, 9, false);
    s.wck(x9 + 3 * sm, 1);
    // 16 CS pulses: high on the even rising edges, low on the odd ones; `bad_odd` makes one odd edge high (a CS low pulse width error)
    for k in 0..16u64 {
        s.t.force_cs((cs0 + 2 * k) * tk, (cs0 + 2 * k + 1) * tk, true);
    }
    if let Some(k) = bad_odd {
        s.t.force_cs((cs0 + 2 * k + 1) * tk, (cs0 + 2 * k + 2) * tk, true);
    }
    let v = s.viol((cs0 + 40) * tk + 200_000);
    (s, v, rp)
}

#[test]
fn cst_flags_pass_and_fail() {
    for (tck, band) in RATES {
        let (s, v, rp) = cst_run(tck, band, None, 400_000);
        assert!(v.is_empty(), "{tck}: {v:?}");
        let (val, oe) = s.t.dq_out(rp + 40 * s.tck + 1000);
        assert_eq!(oe, 0xff);
        assert_eq!(val.val & 0xff, 0, "{tck}: both CS pulse checks pass -> DQ[7:6] = 0");
        let (s, v, rp) = cst_run(tck, band, Some(3), 400_000);
        assert!(v.is_empty(), "{tck}: {v:?}");
        let (val, _) = s.t.dq_out(rp + 40 * s.tck + 1000);
        assert_eq!(val.val & 0xff, 0x80, "{tck}: a CS low pulse error keeps DQ[7] = 1 (DQ[6] passes)");
    }
}

#[test]
fn t_tvrefcs_train() {
    ps_rule(Rule::tVREFCS_trn, |tck, band, d| cst_run(tck, band, None, (250_000 + tck as i64 / 2 + d) as u64).1);
}

/// tDQ11HCK (CBT table: Clock and Command Valid after DQ[11] High, Max(5 ns, 4 nCK)): the clock may stop no sooner than that after DQ[11] rose (`Options::clock_stop`).
#[test]
fn t_tdq11hck_clock_stop() {
    let mut o = Tb::opt();
    o.clock_stop = true;
    ps_rule(Rule::tDQ11HCK, |tck, band, d| {
        let tk = tck as u64;
        let mut s = S { t: Tb::boot(tck, band, 16, o.clone()), tck: tk, dqv: 0, dqe: Vec::new(), a: 0, armc: 0 };
        let a = s.arm(CBT);
        let need = 5_000.max(4 * tk);
        let c = (a / tk) + 200; // the last CK edge before the stop
        // DQ[11] rose `need` (+ d) before that edge
        let r11 = (c * tk - need).wrapping_sub(d as u64);
        s.dq(r11, 11, true);
        s.wck(r11 + m(tk, 5, 12), 1);
        s.t.stop_ck(c * tk + 2 * s.t.ui, (c + 120) * tk);
        s.viol((c + 160) * tk)
    });
}
