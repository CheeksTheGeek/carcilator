// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Runtime Link Testing using Parity (UCIe 4.0 3.9, registers 9.5.3.9 .. 9.5.3.13): parity bytes every 256 * 256 * N bytes (64 * N parity bytes, byte X bit 0 = the XOR of the data
//! bytes X, X + 64N, ...), {ParityFeature.Req / Ack / Nak} while the Adapter LSMs are in Retrain / L1 (the requester does not ask for the RDI to leave the state before the response, a
//! Nak sets bit 9 of the Error and Link Testing Control), the counts start at 0 at every Active entry, the Parity Log and bit 4 of the Correctable Error Status. Rules UC-RL1 .. UC-RL3.

mod common;
use common::*;
use ucie::d2d::{Adapter, RltFlt};
use ucie::rlt::{self, Rx, Tx};

// ---- the byte-level rules: parity values, the interval, the log ------------------------------------------------------------------

fn data_byte(i: u64) -> u8 {
    (i.wrapping_mul(2654435761) >> 7) as u8
}

#[test]
fn the_parity_bytes_follow_the_formula_for_every_n() {
    for n in [1u32, 2, 4] {
        let mut tx = Tx::new(n);
        let total = rlt::DATA_PER_N * u64::from(n);
        let mut want = vec![false; 64 * n as usize];
        for i in 0..total {
            let b = data_byte(i);
            want[(i % (64 * u64::from(n))) as usize] ^= b & 1 == 1;
            tx.data(&[b]);
        }
        assert!(tx.due(), "N={n}: due after exactly 256 * 256 * N bytes");
        let mut got = Vec::new();
        while let Some(c) = tx.parity(16) {
            got.extend(c);
            if !tx.due() {
                break;
            }
        }
        assert_eq!(got.len(), 64 * n as usize, "N={n}: 64 * N parity bytes");
        for (x, b) in got.iter().enumerate() {
            assert_eq!(*b, u8::from(want[x]), "N={n} byte {x}: only bit 0 carries parity, the other seven bits are zero");
        }
        assert_eq!((tx.count(), tx.inserts), (0, 1), "the count restarts after the insert");
    }
}

#[test]
fn the_interval_is_exact_one_byte_less_is_not_due() {
    let mut tx = Tx::new(1);
    tx.data(&vec![0u8; (rlt::DATA_PER_N - 1) as usize]);
    assert!(!tx.due() && tx.parity(16).is_none());
    tx.data(&[0]);
    assert!(tx.due());
}

#[test]
fn the_receiver_checks_what_the_transmitter_inserts_and_logs_the_byte_modulo_the_lanes() {
    for (n, cb) in [(1u32, 16usize), (2, 8), (4, 32), (1, 64)] {
        let mut tx = Tx::new(n);
        let mut rx = Rx::new(n);
        let total = rlt::DATA_PER_N * u64::from(n);
        let mut i = 0;
        while i < total {
            let c: Vec<u8> = (0..cb as u64).map(|k| data_byte(i + k)).collect();
            tx.data(&c);
            assert!(rx.chunk(&c, cb), "data chunks are handed on");
            i += cb as u64;
        }
        // the insert, with the parity byte 18 wrong (a x16 Link: bit 2 of the log, 9.5.3.10)
        let mut k = 0;
        while let Some(mut c) = tx.parity(cb) {
            if (k..k + cb).contains(&18) {
                c[18 - k] ^= 1;
            }
            assert!(!rx.chunk(&c, cb), "a parity chunk is not data");
            k += cb;
            if !tx.due() {
                break;
            }
        }
        assert_eq!((rx.inserts, rx.errors), (1, 1), "N={n} cb={cb}");
        assert_eq!(rx.log, 1u64 << (18 % cb), "N={n} cb={cb}: byte 18 sets bit 18 modulo the lanes");
    }
}

#[test]
fn n_is_decoded_from_the_control_register() {
    assert_eq!([0u32, 1, 2, 3, 7].map(|e| rlt::n_of(e << 6)), [Some(1), Some(2), Some(4), None, None]);
}

// ---- two Adapters, the negotiation in the Retrain, the second batch with parity ------------------------------------------------------------

const BOTH: u32 = 0x30; // Tx and Rx Enable, N = 1 (the "debug" value: 256 flits per insert)

#[test]
fn both_directions_negotiate_in_the_retrain_and_insert_parity_from_the_next_active_period() {
    let (a, b) = pair(BOTH, BOTH, 700);
    let o = run_with(a, b, (BOTH, BOTH), false);
    assert!(o.ids.is_empty(), "{:?}\n{}", o.ids, o.text);
    let (a, b) = (o.l.ada.as_ref().unwrap(), o.l.adb.as_ref().unwrap());
    assert_eq!((a.cnt.payload_rx_ok, b.cnt.payload_rx_ok), (800, 800), "the second batch ran over the Link with parity");
    // 700 flits of 256B = 179200 bytes, plus the Nop / Ack flits: two inserts of N = 1 (65536 bytes) at least, in each direction
    assert!(a.cnt.rlt_ins >= 2 && b.cnt.rlt_ins >= 2, "inserts sent {} / {}", a.cnt.rlt_ins, b.cnt.rlt_ins);
    assert_eq!((a.cnt.rlt_chk, b.cnt.rlt_chk), (b.cnt.rlt_ins, a.cnt.rlt_ins), "every insert was checked by the partner");
    assert_eq!((a.cnt.rlt_err, b.cnt.rlt_err), (0, 0));
    assert_eq!((a.cnt.rlt_req, b.cnt.rlt_req, a.cnt.rlt_ack_tx, b.cnt.rlt_ack_tx, a.cnt.rlt_nak_tx, b.cnt.rlt_nak_tx), (1, 1, 1, 1, 0, 0));
}

#[test]
fn one_direction_only_when_only_one_transmitter_and_its_receiver_are_enabled() {
    // A transmits, B receives; B's transmitter and A's receiver are off
    let (a, b) = pair(0x10, 0x20, 700);
    let o = run_with(a, b, (0x10, 0x20), false);
    assert!(o.ids.is_empty(), "{:?}\n{}", o.ids, o.text);
    let (a, b) = (o.l.ada.as_ref().unwrap(), o.l.adb.as_ref().unwrap());
    assert!(a.cnt.rlt_ins >= 2 && b.cnt.rlt_ins == 0 && b.cnt.rlt_chk == a.cnt.rlt_ins && a.cnt.rlt_chk == 0, "A inserts {} B inserts {}", a.cnt.rlt_ins, b.cnt.rlt_ins);
    assert_eq!((a.cnt.rlt_req, b.cnt.rlt_req, b.cnt.rlt_ack_tx, a.cnt.rlt_ack_tx), (1, 0, 1, 0));
}

#[test]
fn a_receiver_that_is_not_enabled_answers_nak_and_the_requester_logs_it() {
    // A asks to transmit, B has neither enable bit: Nak, no insertion, bit 9 of A's Error and Link Testing Control
    let (a, b) = pair(0x10, 0x00, 400);
    let o = run_with(a, b, (0x10, 0x00), true);
    assert!(o.ids.is_empty(), "{:?}\n{}", o.ids, o.text);
    let (a, b) = (o.l.ada.as_ref().unwrap(), o.l.adb.as_ref().unwrap());
    assert_eq!((b.cnt.rlt_nak_tx, a.cnt.rlt_nak_rx, a.cnt.rlt_ins, b.cnt.rlt_chk), (1, 1, 0, 0));
    assert_eq!(a.regs.read(1, 0x30) >> 9 & 1, 1, "Parity Feature Nak received");
    assert_eq!(b.regs.read(1, 0x30) >> 9 & 1, 0);
    assert_eq!((a.cnt.payload_rx_ok, b.cnt.payload_rx_ok), (500, 500));
}

#[test]
fn nothing_is_negotiated_without_a_retrain_the_enables_take_effect_after_it() {
    // both enabled but no plan: the Link never goes through Retrain, no message, no insert
    let (a, b) = (Adapter::new(300).with_rlt(BOTH), Adapter::new(300).with_rlt(BOTH));
    let o = run_with(a, b, (BOTH, BOTH), false);
    assert!(o.ids.is_empty(), "{:?}\n{}", o.ids, o.text);
    let (a, b) = (o.l.ada.as_ref().unwrap(), o.l.adb.as_ref().unwrap());
    assert_eq!((a.cnt.rlt_req, b.cnt.rlt_req, a.cnt.rlt_ins, b.cnt.rlt_ins), (0, 0, 0, 0));
}

// ---- UC-RL1 .. UC-RL3 and the defect runs ------------------------------------------------------------------------------------------------

#[test]
fn a_requester_that_leaves_retrain_before_the_response_is_rl2_alone() {
    let (mut a, mut b) = pair(BOTH, BOTH, 300);
    a.flt_rlt = Some(RltFlt::EarlyExit);
    b.flt_rlt = Some(RltFlt::Mute);
    let o = run_with(a, b, (BOTH, BOTH), false);
    assert_eq!(o.ids, vec!["UC-RL2"], "{}", o.text);
}

#[test]
fn a_wrong_parity_byte_nobody_declared_is_rl1_alone_the_receiver_logs_it() {
    let (mut a, b) = pair(BOTH, BOTH, 700);
    a.flt_rlt = Some(RltFlt::BadByte);
    let o = run_with(a, b, (BOTH, BOTH), true);
    assert_eq!(o.ids, vec!["UC-RL1"], "{}", o.text);
    let b = o.l.adb.as_ref().unwrap();
    assert_eq!(b.cnt.rlt_err, 1);
    // the byte 0 of the insert (bit 0 of the Parity Log), and bit 4 of the Correctable Error Status
    assert_eq!(b.regs.read(1, 0x34), 1);
    assert_eq!(b.regs.read(1, 0x1c) >> 4 & 1, 1);
}

#[test]
fn a_wrong_parity_byte_that_is_a_declared_test_is_logged_and_nothing_else() {
    let (mut a, b) = pair(BOTH, BOTH, 700);
    a.rlt_inject_bad = true;
    let o = run_with(a, b, (BOTH, BOTH), true);
    assert!(o.ids.is_empty(), "{:?}\n{}", o.ids, o.text);
    let b = o.l.adb.as_ref().unwrap();
    assert_eq!((b.cnt.rlt_err, b.regs.read(1, 0x34), b.regs.read(1, 0x1c) >> 4 & 1), (1, 1, 1));
}

#[test]
fn a_receiver_that_does_not_log_the_parity_error_is_rl3_alone() {
    let (mut a, mut b) = pair(BOTH, BOTH, 700);
    a.rlt_inject_bad = true;
    b.flt_rlt = Some(RltFlt::NoLog);
    let o = run_with(a, b, (BOTH, BOTH), true);
    assert_eq!(o.ids, vec!["UC-RL3"], "{}", o.text);
}

#[test]
fn a_requester_that_does_not_show_the_nak_is_rl3_alone() {
    let (mut a, b) = pair(0x10, 0x00, 400);
    a.flt_rlt = Some(RltFlt::NoNakBit);
    let o = run_with(a, b, (0x10, 0x00), true);
    assert_eq!(o.ids, vec!["UC-RL3"], "{}", o.text);
}

// ---- the order Req -> response -> RDI Active request, at its limit (synthetic timeline) -------------------------------------------------------

fn order(rsp_first: bool) -> Vec<&'static str> {
    use ucie::pins::Level;
    use ucie::{msg, sb};
    let ad = |name: &str| {
        let m = msg::by_name(name);
        sb::msg_hdr(sb::SRC_ADAPTER, sb::DST_REMOTE | 1, m.code, m.sub, 0, None)
    };
    let act = {
        let m = msg::by_name("LinkMgmt.RDI.Req.Active");
        sb::msg_hdr(sb::SRC_PHY, sb::DST_REMOTE | 2, m.code, m.sub, 0, None)
    };
    let mut s = Syn::new();
    s.state(5, 0, ucie::seq_table::S_PHYRETRAIN, true);
    s.state(5, 1, ucie::seq_table::S_PHYRETRAIN, true);
    s.tweak(|_, _, d| d.trk = Level::Lo);
    // module 0 asks (word at 100), module 1 answers (word at 1100, its end is the response), module 0 asks to leave the state with a word that ends after / before the answer
    s.word(100, 0, ad("ParityFeature.Req"), 32);
    s.word(1100, 1, ad("ParityFeature.Ack"), 32);
    s.word(if rsp_first { 2300 } else { 1000 }, 0, act, 32);
    s.run(6000)
}

#[test]
fn a_request_to_leave_after_the_response_is_legal_before_it_is_rl2() {
    assert!(!order(true).contains(&"UC-RL2"), "{:?}", order(true));
    assert!(order(false).contains(&"UC-RL2"), "{:?}", order(false));
}


// ---- UC-RL1 at the checker: the insert is exactly where the interval ends, a late or missing one is reported once -------------------------------------

fn chunks_of(tx: &mut Tx, bytes: u64, cb: usize, seed: u64) -> Vec<Vec<u8>> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < bytes {
        let c: Vec<u8> = (0..cb as u64).map(|k| data_byte(seed + i + k) | 0x04).collect();
        tx.data(&c);
        v.push(c);
        i += cb as u64;
    }
    v
}

fn parity_chunks(tx: &mut Tx, cb: usize) -> Vec<Vec<u8>> {
    let mut v = Vec::new();
    while let Some(c) = tx.parity(cb) {
        v.push(c);
        if !tx.due() {
            break;
        }
    }
    v
}

#[test]
fn the_checker_takes_the_insert_out_exactly_at_the_end_of_the_interval() {
    let mut c = ucie::chk::Checker::new(ucie::pins::Geometry::STD16, common::MS);
    c.assume_rlt(0, 1);
    let mut model = Tx::new(1);
    let data = chunks_of(&mut model, rlt::DATA_PER_N, 16, 0);
    let ins = parity_chunks(&mut model, 16);
    assert_eq!(ins.len(), 4, "64 parity bytes are 4 chunks of 16");
    let mut handed = 0;
    for d in &data {
        assert_eq!(&c.feed_rlt_chunk(0, d), d, "data stays data");
        handed += 1;
    }
    assert_eq!(handed, 4096);
    for p in &ins {
        assert!(c.feed_rlt_chunk(0, p).is_empty(), "parity is taken out");
    }
    // the next interval starts at 0 again
    let more = chunks_of(&mut model, 64, 16, 7);
    for d in &more {
        assert_eq!(&c.feed_rlt_chunk(0, d), d);
    }
    assert!(c.rule_ids().is_empty(), "{:?}", c.rule_ids());
}

#[test]
fn one_wrong_parity_byte_is_rl1_alone() {
    for bad in [0usize, 17, 63] {
        let mut c = ucie::chk::Checker::new(ucie::pins::Geometry::STD16, common::MS);
        c.assume_rlt(0, 1);
        let mut model = Tx::new(1);
        for d in chunks_of(&mut model, rlt::DATA_PER_N, 16, 3) {
            c.feed_rlt_chunk(0, &d);
        }
        for (k, mut p) in parity_chunks(&mut model, 16).into_iter().enumerate() {
            if (k * 16..k * 16 + 16).contains(&bad) {
                p[bad - k * 16] ^= 1;
            }
            c.feed_rlt_chunk(0, &p);
        }
        assert_eq!(c.rule_ids(), vec!["UC-RL1"], "parity byte {bad}");
    }
}

#[test]
fn a_bit_other_than_bit_0_in_a_parity_byte_is_rl1_too() {
    let mut c = ucie::chk::Checker::new(ucie::pins::Geometry::STD16, common::MS);
    c.assume_rlt(0, 1);
    let mut model = Tx::new(1);
    for d in chunks_of(&mut model, rlt::DATA_PER_N, 16, 3) {
        c.feed_rlt_chunk(0, &d);
    }
    let mut ps = parity_chunks(&mut model, 16);
    ps[1][5] |= 0x02;
    for p in &ps {
        c.feed_rlt_chunk(0, p);
    }
    assert_eq!(c.rule_ids(), vec!["UC-RL1"]);
}

#[test]
fn a_late_or_missing_insert_is_rl1_once_and_the_stream_stays_data() {
    let mut c = ucie::chk::Checker::new(ucie::pins::Geometry::STD16, common::MS);
    c.assume_rlt(0, 1);
    let mut model = Tx::new(1);
    for d in chunks_of(&mut model, rlt::DATA_PER_N, 16, 3) {
        c.feed_rlt_chunk(0, &d);
    }
    // three data chunks go out where the insert was due: one report, they are data
    for d in chunks_of(&mut model, 48, 16, 9000) {
        assert_eq!(c.feed_rlt_chunk(0, &d), d, "late data is data");
    }
    assert_eq!(c.rule_ids(), vec!["UC-RL1"]);
    // the insert, late, covers the late data as well: nothing more is reported
    for p in parity_chunks(&mut model, 16) {
        assert!(c.feed_rlt_chunk(0, &p).is_empty());
    }
    assert_eq!(c.rule_ids(), vec!["UC-RL1"], "reported once");
}

#[test]
fn an_early_insert_cannot_be_told_from_data_and_is_a_framing_matter() {
    // the chunk of parity bytes that arrives one chunk too early (bytes 0 / 1) is data to the checker; the flit framing rules (UC-AD1 ...) see the damage, UC-RL1 does not claim it
    let mut c = ucie::chk::Checker::new(ucie::pins::Geometry::STD16, common::MS);
    c.assume_rlt(0, 1);
    let mut model = Tx::new(1);
    for d in chunks_of(&mut model, rlt::DATA_PER_N - 16, 16, 3) {
        c.feed_rlt_chunk(0, &d);
    }
    let early = vec![1u8, 0, 1, 1, 0, 0, 1, 0, 1, 1, 1, 0, 0, 1, 0, 1];
    assert_eq!(c.feed_rlt_chunk(0, &early), early);
    assert!(c.rule_ids().is_empty());
}

// ---- UC-RL2 at its limit, the handshake timeout, and the L1 path -------------------------------------------------------------------------------------

/// First tick at which module 0's {LinkMgmt.RDI.Req.Active} (a word that starts at `t_act`) is no longer reported against its {ParityFeature.Req}.
fn rl2_first_legal() -> (u64, u64) {
    use ucie::pins::Level;
    use ucie::{msg, sb};
    let ad = |name: &str| {
        let m = msg::by_name(name);
        sb::msg_hdr(sb::SRC_ADAPTER, sb::DST_REMOTE | 1, m.code, m.sub, 0, None)
    };
    let act = {
        let m = msg::by_name("LinkMgmt.RDI.Req.Active");
        sb::msg_hdr(sb::SRC_PHY, sb::DST_REMOTE | 2, m.code, m.sub, 0, None)
    };
    let t_ack = 1100u64;
    let run = |t_act: u64| {
        let mut s = Syn::new();
        s.state(5, 0, ucie::seq_table::S_PHYRETRAIN, true);
        s.state(5, 1, ucie::seq_table::S_PHYRETRAIN, true);
        s.tweak(|_, _, d| d.trk = Level::Lo);
        s.word(100, 0, ad("ParityFeature.Req"), 32);
        s.word(t_ack, 1, ad("ParityFeature.Ack"), 32);
        s.word(t_act, 0, act, 32);
        s.run(6000).contains(&"UC-RL2")
    };
    let first = (t_ack - 200..t_ack + 200).find(|t| !run(*t)).expect("a legal start");
    assert!(run(first - 1) && !run(first) && !run(first + 40), "the order is decided by which word ends first: one boundary, nothing after it");
    (first, t_ack)
}

#[test]
fn the_exit_request_is_legal_from_the_tick_its_word_ends_after_the_response_and_not_before() {
    let (first, t_ack) = rl2_first_legal();
    // the response word is decoded when it ends; a request word that ends in the same tick or later (it starts at the same tick or later) is after it
    assert_eq!(first, t_ack + 1, "boundary pinned");
}

#[test]
fn a_mute_partner_makes_the_requester_time_out_after_8_ms_and_log_it() {
    let (mut a, mut b) = pair(0x10, 0x20, 300);
    b.flt_rlt = Some(RltFlt::Mute);
    a.flt_rlt = None;
    let (ca, cb) = cfgs(ucie::pins::Geometry::STD16);
    let mut l = ucie::link::Link::new(ca, cb, false);
    l.ada = Some(a);
    l.adb = Some(b);
    l.a.rdi_req = ucie::phy::RDI_ACTIVE;
    l.b.rdi_req = ucie::phy::RDI_ACTIVE;
    let mut chk = ucie::chk::Checker::new(l.g, common::MS);
    chk.set_rlt_control(0, 0x14);
    chk.set_rlt_control(1, 0x24);
    let (mut t_req, mut t_to) = (None, None);
    for _ in 0..30_000_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        let a = l.ada.as_ref().unwrap();
        if t_req.is_none() && a.cnt.rlt_req >= 1 {
            t_req = Some(l.t);
        }
        if t_to.is_none() && a.cnt.rlt_timeouts >= 1 {
            t_to = Some(l.t);
        }
        if t_to.is_some_and(|t| l.t > t + 3000) {
            break;
        }
    }
    let a = l.ada.as_ref().unwrap();
    let (r, t) = (t_req.expect("a request"), t_to.expect("a timeout"));
    assert!(t - r >= 8 * common::MS && t - r <= 8 * common::MS + 2, "the timeout came {} ticks after the request ({} ticks are 8 ms)", t - r, 8 * common::MS);
    assert_eq!(a.regs.read(1, 0x10) & 1, 1, "Adapter Timeout (9.5.3.2 bit 0)");
    assert_eq!(a.regs.read(1, 0x2c) & 0xf, 1, "Header Log 2 [3:0]: the handshake timed out (3.9: encoding 0001b)");
    assert!(l.a.stats.trainerrors >= 1, "the timeout is a UIE: the Link goes to TRAINERROR");
    assert!(chk.rule_ids().iter().all(|r| *r != "UC-RL1" && *r != "UC-RL2" && *r != "UC-RL3"), "{:?}\n{}", chk.rule_ids(), chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n"));
}

#[test]
fn the_negotiation_runs_in_l1_too_and_the_requester_holds_the_l1_exit() {
    use ucie::phy::RDI_L1;
    // both dies enable Tx and Rx; one L1 round (the Link goes through L1 and back through a Retrain of the exit); the batch after it is 300 flits = 76800 bytes: an insert in each direction
    let mut a = Adapter::new(300).with_rlt(BOTH);
    let mut b = Adapter::new(300).with_rlt(BOTH);
    a.pm_plan = vec![RDI_L1];
    b.pm_plan = vec![RDI_L1];
    let o = run_with(a, b, (BOTH, BOTH), false);
    assert!(o.ids.is_empty(), "{:?}\n{}", o.ids, o.text);
    let (a, b) = (o.l.ada.as_ref().unwrap(), o.l.adb.as_ref().unwrap());
    assert_eq!((a.cnt.rlt_req, b.cnt.rlt_req, a.cnt.rlt_ack_tx, b.cnt.rlt_ack_tx), (1, 1, 1, 1), "one negotiation, in L1");
    assert!(a.cnt.rlt_ins >= 1 && b.cnt.rlt_ins >= 1 && a.cnt.rlt_chk == b.cnt.rlt_ins && b.cnt.rlt_chk == a.cnt.rlt_ins, "{} {} / {} {}", a.cnt.rlt_ins, a.cnt.rlt_chk, b.cnt.rlt_ins, b.cnt.rlt_chk);
}

#[test]
fn an_exit_from_l1_without_waiting_for_the_response_is_rl2_alone() {
    use ucie::phy::RDI_L1;
    let mut a = Adapter::new(100).with_rlt(BOTH);
    let mut b = Adapter::new(100).with_rlt(BOTH);
    a.pm_plan = vec![RDI_L1];
    b.pm_plan = vec![RDI_L1];
    a.flt_rlt = Some(RltFlt::EarlyExit);
    b.flt_rlt = Some(RltFlt::Mute);
    let o = run_with(a, b, (BOTH, BOTH), false);
    assert_eq!(o.ids, vec!["UC-RL2"], "{}", o.text);
}
