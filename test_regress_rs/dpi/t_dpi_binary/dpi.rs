// Rust DPI module for t/t_dpi_binary.v (port of t_dpi_binary_c.cpp).
// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0

pub fn dpic_final(_cx: &mut crate::DpiCx<'_>) {
    println!("dpic_final:");
    println!("*-* All Finished *-*");
}
