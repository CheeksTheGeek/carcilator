// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per rule: `neg` is an exhaustive `match` over `Rule`, so a rule without a scenario cannot compile. Each scenario
//! breaks exactly one thing in an otherwise clean configuration or transfer sequence and must report exactly that rule's ID.

mod common;
use common::*;
use usb::desc::Setup;
use usbclass::Rule;
use usbclass::cdc::{AcmFn, creq};
use usbclass::dev::LoopPipe;
use usbclass::hid::{HidFault, HidFn, HidRun, boot_keyboard_report, hid_session};
use usbclass::mon::{Checked, Side};
use usbclass::net::{NetFault, NetFn, NetRun, net_session};
use usbclass::uac::{UacFault, UacFn, UacRun, Ver as UacVer, uac_session};
use usbclass::uasp::{UaspFault, UaspFn, UaspRun, uasp_session};
use usbclass::uvc::{UvcFault, UvcFn, UvcRun, uvc_session};
use usbclass::msc_dev::{BotFault, BotFn};
use usbclass::msc_host::{MscRun, hf, msc_session};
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

/// The packetisation rules: a packet-level device with the defect, behind the checked line.
fn pkt_r(r: Rule) -> Vec<&'static str> {
    use usb::link::block_on;
    use usbclass::inst::{TmcFn, tmc_dev_dep_out, tmc_header};
    use usbclass::pdev::{PktFault, PktRig};
    use usbclass::prog::{Cls, RunOpts, run};
    use usbclass::xfer::Pipe;
    let audio = |max_only: bool, hfault: u32| {
        let mut f = UacFn::new(UacVer::V2);
        f.max_only = max_only;
        let mut rig = PktRig::new(f, PktFault::None, false).expect("enumeration");
        let _ = block_on(run(Cls::Uac2, &mut rig.ck, &RunOpts { seed: 3, flags: 0, hfault }));
        rig.ids().0
    };
    match r {
        Rule::PktCtlShort => {
            let mut rig = PktRig::new(Blob, PktFault::NoCtlZlp, false).expect("enumeration");
            let _ = block_on(rig.ck.control(Setup::new(0xC0, 1, 0, 0, 128), &[]));
            rig.ids().0
        }
        Rule::PktTmcShort => {
            let mut rig = PktRig::new(TmcFn::new(), PktFault::NoZlp, false).expect("enumeration");
            let msg = vec![b'x'; 52];
            block_on(rig.ck.bulk_out(1, 0, &tmc_dev_dep_out(1, &msg, true), true)).expect("DEV_DEP_MSG_OUT");
            block_on(rig.ck.bulk_out(1, 0, &tmc_header(2, 2, 256, 0, 0), true)).expect("REQUEST_DEV_DEP_MSG_IN");
            let _ = block_on(rig.ck.bulk_in(1, 0, 512));
            rig.ids().0
        }
        Rule::PktTmcNak => {
            let mut rig = PktRig::new(TmcFn::new(), PktFault::DataWithoutRequest, false).expect("enumeration");
            let _ = block_on(rig.ck.bulk_in(1, 0, 64));
            rig.ids().0
        }
        Rule::PktHbIn => {
            let mut rig = PktRig::new(UvcFn::new_hb(), PktFault::HbWrongPid, true).expect("enumeration");
            let _ = block_on(rig.ck.control(Setup::new(0, 0, 0, 0, 0), &[]));
            let _ = block_on(run(Cls::Uvc, &mut rig.ck, &RunOpts { seed: 2, flags: 0, hfault: 0 }));
            rig.ids().0
        }
        Rule::PktHbOut => {
            // a host that sends two transactions of a high-bandwidth OUT endpoint with DATA0 / DATA0 (the model's host cannot): the records of the transfer
            use usbclass::mon::Checker;
            use usbclass::xfer::{PktEnd, PktRec};
            let cfg = cfg_of(UacFn::new_hb(), Rate::Hs);
            let mut c = Checker::for_config_at(&cfg, Rate::Hs);
            let rec = |pid: u8| PktRec { ep: 1, dir_in: false, len: 768, end: PktEnd::Iso, naks: 0, t: 0, pid };
            c.ev(1, &Ev::Pkts(vec![rec(0b1111), rec(0b1011)]));
            assert!(c.ids().is_empty(), "MDATA DATA1 is the sequence of two transactions: {:?}", c.ids());
            c.ev(2, &Ev::Pkts(vec![rec(0b0011), rec(0b0011)]));
            c.ids()
        }
        Rule::PktUacMax => audio(true, 5),
        Rule::PktUacSize => audio(false, 6),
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

// ---- mass storage ---------------------------------------------------------------------------------------------------------------

fn msc_cfg() -> Vec<u8> {
    cfg_of(BotFn::new(1), Rate::Hs)
}

fn bot_run(fault: BotFault, h: u32, side: Side) -> Vec<&'static str> {
    let mut f = BotFn::new(5);
    f.fault = fault;
    let mut p = Checked::new(LoopPipe::new(f, Rate::Hs));
    p.ck.side = side;
    let _ = usb::link::block_on(msc_session(&mut p, &MscRun { seed: 5, hfault: h, ..Default::default() }));
    p.ck.ids()
}

fn msc_r(r: Rule) -> Vec<&'static str> {
    let c = msc_cfg();
    let dev = |fault| bot_run(fault, 0, Side::Both);
    let host = |h| bot_run(BotFault::None, h, Side::Both);
    match r {
        Rule::MscIface => {
            let mut v = c;
            let at = find(&v, T_INTERFACE, None, 0);
            v[at + 6] = 0;
            cfg_ids(&v)
        }
        Rule::MscEndpoints => {
            let mut v = c;
            let at = find(&v, T_ENDPOINT, None, 0);
            v[at + 3] = 3;
            cfg_ids(&v)
        }
        Rule::MscPacketSize => {
            let mut v = c;
            let at = find(&v, T_ENDPOINT, None, 0);
            v[at + 4] = 100;
            v[at + 5] = 0;
            cfg_ids(&v)
        }
        Rule::MscSerial => {
            let mut d = usbclass::dev::Dev::new(BotFn::new(1), Rate::Hs).device_desc();
            d[16] = 0;
            let mut k = usbclass::mon::Checker::new();
            k.ev(0, &Ev::Device(d));
            k.ev(1, &Ev::Config(c));
            k.ids()
        }
        Rule::BotCbwFlags => host(hf::CBW_FLAGS),
        Rule::BotCbLength => host(hf::CB_LENGTH),
        Rule::BotLun => host(hf::LUN),
        Rule::BotQueue => host(hf::QUEUE),
        Rule::BotCbwValid => host(hf::SIGNATURE),
        Rule::BotRecovery => host(hf::NO_RECOVERY),
        Rule::BotClearStall => host(hf::NO_CLEAR),
        Rule::BotDataLength => host(hf::LONG_OUT),
        Rule::BotClassRequest => host(hf::MAXLUN_LEN),
        Rule::BotCswValid => dev(BotFault::CswSignature),
        Rule::BotCswTag => dev(BotFault::CswTag),
        Rule::BotCswStatus => dev(BotFault::CswStatus3),
        Rule::BotResidueRange => dev(BotFault::ResidueTooBig),
        Rule::BotResidueData => dev(BotFault::ResidueLie),
        Rule::BotPhaseError => dev(BotFault::NoPhaseError),
        Rule::BotCaseResidue => dev(BotFault::PadWithoutResidue),
        Rule::BotShortStall => dev(BotFault::NoShortStall),
        Rule::BotOverrun => dev(BotFault::Overrun),
        Rule::BotInvalidStall => bot_run(BotFault::NoInvalidStall, hf::SIGNATURE, Side::DeviceOnly),
        Rule::BotClassStall => dev(BotFault::MaxLunEmpty),
        Rule::BotAccept => bot_run(BotFault::StallAfterReset, hf::SIGNATURE, Side::DeviceOnly),
        Rule::ScsiInquiry => dev(BotFault::ShortInquiry),
        Rule::ScsiCapacity => dev(BotFault::CapacityMismatch),
        Rule::ScsiSense => dev(BotFault::BadSenseLength),
        Rule::ScsiSenseKey => dev(BotFault::SenseNoKey),
        Rule::ScsiData => dev(BotFault::LostWrite),
        Rule::ScsiCdbLength => host(hf::CDB_LEN),
        _ => unreachable!(),
    }
}

// ---- HID ------------------------------------------------------------------------------------------------------------------------

/// The HID configuration with the report descriptor length of interface 0 set to `len`.
fn hid_cfg(len: usize) -> Vec<u8> {
    let mut v = cfg_of(HidFn::new(), Rate::Hs);
    let at = find(&v, usbclass::walk::T_HID, None, 0);
    v[at + 7] = len as u8;
    v[at + 8] = (len >> 8) as u8;
    v
}

fn hid_get_desc(d: Vec<u8>) -> Ev {
    ctl(Setup::new(0x81, 6, 0x2200, 0, 0xFF), &[], Ok(d))
}

fn hid_run(f: HidFault) -> Vec<&'static str> {
    let mut h = HidFn::new();
    h.fault = f;
    let mut p = Checked::new(LoopPipe::new(h, Rate::Hs));
    let _ = usb::link::block_on(hid_session(&mut p, &HidRun { seed: 3, hfault: 0, ..Default::default() }));
    p.ck.ids()
}

fn hid_r(r: Rule) -> Vec<&'static str> {
    let kbd = boot_keyboard_report();
    let c = hid_cfg(kbd.len());
    let in_rep = |d: Vec<u8>| Ev::IntIn { ep: 0x81, res: Ok(d) };
    let good = HidFn::key_report(1);
    match r {
        Rule::HidDesc => hid_run(HidFault::WrongDescLength),
        Rule::HidIface => {
            let mut v = c;
            let at = find(&v, T_INTERFACE, None, 1);
            v[at + 7] = 1;
            cfg_ids(&v)
        }
        Rule::HidReportItems => {
            let mut d = kbd.clone();
            d.push(0x15);
            ev_ids(&hid_cfg(d.len()), &[hid_get_desc(d)])
        }
        Rule::HidReportStructure => {
            let mut d = kbd.clone();
            d.pop();
            ev_ids(&hid_cfg(d.len()), &[hid_get_desc(d)])
        }
        Rule::HidReportGlobals => {
            let mut d = vec![0x85, 0x00];
            d.extend(&kbd);
            ev_ids(&hid_cfg(d.len()), &[hid_get_desc(d)])
        }
        Rule::HidBootFormat => hid_run(HidFault::NotBootLayout),
        Rule::HidRequest => ev_ids(&c, &[ctl(class_if_in(1, 0x0400, 0, 8), &[], Ok(vec![0; 8]))]),
        Rule::HidResult => ev_ids(&c, &[ctl(class_if_in(2, 0, 0, 1), &[], Ok(vec![5]))]),
        Rule::HidInReport => ev_ids(&c, &[hid_get_desc(kbd.clone()), in_rep(good[..7].to_vec())]),
        Rule::HidInValue => {
            let mut g = good;
            g[2] = 0xFF;
            ev_ids(&c, &[hid_get_desc(kbd.clone()), in_rep(g)])
        }
        Rule::HidIdle => ev_ids(&c, &[hid_get_desc(kbd.clone()), in_rep(good.clone()), in_rep(good)]),
        Rule::HidStall => ev_ids(&c, &[ctl(class_if_out(0xB, 1, 1, 0), &[], Ok(vec![]))]),
        _ => unreachable!(),
    }
}

// ---- ECM / NCM ------------------------------------------------------------------------------------------------------------------

fn net_run(ncm: bool, f: NetFault, h: u32) -> Vec<&'static str> {
    let mut n = NetFn::new(ncm);
    n.fault = f;
    let mut p = Checked::new(LoopPipe::new(n, Rate::Hs));
    let _ = usb::link::block_on(net_session(&mut p, &NetRun { seed: 3, hfault: h }));
    p.ck.ids()
}

fn net_r(r: Rule) -> Vec<&'static str> {
    let c = cfg_of(NetFn::new(true), Rate::Hs);
    match r {
        Rule::EcmDesc => {
            let mut v = c;
            let at = find(&v, T_CS_INTERFACE, Some(0x0F), 0);
            v[at + 3] = 0;
            cfg_ids(&v)
        }
        Rule::EcmData => {
            let mut v = c;
            // the alternate setting 1 interface descriptor with its two endpoints is removed
            let at = find(&v, T_ENDPOINT, None, 1);
            remove(&mut v, at);
            let at = find(&v, T_ENDPOINT, None, 1);
            remove(&mut v, at);
            let at = find(&v, T_INTERFACE, None, 2);
            remove(&mut v, at);
            cfg_ids(&v)
        }
        Rule::EcmFilter => net_run(false, NetFault::None, 1),
        Rule::NcmDesc => {
            let mut v = c;
            let at = find(&v, T_CS_INTERFACE, Some(0x1A), 0);
            v[at + 4] = 2;
            cfg_ids(&v)
        }
        Rule::NcmParams => net_run(true, NetFault::NoNtb16, 0),
        Rule::NtbHeader => net_run(true, NetFault::BlockLength, 0),
        Rule::NtbNdp => net_run(true, NetFault::NoTerminator, 0),
        Rule::NtbAlign => net_run(true, NetFault::Misaligned, 0),
        Rule::NtbSequence => net_run(true, NetFault::SeqStart, 0),
        Rule::NcmRequest => net_run(true, NetFault::None, 2),
        Rule::NcmNotify => net_run(true, NetFault::NoSpeedChange, 0),
        Rule::NtbSize => net_run(true, NetFault::TooBig, 0),
        _ => unreachable!(),
    }
}

// ---- UAC ------------------------------------------------------------------------------------------------------------------------

fn uac_run(f: UacFault, h: u32) -> Vec<&'static str> {
    let mut u = UacFn::new(UacVer::V2);
    u.fault = f;
    u.hs = true;
    let mut p = Checked::new(LoopPipe::new(u, Rate::Hs));
    let _ = usb::link::block_on(uac_session(&mut p, &UacRun { seed: 3, hfault: h, ..Default::default() }));
    p.ck.ids()
}

fn uac_r(r: Rule) -> Vec<&'static str> {
    let c = cfg_of(UacFn::new(UacVer::V2), Rate::Hs);
    match r {
        Rule::UacHeader => {
            let mut v = c;
            let at = find(&v, T_CS_INTERFACE, Some(1), 0);
            v[at + 6] = v[at + 6].wrapping_add(1);
            cfg_ids(&v)
        }
        Rule::UacEntity => {
            let mut v = c;
            let at = find(&v, T_CS_INTERFACE, Some(2), 0);
            v[at + 7] = 9;
            cfg_ids(&v)
        }
        Rule::UacStream => {
            let mut v = c;
            let at = find(&v, T_CS_INTERFACE, Some(1), 1);
            v[at + 3] = 2;
            cfg_ids(&v)
        }
        Rule::UacFormat => {
            let mut v = c;
            let at = find(&v, T_CS_INTERFACE, Some(2), 1);
            v[at + 5] = 32;
            cfg_ids(&v)
        }
        Rule::UacEndpoint => {
            let mut v = c;
            let at = find(&v, T_ENDPOINT, None, 1);
            v[at + 3] = 0x01;
            cfg_ids(&v)
        }
        Rule::UacRequest => uac_run(UacFault::BadRange, 0),
        Rule::UacRate => uac_run(UacFault::RateNotKept, 0),
        Rule::UacFeedback => uac_run(UacFault::FeedbackWrong, 0),
        Rule::UacData => uac_run(UacFault::None, 1),
        _ => unreachable!(),
    }
}

// ---- UVC ------------------------------------------------------------------------------------------------------------------------

fn uvc_run(f: UvcFault, h: u32) -> Vec<&'static str> {
    let mut u = UvcFn::new(false);
    u.fault = f;
    let mut p = Checked::new(LoopPipe::new(u, Rate::Hs));
    let _ = usb::link::block_on(uvc_session(&mut p, &UvcRun { seed: 3, hfault: h, ..Default::default() }));
    p.ck.ids()
}

fn uvc_r(r: Rule) -> Vec<&'static str> {
    let c = cfg_of(UvcFn::new(false), Rate::Hs);
    let mut v = c;
    match r {
        Rule::UvcHeader => {
            let at = find(&v, T_CS_INTERFACE, Some(1), 0);
            v[at + 5] = v[at + 5].wrapping_add(1);
            cfg_ids(&v)
        }
        Rule::UvcTerminal => {
            let at = find(&v, T_CS_INTERFACE, Some(3), 0);
            v[at + 7] = 9;
            cfg_ids(&v)
        }
        Rule::UvcStreamHeader => {
            let at = find(&v, T_CS_INTERFACE, Some(1), 1);
            v[at + 6] = 0x85;
            cfg_ids(&v)
        }
        Rule::UvcFormat => {
            let at = find(&v, T_CS_INTERFACE, Some(5), 0);
            v[at + 17] = 1;
            v[at + 18] = 0;
            cfg_ids(&v)
        }
        Rule::UvcEndpoint => {
            let at = find(&v, T_ENDPOINT, None, 0);
            v[at + 4] = 0x58;
            v[at + 5] = 2;
            cfg_ids(&v)
        }
        Rule::UvcProbe => uvc_run(UvcFault::ProbeShort, 0),
        Rule::UvcCommit => uvc_run(UvcFault::None, 1),
        Rule::UvcPayloadHeader => uvc_run(UvcFault::BadHeaderLength, 0),
        Rule::UvcFrame => uvc_run(UvcFault::FidStuck, 0),
        Rule::UvcPayloadSize => uvc_run(UvcFault::OversizePayload, 0),
        Rule::UvcScr => uvc_run(UvcFault::ScrReserved, 0),
        _ => unreachable!(),
    }
}

// ---- UASP -----------------------------------------------------------------------------------------------------------------------

fn uasp_run(f: UaspFault, h: u32) -> Vec<&'static str> {
    let mut u = UaspFn::new(3, true);
    u.fault = f;
    let mut p = Checked::new(LoopPipe::new(u, Rate::Ss));
    let _ = usb::link::block_on(uasp_session(&mut p, &UaspRun { seed: 3, hfault: h }));
    p.ck.ids()
}

fn uasp_r(r: Rule) -> Vec<&'static str> {
    let mut v = cfg_of(UaspFn::new(1, true), Rate::Ss);
    match r {
        Rule::UaspIface => {
            let at = find(&v, T_INTERFACE, None, 1);
            v[at + 6] = 1;
            cfg_ids(&v)
        }
        Rule::UaspPipes => {
            let at = find(&v, 0x24, None, 0);
            v[at + 2] = 2;
            cfg_ids(&v)
        }
        Rule::UaspStreams => {
            let at = find(&v, usbclass::walk::T_SS_COMPANION, None, 3);
            v[at + 3] = 0;
            cfg_ids(&v)
        }
        Rule::UaspIu => uasp_run(UaspFault::ShortSense, 0),
        Rule::UaspTag => uasp_run(UaspFault::WrongTag, 0),
        Rule::UaspOrder => uasp_run(UaspFault::SenseBeforeData, 0),
        Rule::UaspTm => uasp_run(UaspFault::BadTmResponse, 0),
        Rule::UaspSense => uasp_run(UaspFault::BadStatus, 0),
        Rule::UaspOverlap => uasp_run(UaspFault::None, 3),
        _ => unreachable!(),
    }
}

// ---- Billboard, USBTMC, Still Image, MBIM ------------------------------------------------------------------------------------------

fn run_with<F: usbclass::dev::Function>(f: F, go: impl FnOnce(&mut Checked<LoopPipe<F>>)) -> Vec<&'static str> {
    let mut p = Checked::new(LoopPipe::new(f, Rate::Hs));
    go(&mut p);
    p.ck.ids()
}

fn inst_r(r: Rule) -> Vec<&'static str> {
    use usb::link::block_on;
    use usbclass::inst::*;
    match r {
        Rule::BbBos => run_with(BbFn { fault: BbFault::BadTotal }, |p| drop(block_on(bb_session(p)))),
        Rule::BbCap => run_with(BbFn { fault: BbFault::BadLength }, |p| drop(block_on(bb_session(p)))),
        Rule::BbIface => run_with(BbFn { fault: BbFault::BadSubclass }, |p| drop(block_on(bb_session(p)))),
        Rule::TmcIface => {
            let mut v = cfg_of(TmcFn::new(), Rate::Hs);
            let at = find(&v, T_INTERFACE, None, 0);
            v[at + 6] = 1;
            cfg_ids(&v)
        }
        Rule::TmcOutHeader => run_with(TmcFn::new(), |p| drop(block_on(tmc_session(p, &TmcRun { seed: 3, hfault: 1 })))),
        Rule::TmcInHeader => run_with({ let mut t = TmcFn::new(); t.fault = TmcFault::WrongTag; t }, |p| drop(block_on(tmc_session(p, &TmcRun { seed: 3, hfault: 0 })))),
        Rule::TmcCaps => run_with({ let mut t = TmcFn::new(); t.fault = TmcFault::ShortCaps; t }, |p| drop(block_on(tmc_session(p, &TmcRun { seed: 3, hfault: 0 })))),
        Rule::TmcTag => run_with(TmcFn::new(), |p| drop(block_on(tmc_session(p, &TmcRun { seed: 3, hfault: 2 })))),
        Rule::SicIface => {
            let mut v = cfg_of(SicFn::new(), Rate::Hs);
            let at = find(&v, T_INTERFACE, None, 0);
            v[at + 7] = 0;
            cfg_ids(&v)
        }
        Rule::SicContainer => run_with({ let mut s = SicFn::new(); s.fault = SicFault::BadLength; s }, |p| drop(block_on(sic_session(p)))),
        Rule::SicPhase => run_with({ let mut s = SicFn::new(); s.fault = SicFault::WrongTid; s }, |p| drop(block_on(sic_session(p)))),
        Rule::SicEvent => run_with({ let mut s = SicFn::new(); s.fault = SicFault::BadEvent; s }, |p| drop(block_on(sic_session(p)))),
        Rule::MbimDesc => run_with({ let mut m = MbimFn::new(); m.fault = MbimFault::SmallControl; m }, |p| drop(block_on(mbim_session(p, &MbimRun { seed: 3, hfault: 0 })))),
        Rule::MbimMsg => run_with({ let mut m = MbimFn::new(); m.fault = MbimFault::BadLength; m }, |p| drop(block_on(mbim_session(p, &MbimRun { seed: 3, hfault: 0 })))),
        Rule::MbimOpen => run_with({ let mut m = MbimFn::new(); m.fault = MbimFault::WrongTid; m }, |p| drop(block_on(mbim_session(p, &MbimRun { seed: 3, hfault: 0 })))),
        _ => unreachable!(),
    }
}

fn uac4_r() -> Vec<&'static str> {
    let mut vs = usbclass::rules::Vs::default();
    usbclass::uac4::validate_ext(&usbclass::uac4::ext_model(), &mut vs);
    assert!(vs.list.is_empty(), "{:?}", vs.list);
    let mut vs = usbclass::rules::Vs::default();
    // duplicate wDescriptorID: the second descriptor takes the first one's ID
    let mut dup = usbclass::uac4::ext_model();
    dup[22 + 6] = dup[6];
    dup[22 + 7] = dup[7];
    usbclass::uac4::validate_ext(&dup, &mut vs);
    vs.rules().iter().map(|r| r.id()).collect()
}

// ---- USB Type-C Bridge -------------------------------------------------------------------------------------------------------------

fn bridge_run(fault: usbclass::bridge::BridgeFault, hfault: u32, probe: bool, side: Side) -> Vec<&'static str> {
    use usbclass::bridge::*;
    let mut f = BridgeFn::new();
    f.fault = fault;
    let mut p = Checked::new(LoopPipe::new(f, Rate::Hs));
    p.ck.side = side;
    let _ = usb::link::block_on(bridge_session(&mut p, &BridgeRun { seed: 3, hfault, probe }));
    p.ck.ids()
}

fn bridge_r(r: Rule) -> Vec<&'static str> {
    use usbclass::bridge::BridgeFault as F;
    let dev = |f| bridge_run(f, 0, false, Side::Both);
    let host = |h| bridge_run(F::None, h, false, Side::Both);
    match r {
        Rule::BrgIface => dev(F::BadSubclass),
        Rule::BrgCap => dev(F::CapLength),
        Rule::BrgAttr => dev(F::CapNoPpm),
        Rule::BrgRequest => host(2),
        Rule::BrgCommand => host(1),
        Rule::BrgCci => dev(F::CciReserved),
        Rule::BrgResponse => dev(F::CapabilityShort),
        Rule::BrgData => dev(F::CapabilityReserved),
        Rule::BrgNotify => dev(F::NotifParam),
        Rule::BrgEnable => dev(F::RespondWhenDisabled),
        Rule::BrgSeq => bridge_run(F::AcceptsSecondCommand, 0, true, Side::DeviceOnly),
        Rule::BrgPd => dev(F::PdNothing),
        Rule::BrgHostSeq => host(5),
        _ => unreachable!(),
    }
}

fn neg(r: Rule) -> Vec<&'static str> {
    match r {
        Rule::BrgIface
        | Rule::BrgCap
        | Rule::BrgAttr
        | Rule::BrgRequest
        | Rule::BrgCommand
        | Rule::BrgCci
        | Rule::BrgResponse
        | Rule::BrgData
        | Rule::BrgNotify
        | Rule::BrgEnable
        | Rule::BrgSeq
        | Rule::BrgPd
        | Rule::BrgHostSeq => bridge_r(r),
        Rule::UacExt => uac4_r(),
        Rule::BbBos
        | Rule::BbCap
        | Rule::BbIface
        | Rule::TmcIface
        | Rule::TmcOutHeader
        | Rule::TmcInHeader
        | Rule::TmcCaps
        | Rule::TmcTag
        | Rule::SicIface
        | Rule::SicContainer
        | Rule::SicPhase
        | Rule::SicEvent
        | Rule::MbimDesc
        | Rule::MbimMsg
        | Rule::MbimOpen => inst_r(r),
        Rule::UaspIface | Rule::UaspPipes | Rule::UaspStreams | Rule::UaspIu | Rule::UaspTag | Rule::UaspOrder | Rule::UaspTm | Rule::UaspSense | Rule::UaspOverlap => uasp_r(r),
        Rule::UvcHeader
        | Rule::UvcTerminal
        | Rule::UvcStreamHeader
        | Rule::UvcFormat
        | Rule::UvcEndpoint
        | Rule::UvcProbe
        | Rule::UvcCommit
        | Rule::UvcPayloadHeader
        | Rule::UvcFrame
        | Rule::UvcScr
        | Rule::UvcPayloadSize => uvc_r(r),
        Rule::UacHeader
        | Rule::UacEntity
        | Rule::UacStream
        | Rule::UacFormat
        | Rule::UacEndpoint
        | Rule::UacRequest
        | Rule::UacRate
        | Rule::UacFeedback
        | Rule::UacData => uac_r(r),
        Rule::EcmDesc
        | Rule::EcmData
        | Rule::EcmFilter
        | Rule::NcmDesc
        | Rule::NcmParams
        | Rule::NtbHeader
        | Rule::NtbNdp
        | Rule::NtbAlign
        | Rule::NtbSequence
        | Rule::NcmRequest
        | Rule::NcmNotify
        | Rule::NtbSize => net_r(r),
        Rule::HidDesc
        | Rule::HidIface
        | Rule::HidReportItems
        | Rule::HidReportStructure
        | Rule::HidReportGlobals
        | Rule::HidBootFormat
        | Rule::HidRequest
        | Rule::HidResult
        | Rule::HidInReport
        | Rule::HidInValue
        | Rule::HidIdle
        | Rule::HidStall => hid_r(r),
        Rule::MscIface
        | Rule::MscEndpoints
        | Rule::MscPacketSize
        | Rule::MscSerial
        | Rule::BotCbwFlags
        | Rule::BotCbLength
        | Rule::BotLun
        | Rule::BotQueue
        | Rule::BotCbwValid
        | Rule::BotRecovery
        | Rule::BotClearStall
        | Rule::BotDataLength
        | Rule::BotClassRequest
        | Rule::BotCswValid
        | Rule::BotCswTag
        | Rule::BotCswStatus
        | Rule::BotResidueRange
        | Rule::BotResidueData
        | Rule::BotPhaseError
        | Rule::BotCaseResidue
        | Rule::BotShortStall
        | Rule::BotOverrun
        | Rule::BotInvalidStall
        | Rule::BotClassStall
        | Rule::BotAccept
        | Rule::ScsiInquiry
        | Rule::ScsiCapacity
        | Rule::ScsiSense
        | Rule::ScsiSenseKey
        | Rule::ScsiData
        | Rule::ScsiCdbLength => msc_r(r),
        Rule::PktCtlShort | Rule::PktTmcShort | Rule::PktTmcNak | Rule::PktUacMax | Rule::PktUacSize | Rule::PktHbIn | Rule::PktHbOut => pkt_r(r),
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
