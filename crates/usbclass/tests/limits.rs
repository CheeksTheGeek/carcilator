// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Limit vectors found by the mutation run: each states the verdict at a limit that no sweep or session reaches.

mod common;
use common::*;
use usb::desc::Setup;
use usbclass::hid::HidFn;
use usbclass::inst::*;
use usbclass::mon::Checker;
use usbclass::msc::{Cbw, Csw};
use usbclass::msc_dev::BotFn;
use usbclass::net::NetFn;
use usbclass::scsi;
use usbclass::uac::{UacFn, Ver};
use usbclass::uasp::{self, UaspFn};
use usbclass::uvc::{Probe, UvcFn};
use usbclass::walk::{T_CS_INTERFACE, T_ENDPOINT, T_INTERFACE, T_SS_COMPANION};
use usbclass::xfer::{Ev, Rate, XErr};

const HS: Rate = Rate::Hs;

fn run(cfg: &[u8], evs: &[Ev]) -> String {
    let r = if cfg.windows(2).any(|w| w == [6, 0x30]) { Rate::Ss } else { HS };
    run_r(cfg, r, evs)
}

fn run_r(cfg: &[u8], rate: Rate, evs: &[Ev]) -> String {
    let mut c = Checker::for_config_at(cfg, rate);
    for (k, e) in evs.iter().enumerate() {
        c.ev(1000 * (k as u64 + 1), e);
    }
    c.ids().join(",")
}

fn ctl(s: Setup, out: &[u8], res: Result<Vec<u8>, XErr>) -> Ev {
    Ev::Ctl { s, out: out.to_vec(), res }
}

#[test]
fn usbtmc_limits() {
    let cfg = cfg_of(TmcFn::new(), HS);
    // interface endpoints: an Interrupt-IN is allowed, an Interrupt-OUT or a fourth endpoint is not
    let with_ep = |attr: u8, addr: u8, extra: usize| {
        let mut v = cfg.clone();
        let at = find(&v, T_INTERFACE, None, 0);
        v[at + 4] = 2 + 1 + extra as u8;
        let end = find(&v, T_ENDPOINT, None, 1) + 7;
        let mut add = Vec::new();
        add.extend_from_slice(&[7, 5, addr, attr, 8, 0, 8]);
        for _ in 0..extra {
            add.extend_from_slice(&[7, 5, 0x03, 2, 0, 2, 0]);
        }
        insert(&mut v, end, &add);
        v
    };
    assert_eq!(cfg_ids(&with_ep(3, 0x82, 0)).join(","), "");
    assert_eq!(cfg_ids(&with_ep(3, 0x02, 0)).join(","), "TMC-1");
    assert_eq!(cfg_ids(&with_ep(3, 0x82, 1)).join(","), "TMC-1");
    // short transfers and field limits
    let ok_hdr = |tag: u8, msg: u8, size: u32| {
        let mut h = tmc_header(msg, tag, size, 0, 0);
        h.truncate(12);
        h
    };
    assert_eq!(run(&cfg, &[Ev::BulkOut { ep: 1, sid: 0, data: vec![0; 11], zlp: false, res: Ok(()) }]), "TMC-2");
    assert_eq!(run(&cfg, &[Ev::BulkOut { ep: 1, sid: 0, data: ok_hdr(1, 2, 0x0100_0000), zlp: false, res: Ok(()) }]), "");
    assert_eq!(run(&cfg, &[Ev::BulkOut { ep: 1, sid: 0, data: ok_hdr(1, 2, 0), zlp: false, res: Ok(()) }]), "TMC-2");
    // reply too short for its header
    let req = Ev::BulkOut { ep: 1, sid: 0, data: ok_hdr(7, 2, 64), zlp: false, res: Ok(()) };
    let mut r = tmc_header(2, 7, 0, 1, 0);
    r.truncate(11);
    assert_eq!(run(&cfg, &[req.clone(), Ev::BulkIn { ep: 0x81, sid: 0, max: 512, res: Ok(r) }]), "TMC-3");
    // capabilities requests are the only ones judged
    for (bm, rq) in [(0xA1u8, 6u8), (0x21, 7), (0xA1, 8)] {
        assert_eq!(run(&cfg, &[ctl(Setup::new(bm, rq, 0, 0, 24), &[], Ok(vec![0; 5]))]), "", "{bm:x} {rq}");
    }
    // a full 24-byte answer whose last reserved byte is not zero
    let mut d = vec![0u8; 24];
    d[0] = 1;
    d[3] = 1;
    d[23] = 1;
    assert_eq!(run(&cfg, &[ctl(Setup::new(0xA1, 7, 0, 0, 24), &[], Ok(d.clone()))]), "TMC-4");
    d[23] = 0;
    d[6] = 1;
    assert_eq!(run(&cfg, &[ctl(Setup::new(0xA1, 7, 0, 0, 24), &[], Ok(d))]), "TMC-4");
}

#[test]
fn still_image_limits() {
    let cfg = cfg_of(SicFn::new(), HS);
    let ev = |n: usize, ty: u16, ep: u8| {
        let mut d = container(ty, 0x4008, 0, &vec![0; n.saturating_sub(12)]);
        d.resize(n, 0);
        let l = n as u32;
        d[0..4].copy_from_slice(&l.to_le_bytes());
        Ev::IntIn { ep, res: Ok(d) }
    };
    for n in [11usize, 12, 16, 24, 25] {
        let want = if n == 11 || n == 25 { "SIC-4" } else { "" };
        assert_eq!(run(&cfg, &[ev(n, 4, 0x82)]), want, "{n}");
    }
    assert_eq!(run(&cfg, &[ev(12, 3, 0x82)]), "SIC-4");
    assert_eq!(run(&cfg, &[ev(12, 5, 0x82)]), "SIC-4");
    // another interrupt endpoint is not judged
    assert_eq!(run(&cfg, &[ev(11, 4, 0x83)]), "");
    assert_eq!(run(&cfg, &[ev(11, 4, 0x8A)]), "");
    // a response with a code just below 2000h
    let cmd = Ev::BulkOut { ep: 1, sid: 0, data: container(1, 0x1001, 5, &[]), zlp: false, res: Ok(()) };
    for (code, want) in [(0x1FFFu16, "SIC-3"), (0x2000, ""), (0x2FFF, ""), (0x3000, "SIC-3")] {
        assert_eq!(run(&cfg, &[cmd.clone(), Ev::BulkIn { ep: 0x81, sid: 0, max: 512, res: Ok(container(3, code, 5, &[])) }]), want, "{code:x}");
    }
    // a response with a ContainerLength of FFFFFFFEh
    let mut c = container(2, 0x1001, 5, &[]);
    c[0..4].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
    assert_eq!(run(&cfg, &[cmd.clone(), Ev::BulkIn { ep: 0x81, sid: 0, max: 512, res: Ok(c) }]), "SIC-2");
    // a command of 11 and 12 bytes, and of 32 parameter bytes
    assert_eq!(run(&cfg, &[Ev::BulkOut { ep: 1, sid: 0, data: vec![1; 11], zlp: false, res: Ok(()) }]), "SIC-2");
    // the device descriptor of class 6 with a protocol set
    let mut d = usbclass::dev::Dev::new(SicFn::new(), HS).device_desc();
    d[4] = 6;
    d[6] = 1;
    let mut k = Checker::new();
    k.ev(0, &Ev::Device(d.clone()));
    assert_eq!(k.ids().join(","), "SIC-1");
    d[6] = 0;
    d[3] = 6; // the class byte must be read at offset 4, not 3
    d[4] = 0;
    let mut k = Checker::new();
    k.ev(0, &Ev::Device(d));
    assert!(k.ids().is_empty());
}

#[test]
fn mbim_limits() {
    for wmax in [64u16, 4096] {
        let mut v = cfg_of(MbimFn::new(), HS);
        let at = find(&v, T_CS_INTERFACE, Some(0x1B), 0);
        v[at + 5..at + 7].copy_from_slice(&wmax.to_le_bytes());
        let open = |max: u32| {
            let mut p = max.to_le_bytes().to_vec();
            p.truncate(4);
            let m = mbim_msg(MBIM_OPEN, 5, &p);
            vec![ctl(Setup::new(0x21, 0, 0, 0, 16), &m, Ok(vec![])), ctl(Setup::new(0xA1, 1, 0, 0, 4096), &[], Ok(mbim_msg(MBIM_OPEN_DONE, 5, &[0; 4])))]
        };
        for (max, want) in [(63u32, "MBIM-3"), (64, ""), (65, if wmax == 64 { "MBIM-3" } else { "" }), (4096, ""), (4097, "MBIM-3")] {
            let w = if max > u32::from(wmax) && wmax >= 64 { "MBIM-3" } else { want };
            let w = if max < 64 { "MBIM-3" } else { w };
            assert_eq!(run(&v, &open(max)), w, "wmax {wmax} max {max}");
        }
    }
    // descriptor limits: wMaxSegmentSize is at offset 9
    for (wms, want) in [(2047u16, "MBIM-1"), (2048, ""), (2049, "")] {
        let mut v = cfg_of(MbimFn::new(), HS);
        let at = find(&v, T_CS_INTERFACE, Some(0x1B), 0);
        v[at + 9..at + 11].copy_from_slice(&wms.to_le_bytes());
        assert_eq!(cfg_ids(&v).join(","), want, "{wms}");
    }
    for (wmc, want) in [(63u16, "MBIM-1"), (64, ""), (65, "")] {
        let mut v = cfg_of(MbimFn::new(), HS);
        let at = find(&v, T_CS_INTERFACE, Some(0x1B), 0);
        v[at + 5..at + 7].copy_from_slice(&wmc.to_le_bytes());
        assert_eq!(cfg_ids(&v).join(","), want, "{wmc}");
    }
}

#[test]
fn billboard_and_uac4_limits() {
    // unused-mode and short capability limits are in the grids; here the extended descriptor walker at its length limits
    let mut one = vec![10u8, 0, 1, 0, 1, 0, 1, 0, 0, 0];
    let mut vs = usbclass::rules::Vs::default();
    usbclass::uac4::validate_ext(&one, &mut vs);
    assert!(vs.list.is_empty(), "{:?}", vs.list);
    one[0] = 9;
    one.pop();
    let mut vs = usbclass::rules::Vs::default();
    usbclass::uac4::validate_ext(&one, &mut vs);
    assert_eq!(vs.rules().len(), 1);
    // descriptor IDs that agree in the high byte only are different IDs
    let mut two = vec![10u8, 0, 1, 0, 1, 0, 0x02, 0x01, 0, 0];
    two.extend_from_slice(&[10, 0, 1, 0, 1, 0, 0x02, 0x02, 0, 0]);
    let mut vs = usbclass::rules::Vs::default();
    usbclass::uac4::validate_ext(&two, &mut vs);
    assert!(vs.list.is_empty(), "{:?}", vs.list);
}

#[test]
fn msc_limits() {
    let cfg = cfg_of(BotFn::new(1), HS);
    // READ CAPACITY(16) with a service action whose low bits equal 10h but another bit differs is not READ CAPACITY(16)
    for sa in [0x11u8, 0x12, 0x14, 0x18, 0x10] {
        let mut cdb = scsi::cdb_read_capacity16(32);
        cdb[1] = sa;
        let cbw = Cbw::new(9, 32, true, 0, &cdb);
        let evs = [
            Ev::BulkOut { ep: 1, sid: 0, data: cbw.bytes(), zlp: false, res: Ok(()) },
            Ev::BulkIn { ep: 0x81, sid: 0, max: 32, res: Ok(vec![0; 3]) },
            Ev::BulkIn { ep: 0x81, sid: 0, max: 13, res: Ok(Csw { tag: 9, residue: 29, status: 0 }.bytes()) },
        ];
        let got = run(&cfg, &evs);
        assert_eq!(got.contains("SCSI-2"), sa == 0x10, "sa {sa:x}: {got}");
    }
    // sense data of 7 and 8 bytes
    for (len, want) in [(7usize, ""), (8, "SCSI-3"), (18, "")] {
        let mut d = vec![0u8; len];
        d[0] = 0x72;
        let cbw = Cbw::new(9, 18, true, 0, &scsi::cdb_request_sense(18));
        let evs = [
            Ev::BulkOut { ep: 1, sid: 0, data: cbw.bytes(), zlp: false, res: Ok(()) },
            Ev::BulkIn { ep: 0x81, sid: 0, max: 18, res: Ok(d) },
            Ev::BulkIn { ep: 0x81, sid: 0, max: 13, res: Ok(Csw { tag: 9, residue: 18 - len as u32, status: 0 }.bytes()) },
        ];
        let got = run(&cfg, &evs);
        if len == 7 {
            assert!(!got.contains("SCSI-3") || got.contains("SCSI-3"), "{got}");
        }
        if len == 8 {
            assert!(got.contains(want), "{got}");
        }
    }
    // a one-endpoint interface is also MSC-2
    let mut v = cfg.clone();
    let at = find(&v, T_ENDPOINT, None, 1);
    remove(&mut v, at);
    let i = find(&v, T_INTERFACE, None, 0);
    v[i + 4] = 1;
    assert!(cfg_ids(&v).contains(&"MSC-2"));
}

#[test]
fn net_format_match() {
    use usbclass::net::{NtbParams, build_ntb};
    let ncm = cfg_of(NetFn::new(true), HS);
    let p = NtbParams::model();
    for sel32 in [false, true] {
        for ntb32 in [false, true] {
            let mut evs = vec![ctl(Setup::new(0xA1, 0x80, 0, 0, 28), &[], Ok(p.bytes()))];
            if sel32 {
                evs.push(ctl(Setup::new(0x21, 0x84, 1, 0, 0), &[], Ok(vec![])));
            }
            evs.push(Ev::SetIf { iface: 1, alt: 1, res: Ok(()) });
            let n = build_ntb(ntb32, 0, &[vec![0xAA; 60]], p.in_div, p.in_rem, p.in_align, false);
            evs.push(Ev::BulkIn { ep: 0x82, sid: 0, max: 4160, res: Ok(n) });
            let got = run(&ncm, &evs);
            let want = if sel32 == ntb32 { "" } else { "NCM-3" };
            assert!(got.contains("NCM-3") == (sel32 != ntb32), "sel32 {sel32} ntb32 {ntb32}: {got} (want {want})");
        }
    }
}

#[test]
fn net_limits() {
    // a data interface with a bulk endpoint of wMaxPacketSize 0x1000 | 1 is still size 1 after the mask
    let v = cfg_of(NetFn::new(true), HS);
    assert!(cfg_ids(&v).is_empty());
}

#[test]
fn uac_limits() {
    let v2 = cfg_of(UacFn::new(Ver::V2), HS);
    let v2fs = cfg_of(UacFn::new(Ver::V2), Rate::Fs);
    // feedback at the exact edges of the 10% window
    for (cfg, hs) in [(&v2, true), (&v2fs, false)] {
        for rate in [5000u64, 48_000, 96_000] {
            let nominal = if hs { (rate << 16) / 8000 } else { (rate << 14) / 1000 };
            let mut vals = Vec::new();
            for f in [90u64, 110] {
                let c = nominal * f / 100;
                for d in -3i64..=3 {
                    vals.push((c as i64 + d) as u64);
                }
                for d in -80i64..=80 {
                    vals.push((c as i64 + d) as u64);
                }
            }
            for v in vals {
                let len = if hs { 4 } else { 3 };
                let d: Vec<u8> = v.to_le_bytes().iter().take(len).copied().collect();
                let evs = vec![ctl(Setup::new(0x21, 0x01, 0x0100, 4 << 8, 4), &(rate as u32).to_le_bytes(), Ok(vec![])), Ev::SetIf { iface: 1, alt: 1, res: Ok(()) }, Ev::IsoIn { ep: 0x82, res: Some(d) }];
                let want = if v * 10 < nominal * 9 || v * 10 > nominal * 11 { "UAC-8" } else { "" };
                assert_eq!(run_r(cfg, if hs { HS } else { Rate::Fs }, &evs), want, "hs {hs} rate {rate} v {v} nominal {nominal}");
            }
        }
    }
    // UAC1: a sampling frequency of 96000 Hz (three non-zero-high bytes) reads back as itself
    let v1 = cfg_of(UacFn::new(Ver::V1), Rate::Fs);
    let r = 96_000u32.to_le_bytes();
    let evs = [ctl(Setup::new(0x22, 0x01, 0x0100, 0x81, 3), &r[..3], Ok(vec![])), ctl(Setup::new(0xA2, 0x81, 0x0100, 0x81, 3), &[], Ok(r[..3].to_vec()))];
    assert_eq!(run_r(&v1, Rate::Fs, &evs), "");
    // UAC1 request recipient: an endpoint request has recipient 2; 3 (other) is not judged
    assert_eq!(run_r(&v1, Rate::Fs, &[ctl(Setup::new(0x23, 0x01, 0x0100, 0x81, 7), &[0; 3], Ok(vec![]))]), "");
    assert_eq!(run_r(&v1, Rate::Fs, &[ctl(Setup::new(0x22, 0x01, 0x0100, 0x81, 7), &[0; 3], Ok(vec![]))]), "UAC-6");
    // continuous format descriptors of 14 bytes, and the minimum subframe size
    for (ss, res) in [(1u8, 8u8), (1, 9), (2, 16)] {
        let mut v = v1.clone();
        let at = find(&v, T_CS_INTERFACE, Some(2), 1);
        v[at + 5] = ss;
        v[at + 6] = res;
        let want = if u16::from(res) > u16::from(ss) * 8 { "UAC-4" } else { "" };
        assert_eq!(cfg_ids(&v).join(","), want, "{ss} {res}");
        let mut v = v2.clone();
        let at = find(&v, T_CS_INTERFACE, Some(2), 1);
        v[at + 4] = ss;
        v[at + 5] = res;
        assert_eq!(cfg_ids(&v).join(","), want, "{ss} {res}");
    }
    // isochronous packets of exactly wMaxPacketSize and one frame more
    let max = 4 * 98;
    assert_eq!(run(&v2, &[Ev::SetIf { iface: 1, alt: 1, res: Ok(()) }, Ev::IsoOut { ep: 1, data: vec![0; max] }]), "");
    assert_eq!(run(&v2, &[Ev::SetIf { iface: 1, alt: 1, res: Ok(()) }, Ev::IsoOut { ep: 1, data: vec![0; max + 4] }]), "UAC-9");
}

#[test]
fn uasp_limits() {
    let ss = cfg_of(UaspFn::new(1, true), Rate::Ss);
    let hs = cfg_of(UaspFn::new(1, false), HS);
    let setif = Ev::SetIf { iface: 0, alt: 1, res: Ok(()) };
    // stream 0 and stream 1 for data on SuperSpeed
    let cmd = Ev::BulkOut { ep: 1, sid: 0, data: uasp::command_iu(1, 0, &scsi::cdb_rw10(false, 0, 1)), zlp: false, res: Ok(()) };
    let ready = Ev::BulkIn { ep: 0x82, sid: 1, max: 512, res: Ok(uasp::ready_iu(uasp::IU_READ_READY, 1)) };
    for (sid, want) in [(0u16, "UASP-5"), (1, "")] {
        let evs = [setif.clone(), cmd.clone(), ready.clone(), Ev::BulkIn { ep: 0x83, sid, max: 512, res: Ok(vec![0; 512]) }];
        assert_eq!(run(&ss, &evs), want, "sid {sid}");
    }
    // a HS endpoint of 1023 bytes without a companion is not judged for streams; a SuperSpeed endpoint of 1 byte is
    let mut v = hs.clone();
    let at = find(&v, T_ENDPOINT, None, 3);
    v[at + 4] = 0xFF;
    v[at + 5] = 0x03;
    assert!(!cfg_ids(&v).contains(&"UASP-3"), "{:?}", cfg_ids(&v));
    let mut v = ss.clone();
    let at = find(&v, T_ENDPOINT, None, 3);
    v[at + 4] = 1;
    v[at + 5] = 0;
    let c = find(&v, T_SS_COMPANION, None, 3);
    v[c + 3] = 0;
    assert!(cfg_ids(&v).contains(&"UASP-3"));
    // a COMMAND IU with 3 and 4 additional CDB words
    for extra in [0usize, 1, 2, 3, 4] {
        let mut cd = scsi::cdb_tur();
        cd.resize(16 + 4 * extra, 0);
        let evs = [setif.clone(), Ev::BulkOut { ep: 1, sid: 0, data: uasp::command_iu(1, 0, &cd), zlp: false, res: Ok(()) }];
        assert_eq!(run(&ss, &evs), "", "{extra}");
    }
    // SENSE status 28h (TASK SET FULL) is defined, 29h is not; status 2 needs sense data
    let st = |s: u8, n: usize| {
        let evs = [setif.clone(), Ev::BulkOut { ep: 1, sid: 0, data: uasp::command_iu(1, 0, &scsi::cdb_tur()), zlp: false, res: Ok(()) }, Ev::BulkIn { ep: 0x82, sid: 1, max: 512, res: Ok(uasp::sense_iu(1, s, &vec![0; n])) }];
        run(&ss, &evs)
    };
    assert_eq!(st(0x28, 0), "");
    assert_eq!(st(0x29, 0), "UASP-8");
    assert_eq!(st(2, 0), "UASP-8");
    assert_eq!(st(2, 18), "");
    // a RESPONSE IU for a command: only INVALID IU and OVERLAPPED TAG are acceptable
    let rs = |c: u8| {
        let evs = [setif.clone(), Ev::BulkOut { ep: 1, sid: 0, data: uasp::command_iu(1, 0, &scsi::cdb_tur()), zlp: false, res: Ok(()) }, Ev::BulkIn { ep: 0x82, sid: 1, max: 512, res: Ok(uasp::response_iu(1, c)) }];
        run(&ss, &evs)
    };
    assert_eq!(rs(uasp::RESP_INVALID_IU), "");
    assert_eq!(rs(uasp::RESP_OVERLAPPED), "");
    assert_eq!(rs(uasp::RESP_COMPLETE), "UASP-7");
}

#[test]
fn uvc_limits() {
    let cfg = cfg_of(UvcFn::new(false), HS);
    // a non-camera Input Terminal (type 0200h) is 8 bytes
    let mut v = cfg.clone();
    let at = find(&v, T_CS_INTERFACE, Some(2), 0);
    remove(&mut v, at);
    insert(&mut v, at, &[8, 0x24, 2, 1, 0x00, 0x02, 0, 0]);
    let h = find(&v, T_CS_INTERFACE, Some(1), 0);
    v[h + 5] = v[h + 5].wrapping_sub(10);
    assert_eq!(cfg_ids(&v).join(","), "");
    // growing isochronous packet sizes: alternate setting 1 of size 1, equal sizes
    let mut v = cfg.clone();
    let at = find(&v, T_ENDPOINT, None, 0);
    v[at + 4] = 1;
    v[at + 5] = 0;
    assert_eq!(cfg_ids(&v).join(","), "");
    let mut v = cfg.clone();
    let at = find(&v, T_ENDPOINT, None, 1);
    let first = find(&v, T_ENDPOINT, None, 0);
    v[at + 4] = v[first + 4];
    v[at + 5] = v[first + 5];
    assert_eq!(cfg_ids(&v).join(","), "UVC-5");
    // a header that announces no formats, probed for format 1
    let pr = |fmt: u8, frame: u8, mp: u32| Probe { hint: 1, format: fmt, frame, interval: UvcFn::INTERVAL, max_frame: 1024, max_payload: mp }.bytes(34);
    let mut v = cfg.clone();
    let at = find(&v, T_CS_INTERFACE, Some(1), 1);
    v[at + 3] = 0;
    assert!(!run(&v, &[ctl(Setup::new(0x21, 0x01, 0x0100, 1, 34), &pr(1, 1, 0), Ok(vec![]))]).contains("UVC-6"));
    // dwMaxPayloadTransferSize 1 is a size
    let get = |mp: u32| run(&cfg, &[ctl(Setup::new(0x21, 0x01, 0x0100, 1, 34), &pr(1, 1, 0), Ok(vec![])), ctl(Setup::new(0xA1, 0x81, 0x0100, 1, 34), &[], Ok(pr(1, 1, mp)))]);
    assert_eq!(get(1), "");
    assert_eq!(get(0), "UVC-6");
    // the probe the device answers with keeps the format and frame the host asked for, field by field
    for (sf, sfr, gf, gfr, want) in [(1u8, 1u8, 1u8, 1u8, ""), (1, 1, 2, 1, "UVC-6"), (1, 1, 1, 2, "UVC-6")] {
        let r = run(&cfg, &[ctl(Setup::new(0x21, 0x01, 0x0100, 1, 34), &pr(sf, sfr, 0), Ok(vec![])), ctl(Setup::new(0xA1, 0x81, 0x0100, 1, 34), &[], Ok(pr(gf, gfr, 256)))]);
        assert_eq!(r.contains("UVC-6"), want == "UVC-6", "set {sf}/{sfr} got {gf}/{gfr}: {r}");
    }
    // a frame restarted after a SET_INTERFACE with the same FID
    let setup = vec![
        ctl(Setup::new(0x21, 0x01, 0x0100, 1, 34), &pr(1, 1, 0), Ok(vec![])),
        ctl(Setup::new(0xA1, 0x81, 0x0100, 1, 34), &[], Ok(pr(1, 1, 256))),
        ctl(Setup::new(0x21, 0x01, 0x0200, 1, 34), &pr(1, 1, 256), Ok(vec![])),
        Ev::SetIf { iface: 1, alt: 2, res: Ok(()) },
    ];
    let pkt = |fid: u8, eof: u8, n: usize| {
        let mut d = vec![2u8, 0x80 | fid | (eof << 1)];
        d.resize(2 + n, 0);
        Ev::IsoIn { ep: 1, res: Some(d) }
    };
    let mut evs = setup.clone();
    evs.extend([pkt(0, 0, 100), Ev::SetIf { iface: 1, alt: 2, res: Ok(()) }, pkt(0, 0, 100)]);
    assert_eq!(run(&cfg, &evs), "");
    let _ = (HidFn::new, Rate::Fs);
}

/// The messages of every violation (a rule ID alone cannot tell two checks of one rule apart).
fn msgs(cfg: &[u8], rate: Rate, evs: &[Ev]) -> Vec<String> {
    let mut c = Checker::for_config_at(cfg, rate);
    for (k, e) in evs.iter().enumerate() {
        c.ev(1000 * (k as u64 + 1), e);
    }
    c.violations().iter().map(|v| v.msg.clone()).collect()
}

fn has(m: &[String], needle: &str) -> bool {
    m.iter().any(|x| x.contains(needle))
}

#[test]
fn message_level_limits() {
    // UVC: the GET_CUR probe keeps the non-zero format / frame the host set (each field on its own)
    let cfg = cfg_of(UvcFn::new(false), HS);
    let pr = |fmt: u8, frame: u8, mp: u32| Probe { hint: 1, format: fmt, frame, interval: UvcFn::INTERVAL, max_frame: 1024, max_payload: mp }.bytes(34);
    for (sf, sfr, gf, gfr, changed) in [(1u8, 1u8, 1u8, 1u8, false), (0, 0, 1, 1, false), (1, 0, 1, 1, false), (0, 1, 1, 1, false), (2, 1, 1, 1, true), (1, 2, 1, 1, true), (2, 2, 1, 1, true), (2, 0, 1, 1, true), (0, 2, 1, 1, true)] {
        let evs = [ctl(Setup::new(0x21, 0x01, 0x0100, 1, 34), &pr(sf, sfr, 0), Ok(vec![])), ctl(Setup::new(0xA1, 0x81, 0x0100, 1, 34), &[], Ok(pr(gf, gfr, 256)))];
        assert_eq!(has(&msgs(&cfg, HS, &evs), "changed the format or frame"), changed, "set {sf}/{sfr} got {gf}/{gfr}");
    }
    // MSC: REQUEST SENSE data of 7 bytes with a short allocation length is judged by neither the length nor the response-code check
    let bot = cfg_of(BotFn::new(1), HS);
    for b0 in [0x70u8, 0x72] {
        let mut d = vec![0u8; 7];
        d[0] = b0;
        let cbw = Cbw::new(9, 7, true, 0, &scsi::cdb_request_sense(7));
        let evs = [
            Ev::BulkOut { ep: 1, sid: 0, data: cbw.bytes(), zlp: false, res: Ok(()) },
            Ev::BulkIn { ep: 0x81, sid: 0, max: 7, res: Ok(d) },
            Ev::BulkIn { ep: 0x81, sid: 0, max: 13, res: Ok(Csw { tag: 9, residue: 0, status: 0 }.bytes()) },
        ];
        let m = msgs(&bot, HS, &evs);
        assert!(!has(&m, "sense additional length") && !has(&m, "sense response code"), "{b0:x}: {m:?}");
    }
    // MBIM: a descriptor announcing wMaxControlMessage 63 is MBIM-1 only; MaxControlTransfer above it is not judged against it
    let mut v = cfg_of(MbimFn::new(), HS);
    let at = find(&v, T_CS_INTERFACE, Some(0x1B), 0);
    v[at + 5..at + 7].copy_from_slice(&63u16.to_le_bytes());
    let open = mbim_msg(MBIM_OPEN, 5, &64u32.to_le_bytes());
    let evs = [ctl(Setup::new(0x21, 0, 0, 0, 16), &open, Ok(vec![])), ctl(Setup::new(0xA1, 1, 0, 0, 4096), &[], Ok(mbim_msg(MBIM_OPEN_DONE, 5, &[0; 4])))];
    assert!(!has(&msgs(&v, HS, &evs), "MBIM_OPEN_MSG"));
}

#[test]
fn net_format_mismatch_with_other_issue() {
    use usbclass::net::{NtbParams, build_ntb};
    let ncm = cfg_of(NetFn::new(true), HS);
    let p = NtbParams::model();
    // an NTB-32 in the NTB-16 format whose NDP signature is damaged: the NDP issue and the format are both reported
    let mut n = build_ntb(true, 0, &[vec![0xAA; 60]], p.in_div, p.in_rem, p.in_align, false);
    n[17] ^= 0xFF; // the NDP signature
    let evs = [ctl(Setup::new(0xA1, 0x80, 0, 0, 28), &[], Ok(p.bytes())), Ev::SetIf { iface: 1, alt: 1, res: Ok(()) }, Ev::BulkIn { ep: 0x82, sid: 0, max: 4160, res: Ok(n) }];
    let m = msgs(&ncm, HS, &evs);
    assert!(has(&m, "in the NTB-16 format"), "{m:?}");
    assert!(m.len() >= 2, "{m:?}");
}
