// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The versioned rules of the USB 2.0 core: the same bus run under the unamended text (`Rev::BASE`) and with the errata / ECNs
//! (`Rev::LATEST`, or one document at a time) gives the verdicts `docs/ref/usb2/versions.md` lists. Each test pairs the revision that
//! accepts a behaviour with the one that does not, at the limit.

use usb::checker::CheckerCfg;
use usb::desc::{Descriptors, EpDesc, EpType, Setup, dtype};
use usb::line::{Speed, Src};
use usb::pkt::{Packet, Pid};
use usb::rev::{Ecn, Rev};
use usb::wire::Wire;
use usb::{Ps, Rule};

const H: Src = Src::Host;
const D: Src = Src::Device;
const US: Ps = 1_000_000;

fn cfg(sp: Speed, rev: Rev, interval: u8) -> CheckerCfg {
    let mut c = CheckerCfg::new(sp);
    c.dev_addr = 5;
    c.rev = rev;
    let bulk_out = EpDesc { address: 0x01, ty: EpType::Bulk, max_packet: 512, interval };
    c.eps = vec![bulk_out, EpDesc { address: 0x81, ..bulk_out }];
    c
}

fn rules(w: &mut Wire) -> Vec<Rule> {
    let t = w.t.max(w.last_end) + 1_000_000_000;
    w.chk.finish(t);
    w.chk.rules()
}

fn ping(w: &mut Wire, resp: Pid) {
    w.send(H, &Packet::token(Pid::Ping, 5, 1), 100.0);
    w.send(D, &Packet::Handshake(resp), 24.0);
}

fn out_nak(w: &mut Wire) {
    w.send(H, &Packet::token(Pid::Out, 5, 1), 100.0);
    w.send(H, &Packet::data(Pid::Data0, &[1]), 100.0);
    w.send(D, &Packet::Handshake(Pid::Nak), 24.0);
}

#[test]
fn ping_stall_arrived_with_the_errata_of_2000_12() {
    for (rev, stall_ok) in [(Rev::BASE, false), (Rev::BASE.with(Ecn::Errata2000), true), (Rev::LATEST, true)] {
        let mut w = Wire::new(cfg(Speed::Hs, rev, 0));
        ping(&mut w, Pid::Stall);
        let r = rules(&mut w);
        assert_eq!(r.is_empty(), stall_ok, "{rev:?}: {r:?}");
        if !stall_ok {
            assert_eq!(r, vec![Rule::HandshakeKind]);
        }
        // ACK and NAK after PING are fine in every revision (the bInterval 0 endpoint is not subject to the NAK rate for a PING NAK
        // from the errata on; before it the NAK counts, which the next test covers)
        let mut w = Wire::new(cfg(Speed::Hs, rev, 0));
        ping(&mut w, Pid::Ack);
        assert!(rules(&mut w).is_empty());
    }
}

#[test]
fn a_nak_to_a_ping_counts_against_the_nak_rate_only_before_the_errata() {
    // bInterval 0 says "never NAKs": a NAK to PING is a violation of the base text and legal after the errata (8.5.1.1)
    let mut w = Wire::new(cfg(Speed::Hs, Rev::BASE, 0));
    ping(&mut w, Pid::Nak);
    assert_eq!(rules(&mut w), vec![Rule::NakRate]);
    let mut w = Wire::new(cfg(Speed::Hs, Rev::BASE.with(Ecn::Errata2000), 0));
    ping(&mut w, Pid::Nak);
    assert!(rules(&mut w).is_empty());
    // a NAK to an OUT is a violation in every revision
    for rev in [Rev::BASE, Rev::LATEST] {
        let mut w = Wire::new(cfg(Speed::Hs, rev, 0));
        out_nak(&mut w);
        assert_eq!(rules(&mut w), vec![Rule::NakRate], "{rev:?}");
    }
}

#[test]
fn the_nak_rate_window_is_binterval_microframes_to_the_microframe() {
    for (gap, ok) in [(3u64, false), (4, true), (5, true)] {
        let mut w = Wire::new(cfg(Speed::Hs, Rev::LATEST, 4));
        for uf in 0..=gap {
            w.send_at(H, &Packet::Sof { frame: 1 }, 100 * US + uf * 125 * US);
            if uf == 0 || uf == gap {
                out_nak(&mut w);
            }
        }
        let r = rules(&mut w);
        assert_eq!(r.is_empty(), ok, "gap {gap}: {r:?}");
    }
    // bInterval 1: every microframe may carry one NAK, two in one microframe may not
    let mut w = Wire::new(cfg(Speed::Hs, Rev::LATEST, 1));
    w.send_at(H, &Packet::Sof { frame: 1 }, 100 * US);
    out_nak(&mut w);
    w.send_at(H, &Packet::Sof { frame: 1 }, 225 * US);
    out_nak(&mut w);
    assert!(rules(&mut w).is_empty());
    out_nak(&mut w);
    assert_eq!(rules(&mut w), vec![Rule::NakRate]);
}

/// A control read of `bytes` at `hs` (100 / 24 bit gaps) or full speed (4 bit gaps): SETUP, IN packets of `mps`, zero-length status.
fn control_read(w: &mut Wire, setup: Setup, bytes: &[u8], mps: usize, hs: bool) {
    let (hg, rg) = if hs { (100.0, 24.0) } else { (4.0, 4.0) };
    w.send(H, &Packet::token(Pid::Setup, 5, 0), 100.0);
    w.send(H, &Packet::data(Pid::Data0, &setup.bytes()), hg);
    w.send(D, &Packet::Handshake(Pid::Ack), rg);
    let mut bit = true;
    let mut chunks: Vec<&[u8]> = bytes.chunks(mps).collect();
    if bytes.len().is_multiple_of(mps) {
        chunks.push(&[]);
    }
    for c in chunks {
        w.send(H, &Packet::token(Pid::In, 5, 0), hg);
        w.send(D, &Packet::data(if bit { Pid::Data1 } else { Pid::Data0 }, c), rg);
        w.send(H, &Packet::Handshake(Pid::Ack), rg);
        bit = !bit;
    }
    w.send(H, &Packet::token(Pid::Out, 5, 0), hg);
    w.send(H, &Packet::data(Pid::Data1, &[]), hg);
    w.send(D, &Packet::Handshake(Pid::Ack), rg);
}

fn read_device(w: &mut Wire, bcd: u16) {
    let hs = w.speed == Speed::Hs;
    let mut d = Descriptors::bulk_loopback(64, false).device();
    d[2] = bcd as u8;
    d[3] = (bcd >> 8) as u8;
    d[7] = 64;
    control_read(w, Setup::get_descriptor(dtype::DEVICE, 0, 18), &d, 64, hs);
}

#[test]
fn bcd_usb_follows_the_errata_lpm_and_double_iso() {
    let run = |sp: Speed, rev: Rev, bcd: u16, eusb: bool| {
        let mut c = cfg(sp, rev, 0);
        c.eusb2_native = eusb;
        let mut w = Wire::new(c);
        read_device(&mut w, bcd);
        rules(&mut w)
    };
    // base text: a full-speed device may report anything (1.1 devices exist); a high-speed one reports 0200H
    assert!(run(Speed::Fs, Rev::BASE, 0x0110, false).is_empty());
    assert_eq!(run(Speed::Fs, Rev::BASE.with(Ecn::Errata2002), 0x0110, false), vec![Rule::BcdUsb]);
    assert_eq!(run(Speed::Hs, Rev::BASE, 0x0201, false), vec![Rule::BcdUsb]);
    assert!(run(Speed::Hs, Rev::LATEST, 0x0201, false).is_empty());
    assert!(run(Speed::Hs, Rev::LATEST, 0x0200, false).is_empty());
    assert!(run(Speed::Hs, Rev::LATEST, 0x0210, false).is_empty());
    // 0220H: only a directly connected inbox native eUSB2 device (Double Isochronous IN ECN)
    assert_eq!(run(Speed::Hs, Rev::LATEST, 0x0220, false), vec![Rule::BcdUsb]);
    assert!(run(Speed::Hs, Rev::LATEST, 0x0220, true).is_empty());
    assert_eq!(run(Speed::Hs, Rev::LATEST.without(Ecn::DoubleIsoIn), 0x0220, true), vec![Rule::BcdUsb]);
    assert_eq!(run(Speed::Hs, Rev::LATEST, 0x0300, true), vec![Rule::BcdUsb]);
}

#[test]
fn a_bos_descriptor_needs_bcd_0201_from_the_lpm_ecn_on() {
    let run = |rev: Rev, bcd: u16| {
        let mut w = Wire::new(cfg(Speed::Hs, rev, 0));
        read_device(&mut w, bcd);
        // GET_DESCRIPTOR(BOS), 5 bytes: bLength 5, type 15, wTotalLength 5, 0 capabilities
        control_read(&mut w, Setup::get_descriptor(15, 0, 5), &[5u8, 15, 5, 0, 0], 64, true);
        rules(&mut w)
    };
    assert_eq!(run(Rev::LATEST, 0x0200), vec![Rule::BcdUsb]);
    assert!(run(Rev::LATEST, 0x0201).is_empty());
    // before the LPM ECN the BOS descriptor does not exist in USB 2.0: nothing to hold the device to (bcdUSB 0200H is the base value)
    assert!(run(Rev::BASE.with(Ecn::Errata2002), 0x0200).is_empty());
}

#[test]
fn the_iad_and_the_unicode_rules_exist_from_their_ecns_on() {
    let mut c = Descriptors::bulk_loopback(64, false).configuration();
    c.splice(9..9, [8, 0x0B, 0, 0, 0xEF, 2, 1, 0]); // bInterfaceCount 0
    c[2] = c.len() as u8;
    let run = |rev: Rev, c: &[u8], ty: u8, idx: u8| {
        let mut w = Wire::new(cfg(Speed::Fs, rev, 0));
        control_read(&mut w, Setup::get_descriptor(ty, idx, 255), c, 8, false);
        rules(&mut w)
    };
    assert_eq!(run(Rev::LATEST, &c, dtype::CONFIGURATION, 0), vec![Rule::IadDescriptor]);
    assert!(run(Rev::BASE, &c, dtype::CONFIGURATION, 0).is_empty());
    // a lone high surrogate is not UTF-16LE (Unicode ECN); before the ECN "UNICODE" did not say which encoding
    let bad = [4u8, 3, 0x00, 0xD8];
    assert_eq!(run(Rev::LATEST, &bad, dtype::STRING, 1), vec![Rule::StringDescriptor]);
    assert!(run(Rev::BASE, &bad, dtype::STRING, 1).is_empty());
    // a surrogate pair is
    assert!(run(Rev::LATEST, &[6u8, 3, 0x3D, 0xD8, 0x00, 0xDE], dtype::STRING, 1).is_empty());
}

#[test]
fn the_sof_grid_after_a_gap_is_a_phase_locked_sof_rule_only_from_its_ecn() {
    let run = |rev: Rev, slip: Ps| {
        let mut w = Wire::new(cfg(Speed::Hs, rev, 0));
        w.send_at(H, &Packet::Sof { frame: 5 }, 100 * US);
        // a gap of 20 microframes with `slip` of error: each interval allows 62.5 ns, 20 of them 1.25 us
        w.send_at(H, &Packet::Sof { frame: 7 }, 100 * US + 20 * 125 * US + slip);
        rules(&mut w)
    };
    assert!(run(Rev::LATEST, 20 * 62_500).is_empty());
    assert_eq!(run(Rev::LATEST, 20 * 62_500 + 1), vec![Rule::SofInterval]);
    assert!(run(Rev::BASE, 20 * 62_500 + 1).is_empty(), "before the ECN a host may restart its frame timer after a gap");
}
