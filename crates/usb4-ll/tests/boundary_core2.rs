// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::field_reassign_with_default, clippy::needless_range_loop, clippy::type_complexity, clippy::manual_range_contains)]
//! The sideband / Lane Initialization / lane-state decisions of `port.rs` at their exact inputs, on a Port whose state is set from outside through the `test_*` hooks (`#[doc(hidden)]`
//! wrappers and accessors that no model code calls). Written for the survivors of `tools/usb4-ll/mutate_port.py` on `port.rs` (docs/ref/usb4-ll/mutation-report.md); every test names the
//! clause it pins, or says "defined here".
mod common;
use common::Pair;
use usb4_ll::enc23::Os;
use usb4_ll::gen4::{self, TsKind};
use usb4_ll::lane::{Rx23, Rx4};
use usb4_ll::line::*;
use usb4_ll::port::{decide, fault, Cfg, C4St, Phase, Port};
use usb4_ll::sb::{self, lc, LtKind, Txn};
use usb4_ll::t::*;

fn cfg(dfp: bool) -> Cfg {
    let mut c = Cfg::default();
    c.dfp = dfp;
    c.tscale = 20;
    c.lanes = 1;
    c
}

fn port(dfp: bool) -> Port {
    let mut p = Port::new(cfg(dfp));
    p.start(0);
    p
}

// ---- AT Transactions (USB4 4.1.1.2.6.1) -------------------------------------------------------------------------------------------------------------------

#[test]
fn an_at_command_is_reissued_after_tattimeout_or_after_two_commands_of_the_partner() {
    // 4.1.1.2.6.1: "wait tATTimeout for an AT Response"; "receives at least two AT Commands ... shall immediately reissue the outstanding AT Command"
    let mut p = port(true);
    p.test_send_at(vec![12, 3], 0, 0);
    p.t_now = 1_000;
    p.test_pump_at();
    assert_eq!((p.test_get("at_pending"), p.test_get("at_t0"), p.test_get("at_queue")), (1, 1_000, 0));
    let to = p.cfg.scaled(T_AT_TIMEOUT_MIN);
    p.t_now = 1_000 + to - 1;
    p.test_pump_at();
    assert_eq!(p.test_get("at_t0"), 1_000, "1 ps before tATTimeout");
    p.t_now = 1_000 + to;
    p.test_pump_at();
    assert_eq!(p.test_get("at_t0"), 1_000 + to, "reissued at tATTimeout");
    assert_eq!(p.test_get("at_cmds"), 0);
    // two commands of the partner before the timeout
    let t1 = p.t_now;
    p.t_now = t1 + 10;
    p.test_set("at_cmds", 1);
    p.test_pump_at();
    assert_eq!(p.test_get("at_t0"), t1, "one command is not enough");
    p.test_set("at_cmds", 2);
    p.test_pump_at();
    assert_eq!((p.test_get("at_t0"), p.test_get("at_cmds")), (t1 + 10, 0), "two commands reissue it at once");
}

#[test]
fn the_commands_received_while_an_at_command_waits_are_counted_and_the_response_ends_the_wait() {
    // 4.1.1.2.6.1: the AT Commands of the target are counted only while a command of this Port is outstanding; an AT Response answers it
    let mut p = port(true);
    p.phase = Phase::P3;
    let cmd = Txn::At { stx: sb::stx_at(true), data: vec![12, 3] };
    p.test_on_txn(cmd.clone());
    assert_eq!(p.test_get("at_cmds"), 0, "nothing outstanding");
    p.test_send_at(vec![12, 3], 0, 0);
    p.test_pump_at();
    p.test_on_txn(cmd.clone());
    p.test_on_txn(cmd);
    assert_eq!(p.test_get("at_cmds"), 2);
    // the response with the Link Configuration of the partner (Router, lane 0 enabled): Phase 3 is decided
    p.test_on_txn(Txn::At { stx: sb::stx_at(false), data: vec![12, 3, 0x00, 0x03, 0x01] });
    assert_eq!(p.test_get("at_pending"), 0);
    assert_eq!(p.phase, Phase::P4);
}

#[test]
fn an_addressed_rt_command_of_index_0_is_answered_a_broadcast_is_counted_and_a_response_answers_the_wait() {
    // 4.1.1.2.4.2: an Addressed RT Command with Index 0 targets this Router; a Broadcast RT is counted (Phase 4); anything else is not a command for this Router
    let mut p = port(true);
    p.phase = Phase::P4;
    let answered = |p: &mut Port, t: Txn| {
        p.sb.flush();
        p.test_on_txn(t);
        let b = p.sb.busy();
        p.sb.flush();
        b
    };
    assert!(answered(&mut p, Txn::Rt { stx: sb::stx_rt(0, true), data: vec![12, 3] }), "Index 0 command: answered");
    assert!(!answered(&mut p, Txn::Rt { stx: sb::stx_rt(1, true), data: vec![12, 3] }), "Index 1: not for this Router");
    assert!(!answered(&mut p, Txn::Rt { stx: sb::stx_rt(5, true), data: vec![12, 3] }), "Index 5: not for this Router");
    assert!(!answered(&mut p, Txn::Rt { stx: sb::stx_rt(0, false), data: vec![12, 3] }), "an Index 0 response is no command");
    assert_eq!(p.test_get("bcast_rx"), 0);
    p.test_on_txn(Txn::Rt { stx: sb::STX_RT_BROADCAST, data: vec![0x0d, 0x21] });
    assert_eq!(p.test_get("bcast_rx"), 1);
    // an RT response answers the outstanding command, an RT command does not
    p.test_send_at(vec![12, 3], 0, 0);
    p.test_pump_at();
    p.test_on_txn(Txn::Rt { stx: sb::stx_rt(3, true), data: vec![12, 3] });
    assert_eq!(p.test_get("at_pending"), 1, "a command is no response");
    p.test_on_txn(Txn::Rt { stx: sb::stx_rt(3, false), data: vec![12, 3, 0, 3, 1] });
    assert_eq!(p.test_get("at_pending"), 0, "a response ends the wait");
}

#[test]
fn an_lt_fall_takes_every_lane_to_cld_on_either_port_and_an_lt_resume_names_only_an_existing_lane() {
    // 4.1.1.2.2 (LT_Fall): the Lane Adapters go to CLd; the Port notes the LT_Resume of a lane that exists only
    for dfp in [true, false] {
        let (mut a, b) = Pair::default_cfgs(20);
        a.lanes = 1;
        let mut c = b;
        c.lanes = 1;
        let mut pair = Pair::new(if dfp { a.clone() } else { c.clone() }, if dfp { c } else { a });
        assert!(pair.run_until(|p| p.a.lane[0].st == AdapterState::Cl0, 150 * MS));
        let port = &mut pair.a;
        let dfp_port = port.cfg.dfp;
        port.test_on_lt(sb::lse(LtKind::Resume, 1));
        assert!(!port.log.iter().any(|(_, m)| m.contains("LT_Resume rx lane 1")), "Link has 1 lane: lane 1 is not noted");
        port.test_on_lt(sb::lse(LtKind::Resume, 0));
        assert!(port.log.iter().any(|(_, m)| m.contains("LT_Resume rx lane 0")));
        port.test_on_lt(sb::lse(LtKind::Fall, 0));
        assert_eq!(port.lane[0].st, AdapterState::Cld, "dfp {dfp_port}");
        assert!(!port.lane[0].tx_on && !port.lane[0].rx_on);
    }
}

#[test]
fn the_link_configuration_response_is_valid_only_with_the_register_number_and_length_and_5_bytes_else_the_read_is_repeated() {
    // 4.1.2.3 (Phase 3): the Link Configuration register is read with an AT Command (register 12, length 3); a response that is not that register is read again
    for (data, good) in [
        (vec![12u8, 3, 0x00, 0x03, 0x01], true),
        (vec![12, 3, 0x00, 0x03], false),
        (vec![13, 3, 0x00, 0x03, 0x01], false),
        (vec![12, 4, 0x00, 0x03, 0x01], false),
        (vec![0, 3], false),
        (vec![12, 3, 0x00, 0x03, 0x01, 0x02], true),
    ] {
        let mut p = port(true);
        p.phase = Phase::P3;
        p.test_on_at_resp(0, 0, &data);
        assert_eq!(p.phase == Phase::P4, good, "{data:?}");
        assert_eq!(p.test_get("at_queue"), if good { 0 } else { 1 }, "{data:?}");
        assert_eq!(p.test_get("peer_lc") != 0, good, "{data:?}");
    }
}

#[test]
fn phase_3_writes_the_decision_into_the_link_configuration_register() {
    // 4.1.2.3 / Table 4-20: the Enable Decision bits (EN_DEC_L0 / L1) and the Asymmetric Decision bits (ASYM_DEC_TX / RX) hold what Phase 3 decided, nothing else changes
    let asym = lc::ASYM3TX | lc::ASYM3RX | lc::REQ_ASYM_TX | lc::REQ_ASYM_RX;
    for (own_asym, peer) in [
        (0u32, lc::EN_REQ_L0),
        (0, lc::EN_REQ_L0 | lc::EN_REQ_L1),
        (0, 0),
        (lc::ASYM3TX | lc::REQ_ASYM_TX, lc::EN_REQ_L0 | lc::EN_REQ_L1 | lc::GEN4 | lc::ASYM3RX | lc::REQ_ASYM_RX),
        (lc::ASYM3RX | lc::REQ_ASYM_RX, lc::EN_REQ_L0 | lc::EN_REQ_L1 | lc::GEN4 | lc::ASYM3TX | lc::REQ_ASYM_TX),
        (asym, lc::EN_REQ_L0 | lc::EN_REQ_L1 | lc::GEN4),
    ] {
        let mut c = cfg(true);
        c.lanes = 2;
        c.gen4 = true;
        c.cable_gen4 = true;
        c.cable_asym = true;
        c.asym3tx = own_asym & lc::ASYM3TX != 0;
        c.asym3rx = own_asym & lc::ASYM3RX != 0;
        c.req_asym_tx = own_asym & lc::REQ_ASYM_TX != 0;
        c.req_asym_rx = own_asym & lc::REQ_ASYM_RX != 0;
        let mut p = Port::new(c.clone());
        p.start(0);
        p.phase = Phase::P3;
        let mine = p.regs.link_cfg();
        // a stale Enable Decision in the register is replaced
        p.regs.set_link_cfg(mine | lc::EN_DEC_L0 | lc::EN_DEC_L1 | lc::ASYM_DEC_TX | lc::ASYM_DEC_RX);
        let d = decide(mine, peer | lc::GEN3, c.cable_gen3, c.cable_gen4, c.cable_asym);
        p.test_finish_phase3(peer | lc::GEN3);
        let v = p.regs.link_cfg();
        let want = (mine & !(lc::EN_DEC_L0 | lc::EN_DEC_L1 | lc::ASYM_DEC_TX | lc::ASYM_DEC_RX))
            | if d.en[0] { lc::EN_DEC_L0 } else { 0 }
            | if d.en[1] { lc::EN_DEC_L1 } else { 0 }
            | if d.asym == 1 { lc::ASYM_DEC_TX } else { 0 }
            | if d.asym == 2 { lc::ASYM_DEC_RX } else { 0 };
        assert_eq!(v, want, "own {own_asym:#x} peer {peer:#x} decision {d:?}");
        assert_eq!(p.phase, Phase::P4);
        assert_eq!(p.test_get("last_bcast"), 0);
    }
}

// ---- Lane Initialization phases (4.1.2.2 .. 4.1.2.4) -------------------------------------------------------------------------------------------------------

#[test]
fn phase_3_starts_at_the_instant_the_ufp_wait_ends_and_a_dfp_goes_on_at_once() {
    // 4.1.2.2: a Host / DFP enters Phase 3 when it detects the Router; the UFP first waits two more tConnectRx (defined here, `sb_hi_sent`)
    let mut p = port(false);
    p.test_set("p3_at", 50_000);
    p.t_now = 49_999;
    p.test_step_init();
    assert_eq!(p.phase, Phase::P2, "1 ps early");
    p.t_now = 50_000;
    p.test_step_init();
    assert_eq!(p.phase, Phase::P3, "at the instant");
    // on_connect
    let mut d = port(true);
    d.t_now = 777;
    d.test_on_connect();
    assert_eq!((d.phase, d.test_get("sb_hi_sent"), d.test_get("p3_at")), (Phase::P3, 0, 0), "a DFP enters Phase 3 at once");
    let mut u = port(false);
    u.t_now = 777;
    u.test_on_connect();
    assert_eq!((u.phase, u.test_get("sb_hi_sent")), (Phase::P2, 1), "a UFP waits");
    assert!(u.test_get("p3_at") > 777);
    u.test_on_connect();
    assert_eq!(u.phase, Phase::P3, "its second detection enters Phase 3");
}

#[test]
fn the_broadcast_rt_is_sent_every_tlaneparams_but_not_below_250_us_and_phase_4_ends_on_its_three_conditions() {
    // 4.1.2.4 step 2: a Broadcast RT every tLaneParams (1 .. 5 ms; scaled by the time scale, never below 250 us: README); the lanes start when tLTPhase4 (25 ms) has passed since Phase 2, at
    // least two Broadcast RT were sent and one was received
    let mut p = port(true);
    p.phase = Phase::P4;
    p.test_set("t_phase2_done", 1);
    let iv = p.cfg.scaled(p.cfg.t_lane_params).max(250 * US);
    assert_eq!(iv, 250 * US, "tLaneParams 2 ms / 20 is 100 us: the floor holds");
    p.t_now = 10_000;
    p.test_step_init();
    assert_eq!((p.test_get("bcast_tx"), p.test_get("last_bcast")), (1, 10_000), "the first one at once");
    p.t_now = 10_000 + iv - 1;
    p.test_step_init();
    assert_eq!(p.test_get("bcast_tx"), 1, "1 ps early");
    p.t_now = 10_000 + iv;
    p.test_step_init();
    assert_eq!((p.test_get("bcast_tx"), p.test_get("last_bcast")), (2, 10_000 + iv));
    // the defect that sends it every millisecond
    let mut q = port(true);
    q.cfg.fault = fault::FAST_BCAST;
    q.phase = Phase::P4;
    q.test_set("t_phase2_done", 1);
    q.t_now = 10_000;
    q.test_step_init();
    q.t_now = 10_000 + MS - 1;
    q.test_step_init();
    assert_eq!(q.test_get("bcast_tx"), 1);
    q.t_now = 10_000 + MS;
    q.test_step_init();
    assert_eq!(q.test_get("bcast_tx"), 2);
    // the lanes start
    let min = p.cfg.scaled(T_LT_PHASE4_MIN);
    for (tx, rx, dt, start) in [(2u32, 1u32, 0u64, true), (2, 1, 1, false), (1, 1, 0, false), (2, 0, 0, false), (3, 2, 0, true)] {
        let mut s = port(true);
        s.phase = Phase::P4;
        s.test_set("t_phase2_done", 5);
        s.t_now = 5 + min - dt;
        s.test_set("last_bcast", s.t_now);
        s.test_set("bcast_tx", tx as u64);
        s.test_set("bcast_rx", rx as u64);
        s.test_step_init();
        assert_eq!(s.test_get("lanes_started") == 1, start, "tx {tx} rx {rx} dt {dt}");
        assert_eq!(s.phase == Phase::Lanes, start);
    }
    // and not twice
    let mut s = port(true);
    s.phase = Phase::P4;
    s.test_set("t_phase2_done", 5);
    s.t_now = 5 + min;
    s.test_set("last_bcast", s.t_now);
    s.test_set("bcast_tx", 2);
    s.test_set("bcast_rx", 1);
    s.test_set("lanes_started", 1);
    s.test_step_init();
    assert_eq!(s.phase, Phase::P4);
    // the early start defect
    let mut e = port(true);
    e.cfg.fault = fault::EARLY_START;
    e.phase = Phase::P4;
    e.test_set("t_phase2_done", 5);
    e.t_now = 6;
    e.test_set("last_bcast", 6);
    e.test_set("bcast_tx", 2);
    e.test_set("bcast_rx", 1);
    e.test_step_init();
    assert_eq!(e.phase, Phase::Lanes);
}

#[test]
fn the_lanes_of_a_port_and_the_enabled_lane_count() {
    // the Lane Adapters of a Port: three at Gen 4 with two lanes (the third is the asymmetric lane, 4.2.2.5), else as many as the Port has; two are in use only when Phase 3 enabled lane 1
    // and the Port has one
    for (gen4, lanes, want) in [(true, 2usize, 3usize), (true, 1, 1), (false, 2, 2), (false, 1, 1), (false, 0, 1)] {
        let mut c = cfg(true);
        c.gen4 = gen4;
        c.lanes = lanes;
        assert_eq!(Port::new(c).lane.len(), want, "gen4 {gen4} lanes {lanes}");
    }
    for (lanes, en1, want) in [(1usize, true, 1usize), (2, true, 2), (2, false, 1), (1, false, 1)] {
        let mut c = cfg(true);
        c.lanes = lanes;
        let mut p = Port::new(c);
        p.dec.en = [true, en1];
        assert_eq!(p.test_lanes_en(), want, "lanes {lanes} en1 {en1}");
    }
}

#[test]
fn the_lanes_start_from_cld_only_when_no_recovery_or_clx_exit_brought_them_here() {
    // 4.2.1.3.3: the training timers of a Training that follows a Link Recovery or a CLx exit run from there (`train_from_cld` false)
    for (rec, c4, want) in [(false, C4St::None, true), (true, C4St::None, false), (false, C4St::Exiting, false), (true, C4St::Exiting, false)] {
        let mut p = port(true);
        p.test_set("rec_restarted", rec as u64);
        p.c4 = c4;
        p.t_now = 1234;
        p.test_start_lanes();
        assert_eq!(p.test_get("train_from_cld") == 1, want, "rec {rec} c4 {c4:?}");
        assert_eq!(p.test_get("train_t_enter"), 1234);
        assert_eq!(p.phase, Phase::Lanes);
    }
}

// ---- TxFFE polls (4.1.2.5) ---------------------------------------------------------------------------------------------------------------------------

#[test]
fn the_txffe_poll_answer_locks_the_receiver_only_for_the_register_the_tx_active_bit_and_an_unlocked_receiver() {
    // 4.1.2.5.1.2.1 steps 3, 4: on the partner's Tx Active the receiver is enabled, Rx Active = Rx Locked = Clock Switch Done = 1; the answer must be the TxFFE register (13, length 4, then
    // 2 + 2 bytes: Rx status, Tx status per lane)
    let mut p = port(true);
    p.lane[0].rx_locked = false;
    // not the TxFFE register / too short
    for data in [vec![13u8, 4, 0, 0, 0x80], vec![12, 4, 0, 0, 0x80, 0], vec![13, 5, 0, 0, 0x80, 0]] {
        p.test_on_txffe_poll(0, &data);
        assert!(!p.lane[0].rx_locked, "{data:?}");
    }
    // Tx Active clear: no lock
    p.test_on_txffe_poll(0, &[13, 4, 0, 0, 0x00, 0]);
    assert!(!p.lane[0].rx_locked);
    // Tx Active set: lock (the poll goes on until the partner is locked too)
    p.t_now = 10_000;
    p.test_on_txffe_poll(0, &[13, 4, 0, 0, 0x80, 0]);
    assert!(p.lane[0].rx_locked);
    assert_eq!(p.regs.read(13).map(|v| v[0]), Some(0x70));
    assert_eq!(p.test_get("poll_due0"), 10_000 + p.cfg.scaled(T_POLL_TXFFE_MIN), "poll again after tPollTxFFE: the partner is not locked");
    // the partner's Rx Active bit
    p.test_on_txffe_poll(0, &[13, 4, 0x10, 0, 0x80, 0]);
    assert!(p.lane[0].partner_rx_locked);
    // an already locked receiver is not set again
    p.regs.set_byte(13, 0, 0x11);
    p.test_on_txffe_poll(0, &[13, 4, 0x10, 0, 0x80, 0]);
    assert_eq!(p.regs.read(13).map(|v| v[0]), Some(0x11));
}

#[test]
fn the_txffe_poll_is_sent_when_due_and_nothing_else_is_waiting() {
    // 4.1.2.5: the poll of the partner's TxFFE register goes out at its time (`>=`) when no AT Command is outstanding or queued
    let mut p = port(true);
    p.test_set("poll_due0", 50_000);
    p.t_now = 49_999;
    p.test_pump_polls();
    assert_eq!(p.test_get("at_queue"), 0);
    p.t_now = 50_000;
    p.test_pump_polls();
    assert_eq!((p.test_get("at_queue"), p.test_get("poll_due0")), (1, 0));
    // an outstanding command holds it
    let mut q = port(true);
    q.test_send_at(vec![12, 3], 0, 0);
    q.test_pump_at();
    q.test_set("poll_due0", 50_000);
    q.t_now = 60_000;
    q.test_pump_polls();
    assert_eq!((q.test_get("at_queue"), q.test_get("poll_due0")), (0, 50_000));
    // a queued one too
    let mut r = port(true);
    r.test_send_at(vec![12, 3], 0, 0);
    r.test_set("poll_due0", 50_000);
    r.t_now = 60_000;
    r.test_pump_polls();
    assert_eq!(r.test_get("at_queue"), 1);
}

// ---- Gen 2 / Gen 3 Training transitions (USB4 4.2.1.3, Table 4-32 .. 4-34) ------------------------------------------------------------------------------

fn lane_port(gn: Gen, st: AdapterState, sub: u8) -> Port {
    let mut c = cfg(true);
    c.lanes = 2;
    let mut p = Port::new(c);
    p.gn = gn;
    p.dec.en = [true, true];
    p.lane[0].st = st;
    p.lane[0].sub = sub;
    p
}

/// (state, sub-state) of lane 0 after `eval23` with the given run counters `lat[i]` and `sent` TS / SLOS sent.
fn ev(gn: Gen, st: AdapterState, sub: u8, lat: &[(usize, u32)], sent: u32, locked: bool, fault: u32) -> (AdapterState, u8) {
    let mut p = lane_port(gn, st, sub);
    p.cfg.fault = fault;
    p.lane[0].sent = sent;
    p.lane[0].rx_locked = locked;
    for &(i, v) in lat {
        p.lane[0].lat[i] = v;
    }
    p.test_eval23(0);
    (p.lane[0].st, p.lane[0].sub)
}

const TR: AdapterState = AdapterState::Training;
const BO: AdapterState = AdapterState::Bonding;

#[test]
fn lock1_ends_on_2_slos_received_2_sent_and_the_receiver_locked() {
    // 4.2.1.3 Table 4-32 transition 1: Received 2 SLOS in a row, sent at least 2 SLOS, and the receiver locked (the LOCK_FAST defect leaves the last two out)
    for g in [Gen::G2, Gen::G3] {
        assert_eq!(ev(g, TR, 0, &[(0, 2)], 2, true, 0), (TR, 1));
        assert_eq!(ev(g, TR, 0, &[(0, 3)], 9, true, 0), (TR, 1));
        assert_eq!(ev(g, TR, 0, &[(0, 1)], 2, true, 0), (TR, 0), "1 SLOS received");
        assert_eq!(ev(g, TR, 0, &[(0, 2)], 1, true, 0), (TR, 0), "1 sent");
        assert_eq!(ev(g, TR, 0, &[(0, 2)], 2, false, 0), (TR, 0), "receiver not locked");
        assert_eq!(ev(g, TR, 0, &[(0, 2)], 0, false, fault::LOCK_FAST), (TR, 1));
        assert_eq!(ev(g, TR, 0, &[(0, 1)], 0, false, fault::LOCK_FAST), (TR, 0));
    }
}

#[test]
fn lock2_ends_on_2_slos2_received_and_2_sent() {
    // Table 4-32 transition 2: Received 2 SLOS2 in a row and sent at least 2 SLOS2 (LOCK2_FAST: at least 1)
    for g in [Gen::G2, Gen::G3] {
        assert_eq!(ev(g, TR, 1, &[(2, 2)], 2, false, 0), (TR, 2));
        assert_eq!(ev(g, TR, 1, &[(2, 1)], 2, false, 0), (TR, 1));
        assert_eq!(ev(g, TR, 1, &[(2, 2)], 1, false, 0), (TR, 1));
        assert_eq!(ev(g, TR, 1, &[(2, 2)], 1, false, fault::LOCK2_FAST), (TR, 2));
        assert_eq!(ev(g, TR, 1, &[(2, 2)], 0, false, fault::LOCK2_FAST), (TR, 1));
    }
}

#[test]
fn ts1_ends_on_2_ts1_received_and_16_sent_at_gen_3_32_at_gen_2() {
    // Table 4-33 / 4-34: Training.TS1 -> TS2: received 2 TS1 in a row and sent at least 16 TS1 (Gen 3) / 32 (Gen 2: the 32-bit SLOS pattern is 16 units, 4.2.1.3.2 note); 2 SLOS
    // in a row (SLOS2 / SLOS1) sends the lane back to LOCK2
    for (g, n) in [(Gen::G2, 32u32), (Gen::G3, 16)] {
        assert_eq!(ev(g, TR, 2, &[(4, 2)], n, false, 0), (TR, 3), "{g:?}");
        assert_eq!(ev(g, TR, 2, &[(4, 2)], n - 1, false, 0), (TR, 2));
        assert_eq!(ev(g, TR, 2, &[(4, 1)], n, false, 0), (TR, 2));
        assert_eq!(ev(g, TR, 2, &[(4, 2), (3, 2)], n, false, 0), (TR, 1), "2 SLOS1 in a row");
        assert_eq!(ev(g, TR, 2, &[(4, 2), (3, 1)], n, false, 0), (TR, 3));
        assert_eq!(ev(g, TR, 2, &[(4, 2)], 4, false, fault::FEW_TS1), (TR, 3), "FEW_TS1: 4");
        assert_eq!(ev(g, TR, 2, &[(4, 2)], 3, false, fault::FEW_TS1), (TR, 2));
        assert_eq!(ev(g, TR, 2, &[(4, 2)], n, false, fault::TRAIN_STALL_TS1), (TR, 2), "the stall defect keeps the lane in TS1");
        // Lane Bonding: the same, and the lane goes back to Training on SLOS
        assert_eq!(ev(g, BO, 2, &[(4, 2)], n, false, 0), (BO, 3));
        assert_eq!(ev(g, BO, 2, &[(4, 1)], n, false, 0), (BO, 2));
        assert_eq!(ev(g, BO, 2, &[(4, 2)], n - 1, false, 0), (BO, 2));
        assert_eq!(ev(g, BO, 2, &[(3, 2)], n, false, 0), (TR, 1));
        assert_eq!(ev(g, BO, 2, &[(3, 1)], n, false, 0), (BO, 2));
    }
}

#[test]
fn ts2_ends_on_2_ts2_received_and_8_sent_at_gen_3_16_at_gen_2() {
    // Table 4-33 / 4-34: Training.TS2 -> CL0: received 2 TS2 in a row and sent at least 16 TS2 (Gen 2) / 8 (Gen 3); 2 SLOS in a row go back to LOCK2 (FEW_TS2: 2 sent)
    for (g, n) in [(Gen::G2, 16u32), (Gen::G3, 8)] {
        for st in [TR, BO] {
            assert_eq!(ev(g, st, 3, &[(5, 2)], n, false, 0).0, AdapterState::Cl0, "{g:?} {st:?}");
            assert_ne!(ev(g, st, 3, &[(5, 2)], n - 1, false, 0).0, AdapterState::Cl0);
            assert_ne!(ev(g, st, 3, &[(5, 1)], n, false, 0).0, AdapterState::Cl0);
            assert_eq!(ev(g, st, 3, &[(0, 2)], n, false, 0), (TR, 1), "2 SLOS in a row");
            assert_eq!(ev(g, st, 3, &[(0, 1), (5, 2)], n, false, 0).0, AdapterState::Cl0, "1 SLOS is none");
        }
        assert_eq!(ev(g, TR, 3, &[(5, 2)], 2, false, fault::FEW_TS2).0, AdapterState::Cl0);
    }
}


// ---- Transport Layer bytes, resumed bonding, CL0 entry (4.2.1.4, 4.2.1.5, 4.2.2.2) ---------------------------------------------------------------------------

#[test]
fn the_idle_symbol_takes_transport_layer_bytes_unless_paused_or_the_resumed_bonding_holds_them() {
    // 4.3.1.2: the Logical Layer sends the Idle Packet when no byte is queued; the pause hook swallows the bytes from its instant (`>=`); a resumed Symmetric Link keeps them queued until it is
    // bonded again (4.2.2.2, defined here)
    let mut p = port(true);
    p.tl_tx.extend(1u8..=8);
    p.t_now = 100;
    assert_eq!(p.test_idle_bytes(4), vec![1, 2, 3, 4]);
    p.test_set("tl_pause_at", 1_000);
    p.t_now = 999;
    assert_eq!(p.test_idle_bytes(4), vec![5, 6, 7, 8], "1 ps before the pause");
    p.tl_tx.extend(1u8..=8);
    p.t_now = 1_000;
    assert_eq!(p.test_idle_bytes(4), IDLE_PACKET.to_vec(), "paused");
    assert_eq!(p.tl_tx.len(), 7, "the paused byte is swallowed");
    // the resumed-bonding hold
    let mut q = port(true);
    q.tl_tx.extend(1u8..=8);
    q.test_set("resume_bond", 1);
    assert_eq!(q.test_idle_bytes(4), IDLE_PACKET.to_vec());
    assert_eq!(q.tl_tx.len(), 8, "held, not swallowed");
    q.test_set("bonded", 1);
    assert_eq!(q.test_idle_bytes(4), vec![1, 2, 3, 4], "bonded: released");
    // the deadline of the hold
    for (dl, dt, still) in [(5_000u64, 0u64, false), (5_000, 1, true), (0, 0, true)] {
        let mut r = port(true);
        r.tl_tx.extend(1u8..=8);
        r.test_set("resume_bond", 1);
        r.test_set("resume_bond_dl", dl);
        r.t_now = if dl == 0 { 1_000_000 } else { dl - dt };
        r.test_idle_bytes(4);
        assert_eq!(r.test_get("resume_bond") == 1, still, "deadline {dl} dt {dt}");
    }
}

#[test]
fn a_lane_that_leaves_cl0_for_training_of_a_bonded_link_holds_the_transport_layer_until_it_is_bonded_again() {
    // 4.2.2.2: a Symmetric Link resumes after Training from CL0 as a Symmetric Link: the Port re-bonds (defined here: sends no Transport Layer data meanwhile)
    for (bonded, bonding, resume) in [(true, true, true), (true, false, false), (false, true, false), (false, false, false)] {
        let mut p = lane_port(Gen::G3, AdapterState::Cl0, 0);
        p.test_set("bonded", bonded as u64);
        p.dec.bonding = bonding;
        p.t_now = 500;
        p.go_lock1(0);
        assert_eq!(p.test_get("resume_bond") == 1, resume, "bonded {bonded} bonding {bonding}");
        assert_eq!(p.test_get("resume_bond_dl"), 0);
        assert_eq!(p.lane[0].st, TR);
        assert_eq!(p.test_get("train_t_enter"), 500);
        assert!(!p.bonded);
    }
}

#[test]
fn the_first_lane_of_a_resumed_link_in_cl0_sets_the_bonding_deadline_and_a_dfp_reports_it() {
    // 4.2.1.5: Lane Bonding must complete within tBonding (100 us) of the first lane's CL0 (4.2.2.2); a DFP reports a hot plug at the first CL0 of a lane (4.1.2)
    for (resume, dl, dfp) in [(true, 0u64, true), (true, 7_000, false), (false, 0, true)] {
        let mut p = lane_port(Gen::G3, TR, 3);
        p.cfg.dfp = dfp;
        p.test_set("resume_bond", resume as u64);
        p.test_set("resume_bond_dl", dl);
        p.t_now = 2_000;
        p.test_enter_cl0_23(0);
        let want = if resume && dl == 0 { 2_000 + T_BONDING_MAX } else { dl };
        assert_eq!(p.test_get("resume_bond_dl"), want, "resume {resume} dl {dl}");
        assert_eq!(p.events.iter().any(|e| matches!(e, LlEvent::HotPlug { lane: 0, upg: false })), dfp);
        assert_eq!(p.lane[0].st, AdapterState::Cl0);
        assert_eq!(p.lane[0].t_enter, 2_000);
    }
    // the second lane of a bonding pair completes the bond and ends the hold
    let mut p = lane_port(Gen::G3, BO, 3);
    p.lane[1].st = BO;
    p.test_set("resume_bond", 1);
    p.t_now = 3_000;
    p.test_enter_cl0_23(0);
    assert_eq!((p.test_get("bond_done0"), p.bonded), (1, false));
    p.test_enter_cl0_23(1);
    assert_eq!((p.test_get("bond_done1"), p.bonded, p.test_get("resume_bond")), (1, true, 0));
}

// ---- receive side of the Gen 2 / Gen 3 lane ---------------------------------------------------------------------------------------------------------------

#[test]
fn the_time_stamp_point_of_a_tsnos_is_the_first_of_back_to_back_ones() {
    // 7.2.1: the Time Stamp Point is the first bit of the first of back-to-back TSNOS; a TSNOS more than 2 units after the previous one is a new one; any other item (except an RS-FEC
    // correction / the START_RS_FEC marker) ends the series
    let tick = TICK_G23_PS;
    let mut p = lane_port(Gen::G3, AdapterState::Cl0, 0);
    p.lane[0].rx_on = true;
    p.t_now = 10 * tick;
    p.test_on_rx23(0, Rx23::Os(Os::Tsnos));
    assert_eq!((p.tsn_rx, p.test_get("tsn_prev_rx")), (1, 10 * tick), "the first, with no previous one");
    p.t_now = 11 * tick;
    p.test_on_rx23(0, Rx23::Os(Os::Tsnos));
    assert_eq!(p.tsn_rx, 1, "back to back");
    p.t_now = 13 * tick;
    p.test_on_rx23(0, Rx23::Os(Os::Tsnos));
    assert_eq!(p.tsn_rx, 1, "exactly 2 units after the previous: still back to back");
    p.t_now = 13 * tick + 2 * tick + 1;
    p.test_on_rx23(0, Rx23::Os(Os::Tsnos));
    assert_eq!(p.tsn_rx, 2, "1 ps more than 2 units: a new TSNOS");
    // other items end the series, a correction does not
    p.t_now += 1;
    p.test_on_rx23(0, Rx23::FecCorrected(1));
    assert_eq!(p.test_get("tsn_prev_rx"), 13 * tick + 2 * tick + 1);
    p.test_on_rx23(0, Rx23::StartFec);
    assert_eq!(p.test_get("tsn_prev_rx"), 13 * tick + 2 * tick + 1);
    p.test_on_rx23(0, Rx23::Data(vec![0; 16]));
    assert_eq!(p.test_get("tsn_prev_rx"), 0);
    p.t_now += 1;
    p.test_on_rx23(0, Rx23::Os(Os::Tsnos));
    assert_eq!(p.tsn_rx, 3);
    // only lane 0 stamps
    let before = p.tsn_rx;
    p.test_on_rx23(1, Rx23::Os(Os::Tsnos));
    assert_eq!(p.tsn_rx, before);
}

#[test]
fn data_symbols_are_delivered_in_cl0_cl0s_or_when_the_partner_is_already_in_cl0() {
    // Table 4-34 transition to CL0: the partner is in CL0 once it has received 2 TS2 and sent enough; the data it sends then is the partner's CL0 (defined here); a CL0s (TX) Adapter
    // receives (4.2.1.6.1.2)
    let cases: [(AdapterState, u8, u32, u8, bool); 12] = [
        (AdapterState::Cl0, 0, 0, 0, true),
        (AdapterState::Cl0s, 0, 0, 0, true),
        (TR, 2, 2, 0, true),
        (TR, 3, 2, 0, true),
        (TR, 1, 2, 0, false),
        (TR, 2, 1, 0, false),
        (BO, 2, 2, 0, true),
        (BO, 1, 2, 0, false),
        (TR, 0, 2, 2, true),
        (TR, 0, 2, 4, true),
        (TR, 0, 2, 3, false),
        (TR, 0, 1, 2, false),
    ];
    for (st, sub, lat5, x0s, delivered) in cases {
        let mut p = lane_port(Gen::G3, st, sub);
        p.lane[0].lat[5] = lat5;
        p.lane[0].run[5] = lat5;
        p.clx.x0s = x0s;
        p.test_on_rx23(0, Rx23::Data(vec![1, 2, 3, 4]));
        assert_eq!(p.test_get("rx_buf0") == 4, delivered, "{st:?} sub {sub} lat5 {lat5} x0s {x0s}");
    }
}

#[test]
fn an_rs_fec_or_sync_error_in_cl0_restarts_training_in_no_other_state() {
    // 4.4.2 (RDE, ALE): the Lane Adapter in CL0 goes back to Training.LOCK1; a lane that already trains keeps its state
    for item in [Rx23::FecUncorrectable, Rx23::BadSync] {
        let mut p = lane_port(Gen::G3, AdapterState::Cl0, 0);
        p.test_on_rx23(0, item.clone());
        assert_eq!((p.lane[0].st, p.lane[0].sub), (TR, 0), "{item:?} in CL0");
        let mut q = lane_port(Gen::G3, TR, 2);
        q.test_on_rx23(0, item.clone());
        assert_eq!((q.lane[0].st, q.lane[0].sub), (TR, 2), "{item:?} in Training");
    }
}

#[test]
fn in_cl0_two_slos_start_training_and_three_ts1_start_lane_bonding() {
    // 4.2.1.4: two SLOS in a row in CL0 start Training (two SLOS2: at LOCK2); 4.2.1.5: three TS1 in a row start Lane Bonding of a Symmetric Link that is not bonded yet
    let slos = |two| Rx23::Slos { two, n: 0 };
    let mut p = lane_port(Gen::G3, AdapterState::Cl0, 0);
    p.test_on_rx23(0, slos(false));
    assert_eq!(p.lane[0].st, AdapterState::Cl0, "one SLOS");
    p.test_on_rx23(0, slos(false));
    assert_eq!((p.lane[0].st, p.lane[0].sub), (TR, 0), "two SLOS1");
    let mut q = lane_port(Gen::G3, AdapterState::Cl0, 0);
    q.test_on_rx23(0, slos(true));
    assert_eq!(q.lane[0].st, AdapterState::Cl0);
    q.test_on_rx23(0, slos(true));
    assert_eq!((q.lane[0].st, q.lane[0].sub), (TR, 1), "two SLOS2 start at LOCK2");
    // three TS1
    let ts1 = || Rx23::Ts(usb4_ll::enc23::Ts::new(false, 1, 0));
    for (lanes_en2, bonding, bonded, was, begins) in [(true, true, false, false, true), (false, true, false, false, false), (true, false, false, false, false), (true, true, true, false, false), (true, true, false, true, false)] {
        let mut b = lane_port(Gen::G3, AdapterState::Cl0, 0);
        b.dec.en = [true, lanes_en2];
        b.dec.bonding = bonding;
        b.test_set("bonded", bonded as u64);
        b.test_set("was_bonding", was as u64);
        b.test_on_rx23(0, ts1());
        b.test_on_rx23(0, ts1());
        let started_after_two = b.test_get("was_bonding") == 1 && !was;
        assert!(!started_after_two, "two TS1 are not enough");
        b.test_on_rx23(0, ts1());
        assert_eq!(b.test_get("was_bonding") == 1 && !was, begins, "en2 {lanes_en2} bonding {bonding} bonded {bonded} was {was}");
    }
}

// ---- Gen 4 Training (USB4 4.2.1.3.2, Table 4-34) -----------------------------------------------------------------------------------------------------------

fn g4_port() -> Port {
    let mut c = cfg(true);
    c.gen4 = true;
    c.lanes = 2;
    let mut p = Port::new(c);
    p.gn = Gen::G4;
    p.dec.en = [true, true];
    for l in 0..2 {
        p.lane[l].st = TR;
    }
    p
}

#[test]
fn a_training_sequence_marks_its_kind_and_the_indication_it_carries() {
    // 4.2.1.3.2.1 / Table 4-34: TS1 .. TS4 seen; TS1 with Indication 2, TS2 with 4, TS3 with 6 are the "Indication in force" ones; TS4 with Counter Fh activates the receiver
    let mut p = g4_port();
    let ts = |kind, value| Rx4::Ts { kind, value, body_ok: true };
    for (kind, value, flags) in [
        (TsKind::Ts1, 1u8, vec![1usize]),
        (TsKind::Ts1, 2, vec![1, 5]),
        (TsKind::Ts2, 3, vec![2]),
        (TsKind::Ts2, 4, vec![2, 6]),
        (TsKind::Ts3, 5, vec![3]),
        (TsKind::Ts3, 6, vec![3, 7]),
        (TsKind::Ts4, 3, vec![4]),
    ] {
        p.lane[0].run = [0; 8];
        p.test_on_rx4(0, ts(kind, value));
        let got: Vec<usize> = (1..8).filter(|&i| p.lane[0].run[i] == 1).collect();
        assert_eq!(got, flags, "{kind:?} {value}");
    }
    // a Training Sequence with a bad body is no sequence
    p.lane[0].run = [0; 8];
    p.test_on_rx4(0, Rx4::Ts { kind: TsKind::Ts1, value: 2, body_ok: false });
    assert_eq!(p.lane[0].run, [0; 8]);
    assert_eq!(p.err_log.last(), Some(&LlErr::Ose));
    // TS4 with counter 15 activates the receiver of the lane (scrambling, pre-coding, RS-FEC), no other counter does
    let mut q = g4_port();
    q.test_on_rx4(0, ts(TsKind::Ts4, 14));
    assert!(!q.lane[0].rx4.scrambling());
    q.test_on_rx4(0, ts(TsKind::Ts4, 15));
    assert!(q.lane[0].rx4.scrambling());
    let mut r = g4_port();
    r.test_on_rx4(0, ts(TsKind::Ts3, 15));
    assert!(!r.lane[0].rx4.scrambling(), "only a TS4");
}

fn g4_sub(sub: u8, run: &[(usize, usize, u8)], sent: u32, ind: u8, complete: [bool; 2]) -> (u8, u8) {
    // run: (lane, flag, value)
    let mut p = g4_port();
    for l in 0..2 {
        p.lane[l].sub = sub;
        p.lane[l].sent_ind = sent;
        p.lane[l].ts_indication = ind;
    }
    for &(l, f, v) in run {
        p.lane[l].run[f] = v as u32;
    }
    p.test_set("fl0_complete", complete[0] as u64);
    p.test_set("fl1_complete", complete[1] as u64);
    let i = p.test_sub4_ind();
    p.test_eval4();
    (p.lane[0].sub, i)
}

#[test]
fn the_gen_4_training_substates_follow_table_4_34_for_every_combination_of_what_both_lanes_received() {
    // Table 4-34: Training.TS1 -> TS2 once every enabled lane has sent 16 TS1 with Indication 2 and received a TS1 with Indication 2 or a TS2; Training.TS2 -> TS3 once the TxFFE flow is
    // complete on every lane (Indication 4), 16 TS2 with Indication 4 are sent and a TS2 with 4, a TS3 or a TS4 was received; Training.TS3 -> TS4 with 16 TS3 with Indication 6 sent and a
    // TS3 with 6 or a TS4 received. A lane that lacks any of it holds the transition.
    for lacking in [None, Some(0usize), Some(1)] {
        let both = |f: usize| -> Vec<(usize, usize, u8)> { (0..2).filter(|&l| Some(l) != lacking).map(|l| (l, f, 1u8)).collect() };
        let cat = |a: Vec<(usize, usize, u8)>, b: Vec<(usize, usize, u8)>| [a, b].concat();
        let go = lacking.is_none();
        // sub 0: Indication 2 needs TS1 or TS2 on every lane; the transition TS1(2) or TS2
        assert_eq!(g4_sub(0, &both(1), 16, 2, [false; 2]), (0, if go { 2 } else { 1 }), "ind sub 0 via TS1");
        assert_eq!(g4_sub(0, &both(2), 16, 2, [false; 2]).1, if go { 2 } else { 1 });
        assert_eq!(g4_sub(0, &cat(both(1), both(5)), 16, 2, [false; 2]).0, if go { 1 } else { 0 }, "TS1 and TS1(2)");
        assert_eq!(g4_sub(0, &cat(both(1), both(2)), 16, 2, [false; 2]).0, if go { 1 } else { 0 }, "TS1 and TS2");
        assert_eq!(g4_sub(0, &both(2), 16, 2, [false; 2]).0, if go { 1 } else { 0 }, "a TS2 alone does it");
        assert_eq!(g4_sub(0, &both(5), 16, 2, [false; 2]).0, 0, "TS1(2) alone: Indication 1 is still in force");
        assert_eq!(g4_sub(0, &cat(both(1), both(5)), 15, 2, [false; 2]).0, 0, "15 sent");
        assert_eq!(g4_sub(0, &cat(both(1), both(5)), 16, 1, [false; 2]).0, 0, "Indication not in force");
        // sub 1
        let c = [true, true];
        let cl = if lacking == Some(0) { [false, true] } else if lacking == Some(1) { [true, false] } else { c };
        assert_eq!(g4_sub(1, &both(6), 16, 4, cl).0, if go { 2 } else { 1 }, "TS2(4)");
        assert_eq!(g4_sub(1, &both(3), 16, 4, cl).0, if go { 2 } else { 1 }, "TS3");
        assert_eq!(g4_sub(1, &both(4), 16, 4, cl).0, if go { 2 } else { 1 }, "TS4");
        assert_eq!(g4_sub(1, &both(2), 16, 4, cl).0, 1, "a TS2 with another Indication is not enough");
        assert_eq!(g4_sub(1, &both(6), 16, 3, [false; 2]).1, 3, "the flow is not complete: Indication 3");
        assert_eq!(g4_sub(1, &both(6), 16, 4, c).0, if go { 2 } else { 1 });
        assert_eq!(g4_sub(1, &both(6), 15, 4, c).0, 1, "15 sent");
        // sub 2
        assert_eq!(g4_sub(2, &cat(both(3), both(7)), 16, 6, [false; 2]).0, if go { 3 } else { 2 }, "TS3(6)");
        assert_eq!(g4_sub(2, &both(4), 16, 6, [false; 2]).0, if go { 3 } else { 2 }, "TS4");
        assert_eq!(g4_sub(2, &both(3), 16, 6, [false; 2]).0, 2, "a TS3 without Indication 6");
        assert_eq!(g4_sub(2, &cat(both(3), both(7)), 15, 6, [false; 2]).0, 2, "15 sent");
        assert_eq!(g4_sub(2, &cat(both(3), both(7)), 16, 5, [false; 2]).0, 2, "Indication not in force");
        assert_eq!(g4_sub(2, &both(3), 16, 5, [false; 2]).1, if go { 6 } else { 5 }, "Indication 6 needs a TS3 or TS4 on every lane");
        assert_eq!(g4_sub(2, &both(4), 16, 5, [false; 2]).1, if go { 6 } else { 5 });
        // sub 3 has no transition here
        assert_eq!(g4_sub(3, &both(4), 16, 0, [false; 2]).0, 3);
    }
    // the defect that needs 4 TS1 only
    let mut p = g4_port();
    p.cfg.fault = fault::G4_FEW_TS1;
    for l in 0..2 {
        p.lane[l].sent_ind = 4;
        p.lane[l].ts_indication = 2;
        p.lane[l].run[1] = 1;
        p.lane[l].run[5] = 1;
    }
    p.test_eval4();
    assert_eq!(p.lane[0].sub, 1);
    // the stall defect of a CLx exit
    let mut q = g4_port();
    q.cfg.fault = fault::EXIT_STALL;
    q.c4 = C4St::Exiting;
    for l in 0..2 {
        q.lane[l].sent_ind = 16;
        q.lane[l].ts_indication = 2;
        q.lane[l].run[1] = 1;
        q.lane[l].run[5] = 1;
    }
    q.test_eval4();
    assert_eq!(q.lane[0].sub, 0, "stalled");
    q.cfg.fault = 0;
    q.test_eval4();
    assert_eq!(q.lane[0].sub, 1);
}

#[test]
fn the_ts4_sequence_starts_ssc_2_us_after_its_start_and_counts_up_3_us_after_ssc_is_on() {
    // 4.2.1.3.2.2 / Table 3-? (tActivateSSC): SSC is activated 2 us after the first TS4 (defined here: the Port waits tSSCActivated min 2 us); each TS4 Counter value is held 3 us
    // (G4_SSC_EARLY: 500 ns, the defect of U4L-G?); the counter counts 0 .. 15 and the TS4 with Fh is the last
    let mut p = g4_port();
    for l in 0..2 {
        p.lane[l].sub = 3;
    }
    p.lane[0].ts4_started = true;
    p.test_set("ssc_t", 1_000_000);
    p.t_now = 1_000_000 + 2 * US - 1;
    p.test_refill4(0);
    assert_eq!(p.test_get("ssc"), 0, "1 ps before");
    p.t_now = 1_000_000 + 2 * US;
    p.test_refill4(0);
    assert_eq!((p.test_get("ssc"), p.test_get("ssc_on_t")), (1, 1_000_000 + 2 * US));
    // the counter: advanced by the last lane once the dwell time of the current value passed
    let on = p.test_get("ssc_on_t");
    p.t_now = on + 3 * US - 1;
    p.test_refill4(1);
    assert_eq!(p.lane[0].ts4_counter, 0, "1 ps before the dwell");
    p.t_now = on + 3 * US;
    p.test_refill4(0);
    assert_eq!(p.lane[0].ts4_counter, 0, "only the last lane advances it");
    p.test_refill4(1);
    assert_eq!((p.lane[0].ts4_counter, p.lane[1].ts4_counter), (1, 1));
    // the last value
    p.lane[0].ts4_counter = 15;
    p.lane[1].ts4_counter = 15;
    p.t_now += 10 * US;
    p.test_refill4(1);
    assert_eq!(p.lane[0].ts4_counter, 15, "Fh is the last value");
    p.test_refill4(0);
    assert!(p.lane[0].ts4_last, "the TS4 with Counter Fh was sent");
    // a lane other than 0 does not start SSC
    let mut q = g4_port();
    for l in 0..2 {
        q.lane[l].sub = 3;
    }
    q.lane[0].ts4_started = true;
    q.test_set("ssc_t", 1);
    q.t_now = 100 * US;
    q.test_refill4(1);
    assert_eq!(q.test_get("ssc"), 0);
    // the defects
    let mut e = g4_port();
    e.cfg.fault = fault::G4_SSC_EARLY;
    for l in 0..2 {
        e.lane[l].sub = 3;
    }
    e.lane[0].ts4_started = true;
    e.test_set("ssc", 1);
    e.test_set("ssc_on_t", 1_000_000);
    e.t_now = 1_000_000 + 500 * NS - 1;
    e.test_refill4(1);
    assert_eq!(e.lane[0].ts4_counter, 0);
    e.t_now = 1_000_000 + 500 * NS;
    e.test_refill4(1);
    assert_eq!(e.lane[0].ts4_counter, 1, "G4_SSC_EARLY: 500 ns");
    let mut s = g4_port();
    s.cfg.fault = fault::G4_TS4_SKIP;
    for l in 0..2 {
        s.lane[l].sub = 3;
        s.lane[l].ts4_counter = 3;
    }
    s.lane[0].ts4_started = true;
    s.test_set("ssc", 1);
    s.test_set("ssc_on_t", 1);
    s.t_now = 10 * US;
    s.test_refill4(1);
    assert_eq!(s.lane[0].ts4_counter, 5, "G4_TS4_SKIP skips 4");
}

// ---- the Gen 4 TxFFE register write, Gen 2 / Gen 3 transmit state, Gen 4 receive blocks --------------------------------------------------------------------

#[test]
fn a_write_of_the_gen_4_txffe_register_makes_a_gen_4_port_react_and_nothing_else_does() {
    // 4.1.2.5.1.1.2 / 4.1.2.5.1.2.2, Tables 4-21 .. 4-23: a Write of register 14 with a New Request bit set makes the transmitter load the requested Preset and report Request Done; a
    // write of another register, a short one, one without the bit, or at another speed does not
    let react = |gen4: bool, data: &[u8]| {
        let mut c = cfg(true);
        c.gen4 = true;
        c.lanes = 2;
        let mut p = Port::new(c);
        p.gn = if gen4 { Gen::G4 } else { Gen::G3 };
        p.dec.en = [true, true];
        p.regs.set_byte(14, 0, 0x85);
        p.test_after_reg_write(data);
        p.test_get("g4_out2")
    };
    assert_eq!(react(true, &[14, 0x84]), 0xC5, "the register 14 write at Gen 4");
    assert_eq!(react(true, &[14, 0x04]), 0, "a read");
    assert_eq!(react(true, &[13, 0x84]), 0, "register 13");
    assert_eq!(react(true, &[14]), 0, "too short");
    assert_eq!(react(false, &[14, 0x84]), 0, "Gen 3");
    assert_eq!(react(true, &[14, 0x84, 1, 2]), 0xC5);
}

#[test]
fn the_first_slos_instant_and_the_slos2_count_of_gen_2_gen_3_lock() {
    // Table 4-32: Training.LOCK1 sends SLOS1 until 2 SLOS received; the first one's instant is kept (`t_first_slos`, tTrainingAbort bookkeeping); LOCK2 counts a sent SLOS2 only after 2
    // SLOS2 were received (transition 2)
    let mut p = lane_port(Gen::G3, TR, 0);
    p.lane[0].tx_on = true;
    p.t_now = 5_000;
    p.test_refill23(0);
    assert_eq!((p.lane[0].t_first_slos, p.lane[0].sent), (5_000, 1));
    p.t_now = 9_000;
    p.lane[0].tx23.q.clear();
    p.test_refill23(0);
    assert_eq!((p.lane[0].t_first_slos, p.lane[0].sent), (5_000, 2), "the first instant is kept");
    for (lat2, counted) in [(0u32, false), (1, false), (2, true), (3, true)] {
        let mut q = lane_port(Gen::G3, TR, 1);
        q.lane[0].tx_on = true;
        q.lane[0].lat[2] = lat2;
        q.test_refill23(0);
        assert_eq!(q.lane[0].sent == 1, counted, "lat2 {lat2}");
    }
}

#[test]
fn a_gen_3_tsnos_time_stamp_point_counts_the_units_still_queued_and_the_rs_fec_symbols_pending() {
    // 7.2.1: the Time Stamp Point is the first bit of the TSNOS: the instant its unit leaves the transmitter; with RS-FEC the Symbols of the block that are not complete add 2 units each
    let tick = TICK_G23_PS;
    for (rsfec, fec, pending, want_units) in [(false, true, 3usize, 0u64), (true, false, 3, 0), (true, true, 3, 6), (false, false, 0, 0)] {
        let mut p = lane_port(Gen::G3, AdapterState::Cl0, 0);
        p.dec.en = [true, false];
        p.lane[0].tx_on = true;
        p.rsfec = rsfec;
        p.lane[0].tx23.fec = fec;
        for _ in 0..pending {
            p.lane[0].tx23.data_sym(&[0u8; 16]);
        }
        p.t_now = 1_000_000;
        p.lane[0].tx23.q.clear();
        p.request_tsnos();
        p.test_refill23(0);
        let ev = p.tsn_ev.last().expect("a TSNOS was sent");
        assert!(ev.tx);
        assert_eq!(ev.first_bit_ps, 1_000_000 + want_units * tick, "rsfec {rsfec} tx fec {fec} pending {pending}");
    }
}

#[test]
fn a_gen_4_tsnos_block_skips_exactly_its_tsnos_sets_in_the_transport_layer_data() {
    // 7.2.2 / 4.3.2.6.5: 24 TSNOS Sets (three TSNOS Control Symbols and the Symbols Delay Data Symbol each) open the block; its Transport Layer data starts after them
    let ts = gen4::Ctl::Tsnos.binary();
    let other = gen4::Ctl::Deskew(0).binary();
    let build = |sets: usize, tweak: &dyn Fn(usize, &mut Vec<(u16, bool)>)| -> Vec<(u16, bool)> {
        let mut v: Vec<(u16, bool)> = Vec::new();
        for i in 0..sets {
            v.extend([(ts, true), (ts, true), (ts, true), (5, false)]);
            tweak(i, &mut v);
        }
        while v.len() < 504 {
            v.push((0x2AB, false));
        }
        v
    };
    let bytes = |v: &[(u16, bool)]| {
        let mut p = g4_port();
        p.test_handle_block(v);
        p.tl_rx.len()
    };
    // the data Symbols hold 11 bits each: the bytes delivered tell how many Symbols were skipped
    let full = bytes(&build(24, &|_, _| {}));
    assert_eq!(full, (480 - 96) * 11 / 8, "24 sets skipped");
    assert_eq!(tsn_sets_skipped(&build(5, &|_, _| {})), 5);
    // a Set whose fourth Symbol is a control Symbol ends the run; so does one whose first three differ
    assert_eq!(tsn_sets_skipped(&build(24, &|i, v| {
        if i == 6 {
            let n = v.len();
            v[n - 1].1 = true;
        }
    })), 6);
    assert_eq!(tsn_sets_skipped(&build(24, &|i, v| {
        if i == 9 {
            let n = v.len();
            v[n - 2].0 = other;
        }
    })), 9);
    assert_eq!(tsn_sets_skipped(&build(24, &|i, v| {
        if i == 3 {
            let n = v.len();
            v[n - 3].1 = false;
        }
    })), 3);
}

fn tsn_sets_skipped(v: &[(u16, bool)]) -> usize {
    let mut p = g4_port();
    p.test_handle_block(v);
    let data_syms = p.tl_rx.len() * 8 / 11;
    // 480 payload Symbols less the skipped Sets of 4 Symbols less those that are control Symbols inside the run (none counted as data)
    let ctl = v.iter().take(480).filter(|s| s.1).count();
    let _ = ctl;
    let delivered_bits = p.tl_rx.len() * 8;
    let data_total = v.iter().take(480).filter(|s| !s.1).count();
    let skipped_data = data_total - delivered_bits.div_ceil(11).min(data_total);
    let _ = data_syms;
    skipped_data
}

#[test]
fn the_de_skew_buffer_error_needs_a_skew_beyond_the_buffer_and_the_defect_buffer_is_20_ns() {
    // 4.4.4 / Table 3-22 (LANE_TO_LANE_SKEW): a block whose shares complete more than the buffer apart is a De-skew Buffer Error (U4L-D3); the DESKEW_SMALL defect has a 20 ns buffer
    let share: Vec<(u16, bool)> = (0..252).map(|_| (0x2AB, false)).collect();
    let skew_err = |fault: u32, skew: u64| {
        let mut p = g4_port();
        p.cfg.fault = fault;
        p.t_now = 1_000_000;
        p.test_on_rx4(0, Rx4::Block { syms: share.clone(), corrected: 0 });
        p.t_now = 1_000_000 + skew;
        p.test_on_rx4(1, Rx4::Block { syms: share.clone(), corrected: 0 });
        p.dbe_count
    };
    let buf = Cfg::default().deskew_buf_ps;
    assert_eq!(skew_err(0, buf), 0, "exactly the buffer");
    assert_eq!(skew_err(0, buf + 1), 1, "1 ps more");
    assert_eq!(skew_err(fault::DESKEW_SMALL, 20 * NS - 1), 0);
    assert_eq!(skew_err(fault::DESKEW_SMALL, 20 * NS), 0, "exactly 20 ns");
    assert_eq!(skew_err(fault::DESKEW_SMALL, 20 * NS + 1), 1);
    assert_eq!(skew_err(fault::DESKEW_SMALL, 19 * NS + 500), 0, "19.5 ns is inside 20 ns");
    assert_eq!(skew_err(fault::DESKEW_SMALL, 20 * NS + 500), 1, "20.5 ns is beyond it");
}

#[test]
fn the_ts4_state_is_reset_on_entry_and_a_training_sequence_counts_only_before_ts4() {
    // 4.2.1.3.2.2: entering Training.TS4 restarts the counter; the 16 TS of TS1 .. TS3 are counted per Indication, TS4 is not
    let mut p = g4_port();
    for l in 0..2 {
        p.lane[l].ts4_counter = 9;
        p.lane[l].ts4_started = true;
        p.lane[l].ts4_last = true;
    }
    p.test_set_sub4(2);
    assert!(p.lane[0].ts4_started && p.lane[0].ts4_last && p.lane[0].ts4_counter == 9, "not TS4: nothing reset");
    p.test_set_sub4(3);
    for l in 0..2 {
        assert_eq!((p.lane[l].ts4_counter, p.lane[l].ts4_started, p.lane[l].ts4_last, p.lane[l].sub), (0, false, false, 3));
    }
    for (sub, counted) in [(0u8, true), (1, true), (2, true), (3, false)] {
        let mut q = g4_port();
        q.lane[0].sub = sub;
        q.lane[0].sent_ind = 0;
        q.test_refill4(0);
        assert_eq!(q.lane[0].sent_ind > 0, counted, "sub {sub}");
    }
}

#[test]
fn the_gen_2_gen_3_lane_decodes_only_with_the_receiver_on() {
    // 4.2.1.6.1.2: a lane with its receiver off (CL1 / CL2, 4.2.1.6.2) does not decode what arrives
    let tick = TICK_G23_PS;
    let mut tx = usb4_ll::lane::LaneTx23::new(Gen::G3);
    tx.os(Os::Tsnos);
    let w = tx.q.pop_front().unwrap();
    for (rx_on, want) in [(false, 0u32), (true, 1)] {
        let mut p = lane_port(Gen::G3, AdapterState::Cl0, 0);
        p.lane[0].rx_on = rx_on;
        p.lane[0].rx23.seeded = true;
        p.lane[0].tx_on = true;
        p.t_now = 10 * tick;
        p.test_step_lane23(0, w);
        assert_eq!(p.tsn_rx, want, "rx_on {rx_on}");
    }
    // a lane that is not receiving and does not transmit sends nothing but what is queued
    let mut p = lane_port(Gen::G3, AdapterState::Cl0, 0);
    p.lane[0].tx_on = false;
    assert_eq!(p.test_step_lane23(0, Word::EI).kind, Kind::Ei);
}

// ---- timers of the Port step (4.2.2.2 tBonding, 7.2 TSNOS interval, the clock of the CLx machine) ------------------------------------------------------------

fn up_link(lanes: usize, bond: bool) -> Pair {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.lanes = lanes;
        c.rsfec3 = true;
        c.rsfec2 = true;
        c.ll.cl1_enable = true;
    }
    a.ll.lane_bonding = bond;
    let mut p = Pair::new(a, b);
    assert!(p.run_until(|p| (0..lanes).all(|l| p.a.lane[l].st == AdapterState::Cl0 && p.b.lane[l].st == AdapterState::Cl0) && (!bond || p.a.bonded), 150 * MS));
    p.run_until(|_| false, 5 * US);
    p
}

#[test]
fn lane_bonding_that_does_not_complete_within_tbonding_disconnects() {
    // 4.2.2.2: Lane Bonding must complete within tBonding (100 us); otherwise the Port disconnects
    for (dt, expired) in [(100 * US, false), (100 * US + 1, true), (99 * US + 500 * NS, false), (100 * US + 500 * NS, true), (101 * US, true)] {
        let mut p = up_link(1, false);
        let a = &mut p.a;
        let t = a.t_now + 10_000;
        a.test_set("was_bonding", 1);
        a.test_set("bonded", 0);
        a.test_set("t_bond", t);
        a.step(t + dt, &Pins::IDLE);
        assert_eq!(a.log.iter().any(|(_, m)| m.contains("tBonding expired")), expired, "{dt} ps after the start of bonding");
    }
}

#[test]
fn a_tsnos_is_requested_every_interval_from_the_second_unit_of_cl0() {
    // 7.2.1: the Transport Layer's Time Sync Notification: the Port asks for one every `tsnos_every` (defined here, the test configuration) while in CL0 with no CLx flow
    let mut p = up_link(1, false);
    let a = &mut p.a;
    a.cfg.tsnos_every = Some(7 * US);
    a.test_set("tsn_next", 0);
    let t = a.t_now + 1_000;
    a.step(t, &Pins::IDLE);
    assert_eq!(a.test_get("tsn_next"), t + 7 * US, "armed at the first unit");
    assert_eq!(a.test_get("tsn_req"), 0);
    a.step(t + 7 * US - 1, &Pins::IDLE);
    assert_eq!(a.test_get("tsn_req"), 0, "1 ps early");
    a.step(t + 7 * US, &Pins::IDLE);
    assert_eq!(a.test_get("tsn_next"), t + 14 * US, "due at the instant");
}

#[test]
fn a_disconnected_port_that_reconnects_starts_again_at_the_instant_the_low_drive_ends() {
    // 4.1.2 (Disconnect): SBTX is driven low for tDisconnectTx; with `reconnect` the Port then starts Lane Initialization again
    for (dt, back) in [(0u64, true), (1, true), (u64::MAX, false)] {
        let mut p = up_link(1, false);
        let a = &mut p.a;
        a.cfg.reconnect = true;
        a.disconnect();
        let until = a.sb.force_low_until;
        let t = if dt == u64::MAX { until - 1 } else { until + dt };
        a.step(t, &Pins::IDLE);
        assert_eq!(a.reconnects == 1, back, "t = until + {dt}");
    }
}

#[test]
fn the_clx_machine_acts_at_the_instants_of_its_delayed_flows() {
    // the SLOW / crossing defects and the rejection of a crossing request (4.2.1.6.1.2) run on timers of the Port's own step
    use usb4_ll::port::ClxSt;
    // a crossing request answered 1 us late (CROSS_SECONDARY_SLOW): the answer is sent when the instant is reached
    let mut p = up_link(1, false);
    let a = &mut p.a;
    a.cfg.fault = fault::CROSS_SECONDARY_SLOW;
    a.cfg.ll.pm_secondary = true;
    a.clx.st = ClxSt::Req(1);
    a.clx.req_produced = true;
    let t = a.t_now + 5_000;
    a.t_now = t;
    a.test_clx_on_item23(0, &Rx23::Os(Os::Cl1Req));
    let at = a.test_get("clx_cross_slow");
    assert_eq!(at, t + US);
    a.t_now = at - 1;
    a.test_clx_step(&Pins::IDLE);
    assert!(matches!(a.clx.st, ClxSt::Req(1)), "1 ps early");
    a.t_now = at;
    a.test_clx_step(&Pins::IDLE);
    assert!(!matches!(a.clx.st, ClxSt::Req(1)), "at the instant: {:?}", a.clx.st);
    // the rejection ends T_CLX_CROSS_QUIET after the partner's last request (strictly more)
    let mut q = up_link(1, false);
    let a = &mut q.a;
    a.clx.st = ClxSt::NackReq(1);
    a.clx.req_rx_t = a.t_now + 3_000;
    let r = a.clx.req_rx_t;
    a.t_now = r + T_CLX_CROSS_QUIET;
    a.test_clx_step(&Pins::IDLE);
    assert!(matches!(a.clx.st, ClxSt::NackReq(1)), "exactly the quiet time: still rejecting");
    a.t_now = r + T_CLX_CROSS_QUIET + 1;
    a.test_clx_step(&Pins::IDLE);
    assert!(matches!(a.clx.st, ClxSt::Req(1)), "{:?}", a.clx.st);
    // the CL0s exit: SLOS1 goes on until x0s_t, then the TS2 follow
    let mut s = up_link(1, false);
    let a = &mut s.a;
    a.clx.x0s = 5;
    a.clx.x0s_t = a.t_now + 9_000;
    a.t_now = a.clx.x0s_t - 1;
    a.test_clx_step(&Pins::IDLE);
    assert_eq!(a.clx.x0s, 5);
    a.t_now = a.clx.x0s_t;
    a.test_clx_step(&Pins::IDLE);
    assert_eq!((a.clx.x0s, a.clx.x0s_sent), (2, 0));
    // the receiver is enabled at the instant after an exit LFPS
    let mut u = up_link(1, false);
    let a = &mut u.a;
    let s0 = a.t_now + 1_000;
    a.clx.st = ClxSt::Low { kind: 1, tx_off: true, rx_off: true, since: s0, lfps_ok_at: s0 };
    a.lane[0].rx_on = false;
    let mut x = Pins::IDLE;
    x.lane[0] = Word::lfps(true);
    a.t_now = s0 + 10_000;
    a.test_clx_low_tick(&x);
    let mut lo = Pins::IDLE;
    lo.lane[0] = Word::lfps(false);
    a.t_now = s0 + 20_000;
    a.test_clx_low_tick(&lo);
    // the second cycle
    a.t_now = s0 + 30_000;
    a.test_clx_low_tick(&x);
    let at = a.test_clx_rx_enable_at().expect("armed by the second cycle");
    a.t_now = at - 1;
    a.test_clx_step(&Pins::IDLE);
    assert!(!a.lane[0].rx_on, "1 ps early");
    a.t_now = at;
    a.test_clx_step(&Pins::IDLE);
    assert!(a.lane[0].rx_on, "at the instant");
}

// ---- the Gen 4 LFPS handshake of Phase 4 (4.1.2.4 step 4, Table 3-33) and the first CL0 ----------------------------------------------------------------

fn lw(level: bool) -> Word {
    Word::lfps(level)
}

#[test]
fn the_gen_4_lfps_handshake_counts_cycles_by_rising_edges_and_enables_the_receiver_after_the_burst() {
    // 4.1.2.4 step 4: LFPS cycles of the partner are counted; the receiver is enabled tCLxIdleRx-equivalent (130 ns, defined here: plus 20 ns) after the partner's burst ended
    let mut p = g4_port();
    p.lane[0].st = AdapterState::Cld;
    p.test_set("g4_lfps", 0);
    p.test_set("g4_lfps_hold", u64::MAX);
    p.t_now = 1_000;
    for lvl in [false, true, true, false, true, false] {
        p.test_g4_lfps_step(lw(lvl));
    }
    assert_eq!(p.lane[0].lfps_rx_cycles, 2, "two rising edges");
    assert!(p.lane[0].lfps_rx_seen);
    assert_eq!(p.test_get("g4_rx_on_at"), 0, "the burst has not ended");
    p.t_now = 5_000;
    p.test_g4_lfps_step(Word::EI);
    assert_eq!(p.test_get("g4_rx_lfps_end"), 5_000);
    assert_eq!(p.test_get("g4_rx_on_at"), 5_000 + T_CLX_IDLE_RX_MIN + 20 * NS);
    p.t_now = 9_000;
    p.test_g4_lfps_step(Word::EI);
    assert_eq!((p.test_get("g4_rx_lfps_end"), p.test_get("g4_rx_on_at")), (5_000, 5_000 + T_CLX_IDLE_RX_MIN + 20 * NS), "the end of the burst is kept");
    // nothing is armed before any LFPS was seen
    let mut q = g4_port();
    q.test_set("g4_lfps", 0);
    q.test_set("g4_lfps_hold", u64::MAX);
    q.t_now = 100;
    q.test_g4_lfps_step(Word::EI);
    assert_eq!((q.test_get("g4_rx_lfps_end"), q.test_get("g4_rx_on_at")), (0, 0));
}

#[test]
fn the_gen_4_lfps_starts_at_its_hold_instant_stops_16_cycles_after_the_partners_first_and_waits_tpredata() {
    // Table 3-33 / 4.1.2.4: the burst starts when the hold ends, ends after 16 cycles beyond those sent at the partner's first (the G4_SHORT_LFPS defect: 4), at a cycle boundary, then
    // tPreData of electrical idle (100 ns; the G4_PREDATA defect 300 ns) before the Training Sequences
    let mut p = g4_port();
    p.test_set("g4_lfps", 0);
    p.test_set("g4_lfps_hold", 50_000);
    p.t_now = 49_999;
    assert_eq!(p.test_g4_lfps_step(Word::EI).kind, Kind::Ei);
    assert_eq!(p.test_get("g4_lfps"), 0, "1 ps before the hold ends");
    p.t_now = 50_000;
    assert_eq!(p.test_g4_lfps_step(Word::EI).kind, Kind::Lfps);
    assert_eq!(p.test_get("g4_lfps"), 1);
    // ready: the partner's LFPS seen, `need` cycles sent since it was first seen
    for (fault_id, need) in [(0u32, 16u32), (fault::G4_SHORT_LFPS, 4)] {
        for (rx, tx, ready) in [(1u32, need, true), (1, need - 1, false), (0, need + 5, false), (2, need, true)] {
            let mut q = g4_port();
            q.cfg.fault = fault_id;
            q.test_set("g4_lfps", 1);
            q.lane[0].lfps_rx_cycles = rx;
            q.lane[0].lfps_rx_at_detect = 0;
            q.lane[0].lfps_tx_cycles = tx;
            q.lane[0].lfps_ticks = 0;
            q.lane[0].lfps_last = true;
            q.t_now = 70_000;
            q.test_g4_lfps_step(lw(true));
            assert_eq!(q.test_get("g4_lfps") == 2, ready, "fault {fault_id} rx {rx} tx {tx}");
            if ready {
                assert_eq!(q.test_get("g4_lfps_t"), 70_000);
            }
        }
    }
    // the idle before the Training Sequences
    for (fault_id, idle) in [(0u32, 100 * NS), (fault::G4_PREDATA, 300 * NS)] {
        let mut q = g4_port();
        q.cfg.fault = fault_id;
        q.test_set("g4_lfps", 2);
        q.test_set("g4_lfps_t", 1_000_000);
        q.t_now = 1_000_000 + idle - 1;
        assert_eq!(q.test_g4_lfps_step(Word::EI).kind, Kind::Ei);
        assert_eq!(q.test_get("g4_lfps"), 2, "1 ps before tPreData ({fault_id})");
        q.t_now = 1_000_000 + idle;
        q.test_g4_lfps_step(Word::EI);
        assert_eq!(q.test_get("g4_lfps"), 3, "tPreData over ({fault_id})");
        assert!(q.lane[0].tx_on);
    }
}

#[test]
fn the_first_gen_4_cl0_reports_the_hot_plug_and_sets_the_lane_counts_only_without_an_asymmetric_link() {
    // 4.2.1.3.2.2 end of Training / 4.2.2.5: the lanes in use are the Link's lanes unless an asymmetric Link is in force; a DFP reports a hot plug at CL0 (not for a CL0s exit or a recovery)
    for (dfp, rec, c4, hot) in [(true, false, C4St::None, true), (false, false, C4St::None, false), (true, true, C4St::None, false), (true, false, C4St::X0sInit, false), (true, false, C4St::Exiting, true)] {
        let mut p = g4_port();
        p.cfg.dfp = dfp;
        p.test_set("rec_restarted", rec as u64);
        p.c4 = c4;
        p.test_g4_to_cl0(0);
        assert_eq!(p.events.iter().any(|e| matches!(e, LlEvent::HotPlug { lane: 0, upg: false })), hot, "dfp {dfp} rec {rec} {c4:?}");
        assert_eq!(p.lane[0].st, AdapterState::Cl0);
    }
    for (asym, set) in [(0u8, true), (1, false), (2, false)] {
        let mut p = g4_port();
        p.asym = asym;
        p.test_set("ntx", 7);
        p.test_set("nrx", 7);
        p.test_g4_to_cl0(0);
        assert_eq!(p.test_get("ntx"), 7, "only the last lane sets the counts");
        p.test_g4_to_cl0(1);
        assert_eq!(p.test_get("ntx") == 2 && p.test_get("nrx") == 2, set, "asym {asym}");
    }
}

#[test]
fn the_gen_4_receivers_come_on_at_the_instant_after_an_lfps_burst_and_in_a_cl0s_exit_response_only_those_of_the_mask() {
    // 4.2.1.6.5.1.2 / 4.1.2.4: the receivers of the lanes are enabled when the idle after the partner's LFPS has passed; the CL0s exit responder enables the lanes of its mask only
    let cases: [(C4St, u8, [bool; 3]); 3] = [(C4St::None, 0, [true, true, false]), (C4St::X0sResp, 0b101, [true, false, true]), (C4St::X0sResp, 0b010, [false, true, false])];
    for (c4, mask, want) in cases {
        for (dt, on) in [(-1i64, false), (0, true)] {
            let mut p = g4_port();
            for l in 0..3 {
                p.lane[l].st = AdapterState::Cl0;
                p.lane[l].rx_on = false;
            }
            p.c4 = c4;
            p.x0s.rmask = mask;
            p.test_set("g4_rx_on_at", 50_000);
            p.t_now = (50_000 + dt) as u64;
            p.test_step_lane4(0, Word::EI);
            let got = [p.lane[0].rx_on, p.lane[1].rx_on, p.lane[2].rx_on];
            assert_eq!(got, if on { want } else { [false; 3] }, "{c4:?} mask {mask:#b} dt {dt}");
            assert_eq!(p.test_get("g4_rx_on_at") == 0, on);
        }
    }
}

#[test]
fn the_cl0s_exit_responder_watches_the_lfps_on_the_lowest_lane_of_its_mask_and_the_initiator_drives_its_own() {
    // 4.2.1.6.5.1.2: the responder looks for the end of the partner's LFPS on one lane (the lowest of the lanes it restarts); the initiator sends its LFPS / Training Sequences
    for (mask, lane, watched) in [(0b100u8, 2usize, true), (0b100, 0, false), (0b010, 1, true), (0b010, 2, false), (0, 0, true)] {
        let mut p = g4_port();
        for l in 0..3 {
            p.lane[l].st = AdapterState::Cl0;
            p.lane[l].rx_on = false;
        }
        p.c4 = C4St::X0sResp;
        p.x0s.st = 11;
        p.x0s.rmask = mask;
        p.x0s.lfps_last_t = 0;
        p.t_now = 100 * US;
        p.test_step_lane4(lane, Word::EI);
        assert_eq!(p.x0s.st == 12, watched, "mask {mask:#b} lane {lane}");
    }
    // the initiator: lane 1 of the mask sends its own words
    let mut q = g4_port();
    for l in 0..3 {
        q.lane[l].st = AdapterState::Cl0;
        q.lane[l].tx_on = true;
    }
    q.c4 = C4St::X0sInit;
    q.x0s.st = 1;
    q.x0s.mask = 0b11;
    q.t_now = 1_000;
    let w = q.test_step_lane4(0, Word::EI);
    let mut r = g4_port();
    for l in 0..3 {
        r.lane[l].st = AdapterState::Cl0;
        r.lane[l].tx_on = true;
    }
    r.c4 = C4St::None;
    r.t_now = 1_000;
    let v = r.test_step_lane4(0, Word::EI);
    assert_eq!(w.kind, Kind::Lfps, "the initiator sends LFPS");
    assert_ne!(v.kind, Kind::Lfps);
}

// ---- the Gen 4 transmit block of CL0, the compliance pattern word, RS-FEC symbol index --------------------------------------------------------------

fn cl0_lane_port(st: AdapterState, tx_on: bool, ntx: usize) -> Port {
    let mut p = g4_port();
    for l in 0..3 {
        p.lane[l].st = AdapterState::Training;
    }
    for l in 0..2 {
        p.lane[l].st = st;
        p.lane[l].tx_on = tx_on;
    }
    p.test_set("ntx", ntx as u64);
    p
}

#[test]
fn a_gen_4_lane_in_cl0_builds_the_block_only_in_cl0_or_cl0s_with_the_transmitter_on_and_lane_0_or_a_single_transmitter() {
    // 4.2.1.3.2.2 / 4.3.2.6.4: the Logical Layer builds the RS-FEC block of the Link on Lane 0 (a Single-Lane Link's transmitter alone); a lane that is off or not in CL0 / CL0s builds none
    for (st, tx_on, ntx, l, built) in [
        (AdapterState::Cl0, true, 2usize, 0usize, true),
        (AdapterState::Cl0s, true, 2, 0, true),
        (AdapterState::Cld, true, 2, 0, false),
        (AdapterState::Cl0, false, 2, 0, false),
        (AdapterState::Cl0, true, 2, 1, false),
        (AdapterState::Cl0, true, 1, 1, true),
    ] {
        let mut p = cl0_lane_port(st, tx_on, ntx);
        p.t_now = 1_000_000;
        p.test_refill4(l);
        assert_eq!(!p.lane[l].tx4.q.is_empty() || !p.lane[0].tx4.q.is_empty(), built, "{st:?} tx_on {tx_on} ntx {ntx} lane {l}");
    }
}

#[test]
fn a_cl0s_exit_block_follows_the_de_skew_block_and_waits_for_its_instant() {
    // 4.2.1.6.5.1.2: the CL0s_EXIT Ordered Sets are sent in a block after the De-skew Block, at the instant the exit flow set (`>=`)
    for (sent, dt, taken) in [(true, 0i64, true), (true, -1, false), (false, 5, false), (false, 0, false)] {
        let mut p = cl0_lane_port(AdapterState::Cl0, true, 2);
        p.lane[0].deskew_sent = sent;
        p.lane[1].deskew_sent = sent;
        p.test_set("x0s_os", 2);
        p.test_set("x0s_os_from", 50_000);
        p.t_now = (50_000 + dt) as u64;
        p.test_refill4(0);
        assert_eq!(p.test_get("x0s_os") == 0, taken, "deskew_sent {sent} dt {dt}");
    }
}

#[test]
fn the_compliance_pattern_word_is_a_gen_4_set_at_gen_4_and_a_gen_2_3_unit_otherwise() {
    // 4.1.2.5 Table 4-29 / compliance (SET_TX_COMPLIANCE): the pattern generator drives Gen 4 Sets at Gen 4 and 128-bit units at Gen 2 / Gen 3
    for gn in [Gen::G3, Gen::G4] {
        let mut p = if gn == Gen::G4 { g4_port() } else { lane_port(Gen::G3, AdapterState::Cl0, 0) };
        p.gn = gn;
        p.lane[0].comp = Some(usb4_ll::comp::PatGen::new(usb4_ll::comp::Pat::Prbs11, 0));
        let mut reference = usb4_ll::comp::PatGen::new(usb4_ll::comp::Pat::Prbs11, 0);
        let want = if gn == Gen::G4 { usb4_ll::gen4::pack_set(&reference.set4()) as u128 } else { reference.unit23() };
        let w = if gn == Gen::G4 { p.test_step_lane4(0, Word::EI) } else { p.test_step_lane23(0, Word::EI) };
        assert_eq!((w.kind, w.d), (Kind::Raw, want), "{gn:?}");
    }
}

#[test]
fn the_tsnos_inside_an_rs_fec_block_is_stamped_with_the_position_of_its_symbol() {
    // 7.2.1: with RS-FEC the 12 Symbols of a block arrive together as 25 units; the Time Stamp Point of a TSNOS is the start of its Symbol: 2 units per Symbol before it
    let tick = TICK_G23_PS;
    let mut tx = usb4_ll::lane::LaneTx23::new(Gen::G3);
    tx.start_fec();
    for k in 0..12 {
        if k == 5 {
            tx.os(Os::Tsnos);
        } else {
            tx.data_sym(&[k as u8; 16]);
        }
    }
    let words: Vec<Word> = tx.q.drain(..).collect();
    assert_eq!(words.len(), 1 + 25, "START_RS_FEC and a block");
    let mut p = lane_port(Gen::G3, AdapterState::Cl0, 0);
    p.dec.en = [true, false];
    p.rsfec = true;
    p.lane[0].rx_on = true;
    p.lane[0].tx_on = false;
    let t0 = 1_000_000u64;
    let mut last = 0;
    for (i, w) in words.iter().enumerate() {
        last = t0 + i as u64 * tick;
        p.t_now = last;
        p.test_step_lane23(0, *w);
    }
    assert_eq!(p.tsn_rx, 1, "one TSNOS decoded");
    let ev = p.tsn_ev.last().unwrap();
    assert_eq!(ev.first_bit_ps, last - 24 * tick + 2 * 5 * tick);
}
