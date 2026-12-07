// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Second mutation round of `checker.rs`: 7 survivors, 5 equivalent (`docs/ref/pipe/mutation-report71.md`), 2 closed here.
#![allow(clippy::field_reassign_with_default, clippy::identity_op)]
mod common;
use common::Tb;
use pipe71::time::us;
use pipe71::{Arch, Mode};

#[test]
fn a_half_handshake_is_not_a_handshake() {
    // PclkChangeOk without PclkChangeAck, and the PHY completes anyway (Table 8-3: a PCLK Rate change requires the whole handshake)
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.power(0, 1);
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.p.pclk_change_ok = true;
    tb.step();
    tb.p.pclk_change_ok = false;
    tb.pulse();
    tb.run(3);
    tb.only("P71-RATE-05");
    // PclkChangeAck without PclkChangeOk is RATE-06; the missing Ok also leaves the handshake incomplete (RATE-05): each half is judged by its own rule
    let mut tb = Tb::up(Mode::Pcie, Arch::SerDes);
    tb.power(0, 1);
    tb.m.rate = 1;
    tb.m.pclk_rate = 3;
    tb.step();
    tb.m.pclk_change_ack = true;
    tb.step();
    tb.pulse();
    tb.m.pclk_change_ack = false;
    tb.run(3);
    assert_eq!(tb.ids(), vec!["P71-RATE-05", "P71-RATE-06"]);
}

#[test]
fn sata_exit_from_state_1_is_judged_against_its_300_us_class() {
    let go = |exit: u64| {
        let mut tb = Tb::up(Mode::Sata, Arch::SerDes);
        let t0 = tb.t + 100 * tb.period;
        tb.at(t0);
        tb.m.power_down = 0;
        tb.step();
        tb.at(t0 + exit - tb.period);
        tb.p.phy_status = true;
        tb.step();
        tb.p.phy_status = false;
        tb.step();
        tb.step();
        tb
    };
    go(us(299)).clean();
    go(us(301)).only("P71-PWR-10");
}
