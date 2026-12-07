// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Minimal hand-declared libc bindings (Linux, 64-bit): `sendmsg`/`recvmsg` with `SCM_RIGHTS`, `mmap`, `eventfd`
//! write, `poll`, `pread`/`pwrite`. No external crates.

use std::io;
use std::os::fd::{FromRawFd, OwnedFd, RawFd};

#[repr(C)]
struct IoVec {
    base: *mut u8,
    len: usize,
}
#[repr(C)]
struct MsgHdr {
    name: *mut u8,
    namelen: u32,
    iov: *mut IoVec,
    iovlen: usize,
    control: *mut u8,
    controllen: usize,
    flags: i32,
}
#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn sendmsg(fd: i32, msg: *const MsgHdr, flags: i32) -> isize;
    fn recvmsg(fd: i32, msg: *mut MsgHdr, flags: i32) -> isize;
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn munmap(addr: *mut u8, len: usize) -> i32;
    fn write(fd: i32, buf: *const u8, n: usize) -> isize;
    fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
    fn pread(fd: i32, buf: *mut u8, n: usize, off: i64) -> isize;
    fn pwrite(fd: i32, buf: *const u8, n: usize, off: i64) -> isize;
    fn kill(pid: i32, sig: i32) -> i32;
}

const SOL_SOCKET: i32 = 1;
const SCM_RIGHTS: i32 = 1;
const MSG_NOSIGNAL: i32 = 0x4000;
const MSG_CMSG_CLOEXEC: i32 = 0x4000_0000;
const MSG_CTRUNC: i32 = 0x8;
/// Max fds accepted in one received message.
pub const MAX_FDS: usize = 64;
const CMSG_HDR: usize = 16;
const CTRL_WORDS: usize = (CMSG_HDR + MAX_FDS * 4).div_ceil(8);

pub const PROT_READ: i32 = 1;
pub const PROT_WRITE: i32 = 2;

fn cvt(r: isize) -> io::Result<usize> {
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r as usize)
    }
}

/// `sendmsg` of the concatenated `bufs`, attaching `fds` as `SCM_RIGHTS` to the first byte. Returns bytes sent.
pub fn send_with_fds(sock: RawFd, bufs: &[&[u8]], fds: &[RawFd]) -> io::Result<usize> {
    let mut iov: Vec<IoVec> = bufs
        .iter()
        .map(|b| IoVec {
            base: b.as_ptr() as *mut u8,
            len: b.len(),
        })
        .collect();
    let mut ctrl = [0u64; CTRL_WORDS];
    let (cp, cl) = if fds.is_empty() {
        (std::ptr::null_mut(), 0)
    } else {
        assert!(fds.len() <= MAX_FDS);
        let len = CMSG_HDR + 4 * fds.len();
        let p = ctrl.as_mut_ptr() as *mut u8;
        // SAFETY: ctrl is large enough for the header and fds.len() ints.
        unsafe {
            (p as *mut usize).write(len);
            (p.add(8) as *mut i32).write(SOL_SOCKET);
            (p.add(12) as *mut i32).write(SCM_RIGHTS);
            for (i, f) in fds.iter().enumerate() {
                (p.add(CMSG_HDR + 4 * i) as *mut i32).write(*f);
            }
        }
        (p, len.next_multiple_of(8))
    };
    let msg = MsgHdr {
        name: std::ptr::null_mut(),
        namelen: 0,
        iov: iov.as_mut_ptr(),
        iovlen: iov.len(),
        control: cp,
        controllen: cl,
        flags: 0,
    };
    loop {
        // SAFETY: msg points at live buffers for the duration of the call.
        match cvt(unsafe { sendmsg(sock, &msg, MSG_NOSIGNAL) }) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            r => return r,
        }
    }
}

/// `recvmsg` into `buf`; received `SCM_RIGHTS` fds are appended to `fds`. Returns bytes read (0 = EOF).
pub fn recv_with_fds(sock: RawFd, buf: &mut [u8], fds: &mut Vec<OwnedFd>) -> io::Result<usize> {
    let mut iov = IoVec {
        base: buf.as_mut_ptr(),
        len: buf.len(),
    };
    let mut ctrl = [0u64; CTRL_WORDS];
    let mut msg = MsgHdr {
        name: std::ptr::null_mut(),
        namelen: 0,
        iov: &mut iov,
        iovlen: 1,
        control: ctrl.as_mut_ptr() as *mut u8,
        controllen: CTRL_WORDS * 8,
        flags: 0,
    };
    let n = loop {
        // SAFETY: msg points at live buffers.
        match cvt(unsafe { recvmsg(sock, &mut msg, MSG_CMSG_CLOEXEC) }) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            r => break r?,
        }
    };
    let base = ctrl.as_ptr() as *const u8;
    let mut off = 0usize;
    while off + CMSG_HDR <= msg.controllen {
        // SAFETY: kernel-filled control buffer, offsets bounds-checked against controllen.
        let (len, level, ty) = unsafe {
            (
                (base.add(off) as *const usize).read(),
                (base.add(off + 8) as *const i32).read(),
                (base.add(off + 12) as *const i32).read(),
            )
        };
        if len < CMSG_HDR {
            break;
        }
        if level == SOL_SOCKET && ty == SCM_RIGHTS {
            for i in 0..(len - CMSG_HDR) / 4 {
                // SAFETY: kernel installed these descriptors for us; we take ownership.
                fds.push(unsafe {
                    OwnedFd::from_raw_fd((base.add(off + CMSG_HDR + 4 * i) as *const i32).read())
                });
            }
        }
        off += len.next_multiple_of(8);
    }
    if msg.flags & MSG_CTRUNC != 0 {
        return Err(io::Error::other("control data truncated (too many fds)"));
    }
    Ok(n)
}

/// Waits until any of `fds` is readable (or hung up). Returns per-fd readiness.
pub fn poll_readable(fds: &[RawFd], timeout_ms: i32) -> io::Result<Vec<bool>> {
    let mut p: Vec<PollFd> = fds
        .iter()
        .map(|&fd| PollFd {
            fd,
            events: 1,
            revents: 0,
        })
        .collect();
    loop {
        // SAFETY: p is a valid array of pollfd.
        let r = unsafe { poll(p.as_mut_ptr(), p.len() as u64, timeout_ms) };
        if r < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        return Ok(p.iter().map(|x| x.revents != 0).collect());
    }
}

/// Waits until `fd` is writable (or has an error/hang-up pending: the following send then reports it). `Ok(false)` on timeout.
pub fn poll_writable(fd: RawFd, timeout_ms: i32) -> io::Result<bool> {
    let mut p = PollFd { fd, events: 4, revents: 0 };
    loop {
        // SAFETY: p is a valid pollfd.
        let r = unsafe { poll(&mut p, 1, timeout_ms) };
        if r < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        return Ok(r > 0);
    }
}

/// A shared `mmap`ed mapping, unmapped on drop.
pub struct Mapping {
    base: *mut u8,
    len: usize,
}
// SAFETY: a plain memory mapping; synchronisation of its contents is the caller's concern (it is guest RAM).
unsafe impl Send for Mapping {}

impl Mapping {
    /// Maps `len` bytes of `fd` at `offset` (must be page aligned) with `MAP_SHARED`.
    pub fn new(fd: RawFd, offset: u64, len: usize, prot: i32) -> io::Result<Self> {
        // SAFETY: arguments are validated by the kernel; failure is MAP_FAILED.
        let p = unsafe { mmap(std::ptr::null_mut(), len, prot, 1, fd, offset as i64) };
        if p as isize == -1 {
            Err(io::Error::last_os_error())
        } else {
            Ok(Mapping { base: p, len })
        }
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// Copies `out.len()` bytes from offset `off`. Panics if out of range.
    pub fn read(&self, off: usize, out: &mut [u8]) {
        assert!(off.checked_add(out.len()).is_some_and(|e| e <= self.len));
        // SAFETY: bounds asserted; shared guest memory, racy copy by design.
        unsafe { std::ptr::copy_nonoverlapping(self.base.add(off), out.as_mut_ptr(), out.len()) }
    }
    /// Copies `data` to offset `off`. Panics if out of range. The mapping must have been created writable.
    pub fn write(&self, off: usize, data: &[u8]) {
        assert!(off.checked_add(data.len()).is_some_and(|e| e <= self.len));
        // SAFETY: bounds asserted.
        unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), self.base.add(off), data.len()) }
    }
}
impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: base/len came from a successful mmap.
        unsafe { munmap(self.base, self.len) };
    }
}

/// Writes the 8-byte counter value 1 to an eventfd.
pub fn eventfd_signal(fd: RawFd) -> io::Result<()> {
    let v = 1u64.to_ne_bytes();
    // SAFETY: valid 8-byte buffer.
    cvt(unsafe { write(fd, v.as_ptr(), 8) }).map(|_| ())
}

pub fn pread_exact(fd: RawFd, buf: &mut [u8], off: u64) -> io::Result<()> {
    let mut done = 0;
    while done < buf.len() {
        // SAFETY: slice bounds respected.
        let n = cvt(unsafe {
            pread(
                fd,
                buf[done..].as_mut_ptr(),
                buf.len() - done,
                (off + done as u64) as i64,
            )
        })?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        done += n;
    }
    Ok(())
}

pub fn pwrite_all(fd: RawFd, buf: &[u8], off: u64) -> io::Result<()> {
    let mut done = 0;
    while done < buf.len() {
        // SAFETY: slice bounds respected.
        let n = cvt(unsafe {
            pwrite(
                fd,
                buf[done..].as_ptr(),
                buf.len() - done,
                (off + done as u64) as i64,
            )
        })?;
        done += n;
    }
    Ok(())
}

/// Sends `sig` to exactly `pid` (used by tests to stop a child by PID).
pub fn signal_pid(pid: u32, sig: i32) {
    // SAFETY: plain syscall.
    unsafe { kill(pid as i32, sig) };
}
