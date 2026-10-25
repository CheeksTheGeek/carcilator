// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Compiles `tests/c/user_dpi.c` (a hand-written DPI C file that includes the vendored
//! `svdpi.h`) and links it into this crate's *test* binaries only.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=tests/c/user_dpi.c");
    println!("cargo:rerun-if-changed=include/svdpi.h");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    cc::Build::new()
        .file("tests/c/user_dpi.c")
        .include("include")
        .warnings(true)
        .cargo_metadata(false)
        .out_dir(&out)
        .compile("dpi_user_c");
    println!(
        "cargo:rustc-link-arg-tests={}",
        out.join("libdpi_user_c.a").display()
    );
}
