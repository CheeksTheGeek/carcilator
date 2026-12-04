// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Negative scenarios of the CXL.io data link layer rules (CXL-DL1 .. DL10): two `Dll` ends run back to back with the checker watching both directions; one end carries
//! the defect (or the channel flips a bit), every other behaviour is legal.
#![allow(dead_code)]

use cxl::Rule;
use cxl::dllchk::DllChecker;
use cxl::flex::Dir;
use cxl::iodll::*;
use pcie_flit::tlp::FmTlp;

pub struct Link {
    pub a: Dll,
    pub b: Dll,
    pub chk: DllChecker,
    pub now: u64,
    pub n: [usize; 2],
}

impl Link {
    pub fn new() -> Link {
        let mut a = Dll::new();
        let mut b = Dll::new();
        a.start();
        b.start();
        Link { a, b, chk: DllChecker::new(), now: 0, n: [0; 2] }
    }

    /// Run `steps` flit times; `flips`: (direction 0 = a to b / 1 = b to a, flit index, byte) bit 7 of that byte is flipped by the channel after the checker saw the flit.
    pub fn run(&mut self, steps: usize, flips: &[(usize, usize, usize)]) {
        for _ in 0..steps {
            self.now += 200_000;
            let now = self.now;
            if self.a.has_work(now) {
                let f = self.a.tx_flit(now);
                self.chk.tx(Dir::Dn, &f, now);
                let mut g = f;
                if let Some(x) = flips.iter().find(|x| x.0 == 0 && x.1 == self.n[0]) {
                    g[x.2] ^= 0x80;
                }
                self.n[0] += 1;
                self.chk.rx(Dir::Dn, &g, now);
                self.b.rx_flit(&g, now);
            }
            if self.b.has_work(now) {
                let f = self.b.tx_flit(now);
                self.chk.tx(Dir::Up, &f, now);
                let mut g = f;
                if let Some(x) = flips.iter().find(|x| x.0 == 1 && x.1 == self.n[1]) {
                    g[x.2] ^= 0x80;
                }
                self.n[1] += 1;
                self.chk.rx(Dir::Up, &g, now);
                self.a.rx_flit(&g, now);
            }
            self.chk.tick(now);
        }
    }

    /// Run the flow control initialisation to completion.
    pub fn init(&mut self) {
        self.run(40, &[]);
        assert!(self.a.active() && self.b.active(), "initialisation");
    }
}

pub fn tlp(i: u16, dw: usize) -> Vec<u8> {
    let data: Vec<u8> = (0..4 * dw).map(|k| (k as u8).wrapping_add(i as u8)).collect();
    nf_encode(&FmTlp::mem_write(0x0100, i, 0x1000 + 64 * i as u64, &data, 0xF, 0xF)).unwrap()
}

pub fn dll_neg(rule: Rule) -> Vec<&'static str> {
    let mut l = Link::new();
    match rule {
        Rule::DllFraming => {
            l.a.f.bad_frame_crc = Some(2);
            l.init();
            for i in 0..6 {
                l.a.send(tlp(i, 2));
            }
            l.run(60, &[]);
        }
        Rule::DllLcrc => {
            l.a.f.bad_lcrc = Some(2);
            l.init();
            for i in 0..6 {
                l.a.send(tlp(i, 2));
            }
            l.run(60, &[]);
        }
        Rule::DllSeqNew => {
            l.a.f.skip_seq = Some(2);
            l.init();
            for i in 0..6 {
                l.a.send(tlp(i, 2));
            }
            l.run(60, &[]);
        }
        Rule::DllDllp => {
            // the third DLLP of a is an InitFC1: its CRC is wrong (the peer ignores it; the next copy is used)
            l.a.f.bad_dllp_crc = Some(2);
            l.init();
        }
        Rule::DllAckRange => {
            l.init();
            l.b.f.ack_ahead = true;
            for i in 0..3 {
                l.a.send(tlp(i, 2));
            }
            l.run(60, &[]);
        }
        Rule::DllReplay => {
            l.a.f.replay_wrong_order = true;
            l.init();
            for i in 0..8 {
                l.a.send(tlp(i, 2));
            }
            // a bit flipped inside the 3rd TLP of the burst makes b send a Nak with TLPs still unacknowledged
            let f0 = l.n[0];
            l.run(80, &[(0, f0, 14)]);
        }
        Rule::DllNak => {
            l.b.f.no_nak = true;
            l.init();
            for i in 0..4 {
                l.a.send(tlp(i, 2));
            }
            let f0 = l.n[0];
            l.run(60, &[(0, f0, 14)]);
        }
        Rule::DllAck => {
            l.b.f.no_ack = true;
            l.init();
            for i in 0..3 {
                l.a.send(tlp(i, 2));
            }
            l.run(60, &[]);
        }
        Rule::DllFlitEnd => {
            l.a.f.no_flit_after_tlp_end = true;
            l.init();
            // 4 (STP) + 12 (header) + 44 (11 DW of data) + 4 (LCRC) = 64 bytes: the TLP fills exactly one flit
            l.a.send(tlp(0, 11));
            l.run(60, &[]);
        }
        Rule::DllInit => {
            // both ends skip the flow control initialisation
            l.a.force_active();
            l.b.force_active();
            for i in 0..3 {
                l.a.send(tlp(i, 2));
            }
            l.run(40, &[]);
        }
        _ => unreachable!("not a data link layer rule: {rule:?}"),
    }
    l.chk.r.ids()
}
