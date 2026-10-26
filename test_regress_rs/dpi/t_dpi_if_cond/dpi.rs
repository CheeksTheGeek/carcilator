// Rust DPI module for t/t_dpi_if_cond.v. SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0

pub fn dpii_increment(_cx: &mut crate::DpiCx<'_>, counter: &mut i32) -> i32 {
    *counter += 1;
    0
}
