// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The effect of an uncached access (Get, PutFullData, PutPartialData, ArithmeticData, LogicalData, Intent) on a byte store, shared by the
//! agents that execute accesses on behalf of somebody else: the coherent [`crate::hub::Hub`] (memory) and the caching client
//! ([`crate::cache::Cache`], a copy that received a forwarded access on channel B, TL 8.4).

use crate::master::{atomic, lane_addr};
use crate::types::*;

/// What executing an access did: the data of the response beats, the bytes it read (address, old value) and the bytes it wrote (address, new value).
#[derive(Clone, Debug, Default)]
pub struct Effect {
    /// per response beat: `data_bytes` of data (lanes the access does not use are 0)
    pub resp: Vec<Vec<u8>>,
    pub reads: Vec<(u64, u8)>,
    pub writes: Vec<(u64, u8)>,
}

/// Execute the request `beats` (one entry per beat of the message; the first carries opcode, param, size, address) against the byte store
/// `st` (absolute byte addresses: `st(a, None)` reads, `st(a, Some(v))` writes `v`).
pub fn execute(cfg: &TlCfg, beats: &[Beat], st: &mut dyn FnMut(u64, Option<u8>) -> u8) -> Effect {
    let first = &beats[0];
    let (addr, size) = (first.address, first.size);
    let w = cfg.data_bytes;
    let mut e = Effect::default();
    match first.opcode {
        A_PUT_FULL | A_PUT_PARTIAL => {
            for (i, b) in beats.iter().enumerate() {
                for l in 0..w {
                    if b.mask >> l & 1 != 0 {
                        let a = lane_addr(cfg, addr, size, i as u32, l);
                        st(a, Some(b.data[l]));
                        e.writes.push((a, b.data[l]));
                    }
                }
            }
        }
        A_GET => {
            for i in 0..cfg.beats(size, true) {
                let mut d = vec![0u8; w];
                for l in 0..w {
                    if first.mask >> l & 1 != 0 {
                        let a = lane_addr(cfg, addr, size, i, l);
                        d[l] = st(a, None);
                        e.reads.push((a, d[l]));
                    }
                }
                e.resp.push(d);
            }
        }
        A_ARITH | A_LOGIC => {
            let lane0 = (addr & (w as u64 - 1)) as usize;
            let n = 1usize << size;
            let old: Vec<u8> = (0..n).map(|k| st(lane_addr(cfg, addr, size, 0, lane0 + k), None)).collect();
            let new = atomic(first.opcode == A_ARITH, first.param, size, &old, &first.data[lane0..lane0 + n]);
            let mut d = vec![0u8; w];
            for k in 0..n {
                let a = lane_addr(cfg, addr, size, 0, lane0 + k);
                e.reads.push((a, old[k]));
                st(a, Some(new[k]));
                e.writes.push((a, new[k]));
                d[lane0 + k] = old[k];
            }
            e.resp.push(d);
        }
        _ => {}
    }
    e
}

/// The response opcode (channel D numbering, which channel C shares for AccessAck / AccessAckData / HintAck) of an access request opcode.
pub fn resp_opcode(req: u8) -> u8 {
    match req {
        A_PUT_FULL | A_PUT_PARTIAL => D_ACCESS_ACK,
        A_ARITH | A_LOGIC | A_GET => D_ACCESS_ACK_DATA,
        _ => D_HINT_ACK,
    }
}
