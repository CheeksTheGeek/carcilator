// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Protocol tests: a hand-written vfio-user *client* on a socketpair drives the server end to end (no QEMU).

mod common;

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use common::{RefDevice, ref_config};
use vfio_user::msg::*;
use vfio_user::{IrqType, Server, sys};

unsafe extern "C" {
    fn memfd_create(name: *const std::ffi::c_char, flags: u32) -> i32;
    fn ftruncate(fd: i32, len: i64) -> i32;
    fn eventfd(init: u32, flags: i32) -> i32;
    fn read(fd: i32, buf: *mut u8, n: usize) -> isize;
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

fn evfd() -> OwnedFd {
    // SAFETY: plain syscall; EFD_NONBLOCK = 0x800.
    unsafe {
        let fd = eventfd(0, 0x800);
        assert!(fd >= 0);
        OwnedFd::from_raw_fd(fd)
    }
}

fn evfd_read(fd: RawFd) -> Option<u64> {
    let mut b = [0u8; 8];
    // SAFETY: valid buffer.
    let n = unsafe { read(fd, b.as_mut_ptr(), 8) };
    (n == 8).then(|| u64::from_ne_bytes(b))
}

struct Client {
    s: UnixStream,
    next: u16,
}

impl Client {
    fn send(&mut self, cmd: u16, body: &[u8], fds: &[RawFd]) -> u16 {
        let id = self.next;
        self.next += 1;
        let h = Header::command_hdr(id, cmd, body.len()).encode();
        sys::send_with_fds(self.s.as_raw_fd(), &[&h, body], fds).unwrap();
        id
    }
    fn recv(&mut self) -> (Header, Vec<u8>) {
        let mut fds = Vec::new();
        let mut h = [0u8; 16];
        let mut got = 0;
        while got < 16 {
            got += sys::recv_with_fds(self.s.as_raw_fd(), &mut h[got..], &mut fds).unwrap();
        }
        let hdr = Header::decode(&h).unwrap();
        let mut body = vec![0u8; hdr.size as usize - 16];
        let mut got = 0;
        while got < body.len() {
            got += sys::recv_with_fds(self.s.as_raw_fd(), &mut body[got..], &mut fds).unwrap();
        }
        (hdr, body)
    }
}

/// Runs `f` on a client thread while the main thread polls the server; returns when `f` finishes.
fn drive<R: Send + 'static>(
    server: &mut Server,
    dev: &mut RefDevice,
    mut c: Client,
    f: impl FnOnce(&mut Client) -> R + Send + 'static,
) -> R {
    let h = std::thread::spawn(move || f(&mut c));
    while !h.is_finished() {
        server.poll(dev, Duration::from_millis(5)).unwrap();
    }
    h.join().unwrap()
}

fn pair() -> (Server, Client) {
    let (a, b) = UnixStream::pair().unwrap();
    (
        Server::from_stream(a, ref_config()),
        Client { s: b, next: 1 },
    )
}

fn version_body() -> Vec<u8> {
    let mut v = vec![0, 0, 1, 0];
    v.extend_from_slice(br#"{"capabilities":{"max_msg_fds":8,"max_data_xfer_size":65536}}"#);
    v.push(0);
    v
}

#[test]
fn version_info_regions_irqs() {
    let (mut srv, c) = pair();
    let mut dev = RefDevice::new();
    drive(&mut srv, &mut dev, c, |c| {
        c.send(CMD_VERSION, &version_body(), &[]);
        let (h, b) = c.recv();
        assert!(h.is_reply() && !h.is_error());
        assert_eq!(
            (
                u16::from_ne_bytes([b[0], b[1]]),
                u16::from_ne_bytes([b[2], b[3]])
            ),
            (0, 1)
        );
        let j = String::from_utf8_lossy(&b[4..b.len() - 1]).into_owned();
        assert!(
            j.contains("max_msg_fds")
                && j.contains("max_data_xfer_size")
                && !j.contains("migration"),
            "{j}"
        );

        c.send(
            CMD_DEVICE_GET_INFO,
            &[16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            &[],
        );
        let (_, b) = c.recv();
        assert_eq!(
            (rd32(&b, 4), rd32(&b, 8), rd32(&b, 12)),
            (DEVICE_FLAG_RESET | DEVICE_FLAG_PCI, 9, 5)
        );

        for (idx, size, flags) in [(0u32, 65536u64, 3u32), (1, 0, 0), (7, 4096, 3), (8, 0, 0)] {
            let mut r = Vec::new();
            for x in [32u32, 0, idx, 0] {
                put32(&mut r, x);
            }
            put64(&mut r, 0);
            put64(&mut r, 0);
            c.send(CMD_DEVICE_GET_REGION_INFO, &r, &[]);
            let (h, b) = c.recv();
            assert!(!h.is_error());
            assert_eq!(
                (rd32(&b, 4), rd32(&b, 8), rd64(&b, 16)),
                (flags, idx, size),
                "region {idx}"
            );
        }
        // Out-of-range region -> EINVAL.
        let mut r = Vec::new();
        for x in [32u32, 0, 9, 0] {
            put32(&mut r, x);
        }
        r.extend_from_slice(&[0; 16]);
        c.send(CMD_DEVICE_GET_REGION_INFO, &r, &[]);
        let (h, _) = c.recv();
        assert!(h.is_error() && h.error == 22);

        for (idx, count) in [(0u32, 1u32), (1, 1), (2, 64), (3, 1), (4, 1)] {
            let mut r = Vec::new();
            for x in [16u32, 0, idx, 0] {
                put32(&mut r, x);
            }
            c.send(CMD_DEVICE_GET_IRQ_INFO, &r, &[]);
            let (_, b) = c.recv();
            assert_eq!((rd32(&b, 8), rd32(&b, 12)), (idx, count));
            assert!(rd32(&b, 4) & IRQ_INFO_EVENTFD != 0);
        }
    });
}

#[test]
fn unknown_and_unsupported_commands_get_enosys() {
    let (mut srv, c) = pair();
    let mut dev = RefDevice::new();
    drive(&mut srv, &mut dev, c, |c| {
        for cmd in [
            CMD_DEVICE_GET_REGION_IO_FDS,
            CMD_REGION_WRITE_MULTI,
            CMD_DEVICE_FEATURE,
            CMD_MIG_DATA_READ,
            999,
        ] {
            c.send(cmd, &[0; 16], &[]);
            let (h, b) = c.recv();
            assert!(
                h.is_reply() && h.is_error() && h.error == 38 && b.is_empty(),
                "cmd {cmd}"
            );
        }
    });
}

#[test]
fn region_io_config_sizing_and_bar_ram() {
    let (mut srv, c) = pair();
    let mut dev = RefDevice::new();
    let rd = |c: &mut Client, region: u32, off: u64, n: u32| {
        c.send(
            CMD_REGION_READ,
            &RegionAccess {
                offset: off,
                region,
                count: n,
            }
            .encode(),
            &[],
        )
    };
    // Config space sizing + vendor id, BAR RAM write/read, bounds error.
    drive(&mut srv, &mut dev, c, move |c| {
        rd(c, 7, 0, 4);
        let (_, b) = c.recv();
        assert_eq!(&b[16..], &[0x34, 0x12, 0x78, 0x56]);
        let mut w = RegionAccess {
            offset: 0x10,
            region: 7,
            count: 4,
        }
        .encode();
        w.extend_from_slice(&[0xff; 4]);
        c.send(CMD_REGION_WRITE, &w, &[]);
        c.recv();
        rd(c, 7, 0x10, 4);
        let (_, b) = c.recv();
        assert_eq!(
            &b[16..],
            &0xffff_0000u32.to_le_bytes(),
            "BAR0 sizing readback"
        );
        let mut w = RegionAccess {
            offset: 0x20,
            region: 0,
            count: 4,
        }
        .encode();
        w.extend_from_slice(&[1, 2, 3, 4]);
        c.send(CMD_REGION_WRITE, &w, &[]);
        let (h, b) = c.recv();
        assert!(!h.is_error() && b.len() == 16);
        rd(c, 0, 0x20, 4);
        let (_, b) = c.recv();
        assert_eq!(&b[16..], &[1, 2, 3, 4]);
        rd(c, 0, 0xfffe, 4); // crosses end of the 64 KiB BAR
        let (h, _) = c.recv();
        assert!(h.is_error() && h.error == 22);
        rd(c, 2, 0, 4); // absent BAR
        let (h, _) = c.recv();
        assert!(h.is_error());
    });
    assert!(dev.deferred.is_empty());
}

#[test]
fn deferred_reply_delivered_and_reset() {
    let (mut srv, mut c) = pair();
    let mut dev = RefDevice::new();
    dev.defer_offset = Some(0x100);
    let id = c.send(
        CMD_REGION_READ,
        &RegionAccess {
            offset: 0x100,
            region: 0,
            count: 4,
        }
        .encode(),
        &[],
    );
    while srv.command_log().is_empty() {
        srv.poll(&mut dev, Duration::from_millis(5)).unwrap();
    }
    assert!(srv.read_pending(id));
    assert_eq!(srv.pending_read_count(), 1);
    srv.complete_read(id, &[9, 8, 7, 6]).unwrap();
    assert_eq!(srv.pending_read_count(), 0);
    let (h, b) = c.recv();
    assert_eq!(h.id, id);
    assert_eq!(&b[16..], &[9, 8, 7, 6]);
    c.send(CMD_DEVICE_RESET, &[], &[]);
    let (h, _) = c.recv_after(&mut srv, &mut dev);
    assert!(!h.is_error());
    assert_eq!(dev.resets, 1);
}

impl Client {
    /// Polls the server until a reply is readable, then reads it.
    fn recv_after(&mut self, srv: &mut Server, dev: &mut RefDevice) -> (Header, Vec<u8>) {
        loop {
            srv.poll(dev, Duration::from_millis(5)).unwrap();
            let ready = sys::poll_readable(&[self.s.as_raw_fd()], 0).unwrap()[0];
            if ready {
                return self.recv();
            }
        }
    }
}

#[test]
fn dma_map_mmap_and_unmap() {
    let (mut srv, mut c) = pair();
    let mut dev = RefDevice::new();
    let backing = memfd(0x4000);
    // Pre-seed backing memory through our own mapping.
    let m = sys::Mapping::new(
        backing.as_raw_fd(),
        0,
        0x4000,
        sys::PROT_READ | sys::PROT_WRITE,
    )
    .unwrap();
    m.write(0x1008, b"hello-guest");
    // Map iova 0x10_0000.. to file offset 0x1000 (page aligned) and a second region with unaligned offset.
    let d = DmaMap {
        argsz: 32,
        flags: DMA_FLAG_READ | DMA_FLAG_WRITE,
        offset: 0x1000,
        address: 0x10_0000,
        size: 0x2000,
    };
    c.send(CMD_DMA_MAP, &d.encode(), &[backing.as_raw_fd()]);
    let (h, b) = c.recv_after(&mut srv, &mut dev);
    assert!(!h.is_error() && b.len() == 32);
    // Duplicate/overlapping map -> EEXIST.
    c.send(CMD_DMA_MAP, &d.encode(), &[backing.as_raw_fd()]);
    let (h, _) = c.recv_after(&mut srv, &mut dev);
    assert!(h.is_error() && h.error == 17);
    // mmap flag without an fd -> EINVAL.
    let bad = DmaMap {
        flags: DMA_FLAG_MMAP | DMA_FLAG_READ,
        address: 0x90_0000,
        ..d
    };
    c.send(CMD_DMA_MAP, &bad.encode(), &[]);
    let (h, _) = c.recv_after(&mut srv, &mut dev);
    assert!(h.is_error() && h.error == 22);
    let regs = srv.dma_regions();
    assert_eq!(regs.len(), 1);
    assert!(regs[0].direct);

    let mut buf = [0u8; 11];
    srv.dma_read(0x10_0008, &mut buf).unwrap();
    assert_eq!(&buf, b"hello-guest");
    srv.dma_write(0x10_1ff0, &[0xaa; 16]).unwrap();
    let mut back = [0u8; 16];
    m.read(0x1000 + 0x1ff0, &mut back);
    assert_eq!(back, [0xaa; 16]);
    assert!(
        srv.dma_read(0x10_1ff8, &mut [0u8; 16]).is_err(),
        "crosses end of mapping"
    );
    assert!(srv.dma_read(0x20_0000, &mut [0u8; 4]).is_err());

    // Unmap must match exactly.
    let u = DmaUnmap {
        argsz: 24,
        flags: 0,
        address: 0x10_0000,
        size: 0x1000,
    };
    c.send(CMD_DMA_UNMAP, &u.encode(), &[]);
    let (h, _) = c.recv_after(&mut srv, &mut dev);
    assert!(h.is_error() && h.error == 2);
    let u = DmaUnmap { size: 0x2000, ..u };
    c.send(CMD_DMA_UNMAP, &u.encode(), &[]);
    let (h, b) = c.recv_after(&mut srv, &mut dev);
    assert!(!h.is_error());
    assert_eq!(DmaUnmap::decode(&b).unwrap().size, 0x2000);
    assert!(srv.dma_regions().is_empty());
}

#[test]
fn dma_message_fallback_without_fd() {
    let (mut srv, mut c) = pair();
    let d = DmaMap {
        argsz: 32,
        flags: DMA_FLAG_READ | DMA_FLAG_WRITE,
        offset: 0,
        address: 0x5000,
        size: 0x1000,
    };
    c.send(CMD_DMA_MAP, &d.encode(), &[]);
    let mut dev = RefDevice::new();
    c.recv_after(&mut srv, &mut dev);
    assert!(!srv.dma_regions()[0].direct);

    // Fake client answering DMA_READ/DMA_WRITE from a 4 KiB memory image, on its own thread.
    let h = std::thread::spawn(move || {
        let mut mem = vec![0u8; 0x1000];
        mem[0x10..0x14].copy_from_slice(&[5, 6, 7, 8]);
        let mut seen = Vec::new();
        for _ in 0..2 {
            let (hdr, body) = c.recv();
            seen.push(hdr.command);
            let addr = rd64(&body, 0);
            let cnt = rd64(&body, 8) as usize;
            let off = (addr - 0x5000) as usize;
            let mut reply = Vec::new();
            put64(&mut reply, addr);
            put64(&mut reply, cnt as u64);
            if hdr.command == CMD_DMA_READ {
                reply.extend_from_slice(&mem[off..off + cnt]);
            } else {
                mem[off..off + cnt].copy_from_slice(&body[16..]);
            }
            let rh = hdr.reply_to(reply.len()).encode();
            sys::send_with_fds(c.s.as_raw_fd(), &[&rh, &reply], &[]).unwrap();
        }
        (seen, mem)
    });
    let mut buf = [0u8; 4];
    srv.dma_read(0x5010, &mut buf).unwrap();
    assert_eq!(buf, [5, 6, 7, 8]);
    srv.dma_write(0x5020, &[1, 1, 2, 3]).unwrap();
    let (seen, mem) = h.join().unwrap();
    assert_eq!(seen, vec![CMD_DMA_READ, CMD_DMA_WRITE]);
    assert_eq!(&mem[0x20..0x24], &[1, 1, 2, 3]);
}

#[test]
fn irq_eventfd_trigger_mask_and_disable() {
    let (mut srv, mut c) = pair();
    let mut dev = RefDevice::new();
    let ev = evfd();
    let set = |flags: u32, index: u32, start: u32, count: u32, data: &[u8]| {
        let mut v = SetIrqs {
            argsz: 20,
            flags,
            index,
            start,
            count,
        }
        .encode();
        v.extend_from_slice(data);
        v
    };
    assert!(!srv.irq_armed(IrqType::Msi, 0));
    c.send(
        CMD_DEVICE_SET_IRQS,
        &set(
            IRQ_SET_DATA_EVENTFD | IRQ_SET_ACTION_TRIGGER,
            1,
            0,
            1,
            &[0; 4],
        ),
        &[ev.as_raw_fd()],
    );
    let (h, _) = c.recv_after(&mut srv, &mut dev);
    assert!(!h.is_error());
    assert!(srv.irq_armed(IrqType::Msi, 0));
    assert!(srv.trigger(IrqType::Msi, 0).unwrap());
    assert_eq!(evfd_read(ev.as_raw_fd()), Some(1));
    // Mask suppresses, unmask restores.
    c.send(
        CMD_DEVICE_SET_IRQS,
        &set(IRQ_SET_DATA_NONE | IRQ_SET_ACTION_MASK, 1, 0, 1, &[]),
        &[],
    );
    c.recv_after(&mut srv, &mut dev);
    assert!(!srv.trigger(IrqType::Msi, 0).unwrap());
    c.send(
        CMD_DEVICE_SET_IRQS,
        &set(IRQ_SET_DATA_NONE | IRQ_SET_ACTION_UNMASK, 1, 0, 1, &[]),
        &[],
    );
    c.recv_after(&mut srv, &mut dev);
    assert!(srv.trigger(IrqType::Msi, 0).unwrap());
    // Out-of-range vector and bad combos.
    assert!(srv.trigger(IrqType::Msi, 5).is_err());
    c.send(
        CMD_DEVICE_SET_IRQS,
        &set(IRQ_SET_DATA_EVENTFD | IRQ_SET_ACTION_TRIGGER, 1, 0, 4, &[]),
        &[],
    );
    let (h, _) = c.recv_after(&mut srv, &mut dev);
    assert!(h.is_error() && h.error == 22);
    // Disable all.
    c.send(
        CMD_DEVICE_SET_IRQS,
        &set(IRQ_SET_DATA_NONE | IRQ_SET_ACTION_TRIGGER, 1, 0, 0, &[]),
        &[],
    );
    c.recv_after(&mut srv, &mut dev);
    assert!(!srv.irq_armed(IrqType::Msi, 0));
    assert!(!srv.trigger(IrqType::Msi, 0).unwrap());
}

/// MSI-X (index 2: one eventfd per vector, a partial set of vectors armed) and INTx (index 0: the client masks the line after an
/// interrupt and unmasks at its end of interrupt, which the bridge watches through `irq_masked`).
#[test]
fn msix_vectors_and_intx_mask_state() {
    let (mut srv, mut c) = pair();
    let mut dev = RefDevice::new();
    let (e1, e3) = (evfd(), evfd());
    let set = |flags: u32, index: u32, start: u32, count: u32| {
        SetIrqs { argsz: 20, flags, index, start, count }.encode()
    };
    // vectors 0..4 with eventfds for 1 and 3 only would need -1 fds; arm vector 1 and vector 3 with two single-vector commands
    for (v, e) in [(1u32, &e1), (3u32, &e3)] {
        c.send(CMD_DEVICE_SET_IRQS, &set(IRQ_SET_DATA_EVENTFD | IRQ_SET_ACTION_TRIGGER, 2, v, 1), &[e.as_raw_fd()]);
        let (h, _) = c.recv_after(&mut srv, &mut dev);
        assert!(!h.is_error());
    }
    assert!(!srv.irq_armed(IrqType::Msix, 0) && srv.irq_armed(IrqType::Msix, 1) && srv.irq_armed(IrqType::Msix, 3));
    assert!(!srv.trigger(IrqType::Msix, 0).unwrap(), "an unarmed vector signals nothing");
    assert!(srv.trigger(IrqType::Msix, 3).unwrap());
    assert_eq!(evfd_read(e3.as_raw_fd()), Some(1));
    assert_eq!(evfd_read(e1.as_raw_fd()), None, "only vector 3 was signalled");
    assert!(srv.trigger(IrqType::Msix, 99).is_err());
    // INTx: signalled, then masked by the client (not masked before), then unmasked
    let ei = evfd();
    c.send(CMD_DEVICE_SET_IRQS, &set(IRQ_SET_DATA_EVENTFD | IRQ_SET_ACTION_TRIGGER, 0, 0, 1), &[ei.as_raw_fd()]);
    c.recv_after(&mut srv, &mut dev);
    assert!(!srv.irq_masked(IrqType::Intx, 0));
    assert!(srv.trigger(IrqType::Intx, 0).unwrap());
    assert_eq!(evfd_read(ei.as_raw_fd()), Some(1));
    c.send(CMD_DEVICE_SET_IRQS, &set(IRQ_SET_DATA_NONE | IRQ_SET_ACTION_MASK, 0, 0, 1), &[]);
    c.recv_after(&mut srv, &mut dev);
    assert!(srv.irq_masked(IrqType::Intx, 0));
    assert!(!srv.trigger(IrqType::Intx, 0).unwrap());
    c.send(CMD_DEVICE_SET_IRQS, &set(IRQ_SET_DATA_NONE | IRQ_SET_ACTION_UNMASK, 0, 0, 1), &[]);
    c.recv_after(&mut srv, &mut dev);
    assert!(!srv.irq_masked(IrqType::Intx, 0));
    assert!(srv.trigger(IrqType::Intx, 0).unwrap());
}

#[test]
fn disconnect_clears_state() {
    let (mut srv, mut c) = pair();
    let mut dev = RefDevice::new();
    let d = DmaMap {
        argsz: 32,
        flags: DMA_FLAG_READ,
        offset: 0,
        address: 0,
        size: 0x1000,
    };
    c.send(CMD_DMA_MAP, &d.encode(), &[]);
    c.recv_after(&mut srv, &mut dev);
    assert_eq!(srv.dma_regions().len(), 1);
    drop(c);
    for _ in 0..20 {
        srv.poll(&mut dev, Duration::from_millis(5)).unwrap();
    }
    assert!(!srv.is_connected());
    assert!(srv.dma_regions().is_empty());
}
