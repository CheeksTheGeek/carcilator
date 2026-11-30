// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// A chandle is `carcilator_dpi::native::Chandle(u64)` in a Rust DPI module (the DPI documentation of this Carcilator revision says
// "not supported yet"; the generated code does support it, with this type).
use carcilator_dpi::native::Chandle;

pub fn get_ctx(_cx: &mut crate::DpiCx<'_>, id: i32) -> Chandle {
    Chandle(u64::try_from(id).unwrap_or(0) + 0x1000)
}
pub fn use_ctx(h: Chandle, x: i32) -> i32 {
    (h.0 as i32) + x
}
