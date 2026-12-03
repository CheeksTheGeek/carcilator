// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `EthNicPartner`: the 10GBASE-R link partner of a NIC under test (tools/oss/corundum.sh). CLOCKED on the XGMII clock (156.25 MHz, one 66-bit block per clock). It sits at the
//! block interface of the NIC's PCS (the `serdes_*` pins of corundum's `eth_phy_10g`):
//!
//! * NIC to partner (`blk_hdr`, `blk_data`): every block is descrambled and judged by the PCS checker (ETH-P1..P7), decoded back to XGMII columns, the XGMII checker (ETH-X*)
//!   and the MAC checker (ETH-M*) judge the frames; with `EXPECT_LEN` a frame of that length must carry the octets 0, 1, 2 ... (mod 256) and a good FCS. Every frame that is not a MAC
//!   Control frame is queued for the way back.
//! * partner to NIC (`hdr`, `data`): the partner's own PCS transmitter (encoder + scrambler, `eth::pcs`) sends idle blocks and the echoed frames, as a serial bit stream cut into 66-bit
//!   blocks at an offset of `MISALIGN` bits that follows the NIC's `bitslip` requests like a gearbox; the NIC's receive PCS has to find block lock on it.
//!
//! Output lines (the run script judges them): `ETH NIC [<instance>]: tx frame #n ...`, `echoed #n ...`, `rx block lock`, the usual `ETH VIOLATION [..]`.

use crate::common::{Reporter, idx_in, idx_out, param, report_new};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::frame::{self, SFD};
use eth::mac::{Dir, MacCfg, MacChecker, MaxSize};
use eth::pcs::{Block, PcsChecker, PcsTx};
use eth::rules::{Log, PinRule};
use eth::xgmii::{self, Col, XgmiiCfg, XgmiiChecker};
use std::collections::VecDeque;

pub struct EthNicPartner {
    rep: Reporter,
    chk: PcsChecker,
    xg: XgmiiChecker,
    mac: MacChecker,
    pins: Log<PinRule>,
    printed: [usize; 4],
    tx: PcsTx,
    bits: VecDeque<bool>,
    cols: VecDeque<Col>,
    echo: VecDeque<Vec<u8>>,
    i_hdr: usize,
    i_data: usize,
    i_slip: usize,
    o_hdr: usize,
    o_data: usize,
    o_viol: usize,
    expect_len: usize,
    started: bool,
    frames: u64,
    echoed: u64,
    blocks: u64,
    quiet_cols: u64,
    pending_print: Vec<String>,
}

impl Foreign for EthNicPartner {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut bits = VecDeque::new();
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..param(init, "MISALIGN", 0) {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            bits.push_back(x & 1 == 1);
        }
        let mut cfg = MacCfg::new(100);
        cfg.max = MaxSize::Envelope;
        cfg.ipg_bits = None;
        EthNicPartner {
            rep: Reporter::new(init),
            chk: PcsChecker::new(),
            xg: XgmiiChecker::new(XgmiiCfg::default()),
            mac: MacChecker::one(cfg),
            pins: Log::default(),
            printed: [0; 4],
            tx: PcsTx::new(0x2AA_AAAA_AAAA_AAAA),
            bits,
            cols: VecDeque::new(),
            echo: VecDeque::new(),
            i_hdr: idx_in(init, "blk_hdr"),
            i_data: idx_in(init, "blk_data"),
            i_slip: idx_in(init, "bitslip"),
            o_hdr: idx_out(init, "hdr"),
            o_data: idx_out(init, "data"),
            o_viol: idx_out(init, "viol"),
            expect_len: param(init, "EXPECT_LEN", 0) as usize,
            started: false,
            frames: 0,
            echoed: 0,
            blocks: 0,
            quiet_cols: 0,
            pending_print: Vec::new(),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_hdr, 1);
        io.set_output(self.o_data, 0);
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let x = io.input_has_x(self.i_hdr) || io.input_has_x(self.i_data) || io.input_has_x(self.i_slip);
        if !x {
            self.started = true;
        }
        let t = io.time();
        let mut slip = false;
        if self.started {
            if x {
                self.pins.report(PinRule::Unknown, t, "X / Z on the NIC's PCS pins".into());
            } else {
                slip = io.input_u64(self.i_slip) & 1 != 0;
                let b = Block { hdr: io.input_u64(self.i_hdr) as u8 & 3, payload: io.input_u64(self.i_data) };
                self.blocks += 1;
                self.chk.block(t, &b);
                for (tc, col) in std::mem::take(&mut self.chk.cols) {
                    self.xg.step(tc, col);
                }
                let frames: Vec<_> = self.xg.frames.drain(..).collect();
                for f in frames {
                    self.mac.frame(&f, Dir::Tx);
                    self.frame(io, &f);
                }
            }
            report_new(io, &mut self.rep, &self.chk.log, &mut self.printed[0]);
            report_new(io, &mut self.rep, &self.xg.log, &mut self.printed[1]);
            report_new(io, &mut self.rep, &self.mac.log, &mut self.printed[2]);
            report_new(io, &mut self.rep, &self.pins, &mut self.printed[3]);
        }
        let blk = self.next_block(slip);
        for l in std::mem::take(&mut self.pending_print) {
            io.print(&format!("ETH NIC [{}]: {l}\n", self.rep.name));
        }
        io.set_output(self.o_hdr, u64::from(blk.hdr));
        io.set_output(self.o_data, blk.payload);
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
    }
}

impl EthNicPartner {
    fn frame(&mut self, io: &mut Io<'_>, f: &eth::mac::WireFrame) {
        let Ok(p) = frame::parse(&f.body) else { return };
        self.frames += 1;
        let mut notes = vec![format!("{} octets", f.body.len()), if p.fcs_ok { "FCS ok".into() } else { "FCS BAD".into() }];
        let mut bad = !p.fcs_ok || f.sfd != SFD;
        if self.expect_len > 0 && f.body.len() == self.expect_len {
            let pat = f.body[..self.expect_len - 4].iter().enumerate().all(|(i, &b)| b == (i % 256) as u8);
            notes.push(if pat { "pattern ok".into() } else { "pattern WRONG".into() });
            bad |= !pat;
        }
        let ctl = p.ltype == frame::TYPE_MAC_CONTROL;
        io.print(&format!("ETH NIC [{}]: tx frame #{}: {}{}\n", self.rep.name, self.frames, notes.join(", "), if bad { " (FAIL)" } else { "" }));
        if bad {
            self.rep.total += 1;
        }
        if !ctl {
            let mut wire = vec![frame::PREAMBLE; frame::PREAMBLE_LEN];
            wire.push(SFD);
            wire.extend_from_slice(&f.body);
            self.echo.push_back(wire);
        }
    }

    /// The next 66 bits of the transmit stream as a block, one bit later when the NIC asked for a slip.
    fn next_block(&mut self, slip: bool) -> Block {
        // the echo queue is only read when a column is needed: a block needs no column until the bit queue runs short
        while self.bits.len() < 67 {
            let c = self.next_col();
            let b = self.tx.block(&c);
            self.bits.extend([b.hdr & 1 == 1, b.hdr & 2 != 0]);
            self.bits.extend((0..64).map(|i| b.payload >> i & 1 == 1));
        }
        if slip {
            self.bits.pop_front();
        }
        let h0 = u8::from(self.bits.pop_front().unwrap());
        let h1 = u8::from(self.bits.pop_front().unwrap());
        let mut payload = 0u64;
        for i in 0..64 {
            payload |= u64::from(self.bits.pop_front().unwrap()) << i;
        }
        Block { hdr: h0 | h1 << 1, payload }
    }

    fn next_col(&mut self) -> Col {
        if self.cols.is_empty() {
            if self.quiet_cols < 8 {
                self.quiet_cols += 1;
                self.cols.push_back(Col::IDLE);
            } else if let Some(w) = self.echo.pop_front() {
                self.echoed += 1;
                self.pending_print.push(format!("echoed #{}: {} octets back to the NIC", self.echoed, w.len() - 8));
                self.cols.extend(xgmii::encode(&w, 0));
                self.cols.extend([Col::IDLE, Col::IDLE, Col::IDLE]);
            } else {
                self.cols.push_back(Col::IDLE);
            }
        }
        self.cols.pop_front().unwrap()
    }
}
