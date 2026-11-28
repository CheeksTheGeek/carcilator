// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One DMA channel engine (H2C or C2H, memory-mapped or stream): the SGDMA descriptor fetch and execution of PG195.
//! Register-visible state (`ChanRegs`) is what the host driver sees at the channel's register offsets; the engine fetches
//! descriptors from host memory through the requester, moves data between host memory and the user's AXI4 / AXI4-Stream
//! ports, and sets the status bits the driver reads.

use crate::io::{Ar, Aw, BypDesc, StBeat, W};
use crate::mm::MmMaster;
use crate::req::Requester;
use std::collections::VecDeque;

pub const DESC_MAGIC: u32 = 0xAD4B;
pub const DESC_STOP: u32 = 1;
pub const DESC_COMPLETED: u32 = 2;
pub const DESC_EOP: u32 = 0x10;

// Control register bits (PG195 H2C/C2H Channel Control 0x04)
pub const CTRL_RUN: u32 = 1;
pub const CTRL_IE_STOPPED: u32 = 1 << 1;
pub const CTRL_IE_COMPLETED: u32 = 1 << 2;
pub const CTRL_IE_ALIGN: u32 = 1 << 3;
pub const CTRL_IE_MAGIC: u32 = 1 << 4;
pub const CTRL_IE_INVLEN: u32 = 1 << 5;
pub const CTRL_IE_IDLE: u32 = 1 << 6;
pub const CTRL_IE_READ: u32 = 0x1f << 9;
pub const CTRL_IE_WRITE: u32 = 0x1f << 14;
pub const CTRL_IE_DESC: u32 = 0x1f << 19;
pub const CTRL_NON_INC: u32 = 1 << 25;
pub const CTRL_POLL_WB: u32 = 1 << 26;
pub const CTRL_NO_ST_WB: u32 = 1 << 27;
pub const CTRL_MASK: u32 = 0x0fff_fe7f;

// Status register bits (PG195 H2C/C2H Channel Status 0x40; bit numbers as libxdma.h)
pub const ST_BUSY: u32 = 1;
pub const ST_STOPPED: u32 = 1 << 1;
pub const ST_COMPLETED: u32 = 1 << 2;
pub const ST_ALIGN: u32 = 1 << 3;
pub const ST_MAGIC: u32 = 1 << 4;
pub const ST_INVLEN: u32 = 1 << 5;
pub const ST_IDLE: u32 = 1 << 6;
/// H2C: read error bits 9..13 (host read: 9 UR, 10 CA, ...), write error 14 decode / 15 slave; C2H: read error 9 decode / 10 slave;
/// descriptor-fetch error bits 19..23 (19 UR, 20 CA).
pub const ST_RD_UR: u32 = 1 << 9;
pub const ST_RD_CA: u32 = 1 << 10;
pub const ST_C2H_DECODE: u32 = 1 << 9;
pub const ST_C2H_SLAVE: u32 = 1 << 10;
pub const ST_H2C_WR_DECODE: u32 = 1 << 14;
pub const ST_H2C_WR_SLAVE: u32 = 1 << 15;
pub const ST_DESC_UR: u32 = 1 << 19;
pub const ST_DESC_CA: u32 = 1 << 20;
/// Every status bit but Busy is read/write-1-to-clear.
pub const ST_W1C: u32 = 0x00ff_fe7e;

#[derive(Clone, Debug, Default)]
pub struct ChanRegs {
    pub ctrl: u32,
    pub status: u32,
    /// Completed descriptor count (0x48).
    pub cdc: u32,
    pub ie_mask: u32,
    pub wb_lo: u32,
    pub wb_hi: u32,
    pub desc_lo: u32,
    pub desc_hi: u32,
    pub adj: u32,
    pub credits: u32,
    /// Performance monitor control (0xC0): bit 2 run, bit 0 auto. Counters live in `Chan` (`cyc`, `dat`).
    pub pmon: u32,
}

#[derive(Clone, Copy, Debug)]
struct Desc {
    control: u32,
    len: u32,
    src: u64,
    dst: u64,
    next: u64,
}

fn parse(b: &[u8]) -> Desc {
    let w = |k: usize| u32::from_le_bytes([b[4 * k], b[4 * k + 1], b[4 * k + 2], b[4 * k + 3]]);
    Desc {
        control: w(0),
        len: w(1) & 0x0fff_ffff,
        src: u64::from(w(2)) | u64::from(w(3)) << 32,
        dst: u64::from(w(4)) | u64::from(w(5)) << 32,
        next: u64::from(w(6)) | u64::from(w(7)) << 32,
    }
}

struct Fetch {
    /// (handle, bytes) of each read in order, and what has come back.
    reads: Vec<(u64, usize)>,
    next: usize,
    data: Vec<u8>,
    err: u8,
    total: usize,
    addr: u64,
    issued: usize,
}

struct Xfer {
    d: Desc,
    /// Bytes the descriptor moves (C2H stream: the buffer size; the transfer may end earlier).
    len: u64,
    /// Total bytes once known (always for MM/H2C; C2H stream after EOP or a full buffer).
    total: Option<u64>,
    // host reads (H2C)
    rd_off: u64,
    inflight: VecDeque<(u64, usize, usize)>,
    // data waiting between the two sides
    fifo: VecDeque<u8>,
    got: u64,
    // user side
    issued: u64,
    bursts: VecDeque<(usize, usize, usize)>,
    confirmed: u64,
    burst_got: usize,
    // host writes (C2H)
    host_wr: u64,
    eop: bool,
    wb_sent: bool,
}

pub struct Chan {
    pub c2h: bool,
    pub idx: usize,
    pub st: bool,
    pub r: ChanRegs,
    pub busy: bool,
    pub run: bool,
    fetch: Option<Fetch>,
    next_ptr: Option<(u64, u32)>,
    q: VecDeque<Desc>,
    xfer: Option<Xfer>,
    halted: bool,
    /// Stream input accepted but not consumed (C2H ST), the stream beat presented (H2C ST) and our ready.
    pub c2h_in: VecDeque<StBeat>,
    pub c2h_rdy: bool,
    pub st_out: Option<StBeat>,
    pub completed_total: u64,
    /// Descriptor bypass: descriptors come from the user's `*_dsc_byp_*` port into `q`.
    pub byp: bool,
    pub byp_rdy: bool,
    /// One more load is tolerated after ready fell (PG195: "one additional descriptor can be written").
    byp_slack: bool,
    /// SGDMA common block (0x6000): descriptor-fetch halt and credit mode for this channel.
    pub halt: bool,
    pub credit_en: bool,
    /// Performance monitor counters (cycles and data beats while `pmon` run is set and the engine is running).
    pub cyc: u64,
    pub dat: u64,
    /// Set when the user broke a protocol rule; the device turns it into a fatal.
    pub violation: Option<String>,
}

/// Depth of the descriptor buffer behind a bypass port: ready is high below `BYP_READY_BELOW`, a load is tolerated up to this many.
pub const BYP_DEPTH: usize = 8;
const BYP_READY_BELOW: usize = 2;

pub struct Env<'a> {
    pub req: &'a mut Requester,
    pub mm: &'a mut MmMaster,
    pub beat: usize,
}

impl Chan {
    pub fn new(c2h: bool, idx: usize, st: bool, byp: bool) -> Chan {
        Chan {
            c2h,
            idx,
            st,
            r: ChanRegs::default(),
            busy: false,
            run: false,
            fetch: None,
            next_ptr: None,
            q: VecDeque::new(),
            xfer: None,
            halted: false,
            c2h_in: VecDeque::new(),
            c2h_rdy: false,
            st_out: None,
            completed_total: 0,
            byp,
            byp_rdy: false,
            byp_slack: false,
            halt: false,
            credit_en: false,
            cyc: 0,
            dat: 0,
            violation: None,
        }
    }

    pub fn status(&self) -> u32 {
        self.r.status | u32::from(self.busy)
    }

    /// The channel's interrupt line before the IRQ block's channel enable.
    pub fn irq_line(&self) -> bool {
        self.r.status & self.r.ie_mask & !ST_BUSY != 0
    }

    /// A write to the control register (also the w1s / w1c forms, already combined into the new value).
    pub fn write_ctrl(&mut self, v: u32) {
        self.r.ctrl = v & CTRL_MASK;
        let was = self.run;
        self.run = v & CTRL_RUN != 0;
        if was && !self.run {
            // PG195 SGDMA Descriptor Credits (0x8C): credits are cleared on the falling edge of Run
            self.r.credits = 0;
        }
        if self.run && !self.busy {
            self.start();
        }
    }

    fn start(&mut self) {
        self.busy = true;
        self.halted = false;
        self.r.status &= !ST_W1C;
        self.r.cdc = 0;
        if self.r.pmon & 1 != 0 {
            // PG195 0xC0 Auto: the counters also clear when the Control register Run bit is set
            self.cyc = 0;
            self.dat = 0;
        }
        if !self.byp {
            self.q.clear();
        }
        self.fetch = None;
        self.xfer = None;
        self.next_ptr = Some((u64::from(self.r.desc_lo) | u64::from(self.r.desc_hi) << 32, self.r.adj & 0x3f));
    }

    fn log_status(&mut self, bit: u32, ie: u32) {
        if self.r.ctrl & ie != 0 {
            self.r.status |= bit;
        }
    }

    fn stop(&mut self) {
        self.busy = false;
        self.fetch = None;
        if !self.byp {
            // (a bypass channel's descriptor buffer survives: "all descriptors written to the channel are processed")
            self.q.clear();
        }
        self.xfer = None;
        self.st_out = None;
        self.c2h_rdy = false;
        self.next_ptr = None;
    }

    /// An error in an engine path: log it (when its enable bits are set) and stop the engine when they are.
    fn fail(&mut self, bit: u32, ie: u32) {
        if self.r.ctrl & ie != 0 {
            self.r.status |= bit;
            self.stop();
        }
    }

    /// Advance one `axi_aclk` cycle. `st_ready`: the user's tready for this H2C stream now.
    pub fn step(&mut self, env: &mut Env, st_ready: bool, c2h_beat: Option<&StBeat>, byp_in: Option<&BypDesc>) {
        // performance monitor: cycles while armed and the engine runs
        if self.r.pmon & 4 != 0 && self.busy {
            self.cyc += 1;
        }
        // stream handshakes of the cycle
        if self.st_out.is_some() && st_ready {
            self.st_out = None;
            self.dat += 1;
        }
        if let Some(b) = c2h_beat
            && self.c2h_rdy {
                self.c2h_in.push_back(b.clone());
                self.dat += 1;
            }
        // descriptor bypass: a load is accepted when ready was high at the last edge, or as the one extra after it fell
        if let Some(d) = byp_in {
            if !self.byp {
                self.violation = Some(format!("xdma: descriptor loaded on channel {} which has no descriptor bypass", self.idx));
            } else if !(self.byp_rdy || self.byp_slack) || self.q.len() >= BYP_DEPTH {
                self.violation = Some(format!(
                    "xdma: {}_dsc_byp_load on channel {} while the descriptor buffer is full (ready low, the extra load already used)",
                    if self.c2h { "c2h" } else { "h2c" },
                    self.idx
                ));
            } else {
                self.q.push_back(Desc {
                    control: DESC_MAGIC << 16 | u32::from(d.ctl) & 0x1f,
                    len: d.len & 0x0fff_ffff,
                    src: d.src,
                    dst: d.dst,
                    next: 0,
                });
                if !self.byp_rdy {
                    self.byp_slack = false;
                }
            }
        }
        if !self.busy {
            self.c2h_rdy = false;
            self.byp_rdy = false;
            self.byp_slack = false;
            return;
        }
        if !self.run && self.xfer.is_none() {
            // Run cleared: the engine stops once the current descriptor is done
            self.log_status(ST_IDLE, CTRL_IE_IDLE);
            self.stop();
            return;
        }
        if !self.byp {
            self.step_fetch(env);
        }
        if self.xfer.is_none() && self.run
            && let Some(d) = self.q.pop_front() {
                if d.control >> 16 != DESC_MAGIC {
                    self.log_status(ST_MAGIC, CTRL_IE_MAGIC);
                    self.stop();
                    return;
                }
                self.xfer = Some(Xfer {
                    d,
                    len: u64::from(d.len),
                    total: if self.c2h && self.st { None } else { Some(u64::from(d.len)) },
                    rd_off: 0,
                    inflight: VecDeque::new(),
                    fifo: VecDeque::new(),
                    got: 0,
                    issued: 0,
                    bursts: VecDeque::new(),
                    confirmed: 0,
                    burst_got: 0,
                    host_wr: 0,
                    eop: false,
                    wb_sent: false,
                });
            }
        if self.xfer.is_some() {
            self.step_xfer(env);
        }
        let rdy = self.byp && self.busy && self.run && self.q.len() < BYP_READY_BELOW;
        self.byp_slack = (self.byp_rdy && !rdy) || (self.byp_slack && !rdy && self.q.len() < BYP_DEPTH);
        self.byp_rdy = rdy;
        self.c2h_rdy = self.busy && self.c2h && self.st && self.xfer.as_ref().is_some_and(|x| x.total.is_none()) && self.c2h_in.len() < 3;
    }

    fn step_fetch(&mut self, env: &mut Env) {
        if self.fetch.is_none() && self.q.is_empty() && !self.halted && self.run && !self.halt
            && let Some((addr, adj)) = self.next_ptr {
                let n = adj as usize + 1;
                if self.credit_en {
                    // PG195 SGDMA Descriptor Credit Mode: fetch only as many descriptors as credits were written ([I]: whole blocks)
                    if (self.r.credits as usize) < n {
                        return;
                    }
                    self.r.credits -= n as u32;
                }
                self.fetch = Some(Fetch { reads: Vec::new(), next: 0, data: Vec::new(), err: 0, total: 32 * n, addr, issued: 0 });
            }
        let Some(f) = &mut self.fetch else { return };
        // issue reads (aligned: descriptors are 32-byte aligned)
        while f.issued < f.total && env.req.reads_open() < 4 {
            let a = f.addr + f.issued as u64;
            let (start, span, _, take) = env.req.plan_read(a, (f.total - f.issued) as u64);
            debug_assert_eq!(start, a);
            f.reads.push((env.req.read(start, span), take));
            f.issued += take;
        }
        while f.next < f.reads.len() {
            let (h, take) = f.reads[f.next];
            let Some(res) = env.req.take(h) else { break };
            if res.err {
                f.err = 1;
            }
            f.data.extend_from_slice(&res.data[..take]);
            f.next += 1;
        }
        if f.next < f.reads.len() || f.issued < f.total {
            return;
        }
        let f = self.fetch.take().expect("fetch");
        if f.err != 0 {
            self.next_ptr = None;
            self.fail(ST_DESC_CA, CTRL_IE_DESC);
            if self.busy {
                self.halted = true;
            }
            return;
        }
        let descs: Vec<Desc> = f.data.chunks(32).map(parse).collect();
        let last = *descs.last().expect("at least one descriptor");
        self.next_ptr = if last.control & DESC_STOP != 0 { None } else { Some((last.next, (last.control >> 8) & 0x3f)) };
        self.q.extend(descs);
    }

    fn done_desc(&mut self, env: &mut Env) {
        let x = self.xfer.take().expect("xfer");
        self.r.cdc = self.r.cdc.wrapping_add(1);
        self.completed_total += 1;
        if x.d.control & DESC_COMPLETED != 0 {
            self.log_status(ST_COMPLETED, CTRL_IE_COMPLETED);
            // (PG195 Poll-Mode asks for ie_descriptor_completed as well, but libxdma's poll mode sets only POLL_MODE_WB: the driver
            // is the ground truth)
            if self.r.ctrl & CTRL_POLL_WB != 0 {
                let a = u64::from(self.r.wb_lo) | u64::from(self.r.wb_hi) << 32;
                let w = self.r.cdc & 0x00ff_ffff | u32::from(self.r.status & !(ST_BUSY | ST_STOPPED | ST_COMPLETED | ST_IDLE) != 0) << 31;
                env.req.write(a, &w.to_le_bytes());
            }
        }
        if x.d.control & DESC_STOP != 0 {
            if self.r.pmon & 1 != 0 {
                // PG195 0xC0 Auto: stop the counters when a descriptor with the stop bit completes
                self.r.pmon &= !4;
            }
            self.log_status(ST_STOPPED, CTRL_IE_STOPPED);
            self.halted = true;
            self.stop();
        } else if !self.run {
            self.log_status(ST_IDLE, CTRL_IE_IDLE);
            self.stop();
        }
    }

    fn step_xfer(&mut self, env: &mut Env) {
        let beat = env.beat;
        let c2h = self.c2h;
        let st = self.st;
        let id = (self.idx + if c2h { 8 } else { 0 }) as u8;
        let x = self.xfer.as_mut().expect("xfer");
        let len = x.len;
        let mut fail: Option<(u32, u32)> = None;
        match (c2h, st) {
            // ---- host -> user (H2C), memory mapped and stream: host reads fill the FIFO
            (false, _) => {
                while x.rd_off < len && x.inflight.len() < 8 && x.fifo.len() + (x.inflight.len() * 512) < 64 * 1024 && env.req.reads_open() < 12 {
                    let (start, span, skip, take) = env.req.plan_read(x.d.src + x.rd_off, len - x.rd_off);
                    x.inflight.push_back((env.req.read(start, span), skip, take));
                    x.rd_off += take as u64;
                }
                while let Some(&(h, skip, take)) = x.inflight.front() {
                    let Some(res) = env.req.take(h) else { break };
                    x.inflight.pop_front();
                    if res.err {
                        fail = Some((ST_RD_CA, CTRL_IE_READ));
                    }
                    x.fifo.extend(res.data[skip..skip + take].iter().copied());
                    x.got += take as u64;
                }
                if !st {
                    // AXI write bursts from the FIFO
                    while x.issued < len && env.mm.aw_pending() < 4 {
                        let a = x.d.dst + x.issued;
                        let off = (a % beat as u64) as usize;
                        let max_n = ((4096 - (a % 4096)) as usize).min(256 * beat - off).min((len - x.issued) as usize);
                        let avail = x.got - x.issued;
                        if (avail as usize) < max_n && x.got < len {
                            break;
                        }
                        let n = max_n.min(avail as usize);
                        if n == 0 {
                            break;
                        }
                        let nbeats = (off + n).div_ceil(beat);
                        let mut beats = Vec::with_capacity(nbeats);
                        let mut left = n;
                        for k in 0..nbeats {
                            let lo = if k == 0 { off } else { 0 };
                            let cnt = (beat - lo).min(left);
                            let mut data = vec![0u8; beat];
                            let mut strb = 0u64;
                            for j in 0..cnt {
                                data[lo + j] = x.fifo.pop_front().expect("fifo byte");
                                strb |= 1 << (lo + j);
                            }
                            left -= cnt;
                            beats.push(W { data, strb, last: k + 1 == nbeats });
                        }
                        env.mm.write_burst(Aw { addr: a, len: (nbeats - 1) as u8, size: beat.trailing_zeros() as u8, burst: 1, id }, beats);
                        x.bursts.push_back((n, off, nbeats));
                        x.issued += n as u64;
                    }
                    while let Some(resp) = env.mm.b[usize::from(id)].pop_front() {
                        let (n, _, nb) = x.bursts.pop_front().expect("B without a burst");
                        self.dat += nb as u64;
                        x.confirmed += n as u64;
                        if resp == 3 {
                            fail = Some((ST_H2C_WR_DECODE, CTRL_IE_WRITE));
                        } else if resp == 2 {
                            fail = Some((ST_H2C_WR_SLAVE, CTRL_IE_WRITE));
                        }
                    }
                } else if self.st_out.is_none() {
                    // stream beats from the FIFO (a descriptor with EOP ends its packet with tlast)
                    let left = len - x.issued;
                    let avail = x.fifo.len() as u64;
                    if left > 0 && (avail >= beat as u64 || (avail > 0 && x.got == len && avail == left)) {
                        let n = (beat as u64).min(avail) as usize;
                        let mut data = vec![0u8; beat];
                        for d in data.iter_mut().take(n) {
                            *d = x.fifo.pop_front().expect("fifo byte");
                        }
                        x.issued += n as u64;
                        let last = x.issued == len && x.d.control & DESC_EOP != 0;
                        self.st_out = Some(StBeat { data, keep: if n >= 64 { u64::MAX } else { (1u64 << n) - 1 }, last });
                        x.confirmed = x.issued;
                    }
                }
                if x.d.len == 0 {
                    x.confirmed = 0;
                }
            }
            // ---- user -> host, memory mapped: AXI reads fill the FIFO, host writes drain it
            (true, false) => {
                // non_inc_mode (Control bit 25, "applies to m_axi_araddr"): every read beat is at the same, bus-aligned address, so the
                // reads are FIXED bursts (AXI4 limits those to 16 beats); the data lands in host memory incrementing as usual ([I])
                let non_inc = self.r.ctrl & CTRL_NON_INC != 0;
                while x.issued < len && env.mm.ar_pending() < 4 && x.fifo.len() < 32 * 1024 {
                    let a = if non_inc { x.d.src & !(beat as u64 - 1) } else { x.d.src + x.issued };
                    let off = (a % beat as u64) as usize;
                    let n = if non_inc {
                        ((len - x.issued) as usize).min(16 * beat)
                    } else {
                        ((4096 - (a % 4096)) as usize).min(256 * beat - off).min((len - x.issued) as usize)
                    };
                    let nbeats = (off + n).div_ceil(beat);
                    env.mm.read_burst(Ar { addr: a, len: (nbeats - 1) as u8, size: beat.trailing_zeros() as u8, burst: u8::from(!non_inc), id });
                    x.bursts.push_back((n, off, nbeats));
                    x.issued += n as u64;
                }
                while let Some((data, resp, _last)) = env.mm.r[usize::from(id)].pop_front() {
                    let Some(&(n, off, _)) = x.bursts.front() else { break };
                    self.dat += 1;
                    let lo = if x.burst_got == 0 { off } else { 0 };
                    let cnt = (beat - lo).min(n - x.burst_got);
                    x.fifo.extend(data[lo..lo + cnt].iter().copied());
                    x.burst_got += cnt;
                    x.got += cnt as u64;
                    if resp == 3 {
                        fail = Some((ST_C2H_DECODE, CTRL_IE_READ));
                    } else if resp == 2 {
                        fail = Some((ST_C2H_SLAVE, CTRL_IE_READ));
                    }
                    if x.burst_got == n {
                        x.bursts.pop_front();
                        x.burst_got = 0;
                    }
                }
                drain_to_host(x, env);
            }
            // ---- user -> host, stream
            (true, true) => {
                if x.total.is_none() {
                    while let Some(b) = self.c2h_in.front_mut() {
                        let room = (len - x.got) as usize;
                        let avail = (b.keep.count_ones() as usize).min(b.data.len());
                        // bytes are the keep-marked lanes in order (keep is contiguous from lane 0 on a last beat)
                        let take = avail.min(room);
                        let mut moved = 0;
                        for (j, d) in b.data.iter().enumerate() {
                            if moved == take {
                                break;
                            }
                            if b.keep >> j & 1 != 0 {
                                x.fifo.push_back(*d);
                                moved += 1;
                            }
                        }
                        x.got += take as u64;
                        if take == avail {
                            if b.last {
                                x.eop = true;
                            }
                            self.c2h_in.pop_front();
                            if x.eop {
                                x.total = Some(x.got);
                                break;
                            }
                        } else {
                            // the buffer is full mid-beat: the rest belongs to the next descriptor
                            let mut left = StBeat { data: Vec::new(), keep: 0, last: b.last };
                            let mut skipped = 0;
                            for (j, d) in b.data.iter().enumerate() {
                                if b.keep >> j & 1 != 0 {
                                    if skipped < take {
                                        skipped += 1;
                                    } else {
                                        left.keep |= 1 << left.data.len();
                                        left.data.push(*d);
                                    }
                                }
                            }
                            *b = left;
                        }
                        if x.got == len {
                            x.total = Some(x.got);
                            break;
                        }
                    }
                }
                drain_to_host(x, env);
                if let Some(t) = x.total
                    && x.host_wr == t && !x.wb_sent {
                        x.wb_sent = true;
                        if self.r.ctrl & CTRL_NO_ST_WB == 0 {
                            let mut w = [0u8; 8];
                            w[..4].copy_from_slice(&(0x52B4_0000u32 | u32::from(x.eop)).to_le_bytes());
                            w[4..].copy_from_slice(&(t as u32).to_le_bytes());
                            env.req.write(x.d.src, &w);
                        }
                    }
            }
        }
        let fin = match (c2h, st) {
            (false, false) => x.confirmed == len,
            (false, true) => x.issued == len && self.st_out.is_none(),
            (true, false) => x.host_wr == len,
            (true, true) => x.wb_sent,
        };
        if let Some((bit, ie)) = fail {
            self.fail(bit, ie);
            return;
        }
        if fin {
            self.done_desc(env);
        }
    }
}

fn drain_to_host(x: &mut Xfer, env: &mut Env) {
    let dst = x.d.dst;
    loop {
        if !env.req.tx_room() {
            return;
        }
        let a = dst + x.host_wr;
        let maxc = env.req.max_write(a);
        let remaining_total = x.total.map(|t| t - x.host_wr);
        let avail = x.fifo.len();
        let want = match remaining_total {
            Some(r) => (r as usize).min(maxc),
            None => maxc,
        };
        if avail == 0 || (avail < want && !(remaining_total.is_some_and(|r| avail as u64 >= r))) {
            return;
        }
        let n = want.min(avail);
        let data: Vec<u8> = x.fifo.drain(..n).collect();
        env.req.write(a, &data);
        x.host_wr += n as u64;
    }
}
