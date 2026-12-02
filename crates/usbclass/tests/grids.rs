// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Multi-field grids: the sweeps vary one field at a time; the limits of a checker that depends on two or three fields at once (a
//! response length against the allocation length and the byte that says how long it is, a timestamp against an idle rate) need the
//! combinations. Each grid prints a histogram of the verdicts and a digest of every (input, verdict) line to a golden file, so any change
//! of any verdict shows; the explicit asserts say what the important points must be.

mod common;
use common::sweep::golden;
use common::*;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use usb::desc::Setup;
use usbclass::cdc::AcmFn;
use usbclass::hid::HidFn;
use usbclass::inst::*;
use usbclass::mon::Checker;
use usbclass::msc::{Cbw, Csw};
use usbclass::msc_dev::BotFn;
use usbclass::net::{NetFn, NtbParams, build_ntb};
use usbclass::scsi;
use usbclass::uac::{UacFn, Ver};
use usbclass::uasp::{self, UaspFn};
use usbclass::uvc::{Probe, UvcFn};
use usbclass::xfer::{Ev, Rate, XErr};

const HS: Rate = Rate::Hs;

fn auto_rate(cfg: &[u8]) -> Rate {
    if cfg.windows(2).any(|w| w == [6, 0x30]) { Rate::Ss } else { HS }
}

fn run_t(cfg: &[u8], evs: &[(u64, Ev)]) -> String {
    run_tr(cfg, auto_rate(cfg), evs)
}

fn run_tr(cfg: &[u8], rate: Rate, evs: &[(u64, Ev)]) -> String {
    let mut c = Checker::for_config_at(cfg, rate);
    for (t, e) in evs {
        c.ev(*t, e);
    }
    c.finish(u64::MAX / 2);
    c.ids().join(",")
}

fn run(cfg: &[u8], evs: &[Ev]) -> String {
    run_r(cfg, auto_rate(cfg), evs)
}

fn run_r(cfg: &[u8], rate: Rate, evs: &[Ev]) -> String {
    let t: Vec<(u64, Ev)> = evs.iter().enumerate().map(|(k, e)| (1000 * (k as u64 + 1), e.clone())).collect();
    run_tr(cfg, rate, &t)
}

/// A grid result: the verdict histogram and a digest over every line.
#[derive(Default)]
struct Grid {
    hist: BTreeMap<String, usize>,
    lines: usize,
    h: std::collections::hash_map::DefaultHasher,
}

impl Grid {
    fn add(&mut self, input: String, verdict: String) {
        input.hash(&mut self.h);
        verdict.hash(&mut self.h);
        self.lines += 1;
        *self.hist.entry(verdict).or_insert(0) += 1;
    }
    fn out(&self) -> Vec<String> {
        let mut v = vec![format!("{} cases, digest {:016x}", self.lines, self.h.clone().finish())];
        for (k, n) in &self.hist {
            v.push(format!("{n:6}  [{k}]"));
        }
        v
    }
}

fn ctl(s: Setup, out: &[u8], res: Result<Vec<u8>, XErr>) -> Ev {
    Ev::Ctl { s, out: out.to_vec(), res }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// mass storage
// ---------------------------------------------------------------------------------------------------------------------------------

fn bot_cfg() -> Vec<u8> {
    cfg_of(BotFn::new(1), HS)
}

fn bot_cmd(cdb: &[u8], dtl: u32, dir_in: bool, data: Vec<u8>, status: u8, residue: u32) -> Vec<Ev> {
    let cbw = Cbw::new(9, dtl, dir_in, 0, cdb);
    let mut v = vec![Ev::BulkOut { ep: 1, sid: 0, data: cbw.bytes(), zlp: false, res: Ok(()) }];
    if dtl > 0 {
        if dir_in {
            v.push(Ev::BulkIn { ep: 0x81, sid: 0, max: dtl as usize, res: Ok(data) });
        } else {
            v.push(Ev::BulkOut { ep: 1, sid: 0, data, zlp: false, res: Ok(()) });
        }
    }
    v.push(Ev::BulkIn { ep: 0x81, sid: 0, max: 13, res: Ok(Csw { tag: 9, residue, status }.bytes()) });
    v
}

#[test]
fn msc_scsi_data_grids() {
    let cfg = bot_cfg();
    let mut g = Grid::default();
    // INQUIRY: allocation length, host length, data length, additional length byte, EVPD
    for evpd in [0u8, 1, 2] {
        for alloc in [0u16, 1, 35, 36, 37, 255] {
            for dtl in [u32::from(alloc), 36, 37] {
                for dlen in [0usize, 5, 35, 36, 37] {
                    for b4 in [30u8, 31, 32] {
                        let mut cdb = scsi::cdb_inquiry(alloc);
                        cdb.splice(1..2, [evpd]).for_each(drop);
                        let mut d = vec![0u8; dlen];
                        if let Some(x) = d.get_mut(4) {
                            *x = b4;
                        }
                        let res = dtl.saturating_sub(dlen as u32);
                        g.add(format!("inq {evpd} {alloc} {dtl} {dlen} {b4}"), run(&cfg, &bot_cmd(&cdb, dtl, true, d, 0, res)));
                    }
                }
            }
        }
    }
    // the same command in the wrong direction
    for dir_in in [true, false] {
        let d = vec![0u8; 36];
        g.add(format!("inq dir {dir_in}"), run(&cfg, &bot_cmd(&scsi::cdb_inquiry(36), 36, dir_in, d, 0, 0)));
    }
    golden("grid_msc_inquiry", &g.out());
    // READ CAPACITY(10)
    let mut g = Grid::default();
    for dtl in [7u32, 8, 9] {
        for dlen in [7usize, 8, 9] {
            for bs in [0u32, 256, 511, 512, 513, 1024, 2048] {
                for dir_in in [true, false] {
                    let mut d = 99u32.to_be_bytes().to_vec();
                    d.extend_from_slice(&bs.to_be_bytes());
                    d.resize(dlen, 0);
                    g.add(format!("rc10 {dtl} {dlen} {bs} {dir_in}"), run(&cfg, &bot_cmd(&scsi::cdb_read_capacity10(), dtl, dir_in, d, 0, dtl.saturating_sub(dlen as u32))));
                }
            }
        }
    }
    golden("grid_msc_rc10", &g.out());
    // READ CAPACITY(16) after an optional READ CAPACITY(10)
    let mut g = Grid::default();
    for prior in [false, true] {
        for sa in [0x0Fu8, 0x10, 0x30] {
            for dtl in [11u32, 12, 13, 32] {
                for dlen in [11usize, 12, 13, 32] {
                    for last in [99u64, 100, 0x1_0000_0063] {
                        for bs in [512u32, 1024] {
                            for dir_in in [true, false] {
                                let mut evs = Vec::new();
                                if prior {
                                    let mut d = 99u32.to_be_bytes().to_vec();
                                    d.extend_from_slice(&512u32.to_be_bytes());
                                    evs.extend(bot_cmd(&scsi::cdb_read_capacity10(), 8, true, d, 0, 0));
                                }
                                let mut cdb = scsi::cdb_read_capacity16(dtl);
                                cdb.splice(1..2, [sa]).for_each(drop);
                                let mut d = last.to_be_bytes().to_vec();
                                d.extend_from_slice(&bs.to_be_bytes());
                                d.resize(dlen, 0);
                                evs.extend(bot_cmd(&cdb, dtl, dir_in, d, 0, dtl.saturating_sub(dlen as u32)));
                                g.add(format!("rc16 {prior} {sa} {dtl} {dlen} {last} {bs} {dir_in}"), run(&cfg, &evs));
                            }
                        }
                    }
                }
            }
        }
    }
    golden("grid_msc_rc16", &g.out());
    // REQUEST SENSE: lengths, response code, additional length, key, preceded by a failed command or not
    let mut g = Grid::default();
    for prior in [false, true] {
        for alloc in [17u8, 18, 19] {
            for dtl in [17u32, 18, 19] {
                for dlen in [2usize, 3, 4, 8, 17, 18, 19] {
                    for b0 in [0x70u8, 0x71, 0x72, 0xF0, 0x7F] {
                        for b7 in [9u8, 10, 11] {
                            for key in [0u8, 2, 0x10] {
                                let mut evs = Vec::new();
                                if prior {
                                    evs.extend(bot_cmd(&scsi::cdb_tur(), 0, false, vec![], 1, 0));
                                }
                                let mut d = vec![0u8; dlen];
                                for (i, v) in [(0usize, b0), (2, key), (7, b7)] {
                                    if let Some(x) = d.get_mut(i) {
                                        *x = v;
                                    }
                                }
                                evs.extend(bot_cmd(&scsi::cdb_request_sense(alloc), dtl, true, d, 0, dtl.saturating_sub(dlen as u32)));
                                g.add(format!("sense {prior} {alloc} {dtl} {dlen} {b0} {b7} {key}"), run(&cfg, &evs));
                            }
                        }
                    }
                }
            }
        }
    }
    golden("grid_msc_sense", &g.out());
    // READ after WRITE with different block sizes and spans
    let mut g = Grid::default();
    for bs in [512u32, 1024] {
        for lba in [0u32, 5, 6] {
            for n in [1u16, 2] {
                for same in [true, false] {
                    let mut evs = Vec::new();
                    let mut d = 99u32.to_be_bytes().to_vec();
                    d.extend_from_slice(&bs.to_be_bytes());
                    evs.extend(bot_cmd(&scsi::cdb_read_capacity10(), 8, true, d, 0, 0));
                    let w: Vec<u8> = (0..u32::from(n) * bs).map(|i| i as u8).collect();
                    evs.extend(bot_cmd(&scsi::cdb_rw10(true, 5, 1), bs, false, w[..bs as usize].to_vec(), 0, 0));
                    let mut r: Vec<u8> = w.clone();
                    if !same {
                        r[3] ^= 0xFF;
                    }
                    evs.extend(bot_cmd(&scsi::cdb_rw10(false, lba, n), u32::from(n) * bs, true, r, 0, 0));
                    g.add(format!("rw {bs} {lba} {n} {same}"), run(&cfg, &evs));
                    // 16-byte commands and a failed WRITE
                    let mut evs2 = bot_cmd(&scsi::cdb_rw16(true, u64::from(lba), u32::from(n)), u32::from(n) * 512, false, vec![7; 512 * usize::from(n)], 0, 0);
                    evs2.extend(bot_cmd(&scsi::cdb_rw16(false, u64::from(lba), u32::from(n)), u32::from(n) * 512, true, vec![if same { 7 } else { 8 }; 512 * usize::from(n)], 0, 0));
                    g.add(format!("rw16 {bs} {lba} {n} {same}"), run(&cfg, &evs2));
                }
            }
        }
    }
    golden("grid_msc_rw", &g.out());
}

#[test]
fn msc_serial_and_stalls() {
    let cfg = bot_cfg();
    let dev = usbclass::dev::Dev::new(BotFn::new(1), HS).device_desc();
    let mut g = Grid::default();
    for serial in [0u8, 3] {
        for idx in [2u8, 3, 4] {
            for n in [0usize, 11, 12, 13] {
                for c in [0x2Fu16, 0x30, 0x39, 0x3A, 0x40, 0x41, 0x46, 0x47] {
                    for bad_at in [None, Some(0usize), Some(11)] {
                        let mut d = dev.clone();
                        d[16] = serial;
                        let mut s = vec![(2 + 2 * n) as u8, 3];
                        for k in 0..n {
                            let ch = if bad_at == Some(k) { 0x7A } else { c };
                            s.extend_from_slice(&ch.to_le_bytes());
                        }
                        for odd in [false, true] {
                            let mut s = s.clone();
                            if odd {
                                s.push(0);
                            }
                            let mut ck = Checker::new();
                            ck.ev(0, &Ev::Device(d.clone()));
                            ck.ev(1, &Ev::Config(cfg.clone()));
                            ck.ev(2, &ctl(Setup::new(0x80, 6, 0x0300 | u16::from(idx), 0x0409, 255), &[], Ok(s)));
                            g.add(format!("ser {serial} {idx} {n} {c:x} {bad_at:?} {odd}"), ck.ids().join(","));
                        }
                    }
                }
            }
        }
    }
    golden("grid_msc_serial", &g.out());
    // sequences over an alphabet of bulk-only events, up to length 5
    let cbw = |ok: Result<(), XErr>| Ev::BulkOut { ep: 1, sid: 0, data: Cbw::new(1, 0, false, 0, &scsi::cdb_tur()).bytes(), zlp: false, res: ok };
    let alphabet: Vec<Ev> = vec![
        Ev::BulkOut { ep: 1, sid: 0, data: vec![0x55; 31], zlp: false, res: Ok(()) },
        cbw(Ok(())),
        cbw(Err(XErr::Stall)),
        ctl(Setup::new(0x21, 0xFF, 0, 0, 0), &[], Ok(vec![])),
        Ev::ClearHalt { ep: 0x81, res: Ok(()) },
        Ev::ClearHalt { ep: 0x01, res: Ok(()) },
        Ev::BulkIn { ep: 0x81, sid: 0, max: 13, res: Err(XErr::Stall) },
        Ev::BulkIn { ep: 0x81, sid: 0, max: 13, res: Ok(Csw { tag: 1, residue: 0, status: 0 }.bytes()) },
        Ev::BulkIn { ep: 0x81, sid: 0, max: 13, res: Ok(Csw { tag: 1, residue: 0, status: 2 }.bytes()) },
        Ev::BulkOut { ep: 1, sid: 0, data: vec![0; 64], zlp: false, res: Err(XErr::Stall) },
    ];
    let mut g = Grid::default();
    let n = alphabet.len();
    for len in 1..=5u32 {
        for code in 0..n.pow(len) {
            let mut c = code;
            let seq: Vec<Ev> = (0..len).map(|_| { let e = alphabet[c % n].clone(); c /= n; e }).collect();
            g.add(format!("seq {len} {code}"), run(&cfg, &seq));
        }
    }
    golden("grid_msc_seq", &g.out());
    // a stalled valid CBW after an invalid one (no BOT-21) and after a clean state (BOT-21)
    assert_eq!(run(&cfg, &[alphabet[0].clone(), alphabet[2].clone()]), "BOT-5,BOT-6");
    assert_eq!(run(&cfg, &[alphabet[2].clone()]), "BOT-21");
}

// ---------------------------------------------------------------------------------------------------------------------------------
// HID
// ---------------------------------------------------------------------------------------------------------------------------------

fn hid_cfg(len: usize, proto: u8) -> Vec<u8> {
    let mut v = cfg_of(HidFn::new(), HS);
    let at = find(&v, usbclass::walk::T_HID, None, 0);
    v[at + 7] = len as u8;
    v[at + 8] = (len >> 8) as u8;
    let i = find(&v, usbclass::walk::T_INTERFACE, None, 0);
    v[i + 7] = proto;
    v
}

#[test]
fn hid_grids() {
    let kbd = usbclass::hid::boot_keyboard_report();
    let get_desc = ctl(Setup::new(0x81, 6, 0x2200, 0, 0xFF), &[], Ok(kbd.clone()));
    let good = HidFn::key_report(1);
    // idle rate against time
    let mut g = Grid::default();
    for dur in [1u16, 2, 10, 255] {
        let d = u64::from(dur) * 4_000_000_000;
        for f in [70u64, 80, 85, 90, 95, 100, 105, 110, 120] {
            let base = (d * f / 100).saturating_sub(2_000_000_000);
            for delta in [-1i64, 0, 1] {
                for exact in [0u64, 1] {
                    let dt = (base as i64 + delta + exact as i64 * 7) as u64;
                    let evs = vec![
                        (0, ctl(Setup::new(0x21, 0x0A, dur << 8, 0, 0), &[], Ok(vec![]))),
                        (1, get_desc.clone()),
                        (100, Ev::IntIn { ep: 0x81, res: Ok(good.clone()) }),
                        (100 + dt, Ev::IntIn { ep: 0x81, res: Ok(good.clone()) }),
                    ];
                    g.add(format!("idle {dur} {f} {delta} {exact}"), run_t(&hid_cfg(kbd.len(), 1), &evs));
                }
            }
        }
    }
    // the exact boundaries of the accuracy window for a duration of 1 (4 ms): 90% - 2 ms = 1.6 ms
    let at = |dt: u64| run_t(&hid_cfg(kbd.len(), 1), &[(0, ctl(Setup::new(0x21, 0x0A, 1 << 8, 0, 0), &[], Ok(vec![]))), (1, get_desc.clone()), (100, Ev::IntIn { ep: 0x81, res: Ok(good.clone()) }), (100 + dt, Ev::IntIn { ep: 0x81, res: Ok(good.clone()) })]);
    assert_eq!(at(1_599_999_999), "HID-11");
    assert_eq!(at(1_600_000_000), "");
    golden("grid_hid_idle", &g.out());
    // boot protocol report lengths and the reserved byte
    let mut g = Grid::default();
    for proto in [1u8, 2] {
        for len in [0usize, 2, 3, 4, 7, 8, 9, 10] {
            for b1 in [0u8, 1] {
                for boot_mode in [true, false] {
                    let mut evs = vec![get_desc.clone()];
                    if boot_mode {
                        evs.push(ctl(Setup::new(0x21, 0x0B, 0, 0, 0), &[], Ok(vec![])));
                    }
                    let mut d = vec![0u8; len];
                    if let Some(x) = d.get_mut(1) {
                        *x = b1;
                    }
                    evs.push(Ev::IntIn { ep: 0x81, res: Ok(d) });
                    g.add(format!("boot {proto} {len} {b1} {boot_mode}"), run(&hid_cfg(kbd.len(), proto), &evs));
                }
            }
        }
    }
    golden("grid_hid_boot", &g.out());
    // protocol requests on boot and non-boot interfaces
    let mut g = Grid::default();
    for iface in [0u16, 1] {
        for req in [0x0Bu8, 0x03] {
            for val in [0u16, 1, 2] {
                for len in [0u16, 1, 2] {
                    for res in [Ok(vec![0u8]), Ok(vec![1]), Ok(vec![]), Err(XErr::Stall), Err(XErr::Nak)] {
                        let bm = if req == 0x0B { 0x21 } else { 0xA1 };
                        g.add(format!("prot {iface} {req} {val} {len} {res:?}"), run(&cfg_of(HidFn::new(), HS), &[ctl(Setup::new(bm, req, val, iface, len), &[], res)]));
                    }
                }
            }
        }
    }
    golden("grid_hid_prot", &g.out());
    // a HID descriptor with no class descriptor (bNumDescriptors 0, bLength 6) is HID-1
    let mut v = cfg_of(HidFn::new(), HS);
    let at = find(&v, usbclass::walk::T_HID, None, 0);
    remove(&mut v, at);
    insert(&mut v, at, &[6, 0x21, 0x11, 0x01, 0, 0]);
    assert_eq!(cfg_ids(&v).join(","), "HID-1");
    // Set_Protocol(2) STALLed by a boot interface is a malformed request, not a missing function
    assert_eq!(run(&cfg_of(HidFn::new(), HS), &[ctl(Setup::new(0x21, 0x0B, 2, 0, 0), &[], Err(XErr::Stall))]), "HID-7");
}

// ---------------------------------------------------------------------------------------------------------------------------------
// ECM / NCM
// ---------------------------------------------------------------------------------------------------------------------------------

#[test]
fn net_grids() {
    let ncm = cfg_of(NetFn::new(true), HS);
    let ecm = cfg_of(NetFn::new(false), HS);
    let mut g = Grid::default();
    // NTB parameters
    for formats in [0u16, 1, 2, 3] {
        for in_max in [2047u32, 2048] {
            for out_max in [2047u32, 2048] {
                for al in [2u16, 3, 4, 5, 8] {
                    for oal in [3u16, 4] {
                        let mut p = NtbParams::model();
                        p.formats = formats;
                        p.in_max = in_max;
                        p.out_max = out_max;
                        p.in_align = al;
                        p.out_align = oal;
                        g.add(format!("params {formats} {in_max} {out_max} {al} {oal}"), run(&ncm, &[ctl(Setup::new(0xA1, 0x80, 0, 0, 28), &[], Ok(p.bytes()))]));
                    }
                }
            }
        }
    }
    for len in [27usize, 28, 29] {
        let mut b = NtbParams::model().bytes();
        b.resize(len, 0);
        g.add(format!("params len {len}"), run(&ncm, &[ctl(Setup::new(0xA1, 0x80, 0, 0, 28), &[], Ok(b))]));
    }
    golden("grid_net_params", &g.out());
    // class requests
    let mut g = Grid::default();
    for cfg in [&ncm, &ecm] {
        for (req, bm) in [(0x83u8, 0xA1u8), (0x84, 0x21), (0x85, 0xA1), (0x86, 0x21), (0x43, 0x21)] {
            for bmx in [bm, bm ^ 1, bm ^ 3, bm ^ 0x80] {
                for val in [0u16, 1, 2, 0x20, 0x21] {
                    for len in [0u16, 1, 2, 3, 4, 7, 8, 9] {
                        for dl in [0usize, 4, 5, 8] {
                            g.add(format!("req {req:x} {bmx:x} {val} {len} {dl}"), run(cfg, &[ctl(Setup::new(bmx, req, val, 0, len), &vec![0u8; dl], Ok(vec![0; usize::from(len.min(8))]))]));
                        }
                    }
                }
            }
        }
    }
    golden("grid_net_req", &g.out());
    // NTB format against the format selected
    let mut g = Grid::default();
    let frames = vec![vec![0xAA; 60]];
    let p = NtbParams::model();
    for sel32 in [false, true] {
        for ntb32 in [false, true] {
            for damage in [false, true] {
                let mut evs = vec![ctl(Setup::new(0xA1, 0x80, 0, 0, 28), &[], Ok(p.bytes()))];
                if sel32 {
                    evs.push(ctl(Setup::new(0x21, 0x84, 1, 0, 0), &[], Ok(vec![])));
                }
                evs.push(Ev::SetIf { iface: 1, alt: 1, res: Ok(()) });
                let mut n = build_ntb(ntb32, 0, &frames, p.in_div, p.in_rem, p.in_align, false);
                if damage {
                    n[4] = 99;
                }
                evs.push(Ev::BulkIn { ep: 0x82, sid: 0, max: 4160, res: Ok(n) });
                g.add(format!("fmt {sel32} {ntb32} {damage}"), run(&ncm, &evs));
            }
        }
    }
    golden("grid_net_fmt", &g.out());
    // the Ethernet descriptor's wMaxSegmentSize at the limit
    for (mss, want) in [(63u16, "ECM-1"), (64, ""), (65, "")] {
        let mut v = cfg_of(NetFn::new(true), HS);
        let at = find(&v, usbclass::walk::T_CS_INTERFACE, Some(0x0F), 0);
        v[at + 8] = mss as u8;
        v[at + 9] = 0;
        assert_eq!(cfg_ids(&v).join(","), want, "{mss}");
    }
    // GET_NTB_FORMAT on an ECM function is not judged
    assert_eq!(run(&ecm, &[ctl(Setup::new(0xA1, 0x83, 0, 0, 3), &[], Ok(vec![0, 0]))]), "");
    assert_eq!(run(&ncm, &[ctl(Setup::new(0xA1, 0x83, 0, 0, 3), &[], Ok(vec![0, 0]))]), "NCM-7");
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Audio, video, UASP
// ---------------------------------------------------------------------------------------------------------------------------------

#[test]
fn uac_grids() {
    let v1 = cfg_of(UacFn::new(Ver::V1), Rate::Fs);
    let v2 = cfg_of(UacFn::new(Ver::V2), HS);
    let v2fs = cfg_of(UacFn::new(Ver::V2), Rate::Fs);
    let v3 = cfg_of(UacFn::new(Ver::V3), HS);
    // clock requests with several rates
    let mut g = Grid::default();
    for rate in [44_100u32, 48_000, 96_000, 192_000, 0x0100_0000] {
        for got in [rate, rate + 1, rate ^ 0x10000, rate ^ 0x0010_0000] {
            for range_hi in [rate, rate - 1, rate + 1] {
                let mut r = 1u16.to_le_bytes().to_vec();
                for x in [44_100u32, range_hi, 0] {
                    r.extend_from_slice(&x.to_le_bytes());
                }
                let evs = vec![
                    ctl(Setup::new(0xA1, 0x82, 0x0100, 4 << 8, 14), &[], Ok(r)),
                    ctl(Setup::new(0x21, 0x01, 0x0100, 4 << 8, 4), &rate.to_le_bytes(), Ok(vec![])),
                    ctl(Setup::new(0xA1, 0x81, 0x0100, 4 << 8, 4), &[], Ok(got.to_le_bytes().to_vec())),
                ];
                g.add(format!("clk {rate} {got} {range_hi}"), run_r(&v2, HS, &evs));
                // the UAC1 endpoint control with a 3-byte rate
                let evs1 = vec![
                    ctl(Setup::new(0x22, 0x01, 0x0100, 0x81, 3), &rate.to_le_bytes()[..3], Ok(vec![])),
                    ctl(Setup::new(0xA2, 0x81, 0x0100, 0x81, 3), &[], Ok(got.to_le_bytes()[..3].to_vec())),
                ];
                g.add(format!("ep {rate} {got}"), run_r(&v1, Rate::Fs, &evs1));
            }
        }
    }
    for bm in [0x20u8, 0x21, 0x22, 0x23, 0x25, 0x2F] {
        g.add(format!("bm {bm:x}"), run_r(&v1, Rate::Fs, &[ctl(Setup::new(bm, 0x01, 0x0100, 0x81, 7), &[0; 3], Ok(vec![]))]));
        g.add(format!("bm2 {bm:x}"), run_r(&v2, HS, &[ctl(Setup::new(bm, 0x01, 0x0100, 4 << 8, 7), &[0; 3], Ok(vec![]))]));
    }
    golden("grid_uac_clock", &g.out());
    // feedback values
    let mut g = Grid::default();
    for (cfg, hs) in [(&v2, true), (&v2fs, false)] {
        for rate in [44_100u64, 48_000, 96_000] {
            for f in [80u64, 89, 90, 91, 100, 109, 110, 111, 120, 0] {
                for off in [0i64, 1, -1] {
                    for len in [2usize, 3, 4, 5] {
                        let nominal = if hs { (rate << 16) / 8000 } else { (rate << 14) / 1000 };
                        let v = ((nominal * f / 100) as i64 + off).max(0) as u64;
                        let d: Vec<u8> = v.to_le_bytes().iter().take(len).copied().collect();
                        let evs = vec![
                            ctl(Setup::new(0x21, 0x01, 0x0100, 4 << 8, 4), &(rate as u32).to_le_bytes(), Ok(vec![])),
                            Ev::SetIf { iface: 1, alt: 1, res: Ok(()) },
                            Ev::IsoIn { ep: 0x82, res: Some(d) },
                        ];
                        g.add(format!("fb {hs} {rate} {f} {off} {len}"), run_r(cfg, if hs { HS } else { Rate::Fs }, &evs));
                    }
                }
            }
        }
    }
    golden("grid_uac_feedback", &g.out());
    // isochronous packet sizes against wMaxPacketSize (392 bytes)
    let mut g = Grid::default();
    for n in [0usize, 1, 3, 4, 388, 392, 393, 396] {
        g.add(format!("iso {n}"), run_r(&v2, HS, &[Ev::SetIf { iface: 1, alt: 1, res: Ok(()) }, Ev::IsoOut { ep: 1, data: vec![0; n] }]));
    }
    golden("grid_uac_iso", &g.out());
    // format descriptors
    let mut g = Grid::default();
    for (cfg, ver) in [(&v1, 1), (&v2, 2)] {
        let sub = 2u8;
        let at = find(cfg, usbclass::walk::T_CS_INTERFACE, Some(sub), 1);
        for ss in [0u8, 1, 2, 3, 4] {
            for res in [0u8, 8, 9, 16, 17, 24, 32] {
                let mut v = cfg.clone();
                if ver == 1 {
                    v[at + 5] = ss;
                    v[at + 6] = res;
                } else {
                    v[at + 4] = ss;
                    v[at + 5] = res;
                }
                g.add(format!("fmt{ver} {ss} {res}"), cfg_ids(&v).join(","));
            }
        }
    }
    // a continuous UAC1 format (bSamFreqType 0: two 3-byte limits)
    let mut v = v1.clone();
    let at = find(&v, usbclass::walk::T_CS_INTERFACE, Some(2), 1);
    remove(&mut v, at);
    insert(&mut v, at, &[14, 0x24, 2, 1, 2, 2, 16, 0, 0x44, 0xAC, 0, 0x80, 0xBB, 0]);
    g.add("continuous".into(), cfg_ids(&v).join(","));
    assert_eq!(cfg_ids(&v).join(","), "");
    golden("grid_uac_fmt", &g.out());
    // UAC3 clock source attribute / control combinations
    let mut g = Grid::default();
    for attr in 0u8..8 {
        for ctl in [0u8, 1, 2, 3, 4, 5, 0x10] {
            let mut v = v3.clone();
            let at = find(&v, usbclass::walk::T_CS_INTERFACE, Some(0x0B), 0);
            v[at + 4] = attr;
            v[at + 5] = ctl;
            g.add(format!("v3clk {attr} {ctl}"), cfg_ids(&v).join(","));
            let mut v = v2.clone();
            let at = find(&v, usbclass::walk::T_CS_INTERFACE, Some(0x0A), 0);
            v[at + 4] = attr;
            v[at + 5] = ctl;
            g.add(format!("v2clk {attr} {ctl}"), cfg_ids(&v).join(","));
        }
    }
    golden("grid_uac_clocksrc", &g.out());
}

#[test]
fn uac4_and_uvc_grids() {
    // extended descriptors: wLength, type, subtype around the limits
    let mut g = Grid::default();
    let base = usbclass::uac4::ext_model();
    for l0 in [0u16, 9, 10, 11, 21, 22, 23, 24] {
        for ty in [0u16, 1, 2] {
            for sub in [0u16, 1, 2, 0x11, 0x12, 0x13, 0xFE, 0xFF, 0x100, 0x101, 0x102, 0x103, 0x200, 0x201, 0x202] {
                for id in [0u16, 1, 5, 6, 7] {
                    let mut v = base.clone();
                    v[0..2].copy_from_slice(&l0.to_le_bytes());
                    v[2..4].copy_from_slice(&ty.to_le_bytes());
                    v[4..6].copy_from_slice(&sub.to_le_bytes());
                    v[6..8].copy_from_slice(&id.to_le_bytes());
                    let mut vs = usbclass::rules::Vs::default();
                    usbclass::uac4::validate_ext(&v, &mut vs);
                    g.add(format!("ext {l0} {ty} {sub:x} {id}"), vs.rules().iter().map(|r| r.id()).collect::<Vec<_>>().join(","));
                }
            }
        }
    }
    golden("grid_uac4", &g.out());
    // UVC: probe fields, payload headers, FID sequences
    let cfg = cfg_of(UvcFn::new(false), HS);
    let mut g = Grid::default();
    let pr = |fmt: u8, frame: u8, interval: u32, max_frame: u32, max_payload: u32| Probe { hint: 1, format: fmt, frame, interval, max_frame, max_payload }.bytes(34);
    for fmt in [0u8, 1, 2] {
        for frame in [0u8, 1, 2] {
            for interval in [0u32, UvcFn::INTERVAL, UvcFn::INTERVAL + 1] {
                for mf in [1023u32, 1024, 1025] {
                    for mp in [0u32, 255, 256, 384, 512, 513, 1000] {
                        let evs = vec![
                            ctl(Setup::new(0x21, 0x01, 0x0100, 1, 34), &pr(1, 1, UvcFn::INTERVAL, 0, 0), Ok(vec![])),
                            ctl(Setup::new(0xA1, 0x81, 0x0100, 1, 34), &[], Ok(pr(fmt, frame, interval, mf, mp))),
                        ];
                        g.add(format!("probe {fmt} {frame} {interval} {mf} {mp}"), run(&cfg, &evs));
                        let evs2 = vec![ctl(Setup::new(0x21, 0x01, 0x0100, 1, 34), &pr(fmt, frame, interval, 0, 0), Ok(vec![]))];
                        g.add(format!("set {fmt} {frame} {interval}"), run(&cfg, &evs2));
                    }
                }
            }
        }
    }
    for req in [0x81u8, 0x82, 0x83, 0x84, 0x85, 0x87] {
        for bm in [0xA1u8, 0xA0, 0xA3] {
            for idx in [1u16, 0x101, 0] {
                for cs in [1u16, 2, 3] {
                    let r = ctl(Setup::new(bm, req, cs << 8, idx, 34), &[], Ok(if req == 0x85 { vec![34, 0] } else { pr(1, 1, UvcFn::INTERVAL, 1024, 256) }));
                    g.add(format!("get {req:x} {bm:x} {idx:x} {cs}"), run(&cfg, &[r]));
                }
            }
        }
    }
    golden("grid_uvc_probe", &g.out());
    // payload headers
    let mut g = Grid::default();
    let setup = |max_payload: u32| {
        vec![
            ctl(Setup::new(0x21, 0x01, 0x0100, 1, 34), &pr(1, 1, UvcFn::INTERVAL, 0, 0), Ok(vec![])),
            ctl(Setup::new(0xA1, 0x81, 0x0100, 1, 34), &[], Ok(pr(1, 1, UvcFn::INTERVAL, 1024, max_payload))),
            ctl(Setup::new(0x21, 0x01, 0x0200, 1, 34), &pr(1, 1, UvcFn::INTERVAL, 1024, max_payload), Ok(vec![])),
            Ev::SetIf { iface: 1, alt: 2, res: Ok(()) },
        ]
    };
    for hl in [0u8, 1, 2, 5, 6, 7, 8, 11, 12, 13] {
        for info in [0x80u8, 0x84, 0x88, 0x8C, 0x04, 0x00, 0x81, 0x82, 0xC0, 0xA0, 0xF0] {
            for plen in [0usize, 1, 2, 5, 6, 7, 12, 13, 256, 257] {
                for mp in [256u32, 255] {
                    let mut d = vec![hl, info];
                    d.resize(plen.max(2), 0);
                    d.truncate(plen);
                    let mut evs = setup(mp);
                    evs.push(Ev::IsoIn { ep: 1, res: Some(d) });
                    g.add(format!("hdr {hl} {info:x} {plen} {mp}"), run(&cfg, &evs));
                }
            }
        }
    }
    // FID sequences over packets without EOF, with EOF, with a wrong frame size
    let pkt = |fid: bool, eof: bool, n: usize| {
        let mut d = vec![2u8, 0x80 | u8::from(fid) | (u8::from(eof) << 1)];
        d.resize(2 + n, 0);
        Ev::IsoIn { ep: 1, res: Some(d) }
    };
    for a in 0..16u32 {
        for seq in [[false, false, true, true], [true, false, false, true], [false, true, true, false]] {
            let mut evs = setup(256);
            let sizes = [500usize, 524, 1024, 1025, 100];
            let n1 = sizes[(a % 5) as usize];
            evs.push(pkt(seq[0], false, n1 / 2));
            evs.push(pkt(seq[1], a & 8 != 0, n1 - n1 / 2));
            evs.push(pkt(seq[2], true, 1024 - (a as usize % 3)));
            evs.push(pkt(seq[3], true, 1024));
            g.add(format!("fid {a} {seq:?}"), run(&cfg, &evs));
        }
    }
    golden("grid_uvc_payload", &g.out());
    // descriptor edge cases: the camera terminal length and a one-format header with another control size
    for (len_adj, want) in [(0i32, ""), (1, "UVC-2"), (-1, "UVC-2")] {
        let mut v = cfg.clone();
        let at = find(&v, usbclass::walk::T_CS_INTERFACE, Some(2), 0);
        let mut d = v[at..at + usize::from(v[at])].to_vec();
        if len_adj > 0 {
            d.push(0);
        } else if len_adj < 0 {
            d.pop();
        }
        d[0] = d.len() as u8;
        remove(&mut v, at);
        insert(&mut v, at, &d);
        let ids = cfg_ids(&v).join(",");
        assert!(ids.contains("UVC-2") == !want.is_empty(), "{len_adj}: {ids}");
    }
}

#[test]
fn uasp_grids() {
    let cfg = cfg_of(UaspFn::new(1, true), Rate::Ss);
    let cfg_hs = cfg_of(UaspFn::new(1, false), HS);
    let mut g = Grid::default();
    let setif = Ev::SetIf { iface: 0, alt: 1, res: Ok(()) };
    let status = |sid: u16, iu: Vec<u8>| Ev::BulkIn { ep: 0x82, sid, max: 512, res: Ok(iu) };
    let cmd = |tag: u16, cdb: &[u8]| Ev::BulkOut { ep: 1, sid: 0, data: uasp::command_iu(tag, 0, cdb), zlp: false, res: Ok(()) };
    for (c, ss) in [(&cfg, true), (&cfg_hs, false)] {
        for tag in [0u16, 1, 0xFFEF, 0xFFF0, 0xFFFF] {
            for sid in [0u16, tag, tag ^ 1] {
                for st in [0u8, 1, 2, 3, 7, 8, 0x18, 0x28, 0x29] {
                    for slen in [0usize, 18] {
                        for ext in [0usize, 4] {
                            let mut cd = scsi::cdb_tur();
                            cd.resize(16 + ext, 0);
                            let evs = vec![
                                setif.clone(),
                                Ev::BulkOut { ep: 1, sid: 0, data: { let mut v = uasp::command_iu(tag, 0, &scsi::cdb_tur()); if ext > 0 { v = uasp::command_iu(tag, 0, &cd); } v }, zlp: false, res: Ok(()) },
                                status(sid, uasp::sense_iu(tag, st, &vec![0; slen])),
                            ];
                            g.add(format!("sense {ss} {tag} {sid} {st} {slen} {ext}"), run(c, &evs));
                        }
                    }
                }
            }
        }
    }
    // IU lengths
    for len in 0..40usize {
        for id in [0u8, 1, 3, 4, 5, 6, 7, 8] {
            let mut d = vec![0u8; len];
            if let Some(x) = d.first_mut() {
                *x = id;
            }
            if len > 3 {
                d[3] = 5;
            }
            let evs = vec![setif.clone(), cmd(5, &scsi::cdb_tur()), Ev::BulkOut { ep: 1, sid: 0, data: d.clone(), zlp: false, res: Ok(()) }, status(5, d)];
            g.add(format!("iu {len} {id}"), run(&cfg, &evs));
        }
    }
    // responses: codes for commands and task management functions, reserved byte
    for code in [0u8, 2, 4, 8, 0x0A, 0x77] {
        for tm in [false, true] {
            for res_b in [0u8, 1] {
                let mut r = uasp::response_iu(5, code);
                r[1] = res_b;
                let first = if tm { Ev::BulkOut { ep: 1, sid: 0, data: uasp::tm_iu(5, 8, 0, 0), zlp: false, res: Ok(()) } } else { cmd(5, &scsi::cdb_tur()) };
                g.add(format!("resp {code} {tm} {res_b}"), run(&cfg, &[setif.clone(), first, status(5, r)]));
            }
        }
    }
    // an overlapped tag, a TM IU of 16 bytes and one byte longer, task management then command with the same tag
    for len_adj in [-1i32, 0, 1] {
        let mut m = uasp::tm_iu(7, 1, 0, 3);
        if len_adj < 0 {
            m.pop();
        } else if len_adj > 0 {
            m.push(0);
        }
        g.add(format!("tm {len_adj}"), run(&cfg, &[setif.clone(), Ev::BulkOut { ep: 1, sid: 0, data: m, zlp: false, res: Ok(()) }]));
    }
    // READ READY / WRITE READY ordering and data on a stream
    for c in [&cfg, &cfg_hs] {
        for rd in [false, true] {
            for ready_first in [false, true] {
                for sid in [0u16, 5, 6] {
                    let mut evs = vec![setif.clone(), cmd(5, &scsi::cdb_rw10(false, 0, 1))];
                    let ready = status(5, uasp::ready_iu(uasp::IU_READ_READY, 5));
                    if ready_first {
                        evs.push(ready);
                    }
                    if rd {
                        evs.push(Ev::BulkIn { ep: 0x83, sid, max: 512, res: Ok(vec![0; 512]) });
                    }
                    evs.push(status(5, uasp::sense_iu(5, 0, &[])));
                    g.add(format!("ready {} {rd} {ready_first} {sid}", c.len()), run(c, &evs));
                }
            }
        }
    }
    // pipe usage descriptor edge cases on the configuration
    for id in 0u8..6 {
        for k in 0..4usize {
            let mut v = cfg.clone();
            let at = find(&v, 0x24, None, k);
            v[at + 2] = id;
            g.add(format!("pipe {k} {id}"), cfg_ids(&v).join(","));
            let mut v = cfg.clone();
            let at = find(&v, usbclass::walk::T_SS_COMPANION, None, 2 + k);
            v[at + 3] = id;
            g.add(format!("streams {k} {id}"), cfg_ids(&v).join(","));
        }
    }
    golden("grid_uasp", &g.out());
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the smaller classes
// ---------------------------------------------------------------------------------------------------------------------------------

#[test]
fn inst_grids() {
    let mut g = Grid::default();
    // Billboard capability: modes, lengths, preferred mode, reserved bits
    let bbcfg = cfg_of(BbFn::new(), HS);
    let bos_ev = |d: Vec<u8>| ctl(Setup::new(0x80, 6, 0x0F00, 0, 0xFF), &[], Ok(d));
    for n in [0usize, 1, 2, 3] {
        let modes: Vec<(u16, u8, u8)> = (0..n).map(|k| (0xFF01 + k as u16, 1 + k as u8, 4)).collect();
        for pref in [0u8, 1, 2, 3, 0xFF] {
            for vconn in [0u16, 1, 8, 0x4000, 0x8000, 0x7FF8] {
                for adj in [-1i32, 0, 1] {
                    for bcd in [0u8, 1, 2] {
                        for svid_zero in [false, true] {
                            let mut c = bb_cap(&modes, pref);
                            c[6..8].copy_from_slice(&vconn.to_le_bytes());
                            c[41] = bcd;
                            if svid_zero && n > 1 {
                                c[44 + 4] = 0;
                                c[44 + 5] = 0;
                            }
                            if adj < 0 {
                                c.pop();
                            } else if adj > 0 {
                                c.push(0);
                            }
                            c[0] = c.len() as u8;
                            let b = bos(&[c]);
                            g.add(format!("bb {n} {pref} {vconn:x} {adj} {bcd} {svid_zero}"), run(&bbcfg, &[bos_ev(b)]));
                        }
                    }
                }
            }
        }
    }
    // unused bmConfigured pairs
    for k in 0..12usize {
        let mut c = bb_cap(&[(0xFF01, 1, 4)], 0);
        c[8 + k / 4] |= 1 << (2 * (k % 4));
        g.add(format!("cfgd {k}"), run(&bbcfg, &[bos_ev(bos(&[c]))]));
    }
    // device descriptors of class 11h
    for sub in [0u8, 1] {
        for proto in [0u8, 1] {
            for bcd in [0x0200u16, 0x0201, 0x0210] {
                let mut d = usbclass::dev::Dev::new(BbFn::new(), HS).device_desc();
                d[5] = sub;
                d[6] = proto;
                d[2..4].copy_from_slice(&bcd.to_le_bytes());
                let mut ck = Checker::new();
                ck.ev(0, &Ev::Device(d));
                g.add(format!("bbdev {sub} {proto} {bcd:x}"), ck.ids().join(","));
            }
        }
    }
    golden("grid_inst_bb", &g.out());
    // USBTMC headers
    let mut g = Grid::default();
    let tcfg = cfg_of(TmcFn::new(), HS);
    for msg in [0u8, 1, 2, 3] {
        for tag in [0u8, 1, 2, 255] {
            for inv in [0u8, 1] {
                for res3 in [0u8, 1] {
                    for size in [0u32, 1, 4, 5] {
                        for attrs in [0u8, 1, 2, 3, 0x80] {
                            for extra in [0usize, 1, 3, 4, 8] {
                                let mut h = tmc_header(msg, tag, size, attrs, 0);
                                h[2] = if inv == 0 { !tag } else { tag };
                                h[3] = res3;
                                h.resize(12 + extra, 0);
                                let evs = vec![Ev::BulkOut { ep: 1, sid: 0, data: h.clone(), zlp: false, res: Ok(()) }, Ev::BulkOut { ep: 1, sid: 0, data: h, zlp: false, res: Ok(()) }];
                                g.add(format!("tmc {msg} {tag} {inv} {res3} {size} {attrs} {extra}"), run(&tcfg, &evs));
                            }
                        }
                    }
                }
            }
        }
    }
    for len in [0usize, 11, 12, 13, 20] {
        g.add(format!("tmclen {len}"), run(&tcfg, &[Ev::BulkOut { ep: 1, sid: 0, data: vec![1; len], zlp: false, res: Ok(()) }]));
    }
    // Bulk-IN replies against the request
    for rtag in [1u8, 2] {
        for size in [4u32, 5, 64] {
            for hmsg in [1u8, 2] {
                for htag in [1u8, 2] {
                    for hinv in [0u8, 1] {
                        for hres in [0u8, 1] {
                            for hsize in [0u32, 4, 5, 64, 65] {
                                for hattr in [0u8, 1, 3, 4] {
                                    for total in [11usize, 12, 16, 17, 20] {
                                        let req = tmc_header(2, rtag, size, 0, 0);
                                        let mut r = tmc_header(hmsg, htag, hsize, hattr, 0);
                                        r[2] = if hinv == 0 { !htag } else { htag };
                                        r[3] = hres;
                                        r.resize(total, 0);
                                        let evs = vec![Ev::BulkOut { ep: 1, sid: 0, data: req, zlp: false, res: Ok(()) }, Ev::BulkIn { ep: 0x81, sid: 0, max: 512, res: Ok(r) }];
                                        g.add(format!("tmcin {rtag} {size} {hmsg} {htag} {hinv} {hres} {hsize} {hattr} {total}"), run(&tcfg, &evs));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    for (len, b0, bcd, tail) in [(24usize, 1u8, 0x0100u16, 0u8), (23, 1, 0x0100, 0), (25, 1, 0x0100, 0), (24, 2, 0x0100, 0), (24, 1, 0x0200, 0), (24, 1, 0x0100, 1)] {
        let mut d = vec![0u8; len];
        d[0] = b0;
        d[2..4].copy_from_slice(&bcd.to_le_bytes());
        *d.last_mut().unwrap() = tail;
        g.add(format!("caps {len} {b0} {bcd:x} {tail}"), run(&tcfg, &[ctl(Setup::new(0xA1, 7, 0, 0, 24), &[], Ok(d))]));
    }
    golden("grid_inst_tmc", &g.out());
    // still image containers
    let mut g = Grid::default();
    let scfg = cfg_of(SicFn::new(), HS);
    for len in [0usize, 11, 12, 13, 32, 33] {
        for ty in [0u16, 1, 2, 3, 4, 5] {
            for declared in [-1i64, 0, 1, 0xFFFF_FFFF] {
                for code in [0x1001u16, 0x1FFF, 0x2000, 0x2001, 0x2FFF, 0x3000] {
                    let mut d = container(ty, code, 5, &vec![0; len.saturating_sub(12)]);
                    d.resize(len.max(1), 0);
                    let l = if declared == 0xFFFF_FFFF { 0xFFFF_FFFF } else { (d.len() as i64 + declared) as u32 };
                    if d.len() >= 4 {
                        d[0..4].copy_from_slice(&l.to_le_bytes());
                    }
                    let evs = vec![Ev::BulkOut { ep: 1, sid: 0, data: container(1, 0x1001, 5, &[]), zlp: false, res: Ok(()) }, Ev::BulkIn { ep: 0x81, sid: 0, max: 512, res: Ok(d.clone()) }, Ev::BulkIn { ep: 0x81, sid: 0, max: 512, res: Ok(container(3, 0x2001, 5, &[])) }];
                    g.add(format!("sic {len} {ty} {declared} {code:x}"), run(&scfg, &evs));
                    g.add(format!("sicev {len} {ty} {declared} {code:x}"), run(&scfg, &[Ev::IntIn { ep: 0x82, res: Ok(d) }]));
                    let mut c = container(1, 0x1001, 5, &vec![0; len.saturating_sub(12)]);
                    c.resize(len.max(1), 0);
                    g.add(format!("siccmd {len}"), run(&scfg, &[Ev::BulkOut { ep: 1, sid: 0, data: c, zlp: false, res: Ok(()) }]));
                }
            }
        }
    }
    for params in 0..8usize {
        let evs = vec![Ev::BulkOut { ep: 1, sid: 0, data: container(1, 0x1002, 5, &vec![0; 4 * params]), zlp: false, res: Ok(()) }];
        g.add(format!("params {params}"), run(&scfg, &evs));
    }
    for (sub, proto, bd) in [(1u8, 1u8, 0u8), (0, 1, 0), (1, 0, 0), (1, 1, 1)] {
        let mut d = usbclass::dev::Dev::new(SicFn::new(), HS).device_desc();
        d[4] = 6;
        d[5] = bd;
        d[6] = sub ^ proto;
        let mut ck = Checker::new();
        ck.ev(0, &Ev::Device(d));
        g.add(format!("sicdev {sub} {proto} {bd}"), ck.ids().join(","));
    }
    golden("grid_inst_sic", &g.out());
    // MBIM messages
    let mut g = Grid::default();
    let mcfg = cfg_of(MbimFn::new(), HS);
    for ty in [0u32, 1, 2, 3, 4, 0x8000_0001, 0x8000_0002, 0x8000_0003] {
        for len_adj in [-1i64, 0, 1] {
            for tid in [1u32, 2] {
                for plen in [0usize, 4, 8] {
                    for wmax in [0u32, 63, 64, 4096, 4097] {
                        let mut m = mbim_msg(ty, tid, &vec![0; plen]);
                        if plen >= 4 {
                            m[12..16].copy_from_slice(&wmax.to_le_bytes());
                        }
                        let l = (m.len() as i64 + len_adj) as u32;
                        m[4..8].copy_from_slice(&l.to_le_bytes());
                        let evs = vec![
                            ctl(Setup::new(0x21, 0, 0, 0, m.len() as u16), &m, Ok(vec![])),
                            ctl(Setup::new(0xA1, 1, 0, 0, 4096), &[], Ok(mbim_msg(ty | 0x8000_0000, tid, &[0; 4]))),
                        ];
                        g.add(format!("mbim {ty:x} {len_adj} {tid} {plen} {wmax}"), run(&mcfg, &evs));
                    }
                }
            }
        }
    }
    for len in [0usize, 8, 11, 12, 13] {
        g.add(format!("mbimlen {len}"), run(&mcfg, &[ctl(Setup::new(0x21, 0, 0, 0, len as u16), &vec![0; len], Ok(vec![])), ctl(Setup::new(0xA1, 1, 0, 0, 64), &[], Ok(vec![0; len]))]));
    }
    // the functional descriptor's fields at their limits
    for (bcd, wmc, wms) in [(0x0100u16, 64u16, 2048u16), (0x0100, 63, 2048), (0x0100, 64, 2047), (0x0110, 64, 2048)] {
        let mut v = cfg_of(MbimFn::new(), HS);
        let at = find(&v, usbclass::walk::T_CS_INTERFACE, Some(0x1B), 0);
        v[at + 3..at + 5].copy_from_slice(&bcd.to_le_bytes());
        v[at + 5..at + 7].copy_from_slice(&wmc.to_le_bytes());
        v[at + 9..at + 11].copy_from_slice(&wms.to_le_bytes());
        g.add(format!("mbimdesc {bcd:x} {wmc} {wms}"), cfg_ids(&v).join(","));
    }
    golden("grid_inst_mbim", &g.out());
    let _ = (AcmFn::new, XErr::Nak);
}
