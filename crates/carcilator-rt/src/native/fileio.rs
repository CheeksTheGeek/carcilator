// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! File descriptors of generated models (`$fopen` and friends): a port of the file table of
//! `carc-interp` (`sys.rs`: `files`, `next_fd`, `eof`). Descriptors follow IEEE 1800-2023 21.3.1: a
//! file descriptor has bit 31 set (`32'h8000_0001` stdout, `32'h8000_0002` stderr; the first opened
//! file is `32'h8000_0003`); a multichannel descriptor has one bit per open channel 1..=30, and bit 0
//! is stdout.

use super::bitvec::BitVec;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, Write};

/// The open files of a run.
#[derive(Default, Debug)]
pub struct Files {
    files: HashMap<u32, std::fs::File>,
    next_fd: u32,
    eof: HashSet<u32>,
    /// Characters pushed back by `$ungetc`, last in first out (C `ungetc`).
    unget: HashMap<u32, Vec<u8>>,
    /// Files of the multichannel descriptors: channel `i` (1..=30) is bit `i`.
    mcd: Vec<Option<std::fs::File>>,
    /// `errno` of the most recent failed open (`$ferror`; IEEE: "most recent error").
    pub last_errno: i32,
}

impl Files {
    /// An empty table.
    pub fn new() -> Self {
        Files {
            files: HashMap::new(),
            next_fd: 3,
            eof: HashSet::new(),
            unget: HashMap::new(),
            mcd: (0..31).map(|_| None).collect(),
            last_errno: 0,
        }
    }

    /// The table key of a read-side descriptor: bit 31 marks a file descriptor; anything else (a
    /// multichannel descriptor) names no readable file.
    fn key(fd: u32) -> u32 {
        if fd & 0x8000_0000 != 0 {
            fd & 0x7fff_ffff
        } else {
            u32::MAX
        }
    }

    /// `$fopen(name)` (21.3.1): a multichannel descriptor with one channel bit set, 0 on failure.
    pub fn open_mcd(&mut self, name: &str) -> u32 {
        match std::fs::File::create(name) {
            Ok(fh) => match (1..31).find(|&i| self.mcd[i].is_none()) {
                Some(i) => {
                    self.last_errno = 0;
                    self.mcd[i] = Some(fh);
                    1 << i
                }
                None => 0,
            },
            Err(e) => {
                self.last_errno = e.raw_os_error().unwrap_or(0);
                0
            }
        }
    }

    /// `$fopen(name, mode)`: the descriptor, 0 when the file cannot be opened.
    pub fn open(&mut self, name: &str, mode: &str) -> u32 {
        let file = if mode.starts_with('r') {
            std::fs::File::open(name)
        } else if mode.starts_with('a') {
            std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(name)
        } else {
            std::fs::File::create(name)
        };
        match file {
            Ok(fh) => {
                self.last_errno = 0;
                let n = self.next_fd;
                self.next_fd += 1;
                self.files.insert(n, fh);
                n | 0x8000_0000
            }
            Err(e) => {
                self.last_errno = e.raw_os_error().unwrap_or(0);
                0
            }
        }
    }

    /// `$fclose`.
    pub fn close(&mut self, fd: u32) {
        if fd & 0x8000_0000 == 0 {
            for i in 1..31 {
                if fd & (1 << i) != 0 {
                    self.mcd[i] = None;
                }
            }
            return;
        }
        let fd = Self::key(fd);
        self.files.remove(&fd);
        self.eof.remove(&fd);
        self.unget.remove(&fd);
    }

    /// `$feof`.
    pub fn feof(&self, fd: u32) -> bool {
        let fd = Self::key(fd);
        self.eof.contains(&fd)
    }

    /// `$fgetc`: the byte, -1 at the end of the file.
    pub fn fgetc(&mut self, fd: u32) -> i64 {
        let fd = Self::key(fd);
        if let Some(c) = self.unget.get_mut(&fd).and_then(Vec::pop) {
            return i64::from(c);
        }
        let mut byte = [0u8];
        let got = self
            .files
            .get_mut(&fd)
            .is_some_and(|fh| fh.read(&mut byte).unwrap_or(0) == 1);
        if got {
            i64::from(byte[0])
        } else {
            self.eof.insert(fd);
            -1
        }
    }

    /// `$ungetc(c, fd)`: pushes the character back for the next read (as C `ungetc`, even on a
    /// stream opened for writing). 0 on success, -1 for a descriptor that is not open.
    pub fn ungetc(&mut self, fd: u32, c: u32) -> i64 {
        let fd = Self::key(fd);
        if !self.files.contains_key(&fd) {
            return -1;
        }
        self.unget.entry(fd).or_default().push(c as u8);
        self.eof.remove(&fd);
        0
    }

    /// `$ftell`.
    pub fn ftell(&mut self, fd: u32) -> i64 {
        let fd = Self::key(fd);
        self.files
            .get_mut(&fd)
            .and_then(|fh| fh.stream_position().ok())
            .map_or(-1, |p| p as i64)
    }

    /// `$fseek(fd, off, origin)` and `$rewind` (`origin` 0, `off` 0): 0 on success, -1 otherwise.
    pub fn fseek(&mut self, fd: u32, off: i64, origin: Option<u64>) -> i64 {
        let fd = Self::key(fd);
        let to = match origin {
            Some(0) => Some(std::io::SeekFrom::Start(off as u64)),
            Some(1) => Some(std::io::SeekFrom::Current(off)),
            Some(2) => Some(std::io::SeekFrom::End(off)),
            _ => None,
        };
        self.eof.remove(&fd);
        let ok = to.is_some_and(|to| {
            self.files
                .get_mut(&fd)
                .is_some_and(|fh| fh.seek(to).is_ok())
        });
        if ok { 0 } else { -1 }
    }

    /// `$fflush(fd)`.
    pub fn fflush(&mut self, fd: u32) {
        if fd & 0x8000_0000 == 0 {
            for i in 1..31 {
                if fd & (1 << i) != 0
                    && let Some(f) = self.mcd[i].as_mut()
                {
                    let _ = f.flush();
                }
            }
            return;
        }
        if let Some(f) = self.files.get_mut(&Self::key(fd)) {
            let _ = f.flush();
        }
    }

    /// `$fflush;` without a descriptor: every open file.
    pub fn flush_all(&mut self) {
        for f in self.files.values_mut() {
            let _ = f.flush();
        }
        for f in self.mcd.iter_mut().flatten() {
            let _ = f.flush();
        }
    }

    /// Write to the files a descriptor names; returns whether it also names stdout and stderr
    /// (`32'h8000_0001`/`..._0002`, or bit 0 of a multichannel descriptor), which the caller
    /// prints.
    pub fn route(&mut self, fd: u32, bytes: &[u8]) -> (bool, bool) {
        if fd & 0x8000_0000 != 0 {
            match fd & 0x7fff_ffff {
                1 => return (true, false),
                2 => return (false, true),
                n => {
                    if let Some(f) = self.files.get_mut(&n) {
                        let _ = f.write_all(bytes);
                    }
                }
            }
            return (false, false);
        }
        for i in 1..31 {
            if fd & (1 << i) != 0
                && let Some(f) = self.mcd[i].as_mut()
            {
                let _ = f.write_all(bytes);
            }
        }
        (fd & 1 != 0, false)
    }

    /// Write to the files a descriptor names (the stdout and stderr streams are the caller's).
    pub fn write(&mut self, fd: u32, bytes: &[u8]) {
        let _ = self.route(fd, bytes);
    }

    /// `$fgets`: one line including its newline; marks the end of the file when it is hit.
    pub fn fgets(&mut self, fd: u32) -> Vec<u8> {
        let fd = Self::key(fd);
        let mut line = Vec::new();
        if let Some(fh) = self.files.get_mut(&fd) {
            let mut byte = [0u8];
            loop {
                if let Some(c) = self.unget.get_mut(&fd).and_then(Vec::pop) {
                    line.push(c);
                    if c == b'\n' {
                        break;
                    }
                    continue;
                }
                if fh.read(&mut byte).unwrap_or(0) != 1 {
                    self.eof.insert(fd);
                    break;
                }
                line.push(byte[0]);
                if byte[0] == b'\n' {
                    break;
                }
            }
        }
        line
    }

    /// `$fread` into a scalar: up to `n` bytes; a short result marks the end of the file.
    pub fn read_bytes(&mut self, fd: u32, n: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let c = self.fgetc(fd);
            if c < 0 {
                break;
            }
            out.push(c as u8);
        }
        out
    }

    /// `$fread(mem, fd[, start[, count]])` into an unpacked array `[left:right]` of `w`-bit
    /// elements: elements fill upward from the lowest address (or `start`), each from big-endian
    /// bytes. Returns the elements read, each with its address, and the number of bytes read.
    pub fn fread_mem(
        &mut self,
        fd: u32,
        w: u32,
        left: i32,
        right: i32,
        start: Option<i64>,
        count: Option<i64>,
    ) -> (Vec<(i64, BitVec)>, u64) {
        let w = w.max(1);
        let lowest = i64::from(left.min(right));
        let len = i64::from((left - right).unsigned_abs()) + 1;
        let first = start.map_or(0, |s| (s - lowest).max(0));
        let limit = (len - first.min(len)).min(count.map_or(i64::MAX, |c| c.max(0)));
        let mut out = Vec::new();
        let mut total = 0u64;
        'elems: for k in 0..limit {
            let mut b = BitVec::zero(w);
            let mut shift = ((w - 1) & !7) as i32;
            let mut got = false;
            while shift >= 0 {
                let c = self.fgetc(fd);
                if c < 0 {
                    if got {
                        out.push((lowest + first + k, b));
                    }
                    break 'elems;
                }
                got = true;
                total += 1;
                for bit in 0..8 {
                    let at = shift as u32 + bit;
                    if at < w {
                        b.set_bit(
                            at,
                            if (c >> bit) & 1 == 1 {
                                super::bitvec::Bit::One
                            } else {
                                super::bitvec::Bit::Zero
                            },
                        );
                    }
                }
                shift -= 8;
            }
            out.push((lowest + first + k, b));
        }
        (out, total)
    }

    /// The rest of the file and the offset it starts at (for `$fscanf`).
    pub fn rest(&mut self, fd: u32) -> (Vec<u8>, u64) {
        let fd = Self::key(fd);
        let mut rest = Vec::new();
        let mut at = 0;
        if let Some(fh) = self.files.get_mut(&fd) {
            at = fh.stream_position().unwrap_or(0);
            let _ = fh.read_to_end(&mut rest);
        }
        (rest, at)
    }

    /// After a scan: continue at `to`, mark the end of the file if `at_end`.
    pub fn resume(&mut self, fd: u32, to: u64, at_end: bool) {
        let fd = Self::key(fd);
        if let Some(fh) = self.files.get_mut(&fd) {
            let _ = fh.seek(std::io::SeekFrom::Start(to));
            if at_end {
                self.eof.insert(fd);
            }
        }
    }
}

/// The C library's `strerror` text for `errno` (`$ferror`'s string).
pub fn strerror(errno: i32) -> String {
    // SAFETY: strerror returns a valid NUL-terminated string.
    unsafe { std::ffi::CStr::from_ptr(libc::strerror(errno)) }
        .to_string_lossy()
        .into_owned()
}
