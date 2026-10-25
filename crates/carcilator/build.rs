// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Export the executable's symbols dynamically: user DPI shared objects, `dlopen`ed at run time,
//! resolve `svGetScope`, `svSize`, ... (the `carcilator-dpi` C ABI) against the host process.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-link-arg-bins=-Wl,--export-dynamic");
}
