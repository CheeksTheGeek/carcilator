// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per rule: a deliberately defective wire history must be reported by exactly that rule's ID and by nothing else. `neg` is an exhaustive `match` over `Rule`, so a
//! rule without a negative test cannot exist.

use std::collections::BTreeSet;
use usb4::Rule;
use usb4::cfg::{Kind, PathEntry, adp, rtr, tmur};
use usb4::cfg::usb3 as usb3c;
use usb4::cfg::dpa as dpc;
use usb4::chk::Proto;
use usb4::chk_proto::TsKind;
use usb4::drom::{self, Drom};
use usb4::ids;
use usb4::tmu::{FollowUp, Mode};
use usb4::{dp, nhi, pcie, usb3};
use usb4::codec;
use usb4::ctrl::{Body, Cs, Ctrl, Route, ev};
use usb4::net::Dir;
use usb4::tlp::{self, GrantRec, Tlp};

mod common;
use common::W;

fn good_entry() -> PathEntry {
    PathEntry { out_hopid: 9, out_adapter: 5, credits: 4, valid: true, weight: 4, priority: 2, ifc: true, efc: true, ..Default::default() }
}

fn set(r: &[Rule]) -> BTreeSet<Rule> {
    r.iter().copied().collect()
}

fn notif(code: u8, info: u8, sq: bool) -> Ctrl {
    Ctrl { route: Route { cm: true, rsvd: 0, topo: 0 }, body: Body::Notif { code, info, sq, pg: 0 } }
}

fn tunneled(hop: u8, n: usize) -> Tlp {
    Tlp::tunneled(3, hop, &vec![0x55; n])
}

fn rd_req(route: Route, addr: u16, size: u8, sn: u8) -> Ctrl {
    Ctrl { route, body: Body::ReadReq { addr, size, adp: 0, cs: Cs::Router, sn } }
}

fn rd_resp(route: Route, addr: u16, size: u8, sn: u8, data: Vec<u32>) -> Ctrl {
    Ctrl { route: route.response(), body: Body::ReadResp { addr, size, adp: 1, cs: Cs::Router, sn, data } }
}

fn neg(r: Rule) -> BTreeSet<Rule> {
    use Rule::*;
    let mut w = W::new();
    let host = Route::to_router(&[]);
    match r {
        HecValid => {
            let mut d = tunneled(9, 8).to_dws();
            d[0] ^= 1 << 12;
            w.raw(Dir::Down, &d);
        }
        LengthMatches => {
            let h = codec::with_hec((3 << 28) | (9 << 16) | (12 << 8));
            w.raw(Dir::Down, &[h]);
        }
        HeaderReserved => {
            let mut p = tunneled(9, 8);
            p.rsvd = 1;
            w.pkt(Dir::Down, &p);
        }
        SuppIdUse => w.pkt(Dir::Down, &Tlp::new(3, true, 9, vec![0; 4])),
        LinkHopId => w.pkt(Dir::Down, &Tlp::new(0, false, 5, vec![0; 4])),
        IdleFormat => {
            let h = codec::with_hec(0x0801_0400);
            w.raw(Dir::Down, &[h, 0]);
        }
        PathKnown => {
            w.c.strict_paths = true;
            w.pkt(Dir::Down, &tunneled(20, 8));
        }
        GrantFormat => w.pkt(Dir::Up, &Tlp::new(1, false, 1, vec![0; 6])),
        GrantRecord => {
            let rec = GrantRec::path(9, 3).dw() ^ 1;
            w.pkt(Dir::Up, &Tlp::new(1, false, 1, rec.to_le_bytes().to_vec()));
        }
        SyncFormat => w.pkt(Dir::Up, &Tlp::new(0, true, 9, vec![0; 8])),
        PmFormat => w.pkt(Dir::Down, &Tlp::new(0xe, false, 9, vec![2, 0, 0, 0])),
        NoCredit => {
            w.grant(Dir::Up, 9, 1);
            w.pkt(Dir::Down, &tunneled(9, 8));
            w.pkt(Dir::Down, &tunneled(9, 8));
        }
        GrantAhead => {
            w.grant(Dir::Up, 9, 4);
            w.grant(Dir::Up, 9, 9);
        }
        GrantInterval => {
            w.grant(Dir::Up, 9, 4);
            w.step(300);
            w.grant(Dir::Up, 9, 4);
        }
        FirstGrant => {
            w.c.link_active(w.t, 0, true);
            w.step(1000);
            w.pkt(Dir::Down, &Tlp::idle());
        }
        SyncCount => {
            w.grant(Dir::Up, 9, 8);
            w.pkt(Dir::Down, &tunneled(9, 8));
            w.pkt(Dir::Down, &tunneled(9, 8));
            w.pkt(Dir::Down, &tlp::path_credit_sync(9, 5));
        }
        SyncInterval => {
            w.grant(Dir::Up, 9, 8);
            w.pkt(Dir::Down, &tlp::path_credit_sync(9, 0));
            for _ in 0..700 {
                w.step(100);
                w.grant(Dir::Up, 9, 8);
            }
            w.pkt(Dir::Down, &tlp::path_credit_sync(9, 0));
        }
        SyncLowPower => {
            w.grant(Dir::Up, 9, 8);
            w.c.low_power(w.t, 0, Dir::Down, true);
            w.pkt(Dir::Down, &tlp::path_credit_sync(9, 0));
        }
        SyncUnused => w.pkt(Dir::Down, &tlp::path_credit_sync(9, 0)),
        CtrlCrc => {
            let mut t = rd_req(host, 0, 5, 1).to_tlp();
            let n = t.payload.len();
            t.payload[n - 1] ^= 0x10;
            w.pkt(Dir::Down, &t);
        }
        CtrlFormat => w.pkt(Dir::Down, &Tlp::new(9, false, 0, vec![0; 12])),
        CtrlReserved => w.pkt(Dir::Down, &rd_req(Route { cm: false, rsvd: 1, topo: 0 }, 0, 5, 1).to_tlp()),
        CmBit => w.pkt(Dir::Up, &Ctrl { route: Route { cm: false, rsvd: 0, topo: 0 }, body: Body::Notif { code: ev::ERR_ADDR, info: 1, sq: false, pg: 0 } }.to_tlp()),
        ReqSize => w.hi(Dir::Down, &rd_req(host, 0, 61, 1)),
        RespMatches => {
            w.hi(Dir::Down, &rd_req(host, 0, 2, 1));
            w.hi(Dir::Up, &rd_resp(host, 3, 2, 1, vec![0, 0]));
        }
        RespTime => {
            w.hi(Dir::Down, &rd_req(host, 0, 2, 1));
            w.step(5000);
            w.hi(Dir::Up, &rd_resp(host, 0, 2, 1, vec![0, 0]));
        }
        RespUnsolicited => w.hi(Dir::Up, &rd_resp(host, 0, 2, 1, vec![0, 0])),
        OneOutstanding => {
            w.hi(Dir::Down, &rd_req(host, 0, 2, 1));
            w.step(1000);
            w.hi(Dir::Down, &rd_req(host, 0, 2, 2));
        }
        NotifFields => w.hi(Dir::Up, &notif(3, 0, false)),
        RetransmitLate => {
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
            w.step(20_000);
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
        }
        RetransmitEarly => {
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
            w.step(2000);
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
        }
        RetryLimit => {
            w.enumerate(&[], 9, 12);
            w.op(&[], 0x32, 4 | (1 << 8), 1, 3);
            w.rop(&[], 0);
            w.step(10_000);
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
            w.step(10_000);
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
            w.step(10_000);
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
            w.step(10_000);
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
        }
        OnePendingNotif => {
            w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, false));
            w.step(100);
            w.hi(Dir::Up, &notif(ev::ERR_HEC, 1, false));
        }
        OnePendingHotPlug => {
            w.hi(Dir::Up, &Ctrl { route: host.response(), body: Body::HotPlug { adp: 3, unplug: false } });
            w.hi(Dir::Up, &Ctrl { route: host.response(), body: Body::HotPlug { adp: 5, unplug: false } });
        }
        HotPlugAlternate => {
            w.hi(Dir::Up, &Ctrl { route: host.response(), body: Body::HotPlug { adp: 3, unplug: false } });
            w.hi(Dir::Down, &usb4::ctrl::hot_plug_ack(host, 3, false));
            w.hi(Dir::Up, &Ctrl { route: host.response(), body: Body::HotPlug { adp: 3, unplug: false } });
        }
        SeqBit => w.hi(Dir::Up, &notif(ev::ERR_LINK, 1, true)),
        AckKind => w.hi(Dir::Down, &Ctrl { route: host, body: Body::EnhNotifAck { sq: false } }),
        EnumSingleWrite => {
            w.hi(Dir::Down, &Ctrl { route: host, body: Body::WriteReq { addr: 2, size: 2, adp: 0, cs: Cs::Router, sn: 1, data: vec![0, rtr::TOPO_VALID] } });
        }
        EnumFields => {
            let cs1 = (9u32 << 8) | (12 << 14) | (3 << 20);
            w.hi(Dir::Down, &Ctrl { route: host, body: Body::WriteReq { addr: 1, size: 4, adp: 0, cs: Cs::Router, sn: 1, data: vec![cs1, 0, rtr::TOPO_VALID, 0x4000_200a] } });
        }
        WriteUninitialized => w.hi(Dir::Down, &Ctrl { route: host, body: Body::WriteReq { addr: 5, size: 1, adp: 0, cs: Cs::Router, sn: 1, data: vec![1] } }),
        PathBeforeConfigValid => {
            w.unlock(&[], 3);
            w.enumerate(&[3], 1, 8);
            w.path_write(&[3], 1, 8, &good_entry(), 3);
        }
        TunnelOnExclusive => {
            w.enumerate(&[], 9, 12);
            w.write_router(&[], 5, vec![rtr::UTO | rtr::HCO], 3);
        }
        DfpUnlock => {
            w.enumerate(&[], 9, 12);
            w.hi(Dir::Down, &rd_req(Route::to_router(&[3]), 0, 5, 3));
        }
        ReadBack => {
            w.enumerate(&[], 9, 12);
            w.write_router(&[], 2, vec![0x1234], 3);
            w.hi(Dir::Down, &rd_req(host, 2, 1, 1));
            w.hi(Dir::Up, &rd_resp(host, 2, 1, 1, vec![0x4321]));
        }
        ErrLen => {
            w.c.dut_is_router = true;
            w.hi(Dir::Down, &Ctrl { route: host, body: Body::WriteReq { addr: 9, size: 3, adp: 0, cs: Cs::Router, sn: 1, data: vec![1, 2] } });
            w.hi(Dir::Up, &Ctrl { route: host.response(), body: Body::WriteResp { addr: 9, size: 3, adp: 0, cs: Cs::Router, sn: 1 } });
        }
        ErrAdp => {
            w.c.dut_is_router = true;
            w.enumerate(&[], 9, 12);
            w.hi(Dir::Down, &Ctrl { route: host, body: Body::ReadReq { addr: 0, size: 2, adp: 30, cs: Cs::Adapter, sn: 3 } });
            w.hi(Dir::Up, &Ctrl { route: host.response(), body: Body::ReadResp { addr: 0, size: 2, adp: 30, cs: Cs::Adapter, sn: 3, data: vec![0, 0] } });
        }
        ErrLock => {
            w.c.dut_is_router = true;
            w.enumerate(&[], 9, 12);
            w.hi(Dir::Down, &rd_req(Route::to_router(&[3]), 0, 2, 3));
            w.hi(Dir::Up, &rd_resp(Route::to_router(&[3]), 0, 2, 3, vec![0, 0]));
        }
        ErrAddr => {
            w.c.dut_is_router = true;
            w.enumerate(&[], 9, 12);
            w.hi(Dir::Down, &rd_req(host, 50, 10, 3));
            w.hi(Dir::Up, &rd_resp(host, 50, 10, 3, vec![0; 10]));
        }
        OpComplete => {
            w.enumerate(&[], 9, 12);
            w.op(&[], 0x31, 0, 0, 3);
            let mut d = vec![0u32; 18];
            d[17] = 0x31 | rtr::OV;
            w.read_op(&[], d, 4);
        }
        OpUnknown => {
            w.enumerate(&[], 9, 12);
            w.op(&[], 0x0f, 0, 0, 3);
            w.rop(&[], 0);
            let mut d = vec![0u32; 18];
            d[17] = 0x0f;
            w.read_op(&[], d, 4);
        }
        OpStatus => {
            w.enumerate(&[], 9, 12);
            w.op(&[], 0x31, 0, 0, 3);
            w.rop(&[], 0);
            let mut d = vec![0u32; 18];
            d[16] = 5;
            d[17] = 0x31 | (5 << 24);
            w.read_op(&[], d, 4);
        }
        OpIndexReset => {
            w.enumerate(&[], 9, 12);
            w.op(&[], 0x30, 0, 0, 3);
            w.rop(&[], 0);
            let mut d = vec![0u32; 18];
            d[16] = 2 | (1 << 8);
            d[17] = 0x30;
            w.read_op(&[], d, 4);
        }
        OpCapabilities => {
            w.enumerate(&[], 9, 12);
            w.op(&[], 0x32, 2 | (1 << 8), 0, 3);
            w.rop(&[], 0);
            let mut d = vec![0u32; 18];
            d[17] = 0x32;
            w.read_op(&[], d, 4);
            w.op(&[], 0x31, 2, 0, 5);
            w.rop(&[], 0);
            let mut g = vec![0u32; 18];
            g[16] = 5 | (2 << 8) | (1 << 30);
            g[17] = 0x31;
            w.read_op(&[], g, 6);
        }
        PathEntryRanges => {
            w.enumerate(&[], 9, 12);
            w.path_write(&[], 1, 8, &PathEntry { weight: 0, ..good_entry() }, 3);
        }
        PathHopUnique => {
            w.enumerate(&[], 9, 12);
            w.path_write(&[], 1, 8, &good_entry(), 3);
            w.path_write(&[], 3, 8, &good_entry(), 4);
        }
        PathImmutable => {
            w.enumerate(&[], 9, 12);
            w.path_write(&[], 1, 8, &good_entry(), 3);
            w.path_write(&[], 1, 8, &PathEntry { out_hopid: 10, ..good_entry() }, 4);
        }
        PathTeardownOrder => {
            w.enumerate(&[], 9, 12);
            w.write_router(&[], 5, vec![rtr::CV], 3);
            w.unlock(&[], 3);
            w.enumerate(&[3], 1, 8);
            w.write_router(&[3], 5, vec![rtr::CV], 4);
            w.path_write(&[], 9, 8, &PathEntry { out_adapter: 3, out_hopid: 8, ..good_entry() }, 5);
            w.path_write(&[3], 1, 8, &PathEntry { out_adapter: 5, out_hopid: 8, ..good_entry() }, 6);
            let mut off = PathEntry { out_adapter: 3, out_hopid: 8, ..good_entry() };
            off.valid = false;
            w.path_write(&[], 9, 8, &off, 7);
        }
        TmuPacket => {
            let mut t = FollowUp::default().to_tlp();
            t.payload[0] ^= 1;
            w.pkt(Dir::Down, &t);
        }
        TmuS2u => {
            w.c.tmu_mode(0, Mode::Enhanced { dir_switch_n: 3 });
            w.pkt(Dir::Down, &FollowUp { s2u: true, ..Default::default() }.to_tlp());
        }
        TmuSleepCycles => {
            w.c.tmu_mode(0, Mode::BiDir);
            w.pkt(Dir::Down, &FollowUp { sleep_cycles: 5, ..Default::default() }.to_tlp());
        }
        TmuInitiator => {
            w.c.tmu_mode(0, Mode::UniDir);
            w.c.tsnos(w.t, 0, Dir::Up, TsKind::Request);
        }
        TmuResponseTime => {
            w.c.tmu_mode(0, Mode::BiDir);
            w.c.tsnos(w.t, 0, Dir::Up, TsKind::Request);
            w.step(3);
            w.c.tsnos(w.t, 0, Dir::Down, TsKind::Response);
        }
        TmuFollowUpTime => {
            w.c.tmu_mode(0, Mode::BiDir);
            w.c.tsnos(w.t, 0, Dir::Up, TsKind::Request);
            w.step(1);
            w.c.tsnos(w.t, 0, Dir::Down, TsKind::Response);
            w.step(20);
            w.pkt(Dir::Down, &FollowUp::default().to_tlp());
        }
        TmuUnsupported => {
            w.enumerate(&[], 9, 12);
            w.unlock(&[], 3);
            let mut d = vec![0u32; 1];
            d[0] = usb4::cfg::tmur::NOT_SUPPORTED;
            let route = Route::to_router(&[3]);
            w.hi(Dir::Down, &Ctrl { route, body: Body::ReadReq { addr: usb4::cfg::rtr::TMU_CAP as u16, size: 1, adp: 0, cs: Cs::Router, sn: 2 } });
            w.hi(Dir::Up, &Ctrl { route: route.response(), body: Body::ReadResp { addr: usb4::cfg::rtr::TMU_CAP as u16, size: 1, adp: 1, cs: Cs::Router, sn: 2, data: d } });
            let off = (adp::CAPS + usb4::cfg::lane::LEN + usb4::cfg::tmua::CS_3) as u16;
            w.hi(Dir::Down, &Ctrl { route: host, body: Body::WriteReq { addr: off, size: 1, adp: 3, cs: Cs::Adapter, sn: 3, data: vec![usb4::cfg::tmua::UDM] } });
            w.hi(Dir::Up, &Ctrl { route: host.response(), body: Body::WriteResp { addr: off, size: 1, adp: 3, cs: Cs::Adapter, sn: 3 } });
        }
        DromHeader => {
            let mut img = Drom::sample().encode();
            img[13] = 2;
            let crc = usb4::codec::crc32c(&img[13..]);
            img[9..13].copy_from_slice(&crc.to_le_bytes());
            w.enumerate(&[], 9, 12);
            w.drom_read(&[], &img);
        }
        DromCrc => {
            let mut img = Drom::sample().encode();
            img[20] ^= 0x01;
            w.enumerate(&[], 9, 12);
            w.drom_read(&[], &img);
        }
        DromEntry => {
            let mut img = Drom::sample().encode();
            img.extend_from_slice(&[2, 0xc1]);
            let len = (img.len() - 13) as u16;
            img[14..16].copy_from_slice(&len.to_le_bytes());
            let crc = usb4::codec::crc32c(&img[13..]);
            img[9..13].copy_from_slice(&crc.to_le_bytes());
            w.enumerate(&[], 9, 12);
            w.drom_read(&[], &img);
        }
        DromContent => {
            let img = Drom { tmu_mode: 3, ..Drom::sample() }.encode();
            assert_eq!(drom::check(&img), vec![drom::Defect::TmuValue]);
            w.enumerate(&[], 9, 12);
            w.drom_read(&[], &img);
        }
        PcieFormat => {
            w.c.declare_path(0, Dir::Down, 9, Proto::Pcie);
            let mut b = pcie::tlp_bytes(&[pcie4_axis::tlp::make_dw0(2, 0, 0, 0, 0, false, false, 1), 0, 0x1000, 0xa5a5_a5a5], 1);
            b[1] ^= 0x80;
            w.pkt(Dir::Down, &Tlp::tunneled(3, 9, &b));
        }
        PcieSegments => {
            w.c.declare_path(0, Dir::Down, 9, Proto::Pcie);
            w.pkt(Dir::Down, &Tlp::tunneled(4, 9, &[0u8; 64]));
        }
        PcieAggregation => {
            w.c.declare_path(0, Dir::Down, 9, Proto::Pcie);
            let mut b = vec![];
            for i in 0..3 {
                b.extend(pcie::dllp_bytes([0, 0, 0, i]));
            }
            w.pkt(Dir::Down, &Tlp::tunneled(3, 9, &b));
        }
        PcieNullified => {
            w.c.declare_path(0, Dir::Down, 9, Proto::Pcie);
            w.pkt(Dir::Down, &Tlp::tunneled(7, 9, &[0, 0, 0, 0]));
        }
        Usb3Pdf => {
            w.c.declare_path(0, Dir::Down, 9, Proto::Usb3);
            w.pkt(Dir::Down, &Tlp::tunneled(8, 9, &[0u8; 8]));
        }
        Usb3LinkCommand => {
            w.c.declare_path(0, Dir::Down, 9, Proto::Usb3);
            let mut t = usb3::lc_genx(9, 0x1234);
            t.payload[6] ^= 1;
            w.pkt(Dir::Down, &t);
        }
        Usb3Segments => {
            w.c.declare_path(0, Dir::Down, 9, Proto::Usb3);
            w.pkt(Dir::Down, &Tlp::tunneled(5, 9, &[0u8; 252]));
        }
        Usb3GenT => {
            w.c.declare_path(0, Dir::Down, 9, Proto::Usb3T);
            let mut b = vec![0u8; 16];
            b[12] = 1;
            w.pkt(Dir::Down, &Tlp::tunneled(3, 9, &b));
        }
        DpBwNotify => {
            w.c.dptx_event(w.t, 0, 6, usb4::chk_ext::DptxEvent::Request(5));
            w.step(3_000);
            w.c.advance(w.t);
        }
        DpBwAlloc => {
            w.adp_kind(&[], 6, Kind::DpIn, 1);
            w.adp_write(&[], 6, (adp::CAPS + dpc::CS_2) as u16, vec![5 << 24], 2);
            w.adp_write(&[], 6, (adp::CAPS + dpc::STATUS) as u16, vec![6 << 24], 3);
        }
        DpBwHandshake => {
            w.adp_kind(&[], 6, Kind::DpIn, 1);
            w.adp_write(&[], 6, (adp::CAPS + dpc::CS_2) as u16, vec![dpc::ACK], 2);
        }
        DpBwShared => {
            w.c.dp_capacity(10);
            for (i, a) in [6u8, 7].into_iter().enumerate() {
                w.adp_kind(&[], a, Kind::DpIn, 1 + i as u8);
                w.adp_write(&[], a, (adp::CAPS + dpc::CS_2) as u16, vec![20 << 24], 2);
                w.adp_write(&[], a, (adp::CAPS + dpc::STATUS) as u16, vec![6 << 24], 3);
            }
        }
        WakeAllowed => {
            w.enumerate(&[], 9, 12);
            w.c.wake_event(w.t, 0);
            w.hi(Dir::Up, &Ctrl { route: Route { cm: true, rsvd: 0, topo: 0 }, body: Body::Notif { code: ev::PCIE_WAKE, info: 0, sq: false, pg: 0 } });
        }
        WakeSent => {
            w.enumerate(&[], 9, 12);
            w.write_router(&[], rtr::CS_5 as u16, vec![0x10], 5);
            w.c.wake_event(w.t, 0);
            w.step(3_000);
            w.c.advance(w.t);
        }
        PtmFormat | PtmParams | PtmEcho | PtmSilent => {
            use usb4::chk_ext::PtmRole;
            use usb4::ptm::{self, Params};
            let good = Params { a: 0x801a_f55d, b: -1_234_567_890_123 };
            w.c.declare_path(0, Dir::Down, 9, Proto::Pcie);
            match r {
                PtmFormat => {
                    let mut p = ptm::response_d(9, 0x1b, 0x5620, 0, &good);
                    p.payload[25] ^= 1;
                    w.pkt(Dir::Down, &p);
                }
                PtmParams => w.pkt(Dir::Down, &ptm::response_d(9, 0x1b, 0x5620, 0, &Params { a: 0, b: 5 })),
                PtmEcho => {
                    w.c.declare_path(0, Dir::Down, 12, Proto::Pcie);
                    w.c.ptm_declare(0, Dir::Down, 9, PtmRole::Consumer { router: 1, from: (0, Dir::Down, 12) });
                    w.pkt(Dir::Down, &ptm::response_d(12, 1, 0x5620, 0, &good));
                    w.pkt(Dir::Down, &ptm::response_d(9, 2, 0x5620, 0, &Params { a: good.a + 1, b: good.b }));
                }
                _ => {
                    w.enumerate(&[], 9, 12);
                    w.c.ptm_declare(0, Dir::Down, 9, PtmRole::Generator { router: 0 });
                    w.write_router(&[], (rtr::TMU_CAP + tmur::CS_0) as u16, vec![tmur::TD], 5);
                    w.pkt(Dir::Down, &ptm::response_d(9, 3, 0x5620, 0, &good));
                }
            }
        }
        PostNeedsTd => {
            w.enumerate(&[], 9, 12);
            w.write_router(&[], (rtr::TMU_CAP + tmur::POST_TIME_LOW + 1) as u16, vec![0], 5);
        }
        PostArm => {
            w.enumerate(&[], 9, 12);
            w.write_router(&[], (rtr::TMU_CAP + tmur::POST_TIME_LOW) as u16, vec![5], 5);
            w.router_read(&[], (rtr::TMU_CAP + tmur::POST_TIME_LOW) as u16, vec![0, 0], 6);
        }
        PostValue => {
            w.enumerate(&[], 9, 12);
            let b = rtr::TMU_CAP;
            w.write_router(&[], (b + tmur::CS_0) as u16, vec![tmur::TD | 0x0320_0000], 5);
            w.write_router(&[], (b + tmur::POST_LOCAL_LOW) as u16, vec![1_000_000, 0], 6);
            w.write_router(&[], (b + tmur::POST_TIME_LOW) as u16, vec![1, 0], 7);
            w.router_read(&[], (b + tmur::POST_TIME_LOW) as u16, vec![0, 0], 8);
            w.router_read(&[], (b + tmur::LOCAL_LOW) as u16, vec![500 << 16, 0, 0], 9);
        }
        PostLate => {
            w.enumerate(&[], 9, 12);
            w.unlock(&[], 1);
            w.enumerate(&[1], 9, 12);
            let b = rtr::TMU_CAP;
            // the Host Router Time is read, then Time Posting of the Device Router 1 ns ahead is activated and never completes
            w.router_read(&[], (b + tmur::LOCAL_LOW) as u16, vec![10_000_000 << 16, (10_000_000u64 >> 16) as u32, 0], 5);
            w.write_router(&[1], (b + tmur::CS_0) as u16, vec![tmur::TD | 0x0320_0000], 6);
            w.write_router(&[1], (b + tmur::POST_LOCAL_LOW) as u16, vec![1_000_000, 0], 7);
            w.write_router(&[1], (b + tmur::POST_TIME_LOW) as u16, vec![10_000_001, 0], 8);
            w.step(3_000_000);
            w.router_read(&[1], (b + tmur::POST_TIME_LOW) as u16, vec![10_000_001, 0], 9);
        }
        HcaTime => {
            w.adp_kind(&[], 5, Kind::Usb3GxDown, 1);
            w.adp_write(&[], 5, (adp::CAPS + usb3c::CS_2) as u16, vec![usb3c::CMR], 2);
            w.step(150_000);
            w.adp_read(&[], 5, (adp::CAPS + usb3c::CS_1) as u16, vec![0], 3);
        }
        HcaFollows => {
            w.adp_kind(&[], 5, Kind::Usb3GxDown, 1);
            w.adp_read(&[], 5, (adp::CAPS + usb3c::CS_1) as u16, vec![usb3c::HCA], 2);
        }
        BwCmAccess => {
            w.adp_kind(&[], 5, Kind::Usb3GxDown, 1);
            w.adp_read(&[], 5, (adp::CAPS + usb3c::CS_1) as u16, vec![0], 2);
            w.adp_write(&[], 5, (adp::CAPS + usb3c::CS_2) as u16, vec![0x00_0100], 3);
        }
        BwConsumed => {
            w.adp_kind(&[], 5, Kind::Usb3GxDown, 1);
            w.adp_read(&[], 5, (adp::CAPS + usb3c::CS_1) as u16, vec![0x00_0200, 0x00_0100], 2);
        }
        ItpFormat => {
            w.c.declare_path(0, Dir::Down, 9, Proto::Usb3);
            w.pkt(Dir::Down, &usb3::itp_packet(9, false, 5, 0, ::usb3::hdr::Lcw::default(), 0));
        }
        ItpInterval => {
            w.c.declare_path(0, Dir::Down, 9, Proto::Usb3);
            w.pkt(Dir::Down, &usb3::itp_packet(9, false, 5, 0, ::usb3::hdr::Lcw::default(), 1_000_000));
            w.pkt(Dir::Down, &usb3::itp_packet(9, false, 6, 0, ::usb3::hdr::Lcw::default(), 1_126_001));
        }
        DpPdf => {
            w.c.declare_path(0, Dir::Down, 9, Proto::DpAux);
            w.pkt(Dir::Down, &Tlp::tunneled(5, 9, &[0u8; 8]));
        }
        DpAux => {
            w.c.declare_path(0, Dir::Down, 9, Proto::DpAux);
            let mut t = dp::aux_packet(9, &[0x00, 0x14, 0x0a, 0xc1, 0x80]);
            t.payload[1] ^= 0x20;
            w.pkt(Dir::Down, &t);
        }
        DpHpd => {
            w.c.declare_path(0, Dir::Down, 9, Proto::DpAux);
            let mut t = dp::hpd_packet(9, true);
            t.payload[1] ^= 0x03;
            w.pkt(Dir::Down, &t);
        }
        DpClockSync => {
            w.c.declare_path(0, Dir::Down, 9, Proto::DpMain);
            let mut t = dp::clock_sync(9, 0x0973_2fc6, 0x12_cafd_4002_3456_789a);
            t.payload[28] ^= 0x01;
            w.pkt(Dir::Down, &t);
        }
        DpClockPpm => {
            w.c.declare_path(0, Dir::Down, 9, Proto::DpMain);
            for wc in [1000u32, 145_000_000, 145_002_000] {
                w.pkt(Dir::Down, &dp::clock_sync(9, wc, 0));
            }
        }
        E2eFormat => {
            w.c.declare_path(0, Dir::Down, 9, Proto::HostInterface);
            let mut t = nhi::e2e_packet(9, 5, false);
            t.payload[1] ^= 0x03;
            w.pkt(Dir::Down, &t);
        }
        E2eCredit => {
            w.c.declare_path(0, Dir::Down, 9, Proto::HostInterface);
            w.c.declare_path(0, Dir::Up, 10, Proto::HostInterface);
            w.c.proto.declare_e2e(0, Dir::Down, 9, 10);
            w.pkt(Dir::Up, &nhi::e2e_packet(10, 1, false));
            w.pkt(Dir::Down, &Tlp::tunneled(3, 9, &[1, 2, 3, 4]));
            w.pkt(Dir::Down, &Tlp::tunneled(3, 9, &[1, 2, 3, 4]));
        }
        E2eSync => {
            w.c.declare_path(0, Dir::Down, 9, Proto::HostInterface);
            w.c.proto.declare_e2e(0, Dir::Down, 9, 10);
            w.pkt(Dir::Down, &Tlp::tunneled(3, 9, &[1, 2, 3, 4]));
            w.pkt(Dir::Down, &Tlp::tunneled(3, 9, &[1, 2, 3, 4]));
            w.pkt(Dir::Down, &nhi::e2e_packet(9, 5, true));
        }
        NhiReadBack | NhiIndexReset | NhiStatus | NhiIrq | NhiThrottle | NhiVacancy | NhiReset | NhiCaps | NhiReserved => {
            use usb4::nhi_regs::{self as nr, NhiRegs};
            let mut h = NhiRegs::new(8, true);
            w.c.nhi_declare(8, true);
            h.fault = match r {
                NhiReadBack => 2,
                NhiIndexReset => 1,
                NhiStatus => 3,
                NhiIrq => 4,
                NhiThrottle => 5,
                NhiVacancy => 6,
                NhiReset => 7,
                NhiCaps => 8,
                _ => 9,
            };
            match r {
                NhiReadBack => {
                    w.nhi_wr(&mut h, nr::ITR, 0x0100);
                    w.nhi_rd(&mut h, nr::ITR);
                }
                NhiIndexReset => {
                    w.nhi_wr(&mut h, nr::TX_BASE + 12, 16);
                    w.nhi_wr(&mut h, nr::TX_BASE + 8, 3 << 16);
                    w.nhi_wr(&mut h, nr::TX_BASE, 0x1000);
                    w.nhi_rd(&mut h, nr::TX_BASE + 8);
                }
                NhiStatus => {
                    w.nhi_wr(&mut h, nr::ISS, 1);
                    w.nhi_rd(&mut h, nr::ISR);
                }
                NhiIrq => {
                    w.nhi_wr(&mut h, nr::ISS, 1);
                    w.nhi_wait(&mut h, 5);
                }
                NhiThrottle => {
                    w.nhi_wr(&mut h, nr::ITR, 100);
                    w.nhi_wr(&mut h, nr::IMS, 1);
                    w.nhi_wr(&mut h, nr::ISS, 1);
                    w.nhi_wait(&mut h, 1);
                    w.nhi_wait(&mut h, 1);
                }
                NhiVacancy => {
                    w.nhi_wr(&mut h, nr::RX_BASE + 12, 16);
                    w.nhi_wr(&mut h, nr::RX_CTRL, nr::RC_VALID | nr::RC_RAW);
                    w.nhi_wr(&mut h, nr::RX_BASE + 8, 8);
                    w.nhi_wr(&mut h, nr::RRVC, 4);
                    w.nhi_rd(&mut h, nr::RX_BASE + 8);
                    w.nhi_rd(&mut h, nr::RRVS);
                }
                NhiReset => {
                    w.nhi_wr(&mut h, nr::HRR, 1);
                    w.step(600_000);
                    w.nhi_rd(&mut h, nr::HRR);
                }
                NhiCaps => {
                    w.nhi_rd(&mut h, nr::CAPS);
                }
                _ => {
                    w.nhi_wr(&mut h, nr::TX_BASE + 12, 16);
                    w.nhi_wr(&mut h, nr::TX_BASE + 8, 5);
                    w.nhi_rd(&mut h, nr::TX_BASE + 8);
                }
            }
        }
        DvsecHeader => w.c.dvsec(w.t, &usb4::dvsec::Dvsec { next: 0, vendor: 0x1234, port_type: 0, attrs: 0 }.dws()),
        DvsecAttrs => w.c.dvsec(w.t, &usb4::dvsec::Dvsec { next: 0, vendor: 0x8086, port_type: 3, attrs: 0 }.dws()),
        IdsHeader => {
            let mut p = ids::IdPacket::new(false, host, 1, ids::ty::UUID_REQ, vec![]);
            p.size_override = Some(9);
            w.hi(Dir::Down, &p.to_ctrl());
        }
        IdsResponse => {
            w.hi(Dir::Down, &ids::IdPacket::new(false, host, 1, ids::ty::UUID_REQ, vec![]).to_ctrl());
            w.hi(Dir::Up, &ids::IdPacket::new(true, host.response(), 1, ids::ty::PROP_READ_RESP, vec![0; 9]).to_ctrl());
        }
        IdsBlock | IdsRequired => {
            let blk = if r == IdsBlock { vec![0xdead_beef, 0] } else { ids::encode_block(&[ids::imm("vendorid", 1)]) };
            w.hi(Dir::Down, &ids::IdPacket::new(false, host, 2, ids::ty::PROP_READ_REQ, vec![0; 9]).to_ctrl());
            let mut d = vec![0u32; 8];
            d.push((blk.len() as u32) << 16);
            d.push(1);
            d.extend_from_slice(&blk);
            w.hi(Dir::Up, &ids::IdPacket::new(true, host.response(), 2, ids::ty::PROP_READ_RESP, d).to_ctrl());
        }
    }
    let _ = adp::CS_4;
    w.c.finish(w.t);
    w.rules()
}

#[test]
fn every_rule_is_caught_by_itself_alone() {
    let mut bad = vec![];
    for r in Rule::ALL {
        let got = neg(*r);
        if got != set(&[*r]) {
            bad.push(format!("{} {:?}: got {:?}", r.id(), r, got.iter().map(|x| x.id()).collect::<Vec<_>>()));
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}
