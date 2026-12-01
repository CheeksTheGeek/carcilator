// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The concurrent flows of the queue engines (`docs/design/qdma-shell.md`, Q4): one job per (direction, queue) that fetches descriptors
//! ahead of the data it moves, and one job per C2H stream packet. A job is straight-line `async` code against [`Shared`]; everything that
//! touches the device is a short `with` closure, everything the wires answer is an `await` on a ticket (see `sched.rs`). The order of
//! effects of the transaction-level engines is kept per queue (descriptor completion before its status update, the aggregation-ring
//! write before the MSI-X message, the payload before its completion entry); different queues overlap freely.
//!
//! Pipeline of a queue: the fetch of descriptor batch k+1 is issued before the data of batch k moves, and within a batch the host read
//! (H2C) or AXI read (C2H MM) of descriptor i+1 is issued before descriptor i finishes, so the descriptor fetch, the data and the status
//! write of a queue overlap on the wires. C2H stream packets claim their buffers in arrival order, move their payload concurrently with
//! other packets and are reported (`axis_c2h_status`, packet count for the completion engine) in arrival order.

use crate::ctx::*;
use crate::dev::*;
use crate::engine::{le32, le64, DSC_BYTES};
use crate::env::*;
use crate::sched::*;
use std::rc::Rc;

/// A descriptor batch whose host read is issued (`ticket`; `None` = the read could not be issued: bus mastering off, already logged).
struct Fetch {
    n: usize,
    dsz: usize,
    func: u16,
    cidx: u64,
    wrap: u64,
    ticket: Option<Ticket>,
}

/// The data movement of one internal-mode descriptor, issued ahead of its turn.
enum Started {
    No,
    Failed,
    Host(Ticket),
    Axi(Ticket),
}

impl Qdma {
    /// Issue a host read for a job (bus-master enable gate); `None` = refused (logged).
    pub(crate) fn read_start(&mut self, host: &HubHost<'_>, func: u16, addr: u64, len: usize) -> Option<Ticket> {
        if !self.bme.get(func as usize).copied().unwrap_or(false) {
            self.log.push(format!("qdma: function {func}: DMA read at {addr:#x} with bus mastering off"));
            return None;
        }
        Some(host.submit(Io::HostRead { func, addr, len }))
    }

    /// Plan and issue the next descriptor fetch of a queue, `ahead` descriptors beyond the consumer index (fetched and not yet executed).
    fn plan_fetch(&mut self, host: &HubHost<'_>, c2h: bool, q: u16, ahead: u64) -> Option<Fetch> {
        let d = usize::from(c2h);
        let s = self.sw[d][q as usize];
        let wrap = self.wrap_of(s.get(sw::RNG_SZ)) as u64;
        let cidx = (self.hw[d][q as usize].get(hw::CIDX) + ahead) % wrap;
        let pidx = s.get(sw::PIDX);
        let avail = (pidx + wrap - cidx) % wrap;
        if avail == 0 {
            return None;
        }
        let mut n = avail;
        if s.flag(sw::FCRD_EN) {
            n = n.min(self.cr[d][q as usize].get(cr::CREDT));
            if n == 0 {
                return None;
            }
        }
        let max = 8u64 << (self.csr[0x250 / 4] >> 3 & 7); // GLBL_DSC_CFG.Max_dsc_fetch: descriptors per fetch request
        n = n.min(max).min(wrap - cidx);
        let dsz = DSC_BYTES[s.get(sw::DSC_SZ) as usize];
        let func = s.get(sw::FNC_ID) as u16;
        if s.flag(sw::FCRD_EN) {
            let c = &mut self.cr[d][q as usize];
            c.set(cr::CREDT, c.get(cr::CREDT) - n);
            let h = &mut self.hw[d][q as usize];
            h.set(hw::CRD_USE, (h.get(hw::CRD_USE) + n) & 0xffff);
        }
        let base = s.get(sw::DSC_BASE) + cidx * dsz as u64;
        let ticket = self.read_start(host, func, base, n as usize * dsz);
        Some(Fetch { n: n as usize, dsz, func, cidx, wrap, ticket })
    }

    /// Issue the data read of an internal-mode descriptor ahead of its turn (no error handling: `exec_finish` decides).
    fn dsc_start(&mut self, host: &HubHost<'_>, c2h: bool, q: u16, dsc: &[u8]) -> Started {
        let s = self.sw[usize::from(c2h)][q as usize];
        let func = s.get(sw::FNC_ID) as u16;
        if s.flag(sw::IS_MM) {
            let (src, len) = (le64(dsc, 0), (le32(dsc, 8) & 0xffff) as usize);
            if !self.mm_run(c2h) || len == 0 {
                return Started::No;
            }
            if c2h {
                Started::Axi(host.submit(Io::AxiRead { addr: src, len }))
            } else {
                self.read_start(host, func, src, len).map_or(Started::Failed, Started::Host)
            }
        } else {
            let (len, addr) = ((le32(dsc, 4) & 0xffff) as usize, le64(dsc, 8));
            if len == 0 {
                return Started::No;
            }
            self.read_start(host, func, addr, len).map_or(Started::Failed, Started::Host)
        }
    }

    /// The claim of a C2H stream packet on its queue's buffers (synchronous, in arrival order).
    fn c2h_claim(&mut self, host: &HubHost<'_>, p: &C2hPacket) -> Claim {
        let q = p.qid;
        let mut st = C2hStatus { qid: q, drop: true, cmp: false, error: false };
        if q >= self.cfg.queues {
            return Claim::Drop { st, release: false };
        }
        let s = self.sw[1][q as usize];
        let pf = self.pfch[q as usize];
        if !s.flag(sw::QEN) || s.flag(sw::IS_MM) {
            self.log.push(format!("qdma: C2H packet for queue {q}: not an enabled C2H stream queue, dropped"));
            self.stats.dropped_pkts += 1;
            return Claim::Drop { st, release: true };
        }
        let func = s.get(sw::FNC_ID) as u16;
        let bufsz = u64::from(self.buf_size(pf.get(pfch::BUF_SIZE_IDX))).max(1);
        let len = p.data.len() as u64;
        let n = if len == 0 { 1 } else { len.div_ceil(bufsz) };
        if n > 31 {
            self.log.push(format!("qdma: C2H packet of {len} bytes exceeds 31 x the buffer size {bufsz}: dropped"));
            self.stats.dropped_pkts += 1;
            return Claim::Drop { st, release: true };
        }
        // descriptors: from the user's bypass list or fetched from the ring now
        let descs = if s.flag(sw::BYPASS) {
            let qs = self.qstate(true, q);
            if qs.byp_c2h.len() as u64 >= n { Some(Descs::Known((0..n).map(|_| qs.byp_c2h.pop_front().expect("counted")).collect())) } else { None }
        } else {
            let wrap = self.wrap_of(s.get(sw::RNG_SZ)) as u64;
            let cidx = self.hw[1][q as usize].get(hw::CIDX);
            let avail = (s.get(sw::PIDX) + wrap - cidx) % wrap;
            if avail >= n {
                let base = s.get(sw::DSC_BASE);
                let ts = (0..n).map(|i| self.read_start(host, func, base + ((cidx + i) % wrap) * 8, 8)).collect();
                self.hw[1][q as usize].set(hw::CIDX, (cidx + n) % wrap);
                Some(Descs::Ring(ts))
            } else {
                None
            }
        };
        let Some(descs) = descs else {
            self.log.push(format!("qdma: C2H packet of {len} bytes on queue {q}: not enough descriptors, dropped"));
            self.stats.dropped_pkts += 1;
            return Claim::Drop { st, release: true };
        };
        st.drop = false;
        st.cmp = p.has_cmpt;
        Claim::Go { st, func, bufsz, descs }
    }

    /// Report of a dropped packet, in arrival order.
    fn c2h_report_drop(&mut self, st: &C2hStatus, release: bool, host: &mut dyn Host) {
        self.pkt_count = self.pkt_count.wrapping_add(1);
        self.events.push_back(Event::C2h(st.clone()));
        if release {
            self.release_held(host);
        }
        self.pkt_turn += 1;
    }

    /// Report of a delivered packet, in arrival order: status, write-complete, `tm_dsc_sts`, then the completions waiting for it.
    fn c2h_report(&mut self, st: &C2hStatus, host: &mut dyn Host) {
        self.pkt_count = self.pkt_count.wrapping_add(1);
        self.events.push_back(Event::C2h(st.clone()));
        self.events.push_back(Event::C2hWrCmp);
        self.tm_event(true, st.qid, false, 0);
        self.release_held(host);
        self.pkt_turn += 1;
    }
}

enum Descs {
    Known(Vec<(u64, bool)>),
    Ring(Vec<Option<Ticket>>),
}

enum Claim {
    Drop { st: C2hStatus, release: bool },
    Go { st: C2hStatus, func: u16, bufsz: u64, descs: Descs },
}

/// The service of one queue: bypass-in descriptors, descriptor fetch with read-ahead, execution of the fetched descriptors.
pub(crate) async fn serve_queue(e: Rc<Shared>, c2h: bool, q: u16) {
    loop {
        let progressed = queue_pass(&e, c2h, q).await;
        let again = e.with(|d, _| d.dirty.remove(&(c2h, q)));
        if !progressed && !again {
            return;
        }
    }
}

async fn queue_pass(e: &Shared, c2h: bool, q: u16) -> bool {
    let d = usize::from(c2h);
    let pre = e.with(|dev, host| {
        let s = dev.sw[d][q as usize];
        if !s.flag(sw::QEN) {
            return None;
        }
        let mut progressed = false;
        if s.flag(sw::IRQ_ARM) && s.flag(sw::IRQ_REQ) {
            dev.sw[d][q as usize].set(sw::IRQ_REQ, 0);
            dev.send_queue_irq(c2h, q, host);
            progressed = true;
        }
        Some((progressed, s.flag(sw::BYPASS), s.flag(sw::IS_MM)))
    });
    let Some((mut progressed, byp, is_mm)) = pre else { return false };
    if byp {
        progressed |= process_byp_in(e, c2h, q).await;
    }
    if c2h && !is_mm && !byp {
        return progressed; // C2H stream, internal mode: descriptors are fetched when a packet arrives
    }
    let mut next = e.with(|dev, host| dev.plan_fetch(host, c2h, q, 0));
    while let Some(cur) = next.take() {
        progressed = true;
        // the batch after this one is requested before this one's data moves
        next = e.with(|dev, host| dev.plan_fetch(host, c2h, q, cur.n as u64));
        let (buf, ok) = match cur.ticket {
            Some(t) => e.read_answer(t).await,
            None => (Vec::new(), false),
        };
        let good = if ok {
            run_batch(e, c2h, q, &cur, &buf, byp).await
        } else {
            e.with(|dev, host| dev.queue_error(c2h, q, 1, host));
            false
        };
        if !good {
            if let Some(t) = next.and_then(|f| f.ticket) {
                let _ = e.read_answer(t).await;
            }
            return true;
        }
        if cur.n == 0 {
            break;
        }
    }
    progressed
}

/// Execute a fetched batch. `false` = the queue failed (already invalidated).
async fn run_batch(e: &Shared, c2h: bool, q: u16, f: &Fetch, buf: &[u8], byp: bool) -> bool {
    let d = usize::from(c2h);
    let dsc = |i: usize| &buf[i * f.dsz..(i + 1) * f.dsz];
    let mut started = if byp || f.n == 0 { Started::No } else { e.with(|dev, host| dev.dsc_start(host, c2h, q, dsc(0))) };
    for i in 0..f.n {
        let after = ((f.cidx + i as u64 + 1) % f.wrap) as u16;
        e.with(|dev, _| dev.hw[d][q as usize].set(hw::CIDX, u64::from(after)));
        if byp {
            e.with(|dev, _| {
                let s = dev.sw[d][q as usize];
                let pfch_tag = dev.pfch_tags.iter().position(|x| *x == q).unwrap_or(0) as u8;
                dev.byp_out.push_back(BypOut {
                    c2h,
                    mm: s.flag(sw::IS_MM),
                    dsc: dsc(i).to_vec(),
                    qid: q,
                    func: f.func,
                    cidx: after,
                    port_id: s.get(sw::PORT_ID) as u8,
                    pfch_tag,
                    error: false,
                    ..Default::default()
                });
            });
        } else {
            let this = std::mem::replace(&mut started, Started::No);
            if i + 1 < f.n {
                started = e.with(|dev, host| dev.dsc_start(host, c2h, q, dsc(i + 1)));
            }
            if !exec_finish(e, c2h, q, dsc(i), after, this).await {
                settle(e, started).await;
                return false;
            }
        }
    }
    true
}

/// Collect (and drop) the answer of a read nobody needs any more.
async fn settle(e: &Shared, st: Started) {
    if let Started::Host(t) | Started::Axi(t) = st {
        let _ = e.wait(t).await;
    }
}

/// Finish one internal-mode descriptor; `false` = the queue failed (already invalidated).
async fn exec_finish(e: &Shared, c2h: bool, q: u16, dsc: &[u8], after: u16, st: Started) -> bool {
    let d = usize::from(c2h);
    let s = e.with(|dev, _| dev.sw[d][q as usize]);
    let func = s.get(sw::FNC_ID) as u16;
    if s.flag(sw::IS_MM) {
        if !e.with(|dev, _| dev.mm_run(c2h)) {
            settle(e, st).await;
            e.with(|dev, host| {
                dev.log.push(format!("qdma: MM engine ({}) not running: descriptor of queue {q} dropped", if c2h { "C2H" } else { "H2C" }));
                dev.queue_error(c2h, q, 2, host);
            });
            return false;
        }
        let (src, len, dst) = (le64(dsc, 0), (le32(dsc, 8) & 0xffff) as usize, le64(dsc, 16));
        if len > 0 {
            let ok = if c2h {
                let (data, resp) = match st {
                    Started::Axi(t) => e.axi_read_answer(t).await,
                    other => {
                        settle(e, other).await;
                        e.axi_read(src, len).await
                    }
                };
                let ok = resp == 0 && e.with(|dev, host| dev.hwrite(host, func, dst, &data));
                if ok {
                    e.with(|dev, _| dev.stats.c2h_bytes += len as u64);
                }
                ok
            } else {
                let (data, ok) = host_data(e, st, func, src, len).await;
                let ok = ok && e.axi_write(dst, data).await == 0;
                if ok {
                    e.with(|dev, _| dev.stats.h2c_bytes += len as u64);
                }
                ok
            };
            if !ok {
                e.with(|dev, host| dev.queue_error(c2h, q, 2, host));
                return false;
            }
        }
    } else {
        // H2C stream descriptor: metadata [31:0], len [47:32], address [127:64]
        let (mdata, len, addr) = (le32(dsc, 0), (le32(dsc, 4) & 0xffff) as usize, le64(dsc, 8));
        let (data, ok) = if len == 0 { (Vec::new(), true) } else { host_data(e, st, func, addr, len).await };
        e.h2c(H2cPacket { qid: q, port_id: s.get(sw::PORT_ID) as u8, data, mdata, err: !ok, zero_byte: len == 0 }).await;
        if !ok {
            e.with(|dev, host| dev.queue_error(c2h, q, 2, host));
            return false;
        }
        e.with(|dev, _| dev.stats.h2c_bytes += len as u64);
    }
    e.with(|dev, host| dev.after_descriptor(c2h, q, after, false, false, host));
    true
}

/// The host data of a descriptor: the read issued ahead, or a read issued now.
async fn host_data(e: &Shared, st: Started, func: u16, addr: u64, len: usize) -> (Vec<u8>, bool) {
    match st {
        Started::Host(t) => e.read_answer(t).await,
        Started::Failed => (vec![0; len], false),
        other => {
            settle(e, other).await;
            e.host_read(func, addr, len).await
        }
    }
}

/// Descriptors the user logic returned on the bypass-in interfaces. `true` = something was processed.
async fn process_byp_in(e: &Shared, c2h: bool, q: u16) -> bool {
    let mut any = false;
    let s = e.with(|dev, _| dev.sw[usize::from(c2h)][q as usize]);
    let func = s.get(sw::FNC_ID) as u16;
    loop {
        if s.flag(sw::IS_MM) {
            let Some(b) = e.with(|dev, _| dev.qstate(c2h, q).byp_mm.pop_front()) else { break };
            any = true;
            if b.error {
                e.with(|dev, host| dev.queue_error(c2h, q, 1, host));
                return true;
            }
            if !b.no_dma && b.len > 0 {
                if !e.with(|dev, _| dev.mm_run(c2h)) {
                    e.with(|dev, host| dev.queue_error(c2h, q, 2, host));
                    return true;
                }
                let n = b.len as usize & 0xffff;
                let ok = if c2h {
                    let (data, resp) = e.axi_read(b.radr, n).await;
                    resp == 0 && e.with(|dev, host| dev.hwrite(host, func, b.wadr, &data))
                } else {
                    let (data, ok) = e.host_read(func, b.radr, n).await;
                    ok && e.axi_write(b.wadr, data).await == 0
                };
                if !ok {
                    e.with(|dev, host| dev.queue_error(c2h, q, 2, host));
                    return true;
                }
                e.with(|dev, _| if c2h { dev.stats.c2h_bytes += n as u64 } else { dev.stats.h2c_bytes += n as u64 });
            }
            if !b.no_dma || b.sdi || b.mrkr_req {
                e.with(|dev, host| dev.after_descriptor(c2h, q, b.cidx, b.sdi, b.mrkr_req, host));
            }
        } else if !c2h {
            let Some(b) = e.with(|dev, _| dev.qstate(false, q).byp_st.pop_front()) else { break };
            any = true;
            if b.error {
                e.with(|dev, host| dev.queue_error(false, q, 1, host));
                return true;
            }
            if !b.no_dma {
                let n = b.len as usize & 0xffff;
                let (data, ok) = if b.len == 0 { (Vec::new(), true) } else { e.host_read(func, b.addr, n).await };
                let pkt = e.with(|dev, _| {
                    let qs = dev.qstate(false, q);
                    qs.pkt.extend_from_slice(&data);
                    qs.pkt_err |= !ok;
                    b.eop.then(|| (std::mem::take(&mut qs.pkt), std::mem::take(&mut qs.pkt_err)))
                });
                if let Some((pkt, err)) = pkt {
                    let zero = pkt.is_empty();
                    e.with(|dev, _| dev.stats.h2c_bytes += pkt.len() as u64);
                    e.h2c(H2cPacket { qid: q, port_id: s.get(sw::PORT_ID) as u8, data: pkt, mdata: 0, err, zero_byte: zero }).await;
                }
            }
            if b.eop || b.no_dma {
                e.with(|dev, host| dev.after_descriptor(false, q, b.cidx, b.sdi, b.mrkr_req, host));
            }
        } else {
            break;
        }
    }
    any
}

/// One C2H stream packet: claim the buffers, move the payload, report in arrival order.
pub(crate) async fn c2h_packet_job(e: Rc<Shared>, seq: u64, p: C2hPacket, slot: Option<StatusSlot>) {
    let claim = e.with(|dev, host| dev.c2h_claim(host, &p));
    let st = match claim {
        Claim::Drop { st, release } => {
            e.until(|dev| dev.pkt_turn == seq).await;
            e.with(|dev, host| dev.c2h_report_drop(&st, release, host));
            st
        }
        Claim::Go { mut st, func, bufsz, descs } => {
            let mut err = false;
            let addrs: Vec<u64> = match descs {
                Descs::Known(v) => v.into_iter().map(|(a, er)| {
                    err |= er;
                    a
                }).collect(),
                Descs::Ring(ts) => {
                    let mut v = Vec::with_capacity(ts.len());
                    for t in ts {
                        let (data, ok) = match t {
                            Some(t) => e.read_answer(t).await,
                            None => (Vec::new(), false),
                        };
                        err |= !ok;
                        v.push(if ok { le64(&data, 0) } else { 0 });
                    }
                    v
                }
            };
            st.error = err;
            if !p.marker {
                let len = p.data.len() as u64;
                e.with(|dev, host| {
                    let mut off = 0usize;
                    for a in &addrs {
                        let chunk = (p.data.len() - off).min(bufsz as usize);
                        if chunk > 0 && !dev.hwrite(host, func, *a, &p.data[off..off + chunk]) {
                            st.error = true;
                        }
                        off += chunk;
                    }
                    dev.stats.c2h_bytes += len;
                });
            }
            e.until(|dev| dev.pkt_turn == seq).await;
            e.with(|dev, host| dev.c2h_report(&st, host));
            st
        }
    };
    if let Some(s) = slot {
        *s.borrow_mut() = Some(st);
    }
}
