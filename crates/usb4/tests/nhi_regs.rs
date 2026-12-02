// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Host Interface programming interface (USB4 12.5, 12.6): a driver programs rings through the Memory BAR, packets cross them, interrupt causes, masks, vectors, moderation and the
//! Receive Ring Vacancy mechanism work as the register descriptions say, a Host Router reset restores the defaults, and the rule checker is silent on all of it.

mod common;

use common::W;
use usb4::dvsec::{self, Dvsec};
use usb4::nhi::{RxDesc, TxDesc};
use usb4::nhi_regs::{self as nr, NhiRegs};
use usb4::router::{MS, US};
use usb4::tlp::Tlp;

fn clean(w: &mut W) {
    w.c.finish(w.t);
    let r = w.rules();
    assert!(r.is_empty(), "{r:?}");
}

#[test]
fn capabilities_and_register_decoding() {
    let mut h = NhiRegs::new(8, true);
    assert_eq!(h.read(0, nr::CAPS), 8 | (0x40 << 16));
    // Table 12-10 offsets
    assert_eq!(nr::decode(8, 0x10), nr::Reg::TxBaseLo(1));
    assert_eq!(nr::decode(8, 0x1c), nr::Reg::TxSize(1));
    assert_eq!(nr::decode(8, 0x8000 + 3 * 0x10 + 8), nr::Reg::RxPc(3));
    assert_eq!(nr::decode(8, 0x19800 + 2 * 0x20), nr::Reg::TxCtrl(2));
    assert_eq!(nr::decode(8, 0x29800 + 2 * 0x20 + 4), nr::Reg::RxPdf(2));
    assert_eq!(nr::decode(8, nr::ITR + 4 * 15), nr::Reg::Itr(15));
    assert_eq!(nr::decode(8, nr::ITR + 4 * 16), nr::Reg::Ivar(0), "the vector allocation registers follow the 16 throttling registers");
    assert_eq!(nr::decode(8, nr::IVAR + 4 * 2), nr::Reg::Ivar(2));
    assert_eq!(nr::decode(8, nr::IVAR + 4 * 3), nr::Reg::None, "3 x 8 causes need 3 DWs of vector numbers");
    assert_eq!(nr::vacancy_threshold(0), 0);
    assert_eq!(nr::vacancy_threshold(1), 1);
    assert_eq!(nr::vacancy_threshold(4), 8);
}

#[test]
fn rings_interrupts_moderation_and_vacancy_work_through_the_registers_and_the_checker_is_silent() {
    let mut w = W::new();
    let mut h = NhiRegs::new(8, true);
    w.c.nhi_declare(8, true);
    let mut d = Dvsec::pcie_port(dvsec::VENDOR_USBIF, 0x150, 0, 2, 3, true, 4);
    w.c.dvsec(w.t, &d.dws());
    d = Dvsec::nhi(dvsec::VENDOR_INTEL, 0, 1);
    w.c.dvsec(w.t, &d.dws());
    w.c.dvsec(w.t, &Dvsec::usb_ports(dvsec::VENDOR_USBIF, 0, [0, 1, 2, 3, 4, 5, 6, 7]).dws());
    let caps = w.nhi_rd(&mut h, nr::CAPS);
    assert_eq!(caps & 0x7ff, 8);
    // vectors: the Transmit Data Buffer interrupt of ring 1 on vector 3, the Receive Data Buffer interrupt of ring 1 (cause 8 + 1) on vector 5
    w.nhi_wr(&mut h, nr::IVAR, 3 << 4);
    w.nhi_wr(&mut h, nr::IVAR + 4, 5 << 4);
    assert_eq!(w.nhi_rd(&mut h, nr::IVAR + 4), 5 << 4);
    // a Transmit Ring and a Receive Ring (both Raw Mode) programmed as a driver does
    w.step(1);
    h.program_tx(w.t, 1, 0x4000, 8, true, false);
    h.program_rx(w.t, 1, 0x8000, 8, 256, true, false, 0, (0, 0));
    w.nhi_flush(&mut h);
    assert_eq!(w.nhi_rd(&mut h, nr::TX_CTRL + 0x20) & nr::RC_VALID, nr::RC_VALID);
    assert_eq!(w.nhi_rd(&mut h, nr::TX_BASE + 0x10), 0x4000);
    // an empty Receive Ring is vacant: the cause is pending already, clear it
    w.nhi_wr(&mut h, nr::ISC, 1 << 17);
    // unmask the cause 1 (TX ring 1)
    w.nhi_wr(&mut h, nr::IMS, 1 << 1);
    w.nhi_wr(&mut h, nr::ITR + 4 * 3, 100);
    // the host posts a Transmit Descriptor with Interrupt Enable
    h.nhi.mem.write(0x20000, &[1, 2, 3, 4, 5, 6, 7, 8]);
    w.step(1);
    h.host_post_tx(w.t, 1, TxDesc { addr: 0x20000, len: 8, eof_pdf: 3, rs: true, ie: true, ..Default::default() });
    let pk = h.tx_run(w.t, 1);
    w.nhi_flush(&mut h);
    assert_eq!(pk.len(), 1);
    assert_eq!(pk[0].payload, vec![1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(pk[0].hop, 1);
    assert_eq!(w.nhi_rd(&mut h, nr::TX_BASE + 0x18) & 0xffff, 1, "the Consumer Index moved");
    w.nhi_wait(&mut h, 2);
    // the interrupt of vector 3 came; reading the status clears it
    assert_eq!(w.nhi_rd(&mut h, nr::ISR), 1 << 1);
    assert_eq!(w.nhi_rd(&mut h, nr::ISR), 0, "auto-clear");
    // a second cause within the moderation interval waits: Interval 100 x 256 ns
    w.nhi_wr(&mut h, nr::ISS, 1 << 1);
    w.nhi_wait(&mut h, 30);
    // Interrupt Status Clear and the "do not auto-clear" bit
    w.nhi_wr(&mut h, nr::HICTRL, nr::HICTRL_NO_AUTOCLEAR);
    w.nhi_wr(&mut h, nr::ISS, 1 << 2);
    assert_eq!(w.nhi_rd(&mut h, nr::ISR), 1 << 1 | 1 << 2);
    assert_eq!(w.nhi_rd(&mut h, nr::ISR), 1 << 1 | 1 << 2);
    w.nhi_wr(&mut h, nr::ISC, 1 << 1 | 1 << 2);
    assert_eq!(w.nhi_rd(&mut h, nr::ISR), 0);
    w.nhi_wr(&mut h, nr::HICTRL, 0);
    // the Receive Ring: the host provides 4 descriptors of 8, a packet fills one; vacancy threshold 2 (j = 2): unused <= 2 sets the status
    w.nhi_wr(&mut h, nr::RRVC, 2 << 4);
    for i in 0..4u64 {
        w.step(1);
        h.host_post_rx(w.t, 1, RxDesc::posted(0x30000 + i * 0x100, 0));
        w.nhi_flush(&mut h);
    }
    w.nhi_wait(&mut h, 1);
    let pc = w.nhi_rd(&mut h, nr::RX_BASE + 0x18);
    assert_eq!(pc, 4, "Producer Index 0 (the device), Consumer Index 4 (the host)");
    assert_eq!(w.nhi_rd(&mut h, nr::RRVS) & 2, 0, "4 unused descriptors: not vacant");
    for _ in 0..2 {
        w.step(1);
        h.rx_packet(w.t, &Tlp::tunneled(3, 1, &[9; 16]));
        w.nhi_flush(&mut h);
    }
    let pc = w.nhi_rd(&mut h, nr::RX_BASE + 0x18);
    assert_eq!(pc, (2 << 16) | 4);
    assert_eq!(w.nhi_rd(&mut h, nr::RRVS) & 2, 2, "2 unused descriptors: vacant");
    // the vacancy interrupt cause (2 x 8 + 1 = 17) was raised
    w.nhi_wait(&mut h, 1);
    let isr = w.nhi_rd(&mut h, nr::ISR);
    assert_eq!(isr & (1 << 17), 1 << 17, "Receive Ring Vacancy cause of ring 1: {isr:08x}");
    assert_eq!(isr & (1 << 9), 1 << 9, "Receive Data Buffer cause of ring 1");
    clean(&mut w);
}

#[test]
fn a_host_router_reset_restores_the_registers_and_ends_within_the_time() {
    let mut w = W::new();
    let mut h = NhiRegs::new(8, true);
    h.hrr_time = 200 * MS;
    w.c.nhi_declare(8, true);
    w.nhi_wr(&mut h, nr::TX_BASE + 0x10, 0x1000);
    w.nhi_wr(&mut h, nr::IMS, 0xff);
    w.nhi_wr(&mut h, nr::HRR, 1);
    assert_eq!(w.nhi_rd(&mut h, nr::HRR), 1, "in progress");
    w.step(250_000);
    assert_eq!(w.nhi_rd(&mut h, nr::HRR), 0, "done");
    assert_eq!(w.nhi_rd(&mut h, nr::TX_BASE + 0x10), 0);
    assert_eq!(w.nhi_rd(&mut h, nr::IMR), 0);
    assert_eq!(w.nhi_rd(&mut h, nr::CAPS) & 0x7ff, 8, "the capabilities are not a register to reset");
    clean(&mut w);
    // a Host Interface Reset resets the registers at once
    w.nhi_wr(&mut h, nr::TX_BASE, 0x2000);
    w.nhi_wr(&mut h, nr::HIR, 1);
    assert_eq!(w.nhi_rd(&mut h, nr::TX_BASE), 0);
    let _ = (US, MS);
}

#[test]
fn registers_read_their_defaults_before_the_first_write_and_the_checker_says_so_when_they_do_not() {
    let mut w = W::new();
    let mut h = NhiRegs::new(8, true);
    w.c.nhi_declare(8, true);
    for off in [nr::HICTRL, nr::CL1, nr::CL2, nr::TX_CTRL + 0x20, nr::RX_CTRL + 0x20, nr::TX_BASE + 0x10, nr::RX_BASE + 0x1c, nr::ITR, nr::IMR, nr::TX_BASE + 0x18] {
        assert_eq!(w.nhi_rd(&mut h, off), 0, "{off:05x}");
    }
    clean(&mut w);
    let mut w = W::new();
    let mut h = NhiRegs::new(8, true);
    h.fault = 12;
    w.c.nhi_declare(8, true);
    assert_eq!(w.nhi_rd(&mut h, nr::CL1), 2);
    assert_eq!(w.rules().into_iter().collect::<Vec<_>>(), vec![usb4::Rule::NhiReset]);
}

#[test]
fn writes_to_unimplemented_registers_are_discarded() {
    let mut h = NhiRegs::new(8, true);
    h.write(0, 0x30000, 0x1234);
    h.write(0, nr::CAPS, 0xffff_ffff);
    assert_eq!(h.read(1, nr::CAPS), 8 | (0x40 << 16));
    assert_eq!(h.read(1, 0x30000), 0xdead_beef, "implementation specific");
    assert_eq!(h.read(1, nr::TX_BASE + 0x80), 0xdead_beef, "ring 8 does not exist with 8 rings");
}
