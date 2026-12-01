// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-LPDDR5 part E: the data copy functions' command rules (JESD209-5C §7.7.2.1 Tables 107 / 309, §7.7.3 Table 311, Table 361 note 2): CAS(DC0-3) needs MR21 OP[4]
//! (WDC enable) on a die that supports it, CAS(WRX) needs MR21 OP[6], WXSA / WXSB high needs MR21 OP[7] (steering), and the operands belong to the plain WRITE that follows.
//! The operands ride on the CAS(WS_WR) (Table 361 note 2: "CAS operands (DC0-3 or WRX) can be applied together").

use super::*;
use lpddr5::command::CasOps;

fn copy_bench(support: u8, mr21: u8) -> Bench {
    let mut c = cfg_for(Kind::L5, Width::X16, 1250);
    c.options.optional_functions = support;
    let mut b = Bench::with_cfg(c, Org::Bg, 4);
    go(&mut b);
    b.mrw(21, mr21);
    b.act(1, 5);
    b.idle(l(&b, "tRCD") + 2);
    b.clear();
    b
}

/// CAS(WS_WR) with the DC0-3 or WRX operands.
fn cas_ws_wr(b: &mut Bench, dc: u8, wrx: bool, sa: bool, sb: bool) {
    b.cmd(Cmd::Cas(CasOps { ws_wr: true, ws_rd: false, ws_fs: false, dc, wrx, wxsa: sa, wxsb_b3: sb }));
}

/// WR with 16 UIs of data (a write without data is X_data).
fn wr(b: &mut Bench) {
    let gc = b.gc;
    b.cmd(Cmd::Wr { bank: 1, c: 4, ap: false, bl32: false });
    let base = (gc + b.wl) * 2 * b.ckr as u64;
    for k in 0..16 {
        b.wdata.insert(base + k, (0x1234 + k as u16, 0, 0, 0));
    }
}

/// CAS(WS_WR | DC0, DC2) then WR on a die that supports write data copy; the bad variant has the function disabled (MR21 OP[4] = 0).
pub fn s_wdc_mode(bad: bool) -> Vec<Rule> {
    let mut b = copy_bench(0x8f, if bad { 0x00 } else { 0x10 });
    cas_ws_wr(&mut b, 0b0101, false, false, false);
    wr(&mut b);
    done(b)
}

/// CAS(WS_WR | WRX) with the write X function enabled (MR21 OP[6]); the bad variant has it disabled.
pub fn s_wrx_mode(bad: bool) -> Vec<Rule> {
    let mut b = copy_bench(0x8f, if bad { 0x00 } else { 0x40 });
    cas_ws_wr(&mut b, 0, true, true, false);
    wr(&mut b);
    done(b)
}

/// WXSA high on a die whose MR21 OP[7] = 0 ("data to be written is 0 only", no steering): the bad variant.
pub fn s_wrx_steer(bad: bool) -> Vec<Rule> {
    let mut b = copy_bench(0x0f, 0x40);
    cas_ws_wr(&mut b, 0, true, bad, false);
    wr(&mut b);
    done(b)
}

/// The operands of a CAS(DC) belong to the next plain write: a masked write (bad) or the write (good) follows.
pub fn s_dc_seq(bad: bool) -> Vec<Rule> {
    let mut b = copy_bench(0x8f, 0x10);
    cas_ws_wr(&mut b, 0b0001, false, false, false);
    if bad {
        let gc = b.gc;
        b.cmd(Cmd::Mwr { bank: 1, c: 4, ap: false });
        let base = (gc + b.wl) * 2 * b.ckr as u64;
        for k in 0..16 {
            b.wdata.insert(base + k, (0x1234 + k as u16, 0, 0, 0));
        }
    } else {
        wr(&mut b);
    }
    done(b)
}
