// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! [`UfsDev`]: the UFS device model behind the word stream pins and RST_n.

use crate::common::{WordRx, WordTx, bit, idx_in, idx_out};
use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::Ps;
use ufs::desc::Rev;
use ufs::dev::{DevCfg, DevFault, Device};

pub struct UfsDev {
    dev: Device,
    rxw: WordRx,
    txw: WordTx,
    txq: std::collections::VecDeque<Vec<u8>>,
    rst_prev: bool,
    i_h: [usize; 3],
    i_rst: usize,
    o_d: [usize; 3],
}

pub fn rev_of(init: &Init<'_>) -> Rev {
    match init.plusarg("UFS_REV=") {
        Some("3.1") => Rev::V31,
        _ => Rev::V40,
    }
}

impl Foreign for UfsDev {
    const CLOCKED: bool = true;
    fn new(init: &Init<'_>) -> Self {
        let mut dev = Device::new(DevCfg { rev: rev_of(init), rpmb_adv: init.test_plusarg("UFS_RPMB_ADV"), ..DevCfg::default() });
        if let Some(n) = init.plusarg("UFS_DEVFAULT=") {
            dev.fault = ufs::find_fault(DevFault::ALL, n).unwrap_or_else(|| panic!("ufs: unknown +UFS_DEVFAULT={n}"));
        }
        UfsDev {
            dev,
            rxw: WordRx::default(),
            txw: WordTx::default(),
            txq: std::collections::VecDeque::new(),
            rst_prev: true,
            i_h: [idx_in(init, "h_v"), idx_in(init, "h_d"), idx_in(init, "h_l")],
            i_rst: idx_in(init, "rst_n"),
            o_d: [idx_out(init, "d_v"), idx_out(init, "d_d"), idx_out(init, "d_l")],
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        for &o in &self.o_d {
            io.set_output(o, 0);
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t: Ps = io.time();
        let rst = bit(io, self.i_rst, true);
        if rst != self.rst_prev {
            self.rst_prev = rst;
            if self.dev.rst_pin(t, rst) {
                self.rxw.clear();
                self.txw.clear();
                self.txq.clear();
            }
        }
        let v = bit(io, self.i_h[0], false);
        let d = io.input_u64(self.i_h[1]) as u32;
        let l = bit(io, self.i_h[2], false);
        if let Some(b) = self.rxw.push(v, d, l) {
            self.dev.rx(t, &b);
        }
        let ready = self.dev.poll(t);
        for (_, b) in ready {
            self.txq.push_back(b);
        }
        if !self.txw.busy() {
            if let Some(b) = self.txq.pop_front() {
                self.txw.load(&b);
            }
        }
        let (tv, td, tl) = self.txw.next();
        io.set_output(self.o_d[0], u64::from(tv));
        io.set_output(self.o_d[1], u64::from(td));
        io.set_output(self.o_d[2], u64::from(tl));
    }
}
