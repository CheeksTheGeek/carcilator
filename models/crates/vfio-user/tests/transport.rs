// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Transport tests: non-blocking reads with message reassembly (a client that stalls mid-message never stalls `poll`), a
//! second client rejected cleanly, a client that stops reading cut off after the send timeout. Hand-written clients on a
//! socketpair or on a bound socket (under cargo's target tmp dir, never /tmp).

mod common;

use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use common::{RefDevice, ref_config};
use vfio_user::msg::*;
use vfio_user::{Server, sys};

unsafe extern "C" {
    fn memfd_create(name: *const std::ffi::c_char, flags: u32) -> i32;
    fn ftruncate(fd: i32, len: i64) -> i32;
}

fn memfd(len: i64) -> OwnedFd {
    // SAFETY: plain syscalls on a fresh fd.
    unsafe {
        let fd = memfd_create(c"t".as_ptr(), 0);
        assert!(fd >= 0);
        assert_eq!(ftruncate(fd, len), 0);
        OwnedFd::from_raw_fd(fd)
    }
}

/// A REGION_READ of `n` bytes of the config space at `off`, as wire bytes.
fn read_cmd(id: u16, off: u64, n: u32) -> Vec<u8> {
    let body = RegionAccess { offset: off, region: 7, count: n }.encode();
    let mut v = Header::command_hdr(id, CMD_REGION_READ, body.len()).encode().to_vec();
    v.extend_from_slice(&body);
    v
}

fn read_reply(s: &mut UnixStream, id: u16) -> Vec<u8> {
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut h = [0u8; 16];
    s.read_exact(&mut h).unwrap();
    let hdr = Header::decode(&h).unwrap();
    assert!(hdr.is_reply() && !hdr.is_error() && hdr.id == id, "{hdr:?}");
    let mut b = vec![0u8; hdr.size as usize - 16];
    s.read_exact(&mut b).unwrap();
    b
}

/// Polls until `f` holds or `secs` pass; each poll waits at most 20 ms, so the whole wait is bounded.
fn poll_until(srv: &mut Server, dev: &mut RefDevice, secs: u64, f: impl Fn(&Server) -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        srv.poll(dev, Duration::from_millis(20)).unwrap();
        if f(srv) {
            return true;
        }
    }
    false
}

#[test]
fn a_header_split_across_polls_is_reassembled_and_poll_never_waits_for_it() {
    let (a, mut c) = UnixStream::pair().unwrap();
    let mut srv = Server::from_stream(a, ref_config());
    let mut dev = RefDevice::new();
    let msg = read_cmd(7, 0, 4);
    // 5 bytes of the header, then silence: poll returns each time (bounded by its own timeout), nothing handled
    c.write_all(&msg[..5]).unwrap();
    let t0 = Instant::now();
    for _ in 0..4 {
        assert_eq!(srv.poll(&mut dev, Duration::from_millis(30)).unwrap(), 0);
    }
    assert!(t0.elapsed() < Duration::from_secs(2), "poll waited for the rest of the header: {:?}", t0.elapsed());
    assert!(srv.is_connected());
    // the rest of the header, still without the body (a command with a body)
    c.write_all(&msg[5..16]).unwrap();
    assert_eq!(srv.poll(&mut dev, Duration::from_millis(30)).unwrap(), 0);
    // the body in two pieces
    c.write_all(&msg[16..22]).unwrap();
    assert_eq!(srv.poll(&mut dev, Duration::from_millis(30)).unwrap(), 0);
    c.write_all(&msg[22..]).unwrap();
    assert!(poll_until(&mut srv, &mut dev, 5, |s| s.command_log().len() == 1));
    let b = read_reply(&mut c, 7);
    assert_eq!(&b[16..], &[0x34, 0x12, 0x78, 0x56]);
    // two commands in one write, and a third arriving byte by byte
    let mut two = read_cmd(8, 0, 4);
    two.extend_from_slice(&read_cmd(9, 0, 4));
    c.write_all(&two).unwrap();
    for b in read_cmd(10, 0, 4) {
        c.write_all(&[b]).unwrap();
        srv.poll(&mut dev, Duration::ZERO).unwrap();
    }
    assert!(poll_until(&mut srv, &mut dev, 5, |s| s.command_log().len() == 4));
    for id in 8..=10 {
        read_reply(&mut c, id);
    }
}

#[test]
fn descriptors_sent_with_a_partial_header_are_kept() {
    let (a, c) = UnixStream::pair().unwrap();
    let mut srv = Server::from_stream(a, ref_config());
    let mut dev = RefDevice::new();
    let backing = memfd(0x4000);
    let d = DmaMap { argsz: 32, flags: DMA_FLAG_READ | DMA_FLAG_WRITE, offset: 0, address: 0x10_0000, size: 0x4000 };
    let body = d.encode();
    let h = Header::command_hdr(3, CMD_DMA_MAP, body.len()).encode();
    // the SCM_RIGHTS descriptor rides on the first 6 bytes of the header; the rest follows later
    sys::send_with_fds(c.as_raw_fd(), &[&h[..6]], &[backing.as_raw_fd()]).unwrap();
    assert_eq!(srv.poll(&mut dev, Duration::from_millis(30)).unwrap(), 0);
    let mut c = c;
    c.write_all(&h[6..]).unwrap();
    assert_eq!(srv.poll(&mut dev, Duration::from_millis(30)).unwrap(), 0);
    c.write_all(&body).unwrap();
    assert!(poll_until(&mut srv, &mut dev, 5, |s| !s.dma_regions().is_empty()));
    let r = srv.dma_regions();
    assert_eq!((r[0].iova, r[0].size, r[0].direct), (0x10_0000, 0x4000, true), "the descriptor was lost: {r:?}");
    read_reply(&mut c, 3);
}

#[test]
fn an_oversized_message_disconnects_the_client_not_the_server() {
    let (a, mut c) = UnixStream::pair().unwrap();
    let mut srv = Server::from_stream(a, ref_config());
    let mut dev = RefDevice::new();
    let mut h = Header::command_hdr(1, CMD_REGION_READ, 0);
    h.size = u32::MAX;
    c.write_all(&h.encode()).unwrap();
    assert!(poll_until(&mut srv, &mut dev, 5, |s| !s.is_connected()));
}

#[test]
fn a_client_that_stalls_mid_message_is_dropped_after_the_stall_timeout() {
    let (a, mut c) = UnixStream::pair().unwrap();
    let mut cfg = ref_config();
    cfg.stall_timeout = Duration::from_millis(300);
    let mut srv = Server::from_stream(a, cfg);
    let mut dev = RefDevice::new();
    c.write_all(&read_cmd(1, 0, 4)[..9]).unwrap();
    assert_eq!(srv.poll(&mut dev, Duration::from_millis(20)).unwrap(), 0);
    assert!(srv.is_connected(), "dropped before the stall timeout");
    assert!(poll_until(&mut srv, &mut dev, 5, |s| !s.is_connected()), "stalled client never dropped");
}

#[test]
fn a_second_client_is_refused_and_the_first_keeps_working() {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("vfio-transport-{}.sock", std::process::id()));
    let mut srv = Server::bind(&path, ref_config()).unwrap();
    let mut dev = RefDevice::new();
    let mut first = UnixStream::connect(&path).unwrap();
    assert!(poll_until(&mut srv, &mut dev, 5, Server::is_connected));
    // second and third clients: accepted and closed at once, they see EOF, the first is undisturbed
    let mut second = UnixStream::connect(&path).unwrap();
    let mut third = UnixStream::connect(&path).unwrap();
    assert!(poll_until(&mut srv, &mut dev, 5, |s| s.rejected_connections() == 2));
    for s in [&mut second, &mut third] {
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut b = [0u8; 16];
        assert_eq!(s.read(&mut b).unwrap(), 0, "a refused client must see EOF");
    }
    first.write_all(&read_cmd(5, 0, 4)).unwrap();
    assert!(poll_until(&mut srv, &mut dev, 5, |s| s.command_log().len() == 1));
    read_reply(&mut first, 5);
    // the first leaves; a new client is then served
    drop(first);
    assert!(poll_until(&mut srv, &mut dev, 5, |s| !s.is_connected()));
    let mut again = UnixStream::connect(&path).unwrap();
    again.write_all(&read_cmd(6, 0, 4)).unwrap();
    assert!(poll_until(&mut srv, &mut dev, 5, |s| s.command_log().len() == 2));
    read_reply(&mut again, 6);
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_client_that_stops_reading_is_cut_off_after_the_send_timeout() {
    let (a, mut c) = UnixStream::pair().unwrap();
    let mut cfg = ref_config();
    cfg.send_timeout = Duration::from_millis(300);
    let mut srv = Server::from_stream(a, cfg);
    let mut dev = RefDevice::new();
    // 4 KB replies, never read: the socket buffer fills, the server's send waits at most the timeout, then drops the client
    c.set_nonblocking(true).unwrap();
    let t0 = Instant::now();
    let mut id = 0u16;
    while srv.is_connected() && t0.elapsed() < Duration::from_secs(20) {
        id += 1;
        if c.write_all(&read_cmd(id, 0, 4096)).is_err() {
            break;
        }
        srv.poll(&mut dev, Duration::from_millis(1)).unwrap();
    }
    assert!(!srv.is_connected(), "the server never gave up on a client that does not read");
    assert!(t0.elapsed() < Duration::from_secs(15), "took {:?}", t0.elapsed());
}
