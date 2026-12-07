// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The gate control list scheduler (`tsn::gcl::GateMachine`, closed form) against a literal one-nanosecond-tick execution of the three state machines of IEEE Std 802.1Q-2022
//! Figures 8-19 (Cycle Timer), 8-20 (List Execute) and 8-21 (List Config), including SetConfigChangeTime() (8.6.9.3.1 a, b, c), the interval-0 rule (8.6.9.2.1 a), the truncation of a list at the
//! cycle time, and the cycle that runs on while a configuration change is pending (STAGE_WAIT). Both are compared at every nanosecond, for fixed and for random schedules.
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::manual_is_multiple_of, clippy::useless_vec, clippy::identity_op, clippy::too_many_arguments, clippy::needless_range_loop, unused_mut)]
use periph::Rng;
use tsn::gcl::{GateList, GateMachine, GateOp};

/// A list in nanoseconds: (states, interval ns), cycle ns, base ns, extension ns.
#[derive(Clone, Debug)]
#[allow(dead_code)]
struct L {
    base: u64,
    cycle: u64,
    ext: u64,
    ops: Vec<(u8, u64)>,
}

impl L {
    fn gl(&self) -> GateList {
        let mut g = GateList::new(self.base * 1000, self.cycle * 1000, self.ops.iter().map(|&(s, i)| GateOp::set(s, i)).collect());
        g.ext = self.ext * 1000;
        g
    }
}

/// The literal state machines, one step per nanosecond.
struct Tick {
    enabled: bool,
    admin: L,
    oper: L,
    config_change: bool,
    config_pending: bool,
    config_change_time: u64,
    cycle_start: bool,
    cycle_start_time: u64,
    ct_state: u8, // 0 idle/config, 1 start cycle, 2 stage wait
    list_pointer: usize,
    exit_timer: u64,
    gate: u8,
    errors: u64,
    le_state: u8, // 0 init, 1 running list, 2 end of cycle
    was_enabled: bool,
}

impl Tick {
    fn new() -> Tick {
        let l = L { base: 0, cycle: 1, ext: 0, ops: vec![] };
        Tick { enabled: false, admin: l.clone(), oper: l, config_change: false, config_pending: false, config_change_time: 0, cycle_start: false, cycle_start_time: 0, ct_state: 0, list_pointer: 0, exit_timer: 0, gate: 0xFF, errors: 0, le_state: 0, was_enabled: false }
    }
    /// management: write the admin list, set GateEnabled and ConfigChange at `now`
    fn request(&mut self, now: u64, l: L, enable: bool) {
        self.admin = l;
        self.was_enabled = self.enabled;
        if enable {
            self.enabled = true;
        }
        self.config_change = true;
        let _ = now;
    }
    fn step(&mut self, now: u64) {
        // List Config
        if self.config_change {
            // SetConfigChangeTime()
            let a = &self.admin;
            self.config_change_time = if a.base >= now {
                a.base
            } else {
                if self.was_enabled {
                    self.errors += 1;
                }
                let n = (now - a.base).div_ceil(a.cycle);
                a.base + n * a.cycle
            };
            self.config_pending = true;
            self.config_change = false;
        }
        // Cycle Timer
        if !self.enabled || (self.config_pending && now >= self.config_change_time) {
            // CONFIG
            self.oper = self.admin.clone();
            self.config_pending = false;
            self.ct_state = 0;
        }
        if self.enabled {
            match self.ct_state {
                0 => {
                    if now >= self.oper.base && (now - self.oper.base) % self.oper.cycle == 0 {
                        self.ct_state = 1;
                        self.cycle_start_time = now;
                        self.cycle_start = true;
                    }
                }
                1 => {
                    if self.config_pending && self.config_change_time <= now + self.oper.cycle + self.oper.ext {
                        self.ct_state = 2;
                    } else if now >= self.cycle_start_time + self.oper.cycle {
                        self.cycle_start_time = now;
                        self.cycle_start = true;
                    }
                }
                _ => {}
            }
        }
        // List Execute
        if !self.enabled {
            self.gate = 0xFF;
            self.le_state = 0;
            self.list_pointer = 0;
            self.exit_timer = 0;
            self.cycle_start = false;
            return;
        }
        if self.cycle_start {
            self.cycle_start = false;
            self.list_pointer = 0;
            self.le_state = if self.oper.ops.is_empty() { 2 } else { 3 }; // 3: execute the operation at the pointer now
        } else if self.le_state == 1 {
            self.exit_timer -= 1;
            if self.exit_timer == 0 {
                self.le_state = if self.list_pointer < self.oper.ops.len() { 3 } else { 2 };
            }
        }
        if self.le_state == 3 {
            let (s, iv) = self.oper.ops[self.list_pointer];
            self.gate = s;
            self.list_pointer += 1;
            self.exit_timer = if iv == 0 { 1 } else { iv };
            self.le_state = 1;
        }
    }
}

fn compare(name: &str, reqs: &[(u64, L, bool)], upto: u64) {
    let mut tk = Tick::new();
    let mut gm = GateMachine::disabled();
    let mut first = true;
    for now in 0..upto {
        for (at, l, en) in reqs {
            if *at == now {
                tk.request(now, l.clone(), *en);
                if first && *en {
                    gm = GateMachine::enable(now * 1000, l.gl());
                    first = false;
                } else {
                    gm.config_change(now * 1000, l.gl());
                }
            }
        }
        tk.step(now);
        let got = gm.state_at(now * 1000);
        assert_eq!(got, tk.gate, "{name}: gate states at {now} ns: closed form {got:#04x}, state machines {:#04x} ({} errors) reqs {reqs:?}", tk.gate, tk.errors);
        // between ns the state does not change (ps accuracy of the closed form)
        if now > 0 && now % 7 == 0 {
            assert_eq!(gm.state_at(now * 1000 + 999), tk.gate, "{name}: state just before the next ns after {now}");
        }
    }
    assert_eq!(gm.config_change_errors, tk.errors, "{name}: ConfigChangeError");
}

#[test]
fn single_list_from_base_zero() {
    let l = L { base: 0, cycle: 100, ext: 0, ops: vec![(0x80, 40), (0x01, 60)] };
    compare("zero base", &[(0, l, true)], 450);
}

#[test]
fn base_in_the_future_and_in_the_past() {
    let l = L { base: 250, cycle: 100, ext: 0, ops: vec![(0x80, 30), (0x01, 20), (0x06, 50)] };
    compare("future base", &[(0, l.clone(), true)], 700);
    // enabled at 333 with a base in the past: the first cycle starts at base + N x cycle >= 333 (8.6.9.3.1 b)
    compare("past base", &[(333, L { base: 50, ..l }, true)], 900);
}

#[test]
fn list_longer_than_the_cycle_is_cut_and_interval_zero_is_one_tick() {
    let l = L { base: 0, cycle: 50, ext: 0, ops: vec![(0x01, 30), (0x02, 30), (0x04, 30)] };
    compare("cut", &[(0, l, true)], 300);
    let z = L { base: 0, cycle: 10, ext: 0, ops: vec![(0x01, 0), (0x02, 0), (0x04, 3)] };
    compare("interval zero", &[(0, z, true)], 100);
    // a list shorter than the cycle holds its last state; an empty list leaves the admin state
    let s = L { base: 0, cycle: 100, ext: 0, ops: vec![(0x80, 10)] };
    compare("short", &[(0, s, true)], 250);
    let e = L { base: 0, cycle: 100, ext: 0, ops: vec![] };
    compare("empty", &[(0, e, true)], 250);
}

#[test]
fn reconfiguration_with_a_future_base() {
    let a = L { base: 0, cycle: 100, ext: 0, ops: vec![(0x80, 40), (0x01, 60)] };
    let b = L { base: 1000, cycle: 70, ext: 0, ops: vec![(0x0F, 20), (0xF0, 50)] };
    compare("future reconfig", &[(0, a.clone(), true), (430, b.clone(), false)], 1500);
    // the change close to the base: the cycle that is running is extended until ConfigChangeTime (STAGE_WAIT)
    compare("late request", &[(0, a.clone(), true), (950, b.clone(), false)], 1500);
    compare("late request with extension", &[(0, L { ext: 30, ..a.clone() }, true), (905, b, false)], 1500);
}

#[test]
fn reconfiguration_with_a_base_in_the_past_counts_a_config_change_error() {
    let a = L { base: 0, cycle: 100, ext: 0, ops: vec![(0x80, 40), (0x01, 60)] };
    let b = L { base: 20, cycle: 80, ext: 0, ops: vec![(0x0F, 20), (0xF0, 50)] };
    compare("past reconfig", &[(0, a, true), (430, b, false)], 1200);
}

#[test]
fn random_schedules() {
    let mut r = Rng::new(0x75e5);
    let mut n = 0;
    for case in 0..200 {
        let mut mk = |r: &mut Rng, base_lo: u64| {
            let cycle = 20 + r.below(80);
            let k = 1 + r.below(5) as usize;
            let ops = (0..k).map(|_| (r.byte(), r.below(40))).collect();
            L { base: base_lo + r.below(150), cycle, ext: r.below(30), ops }
        };
        let a = mk(&mut r, 0);
        let b = mk(&mut r, 100);
        let c = mk(&mut r, 100);
        let t1 = 100 + r.below(300);
        let t2 = t1 + 50 + r.below(300);
        compare(&format!("random {case}"), &[(0, a, true), (t1, b, false), (t2, c, false)], 1000);
        n += 1;
    }
    assert_eq!(n, 200);
}

#[test]
fn gate_close_events_and_open_time() {
    let l = L { base: 0, cycle: 100, ext: 0, ops: vec![(0x80, 40), (0x01, 60)] };
    let m = GateMachine::enable(0, l.gl());
    // TC7 closes at 40 ns of every cycle, TC0 closes at 100 ns (the end of the cycle, when the first operation of the next cycle closes it again)
    assert_eq!(m.next_close(0, 7, 1_000_000), Some(40_000));
    assert_eq!(m.next_close(40_000, 7, 1_000_000), Some(140_000));
    assert_eq!(m.next_close(39_999, 7, 1_000_000), Some(40_000));
    assert_eq!(m.next_close(0, 0, 1_000_000), Some(100_000));
    assert_eq!(m.next_close(50_000, 1, 1_000_000), None, "TC1 is closed in both operations: no close event");
    assert_eq!(l.gl().open_time(7), 40_000);
    assert_eq!(l.gl().open_time(0), 60_000);
    assert_eq!(l.gl().open_time(3), 0);
    // short list: the last state holds until the cycle ends
    let s = L { base: 0, cycle: 100, ext: 0, ops: vec![(0x01, 10)] };
    assert_eq!(s.gl().open_time(0), 100_000);
}
