// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-LPDDR6 WCK2CK leveling (4.2.4, Table 29), the WCK2DQ interval oscillator (7.8.14, Tables 146 / 152 notes, 7.7.1) and PDX-NT (Table 254 note 15, Table 306 tXPNT).
mod common;
use common::*;
use lpddr6::{Cmd, Rule};

/// Run `f(tck, band, delta)` (it returns the violated rules) at three rates, delta = -1 (exactly `rule` must be reported) and 0 (nothing reported).
fn ps_rule(rule: Rule, f: impl Fn(u32, u8, i64) -> Vec<Rule>) {
    for (tck, band) in RATES {
        let neg = f(tck, band, -1);
        assert_eq!(neg, vec![rule], "{rule:?} at {tck} ps: one ps below the limit must report exactly this rule");
        let at = f(tck, band, 0);
        assert!(at.is_empty(), "{rule:?} at {tck} ps: at the limit nothing may be reported: {at:?}");
    }
}

fn now(t: &Tb) -> u64 {
    t.step * t.ui
}

fn finish(t: &mut Tb, end_ps: u64) -> Vec<Rule> {
    t.run_to(end_ps / t.tck + 4);
    t.rules()
}

// ------------------------------------------------------------------------------------------------ WCK2CK leveling
fn lvl_trial(tck: u32, band: u8, off: i64) -> (u32, u32) {
    let mut t = Tb::boot(tck, band, 16, Tb::opt());
    let c = (t.cur + 4) & !1;
    t.mrw(c, 16, 0x04);
    let cf = c + 40;
    t.cmd(cf, Cmd::Wff { ws: false, target: true });
    let wl = t.tm().lat.wl as u64;
    let start = (cf + 1 + wl) * t.tck;
    let t0 = (start as i64 + off) as u64;
    t.wck_at(now(&t) + t.ui, Some(false));
    t.wck_at(t0, Some(true));
    t.wck_at(t0 + t.ui, Some(false));
    let end = start + 10 * t.tck;
    let v = finish(&mut t, end);
    assert!(v.is_empty(), "{v:?}");
    let (val, oe) = t.dq_out(t0 + t.tck);
    (val.val, oe)
}

#[test]
fn wck2ck_leveling_feedback_follows_the_wlv_pulse() {
    for (tck, band) in RATES {
        let w = 2 * tck as i64;
        // the pulse is [WL, WL + 2 tCK) after the WFF's R2: the sampled WCK edge inside it reads 1, before it or after it 0
        for (off, want) in [(-1, 0u32), (0, 0xfff), (w - 1, 0xfff), (w, 0), (-(tck as i64), 0)] {
            let (v, oe) = lvl_trial(tck, band, off);
            assert_eq!(oe, 0xfff, "{tck}: all DQ bits carry the feedback");
            assert_eq!(v, want, "{tck}: WCK edge {off} ps from the pulse start");
        }
    }
}

#[test]
fn t_twlvwckon() {
    ps_rule(Rule::tWLVWCKON, |tck, band, d| {
        let mut t = Tb::boot(tck, band, 16, Tb::opt());
        let n = now(&t) + t.ui;
        t.wck_x_at(n, true);
        let c = (t.cur + 4) & !1;
        let r2 = (c + 3) * t.tck;
        t.mrw(c, 16, 0x04);
        t.wck_x_at((r2 - 2 * t.tck).wrapping_sub(d as u64), false);
        finish(&mut t, r2 + 100_000)
    });
}

#[test]
fn t_twlvwckoff() {
    ps_rule(Rule::tWLVWCKOFF, |tck, band, d| {
        let mut t = Tb::boot(tck, band, 16, Tb::opt());
        let c = (t.cur + 4) & !1;
        t.mrw(c, 16, 0x04);
        let cx = c + 60;
        let r2x = (cx + 3) * t.tck;
        t.mrw(cx, 16, 0);
        let lim = 14_000.max(5 * t.tck);
        t.wck_x_at((r2x + lim).wrapping_add(d as u64), true);
        finish(&mut t, r2x + 200_000)
    });
}

#[test]
fn t_twlv_write() {
    check(
        Rule::tWLV_Write,
        |t| {
            let wl = t.tm().lat.wl;
            wl + 2 + t.dev.config().max_ns_nck(20.0, 2) + 2
        },
        |t, base, gap| {
            t.mrw(base, 16, 4);
            t.cmd(base + 40, Cmd::Wff { ws: false, target: true });
            t.cmd(base + 40 + gap, Cmd::Wff { ws: false, target: true });
            t.mrw(base + 40 + gap + 120, 16, 0);
            base + 40 + gap + 160
        },
    );
}

// ------------------------------------------------------------------------------------------------ WCK2DQ interval oscillator (7.8.14)
fn osc_regs(t: &Tb, mr: u8) -> u32 {
    t.dev.mode_registers(0).op(mr) as u32 | (t.dev.mode_registers(0).op(mr + 1) as u32) << 8
}

#[test]
fn osc_count_and_interval_timer() {
    for (tck, band) in RATES {
        for (mr, start, stop, hi_mr) in [(37u8, 0x81u8, 0x82u8, 35u8), (40, 0x83, 0x84, 38)] {
            // stopped by the MPC: the count is the number of clocks between the two commands
            let mut t = Tb::boot(tck, band, 16, Tb::opt());
            let b = (t.cur + 4) & !1;
            t.cmd(b, Cmd::Mpc { op: start });
            t.cmd(b + 200, Cmd::Mpc { op: stop });
            t.run_to(b + 260);
            assert!(t.viol.is_empty(), "{:?}", t.viol);
            assert_eq!(osc_regs(&t, hi_mr), 200, "{tck}: MPC stop count");
            // stopped by the interval timer: 16 x n clocks for OP[5:0], 2048 / 4096 / 8192 for OP[7:6]
            for (code, n) in [(0x01u8, 16u32), (0x02, 32), (0x3f, 1008), (0x40, 2048), (0x80, 4096), (0xc1, 8192)] {
                let mut t = Tb::boot(tck, band, 16, Tb::opt());
                let b = (t.cur + 4) & !1;
                t.mrw(b, mr, code);
                t.cmd(b + 40, Cmd::Mpc { op: start });
                let rd = (b + 40 + n as u64 + 40) & !1;
                t.mrr(rd, hi_mr);
                t.run_to(rd + 80);
                assert!(t.viol.is_empty(), "{tck} code {code:#x}: {:?}", t.viol);
                assert_eq!(osc_regs(&t, hi_mr), n, "{tck}: timer code {code:#x}");
            }
        }
    }
}

fn osc_rules(tck: u32, band: u8, f: impl Fn(&mut Tb, u64)) -> Vec<Rule> {
    let mut t = Tb::boot(tck, band, 16, Tb::opt());
    let b = (t.cur + 4) & !1;
    f(&mut t, b);
    t.run_to(b + 400);
    t.rules()
}

#[test]
fn osc_state_rules() {
    for (tck, band) in RATES {
        // a second start while an oscillator runs (the same one, then the other one)
        let r = osc_rules(tck, band, |t, b| {
            t.cmd(b, Cmd::Mpc { op: 0x81 });
            t.cmd(b + 20, Cmd::Mpc { op: 0x81 });
        });
        assert_eq!(r, vec![Rule::osc_state], "{tck} start twice");
        let r = osc_rules(tck, band, |t, b| {
            t.cmd(b, Cmd::Mpc { op: 0x81 });
            t.cmd(b + 20, Cmd::Mpc { op: 0x83 });
        });
        assert_eq!(r, vec![Rule::osc_state], "{tck} WCK2DQI and WCK2DQO simultaneously");
        // a stop without a start, and a stop with a non-zero interval timer
        let r = osc_rules(tck, band, |t, b| t.cmd(b, Cmd::Mpc { op: 0x82 }));
        assert_eq!(r, vec![Rule::osc_state], "{tck} stop without start");
        let r = osc_rules(tck, band, |t, b| {
            t.mrw(b, 37, 0x20);
            t.cmd(b + 40, Cmd::Mpc { op: 0x81 });
            t.cmd(b + 60, Cmd::Mpc { op: 0x82 });
        });
        assert_eq!(r, vec![Rule::osc_state], "{tck} stop with MR37 != 0");
        // legal: start, stop, start the other one, stop
        let r = osc_rules(tck, band, |t, b| {
            t.cmd(b, Cmd::Mpc { op: 0x81 });
            t.cmd(b + 20, Cmd::Mpc { op: 0x82 });
            t.cmd(b + 60, Cmd::Mpc { op: 0x83 });
            t.cmd(b + 80, Cmd::Mpc { op: 0x84 });
        });
        assert!(r.is_empty(), "{tck} {r:?}");
    }
}

/// PDE at `p`, CS rises a CK edge later than tCSPD (10 ns + tCK), `exit_cmd` is the first command after the exit.
fn pd_cycle(t: &mut Tb, p: u64, exit_cmd: Cmd) -> u64 {
    let n = p + 1 + (12_000u64.div_ceil(t.tck) + 2);
    let rise = n * t.tck - t.ui;
    t.cmd(p, Cmd::Pde);
    t.force_cs(rise, rise + 3_500, true);
    t.cmd(n, exit_cmd);
    n
}

#[test]
fn t_tospd_lost_count() {
    check(
        Rule::osc_lost,
        |t| t.dev.config().max_ns_nck(40.0, 8),
        |t, base, gap| {
            t.cmd(base - 2, Cmd::Mpc { op: 0x81 });
            t.cmd(base, Cmd::Mpc { op: 0x82 });
            let n = pd_cycle(t, base + gap, Cmd::Nop);
            t.cmd(n + 40, Cmd::Cas { ws: true, ws_off: false });
            t.mrr(n + 100, 35);
            n + 200
        },
    );
}

// ------------------------------------------------------------------------------------------------ PDX-NT
#[test]
fn t_txpnt() {
    // the CK sync window (tCKSNC) after the PDX-NT is longer than a one-slot-short gap at 1600 Mbps: that rate has no negative run of its own
    check_min(
        Rule::tXPNT,
        6,
        |t| t.dev.config().max_ns_nck(10.0, 4),
        |t, base, gap| {
            t.mrw(base, 20, 0x08); // dynamic Write NT-ODT on (MR20 OP[5:3] = 001)
            let n = pd_cycle(t, base + 60, Cmd::PdxNt);
            t.act(n + gap, 0, 5);
            n + gap + 60
        },
    );
}

#[test]
fn pdxnt_needs_dynamic_nt_odt() {
    for (tck, band) in RATES {
        let mut t = Tb::boot(tck, band, 16, Tb::opt());
        let b = (t.cur + 4) & !1;
        let n = pd_cycle(&mut t, b, Cmd::PdxNt);
        t.act(n + 40, 0, 5);
        t.run_to(n + 120);
        // without dynamic Write NT-ODT the frame is a command before CK sync
        assert_eq!(t.rules(), vec![Rule::ck_sync], "{tck}");
    }
}
