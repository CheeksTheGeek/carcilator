// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The scenarios of the end-to-end runs (`tools/tsn/sched.txt`, the single source shared with the SystemVerilog reference): the gate control list, the credit-based shaper classes,
//! `queueMaxSDU` and the frames queued, and the frame builder both sides use. The Carcilator monitor judges the pins against a [`PortCfg`] built from here.

use crate::cbs::CbsPortCfg;
use crate::gcl::{GateList, GateMachine, GateOp};
use crate::port::PortCfg;
use eth::frame::{Frame, Tag};
use periph::Ps;

const TEXT: &str = include_str!("../../../tools/tsn/sched.txt");

/// One column = 8 octets at 10 Gb/s = the 156.25 MHz XGMII clock.
pub const COL_PS: Ps = 6400;

/// Columns before a scenario starts (the reset is over long before): base time and enqueue columns are relative to it.
pub const ORIGIN_COLS: u64 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Enq {
    pub col: u64,
    pub prio: u8,
    pub len: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Scenario {
    pub name: String,
    pub cycle_ns: u64,
    pub ops: Vec<(u8, u64)>,
    pub sdu: [u32; 8],
    pub cbs: [Option<u64>; 8],
    pub enq: Vec<Enq>,
    pub cool: u64,
}

/// The columns by which `seed` shifts a scenario (5 columns = 32 ns each, so that base times stay whole nanoseconds).
pub fn shift_cols(seed: usize) -> u64 {
    5 * (seed as u64 % 7)
}

/// The scenario number `n` of the file (the index the SystemVerilog `SCN` parameter carries).
pub fn load_index(n: usize) -> Scenario {
    load_all().swap_remove(n)
}

pub fn load(name: &str) -> Scenario {
    load_all().into_iter().find(|s| s.name == name).unwrap_or_else(|| panic!("tsn sched.txt: no scenario [{name}]"))
}

fn load_all() -> Vec<Scenario> {
    let mut cur: Option<Scenario> = None;
    let mut all: Vec<Scenario> = Vec::new();
    for line in TEXT.lines() {
        let l = line.split('#').next().unwrap().trim();
        if l.is_empty() {
            continue;
        }
        if let Some(n) = l.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
            all.extend(cur.take());
            cur = Some(Scenario { name: n.to_string(), cool: 100, ..Default::default() });
            continue;
        }
        let s = cur.as_mut().expect("directive before the first [scenario]");
        let w: Vec<&str> = l.split_whitespace().collect();
        let num = |x: &str| -> u64 { if let Some(h) = x.strip_prefix("0x") { u64::from_str_radix(h, 16).unwrap() } else { x.parse().unwrap() } };
        match w[0] {
            "cycle_ns" => s.cycle_ns = num(w[1]),
            "op" => s.ops.push((num(w[1]) as u8, num(w[2]))),
            "sdu" => s.sdu[num(w[1]) as usize] = num(w[2]) as u32,
            "cbs" => s.cbs[num(w[1]) as usize] = Some(num(w[2])),
            "enq" => s.enq.push(Enq { col: num(w[1]), prio: num(w[2]) as u8, len: num(w[3]) as u32 }),
            "cool" => s.cool = num(w[1]),
            x => panic!("tsn sched.txt: unknown directive {x}"),
        }
    }
    all.extend(cur.take());
    all
}

impl Scenario {
    /// The port configuration of the scenario, shifted by `seed`. The selection latency is two columns (defined here: the reference starts a frame in the column of its
    /// availability and the line is judged to the octet, so a frame may be one column late).
    pub fn port_cfg(&self, seed: usize) -> PortCfg {
        let mut c = PortCfg::xgmii();
        c.max_sdu = self.sdu;
        c.cbs = CbsPortCfg { rate_bps: 10_000_000_000, idle: self.cbs, max_frame_bits: [0; 8], max_interf_bits: [0; 8], delta_pct: [0, 0, 0, 0, 0, 0, 0, 75], lock: [false; 8], send_slope: [None; 8] };
        if self.cycle_ns > 0 {
            let base = (ORIGIN_COLS + shift_cols(seed)) * COL_PS;
            let l = GateList::new(base, self.cycle_ns * 1000, self.ops.iter().map(|&(s, n)| GateOp::set(s, n)).collect());
            c.gates = GateMachine::enable(0, l);
        }
        c.lat = 2 * COL_PS;
        c
    }

    /// The frames, as `(id, column, prio, len)` with the seed shift applied; ids start at 1.
    pub fn frames(&self, seed: usize) -> Vec<(u32, u64, u8, u32)> {
        self.enq.iter().enumerate().map(|(i, e)| (i as u32 + 1, e.col + ORIGIN_COLS + shift_cols(seed), e.prio, e.len)).collect()
    }
}

/// The octets of frame `id` (DA .. FCS, `len` octets): VLAN C-tag with PCP = `prio`, EtherType 0x88B5, the payload starts with the id and priority and continues with a pattern of
/// the seed, padded to `len`.
pub fn frame_octets(seed: usize, id: u32, prio: u8, len: u32) -> Vec<u8> {
    let payload_len = len as usize - 22;
    let mut p = Vec::with_capacity(payload_len);
    p.push((id >> 8) as u8);
    p.push(id as u8);
    p.push(prio);
    for j in 3..payload_len {
        p.push((id as usize * 31 + j * 7 + seed * 13) as u8);
    }
    let mut f = Frame::new([2, 0, 0, 0, 0, 0x0B], [2, 0, 0, 0, 0, 0x0A], 0x88B5, p);
    f.tags.push(Tag::c(prio, 1 + (id % 100) as u16));
    f.octets()
}

/// The identification of a received frame: (id, prio, len) from its octets (DA .. FCS).
pub fn identify(o: &[u8]) -> Option<(u32, u8, u32)> {
    if o.len() < 64 || o[12] != 0x81 || o[13] != 0x00 {
        return None;
    }
    let prio = o[14] >> 5;
    let id = u32::from(o[18]) << 8 | u32::from(o[19]);
    Some((id, prio, o.len() as u32))
}
