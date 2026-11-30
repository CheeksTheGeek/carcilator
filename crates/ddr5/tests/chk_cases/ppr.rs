// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Post package repair (4.29): the guard key, the entry conditions, the command sequence, tPGMa / tPGMb / tPGM_sPPR, tPGM_Exit, tPGMPST.
//! The hPPR programming time (1 s / 2 s, Table 342) is divided by `PPR_DIV` (defined here) so that it is simulable: 1 us / 2 us.
use super::*;
use ddr5::command as c;

fn hb() -> Bench {
    ready_opt(x8(), ppr_opts())
}

fn tmrd(b: &Bench) -> i64 {
    b.dev.nck("tMRD")
}

/// PRE of bank (0,0) `n` clocks after the PPR write at cycle `w`.
fn pre_after(b: &mut Bench, w: i64, n: i64) -> i64 {
    gap(b, w, n);
    let p = b.cyc;
    b.pre(bank(0, 0));
    p
}

fn tpgm_hard(b: &Bench, name: &str) -> i64 {
    ck_ps(b, b.dev.tm.min(name).ps / PPR_DIV)
}

pub fn cases() -> Cases {
    let mut v: Cases = vec![];
    // ---- programming time: hPPR in ps (divided), sPPR WL + 8 tCK + tWR
    case!(v, "tPGMa", [Rule::tPGMa], |bad| {
        let mut b = hb();
        ppr_enter(&mut b, 1);
        let w = ppr_write(&mut b, bank(0, 0), 0x55, true, true);
        let n = tpgm_hard(&b, "tPGMa");
        pre_after(&mut b, w, n - bad);
        finish(b)
    });
    case!(v, "tPGMb (x16)", [Rule::tPGMb], |bad| {
        let mut b = ready_opt(cfg(Width::X16, 4800, 'B'), ppr_opts());
        ppr_enter(&mut b, 1);
        let w = ppr_write(&mut b, bank(0, 0), 0x55, true, true);
        let n = tpgm_hard(&b, "tPGMb");
        pre_after(&mut b, w, n - bad);
        finish(b)
    });
    case!(v, "tPGM_sPPR", [Rule::tPGM_sPPR], |bad| {
        let mut b = hb();
        ppr_enter(&mut b, 2);
        let w = ppr_write(&mut b, bank(0, 0), 0x55, false, true);
        let n = b.dev.wl() + 8 + n_wr(&b);
        pre_after(&mut b, w, n - bad);
        finish(b)
    });
    case!(v, "tPGM_Exit (hPPR)", [Rule::tPGM_Exit], |bad| {
        let mut b = hb();
        ppr_enter(&mut b, 1);
        let w = ppr_write(&mut b, bank(0, 0), 0x55, true, true);
        let n = tpgm_hard(&b, "tPGMa");
        let p = pre_after(&mut b, w, n);
        let k = b.dev.nck("tRP");
        gap(&mut b, p, k - bad);
        b.mrw(23, 0);
        finish(b)
    });
    case!(v, "tPGM_Exit (sPPR)", [Rule::tPGM_Exit], |bad| {
        let mut b = hb();
        ppr_enter(&mut b, 2);
        let w = ppr_write(&mut b, bank(0, 0), 0x55, false, true);
        let n = b.dev.wl() + 8 + n_wr(&b);
        let p = pre_after(&mut b, w, n);
        let k = b.dev.nck("tRP");
        gap(&mut b, p, k - bad);
        b.mrw(23, 0);
        finish(b)
    });
    case!(v, "tPGMPST (hPPR exit to the next command)", [Rule::tPGMPST], |bad| {
        let mut b = hb();
        ppr_enter(&mut b, 1);
        let w = ppr_write(&mut b, bank(0, 0), 0x55, true, true);
        let n = tpgm_hard(&b, "tPGMa");
        let p = pre_after(&mut b, w, n);
        let k = b.dev.nck("tRP");
        gap(&mut b, p, k);
        let x = b.cyc;
        b.mrw(23, 0);
        let k = ck_ps(&b, 50_000_000);
        gap(&mut b, x, k - bad);
        b.act(bank(0, 0), 7);
        finish(b)
    });
    case!(v, "tPGMPST_sPPR (sPPR exit to the next command)", [Rule::tPGMPST_sPPR], |bad| {
        let mut b = hb();
        ppr_enter(&mut b, 2);
        let w = ppr_write(&mut b, bank(0, 0), 0x55, false, true);
        let n = b.dev.wl() + 8 + n_wr(&b);
        let p = pre_after(&mut b, w, n);
        let k = b.dev.nck("tRP");
        gap(&mut b, p, k);
        let x = b.cyc;
        b.mrw(23, 0);
        let k = tmrd(&b);
        gap(&mut b, x, k - bad);
        b.act(bank(0, 0), 7);
        finish(b)
    });
    // ---- guard key (Table 340)
    case!(v, "PPR(guard key) wrong key", [Rule::ppr_guard], |bad| {
        let mut b = hb();
        let k = tmrd(&b);
        let c0 = b.cyc;
        b.mrw(23, 1);
        gap(&mut b, c0, k);
        for (i, key) in ddr5::ppr::GUARD_KEYS.into_iter().enumerate() {
            let c0 = b.cyc;
            b.mrw(24, if i == 2 && bad == 1 { key ^ 0x10 } else { key });
            gap(&mut b, c0, k);
        }
        finish(b)
    });
    case!(v, "PPR(guard key) interrupted by another command", [Rule::ppr_guard], |bad| {
        let mut b = hb();
        let k = tmrd(&b);
        let c0 = b.cyc;
        b.mrw(23, 1);
        gap(&mut b, c0, k);
        for (i, key) in ddr5::ppr::GUARD_KEYS.into_iter().enumerate() {
            let c0 = b.cyc;
            b.mrw(24, key);
            gap(&mut b, c0, k);
            if i == 1 && bad == 1 {
                b.cmd1(c::enc_preab());
                b.idle(20);
            }
        }
        finish(b)
    });
    case!(v, "PPR(guard key) interrupted by an MRW to another register", [Rule::ppr_guard], |bad| {
        let mut b = hb();
        let k = tmrd(&b);
        let c0 = b.cyc;
        b.mrw(23, 1);
        gap(&mut b, c0, k);
        for (i, key) in ddr5::ppr::GUARD_KEYS.into_iter().enumerate() {
            let c0 = b.cyc;
            b.mrw(24, key);
            gap(&mut b, c0, k);
            if i == 0 && bad == 1 {
                let c0 = b.cyc;
                b.mrw(10, 0x2d);
                gap(&mut b, c0, k);
            }
        }
        finish(b)
    });
    case!(v, "PPR(guard key) MRW with CW = H", [Rule::ppr_guard], |bad| {
        let mut b = hb();
        let k = tmrd(&b);
        let c0 = b.cyc;
        b.mrw(23, 1);
        gap(&mut b, c0, k);
        for (i, key) in ddr5::ppr::GUARD_KEYS.into_iter().enumerate() {
            let c0 = b.cyc;
            b.cmd2(c::enc_mrw(24, key, i == 3 && bad == 1));
            gap(&mut b, c0, k);
        }
        finish(b)
    });
    // ---- entry conditions
    case!(v, "PPR(entry) hPPR and sPPR together", [Rule::ppr_entry], |bad| {
        let mut b = hb();
        b.mrw(23, 1 + 2 * bad as u8);
        finish(b)
    });
    case!(v, "PPR(entry) CRC enabled", [Rule::ppr_entry], |bad| {
        let mut b = ready_full(x8(), true, true, ddr5::Options { init_div: 1000, ppr_div: PPR_DIV, ..ddr5::Options::default() });
        if bad == 0 {
            b.mrw(50, 0);
            b.idle(60);
        }
        b.mrw(23, 1);
        finish(b)
    });
    // ---- the command sequence
    case!(v, "PPR(command) PRE before the fail row ACT", [Rule::ppr_cmd], |bad| {
        let mut b = hb();
        ppr_enter(&mut b, 1);
        if bad == 1 {
            b.cmd1(c::enc_preab());
        } else {
            b.act(bank(0, 0), 0x55);
        }
        finish(b)
    });
    case!(v, "PPR(command) hPPR needs WRA", [Rule::ppr_cmd], |bad| {
        let mut b = hb();
        ppr_enter(&mut b, 1);
        ppr_write(&mut b, bank(0, 0), 0x55, bad == 0, true);
        finish(b)
    });
    case!(v, "PPR(command) sPPR needs WR", [Rule::ppr_cmd], |bad| {
        let mut b = hb();
        ppr_enter(&mut b, 2);
        ppr_write(&mut b, bank(0, 0), 0x55, bad == 1, true);
        finish(b)
    });
    case!(v, "PPR(command) REF between sPPR entry and exit", [Rule::ppr_cmd], |bad| {
        let mut b = hb();
        ppr_enter(&mut b, 2);
        if bad == 1 {
            b.cmd1(c::enc_refab(false, true));
        } else {
            b.act(bank(0, 0), 0x55);
        }
        finish(b)
    });
    case!(v, "PPR(command) PRE of another bank", [Rule::ppr_cmd], |bad| {
        let mut b = hb();
        ppr_enter(&mut b, 1);
        let w = ppr_write(&mut b, bank(0, 0), 0x55, true, true);
        let n = tpgm_hard(&b, "tPGMa");
        gap(&mut b, w, n);
        b.pre(bank(0, bad as u8));
        finish(b)
    });
    case!(v, "PPR(select) data neither all low nor all high", [Rule::ppr_select], |bad| {
        let mut b = hb();
        ppr_enter(&mut b, 1);
        let c0 = b.cyc;
        b.act(bank(0, 0), 0x55);
        let k = n(&b, "tRCD");
        gap(&mut b, c0, k);
        let mut d = vec![0xffu16; 16];
        if bad == 1 {
            d[5] = 0;
        }
        b.wr(bank(0, 0), 0, true, false, false, &d, None);
        finish(b)
    });
    v
}

fn n_wr(b: &Bench) -> i64 {
    b.dev.nck("tWR")
}
