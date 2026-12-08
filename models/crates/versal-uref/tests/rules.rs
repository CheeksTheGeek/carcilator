// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Hand-made pin sequences, one trio per rule: a negative test (the violation), an at-limit test (exactly the limit, or the same instant where the guide's
//! minimum is 0, passes) and a picosecond-exact test (one ps beyond the limit fails). Times are in ps; mc_clk = 2000 ps, tREFI = 7_800_000 ps.
use versal_uref::chk::{Ev, Monitor, Pins};
use versal_uref::{Cfg, Fault, Reg1, Rule};

const T: u64 = 2000;
const TREFI: u64 = 7_800_000;
const T0: u64 = 1_000_000;

struct S {
    m: Monitor,
    p: Pins,
}

impl S {
    fn new() -> S {
        S { m: Monitor::new(Cfg::new(Fault::None)), p: Pins::default() }
    }
    /// Starts with the port live (available and calibrated), so that only the property under test is exercised.
    fn live() -> S {
        let mut s = S::new();
        s.p.available = true;
        s.p.cal_done = true;
        s.tick(T0 - 100);
        s
    }
    fn tick(&mut self, t: u64) {
        self.m.step(t, &self.p, &Ev::default());
    }
    fn en(&mut self, t: u64, v: bool) {
        self.p.en[0] = if v { 1 } else { 0 };
        self.tick(t);
    }
    fn ack(&mut self, t: u64, v: bool) {
        self.p.ack[0] = if v { 1 } else { 0 };
        self.tick(t);
    }
    fn reg(&mut self, t: u64, r: Reg1) {
        self.m.step(t, &self.p, &Ev { reg: Some(r), refs: [0; 2] });
    }
    fn refc(&mut self, t: u64) {
        self.m.step(t, &self.p, &Ev { reg: None, refs: [1, 0] });
    }
    fn rules(&self) -> Vec<Rule> {
        let mut v: Vec<Rule> = self.m.viol.iter().map(|x| x.rule).collect();
        v.dedup();
        v
    }
    /// A complete clean handshake starting at `t`: request, ack after 6 cycles, release.
    fn handshake(&mut self, t: u64) {
        self.en(t, true);
        self.ack(t + 6 * T, true);
        self.en(t + 8 * T, false);
        self.ack(t + 14 * T, false);
        self.refc(t + 40 * T);
    }
}

fn reg(en: bool, mode: bool) -> Reg1 {
    Reg1 { ref_en: [en; 2], ref_mode: mode }
}

// ---------------------------------------------------------------- UR-1
#[test]
fn ur1_negative_request_before_the_port_is_available() {
    let mut s = S::new();
    s.tick(T0 - 100);
    s.en(T0, true);
    assert_eq!(s.rules(), vec![Rule::ReqEarly]);
}
#[test]
fn ur1_at_limit_request_at_the_instant_the_port_becomes_live() {
    let mut s = S::new();
    s.tick(T0 - 100);
    s.p.available = true;
    s.p.cal_done = true;
    s.en(T0, true);
    s.ack(T0 + 6 * T, true);
    assert_eq!(s.rules(), vec![]);
}
#[test]
fn ur1_ps_exact_request_one_ps_before_the_port_becomes_live() {
    let mut s = S::new();
    s.tick(T0 - 100);
    s.en(T0 - 1, true);
    s.p.available = true;
    s.p.cal_done = true;
    s.tick(T0);
    assert_eq!(s.rules(), vec![Rule::ReqEarly]);
}
#[test]
fn ur1_available_without_calibration_is_not_live() {
    let mut s = S::new();
    s.p.available = true;
    s.tick(T0 - 100);
    s.en(T0, true);
    assert!(s.rules().contains(&Rule::ReqEarly));
}

// ---------------------------------------------------------------- UR-2
#[test]
fn ur2_negative_request_dropped_without_an_ack() {
    let mut s = S::live();
    s.en(T0, true);
    s.en(T0 + 5 * T, false);
    assert_eq!(s.rules(), vec![Rule::DropEarly]);
}
#[test]
fn ur2_at_limit_drop_at_the_instant_of_the_ack() {
    let mut s = S::live();
    s.en(T0, true);
    s.p.ack[0] = 1;
    s.p.en[0] = 0;
    s.tick(T0 + 6 * T);
    s.ack(T0 + 12 * T, false);
    assert_eq!(s.rules(), vec![]);
}
#[test]
fn ur2_ps_exact_drop_one_ps_before_the_ack() {
    let mut s = S::live();
    s.en(T0, true);
    s.en(T0 + 6 * T - 1, false);
    s.ack(T0 + 6 * T, true);
    assert_eq!(s.rules(), vec![Rule::DropEarly]);
}

// ---------------------------------------------------------------- UR-3
#[test]
fn ur3_negative_request_while_the_ack_is_high() {
    let mut s = S::live();
    s.en(T0, true);
    s.ack(T0 + 6 * T, true);
    s.en(T0 + 8 * T, false);
    s.en(T0 + 9 * T, true);
    assert!(s.rules().contains(&Rule::ReqReassert));
}
#[test]
fn ur3_at_limit_request_at_the_instant_the_ack_falls() {
    let mut s = S::live();
    s.en(T0, true);
    s.ack(T0 + 6 * T, true);
    s.en(T0 + 8 * T, false);
    s.p.ack[0] = 0;
    s.p.en[0] = 1;
    s.tick(T0 + 14 * T);
    s.ack(T0 + 20 * T, true);
    assert_eq!(s.rules(), vec![]);
}
#[test]
fn ur3_ps_exact_request_one_ps_before_the_ack_falls() {
    let mut s = S::live();
    s.en(T0, true);
    s.ack(T0 + 6 * T, true);
    s.en(T0 + 8 * T, false);
    s.en(T0 + 14 * T - 1, true);
    s.ack(T0 + 14 * T, false);
    assert_eq!(s.rules(), vec![Rule::ReqReassert]);
}

// ---------------------------------------------------------------- UR-4
#[test]
fn ur4_negative_a_rank_starved_for_8_trefi() {
    let mut s = S::live();
    s.handshake(T0);
    s.tick(T0 + 8 * TREFI);
    assert_eq!(s.rules(), vec![Rule::Interval]);
}
#[test]
fn ur4_at_limit_second_request_exactly_7_trefi_later() {
    let mut s = S::live();
    s.handshake(T0);
    s.tick(T0 + 7 * TREFI);
    s.handshake(T0 + 7 * TREFI);
    assert_eq!(s.rules(), vec![]);
}
#[test]
fn ur4_ps_exact_second_request_7_trefi_plus_1_ps_later() {
    let mut s = S::live();
    s.handshake(T0);
    s.tick(T0 + 7 * TREFI);
    s.handshake(T0 + 7 * TREFI + 1);
    assert_eq!(s.rules(), vec![Rule::Interval]);
}
#[test]
fn ur4_ps_exact_idle_for_7_trefi_plus_1_ps_is_reported_without_a_request() {
    let mut s = S::live();
    s.handshake(T0);
    s.tick(T0 + 7 * TREFI + 1);
    assert_eq!(s.rules(), vec![Rule::Interval]);
}

// ---------------------------------------------------------------- UR-5
#[test]
fn ur5_negative_mode_switched_with_refresh_enabled() {
    let mut s = S::live();
    s.reg(T0, reg(true, true));
    assert_eq!(s.rules(), vec![Rule::ModeWrite]);
}
#[test]
fn ur5_at_limit_mode_written_right_after_refresh_was_disabled() {
    let mut s = S::live();
    s.reg(T0, reg(false, false));
    s.reg(T0 + 1, reg(false, true));
    s.reg(T0 + 2, reg(true, true));
    assert_eq!(s.rules(), vec![]);
}
#[test]
fn ur5_ps_exact_mode_written_in_the_write_that_reenables_refresh() {
    let mut s = S::live();
    s.reg(T0, reg(false, false));
    s.reg(T0 + 1, reg(true, true));
    assert_eq!(s.rules(), vec![Rule::ModeWrite]);
}

// ---------------------------------------------------------------- UR-6
#[test]
fn ur6_negative_refresh_disabled_for_10_trefi() {
    let mut s = S::live();
    s.reg(T0, reg(false, false));
    s.reg(T0 + 10 * TREFI, reg(true, false));
    assert_eq!(s.rules(), vec![Rule::Changeover]);
}
#[test]
fn ur6_at_limit_refresh_reenabled_exactly_9_trefi_later() {
    let mut s = S::live();
    s.reg(T0, reg(false, false));
    s.tick(T0 + 9 * TREFI);
    s.reg(T0 + 9 * TREFI, reg(true, false));
    assert_eq!(s.rules(), vec![]);
}
#[test]
fn ur6_ps_exact_refresh_reenabled_9_trefi_plus_1_ps_later() {
    let mut s = S::live();
    s.reg(T0, reg(false, false));
    s.tick(T0 + 9 * TREFI);
    s.reg(T0 + 9 * TREFI + 1, reg(true, false));
    assert_eq!(s.rules(), vec![Rule::Changeover]);
}
#[test]
fn ur6_ps_exact_still_disabled_9_trefi_plus_1_ps_later() {
    let mut s = S::live();
    s.reg(T0, reg(false, false));
    s.tick(T0 + 9 * TREFI + 1);
    assert_eq!(s.rules(), vec![Rule::Changeover]);
}

// ---------------------------------------------------------------- UR-7
#[test]
fn ur7_negative_no_ack_after_30_cycles() {
    let mut s = S::live();
    s.en(T0, true);
    s.tick(T0 + 30 * T);
    assert_eq!(s.rules(), vec![Rule::AckLate]);
}
#[test]
fn ur7_at_limit_ack_exactly_16_cycles_after_the_request() {
    let mut s = S::live();
    s.en(T0, true);
    s.tick(T0 + 15 * T);
    s.ack(T0 + 16 * T, true);
    assert_eq!(s.rules(), vec![]);
}
#[test]
fn ur7_ps_exact_ack_1_ps_after_16_cycles() {
    let mut s = S::live();
    s.en(T0, true);
    s.tick(T0 + 16 * T);
    s.ack(T0 + 16 * T + 1, true);
    assert_eq!(s.rules(), vec![Rule::AckLate]);
}

// ---------------------------------------------------------------- UR-8
fn acked(s: &mut S) {
    s.en(T0, true);
    s.ack(T0 + 6 * T, true);
    s.en(T0 + 8 * T, false);
}
#[test]
fn ur8_negative_ack_never_released() {
    let mut s = S::live();
    acked(&mut s);
    s.tick(T0 + 8 * T + 30 * T);
    assert_eq!(s.rules(), vec![Rule::AckHeld]);
}
#[test]
fn ur8_at_limit_ack_released_exactly_16_cycles_after_the_request_fell() {
    let mut s = S::live();
    acked(&mut s);
    s.tick(T0 + 8 * T + 16 * T - 1);
    s.ack(T0 + 8 * T + 16 * T, false);
    assert_eq!(s.rules(), vec![]);
}
#[test]
fn ur8_ps_exact_ack_released_1_ps_after_16_cycles() {
    let mut s = S::live();
    acked(&mut s);
    s.tick(T0 + 8 * T + 16 * T);
    s.ack(T0 + 8 * T + 16 * T + 1, false);
    assert_eq!(s.rules(), vec![Rule::AckHeld]);
}

// ---------------------------------------------------------------- UR-9
#[test]
fn ur9_negative_ack_without_a_request() {
    let mut s = S::live();
    s.ack(T0, true);
    assert_eq!(s.rules(), vec![Rule::AckSpurious]);
}
#[test]
fn ur9_at_limit_ack_at_the_instant_the_request_falls() {
    let mut s = S::live();
    s.en(T0, true);
    s.p.en[0] = 0;
    s.p.ack[0] = 1;
    s.tick(T0 + 6 * T);
    s.ack(T0 + 12 * T, false);
    assert_eq!(s.rules(), vec![]);
}
#[test]
fn ur9_ps_exact_ack_1_ps_before_the_request_rises() {
    let mut s = S::live();
    s.ack(T0, true);
    s.en(T0 + 1, true);
    assert_eq!((s.m.viol[0].rule, s.m.viol[0].t), (Rule::AckSpurious, T0));
}
#[test]
fn ur9_negative_ack_falls_while_the_request_is_held() {
    let mut s = S::live();
    s.en(T0, true);
    s.ack(T0 + 6 * T, true);
    s.ack(T0 + 8 * T, false);
    assert_eq!(s.rules(), vec![Rule::AckSpurious]);
}

// ---------------------------------------------------------------- UR-10
#[test]
fn ur10_negative_refresh_without_a_counted_request() {
    let mut s = S::live();
    s.refc(T0);
    assert_eq!(s.rules(), vec![Rule::RefNoCount]);
}
#[test]
fn ur10_at_limit_refresh_at_the_instant_of_the_ack() {
    let mut s = S::live();
    s.en(T0, true);
    s.p.ack[0] = 1;
    s.refc(T0 + 6 * T);
    assert_eq!(s.rules(), vec![]);
}
#[test]
fn ur10_ps_exact_refresh_1_ps_before_the_ack() {
    let mut s = S::live();
    s.en(T0, true);
    s.refc(T0 + 6 * T - 1);
    s.ack(T0 + 6 * T, true);
    assert_eq!(s.rules(), vec![Rule::RefNoCount]);
}
#[test]
fn ur10_a_second_refresh_for_one_request() {
    let mut s = S::live();
    s.en(T0, true);
    s.ack(T0 + 6 * T, true);
    s.refc(T0 + 40 * T);
    s.refc(T0 + 200 * T);
    assert_eq!(s.rules(), vec![Rule::RefNoCount]);
}

// ---------------------------------------------------------------- UR-11
fn counted(s: &mut S) {
    s.en(T0, true);
    s.ack(T0 + 6 * T, true);
}
#[test]
fn ur11_negative_request_never_serviced() {
    let mut s = S::live();
    counted(&mut s);
    s.tick(T0 + 6 * T + TREFI);
    assert_eq!(s.rules(), vec![Rule::RefMissing]);
}
#[test]
fn ur11_at_limit_refresh_exactly_trefi_over_4_after_the_ack() {
    let mut s = S::live();
    counted(&mut s);
    s.tick(T0 + 6 * T + TREFI / 4);
    s.refc(T0 + 6 * T + TREFI / 4);
    assert_eq!(s.rules(), vec![]);
}
#[test]
fn ur11_ps_exact_refresh_1_ps_after_the_limit_is_one_report_not_two() {
    let mut s = S::live();
    counted(&mut s);
    s.tick(T0 + 6 * T + TREFI / 4);
    s.refc(T0 + 6 * T + TREFI / 4 + 1);
    assert_eq!(s.rules(), vec![Rule::RefMissing]);
}
#[test]
fn ur11_time_with_refresh_disabled_does_not_count() {
    let mut s = S::live();
    counted(&mut s);
    s.reg(T0 + 7 * T, reg(false, false));
    s.tick(T0 + 7 * T + TREFI);
    s.reg(T0 + 7 * T + 2 * TREFI, reg(true, false));
    assert!(!s.rules().contains(&Rule::RefMissing));
}

// ---------------------------------------------------------------- UR-12
#[test]
fn ur12_negative_refresh_with_refresh_disabled() {
    let mut s = S::live();
    counted(&mut s);
    s.reg(T0 + 7 * T, reg(false, false));
    s.refc(T0 + 9 * T);
    assert_eq!(s.rules(), vec![Rule::RefDisabled]);
}
#[test]
fn ur12_at_limit_refresh_1_ps_before_the_port_becomes_unavailable() {
    let mut s = S::live();
    counted(&mut s);
    s.refc(T0 + 200_000 - 1);
    s.p.available = false;
    s.tick(T0 + 200_000);
    assert_eq!(s.rules(), vec![]);
}
#[test]
fn ur12_ps_exact_refresh_at_the_instant_the_port_is_unavailable() {
    let mut s = S::live();
    counted(&mut s);
    s.p.available = false;
    s.refc(T0 + 200_000);
    assert_eq!(s.rules(), vec![Rule::RefDisabled]);
}

// ---------------------------------------------------------------- UR-13
#[test]
fn ur13_negative_available_before_calibration() {
    let mut s = S::new();
    s.p.available = true;
    s.tick(T0);
    s.tick(T0 + 1000 * T);
    assert_eq!(s.rules(), vec![Rule::AvailEarly]);
}
#[test]
fn ur13_at_limit_available_and_calibration_done_at_the_same_instant() {
    let mut s = S::new();
    s.tick(T0 - 100);
    s.p.available = true;
    s.p.cal_done = true;
    s.tick(T0);
    assert_eq!(s.rules(), vec![]);
}
#[test]
fn ur13_ps_exact_calibration_done_1_ps_after_available() {
    let mut s = S::new();
    s.tick(T0 - 100);
    s.p.available = true;
    s.tick(T0);
    s.p.cal_done = true;
    s.tick(T0 + 1);
    assert_eq!(s.rules(), vec![Rule::AvailEarly]);
}

// ---------------------------------------------------------------- independence, ref_req
#[test]
fn the_channel_pairs_are_independent() {
    let mut s = S::live();
    s.p.en[1] = 1;
    s.tick(T0);
    s.p.ack[1] = 1;
    s.tick(T0 + 6 * T);
    s.p.en[1] = 0;
    s.tick(T0 + 8 * T);
    s.p.ack[1] = 0;
    s.tick(T0 + 14 * T);
    assert_eq!(s.rules(), vec![]);
    assert_eq!(s.m.acks[1][0], 1);
    assert_eq!(s.m.acks[0][0], 0);
}

// ---------------------------------------------------------------- bookkeeping that the rule tests above do not pin
fn pos(s: &S) -> Vec<(Rule, u64, usize, usize)> {
    s.m.viol.iter().map(|v| (v.rule, v.t, v.ch, v.rank)).collect()
}

#[test]
fn a_report_carries_its_instant_and_position() {
    let mut s = S::live();
    s.reg(T0, reg(true, true));
    assert_eq!(pos(&s), vec![(Rule::ModeWrite, T0, 0, 0)]);
    let mut s = S::new();
    s.p.available = true;
    s.tick(T0);
    assert_eq!(pos(&s), vec![(Rule::AvailEarly, T0, 0, 0)]);
    // channel 1 alone disabled for too long
    let mut s = S::live();
    s.reg(T0, Reg1 { ref_en: [true, false], ref_mode: false });
    s.tick(T0 + 9 * TREFI + 1);
    assert_eq!(pos(&s), vec![(Rule::Changeover, T0 + 9 * TREFI + 1, 1, 0)]);
    let mut s = S::live();
    s.reg(T0, Reg1 { ref_en: [true, false], ref_mode: false });
    s.reg(T0 + 9 * TREFI + 1, reg(true, false));
    assert_eq!(pos(&s), vec![(Rule::Changeover, T0 + 9 * TREFI + 1, 1, 0)]);
}

#[test]
fn another_register_write_does_not_end_the_changeover_clock() {
    let mut s = S::live();
    s.reg(T0, reg(false, false));
    s.reg(T0 + TREFI, reg(false, true)); // the mode written, refresh still disabled
    s.tick(T0 + 9 * TREFI + 1);
    assert_eq!(s.rules(), vec![Rule::Changeover]);
}

#[test]
fn a_late_refresh_is_not_also_a_count_and_pays_only_its_own_credit() {
    let mut s = S::live();
    counted(&mut s);
    s.tick(T0 + 6 * T + TREFI / 4 + 1);
    assert_eq!(s.rules(), vec![Rule::RefMissing]);
    s.refc(T0 + 6 * T + TREFI / 4 + 2 * T);
    assert_eq!((s.rules(), s.m.refs[0][0]), (vec![Rule::RefMissing], 0), "the late REF settles the report, it is not a serviced count");
    // a second REF has nothing behind it
    s.refc(T0 + 6 * T + TREFI / 4 + 4 * T);
    assert_eq!(s.rules(), vec![Rule::RefMissing, Rule::RefNoCount]);
    assert_eq!(s.m.refs[0][0], 0);
}

#[test]
fn a_refresh_without_a_count_is_not_counted_as_serviced() {
    let mut s = S::live();
    s.refc(T0);
    assert_eq!((s.rules(), s.m.refs[0][0]), (vec![Rule::RefNoCount], 0));
}

#[test]
fn a_request_raised_as_the_ack_falls_has_its_own_ack_deadline() {
    let mut s = S::live();
    s.en(T0, true);
    s.ack(T0 + 6 * T, true);
    s.en(T0 + 8 * T, false);
    s.p.ack[0] = 0;
    s.p.en[0] = 1;
    s.tick(T0 + 14 * T);
    s.tick(T0 + 14 * T + 20 * T);
    assert_eq!(s.rules(), vec![Rule::AckLate]);
}
