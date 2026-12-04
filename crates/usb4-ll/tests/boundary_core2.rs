// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::field_reassign_with_default, clippy::needless_range_loop, clippy::type_complexity, clippy::manual_range_contains)]
//! The sideband / Lane Initialization / lane-state decisions of `port.rs` at their exact inputs, on a Port whose state is set from outside through the `test_*` hooks (`#[doc(hidden)]`
//! wrappers and accessors that no model code calls). Written for the survivors of `tools/usb4-ll/mutate_port.py` on `port.rs` (docs/ref/usb4-ll/mutation-report.md); every test names the
//! clause it pins, or says "defined here".
mod common;
use common::Pair;
use usb4_ll::enc23::Os;
use usb4_ll::lane::Rx23;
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

#[allow(dead_code)]
fn keep(_: Rx23, _: Os) {}
