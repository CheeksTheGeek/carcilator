// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The perturbation sweeps (see `common/sweep.rs`): one golden file per class scenario.

mod common;
use common::sweep::{cfg_sweep, ev_sweep, golden, dev_sweep};
use common::*;
use usb::desc::Setup;
use usbclass::cdc::{AcmFn, creq};
use usbclass::dev::Function;
use usbclass::xfer::{Ev, Rate, class_if_in, class_if_out};

fn ctl(s: Setup, out: &[u8], res: Result<Vec<u8>, usbclass::xfer::XErr>) -> Ev {
    Ev::Ctl { s, out: out.to_vec(), res }
}

fn lc(rate: u32, stop: u8, par: u8, bits: u8) -> Vec<u8> {
    let mut v = rate.to_le_bytes().to_vec();
    v.extend_from_slice(&[stop, par, bits]);
    v
}

#[test]
fn acm_descriptors() {
    for (name, rate) in [("acm_cfg_fs", Rate::Fs), ("acm_cfg_ss", Rate::Ss)] {
        golden(name, &cfg_sweep(&cfg_of(AcmFn::new(), rate)));
    }
}

#[test]
fn acm_transfers() {
    let cfg = cfg_of(AcmFn::new(), Rate::Hs);
    let evs = vec![
        ctl(class_if_in(creq::GET_LINE_CODING, 0, 0, 7), &[], Ok(lc(9600, 0, 0, 8))),
        ctl(class_if_out(creq::SET_LINE_CODING, 0, 0, 7), &lc(19200, 2, 2, 7), Ok(vec![])),
        ctl(class_if_in(creq::GET_LINE_CODING, 0, 0, 7), &[], Ok(lc(19200, 2, 2, 7))),
        ctl(class_if_out(creq::SET_CONTROL_LINE_STATE, 3, 0, 0), &[], Ok(vec![])),
        Ev::IntIn { ep: 0x83, res: Ok(vec![0xA1, 0x20, 0, 0, 0, 0, 2, 0, 3, 0]) },
        ctl(class_if_out(creq::SEND_BREAK, 0, 0, 0), &[], Ok(vec![])),
        ctl(class_if_out(0x11, 0, 0, 0), &[], Err(usbclass::xfer::XErr::Stall)),
        Ev::IntIn { ep: 0x83, res: Ok(vec![0xA1, 0x2A, 0, 0, 0, 0, 8, 0, 0, 0, 0xB6, 0, 0, 0, 0xB6, 0]) },
    ];
    assert!(ev_ids(&cfg, &evs).is_empty());
    golden("acm_evs", &ev_sweep(&cfg, &evs));
}

#[test]
fn acm_device_descriptor() {
    let d = usbclass::dev::Dev::new(AcmFn::new(), Rate::Hs).device_desc();
    golden("acm_dev", &dev_sweep(&d));
    // a device descriptor of another class and bcdUSB, so that the class byte is not the high byte of bcdUSB
    let mut d2 = d.clone();
    d2[2] = 0x10;
    d2[3] = 0x01;
    golden("acm_dev_bcd110", &dev_sweep(&d2));
}

/// Run a clean session on a function and return the configuration and the transfers the checker saw.
fn recorded<F: usbclass::dev::Function>(f: F, rate: Rate, go: impl FnOnce(&mut usbclass::mon::Checked<usbclass::dev::LoopPipe<F>>)) -> (Vec<u8>, Vec<Ev>) {
    use usbclass::xfer::Pipe;
    let mut p = usbclass::mon::Checked::new(usbclass::dev::LoopPipe::new(f, rate));
    p.ck.record = true;
    go(&mut p);
    assert!(p.ck.ids().is_empty(), "{:?}", p.ck.ids());
    let cfg = p.config();
    let log: Vec<Ev> = p.ck.log.iter().filter(|e| !matches!(e, Ev::Config(_) | Ev::Device(_) | Ev::Rate(_))).cloned().collect();
    (cfg, log)
}

#[test]
fn uac4_extended_descriptors() {
    let run = |d: &[u8]| {
        let mut vs = usbclass::rules::Vs::default();
        usbclass::uac4::validate_ext(d, &mut vs);
        vs.rules().iter().map(|r| r.id()).collect::<Vec<_>>().join(",")
    };
    golden("uac4_ext", &common::sweep::bytes_sweep(&usbclass::uac4::ext_model(), run));
}

#[test]
fn thin_classes() {
    use usb::link::block_on;
    use usbclass::inst::*;
    golden("bb_cfg", &cfg_sweep(&cfg_of(BbFn::new(), Rate::Hs)));
    golden("tmc_cfg", &cfg_sweep(&cfg_of(TmcFn::new(), Rate::Hs)));
    golden("sic_cfg", &cfg_sweep(&cfg_of(SicFn::new(), Rate::Hs)));
    golden("mbim_cfg", &cfg_sweep(&cfg_of(MbimFn::new(), Rate::Hs)));
    let bb = BbFn::new().bos().unwrap();
    let cfg = cfg_of(BbFn::new(), Rate::Hs);
    let run = |d: &[u8]| ids_for(&cfg, &[ctl(Setup::new(0x80, 6, 0x0F00, 0, 0xFF), &[], Ok(d.to_vec()))]);
    golden("bb_bos", &common::sweep::bytes_sweep(&bb, run));
    let d = usbclass::dev::Dev::new(BbFn::new(), Rate::Hs).device_desc();
    golden("bb_dev", &dev_sweep(&d));
    let (cfg, evs) = recorded(TmcFn::new(), Rate::Hs, |p| {
        block_on(tmc_session(p, &TmcRun { seed: 2, hfault: 0 })).unwrap();
    });
    golden("tmc_evs", &ev_sweep(&cfg, &evs));
    let (cfg, evs) = recorded(SicFn::new(), Rate::Hs, |p| {
        block_on(sic_session(p)).unwrap();
    });
    golden("sic_evs", &ev_sweep(&cfg, &evs));
    let (cfg, evs) = recorded(MbimFn::new(), Rate::Hs, |p| {
        block_on(mbim_session(p, &MbimRun { seed: 2, hfault: 0 })).unwrap();
    });
    golden("mbim_evs", &ev_sweep(&cfg, &evs));
    // the USB Type-C Bridge: descriptors, and every field of every recorded transfer of a clean session
    golden("bridge_cfg", &cfg_sweep(&cfg_of(usbclass::bridge::BridgeFn::new(), Rate::Hs)));
    let (cfg, evs) = recorded(usbclass::bridge::BridgeFn::new(), Rate::Hs, |p| {
        block_on(usbclass::bridge::bridge_session(p, &usbclass::bridge::BridgeRun { seed: 2, ..Default::default() })).unwrap();
    });
    golden("bridge_evs", &ev_sweep(&cfg, &evs));
}

#[test]
fn uasp_descriptors_and_transfers() {
    use usb::link::block_on;
    use usbclass::uasp::{UaspFn, UaspRun, uasp_session};
    for (name, rate) in [("uasp_cfg_hs", Rate::Hs), ("uasp_cfg_ss", Rate::Ss)] {
        golden(name, &cfg_sweep(&cfg_of(UaspFn::new(1, rate == Rate::Ss), rate)));
    }
    for (name, rate) in [("uasp_evs_hs", Rate::Hs), ("uasp_evs_ss", Rate::Ss)] {
        let (cfg, evs) = recorded(UaspFn::new(2, rate == Rate::Ss), rate, |p| {
            block_on(uasp_session(p, &UaspRun { seed: 2, hfault: 0 })).unwrap();
        });
        let evs: Vec<Ev> = evs.into_iter().take(16).collect();
        golden(name, &ev_sweep(&cfg, &evs));
    }
}

#[test]
fn uvc_descriptors_and_transfers() {
    use usb::link::block_on;
    use usbclass::uvc::{UvcFn, UvcRun, uvc_session};
    for (name, bulk) in [("uvc_cfg_iso", false), ("uvc_cfg_bulk", true)] {
        golden(name, &cfg_sweep(&cfg_of(UvcFn::new(bulk), Rate::Hs)));
    }
    for (name, bulk) in [("uvc_evs_iso", false), ("uvc_evs_bulk", true)] {
        let (cfg, evs) = recorded(UvcFn::new(bulk), Rate::Hs, |p| {
            block_on(uvc_session(p, &UvcRun { seed: 2, hfault: 0, ..Default::default() })).unwrap();
        });
        // the first two frames' worth of payloads are enough to pin the payload header rules
        let evs: Vec<Ev> = evs.into_iter().take(14).collect();
        golden(name, &ev_sweep(&cfg, &evs));
    }
}

#[test]
fn uac_descriptors_and_transfers() {
    use usb::link::block_on;
    use usbclass::uac::{UacFn, UacRun, Ver, uac_session};
    for (name, ver, rate) in [("uac1_cfg", Ver::V1, Rate::Fs), ("uac2_cfg_hs", Ver::V2, Rate::Hs), ("uac2_cfg_fs", Ver::V2, Rate::Fs), ("uac3_cfg", Ver::V3, Rate::Hs)] {
        golden(name, &cfg_sweep(&cfg_of(UacFn::new(ver), rate)));
    }
    for (name, ver, rate) in [("uac1_evs", Ver::V1, Rate::Fs), ("uac2_evs_hs", Ver::V2, Rate::Hs), ("uac2_evs_fs", Ver::V2, Rate::Fs)] {
        let mut f = UacFn::new(ver);
        f.hs = rate == Rate::Hs;
        let (cfg, evs) = recorded(f, rate, |p| {
            block_on(uac_session(p, &UacRun { seed: 2, hfault: 0, ..Default::default() })).unwrap();
        });
        golden(name, &ev_sweep(&cfg, &evs));
    }
}

#[test]
fn net_descriptors_and_transfers() {
    use usb::link::block_on;
    use usbclass::net::{NetFn, NetRun, NtbParams, build_ntb, net_session};
    for (name, ncm, rate) in [("ecm_cfg_hs", false, Rate::Hs), ("ncm_cfg_hs", true, Rate::Hs), ("ncm_cfg_ss", true, Rate::Ss)] {
        golden(name, &cfg_sweep(&cfg_of(NetFn::new(ncm), rate)));
    }
    let (cfg, evs) = recorded(NetFn::new(true), Rate::Hs, |p| {
        block_on(net_session(p, &NetRun { seed: 2, hfault: 0 })).unwrap();
    });
    golden("ncm_evs", &ev_sweep(&cfg, &evs));
    let (cfg, evs) = recorded(NetFn::new(false), Rate::Hs, |p| {
        block_on(net_session(p, &NetRun { seed: 2, hfault: 0 })).unwrap();
    });
    golden("ecm_evs", &ev_sweep(&cfg, &evs));
    // every byte of an NTB16 and an NTB32 on the IN pipe
    let params = NtbParams::model();
    let frames = vec![vec![0xAA; 60], vec![0xBB; 100], vec![0xCC; 14]];
    for (name, fmt32) in [("ntb16", false), ("ntb32", true)] {
        let ntb = build_ntb(fmt32, 0, &frames, params.in_div, params.in_rem, params.in_align, false);
        let c = cfg_of(NetFn::new(true), Rate::Hs);
        let run = |d: &[u8]| {
            let mut evs = vec![ctl(Setup::new(0xA1, 0x80, 0, 0, 28), &[], Ok(params.bytes()))];
            if fmt32 {
                evs.push(ctl(Setup::new(0x21, 0x84, 1, 0, 0), &[], Ok(vec![])));
            }
            evs.push(Ev::SetIf { iface: 1, alt: 1, res: Ok(()) });
            evs.push(Ev::BulkIn { ep: 0x82, sid: 0, max: 4160, res: Ok(d.to_vec()) });
            ev_ids(&c, &evs).join(",")
        };
        golden(name, &common::sweep::bytes_sweep(&ntb, run));
    }
}

fn hid_cfg(len: usize) -> Vec<u8> {
    let mut v = cfg_of(usbclass::hid::HidFn::new(), Rate::Hs);
    let at = find(&v, usbclass::walk::T_HID, None, 0);
    v[at + 7] = len as u8;
    v[at + 8] = (len >> 8) as u8;
    v
}

#[test]
fn hid_descriptors() {
    for (name, rate) in [("hid_cfg_fs", Rate::Fs), ("hid_cfg_ss", Rate::Ss)] {
        golden(name, &cfg_sweep(&cfg_of(usbclass::hid::HidFn::new(), rate)));
    }
    let kbd = usbclass::hid::boot_keyboard_report();
    let idd = usbclass::hid::id_device_report();
    let run = |d: &[u8]| ids_for(&hid_cfg(kbd.len()), &[ctl(Setup::new(0x81, 6, 0x2200, 0, 0xFF), &[], Ok(d.to_vec()))]);
    golden("hid_report_kbd", &common::sweep::bytes_sweep(&kbd, run));
    let run = |d: &[u8]| ids_for(&hid_cfg(idd.len()), &[ctl(Setup::new(0x81, 6, 0x2200, 1, 0xFF), &[], Ok(d.to_vec()))]);
    golden("hid_report_id", &common::sweep::bytes_sweep(&idd, run));
}

fn ids_for(cfg: &[u8], evs: &[Ev]) -> String {
    ev_ids(cfg, evs).join(",")
}

#[test]
fn hid_transfers() {
    use usb::link::block_on;
    use usbclass::hid::{HidRun, hid_session};
    let (cfg, evs) = recorded(usbclass::hid::HidFn::new(), Rate::Hs, |p| {
        block_on(hid_session(p, &HidRun { seed: 2, hfault: 0, ..Default::default() })).unwrap();
    });
    golden("hid_evs", &ev_sweep(&cfg, &evs));
}

#[test]
fn msc_descriptors() {
    for (name, rate) in [("msc_cfg_fs", Rate::Fs), ("msc_cfg_hs", Rate::Hs), ("msc_cfg_ss", Rate::Ss)] {
        golden(name, &cfg_sweep(&cfg_of(usbclass::msc_dev::BotFn::new(1), rate)));
    }
    let d = usbclass::dev::Dev::new(usbclass::msc_dev::BotFn::new(1), Rate::Hs).device_desc();
    golden("msc_dev", &dev_sweep(&d));
}

#[test]
fn msc_transfers() {
    use usb::link::block_on;
    use usbclass::msc_host::{MscRun, msc_session};
    let (cfg, evs) = recorded(usbclass::msc_dev::BotFn::new(1), Rate::Hs, |p| {
        block_on(msc_session(p, &MscRun { seed: 1, no_16: true, ..Default::default() })).unwrap();
    });
    golden("msc_evs_len", &[format!("{} events", evs.len())]);
    golden("msc_evs", &ev_sweep(&cfg, &evs));
}
