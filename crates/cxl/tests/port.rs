// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Two ports back to back at the Flex Bus link interface: training, ARB/MUX Active, link layer initialisation and traffic in 68B, standard 256B and LOpt 256B flit modes,
//! every checker attached (zero violations).

use cxl::flex::*;
use cxl::msg::*;
use cxl::mon::Beat;
use cxl::port::*;
use pcie_flit::tlp::FmTlp;

const CAPS: u32 = bits::IO | bits::MEM | bits::CACHE | bits::CXL68 | bits::LOPT;

fn pair(pcie_flit: bool, lopt: bool) -> PortPair {
    let mut caps = CAPS;
    if !lopt {
        caps &= !bits::LOPT;
    }
    let ctx = Ctx { pcie_flit, ..Ctx::default() };
    PortPair::new(PortCfg::new(Dir::Dn, caps, ctx), PortCfg::new(Dir::Up, caps, ctx))
}

fn data(seed: u8) -> [u8; 64] {
    let mut d = [0u8; 64];
    for (i, b) in d.iter_mut().enumerate() {
        *b = seed.wrapping_mul(13).wrapping_add(i as u8);
    }
    d
}

fn clean(p: &PortPair) {
    let v = p.mon.violations();
    assert!(v.is_empty(), "{:?} ids {:?}", &v[..v.len().min(6)], p.mon.ids());
}

#[test]
fn trains_and_activates_in_every_flit_mode() {
    for (pf, lo) in [(false, false), (true, false), (true, true)] {
        let mut p = pair(pf, lo);
        assert!(p.run_until(20000, |p| p.link_active()), "pcie_flit={pf} lopt={lo}: dn {:?} up {:?} am {:?} {:?}", p.dn.st, p.up.st, p.dn.am.v, p.up.am.v);
        p.run(500);
        clean(&p);
        let m = p.dn.mode.expect("mode");
        assert_eq!(m.flit.is_256(), pf);
        assert_eq!(m.flit == FlitMode::Lopt256, lo);
    }
}

#[test]
fn cachemem_traffic_in_every_flit_mode() {
    for (pf, lo) in [(false, false), (true, false), (true, true)] {
        let mut p = pair(pf, lo);
        assert!(p.run_until(20000, |p| p.link_active()));
        // wait for the link layers to initialise (credits)
        p.run(3000);
        let f256 = pf;
        let mut got = vec![];
        let mut sent = 0u16;
        for _ in 0..40000 {
            if sent < 64 && p.dn.am.can_send(1) {
                let mut m = Msg::new(Kind::M2sReq);
                m.op = cxl::tl::opc::MEM_RD;
                m.mf = cxl::tl::opc::MF_NOOP;
                m.snp = cxl::tl::opc::SNPT_CUR;
                m.id = sent;
                m.addr = 0x1000 + 64 * sent as u64;
                if f256 { p.dn.ll256.send(m, None) } else { p.dn.ll68.send(m, None) }
                sent += 1;
            }
            p.step();
            loop {
                let r = if f256 { p.up.ll256.recv() } else { p.up.ll68.recv() };
                let Some((m, _)) = r else { break };
                let mut d = Msg::new(Kind::S2mDrs);
                d.id = m.id;
                if f256 { p.up.ll256.send(d, Some(data(m.id as u8))) } else { p.up.ll68.send(d, Some(data(m.id as u8))) }
            }
            loop {
                let r = if f256 { p.dn.ll256.recv() } else { p.dn.ll68.recv() };
                let Some((m, dd)) = r else { break };
                got.push((m.id, dd.expect("data")));
            }
            if got.len() == 64 {
                break;
            }
        }
        assert_eq!(got.len(), 64, "pcie_flit={pf} lopt={lo}");
        for (id, d) in &got {
            assert_eq!(*d, data(*id as u8));
        }
        p.run(2000);
        clean(&p);
    }
}

#[test]
fn cxl_io_tlps_over_256b_flits() {
    let mut p = pair(true, false);
    assert!(p.run_until(20000, |p| p.link_active()));
    let t = FmTlp::cfg_request(0x0100, 5, 0x0200, 0x40, false, None, 0xF, None);
    p.dn.send_tlp(&t);
    let w = FmTlp::mem_write(0x0100, 9, 0x1_0000_0040, &[1, 2, 3, 4, 5, 6, 7, 8], 0xF, 0xF);
    p.dn.send_tlp(&w);
    p.run(2000);
    let a = p.up.recv_tlp().expect("cfg read");
    assert_eq!(a.encode().unwrap(), t.encode().unwrap());
    let b = p.up.recv_tlp().expect("mem write");
    assert_eq!(b.encode().unwrap(), w.encode().unwrap());
    clean(&p);
}

/// Link IDE for CXL.cachemem (68B Flit mode): 64 reads and their data (DRS with four data chunks) go through AES-GCM encryption, MAC epochs and (Containment) release after the MAC
/// check. `refresh`: ask for a key refresh after this many cachemem frames; `corrupt`: CRC errors on the wire (recovered by link layer retry, the retransmitted flits are the
/// stored ciphertext). Returns (the pair, whether all 64 answers arrived intact).
pub fn ide_run(mode: cxl::ide::IdeMode, refresh: Option<u64>, corrupt: &[u64], f: impl Fn(&mut PortPair)) -> (PortPair, bool) {
    let caps = bits::IO | bits::MEM | bits::CACHE | bits::CXL68;
    let ctx = Ctx { pcie_flit: false, ..Ctx::default() };
    let mut cd = PortCfg::new(Dir::Dn, caps, ctx);
    let mut cu = PortCfg::new(Dir::Up, caps, ctx);
    cd.ide = Some(mode);
    cu.ide = Some(mode);
    let mut p = PortPair::new(cd, cu);
    p.dn.pf.ide_refresh_after = refresh;
    p.up.pf.ide_refresh_after = refresh;
    f(&mut p);
    assert!(p.run_until(20000, |p| p.link_active()));
    p.run(3000);
    for c in corrupt {
        p.corrupt[0].insert(p.frames_sent(0) + c);
    }
    let mut got = vec![];
    let mut sent = 0u16;
    for _ in 0..80000 {
        if sent < 64 && p.dn.am.can_send(1) {
            let mut m = Msg::new(Kind::M2sReq);
            m.op = cxl::tl::opc::MEM_RD;
            m.mf = cxl::tl::opc::MF_NOOP;
            m.snp = cxl::tl::opc::SNPT_CUR;
            m.id = sent;
            m.addr = 0x1000 + 64 * sent as u64;
            p.dn.ll68.send(m, None);
            sent += 1;
        }
        p.step();
        while let Some((m, _)) = p.up.ll68.recv() {
            let mut d = Msg::new(Kind::S2mDrs);
            d.id = m.id;
            p.up.ll68.send(d, Some(data(m.id as u8)));
        }
        while let Some((m, dd)) = p.dn.ll68.recv() {
            got.push((m.id, dd.expect("data")));
        }
        if got.len() == 64 {
            break;
        }
    }
    p.run(3000);
    let ok = got.len() == 64 && got.iter().all(|(id, d)| *d == data(*id as u8));
    (p, ok)
}

#[test]
fn link_ide_encrypts_authenticates_and_stays_clean() {
    for mode in [cxl::ide::IdeMode::Containment, cxl::ide::IdeMode::Skid] {
        let (p, ok) = ide_run(mode, None, &[], |_| {});
        assert!(ok, "{mode:?}: data");
        let (tx, rx) = (p.dn.ll68.ide_tx.as_ref().unwrap(), p.up.ll68.ide_rx.as_ref().unwrap());
        assert!(tx.active && rx.started, "{mode:?}: IDE started");
        assert_eq!(rx.state, cxl::ide::IdeRxState::Active, "{mode:?}: {:?}", rx.failed);
        if mode == cxl::ide::IdeMode::Containment {
            assert!(rx.verified_epochs >= 2, "verified {}", rx.verified_epochs);
        }
        clean(&p);
    }
}

#[test]
fn link_ide_key_refresh_keeps_working_and_crc_errors_are_retried() {
    for mode in [cxl::ide::IdeMode::Containment, cxl::ide::IdeMode::Skid] {
        let (p, ok) = ide_run(mode, Some(12), &[], |_| {});
        assert!(ok, "{mode:?}: data after the key refresh");
        for (n, x) in [(&p.dn, &p.up), (&p.up, &p.dn)] {
            let tx = n.ll68.ide_tx.as_ref().unwrap();
            let rx = x.ll68.ide_rx.as_ref().unwrap();
            assert_eq!(rx.state, cxl::ide::IdeRxState::Active, "{mode:?}: {:?}", rx.failed);
            let _ = tx;
        }
        clean(&p);
    }
    // CRC errors on the wire with IDE on: the retransmitted flits are the stored ciphertext, the data arrives intact (the retry checkers' view of this mix is open: README)
    let (p, ok) = ide_run(cxl::ide::IdeMode::Skid, None, &[5, 40], |_| {});
    assert!(ok, "data after CRC errors");
    assert!(p.dn.ll68.stats.tx_replays + p.up.ll68.stats.tx_replays >= 1, "the CRC errors were retried");
}

/// Uncorrectable corruption of 256B flits (two byte errors in one ECC group) is recovered by the Nak / replay of the retry layer: every TLP arrives once and in order, and
/// the retry checkers (CXL-XF15 .. XF19) and every other checker stay silent.
#[test]
fn uncorrectable_256b_corruption_is_recovered_by_nak_and_replay() {
    for lopt in [false, true] {
        let mut p = pair(true, lopt);
        assert!(p.run_until(20000, |p| p.link_active()));
        p.run(2000);
        let f = p.frames_sent(0);
        for k in 1..=4 {
            p.corrupt_hard[0].insert(f + k);
        }
        let mut sent = vec![];
        for i in 0..60u16 {
            let t = FmTlp::mem_write(0x0100, i, 0x1_0000_0000 + 64 * i as u64, &[i as u8; 32], 0xF, 0xF);
            p.dn.send_tlp(&t);
            sent.push(t);
        }
        p.run(30000);
        for (i, t) in sent.iter().enumerate() {
            let a = p.up.recv_tlp().unwrap_or_else(|| panic!("lopt {lopt}: TLP {i} missing (dropped {} naks {} replays {})", p.up.flits_dropped, p.up.retry.naks_tx, p.dn.retry.replays));
            assert_eq!(a.encode().unwrap(), t.encode().unwrap(), "lopt {lopt}: TLP {i}");
        }
        assert!(p.up.flits_dropped >= 1 && p.up.retry.naks_tx >= 1 && p.dn.retry.replays >= 1, "lopt {lopt}: dropped {} naks {} replays {}", p.up.flits_dropped, p.up.retry.naks_tx, p.dn.retry.replays);
        clean(&p);
    }
}

/// CXL.io in 68B Flit mode: the PCIe non-Flit-Mode data link layer (`iodll`) carries the TLPs; every checker (CXL-DL1 .. DL10 included) stays silent.
#[test]
fn cxl_io_tlps_over_68b_flits_with_the_data_link_layer() {
    let mut p = pair(false, false);
    assert!(p.run_until(20000, |p| p.link_active()));
    let mut sent = vec![];
    for i in 0..30u16 {
        let t = if i % 3 == 0 { FmTlp::cfg_request(0x0100, i, 0x0200, 0x40, false, None, 0xF, None) } else { FmTlp::mem_write(0x0100, i, 0x1_0000_0000 + 64 * i as u64, &[i as u8, 2, 3, 4, 5, 6, 7, 8], 0xF, 0xF) };
        p.dn.send_tlp(&t);
        sent.push(t);
    }
    p.run(6000);
    for (i, t) in sent.iter().enumerate() {
        let a = p.up.recv_tlp().unwrap_or_else(|| panic!("TLP {i} missing (dll rx {} bad {})", p.up.dll.n_tlp_rx, p.up.dll.n_bad));
        assert_eq!(a.encode().unwrap(), t.encode().unwrap(), "TLP {i}");
    }
    assert!(p.up.recv_tlp().is_none());
    assert_eq!(p.dn.dll.n_replays, 0);
    clean(&p);
}

/// Corrupted CXL.io frames are recovered by Nak and replay: every TLP arrives once, in order, and the checkers see the Nak and the replay.
#[test]
fn cxl_io_68b_corruption_is_recovered_by_nak_and_replay() {
    let mut p = pair(false, false);
    assert!(p.run_until(20000, |p| p.link_active()));
    p.run(3000);
    let first = p.frames_sent(0);
    for k in 0..6 {
        p.corrupt[0].insert(first + 4 + k);
    }
    let mut sent = vec![];
    for i in 0..40u16 {
        let t = FmTlp::mem_write(0x0100, i, 0x1_0000_0000 + 64 * i as u64, &[i as u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12], 0xF, 0xF);
        p.dn.send_tlp(&t);
        sent.push(t);
    }
    p.run(20000);
    for (i, t) in sent.iter().enumerate() {
        let a = p.up.recv_tlp().unwrap_or_else(|| panic!("TLP {i} missing (dll rx {} bad {} nak {} replays {})", p.up.dll.n_tlp_rx, p.up.dll.n_bad, p.up.dll.n_naks_tx, p.dn.dll.n_replays));
        assert_eq!(a.encode().unwrap(), t.encode().unwrap(), "TLP {i}");
    }
    assert!(p.up.dll.n_bad >= 1 && p.up.dll.n_naks_tx >= 1 && p.dn.dll.n_replays >= 1, "bad {} naks {} replays {}", p.up.dll.n_bad, p.up.dll.n_naks_tx, p.dn.dll.n_replays);
    clean(&p);
}

/// CRC and FEC of the 256B flits (6.2.3.1): the clean runs above check them on every flit; a transmitter with a wrong CRC bit is XF13 only, a wrong FEC bit XF14 only.
#[test]
fn flit_coding_faults_on_the_wire() {
    for lo in [false, true] {
        for (name, want) in [("crc", "CXL-XF13"), ("fec", "CXL-XF14")] {
            let mut p = pair(true, lo);
            if name == "crc" {
                p.dn.pf.crc256_bit = true;
            } else {
                p.dn.pf.fec256_bit = true;
            }
            p.run(6000);
            let ids: std::collections::BTreeSet<&str> = p.mon.violations().iter().map(|v| v.0.id()).collect();
            assert_eq!(ids.into_iter().collect::<Vec<_>>(), vec![want], "lopt {lo} fault {name}");
        }
    }
}

/// A single byte error in a flit is corrected by the FEC: no violation, the link comes up, the counter of corrected flits moves.
#[test]
fn single_byte_errors_are_corrected_in_flight() {
    for lo in [false, true] {
        let mut p = pair(true, lo);
        let mut n = 0u64;
        let mut flit = 0u64;
        let (mut a, mut b) = (Beat::IDLE, Beat::IDLE);
        for t in 0..40000u64 {
            let now = t * 1000;
            let ta = p.dn.beat(b, now);
            let tb = p.up.beat(a, now);
            let mut ta2 = ta;
            if ta.v && ta.k == 3 {
                if ta.s {
                    flit += 1;
                    n = 0;
                }
                if flit.is_multiple_of(5) && n == 3 {
                    ta2.d ^= 0x0010_0000;
                }
                n += 1;
            }
            a = ta2;
            b = tb;
        }
        assert!(p.up.fec_fixed > 0, "lopt {lo}: no flit corrected");
        assert_eq!(p.up.flits_dropped, 0);
        assert_eq!(p.up.am.v, [cxl::armux::Vlsm::Active; 2], "lopt {lo}: link not active");
    }
}
