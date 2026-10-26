// Rust DPI module for t/t_dpi_imp_gen.v. SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0

pub fn dpi_genvarTest(cx: &mut crate::DpiCx<'_>) {
    println!("scope name : {}", cx.scope());
}
