// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `TsnGptpMon`: the Carcilator monitor of a gPTP link between two ports at a 10 Gb/s XGMII (CLOCKED on the XGMII clock). `a_*` are the pins the port under test transmits, `b_*` those of
//! its peer; the propagation delay of the link is `LINK_PS`. Every frame of either direction is judged by the `eth` XGMII / MAC checkers and by a [`tsn::gptp::GptpChecker`] for the
//! transmitting and for the receiving port (rules `TSN-A*`); the meanLinkDelay and neighborRateRatio the port under test reports on its side band (`mld`, `nrr`, valid with `m_v`)
//! are compared with those computed from the observed timestamps (`TSN-A14`, `TSN-A15`) and with the true link delay and the peer's rate error (`PEER_PPT`).
//!
//! The run ends after `RUN_COLS` columns. Parameters: `LINK_PS`, `PEER_PPT`, `RUN_COLS`, `CLK_PS`, `LOGI` (the log of every message interval, default -10).

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new, report_new_eth};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::frame;
use eth::mac::{Dir, MacCfg, MacChecker, MaxSize};
use eth::xgmii::{Col, XgmiiCfg, XgmiiChecker};
use tsn::bmca::{PortIn, PortState, PriorityVector, SystemId, better, check_announce_timeout, check_announce_with, check_decision_with, check_order, system_vector};
use tsn::gptp::{ANNOUNCE, ETHERTYPE, GptpCfg, GptpChecker, Msg, interval_ps};
use tsn::rules::{BmcaRule, Log, PinRule};

pub struct TsnGptpMon {
    rep: Reporter,
    dut: GptpChecker,
    peer: GptpChecker,
    xg: [XgmiiChecker; 2],
    mac: [MacChecker; 2],
    pins: Log<PinRule>,
    printed: [usize; 9],
    bm: bool,
    sys_a: SystemId,
    i_bm: [usize; 8],
    i_te: [usize; 2],
    bmlog: Log<BmcaRule>,
    pend: Vec<(u64, PriorityVector)>,
    recv: Option<PriorityVector>,
    last_ann: u64,
    new_ann: bool,
    choice: Option<(SystemId, SystemId, bool)>,
    last_st: u64,
    counts_bm: [u64; 4],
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
        let link = init.plusarg("LINK=").and_then(|v| v.parse::<u64>().ok()).map_or(param(init, "LINK_PS", 640_000) as u64, |c| c * 6400);
        let ppt = init.plusarg("PPM=").and_then(|v| v.parse::<i128>().ok()).map_or(i128::from(param(init, "PEER_PPT", 0)), |p| p * 1_000_000);
        let bm = param(init, "BM", 0) != 0;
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
        pc.sends_sync = bm;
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
            printed: [0; 9],
            bm,
            sys_a: SystemId { priority1: param(init, "P1_A", 246) as u8, clock_class: 248, clock_accuracy: 0xFE, log_variance: 0x4E5D, priority2: 248, clock_id: [2, 0, 0, 0xFF, 0xFE, 0, 0, 0xAA] },
            i_bm: ["bm_v", "bm_state", "bm_p1", "bm_q", "bm_p2", "bm_cid", "bm_steps", "bm_to"].map(|n| idx_in(init, n)),
            i_te: ["te_v", "te_err"].map(|n| idx_in(init, n)),
            bmlog: Log::default(),
            pend: Vec::new(),
            recv: None,
            last_ann: 0,
            new_ann: false,
            choice: None,
            last_st: 0,
            counts_bm: [0; 4],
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
            let mut pins = vec![self.i_a[0], self.i_a[1], self.i_b[0], self.i_b[1], self.i_mld, self.i_nrr, self.i_mv];
            pins.extend(self.i_bm);
            pins.extend(self.i_te);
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
                            if self.bm {
                                self.bm_frame(n, f);
                            }
                        }
                    }
                    if self.bm {
                        if io.input_u64(self.i_bm[7]) & 1 == 1 {
                            let dt = t.saturating_sub(self.last_ann);
                            let iv = interval_ps(-10);
                            let n = (dt + iv / 2) / iv;
                            check_announce_timeout(n as u32, &mut self.bmlog);
                            self.counts_bm[2] += 1;
                            self.recv = None;
                        }
                        if io.input_u64(self.i_bm[0]) & 1 == 1 {
                            self.bm_decision(io, t);
                        }
                        if io.input_u64(self.i_te[0]) & 1 == 1 {
                            self.counts_bm[3] += 1;
                            self.dut.obs_time_error(t, i128::from(io.input_u64(self.i_te[1]) as i64));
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
        report_new(io, &mut self.rep, &self.bmlog, &mut self.printed[8]);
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
            "sync={} followup={} pdelay_req={} pdelay_resp={} resp_fu={} announce={} peer_req={} exchanges={} reports={} asc={} nrr={:?} mld={:?} frames={}+{} bmdec={} bmann={} bmto={} ten={} peer_announce={} rules=[{}]",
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
            self.counts_bm[0],
            self.counts_bm[1],
            self.counts_bm[2],
            self.counts_bm[3],
            self.peer.counts[5],
            self.rep.counts()
        );
        let name = self.rep.name.clone();
        let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
        finish(io, "TSN", &name, res);
    }
}

impl TsnGptpMon {
    /// The Announce messages of the best timeTransmitter clock algorithm bench: those of the peer reach the Port under test after the link delay; those of the Port under test are judged
    /// against the decision it has taken (`TSN-B2`).
    fn bm_frame(&mut self, n: usize, f: &eth::mac::WireFrame) {
        let Ok(p) = frame::parse(&f.body) else { return };
        if p.ltype != ETHERTYPE {
            return;
        }
        let Some(m) = Msg::parse(&p.data) else { return };
        if m.h.msg_type != ANNOUNCE || m.body.len() < 29 {
            return;
        }
        let b = &m.body;
        let root = SystemId { priority1: b[13], clock_class: b[14], clock_accuracy: b[15], log_variance: u16::from_be_bytes([b[16], b[17]]), priority2: b[18], clock_id: b[19..27].try_into().unwrap() };
        let v = PriorityVector { root, steps: u16::from_be_bytes([b[27], b[28]]), src_clock: m.h.src.clock, src_port: m.h.src.port, rx_port: 1 };
        if n == 1 {
            self.pend.push((f.t_end + self.link, v));
        } else {
            self.apply_pending(f.t_first);
            self.counts_bm[1] += 1;
            let ports = [PortIn { operational: true, as_capable: self.dut.as_capable, received: self.recv }];
            let ch = self.choice;
            let cmp = move |a: &PriorityVector, b: &PriorityVector| choice_cmp(ch, a, b);
            check_announce_with(self.sys_a, &ports, &cmp, 0, &v, &mut self.bmlog);
        }
    }

    fn apply_pending(&mut self, t: u64) {
        while let Some(&(rx, v)) = self.pend.first() {
            if rx > t {
                break;
            }
            self.pend.remove(0);
            self.recv = Some(v);
            self.last_ann = rx;
            self.new_ann = true;
        }
    }

    /// The Port under test reports a decision (grandmaster priority vector and port state) at `t`.
    fn bm_decision(&mut self, io: &mut Io<'_>, t: u64) {
        self.apply_pending(t);
        self.counts_bm[0] += 1;
        let sys = self.sys_a;
        let own = system_vector(sys);
        let q = io.input_u64(self.i_bm[3]);
        let root = SystemId { priority1: io.input_u64(self.i_bm[2]) as u8, clock_class: (q >> 24) as u8, clock_accuracy: (q >> 16) as u8, log_variance: q as u16, priority2: io.input_u64(self.i_bm[4]) as u8, clock_id: io.input_u64(self.i_bm[5]).to_be_bytes() };
        let dut_gm = PriorityVector { root, steps: io.input_u64(self.i_bm[6]) as u16, src_clock: [0; 8], src_port: 0, rx_port: 0 };
        let st = io.input_u64(self.i_bm[1]);
        let state = match st {
            0 => PortState::Disabled,
            1 => PortState::TimeTransmitter,
            2 => PortState::TimeReceiver,
            _ => PortState::Passive,
        };
        let ports = [PortIn { operational: true, as_capable: self.dut.as_capable, received: self.recv }];
        // the comparison of the design: it chose the received vector when it took its root as grandmaster (`TSN-B1` judges the comparison, `TSN-B3` / `TSN-B4` the decisions that follow from it)
        self.choice = None;
        if let (Some(r), true) = (self.recv, self.dut.as_capable) {
            let g = PriorityVector { rx_port: 1, ..r.gm_path() };
            let chose = r.root == dut_gm.root;
            if self.new_ann {
                check_order(&[(g, own)], &|_, _| chose, &mut self.bmlog);
            }
            self.choice = Some((own.root, r.root, chose));
        }
        self.new_ann = false;
        let ch = self.choice;
        let cmp = move |a: &PriorityVector, b: &PriorityVector| choice_cmp(ch, a, b);
        check_decision_with(sys, &ports, &cmp, &dut_gm, &[state], &mut self.bmlog);
        if st != self.last_st {
            self.last_st = st;
            self.dut.restart_intervals();
        }
    }
}

/// The comparison of the design as observed: between the own root and the received root the outcome it took, for every other pair the order of 10.3.4.
fn choice_cmp(ch: Option<(SystemId, SystemId, bool)>, a: &PriorityVector, b: &PriorityVector) -> bool {
    match ch {
        // a vector of the received root against a vector of the own root: the outcome the design took (`chose`: the received root is better)
        Some((own, rcv, chose)) if a.root == rcv && b.root == own => chose,
        Some((own, rcv, chose)) if a.root == own && b.root == rcv => !chose,
        _ => better(a, b),
    }
}
