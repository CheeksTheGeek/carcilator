// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Host Interface of the E2E runs seen from the PCIe side: the Host Interface Adapter Layer (`usb4::nhi_regs::NhiRegs`, defects selected by `+USB4_NFAULT`), the driver that
//! programs it through the Memory BAR (ring 0 carries the Connection Manager's Control Packets), its interrupt handler, a script that exercises the register interface the
//! Control Packet traffic does not reach (interrupt vectors, moderation, vacancy, status, index reset, read only fields) and the reads of the USB4 DVSEC. Every access, interrupt
//! cause and interrupt message goes to the rule checker the way a PCIe monitor would see it.

use usb4::Checker;
use usb4::dvsec::{self, Dvsec};
use usb4::nhi::{RxDesc, TxDesc};
use usb4::nhi_regs::{self as nr, Ev, NhiRegs};
use usb4::router::{Ps, US};
use usb4::tlp::Tlp;

/// Rings of the Host Interface (Total Paths).
pub const RINGS: usize = 8;
const STEPS: usize = 14;

pub struct HostIf {
    pub hi: NhiRegs,
    nfault: u32,
    step: usize,
    next: Ps,
    need_isr: bool,
    pub script_done: bool,
}

impl HostIf {
    pub fn new(nfault: u32, chk: &mut Checker) -> HostIf {
        let mut hi = NhiRegs::new(RINGS, true);
        hi.fault = match nfault {
            1..=9 | 12 => nfault,
            _ => 0,
        };
        chk.nhi_declare(RINGS, true);
        let mut h = HostIf { hi, nfault, step: 0, next: 20 * US, need_isr: false, script_done: false };
        // the driver programs ring 0 (Control Packets) as Raw Mode rings at once
        h.hi.program_tx(0, 0, 0x1000, 16, true, false);
        h.hi.program_rx(0, 0, 0x2000, 64, 256, true, false, 0, (0, 0));
        for i in 0..63u64 {
            h.hi.host_post_rx(0, 0, RxDesc::posted(0x30000 + i * 0x100, 0));
        }
        h
    }

    /// Feed what the Host Interface did to the checker; the interrupt handler reads the Interrupt Status register after an interrupt message.
    pub fn flush(&mut self, t: Ps, chk: &mut Checker) {
        for _ in 0..4 {
            for e in self.hi.log.drain(..).collect::<Vec<_>>() {
                match e {
                    Ev::Bar(b) => chk.nhi_bar(b.t, b.write, b.off, b.val),
                    Ev::Cause(tc, c) => chk.nhi_cause(tc, c as usize),
                    Ev::Irq(ti, v) => {
                        chk.nhi_irq(ti, v as usize);
                        self.need_isr = true;
                    }
                }
            }
            if !self.need_isr {
                break;
            }
            self.need_isr = false;
            self.hi.read(t, nr::ISR);
        }
    }

    /// Time passes: interrupt moderation, and the next step of the script.
    pub fn tick(&mut self, t: Ps, chk: &mut Checker) {
        self.hi.tick(t);
        self.script(t, chk);
        self.flush(t, chk);
    }

    pub fn tx_run(&mut self, t: Ps, chk: &mut Checker, r: usize) -> Vec<Tlp> {
        let v = self.hi.tx_run(t, r);
        self.flush(t, chk);
        v
    }

    pub fn host_post_tx(&mut self, t: Ps, chk: &mut Checker, r: usize, d: TxDesc) {
        self.hi.host_post_tx(t, r, d);
        self.flush(t, chk);
    }

    pub fn rx_packet(&mut self, t: Ps, chk: &mut Checker, p: &Tlp) -> bool {
        let ok = self.hi.rx_packet(t, p);
        self.flush(t, chk);
        ok
    }

    pub fn host_post_rx(&mut self, t: Ps, chk: &mut Checker, r: usize, d: RxDesc) {
        self.hi.host_post_rx(t, r, d);
        self.flush(t, chk);
    }

    /// One step of the driver script every 2 us (`self.next`).
    fn script(&mut self, t: Ps, chk: &mut Checker) {
        if self.step >= STEPS || t < self.next {
            return;
        }
        let nf = self.nfault;
        let h = &mut self.hi;
        match self.step {
            0 => {
                h.read(t, nr::CAPS);
                // the defaults after reset (CTS TD 12.101 step 5)
                for off in [nr::HICTRL, nr::CL1, nr::CL2, nr::TX_CTRL + 0x60, nr::RX_CTRL + 0x60, nr::TX_BASE + 0x30, nr::RX_BASE + 0x3c, nr::ITR] {
                    h.read(t, off);
                }
                // PCI configuration space: the USB4 DVSEC of the Host Interface, of a PCIe port and of the USB ports (defects 10 and 11)
                let mut a = Dvsec::nhi(dvsec::VENDOR_INTEL, 0, 0);
                if nf == 10 {
                    a.vendor = 0x1234;
                }
                let mut b = Dvsec::pcie_port(dvsec::VENDOR_USBIF, 0x180, 0, 2, 3, true, 4);
                if nf == 11 {
                    b.port_type = 3;
                }
                for d in [a, b, Dvsec::usb_ports(dvsec::VENDOR_USBIF, 0, [0, 0, 1, 1, 2, 2, 3, 3])] {
                    chk.dvsec(t, &d.dws());
                }
            }
            1 => {
                h.program_tx(t, 3, 0x4000, 16, true, false);
                h.program_tx(t, 4, 0x5000, 16, true, false);
                h.program_rx(t, 3, 0x8000, 16, 256, true, false, 0, (0, 0));
                // vectors: Transmit ring 0 and Receive ring 0 on vector 1, Transmit ring 3 on 2, Receive ring 3 on 6, the vacancy of ring 3 on 9, causes 20 and 21 on 4
                h.write(t, nr::IVAR, 1 | (2 << 12));
                h.write(t, nr::IVAR + 4, 1 | (6 << 12));
                h.write(t, nr::IVAR + 8, (9 << 12) | (4 << 16) | (4 << 20));
            }
            2 => {
                h.write(t, nr::ITR + 4 * 2, 40);
                h.read(t, nr::ITR + 4 * 2);
                h.write(t, nr::ITR + 4 * 4, 100);
                h.read(t, nr::ITR + 4 * 4);
                h.write(t, nr::IMS, (1 << 3) | (1 << 11) | (1 << 19) | (1 << 20) | (1 << 21));
                h.read(t, nr::IMR);
            }
            3 => {
                h.nhi.mem.write(0x20000, &[1, 2, 3, 4, 5, 6, 7, 8]);
                h.host_post_tx(t, 3, TxDesc { addr: 0x20000, len: 8, eof_pdf: 3, rs: true, ie: true, ..Default::default() });
                let _ = h.tx_run(t, 3);
            }
            4 => {
                // the status twice: the second read shows nothing when the first one cleared it
                h.read(t, nr::ISR);
                h.read(t, nr::ISR);
            }
            5 => {
                // a base address write resets both indexes
                h.write(t, nr::TX_BASE + 0x30, 0x4000);
                h.read(t, nr::TX_BASE + 0x38);
            }
            6 => {
                // a write with the read only Consumer Index bits set (ring 4, whose indexes are 0)
                h.write(t, nr::TX_BASE + 0x48, 5);
                h.read(t, nr::TX_BASE + 0x48);
            }
            7 => {
                // eight descriptors for Receive ring 3: eight unused, vacancy threshold j = 4 (8)
                for i in 0..8u64 {
                    h.host_post_rx(t, 3, RxDesc::posted(0x40000 + i * 0x100, 0));
                }
                h.write(t, nr::RRVC, 4 << 12);
                // a packet for the ring: the Receive Data Buffer cause (vector 6)
                h.rx_packet(t, &Tlp::tunneled(3, 3, &[7; 16]));
                h.read(t, nr::RX_BASE + 0x38);
                h.read(t, nr::RRVS);
            }
            8 => {
                // two causes of vector 4 (Interval 100 x 256 ns): the second interrupt waits for the counter
                h.write(t, nr::ISS, 1 << 20);
            }
            9 => {
                h.write(t, nr::ISS, 1 << 21);
            }
            10 => {
                // a masked cause raises no interrupt
                h.write(t, nr::ISS, 1 << 22);
            }
            11 => {
                h.write(t, nr::ISC, 1 << 22);
                h.read(t, nr::ISR);
            }
            12 => {
                h.write(t, 0x30000, 0x1234);
                h.read(t, nr::CAPS);
            }
            _ => {
                h.read(t, nr::ITR + 4 * 2);
                self.script_done = true;
            }
        }
        self.step += 1;
        self.next = t + 2 * US + if self.step == 10 { 30 * US } else { 0 };
    }
}
