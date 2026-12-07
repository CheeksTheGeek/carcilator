// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB device class support: descriptor parsers and validators, host class drivers written against a transfer-level [`xfer::Pipe`],
//! device-side class models ([`dev::Function`]) and cited protocol checkers ([`mon::Checker`]). Pure Rust, simulator independent.
//! Docs: `docs/ref/usbclass/README.md` (scope, ledger, limits), rule catalogue `docs/ref/usbclass/rules.md`.
//!
//! Nothing here indexes data seen on the bus with `[]`: the crate denies `clippy::indexing_slicing` and reads through [`bytes::B`].

#![deny(clippy::indexing_slicing)]
#![allow(clippy::too_many_arguments, clippy::type_complexity, clippy::new_without_default, clippy::collapsible_if)]

pub mod bridge;
pub mod bytes;
pub mod cdc;
pub mod dev;
pub mod h2;
pub mod hid;
pub mod inst;
pub mod mon;
pub mod msc;
pub mod msc_dev;
pub mod msc_host;
pub mod net;
pub mod pdev;
pub mod pkt;
pub mod prog;
pub mod scsi;
pub mod rom;
pub mod rules;
pub mod uac;
pub mod uac4;
pub mod uasp;
pub mod uvc;
pub mod walk;
pub mod xfer;

pub use periph::{Ps, Violation};
pub use rules::Rule;

use mon::ClassCheck;
use rules::Vs;
use walk::Cfg;

/// Run every descriptor rule of every class on a configuration descriptor set.
pub fn validate(cfg: &Cfg, cx: &msc::Ctx, vs: &mut Vs) {
    walk_rules(cfg, vs);
    cdc::validate(cfg, vs);
    msc::validate(cfg, cx, vs);
    hid::validate(cfg, vs);
    net::validate(cfg, vs);
    uac::validate(cfg, vs);
    uvc::validate(cfg, vs);
    uasp::validate(cfg, vs);
    bridge::validate(cfg, vs);
    inst::validate_bb_ifaces(cfg, vs);
    inst::validate_tmc(cfg, vs);
    inst::validate_sic(cfg, vs);
    inst::validate_mbim(cfg, vs);
}

/// The descriptor rules on the device descriptor.
pub fn validate_device(d: &[u8], vs: &mut Vs) {
    cdc::validate_device(d, vs);
    inst::validate_bb_device(d, vs);
    inst::validate_sic_device(d, vs);
}

/// The class checkers a configuration needs.
pub fn checkers_for(cfg: &Cfg, cx: &msc::Ctx) -> Vec<Box<dyn ClassCheck>> {
    let mut v: Vec<Box<dyn ClassCheck>> = Vec::new();
    v.push(Box::new(pkt::PktCheck::new(cfg, cx)));
    for f in uac::uac_ifaces(cfg).into_iter().filter(|f| f.sub == uac::SUB_AS && f.alt == 1) {
        if let Some(ver) = uac::Ver::from_proto(f.proto) {
            v.push(Box::new(uac::UacCheck::new_for(cfg, ver, cx.rate.is_some_and(|r| matches!(r, xfer::Rate::Hs | xfer::Rate::Ss)), Some(f.num))));
        }
    }
    v.push(Box::new(inst::bb_check()));
    if cfg.ifaces.iter().any(|f| f.class == inst::CLS_TMC) {
        v.push(Box::new(inst::TmcCheck::new(cfg)));
    }
    if cfg.ifaces.iter().any(|f| f.class == inst::CLS_IMAGE) {
        v.push(Box::new(inst::SicCheck::new(cfg)));
    }
    if cfg.ifaces.iter().any(|f| f.class == cdc::CLS_COMM && f.sub == inst::SUB_MBIM) {
        v.push(Box::new(inst::MbimCheck::new(cfg)));
    }
    if !bridge::bridge_ifaces(cfg).is_empty() {
        v.push(Box::new(bridge::BridgeCheck::new(cfg)));
    }
    if let Some(p) = uasp::uasp_ports(cfg) {
        v.push(Box::new(uasp::UaspCheck::new(p, cx.rate == Some(xfer::Rate::Ss))));
    }
    if let Some(s) = uvc::stream_of(cfg) {
        v.push(Box::new(uvc::UvcCheck::new(cfg, s)));
    }
    for (num, sub) in net::net_ifaces(cfg) {
        v.push(Box::new(net::NetCheck::new(cfg, num, sub)));
    }
    if hid::hid_ifaces(cfg).iter().any(|f| f.alt == 0) {
        v.push(Box::new(hid::HidCheck::new(cfg)));
    }
    if let Some(p) = msc::bot_ports(cfg) {
        v.push(Box::new(msc::BotCheck::new(p, cx.serial.unwrap_or(0))));
    }
    for f in cfg.ifaces.iter().filter(|f| f.class == cdc::CLS_COMM && f.sub == cdc::SUB_ACM && f.alt == 0) {
        v.push(Box::new(cdc::AcmCheck::new(cfg, f)));
    }
    v
}

fn walk_rules(cfg: &Cfg, vs: &mut Vs) {
    for i in &cfg.issues {
        vs.viol(Rule::CfgWalk, i.clone());
    }
    let nums = cfg.numbers();
    if usize::from(cfg.n_ifaces) != nums.len() {
        vs.viol(Rule::IfaceCount, format!("bNumInterfaces {} but {} interfaces", cfg.n_ifaces, nums.len()));
    }
    for f in &cfg.ifaces {
        if usize::from(f.n_eps) != f.eps.len() {
            vs.viol(Rule::IfaceCount, format!("interface {} alt {}: bNumEndpoints {} but {} endpoint descriptors", f.num, f.alt, f.n_eps, f.eps.len()));
        }
    }
    for (k, ia) in cfg.iads.iter().enumerate() {
        let members: Vec<u8> = cfg.ifaces.iter().filter(|f| f.iad == Some(k)).map(|f| f.num).collect();
        let want: Vec<u8> = (0..ia.count).map(|i| ia.first.wrapping_add(i)).collect();
        let mut seen = members.clone();
        seen.dedup();
        if ia.raw.len() != 8 || ia.count == 0 || seen != want {
            vs.viol(Rule::IadOrder, format!("association {k}: first {} count {} but the interfaces following it are {:?}", ia.first, ia.count, seen));
        }
    }
}
