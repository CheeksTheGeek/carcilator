// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases: LPDDR2-N (NVM) row buffer sequencing (Preactive / Activate, JESD209-2F 5.1.2, 5.8, Tables 65 / 66, 103) and the
//! overlay window (4.1.1, 4.7).

use super::Case;
use crate::common::*;
use lpddr2::{Bits, Cmd, Config, Density, Kind, NvmOptions, Options, Rule, SpeedGrade, Width};

/// The NVM configurations of the sequencing cases: (rate, width, tRCDMIN in ps).
pub fn sets() -> Vec<(u32, Width, u32)> {
    vec![
        (1066, Width::X16, 15_000),
        (800, Width::X16, 15_000),
        (800, Width::X32, 60_000),
        (533, Width::X16, 100_000),
        (466, Width::X32, 15_000),
        (333, Width::X16, 255_000),
        (266, Width::X16, 15_000),
        (200, Width::X32, 80_000),
    ]
}

pub fn nvm_cfg(rate: u32, width: Width, trcd_ps: u32) -> Config {
    let o = Options { nvm: NvmOptions { trcd_ps, ..NvmOptions::default() }, ..Options::default() };
    Config::with_options(Kind::Nvm, width, Density::Gb1, rate, tck_of(rate), SpeedGrade::Typ, o).unwrap()
}

fn dev(s: (u32, Width, u32), what: &str) -> (Tb, u64) {
    let (mut tb, n) = ready_cfg(nvm_cfg(s.0, s.1, s.2));
    tb.label = format!("{what} NVM {} {:?} tRCDMIN {} ps", s.0, s.1, s.2);
    (tb, n)
}

/// The MR2 value (RL / WL code) of the bin, as `boot` writes it.
pub fn rlwl_code(tb: &Tb) -> u8 {
    match (tb.rl(), tb.wl()) {
        (3, 1) => 1,
        (4, 2) => 2,
        (5, 2) => 3,
        (6, 3) => 4,
        (7, 4) => 5,
        (8, 4) => 6,
        _ => panic!("rl/wl"),
    }
}

/// Preactive of row buffer `ba` with the upper row address `u`.
fn preact(tb: &mut Tb, n: u64, ba: u8, u: u32) {
    tb.cmd(n, Cmd::Preact { ba, upper: u });
}

/// Write the 16-bit word `val` to overlay offset `off` (x16 device, BL4, OWBA = 0, OWE set by the caller): Activate, Write with
/// the other three beats masked by DM. Returns the first cycle after the write burst's command (one past the data's last clock).
/// The Preactive of row buffer 0 to the upper row address 0 and the Activate are part of the access.
pub fn ow_write(tb: &mut Tb, n: u64, off: u32, val: u16) -> u64 {
    let tm = tb.tm();
    let (tck, wl) = (tb.tck, tb.wl());
    preact(tb, n, 0, 0);
    let a = n + tm.trp_nvm as u64;
    tb.cmd(a, Cmd::Act { ba: 0, row: off >> 5 });
    let w = a + tm.trcd_nvm as u64;
    let col = ((off & 0x1F) & !7) / 2;
    tb.cmd(w, Cmd::Wr { ba: 0, col, ap: false });
    let beat = ((off & 7) / 2) as usize;
    let mut wv = Wv::pattern(tck, 4);
    wv.beats = (0..4).map(|i| Bits::known(if i == beat { val as u32 } else { 0 })).collect();
    wv.dm = (0..4).map(|i| Bits::known(if i == beat { 0 } else { 0b11 })).collect();
    wv.hold_last = Some(tck as i64 / 2);
    tb.wave(w, wl, &wv);
    // the next access may start once the burst is complete and a write to Preactive / Activate gap has passed
    w + wl + 2 + tm.twra as u64 + 4
}

/// A two word register (dword) at `off` (x16: two words, written one after the other).
fn ow_dword(tb: &mut Tb, n: u64, off: u32, val: u32) -> u64 {
    let n = ow_write(tb, n, off, val as u16);
    ow_write(tb, n, off + 2, (val >> 16) as u16)
}

pub fn cases(v: &mut Vec<Case>) {
    // ---------------------------------------------------------------- tRP(NVM): Preactive to Activate
    case!(v, Rule::tRP_NVM, &[], |bad| {
        sets()
            .into_iter()
            .map(|s| {
                let (mut tb, n) = dev(s, "tRP");
                let tm = tb.tm();
                preact(&mut tb, n, 1, 5);
                tb.cmd(n + tm.trp_nvm as u64 - bad as u64, Cmd::Act { ba: 1, row: 0x40 });
                tb.finish(n + 40, 60);
                tb
            })
            .collect()
    });
    // ---------------------------------------------------------------- tRCD(NVM): Activate to Read / Write
    case!(v, Rule::tRCD_NVM, &[], |bad| {
        let mut out = Vec::new();
        for s in sets() {
            for write in [false, true] {
                let (mut tb, n) = dev(s, if write { "tRCD WR" } else { "tRCD RD" });
                let tm = tb.tm();
                preact(&mut tb, n, 2, 9);
                let a = n + tm.trp_nvm as u64;
                tb.cmd(a, Cmd::Act { ba: 2, row: 0x41 });
                let c = a + tm.trcd_nvm as u64 - bad as u64;
                if write {
                    tb.wr(c, 2, 0, false);
                } else {
                    tb.rd(c, 2, 0, false);
                }
                tb.finish(a + 60, 60);
                out.push(tb);
            }
        }
        out
    });
    // ---------------------------------------------------------------- tRRD(NVM): Activate to Activate of another row buffer
    case!(v, Rule::tRRD_NVM, &[], |bad| {
        sets()
            .into_iter()
            .map(|s| {
                let (mut tb, n) = dev(s, "tRRD");
                let tm = tb.tm();
                preact(&mut tb, n, 0, 1);
                preact(&mut tb, n + 1, 1, 2);
                let a = n + 1 + tm.trp_nvm as u64;
                tb.cmd(a, Cmd::Act { ba: 0, row: 0x40 });
                tb.cmd(a + tm.trrd_nvm as u64 - bad as u64, Cmd::Act { ba: 1, row: 0x41 });
                tb.finish(a + 60, 60);
                tb
            })
            .collect()
    });
    // ---------------------------------------------------------------- tRC(NVM): Activate to Activate of the same row buffer pair
    case!(v, Rule::tRC_NVM, &[], |bad| {
        sets()
            .into_iter()
            .map(|s| {
                let (mut tb, n) = dev(s, "tRC");
                let tm = tb.tm();
                preact(&mut tb, n, 3, 1);
                let a = n + tm.trp_nvm as u64;
                tb.cmd(a, Cmd::Act { ba: 3, row: 0x40 });
                // no Preactive in between: the RAB already holds the upper row address (5.8)
                tb.cmd(a + tm.trc_nvm as u64 - bad as u64, Cmd::Act { ba: 3, row: 0x41 });
                tb.finish(a + 60, 60);
                tb
            })
            .collect()
    });
    // ---------------------------------------------------------------- tRAS(NVM): Activate to Preactive
    case!(v, Rule::tRAS_NVM, &[], |bad| {
        sets()
            .into_iter()
            .map(|s| {
                let (mut tb, n) = dev(s, "tRAS");
                let tm = tb.tm();
                preact(&mut tb, n, 0, 1);
                let a = n + tm.trp_nvm as u64;
                tb.cmd(a, Cmd::Act { ba: 0, row: 0x40 });
                preact(&mut tb, a + tm.tras_nvm as u64 - bad as u64, 0, 2);
                tb.finish(a + 60, 60);
                tb
            })
            .collect()
    });
    // ---------------------------------------------------------------- tWRA: write to Activate of the same row buffer
    case!(v, Rule::tWRA, &[], |bad| {
        sets()
            .into_iter()
            .map(|s| {
                let (mut tb, n) = dev(s, "tWRA");
                let tm = tb.tm();
                preact(&mut tb, n, 1, 3);
                let a = n + tm.trp_nvm as u64;
                tb.cmd(a, Cmd::Act { ba: 1, row: 0x40 });
                let w = a + tm.trcd_nvm as u64;
                tb.wr(w, 1, 0, false);
                let lim = tb.wl() + tb.bl / 2 + 1 + tm.twra as u64;
                tb.cmd(w + lim - bad as u64, Cmd::Act { ba: 1, row: 0x41 });
                tb.finish(w + 60, 60);
                tb
            })
            .collect()
    });
    // ---------------------------------------------------------------- RD_ACT: read to Activate of the same row buffer (BL/2)
    case!(v, Rule::RD_ACT, &[], |bad| {
        sets()
            .into_iter()
            .map(|s| {
                let (mut tb, n) = dev(s, "RD_ACT");
                let tm = tb.tm();
                preact(&mut tb, n, 1, 3);
                let a = n + tm.trp_nvm as u64;
                tb.cmd(a, Cmd::Act { ba: 1, row: 0x40 });
                let r = a + tm.trcd_nvm as u64;
                tb.rd(r, 1, 0, false);
                // tRC may hold the next Activate back at the slowest tRCDMIN: both limits are met at `r + BL/2` only when tRC <= tRCD + BL/2
                tb.cmd(r + tb.bl / 2 - bad as u64, Cmd::Act { ba: 1, row: 0x41 });
                tb.finish(r + 60, 60);
                tb
            })
            .collect()
    });
    // ---------------------------------------------------------------- nvm_state: read / write need an active row buffer
    case!(v, Rule::nvm_state, &[], |bad| {
        let mut out = Vec::new();
        for s in sets() {
            for write in [false, true] {
                // a row buffer that was never activated / was closed by a Preactive after its Activate
                let (mut tb, n) = dev(s, if write { "nvm_state WR" } else { "nvm_state RD" });
                let tm = tb.tm();
                preact(&mut tb, n, 2, 4);
                let mut c = n + tm.trp_nvm as u64;
                if !bad {
                    tb.cmd(c, Cmd::Act { ba: 2, row: 0x40 });
                    c += tm.trcd_nvm as u64;
                } else {
                    c += 2;
                }
                if write {
                    tb.wr(c, 2, 0, false);
                } else {
                    tb.rd(c, 2, 0, false);
                }
                tb.finish(c + 60, 60);
                out.push(tb);
            }
        }
        out
    });
    // ---------------------------------------------------------------- MRW_seq: MRW after a read / write (NVM)
    case!(v, Rule::MRW_seq, &[], |bad| {
        let mut out = Vec::new();
        for s in sets() {
            for write in [false, true] {
                let (mut tb, n) = dev(s, if write { "MRW_seq after WR" } else { "MRW_seq after RD" });
                let tm = tb.tm();
                preact(&mut tb, n, 1, 3);
                let a = n + tm.trp_nvm as u64;
                tb.cmd(a, Cmd::Act { ba: 1, row: 0x40 });
                let c = a + tm.trcd_nvm as u64;
                let (rl, wl, bl) = (tb.rl(), tb.wl(), tb.bl);
                let ru = tm.ru(tm.tdqsck_max_ps) as u64;
                let lim = if write {
                    tb.wr(c, 1, 0, false);
                    wl + 1 + bl / 2 + tm.twtr as u64
                } else {
                    tb.rd(c, 1, 0, false);
                    rl + ru + bl / 2
                };
                let code = rlwl_code(&tb);
                tb.mrw(c + lim - bad as u64, 2, code);
                tb.finish(c + 80, 60);
                out.push(tb);
            }
        }
        out
    });
    // ---------------------------------------------------------------- overlay window: busy, command and state errors
    case!(v, Rule::ow_state, &[], |bad| {
        // a non-zero write to a reserved overlay offset
        let mut out = Vec::new();
        for off in [0xE0u32, 0x100 - 2] {
            let (mut tb, n) = dev((800, Width::X16, 15_000), "ow_state");
            let n = tb.mrw(n, 24, 1) + 2;
            let end = ow_write(&mut tb, n, off, if bad { 0x1234 } else { 0 });
            tb.finish(end, 40);
            out.push(tb);
        }
        out
    });
    case!(v, Rule::ow_command, &[], |bad| {
        let mut out = Vec::new();
        // (a) a command code outside Table 35, executed; (b) Command Execute with a value other than 1; (c) Suspend with a value other than 1
        for what in 0..3 {
            let (mut tb, n) = dev((800, Width::X16, 15_000), "ow_command");
            let mut n = tb.mrw(n, 24, 1) + 2;
            match what {
                0 => {
                    n = ow_write(&mut tb, n, OFF_CMD_CODE, if bad { 0x0099 } else { 0x0062 });
                    n = ow_dword(&mut tb, n, OFF_CMD_ADDR, 0);
                    n = ow_dword(&mut tb, n, OFF_MULTI, 0);
                    n = ow_write(&mut tb, n, OFF_EXEC, 1);
                }
                1 => {
                    n = ow_write(&mut tb, n, OFF_CMD_CODE, 0x0062);
                    n = ow_write(&mut tb, n, OFF_EXEC, if bad { 2 } else { 1 });
                }
                _ => {
                    n = ow_write(&mut tb, n, OFF_SUSPEND, if bad { 5 } else { 0 });
                }
            }
            tb.finish(n, 40);
            out.push(tb);
        }
        out
    });
    case!(v, Rule::ow_busy, &[], |bad| {
        // Block Unlock keeps the device busy for tLOCK (1 us); a write to the Command Code register meanwhile is rejected
        let (mut tb, n) = dev((800, Width::X16, 15_000), "ow_busy");
        let mut n = tb.mrw(n, 24, 1) + 2;
        n = ow_write(&mut tb, n, OFF_CMD_CODE, 0x0062);
        n = ow_write(&mut tb, n, OFF_EXEC, 1);
        if !bad {
            // wait out the operation (1 us) before the next access
            n += 1000;
        }
        let end = ow_write(&mut tb, n, OFF_CMD_CODE, 0x0000);
        tb.finish(end, 40);
        vec![tb]
    });
}

const OFF_CMD_CODE: u32 = 0x80;
const OFF_CMD_ADDR: u32 = 0x88;
const OFF_MULTI: u32 = 0x90;
const OFF_EXEC: u32 = 0xC0;
const OFF_SUSPEND: u32 = 0xC8;
