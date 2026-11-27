// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The vfio-user server: socket transport, command dispatch, DMA region table, interrupt eventfds.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::msg::*;
use crate::sys;
use crate::{Device, ReadStatus, region};

const ENOENT: u32 = 2;
const ENOMEM: u32 = 12;
const EEXIST: u32 = 17;
const EINVAL: u32 = 22;
const ENOSYS: u32 = 38;

/// Interrupt types, numbered as `VFIO_PCI_*_IRQ_INDEX` (section "VFIO_USER_DEVICE_GET_IRQ_INFO").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrqType {
    Intx = 0,
    Msi = 1,
    Msix = 2,
    Err = 3,
    Req = 4,
}
const NUM_IRQS: usize = 5;

/// Static device description and protocol limits.
#[derive(Clone, Debug)]
pub struct Config {
    /// Size in bytes of each vfio region (BAR0-5, ROM, CONFIG, VGA); 0 = region absent.
    pub region_sizes: [u64; region::COUNT as usize],
    /// Number of vectors per IRQ index (INTx, MSI, MSI-X, ERR, REQ); 0 = unsupported.
    pub irq_counts: [u32; NUM_IRQS],
    /// `max_data_xfer_size` capability we advertise (bytes of payload per message).
    pub max_data_xfer_size: u32,
    /// `max_msg_fds` capability we advertise (clamped to what we can receive).
    pub max_msg_fds: u32,
    /// A client that has sent part of a message and then sends nothing for this long is disconnected (the partial message is
    /// kept meanwhile; `poll` never waits for it). `Duration::ZERO` = never.
    pub stall_timeout: Duration,
    /// A reply (or DMA request) the client does not accept for this long (its socket buffer stays full) disconnects it, so a
    /// client that stops reading cannot block `poll` or a DMA access forever.
    pub send_timeout: Duration,
}

impl Default for Config {
    fn default() -> Self {
        let mut region_sizes = [0u64; region::COUNT as usize];
        region_sizes[region::CONFIG as usize] = 4096;
        Config {
            region_sizes,
            irq_counts: [1, 32, 64, 1, 1],
            max_data_xfer_size: 1 << 20,
            max_msg_fds: 32,
            stall_timeout: Duration::from_secs(30),
            send_timeout: Duration::from_secs(10),
        }
    }
}

impl Config {
    /// Sets the size of a BAR (0-5), ROM (6), config (7) or VGA (8) region.
    pub fn with_region(mut self, index: u32, size: u64) -> Self {
        self.region_sizes[index as usize] = size;
        self
    }
    pub fn with_irq_count(mut self, t: IrqType, n: u32) -> Self {
        self.irq_counts[t as usize] = n;
        self
    }
}

/// One entry of the command log (what the client sent).
#[derive(Clone, Debug)]
pub struct LogRecord {
    pub id: u16,
    pub command: u16,
    pub size: u32,
    pub nfds: usize,
    /// Short decoded detail (region/offset/count, address/size, ...).
    pub detail: String,
}

impl std::fmt::Display for LogRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "id={} {} size={} fds={} {}",
            self.id,
            command_name(self.command),
            self.size,
            self.nfds,
            self.detail
        )
    }
}

/// A mapped guest region as visible to the simulator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaRegionInfo {
    pub iova: u64,
    pub size: u64,
    /// True when the region is accessible directly (mmap or file I/O), false for message-based access.
    pub direct: bool,
}

enum Access {
    Mmap { map: sys::Mapping, delta: usize },
    File { fd: OwnedFd, offset: u64 },
    Message,
}

struct DmaRegion {
    addr: u64,
    size: u64,
    flags: u32,
    access: Access,
}

#[derive(Default)]
struct IrqSlot {
    fd: Option<OwnedFd>,
    masked: bool,
}

struct Msg {
    hdr: Header,
    body: Vec<u8>,
    fds: Vec<OwnedFd>,
}

struct PendingRead {
    hdr: Header,
    acc: RegionAccess,
}

/// A message being reassembled from the non-blocking socket: header then body, with the descriptors that arrived with any
/// of its bytes.
#[derive(Default)]
struct Rx {
    buf: Vec<u8>,
    fds: Vec<OwnedFd>,
    /// When the last byte of the current partial message arrived (`None` while no message is partial).
    last: Option<Instant>,
}

/// Result of one attempt to take a message off the socket.
enum Recv {
    Msg(Msg),
    /// No complete message yet (the partial one is kept).
    Pending,
    /// The client closed the connection.
    Eof,
}

/// The vfio-user server: owns the listening socket and (at most) one client connection. A second client that connects while one
/// is served is accepted and closed at once (it sees EOF); the served client is not disturbed.
pub struct Server {
    listener: Option<UnixListener>,
    conn: Option<UnixStream>,
    rx: Rx,
    rejected: u64,
    cfg: Config,
    dma: Vec<DmaRegion>,
    irqs: [Vec<IrqSlot>; NUM_IRQS],
    pending_reads: HashMap<u16, PendingRead>,
    queue: VecDeque<Msg>,
    next_id: u16,
    max_xfer: u32,
    log: Vec<LogRecord>,
    echo_log: bool,
}

const LOG_CAP: usize = 8192;

impl Server {
    /// Binds a Unix listener at `path` (an existing stale socket file is removed).
    pub fn bind(path: impl AsRef<Path>, cfg: Config) -> io::Result<Server> {
        let _ = std::fs::remove_file(path.as_ref());
        let l = UnixListener::bind(path)?;
        l.set_nonblocking(true)?;
        let mut s = Server::new(cfg);
        s.listener = Some(l);
        Ok(s)
    }

    /// Serves an already-connected stream (no listener); used by tests and by embedders that accept themselves.
    pub fn from_stream(stream: UnixStream, cfg: Config) -> Server {
        let mut s = Server::new(cfg);
        stream.set_nonblocking(true).ok();
        s.conn = Some(stream);
        s
    }

    fn new(mut cfg: Config) -> Server {
        cfg.max_msg_fds = cfg.max_msg_fds.min(sys::MAX_FDS as u32);
        let irqs =
            std::array::from_fn(|i| (0..cfg.irq_counts[i]).map(|_| IrqSlot::default()).collect());
        let max_xfer = cfg.max_data_xfer_size;
        Server {
            listener: None,
            conn: None,
            rx: Rx::default(),
            rejected: 0,
            cfg,
            dma: Vec::new(),
            irqs,
            pending_reads: HashMap::new(),
            queue: VecDeque::new(),
            next_id: 1,
            max_xfer,
            log: Vec::new(),
            echo_log: false,
        }
    }

    /// Prints each received command to stderr as it arrives (for debugging).
    pub fn set_echo_log(&mut self, on: bool) {
        self.echo_log = on;
    }

    /// Commands received from the client, in order (capped at 8192 entries).
    pub fn command_log(&self) -> &[LogRecord] {
        &self.log
    }

    pub fn is_connected(&self) -> bool {
        self.conn.is_some()
    }

    /// Connections refused (accepted and closed) because a client was already being served.
    pub fn rejected_connections(&self) -> u64 {
        self.rejected
    }

    /// Currently mapped guest regions.
    pub fn dma_regions(&self) -> Vec<DmaRegionInfo> {
        self.dma
            .iter()
            .map(|r| DmaRegionInfo {
                iova: r.addr,
                size: r.size,
                direct: !matches!(r.access, Access::Message),
            })
            .collect()
    }

    fn disconnect(&mut self) {
        self.conn = None;
        self.rx = Rx::default();
        self.dma.clear();
        self.pending_reads.clear();
        self.queue.clear();
        for v in &mut self.irqs {
            for s in v.iter_mut() {
                *s = IrqSlot::default();
            }
        }
        self.max_xfer = self.cfg.max_data_xfer_size;
    }

    /// Processes pending connections and messages, waiting up to `timeout` for activity. Returns the number of
    /// client commands handled.
    pub fn poll(&mut self, dev: &mut dyn Device, timeout: Duration) -> io::Result<usize> {
        let mut handled = 0;
        while let Some(m) = self.queue.pop_front() {
            self.handle(m, dev);
            handled += 1;
        }
        let mut timeout_ms = timeout.as_millis().min(i32::MAX as u128) as i32;
        loop {
            let mut fds: Vec<RawFd> = Vec::new();
            if let Some(l) = &self.listener {
                fds.push(l.as_raw_fd());
            }
            let have_listener = !fds.is_empty();
            if let Some(c) = &self.conn {
                fds.push(c.as_raw_fd());
            }
            if fds.is_empty() {
                return Ok(handled);
            }
            let ready = sys::poll_readable(&fds, timeout_ms)?;
            timeout_ms = 0;
            let mut any = false;
            let mut ci = 0;
            if have_listener {
                ci = 1;
                if ready[0] {
                    any = true;
                    // every pending connection: the first becomes the client when none is served, the others are closed
                    if let Some(l) = &self.listener {
                        loop {
                            match l.accept() {
                                Ok((s, _)) => {
                                    if self.conn.is_none() {
                                        s.set_nonblocking(true)?;
                                        self.rx = Rx::default();
                                        self.conn = Some(s);
                                    } else {
                                        self.rejected += 1;
                                        drop(s);
                                    }
                                }
                                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                                Err(e) => return Err(e),
                            }
                        }
                    }
                }
            }
            if self.conn.is_some() && ready.get(ci).copied().unwrap_or(false) {
                any = true;
                // everything that has arrived, as complete messages; a partial message stays in `rx` for a later poll
                while handled < 256 && self.conn.is_some() {
                    match self.recv_msg() {
                        Ok(Recv::Msg(m)) => {
                            self.handle(m, dev);
                            handled += 1;
                        }
                        Ok(Recv::Pending) => break,
                        Ok(Recv::Eof) | Err(_) => self.disconnect(),
                    }
                }
            }
            let stalled = self.rx.last.is_some_and(|t| t.elapsed() > self.cfg.stall_timeout);
            if self.conn.is_some() && !self.cfg.stall_timeout.is_zero() && stalled {
                self.disconnect();
            }
            if !any || handled >= 256 {
                return Ok(handled);
            }
        }
    }

    // ---- transport -------------------------------------------------------------------------------------------

    /// Takes whatever the socket has and returns the next complete message, keeping a partial one in `self.rx`; never blocks.
    fn recv_msg(&mut self) -> io::Result<Recv> {
        let sock = self
            .conn
            .as_ref()
            .ok_or(io::ErrorKind::NotConnected)?
            .as_raw_fd();
        let limit = self.cfg.max_data_xfer_size as usize + 4096;
        loop {
            let have = self.rx.buf.len();
            let target = if have < HEADER_LEN {
                HEADER_LEN
            } else {
                let size = Header::decode(&self.rx.buf[..HEADER_LEN]).unwrap().size as usize;
                if !(HEADER_LEN..=limit).contains(&size) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "bad vfio-user message size",
                    ));
                }
                size
            };
            if have >= target {
                let mut buf = std::mem::take(&mut self.rx.buf);
                let fds = std::mem::take(&mut self.rx.fds);
                self.rx.last = None;
                let hdr = Header::decode(&buf[..HEADER_LEN]).unwrap();
                let body = buf.split_off(HEADER_LEN);
                return Ok(Recv::Msg(Msg { hdr, body, fds }));
            }
            self.rx.buf.resize(target, 0);
            match sys::recv_with_fds(sock, &mut self.rx.buf[have..], &mut self.rx.fds) {
                Ok(0) => {
                    self.rx.buf.truncate(have);
                    return Ok(Recv::Eof);
                }
                Ok(n) => {
                    self.rx.buf.truncate(have + n);
                    self.rx.last = Some(Instant::now());
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    self.rx.buf.truncate(have);
                    return Ok(Recv::Pending);
                }
                Err(e) => {
                    self.rx.buf.truncate(have);
                    return Err(e);
                }
            }
        }
    }

    /// Sends one message to the (non-blocking) client socket, waiting for buffer space at most `send_timeout` in total.
    fn send(&mut self, hdr: Header, body: &[u8], fds: &[RawFd]) -> io::Result<()> {
        let sock = self
            .conn
            .as_ref()
            .ok_or(io::ErrorKind::NotConnected)?
            .as_raw_fd();
        let h = hdr.encode();
        let total = HEADER_LEN + body.len();
        let deadline = Instant::now() + self.cfg.send_timeout;
        let mut sent = 0;
        while sent < total {
            let r = if sent == 0 {
                sys::send_with_fds(sock, &[&h, body], fds)
            } else if sent < HEADER_LEN {
                sys::send_with_fds(sock, &[&h[sent..], body], &[])
            } else {
                sys::send_with_fds(sock, &[&body[sent - HEADER_LEN..]], &[])
            };
            match r {
                Ok(n) => sent += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() || !sys::poll_writable(sock, left.as_millis().clamp(1, i32::MAX as u128) as i32)? {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn reply(&mut self, req: &Header, body: &[u8]) {
        if req.no_reply() {
            return;
        }
        if self.send(req.reply_to(body.len()), body, &[]).is_err() {
            self.disconnect();
        }
    }

    fn reply_err(&mut self, req: &Header, errno: u32) {
        if self.send(req.error_to(errno), &[], &[]).is_err() {
            self.disconnect();
        }
    }

    // ---- dispatch --------------------------------------------------------------------------------------------

    fn record(&mut self, m: &Msg, detail: String) {
        let r = LogRecord {
            id: m.hdr.id,
            command: m.hdr.command,
            size: m.hdr.size,
            nfds: m.fds.len(),
            detail,
        };
        if self.echo_log {
            eprintln!("vfio-user: {r}");
        }
        if self.log.len() < LOG_CAP {
            self.log.push(r);
        }
    }

    fn handle(&mut self, m: Msg, dev: &mut dyn Device) {
        if m.hdr.is_reply() {
            // An unsolicited reply (nothing outstanding except inside dma_read/dma_write): ignore.
            return;
        }
        let b = &m.body;
        match m.hdr.command {
            CMD_VERSION => {
                let detail = if b.len() >= 4 {
                    format!(
                        "v{}.{} {}",
                        u16::from_ne_bytes([b[0], b[1]]),
                        u16::from_ne_bytes([b[2], b[3]]),
                        json_text(&b[4..])
                    )
                } else {
                    String::new()
                };
                self.record(&m, detail);
                self.on_version(&m)
            }
            CMD_DMA_MAP => {
                let detail = DmaMap::decode(b)
                    .map(|d| format!("{d:x?}"))
                    .unwrap_or_default();
                self.record(&m, detail);
                self.on_dma_map(m)
            }
            CMD_DMA_UNMAP => {
                let detail = DmaUnmap::decode(b)
                    .map(|d| format!("{d:x?}"))
                    .unwrap_or_default();
                self.record(&m, detail);
                self.on_dma_unmap(&m)
            }
            CMD_DEVICE_GET_INFO => {
                self.record(&m, String::new());
                let mut v = Vec::new();
                put32(&mut v, 16);
                put32(&mut v, DEVICE_FLAG_RESET | DEVICE_FLAG_PCI);
                put32(&mut v, region::COUNT);
                put32(&mut v, NUM_IRQS as u32);
                self.reply(&m.hdr, &v)
            }
            CMD_DEVICE_GET_REGION_INFO => {
                let idx = if b.len() >= 12 { rd32(b, 8) } else { u32::MAX };
                self.record(&m, format!("region={idx}"));
                self.on_region_info(&m, idx)
            }
            CMD_DEVICE_GET_IRQ_INFO => {
                let idx = if b.len() >= 12 { rd32(b, 8) } else { u32::MAX };
                self.record(&m, format!("index={idx}"));
                self.on_irq_info(&m, idx)
            }
            CMD_DEVICE_SET_IRQS => {
                let detail = SetIrqs::decode(b)
                    .map(|d| format!("{d:x?}"))
                    .unwrap_or_default();
                self.record(&m, detail);
                self.on_set_irqs(m)
            }
            CMD_REGION_READ | CMD_REGION_WRITE => {
                let detail = RegionAccess::decode(b)
                    .map(|d| format!("{d:x?}"))
                    .unwrap_or_default();
                self.record(&m, detail);
                self.on_region_access(&m, dev)
            }
            CMD_DEVICE_RESET => {
                self.record(&m, String::new());
                dev.reset();
                self.reply(&m.hdr, &[])
            }
            _ => {
                // GET_REGION_IO_FDS, WRITE_MULTI, DEVICE_FEATURE, MIG_DATA_*, DMA_READ/WRITE-as-command, unknown.
                self.record(&m, String::new());
                self.reply_err(&m.hdr, ENOSYS)
            }
        }
    }

    /// Section "VFIO_USER_VERSION".
    fn on_version(&mut self, m: &Msg) {
        let b = &m.body;
        if b.len() < 4 {
            return self.reply_err(&m.hdr, EINVAL);
        }
        let major = u16::from_ne_bytes([b[0], b[1]]);
        let minor = u16::from_ne_bytes([b[2], b[3]]);
        if major != 0 {
            return self.reply_err(&m.hdr, EINVAL);
        }
        let json = json_text(&b[4..]);
        let client_xfer = json_number(&json, "max_data_xfer_size").unwrap_or(1 << 20) as u32;
        // Bound DMA_READ/WRITE payloads by what the client accepts, and our own advertised limit.
        self.max_xfer = self.cfg.max_data_xfer_size.min(client_xfer);
        // The reply's capabilities must not exceed the proposal (QEMU rejects a larger max_msg_fds).
        let msg_fds = self
            .cfg
            .max_msg_fds
            .min(json_number(&json, "max_msg_fds").unwrap_or(1) as u32)
            .max(1);
        let caps = format!(
            "{{\"capabilities\":{{\"max_msg_fds\":{},\"max_data_xfer_size\":{},\"max_dma_maps\":65535,\"pgsizes\":4096}}}}",
            msg_fds, self.max_xfer
        );
        let mut v = Vec::new();
        v.extend_from_slice(&0u16.to_ne_bytes());
        v.extend_from_slice(&minor.min(1).to_ne_bytes());
        v.extend_from_slice(caps.as_bytes());
        v.push(0);
        self.reply(&m.hdr, &v)
    }

    /// Section "VFIO_USER_DMA_MAP".
    fn on_dma_map(&mut self, mut m: Msg) {
        let Some(d) = DmaMap::decode(&m.body) else {
            return self.reply_err(&m.hdr, EINVAL);
        };
        let end = d.address.checked_add(d.size);
        if d.size == 0 || end.is_none() {
            return self.reply_err(&m.hdr, EINVAL);
        }
        let end = end.unwrap();
        if self
            .dma
            .iter()
            .any(|r| d.address < r.addr + r.size && r.addr < end)
        {
            return self.reply_err(&m.hdr, EEXIST);
        }
        let fd = if m.fds.is_empty() {
            None
        } else {
            Some(m.fds.remove(0))
        };
        let want_mmap = d.flags & DMA_FLAG_MMAP != 0;
        let want_file = d.flags & DMA_FLAG_FILE_IO != 0;
        let access = match fd {
            None if want_mmap || want_file => return self.reply_err(&m.hdr, EINVAL),
            None => Access::Message,
            Some(fd) if want_file && !want_mmap => Access::File {
                fd,
                offset: d.offset,
            },
            Some(fd) => {
                let delta = (d.offset % 4096) as usize;
                let mut prot = 0;
                if d.flags & DMA_FLAG_READ != 0 {
                    prot |= sys::PROT_READ;
                }
                if d.flags & DMA_FLAG_WRITE != 0 {
                    prot |= sys::PROT_WRITE;
                }
                if prot == 0 {
                    prot = sys::PROT_READ | sys::PROT_WRITE;
                }
                match sys::Mapping::new(
                    fd.as_raw_fd(),
                    d.offset - delta as u64,
                    d.size as usize + delta,
                    prot,
                ) {
                    Ok(map) => Access::Mmap { map, delta },
                    Err(_) if !want_mmap => Access::File {
                        fd,
                        offset: d.offset,
                    },
                    Err(_) => return self.reply_err(&m.hdr, ENOMEM),
                }
            }
        };
        self.dma.push(DmaRegion {
            addr: d.address,
            size: d.size,
            flags: d.flags,
            access,
        });
        self.reply(&m.hdr, &d.encode())
    }

    /// Section "VFIO_USER_DMA_UNMAP": the range must match a prior mapping exactly; the reply carries the entry.
    fn on_dma_unmap(&mut self, m: &Msg) {
        let Some(u) = DmaUnmap::decode(&m.body) else {
            return self.reply_err(&m.hdr, EINVAL);
        };
        let Some(i) = self
            .dma
            .iter()
            .position(|r| r.addr == u.address && r.size == u.size)
        else {
            return self.reply_err(&m.hdr, ENOENT);
        };
        let r = self.dma.remove(i);
        let echo = DmaUnmap {
            argsz: u.argsz,
            flags: 0,
            address: r.addr,
            size: r.size,
        };
        self.reply(&m.hdr, &echo.encode())
    }

    /// Section "VFIO_USER_DEVICE_GET_REGION_INFO": 32-byte reply, read/write flags, never mmap.
    fn on_region_info(&mut self, m: &Msg, idx: u32) {
        if idx >= region::COUNT {
            return self.reply_err(&m.hdr, EINVAL);
        }
        let size = self.cfg.region_sizes[idx as usize];
        let flags = if size > 0 {
            REGION_FLAG_READ | REGION_FLAG_WRITE
        } else {
            0
        };
        let mut v = Vec::new();
        put32(&mut v, 32);
        put32(&mut v, flags);
        put32(&mut v, idx);
        put32(&mut v, 0); // cap_offset
        put64(&mut v, size);
        put64(&mut v, 0); // offset (only meaningful for mmap)
        self.reply(&m.hdr, &v)
    }

    /// Section "VFIO_USER_DEVICE_GET_IRQ_INFO".
    fn on_irq_info(&mut self, m: &Msg, idx: u32) {
        if idx as usize >= NUM_IRQS {
            return self.reply_err(&m.hdr, EINVAL);
        }
        let count = self.cfg.irq_counts[idx as usize];
        let mut flags = IRQ_INFO_EVENTFD;
        if idx <= IrqType::Msi as u32 {
            flags |= IRQ_INFO_MASKABLE;
        }
        let mut v = Vec::new();
        put32(&mut v, 16);
        put32(&mut v, if count > 0 { flags } else { 0 });
        put32(&mut v, idx);
        put32(&mut v, count);
        self.reply(&m.hdr, &v)
    }

    /// Section "VFIO_USER_DEVICE_SET_IRQS".
    fn on_set_irqs(&mut self, mut m: Msg) {
        let Some(s) = SetIrqs::decode(&m.body) else {
            return self.reply_err(&m.hdr, EINVAL);
        };
        let idx = s.index as usize;
        if idx >= NUM_IRQS {
            return self.reply_err(&m.hdr, EINVAL);
        }
        let n = self.irqs[idx].len() as u64;
        let data_kind = s.flags & (IRQ_SET_DATA_NONE | IRQ_SET_DATA_BOOL | IRQ_SET_DATA_EVENTFD);
        let action =
            s.flags & (IRQ_SET_ACTION_MASK | IRQ_SET_ACTION_UNMASK | IRQ_SET_ACTION_TRIGGER);
        if data_kind.count_ones() != 1 || action.count_ones() != 1 {
            return self.reply_err(&m.hdr, EINVAL);
        }
        // start=0,count=0 with DATA_NONE disables every vector of the index.
        let disable_all = s.start == 0 && s.count == 0 && data_kind == IRQ_SET_DATA_NONE;
        if !disable_all && u64::from(s.start) + u64::from(s.count) > n {
            return self.reply_err(&m.hdr, EINVAL);
        }
        if disable_all {
            for slot in &mut self.irqs[idx] {
                slot.fd = None;
                slot.masked = false;
            }
            return self.reply(&m.hdr, &[]);
        }
        let range = s.start as usize..(s.start + s.count) as usize;
        match (data_kind, action) {
            (IRQ_SET_DATA_EVENTFD, IRQ_SET_ACTION_TRIGGER) => {
                if m.fds.len() > s.count as usize {
                    return self.reply_err(&m.hdr, EINVAL);
                }
                let mut fds = std::mem::take(&mut m.fds).into_iter();
                for slot in &mut self.irqs[idx][range] {
                    slot.fd = fds.next(); // fewer fds than vectors de-assigns the remainder
                }
            }
            (IRQ_SET_DATA_EVENTFD, _) => return self.reply_err(&m.hdr, EINVAL),
            (_, IRQ_SET_ACTION_MASK) | (_, IRQ_SET_ACTION_UNMASK) => {
                let mask = action == IRQ_SET_ACTION_MASK;
                let bools = &m.body[SetIrqs::LEN..];
                for (i, slot) in self.irqs[idx][range].iter_mut().enumerate() {
                    if data_kind == IRQ_SET_DATA_NONE || bools.get(i).copied().unwrap_or(0) != 0 {
                        slot.masked = mask;
                    }
                }
            }
            // Client-initiated trigger of a server->client interrupt makes no sense for an endpoint: accept, ignore.
            _ => {}
        }
        self.reply(&m.hdr, &[])
    }

    /// Section "VFIO_USER_REGION_READ / VFIO_USER_REGION_WRITE".
    fn on_region_access(&mut self, m: &Msg, dev: &mut dyn Device) {
        let Some(a) = RegionAccess::decode(&m.body) else {
            return self.reply_err(&m.hdr, EINVAL);
        };
        let size = self
            .cfg
            .region_sizes
            .get(a.region as usize)
            .copied()
            .unwrap_or(0);
        let in_range = size > 0
            && a.offset
                .checked_add(u64::from(a.count))
                .is_some_and(|e| e <= size)
            && a.count <= self.cfg.max_data_xfer_size;
        if !in_range {
            return self.reply_err(&m.hdr, EINVAL);
        }
        if m.hdr.command == CMD_REGION_WRITE {
            let data = &m.body[RegionAccess::LEN..];
            if data.len() != a.count as usize {
                return self.reply_err(&m.hdr, EINVAL);
            }
            if a.region == region::CONFIG {
                dev.config_write(a.offset, data);
            } else {
                dev.bar_write(a.region, a.offset, data);
            }
            return self.reply(&m.hdr, &a.encode());
        }
        let mut v = a.encode();
        v.resize(RegionAccess::LEN + a.count as usize, 0);
        let status = if a.region == region::CONFIG {
            dev.config_read_deferrable(a.offset, &mut v[RegionAccess::LEN..], m.hdr.id)
        } else {
            dev.bar_read(a.region, a.offset, &mut v[RegionAccess::LEN..], m.hdr.id)
        };
        match status {
            ReadStatus::Done => self.reply(&m.hdr, &v),
            ReadStatus::Deferred => {
                self.pending_reads
                    .insert(m.hdr.id, PendingRead { hdr: m.hdr, acc: a });
            }
        }
    }

    // ---- deferred reads --------------------------------------------------------------------------------------

    /// True if a deferred read with this message id is outstanding.
    pub fn read_pending(&self, msg_id: u16) -> bool {
        self.pending_reads.contains_key(&msg_id)
    }

    /// Completes a read that [`Device::bar_read`] deferred, sending its reply. `data.len()` must equal the request's
    /// count; otherwise `InvalidInput` is returned and the read stays pending.
    pub fn complete_read(&mut self, msg_id: u16, data: &[u8]) -> io::Result<()> {
        let p = self
            .pending_reads
            .get(&msg_id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such pending read"))?;
        if data.len() != p.acc.count as usize {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "completion length differs from request count",
            ));
        }
        let p = self.pending_reads.remove(&msg_id).unwrap();
        let mut v = p.acc.encode();
        v.extend_from_slice(data);
        self.send(p.hdr.reply_to(v.len()), &v, &[])
            .inspect_err(|_| self.disconnect())
    }

    /// Fails a deferred read with an errno.
    pub fn fail_read(&mut self, msg_id: u16, errno: u32) -> io::Result<()> {
        let p = self
            .pending_reads
            .remove(&msg_id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such pending read"))?;
        self.send(p.hdr.error_to(errno), &[], &[])
            .inspect_err(|_| self.disconnect())
    }

    // ---- interrupts ------------------------------------------------------------------------------------------

    /// Signals interrupt `vector` of type `t` by writing its eventfd. Returns `Ok(false)` if no eventfd is
    /// registered or the vector is masked (nothing signalled), `Ok(true)` if signalled.
    pub fn trigger(&mut self, t: IrqType, vector: u32) -> io::Result<bool> {
        let Some(slot) = self.irqs[t as usize].get(vector as usize) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "vector out of range",
            ));
        };
        match (&slot.fd, slot.masked) {
            (Some(fd), false) => sys::eventfd_signal(fd.as_raw_fd()).map(|_| true),
            _ => Ok(false),
        }
    }

    /// Deferred reads (`Deferred` from the device) the client is still waiting for.
    pub fn pending_read_count(&self) -> usize {
        self.pending_reads.len()
    }

    /// Whether the client has masked the vector (`DEVICE_SET_IRQS` MASK; the vector of an INTx line is masked by the client
    /// after each interrupt until its end-of-interrupt unmask).
    pub fn irq_masked(&self, t: IrqType, vector: u32) -> bool {
        self.irqs[t as usize].get(vector as usize).is_some_and(|s| s.masked)
    }

    /// Whether an eventfd is currently registered for the vector.
    pub fn irq_armed(&self, t: IrqType, vector: u32) -> bool {
        self.irqs[t as usize]
            .get(vector as usize)
            .is_some_and(|s| s.fd.is_some())
    }

    // ---- DMA -------------------------------------------------------------------------------------------------

    fn region_idx(&self, iova: u64) -> Option<usize> {
        self.dma
            .iter()
            .position(|r| iova >= r.addr && iova - r.addr < r.size)
    }

    /// Reads guest memory at `iova` (mmap/file-I/O if the covering region has an fd, otherwise `DMA_READ` messages).
    /// May span adjacent regions. Fails with `NotFound` if any byte is unmapped.
    pub fn dma_read(&mut self, iova: u64, buf: &mut [u8]) -> io::Result<()> {
        self.dma_xfer(iova, Xfer::Read(buf))
    }

    /// Writes guest memory at `iova`; see [`Server::dma_read`]. Fails with `PermissionDenied` on a read-only mapping.
    pub fn dma_write(&mut self, iova: u64, data: &[u8]) -> io::Result<()> {
        self.dma_xfer(iova, Xfer::Write(data))
    }

    fn dma_xfer(&mut self, mut iova: u64, mut x: Xfer<'_>) -> io::Result<()> {
        let mut done = 0usize;
        let total = x.len();
        while done < total {
            let i = self
                .region_idx(iova)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "iova not mapped"))?;
            let r = &self.dma[i];
            let in_region = (r.addr + r.size - iova) as usize;
            let n = in_region.min(total - done);
            let rel = iova - r.addr;
            if matches!(x, Xfer::Write(_)) && r.flags & DMA_FLAG_WRITE == 0 && r.flags & 3 != 0 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            match &r.access {
                Access::Mmap { map, delta } => match &mut x {
                    Xfer::Read(b) => map.read(delta + rel as usize, &mut b[done..done + n]),
                    Xfer::Write(b) => map.write(delta + rel as usize, &b[done..done + n]),
                },
                Access::File { fd, offset } => match &mut x {
                    Xfer::Read(b) => {
                        sys::pread_exact(fd.as_raw_fd(), &mut b[done..done + n], offset + rel)?
                    }
                    Xfer::Write(b) => {
                        sys::pwrite_all(fd.as_raw_fd(), &b[done..done + n], offset + rel)?
                    }
                },
                Access::Message => {
                    let chunk = (self.max_xfer as usize).saturating_sub(32).max(1);
                    let mut o = 0;
                    while o < n {
                        let c = chunk.min(n - o);
                        match &mut x {
                            Xfer::Read(b) => {
                                self.msg_dma(iova + o as u64, &mut b[done + o..done + o + c], None)?
                            }
                            Xfer::Write(b) => self.msg_dma(
                                iova + o as u64,
                                &mut [],
                                Some(&b[done + o..done + o + c]),
                            )?,
                        }
                        o += c;
                    }
                }
            }
            done += n;
            iova += n as u64;
        }
        Ok(())
    }

    /// One `DMA_READ` (`write == None`, fills `out`) or `DMA_WRITE` message exchange (section
    /// "VFIO_USER_DMA_READ/WRITE"); other client commands arriving meanwhile are queued for the next `poll`.
    fn msg_dma(&mut self, addr: u64, out: &mut [u8], write: Option<&[u8]>) -> io::Result<()> {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let mut body = Vec::new();
        let (cmd, count) = match write {
            Some(w) => (CMD_DMA_WRITE, w.len()),
            None => (CMD_DMA_READ, out.len()),
        };
        put64(&mut body, addr);
        put64(&mut body, count as u64);
        if let Some(w) = write {
            body.extend_from_slice(w);
        }
        self.send(Header::command_hdr(id, cmd, body.len()), &body, &[])?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let sock = self
                .conn
                .as_ref()
                .ok_or(io::ErrorKind::NotConnected)?
                .as_raw_fd();
            if !sys::poll_readable(&[sock], left.as_millis() as i32)?[0] {
                continue;
            }
            let m = match self.recv_msg().inspect_err(|_| self.disconnect())? {
                Recv::Msg(m) => m,
                Recv::Pending => continue,
                Recv::Eof => {
                    self.disconnect();
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
            };
            if m.hdr.is_reply() && m.hdr.id == id {
                if m.hdr.is_error() {
                    return Err(io::Error::from_raw_os_error(m.hdr.error as i32));
                }
                if write.is_none() {
                    let data = m.body.get(16..).unwrap_or(&[]);
                    if data.len() != out.len() {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "short DMA_READ reply",
                        ));
                    }
                    out.copy_from_slice(data);
                }
                return Ok(());
            }
            if !m.hdr.is_reply() {
                self.queue.push_back(m);
            }
        }
    }
}

enum Xfer<'a> {
    Read(&'a mut [u8]),
    Write(&'a [u8]),
}
impl Xfer<'_> {
    fn len(&self) -> usize {
        match self {
            Xfer::Read(b) => b.len(),
            Xfer::Write(b) => b.len(),
        }
    }
}

fn json_text(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}
