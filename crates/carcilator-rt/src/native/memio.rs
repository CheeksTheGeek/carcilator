// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `$readmemh`/`$readmemb` for generated models: a port of `carc-interp`'s `read_mem` and
//! `MemScan` (`sys.rs`), which follow `VlReadMem` (verilated.cpp). The generated code stores the
//! returned `(address, value)` pairs into the memory with its ordinary element store, so change
//! notification and the driver rules are the generated model's own.

use super::bitvec::{Bit, BitVec};
use super::dynv::Value;
use super::kernel::Kernel;
use crate::context::FileLine;

/// `VlReadMem::get` (verilated.cpp): the `$readmem` file scanner, one character at a time.
struct MemScan<'t> {
    text: &'t [u8],
    pos: usize,
    hex: bool,
    end: u64,
    descending: bool,
    addr: u64,
    any_addr: bool,
    /// An `@address` was read since the last value returned / the address of the value last
    /// returned came from one.
    fresh: bool,
    last_fresh: bool,
    line: u32,
    /// The "file ended before specified final address" warning, once seen.
    warning: Option<(u32, &'static str)>,
}

impl<'t> MemScan<'t> {
    fn new(text: &'t str, hex: bool, start: u64, end: u64) -> Self {
        MemScan {
            text: text.as_bytes(),
            pos: 0,
            hex,
            end,
            descending: start > end,
            addr: start,
            any_addr: false,
            fresh: false,
            last_fresh: false,
            line: 0, // m_linenum starts at 0 (verilated_types.h)
            warning: None,
        }
    }

    /// The next `(address, digits, line)`, `None` at the end of the file, or a fatal message.
    fn get(&mut self) -> Result<Option<(u64, String, u32)>, &'static str> {
        let mut value = String::new();
        let (mut in_data, mut ignore_eol, mut ignore_comment, mut reading_addr) =
            (false, false, false, false);
        let mut last = b' ';
        while self.pos < self.text.len() {
            let c = self.text[self.pos];
            let is_bin = matches!(c, b'0' | b'1' | b'x' | b'X' | b'z' | b'Z');
            let is_hex2 = c.is_ascii_hexdigit();
            let is_hex4 = is_hex2 || is_bin;
            self.pos += 1;
            if c == b'_' {
                continue;
            }
            if in_data && !is_hex4 {
                self.pos -= 1; // ungetc
                let a = self.addr;
                self.last_fresh = std::mem::take(&mut self.fresh);
                self.addr = if self.descending {
                    a.wrapping_sub(1)
                } else {
                    a.wrapping_add(1)
                };
                return Ok(Some((a, value, self.line)));
            }
            if c == b'\n' {
                self.line += 1;
                ignore_eol = false;
                reading_addr = false;
            } else if matches!(c, b'\t' | b' ' | b'\r' | 0x0c) {
                reading_addr = false;
            } else if ignore_comment && last == b'*' && c == b'/' {
                ignore_comment = false;
                reading_addr = false;
            } else if !ignore_eol && !ignore_comment {
                if last == b'/' && c == b'*' {
                    ignore_comment = true;
                } else if last == b'/' && c == b'/' {
                    ignore_eol = true;
                } else if c == b'/' {
                } else if c == b'#' {
                    ignore_eol = true;
                } else if c == b'@' {
                    reading_addr = true;
                    self.any_addr = true;
                    self.fresh = true;
                    self.addr = 0;
                } else if reading_addr && is_hex2 {
                    let d = u64::from((c.to_ascii_lowercase() as char).to_digit(16).unwrap_or(0));
                    self.addr = (self.addr << 4).wrapping_add(d);
                } else if reading_addr && is_hex4 {
                    return Err("$readmem address contains 4-state characters");
                } else if is_hex4 {
                    in_data = true;
                    value.push(c as char);
                    if !self.hex && !is_bin {
                        return Err("$readmemb (binary) file contains hex characters");
                    }
                } else {
                    return Err("$readmem file syntax error");
                }
            }
            last = c;
        }
        let before_end = if self.descending {
            self.addr >= self.end
        } else {
            self.addr <= self.end
        };
        if self.end != u64::MAX && before_end && !self.any_addr {
            self.warning = Some((
                self.line,
                "$readmem file ended before specified final address (IEEE 1800-2023 21.4)",
            ));
        }
        self.last_fresh = in_data && std::mem::take(&mut self.fresh);
        Ok(if in_data {
            Some((self.addr, value, self.line))
        } else {
            None
        })
    }
}

/// `$readmem` of `name` into a memory declared `[left:right]` of `w`-bit elements: the elements
/// the file assigns, in file order. A missing file warns and yields nothing; an address outside
/// the memory ends the run (`VL_READMEM_N`) after the elements before it.
#[allow(clippy::too_many_arguments)]
pub fn readmem<W>(
    k: &mut Kernel<W>,
    name: &[u8],
    hex: bool,
    start: Option<i64>,
    finish: Option<i64>,
    left: i32,
    right: i32,
    w: u32,
    assoc: bool,
    lrm: bool,
) -> Vec<(i64, BitVec)> {
    let name = String::from_utf8_lossy(name).into_owned();
    let mut out = Vec::new();
    let Ok(bytes) = std::fs::read(&name) else {
        // VlReadMem::VlReadMem
        k.ctx.print_warn_error(
            "%Warning",
            FileLine::new(&name, 0),
            "$readmem file not found",
        );
        return out;
    };
    let text: String = bytes.iter().map(|&c| c as char).collect();
    // An associative array takes entries at the file's addresses, with no declared range
    // (`VL_READMEM_N` for `VlAssocArray`).
    let lsb = if assoc { 0 } else { i64::from(left.min(right)) };
    let len = i64::from((left - right).unsigned_abs()) + 1;
    // VL_READMEM_N: `start` below the first row is the first row; `end` defaults to ~0.
    let start_u = start.map_or(lsb, |v| v.max(lsb)) as u64;
    let end_u = finish.map_or(u64::MAX, |v| v as u64);
    let mut scan = MemScan::new(&text, hex, start_u, end_u);
    let arr_hi = lsb + len - 1;
    let (lo, hi) = match finish {
        None => (start_u as i64, arr_hi),
        Some(f) => (
            (start_u as i64).min(f).max(lsb),
            (start_u as i64).max(f).min(arr_hi),
        ),
    };
    let mut fatal = None;
    while let Some((addr_u, tok, line)) = match scan.get() {
        Ok(v) => v,
        Err(msg) => {
            fatal = Some((scan.line, msg));
            None
        }
    } {
        let addr = addr_u as i64;
        if lrm && !assoc && (addr < lo || addr > hi) {
            // IEEE 1800-2023 21.4: words past the range are dropped and end the load; an `@address`
            // outside it is an error that ends the load.
            if scan.last_fresh {
                k.ctx.print_warn_error(
                    "%Error",
                    FileLine::new(&name, line as i32),
                    "$readmem file address outside the specified range (IEEE 1800-2023 21.4)",
                );
            } else if !scan.any_addr {
                k.ctx.print_warn_error(
                    "%Warning",
                    FileLine::new(&name, line as i32),
                    "$readmem file has more data than the specified range (IEEE 1800-2023 21.4)",
                );
            }
            break;
        }
        let d = (addr - i64::from(left)) * if left >= right { -1 } else { 1 };
        if !assoc && (d < 0 || d >= len) {
            // VL_READMEM_N: an address outside the array is fatal.
            fatal = Some((line, "$readmem file address beyond bounds of array"));
            break;
        }
        let mut b = BitVec::zero(w);
        let bpd = if hex { 4 } else { 1 };
        for (i, c) in tok.chars().rev().filter(|c| *c != '_').enumerate() {
            let digit = match c.to_ascii_lowercase() {
                'x' => Err(Bit::X),
                'z' => Err(Bit::Z),
                d => d.to_digit(16).ok_or(Bit::X),
            };
            for j in 0..bpd {
                let pos = (i as u32) * bpd + j;
                if pos >= w {
                    break;
                }
                b.set_bit(
                    pos,
                    match digit {
                        Ok(v) if (v >> j) & 1 == 1 => Bit::One,
                        Ok(_) => Bit::Zero,
                        Err(u) => u,
                    },
                );
            }
        }
        out.push((addr, b));
    }
    if let Some((line, msg)) = scan.warning.take() {
        k.ctx
            .print_warn_error("%Warning", FileLine::new(&name, line as i32), msg);
    }
    if let Some((line, msg)) = fatal {
        k.stop_run(&name, line as i32, msg);
    }
    out
}

/// One memory word as hex or binary digits (X and Z kept), most significant first
/// (`carc-interp` `mem_word_text`).
fn word_text(b: &BitVec, hex: bool) -> String {
    let mut out = String::new();
    let bpd = if hex { 4 } else { 1 };
    for d in (0..b.width().div_ceil(bpd)).rev() {
        let digit = b.sel(i64::from(d * bpd), bpd.min(b.width() - d * bpd));
        out.push(if digit.has_unknown() {
            // A digit that mixes X and Z prints X; all-Z prints z.
            if digit
                .unk_plane()
                .iter()
                .zip(digit.val_plane())
                .all(|(u, v)| u & v == *u)
            {
                'z'
            } else {
                'x'
            }
        } else {
            char::from_digit(digit.low_u64() as u32, 16).unwrap_or('0')
        });
    }
    out
}

/// `$writememh`/`$writememb` of `mem`, the whole array as a value: an unpacked array declared
/// `[left:right]` (rows in declaration order) or an associative array (entries sorted by key).
/// The file is always created, empty for an empty array (`VL_WRITEMEM_N`; `carc-interp`
/// `write_mem`).
#[allow(clippy::too_many_arguments)]
pub fn writemem<W>(
    k: &mut Kernel<W>,
    name: &[u8],
    hex: bool,
    start: Option<i64>,
    finish: Option<i64>,
    left: i32,
    right: i32,
    mem: &Value,
) {
    let name = String::from_utf8_lossy(name).into_owned();
    let mut out = String::new();
    match mem {
        Value::Map(m) => {
            // The entries inside [lo, hi] in key order (reverse when start > finish), an `@addr`
            // line wherever the address is not the next one.
            let (s0, e0) = (
                start.unwrap_or(0) as u64,
                finish.map_or(u64::MAX, |f| f as u64),
            );
            let (lo, hi) = (s0.min(e0), s0.max(e0));
            let mut ents: Vec<(u64, &BitVec)> = m
                .iter()
                .filter_map(|(key, v)| match (key, v) {
                    (Value::Bits(a), Value::Bits(b)) => Some((a.low_u64(), b)),
                    _ => None,
                })
                .filter(|(a, _)| *a >= lo && *a <= hi)
                .collect();
            let desc = s0 > e0;
            if desc {
                ents.reverse();
            }
            let mut next = 0u64;
            for (a, b) in ents {
                if a != next {
                    out.push_str(&format!("@{a:x}\n"));
                }
                next = if desc { a.wrapping_sub(1) } else { a + 1 };
                out.push_str(&word_text(b, hex));
                out.push('\n');
            }
        }
        Value::Array(items) => {
            let get = |d: usize| match items.get(d) {
                Some(Value::Bits(b)) => Some(b.clone()),
                _ => None,
            };
            write_rows(&mut out, hex, start, finish, left, right, &get);
        }
        _ => {}
    }
    if let Err(e) = std::fs::write(&name, out) {
        k.fail(format!("$writemem: {name}: {e}"));
    }
}

/// The rows `start..=finish` of an unpacked array declared `[left:right]`, one word per line;
/// `get(d)` is the element at storage position `d` (`None` ends the listing).
fn write_rows(
    out: &mut String,
    hex: bool,
    start: Option<i64>,
    finish: Option<i64>,
    left: i32,
    right: i32,
    get: &dyn Fn(usize) -> Option<BitVec>,
) {
    let lowest = i64::from(left.min(right));
    let mut addr = start.unwrap_or(lowest);
    let step = match finish {
        Some(f) if f < addr => -1,
        _ => 1,
    };
    let last = finish.unwrap_or(i64::from(left.max(right)));
    let len = i64::from((left - right).unsigned_abs()) + 1;
    while (last - addr) * step >= 0 {
        let d = (addr - i64::from(left)) * if left >= right { -1 } else { 1 };
        if d < 0 || d >= len {
            break;
        }
        let Some(b) = get(d as usize) else {
            break;
        };
        out.push_str(&word_text(&b, hex));
        out.push('\n');
        addr += step;
    }
}

/// `$writemem` of a natively held unpacked array: `get(d)` reads the element at storage position
/// `d`, so only the requested rows are converted (no whole-array `Value`).
#[allow(clippy::too_many_arguments)]
pub fn writemem_native<W>(
    k: &mut Kernel<W>,
    name: &[u8],
    hex: bool,
    start: Option<i64>,
    finish: Option<i64>,
    left: i32,
    right: i32,
    get: &dyn Fn(usize) -> Option<BitVec>,
) {
    let name = String::from_utf8_lossy(name).into_owned();
    let mut out = String::new();
    write_rows(&mut out, hex, start, finish, left, right, get);
    if let Err(e) = std::fs::write(&name, out) {
        k.fail(format!("$writemem: {name}: {e}"));
    }
}
