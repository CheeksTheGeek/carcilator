// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A software model of the hardware macros of `rtl/scemi/scemi_macros.sv`: it calls the [`Infra`] entry points in the same order
//! and with the same values the SystemVerilog instances do (samples, evaluation, host service, plan, drive), so the checkers and the
//! software API can be exercised without a simulator. The signals the transactor and the DUT drive are set by the test in [`Io`].

use super::clock::Care;
use super::infra::Infra;
use std::sync::Arc;

/// Per edge: what the transactor drives and what it saw move.
#[derive(Clone, Debug, Default)]
pub struct Io {
    /// `ReceiveReady` of each input port.
    pub in_rr: Vec<bool>,
    /// `TransmitReady` of each output port, and its message.
    pub out_tr: Vec<bool>,
    pub out_data: Vec<Vec<u32>>,
    /// `ReadyForCclock` / `ReadyForCclockNegEdge` of each control.
    pub ready: Vec<(bool, bool)>,
    /// Message that moved into the transactor at this edge, per input port.
    pub in_got: Vec<Option<Vec<u32>>>,
    /// Did the output message move at this edge?
    pub out_moved: Vec<bool>,
    /// `CclockEnabled` / `CclockNegEdgeEnabled` each control saw at this edge, and Ureset.
    pub en: Vec<(bool, bool)>,
    pub ureset: bool,
    pub creset: bool,
    pub edge: u64,
}

/// The hardware model.
pub struct Hw {
    pub infra: Arc<Infra>,
    pub period_ps: u64,
    pub e: u64,
    ports: (usize, usize, usize, usize),
    pub io: Io,
    /// Report the physical edges of the cclocks (what the monitor checks); tests turn it off to fake a fault.
    pub report_edges: bool,
    /// An extra time (ps) added to every reported rising cclock edge (a clock edge off the uclock edge).
    pub edge_skew_ps: u64,
}

impl Hw {
    pub fn new(infra: &Arc<Infra>, period_ps: u64) -> Hw {
        let ports = infra.counts();
        let io = Io {
            in_rr: vec![false; ports.0],
            out_tr: vec![false; ports.1],
            out_data: vec![Vec::new(); ports.1],
            ready: vec![(true, true); ports.3],
            in_got: vec![None; ports.0],
            out_moved: vec![false; ports.1],
            en: vec![(false, false); ports.3],
            ureset: true,
            creset: false,
            edge: 0,
        };
        Hw { infra: Arc::clone(infra), period_ps, e: 0, ports, io, report_edges: true, edge_skew_ps: 0 }
    }
    /// Time of uclock rising edge `e`.
    pub fn time_of(&self, e: u64) -> u64 {
        self.period_ps / 2 + e * self.period_ps
    }
    /// Run one uclock edge: sample, evaluate, run `service` (the host side), plan the next edge. `tx` is called after the
    /// samples and may set the signals the transactor drives for the *following* edge (it sees what moved in [`Io`]).
    pub fn edge(&mut self, tx: &mut dyn FnMut(&mut Io), service: &mut dyn FnMut()) {
        let e = self.e;
        let t = self.time_of(e);
        let (ni, no, nc, nl) = self.ports;
        let infra = Arc::clone(&self.infra);
        self.io.edge = e;
        // samples: the values the hardware drove half a cycle ago and the transactor's current outputs
        for i in 0..ni {
            let (tr, data) = infra.drive_in(i);
            infra.sample_in(i, self.io.in_rr[i], tr, &data);
            self.io.in_got[i] = if tr && self.io.in_rr[i] { Some(data) } else { None };
        }
        for i in 0..no {
            let rr = infra.drive_out(i);
            infra.sample_out(i, self.io.out_tr[i], rr, &self.io.out_data[i]);
            self.io.out_moved[i] = self.io.out_tr[i] && rr;
        }
        for c in 0..nl {
            let (ureset, ep, en) = infra.drive_ctl(c);
            self.io.en[c] = (ep, en);
            self.io.ureset = ureset;
            infra.sample_ctl(c, self.io.ready[c], (ep, en), ureset);
        }
        let specs = infra.clock_specs();
        for (k, spec) in specs.iter().enumerate().take(nc) {
            let d = infra.drive_clock(k);
            self.io.creset = d.creset;
            infra.sample_clock(k, d.creset);
            if self.report_edges {
                let care = spec.care();
                if d.en_pos && care != Care::NegOnly {
                    infra.clock_edge(k, t + self.edge_skew_ps, true);
                }
                if d.en_neg && care != Care::PosOnly {
                    infra.clock_edge(k, t + self.edge_skew_ps, false);
                }
            }
        }
        infra.process(e, t);
        service();
        infra.plan_next(e);
        // what the transactor drives next
        tx(&mut self.io);
        self.e += 1;
    }
    /// Run `n` edges with the same transactor and service.
    pub fn run(&mut self, n: u64, tx: &mut dyn FnMut(&mut Io), service: &mut dyn FnMut()) {
        for _ in 0..n {
            self.edge(tx, service);
        }
    }
}
