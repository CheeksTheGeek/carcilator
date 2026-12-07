// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `TsnGptpMon`: the Carcilator monitor of a gPTP link between two ports at a 10 Gb/s XGMII (CLOCKED on the XGMII clock). `a_*` are the pins the port under test transmits, `b_*` those of
//! its peer; the propagation delay of the link is `LINK_PS`. Every frame of either direction is judged by the `eth` XGMII / MAC checkers and by a [`tsn::gptp::GptpChecker`] for the
//! transmitting and for the receiving port (rules `TSN-A*`); the meanLinkDelay and neighborRateRatio the port under test reports on its side band (`mld`, `nrr`, valid with `m_v`)
//! are compared with those computed from the observed timestamps (`TSN-A14`, `TSN-A15`) and with the true link delay and the peer's rate error (`PEER_PPT`).
//!
//! The run ends after `RUN_COLS` columns. Parameters: `LINK_PS`, `PEER_PPT`, `RUN_COLS`, `CLK_PS`, `LOGI` (the log of every message interval, default -10).

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new, report_new_eth};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::mac::{Dir, MacCfg, MacChecker, MaxSize};
use eth::xgmii::{Col, XgmiiCfg, XgmiiChecker};
use tsn::gptp::{GptpCfg, GptpChecker};
use tsn::rules::{Log, PinRule};

pub struct TsnGptpMon {
    rep: Reporter,
    dut: GptpChecker,
    peer: GptpChecker,
    xg: [XgmiiChecker; 2],
    mac: [MacChecker; 2],
    pins: Log<PinRule>,
    printed: [usize; 8],
    i_a: [usize; 2],
    i_b: [usize; 2],
    i_mld: usize,
    i_nrr: usize,
    i_mv: usize,
    o_viol: usize,
    o_done: usize,
    link: u64,
    run_cols: u64,
    clk_ps: u64,
    cols: u64,
    frames: [u64; 2],
    reports: u64,
    x_cols: u64,
    started: bool,
    done: bool,
}

impl Foreign for TsnGptpMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let link = param(init, "LINK_PS", 640_000) as u64;
        let ppt = i128::from(param(init, "PEER_PPT", 0));
        let logi = param(init, "LOGI", -10) as i8;
        let mut dc = GptpCfg::new([2, 0, 0, 0, 0, 0xAA]);
        dc.sends_sync = true;
        dc.log_sync = logi;
        dc.log_pdelay = logi;
        dc.log_announce = logi;
        dc.link_delay = link;
        dc.peer_rate_ppt = Some(ppt);
        // meanLinkDelay is relative to the time base of the peer (11.2.19.3.4 NOTE 1): link x (1 + rate error); 100 ps tolerance for the rounding of the timestamps
        dc.true_delay = Some(i128::from(link) + i128::from(link) * ppt / 1_000_000_000_000);
        dc.delay_tol = 100;
        let mut pc = GptpCfg::new([2, 0, 0, 0, 0, 0xBB]);
        pc.log_sync = logi;
        pc.log_pdelay = logi;
        pc.log_announce = logi;
        pc.link_delay = link;
        let mut mc = MacCfg::new(100);
        mc.max = MaxSize::QTagged;
        mc.ipg_bits = None;
        TsnGptpMon {
            rep: Reporter::new(init),
            dut: GptpChecker::new(dc),
            peer: GptpChecker::new(pc),
            xg: [XgmiiChecker::new(XgmiiCfg::default()), XgmiiChecker::new(XgmiiCfg::default())],
            mac: [MacChecker::one(mc.clone()), MacChecker::one(mc)],
            pins: Log::default(),
            printed: [0; 8],
            i_a: [idx_in(init, "a_d"), idx_in(init, "a_c")],
            i_b: [idx_in(init, "b_d"), idx_in(init, "b_c")],
            i_mld: idx_in(init, "mld"),
            i_nrr: idx_in(init, "nrr"),
            i_mv: idx_in(init, "m_v"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            link,
            run_cols: param(init, "RUN_COLS", 2_000_000) as u64,
            clk_ps: param(init, "CLK_PS", 6400) as u64,
            cols: 0,
            frames: [0; 2],
            reports: 0,
            x_cols: 0,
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
            let pins = [self.i_a[0], self.i_a[1], self.i_b[0], self.i_b[1], self.i_mld, self.i_nrr, self.i_mv];
            let x = pins.iter().any(|&p| io.input_has_x(p));
            if !x {
                self.started = true;
            }
            if self.started {
                self.cols += 1;
                let t = io.time().saturating_sub(self.clk_ps);
                if x {
                    self.x_cols += 1;
                    self.pins.report(PinRule::Unknown, t, "X / Z on a pin".into());
                    self.xg[0].step(t, Col::IDLE);
                    self.xg[1].step(t, Col::IDLE);
                } else {
                    for (n, p) in [self.i_a, self.i_b].iter().enumerate() {
                        let col = Col { d: io.input_u64(p[0]), c: io.input_u64(p[1]) as u8 };
                        self.xg[n].step(t, col);
                    }
                    let frames: [Vec<_>; 2] = [self.xg[0].frames.drain(..).collect(), self.xg[1].frames.drain(..).collect()];
                    for (n, fs) in frames.iter().enumerate() {
                        for f in fs {
                            self.frames[n] += 1;
                            self.mac[n].frame(f, Dir::Tx);
                            let (tx, rx) = if n == 0 { (&mut self.dut, &mut self.peer) } else { (&mut self.peer, &mut self.dut) };
                            tx.tx(f.t_ts, &f.body);
                            rx.rx(f.t_ts + self.link, &f.body);
                        }
                    }
                    if io.input_u64(self.i_mv) & 1 == 1 {
                        self.reports += 1;
                        self.dut.obs_mean_link_delay(t, i128::from(io.input_u64(self.i_mld) as i64));
                        self.dut.obs_nrr(t, i128::from(io.input_u64(self.i_nrr) as i64));
                    }
                }
                self.drain(io);
                if self.cols >= self.run_cols {
                    self.done = true;
                    self.conclude(io, t);
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

impl TsnGptpMon {
    fn drain(&mut self, io: &mut Io<'_>) {
        for n in 0..2 {
            report_new_eth(io, &mut self.rep, &self.xg[n].log, &mut self.printed[n]);
            report_new_eth(io, &mut self.rep, &self.mac[n].log, &mut self.printed[2 + n]);
        }
        report_new(io, &mut self.rep, &self.pins, &mut self.printed[4]);
        report_new(io, &mut self.rep, &self.dut.log, &mut self.printed[5]);
        report_new(io, &mut self.rep, &self.peer.log, &mut self.printed[6]);
    }

    fn conclude(&mut self, io: &mut Io<'_>, t: u64) {
        self.dut.finish(t);
        self.peer.finish(t);
        self.drain(io);
        let mut why = Vec::new();
        if self.x_cols > 0 {
            why.push(format!("{} columns with X / Z on the pins", self.x_cols));
        }
        let c = self.dut.counts;
        let counters = format!(
            "sync={} followup={} pdelay_req={} pdelay_resp={} resp_fu={} announce={} peer_req={} exchanges={} reports={} asc={} nrr={:?} mld={:?} frames={}+{} rules=[{}]",
            c[0],
            c[1],
            c[2],
            c[3],
            c[4],
            c[5],
            self.peer.counts[2],
            self.dut.exchanges,
            self.reports,
            u8::from(self.dut.as_capable),
            self.dut.nrr_ppt,
            self.dut.mean_delay,
            self.frames[0],
            self.frames[1],
            self.rep.counts()
        );
        let name = self.rep.name.clone();
        let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
        finish(io, "TSN", &name, res);
    }
}
