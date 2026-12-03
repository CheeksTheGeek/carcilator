// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Negative scenarios of the 68B flit, link layer, retry, ARB/MUX and 256B flit rules: hand-built flit / ALMP streams fed to the checkers.
#![allow(dead_code)]

use cxl::amlink::AmLink;
use cxl::armux::*;
use cxl::chk256::*;
use cxl::flex::Dir;
use cxl::flit256 as f2;
use cxl::flit68::*;
use cxl::link256::Link256;
use cxl::llchk::*;
use cxl::msg::{Kind, Msg};
use cxl::{Reporter, Rule};

// ---------------------------------------------------------------------------------------------------------------------------------
// 68B builders
// ---------------------------------------------------------------------------------------------------------------------------------

pub fn ctl(k: CtlKind) -> [u8; 66] {
    with_crc(&Ctl::new(k).pack())
}

pub fn llcrd(ack: u8, ak: bool, req: u8, data: u8, rsp: u8) -> [u8; 66] {
    with_crc(&Ctl::llcrd(ack, ak, req, data, rsp).pack())
}

pub fn empty_slots(dir: Dir) -> [Slot; 4] {
    let _ = dir;
    [Slot::Msgs(0, vec![]), Slot::Msgs(1, vec![]), Slot::Msgs(1, vec![]), Slot::Msgs(1, vec![])]
}

pub fn proto(dir: Dir, hdr: Hdr, slots: [Slot; 4]) -> [u8; 66] {
    Flit::Protocol { hdr, slots }.encode(dir)
}

pub fn patch(f: &mut [u8; 66], i: usize, v: u8) {
    f[i] = v;
    let c = crc16(&f[..64]);
    f[64] = c as u8;
    f[65] = (c >> 8) as u8;
}

pub fn msg(k: Kind, id: u16) -> Msg {
    let mut m = Msg::new(k);
    m.id = id;
    m
}

/// A checker that has seen link layer initialisation on both sides and 16 credits of every channel in both directions. Returns the receive sequence of the Dn endpoint.
pub fn init_checker(cfg: LlChkCfg, wrap: u8) -> (LlChecker, usize) {
    let mut c = LlChecker::new(cfg);
    let idle = ctl(CtlKind::RetryIdle);
    for d in [Dir::Dn, Dir::Up] {
        c.feed(LlEv::Tx(d, idle));
        c.feed(LlEv::Rx(d, Some(idle)));
    }
    let init = ctl(CtlKind::InitParam { version: 2, llr_wrap: wrap });
    for d in [Dir::Dn, Dir::Up] {
        c.feed(LlEv::Tx(d, init));
    }
    for d in [Dir::Dn, Dir::Up] {
        c.feed(LlEv::Rx(d, Some(init)));
    }
    // credits: the Up endpoint gives the host H2D (cache) and M2S Req / RwD (mem), the host gives the device D2H and S2M DRS / NDR
    let cache = llcrd(0, false, 5, 5, 5);
    let memu = llcrd(0, false, 0xD, 0xD, 0);
    let memd = llcrd(0, false, 0, 0xD, 0xD);
    for (d, f) in [(Dir::Up, cache), (Dir::Up, memu), (Dir::Dn, cache), (Dir::Dn, memd)] {
        c.feed(LlEv::Tx(d, f));
        c.feed(LlEv::Rx(d, Some(f)));
    }
    assert!(c.r.is_clean(), "init: {:?}", c.r.v);
    (c, 3)
}

fn ids(r: &Reporter) -> Vec<&'static str> {
    r.ids()
}

pub fn tx(c: &mut LlChecker, d: Dir, f: [u8; 66]) {
    c.feed(LlEv::Tx(d, f));
}

pub fn default_init() -> LlChecker {
    init_checker(LlChkCfg::default(), 31).0
}

fn frames(c: &mut LlChecker, d: Dir, n: usize) {
    for _ in 0..n {
        tx(c, d, ctl(CtlKind::RetryFrame));
    }
}

pub fn hdr() -> Hdr {
    Hdr { sz: true, ..Hdr::default() }
}

pub fn ll_neg(rule: Rule) -> Vec<&'static str> {
    let dn = Dir::Dn;
    let up = Dir::Up;
    match rule {
        Rule::FlitCrc => {
            let mut c = default_init();
            let mut f = proto(dn, hdr(), empty_slots(dn));
            f[64] ^= 1;
            tx(&mut c, dn, f);
            ids(&c.r)
        }
        Rule::HdrReserved => {
            let mut c = default_init();
            let h = Hdr { rsvd: 1, ..hdr() };
            tx(&mut c, dn, proto(dn, h, empty_slots(dn)));
            ids(&c.r)
        }
        Rule::SlotReserved => {
            // a 68B flit with a reserved bit of slot 1 (G1: 4 H2D Rsp / 4 D2H Rsp use bits 0..127 except byte 3 bit 7 of each message: the RV of the second Rsp) set
            let mut c = default_init();
            let mut f = proto(dn, hdr(), empty_slots(dn));
            // byte 32 + 15: the last byte of slot 2 (format G1) is RSVD in every direction of the empty slot formats
            let last = f[16 * 3 - 1];
            patch(&mut f, 16 * 3 - 1, last | 0x80);
            tx(&mut c, dn, f);
            // and in a 256B flit: slot 1 (format 2, Figure 4-50) byte 3 bits 4:3 are RSVD
            let mut x = x2_init();
            let mut body = x2flit(up, f2::FlitType::CacheMem, true, x2slots(up), 0x08);
            body[16 + 3] |= 0x08;
            x.feed(X2Ev::Flit(up, Src::CacheMem, body));
            assert_eq!(x.r.ids(), vec!["CXL-FL14"], "256B");
            ids(&c.r)
        }
        Rule::SlotFormat => {
            let mut c = default_init();
            let mut f = proto(dn, hdr(), empty_slots(dn));
            // slot 2 format 7 (reserved)
            let b1 = (f[1] & !(7 << 3)) | 7 << 3;
            patch(&mut f, 1, b1);
            tx(&mut c, dn, f);
            ids(&c.r)
        }
        Rule::CtlStatic => {
            let mut c = default_init();
            let mut f = ctl(CtlKind::RetryIdle);
            patch(&mut f, 7, 1);
            tx(&mut c, dn, f);
            ids(&c.r)
        }
        Rule::SzBe => {
            let mut c = default_init();
            let mut s = empty_slots(dn);
            s[0] = Slot::Msgs(4, vec![Some(msg(Kind::M2sRwd, 1))]);
            s[1] = Slot::Data([1; 16]);
            s[2] = Slot::Data([2; 16]);
            tx(&mut c, dn, proto(dn, Hdr { sz: false, ..Hdr::default() }, s));
            ids(&c.r)
        }
        Rule::MaxMessages => {
            let mut c = default_init();
            let mut s = empty_slots(dn);
            s[0] = Slot::Msgs(1, vec![None, Some(msg(Kind::H2dRsp, 1)), Some(msg(Kind::H2dRsp, 2))]);
            s[1] = Slot::Msgs(1, (3..7).map(|i| Some(msg(Kind::H2dRsp, i))).collect());
            tx(&mut c, dn, proto(dn, hdr(), s));
            ids(&c.r)
        }
        Rule::TightPacking => {
            let mut c = default_init();
            let mut s = empty_slots(dn);
            s[1] = Slot::Msgs(1, vec![None, Some(msg(Kind::H2dRsp, 1)), None, None]);
            tx(&mut c, dn, proto(dn, hdr(), s));
            ids(&c.r)
        }
        Rule::DataAfterHeader => {
            let mut c = default_init();
            let mut s = empty_slots(dn);
            s[0] = Slot::Msgs(4, vec![Some(msg(Kind::M2sRwd, 1))]);
            s[1] = Slot::Msgs(1, vec![Some(msg(Kind::H2dRsp, 2)), None, None, None]);
            tx(&mut c, dn, proto(dn, hdr(), s));
            ids(&c.r)
        }
        Rule::Rollover => {
            let mut c = default_init();
            // flit A: a data header in slot 2, its first chunk in slot 3, three chunks roll over
            let mut a = empty_slots(dn);
            a[2] = Slot::Msgs(5, vec![Some(msg(Kind::M2sRwd, 1)), None]);
            a[3] = Slot::Data([9; 16]);
            tx(&mut c, dn, proto(dn, hdr(), a));
            // flit B: slots 1..3 must carry the chunks
            let mut b = empty_slots(dn);
            b[1] = Slot::Data([1; 16]);
            tx(&mut c, dn, proto(dn, hdr(), b));
            ids(&c.r)
        }
        Rule::MdhRules => {
            let mut c = default_init();
            let mut s = empty_slots(dn);
            s[0] = Slot::Msgs(3, vec![Some(msg(Kind::H2dDh, 1)), None, None, None]);
            s[1] = Slot::Data([1; 16]);
            s[2] = Slot::Data([2; 16]);
            s[3] = Slot::Data([3; 16]);
            tx(&mut c, dn, proto(dn, hdr(), s));
            ids(&c.r)
        }
        Rule::ControlInAllData => {
            let mut c = default_init();
            let mut a = empty_slots(dn);
            a[3] = Slot::Msgs(5, vec![Some(msg(Kind::M2sRwd, 1)), None]);
            tx(&mut c, dn, proto(dn, hdr(), a));
            tx(&mut c, dn, ctl(CtlKind::RetryIdle));
            ids(&c.r)
        }
        Rule::ProtocolId => {
            let mut r = Reporter::new();
            let f = frame(0x1234, &[0u8; 66]);
            check_frame68(&mut r, dn, &f);
            ids(&r)
        }
        Rule::NullFlit => {
            let mut r = Reporter::new();
            let mut n = [0u8; 66];
            n[10] = 1;
            check_frame68(&mut r, dn, &frame(pid::NULL, &n));
            ids(&r)
        }
        Rule::InitFirst => {
            let mut c = LlChecker::new(LlChkCfg::default());
            tx(&mut c, dn, proto(dn, hdr(), empty_slots(dn)));
            ids(&c.r)
        }
        Rule::InitAfterRx => {
            let mut c = LlChecker::new(LlChkCfg::default());
            tx(&mut c, dn, ctl(CtlKind::InitParam { version: 2, llr_wrap: 31 }));
            ids(&c.r)
        }
        Rule::InitOnce => {
            let mut c = default_init();
            tx(&mut c, dn, ctl(CtlKind::InitParam { version: 2, llr_wrap: 31 }));
            ids(&c.r)
        }
        Rule::InitQuiet => {
            let mut c = LlChecker::new(LlChkCfg::default());
            c.feed(LlEv::Rx(up, Some(ctl(CtlKind::RetryIdle))));
            tx(&mut c, dn, ctl(CtlKind::InitParam { version: 2, llr_wrap: 31 }));
            tx(&mut c, dn, proto(dn, hdr(), empty_slots(dn)));
            ids(&c.r)
        }
        Rule::InitParamFields => {
            let mut c = LlChecker::new(LlChkCfg::default());
            c.feed(LlEv::Rx(up, Some(ctl(CtlKind::RetryIdle))));
            tx(&mut c, dn, ctl(CtlKind::InitParam { version: 2, llr_wrap: 20 }));
            ids(&c.r)
        }
        Rule::CreditAccounting => {
            let mut c = LlChecker::new(LlChkCfg::default());
            let idle = ctl(CtlKind::RetryIdle);
            let init = ctl(CtlKind::InitParam { version: 2, llr_wrap: 31 });
            c.feed(LlEv::Rx(up, Some(idle)));
            c.feed(LlEv::Rx(dn, Some(idle)));
            tx(&mut c, dn, init);
            tx(&mut c, up, init);
            c.feed(LlEv::Rx(up, Some(init)));
            c.feed(LlEv::Rx(dn, Some(init)));
            let mut s = empty_slots(dn);
            s[0] = Slot::Msgs(0, vec![Some(msg(Kind::H2dReq, 1)), None]);
            tx(&mut c, dn, proto(dn, hdr(), s));
            ids(&c.r)
        }
        Rule::CreditEncoding => {
            let mut c = default_init();
            tx(&mut c, dn, proto(dn, Hdr { req_crd: 0xD, ..hdr() }, empty_slots(dn)));
            ids(&c.r)
        }
        Rule::AckGranularity => {
            let mut c = default_init();
            tx(&mut c, dn, proto(dn, Hdr { ak: true, ..hdr() }, empty_slots(dn)));
            ids(&c.r)
        }
        Rule::FullAck => {
            let mut c = default_init();
            tx(&mut c, dn, llcrd(0x64 & 0xF7, false, 0, 0, 0));
            ids(&c.r)
        }
        Rule::RetryBufferRoom => {
            let (mut c, _) = init_checker(LlChkCfg::default(), 21);
            // 22 entries: INIT and two LLCRD used 3 entries; 18 more flits leave 1 free, the next one is sent with NumFreeBuf = 1
            for _ in 0..19 {
                tx(&mut c, dn, proto(dn, hdr(), empty_slots(dn)));
            }
            ids(&c.r)
        }
        Rule::LlcrdForcing => {
            let mut c = default_init();
            for _ in 0..14 {
                c.feed(LlEv::Rx(up, Some(proto(up, hdr(), empty_slots(up)))));
            }
            for _ in 0..10 {
                tx(&mut c, dn, proto(dn, hdr(), empty_slots(dn)));
            }
            ids(&c.r)
        }
        Rule::RetryFraming => {
            let (mut c, es) = init_checker(LlChkCfg::default(), 31);
            c.feed(LlEv::Rx(up, None));
            frames(&mut c, dn, 3);
            tx(&mut c, dn, ctl(CtlKind::RetryReq { eseq: es as u8, num_retry: 0, num_phy_reinit: 0 }));
            ids(&c.r)
        }
        Rule::RetryReqAfterError => {
            let mut c = default_init();
            c.feed(LlEv::Rx(up, None));
            tx(&mut c, dn, proto(dn, hdr(), empty_slots(dn)));
            ids(&c.r)
        }
        Rule::RetryReqEseq => {
            let mut c = default_init();
            c.feed(LlEv::Rx(up, None));
            frames(&mut c, dn, 5);
            tx(&mut c, dn, ctl(CtlKind::RetryReq { eseq: 9, num_retry: 0, num_phy_reinit: 0 }));
            ids(&c.r)
        }
        Rule::RetryNumRetry => {
            let (mut c, es) = init_checker(LlChkCfg::default(), 31);
            c.feed(LlEv::Rx(up, None));
            frames(&mut c, dn, 5);
            tx(&mut c, dn, ctl(CtlKind::RetryReq { eseq: es as u8, num_retry: 0, num_phy_reinit: 0 }));
            for _ in 0..4096 {
                tx(&mut c, dn, ctl(CtlKind::RetryIdle));
            }
            frames(&mut c, dn, 5);
            tx(&mut c, dn, ctl(CtlKind::RetryReq { eseq: es as u8, num_retry: 0, num_phy_reinit: 0 }));
            ids(&c.r)
        }
        Rule::RetryAckSent => {
            let mut c = default_init();
            frames(&mut c, dn, 5);
            tx(&mut c, dn, ctl(CtlKind::RetryAck { empty: false, viral: false, num_retry: 0, wr_ptr: 0, eseq: 0, num_free_buf: 0 }));
            ids(&c.r)
        }
        Rule::ReplayContent => {
            let mut c = default_init();
            let good: Vec<[u8; 66]> = (0..3).map(|i| proto(dn, hdr(), {
                let mut s = empty_slots(dn);
                s[0] = Slot::Msgs(0, vec![None, Some(msg(Kind::H2dRsp, i))]);
                s
            })).collect();
            for f in &good {
                tx(&mut c, dn, *f);
            }
            // the peer asks for a replay from the flit with sequence number 4 (INIT = 0, two LLCRD = 1, 2, then 3, 4, 5)
            for _ in 0..5 {
                c.feed(LlEv::Rx(up, Some(ctl(CtlKind::RetryFrame))));
            }
            c.feed(LlEv::Rx(up, Some(ctl(CtlKind::RetryReq { eseq: 4, num_retry: 0, num_phy_reinit: 0 }))));
            frames(&mut c, dn, 5);
            tx(&mut c, dn, ctl(CtlKind::RetryAck { empty: false, viral: false, num_retry: 0, wr_ptr: 6, eseq: 4, num_free_buf: 0 }));
            // wrong first retransmission: flit 5 instead of 4
            tx(&mut c, dn, good[2]);
            ids(&c.r)
        }
        Rule::ViralCrcError | Rule::ViralInRetryAck => {
            let msgflit = |i: u16| proto(dn, hdr(), {
                let mut s = empty_slots(dn);
                s[0] = Slot::Msgs(0, vec![None, Some(msg(Kind::H2dRsp, i))]);
                s
            });
            let mut c = default_init();
            c.feed(LlEv::Viral(dn));
            if rule == Rule::ViralCrcError {
                // a flit with a CRC error within the window is the viral marker (the same flit with a good CRC is not)
                let mut ok = default_init();
                ok.feed(LlEv::Viral(dn));
                let mut bad = msgflit(0);
                bad[64] ^= 0xFF;
                tx(&mut ok, dn, bad);
                assert!(ok.r.is_clean(), "{:?}", ok.r.ids());
                for i in 0..4 {
                    tx(&mut c, dn, msgflit(i));
                }
            } else {
                let mut bad = msgflit(0);
                bad[64] ^= 0xFF;
                tx(&mut c, dn, bad);
                // the peer saw the CRC error and asks for a replay; the RETRY.Ack without the viral status
                for _ in 0..5 {
                    c.feed(LlEv::Rx(up, Some(ctl(CtlKind::RetryFrame))));
                }
                c.feed(LlEv::Rx(up, Some(ctl(CtlKind::RetryReq { eseq: 3, num_retry: 0, num_phy_reinit: 0 }))));
                frames(&mut c, dn, 5);
                tx(&mut c, dn, ctl(CtlKind::RetryAck { empty: false, viral: false, num_retry: 0, wr_ptr: 4, eseq: 3, num_free_buf: 0 }));
            }
            ids(&c.r)
        }
        Rule::RetryTimeout => {
            let (mut c, es) = init_checker(LlChkCfg::default(), 31);
            c.feed(LlEv::Rx(up, None));
            frames(&mut c, dn, 5);
            tx(&mut c, dn, ctl(CtlKind::RetryReq { eseq: es as u8, num_retry: 0, num_phy_reinit: 0 }));
            for _ in 0..10 {
                tx(&mut c, dn, ctl(CtlKind::RetryIdle));
            }
            frames(&mut c, dn, 5);
            tx(&mut c, dn, ctl(CtlKind::RetryReq { eseq: es as u8, num_retry: 1, num_phy_reinit: 0 }));
            ids(&c.r)
        }
        Rule::RetryEscalation => {
            let cfg = LlChkCfg { timeout: 10, max_num_retry: 3, ..LlChkCfg::default() };
            let (mut c, es) = init_checker(cfg, 31);
            c.feed(LlEv::Rx(up, None));
            for k in 0..6u8 {
                frames(&mut c, dn, 5);
                tx(&mut c, dn, ctl(CtlKind::RetryReq { eseq: es as u8, num_retry: k, num_phy_reinit: 0 }));
                for _ in 0..12 {
                    tx(&mut c, dn, ctl(CtlKind::RetryIdle));
                }
            }
            ids(&c.r)
        }
        _ => unreachable!("not a link layer rule: {rule:?}"),
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// ARB/MUX
// ---------------------------------------------------------------------------------------------------------------------------------

pub fn up_link(f256: bool) -> AmLink {
    let mut l = AmLink::new(f256);
    l.bring_up();
    assert!(l.active() && l.chk.r.is_clean());
    l
}

pub fn req(state: u8, inst: u8) -> [u8; 4] {
    Almp::Vlsm { req: true, state, inst }.bytes()
}

pub fn st(state: u8, inst: u8) -> [u8; 4] {
    Almp::Vlsm { req: false, state, inst }.bytes()
}

pub fn am_neg(rule: Rule) -> Vec<&'static str> {
    let dn = Dir::Dn;
    let up = Dir::Up;
    match rule {
        Rule::AlmpFormat => {
            let mut c = ArbMuxChecker::new(false);
            c.feed(AmEv::Tx(dn, [1, 8, 0x81, 1], true));
            c.r.ids()
        }
        Rule::AlmpEncoding => {
            let mut c = ArbMuxChecker::new(false);
            c.feed(AmEv::Tx(dn, req(enc::RESET, 1), true));
            c.r.ids()
        }
        Rule::ActiveHandshake => {
            let mut c = ArbMuxChecker::new(false);
            c.feed(AmEv::State(dn, 1, Vlsm::Active));
            c.r.ids()
        }
        Rule::FirstAlmpFromDp => {
            let mut c = ArbMuxChecker::new(false);
            c.feed(AmEv::Tx(up, req(enc::ACTIVE, 1), true));
            c.r.ids()
        }
        Rule::FlitsOnlyActive => {
            let mut c = ArbMuxChecker::new(false);
            c.feed(AmEv::Flit(dn, 1));
            c.r.ids()
        }
        Rule::PmFromUpstream => {
            let mut l = up_link(false);
            l.chk.feed(AmEv::Tx(dn, req(enc::L1_0, 1), true));
            l.chk.r.ids()
        }
        Rule::PmNoStatus68 => {
            let mut l = AmLink::new(false);
            l.bring_up();
            l.dn.accept_pm = false;
            l.dn.faults.refuse_with_active = true;
            l.up.ll_request(1, Want::L1);
            l.run(40);
            l.chk.r.ids()
        }
        Rule::PmNak256 => {
            let mut l = up_link(true);
            l.chk.feed(AmEv::Rx(up, req(enc::L1_0, 1), true));
            l.chk.feed(AmEv::Tx(dn, st(enc::ACTIVE, 1), true));
            l.chk.r.ids()
        }
        Rule::PmNakWait => {
            let mut l = up_link(true);
            l.dn.accept_pm = false;
            l.dn.faults.fast_pmnak = true;
            l.up.ll_request(1, Want::L1);
            l.run(40);
            l.chk.r.ids()
        }
        Rule::PmResponseTime => {
            let mut l = up_link(true);
            l.dn.accept_pm = false;
            l.dn.faults.slow_response_ps = Some(20_000_000);
            l.up.ll_request(1, Want::L1);
            l.run(300);
            l.chk.r.ids()
        }
        Rule::PmRetry68 => {
            let mut l = up_link(false);
            l.dn.accept_pm = false;
            l.up.faults.fast_pm_retry = true;
            l.up.ll_request(1, Want::L1);
            l.run(1500);
            l.chk.r.ids()
        }
        Rule::PmAbort => {
            let mut l = up_link(false);
            l.chk.feed(AmEv::Tx(up, req(enc::L1_0, 1), true));
            l.chk.feed(AmEv::Rx(up, req(enc::L1_0, 1), true));
            l.chk.feed(AmEv::Tx(up, req(enc::ACTIVE, 1), true));
            l.chk.feed(AmEv::Rx(up, req(enc::ACTIVE, 1), true));
            l.chk.feed(AmEv::Tx(dn, st(enc::L1_0, 1), true));
            l.chk.r.ids()
        }
        Rule::UnexpectedAlmp => {
            let mut l = up_link(false);
            l.chk.feed(AmEv::Tx(dn, st(enc::ACTIVE, 1), true));
            l.chk.r.ids()
        }
        Rule::StatusSync => {
            let mut l = up_link(false);
            for d in [dn, up] {
                l.chk.feed(AmEv::RecoveryEnter(d));
                l.chk.feed(AmEv::RecoveryExit(d));
            }
            l.chk.feed(AmEv::Tx(dn, req(enc::ACTIVE, 1), true));
            l.chk.r.ids()
        }
        Rule::SyncResolution => {
            let mut l = up_link(false);
            // Retrain / Retrain resolves to Retrain; the device reports Active
            for d in [dn, up] {
                l.chk.feed(AmEv::RecoveryEnter(d));
                l.chk.feed(AmEv::RecoveryExit(d));
            }
            l.chk.feed(AmEv::State(dn, 1, Vlsm::Retrain));
            l.chk.feed(AmEv::Tx(dn, st(enc::RETRAIN, 1), true));
            l.chk.feed(AmEv::Tx(up, st(enc::RETRAIN, 1), true));
            l.chk.feed(AmEv::Rx(dn, st(enc::RETRAIN, 1), true));
            l.chk.feed(AmEv::Rx(up, st(enc::RETRAIN, 1), true));
            l.chk.feed(AmEv::State(dn, 1, Vlsm::Active));
            l.chk.r.ids()
        }
        Rule::MultiVlsm => {
            let mut l = up_link(false);
            l.chk.feed(AmEv::State(dn, 2, Vlsm::L1));
            l.chk.feed(AmEv::PhyRequest(dn, Vlsm::L1));
            l.chk.r.ids()
        }
        Rule::IoRequired => {
            let mut c = ArbMuxChecker::new(false);
            // CXL.cachemem (instance 2) Active, CXL.io not
            c.feed(AmEv::Tx(dn, req(enc::ACTIVE, 2), true));
            c.feed(AmEv::Rx(dn, req(enc::ACTIVE, 2), true));
            c.feed(AmEv::Tx(up, st(enc::ACTIVE, 2), true));
            c.feed(AmEv::Rx(up, st(enc::ACTIVE, 2), true));
            c.feed(AmEv::Tx(up, req(enc::ACTIVE, 2), true));
            c.feed(AmEv::Rx(up, req(enc::ACTIVE, 2), true));
            c.feed(AmEv::Tx(dn, st(enc::ACTIVE, 2), true));
            c.feed(AmEv::Rx(dn, st(enc::ACTIVE, 2), true));
            c.feed(AmEv::Flit(dn, 2));
            c.r.ids()
        }
        Rule::NoAlmpInPcie => {
            let mut c = ArbMuxChecker::new(false);
            c.cxl_mode = false;
            c.feed(AmEv::Tx(dn, req(enc::ACTIVE, 1), true));
            c.r.ids()
        }
        Rule::L0pOutstanding => {
            let mut c = ArbMuxChecker::new(true);
            let r = Almp::L0p { req: true, prio: false, width: 2 }.bytes();
            c.feed(AmEv::Tx(dn, r, true));
            c.feed(AmEv::Tx(dn, r, true));
            c.r.ids()
        }
        Rule::L0pResponseTime => {
            let mut c = ArbMuxChecker::new(true);
            let r = Almp::L0p { req: true, prio: false, width: 2 }.bytes();
            c.feed(AmEv::Tx(dn, r, true));
            c.feed(AmEv::Rx(dn, r, true));
            c.r.now = 2_000_000;
            c.feed(AmEv::Tick);
            c.r.ids()
        }
        Rule::L0pWidth => {
            let mut c = ArbMuxChecker::new(true);
            let r = Almp::L0p { req: true, prio: false, width: 2 }.bytes();
            c.feed(AmEv::Tx(dn, r, true));
            c.feed(AmEv::Rx(dn, r, true));
            c.feed(AmEv::Tx(up, Almp::L0p { req: false, prio: false, width: 3 }.bytes(), true));
            c.r.ids()
        }
        Rule::L0pReach => {
            let mut c = ArbMuxChecker::new(true);
            let r = Almp::L0p { req: true, prio: false, width: 2 }.bytes();
            c.feed(AmEv::Tx(dn, r, true));
            c.feed(AmEv::Rx(dn, r, true));
            c.feed(AmEv::Tx(up, Almp::L0p { req: false, prio: false, width: 2 }.bytes(), true));
            c.r.now = 25_000_000_000;
            c.feed(AmEv::Tick);
            c.r.ids()
        }
        Rule::FlitBoundary => {
            let mut r = Reporter::new();
            let mut f = Framer::new();
            for k in 0..5 {
                f.beat(&mut r, dn, 2, k == 0, 0);
            }
            f.beat(&mut r, dn, 2, true, 0);
            r.ids()
        }
        Rule::VlsmArcs => {
            let mut c = ArbMuxChecker::new(false);
            c.feed(AmEv::State(dn, 1, Vlsm::L1));
            c.r.ids()
        }
        _ => unreachable!("not an ARB/MUX rule: {rule:?}"),
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// 256B
// ---------------------------------------------------------------------------------------------------------------------------------

pub fn x2slots(dir: Dir) -> Vec<f2::Slot> {
    (0..15).map(|_| f2::Slot::Msgs(f2::empty_fmt(dir), vec![])).collect()
}

pub fn x2flit(dir: Dir, ty: f2::FlitType, prior: bool, slots: Vec<f2::Slot>, crd: u16) -> [u8; f2::BODY] {
    let mut h = f2::Hdr::new(ty);
    h.prior_payload = prior;
    f2::Flit { hdr: h, slots, crd }.encode(dir, false)
}

/// A 256B checker that has seen the initial credit returns of both directions (16 of every channel).
pub fn x2_init() -> Chk256 {
    let mut c = Chk256::new(false);
    // Up flit returns H2D credits (req idx 0 count 16 = 0x08, data 0x08, rsp 0x08); Dn flit returns D2H credits (0x0D)
    let up = 0x08u16 | 0x08 << 5 | 0x08 << 10;
    let dn = 0x0Du16 | 0x0D << 5 | 0x0D << 10;
    c.feed(X2Ev::Flit(Dir::Up, Src::CacheMem, x2flit(Dir::Up, f2::FlitType::CacheMem, false, x2slots(Dir::Up), up)));
    c.feed(X2Ev::Flit(Dir::Dn, Src::CacheMem, x2flit(Dir::Dn, f2::FlitType::CacheMem, false, x2slots(Dir::Dn), dn)));
    assert!(c.r.is_clean(), "{:?}", c.r.v);
    c
}

fn rsp(i: u16) -> Option<Msg> {
    Some(msg(Kind::D2hRsp, i))
}

pub fn x2_neg(rule: Rule) -> Vec<&'static str> {
    use f2::{FlitType, Slot};
    let up = Dir::Up;
    let dn = Dir::Dn;
    let feed = |c: &mut Chk256, d: Dir, ty: FlitType, prior: bool, s: Vec<Slot>, crd: u16| c.feed(X2Ev::Flit(d, Src::CacheMem, x2flit(d, ty, prior, s, crd)));
    match rule {
        Rule::FlitType256 => {
            let mut c = x2_init();
            feed(&mut c, up, FlitType::IoPayload, true, x2slots(up), 1);
            c.r.ids()
        }
        Rule::PriorFlitType => {
            let mut c = x2_init();
            feed(&mut c, up, FlitType::CacheMem, false, x2slots(up), 1);
            c.r.ids()
        }
        Rule::CrdEncoding => {
            let mut c = x2_init();
            feed(&mut c, up, FlitType::CacheMem, true, x2slots(up), 0x02);
            c.r.ids()
        }
        Rule::EmptyFlit => {
            let mut c = x2_init();
            // Empty marker together with a credit return
            feed(&mut c, up, FlitType::CacheMem, true, x2slots(up), 1 | 0x09 << 5);
            c.r.ids()
        }
        Rule::SlotFormat256 => {
            let mut c = x2_init();
            let mut s = x2slots(dn);
            s[3] = Slot::Msgs(9, vec![]);
            feed(&mut c, dn, FlitType::CacheMem, true, s, 1);
            c.r.ids()
        }
        Rule::DhInHSlot => {
            let mut c = x2_init();
            // 16 more D2H data credits
            c.feed(X2Ev::Flit(dn, Src::CacheMem, x2flit(dn, FlitType::CacheMem, true, x2slots(dn), 0x0D << 5)));
            let dh = |i: u16| Some(msg(Kind::D2hDh, i));
            // F1: a G13 slot with four data headers in slot 10: 16 data slots owed, four of them in this flit, 12 roll over
            let mut s1 = x2slots(up);
            s1[10] = Slot::Msgs(13, vec![dh(1), dh(2), dh(3), dh(4)]);
            for slot in s1.iter_mut().skip(11) {
                *slot = Slot::Data([7; 16]);
            }
            feed(&mut c, up, FlitType::CacheMem, true, s1, 0);
            // F2..F4: four data headers in the H-slot each, the other 14 slots data: the owed count grows 12, 14, 16, 18
            for k in 0..3u16 {
                let mut s: Vec<Slot> = (0..15).map(|_| Slot::Data([7; 16])).collect();
                s[0] = Slot::Msgs(13, vec![dh(10 + 4 * k), dh(11 + 4 * k), dh(12 + 4 * k), dh(13 + 4 * k)]);
                feed(&mut c, up, FlitType::CacheMem, true, s, 0);
            }
            assert!(c.r.is_clean(), "{:?}", c.r.v);
            // F5: a data header in the H-slot with 18 data slots still to send
            let mut s: Vec<Slot> = (0..15).map(|_| Slot::Data([7; 16])).collect();
            s[0] = Slot::Msgs(13, vec![dh(30), None, None, None]);
            feed(&mut c, up, FlitType::CacheMem, true, s, 0);
            c.r.ids()
        }
        Rule::MaxMessages128 => {
            let mut c = x2_init();
            let mut s = x2slots(up);
            s[0] = Slot::Msgs(3, vec![rsp(1), rsp(2), rsp(3), rsp(4)]);
            s[1] = Slot::Msgs(3, vec![rsp(5), rsp(6), rsp(7), rsp(8)]);
            feed(&mut c, up, FlitType::CacheMem, true, s, 0);
            c.r.ids()
        }
        Rule::TightPacking256 => {
            let mut c = x2_init();
            let mut s = x2slots(up);
            s[1] = Slot::Msgs(3, vec![None, rsp(1), rsp(2), rsp(3)]);
            feed(&mut c, up, FlitType::CacheMem, true, s, 0);
            c.r.ids()
        }
        Rule::DhFirstValid => {
            let mut c = x2_init();
            let mut s = x2slots(up);
            s[1] = Slot::Msgs(13, vec![None, None, None, None]);
            feed(&mut c, up, FlitType::CacheMem, true, s, 1);
            c.r.ids()
        }
        Rule::AlmpPlacement256 => {
            let mut c = x2_init();
            let mut b = Almp::Vlsm { req: true, state: 1, inst: 1 }.flit256();
            b[50] = 1;
            b[0] |= 0x20; // Prior Flit Type: the previous flit was a payload flit
            c.feed(X2Ev::Flit(dn, Src::Almp, b));
            c.r.ids()
        }
        Rule::LoptConsume => {
            let mut c = Chk256::new(true);
            c.feed(X2Ev::Consume { dir: dn, seq: 5, half: 0, crc_ok: false, replayed: false });
            c.r.ids()
        }
        Rule::CreditAccounting256 => {
            let mut c = x2_init();
            let mut s = x2slots(up);
            // a D2H request: the initial credits gave D2H request credits to the device (16): use them up first
            for k in 0..5 {
                let mut s2 = x2slots(up);
                s2[0] = Slot::Msgs(2, vec![Some(msg(Kind::D2hReq, k)), None]);
                s2[1] = Slot::Msgs(2, vec![Some(msg(Kind::D2hReq, k + 100)), None, None]);
                s2[2] = Slot::Msgs(2, vec![Some(msg(Kind::D2hReq, k + 200)), None, None]);
                s2[3] = Slot::Msgs(2, vec![Some(msg(Kind::D2hReq, k + 300)), None, None]);
                feed(&mut c, up, FlitType::CacheMem, true, s2, 0);
            }
            s[0] = Slot::Msgs(2, vec![Some(msg(Kind::D2hReq, 9)), None]);
            feed(&mut c, up, FlitType::CacheMem, true, s, 0);
            c.r.ids()
        }
        Rule::FlitCrc256 => {
            // a clean flit passes; one bit of the first CRC byte wrong (the FEC covers the wrong CRC) fails; the odd half of a Latency-Optimized flit; inversion is legal
            let body = x2flit(up, FlitType::CacheMem, true, x2slots(up), 1);
            let mut clean = Chk256::new(false);
            clean.feed(X2Ev::Wire(up, cxl::phy256::wire(&body, false)));
            assert!(clean.r.ids().is_empty());
            let mut inv = Chk256::new(true);
            inv.feed(X2Ev::Wire(up, cxl::phy256::wire_x(&body, true, cxl::phy256::Damage { crc_invert: true, odd: true, ..Default::default() })));
            inv.feed(X2Ev::Wire(up, cxl::phy256::wire_x(&body, true, cxl::phy256::Damage { crc_invert: true, ..Default::default() })));
            assert!(inv.r.ids().is_empty(), "inverted CRC is containment");
            assert_eq!(inv.containment, 2);
            let mut lo = Chk256::new(true);
            lo.feed(X2Ev::Wire(up, cxl::phy256::wire_x(&body, true, cxl::phy256::Damage { crc_bit: true, odd: true, ..Default::default() })));
            assert_eq!(lo.r.ids(), vec!["CXL-XF13"]);
            let mut c = Chk256::new(false);
            c.feed(X2Ev::Wire(up, cxl::phy256::wire_x(&body, false, cxl::phy256::Damage { crc_bit: true, ..Default::default() })));
            c.r.ids()
        }
        Rule::FlitFec256 => {
            let body = x2flit(up, FlitType::CacheMem, true, x2slots(up), 1);
            let mut lo = Chk256::new(true);
            lo.feed(X2Ev::Wire(up, cxl::phy256::wire_x(&body, true, cxl::phy256::Damage { fec_bit: true, ..Default::default() })));
            assert_eq!(lo.r.ids(), vec!["CXL-XF14"]);
            let mut c = Chk256::new(false);
            c.feed(X2Ev::Wire(up, cxl::phy256::wire_x(&body, false, cxl::phy256::Damage { fec_bit: true, ..Default::default() })));
            c.r.ids()
        }
        _ => unreachable!("not a 256B rule: {rule:?}"),
    }
}

/// Run a clean 256B exchange; used by tests to produce wire traces.
pub fn clean_256(lopt: bool) -> Link256 {
    let mut l = Link256::new(lopt, 2);
    l.run(10);
    l
}
