// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Developer tool: does the native generator take the static path for these files?
//! `cargo run -p carc-codegen-native --example static_report -- [--four-state] a.sv b.sv ...`
//! Prints one line per file: `name  static_units=N` or the reason it fell back / was rejected.
use std::path::Path;

fn main() {
    let mut extra: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    for a in std::env::args().skip(1) {
        if a.starts_with("--") {
            extra.push(a);
        } else {
            files.push(a);
        }
    }
    let tmp = std::env::temp_dir().join("carc-static-report");
    for f in files {
        let mut a = vec!["--binary".to_string()];
        a.extend(extra.iter().cloned());
        a.push(f.clone());
        let name = Path::new(&f)
            .file_stem()
            .map_or(f.clone(), |s| s.to_string_lossy().into_owned());
        let Ok(opts) = carc_options::options::Options::parse(&a) else {
            println!("{name:24} options error");
            continue;
        };
        let mut diag = carc_util::Diag::new_buffered();
        let Some(sd) = carc_front::compile(&opts, &mut diag) else {
            println!("{name:24} front-end error");
            continue;
        };
        if diag.error_count() != 0 {
            println!("{name:24} front-end errors");
            continue;
        }
        let mut d = carc_elab::elaborate(&sd, &mut diag);
        if diag.error_count() != 0 {
            println!("{name:24} elaboration errors");
            continue;
        }
        carc_opt::optimize(&mut d, &carc_opt::Options::default());
        let go = carc_codegen_native::GenOptions {
            crate_prefix: name.replace(|c: char| !c.is_ascii_alphanumeric(), "_"),
            ..Default::default()
        };
        let reasons = {
            let an = carc_analyze::analyze_design(&d, Default::default());
            let sc = carc_schedule::schedule(&d, &an, &Default::default());
            let mut v: Vec<String> = sc
                .dynamic
                .iter()
                .map(|u| format!("{:?}", u.reasons))
                .collect();
            v.sort();
            v.dedup();
            v.join(" ")
        };
        match carc_codegen_native::generate(&d, &go, &tmp.join(&name)) {
            Ok(r) if r.static_units > 0 => println!(
                "{name:24} STATIC units={} ops={} [dyn: {reasons}]",
                r.static_units, r.static_ops
            ),
            Ok(r) => println!(
                "{name:24} kernel   {} [dyn: {reasons}]",
                r.static_why.unwrap_or_else(|| "nothing static".into())
            ),
            Err(e) => println!("{name:24} REJECTED {e} [dyn: {reasons}]"),
        }
    }
}
