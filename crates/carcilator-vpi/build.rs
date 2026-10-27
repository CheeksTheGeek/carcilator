// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Compiles `c/shim.c`: the C-variadic VPI functions (`vpi_printf`, `vpi_mcd_printf`,
//! `vpi_control`, ...) that stable Rust cannot define. They format into a buffer and call
//! back into the Rust implementation.

fn main() {
    println!("cargo:rerun-if-changed=c/shim.c");
    cc::Build::new()
        .file("c/shim.c")
        .warnings(true)
        .compile("carc_vpi_shim");
}
