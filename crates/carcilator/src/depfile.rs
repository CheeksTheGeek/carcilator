// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `<Mdir>/<prefix>__ver.d`: the make-syntax dependency file of a run, for build tools.
//!
//! Verilator reads: `V3File.cpp` (`V3File::writeDepend`: `<outputs> : <build-dep-bin> <inputs>
//! <build-dep-bin>` and one empty target per input, so a deleted input does not stop `make`),
//! `V3Options.cpp` (`--build-dep-bin`: the tool whose change must re-run the verilation).
//! Departures: the inputs are the design files on the command line (and those `-f` files named);
//! files pulled in by `` `include `` or `-y` are not listed. The outputs are the files in `<Mdir>`
//! at the end of the run. A change of the generated Rust workspace needs no dependency tracking:
//! cargo decides what to rebuild.

use crate::options::Options;

/// The dependency file text for `prefix` with the output names `outputs`.
pub fn render(opts: &Options, outputs: &[String]) -> String {
    let bin = opts.string("build-dep-bin");
    let abs = |f: &str| {
        std::fs::canonicalize(f).map_or_else(|_| f.to_owned(), |p| p.display().to_string())
    };
    let inputs: Vec<String> = opts.files.iter().map(|f| abs(f)).collect();
    let mut s = String::new();
    s.push_str(&outputs.join(" "));
    s.push_str("  :");
    if !bin.is_empty() {
        s.push(' ');
        s.push_str(bin);
    }
    for i in &inputs {
        s.push(' ');
        s.push_str(i);
    }
    if !bin.is_empty() {
        s.push(' ');
        s.push_str(bin);
    }
    s.push_str("\n\n");
    for i in inputs
        .iter()
        .map(String::as_str)
        .chain((!bin.is_empty()).then_some(bin))
    {
        s.push_str(i);
        s.push_str(":\n");
    }
    s
}

/// Write `<Mdir>/<prefix>__ver.d` after a run that produced output.
///
/// # Errors
/// The `%Error` text of an I/O failure.
pub fn write(opts: &Options, prefix: &str) -> Result<(), String> {
    if opts.lint_only || opts.flag("json-only") || opts.flag("E") || opts.flag("dpi-hdr-only") {
        return Ok(());
    }
    let mdir = std::path::Path::new(&opts.mdir);
    let name = format!("{prefix}__ver.d");
    // A run that wrote nothing into `-Mdir` (a verilation of a design without outputs that
    // needs none) has nothing to depend on.
    if !mdir.is_dir() {
        return Ok(());
    }
    let mut outs: Vec<String> = std::fs::read_dir(mdir)
        .map_err(|e| format!("%Error: Can't read {}: {e}", mdir.display()))?
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| mdir.join(e.file_name()).display().to_string())
        .collect();
    let me = mdir.join(&name).display().to_string();
    if !outs.contains(&me) {
        outs.push(me);
    }
    outs.sort();
    let path = mdir.join(&name);
    std::fs::write(&path, render(opts, &outs))
        .map_err(|e| format!("%Error: Can't write file: {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depfile_lists_outputs_inputs_and_phony_targets() {
        let o = Options::parse(&[
            "--build-dep-bin".into(),
            "path_to_exe".into(),
            "--cc".into(),
            "x.v".into(),
        ])
        .expect("options");
        let t = render(&o, &["o/Vx.mk".to_owned()]);
        assert!(t.starts_with("o/Vx.mk  : path_to_exe "), "{t}");
        assert!(t.trim_end().ends_with("path_to_exe:"), "{t}");
        assert!(t.contains("x.v:\n"), "{t}");
    }
}
