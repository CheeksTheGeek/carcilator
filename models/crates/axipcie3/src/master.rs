// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PCIe -> AXI direction of the bridge (PG194 v3.0 Table 54 and "Master Bridge Abnormal Conditions"): how a memory request TLP becomes
//! AXI bursts on the master port. Pure: used by the shell's engine and by `conformance`.

use crate::fault::{self, Fault};

/// One AXI burst of the master port: `beats[k]` = (data bytes, write strobe) of beat k for a write; reads carry no data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Burst {
    pub write: bool,
    pub addr: u64,
    pub len: u8,
    pub size: u8,
    pub burst: u8,
    pub beats: Vec<(Vec<u8>, u64)>,
    /// Read: (offset of the first wanted byte in the first beat, wanted bytes).
    pub want: (usize, usize),
}

/// The bursts for a request of `dc` DWs at AXI address `a0`, first / last byte enables, `payload` (writes) as DWs. `beat` = AXI data bytes.
/// "the size of the data burst on the Master AXI interface will always equal the width of the AXI data bus", a 1 DW request is one beat of size 2.
pub fn plan(a0: u64, write: bool, dc: usize, fbe: u8, lbe: u8, payload: &[u32], beat: usize) -> Vec<Burst> {
    let f = fault::current();
    let n = dc * 4;
    let en = |k: usize, b: usize| -> bool {
        let be = if k == 0 { fbe } else if k + 1 == dc { lbe } else { 0xf };
        be >> b & 1 != 0
    };
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < n {
        let a = a0 + pos as u64;
        let ob = (a % beat as u64) as usize;
        let single = dc == 1;
        let page = if f == Fault::Cross4k { usize::MAX } else { 4096 - (a % 4096) as usize };
        let take = if single { 4 } else { (256 * beat - ob).min(page).min(n - pos) };
        let nbeats = if single { 1 } else { (ob + take).div_ceil(beat) };
        let mut size = if single { 2 } else { beat.trailing_zeros() as u8 };
        if f == Fault::MstNarrow {
            size = size.saturating_sub(1);
        }
        let burst = if f == Fault::MstFixed { 0 } else { 1 };
        let mut beats = Vec::new();
        if write {
            for kb in 0..nbeats {
                let mut data = vec![0u8; beat];
                let mut strb = 0u64;
                for (lane, d) in data.iter_mut().enumerate() {
                    let idx = (kb * beat + lane) as isize - ob as isize;
                    if idx < 0 || idx as usize >= take {
                        continue;
                    }
                    let p = pos + idx as usize;
                    *d = payload[p / 4].to_le_bytes()[p % 4];
                    if en(p / 4, p % 4) {
                        strb |= 1 << lane;
                    }
                }
                if f == Fault::StrobeHole && nbeats > 2 && kb == 1 {
                    strb &= !1;
                }
                beats.push((data, strb));
            }
        }
        out.push(Burst { write, addr: a, len: (nbeats - 1) as u8, size, burst, beats, want: (ob, take) });
        pos += take;
    }
    out
}
