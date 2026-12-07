// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ECC transparency and error scrub (4.36): manual ECS needs MR14 OP[7], the ECS mode bits are frozen after the first operation.
use super::*;
use ddr5::command::mpc;

pub fn cases() -> Cases {
    let mut v: Cases = vec![];
    case!(v, "ECS(manual) needs MR14 OP[7]", [Rule::ecs_manual], |bad| {
        let mut b = ready(x8());
        if bad == 0 {
            b.mrw(14, 0x80);
            b.idle(60);
        }
        b.mpc(mpc::MANUAL_ECS);
        b.idle(n(&b, "tECSc") + 4);
        finish(b)
    });
    // 4.36.1: MR14 OP[7], OP[5] and MR15 OP[3] may not change after the first ECS operation unless MR14 OP[6] = 1 (or a RESET) follows
    case!(v, "ECS(mode change) MR14 OP[5]", [Rule::ecs_config], |bad| {
        let mut b = ready(x8());
        b.mrw(14, 0x80);
        b.idle(60);
        let c0 = b.cyc;
        b.mpc(mpc::MANUAL_ECS);
        let k = n(&b, "tECSc");
        gap(&mut b, c0, k);
        b.mrw(14, 0xa0); // row mode -> code word mode
        b.idle(60);
        if bad == 0 {
            b.mrw(14, 0xe0); // OP[6] = 1: reset the ECS counters
            b.idle(60);
            b.mrw(14, 0xa0);
            b.idle(60);
        }
        let c0 = b.cyc;
        b.mpc(mpc::MANUAL_ECS);
        let k = n(&b, "tECSc");
        gap(&mut b, c0, k);
        finish(b)
    });
    case!(v, "ECS(mode change) MR15 OP[3]", [Rule::ecs_config], |bad| {
        let mut b = ready(x8());
        b.mrw(14, 0x80);
        b.idle(60);
        let c0 = b.cyc;
        b.mpc(mpc::MANUAL_ECS);
        let k = n(&b, "tECSc");
        gap(&mut b, c0, k);
        b.mrw(15, 0x0b); // automatic ECS in self refresh
        b.idle(60);
        if bad == 0 {
            b.mrw(14, 0xc0);
            b.idle(60);
            b.mrw(14, 0x80);
            b.idle(60);
        }
        let c0 = b.cyc;
        b.mpc(mpc::MANUAL_ECS);
        let k = n(&b, "tECSc");
        gap(&mut b, c0, k);
        finish(b)
    });
    v
}
