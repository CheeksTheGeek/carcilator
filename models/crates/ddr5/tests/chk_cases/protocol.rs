// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command-bus protocol, four-state inputs, clock period, write strobe timing, write CRC.
use super::*;
use ddr5::command as c;
use ddr5::{Bits, Config, Options};

pub fn cases() -> Cases {
    let mut v: Cases = vec![];
    case!(v, "tRAS(max)", [Rule::tRAS_max], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.act(bank(0, 0), 5);
        // 4.13 / Tables 467-475: 5 x tREFI1 = 19.5 us
        let lim = 5 * 3_900_000 / b.tck;
        gap(&mut b, c0, lim + bad);
        b.pre(bank(0, 0));
        finish(b)
    });
    case!(v, "STATE (ACT to an open bank)", [Rule::state], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.act(bank(0, 0), 5);
        if bad == 0 {
            let k = n(&b, "tRAS");
            gap(&mut b, c0, k);
            b.pre(bank(0, 0));
        }
        let k = n(&b, "tRC") + 4;
        gap(&mut b, c0, k);
        b.act(bank(0, 0), 6);
        finish(b)
    });
    case!(v, "STATE (RD with no open row)", [Rule::state], |bad| {
        let mut b = ready(x8());
        if bad == 0 {
            b.act(bank(0, 0), 5);
            b.idle(n(&b, "tRCD") + 2);
        }
        b.rd(bank(0, 0), 0, false, false);
        finish(b)
    });
    case!(v, "CMD(RFU)", [Rule::cmd_rfu], |bad| {
        let mut b = ready(x8());
        // CA[2:0] = 111 with CA[4:3] = 00 is the reserved one-cycle code 4 (Table 241 RFU row)
        b.cmd1(if bad == 1 { 0b00111 } else { c::enc_nop() });
        finish(b)
    });
    case!(v, "CS_n(2nd cycle)", [Rule::cs_second], |bad| {
        let mut b = ready(x8());
        let (f0, f1) = c::enc_act(bank(0, 0), 5);
        b.cycle(true, Some(f0));
        b.cycle(bad == 1, Some(f1));
        finish(b)
    });
    case!(v, "CS_n(2N)", [Rule::cs_2n], |bad| {
        let mut b = ready_with(x8(), false, false);
        b.cycle(true, Some(c::enc_nop()));
        if bad == 1 {
            b.cycle(true, Some(c::enc_nop()));
        } else {
            b.cycle(false, Some(c::enc_nop()));
        }
        finish(b)
    });
    case!(v, "X(command/address)", [Rule::x_cmd], |bad| {
        let mut b = ready(x8());
        if bad == 1 {
            b.cycle_ca_x();
        } else {
            b.cycle(true, Some(c::enc_nop()));
        }
        finish(b)
    });
    case!(v, "X(clock)", [Rule::x_clock], |bad| {
        let mut b = ready(x8());
        b.idle(2);
        if bad == 1 {
            b.pins.reset_n = Bits::x(1);
        }
        b.idle(2);
        b.run_until(b.rise(b.cyc));
        b.pins.reset_n = Bits::known(1);
        finish(b)
    });
    case!(v, "X(write data)", [Rule::x_data], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRCD") + 2);
        b.x_ui = if bad == 1 { Some(5) } else { None };
        b.wr(bank(0, 0), 0, false, false, false, &d16(), None);
        finish(b)
    });
    // 13.3 Tables 520-522: tCK(avg) 416..454 ps (exclusive) for DDR5-4800 (the grade's row)
    for (label, tck) in [("tCK(avg) min", 416i64), ("tCK(avg) max", 453)] {
        case!(v, label, [Rule::tCK_avg], |bad| {
            let t = if tck == 416 { 416 - bad } else { 453 + bad };
            let cfg = Config { tck_ps: t, ..x8() };
            let mut b = Bench::with_options(cfg, Options { init_div: 1000, ..Options::default() });
            b.power_up();
            b.idle(260);
            finish(b)
        });
    }
    // 4.21 Table 323: the first DQS rising edge within (-0.5, +0.5] tCK of WL (window defined here). A strobe shifted past the window
    // is indistinguishable from the 2 tCK preamble pulse and is reported by tWPRE(pattern) / X(write data) (features.md); the
    // directly observable miss is no strobe at all. Positive: strobe at the +0.5 tCK edge of the window.
    case!(v, "tDQSS", [Rule::tDQSS], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRCD") + 2);
        let tcmd = b.cmd2(c::enc_wr(bank(0, 0), 0, false, false, false));
        if bad == 0 {
            let lim = b.tck / 2;
            b.drive_write(tcmd, &d16(), None, lim);
        }
        finish(b)
    });
    case!(v, "tWPRE(pattern)", [Rule::tWPRE], |bad| {
        let mut b = ready(x8());
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRCD") + 2);
        // MR8 programs a 2 tCK preamble; bad = the host drives the 4 tCK pattern
        b.wpre_override = if bad == 1 { Some(4) } else { None };
        b.wr(bank(0, 0), 0, false, false, false, &d16(), None);
        finish(b)
    });
    case!(v, "CRC(write)", [Rule::crc_write], |bad| {
        let mut b = ready_with(x8(), true, true);
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRCD") + 2);
        b.wr_crc(bank(0, 0), 0, &d16(), bad == 1);
        finish(b)
    });
    v
}
