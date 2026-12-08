// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! LK rules (link layer and retry): negative, at-limit and picosecond-exact tests. The retry rules are driven twice: through the real link ends with an injected fault
//! (`Quirks`, packet hooks) and through hand-fed beats at exact picoseconds for the limits.
mod common;
use common::*;
use hmc::chk::{C2H, H2C};
use hmc::cmd::{self, Kind};
use hmc::link::Stage;
use hmc::pkt::{Packet, Rev};

const RUN: u64 = 6000;

fn is_saved_request(p: &Packet) -> bool {
    cmd::by_code(p.cmd()).is_some_and(|c| c.kind == Kind::Request)
}

fn is_response(p: &Packet) -> bool {
    cmd::by_code(p.cmd()).is_some_and(|c| c.kind == Kind::Response)
}

fn first(stage: Stage, pred: fn(&Packet) -> bool, mut f: impl FnMut(&mut Packet) + Send + 'static) -> hmc::link::PacketHook {
    let mut done = false;
    Box::new(move |p, st| {
        if st == stage && !done && pred(p) {
            done = true;
            f(p);
        }
    })
}

// ---------------------------------------------------------------- LK1
#[test]
fn lk1_negative_a_sequence_number_is_skipped() {
    let s = run_with(Rev::V2_1, 100, RUN, |s| s.host.link.hook = Some(first(Stage::Pre, is_saved_request, |p| p.set_seq(p.seq() ^ 2))));
    assert_eq!(s.ids(), ["HMC-LK1"], "{}", s.dump());
    let t = s.packets(H2C).iter().find(|(_, _, p)| is_saved_request(p)).map(|x| x.1).unwrap();
    assert_eq!(s.chk.violations[0].t, t);
}

#[test]
fn lk1_at_limit_the_counter_wraps_from_7_to_0_and_starts_at_1() {
    let s = run_with(Rev::V2_1, 100, RUN, |_| {});
    assert!(s.ids().is_empty(), "{}", s.dump());
    let h = s.packets(H2C);
    let seqs: Vec<u8> = h.iter().filter(|(_, _, p)| p.cmd() != cmd::PRET && p.cmd() != cmd::IRTRY).map(|(_, _, p)| p.seq()).collect();
    assert_eq!(seqs[0], 1, "the first packet after reset carries 1");
    assert!(seqs.windows(2).any(|w| w[0] == 7 && w[1] == 0), "the wrap 7 -> 0 occurred");
}

// ---------------------------------------------------------------- LK2
#[test]
fn lk2_negative_the_forward_retry_pointer_is_off() {
    let s = run_with(Rev::V2_1, 100, RUN, |s| s.cube.link.hook = Some(first(Stage::Pre, is_response, |p| p.set_frp(p.frp() + 1))));
    assert_eq!(s.ids(), ["HMC-LK2"], "{}", s.dump());
    let t = s.packets(C2H).iter().find(|(_, _, p)| is_response(p)).map(|x| x.1).unwrap();
    assert_eq!(s.chk.violations[0].t, t);
}

#[test]
fn lk2_at_limit_the_pointer_wraps_at_512_flits() {
    let s = run_with(Rev::V2_1, 200, RUN, |_| {});
    assert!(s.ids().is_empty(), "{}", s.dump());
    let c = s.packets(H2C);
    assert!(c.windows(2).any(|w| w[0].2.frp() > 400 && w[1].2.frp() < 100 && w[1].2.cmd() != cmd::PRET), "FRP wrapped at 512");
}

// ---------------------------------------------------------------- LK3
#[test]
fn lk3_negative_a_return_retry_pointer_the_other_end_never_sent() {
    let s = run_with(Rev::V2_1, 100, RUN, |s| s.cube.link.hook = Some(first(Stage::Pre, |p| is_response(p) && p.rrp() > 20, |p| p.set_rrp((p.rrp() + 255) & 0x1FF))));
    assert_eq!(s.ids(), ["HMC-LK3"], "{}", s.dump());
}

#[test]
fn lk3_negative_the_pointer_goes_back() {
    // the host returns an older pointer than before
    let s = run_with(Rev::V2_1, 100, RUN, |s| {
        let mut seen = 0;
        s.host.link.hook = Some(Box::new(move |p, st| {
            if st == Stage::Pre && cmd::by_code(p.cmd()).is_some_and(|c| c.kind != Kind::Flow || p.cmd() == cmd::TRET) {
                seen += 1;
                if seen == 12 {
                    p.set_rrp(p.rrp().saturating_sub(40).max(1));
                }
            }
        }));
    });
    assert!(s.ids().contains(&"HMC-LK3"), "{}", s.dump());
    assert!(s.ids().iter().all(|i| *i == "HMC-LK3"), "{}", s.dump());
}

#[test]
fn lk3_at_limit_zero_until_the_first_pointer_arrived() {
    let s = run_with(Rev::V2_1, 100, RUN, |_| {});
    assert!(s.ids().is_empty());
    let first_c = s.packets(C2H)[0].2.clone();
    assert_eq!((first_c.cmd(), first_c.rrp()), (cmd::TRET, 0));
}

// ---------------------------------------------------------------- LK4
#[test]
fn lk4_negative_short_and_long_irtry_streams() {
    for n in [5u32, 7, 4] {
        let mut s = Sim::new(Rev::V2_1, 3, 100);
        s.train();
        s.cube.link.cfg.irtry_tx = n;
        s.flip[H2C] = Some((s.c + 150, 1 << 90));
        s.run_to_violation(RUN, 100);
        assert_eq!(s.ids(), ["HMC-LK4"], "n={n}: {}", s.dump());
    }
}

#[test]
fn lk4_negative_a_stream_below_the_receive_threshold_is_also_no_retry() {
    // two IRTRY packets are less than the receiver's threshold (3): the receiver does not act, so the master's missing answer (LK8) follows by physics
    let mut s = Sim::new(Rev::V2_1, 3, 100);
    s.train();
    s.cube.link.cfg.irtry_tx = 2;
    s.flip[H2C] = Some((s.c + 150, 1 << 90));
    s.run_to_violation(RUN, 100);
    assert!(s.ids().contains(&"HMC-LK4") && s.ids().iter().all(|i| *i == "HMC-LK4" || *i == "HMC-LK8"), "{}", s.dump());
    assert_eq!(s.chk.violations[0].rule.id(), "HMC-LK4");
}

#[test]
fn lk4_at_limit_the_smallest_stream_the_receiver_acts_on_is_legal() {
    // the receive threshold is 3: three IRTRY packets are enough
    let mut s = Sim::new(Rev::V2_1, 3, 100);
    s.chk.cfg.irtry_tx = [3, 3];
    s.train();
    s.cube.link.cfg.irtry_tx = 3;
    s.host.link.cfg.irtry_tx = 3;
    s.flip[H2C] = Some((s.c + 150, 1 << 90));
    s.flip[C2H] = Some((s.c + 400, 1 << 80));
    s.run_until_done(100_000);
    assert!(s.ids().is_empty(), "{}", s.dump());
    assert!(s.host.done());
}

// ---------------------------------------------------------------- LK5 .. LK8 through the link ends
fn retry_run(setup: impl FnOnce(&mut Sim)) -> Sim {
    let mut s = Sim::new(Rev::V2_1, 3, 150);
    s.train();
    s.flip[H2C] = Some((s.c + 300, 1 << 90));
    setup(&mut s);
    s.run_to_violation(RUN, 100);
    s
}

#[test]
fn lk5_negative_the_receiver_never_starts_a_retry() {
    let s = retry_run(|s| s.cube.link.quirks.no_start_retry = true);
    assert!(s.ids().contains(&"HMC-LK5"), "{}", s.dump());
    assert!(s.ids().iter().all(|i| *i == "HMC-LK5"), "{}", s.dump());
}

#[test]
fn lk5_at_limit_a_second_corrupted_packet_while_the_receiver_is_in_error_abort_needs_no_second_startretry() {
    let mut found = 0;
    for off in 2..40u64 {
        let mut s = Sim::new(Rev::V2_1, 3, 150);
        s.train();
        s.flip[H2C] = Some((s.c + 300, 1 << 90));
        while s.hits == 0 {
            s.step();
        }
        // a later packet of the host is corrupted too, while the cube discards everything until the retry sequence ends
        s.flip[H2C] = Some((s.c + off, 1 << 91));
        s.run(RUN);
        assert!(s.ids().is_empty(), "offset {off}: {}", s.dump());
        // one StartRetry and one ClearErrorAbort stream covering both packets: the second one landed inside the abort (a later offset gets a retry sequence of its own)
        if s.hits == 2 && s.chk.stats.retries == 2 && s.chk.stats.irtry_streams == 2 {
            found += 1;
        }
    }
    assert!(found >= 3, "the second corruption hit a different packet during the abort in {found} runs");
}

#[test]
fn lk6_negative_a_retransmitted_packet_differs() {
    let s = retry_run(|s| s.host.link.quirks.replay_alter = true);
    assert!(s.ids().contains(&"HMC-LK6"), "{}", s.dump());
    assert!(s.ids().iter().all(|i| *i == "HMC-LK6"), "{}", s.dump());
}

#[test]
fn lk6_negative_a_retransmitted_packet_with_another_sequence_number_is_a_replay_error_not_a_new_packet() {
    // LK7 needs the packet to carry the NEXT new sequence number; any other SEQ on a retransmitted packet is LK6 (the SEQ add that lands on the next number is LK7)
    let mut lk6 = 0;
    for add in 1..8u8 {
        let s = retry_run(|s| s.host.link.quirks.replay_seq_add = add);
        if s.ids() == ["HMC-LK6"] {
            lk6 += 1;
        }
    }
    assert!(lk6 >= 3, "{lk6} of 7 offsets give exactly LK6");
}

#[test]
fn lk7_negative_a_new_packet_before_the_retransmission_ends() {
    let mut s = Sim::new(Rev::V2_1, 3, 150);
    s.train();
    s.flip[H2C] = Some((s.c + 300, 1 << 90));
    s.host.link.quirks.new_before_replay = true;
    // normal judging, to the end of the traffic: the receiver aborts again on the early packet and the host retransmits the early packet too (it is in the retry buffer),
    // which the checker expects as the tail of the same retransmission. Exactly one rule, no cascade (LK1 LK2 LK6 TX5 TX8 are not reported).
    s.run_until_done(RUN);
    assert_eq!(s.ids(), ["HMC-LK7"], "{}", s.dump());
    assert!(s.chk.stats.retries >= 1 && s.chk.stats.replayed >= 1);
}

#[test]
fn lk8_negative_the_master_never_answers_a_startretry_stream() {
    let s = retry_run(|s| s.host.link.quirks.no_clear_error = true);
    assert!(s.ids().contains(&"HMC-LK8"), "{}", s.dump());
    assert!(s.ids().iter().all(|i| *i == "HMC-LK8"), "{}", s.dump());
}

#[test]
fn lk5_to_lk8_at_limit_a_clean_retry_is_silent() {
    let s = retry_run(|_| {});
    assert!(s.ids().is_empty(), "{}", s.dump());
    assert!(s.chk.stats.retries >= 1 && s.chk.stats.replayed >= 1 && s.chk.stats.irtry_streams >= 2);
}
