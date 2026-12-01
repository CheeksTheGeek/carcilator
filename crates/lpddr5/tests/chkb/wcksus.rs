// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-LPDDR5 part F: the enhanced WCK always on mode's CAS(WCKSUS) (JESD209-5C §7.7.10, Tables 336 / 337 / 369 / 370): legal only with MR0 OP[2] = 1B and MR18 OP[4] = 1B, only after the
//! WCK2CK synchronization of the previous command has expired (RL / WL + BL/n_max + RD(tWCKPST/tCK) + 1; after CAS(WS_FS): tWCKENL_FS + tWCKPRE_static + 2), the next RD / WR / MWR / MRR / WFF / RFF / RDC
//! follows tWCKSUS = 4 nCK later (3 nCK for a CAS operand command) and needs no CAS(WS_*), which would be a duplicated synchronization.

use super::*;
use lpddr5::command::CasOps;
use lpddr5::generated::SYNC_FS;
use lpddr5::timing::{bl_n, rate_mbps};

fn wck_bench(always_on: bool) -> Bench {
    let mut c = cfg_for(Kind::L5, Width::X16, 1250);
    c.options.wck_always_on_support = true;
    let mut b = Bench::with_cfg(c, Org::Bg, 4);
    go(&mut b);
    b.mrw(18, if always_on { 0x10 } else { 0x00 });
    b.act(1, 5);
    b.idle(l(&b, "tRCD") + 2);
    b.clear();
    b
}

fn sus(b: &mut Bench) {
    b.cmd(Cmd::Cas(CasOps { ws_wr: true, ws_rd: false, ws_fs: true, dc: 0, wrx: false, wxsa: false, wxsb_b3: false }));
}

fn rd(b: &mut Bench) {
    b.cmd(Cmd::Rd { bank: 1, c: 4, ap: false, bl32: false, b4: false });
}

pub fn s_wcksus_mode(bad: bool) -> Vec<Rule> {
    let mut b = wck_bench(!bad);
    sus(&mut b);
    done(b)
}

/// CAS(WCKSUS) exactly WL + BL/n_max + RD(tWCKPST/tCK) + 1 after a write (Table 370); the bad variant one cycle earlier.
pub fn s_wcksus_sync_data(bad: bool) -> Vec<Rule> {
    let mut b = wck_bench(true);
    b.write16(1, 4, &pattern(3));
    let (_, _, nmax) = bl_n(Org::Bg, 4, false, true);
    let need = b.wl + nmax + 5u64.div_ceil(2 * 4) + 1;
    let d = need - bad as u64;
    b.cmd_after(d, Cmd::Cas(CasOps { ws_wr: true, ws_rd: false, ws_fs: true, dc: 0, wrx: false, wxsa: false, wxsb_b3: false }));
    done(b)
}

/// CAS(WCKSUS) tWCKENL_FS + tWCKPRE_static + 2 after a CAS(WS_FS).
pub fn s_wcksus_sync_fs(bad: bool) -> Vec<Rule> {
    let mut b = wck_bench(true);
    b.cas(false, false, true);
    let rate = rate_mbps(1250, 4);
    let rl_code = b.dev.mode_registers().get(2) & 0xf;
    let r = SYNC_FS.iter().find(|r| r.0 == 4 && rate >= r.1 && rate <= r.2 && r.3 == rl_code).expect("SYNC_FS row");
    let need = (r.4 + r.5) as u64 + 2;
    b.cmd_after(need - bad as u64, Cmd::Cas(CasOps { ws_wr: true, ws_rd: false, ws_fs: true, dc: 0, wrx: false, wxsa: false, wxsb_b3: false }));
    done(b)
}

/// The read 4 nCK (tWCKSUS) after CAS(WCKSUS), with no CAS(WS_RD) in front of it; the bad variant 3 nCK.
pub fn s_twcksus(bad: bool) -> Vec<Rule> {
    let mut b = wck_bench(true);
    sus(&mut b);
    b.cmd_after(4 - bad as u64, Cmd::Rd { bank: 1, c: 4, ap: false, bl32: false, b4: false });
    done(b)
}

/// A CAS operand command (CAS(B3)) 3 nCK after CAS(WCKSUS); the bad variant 2 nCK.
pub fn s_twcksus_cas(bad: bool) -> Vec<Rule> {
    let mut b = wck_bench(true);
    sus(&mut b);
    b.cmd_after(3 - bad as u64, Cmd::Cas(CasOps { ws_wr: false, ws_rd: false, ws_fs: false, dc: 0, wrx: false, wxsa: false, wxsb_b3: true }));
    done(b)
}

/// After CAS(WCKSUS) the next read wakes the WCK itself; a CAS(WS_RD) in front of it is a duplicated synchronization (the bad variant), CAS(WS_OFF) is fine.
pub fn s_wcksus_seq(bad: bool) -> Vec<Rule> {
    let mut b = wck_bench(true);
    sus(&mut b);
    b.idle(5);
    if bad {
        b.cas(false, true, false);
        rd(&mut b);
    } else {
        b.cas(true, true, true);
    }
    done(b)
}
