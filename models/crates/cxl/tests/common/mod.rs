// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Shared helpers of the cxl tests.
#![allow(dead_code)]

use cxl::flex::*;

pub const DEV_CAPS: u32 = bits::IO | bits::MEM | bits::CACHE | bits::CXL68 | bits::SHB | bits::LOPT | bits::PBR;
pub const HOST_CAPS: u32 = bits::IO | bits::MEM | bits::CACHE | bits::CXL68 | bits::SHB | bits::LOPT | bits::PBR;

/// Train a Downstream Port and an Upstream Port back to back and return the checker, the DP and the UP.
pub fn train(dp_caps: u32, up_caps: u32, ctx: Ctx, f: FlexFaults) -> (FlexChecker, FlexPort, FlexPort) {
    let mut dp = FlexPort::new(Dir::Dn, dp_caps, ctx);
    let mut up = FlexPort::new(Dir::Up, up_caps, ctx);
    dp.faults = f;
    up.faults = f;
    let mut chk = FlexChecker::new(ctx, dp_caps);
    run_b2b(&mut dp, &mut up, &mut chk, 400);
    (chk, dp, up)
}

pub mod linkneg;

pub mod ioneg;

pub mod tlneg;

pub mod hdmneg;
pub mod swneg;
pub mod swcases;
pub mod mfdcases;
pub mod swbench;
pub mod dllneg;
pub mod retryneg;
pub mod idneg;
