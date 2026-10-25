// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `$test$plusargs` and `$value$plusargs`: `VerilatedContextImp::argPlusMatch`
//! (`include/verilated.cpp:3590-3607`), `VL_TESTPLUSARGS_I`, `VL_VALUEPLUSARGS_INW`,
//! `VL_VALUEPLUSARGS_INN`, `vl_mc_scan_plusargs` (`verilated.cpp:2418-2540`).
//!
//! As in Verilator, calling any of them before [`Context::command_args`] is a one-time
//! fatal error (reported at file `unknown`, line 0).

use crate::context::{Context, FileLine};
use crate::scanf::{based, clean};
use std::ffi::CString;

impl Context {
    /// `argPlusMatch`: the first `+arg` whose text after the `+` starts with `prefix`, or
    /// an empty string.
    pub fn arg_plus_match(&mut self, prefix: &str) -> String {
        if !self.args_loaded {
            self.args_loaded = true; // Complain only once
            self.fatal(
                FileLine::new("unknown", 0),
                "%Error: Verilog called $test$plusargs or $value$plusargs without testbench C \
                 first calling Verilated::commandArgs(argc,argv).",
            );
        }
        for a in &self.command_args {
            if a.starts_with('+') && a.as_bytes()[1..].starts_with(prefix.as_bytes()) {
                return a.clone();
            }
        }
        String::new()
    }

    /// `$test$plusargs(prefix)` (`VL_TESTPLUSARGS_I`).
    pub fn test_plusargs(&mut self, prefix: &str) -> bool {
        !self.arg_plus_match(prefix).is_empty()
    }

    /// `$value$plusargs(format, var)` into a packed variable of `rbits` bits
    /// (`VL_VALUEPLUSARGS_INW`). Returns whether a plusarg matched (and the format
    /// character was a known one); `out` is untouched when none matched.
    pub fn value_plusargs(&mut self, rbits: u32, format: &str, out: &mut [u64]) -> bool {
        let mut prefix = String::new();
        let mut in_pct = false;
        let mut fmt = b' ';
        for &c in format.as_bytes() {
            if !in_pct && c == b'%' {
                in_pct = true;
            } else if !in_pct {
                prefix.push(c as char);
            } else if c == b'0' {
            } else if c == b'%' {
                prefix.push('%');
                in_pct = false;
            } else {
                fmt = c;
                break;
            }
        }
        let m = self.arg_plus_match(&prefix);
        if m.is_empty() {
            return false;
        }
        let dp = &m.as_bytes()[1 + prefix.len()..];
        let n = crate::model::limbs(rbits);
        out[..n].fill(0);
        match fmt.to_ascii_lowercase() {
            b'd' => {
                let digits: Vec<u8> = dp.iter().copied().filter(|&b| b != b'_').collect();
                let mut v: i64 = 0;
                if let Ok(c) = CString::new(digits) {
                    // SAFETY: one `%ld` conversion into an i64.
                    unsafe {
                        libc::sscanf(c.as_ptr(), c"%30ld".as_ptr(), &mut v as *mut i64);
                    }
                }
                out[0] = v as u64;
            }
            b'b' => based(out, rbits, 1, dp, 0, dp.len()),
            b'o' => based(out, rbits, 3, dp, 0, dp.len()),
            b'h' | b'x' => based(out, rbits, 4, dp, 0, dp.len()),
            b's' => {
                let mut lsb = 0u32;
                for &b in dp.iter().rev() {
                    if lsb >= rbits {
                        break;
                    }
                    for k in 0..8 {
                        if lsb + k < rbits && (b >> k) & 1 != 0 {
                            out[((lsb + k) / 64) as usize] |= 1 << ((lsb + k) % 64);
                        }
                    }
                    lsb += 8;
                }
            }
            c @ (b'e' | b'f' | b'g') => {
                let mut t: f64 = 0.0;
                if let Ok(s) = CString::new(dp) {
                    let f = match c {
                        b'e' => c"%le",
                        b'f' => c"%lf",
                        _ => c"%lg",
                    };
                    // SAFETY: one double conversion into an f64.
                    unsafe {
                        libc::sscanf(s.as_ptr(), f.as_ptr(), &mut t as *mut f64);
                    }
                }
                out[0] = t.to_bits();
            }
            _ => return false, // Other simulators return 0 here and don't error out
        }
        clean(out, rbits);
        true
    }

    /// `$value$plusargs(format, string_var)` (`VL_VALUEPLUSARGS_INN`): the rest of the
    /// matching plusarg after the prefix.
    pub fn value_plusargs_str(&mut self, format: &str, out: &mut Vec<u8>) -> bool {
        let mut prefix = String::new();
        let mut in_pct = false;
        for &c in format.as_bytes() {
            if !in_pct && c == b'%' {
                in_pct = true;
            } else if !in_pct {
                prefix.push(c as char);
            } else if c == b'%' {
                prefix.push('%');
                in_pct = false;
            } else {
                break;
            }
        }
        let m = self.arg_plus_match(&prefix);
        if m.is_empty() {
            return false;
        }
        *out = m.as_bytes()[1 + prefix.len()..].to_vec();
        true
    }

    /// `vl_mc_scan_plusargs` (`$test$plusargs` for the MCD interface): the text after the
    /// prefix, or `None`.
    pub fn mc_scan_plusargs(&mut self, prefix: &str) -> Option<String> {
        let m = self.arg_plus_match(prefix);
        if m.is_empty() {
            None
        } else {
            Some(m[prefix.len() + 1..].to_owned())
        }
    }
}
