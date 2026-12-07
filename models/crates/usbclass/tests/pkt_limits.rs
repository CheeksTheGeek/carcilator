// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Boundary vectors of the packetisation rules PKT-1 .. PKT-5 (events straight into the checker): each guard of `pkt.rs` has a case on
//! either side of it, which the negatives (one defect per rule) do not reach.

mod common;
use common::*;
use usb::desc::Setup;
use usbclass::inst::{TmcFn, tmc_header};
use usbclass::uac::{UacFn, Ver};
use usbclass::xfer::{Ev, PktEnd, PktRec, Rate, XErr};

fn rec(ep: u8, dir_in: bool, len: usize, end: PktEnd) -> PktRec {
    PktRec { ep, dir_in, len, end, naks: 0, t: 0, pid: 0 }
}

fn ids(cfg: &[u8], rate: Rate, evs: &[Ev]) -> Vec<&'static str> {
    let mut c = usbclass::mon::Checker::for_config_at(cfg, rate);
    for (k, e) in evs.iter().enumerate() {
        c.ev(1000 * (k as u64 + 1), e);
    }
    c.ids()
}

fn ctl_case(w_length: u16, res: Result<Vec<u8>, XErr>, recs: Vec<PktRec>) -> Vec<&'static str> {
    let cfg = cfg_of(Blob, Rate::Fs);
    let s = Setup::new(0xC0, 1, 0, 0, w_length);
    ids(&cfg, Rate::Fs, &[Ev::Ctl { s, out: vec![], res }, Ev::Pkts(recs)])
}

#[test]
fn pkt1_control_read_needs_a_short_packet() {
    let full = rec(0, true, 64, PktEnd::Data);
    let nak = rec(0, true, 0, PktEnd::Nak);
    // full packet, then NAK, short of wLength: the defect
    assert_eq!(ctl_case(128, Err(XErr::Nak), vec![full, nak]), vec!["PKT-1"]);
    assert_eq!(ctl_case(128, Err(XErr::Nak), vec![full, rec(0, true, 0, PktEnd::Timeout)]), vec!["PKT-1"]);
    // wLength reached: nothing more is due
    assert!(ctl_case(64, Err(XErr::Nak), vec![full, nak]).is_empty());
    // the transfer succeeded
    assert!(ctl_case(128, Ok(vec![0; 64]), vec![full, nak]).is_empty());
    // a short packet came before the NAK
    assert!(ctl_case(128, Err(XErr::Nak), vec![rec(0, true, 10, PktEnd::Data), nak]).is_empty());
    // no data at all before the NAK
    assert!(ctl_case(128, Err(XErr::Nak), vec![nak]).is_empty());
    // a stall is not a missing short packet
    assert!(ctl_case(128, Err(XErr::Nak), vec![full, rec(0, true, 0, PktEnd::Stall)]).is_empty());
    // a write has no data stage to terminate
    let cfg = cfg_of(Blob, Rate::Fs);
    let s = Setup::new(0x40, 1, 0, 0, 128);
    assert!(ids(&cfg, Rate::Fs, &[Ev::Ctl { s, out: vec![0; 128], res: Err(XErr::Nak) }, Ev::Pkts(vec![full, nak])]).is_empty());
    // wLength 0: nothing to read
    assert!(ctl_case(0, Err(XErr::Nak), vec![full, nak]).is_empty());
}

fn tmc_case(request: bool, res: Result<Vec<u8>, XErr>, recs: Vec<PktRec>) -> Vec<&'static str> {
    let cfg = cfg_of(TmcFn::new(), Rate::Fs);
    let mut evs = Vec::new();
    if request {
        evs.push(Ev::BulkOut { ep: 1, sid: 0, data: tmc_header(2, 2, 256, 0, 0), zlp: true, res: Ok(()) });
    }
    evs.push(Ev::BulkIn { ep: 1, sid: 0, max: 512, res });
    evs.push(Ev::Pkts(recs));
    ids(&cfg, Rate::Fs, &evs).into_iter().filter(|r| r.starts_with("PKT")).collect()
}

#[test]
fn pkt2_and_pkt3_usbtmc_bulk_in() {
    let full = rec(1, true, 64, PktEnd::Data);
    let nak = rec(1, true, 0, PktEnd::Nak);
    // a request is out, full packets, then the device stops: not terminated
    assert_eq!(tmc_case(true, Err(XErr::Nak), vec![full, full, nak]), vec!["PKT-2"]);
    assert_eq!(tmc_case(true, Err(XErr::Nak), vec![full, rec(1, true, 0, PktEnd::Timeout)]), vec!["PKT-2"]);
    // a short packet before it stopped
    assert!(tmc_case(true, Err(XErr::Nak), vec![rec(1, true, 20, PktEnd::Data), nak]).is_empty());
    // no data at all: the device just has nothing yet
    assert!(tmc_case(true, Err(XErr::Nak), vec![nak]).is_empty());
    // terminated by a zero-length packet
    assert!(tmc_case(true, Ok(vec![0; 64]), vec![full, rec(1, true, 0, PktEnd::Data)]).is_empty());
    // no request outstanding: data is PKT-3, a NAK is right
    assert_eq!(tmc_case(false, Ok(vec![0; 12]), vec![rec(1, true, 12, PktEnd::Data)]), vec!["PKT-3"]);
    assert!(tmc_case(false, Err(XErr::Nak), vec![nak]).is_empty());
    // a polled request that was answered is no longer outstanding
    let cfg = cfg_of(TmcFn::new(), Rate::Fs);
    let req = Ev::BulkOut { ep: 1, sid: 0, data: tmc_header(2, 2, 256, 0, 0), zlp: true, res: Ok(()) };
    let evs = [req, Ev::BulkIn { ep: 1, sid: 0, max: 512, res: Ok(vec![0; 12]) }, Ev::Pkts(vec![rec(1, true, 12, PktEnd::Data)]), Ev::BulkIn { ep: 1, sid: 0, max: 64, res: Ok(vec![0; 12]) }, Ev::Pkts(vec![rec(1, true, 12, PktEnd::Data)])];
    assert_eq!(ids(&cfg, Rate::Fs, &evs).into_iter().filter(|r| r.starts_with("PKT")).collect::<Vec<_>>(), vec!["PKT-3"]);
}

/// Isochronous OUT packets of `n` audio frames after the clock was set to `hz`.
fn uac_case(hz: u32, frames: usize, rate: Rate) -> Vec<&'static str> {
    let cfg = cfg_of(UacFn::new(Ver::V2), rate);
    let set = Ev::Ctl { s: Setup::new(0x21, 0x01, 0x0100, 4 << 8, 4), out: hz.to_le_bytes().to_vec(), res: Ok(vec![]) };
    let alt = Ev::SetIf { iface: 1, alt: 1, res: Ok(()) };
    let iso = Ev::IsoOut { ep: 1, data: vec![0; frames * UacFn::FRAME] };
    ids(&cfg, rate, &[set, alt, iso]).into_iter().filter(|r| r.starts_with("PKT")).collect()
}

#[test]
fn pkt5_packet_size_within_one_frame_of_the_nominal() {
    // full speed, 1 ms: nominal frames per packet = rate / 1000
    assert_eq!(uac_case(48_000, 46, Rate::Fs), vec!["PKT-5"]);
    assert!(uac_case(48_000, 47, Rate::Fs).is_empty());
    assert!(uac_case(48_000, 48, Rate::Fs).is_empty());
    assert!(uac_case(48_000, 49, Rate::Fs).is_empty(), "exactly one frame above");
    assert_eq!(uac_case(48_000, 50, Rate::Fs), vec!["PKT-5"]);
    // the limits to the thousandth: 47.999 and 48.001 frames
    assert_eq!(uac_case(48_001, 47, Rate::Fs), vec!["PKT-5"], "47 + 1 frame is below 48.001");
    assert!(uac_case(47_999, 47, Rate::Fs).is_empty(), "47 + 1 frame reaches 47.999");
    assert!(uac_case(47_999, 48, Rate::Fs).is_empty());
    assert_eq!(uac_case(47_998, 49, Rate::Fs), vec!["PKT-5"], "49 frames is above 47.998 + 1");
    assert_eq!(uac_case(47_999, 49, Rate::Fs), vec!["PKT-5"], "49 frames is above 47.999 + 1 by one thousandth");
    assert!(uac_case(47_999, 48, Rate::Fs).is_empty());
    // high speed: bInterval 4 means 8 microframes, so the nominal is the same as at full speed
    assert!(uac_case(48_000, 48, Rate::Hs).is_empty());
    assert_eq!(uac_case(48_000, 50, Rate::Hs), vec!["PKT-5"]);
}
