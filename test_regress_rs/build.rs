// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Generates the registry: one `#[path]` module per `t/<test>.rs` and `lookup`.
use std::fmt::Write as _;
use std::path::PathBuf;

fn main() {
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let t = root.join("t");
    println!("cargo:rerun-if-changed={}", t.display());
    let mut names: Vec<String> = std::fs::read_dir(&t)
        .unwrap()
        .filter_map(|e| {
            let p = e.ok()?.path();
            (p.extension()? == "rs").then(|| p.file_stem().unwrap().to_string_lossy().into_owned())
        })
        .collect();
    names.sort();
    let mut s = String::new();
    for n in &names {
        let _ = writeln!(
            s,
            "#[allow(clippy::all, unused)]\n#[path = {:?}]\npub mod {n};",
            t.join(format!("{n}.rs")).display().to_string()
        );
    }
    s.push_str("\n/// Names of all ported testbenches.\npub const PORTED: &[&str] = &[\n");
    for n in &names {
        let _ = writeln!(s, "    {n:?},");
    }
    s.push_str("];\n\n/// The port of `t/<stem>.cpp`, instantiated for model type `M`.\n");
    s.push_str("pub fn lookup<M: crate::Dut + 'static>(stem: &str) -> Option<crate::PortFn> {\n    match stem {\n");
    for n in &names {
        let _ = writeln!(s, "        {n:?} => Some({n}::run::<M>),");
    }
    s.push_str("        _ => None,\n    }\n}\n");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("registry.rs");
    std::fs::write(out, s).unwrap();
}
