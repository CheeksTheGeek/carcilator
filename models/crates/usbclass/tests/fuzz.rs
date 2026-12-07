// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Nothing a device or host puts on the bus may panic, overflow or hang the checkers: random multi-byte damage to every class's
//! configuration descriptors and random transfers (setup packets, data of random length and content, every way a transfer ends)
//! on every endpoint. Run in release and (overflow checks) in debug.

mod common;
use common::*;
use usb::desc::Setup;
use usbclass::bytes::Prng;
use usbclass::cdc::AcmFn;
use usbclass::hid::HidFn;
use usbclass::msc_dev::BotFn;
use usbclass::net::NetFn;
use usbclass::uac::{UacFn, Ver};
use usbclass::uvc::UvcFn;
use usbclass::xfer::{Ev, Rate, XErr};

fn configs() -> Vec<Vec<u8>> {
    vec![
        cfg_of(AcmFn::new(), Rate::Hs),
        cfg_of(BotFn::new(1), Rate::Hs),
        cfg_of(HidFn::new(), Rate::Hs),
        cfg_of(NetFn::new(true), Rate::Hs),
        cfg_of(NetFn::new(false), Rate::Ss),
        cfg_of(UacFn::new(Ver::V1), Rate::Fs),
        cfg_of(UacFn::new(Ver::V2), Rate::Hs),
        cfg_of(UacFn::new(Ver::V3), Rate::Hs),
        cfg_of(UvcFn::new(false), Rate::Hs),
        cfg_of(UvcFn::new(true), Rate::Hs),
        cfg_of(usbclass::uasp::UaspFn::new(1, true), Rate::Ss),
        cfg_of(usbclass::inst::BbFn::new(), Rate::Hs),
        cfg_of(usbclass::inst::TmcFn::new(), Rate::Hs),
        cfg_of(usbclass::inst::SicFn::new(), Rate::Hs),
        cfg_of(usbclass::inst::MbimFn::new(), Rate::Hs),
        cfg_of(usbclass::bridge::BridgeFn::new(), Rate::Hs),
    ]
}

fn rand_res<T>(r: &mut Prng, ok: T) -> Result<T, XErr> {
    match r.below(6) {
        0 => Err(XErr::Stall),
        1 => Err(XErr::Nak),
        2 => Err(XErr::Timeout),
        3 => Err(XErr::Proto("x".into())),
        _ => Ok(ok),
    }
}

fn rand_data(r: &mut Prng) -> Vec<u8> {
    let n = match r.below(4) {
        0 => r.below(16),
        1 => r.below(64),
        2 => r.below(600),
        _ => 13 + r.below(3),
    } as usize;
    let mut d = r.bytes(n);
    // half of the time plant a plausible header so that deeper code runs
    if r.below(2) == 0 && d.len() >= 4 {
        let sig: [u8; 4] = match r.below(4) {
            0 => [0x55, 0x53, 0x42, 0x43],
            1 => [0x55, 0x53, 0x42, 0x53],
            2 => [0x4E, 0x43, 0x4D, 0x48],
            _ => [0x6E, 0x63, 0x6D, 0x68],
        };
        for (k, b) in sig.iter().enumerate() {
            if let Some(x) = d.get_mut(k) {
                *x = *b;
            }
        }
    }
    d
}

fn rand_ev(r: &mut Prng) -> Ev {
    let ep = [0x01u8, 0x81, 0x02, 0x82, 0x83, 0x03, 0x85][r.below(7) as usize];
    let ep_n = if r.below(2) == 0 { ep } else { ep & 0xF };
    match r.below(9) {
        0 | 1 => {
            let s = Setup::new(r.pick(&[0x21u8, 0xA1, 0x22, 0xA2, 0x80, 0x81, 0x02, 0x40]), r.next_u64() as u8, r.next_u64() as u16, r.pick(&[0u16, 1, 2, 0x0100, 0x0400]), r.pick(&[0u16, 1, 2, 7, 8, 34, 0xFFFF]));
            let out = rand_data(r);
            let d = rand_data(r);
            let res = rand_res(r, d);
            Ev::Ctl { s, out, res }
        }
        2 | 3 => Ev::BulkOut { ep: ep_n, sid: r.pick(&[0u16, 1, 5]), data: rand_data(r), zlp: false, res: rand_res(r, ()) },
        4 | 5 => Ev::BulkIn { ep: ep_n, sid: r.pick(&[0u16, 1, 5]), max: r.pick(&[0usize, 1, 13, 36, 512, 4096, usize::MAX]), res: { let d = rand_data(r); rand_res(r, d) } },
        6 => Ev::IntIn { ep: ep_n, res: { let d = rand_data(r); rand_res(r, d) } },
        7 => {
            if r.below(2) == 0 {
                Ev::IsoIn { ep: ep_n, res: Some(rand_data(r)) }
            } else {
                Ev::IsoOut { ep: ep_n, data: rand_data(r) }
            }
        }
        _ => Ev::SetIf { iface: r.below(3) as u8, alt: r.below(3) as u8, res: rand_res(r, ()) },
    }
}

#[test]
fn random_extended_descriptors_never_panic() {
    let mut r = Prng::new(77);
    for n in 0..2000 {
        let mut vs = usbclass::rules::Vs::default();
        usbclass::uac4::validate_ext(&r.bytes(n % 200), &mut vs);
    }
}

#[test]
fn random_damage_and_traffic_never_panic() {
    let mut r = Prng::new(0xC1A55);
    for cfg in configs() {
        for _ in 0..300 {
            let mut c = cfg.clone();
            for _ in 0..r.range(1, 6) {
                let i = r.below(c.len() as u64) as usize;
                if let Some(b) = c.get_mut(i) {
                    *b = r.next_u64() as u8;
                }
            }
            if r.below(8) == 0 {
                let n = r.below(c.len() as u64) as usize;
                c.truncate(n);
            }
            let _ = cfg_ids(&c);
            let evs: Vec<Ev> = (0..r.range(1, 30)).map(|_| rand_ev(&mut r)).collect();
            let _ = ev_ids(&c, &evs);
        }
        // the undamaged configuration with random traffic
        for _ in 0..300 {
            let evs: Vec<Ev> = (0..r.range(1, 40)).map(|_| rand_ev(&mut r)).collect();
            let _ = ev_ids(&cfg, &evs);
        }
    }
}
