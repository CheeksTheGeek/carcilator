// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Packing of the model outputs into 64-bit foreign output words (value / unknown planes side by side) and back; the SV shell
//! (tools/ddr5mod/gen_shell.py, rtl/ddr5mod_ref) applies the output delay to the words and turns unknown bits into `x`.

use ddr5::Bits;
use ddr5mod::db::DbOut;
use ddr5mod::rcd::{ChOut, RcdOut};

fn b(v: Bits, w: u32) -> (u64, u64) {
    let m = (1u64 << w) - 1;
    (u64::from(v.val) & m, u64::from(v.unk) & m)
}

/// po0 / po1: per channel {qcaB unk(14), qcaB val(14), qcaA unk(14), qcaA val(14)}; po2: qcs, flags, delay.
pub fn pack_rcd(o: &RcdOut) -> [u64; 3] {
    let mut w = [0u64; 3];
    for c in 0..2 {
        let (av, au) = b(o.ch[c].qca[0], 14);
        let (bv, bu) = b(o.ch[c].qca[1], 14);
        w[c] = av | au << 14 | bv << 28 | bu << 42;
        let mut q = 0u64;
        for k in 0..2 {
            let (v, u) = b(o.ch[c].qcs[k], 2);
            q |= (v | u << 2) << (4 * k);
        }
        w[2] |= q << (8 * c);
        w[2] |= u64::from(o.ch[c].qrst_n) << (16 + c);
        w[2] |= u64::from(o.ch[c].hiz) << (18 + c);
        w[2] |= u64::from(o.ch[c].qlb) << (20 + c);
    }
    w[2] |= u64::from(o.alert_low) << 22;
    w[2] |= u64::from(o.qck_on) << 23;
    w[2] |= (o.dly_ps as u64 & 0xffff_ffff) << 24;
    w
}

pub fn unpack_rcd(w: &[u64; 3]) -> RcdOut {
    let g = |x: u64, lo: u32, n: u32| (x >> lo) & ((1u64 << n) - 1);
    let mut ch = [ChOut { qca: [Bits::known(0x3fff); 2], qcs: [Bits::known(3); 2], qrst_n: false, hiz: false, qlb: false }; 2];
    for (c, o) in ch.iter_mut().enumerate() {
        o.qca[0] = Bits::new(g(w[c], 0, 14) as u32, g(w[c], 14, 14) as u32);
        o.qca[1] = Bits::new(g(w[c], 28, 14) as u32, g(w[c], 42, 14) as u32);
        for k in 0..2 {
            let q = g(w[2], 8 * c as u32 + 4 * k as u32, 4);
            o.qcs[k] = Bits::new((q & 3) as u32, (q >> 2) as u32);
        }
        o.qrst_n = g(w[2], 16 + c as u32, 1) == 1;
        o.hiz = g(w[2], 18 + c as u32, 1) == 1;
        o.qlb = g(w[2], 20 + c as u32, 1) == 1;
    }
    RcdOut { ch, alert_low: g(w[2], 22, 1) == 1, qck_on: g(w[2], 23, 1) == 1, dly_ps: g(w[2], 24, 32) as i64 }
}

/// DB: w0 = {dram_oe 2, host_oe 2, nt, pd, fb valid, fb, frac_wr0 16, frac_wr1 16, frac_rd0 16}, w1 = {frac_rd1 16, dly 32}.
pub fn pack_db(o: &DbOut) -> [u64; 2] {
    let w0 = u64::from(o.dram_oe[0])
        | u64::from(o.dram_oe[1]) << 1
        | u64::from(o.host_oe[0]) << 2
        | u64::from(o.host_oe[1]) << 3
        | u64::from(o.nt_term) << 4
        | u64::from(o.pd) << 5
        | u64::from(o.dq_fb.is_some()) << 6
        | u64::from(o.dq_fb == Some(true)) << 7
        | (o.frac_wr_ps[0] as u64 & 0xffff) << 8
        | (o.frac_wr_ps[1] as u64 & 0xffff) << 24
        | (o.frac_rd_ps[0] as u64 & 0xffff) << 40;
    let w1 = (o.frac_rd_ps[1] as u64 & 0xffff) | (o.dly_rd_ps as u64 & 0xffff_ffff) << 16;
    [w0, w1]
}

pub fn unpack_db(w: &[u64; 2]) -> DbOut {
    let g = |x: u64, lo: u32, n: u32| (x >> lo) & ((1u64 << n) - 1);
    DbOut {
        dram_oe: [g(w[0], 0, 1) == 1, g(w[0], 1, 1) == 1],
        host_oe: [g(w[0], 2, 1) == 1, g(w[0], 3, 1) == 1],
        nt_term: g(w[0], 4, 1) == 1,
        pd: g(w[0], 5, 1) == 1,
        dq_fb: if g(w[0], 6, 1) == 1 { Some(g(w[0], 7, 1) == 1) } else { None },
        frac_wr_ps: [g(w[0], 8, 16) as i64, g(w[0], 24, 16) as i64],
        frac_rd_ps: [g(w[0], 40, 16) as i64, g(w[1], 0, 16) as i64],
        dly_rd_ps: g(w[1], 16, 32) as i64,
    }
}
