// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::int_plus_one, clippy::manual_is_multiple_of, clippy::too_many_arguments, clippy::collapsible_if, clippy::identity_op, clippy::assign_op_pattern, clippy::unnecessary_cast)]
//! Command bus training mode 2 (JESD209-5C §4.2.2.4): the DQ[6:0] output window of the CA training (from the CS-high sample until DMI[0] goes low), the
//! mode 1 / mode 2 difference at DQ7 high, and the DQ ODT / NT-ODT turn off at DQ7 high (tCBTODTOFF, Table 31).

mod common;
use common::*;
use lpddr5::{Bits, Kind, OdtState, Org, Width};

const Q: u64 = 1250;

fn bench(mode2: bool, mr11: u8) -> Bench {
    let mut b = Bench::new(Kind::L5, Width::X16, Q, Org::Bg, 4);
    b.idle(20);
    b.clear();
    b.wck_on = false;
    b.wck_lvl = false;
    b.pins.wck_t = Bits::known(0);
    b.pins.wck_c = Bits::known(3);
    b.poke(b.t0);
    if mr11 != 0 {
        b.mrw(11, mr11);
    }
    if mode2 {
        b.mrw(13, 0x40);
    }
    b.mrw(16, 0x10);
    b.dmi_extra = Some(0);
    b
}

#[test]
fn mode2_drives_dq_only_in_the_ca_window_mode1_always() {
    for mode2 in [false, true] {
        let mut b = bench(mode2, 0);
        b.dq_extra = Some(0x80);
        let t7 = b.t0;
        let tc = t7 + 480 * Q;
        let (hi, lo) = (tc - 250_000 - Q / 2, tc + 40_000);
        b.events.insert(hi - 5_000, (0x80 | 0x2a, 0));
        b.events.insert(hi, (0x80 | 0x2a, 1));
        b.events.insert(lo, (0x80 | 0x2a, 0));
        let probes = [t7 + 100_000, tc - 2 * Q + 100, tc + 5 * Q + 100, lo - 1_000, lo + 2 * Q + 100];
        for p in probes {
            b.probe(p);
        }
        b.tick(false, 0, 0);
        while b.t0 < tc {
            b.tick(false, 0, 0);
        }
        b.tick(true, 0x2a, 0x15);
        while b.t0 < lo + 8 * Q {
            b.tick(false, 0, 0);
        }
        let oe = |t: u64| b.probed(t).dq_oe & 0x7f;
        if mode2 {
            assert_eq!(oe(probes[0]), 0, "no output before the first CA command");
            assert_eq!(oe(probes[1]), 0);
            assert_eq!(oe(probes[2]), 0x7f, "DQ[6:0] drive the captured CA after the CS-high sample");
            assert_eq!(b.probed(probes[2]).dq.val & 0x7f, 0x2a);
            assert_eq!(oe(probes[3]), 0x7f, "until DMI[0] is low");
            assert_eq!(oe(probes[4]), 0, "DMI[0] low turns the output off");
        } else {
            assert_eq!(oe(probes[0]), 0x7f, "mode 1 drives from DQ7 high");
        }
    }
}

/// With non-target ODT on (MR11 OP[3]) the termination rests on the NT value and is turned off within tCBTODTOFF (20 ns) of DQ7 high.
#[test]
fn cbt_turns_the_data_bus_termination_off_within_tcbtodtoff() {
    for mode2 in [false, true] {
        let mut b = bench(mode2, 0b1000);
        b.dq_extra = Some(0x80);
        let t7 = b.t0;
        b.probe(t7 - 1);
        b.probe(t7);
        b.probe(t7 + 20_000 - 1);
        b.probe(t7 + 20_000);
        b.tick(false, 0, 0);
        while b.t0 < t7 + 40 * Q {
            b.tick(false, 0, 0);
        }
        // the die is evaluated at the first slot of the tick: DQ7 is seen at t7
        assert_eq!((b.probed(t7 - 1).odt_dq, b.probed(t7 - 1).odt_dq_nt), (OdtState::On, true), "before DQ7");
        assert_eq!(b.probed(t7).odt_dq, OdtState::TurningOff);
        assert_eq!(b.probed(t7 + 20_000 - 1).odt_dq, OdtState::TurningOff, "tCBTODTOFF - 1 ps");
        assert_eq!(b.probed(t7 + 20_000).odt_dq, OdtState::HiZ, "tCBTODTOFF");
    }
}
