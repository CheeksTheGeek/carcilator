// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DFI ports of the foreign modules: the SystemVerilog port bundles (rtl/ddr4_mig/ddr4_dfi.svh, ratio 1:4, nine byte lanes)
//! to and from `ddr4_dfi::CtlCycle` / `PhyCycle`. Data bus layout: phase `p`, (beat, lane) index `i = beat*9 + lane`, byte `i`
//! of phase `p` at bits `[8*(18p+i) +: 8]`; the mask has bit `18p + i`. With `RANKS` ranks `dfi_cs_n`, `dfi_odt`, `dfi_wrdata_cs_n` and
//! `dfi_rddata_cs_n` are `4 * RANKS` bits wide, bit `p * RANKS + r` (phase-major, [verify] against the DFI specification); `dfi_cke`
//! stays one bit per phase (CKE is shared by the ranks of the model).

use carcilator_rt::foreign::{Init, Io};
use ddr4_dfi::dfi::{CtlCycle, Data, MAX_PH, PhaseCtl, PhyCycle};

const P: usize = MAX_PH;

pub const C2P: [&str; 27] = [
    "dfi_address",
    "dfi_bank",
    "dfi_bg",
    "dfi_act_n",
    "dfi_cs_n",
    "dfi_cke",
    "dfi_odt",
    "dfi_reset_n",
    "dfi_cid",
    "dfi_parity_in",
    "dfi_dram_clk_disable",
    "dfi_wrdata_en",
    "dfi_wrdata_cs_n",
    "dfi_wrdata",
    "dfi_wrdata_mask",
    "dfi_rddata_en",
    "dfi_rddata_cs_n",
    "dfi_init_start",
    "dfi_ctrlupd_req",
    "dfi_phyupd_ack",
    "dfi_lp_ctrl_req",
    "dfi_lp_data_req",
    "dfi_lp_wakeup",
    "dfi_wrlvl_en",
    "dfi_wrlvl_strobe",
    "dfi_rdlvl_en",
    "dfi_rdlvl_gate_en",
];

pub const P2C: [&str; 10] = [
    "dfi_rddata",
    "dfi_rddata_valid",
    "dfi_alert_n",
    "dfi_init_complete",
    "dfi_ctrlupd_ack",
    "dfi_phyupd_req",
    "dfi_phyupd_type",
    "dfi_lp_ack",
    "dfi_wrlvl_resp",
    "dfi_rdlvl_resp",
];

/// Port indices of the DFI bundles of one foreign instance.
#[derive(Clone, Copy)]
pub struct Idx {
    c2p: [usize; 27],
    p2c: [usize; 10],
    err: usize,
    /// Ranks of the bundle's per-rank signals.
    nr: usize,
}

impl Idx {
    pub fn inputs(init: &Init<'_>, c2p: bool) -> Idx {
        let f = |n: &str| init.input_index(n).unwrap_or_else(|| panic!("{}: no input `{n}`", init.instance));
        let mut i = Idx { c2p: [0; 27], p2c: [0; 10], err: 0, nr: init.param_int("RANKS").unwrap_or(1) as usize };
        if c2p {
            for (k, n) in C2P.iter().enumerate() {
                i.c2p[k] = f(n);
            }
        } else {
            for (k, n) in P2C.iter().enumerate() {
                i.p2c[k] = f(n);
            }
            i.err = f("dfi_err");
        }
        i
    }
    pub fn outputs(init: &Init<'_>, c2p: bool) -> Idx {
        let f = |n: &str| init.output_index(n).unwrap_or_else(|| panic!("{}: no output `{n}`", init.instance));
        let mut i = Idx { c2p: [0; 27], p2c: [0; 10], err: 0, nr: init.param_int("RANKS").unwrap_or(1) as usize };
        if c2p {
            for (k, n) in C2P.iter().enumerate() {
                i.c2p[k] = f(n);
            }
        } else {
            for (k, n) in P2C.iter().enumerate() {
                i.p2c[k] = f(n);
            }
            i.err = f("dfi_err");
        }
        i
    }
}

fn get(io: &Io<'_>, port: usize, off: usize, n: usize) -> (u64, u64) {
    let b = io.input(port);
    let (v, u) = (b.val_plane(), b.unk_plane());
    let mut rv = 0u64;
    let mut ru = 0u64;
    for k in 0..n {
        let bit = off + k;
        let (w, s) = (bit / 64, bit % 64);
        rv |= ((v.get(w).copied().unwrap_or(0) >> s) & 1) << k;
        ru |= ((u.get(w).copied().unwrap_or(0) >> s) & 1) << k;
    }
    (rv & !ru, ru)
}

fn put(v: &mut [u64], off: usize, n: usize, x: u64) {
    for k in 0..n {
        let bit = off + k;
        v[bit / 64] |= ((x >> k) & 1) << (bit % 64);
    }
}

/// Read the controller-to-PHY bundle of one cycle.
pub fn read_ctl(io: &Io<'_>, ix: &Idx) -> CtlCycle {
    let g = |k: usize, off: usize, n: usize| get(io, ix.c2p[k], off, n).0;
    let nr = ix.nr;
    let full = ((1u32 << nr) - 1) as u8;
    let mut c = CtlCycle::idle(true, true);
    for p in 0..P {
        let ph: &mut PhaseCtl = &mut c.ph[p];
        ph.cmd.address = g(0, 18 * p, 18) as u32;
        ph.cmd.ba = g(1, 2 * p, 2) as u8;
        ph.cmd.bg = g(2, 2 * p, 2) as u8;
        ph.cmd.act_n = g(3, p, 1) == 1;
        ph.cmd.cs = !(g(4, p * nr, nr) as u8) & full;
        ph.cmd.cke = g(5, p, 1) == 1;
        ph.cmd.odt = g(6, p * nr, nr) as u8;
        ph.cmd.reset_n = g(7, p, 1) == 1;
        ph.cmd.cid = g(8, 3 * p, 3) as u8;
        ph.cmd.parity = g(9, p, 1) == 1;
        ph.dram_clk_disable = g(10, p, 1) == 1;
        ph.wrdata_en = g(11, p, 1) == 1;
        ph.wrdata_cs = !(g(12, p * nr, nr) as u8) & full;
        ph.wrdata_mask = g(14, 18 * p, 18) as u32;
        ph.rddata_en = g(15, p, 1) == 1;
        ph.rddata_cs = !(g(16, p * nr, nr) as u8) & full;
        for i in 0..18 {
            let (v, x) = get(io, ix.c2p[13], 8 * (18 * p + i), 8);
            ph.wrdata.v[i] = v as u8;
            ph.wrdata.x[i] = x as u8;
        }
    }
    // an unknown bit on a control signal is never read as 0: the phase is deselected and the cycle flagged (DFI-X-1)
    let mut unk = false;
    for p in 0..P {
        let mut u = 0u64;
        for (k, w) in [(0usize, 18usize), (1, 2), (2, 2), (8, 3), (14, 18)] {
            u |= get(io, ix.c2p[k], w * p, w).1;
        }
        for k in [3usize, 5, 7, 9, 10, 11, 15] {
            u |= get(io, ix.c2p[k], p, 1).1;
        }
        for k in [4usize, 6, 12, 16] {
            u |= get(io, ix.c2p[k], p * nr, nr).1;
        }
        if u != 0 {
            unk = true;
            c.ph[p].cmd.cs = 0;
            c.ph[p].wrdata_en = false;
            c.ph[p].rddata_en = false;
        }
    }
    for k in 17..=26usize {
        unk |= get(io, ix.c2p[k], 0, if k == 22 { 4 } else { 1 }).1 != 0;
    }
    c.ctl_unknown = unk;
    c.init_start = g(17, 0, 1) == 1;
    c.ctrlupd_req = g(18, 0, 1) == 1;
    c.phyupd_ack = g(19, 0, 1) == 1;
    c.lp_ctrl_req = g(20, 0, 1) == 1;
    c.lp_data_req = g(21, 0, 1) == 1;
    c.lp_wakeup = g(22, 0, 4) as u8;
    c.wrlvl_en = g(23, 0, 1) == 1;
    c.wrlvl_strobe = g(24, 0, 1) == 1;
    c.rdlvl_en = g(25, 0, 1) == 1;
    c.rdlvl_gate_en = g(26, 0, 1) == 1;
    c
}

fn set_bits(io: &mut Io<'_>, port: usize, limbs: usize, f: impl FnOnce(&mut [u64], &mut [u64])) {
    let mut v = vec![0u64; limbs];
    let mut u = vec![0u64; limbs];
    f(&mut v, &mut u);
    io.set_output_planes(port, &v, &u);
}

/// Drive the controller-to-PHY bundle.
pub fn write_ctl(io: &mut Io<'_>, ix: &Idx, c: &CtlCycle) {
    set_bits(io, ix.c2p[0], 2, |v, _| (0..P).for_each(|p| put(v, 18 * p, 18, c.ph[p].cmd.address as u64)));
    set_bits(io, ix.c2p[1], 1, |v, _| (0..P).for_each(|p| put(v, 2 * p, 2, c.ph[p].cmd.ba as u64)));
    set_bits(io, ix.c2p[2], 1, |v, _| (0..P).for_each(|p| put(v, 2 * p, 2, c.ph[p].cmd.bg as u64)));
    let one = |io: &mut Io<'_>, k: usize, f: &dyn Fn(&PhaseCtl) -> bool| {
        let mut x = 0u64;
        for p in 0..P {
            x |= (f(&c.ph[p]) as u64) << p;
        }
        io.set_output(ix.c2p[k], x);
    };
    one(io, 3, &|p| p.cmd.act_n);
    let nr = ix.nr;
    let full = ((1u32 << nr) - 1) as u8;
    let ranks = |io: &mut Io<'_>, k: usize, inv: bool, f: &dyn Fn(&PhaseCtl) -> u8| {
        let mut x = 0u64;
        for p in 0..P {
            let m = if inv { !f(&c.ph[p]) & full } else { f(&c.ph[p]) & full };
            x |= (m as u64) << (p * nr);
        }
        io.set_output(ix.c2p[k], x);
    };
    ranks(io, 4, true, &|p| p.cmd.cs);
    one(io, 5, &|p| p.cmd.cke);
    ranks(io, 6, false, &|p| p.cmd.odt);
    one(io, 7, &|p| p.cmd.reset_n);
    set_bits(io, ix.c2p[8], 1, |v, _| (0..P).for_each(|p| put(v, 3 * p, 3, c.ph[p].cmd.cid as u64)));
    one(io, 9, &|p| p.cmd.parity);
    one(io, 10, &|p| p.dram_clk_disable);
    one(io, 11, &|p| p.wrdata_en);
    ranks(io, 12, true, &|p| p.wrdata_cs);
    set_bits(io, ix.c2p[13], 9, |v, u| {
        for p in 0..P {
            for i in 0..18 {
                put(v, 8 * (18 * p + i), 8, c.ph[p].wrdata.v[i] as u64);
                put(u, 8 * (18 * p + i), 8, c.ph[p].wrdata.x[i] as u64);
            }
        }
    });
    set_bits(io, ix.c2p[14], 2, |v, _| (0..P).for_each(|p| put(v, 18 * p, 18, c.ph[p].wrdata_mask as u64)));
    one(io, 15, &|p| p.rddata_en);
    ranks(io, 16, true, &|p| p.rddata_cs);
    io.set_output(ix.c2p[17], c.init_start as u64);
    io.set_output(ix.c2p[18], c.ctrlupd_req as u64);
    io.set_output(ix.c2p[19], c.phyupd_ack as u64);
    io.set_output(ix.c2p[20], c.lp_ctrl_req as u64);
    io.set_output(ix.c2p[21], c.lp_data_req as u64);
    io.set_output(ix.c2p[22], c.lp_wakeup as u64);
    io.set_output(ix.c2p[23], c.wrlvl_en as u64);
    io.set_output(ix.c2p[24], c.wrlvl_strobe as u64);
    io.set_output(ix.c2p[25], c.rdlvl_en as u64);
    io.set_output(ix.c2p[26], c.rdlvl_gate_en as u64);
}

/// Read the PHY-to-controller bundle.
pub fn read_rsp(io: &Io<'_>, ix: &Idx) -> PhyCycle {
    let g = |k: usize, off: usize, n: usize| get(io, ix.p2c[k], off, n).0;
    let mut r = PhyCycle::default();
    for p in 0..P {
        r.ph[p].rddata_valid = g(1, p, 1) == 1;
        r.ph[p].alert_n = g(2, p, 1) == 1;
        let mut d = Data::default();
        for i in 0..18 {
            let (v, x) = get(io, ix.p2c[0], 8 * (18 * p + i), 8);
            d.v[i] = v as u8;
            d.x[i] = x as u8;
        }
        r.ph[p].rddata = d;
    }
    r.init_complete = g(3, 0, 1) == 1;
    r.ctrlupd_ack = g(4, 0, 1) == 1;
    r.phyupd_req = g(5, 0, 1) == 1;
    r.phyupd_type = g(6, 0, 2) as u8;
    r.lp_ack = g(7, 0, 1) == 1;
    r.wrlvl_resp = g(8, 0, 9) as u16;
    r.rdlvl_resp = g(9, 0, 9) as u16;
    r.err = get(io, ix.err, 0, 1).0 == 1;
    r
}

/// Drive the PHY-to-controller bundle.
pub fn write_rsp(io: &mut Io<'_>, ix: &Idx, r: &PhyCycle) {
    set_bits(io, ix.p2c[0], 9, |v, u| {
        for p in 0..P {
            for i in 0..18 {
                put(v, 8 * (18 * p + i), 8, r.ph[p].rddata.v[i] as u64);
                put(u, 8 * (18 * p + i), 8, r.ph[p].rddata.x[i] as u64);
            }
        }
    });
    let mut valid = 0u64;
    let mut alert = 0u64;
    for p in 0..P {
        valid |= (r.ph[p].rddata_valid as u64) << p;
        alert |= (r.ph[p].alert_n as u64) << p;
    }
    io.set_output(ix.p2c[1], valid);
    io.set_output(ix.p2c[2], alert);
    io.set_output(ix.p2c[3], r.init_complete as u64);
    io.set_output(ix.p2c[4], r.ctrlupd_ack as u64);
    io.set_output(ix.p2c[5], r.phyupd_req as u64);
    io.set_output(ix.p2c[6], r.phyupd_type as u64);
    io.set_output(ix.p2c[7], r.lp_ack as u64);
    io.set_output(ix.p2c[8], r.wrlvl_resp as u64);
    io.set_output(ix.p2c[9], r.rdlvl_resp as u64);
    io.set_output(ix.err, r.err as u64);
}

/// Read a wide input as `n` bytes (value with unknown bits cleared).
pub fn bytes(io: &Io<'_>, port: usize, n: usize) -> Vec<u8> {
    (0..n).map(|i| get(io, port, 8 * i, 8).0 as u8).collect()
}

/// Read up to 64 bits of an input.
pub fn word(io: &Io<'_>, port: usize, n: usize) -> u64 {
    get(io, port, 0, n).0
}

/// Read a wide input as bytes and their unknown bits.
pub fn bytes_x(io: &Io<'_>, port: usize, n: usize) -> (Vec<u8>, Vec<u8>) {
    let mut v = Vec::with_capacity(n);
    let mut x = Vec::with_capacity(n);
    for i in 0..n {
        let (a, b) = get(io, port, 8 * i, 8);
        v.push(a as u8);
        x.push(b as u8);
    }
    (v, x)
}

/// Is any bit of the port unknown?
pub fn has_x(io: &Io<'_>, port: usize) -> bool {
    io.input_has_x(port)
}

/// Set a wide output from bytes and their unknown bits.
pub fn set_bytes_x(io: &mut Io<'_>, port: usize, data: &[u8], x: &[u8]) {
    let limbs = data.len().div_ceil(8).max(1);
    set_bits(io, port, limbs, |v, u| {
        for (i, b) in data.iter().enumerate() {
            put(v, 8 * i, 8, *b as u64);
            put(u, 8 * i, 8, x[i] as u64);
        }
    });
}

/// Set a wide output from bytes.
pub fn set_bytes(io: &mut Io<'_>, port: usize, data: &[u8]) {
    let limbs = data.len().div_ceil(8).max(1);
    set_bits(io, port, limbs, |v, _| {
        for (i, b) in data.iter().enumerate() {
            put(v, 8 * i, 8, *b as u64);
        }
    });
}
