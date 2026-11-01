// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Variables that `/*verilator tracing_off*/` takes out of the waveform.
//!
//! Verilator: `verilog.l` (`tracing_off`/`tracing_on` tokens), `V3LinkParse.cpp` (`m_tracingOff`:
//! a `PRAGMA` node switches the flag for the declarations that follow it in the module, and the
//! flag ends with the module). This crate has no IR dependency, so the result is a list of
//! `(module, variable names)` the driver applies to `VarAttrs.no_trace`.
//!
//! Departures: the elaborated design records no declaration positions, so a variable counts as
//! declared in an off region when its name is first mentioned there, after the module header
//! (a non-ANSI port named in the header is declared by its later `input`/`output` line); a cell
//! instantiated in an off region is still traced.

use crate::src_text::{is_ident_byte, mask_comments};
use carc_options::options::Options;

/// Variables of one module that stay out of the waveform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub module: String,
    pub vars: Vec<String>,
}

/// The entries of every source file of `opts`.
pub fn collect(opts: &Options) -> Vec<Entry> {
    let mut out = Vec::new();
    for f in crate::compile::resolved_files(opts) {
        if let Ok(src) = std::fs::read_to_string(&f) {
            scan_source(&src, &mut out);
        }
    }
    out
}

/// Each `tracing_off` / `tracing_on` meta-comment as `(byte offset, is_off)`, in order.
fn pragmas(src: &str) -> Vec<(usize, bool)> {
    let mut v = Vec::new();
    for open in ["/*", "//"] {
        let mut from = 0;
        while let Some(i) = src[from..].find(open) {
            let p = from + i;
            from = p + 2;
            let Some(rest) = src[p + 2..].trim_start().strip_prefix("verilator") else {
                continue;
            };
            let rest = rest.trim_start();
            if rest.starts_with("tracing_off") {
                v.push((p, true));
            } else if rest.starts_with("tracing_on") {
                v.push((p, false));
            }
        }
    }
    v.sort_unstable();
    v
}

/// Offset just past the module header (`module m #(...) (...);`) starting at `s`.
fn header_end(m: &str, s: usize, end: usize) -> usize {
    let b = m.as_bytes();
    let mut depth = 0i32;
    for (i, &c) in b.iter().enumerate().take(end).skip(s) {
        match c {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b';' if depth <= 0 => return i + 1,
            _ => {}
        }
    }
    end
}

fn scan_source(src: &str, out: &mut Vec<Entry>) {
    if !src.contains("tracing_o") {
        return;
    }
    let m = mask_comments(src);
    let marks = pragmas(src);
    for (module, mstart, mend) in crate::public_spec::module_ranges(&m) {
        // Off intervals of this module, in source order.
        let mut off: Vec<(usize, usize)> = Vec::new();
        let mut from: Option<usize> = None;
        for &(p, is_off) in marks.iter().filter(|(p, _)| (mstart..mend).contains(p)) {
            match (is_off, from) {
                (true, None) => from = Some(p),
                (false, Some(s)) => {
                    off.push((s, p));
                    from = None;
                }
                _ => {}
            }
        }
        if let Some(s) = from {
            off.push((s, mend));
        }
        if off.is_empty() {
            continue;
        }
        let b = m.as_bytes();
        let mut seen = std::collections::HashSet::new();
        let mut vars = Vec::new();
        let mut i = header_end(&m, mstart, mend);
        while i < mend {
            if !is_ident_byte(b[i]) || b[i].is_ascii_digit() {
                i += 1;
                continue;
            }
            let st = i;
            while i < mend && is_ident_byte(b[i]) {
                i += 1;
            }
            let word = &m[st..i];
            if seen.insert(word) && off.iter().any(|(s, e)| (*s..*e).contains(&st)) {
                vars.push(word.to_owned());
            }
        }
        out.push(Entry { module, vars });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_first_mentioned_in_an_off_region() {
        let src = "module a(x);\n  input x;\n  reg p;\n  /*verilator tracing_off*/\n  reg y;\n  /*verilator tracing_on*/\n  reg z;\n  assign p = y;\nendmodule\nmodule b(clk);\n  /* verilator tracing_off */\n  input clk;\n  reg [7:0] cyc;\nendmodule\n";
        let mut v = Vec::new();
        scan_source(src, &mut v);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].module, "a");
        assert!(v[0].vars.contains(&"y".to_string()), "{v:?}");
        assert!(!v[0].vars.contains(&"z".to_string()), "{v:?}");
        assert!(!v[0].vars.contains(&"p".to_string()), "{v:?}");
        assert!(v[1].vars.contains(&"clk".to_string()), "{v:?}");
        assert!(v[1].vars.contains(&"cyc".to_string()), "{v:?}");
    }
}
