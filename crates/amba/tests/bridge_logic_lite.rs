// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed, pin-exact tests of the AXI4-Lite -> APB bridge (`amba::bridge::AxiLiteApb`): the APB pins of a write and a read, response holding, the order of
//! the channels, the decode window, and a reset in every state (AMBA AXI IHI 0022 Chapter B1 / APB IHI 0024 D, `docs/ref/{axi,apb}`).

use amba::apb::{ApbCfg, ApbM, ApbS, Version};
use amba::bridge::*;
use amba::{Cfg, MgrSig, Req, WBeat};

fn lite_req(id: u32, addr: u64, prot: u8) -> Req {
    Req { id, addr, len: 0, size: 2, burst: amba::INCR, prot, ..Default::default() }
}

fn lite_w(data: [u8; 4], strb: u128) -> WBeat {
    WBeat { data: data.to_vec(), strb, last: true, ..Default::default() }
}

fn lite_br(ver: Version) -> AxiLiteApb {
    let mut br = AxiLiteApb::new(Cfg::lite(4), ApbCfg::new(ver, 4));
    br.clock(true, &MgrSig::default(), &ApbS::default());
    br
}

/// Clock with `m`; the APB completer answers `pready` / `prdata` / `pslverr`.
fn lclk(br: &mut AxiLiteApb, m: &MgrSig, pready: bool, prdata: u32, pslverr: bool) {
    let s = ApbS { pready, prdata, pslverr, ..Default::default() };
    br.clock(true, m, &s);
}

#[test]
fn lite_write_and_read_pins() {
    for ver in [Version::Apb3, Version::Apb4, Version::Apb5] {
        // a write: AW and W together, accepted when the ready outputs are HIGH
        let mut br = lite_br(ver);
        assert!(br.axi.awready && br.axi.wready && br.axi.arready && br.idle());
        let m = MgrSig { awvalid: true, aw: lite_req(5, 0x1002, 0b101), wvalid: true, w: lite_w([1, 2, 3, 4], 0b1010), bready: false, ..Default::default() };
        lclk(&mut br, &m, false, 0, false);
        let strb = if ver >= Version::Apb4 { 0b1010 } else { 0 };
        let pprot = if ver >= Version::Apb4 { 0b101 } else { 0b101 };
        assert_eq!(br.apb, ApbM { psel: true, pwrite: true, paddr: 0x1000, pwdata: 0x0403_0201, pstrb: strb, pprot, ..Default::default() }, "{ver:?} setup");
        assert!(!br.axi.awready && !br.axi.wready && !br.axi.arready && !br.idle(), "busy: no further address is taken");
        lclk(&mut br, &MgrSig::default(), false, 0, false);
        assert!(br.apb.psel && br.apb.penable);
        // a waited access: PREADY LOW holds the transfer
        lclk(&mut br, &MgrSig::default(), false, 0xdead, true);
        assert!(br.apb.psel && br.apb.penable && !br.axi.bvalid);
        lclk(&mut br, &MgrSig::default(), true, 0xdead, true);
        assert!(!br.apb.psel && !br.apb.penable);
        assert!(br.axi.bvalid && !br.axi.rvalid);
        assert_eq!((br.axi.b.id, br.axi.b.resp), (5, 2), "PSLVERR -> SLVERR");
        assert_eq!((br.transfers, br.errors), (1, 1));
        // B is held without BREADY, and RREADY alone does not complete it
        let hold = MgrSig { rready: true, bready: false, ..Default::default() };
        lclk(&mut br, &hold, false, 0, false);
        lclk(&mut br, &hold, false, 0, false);
        assert!(br.axi.bvalid && !br.idle() && !br.axi.awready);
        lclk(&mut br, &MgrSig { bready: true, ..Default::default() }, false, 0, false);
        assert!(!br.axi.bvalid && br.idle() && br.axi.awready && br.axi.wready && br.axi.arready);
        // a read
        let m = MgrSig { arvalid: true, ar: lite_req(0, 0x2003, 0b010), rready: false, ..Default::default() };
        lclk(&mut br, &m, false, 0, false);
        assert_eq!(br.apb, ApbM { psel: true, pwrite: false, paddr: 0x2000, pprot: 0b010, ..Default::default() });
        assert!(!br.axi.arready);
        lclk(&mut br, &MgrSig::default(), false, 0, false);
        lclk(&mut br, &MgrSig::default(), true, 0x8877_6655, false);
        assert!(br.axi.rvalid && !br.axi.bvalid);
        assert_eq!((br.axi.r.id, br.axi.r.resp, br.axi.r.last), (0, 0, true));
        assert_eq!(br.axi.r.data, vec![0x55, 0x66, 0x77, 0x88]);
        // BREADY alone does not complete an R beat
        let hold = MgrSig { bready: true, rready: false, ..Default::default() };
        lclk(&mut br, &hold, false, 0, false);
        assert!(br.axi.rvalid && !br.idle());
        lclk(&mut br, &MgrSig { rready: true, ..Default::default() }, false, 0, false);
        assert!(!br.axi.rvalid && br.idle());
        // a read error carries no data
        let m = MgrSig { arvalid: true, ar: lite_req(0, 0x2000, 0), ..Default::default() };
        lclk(&mut br, &m, false, 0, false);
        lclk(&mut br, &MgrSig::default(), false, 0, false);
        lclk(&mut br, &MgrSig::default(), true, 0xffff_ffff, true);
        assert_eq!((br.axi.r.resp, br.axi.r.data.clone()), (2, vec![0; 4]));
        assert!(br.axi.r.last);
    }
}

#[test]
fn lite_apb2_has_no_ready_or_error() {
    // APB2: a two-cycle transfer, PREADY / PSLVERR do not exist
    let mut br = lite_br(Version::Apb2);
    let m = MgrSig { arvalid: true, ar: lite_req(0, 0x20, 0), rready: true, ..Default::default() };
    lclk(&mut br, &m, false, 0, true);
    lclk(&mut br, &MgrSig::default(), false, 0, true);
    lclk(&mut br, &MgrSig::default(), false, 0x1111_2222, true);
    assert!(br.axi.rvalid);
    assert_eq!((br.axi.r.resp, br.axi.r.data.clone()), (0, vec![0x22, 0x22, 0x11, 0x11]));
    assert_eq!((br.transfers, br.errors), (1, 0));
}

#[test]
fn lite_channel_order_write_priority_and_ready_outputs() {
    // AW alone: held, AWREADY drops, WREADY stays; the write starts only when W arrives
    let mut br = lite_br(Version::Apb4);
    lclk(&mut br, &MgrSig { awvalid: true, aw: lite_req(1, 0x40, 0), ..Default::default() }, false, 0, false);
    assert!(!br.idle() && !br.axi.awready && br.axi.wready && br.axi.arready && !br.apb.psel, "AW held");
    lclk(&mut br, &MgrSig::default(), false, 0, false);
    assert!(!br.apb.psel && !br.axi.awready);
    lclk(&mut br, &MgrSig { wvalid: true, w: lite_w([9, 8, 7, 6], 0xf), ..Default::default() }, false, 0, false);
    assert!(br.apb.psel && br.apb.pwrite && br.apb.paddr == 0x40 && br.apb.pwdata == 0x0607_0809);
    // W alone first
    let mut br = lite_br(Version::Apb4);
    lclk(&mut br, &MgrSig { wvalid: true, w: lite_w([9, 8, 7, 6], 0xf), ..Default::default() }, false, 0, false);
    assert!(!br.idle() && br.axi.awready && !br.axi.wready && br.axi.arready && !br.apb.psel, "W held");
    lclk(&mut br, &MgrSig { awvalid: true, aw: lite_req(1, 0x44, 0), ..Default::default() }, false, 0, false);
    assert!(br.apb.psel && br.apb.pwrite && br.apb.paddr == 0x44);
    // AR and a complete write together: the write goes first, the read after
    let mut br = lite_br(Version::Apb4);
    let m = MgrSig {
        awvalid: true,
        aw: lite_req(2, 0x10, 0),
        wvalid: true,
        w: lite_w([1, 1, 1, 1], 0xf),
        arvalid: true,
        ar: lite_req(3, 0x20, 0),
        bready: true,
        rready: true,
        ..Default::default()
    };
    lclk(&mut br, &m, false, 0, false);
    assert!(br.apb.pwrite && br.apb.paddr == 0x10, "the write starts first");
    assert!(!br.axi.arready, "the read is held");
    let idle = MgrSig { bready: true, rready: true, ..Default::default() };
    lclk(&mut br, &idle, false, 0, false);
    lclk(&mut br, &idle, true, 0, false);
    assert!(br.axi.bvalid && br.axi.b.id == 2);
    assert!(!br.axi.arready, "AR is still held, a response is pending");
    lclk(&mut br, &idle, false, 0, false);
    assert!(!br.axi.bvalid && !br.idle(), "the held read is still to do");
    lclk(&mut br, &idle, false, 0, false);
    assert!(br.apb.psel && !br.apb.pwrite && br.apb.paddr == 0x20, "then the read");
    lclk(&mut br, &idle, false, 0, false);
    lclk(&mut br, &idle, true, 0x0102_0304, false);
    assert!(br.axi.rvalid && br.axi.r.id == 3 && br.axi.r.data == vec![4, 3, 2, 1]);
    lclk(&mut br, &idle, false, 0, false);
    assert!(br.idle() && !br.axi.rvalid);
}

#[test]
fn lite_decode_window_answers_decerr_without_an_apb_transfer() {
    for (lo, hi) in [(0x100u64, 0x200u64), (0, 0x10)] {
        let mut br = lite_br(Version::Apb4);
        br.window = Some((lo, hi));
        // (address, inside)
        for (a, inside) in [(lo.wrapping_sub(4), false), (lo, true), (hi - 4, true), (hi, false), (0x8000, false)] {
            if lo == 0 && a == lo.wrapping_sub(4) {
                continue;
            }
            let m = MgrSig { awvalid: true, aw: lite_req(7, a, 0), wvalid: true, w: lite_w([1, 2, 3, 4], 0xf), bready: true, rready: true, ..Default::default() };
            lclk(&mut br, &m, false, 0, false);
            if inside {
                assert!(br.apb.psel && br.apb.pwrite && !br.axi.bvalid, "write {a:#x} goes to APB");
                lclk(&mut br, &MgrSig::default(), false, 0, false);
                lclk(&mut br, &MgrSig::default(), true, 0, false);
                assert_eq!(br.axi.b.resp, 0);
            } else {
                assert!(!br.apb.psel && !br.apb.penable, "write {a:#x} outside the window: no APB transfer");
                assert!(br.axi.bvalid && !br.axi.rvalid);
                assert_eq!((br.axi.b.id, br.axi.b.resp), (7, amba::DECERR));
            }
            lclk(&mut br, &MgrSig { bready: true, ..Default::default() }, false, 0, false);
            assert!(br.idle());
            let m = MgrSig { arvalid: true, ar: lite_req(6, a, 0), rready: true, ..Default::default() };
            lclk(&mut br, &m, false, 0, false);
            if inside {
                assert!(br.apb.psel && !br.apb.pwrite && !br.axi.rvalid, "read {a:#x} goes to APB");
                lclk(&mut br, &MgrSig::default(), false, 0, false);
                lclk(&mut br, &MgrSig::default(), true, 0x0a0b_0c0d, false);
                assert_eq!((br.axi.r.resp, br.axi.r.data.clone()), (0, vec![0x0d, 0x0c, 0x0b, 0x0a]));
            } else {
                assert!(!br.apb.psel && !br.apb.penable);
                assert!(br.axi.rvalid && !br.axi.bvalid);
                assert_eq!((br.axi.r.id, br.axi.r.resp, br.axi.r.last, br.axi.r.data.clone()), (6, amba::DECERR, true, vec![0; 4]));
            }
            lclk(&mut br, &MgrSig { rready: true, ..Default::default() }, false, 0, false);
            assert!(br.idle());
        }
        assert_eq!((br.transfers, br.errors), (4, if lo == 0 { 4 } else { 6 }));
    }
}

#[test]
fn lite_reset_in_every_state_clears_every_held_request() {
    let aw = MgrSig { awvalid: true, aw: lite_req(1, 0x40, 0), ..Default::default() };
    let w = MgrSig { wvalid: true, w: lite_w([1, 2, 3, 4], 0xf), ..Default::default() };
    let both = MgrSig { awvalid: true, aw: lite_req(1, 0x40, 0), wvalid: true, w: lite_w([1, 2, 3, 4], 0xf), ..Default::default() };
    let ar_held = MgrSig { arvalid: true, ar: lite_req(2, 0x80, 0), ..both.clone() };
    let prep: Vec<(&str, Vec<MgrSig>)> = vec![
        ("aw", vec![aw.clone()]),
        ("w", vec![w.clone()]),
        ("setup", vec![both.clone()]),
        ("access", vec![both.clone(), MgrSig::default()]),
        ("resp", vec![both.clone(), MgrSig::default(), MgrSig::default()]),
        ("ar held", vec![ar_held.clone()]),
    ];
    for (name, prep) in prep {
        let mut br = lite_br(Version::Apb4);
        for m in &prep {
            lclk(&mut br, m, true, 0, false);
        }
        assert!(!br.idle(), "{name}");
        br.clock(false, &MgrSig::default(), &ApbS::default());
        assert!(br.idle(), "{name}");
        assert_eq!(br.axi, amba::SubSig::default(), "{name}: every output LOW in reset");
        assert_eq!(br.apb, ApbM::default(), "{name}");
        // idle bus after the reset: no APB activity and no response appears for the discarded request
        for _ in 0..4 {
            lclk(&mut br, &MgrSig::default(), true, 0, false);
            assert!(!br.apb.psel && !br.axi.bvalid && !br.axi.rvalid, "{name}: stale request survived the reset");
        }
        // a lone W (resp. AW): no write starts from a held half of the discarded one
        let mut br2 = lite_br(Version::Apb4);
        for m in &prep {
            lclk(&mut br2, m, true, 0, false);
        }
        br2.clock(false, &MgrSig::default(), &ApbS::default());
        lclk(&mut br2, &w, true, 0, false);
        assert!(!br2.apb.psel, "{name}: a stale AW paired with the new W");
        let mut br3 = lite_br(Version::Apb4);
        for m in &prep {
            lclk(&mut br3, m, true, 0, false);
        }
        br3.clock(false, &MgrSig::default(), &ApbS::default());
        lclk(&mut br3, &aw, true, 0, false);
        assert!(!br3.apb.psel, "{name}: a stale W paired with the new AW");
    }
}

#[test]
fn lite_narrow_apb_has_no_strobes_and_unaligned_addresses_lose_their_low_bits() {
    for (ver, want) in [(Version::Apb3, 0u8), (Version::Apb4, 0b0110)] {
        let mut br = lite_br(ver);
        let m = MgrSig { awvalid: true, aw: lite_req(0, 0x1003, 0), wvalid: true, w: lite_w([1, 2, 3, 4], 0b0110), ..Default::default() };
        lclk(&mut br, &m, false, 0, false);
        assert_eq!((br.apb.pstrb, br.apb.paddr), (want, 0x1000), "{ver:?}");
        // the strobe is the low four bits only
        let mut br = lite_br(ver);
        let m = MgrSig { awvalid: true, aw: lite_req(0, 0x1001, 0), wvalid: true, w: lite_w([1, 2, 3, 4], 0xff6), ..Default::default() };
        lclk(&mut br, &m, false, 0, false);
        assert_eq!(br.apb.pstrb, want, "{ver:?}");
        let mut br = lite_br(ver);
        let m = MgrSig { arvalid: true, ar: lite_req(0, 0x2002, 0), ..Default::default() };
        lclk(&mut br, &m, false, 0, false);
        assert_eq!(br.apb.paddr, 0x2000);
        let mut br = lite_br(ver);
        let m = MgrSig { arvalid: true, ar: lite_req(0, 0xffff_ffff, 0), ..Default::default() };
        lclk(&mut br, &m, false, 0, false);
        assert_eq!(br.apb.paddr, 0xffff_fffc);
    }
}
