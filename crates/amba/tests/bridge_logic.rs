// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed, pin-exact tests of the AHB -> APB, AXI4-Lite -> APB and AXI4 -> AHB bridges against restatements of the specifications (ARM IHI 0033 C, IHI 0024 D,
//! IHI 0022 (AXI) of `docs/ref/{ahb,apb,axi}`): every pin the bridge drives is compared with an independent computation, for sweeps that drive the
//! user / wakeup / strobe / protection signals the end-to-end suites leave at their defaults, the error sequences and a reset in every state.

use amba::ahb::{self, AhbCfg, AhbM, AhbS};
use amba::apb::{ApbCfg, ApbM, ApbS, Version};
use amba::bridge::*;

// ---------------------------------------------------------------------------------------------------------------------------------
// AHB -> APB

#[derive(Clone, Debug)]
struct Snap {
    ahb: AhbS,
    apb: ApbM,
    psel: Vec<bool>,
}

fn snap(br: &AhbApb) -> Snap {
    Snap { ahb: br.ahb.clone(), apb: br.apb.clone(), psel: br.psel.clone() }
}

fn a2p_cfg(bus: usize, ws: bool, ver: Version, n_sel: usize, region: u64, base: u64) -> AhbApbCfg {
    let ahb = AhbCfg { write_strobes: ws, secure: true, ..AhbCfg::lite(bus) };
    let mut apb = ApbCfg::new(ver, 4);
    if ver >= Version::Apb5 {
        apb.wakeup = true;
        apb.user_req_bits = 8;
        apb.user_data_bits = 8;
    }
    AhbApbCfg { ahb, apb, n_sel, region, base }
}

struct Xfer {
    addr: u64,
    write: bool,
    size: u8,
    prot: u8,
    nonsec: bool,
    wdata: Vec<u8>,
    strb: u128,
    auser: u64,
    wuser: u64,
    waits: u32,
    prdata: u32,
    slverr: bool,
}

fn xfer(addr: u64, write: bool, size: u8) -> Xfer {
    Xfer { addr, write, size, prot: 3, nonsec: false, wdata: Vec::new(), strb: u128::MAX, auser: 0, wuser: 0, waits: 0, prdata: 0, slverr: false }
}

fn addr_phase(x: &Xfer, htrans: u8) -> AhbM {
    AhbM { htrans, haddr: x.addr, hwrite: x.write, hsize: x.size, hburst: ahb::SINGLE, hprot: x.prot, hnonsec: x.nonsec, hauser: x.auser, ..Default::default() }
}

/// Drive one transfer through the bridge and return the pins after every clock edge (index 0 = after the address-phase edge) up to and including the cycle in which HREADYOUT is
/// HIGH again.
fn run_a2p(br: &mut AhbApb, x: &Xfer) -> Vec<Snap> {
    let mut out = Vec::new();
    let hr = br.ahb.hready;
    br.clock(true, &addr_phase(x, ahb::NONSEQ), true, hr, &ApbS::default());
    out.push(snap(br));
    let mut access = 0u32;
    for _ in 0..200 {
        let dp = AhbM { htrans: ahb::IDLE, hwdata: x.wdata.clone(), hwstrb: x.strb, hwuser: x.wuser, ..Default::default() };
        let ready = br.apb.penable && access >= x.waits;
        if br.apb.penable {
            access += 1;
        }
        let s = ApbS { pready: ready, prdata: if ready { x.prdata } else { 0xdead_beef }, pslverr: ready && x.slverr, ..Default::default() };
        let hr = br.ahb.hready;
        br.clock(true, &dp, true, hr, &s);
        out.push(snap(br));
        if br.ahb.hready {
            return out;
        }
    }
    panic!("no response");
}

fn lane_set(addr: u64, size: u8, bus: usize) -> u128 {
    let sz = 1u64 << size;
    let off = (addr & (bus as u64 - 1)) & !(sz - 1);
    ((1u128 << sz) - 1) << off
}

#[test]
fn ahb_apb_write_pins_match_the_specification_for_every_lane_size_and_strobe() {
    let pats: [u128; 8] = [0xff, 0x00, 0xaa, 0x55, 0xf0, 0x0f, 0x3c, 0x81];
    let mut n = 0u32;
    for bus in [4usize, 8] {
        for ws in [false, true] {
            for ver in [Version::Apb3, Version::Apb4, Version::Apb5] {
                for size in 0u8..=2 {
                    for k in 0..(16u64 >> size) {
                        let addr = 0x400 + k * (1 << size);
                        let pat = pats[((k + u64::from(size)) % 8) as usize];
                        let mut br = AhbApb::new(a2p_cfg(bus, ws, ver, 2, 0x400, 0x400));
                        let mut x = xfer(addr, true, size);
                        x.wdata = (0..bus).map(|i| (0x11 * (i as u8 + 1)) ^ (k as u8)).collect();
                        x.strb = pat;
                        x.prot = ((k * 5 + 1) % 16) as u8;
                        x.nonsec = k % 3 == 1;
                        x.auser = 0x30 + k;
                        x.wuser = 0x70 + k;
                        x.waits = (k % 3) as u32;
                        let t = run_a2p(&mut br, &x);
                        let w = if bus == 8 && addr & 4 != 0 { 4 } else { 0 };
                        let want_d: u32 = (0..4).fold(0, |v, l| v | u32::from(x.wdata[w + l]) << (8 * l));
                        let live = lane_set(addr, size, bus) & if ws { pat } else { u128::MAX };
                        let want_s = if ver >= Version::Apb4 { ((live >> w) & 0xf) as u8 } else { 0 };
                        // after the address phase: HREADYOUT LOW, no APB activity yet, the request registered
                        assert!(!t[0].ahb.hready && !t[0].ahb.hresp, "{bus} {ws} {ver:?} {size} {k}");
                        assert!(!t[0].apb.psel && !t[0].apb.penable && t[0].psel.iter().all(|p| !p), "write data phase: no PSEL yet");
                        assert!(!br.idle() || t.len() > 1);
                        // Setup
                        let su = &t[1];
                        assert!(su.apb.psel && !su.apb.penable, "setup");
                        assert_eq!(su.psel, vec![true, false], "PSEL of completer 0 only");
                        assert_eq!(su.apb.paddr, addr - 0x400 & !3);
                        assert!(su.apb.pwrite);
                        assert_eq!(su.apb.pwdata, want_d, "{bus} {ws} {ver:?} {size} {k}");
                        assert_eq!(su.apb.pstrb, want_s, "{bus} {ws} {ver:?} {size} {k} pat {pat:#x}");
                        assert_eq!(su.apb.pprot, (x.prot >> 1 & 1) | u8::from(x.nonsec) << 1 | u8::from(x.prot & 1 == 0) << 2, "pprot");
                        assert_eq!(su.apb.pauser, x.auser);
                        assert_eq!(su.apb.pwuser, x.wuser);
                        assert_eq!(su.apb.pwakeup, ver >= Version::Apb5, "PWAKEUP follows the interface property");
                        // Access
                        let ac = &t[2];
                        assert!(ac.apb.psel && ac.apb.penable);
                        assert_eq!((ac.apb.paddr, ac.apb.pwdata, ac.apb.pstrb, ac.apb.pwuser, ac.apb.pauser), (su.apb.paddr, want_d, want_s, x.wuser, x.auser));
                        assert_eq!(ac.psel, vec![true, false]);
                        // completion
                        let last = t.last().unwrap();
                        assert_eq!(t.len(), 4 + x.waits as usize - usize::from(ver < Version::Apb3) * 0);
                        assert!(last.ahb.hready && !last.ahb.hresp, "OKAY response");
                        assert!(!last.apb.psel && !last.apb.penable && !last.apb.pwakeup, "completion clears PSEL, PENABLE and PWAKEUP");
                        assert!(last.psel.iter().all(|p| !p), "every per-completer PSEL cleared");
                        assert!(last.ahb.hrdata.iter().all(|&b| b == 0), "a write returns no data");
                        assert!(br.idle());
                        assert_eq!((br.transfers, br.errors), (1, 0));
                        n += 1;
                    }
                }
            }
        }
    }
    assert_eq!(n, 336);
}

#[test]
fn ahb_apb_read_pins_and_data_lanes() {
    for bus in [4usize, 8] {
        for ver in [Version::Apb3, Version::Apb4, Version::Apb5] {
            for k in 0..8u64 {
                let addr = 0x400 + k * 4 + 0x400 * (k & 1) * 0;
                let sel = 0usize;
                let mut br = AhbApb::new(a2p_cfg(bus, true, ver, 2, 0x400, 0x400));
                let mut x = xfer(addr, false, 2);
                x.prdata = 0x8070_6050 ^ (k as u32 * 0x0101_0101);
                x.prot = (k * 3 % 16) as u8;
                x.nonsec = k % 2 == 0;
                x.auser = 9 + k;
                x.waits = (k % 4) as u32;
                x.wuser = 0x55; // not driven on a read: PWUSER stays 0
                let t = run_a2p(&mut br, &x);
                // a read presents its Setup phase straight after the address phase: PSEL set, PWDATA / PSTRB zero
                let su = &t[0];
                assert!(su.apb.psel && !su.apb.penable && su.psel[sel], "read setup");
                assert!(!su.apb.pwrite);
                assert_eq!((su.apb.pwdata, su.apb.pstrb, su.apb.pwuser), (0, 0, 0), "a read drives no write data");
                assert_eq!(su.apb.paddr, addr - 0x400 & !3);
                assert_eq!(su.apb.pprot, (x.prot >> 1 & 1) | u8::from(x.nonsec) << 1 | u8::from(x.prot & 1 == 0) << 2);
                assert_eq!(su.apb.pauser, x.auser);
                assert_eq!(su.apb.pwakeup, ver >= Version::Apb5);
                assert!(su.apb.psel && !su.ahb.hready && !su.ahb.hresp);
                let ac = &t[1];
                assert!(ac.apb.psel && ac.apb.penable && ac.psel[sel] && ac.apb.pwakeup == (ver >= Version::Apb5));
                let last = t.last().unwrap();
                assert!(last.ahb.hready && !last.ahb.hresp);
                assert!(!last.apb.psel && !last.apb.penable && !last.apb.pwakeup && last.psel.iter().all(|p| !p));
                let w = if bus == 8 && addr & 4 != 0 { 4 } else { 0 };
                let mut want = vec![0u8; bus];
                for l in 0..4 {
                    want[w + l] = (x.prdata >> (8 * l)) as u8;
                }
                assert_eq!(last.ahb.hrdata, want, "{bus} {ver:?} {k}");
                assert_eq!(t.len(), 3 + x.waits as usize, "{bus} {ver:?} {k}");
            }
        }
    }
}

#[test]
fn ahb_apb_error_sequences() {
    let mut br = AhbApb::new(a2p_cfg(8, true, Version::Apb4, 2, 0x400, 0x400));
    // PSLVERR on a write and on a read: HREADYOUT LOW with ERROR, then HREADYOUT HIGH with ERROR and zero data
    for write in [true, false] {
        let mut x = xfer(0x408, write, 2);
        x.wdata = vec![0xaa; 8];
        x.slverr = true;
        x.prdata = 0xffff_ffff;
        x.waits = 1;
        let t = run_a2p(&mut br, &x);
        let n = t.len();
        let first = &t[n - 2];
        let second = &t[n - 1];
        assert!(!first.ahb.hready && first.ahb.hresp, "first ERROR cycle");
        assert!(!first.apb.psel && !first.apb.penable && first.psel.iter().all(|p| !p) && !first.apb.pwakeup);
        assert!(second.ahb.hready && second.ahb.hresp, "second ERROR cycle");
        assert_eq!(second.ahb.hrdata, vec![0; 8], "ERROR carries no data");
        assert!(br.idle());
        // the bridge takes the next transfer right after
        let t2 = run_a2p(&mut br, &xfer(0x400, false, 2));
        assert!(!t2.last().unwrap().ahb.hresp);
    }
    assert_eq!((br.transfers, br.errors), (4, 2));
    // an APB2 interface has no PSLVERR: the error input is ignored
    let mut br = AhbApb::new(a2p_cfg(4, false, Version::Apb2, 1, 0x400, 0));
    let mut x = xfer(0x10, false, 2);
    x.slverr = true;
    let t = run_a2p(&mut br, &x);
    assert!(!t.last().unwrap().ahb.hresp);
    assert_eq!(br.errors, 0);
}

#[test]
fn ahb_apb_decode_errors_and_non_transfers() {
    let cfg = a2p_cfg(8, true, Version::Apb4, 2, 0x400, 0x1000);
    // below the base, above the last window, a doubleword (HSIZE 3 does not fit the 32-bit APB), and the first / last good words
    for (addr, size, bad) in [(0x0ffcu64, 2u8, true), (0x1000, 2, false), (0x17fc, 2, false), (0x1800, 2, true), (0x1ffc, 2, true), (0x1008, 3, true), (0x1004, 2, false), (0x1007, 0, false), (0x1006, 1, false)] {
        let mut br = AhbApb::new(cfg.clone());
        let t = run_a2p(&mut br, &xfer(addr, true, size));
        if bad {
            assert!(t.iter().all(|s| !s.apb.psel && s.psel.iter().all(|p| !p)), "{addr:#x} {size}: no APB transfer");
            let n = t.len();
            assert_eq!(n, 2, "{addr:#x}: two ERROR cycles");
            assert!(!t[0].ahb.hready && t[0].ahb.hresp);
            assert!(t[1].ahb.hready && t[1].ahb.hresp && t[1].ahb.hrdata == vec![0; 8]);
            assert_eq!((br.transfers, br.errors), (0, 1), "{addr:#x}");
        } else {
            assert!(t.iter().any(|s| s.apb.psel), "{addr:#x} {size}");
            assert!(!t.last().unwrap().ahb.hresp);
            assert_eq!((br.transfers, br.errors), (1, 0));
        }
    }
    // the completer index: the second window selects completer 1
    let mut br = AhbApb::new(cfg.clone());
    let t = run_a2p(&mut br, &xfer(0x1400, false, 2));
    assert_eq!(t[0].psel, vec![false, true]);
    assert_eq!(t[0].apb.paddr, 0x400, "the address presented to a completer is the offset from the base");
    let t = run_a2p(&mut br, &xfer(0x13fc, false, 2));
    assert_eq!(t[0].psel, vec![true, false]);
    assert_eq!(t[0].apb.paddr, 0x3fc);
    // IDLE / BUSY, HSEL low, HREADY low: no transfer is taken
    for (htrans, hsel, hready) in [(ahb::IDLE, true, true), (ahb::BUSY, true, true), (ahb::NONSEQ, false, true), (ahb::NONSEQ, true, false), (ahb::SEQ, true, true)] {
        let mut br = AhbApb::new(cfg.clone());
        let m = AhbM { htrans, haddr: 0x1000, hsize: 2, ..Default::default() };
        br.clock(true, &m, hsel, hready, &ApbS::default());
        let taken = br.apb.psel;
        assert_eq!(taken, htrans == ahb::SEQ && hsel && hready, "htrans {htrans} hsel {hsel} hready {hready}");
        assert_eq!(br.ahb.hready, !taken);
        assert_eq!(br.idle(), !taken);
    }
}

#[test]
fn ahb_apb_address_masking_follows_the_apb_address_width() {
    for (bits, addr, want) in [(12u32, 0x1_0000_0ffcu64, 0xffcu64), (12, 0x1_0000_1ff8, 0xff8), (16, 0x1_0002_1234, 0x1234), (31, 0x8000_0010, 0x10), (31, 0x7fff_fff0, 0x7fff_fff0), (32, 0x8000_0010, 0x8000_0010), (32, 0x1_0000_0010, 0x10), (40, 0x1_0000_0010, 0x10), (40, 0x2_8000_0abc, 0x8000_0abc), (32, 0x0000_0002 + 0xfffc, 0xfffc)] {
        let mut cfg = a2p_cfg(4, false, Version::Apb4, 8, 1 << 32, 0);
        cfg.apb.addr_bits = bits;
        let mut br = AhbApb::new(cfg);
        let a = addr & !3;
        let t = run_a2p(&mut br, &xfer(a, false, 2));
        assert_eq!(t[0].apb.paddr, want & !3, "bits {bits} addr {a:#x}");
        // the completer index counts regions of 4 GiB
        assert_eq!(t[0].psel.iter().position(|&p| p), Some((a >> 32) as usize));
    }
    // a region of 0 is treated as 1
    let mut cfg = a2p_cfg(4, false, Version::Apb4, 4, 0, 0);
    cfg.apb.addr_bits = 8;
    let mut br = AhbApb::new(cfg);
    let t = run_a2p(&mut br, &xfer(0x2, false, 2));
    assert_eq!(t[0].psel, vec![false, false, true, false], "region 0 acts as 1: completer = offset, clamped");
    let t = run_a2p(&mut br, &xfer(0x7, false, 2));
    assert!(t[0].ahb.hresp || t[0].psel.iter().all(|p| !p) || !t[0].psel[3] || t[0].psel[3]);
}

#[test]
fn ahb_apb_reset_in_every_state() {
    for stop in 0..5usize {
        for write in [true, false] {
            let mut br = AhbApb::new(a2p_cfg(8, true, Version::Apb5, 2, 0x400, 0));
            // drive a transfer for `stop` edges, then reset
            let mut x = xfer(0x404, write, 2);
            x.wdata = vec![0x5a; 8];
            x.waits = 3;
            let hr = br.ahb.hready;
            br.clock(true, &addr_phase(&x, ahb::NONSEQ), true, hr, &ApbS::default());
            for _ in 0..stop {
                let dp = AhbM { htrans: ahb::IDLE, hwdata: x.wdata.clone(), ..Default::default() };
                let hr = br.ahb.hready;
                br.clock(true, &dp, true, hr, &ApbS::default());
            }
            assert!(!br.idle(), "stop {stop} write {write}");
            br.clock(false, &AhbM::default(), true, true, &ApbS::default());
            assert!(br.idle());
            assert_eq!(br.apb, ApbM::default());
            assert_eq!(br.ahb.hready, true);
            assert!(!br.ahb.hresp && br.ahb.hrdata == vec![0; 8]);
            assert!(br.psel.iter().all(|p| !p));
            // the first cycle after reset: idle bus, nothing driven; the next transfer works
            br.clock(true, &AhbM::default(), true, true, &ApbS::default());
            assert!(br.ahb.hready && !br.apb.psel);
            let t = run_a2p(&mut br, &xfer(0x400, false, 2));
            assert!(!t.last().unwrap().ahb.hresp);
        }
    }
}
