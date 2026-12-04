// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::field_reassign_with_default, clippy::needless_range_loop, clippy::type_complexity, clippy::manual_range_contains)]
//! The sideband / Lane Initialization / lane-state decisions of `port.rs` at their exact inputs, on a Port whose state is set from outside through the `test_*` hooks (`#[doc(hidden)]`
//! wrappers and accessors that no model code calls). Written for the survivors of `tools/usb4-ll/mutate_port.py` on `port.rs` (docs/ref/usb4-ll/mutation-report.md); every test names the
//! clause it pins, or says "defined here".
mod common;
use common::Pair;
use usb4_ll::enc23::Os;
use usb4_ll::gen4::TsKind;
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
        assert_eq!(g4_sub(0, &both(1), 16, 2, [false; 2]), (if go { 0 } else { 0 }, if go { 2 } else { 1 }), "ind sub 0 via TS1");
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
