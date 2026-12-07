// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The scripts: random data traffic and the directed ECC / control port scenario (the same sequence runs in `rtl/versal_ddr4/tb_versal.sv`).

use crate::bench::{Op, Rng, Strb};

/// One operation or a short group of them (so that a script can list `fi(..)` among single operations).
trait Many {
    fn many(self) -> Vec<Op>;
}
impl Many for Op {
    fn many(self) -> Vec<Op> {
        vec![self]
    }
}
impl Many for [Op; 3] {
    fn many(self) -> Vec<Op> {
        self.to_vec()
    }
}
macro_rules! ops {
    ($($x:expr),* $(,)?) => {{
        let mut v: Vec<Op> = vec![];
        $( v.extend(Many::many($x)); )*
        v
    }};
}

/// Random data traffic (no fault injection): FIXED / INCR / WRAP / reserved bursts of 8 to 64 byte beats, full, windowed and holed strobes.
pub fn data_script(seed: u64, n: usize) -> Vec<Op> {
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut v = vec![];
    for k in 0..n {
        let burst = [0u8, 1, 1, 2, 3][(r.step() % 5) as usize];
        let size = 3 + (r.step() % 4) as u8;
        let len = if burst == 2 { [1u8, 3, 7][(r.step() % 3) as usize] } else { (r.step() % 6) as u8 };
        let mut addr = (r.step() % 200) * 64 + 0x10_0000;
        if burst == 1 {
            addr += r.step() % 64;
        } else {
            addr += (r.step() % (64 >> size)) << size;
        }
        if burst != 1 {
            addr = (addr >> size) << size;
        }
        if r.step().is_multiple_of(2) {
            let strb = if size == 6 { [Strb::Full, Strb::Window, Strb::Hole][(r.step() % 3) as usize] } else { [Strb::Window, Strb::Hole][(r.step() % 2) as usize] };
            v.push(Op::Wr { addr, len, size, burst, strb, seed: k as u32 + 1 });
        } else {
            v.push(Op::Rd { addr, len, size, burst });
        }
    }
    v
}

/// The directed ECC / control port scenario. `wrap_reads`: how many times the correctable word is read for the saturation of CE_CNT.
pub fn ecc_script(wrap_reads: usize) -> Vec<Op> {
    use Op::*;
    let settle = Idle(400);
    let w = |addr: u64, seed: u32| Wr { addr, len: 0, size: 6, burst: 1, strb: Strb::Full, seed };
    let r = |addr: u64| Rd { addr, len: 0, size: 6, burst: 1 };
    // programs FI_D[63:0] and FI_ECC in full, so that the pending injection is exactly (d, e) whatever an earlier injection left
    let fi = |d: u32, e: u32| [Lw { off: 0x300, v: d, skew: 0 }, Lw { off: 0x304, v: 0, skew: 0 }, Lw { off: 0x380, v: e, skew: 0 }];
    let mut v = ops![
        // reset values, reserved and write-only registers (Table 35), control port handshakes with skew in both orders
        Lr { off: 0x00 }, Lr { off: 0x04 }, Lr { off: 0x08 }, Lr { off: 0x0c }, Lr { off: 0x10 }, Lr { off: 0x300 }, Lr { off: 0x380 }, Lr { off: 0x1ff },
        Lw { off: 0x04, v: 3, skew: 4 }, Lr { off: 0x04 }, Lw { off: 0x04, v: 2, skew: -4 }, Lr { off: 0x04 }, Lw { off: 0x04, v: 0, skew: 0 }, Lr { off: 0x04 },
        // data: FIXED and the reserved burst type walk up the addresses (Table 32), WRAP, narrow beats, partial strobes
        Wr { addr: 0x0, len: 3, size: 6, burst: 0, strb: Strb::Full, seed: 11 },
        Wr { addr: 0x400, len: 1, size: 6, burst: 3, strb: Strb::Full, seed: 12 },
        Wr { addr: 0x805, len: 3, size: 3, burst: 1, strb: Strb::Window, seed: 13 },
        Wr { addr: 0x1040, len: 3, size: 6, burst: 2, strb: Strb::Full, seed: 14 },
        Wr { addr: 0x1800, len: 1, size: 6, burst: 1, strb: Strb::Hole, seed: 15 },
        Rd { addr: 0x0, len: 3, size: 6, burst: 1 }, Rd { addr: 0x0, len: 3, size: 6, burst: 0 },
        Rd { addr: 0x400, len: 1, size: 6, burst: 3 }, Rd { addr: 0x805, len: 3, size: 3, burst: 1 },
        Rd { addr: 0x1040, len: 3, size: 6, burst: 2 }, Rd { addr: 0x1800, len: 1, size: 6, burst: 1 },
        // a correctable error: one flipped data bit after the encoding; the read is corrected and OKAY, the registers log it
        fi(0x100, 0), w(0x2000, 21), r(0x2000), r(0x2000), settle,
        Lr { off: 0x00 }, Lr { off: 0x0c }, Lr { off: 0x1c0 }, Lr { off: 0x1c4 }, Lr { off: 0x100 }, Lr { off: 0x104 }, Lr { off: 0x180 },
        // a second one (a check bit): the first stays captured, the counter counts, a write of 0 to the status clears nothing
        fi(0, 8), w(0x2040, 22), r(0x2040), settle, Lw { off: 0x00, v: 0, skew: 0 },
        Lr { off: 0x00 }, Lr { off: 0x0c }, Lr { off: 0x1c0 }, Lr { off: 0x1c4 }, Lr { off: 0x180 }, Lw { off: 0x04, v: 2, skew: 0 }, Lr { off: 0x00 },
        // the interrupt follows status and enable; clearing the status re-arms the capture
        Lw { off: 0x04, v: 0, skew: 0 }, Lr { off: 0x00 },
        Lw { off: 0x00, v: 2, skew: 0 }, Lr { off: 0x00 },
        fi(0x2, 0), w(0x2080, 23), r(0x2080), settle, Lr { off: 0x00 }, Lr { off: 0x1c0 }, Lr { off: 0x1c4 }, Lr { off: 0x100 }, Lr { off: 0x0c },
        // an uncorrectable error: two flipped bits; SLVERR, data as read, status, capture of the first only
        fi(0x6, 0), w(0x3000, 31), r(0x3000), settle, Lr { off: 0x00 }, Lr { off: 0x2c0 }, Lr { off: 0x2c4 }, Lr { off: 0x200 }, Lr { off: 0x204 }, Lr { off: 0x280 },
        fi(1, 1), w(0x3040, 32), r(0x3040), settle, Lr { off: 0x2c0 }, Lr { off: 0x2c4 }, Lr { off: 0x00 },
        Lw { off: 0x00, v: 1, skew: 0 }, Lr { off: 0x00 },
        // a write after the injection is clean
        w(0x3080, 33), r(0x3080), settle, Lr { off: 0x00 }, Lr { off: 0x0c },
        // the read phase of a read-modify-write reports the error of the old word (no data returned), then the word is clean
        Lw { off: 0x00, v: 3, skew: 0 }, Lw { off: 0x0c, v: 0, skew: 0 }, Lr { off: 0x00 },
        fi(0x10, 0), w(0x4000, 41), Wr { addr: 0x4000, len: 0, size: 6, burst: 1, strb: Strb::Hole, seed: 42 }, settle, Lr { off: 0x00 }, Lr { off: 0x0c }, r(0x4000), settle, Lr { off: 0x0c },
        // ECC off: data as read from the DRAM, nothing recorded, FI_D not writable
        Lw { off: 0x00, v: 3, skew: 0 }, Lw { off: 0x0c, v: 0, skew: 0 },
        fi(0x20, 0), w(0x5000, 51), fi(0x30, 0), w(0x5040, 52),
        settle, Lw { off: 0x08, v: 0, skew: 0 }, Lr { off: 0x08 }, r(0x5000), r(0x5040), fi(0x40, 0), w(0x5080, 53), r(0x5080), settle,
        Lw { off: 0x08, v: 1, skew: 0 }, Lr { off: 0x08 }, Lr { off: 0x00 }, Lr { off: 0x0c },
        // many correctable reads of one word: CE_CNT saturates at 255 and does not wrap
        Lw { off: 0x00, v: 3, skew: 0 }, Lw { off: 0x0c, v: 0, skew: 0 }, fi(0x1, 0), w(0x6000, 61),
    ];
    for _ in 0..wrap_reads {
        v.push(r(0x6000));
    }
    v.extend([settle, Lr { off: 0x0c }, Lw { off: 0x0c, v: 0x7f, skew: 0 }, r(0x6000), settle, Lr { off: 0x0c }]);
    v
}
