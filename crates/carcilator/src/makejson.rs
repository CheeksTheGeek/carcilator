// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--make json`: `<Mdir>/<prefix>.json`, a description of the build for other build tools.
//!
//! Verilator reads: `V3EmitMkJson.cpp:80-` (`--make json` writes `<prefix>.json`: `version` (the
//! schema version, 1), the generated sources and the flags the C++ build needs; CMake's `verilate()`
//! consumes it). The Rust equivalent describes the cargo build instead: there are no object files to
//! list, and `version` names the driver (the schema is this file's, see below).
//!
//! Layout (`version` is the schema version, as in Verilator's; schema 1 of this file):
//!
//! * `system.carcilator`: driver name and version; `system.cargo`: the build tool.
//! * `options`: `prefix`, `top_module`, `mdir`, `exe` (name of the executable the run installs,
//!   null for a library or a verilation only), `lib_create` (library name or null), `trace` (a
//!   waveform format name or null), `vpi`, `timing` (booleans), `jobs` (`-j`/`--build-jobs`, null
//!   when not given).
//! * `sources.design`: the design files; `sources.user_classes`: C/C++/Rust files named on the
//!   command line.
//! * `build.tool` (`cargo`), `build.manifest` (the generated workspace's `Cargo.toml`, present once
//!   a run generated it), `build.package`, `build.profile`.

use crate::options::Options;

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn opt(s: &str) -> String {
    if s.is_empty() {
        "null".to_owned()
    } else {
        esc(s)
    }
}

/// The JSON text for a run with `opts` and the prefix `prefix`.
pub fn render(opts: &Options, prefix: &str) -> String {
    let mdir = std::path::Path::new(&opts.mdir);
    let manifest = mdir.join(format!(".{prefix}_rsn")).join("Cargo.toml");
    let exe = if opts.binary || opts.exe || opts.main {
        if opts.exe_name.is_empty() {
            prefix.to_owned()
        } else {
            opts.exe_name.clone()
        }
    } else {
        String::new()
    };
    let trace = if opts.trace_enabled_fst {
        "fst"
    } else if opts.trace_enabled_saif {
        "saif"
    } else if opts.trace_enabled_vcd || opts.trace {
        "vcd"
    } else {
        ""
    };
    let sources = opts
        .files
        .iter()
        .map(|f| esc(f))
        .collect::<Vec<_>>()
        .join(", ");
    let jobs = if opts.build_jobs_given {
        opts.build_jobs.to_string()
    } else {
        "null".to_owned()
    };
    let user = opts
        .cpp_files
        .iter()
        .chain(opts.rs_files.iter())
        .map(|f| esc(f))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "{{\n  \"version\": 1,\n  \"system\": {{\n    \"carcilator\": {},\n    \"cargo\": \"cargo\"\n  }},\n  \"options\": {{\n    \"prefix\": {},\n    \"top_module\": {},\n    \"mdir\": {},\n    \"exe\": {},\n    \"lib_create\": {},\n    \"trace\": {},\n    \"vpi\": {},\n    \"timing\": {},\n    \"jobs\": {}\n  }},\n  \"sources\": {{\n    \"design\": [{}],\n    \"user_classes\": [{}]\n  }},\n  \"build\": {{\n    \"tool\": \"cargo\",\n    \"manifest\": {},\n    \"package\": \"n_top\",\n    \"profile\": \"release\"\n  }}\n}}\n",
        esc(&format!("Carcilator {}", env!("CARGO_PKG_VERSION"))),
        esc(prefix),
        opt(&opts.top_module),
        esc(&opts.mdir),
        opt(&exe),
        opt(&opts.lib_create),
        opt(trace),
        opts.flag("vpi"),
        opts.timing == Some(true),
        jobs,
        sources,
        user,
        esc(&manifest.display().to_string()),
    )
}

/// Write `<Mdir>/<prefix>.json` when `--make json` was given.
///
/// # Errors
/// The `%Error` text of an I/O failure.
pub fn write(opts: &Options, prefix: &str) -> Result<(), String> {
    if opts.string("make") != "json" {
        return Ok(());
    }
    let path = std::path::Path::new(&opts.mdir).join(format!("{prefix}.json"));
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(&path, render(opts, prefix))
        .map_err(|e| format!("%Error: Can't write file: {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_has_version_and_cargo_build() {
        let o = Options::parse(&[
            "--make".into(),
            "json".into(),
            "--cc".into(),
            "a\"b.v".into(),
        ])
        .expect("options");
        let t = render(&o, "Va");
        assert!(t.contains("\"version\": 1"), "{t}");
        assert!(t.contains("\"carcilator\": \"Carcilator "), "{t}");
        assert!(t.contains("\"tool\": \"cargo\""), "{t}");
        assert!(t.contains("a\\\"b.v"), "{t}");
        assert!(t.contains("\"exe\": null"), "{t}");
    }
}
