// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per rule: `neg` is an exhaustive `match` over `Rule`, so a rule without a scenario cannot compile. Each scenario
//! breaks exactly one thing in an otherwise clean configuration or transfer sequence and must report exactly that rule's ID.

mod common;
use common::*;
use usb::desc::Setup;
use usbclass::Rule;
use usbclass::cdc::{AcmFn, creq};
use usbclass::walk::{T_CS_INTERFACE, T_ENDPOINT, T_INTERFACE};
use usbclass::xfer::{Ev, Rate, XErr, class_if_in, class_if_out};

fn acm() -> Vec<u8> {
    cfg_of(AcmFn::new(), Rate::Hs)
}

fn lc(rate: u32, bits: u8) -> Vec<u8> {
    let mut v = rate.to_le_bytes().to_vec();
    v.extend_from_slice(&[0, 0, bits]);
    v
}

fn ctl(s: Setup, out: &[u8], res: Result<Vec<u8>, XErr>) -> Ev {
    Ev::Ctl { s, out: out.to_vec(), res }
}

fn gen_r(r: Rule) -> Vec<&'static str> {
    let c = acm();
    match r {
        Rule::CfgWalk => {
            let mut v = c;
            v[2] = v[2].wrapping_add(1);
            cfg_ids(&v)
        }
        Rule::IadOrder => {
            let mut v = c;
            let at = find(&v, T_INTERFACE, None, 0);
            insert(&mut v, at, &[8, 0x0B, 0, 3, 2, 2, 1, 0]);
            cfg_ids(&v)
        }
        Rule::IfaceCount => {
            let mut v = c;
            v[4] = 3;
            cfg_ids(&v)
        }
        _ => unreachable!(),
    }
}

fn cdc(r: Rule) -> Vec<&'static str> {
    let c = acm();
    let ep = |v: u8| -> u8 { v };
    let _ = ep;
    match r {
        Rule::CdcHeader => {
            let mut v = c;
            let at = find(&v, T_CS_INTERFACE, Some(0), 0);
            v[at + 1] = 0x21;
            cfg_ids(&v)
        }
        Rule::CdcUnion => {
            let mut v = c;
            let at = find(&v, T_CS_INTERFACE, Some(6), 0);
            v[at + 4] = 9;
            cfg_ids(&v)
        }
        Rule::CdcDataIface => {
            let mut v = c;
            let at = find(&v, T_INTERFACE, None, 1);
            v[at + 6] = 1;
            cfg_ids(&v)
        }
        Rule::CdcDevClass => {
            let mut d = usbclass::dev::Dev::new(AcmFn::new(), Rate::Hs).device_desc();
            d[5] = 1;
            let mut k = usbclass::mon::Checker::new();
            k.ev(0, &Ev::Device(d));
            k.ids()
        }
        Rule::CdcNotif => ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(vec![0xA1, 0x20, 0, 0, 0, 0, 2]) }]),
        Rule::CdcStall => ev_ids(&c, &[ctl(class_if_out(0x11, 0, 0, 0), &[], Ok(vec![]))]),
        _ => unreachable!(),
    }
}

fn acm_r(r: Rule) -> Vec<&'static str> {
    let c = acm();
    match r {
        Rule::AcmDesc => {
            let mut v = c;
            let at = find(&v, T_CS_INTERFACE, Some(2), 0);
            v[at + 3] |= 0x10;
            cfg_ids(&v)
        }
        Rule::AcmIface => {
            let mut v = c;
            let at = find(&v, T_ENDPOINT, None, 0);
            v[at + 3] = 2;
            cfg_ids(&v)
        }
        Rule::AcmLcLen => ev_ids(&c, &[ctl(class_if_out(creq::SET_LINE_CODING, 0, 0, 6), &lc(9600, 8)[..6], Ok(vec![]))]),
        Rule::AcmLcValue => ev_ids(&c, &[ctl(class_if_out(creq::SET_LINE_CODING, 0, 0, 7), &lc(9600, 9), Ok(vec![]))]),
        Rule::AcmLcReadback => ev_ids(
            &c,
            &[ctl(class_if_out(creq::SET_LINE_CODING, 0, 0, 7), &lc(9600, 8), Ok(vec![])), ctl(class_if_in(creq::GET_LINE_CODING, 0, 0, 7), &[], Ok(lc(19200, 8)))],
        ),
        Rule::AcmCtrlLine => ev_ids(&c, &[ctl(class_if_out(creq::SET_CONTROL_LINE_STATE, 4, 0, 0), &[], Ok(vec![]))]),
        Rule::AcmSerialState => ev_ids(&c, &[Ev::IntIn { ep: 0x83, res: Ok(vec![0xA1, 0x20, 0, 0, 0, 0, 2, 0, 0x80, 0]) }]),
        Rule::AcmRequestSupport => ev_ids(&c, &[ctl(class_if_out(creq::SET_LINE_CODING, 0, 0, 7), &lc(9600, 8), Err(XErr::Stall))]),
        _ => unreachable!(),
    }
}

fn neg(r: Rule) -> Vec<&'static str> {
    match r {
        Rule::CfgWalk | Rule::IadOrder | Rule::IfaceCount => gen_r(r),
        Rule::CdcHeader | Rule::CdcUnion | Rule::CdcDataIface | Rule::CdcDevClass | Rule::CdcNotif | Rule::CdcStall => cdc(r),
        Rule::AcmDesc | Rule::AcmIface | Rule::AcmLcLen | Rule::AcmLcValue | Rule::AcmLcReadback | Rule::AcmCtrlLine | Rule::AcmSerialState | Rule::AcmRequestSupport => acm_r(r),
    }
}

#[test]
fn every_rule_has_a_negative_that_reports_exactly_it() {
    // the clean configuration reports nothing
    assert!(cfg_ids(&acm()).is_empty());
    let mut bad = Vec::new();
    for r in Rule::ALL {
        let got = neg(*r);
        if got != vec![r.id()] {
            bad.push(format!("{}: got {:?}", r.id(), got));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
