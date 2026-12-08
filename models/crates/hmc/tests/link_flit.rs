// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! FLIT-level tests of `link::LinkEnd` (HMC 2.1 "Link Layer": SEQ / FRP / RRP, retry buffer, "Link Retry": StartRetry / ClearErrorAbort IRTRY streams, retry timer and attempt limit).
//! Two harnesses: single ends driven FLIT by FLIT (the peer is the test), and `Pair`, two ends back to back with CRC errors injected into chosen FLITs. Values the specification
//! leaves to the Register Addendum (IRTRY counts, retry timer, attempt limit, 3 * the retry buffer period) are "defined here" in `LinkCfg::new`; their boundaries are tested
//! against the configured value. It is the stage-1 test binary of tools/hmc/mutate.sh for link.rs.
#![allow(clippy::needless_range_loop)]
mod common;
use common::Sim;
use hmc::chk::{C2H, H2C};
use hmc::cmd;
use hmc::link::{Cause, Ev, LinkCfg, LinkEnd};
use hmc::pkt::{Flit, Packet, Rev, rtc_code_for};

// ---------------------------------------------------------------- helpers

fn cfg(rev: Rev) -> LinkCfg {
    let mut c = LinkCfg::new(rev);
    c.null_hold = 0;
    c.rx_tokens = 0;
    c
}

/// A lone end with no initial NULL hold and no tokens to return, and tokens to send with.
fn end(c: LinkCfg) -> LinkEnd {
    let mut e = LinkEnd::new(c);
    e.tokens = 1 << 30;
    e
}

fn req(rev: Rev, name: &str, tag: u16) -> Packet {
    let mut p = Packet::new(rev, cmd::by_name(name).code);
    p.set_tag(tag & 0x1FF);
    p
}

fn sealed(mut p: Packet) -> Packet {
    p.seal();
    p
}

fn flow(rev: Rev, code: u8, f: impl FnOnce(&mut Packet)) -> Flit {
    let mut p = Packet::new(rev, code);
    f(&mut p);
    sealed(p).to_flits()[0]
}

/// IRTRY with the given FRP flags (1 = StartRetry, 2 = ClearErrorAbort), RRP `rrp`.
fn irtry(rev: Rev, flags: u16, rrp: u16) -> Flit {
    flow(rev, cmd::IRTRY, |p| {
        p.set_frp(flags);
        p.set_rrp(rrp);
    })
}
fn start(rev: Rev) -> Flit {
    irtry(rev, 1, 0)
}
fn clear(rev: Rev) -> Flit {
    irtry(rev, 2, 0)
}
fn pret(rev: Rev, rrp: u16) -> Flit {
    flow(rev, cmd::PRET, |p| p.set_rrp(rrp))
}
fn tret(rev: Rev, seq: u8, frp: u16, rrp: u16) -> Flit {
    flow(rev, cmd::TRET, |p| {
        p.set_seq(seq);
        p.set_frp(frp);
        p.set_rrp(rrp);
        p.set_rtc(0);
    })
}
/// A single-FLIT packet with a bad CRC.
fn corrupt(f: Flit) -> Flit {
    f ^ (1 << 30)
}

fn feed(e: &mut LinkEnd, f: &[Flit]) -> Vec<Ev> {
    f.iter().flat_map(|x| e.rx(*x)).collect()
}
fn tx_n(e: &mut LinkEnd, n: usize) -> Vec<Flit> {
    (0..n).map(|_| e.tx()).collect()
}
fn n_start_events(ev: &[Ev]) -> usize {
    ev.iter().filter(|e| matches!(e, Ev::StartRetry)).count()
}
fn n_cleared(ev: &[Ev]) -> usize {
    ev.iter().filter(|e| matches!(e, Ev::ErrorAbortCleared)).count()
}
fn aborts(ev: &[Ev]) -> Vec<Cause> {
    ev.iter().filter_map(|e| if let Ev::ErrorAbort(c) = e { Some(*c) } else { None }).collect()
}

/// The packets on a wire in order (LNG as the revision defines it: 5 bits in 2.1 Table 12, LNG[10:7] in the 1.1 layout), NULL FLITs skipped.
fn pkts(rev: Rev, flits: &[Flit]) -> Vec<Packet> {
    let mask: u64 = if rev == Rev::V2_1 { 0x1F } else { 0xF };
    let (mut out, mut cur, mut want) = (vec![], vec![], 0usize);
    for f in flits {
        if cur.is_empty() {
            if *f == 0 {
                continue;
            }
            want = ((*f as u64 >> 7) & mask) as usize;
        }
        cur.push(*f);
        if cur.len() == want.max(1) {
            out.push(Packet::from_flits(rev, &cur));
            cur.clear();
        }
    }
    out
}

/// Where the IRTRY streams start in a FLIT sequence (indices of the first FLIT of every run of IRTRY packets), and the IRTRY flag of each run.
fn irtry_runs(rev: Rev, flits: &[Flit]) -> Vec<usize> {
    let mut out = vec![];
    let mut prev = false;
    for (i, f) in flits.iter().enumerate() {
        let is = *f != 0 && Packet::from_flits(rev, &[*f]).cmd() == cmd::IRTRY;
        if is && !prev {
            out.push(i);
        }
        prev = is;
    }
    out
}

// ---------------------------------------------------------------- construction (HMC 2.1 Link Layer; defaults "defined here")

#[test]
fn defaults_are_the_documented_values_and_a_new_end_is_empty() {
    let c = LinkCfg::new(Rev::V2_1);
    assert_eq!((c.irtry_tx, c.irtry_rx, c.retry_timeout, c.retry_limit, c.rx_tokens, c.null_hold, c.open_loop), (6, 3, 3 * 512, 3, 128, 32, false));
    assert_eq!((c.frp_mod(), LinkCfg::new(Rev::V1_1).frp_mod()), (512, 256), "the FRP field is 9 bits in 2.1 and 8 bits in the 1.1 layout");
    let e = LinkEnd::new(c);
    assert_eq!((e.tokens, e.pending_tokens(), e.saved_flits(), e.saved_packets(), e.queued()), (0, 128, 0, 0, 0));
    assert_eq!((e.error_abort, e.failed, e.stat_retries, e.stat_replayed, e.stat_rx_crc_errors), (false, false, 0, 0, 0));
    assert!(!e.idle(), "128 tokens still have to be returned");
}

#[test]
fn null_hold_clocks_of_null_flits_come_before_the_first_flow_packet_and_restart_rearms_them() {
    // Power-On step 5e / 5f: >= 32 NULL FLITs (IN1; the hold is `null_hold`)
    let mut c = LinkCfg::new(Rev::V2_1);
    c.null_hold = 5;
    let mut e = LinkEnd::new(c);
    let f = tx_n(&mut e, 9);
    assert!(f[..5].iter().all(|x| *x == 0) && f[5] != 0, "exactly 5 NULLs, then the first TRET");
    e.release(10);
    e.restart();
    let g = tx_n(&mut e, 8);
    assert!(g[..5].iter().all(|x| *x == 0) && g[5] != 0, "restart() re-arms the hold");
    let mut d = LinkEnd::new(LinkCfg::new(Rev::V2_1));
    let h = tx_n(&mut d, 34);
    assert!(h[..32].iter().all(|x| *x == 0) && h[32] != 0, "default hold: 32 NULL FLITs");
}

#[test]
fn the_first_tret_returns_at_most_64_tokens_in_2_1_and_31_in_1_1() {
    // HMC 2.1 Table 16 / "Packet Flow Control": up to 64 tokens per packet; the 1.1 layout has a 5-bit RTC
    let mut e = LinkEnd::new(LinkCfg { null_hold: 0, ..LinkCfg::new(Rev::V2_1) });
    let p = &pkts(Rev::V2_1, &tx_n(&mut e, 1))[0];
    assert_eq!((p.cmd(), p.rtc(), e.pending_tokens()), (cmd::TRET, rtc_code_for(64), 64));
    tx_n(&mut e, 1);
    assert_eq!(e.pending_tokens(), 0);
    let mut e = LinkEnd::new(LinkCfg { null_hold: 0, ..LinkCfg::new(Rev::V1_1) });
    let p = &pkts(Rev::V1_1, &tx_n(&mut e, 1))[0];
    assert_eq!((p.cmd(), p.rtc(), e.pending_tokens()), (cmd::TRET, 31, 97));
}

#[test]
fn sequence_numbers_count_modulo_8_from_1_and_frp_is_the_flit_position_modulo_the_buffer() {
    // HMC 2.1: first packet SEQ 1, FRP = retry buffer position (512 FLITs; the 1.1 layout 256); acknowledged packets leave the buffer
    for (rev, n, m) in [(Rev::V2_1, 700usize, 512u32), (Rev::V1_1, 300, 256)] {
        let mut e = end(cfg(rev));
        for t in 0..n {
            e.send(req(rev, "RD16", t as u16));
        }
        let mut pos = 0u32;
        let mut seen_wrap = false;
        for t in 0..n {
            let f = e.tx();
            let p = Packet::from_flits(rev, &[f]);
            pos = (pos + 1) % m;
            seen_wrap |= pos == 0;
            assert_eq!((p.tag(), p.seq() as usize, p.frp() as u32), (t as u16 & 0x1FF, (t + 1) % 8, pos), "packet {t} {rev:?}");
            assert_eq!(e.saved_packets(), 1);
            feed(&mut e, &[pret(rev, p.frp())]);
            assert_eq!((e.saved_packets(), e.saved_flits()), (0, 0));
        }
        assert!(seen_wrap, "the position wrapped through 0");
    }
}

// ---------------------------------------------------------------- retry buffer full (HMC 2.1 "Link Retry": the retry buffer holds 512 FLITs)

fn fill(rev: Rev, name: &str, n: usize) -> (u32, usize, usize) {
    let mut e = end(cfg(rev));
    for t in 0..n {
        e.send(req(rev, name, t as u16));
    }
    let f = tx_n(&mut e, 6 * n + 100);
    (e.saved_flits(), e.queued(), pkts(rev, &f).len())
}

#[test]
fn retry_buffer_full_stops_the_transmitter_one_flit_short_of_the_buffer_size() {
    // never reuse the position the oldest unacknowledged packet occupies: saved + LNG + 1 must stay below the buffer size
    assert_eq!(fill(Rev::V2_1, "RD16", 700), (510, 190, 510));
    assert_eq!(fill(Rev::V1_1, "RD16", 300), (254, 46, 254));
    // five-FLIT packets: 101 packets = 505 FLITs, one more fits (505 + 5 + 1 = 511), the next does not (510 + 5 + 1 = 516)
    assert_eq!(fill(Rev::V2_1, "WR64", 120), (510, 18, 102));
    // 101 five-FLIT packets, then single FLITs: they fit while saved + 1 + 1 < 512, so five of the six queued ones go
    let mut e = end(cfg(Rev::V2_1));
    for t in 0..101 {
        e.send(req(Rev::V2_1, "WR64", t));
    }
    tx_n(&mut e, 700);
    assert_eq!(e.saved_flits(), 505);
    e.send(req(Rev::V2_1, "RD16", 1));
    for _ in 0..5 {
        e.send(req(Rev::V2_1, "RD16", 2));
    }
    tx_n(&mut e, 50);
    assert_eq!(e.saved_flits(), 510, "505 + five single FLITs; the sixth would make 511 + 1 = 512");
    assert_eq!(e.queued(), 1);
}

#[test]
fn retry_buffer_full_also_holds_back_the_token_return_packet() {
    // a TRET is saved in the retry buffer like any packet (it needs one FLIT of room plus the spare)
    for (rev, want) in [(Rev::V2_1, 510u32), (Rev::V1_1, 254)] {
        let mut e = end(cfg(rev));
        e.release(1 << 20);
        tx_n(&mut e, 1000);
        assert_eq!(e.saved_flits(), want, "{rev:?}");
        assert!(e.pending_tokens() > 0);
        feed(&mut e, &[pret(rev, 4)]);
        assert!(e.saved_flits() < want, "an acknowledgement frees room");
        tx_n(&mut e, 10);
        assert_eq!(e.saved_flits(), want, "and the next TRETs fill it again");
    }
}

// ---------------------------------------------------------------- idle()

#[test]
fn idle_flags_one_by_one() {
    let rev = Rev::V2_1;
    // (0) a queued packet
    let mut e = end(cfg(rev));
    e.tokens = 0;
    e.send(req(rev, "RD16", 1));
    assert!(!e.idle());
    // (a) an unfinished packet (the second FLIT of a WR16 is still queued)
    let mut e = end(cfg(rev));
    e.send(req(rev, "WR16", 1));
    tx_n(&mut e, 1);
    assert!(!e.idle());
    tx_n(&mut e, 1);
    assert!(e.idle(), "two FLITs out, nothing else pending");
    // (b) a retry mode that is not over
    let mut e = end(cfg(rev));
    feed(&mut e, &[start(rev); 3]);
    assert!(!e.idle(), "pending LinkRetry");
    tx_n(&mut e, 1);
    assert!(!e.idle(), "inside the IRTRY stream");
    tx_n(&mut e, 5);
    assert!(e.idle());
    // (c) pending StartRetry after an error abort
    let mut e = end(cfg(rev));
    feed(&mut e, &[corrupt(start(rev))]);
    assert!(!e.idle());
    // (d) tokens to return
    let mut e = end(cfg(rev));
    e.release(1);
    assert!(!e.idle());
    // (e) an RRP to return (PRET pending)
    let mut e = end(cfg(rev));
    feed(&mut e, &[tret(rev, 1, 9, 0)]);
    assert!(!e.idle());
    tx_n(&mut e, 2);
    assert!(e.idle());
}

// ---------------------------------------------------------------- PRET, replay quirks and the replay itself

#[test]
fn a_received_frp_is_returned_once_in_a_pret() {
    let rev = Rev::V2_1;
    let mut e = end(cfg(rev));
    assert!(tx_n(&mut e, 5).iter().all(|f| *f == 0), "nothing received, nothing to send");
    feed(&mut e, &[tret(rev, 1, 77, 0)]);
    let p = pkts(rev, &tx_n(&mut e, 6));
    assert_eq!(p.len(), 1);
    assert_eq!((p[0].cmd(), p[0].rrp()), (cmd::PRET, 77));
    assert_eq!(e.saved_packets(), 0, "a PRET is not saved");
}

/// An end with `n` unacknowledged single-FLIT packets (tags 1..=n, FRP 1..=n) that was told to retry.
fn retry_setup(rev: Rev, n: u16, c: LinkCfg) -> (LinkEnd, Vec<Packet>) {
    let mut e = end(c);
    for t in 1..=n {
        e.send(req(rev, "RD16", t));
    }
    let sent = pkts(rev, &tx_n(&mut e, n as usize));
    assert_eq!(sent.len(), n as usize);
    (e, sent)
}

#[test]
fn start_retry_threshold_triggers_one_clear_stream_and_the_replay_in_order_with_a_fresh_rrp() {
    let rev = Rev::V2_1;
    let (mut e, sent) = retry_setup(rev, 4, cfg(rev));
    // the peer's TRET gives this end an RRP (here 0x55) and has the end owe a PRET; the replay then carries it
    feed(&mut e, &[tret(rev, 1, 0x55, 0)]);
    assert_eq!(n_start_events(&feed(&mut e, &[start(rev); 3])), 1);
    let f = tx_n(&mut e, 6 + 4 + 5);
    let runs = irtry_runs(rev, &f);
    assert_eq!(runs, [0], "one contiguous stream of IRTRY");
    let p = pkts(rev, &f);
    assert_eq!(p.len(), 6 + 4, "6 IRTRY (Init_Retry Packet Transmit Number, defined here) then the 4 saved packets");
    assert!(p[..6].iter().all(|x| x.cmd() == cmd::IRTRY && x.clear_error_abort() && !x.start_retry() && x.crc_state() == hmc::pkt::CrcState::Good));
    for (i, (r, o)) in p[6..].iter().zip(&sent).enumerate() {
        assert_eq!((r.tag(), r.seq(), r.frp()), (o.tag(), o.seq(), o.frp()), "replayed packets keep tag, SEQ and FRP, packet {i}");
        assert_eq!((r.rrp(), o.rrp()), (0x55, 0), "RRP refreshed");
        assert_eq!(r.crc_state(), hmc::pkt::CrcState::Good, "CRC recomputed");
    }
    assert_eq!(e.stat_replayed, 4);
    assert!(e.idle() && e.saved_packets() == 4, "still unacknowledged after the replay");
    // nothing owed any more: the replay carried the RRP
    assert!(tx_n(&mut e, 20).iter().all(|f| *f == 0));
}

#[test]
fn a_clear_stream_without_saved_packets_ends_the_retry_sequence() {
    let rev = Rev::V2_1;
    let mut e = end(cfg(rev));
    feed(&mut e, &[start(rev); 3]);
    let f = tx_n(&mut e, 12);
    assert_eq!(pkts(rev, &f).len(), 6);
    assert!(e.idle());
    assert_eq!(e.stat_replayed, 0);
}

#[test]
fn an_acknowledgement_during_the_replay_shortens_it() {
    let rev = Rev::V2_1;
    // after packet 1 was replayed, a PRET acknowledges packet 2: the replay goes on with 3 and 4
    let (mut e, _) = retry_setup(rev, 4, cfg(rev));
    feed(&mut e, &[start(rev); 3]);
    tx_n(&mut e, 7); // 6 IRTRY + packet 1
    feed(&mut e, &[pret(rev, 2)]);
    let rest = pkts(rev, &tx_n(&mut e, 10));
    assert_eq!(rest.iter().map(|p| p.tag()).collect::<Vec<_>>(), [3, 4]);
    assert_eq!(e.saved_packets(), 2);
    // acknowledging only the packet just replayed: 2, 3, 4 follow
    let (mut e, _) = retry_setup(rev, 4, cfg(rev));
    feed(&mut e, &[start(rev); 3]);
    tx_n(&mut e, 7);
    feed(&mut e, &[pret(rev, 1)]);
    assert_eq!(pkts(rev, &tx_n(&mut e, 10)).iter().map(|p| p.tag()).collect::<Vec<_>>(), [2, 3, 4]);
    // acknowledging everything ends the replay (no packet left to replay) and normal flow resumes
    let (mut e, _) = retry_setup(rev, 4, cfg(rev));
    feed(&mut e, &[start(rev); 3]);
    tx_n(&mut e, 7);
    feed(&mut e, &[pret(rev, 4)]);
    assert_eq!(e.saved_packets(), 0);
    assert!(tx_n(&mut e, 5).iter().all(|f| *f == 0));
    e.send(req(rev, "RD16", 9));
    let p = pkts(rev, &tx_n(&mut e, 3));
    assert_eq!((p.len(), p[0].tag(), p[0].seq()), (1, 9, 5), "normal flow, the next SEQ");
    assert_eq!(e.stat_replayed, 1);
    // an acknowledgement of packet 4 while the last packet is the one being replayed
    let (mut e, _) = retry_setup(rev, 2, cfg(rev));
    feed(&mut e, &[start(rev); 3]);
    tx_n(&mut e, 7);
    feed(&mut e, &[pret(rev, 2)]);
    assert!(tx_n(&mut e, 5).iter().all(|f| *f == 0));
    assert_eq!(e.stat_replayed, 1);
}

#[test]
fn new_before_replay_quirk_sends_a_new_packet_first_only_with_room_in_the_sequence_space() {
    // the quirk models LK7 (a new packet before the retransmission); with 8 saved packets every 3-bit SEQ is in use, so it waits
    let rev = Rev::V2_1;
    for (n, fires) in [(7u16, true), (8, false), (6, true)] {
        let (mut e, _) = retry_setup(rev, n, cfg(rev));
        e.quirks.new_before_replay = true;
        e.send(req(rev, "RD16", 100));
        feed(&mut e, &[start(rev); 3]);
        let p = pkts(rev, &tx_n(&mut e, 6 + 2 * n as usize + 4));
        let tags: Vec<u16> = p[6..].iter().map(|x| x.tag()).collect();
        let orig: Vec<u16> = (1..=n).collect();
        if fires {
            let mut want = vec![100];
            want.extend(&orig);
            want.push(100);
            assert_eq!(tags, want, "n = {n}: the new packet leads, and the retry buffer holds it too");
            assert!(!e.quirks.new_before_replay, "one shot");
        } else {
            assert_eq!(tags[..orig.len()], orig[..], "n = {n}: replay as usual");
            assert!(e.quirks.new_before_replay, "still armed for a retry with room");
        }
    }
}

#[test]
fn replay_quirks_alter_one_reserved_bit_or_the_sequence_number_once() {
    let rev = Rev::V2_1;
    let (mut e, sent) = retry_setup(rev, 3, cfg(rev));
    e.quirks.replay_alter = true;
    feed(&mut e, &[start(rev); 3]);
    let p = pkts(rev, &tx_n(&mut e, 6 + 3 + 3))[6..].to_vec();
    assert_eq!(p[0].hdr ^ sent[0].hdr, 1 << 59, "RES[59] of the first retransmitted packet");
    assert_eq!(p[0].crc_state(), hmc::pkt::CrcState::Good);
    assert_eq!((p[1].hdr, p[2].hdr), (sent[1].hdr, sent[2].hdr));
    assert!(!e.quirks.replay_alter);
    // SEQ: first replayed packet has SEQ 1; (1 + add) & 7 for several values; only the first packet, and once
    for add in [1u8, 2, 3, 6, 7] {
        let (mut e, sent) = retry_setup(rev, 3, cfg(rev));
        e.quirks.replay_seq_add = add;
        feed(&mut e, &[start(rev); 3]);
        let p = pkts(rev, &tx_n(&mut e, 6 + 3 + 3))[6..].to_vec();
        assert_eq!(p[0].seq(), (sent[0].seq() + add) & 7, "add {add}");
        assert_eq!((p[1].seq(), p[2].seq()), (sent[1].seq(), sent[2].seq()));
        assert_eq!(p[0].crc_state(), hmc::pkt::CrcState::Good);
        assert_eq!(e.quirks.replay_seq_add, 0);
    }
    // a second retry: the first packet is replayed unaltered
    let (mut e, sent) = retry_setup(rev, 2, cfg(rev));
    e.quirks.replay_seq_add = 5;
    feed(&mut e, &[start(rev); 3]);
    tx_n(&mut e, 6 + 2 + 2);
    feed(&mut e, &[0]);
    feed(&mut e, &[start(rev); 3]);
    let p = pkts(rev, &tx_n(&mut e, 6 + 2 + 2))[6..].to_vec();
    assert_eq!((p[0].seq(), p[0].hdr), (sent[0].seq(), sent[0].hdr));
    assert_eq!(e.stat_replayed, 4);
}

// ---------------------------------------------------------------- receive side: LNG, CRC, SEQ and the IRTRY counters

#[test]
fn lng_zero_or_above_17_in_a_header_aborts_and_17_is_a_packet() {
    // HMC 2.1 Table 12: LNG 1..17 FLITs; 0x7E "packet length fatal (LNG > 17)"
    let rev = Rev::V2_1;
    let hdr = |lng: u64| -> Flit { ((lng as u128) << 7) | cmd::by_name("WR16").code as u128 };
    for lng in [0u64, 18, 19, 31] {
        let mut e = end(cfg(rev));
        let ev = e.rx(hdr(lng));
        assert_eq!(aborts(&ev), [Cause::Lng], "LNG {lng}");
        assert!(e.error_abort);
    }
    // 17 FLITs are a packet: it is assembled FLIT by FLIT and delivered with the last one
    let mut e = end(cfg(rev));
    let mut p = req(rev, "WR256", 1);
    p.set_seq(1);
    let p = sealed(p);
    assert_eq!(p.flits(), 17);
    let f = p.to_flits();
    let mut ev = vec![];
    for (i, x) in f.iter().enumerate() {
        let r = e.rx(*x);
        if i + 1 < 17 {
            assert!(r.is_empty() && !e.error_abort, "FLIT {i} of 17");
        }
        ev.extend(r);
    }
    assert_eq!(ev, vec![Ev::Rx(p)]);
    assert!(!e.error_abort);
    // rev 1.1 has a 4-bit LNG; zero aborts there too
    let mut e = end(cfg(Rev::V1_1));
    assert_eq!(aborts(&e.rx(hdr(0))), [Cause::Lng]);
}

#[test]
fn a_multi_flit_packet_is_delivered_with_its_last_flit() {
    let rev = Rev::V2_1;
    let mut e = end(cfg(rev));
    let mut p = req(rev, "WR64", 5);
    p.set_seq(1);
    let p = sealed(p);
    let f = p.to_flits();
    assert_eq!(f.len(), 5);
    for x in &f[..4] {
        assert!(e.rx(*x).is_empty());
    }
    assert_eq!(e.rx(f[4]), vec![Ev::Rx(p)]);
}

#[test]
fn error_causes_crc_seq_and_lng_each_start_one_abort_and_count_once() {
    let rev = Rev::V2_1;
    let good = |seq: u8| {
        let mut p = req(rev, "RD16", 1);
        p.set_seq(seq);
        sealed(p).to_flits()[0]
    };
    // CRC
    let mut e = end(cfg(rev));
    let ev = feed(&mut e, &[corrupt(good(1)), corrupt(good(2))]);
    assert_eq!(aborts(&ev), [Cause::Crc], "a second error inside the abort is not a new abort");
    assert_eq!((e.stat_rx_crc_errors, e.stat_retries), (2, 1));
    // SEQ
    let mut e = end(cfg(rev));
    assert_eq!(aborts(&feed(&mut e, &[good(1), good(3)])), [Cause::Seq]);
    assert_eq!((e.stat_rx_crc_errors, e.stat_retries), (0, 1));
    // packets are dropped inside the abort
    assert!(e.rx(good(2)).is_empty());
}

#[test]
fn start_retry_needs_irtry_rx_consecutive_packets_counted_from_zero() {
    let rev = Rev::V2_1;
    // fresh end: the third StartRetry packet is the first to act (Init_Retry Packet Receiver Number, defined here)
    let mut e = end(cfg(rev));
    assert_eq!(n_start_events(&feed(&mut e, &[start(rev); 2])), 0);
    assert_eq!(n_start_events(&feed(&mut e, &[start(rev)])), 1);
    // a different threshold
    for k in [1u32, 2, 4] {
        let mut c = cfg(rev);
        c.irtry_rx = k;
        let mut e = end(c);
        assert_eq!(n_start_events(&feed(&mut e, &vec![start(rev); k as usize - 1])), 0, "k {k}");
        assert_eq!(n_start_events(&feed(&mut e, &[start(rev)])), 1, "k {k}");
    }
    // any other FLIT clears the counter: a NULL FLIT, a good packet, a ClearErrorAbort IRTRY, a CRC error
    let nonidle: [(&str, Vec<Flit>); 3] = [
        ("NULL", vec![0]),
        ("good packet", vec![tret(rev, 1, 5, 0)]),
        ("ClearErrorAbort", vec![clear(rev)]),
    ];
    for (name, mid) in nonidle {
        let mut e = end(cfg(rev));
        let mut s = vec![start(rev); 2];
        s.extend(mid);
        s.extend([start(rev); 2]);
        assert_eq!(n_start_events(&feed(&mut e, &s)), 0, "{name} between 2 + 2");
        assert_eq!(n_start_events(&feed(&mut e, &[start(rev)])), 1, "{name}: three in a row after it");
    }
    let mut e = end(cfg(rev));
    let ev = feed(&mut e, &[start(rev), start(rev), corrupt(start(rev)), start(rev), start(rev)]);
    assert_eq!(n_start_events(&ev), 0, "a CRC error breaks the run");
    assert_eq!(n_start_events(&feed(&mut e, &[start(rev)])), 1);
}

#[test]
fn clear_error_abort_needs_irtry_rx_consecutive_packets_and_only_clears_an_abort() {
    let rev = Rev::V2_1;
    let abort = |e: &mut LinkEnd| {
        let ev = feed(e, &[corrupt(tret(rev, 1, 5, 0))]);
        assert_eq!(aborts(&ev), [Cause::Crc]);
    };
    let mut e = end(cfg(rev));
    abort(&mut e);
    assert_eq!(n_cleared(&feed(&mut e, &[clear(rev); 2])), 0);
    assert!(e.error_abort);
    assert_eq!(n_cleared(&feed(&mut e, &[clear(rev)])), 1);
    assert!(!e.error_abort);
    // a NULL FLIT, a StartRetry IRTRY or a corrupted packet in between restart the count
    for (name, mid) in [("NULL", 0 as Flit), ("StartRetry", start(rev)), ("CRC", corrupt(clear(rev)))] {
        let mut e = end(cfg(rev));
        abort(&mut e);
        assert_eq!(n_cleared(&feed(&mut e, &[clear(rev), clear(rev), mid, clear(rev), clear(rev)])), 0, "{name}");
        assert!(e.error_abort, "{name}");
        assert_eq!(n_cleared(&feed(&mut e, &[clear(rev)])), 1, "{name}");
    }
    // outside an abort three ClearErrorAbort do nothing
    let mut e = end(cfg(rev));
    assert_eq!(n_cleared(&feed(&mut e, &[clear(rev); 4])), 0);
    assert!(!e.error_abort);
    // each cause of an abort leaves the counters at zero: two flagged IRTRY after the abort are below the threshold of 3
    let mk = |rev: Rev, seq: u8| {
        let mut p = req(rev, "RD16", 1);
        p.set_seq(seq);
        sealed(p).to_flits()[0]
    };
    let causes: [(&str, Vec<Flit>); 3] = [("CRC", vec![corrupt(mk(rev, 1))]), ("SEQ", vec![mk(rev, 1), mk(rev, 5)]), ("LNG", vec![(18 << 7) | 0x08])];
    for (name, setup) in causes {
        let mut e = end(cfg(rev));
        feed(&mut e, &[start(rev), start(rev)]);
        feed(&mut e, &setup);
        assert!(e.error_abort, "{name}");
        assert_eq!(n_start_events(&feed(&mut e, &[start(rev); 2])), 0, "{name}");
        assert_eq!(n_start_events(&feed(&mut e, &[start(rev)])), 1, "{name}");
        let mut e = end(cfg(rev));
        feed(&mut e, &setup);
        assert!(e.error_abort, "{name}");
        assert_eq!(n_cleared(&feed(&mut e, &[clear(rev); 2])), 0, "{name}");
        assert_eq!(n_cleared(&feed(&mut e, &[clear(rev)])), 1, "{name}");
    }
}

#[test]
fn irtry_packets_extract_the_rrp_outside_an_abort_and_only_at_the_start_threshold_inside_one() {
    let rev = Rev::V2_1;
    // outside an abort every IRTRY (StartRetry, ClearErrorAbort, no flag) retires the packets its RRP names
    for flags in [1u16, 2, 0] {
        let (mut e, _) = retry_setup(rev, 3, cfg(rev));
        feed(&mut e, &[irtry(rev, flags, 2)]);
        assert_eq!(e.saved_packets(), 1, "flags {flags}");
    }
    // the third StartRetry outside an abort acknowledges as well
    let (mut e, _) = retry_setup(rev, 3, cfg(rev));
    feed(&mut e, &[start(rev), start(rev), irtry(rev, 1, 3)]);
    assert_eq!(e.saved_packets(), 0);
    // inside an abort nothing is extracted from the flagless / ClearErrorAbort / first two StartRetry IRTRY ...
    for flags in [1u16, 2, 0] {
        let (mut e, _) = retry_setup(rev, 3, cfg(rev));
        feed(&mut e, &[corrupt(tret(rev, 1, 5, 0))]);
        feed(&mut e, &[irtry(rev, flags, 2)]);
        assert_eq!(e.saved_packets(), 3, "abort, flags {flags}");
    }
    // ... but the StartRetry that reaches the threshold does (the peer's retry stream proves it received everything up to there)
    let (mut e, _) = retry_setup(rev, 3, cfg(rev));
    feed(&mut e, &[corrupt(tret(rev, 1, 5, 0)), start(rev), start(rev)]);
    assert_eq!(e.saved_packets(), 3);
    assert_eq!(n_start_events(&feed(&mut e, &[irtry(rev, 1, 2)])), 1);
    assert_eq!(e.saved_packets(), 1);
    // and the ClearErrorAbort that reaches its threshold does too
    let (mut e, _) = retry_setup(rev, 3, cfg(rev));
    feed(&mut e, &[corrupt(tret(rev, 1, 5, 0)), clear(rev), clear(rev)]);
    assert_eq!(e.saved_packets(), 3);
    assert_eq!(n_cleared(&feed(&mut e, &[irtry(rev, 2, 3)])), 1);
    assert_eq!(e.saved_packets(), 0);
}

// ---------------------------------------------------------------- the retry timer and the attempt limit

/// A corrupted packet puts the end into error abort; nobody answers. Returns the clocks at which a StartRetry stream begins and the first clock at which `failed` is set.
fn unanswered(c: LinkCfg, clocks: usize) -> (Vec<usize>, Option<usize>, LinkEnd) {
    let rev = c.rev;
    let mut e = end(c);
    assert_eq!(aborts(&feed(&mut e, &[corrupt(tret(rev, 1, 5, 0))])), [Cause::Crc]);
    let (mut flits, mut failed) = (vec![], None);
    for i in 0..clocks {
        flits.push(e.tx());
        if failed.is_none() && e.failed {
            failed = Some(i);
        }
    }
    let runs = irtry_runs(rev, &flits);
    for r in &runs {
        let p = Packet::from_flits(rev, &[flits[*r]]);
        assert!(p.start_retry() && !p.clear_error_abort());
    }
    (runs, failed, e)
}

#[test]
fn retry_timer_fires_exactly_retry_timeout_clocks_after_the_abort_and_every_period_after() {
    let rev = Rev::V2_1;
    for (timeout, limit) in [(40u64, 3u32), (40, 0), (40, 1), (7, 2), (5, 4)] {
        let mut c = cfg(rev);
        c.irtry_tx = 2;
        c.retry_timeout = timeout;
        c.retry_limit = limit;
        let t = timeout as usize;
        let (runs, failed, e) = unanswered(c, t * (limit as usize + 2) + 20);
        let mut want = vec![0usize];
        for k in 1..=limit as usize {
            want.push(k * t - 1);
        }
        assert_eq!(runs, want, "timeout {timeout} limit {limit}: 1 + limit streams");
        assert_eq!(failed, Some((limit as usize + 1) * t - 1), "timeout {timeout} limit {limit}: failed at the next expiry");
        assert!(e.failed);
        assert!(e.error_abort, "the abort stays");
        assert_eq!(e.stat_retries, 1);
    }
}

#[test]
fn default_retry_timer_is_three_retry_buffer_periods_and_the_limit_is_three_attempts() {
    let rev = Rev::V2_1;
    let mut c = LinkCfg::new(rev);
    c.null_hold = 0;
    c.rx_tokens = 0;
    let (runs, failed, _) = unanswered(c, 3 * 512 * 4 + 40);
    assert_eq!(runs, [0, 1535, 3071, 4607]);
    assert_eq!(failed, Some(6143));
}

#[test]
fn a_cleared_abort_gives_the_next_abort_a_full_timer_and_attempt_allowance() {
    let rev = Rev::V2_1;
    let mut c = cfg(rev);
    c.irtry_tx = 2;
    c.retry_timeout = 40;
    let mut e = end(c);
    feed(&mut e, &[corrupt(tret(rev, 1, 5, 0))]);
    let f = tx_n(&mut e, 100); // two expiries: attempts 2 of 3
    assert_eq!(irtry_runs(rev, &f), [0, 39, 79]);
    assert_eq!(n_cleared(&feed(&mut e, &[clear(rev); 3])), 1);
    // second episode: identical to the first
    assert_eq!(aborts(&feed(&mut e, &[corrupt(tret(rev, 1, 5, 0))])), [Cause::Crc]);
    let mut f = vec![];
    let mut failed = None;
    for i in 0..200 {
        f.push(e.tx());
        if failed.is_none() && e.failed {
            failed = Some(i);
        }
    }
    assert_eq!(irtry_runs(rev, &f), [0, 39, 79, 119]);
    assert_eq!(failed, Some(159));
    assert_eq!(e.stat_retries, 2);
}

// ---------------------------------------------------------------- two ends back to back, CRC errors in chosen FLITs

struct Pair {
    ends: [LinkEnd; 2],
    wire: [Flit; 2], // wire[0]: the FLIT a transmitted last clock (arrives at b), wire[1]: b -> a
    t: usize,
    nonnull: [usize; 2],
    /// corrupt the n-th (0-based) non-NULL FLIT sent by end d with this mask
    flip: Vec<(usize, usize, u128)>,
    /// from this clock on the direction is dead (every FLIT is lost)
    cut_from: [Option<usize>; 2],
    got: [Vec<Packet>; 2],
    evs: [Vec<(usize, Ev)>; 2],
    sent: [Vec<Flit>; 2],
}

impl Pair {
    fn new(a: LinkCfg, b: LinkCfg) -> Pair {
        Pair {
            ends: [LinkEnd::new(a), LinkEnd::new(b)],
            wire: [0, 0],
            t: 0,
            nonnull: [0, 0],
            flip: vec![],
            cut_from: [None, None],
            got: [vec![], vec![]],
            evs: [vec![], vec![]],
            sent: [vec![], vec![]],
        }
    }
    fn step(&mut self) {
        let inw = [self.wire[1], self.wire[0]];
        for d in 0..2 {
            for e in self.ends[d].rx(inw[d]) {
                if let Ev::Rx(p) = &e {
                    self.ends[d].release(p.flits() as u32);
                    self.got[d].push(p.clone());
                }
                self.evs[d].push((self.t, e));
            }
        }
        for d in 0..2 {
            let mut f = self.ends[d].tx();
            self.sent[d].push(f);
            if f != 0 {
                if let Some((_, _, m)) = self.flip.iter().find(|(dd, n, _)| *dd == d && *n == self.nonnull[d]) {
                    f ^= *m;
                }
                self.nonnull[d] += 1;
            }
            if self.cut_from[d].is_some_and(|c| self.t >= c) {
                f = 0;
            }
            self.wire[d] = f;
        }
        self.t += 1;
    }
    fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }
    fn has(&self, d: usize, pred: impl Fn(&Ev) -> bool) -> bool {
        self.evs[d].iter().any(|(_, e)| pred(e))
    }
}

fn pair_cfg(rev: Rev) -> LinkCfg {
    let mut c = LinkCfg::new(rev);
    c.null_hold = 4;
    c
}

fn wr(rev: Rev, tag: u16) -> Packet {
    let mut p = req(rev, "WR48", tag);
    for (i, b) in p.data.iter_mut().enumerate() {
        *b = (tag as u8).wrapping_add(i as u8);
    }
    p
}

#[test]
fn pair_a_crc_error_in_every_position_of_the_stream_is_retried_and_delivered_exactly_once_in_order() {
    // the n-th non-NULL FLIT of the a -> b stream is corrupted: the TRET, header FLITs, data FLITs and tail FLITs of 4-FLIT packets are all hit
    for rev in [Rev::V2_1, Rev::V1_1] {
        for n in 0..14usize {
            let mut p = Pair::new(pair_cfg(rev), pair_cfg(rev));
            p.run(60);
            for t in 0..6 {
                p.ends[0].send(wr(rev, t));
            }
            let base = p.nonnull[0];
            p.flip.push((0, base + n, 1 << 44));
            p.run(1500);
            assert_eq!(p.got[1].iter().map(|x| x.tag()).collect::<Vec<_>>(), (0..6).collect::<Vec<_>>(), "{rev:?} flit {n}");
            assert!(p.has(1, |e| matches!(e, Ev::ErrorAbort(_))) && p.has(0, |e| matches!(e, Ev::StartRetry)) && p.has(1, |e| matches!(e, Ev::ErrorAbortCleared)), "{rev:?} flit {n}");
            assert_eq!((p.ends[0].failed, p.ends[1].failed, p.ends[1].stat_retries), (false, false, 1));
            assert!(p.ends[0].stat_replayed >= 1);
            assert_eq!(p.ends[0].saved_packets(), 0, "everything acknowledged in the end");
        }
    }
}

#[test]
fn pair_the_irtry_stream_must_reach_the_receivers_threshold() {
    let rev = Rev::V2_1;
    // transmit number 2 < receive threshold 3: the StartRetry stream never acts; every retry timer expiry repeats it; the link fails (link_retry_failed)
    let (mut a, b) = (pair_cfg(rev), pair_cfg(rev));
    a.irtry_tx = 2;
    let mut b2 = b.clone();
    b2.retry_timeout = 200;
    let mut p = Pair::new(a, b2);
    p.run(60);
    for t in 0..4 {
        p.ends[0].send(wr(rev, t));
    }
    let base = p.nonnull[0];
    p.flip.push((0, base + 4, 1 << 44));
    p.run(2000);
    // a is the sender of the corrupted packet, b the one in error abort; the IRTRY stream that b sends is irtry_tx of b (6) and reaches a's threshold; a answers with its own
    // clear stream of irtry_tx = 2, which is below b's threshold of 3: b stays in abort and gives up
    assert!(p.has(0, |e| matches!(e, Ev::StartRetry)));
    assert!(!p.has(1, |e| matches!(e, Ev::ErrorAbortCleared)));
    assert!(p.ends[1].failed && p.ends[1].error_abort);
    // equal to the threshold it recovers
    let (mut a, b) = (pair_cfg(rev), pair_cfg(rev));
    a.irtry_tx = 3;
    let mut p = Pair::new(a, b);
    p.run(60);
    for t in 0..4 {
        p.ends[0].send(wr(rev, t));
    }
    let base = p.nonnull[0];
    p.flip.push((0, base + 4, 1 << 44));
    p.run(2000);
    assert!(p.has(1, |e| matches!(e, Ev::ErrorAbortCleared)) && !p.ends[1].failed);
    assert_eq!(p.got[1].len(), 4);
}

#[test]
fn pair_an_unanswered_start_retry_stream_is_repeated_retry_limit_times_then_the_link_fails() {
    let rev = Rev::V2_1;
    let mut b = pair_cfg(rev);
    b.retry_timeout = 300;
    let mut p = Pair::new(pair_cfg(rev), b);
    p.run(60);
    for t in 0..4 {
        p.ends[0].send(wr(rev, t));
    }
    let base = p.nonnull[0];
    p.flip.push((0, base + 4, 1 << 44));
    // b -> a goes dead right after b detected the error: a never hears the StartRetry
    while !p.has(1, |e| matches!(e, Ev::ErrorAbort(_))) && p.t < 600 {
        p.step();
    }
    p.cut_from[1] = Some(p.t);
    p.run(2000);
    assert!(!p.has(0, |e| matches!(e, Ev::StartRetry)));
    assert!(p.ends[1].failed);
    let runs = irtry_runs(rev, &p.sent[1]);
    assert_eq!(runs.len(), 4, "the first stream and 3 attempts: {runs:?}");
    assert_eq!(runs[1] - runs[0], 299, "the first expiry comes retry_timeout - 1 clocks after the first stream started (timer counts from the abort)");
    assert_eq!(runs[2] - runs[1], 300);
    assert_eq!(runs[3] - runs[2], 300);
}

// ---------------------------------------------------------------- the test harness trap: Sim::packets and the 1.1 header layout

#[test]
fn sim_packets_reads_the_lng_field_of_the_revision() {
    // 2.1: LNG[11:7]; 1.1 layout: LNG[10:7] and DLN[14:11], so bit 11 is set in every 1.1 packet whose DLN is odd (e.g. the 9-FLIT WR128) and a 5-bit read misparses it
    for (rev, mask) in [(Rev::V2_1, 0x1Fu64), (Rev::V1_1, 0xF)] {
        let mut s = Sim::new(rev, 3, 150);
        s.train();
        s.run_until_done(100_000);
        assert!(s.chk.violations.is_empty(), "{rev:?}");
        for d in [H2C, C2H] {
            let p = s.packets(d);
            assert!(p.len() > 100, "{rev:?} dir {d}: {} packets", p.len());
            assert!(p.iter().all(|(_, _, x)| x.crc_state() == hmc::pkt::CrcState::Good), "{rev:?} dir {d}");
            assert!(p.iter().all(|(_, _, x)| x.flits() == (x.hdr >> 7 & mask) as usize));
        }
        if rev == Rev::V1_1 {
            assert!(s.packets(H2C).iter().any(|(_, _, x)| x.hdr >> 11 & 1 == 1), "the run exercises a packet whose bit 11 is set");
        }
    }
}

// ---------------------------------------------------------------- tokens (HMC 2.1 "Packet Flow Control")

#[test]
fn a_packet_needs_tokens_for_all_its_flits_and_exactly_enough_is_enough() {
    let rev = Rev::V2_1;
    let mut e = end(cfg(rev));
    e.tokens = 4;
    e.send(req(rev, "WR64", 1)); // 5 FLITs
    assert!(tx_n(&mut e, 10).iter().all(|f| *f == 0), "4 tokens: held back");
    e.tokens = 5;
    assert_eq!(pkts(rev, &tx_n(&mut e, 10)).len(), 1, "exactly 5 tokens: sent");
    assert_eq!(e.tokens, 0);
}

#[test]
fn open_loop_mode_exempts_responses_only() {
    let rev = Rev::V2_1;
    let resp = |t| req(rev, "WR_RS", t);
    // closed loop: a response needs its token like any packet
    let mut e = end(cfg(rev));
    e.tokens = 0;
    e.send(resp(1));
    assert!(tx_n(&mut e, 5).iter().all(|f| *f == 0));
    e.tokens = 1;
    assert_eq!(pkts(rev, &tx_n(&mut e, 3)).len(), 1);
    assert_eq!(e.tokens, 0);
    // open loop: a response goes without tokens and does not use any; a request still does
    let mut c = cfg(rev);
    c.open_loop = true;
    let mut e = end(c);
    e.tokens = 0;
    e.send(resp(1));
    assert_eq!(pkts(rev, &tx_n(&mut e, 3)).len(), 1);
    assert_eq!(e.tokens, 0);
    e.tokens = 7;
    e.send(resp(2));
    assert_eq!(pkts(rev, &tx_n(&mut e, 3)).len(), 1);
    assert_eq!(e.tokens, 7, "a response in open loop mode costs nothing");
    e.send(req(rev, "RD16", 3));
    assert_eq!(pkts(rev, &tx_n(&mut e, 3)).len(), 1);
    assert_eq!(e.tokens, 6, "a request does");
    e.tokens = 0;
    e.send(req(rev, "RD16", 4));
    assert!(tx_n(&mut e, 5).iter().all(|f| *f == 0), "and it needs one");
}

#[test]
fn a_single_token_to_return_is_returned() {
    let rev = Rev::V2_1;
    let mut e = end(cfg(rev));
    e.release(1);
    let p = pkts(rev, &tx_n(&mut e, 2));
    assert_eq!((p.len(), p[0].cmd(), p[0].rtc(), e.pending_tokens()), (1, cmd::TRET, rtc_code_for(1), 0));
}
