// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! File I/O system functions: `$fopen`, `$fclose`, `$fflush`, `$fseek`, `$ftell`,
//! `$fwrite`/`$fdisplay`, `$fgetc`, `$ungetc`, `$feof`, `$fgets`, `$ferror`, `$fread`,
//! and `$system`.
//!
//! Ports the descriptor table of `VerilatedContextImp` (`include/verilated_imp.h:284-395`)
//! and `VL_FGETS_*`, `VL_FERROR_*`, `VL_FOPEN_*`, `VL_FFLUSH_I`, `VL_FSEEK_I`,
//! `VL_FTELL_I`, `VL_FCLOSE_I`, `VL_CVT_I_FP`, `getLine` (`verilated.cpp:1894-1993`),
//! `VL_FREAD_I` (`verilated.cpp:2276-2327`), `VL_SYSTEM_IN` (`verilated.cpp:2398-2416`),
//! and the inline `feof`/`fgetc`/`ungetc` of `AstFEof`/`AstFGetC`/`AstFUngetC`
//! (`V3AstNodeExpr.h:3283, 5743, 5765`).
//!
//! The streams are C `FILE*`s (through `libc`), as in Verilator, so buffering, `ungetc`,
//! `feof` (true only after a read hit EOF), `fseek`/`ftell` and `errno` behave identically,
//! and output shares a buffer with C DPI code.
//!
//! Descriptor numbering is Verilator's: bit 31 set means a descriptor (0/1/2 are
//! stdin/stdout/stderr, new files start from the top of ids 35..=44 because `fdFree` is
//! popped from the back); bit 31 clear is a multi-channel descriptor (MCD) bit mask, bit 0
//! is stdout, `$fopen(name)` without a mode takes ids 30, 29, ... (`1 << id`).
//!
//! Deliberate departures: writes to stdout (descriptor 1, MCD bit 0) go through
//! [`Context::print`] so a test [`crate::Sink`] captures them; operations on a closed or
//! unknown descriptor return the "failure" value instead of passing a null `FILE*` to libc
//! (which would crash); `fdClose` of an MCD bit with no open file is ignored.

use crate::context::Context;
use crate::fmt::{Arg, FmtSpec};
use crate::model::limbs;
use libc::{FILE, c_char, c_int, c_long};
use std::ffi::CString;

unsafe extern "C" {
    static stdin: *mut FILE;
    static stdout: *mut FILE;
    static stderr: *mut FILE;
    fn system(cmd: *const c_char) -> c_int;
}

/// A raw `FILE*` that may sit inside a [`Context`] (access is serialised by `&mut Context`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct FilePtr(pub *mut FILE);

// SAFETY: every use goes through `&mut Context`, so a `FILE*` is never used from two
// threads at once; C stdio streams are themselves internally locked.
unsafe impl Send for FilePtr {}

const NULL: FilePtr = FilePtr(std::ptr::null_mut());

/// `m_fdps` / `m_fdFree` / `m_fdFreeMct`.
#[derive(Debug)]
pub(crate) struct FileTable {
    fdps: Vec<FilePtr>,
    free: Vec<u32>,
    free_mcd: Vec<u32>,
}

impl FileTable {
    pub(crate) fn new() -> Self {
        Self {
            fdps: vec![NULL; 31],
            free: Vec::new(),
            free_mcd: (1..=30).collect(),
        }
    }
}

/// Which stream(s) a descriptor names.
enum Target {
    Stdin,
    Stdout,
    Stderr,
    File(*mut FILE),
}

/// Write to C `stdout` (`VL_PRINTF`).
pub(crate) fn c_stdout_write(bytes: &[u8]) {
    // SAFETY: `stdout` is the process's C stream; bytes is a valid slice.
    unsafe {
        libc::fwrite(bytes.as_ptr().cast(), 1, bytes.len(), stdout);
    }
}

/// `fflush(stdout)`.
pub(crate) fn c_stdout_flush() {
    // SAFETY: valid C stream.
    unsafe {
        libc::fflush(stdout);
    }
}

pub(crate) fn isspace(c: i32) -> bool {
    matches!(c, 0x20 | 0x09..=0x0d)
}

impl Context {
    /// `fdToFpList`: the streams named by `fdi`.
    fn fd_targets(&self, fdi: u32) -> Vec<Target> {
        let mut v = Vec::new();
        if fdi & (1 << 31) != 0 {
            let idx = (fdi & 0x7fff_ffff) as usize;
            match idx {
                0 => v.push(Target::Stdin),
                1 => v.push(Target::Stdout),
                2 => v.push(Target::Stderr),
                _ => {
                    if let Some(p) = self.files.fdps.get(idx) {
                        v.push(Target::File(p.0));
                    }
                }
            }
        } else {
            if fdi & 1 != 0 {
                v.push(Target::Stdout);
            }
            let mut m = fdi >> 1;
            let mut i = 1;
            while m != 0 && i < 31 {
                if m & 1 != 0 {
                    v.push(Target::File(self.files.fdps[i].0));
                }
                m >>= 1;
                i += 1;
            }
        }
        v
    }

    /// `VL_CVT_I_FP` / `fdToFp`: the single `FILE*` of a non-MCD descriptor.
    pub fn fd_to_fp(&self, fdi: u32) -> *mut FILE {
        let t = self.fd_targets(fdi);
        if t.len() != 1 {
            return std::ptr::null_mut();
        }
        // SAFETY: reading the C stream globals.
        match t[0] {
            Target::Stdin => unsafe { stdin },
            Target::Stdout => unsafe { stdout },
            Target::Stderr => unsafe { stderr },
            Target::File(p) => p,
        }
    }

    /// `$fopen(name, mode)` (`VL_FOPEN_NN`): 0 on failure.
    pub fn fopen(&mut self, name: &str, mode: &str) -> u32 {
        let (Ok(n), Ok(m)) = (CString::new(name), CString::new(mode)) else {
            return 0;
        };
        // SAFETY: valid NUL-terminated strings.
        let fp = unsafe { libc::fopen(n.as_ptr(), m.as_ptr()) };
        if fp.is_null() {
            return 0;
        }
        let t = &mut self.files;
        if t.free.is_empty() {
            let start = t.fdps.len().max(31 + 1 + 3);
            let excess = 10;
            t.fdps.resize(start + excess, NULL);
            t.free = (start..start + excess).map(|i| i as u32).collect();
        }
        let idx = t.free.pop().expect("refilled");
        t.fdps[idx as usize] = FilePtr(fp);
        idx | (1 << 31)
    }

    /// `$fopen(name)` multi-channel form (`VL_FOPEN_MCD_N`): 0 on failure.
    pub fn fopen_mcd(&mut self, name: &str) -> u32 {
        let t = &mut self.files;
        let Some(idx) = t.free_mcd.pop() else {
            return 0;
        };
        let Ok(n) = CString::new(name) else {
            t.free_mcd.push(idx);
            return 0;
        };
        // SAFETY: valid strings.
        let fp = unsafe { libc::fopen(n.as_ptr(), c"w".as_ptr()) };
        t.fdps[idx as usize] = FilePtr(fp);
        if fp.is_null() {
            // Verilator leaks the id here; keep the same observable behaviour (0 returned).
            return 0;
        }
        1 << idx
    }

    /// `$fclose` (`fdClose`).
    pub fn fclose(&mut self, fdi: u32) {
        if fdi & (1 << 31) != 0 {
            let idx = (fdi & 0x7fff_ffff) as usize;
            if idx >= self.files.fdps.len() || idx <= 2 || self.files.fdps[idx].0.is_null() {
                return;
            }
            // SAFETY: a stream we opened and have not closed.
            unsafe {
                libc::fclose(self.files.fdps[idx].0);
            }
            self.files.fdps[idx] = NULL;
            self.files.free.push(idx as u32);
        } else {
            let mut m = fdi >> 1;
            let mut i = 1;
            while m != 0 && i < 31 {
                if m & 1 != 0 && !self.files.fdps[i].0.is_null() {
                    // SAFETY: as above.
                    unsafe {
                        libc::fclose(self.files.fdps[i].0);
                    }
                    self.files.fdps[i] = NULL;
                    self.files.free_mcd.push(i as u32);
                }
                m >>= 1;
                i += 1;
            }
        }
    }

    /// `$fflush(fd)` (`fdFlush`).
    pub fn fflush(&mut self, fdi: u32) {
        for t in self.fd_targets(fdi) {
            match t {
                Target::Stdout => self.flush_stdout(),
                Target::Stderr => {
                    // SAFETY: valid stream.
                    unsafe {
                        libc::fflush(stderr);
                    }
                }
                Target::Stdin => {}
                Target::File(p) if !p.is_null() => {
                    // SAFETY: open stream.
                    unsafe {
                        libc::fflush(p);
                    }
                }
                Target::File(_) => {}
            }
        }
    }

    /// `$fflush` with no argument (`VL_FFLUSH_MT`).
    pub fn fflush_all(&mut self) {
        self.flush();
        self.nfiles.flush_all();
    }

    /// Write to a native-model descriptor (`$fwrite`/`$fdisplay` of static code): its files, and stdout/stderr when it names them.
    pub fn nwrite(&mut self, fd: u32, bytes: &[u8]) {
        let (out, err) = self.nfiles.route(fd, bytes);
        if out {
            self.print(bytes);
        }
        if err {
            self.flush();
            let _ = std::io::Write::write_all(&mut std::io::stderr(), bytes);
        }
    }

    fn flush_stdout(&mut self) {
        self.flush();
    }

    /// `$fseek` (`fdSeek`); `~0` unless the descriptor names exactly one stream.
    pub fn fseek(&mut self, fdi: u32, offset: u32, origin: u32) -> u32 {
        let fp = self.single_fp(fdi);
        if fp.is_null() {
            return !0;
        }
        // SAFETY: open stream.
        unsafe { libc::fseek(fp, offset as c_long, origin as c_int) as u32 }
    }

    /// `$ftell` (`fdTell`).
    pub fn ftell(&mut self, fdi: u32) -> u32 {
        let fp = self.single_fp(fdi);
        if fp.is_null() {
            return !0;
        }
        // SAFETY: open stream.
        unsafe { libc::ftell(fp) as u32 }
    }

    fn single_fp(&self, fdi: u32) -> *mut FILE {
        self.fd_to_fp(fdi)
    }

    /// `fdWrite`: write `bytes` to every stream named by `fdi`.
    pub fn fwrite(&mut self, fdi: u32, bytes: &[u8]) {
        for t in self.fd_targets(fdi) {
            match t {
                Target::Stdout => self.print(bytes),
                Target::Stderr => {
                    // SAFETY: valid stream.
                    unsafe {
                        libc::fwrite(bytes.as_ptr().cast(), 1, bytes.len(), stderr);
                    }
                }
                Target::Stdin => {}
                Target::File(p) if !p.is_null() => {
                    // SAFETY: open stream, valid slice.
                    unsafe {
                        libc::fwrite(bytes.as_ptr().cast(), 1, bytes.len(), p);
                    }
                }
                Target::File(_) => {}
            }
        }
    }

    /// `VL_FWRITEF_NX`: format, then [`Context::fwrite`].
    pub fn fwritef(&mut self, fdi: u32, spec: &FmtSpec<'_>, args: &[Arg<'_>]) {
        let out = crate::fmt::format(self, spec, args);
        self.fwrite(fdi, &out);
    }

    /// `$fgetc`: `(fd ? fgetc(fp) : -1)`.
    pub fn fgetc(&mut self, fdi: u32) -> i32 {
        if fdi == 0 {
            return -1;
        }
        let fp = self.fd_to_fp(fdi);
        if fp.is_null() {
            return -1;
        }
        // SAFETY: open stream.
        unsafe { libc::fgetc(fp) }
    }

    /// `$ungetc(c, fd)`: `0` on success, `-1` on failure.
    pub fn ungetc(&mut self, fdi: u32, c: i32) -> i32 {
        if fdi == 0 {
            return -1;
        }
        let fp = self.fd_to_fp(fdi);
        if fp.is_null() {
            return -1;
        }
        // SAFETY: open stream.
        if unsafe { libc::ungetc(c, fp) } >= 0 {
            0
        } else {
            -1
        }
    }

    /// `$feof`: `(fd ? feof(fp) : true)`; true for an invalid descriptor.
    pub fn feof(&mut self, fdi: u32) -> bool {
        if fdi == 0 {
            return true;
        }
        let fp = self.fd_to_fp(fdi);
        if fp.is_null() {
            return true;
        }
        // SAFETY: open stream.
        unsafe { libc::feof(fp) != 0 }
    }

    /// `getLine`: read up to and including `\n`, at most `max_len` bytes (reads NULs too).
    fn get_line(&mut self, fdi: u32, max_len: usize) -> Vec<u8> {
        let fp = self.fd_to_fp(fdi);
        let mut s = Vec::new();
        if fp.is_null() {
            return s;
        }
        while s.len() < max_len {
            // SAFETY: open stream.
            let c = unsafe { libc::fgetc(fp) };
            if c == libc::EOF {
                break;
            }
            s.push(c as u8);
            if c == i32::from(b'\n') {
                break;
            }
        }
        s
    }

    /// `VL_FGETS_IXI`: read a line into a packed `obits`-bit variable (string packed
    /// big-endian, the first character in the most significant byte, as
    /// `_vl_string_to_vint`). Returns the byte count; 0 leaves `out` untouched.
    pub fn fgets_bits(&mut self, obits: u32, out: &mut [u64], fdi: u32) -> u32 {
        let bytes = obits.div_ceil(8) as usize;
        let line = self.get_line(fdi, bytes);
        if line.is_empty() {
            return 0;
        }
        string_to_vint(obits, out, &line);
        line.len() as u32
    }

    /// `VL_FGETS_NI`: read a whole line into a string.
    pub fn fgets_string(&mut self, fdi: u32, dest: &mut Vec<u8>) -> u32 {
        *dest = self.get_line(fdi, usize::MAX);
        dest.len() as u32
    }

    /// `VL_FERROR_IN`: `errno` and its `strerror` text (the descriptor is ignored).
    pub fn ferror(&mut self, _fdi: u32) -> (u32, String) {
        let e = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        // SAFETY: strerror returns a valid C string.
        let msg = unsafe { std::ffi::CStr::from_ptr(libc::strerror(e)) };
        (e as u32, msg.to_string_lossy().into_owned())
    }

    /// `VL_FREAD_I` (`$fread` into a memory): `mem` holds `array_size` rows of
    /// `limbs(width)` 64-bit limbs; rows are addressed from `array_lsb`. Returns the number
    /// of bytes read. As in the C++, bits above `width` of a wide (>64 bit) row are not
    /// masked.
    #[allow(clippy::too_many_arguments)]
    pub fn fread(
        &mut self,
        width: u32,
        array_lsb: i32,
        array_size: i32,
        mem: &mut [u64],
        fdi: u32,
        start: u32,
        mut count: u32,
    ) -> u32 {
        let fp = self.fd_to_fp(fdi);
        if fp.is_null() {
            return 0;
        }
        let room = (array_size as u32).wrapping_sub(start.wrapping_sub(array_lsb as u32));
        if count > room {
            count = room;
        }
        let row = limbs(width);
        let start_shift = ((width as i32 - 1) & !7) as u32;
        let mut shift = start_shift;
        let mut read_count = 0u32;
        let mut read_elements = 0u32;
        loop {
            // SAFETY: open stream.
            let c = unsafe { libc::fgetc(fp) };
            if c == libc::EOF {
                break;
            }
            let entry = read_elements
                .wrapping_add(start)
                .wrapping_sub(array_lsb as u32) as usize;
            let Some(r) = mem.get_mut(entry * row..entry * row + row) else {
                break;
            };
            if shift == start_shift {
                r.fill(0);
            }
            let c = c as u64;
            if width <= 64 {
                let mask = if width == 64 { !0 } else { (1u64 << width) - 1 };
                r[0] |= (c << shift) & mask;
            } else {
                r[(shift / 64) as usize] |= c << (shift % 64);
            }
            read_count += 1;
            shift = shift.wrapping_sub(8);
            if (shift as i32) < 0 {
                shift = start_shift;
                read_elements += 1;
                if read_elements >= count {
                    break;
                }
            }
        }
        read_count
    }

    /// `$system(cmd)` (`VL_SYSTEM_IN`): the command's exit status (`code >> 8`). Pending
    /// output is *not* flushed, exactly like Verilator (C stdio buffering decides ordering).
    pub fn system(&mut self, cmd: &str) -> u32 {
        let Ok(c) = CString::new(cmd) else { return 0 };
        // SAFETY: valid C string.
        let code = unsafe { system(c.as_ptr()) };
        (code >> 8) as u32
    }
}

/// `_vl_string_to_vint`: `src` big-endian into `dest` (zero-padded on the left).
pub(crate) fn string_to_vint(obits: u32, dest: &mut [u64], src: &[u8]) {
    dest.fill(0);
    let bytes = obits.div_ceil(8) as usize;
    let n = src.len().min(bytes);
    for i in 0..n {
        let b = src[n - 1 - i] as u64;
        // `srclen` is clipped to `bytes` but the *first* `srclen` source bytes are used
        // from the end, so i counts from the least significant byte.
        if let Some(w) = dest.get_mut(i / 8) {
            *w |= b << ((i % 8) * 8);
        }
    }
}
