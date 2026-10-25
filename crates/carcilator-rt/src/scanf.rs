// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `$fscanf` / `$sscanf`: a port of `_vl_vsscanf` and its helpers
//! (`include/verilated.cpp:1518-1889`), `VL_FSCANF_INX`, `VL_SSCANF_I*`.
//!
//! Kept exactly, including quirks: `%d` into a *signed* target is parsed with an unsigned
//! `sscanf("%30lu")` and into an *unsigned* target with `"%30ld"` (the attribute names are
//! swapped in the C++); decimal strings with `x`/`z` digits parse as 0; `%s` stops at
//! whitespace; `%t` scales by the `$timeformat` units; `%u`/`%z` read raw bytes; the
//! return value is the number of assigned conversions, or -1 if input ended before the
//! first conversion. Characters of a bit-vector or string source are consumed
//! most-significant byte first.
//!
//! Deliberate departure: Verilator's variadic `va_list` argument protocol is replaced by
//! the [`ScanArg`] enum.

use crate::context::Context;
use crate::fileio::isspace;
use crate::model::limbs;
use libc::FILE;
use std::ffi::CString;

/// Where input comes from.
#[derive(Clone, Copy, Debug)]
pub enum ScanSrc<'a> {
    /// `$fscanf`: a C stream.
    File(*mut FILE),
    /// `$sscanf` from a packed value of `bits` bits.
    Bits {
        /// Width in bits.
        bits: u32,
        /// Little-endian limbs.
        words: &'a [u64],
    },
    /// `$sscanf` from a string.
    Str(&'a [u8]),
}

/// One output argument (with its `VL_VFORMATATTR_*`).
#[derive(Debug)]
pub enum ScanArg<'a> {
    /// `VL_VFORMATATTR_TIMEUNIT`: the module's time unit (power of ten), consumed up front
    /// and used by `%t`. Does not take a conversion.
    TimeUnit(i32),
    /// A packed integer target of `bits` bits (limbs are little-endian).
    Int {
        /// Width in bits.
        bits: u32,
        /// Target is signed.
        signed: bool,
        /// Storage, at least `limbs(bits)` words.
        words: &'a mut [u64],
    },
    /// A `real` target.
    Real(&'a mut f64),
    /// A `string` target.
    Str(&'a mut Vec<u8>),
}

struct Cursor<'a> {
    src: ScanSrc<'a>,
    floc: i32,
}

impl Cursor<'_> {
    fn eof(&self) -> bool {
        match self.src {
            // SAFETY: caller guarantees an open stream.
            ScanSrc::File(fp) => unsafe { libc::feof(fp) != 0 },
            _ => self.floc < 0,
        }
    }
    fn advance(&mut self) {
        match self.src {
            ScanSrc::File(fp) => {
                // SAFETY: open stream.
                unsafe { libc::fgetc(fp) };
            }
            _ => self.floc -= 8,
        }
    }
    fn peek(&mut self) -> i32 {
        match self.src {
            ScanSrc::File(fp) => {
                // SAFETY: open stream.
                unsafe {
                    let c = libc::fgetc(fp);
                    if c == libc::EOF {
                        return libc::EOF;
                    }
                    libc::ungetc(c, fp);
                    c
                }
            }
            ScanSrc::Str(s) => {
                if self.floc < 0 {
                    return libc::EOF;
                }
                self.floc &= !7;
                i32::from(s[s.len() - 1 - (self.floc >> 3) as usize])
            }
            ScanSrc::Bits { words, .. } => {
                if self.floc < 0 {
                    return libc::EOF;
                }
                self.floc &= !7;
                let w = words.get((self.floc >> 6) as usize).copied().unwrap_or(0);
                ((w >> (self.floc & 63)) & 0xff) as i32
            }
        }
    }
    fn skipspace(&mut self) {
        loop {
            let c = self.peek();
            if c == libc::EOF || !(isspace(c) || c == 0) {
                return;
            }
            self.advance();
        }
    }
    /// `_vl_vsss_read_str`.
    fn read_str(&mut self, accept: Option<&[u8]>, max_width: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut count = 0;
        while max_width == 0 || count < max_width {
            let mut c = self.peek();
            if c == libc::EOF || isspace(c) {
                break;
            }
            if let Some(a) = accept {
                // `strchr` also matches the terminating NUL, so a NUL byte is accepted.
                if c != 0 && !a.contains(&(c as u8)) {
                    break;
                }
                c = i32::from((c as u8).to_ascii_lowercase());
            }
            out.push(c as u8);
            self.advance();
            count += 1;
        }
        out
    }
    /// `_vl_vsss_read_bin`: `None` on EOF; otherwise the new write offset.
    fn read_bin(
        &mut self,
        dst: &mut [u8],
        mut at: usize,
        mut n: usize,
        inhibit: bool,
    ) -> Option<usize> {
        while n > 0 {
            n -= 1;
            let c = self.peek();
            if c == libc::EOF {
                return None;
            }
            if !inhibit {
                if let Some(b) = dst.get_mut(at) {
                    *b = c as u8;
                }
                at += 1;
            }
            self.advance();
        }
        Some(at)
    }
}

/// `_vl_vsss_setbit`: set up to `nbits` bits of `ld` at `lsb`, clipped at `obits`.
fn setbit(w: &mut [u64], obits: u32, mut lsb: u32, mut nbits: u32, mut ld: u32) {
    while nbits > 0 && lsb < obits {
        if ld & 1 != 0 {
            w[(lsb / 64) as usize] |= 1 << (lsb % 64);
        } else {
            w[(lsb / 64) as usize] &= !(1 << (lsb % 64));
        }
        nbits -= 1;
        lsb += 1;
        ld >>= 1;
    }
}

/// `_vl_vsss_based`: base-`2^base_log2` digits `s[start..end]` into `out` (`obits` bits).
pub fn based(out: &mut [u64], obits: u32, base_log2: u32, s: &[u8], start: usize, end: usize) {
    out[..limbs(obits)].fill(0);
    let mut lsb = 0;
    let mut i = 0u32;
    let mut pos = end as i64 - 1;
    while i < obits && pos >= start as i64 {
        let c = s[pos as usize].to_ascii_lowercase();
        match c {
            b'x' | b'z' | b'?' | b'0' => lsb += base_log2,
            b'1'..=b'9' => {
                setbit(out, obits, lsb, base_log2, u32::from(c - b'0'));
                lsb += base_log2;
            }
            b'a'..=b'f' => {
                setbit(out, obits, lsb, base_log2, u32::from(c - b'a') + 10);
                lsb += base_log2;
            }
            _ => {}
        }
        pos -= 1;
        i += 1;
    }
}

/// Clean (zero) the bits above `obits` in the top limb.
pub(crate) fn clean(w: &mut [u64], obits: u32) {
    let n = limbs(obits);
    if !obits.is_multiple_of(64) {
        w[n - 1] &= (1u64 << (obits % 64)) - 1;
    }
}

fn set_wq(w: &mut [u64], v: u64) {
    // `VL_SET_WQ`: low two 32-bit words; narrower targets only have word 0 (callers clean).
    w[0] = v;
}

fn sscanf_num(text: &[u8], signed_fmt: bool) -> u64 {
    let Ok(c) = CString::new(text) else { return 0 };
    let mut v: u64 = 0;
    // SAFETY: format has exactly one conversion and `v` is 8 bytes.
    unsafe {
        if signed_fmt {
            libc::sscanf(c.as_ptr(), c"%30ld".as_ptr(), &mut v as *mut u64);
        } else {
            libc::sscanf(c.as_ptr(), c"%30lu".as_ptr(), &mut v as *mut u64);
        }
    }
    v
}

fn strtod(text: &[u8]) -> f64 {
    let Ok(c) = CString::new(text) else {
        return 0.0;
    };
    // SAFETY: valid C string.
    unsafe { libc::strtod(c.as_ptr(), std::ptr::null_mut()) }
}

impl Context {
    /// `_vl_vsscanf`: scan `src` according to `format` into `args`.
    pub fn scan(&mut self, src: ScanSrc<'_>, format: &[u8], args: &mut [ScanArg<'_>]) -> i32 {
        let floc = match src {
            ScanSrc::File(_) => -1,
            ScanSrc::Bits { bits, .. } => bits as i32 - 1,
            ScanSrc::Str(s) => (s.len() * 8) as i32 - 1,
        };
        let mut cur = Cursor { src, floc };
        let mut got = 0i32;
        let mut timeunit = 0;
        let mut ai = 0usize;
        while let Some(ScanArg::TimeUnit(u)) = args.get(ai) {
            timeunit = *u;
            ai += 1;
        }
        let user_units = self.time_format_units();

        let mut in_pct = false;
        let mut in_ignore = false;
        let mut width = 0u32;
        let mut pos = 0usize;
        macro_rules! done {
            () => {{
                if got == 0 && cur.eof() {
                    return -1;
                }
                return got;
            }};
        }
        while pos < format.len() {
            let ch = format[pos];
            if !in_pct && ch == b'%' {
                in_pct = true;
                in_ignore = false;
                width = 0;
            } else if !in_pct && isspace(i32::from(ch)) {
                while pos + 1 < format.len() && isspace(i32::from(format[pos + 1])) {
                    pos += 1;
                }
                cur.skipspace();
            } else if !in_pct {
                cur.skipspace();
                if cur.peek() != i32::from(ch) {
                    done!();
                }
                cur.advance();
            } else {
                in_pct = false;
                let fmt = ch.to_ascii_lowercase();
                match fmt {
                    b'%' => {
                        if cur.peek() != i32::from(b'%') {
                            done!();
                        }
                        cur.advance();
                    }
                    b'0'..=b'9' => {
                        if width < 100_000_000 {
                            width = width * 10 + u32::from(fmt - b'0');
                        }
                        in_pct = true;
                    }
                    b'*' => {
                        in_pct = true;
                        in_ignore = true;
                    }
                    _ => {
                        if !in_ignore && ai >= args.len() {
                            in_ignore = true;
                        }
                        let mut slot: Option<&mut ScanArg<'_>> = None;
                        if !in_ignore {
                            slot = args.get_mut(ai);
                            ai += 1;
                        }
                        let (obits, signed) = match &slot {
                            Some(ScanArg::Int { bits, signed, .. }) => (*bits, *signed),
                            _ => (0, false),
                        };
                        let mut tmp: Vec<u8> = Vec::new();
                        let mut real = 0.0f64;
                        // Scratch: 64-bit target, or a copy of the caller's limbs.
                        let n = limbs(obits).max(1);
                        let mut owp = vec![0u64; n];
                        macro_rules! text {
                            ($accept:expr) => {{
                                cur.skipspace();
                                tmp = cur.read_str(Some($accept), width);
                                if tmp.is_empty() {
                                    done!();
                                }
                            }};
                        }
                        match fmt {
                            b'c' => {
                                let c = cur.peek();
                                if c == libc::EOF {
                                    done!();
                                }
                                cur.advance();
                                owp[0] = c as u64;
                            }
                            b's' => {
                                cur.skipspace();
                                tmp = cur.read_str(None, width);
                                if tmp.is_empty() {
                                    done!();
                                }
                                let mut lsb = 0;
                                for &b in tmp.iter().rev() {
                                    setbit(&mut owp, obits, lsb, 8, u32::from(b));
                                    lsb += 8;
                                }
                            }
                            b'd' => {
                                text!(b"0123456789+-xXzZ?_");
                                tmp.retain(|&b| b != b'_');
                                if tmp.is_empty() {
                                    done!();
                                }
                                // Verilator swaps the formats: signed -> %lu, unsigned -> %ld.
                                if slot.is_some() && signed {
                                    set_wq(&mut owp, sscanf_num(&tmp, false));
                                } else if matches!(slot, Some(ScanArg::Int { .. })) {
                                    set_wq(&mut owp, sscanf_num(&tmp, true));
                                }
                            }
                            b'f' | b'e' | b'g' => {
                                text!(b"+-.0123456789eE");
                                real = strtod(&tmp);
                                set_wq(&mut owp, real.to_bits());
                            }
                            b't' => {
                                text!(b"+-.0123456789eE");
                                let shift = -user_units + timeunit;
                                real = strtod(&tmp) * crate::fmt::time_multiplier(-shift);
                                set_wq(&mut owp, real as u64);
                            }
                            b'b' => {
                                text!(b"01xXzZ?_");
                                based(&mut owp, obits, 1, &tmp, 0, tmp.len());
                            }
                            b'o' => {
                                text!(b"01234567xXzZ?_");
                                based(&mut owp, obits, 3, &tmp, 0, tmp.len());
                            }
                            b'h' | b'x' => {
                                text!(b"0123456789abcdefABCDEFxXzZ?_");
                                based(&mut owp, obits, 4, &tmp, 0, tmp.len());
                            }
                            b'u' => {
                                let bytes = obits.div_ceil(8) as usize;
                                let mut buf = vec![0u8; owp.len() * 8];
                                if cur.read_bin(&mut buf, 0, bytes, false).is_none() {
                                    done!();
                                }
                                let last = bytes % 4;
                                if last != 0 && cur.read_bin(&mut buf, 0, 4 - last, true).is_none()
                                {
                                    done!();
                                }
                                for (w, c) in owp.iter_mut().zip(buf.chunks_exact(8)) {
                                    *w = u64::from_le_bytes(c.try_into().expect("8 bytes"));
                                }
                            }
                            b'z' => {
                                let mut buf = vec![0u8; owp.len() * 8];
                                let mut at = 0;
                                let mut bytes = obits.div_ceil(8) as usize;
                                while bytes > 0 {
                                    let abytes = bytes.min(4);
                                    let Some(a) = cur.read_bin(&mut buf, at, abytes, false) else {
                                        done!();
                                    };
                                    at = a;
                                    if cur.read_bin(&mut buf, at, 8 - abytes, true).is_none() {
                                        done!();
                                    }
                                    bytes -= abytes;
                                }
                                for (w, c) in owp.iter_mut().zip(buf.chunks_exact(8)) {
                                    *w = u64::from_le_bytes(c.try_into().expect("8 bytes"));
                                }
                            }
                            _ => {
                                self.fatal(
                                    crate::FileLine::new("verilated.cpp", 1848),
                                    &format!("Unknown _vl_vsscanf code: {}", ch as char),
                                );
                            }
                        }
                        if !in_ignore {
                            got += 1;
                            match slot {
                                Some(ScanArg::Real(p)) => **p = real,
                                Some(ScanArg::Str(p)) => **p = tmp,
                                Some(ScanArg::Int { bits, words, .. }) => {
                                    let n = limbs(*bits);
                                    words[..n].copy_from_slice(&owp[..n]);
                                    clean(words, *bits);
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            pos += 1;
        }
        got
    }

    /// `VL_FSCANF_INX`: `$fscanf`; `!0` for an invalid descriptor.
    pub fn fscanf(&mut self, fdi: u32, format: &[u8], args: &mut [ScanArg<'_>]) -> i32 {
        let fp = self.fd_to_fp(fdi);
        if fp.is_null() {
            return -1;
        }
        self.scan(ScanSrc::File(fp), format, args)
    }

    /// `VL_SSCANF_I*X`: `$sscanf` from a packed value.
    pub fn sscanf_bits(
        &mut self,
        lbits: u32,
        ld: &[u64],
        format: &[u8],
        args: &mut [ScanArg<'_>],
    ) -> i32 {
        self.scan(
            ScanSrc::Bits {
                bits: lbits,
                words: ld,
            },
            format,
            args,
        )
    }

    /// `VL_SSCANF_INX`: `$sscanf` from a string.
    pub fn sscanf_str(&mut self, ld: &[u8], format: &[u8], args: &mut [ScanArg<'_>]) -> i32 {
        self.scan(ScanSrc::Str(ld), format, args)
    }
}
