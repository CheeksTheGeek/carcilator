// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A bit-level SPI master for the tests: mode 0, command / address on SPI_DQ[0], data on SPI_DQ[1] (1S) or SPI_DQ[3:0] (4S).
#![allow(dead_code)]

use super::Bench;
use lpddr4x_nvm::nvm::{REG_BAR, REG_ICR, REG_IOR, REG_ISR, REG_STATUS, REG_TEMP};
use lpddr4x_nvm::spi::*;
use lpddr4x_nvm::{Bits, B4};

/// SPI clock period used by default (ps): 50 MHz.
pub const SPI_PERIOD: u64 = 20_000;

/// What the SPI_DQ net resolves to when the host does not drive: the device's driven lines, the others float.
fn net(o: &lpddr4x_nvm::PinsOut) -> Bits {
    let oe = o.spi_dq_oe & 0xF;
    Bits::new(o.spi_dq.val & oe, (0xF & !oe) | (o.spi_dq.unk & oe))
}

impl Bench {
    fn spi_ev(&mut self) {
        self.ev();
    }

    /// One SPI transaction. `addr` = (value, bytes), `lat` dummy clocks after the address, `wr` data bytes written (`quad` = on four lines),
    /// `rd` bytes read (`quad` = on four lines). Returns the bytes read (four-state).
    #[allow(clippy::too_many_arguments)]
    pub fn spi_raw(&mut self, op: u8, addr: Option<(u64, u32)>, lat: u32, wr: &[u8], rd: usize, quad: bool, period: u64) -> Vec<B4> {
        let half = period / 2;
        // CS# high >= 100 ns (tCSHI) since the last transaction
        let start = self.t.max(self.spi_t_last_cs_rise + 120_000);
        self.t = start;
        self.p.spi_ck = Bits::known(0);
        self.p.spi_cs_n = Bits::known(1);
        self.p.spi_dq = Bits::new(0, 0xF);
        self.spi_ev();
        self.t += 20_000;
        self.p.spi_cs_n = Bits::known(0);
        self.spi_ev();
        // command + address bits on DQ0
        let mut bits: Vec<bool> = (0..8).rev().map(|i| (op >> i) & 1 == 1).collect();
        if let Some((a, n)) = addr {
            for i in (0..n * 8).rev() {
                bits.push((a >> i) & 1 == 1);
            }
        }
        let next_rise = std::cell::Cell::new(self.t + 20_000);
        let clock = |b: &mut Bench, dq: Bits, sample: bool| -> Option<Bits> {
            b.t = next_rise.get() - 6_000;
            if !sample {
                b.p.spi_dq = dq;
                b.spi_ev();
            }
            b.t = next_rise.get();
            let got = if sample { Some(b.p.spi_dq) } else { None };
            b.p.spi_ck = Bits::known(1);
            b.spi_ev();
            b.t = next_rise.get() + half;
            b.p.spi_ck = Bits::known(0);
            b.ev();
            if sample || b.spi_reading {
                // the lines the device drives resolve on the net, the rest float
                b.p.spi_dq = net(&b.out);
                b.ev();
            }
            next_rise.set(next_rise.get() + period);
            got
        };
        self.spi_reading = false;
        for bit in bits {
            clock(self, Bits::new(bit as u32, 0xE), false);
        }
        for _ in 0..lat {
            clock(self, Bits::new(0, 0xF), false);
        }
        if !wr.is_empty() {
            if quad {
                for b in wr {
                    clock(self, Bits::known((b >> 4) as u32), false);
                    clock(self, Bits::known((b & 0xF) as u32), false);
                }
            } else {
                for b in wr {
                    for i in (0..8).rev() {
                        clock(self, Bits::new(((b >> i) & 1) as u32, 0xE), false);
                    }
                }
            }
        }
        let mut out = Vec::new();
        if rd > 0 {
            // release the host's lines before the first output
            self.t = next_rise.get() - half - 2_000;
            self.p.spi_dq = net(&self.out);
            self.spi_reading = true;
            self.ev();
            for _ in 0..rd {
                let (mut val, mut unk) = (0u8, 0u8);
                if quad {
                    for nib in 0..2 {
                        let g = clock(self, Bits::new(0, 0xF), true).expect("sample");
                        let sh = if nib == 0 { 4 } else { 0 };
                        val |= ((g.val & 0xF) as u8) << sh;
                        unk |= ((g.unk & 0xF) as u8) << sh;
                    }
                } else {
                    for i in (0..8).rev() {
                        let g = clock(self, Bits::new(0, 0xF), true).expect("sample");
                        val |= (((g.val >> 1) & 1) as u8) << i;
                        unk |= (((g.unk >> 1) & 1) as u8) << i;
                    }
                }
                out.push(B4 { val: val & !unk, unk });
            }
        }
        self.spi_reading = false;
        // CS# rises with CK low for >= 8 ns
        self.t = next_rise.get() - period + half + 10_000;
        self.p.spi_cs_n = Bits::known(1);
        self.p.spi_dq = Bits::new(0, 0xF);
        self.spi_ev();
        self.spi_t_last_cs_rise = self.t;
        out
    }

    pub fn spi_bytes(&mut self, op: u8, addr: Option<(u64, u32)>, lat: u32, wr: &[u8], rd: usize, quad: bool) -> Vec<u8> {
        self.spi_raw(op, addr, lat, wr, rd, quad, SPI_PERIOD).into_iter().map(|b| b.val).collect()
    }

    pub fn spi_wren(&mut self) {
        self.spi_raw(OP_WREN, None, 0, &[], 0, false, SPI_PERIOD);
    }

    pub fn spi_wrdi(&mut self) {
        self.spi_raw(OP_WRDI, None, 0, &[], 0, false, SPI_PERIOD);
    }

    pub fn spi_rdsr(&mut self) -> u8 {
        self.spi_bytes(OP_RDSR, None, 0, &[], 1, false)[0]
    }

    pub fn spi_wait_idle(&mut self) {
        for _ in 0..100_000 {
            if self.spi_rdsr() & 1 == 0 {
                return;
            }
        }
        panic!("device stays BUSY");
    }

    pub fn spi_rdreg(&mut self, reg: u32) -> u8 {
        self.spi_bytes(OP_RDREG, Some((reg as u64, 4)), 0, &[], 1, false)[0]
    }

    pub fn spi_wrreg(&mut self, reg: u32, v: u8) {
        self.spi_wren();
        self.spi_raw(OP_WRREG, Some((reg as u64, 4)), 0, &[v], 0, false, SPI_PERIOD);
    }

    pub fn spi_set_bar(&mut self, bar: u8) {
        self.spi_wrreg(REG_BAR, bar);
    }

    pub fn spi_program(&mut self, addr: u64, data: &[u8]) {
        self.spi_wren();
        self.spi_raw(OP_PROG, Some((addr, 4)), 0, data, 0, false, SPI_PERIOD);
        self.spi_wait_idle();
    }

    pub fn spi_program_quad(&mut self, addr: u64, data: &[u8]) {
        self.spi_wren();
        self.spi_raw(OP_PROG_QUAD, Some((addr, 4)), 0, data, 0, true, SPI_PERIOD);
        self.spi_wait_idle();
    }

    pub fn spi_erase(&mut self, addr: u64) {
        self.spi_wren();
        self.spi_raw(OP_ERASE, Some((addr, 4)), 0, &[], 0, false, SPI_PERIOD);
        self.spi_wait_idle();
    }

    pub fn spi_read(&mut self, addr: u64, n: usize) -> Vec<B4> {
        self.spi_raw(OP_READ, Some((addr, 3)), 0, &[], n, false, SPI_PERIOD)
    }

    pub fn spi_read_fast(&mut self, addr: u64, n: usize) -> Vec<B4> {
        let lat = self.cfg.nvm.fast_read_latency as u32;
        self.spi_raw(OP_FAST_QUAD, Some((addr, 4)), lat, &[], n, true, SPI_PERIOD)
    }

    pub fn spi_readid(&mut self, n: usize) -> Vec<u8> {
        self.spi_bytes(OP_RDID, None, 0, &[], n, false)
    }

    pub fn spi_regs() -> [u32; 6] {
        [REG_STATUS, REG_BAR, REG_TEMP, REG_IOR, REG_ICR, REG_ISR]
    }
}
