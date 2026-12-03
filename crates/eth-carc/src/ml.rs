// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `EthMlMon4` / `EthMlMon20`: the PCS lanes of a transmitting 40GBASE-R (4 lanes) or 100GBASE-R (20 lanes) PCS (IEEE 802.3-2022 Clause 82). CLOCKED: one 66-bit block per lane per
//! clock (`hdr[2l+1:2l]`, `data[64l+63:64l]` for physical lane `l`, bit 0 of `hdr` the first sync header bit). The monitor judges the markers, BIP3, lane numbers and skew with the
//! rules ETH-L1..L5 (`MlChecker`), reassembles the aggregate stream and judges it with the 10GBASE-R block rules. It ends the run after `MAXR` rounds.

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::mlpcs::{Kind, MlCfg, MlChecker};
use eth::pcs::Block;
use eth::rules::{Log, PinRule};

pub struct EthMlMon<const N: usize> {
    rep: Reporter,
    chk: MlChecker,
    pins: Log<PinRule>,
    printed: [usize; 3],
    i_hdr: usize,
    i_data: usize,
    o_viol: usize,
    o_done: usize,
    max_rounds: u64,
    clocks: u64,
    started: bool,
    done: bool,
}

pub type EthMlMon4 = EthMlMon<4>;
pub type EthMlMon20 = EthMlMon<20>;

impl<const N: usize> Foreign for EthMlMon<N> {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let kind = if N == 4 { Kind::G40 } else { Kind::G100 };
        EthMlMon {
            rep: Reporter::new(init),
            chk: MlChecker::new(MlCfg { kind, ui_per_step: param(init, "UI", 66) as u64 }),
            pins: Log::default(),
            printed: [0; 3],
            i_hdr: idx_in(init, "hdr"),
            i_data: idx_in(init, "data"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            max_rounds: param(init, "MAXR", 50_000) as u64,
            clocks: 0,
            started: false,
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let x = io.input_has_x(self.i_hdr) || io.input_has_x(self.i_data);
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on the PCS lanes".into());
                } else {
                    let h = io.input_u64(self.i_hdr);
                    let d: Vec<u64> = io.input(self.i_data).val_plane().to_vec();
                    let blocks: Vec<Block> = (0..N).map(|l| Block { hdr: (h >> (2 * l) & 3) as u8, payload: d[l] }).collect();
                    self.chk.step(t, &blocks);
                    self.clocks += 1;
                }
                report_new(io, &mut self.rep, &self.chk.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.chk.pcs().log, &mut self.printed[1]);
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[2]);
                if self.clocks >= self.max_rounds {
                    self.done = true;
                    self.chk.finish();
                    report_new(io, &mut self.rep, &self.chk.pcs().log, &mut self.printed[1]);
                    let counters = format!("markers={} rounds={} clocks={} rules=[{}]", self.chk.markers, self.chk.rounds, self.clocks, self.rep.counts());
                    let name = self.rep.name.clone();
                    let res = if self.pins.is_empty() { Ok(counters) } else { Err(format!("X / Z on the PCS lanes ({counters})")) };
                    finish(io, "ETH", &name, res);
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}
