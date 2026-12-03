// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per rule: a deliberately defective stream must be reported by exactly that rule's ID and by nothing else. `neg` is an exhaustive `match` over
//! `Rule`, so a rule without a negative test cannot exist.

mod bhneg;
mod common;
mod hubneg;
mod compneg;
mod gen2neg;
mod lanesneg;
mod loopneg;
mod negneg;

use common::*;
use usb3::code::*;
use usb3::gen2::*;
use usb3::hdr::*;
use usb3::sym::*;
use usb3::{Rule, checker::LineItem};

fn tp(sub: u8, ep: u8, dir_in: bool) -> Pkt {
    Pkt::Tp(Tp { sub, addr: 1, ep, dir_in, nump: 0, seq: 0, ..Default::default() })
}

fn dph(ep: u8, seq: u8, len: u16) -> Dph {
    Dph { addr: 1, ep, seq, len, ..Default::default() }
}

/// The checker knows the device's stream endpoint (2) and isochronous endpoint (3, MaxPacketSize 64).
fn iso_stream_cfg(w: &mut W) {
    w.c.cfg.stream_eps = 1 << 2;
    w.c.cfg.stream_out_eps = 1 << 5;
    w.c.cfg.iso_eps = 1 << 3;
    w.c.cfg.iso_out_eps = 1 << 4;
    w.c.cfg.iso_mps = 64;
}


/// A host data packet of the OUT stream endpoint 5 (`len` payload bytes of value 3).
fn so_dp(w: &mut W, seq: u8, sid: u16, len: usize, pp: bool) {
    let s = w.dp(0, Dph { addr: 1, ep: 5, seq, len: len as u16, pp, sid, ..Default::default() }, &vec![3; len]);
    w.ack(0, s);
    w.flush();
}

/// A device TP on the OUT stream endpoint 5.
fn so_tp(w: &mut W, sub: u8, sid: u16, seq: u8, nump: u8, rty: bool) {
    let s = w.hp(1, Pkt::Tp(Tp { sub, addr: 1, ep: 5, dir_in: false, seq, nump, rty, sid, ..Default::default() }));
    w.ack(1, s);
    w.flush();
}

/// A deferred data packet header of the host (DF 1, hub depth 1, no payload).
fn so_deferred(w: &mut W) {
    let s = w.seq[0];
    w.seq[0] = (s + 1) & 7;
    let d = Dph { addr: 1, ep: 5, seq: 0, len: 0, sid: SID_PRIME, ..Default::default() };
    w.tx[0].hp(&hp_bytes(Pkt::Dp(d).to_dw(), Lcw { seq: s, hub: 1, df: true, ..Default::default() }));
    w.ack(0, s);
    w.flush();
}

/// Prime, NRDY(Prime), ERDY(stream 1), DP(1) with two packets, ACKs: the clean stream OUT exchange, ending in Idle.
fn so_clean(w: &mut W) {
    so_dp(w, 0, SID_PRIME, 0, false);
    so_tp(w, SUB_NRDY, SID_PRIME, 0, 0, false);
    so_tp(w, SUB_ERDY, 1, 0, 1, false);
    so_dp(w, 0, 1, 8, true);
    so_tp(w, SUB_ACK, 1, 1, 1, false);
    so_dp(w, 1, 1, 8, false);
    so_tp(w, SUB_ACK, 1, 2, 1, false);
}
/// ACK(Prime, NumP `nump`, PP 0) of the host on the stream endpoint; when `nump` > 0 the device answers NRDY(Prime).
fn prime(w: &mut W, nump: u8, no_answer: bool) {
    let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 2, dir_in: true, nump, sid: SID_PRIME, ..Default::default() }));
    w.ack(0, s);
    if !no_answer {
        let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_NRDY, addr: 1, ep: 2, dir_in: true, sid: SID_PRIME, ..Default::default() }));
        w.ack(1, s);
    }
    w.flush();
}

/// One isochronous IN service interval of endpoint 3: PING, PING_RESPONSE (when `ping`), ACK TP for two packets, two data packets with the given sequence numbers; `last` = (LPF of the
/// second packet, LPF of the first).
fn iso_interval(w: &mut W, ping: bool, seqs: (u8, u8), last: (bool, bool)) {
    if ping {
        let s = w.hp(0, tp(SUB_PING, 3, true));
        w.ack(0, s);
        let s = w.hp(1, tp(SUB_PINGRESP, 3, true));
        w.ack(1, s);
    }
    let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 3, dir_in: true, nump: 2, seq: 0, ..Default::default() }));
    w.ack(0, s);
    let s = w.dp(1, Dph { addr: 1, ep: 3, dir_in: true, seq: seqs.0, eob: last.1, len: 64, ..Default::default() }, &[7; 64]);
    w.ack(1, s);
    let s = w.dp(1, Dph { addr: 1, ep: 3, dir_in: true, seq: seqs.1, eob: last.0, len: 40, ..Default::default() }, &[8; 40]);
    w.ack(1, s);
    w.flush();
}

/// One isochronous OUT service interval of endpoint 4: two data packets (64 and 40 bytes) with the given sequence numbers; `last_lpf` = LPF of the second packet.
fn iso_out_interval(w: &mut W, seqs: (u8, u8), last_lpf: bool) {
    let s = w.dp(0, Dph { addr: 1, ep: 4, dir_in: false, seq: seqs.0, eob: false, len: 64, ..Default::default() }, &[7; 64]);
    w.ack(0, s);
    let s = w.dp(0, Dph { addr: 1, ep: 4, dir_in: false, seq: seqs.1, eob: last_lpf, len: 40, ..Default::default() }, &[8; 40]);
    w.ack(0, s);
    w.flush();
}

fn k(d: u8) -> (Sym, bool) {
    (Sym::k(d), false)
}

fn dat(d: u8) -> (Sym, bool) {
    (Sym::d(d), true)
}

fn raw(d: u8) -> (Sym, bool) {
    (Sym::d(d), false)
}

fn framing(s: u8) -> Vec<(Sym, bool)> {
    vec![k(s), k(s), k(s), k(EPF)]
}

/// A GET_DESCRIPTOR(Configuration) control read of `wlen` bytes whose data stage returns `data` (SETUP, ACK, ACK TP, data packet, host ACK, STATUS, device ACK), one clean transfer.
fn cfg_read(w: &mut W, wlen: u16, data: &[u8]) {
    let mut st = [0x80u8, 6, 0, 2, 0, 0, 0, 0];
    st[6..8].copy_from_slice(&wlen.to_le_bytes());
    let s = w.dp(0, Dph { setup: true, ..dph(0, 0, 8) }, &st);
    w.ack(0, s);
    let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 0, seq: 1, ..Default::default() }));
    w.ack(1, s);
    let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 0, seq: 0, nump: 1, ..Default::default() }));
    w.ack(0, s);
    let s = w.dp(1, dph(0, 0, data.len() as u16), data);
    w.ack(1, s);
    let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 0, seq: 1, ..Default::default() }));
    w.ack(0, s);
    let s = w.hp(0, tp(SUB_STATUS, 0, false));
    w.ack(0, s);
    let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 0, ..Default::default() }));
    w.ack(1, s);
    w.flush();
}

/// A well-formed configuration descriptor set: one interface, `eps` bulk endpoints each with a companion.
fn cfg_set(eps: u8) -> Vec<u8> {
    let mut v = vec![9, 2, 0, 0, 1, 1, 0, 0xc0, 0x32, 9, 4, 0, 0, eps, 0xff, 0, 0, 0];
    for i in 0..eps {
        v.extend_from_slice(&[7, 5, 0x81 + i, 2, 0, 4, 0, 6, 0x30, 0, 0, 0, 0]);
    }
    let n = v.len() as u16;
    v[2..4].copy_from_slice(&n.to_le_bytes());
    v
}

/// Run the negative for `rule`; returns the rule IDs the checker reported.
/// The revision a rule's negative runs under: the latest text, except for a rule that only the older texts hold (U3-C6: the latest text allows a SKP ordered set after an ITP or a link command).
fn rev_of(rule: Rule) -> usb3::rev::Rev {
    match rule {
        Rule::SkpPlacement => usb3::rev::Rev::R1_1,
        _ => usb3::rev::Rev::LATEST,
    }
}

fn neg(rule: Rule) -> (Vec<&'static str>, W) {
    let mut w = W::with_rev(rev_of(rule));
    let ids = match rule {
        Rule::SkpPlacement => {
            w.to_u0();
            // a SKP ordered set directly after an ITP (6.4.3.1 as printed lists TS1, TS2, LMP, TP, data packet payload and logical idle)
            let s = w.hp(0, Pkt::Itp { ts: 1, corr: 0 });
            w.tx[0].skp();
            w.ack(0, s);
            w.end()
        }
        Rule::DisabledExit => {
            // a hub's upstream port that follows the R1.0 exit table leaves eSS.Disabled on a USB 2.0 bus reset; R1.1 has no such exit
            use usb3::ess::{Ev, Kind};
            return (common::ess_run(Kind::HubUfp, usb3::rev::Rev::BASE, usb3::rev::Rev::LATEST, &[(100, Ev::Usb2BusReset)]), w);
        }
        Rule::RetimerExit => {
            // a re-timer that follows R1.0 (one timer, started when the handshake has completed at both receivers) starts Polling.RxEQ 20 us after the timer of the first port expired
            let log = usb3::retimer::SpeedDetect { hs: [Some(0), Some(20_000_000)], scd2: [None; 2], bursts: [Some(5_000_000); 2] };
            let mut c = usb3::retimer::RetimerChecker::new(usb3::rev::Rev::LATEST);
            c.observe(&log, log.due(usb3::rev::Rev::BASE), 200_000_000);
            return (c.rule_set(), w);
        }
        Rule::FwStatus => return (common::fw_run(true, true, &[common::fw_get(0, 1)], usb3::rev::Rev::LATEST), w),
        Rule::SkpCountX2 => return (common::x2skp(usb3::rev::Rev::LATEST, 0, 1), w),
        Rule::DecodeError => {
            w.to_u0();
            w.corrupt[0] = Some(0);
            w.run(20);
            w.end()
        }
        Rule::IdleScramble => {
            w.to_u0();
            w.tx[0].push_raw(Sym::d(0x55), true);
            w.run(20);
            w.end()
        }
        Rule::SkpInPacket => {
            w.to_u0();
            let b = hp_bytes(tp(SUB_ACK, 1, true).to_dw(), Lcw::default());
            let mut v = framing(SHP);
            v.extend(b[..4].iter().map(|&x| dat(x)));
            v.push(k(SKP));
            v.push(k(SKP));
            v.extend(b[4..].iter().map(|&x| dat(x)));
            w.raw(0, &v);
            w.flush();
            w.ack(0, 0);
            w.end()
        }
        Rule::SkpInterval => {
            w.auto_skp = false;
            w.to_u0();
            w.run(2000);
            w.end()
        }
        Rule::TseqSkp => {
            w.tx[0].tseq();
            w.tx[0].tseq();
            w.tx[0].skp();
            w.tx[0].tseq();
            w.end()
        }
        Rule::TsFormat => {
            let mut v = vec![k(COM), k(COM), k(COM), k(COM), raw(0), raw(0)];
            v.extend((0..10).map(|i| raw(if i == 3 { D10_2 } else { D5_2 })));
            w.raw(0, &v);
            w.end()
        }
        Rule::TseqFormat => {
            let mut v = vec![k(COM)];
            v.extend(TSEQ_BODY.iter().enumerate().map(|(i, &b)| raw(if i == 4 { b ^ 1 } else { b })));
            v.extend((0..16).map(|_| raw(D10_2)));
            w.raw(0, &v);
            w.end()
        }
        Rule::HotResetEntry => {
            w.to_u0();
            for _ in 0..5 {
                w.tx[0].ts(true, 1);
            }
            w.tx[0].ts(true, 0);
            w.end()
        }
        Rule::StaleAddress => {
            w.to_u0();
            // a clean Hot Reset (18 TS2 with Reset, then 6 without, idle) ...
            for d in 0..2 {
                for _ in 0..18 {
                    w.tx[d].ts(true, 1);
                }
                for _ in 0..6 {
                    w.tx[d].ts(true, 0);
                }
                for _ in 0..24 {
                    w.tx[d].idle();
                }
            }
            w.flush();
            w.seq = [0; 2];
            w.advertise();
            // ... after which the device still answers with its old address (1; the reset device has address 0)
            let s = w.hp(1, tp(SUB_ACK, 1, true));
            w.ack(1, s);
            w.end()
        }
        Rule::TseqCount => {
            w.tx[0].tseq();
            w.tx[0].tseq();
            w.tx[0].ts(false, 0);
            w.end()
        }
        Rule::FramingSet => {
            w.to_u0();
            w.raw(0, &[k(SHP), k(SHP), k(SLC), k(EPF)]);
            w.end()
        }
        Rule::HeaderLength => {
            w.to_u0();
            let mut v = framing(SHP);
            v.extend((0..5).map(|i| dat(i as u8)));
            v.push(k(BRST));
            w.raw(0, &v);
            w.end()
        }
        Rule::DppFollowsDph => {
            w.to_u0();
            let s = w.hp(0, Pkt::Dp(dph(1, 0, 4)));
            w.ack(0, s);
            w.end()
        }
        Rule::LcWords => {
            w.to_u0();
            let mut v = framing(SLC);
            for x in Lc::Lup.word().to_le_bytes().into_iter().chain(Lc::Ldn.word().to_le_bytes()) {
                v.push(dat(x));
            }
            w.raw(1, &v);
            w.end()
        }
        Rule::Crc16 => {
            w.to_u0();
            let mut b = hp_bytes(tp(SUB_ACK, 1, true).to_dw(), Lcw::default());
            b[12] ^= 0xff;
            w.tx[0].hp(&b);
            w.ack(0, 0);
            w.end()
        }
        Rule::Crc5Lcw => {
            w.to_u0();
            let mut b = hp_bytes(tp(SUB_ACK, 1, true).to_dw(), Lcw::default());
            b[15] ^= 0x80;
            w.tx[0].hp(&b);
            w.ack(0, 0);
            w.end()
        }
        Rule::Crc5Lc => {
            w.to_u0();
            w.tx[1].lc(Lc::Lup.word() ^ 0x8000);
            w.end()
        }
        Rule::Crc32 => {
            w.to_u0();
            let b = hp_bytes(Pkt::Dp(dph(1, 0, 4)).to_dw(), Lcw::default());
            w.tx[0].hp(&b);
            w.tx[0].dpp(&[1, 2, 3, 4], crc32(&[1, 2, 3, 4]) ^ 1, false);
            w.ack(0, 0);
            w.end()
        }
        Rule::Reserved => {
            w.to_u0();
            let mut dw = tp(SUB_ACK, 1, true).to_dw();
            dw[1] |= 1 << 5;
            let b = hp_bytes(dw, Lcw::default());
            w.tx[0].hp(&b);
            w.ack(0, 0);
            w.end()
        }
        Rule::DataLength => {
            w.to_u0();
            let s = w.dp(0, dph(1, 0, 5), &[1, 2, 3, 4]);
            w.ack(0, s);
            w.end()
        }
        Rule::HeaderSeq => {
            w.to_u0();
            let s = w.hp(0, tp(SUB_ACK, 1, true));
            w.ack(0, s);
            w.flush();
            w.hp_seq(0, tp(SUB_ACK, 1, true), 2, false);
            w.end()
        }
        Rule::AckSeq => {
            w.to_u0();
            w.hp(0, tp(SUB_ACK, 1, true));
            w.flush();
            w.lc(1, Lc::Good(3));
            w.end()
        }
        Rule::CreditIndex => {
            w.to_u0();
            let s = w.hp(0, tp(SUB_ACK, 1, true));
            w.flush();
            w.lc(1, Lc::Good(s));
            w.lc(1, Lc::Lcrd(1));
            w.end()
        }
        Rule::CreditOverrun => {
            w.to_u0();
            for _ in 0..5 {
                w.hp(0, tp(SUB_ACK, 1, true));
            }
            w.end()
        }
        Rule::CreditOverflow => {
            w.to_u0();
            w.lc(1, Lc::Lcrd(0));
            w.end()
        }
        Rule::Advertisement => {
            w.to_idle();
            w.lc(0, Lc::Good(7));
            for x in 0..4 {
                w.lc(0, Lc::Lcrd(x));
                w.lc(1, Lc::Lcrd(x));
            }
            w.flush();
            w.hp(0, tp(SUB_ACK, 1, true));
            w.end()
        }
        Rule::HubDppRetry => {
            w.c = usb3::checker::Checker::new(usb3::checker::CheckCfg { tseq_sets: common::TSEQ_SETS, hub_ports: [false, true], ..Default::default() });
            w.to_u0();
            let dph = Dph { addr: 5, ep: 1, dir_in: true, len: 4, ..Default::default() };
            let rq = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 5, ep: 1, dir_in: true, nump: 1, ..Default::default() }));
            w.ack(0, rq);
            let s = w.dp(1, dph, &[1, 2, 3, 4]);
            w.flush();
            w.lc(0, Lc::Lbad);
            w.flush();
            w.lc(1, Lc::Lrty);
            w.hp_seq(1, Pkt::Dp(dph), s, true);
            w.tx[1].dpp(&[1, 2, 3, 4], crc32(&[1, 2, 3, 4]), false);
            w.end()
        }
        Rule::Retry => {
            w.to_u0();
            w.lc(0, Lc::Lrty);
            w.end()
        }
        Rule::AckLatency => {
            w.to_u0();
            let s = w.hp(0, tp(SUB_ACK, 1, true));
            w.flush();
            w.run(1500);
            w.ack(0, s);
            w.end()
        }
        Rule::LinkAlive => {
            w.to_u0();
            w.run(8000);
            w.end()
        }
        Rule::PmHandshake => {
            w.to_u0();
            w.lc(0, Lc::GoU1);
            w.flush();
            w.run(3000);
            w.end()
        }
        Rule::PmPrecondition => {
            w.to_u0();
            w.hp(0, tp(SUB_ACK, 1, true));
            w.flush();
            w.enter_u1();
            w.end()
        }
        Rule::ActiveTimeout => return (compneg::active_timeout(), w),
        Rule::PollTimeout => return (compneg::poll_timeout(), w),
        Rule::CompPattern => return (compneg::comp_pattern(), w),
        Rule::CompSequence => return (compneg::comp_sequence(), w),
        Rule::CompEntry => return (compneg::comp_entry(), w),
        Rule::LfpsPolling => {
            w.burst(0, 100);
            w.end()
        }
        Rule::LfpsExit => {
            w.to_u0();
            w.enter_u1();
            w.t += 2000;
            w.burst(0, 200);
            w.end()
        }
        Rule::LfpsPing => {
            w.to_u0();
            w.enter_u1();
            w.t += 200;
            w.burst(1, 120);
            w.end()
        }
        Rule::ExitResponse => {
            w.to_u0();
            w.enter_u1();
            w.t += 2000;
            w.burst(0, 600);
            w.c.advance(w.t + 1_100_000);
            w.end()
        }
        Rule::U3Entry => {
            w.to_u0();
            // an upstream port requests U3 (the rest of the handshake is clean)
            w.lc(1, Lc::GoU3);
            w.flush();
            w.lc(0, Lc::Lau);
            w.flush();
            w.fill = [false; 2];
            w.lc(1, Lc::Lpma);
            w.flush();
            w.end()
        }
        Rule::U1MinResidency => {
            w.to_u0();
            w.enter_u1();
            w.t += 100;
            w.burst(0, 600);
            w.t += 600;
            w.burst(1, 600);
            w.end()
        }
        Rule::FunctionWake => {
            w.to_u0();
            let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_DEVNOTIF, addr: 1, ntype: NOTIF_FUNCTION_WAKE, ..Default::default() }));
            w.ack(1, s);
            w.end()
        }
        Rule::WarmResetLfps => {
            // scaled limits (defined here): class 1000 ticks, tReset 2000..3000 ticks, detection 500 ticks
            w.c.cfg.warm_class = 1000;
            w.c.cfg.treset = (2000, 3000);
            w.c.cfg.treset_delay = (1100, 1300);
            w.to_u0();
            w.flush();
            w.fill = [false; 2];
            // the downstream burst (1500 ticks) is too short; the upstream port answers in time (at 1200 ticks) and ends with it
            w.force_lfps[0] = true;
            w.run(1200);
            w.force_lfps[1] = true;
            w.run(300);
            w.force_lfps[0] = false;
            w.run(2);
            w.force_lfps[1] = false;
            w.run(10);
            w.end()
        }
        Rule::WarmResetDetect => {
            w.c.cfg.warm_class = 1000;
            w.c.cfg.treset = (2000, 3000);
            w.c.cfg.treset_delay = (1100, 1300);
            w.to_u0();
            w.flush();
            // the downstream port signals a Warm Reset of the right length, the upstream port never declares its detection
            w.fill = [false; 2];
            w.force_lfps[0] = true;
            w.run(2500);
            w.force_lfps[0] = false;
            w.run(10);
            w.end()
        }
        Rule::UxEnable => {
            // the device requests U1 on its own although the host never set U1_ENABLE; the rest of the handshake is clean
            w.to_u0();
            w.lc(1, Lc::GoU1);
            w.flush();
            w.lc(0, Lc::Lau);
            w.flush();
            w.fill = [false; 2];
            w.lc(1, Lc::Lpma);
            w.flush();
            w.end()
        }
        Rule::PingResponse => {
            // the device answers a PING of endpoint 3 with a PING_RESPONSE that names endpoint 2
            iso_stream_cfg(&mut w);
            w.to_u0();
            let s = w.hp(0, tp(SUB_PING, 3, true));
            w.ack(0, s);
            let s = w.hp(1, tp(SUB_PINGRESP, 2, true));
            w.ack(1, s);
            w.end()
        }
        Rule::PingBeforeIso => {
            // an isochronous ACK TP without a PING / PING_RESPONSE before it; the interval itself is clean
            iso_stream_cfg(&mut w);
            w.to_u0();
            iso_interval(&mut w, false, (0, 1), (true, false));
            w.end()
        }
        Rule::IsoSeq => {
            iso_stream_cfg(&mut w);
            w.to_u0();
            iso_interval(&mut w, true, (0, 2), (true, false));
            w.end()
        }
        Rule::IsoLpf => {
            // the last data packet of the interval has LPF 0 (and is short)
            iso_stream_cfg(&mut w);
            w.to_u0();
            iso_interval(&mut w, true, (0, 1), (false, false));
            w.end()
        }
        Rule::IsoOutSeq => {
            iso_stream_cfg(&mut w);
            w.to_u0();
            iso_out_interval(&mut w, (0, 2), true);
            w.end()
        }
        Rule::IsoOutLpf => {
            // the last data packet of the interval has LPF 0 (and is short)
            iso_stream_cfg(&mut w);
            w.to_u0();
            iso_out_interval(&mut w, (0, 1), false);
            w.end()
        }
        Rule::LdmFormat => {
            w.to_u0();
            // a TS Request with a Response Delay
            let s = w.hp(1, Pkt::Lmp(usb3::hdr::Lmp::ldm(0, 0, 7)));
            w.ack(1, s);
            w.end()
        }
        Rule::LdmExchange => {
            w.to_u0();
            // a TS Response without a TS Request
            let s = w.hp(0, Pkt::Lmp(usb3::hdr::Lmp::ldm(1, 0, 3)));
            w.ack(0, s);
            w.end()
        }
        Rule::ItpFields => {
            w.to_u0();
            let s = w.hp(0, Pkt::Itp { ts: 7500 << 14 | 1, corr: 0 });
            w.ack(0, s);
            w.end()
        }
        Rule::IsoBurst => {
            // an ACK TP for one packet, the device answers with two
            iso_stream_cfg(&mut w);
            w.to_u0();
            let s = w.hp(0, tp(SUB_PING, 3, true));
            w.ack(0, s);
            let s = w.hp(1, tp(SUB_PINGRESP, 3, true));
            w.ack(1, s);
            let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 3, dir_in: true, nump: 1, seq: 0, ..Default::default() }));
            w.ack(0, s);
            let s = w.dp(1, Dph { addr: 1, ep: 3, dir_in: true, seq: 0, eob: false, len: 64, ..Default::default() }, &[7; 64]);
            w.ack(1, s);
            let s = w.dp(1, Dph { addr: 1, ep: 3, dir_in: true, seq: 1, eob: true, len: 40, ..Default::default() }, &[8; 40]);
            w.ack(1, s);
            w.flush();
            w.end()
        }
        Rule::IsoOutNoHandshake => {
            // a clean interval, then an ACK TP of the device for the isochronous OUT endpoint
            iso_stream_cfg(&mut w);
            w.to_u0();
            iso_out_interval(&mut w, (0, 1), true);
            let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 4, dir_in: false, seq: 2, nump: 1, ..Default::default() }));
            w.ack(1, s);
            w.end()
        }
        Rule::StreamId => {
            iso_stream_cfg(&mut w);
            w.to_u0();
            prime(&mut w, 1, false);
            let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_ERDY, addr: 1, ep: 2, dir_in: true, nump: 1, sid: 0, ..Default::default() }));
            w.ack(1, s);
            w.end()
        }
        Rule::StreamState => {
            // a data packet of Stream 1 although no stream was started
            iso_stream_cfg(&mut w);
            w.to_u0();
            prime(&mut w, 1, false);
            let s = w.dp(1, Dph { addr: 1, ep: 2, dir_in: true, seq: 0, eob: true, len: 4, sid: 1, ..Default::default() }, &[1, 2, 3, 4]);
            w.ack(1, s);
            w.end()
        }
        Rule::StreamRetry => {
            // Prime, ERDY(Stream 1), ACK, a data packet (EOB 0), then the host's ACK has NumP 0, PP 0 (it exits Move Data) and Retry set
            iso_stream_cfg(&mut w);
            w.to_u0();
            prime(&mut w, 1, false);
            let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_ERDY, addr: 1, ep: 2, dir_in: true, nump: 1, sid: 1, ..Default::default() }));
            w.ack(1, s);
            let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 2, dir_in: true, nump: 1, pp: true, sid: 1, ..Default::default() }));
            w.ack(0, s);
            let s = w.dp(1, Dph { addr: 1, ep: 2, dir_in: true, seq: 0, eob: false, len: 4, sid: 1, ..Default::default() }, &[1, 2, 3, 4]);
            w.ack(1, s);
            let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 2, dir_in: true, seq: 0, nump: 0, pp: false, rty: true, sid: 1, ..Default::default() }));
            w.ack(0, s);
            w.flush();
            w.end()
        }
        Rule::PrimeAck => {
            // ACK(Prime) with NumP 0
            iso_stream_cfg(&mut w);
            w.to_u0();
            prime(&mut w, 0, true);
            w.end()
        }
        Rule::StreamOutState => {
            // an ERDY proposing a stream although the pipe was never primed (Disabled)
            iso_stream_cfg(&mut w);
            w.to_u0();
            so_tp(&mut w, SUB_ERDY, 1, 0, 1, false);
            w.end()
        }
        Rule::StreamOutFields => {
            // DP(Prime) with a payload and PP 1; the device answers NRDY(Prime) as it should
            iso_stream_cfg(&mut w);
            w.to_u0();
            so_dp(&mut w, 0, SID_PRIME, 4, true);
            so_tp(&mut w, SUB_NRDY, SID_PRIME, 0, 0, false);
            w.end()
        }
        Rule::HubDelay | Rule::HubRoute | Rule::DownLinkStateChange | Rule::DeferredHeader | Rule::ItpRegen | Rule::PayloadAbort | Rule::PortReset | Rule::PmTimer | Rule::ResetProp | Rule::StatusChange | Rule::RemoteWake | Rule::HeaderBuffer | Rule::SspArbitration => hubneg::run(rule),
        Rule::DeferredDepth => {
            // a deferred transaction packet (a hub is part of the topology) with Hub Depth 5
            iso_stream_cfg(&mut w);
            w.c.cfg.hub = true;
            w.to_u0();
            let s = w.seq[0];
            w.seq[0] = (s + 1) & 7;
            let t = Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 2, dir_in: true, nump: 0, sid: 1, ..Default::default() });
            w.tx[0].hp(&hp_bytes(t.to_dw(), Lcw { seq: s, hub: 5, df: true, ..Default::default() }));
            w.ack(0, s);
            w.flush();
            w.end()
        }
        Rule::DeferredBit => {
            // a deferred header in a topology without a hub
            iso_stream_cfg(&mut w);
            w.to_u0();
            so_deferred(&mut w);
            w.end()
        }
        Rule::UxExitTimer => {
            // scaled Ux_EXIT_TIMER (defined here): 200 us, so the port may keep sending for 300 us after its exit LFPS; it sends symbols 320 us after, link never in U0
            w.c.cfg.ux_exit_ps = 200_000_000;
            w.to_u0();
            w.enter_u1();
            w.t += 2000;
            w.burst(0, 600);
            w.t += 100;
            w.burst(1, 600);
            w.t += 160_000;
            w.tx[0].ts(false, 0);
            w.run(40);
            w.end()
        }
        Rule::PmEntryTimer => {
            // the port that sent LAU answers an LFPS exit 200 ns after its LAU although no LPMA came (PM_ENTRY_TIMER is 8 us)
            w.to_u0();
            w.lc(0, Lc::GoU1);
            w.flush();
            w.lc(1, Lc::Lau);
            w.flush();
            w.fill = [false; 2];
            w.t += 100;
            w.burst(1, 600);
            w.end()
        }
        Rule::U3Attempts => {
            // four LGO_U3 in a row, none completed by an LPMA (the LAU was on the line each time)
            w.to_u0();
            for _ in 0..4 {
                w.lc(0, Lc::GoU3);
                w.flush();
                w.lc(1, Lc::Lau);
                w.flush();
                // the requester's PM_LC_TIMER runs out: Recovery (TS1, TS2, idle) and back to U0
                w.fill = [false; 2];
                for d in 0..2 {
                    for _ in 0..12 {
                        w.tx[d].ts(false, 0);
                    }
                    for _ in 0..24 {
                        w.tx[d].ts(true, 0);
                    }
                    for _ in 0..24 {
                        w.tx[d].idle();
                    }
                }
                w.flush();
                w.fill = [true; 2];
                w.advertise();
            }
            w.end()
        }
        Rule::UxSilence => {
            w.to_u0();
            w.enter_u1();
            w.run(100);
            w.tx[0].ts(false, 0);
            w.end()
        }
        Rule::LmpFormat => {
            w.to_u0();
            let l = Lmp { sub: LMP_PORT_CAP, w0: 1, dw1: 2 << 16, dw2: 0 };
            let s = w.hp(1, Pkt::Lmp(l));
            w.ack(1, s);
            w.end()
        }
        Rule::PortConfigTime => {
            w.c.cfg.portcap_timeout = 20_000;
            w.to_u0();
            w.run_alive(21_000);
            w.end()
        }
        Rule::DataSeq => {
            w.to_u0();
            let s = w.dp(0, dph(1, 0, 4), &[1, 2, 3, 4]);
            w.ack(0, s);
            w.flush();
            let s = w.dp(0, dph(1, 2, 4), &[1, 2, 3, 4]);
            w.ack(0, s);
            w.end()
        }
        Rule::TpDirection => {
            w.to_u0();
            let s = w.hp(1, tp(SUB_STATUS, 0, false));
            w.ack(1, s);
            w.end()
        }
        Rule::DescTotalLength => {
            // wTotalLength says 44 although the device returns the whole 61 byte set for a read of 255 bytes
            w.to_u0();
            let mut d = cfg_set(3);
            d[2] = 44;
            cfg_read(&mut w, 255, &d);
            w.end()
        }
        Rule::DescNumInterfaces => {
            w.to_u0();
            let mut d = cfg_set(2);
            d[4] = 2;
            cfg_read(&mut w, 255, &d);
            w.end()
        }
        Rule::DescNumEndpoints => {
            w.to_u0();
            let mut d = cfg_set(3);
            d[13] = 2;
            cfg_read(&mut w, 255, &d);
            w.end()
        }
        Rule::DescCompanion => {
            // the second endpoint descriptor is followed by the next endpoint descriptor instead of a companion (the set stays self-consistent otherwise)
            w.to_u0();
            let mut d = cfg_set(3);
            d.drain(18 + 13 + 7..18 + 26);
            let n = d.len() as u16;
            d[2..4].copy_from_slice(&n.to_le_bytes());
            cfg_read(&mut w, 255, &d);
            w.end()
        }
        Rule::DescEpSize => {
            // an isochronous endpoint with wMaxPacketSize 64 and bMaxBurst 1 (Table 9-24 wants 1024), the set otherwise consistent
            w.to_u0();
            let mut d = cfg_set(1);
            d[18 + 3] = 1;
            d[18 + 4] = 64;
            d[18 + 5] = 0;
            d[18 + 9] = 1;
            cfg_read(&mut w, 255, &d);
            w.end()
        }
        Rule::SetupPacket => {
            w.to_u0();
            let s = w.dp(0, Dph { setup: true, ..dph(0, 0, 4) }, &[1, 2, 3, 4]);
            w.ack(0, s);
            w.end()
        }
        Rule::ResponseTime => {
            w.to_u0();
            let s = w.hp(0, tp(SUB_STATUS, 0, false));
            w.ack(0, s);
            w.flush();
            w.run(600);
            let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 0, seq: 1, ..Default::default() }));
            w.ack(1, s);
            w.end()
        }
        Rule::RetryAfterNrdy => {
            w.to_u0();
            let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_NRDY, addr: 1, ep: 1, dir_in: true, ..Default::default() }));
            w.ack(1, s);
            w.flush();
            // the host retries although the endpoint answered NRDY
            let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 1, dir_in: true, nump: 1, seq: 0, rty: true, ..Default::default() }));
            w.ack(0, s);
            w.end()
        }
        Rule::ItpInterval => {
            w.to_u0();
            let s = w.hp(0, Pkt::Itp { ts: 1, corr: 0 });
            w.ack(0, s);
            w.flush();
            w.run(5000);
            let s = w.hp(0, Pkt::Itp { ts: 2, corr: 0 });
            w.ack(0, s);
            w.end()
        }
        Rule::BlockHeader | Rule::SyncInterval | Rule::TsSymbols | Rule::SkpBlock | Rule::SdsOrder => return (gen2_neg(rule), w),
        Rule::ScdFormat | Rule::ScdEnd | Rule::ScdOrder | Rule::LbpmFormat | Rule::LbpmFields | Rule::CapMatch | Rule::NegRate => return (negneg::neg_rule(rule), w),
        Rule::DphReplica | Rule::NullCrc | Rule::BlockAlign | Rule::SkpRxEq | Rule::ScramblingMode | Rule::TsxIgnore => return (gen2neg::neg2(rule), w),
        Rule::BhRecovery => return (bhneg::neg_rule(rule), w),
        Rule::LaneSkew | Rule::OsLanes | Rule::LaneSeed | Rule::ConfigLane | Rule::LaneHeader => return (lanesneg::neg_rule(rule), w),
        Rule::BertFormat | Rule::BertData | Rule::BertCount | Rule::BertLoop | Rule::LoopExit | Rule::LoopBlocks | Rule::LoopSkp | Rule::LoopbackDomain => return (loopneg::neg_rule(rule), w),
    };
    (ids, w)
}

/// Gen 2 negatives on the block-stream checker.
fn gen2_neg(rule: Rule) -> Vec<&'static str> {
    let mut tx = Gen2Tx::new(SEED_LANE0);
    let mut c = Gen2Checker::new(SEED_LANE0);
    let feed = |c: &mut Gen2Checker, b: Block| c.block(b.hdr, &b.sym);
    match rule {
        Rule::BlockHeader => {
            let b = tx.data(&[0; 16]);
            c.block(0b0101, &b.sym);
        }
        Rule::SyncInterval => {
            for _ in 0..40 {
                let b = tx.ts1(0);
                feed(&mut c, b);
            }
        }
        Rule::TsSymbols => {
            let mut b = tx.ts1(0);
            b.sym[7] ^= 0x10;
            feed(&mut c, b);
        }
        Rule::SkpBlock => {
            let mut b = tx.skp(5);
            b.sym[22] ^= 0x04;
            feed(&mut c, b);
        }
        Rule::SdsOrder => {
            let b = tx.sds();
            feed(&mut c, b);
            let b = tx.ts2(0);
            feed(&mut c, b);
        }
        _ => unreachable!(),
    }
    c.rule_set()
}

#[test]
fn every_rule_has_a_negative_that_reports_exactly_its_own_id() {
    let mut n = 0;
    for r in Rule::ALL {
        let (ids, w) = neg(*r);
        if ids != vec![r.id()] {
            w.show();
        }
        assert_eq!(ids, vec![r.id()], "{r:?}: a defect of this rule must be reported by this ID and no other");
        n += 1;
    }
    eprintln!("{n} negative tests, every rule reported by its own ID alone");
    assert_eq!(n, Rule::ALL.len());
}

#[test]
fn clean_configuration_reads_report_nothing() {
    // the host's first look at the 9 byte header, then the whole set (wLength larger than the set, and equal to it)
    let full = cfg_set(3).len();
    for (wlen, n) in [(9u16, 9usize), (255, full), (full as u16, full)] {
        let mut w = W::new();
        w.to_u0();
        let d = cfg_set(3);
        cfg_read(&mut w, wlen, &d[..n]);
        assert_eq!(w.end(), Vec::<&str>::new(), "wLength {wlen}");
    }
}

#[test]
fn clean_stream_out_exchanges_report_nothing() {
    // Prime / ERDY / two packets / terminating ACK, then a deferred header (hub present) returning the pipe to Idle, a second stream whose burst ends with ACK NumP 0 and
    // resumes at the next ERDY, a retry, and a rejected proposal (NoStream)
    let mut w = W::new();
    iso_stream_cfg(&mut w);
    w.c.cfg.hub = true;
    w.to_u0();
    so_clean(&mut w);
    so_deferred(&mut w);
    so_tp(&mut w, SUB_ERDY, 2, 0, 1, false);
    so_dp(&mut w, 2, 2, 8, true);
    so_tp(&mut w, SUB_ACK, 2, 2, 1, true); // retry: the same packet again
    so_dp(&mut w, 2, 2, 8, true);
    so_tp(&mut w, SUB_ACK, 2, 3, 1, false);
    so_dp(&mut w, 3, 2, 8, true);
    so_tp(&mut w, SUB_ACK, 2, 4, 0, false); // the device's buffer is full: burst end, Idle
    so_tp(&mut w, SUB_ERDY, 2, 0, 1, false);
    so_dp(&mut w, 4, 2, 8, false);
    so_tp(&mut w, SUB_ACK, 2, 5, 1, false);
    so_tp(&mut w, SUB_ERDY, 3, 0, 1, false);
    so_dp(&mut w, 5, SID_NOSTREAM, 0, false);
    so_tp(&mut w, SUB_NRDY, SID_NOSTREAM, 0, 0, false);
    w.run_alive(100);
    assert_eq!(w.end(), Vec::<&str>::new());
}

#[test]
fn the_rust_device_descriptor_is_self_consistent() {
    let d = usb3::proto::config_descriptor();
    assert_eq!(u16::from_le_bytes([d[2], d[3]]) as usize, d.len());
    assert_eq!(d.len(), usb3::proto::CONFIG_LEN as usize);
    assert_eq!(d[13], 6, "bNumEndpoints: bulk OUT 1, bulk IN 1, stream IN 2, iso IN 3, iso OUT 4, stream OUT 5");
}

#[test]
fn a_clean_stream_reports_nothing() {
    let mut w = W::new();
    w.to_u0();
    let s = w.hp(0, tp(SUB_ACK, 1, true));
    w.ack(0, s);
    w.flush();
    w.run_alive(3000);
    assert_eq!(w.end(), Vec::<&str>::new());
    let _ = LineItem::Idle;
}

#[test]
fn a_clean_negotiation_reports_nothing_and_is_read_as_gen2() {
    let (n, end) = negneg::Plan::healthy().build();
    let (ids, c) = n.run(end);
    for v in &c.v {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    assert_eq!(ids, Vec::<&str>::new());
    assert!(c.is_gen2());
}

/// The sequence numbers of an endpoint belong to one device: a data packet for another device address (a second device behind a hub) starts at 0 again.
#[test]
fn a_second_device_address_starts_the_endpoint_sequence_afresh() {
    let mut w = W::new();
    w.to_u0();
    let s = w.dp(0, dph(1, 0, 4), &[1, 2, 3, 4]);
    w.ack(0, s);
    w.flush();
    let mut d = dph(1, 0, 4);
    d.addr += 1;
    let s = w.dp(0, d, &[1, 2, 3, 4]);
    w.ack(0, s);
    w.flush();
    assert_eq!(w.end(), Vec::<&str>::new());
}
