// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `TsnPortMon`: the Carcilator monitor of a transmitting TSN Bridge Port at a 10 Gb/s XGMII. CLOCKED on the XGMII clock (`carc_clock = "clk"`).
//!
//! Inputs: the 64-bit / 8-bit XGMII column the Port launched (`d`, `c`) and the side bands of the Port (`gate`: OperGateStates, `ovr`: TransmissionOverrun, `ccerr`: ConfigChangeError;
//! `enq_*`: the frame queued in this column; `rx_*`: the decision of the ingress stage (per-stream filtering and policing) for the frame received in this column and `rxc_*` the
//! counters of the stream filters, one per column in turn; `tk_*`: a frame leaving a per-stream queue of the Talker and the class idleSlope it reports; `hold_req` / `rel_req`: the
//! requests to the MAC Merge sublayer). Everything is attributed to the instant it was launched: a column sampled at the edge at time t was launched one clock earlier.
//! The frames are assembled by the `eth` XGMII checker (character rules `ETH-X*`) and judged by the `eth` MAC checker and the TSN judges against the scenario `SCN` of
//! `tools/tsn/sched.txt` (rules `TSN-G*`, `TSN-S*`, `TSN-C*` by [`tsn::port::PortChecker`], `TSN-F*` and `TSN-BR*` by [`tsn::bridge::BridgePort`], `TSN-E*` by
//! [`tsn::endstation::TalkerChecker`], `TSN-P*` by [`tsn::preempt::PreChecker`] with the mPackets judged by `eth::merge::MergeChecker`). The checkers compute the gate states, the
//! credit and the decisions themselves; the side bands are only compared with their values.
//!
//! The run ends `COOL` columns after the last scenario frame was queued and nothing was on the line, or at `MAXC` columns (a failure). Parameters: `SCN`, `COOL`, `CLK_PS`, `MAXC`.
//! Plusarg `+SEED=n` shifts the schedule like the reference (`tsn::sched::shift_cols`) and selects the generated scenario variant.

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new, report_new_eth, seed};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::mac::{Dir, MacCfg, MacChecker, MaxSize, WireFrame};
use eth::merge::{MergeChecker, SMD_C, SMD_E, SMD_S};
use eth::xgmii::{Col, XgmiiCfg, XgmiiChecker};
use std::collections::HashMap;
use tsn::bridge::BridgePort;
use tsn::endstation::{StreamSpec, TalkerChecker, check_class_slope};
use tsn::preempt::{PreCfg, PreChecker, TxFrame};
use tsn::psfp::{Decision, Drop, Psfp};
use tsn::rules::{Log, PinRule};
use tsn::sched::{self, COL_PS, ORIGIN_COLS, Scenario};

/// One frame being reassembled from mPackets.
struct Cur {
    data: Vec<u8>,
    frags: Vec<(u64, u64)>,
    line_free0: u64,
}

/// The preemption judges and their state.
struct Pm {
    merge: MergeChecker,
    pre: PreChecker,
    cur: Option<Cur>,
    line_free: u64,
    express_until: u64,
    hold_at: Vec<u64>,
    rel_at: Vec<u64>,
}

pub struct TsnPortMon {
    rep: Reporter,
    scn: Scenario,
    seed: usize,
    br: BridgePort,
    xg: XgmiiChecker,
    mac: MacChecker,
    pins: Log<PinRule>,
    talker: Option<TalkerChecker>,
    specs: Vec<StreamSpec>,
    slope_checked: bool,
    pm: Option<Pm>,
    printed: [usize; 12],
    i_d: usize,
    i_c: usize,
    i_gate: usize,
    i_ovr: usize,
    i_ccerr: usize,
    i_enq: [usize; 4],
    i_rx: [usize; 6],
    i_rxc: [usize; 2],
    i_tk: [usize; 5],
    i_hold: usize,
    i_rel: usize,
    o_viol: usize,
    o_done: usize,
    clk_ps: u64,
    cool: u64,
    maxc: u64,
    idle_cols: u64,
    cols: u64,
    enq_seen: usize,
    enq_t: HashMap<u32, u64>,
    frames: u64,
    expected: usize,
    last_ovr: u64,
    last_ccerr: u64,
    x_cols: u64,
    started: bool,
    trace: bool,
    done: bool,
    why: Vec<String>,
    rxc: [[Option<u64>; 6]; 6],
    psfp_mode: bool,
}

fn decision(dec: u64, ipv: u64, de: bool) -> Decision {
    match dec {
        0 => Decision::Pass { ipv: if ipv >= 8 { None } else { Some(ipv as u8) }, de },
        1 => Decision::Discard(Drop::Oversize),
        2 => Decision::Discard(Drop::OversizeBlocked),
        3 => Decision::Discard(Drop::GateClosed),
        4 => Decision::Discard(Drop::GateClosedPermanent),
        5 => Decision::Discard(Drop::OctetsExceeded),
        6 => Decision::Discard(Drop::OctetsPermanent),
        7 => Decision::Discard(Drop::MeterRed),
        _ => Decision::Discard(Drop::MeterYellow),
    }
}

/// The frames the reference port queues: the frames that pass the reference ingress stage and queueMaxSDU of their class.
fn expected_frames(scn: &Scenario, seed: usize) -> usize {
    let mut p: Psfp = scn.psfp(seed);
    let mut n = 0;
    for (id, col, prio, len) in scn.frames(seed) {
        let e = scn.enq[id as usize - 1];
        let t = col * COL_PS;
        if scn.sfilters.is_empty() {
            if !(scn.sdu[prio as usize] > 0 && len - 22 > scn.sdu[prio as usize]) {
                n += 1;
            }
        } else if let Decision::Pass { .. } = p.frame(t, e.handle, prio, len - 22, len, false) {
            n += 1;
        }
    }
    n
}

impl Foreign for TsnPortMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let name = init.param_int("SCN").unwrap_or(0);
        let sd = seed(init);
        let scn = sched::load_index_seed(name as usize, sd);
        let scn_cool = scn.cool;
        let mut mc = MacCfg::new(100);
        mc.max = MaxSize::QTagged;
        mc.ipg_bits = None;
        let expected = expected_frames(&scn, sd);
        let port = scn.port_cfg(sd);
        let psfp_mode = !scn.sfilters.is_empty();
        let specs: Vec<StreamSpec> = scn
            .streams
            .iter()
            .map(|s| StreamSpec { id: s.id, prio: s.prio, max_frame_size: s.max_frame, max_interval_frames: s.max_intv, interval: s.interval_us * 1_000_000, overhead: s.overhead })
            .collect();
        let mut sr: Vec<u8> = specs.iter().map(|s| s.prio).collect();
        sr.dedup();
        let talker = if scn.talker { Some(TalkerChecker::new(&specs, &sr)) } else { None };
        let pm = if scn.preempt.iter().any(|&p| p) {
            let mut cfg = PreCfg::xgmii(0);
            cfg.preemptable = scn.preempt;
            cfg.hold_advance = 16 * COL_PS;
            cfg.release_advance = 8 * COL_PS;
            let last = scn.enq.iter().map(|e| e.col).max().unwrap_or(0);
            let until = (ORIGIN_COLS + sched::shift_cols(sd) + last + 600) * COL_PS;
            let list = port.gates.oper_list_at(u64::MAX / 2).cloned();
            Some(Pm { merge: MergeChecker::new(0), pre: PreChecker::new(cfg, list.as_ref(), until), cur: None, line_free: 0, express_until: 0, hold_at: Vec::new(), rel_at: Vec::new() })
        } else {
            None
        };
        TsnPortMon {
            rep: Reporter::new(init),
            br: BridgePort::new(scn.psfp(sd), port),
            scn,
            seed: sd,
            xg: XgmiiChecker::new(XgmiiCfg::default()),
            mac: MacChecker::one(mc),
            pins: Log::default(),
            talker,
            specs,
            slope_checked: false,
            pm,
            printed: [0; 12],
            i_d: idx_in(init, "d"),
            i_c: idx_in(init, "c"),
            i_gate: idx_in(init, "gate"),
            i_ovr: idx_in(init, "ovr"),
            i_ccerr: idx_in(init, "ccerr"),
            i_enq: ["enq_v", "enq_prio", "enq_len", "enq_id"].map(|n| idx_in(init, n)),
            i_rx: ["rx_v", "rx_id", "rx_dec", "rx_ipv", "rx_de", "rx_q"].map(|n| idx_in(init, n)),
            i_rxc: ["rxc_i", "rxc_v"].map(|n| idx_in(init, n)),
            i_tk: ["tk_v", "tk_stream", "tk_prio", "tk_msdu", "tk_slope"].map(|n| idx_in(init, n)),
            i_hold: idx_in(init, "hold_req"),
            i_rel: idx_in(init, "rel_req"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            clk_ps: param(init, "CLK_PS", 6400) as u64,
            cool: (param(init, "COOL", 100) as u64).max(scn_cool),
            maxc: param(init, "MAXC", 200000) as u64,
            idle_cols: 0,
            cols: 0,
            enq_seen: 0,
            enq_t: HashMap::new(),
            frames: 0,
            expected,
            last_ovr: 0,
            last_ccerr: 0,
            x_cols: 0,
            started: false,
            trace: init.test_plusarg("TSN_TRACE"),
            done: false,
            why: Vec::new(),
            rxc: [[None; 6]; 6],
            psfp_mode,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let mut pins = vec![self.i_d, self.i_c, self.i_gate, self.i_ovr, self.i_ccerr];
            pins.extend(self.i_enq);
            pins.extend(self.i_rx);
            pins.extend(self.i_rxc);
            pins.extend(self.i_tk);
            pins.extend([self.i_hold, self.i_rel]);
            let x = pins.iter().any(|&p| io.input_has_x(p));
            if !x {
                self.started = true;
            }
            if self.started {
                self.cols += 1;
                let now = io.time();
                let t = now.saturating_sub(self.clk_ps);
                if x {
                    self.x_cols += 1;
                    self.pins.report(PinRule::Unknown, t, "X / Z on a pin of the Port".into());
                    self.xg.step(t, Col::IDLE);
                } else {
                    self.sample(io, t);
                }
                self.drain(io);
                let all_queued = self.enq_seen >= self.scn.enq.len();
                if all_queued && self.idle_cols >= self.cool {
                    self.done = true;
                    self.conclude(io, t);
                } else if self.cols >= self.maxc {
                    self.done = true;
                    self.why.push(format!("watchdog: {} columns without the scenario finishing ({} of {} frames queued, {} transmitted)", self.cols, self.enq_seen, self.scn.enq.len(), self.frames));
                    self.conclude(io, t);
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

impl TsnPortMon {
    /// The pins of one column (launched at `t`).
    fn sample(&mut self, io: &mut Io<'_>, t: u64) {
        if io.input_u64(self.i_enq[0]) & 1 == 1 {
            let (prio, len, id) = (io.input_u64(self.i_enq[1]) as u8, io.input_u64(self.i_enq[2]) as u32, io.input_u64(self.i_enq[3]) as u32);
            self.enq_t.insert(id, t);
            if self.pm.is_none() {
                self.br.egress.enq(t, id, prio, len);
            }
            self.enq_seen += 1;
            self.idle_cols = 0;
        }
        if io.input_u64(self.i_rx[0]) & 1 == 1 {
            let id = io.input_u64(self.i_rx[1]) as u32;
            let (dec, ipv, de, q) = (io.input_u64(self.i_rx[2]), io.input_u64(self.i_rx[3]), io.input_u64(self.i_rx[4]) & 1 == 1, io.input_u64(self.i_rx[5]) as usize);
            self.enq_seen += 1;
            self.idle_cols = 0;
            if let Some(e) = self.scn.enq.get((id as usize).wrapping_sub(1)).copied() {
                let d = decision(dec, ipv, de);
                let queue = if dec == 0 { Some(q) } else { None };
                self.br.receive(t, id, e.handle, e.prio, e.len - 22, e.len, d, queue, e.prio);
            } else {
                self.why.push(format!("the ingress stage reports a frame {id} the scenario does not have"));
            }
        }
        let (ci, cv) = (io.input_u64(self.i_rxc[0]) as usize, io.input_u64(self.i_rxc[1]));
        if self.psfp_mode && ci / 8 < 6 && ci % 8 < 6 {
            self.rxc[ci / 8][ci % 8] = Some(cv);
        }
        if let Some(tk) = self.talker.as_mut() {
            if !self.slope_checked {
                self.slope_checked = true;
                let prio = self.specs.first().map_or(0, |s| s.prio);
                check_class_slope(&self.specs, prio, io.input_u64(self.i_tk[4]), &mut tk.log);
            }
            if io.input_u64(self.i_tk[0]) & 1 == 1 {
                let stream = io.input_u64(self.i_tk[1]) as u32;
                tk.frame(t, if stream == 0 { None } else { Some(stream) }, io.input_u64(self.i_tk[2]) as u8, io.input_u64(self.i_tk[3]) as u32);
            }
        }
        if let Some(pm) = self.pm.as_mut() {
            if io.input_u64(self.i_hold) & 1 == 1 {
                pm.hold_at.push(t);
            }
            if io.input_u64(self.i_rel) & 1 == 1 {
                pm.rel_at.push(t);
            }
        }
        let col = Col { d: io.input_u64(self.i_d), c: io.input_u64(self.i_c) as u8 };
        let before = self.xg.in_frame();
        self.xg.step(t, col);
        if before || self.xg.in_frame() {
            self.idle_cols = 0;
        } else {
            self.idle_cols += 1;
        }
        self.br.egress.gate_obs(t, io.input_u64(self.i_gate) as u8);
        self.last_ovr = io.input_u64(self.i_ovr);
        self.last_ccerr = io.input_u64(self.i_ccerr);
    }

    fn drain(&mut self, io: &mut Io<'_>) {
        let frames: Vec<_> = self.xg.frames.drain(..).collect();
        for f in frames {
            if self.pm.is_some() {
                self.pm_frame(io, f);
                continue;
            }
            self.mac.frame(&f, Dir::Tx);
            self.frames += 1;
            if self.trace {
                io.print(&format!("TSN FRAME t={} ps len={} id={:?}\n", f.t_first, f.body.len(), sched::identify(&f.body).map(|x| x.0)));
            }
            match sched::identify(&f.body) {
                Some((id, prio, len)) => self.br.transmit(f.t_first, id, prio, len),
                None => self.why.push(format!("a frame of {} octets without the scenario's tag at {} ps", f.body.len(), f.t_first)),
            }
            self.compare_octets(&f.body);
        }
        self.report_all(io);
    }

    fn compare_octets(&mut self, body: &[u8]) {
        let ident = sched::identify(body).map(|y| y.0);
        let want = self.scn.frames(self.seed).iter().find(|x| Some(x.0) == ident).copied();
        if let Some((id, _, prio, len)) = want {
            // a frame whose stream gate gave it an IPV keeps its priority; the Talker may not change the length: the octets are those of the scenario
            if sched::frame_octets(self.seed, id, prio, len) != body {
                self.why.push(format!("frame {id} differs from the scenario's octets"));
            }
        }
    }

    /// A frame (an express packet, or one mPacket of a preemptable frame) of the preempting Port.
    fn pm_frame(&mut self, io: &mut Io<'_>, f: WireFrame) {
        let gap = 12 * 800;
        if self.trace {
            io.print(&format!("TSN MPACKET t={} ps end={} sfd={:02x} pre6={:02x?} body={}\n", f.t_first, f.t_end, f.sfd, f.pre.get(6), f.body.len()));
        }
        let mut complete: Option<(Vec<u8>, Vec<(u64, u64)>, u64)> = None;
        {
            let pm = self.pm.as_mut().unwrap();
            if f.sfd == SMD_E {
                self.frames += 1;
                self.mac.frame(&f, Dir::Tx);
                if let Some((id, prio, _)) = sched::identify(&f.body) {
                    let avail = self.enq_t.get(&id).copied().unwrap_or(0);
                    pm.pre.frame(&TxFrame { prio, express: true, fragments: vec![(f.t_first, f.t_end)], available: avail, line_free: pm.line_free, express_busy_until: pm.express_until });
                } else {
                    self.why.push(format!("an express frame of {} octets without the scenario's tag", f.body.len()));
                }
                pm.line_free = f.t_end + gap;
                pm.express_until = f.t_end + gap;
                self.compare_octets(&f.body.clone());
            } else {
                let mut v = f.pre.clone();
                v.push(f.sfd);
                v.extend_from_slice(&f.body);
                pm.merge.mpacket(f.t_first, &v);
                let is_c = f.pre.get(6).is_some_and(|b| SMD_C.contains(b));
                let is_s = !is_c && SMD_S.contains(&f.sfd);
                if is_s {
                    pm.cur = Some(Cur { data: Vec::new(), frags: Vec::new(), line_free0: pm.line_free });
                }
                if let Some(c) = pm.cur.as_mut() {
                    if is_c || is_s {
                        c.frags.push((f.t_first, f.t_end));
                        let n = f.body.len();
                        if n >= 4 {
                            c.data.extend_from_slice(&f.body[..n - 4]);
                            let mut all = c.data.clone();
                            all.extend_from_slice(&f.body[n - 4..]);
                            if eth::crc::fcs_ok(&all) {
                                complete = Some((all, std::mem::take(&mut c.frags), c.line_free0));
                            }
                        }
                    }
                }
                if complete.is_some() {
                    pm.cur = None;
                }
                pm.line_free = f.t_end + gap;
            }
        }
        if let Some((all, frags, lf0)) = complete {
            self.frames += 1;
            let wf = WireFrame { t_first: frags[0].0, t_sfd: frags[0].0 + 7 * 800, t_ts: frags[0].0 + 8 * 800, t_end: frags.last().unwrap().1, pre: vec![0x55; 7], sfd: 0xD5, body: all.clone(), err: false };
            self.mac.frame(&wf, Dir::Tx);
            if let Some((id, prio, _)) = sched::identify(&all) {
                let avail = self.enq_t.get(&id).copied().unwrap_or(0);
                self.pm.as_mut().unwrap().pre.frame(&TxFrame { prio, express: false, fragments: frags, available: avail, line_free: lf0, express_busy_until: 0 });
            } else {
                self.why.push(format!("a preemptable frame of {} octets without the scenario's tag", all.len()));
            }
            self.compare_octets(&all);
        }
        let _ = io;
    }

    fn report_all(&mut self, io: &mut Io<'_>) {
        report_new_eth(io, &mut self.rep, &self.xg.log, &mut self.printed[0]);
        report_new_eth(io, &mut self.rep, &self.mac.log, &mut self.printed[1]);
        report_new(io, &mut self.rep, &self.pins, &mut self.printed[2]);
        report_new(io, &mut self.rep, &self.br.egress.logs.gcl, &mut self.printed[3]);
        report_new(io, &mut self.rep, &self.br.egress.logs.sel, &mut self.printed[4]);
        report_new(io, &mut self.rep, &self.br.egress.logs.cbs, &mut self.printed[5]);
        report_new(io, &mut self.rep, &self.br.ingress.log, &mut self.printed[6]);
        report_new(io, &mut self.rep, &self.br.log, &mut self.printed[7]);
        if let Some(tk) = &self.talker {
            report_new(io, &mut self.rep, &tk.log, &mut self.printed[8]);
        }
        if let Some(pm) = &self.pm {
            report_new(io, &mut self.rep, &pm.pre.log, &mut self.printed[9]);
            report_new_eth(io, &mut self.rep, &pm.merge.log, &mut self.printed[10]);
        }
    }

    fn conclude(&mut self, io: &mut Io<'_>, t: u64) {
        if let Some(pm) = self.pm.as_mut() {
            let (h, r) = (pm.hold_at.clone(), pm.rel_at.clone());
            pm.pre.requests(&h, &r);
            if pm.cur.is_some() || pm.merge.pending() {
                self.why.push("a preemptable frame was never completed".into());
            }
        } else {
            let ccerr = if self.scn.cycle_ns > 0 { Some(self.last_ccerr) } else { None };
            self.br.egress.finish(t, Some(self.last_ovr), ccerr);
        }
        // the counters of the stream filters (TSN-F8) are judged when every decision agreed: a decision that differs has already been attributed to its own rule
        if self.psfp_mode && self.br.ingress.log.is_empty() {
            for fi in 0..self.scn.sfilters.len().min(6) {
                if let [Some(a), Some(b), Some(c), Some(d), Some(e), Some(f)] = self.rxc[fi] {
                    self.br.ingress.counters(t, fi, [a, b, c, d, e, f]);
                }
            }
        }
        self.drain(io);
        let mut why = std::mem::take(&mut self.why);
        if self.x_cols > 0 {
            why.push(format!("{} columns with X / Z on the pins", self.x_cols));
        }
        if self.frames as usize != self.expected {
            why.push(format!("{} frames were transmitted, the scenario queues {} that are not discarded", self.frames, self.expected));
        }
        let counters = format!(
            "scenario={} seed={} frames={} enq={} expected={} gate_obs={} overruns={} cols={} psfp_frames={} tk_frames={} rules=[{}]",
            self.scn.name,
            self.seed,
            self.frames,
            self.enq_seen,
            self.expected,
            self.br.egress.gate_obs,
            self.br.egress.overruns,
            self.cols,
            self.br.ingress.frames,
            self.talker.as_ref().map_or(0, |_| self.enq_seen),
            self.rep.counts()
        );
        let name = self.rep.name.clone();
        let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
        finish(io, "TSN", &name, res);
    }
}
