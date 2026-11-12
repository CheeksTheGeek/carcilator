// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `$readmemh` / `$readmemb` / `$writememh` / `$writememb`: ports of `VlReadMem`,
//! `VlWriteMem`, `VL_READMEM_N` and `VL_WRITEMEM_N` (`include/verilated.cpp:2717-3043`,
//! `include/verilated_types.h:572-593`).
//!
//! Memories are slices of rows, each row `limbs(bits)` little-endian `u64` limbs. File
//! parsing keeps the C++ state machine exactly (comments `//`, `/* */`, `#`; `@addr`
//! directives; `_` ignored; x/z digits become random-reset bits per
//! [`Context::rand_reset_i`]; line numbers start at 0 and count `\n`).
//!
//! Diagnostics (all at `(filename, line)`): warning `$readmem file not found`, warning
//! `$readmem file ended before specified final address (IEEE 1800-2023 21.4)` (printed on
//! every `get` that reaches EOF, so twice when the last value has no trailing newline),
//! fatal `$readmem address contains 4-state characters`, `$readmemb (binary) file contains
//! hex characters`, `$readmem file syntax error`, `$readmem file address beyond bounds of
//! array`, `$writemem invalid address range`, `$writemem file not found`.
//!
//! Deliberate departure: `$writemem` addr-stamps (`@addr`) used only by associative arrays
//! are not ported (the `addrstamp` argument of `VlWriteMem::print` is always false for
//! `VL_WRITEMEM_N`).

use crate::context::{Context, FileLine};
use crate::model::limbs;
use libc::FILE;
use std::ffi::CString;

struct ReadMem {
    hex: bool,
    bits: u32,
    end: u64,
    descending: bool,
    fp: *mut FILE,
    addr: u64,
    linenum: i32,
    any_addr: bool,
    /// An `@address` was read since the last value returned / the address of the value last
    /// returned came from one.
    fresh: bool,
    last_fresh: bool,
}

impl ReadMem {
    /// `VlReadMem::get`.
    fn get(&mut self, ctx: &mut Context, filename: &str, value: &mut Vec<u8>) -> Option<u64> {
        value.clear();
        let mut in_data = false;
        let mut ignore_to_eol = false;
        let mut ignore_to_comment = false;
        let mut reading_address = false;
        let mut last = i32::from(b' ');
        loop {
            // SAFETY: `fp` is an open stream owned by this reader.
            let mut c = unsafe { libc::fgetc(self.fp) };
            if c == libc::EOF {
                break;
            }
            let b = c as u8;
            let is_bin4 = matches!(b, b'0' | b'1' | b'x' | b'X' | b'z' | b'Z');
            let is_hex2 = b.is_ascii_hexdigit();
            let is_hex4 = is_hex2 || is_bin4;
            if c == i32::from(b'_') {
                continue;
            }
            if in_data && !is_hex4 {
                // SAFETY: as above.
                unsafe { libc::ungetc(c, self.fp) };
                let a = self.addr;
                self.last_fresh = std::mem::take(&mut self.fresh);
                self.addr = if self.descending {
                    a.wrapping_sub(1)
                } else {
                    a.wrapping_add(1)
                };
                return Some(a);
            }
            let fl = |l: i32| FileLine::new(filename, l);
            if c == i32::from(b'\n') {
                self.linenum += 1;
                ignore_to_eol = false;
                reading_address = false;
            } else if matches!(b, b'\t' | b' ' | b'\r' | 0x0c) {
                reading_address = false;
            } else if ignore_to_comment && last == i32::from(b'*') && c == i32::from(b'/') {
                ignore_to_comment = false;
                reading_address = false;
            } else if !ignore_to_eol && !ignore_to_comment {
                if last == i32::from(b'/') && c == i32::from(b'*') {
                    ignore_to_comment = true;
                } else if last == i32::from(b'/') && c == i32::from(b'/') {
                    ignore_to_eol = true;
                } else if c == i32::from(b'/') {
                } else if c == i32::from(b'#') {
                    ignore_to_eol = true;
                } else if c == i32::from(b'@') {
                    reading_address = true;
                    self.any_addr = true;
                    self.fresh = true;
                    self.addr = 0;
                } else if reading_address && is_hex2 {
                    let l = b.to_ascii_lowercase();
                    let v = if l >= b'a' { l - b'a' + 10 } else { l - b'0' };
                    self.addr = (self.addr << 4).wrapping_add(u64::from(v));
                    c = i32::from(l);
                } else if reading_address && is_hex4 {
                    ctx.fatal(
                        fl(self.linenum),
                        "$readmem address contains 4-state characters",
                    );
                } else if is_hex4 {
                    in_data = true;
                    value.push(b);
                    if !self.hex && !is_bin4 {
                        ctx.fatal(
                            fl(self.linenum),
                            "$readmemb (binary) file contains hex characters",
                        );
                    }
                } else {
                    ctx.fatal(fl(self.linenum), "$readmem file syntax error");
                }
            }
            last = c;
        }
        let before_end = if self.descending {
            self.addr >= self.end
        } else {
            self.addr <= self.end
        };
        if self.end != !0 && before_end && !self.any_addr {
            ctx.warn(
                FileLine::new(filename, self.linenum),
                "$readmem file ended before specified final address (IEEE 1800-2023 21.4)",
            );
        }
        if in_data {
            self.last_fresh = std::mem::take(&mut self.fresh);
            Some(self.addr)
        } else {
            None
        }
    }

    /// `VlReadMem::setData`.
    fn set_data(&self, ctx: &mut Context, row: &mut [u64], rhs: &[u8]) {
        let shift = if self.hex { 4 } else { 1 };
        let mut innum = false;
        for &i in rhs {
            let c = i.to_ascii_lowercase();
            let value = if c == b'x' || c == b'z' {
                u64::from(ctx.rand_reset_i(if self.hex { 4 } else { 1 }))
            } else if c >= b'a' {
                u64::from(c - b'a' + 10)
            } else {
                u64::from(c - b'0')
            };
            if !innum {
                row.fill(0);
            }
            // Shift the whole row left by `shift`, add the digit, mask to width.
            for k in (1..row.len()).rev() {
                row[k] = (row[k] << shift) | (row[k - 1] >> (64 - shift));
            }
            row[0] = (row[0] << shift).wrapping_add(value);
            crate::scanf::clean(row, self.bits);
            innum = true;
        }
    }
}

impl Context {
    /// `VL_READMEM_N`: `$readmemh` (`hex`) or `$readmemb` into `mem` (`depth` rows from
    /// index `array_lsb`), reading addresses `start..=end` (`end == !0` if unspecified).
    #[allow(clippy::too_many_arguments)]
    pub fn readmem(
        &mut self,
        hex: bool,
        bits: u32,
        depth: u64,
        array_lsb: i32,
        filename: &str,
        mem: &mut [u64],
        mut start: u64,
        end: u64,
        lrm: bool,
    ) {
        if start < array_lsb as u64 {
            start = array_lsb as u64;
        }
        let Ok(cname) = CString::new(filename) else {
            self.warn(FileLine::new(filename, 0), "$readmem file not found");
            return;
        };
        // SAFETY: valid C strings.
        let fp = unsafe { libc::fopen(cname.as_ptr(), c"r".as_ptr()) };
        if fp.is_null() {
            // The Verilog source file name is not known here, as in Verilator.
            self.warn(FileLine::new(filename, 0), "$readmem file not found");
            return;
        }
        let mut r = ReadMem {
            hex,
            bits,
            end,
            descending: start > end,
            fp,
            addr: start,
            linenum: 0,
            any_addr: false,
            fresh: false,
            last_fresh: false,
        };
        let row = limbs(bits);
        // IEEE 1800-2023 21.4: the addresses the task may load.
        let arr_hi = (array_lsb as u64).wrapping_add(depth).wrapping_sub(1);
        let (lo, hi) = if end == !0 {
            (start.min(arr_hi), arr_hi)
        } else {
            (
                start.min(end).max(array_lsb as u64),
                start.max(end).min(arr_hi),
            )
        };
        let mut value = Vec::new();
        while let Some(addr) = r.get(self, filename, &mut value) {
            if lrm && (addr < lo || addr > hi) {
                if r.last_fresh {
                    self.print_warn_error(
                        "%Error",
                        FileLine::new(filename, r.linenum),
                        "$readmem file address outside the specified range (IEEE 1800-2023 21.4)",
                    );
                } else if !r.any_addr {
                    self.warn(
                        FileLine::new(filename, r.linenum),
                        "$readmem file has more data than the specified range (IEEE 1800-2023 21.4)",
                    );
                }
                break;
            }
            if addr < array_lsb as u64 || addr >= (array_lsb as u64).wrapping_add(depth) {
                self.fatal(
                    FileLine::new(filename, r.linenum),
                    "$readmem file address beyond bounds of array",
                );
            } else {
                let entry = (addr - array_lsb as u64) as usize;
                r.set_data(self, &mut mem[entry * row..entry * row + row], &value);
            }
        }
        // SAFETY: opened above, closed once.
        unsafe { libc::fclose(fp) };
    }

    /// `VL_WRITEMEM_N`: `$writememh` / `$writememb` of rows `start..=end`.
    #[allow(clippy::too_many_arguments)]
    pub fn writemem(
        &mut self,
        hex: bool,
        bits: u32,
        depth: u64,
        array_lsb: i32,
        filename: &str,
        mem: &[u64],
        start: u64,
        end: u64,
    ) {
        let addr_max = (array_lsb as u64).wrapping_add(depth).wrapping_sub(1);
        let descending = start > end;
        let lsb = array_lsb as u64;
        let start = start.max(lsb).min(addr_max);
        let end = end.max(lsb).min(addr_max);
        if if descending { start < end } else { start > end } {
            self.fatal(
                FileLine::new(filename, 0),
                "$writemem invalid address range",
            );
            return;
        }
        let Ok(cname) = CString::new(filename) else {
            self.fatal(FileLine::new(filename, 0), "$writemem file not found");
            return;
        };
        // SAFETY: valid C strings.
        let fp = unsafe { libc::fopen(cname.as_ptr(), c"w".as_ptr()) };
        if fp.is_null() {
            self.fatal(FileLine::new(filename, 0), "$writemem file not found");
            return;
        }
        let row = limbs(bits);
        let count = (if descending { start - end } else { end - start }) + 1;
        let mut text = Vec::new();
        for i in 0..count {
            let addr = if descending { start - i } else { start + i };
            let off = (addr - lsb) as usize;
            let mut w = mem[off * row..off * row + row].to_vec();
            crate::scanf::clean(&mut w, bits);
            if hex {
                text.extend_from_slice(crate::model::to_hex(&w, bits).as_bytes());
            } else {
                for b in (0..bits).rev() {
                    text.push(b'0' + ((w[(b / 64) as usize] >> (b % 64)) & 1) as u8);
                }
            }
            text.push(b'\n');
        }
        // SAFETY: open stream, valid slice; closed once.
        unsafe {
            libc::fwrite(text.as_ptr().cast(), 1, text.len(), fp);
            libc::fclose(fp);
        }
    }
}
