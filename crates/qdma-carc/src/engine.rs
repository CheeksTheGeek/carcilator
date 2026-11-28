// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The queue engines: descriptor engine (internal and bypass modes), MM and H2C stream DMA, C2H stream with the completion engine,
//! interrupts (direct, aggregated, user) and the user-side interfaces (credits, bypass-in, C2H packets and CMPT beats).
//! Behaviour: `docs/ref/qdma-pg302.md` section 6. Everything here is transaction level: a host or AXI access completes within the call
//! (the shell adapter adds the TLP / AXI timing); the order of effects follows the IP (descriptor completion before its status update,
//! the aggregation-ring write before the MSI-X message, the payload before its completion entry).

use crate::ctx::*;
use crate::dev::*;
use crate::env::*;

const DSC_BYTES: [usize; 4] = [8, 16, 32, 64];

fn le64(b: &[u8], o: usize) -> u64 {
    let mut v = 0u64;
    for k in 0..8 {
        v |= u64::from(b.get(o + k).copied().unwrap_or(0)) << (8 * k);
    }
    v
}

fn le32(b: &[u8], o: usize) -> u32 {
    le64(b, o) as u32
}

impl Qdma {
    // ------------------------------------------------------------------ host access with the function's bus-master enable

    fn hread(&mut self, host: &mut dyn Host, func: u16, addr: u64, buf: &mut [u8]) -> bool {
        if !self.bme.get(func as usize).copied().unwrap_or(false) {
            self.log.push(format!("qdma: function {func}: DMA read at {addr:#x} with bus mastering off"));
            return false;
        }
        host.read(func, addr, buf)
    }

    fn hwrite(&mut self, host: &mut dyn Host, func: u16, addr: u64, data: &[u8]) -> bool {
        if !self.bme.get(func as usize).copied().unwrap_or(false) {
            self.log.push(format!("qdma: function {func}: DMA write at {addr:#x} with bus mastering off"));
            return false;
        }
        host.write(func, addr, data)
    }

    // ------------------------------------------------------------------ main loop

    /// Run every engine until nothing is left to do.
    pub fn run(&mut self, host: &mut dyn Host, user: &mut dyn User) {
        for _ in 0..1_000_000 {
            let mut progressed = self.flush_msix(host);
            let cm: Vec<u16> = std::mem::take(&mut self.cmpt_dirty).into_iter().collect();
            for q in cm {
                progressed |= self.cmpt_resume(q, host);
            }
            let work: Vec<(bool, u16)> = std::mem::take(&mut self.dirty).into_iter().collect();
            for (c2h, q) in work {
                progressed |= self.service(c2h, q, host, user);
            }
            if !progressed && self.dirty.is_empty() && self.msix_q.is_empty() && self.usr_q.is_empty() && self.cmpt_dirty.is_empty() {
                return;
            }
        }
        self.log.push("qdma: run() did not converge".into());
    }

    /// Deliver the queued MSI-X messages and user interrupts.
    fn flush_msix(&mut self, host: &mut dyn Host) -> bool {
        let mut any = false;
        while let Some((f, v)) = self.msix_q.pop_front() {
            self.deliver_msix(f, v, host);
            any = true;
        }
        while let Some((f, v)) = self.usr_q.pop_front() {
            any = true;
            let m = &self.msix[f as usize];
            if !m.enable {
                self.events.push_back(Event::UsrIrqFail { func: f, vec: v });
            } else {
                self.deliver_msix(f, v, host);
                self.events.push_back(Event::UsrIrqAck { func: f, vec: v });
            }
        }
        any
    }

    /// PCIe MSI-X semantics: masked vector or function -> pending bit, no message (Table 80).
    fn deliver_msix(&mut self, func: u16, vec: u16, host: &mut dyn Host) {
        let Some(m) = self.msix.get_mut(func as usize) else { return };
        let e = vec as usize % MSIX_VECS;
        if !m.enable {
            self.log.push(format!("qdma: MSI-X vector {vec} of function {func} dropped: MSI-X disabled"));
            return;
        }
        if m.fmask || m.tbl[e][3] & 1 != 0 {
            m.pba |= 1 << e;
            return;
        }
        let (addr, data) = (u64::from(m.tbl[e][1]) << 32 | u64::from(m.tbl[e][0]), m.tbl[e][2]);
        self.stats.msix_sent += 1;
        host.msix(func, addr, data);
    }

    /// A user interrupt request (`usr_irq_in_*`): `usr_irq_out_ack` / `fail` events follow in `events` after the next `run`.
    pub fn usr_irq(&mut self, func: u16, vec: u16) {
        self.usr_q.push_back((func, vec));
    }

    // ------------------------------------------------------------------ descriptor engine

    fn service(&mut self, c2h: bool, q: u16, host: &mut dyn Host, user: &mut dyn User) -> bool {
        let d = usize::from(c2h);
        let s = self.sw[d][q as usize];
        if !s.flag(sw::QEN) {
            return false;
        }
        let mut progressed = false;
        if s.flag(sw::IRQ_ARM) && s.flag(sw::IRQ_REQ) {
            self.sw[d][q as usize].set(sw::IRQ_REQ, 0);
            self.send_queue_irq(c2h, q, host);
            progressed = true;
        }
        let byp = s.flag(sw::BYPASS);
        if byp {
            progressed |= self.process_byp_in(c2h, q, host, user);
        }
        if c2h && !s.flag(sw::IS_MM) && !byp {
            return progressed; // C2H stream, internal mode: descriptors are fetched when a packet arrives
        }
        let s = self.sw[d][q as usize];
        let wrap = self.wrap_of(s.get(sw::RNG_SZ)) as u64;
        let (pidx, cidx) = (s.get(sw::PIDX), self.hw[d][q as usize].get(hw::CIDX));
        let avail = (pidx + wrap - cidx) % wrap;
        if avail == 0 {
            return progressed;
        }
        let mut n = avail;
        if s.flag(sw::FCRD_EN) {
            n = n.min(self.cr[d][q as usize].get(cr::CREDT));
            if n == 0 {
                return progressed;
            }
        }
        let max = 8u64 << (self.csr[0x250 / 4] >> 3 & 7); // GLBL_DSC_CFG.Max_dsc_fetch: descriptors per fetch request
        n = n.min(max).min(wrap - cidx);
        let dsz = DSC_BYTES[s.get(sw::DSC_SZ) as usize];
        let func = s.get(sw::FNC_ID) as u16;
        let mut buf = vec![0u8; n as usize * dsz];
        let base = s.get(sw::DSC_BASE) + cidx * dsz as u64;
        if !self.hread(host, func, base, &mut buf) {
            self.queue_error(c2h, q, 1, host);
            return true;
        }
        if s.flag(sw::FCRD_EN) {
            let c = &mut self.cr[d][q as usize];
            c.set(cr::CREDT, c.get(cr::CREDT) - n);
            let h = &mut self.hw[d][q as usize];
            h.set(hw::CRD_USE, (h.get(hw::CRD_USE) + n) & 0xffff);
        }
        for i in 0..n as usize {
            let dsc = &buf[i * dsz..(i + 1) * dsz];
            let after = ((cidx + i as u64 + 1) % wrap) as u16;
            self.hw[d][q as usize].set(hw::CIDX, u64::from(after));
            if byp {
                self.byp_out.push_back(BypOut {
                    c2h,
                    mm: s.flag(sw::IS_MM),
                    dsc: dsc.to_vec(),
                    qid: q,
                    func,
                    cidx: after,
                    port_id: s.get(sw::PORT_ID) as u8,
                    pfch_tag: self.pfch_tags.iter().position(|x| *x == q).unwrap_or(0) as u8,
                    error: false,
                });
            } else if !self.exec_internal(c2h, q, dsc, after, host, user) {
                return true;
            }
        }
        // the fetched burst may leave more behind
        self.dirty.insert((c2h, q));
        true
    }

    /// Execute one internal-mode descriptor; false = the queue failed (already invalidated).
    fn exec_internal(&mut self, c2h: bool, q: u16, dsc: &[u8], after: u16, host: &mut dyn Host, user: &mut dyn User) -> bool {
        let d = usize::from(c2h);
        let s = self.sw[d][q as usize];
        let func = s.get(sw::FNC_ID) as u16;
        if s.flag(sw::IS_MM) {
            if !self.mm_run(c2h) {
                self.log.push(format!("qdma: MM engine ({}) not running: descriptor of queue {q} dropped", if c2h { "C2H" } else { "H2C" }));
                self.queue_error(c2h, q, 2, host);
                return false;
            }
            let (src, len, dst) = (le64(dsc, 0), (le32(dsc, 8) & 0xffff) as usize, le64(dsc, 16));
            if len > 0 {
                let mut data = vec![0u8; len];
                if c2h {
                    if user.axi_read(src, &mut data) != 0 || !self.hwrite(host, func, dst, &data) {
                        self.queue_error(c2h, q, 2, host);
                        return false;
                    }
                    self.stats.c2h_bytes += len as u64;
                } else {
                    if !self.hread(host, func, src, &mut data) || user.axi_write(dst, &data) != 0 {
                        self.queue_error(c2h, q, 2, host);
                        return false;
                    }
                    self.stats.h2c_bytes += len as u64;
                }
            }
        } else {
            // H2C stream descriptor: metadata [31:0], len [47:32], address [127:64]
            let (mdata, len, addr) = (le32(dsc, 0), (le32(dsc, 4) & 0xffff) as usize, le64(dsc, 8));
            let mut data = vec![0u8; len];
            let ok = len == 0 || self.hread(host, func, addr, &mut data);
            user.h2c_packet(H2cPacket { qid: q, port_id: s.get(sw::PORT_ID) as u8, data, mdata, err: !ok, zero_byte: len == 0 });
            if !ok {
                self.queue_error(c2h, q, 2, host);
                return false;
            }
            self.stats.h2c_bytes += len as u64;
        }
        self.after_descriptor(c2h, q, after, false, false, host);
        true
    }

    /// The status-update decision after a descriptor completed (internal mode flags, or the bypass `sdi` / `mrkr_req`).
    fn after_descriptor(&mut self, c2h: bool, q: u16, cidx: u16, sdi: bool, mrkr: bool, host: &mut dyn Host) {
        let d = usize::from(c2h);
        let s = self.sw[d][q as usize];
        let byp = s.flag(sw::BYPASS);
        let pidx = s.get(sw::PIDX) as u16;
        let mut status = false;
        if byp {
            status = sdi;
        } else {
            let qs = self.qstate(c2h, q);
            qs.since_wb += 1;
            let since = qs.since_wb;
            let interval = 4u32 << (self.csr[0x250 / 4] & 7);
            if s.flag(sw::WBI_CHK) && cidx == pidx {
                status = true;
            }
            if s.flag(sw::WBI_INTVL_EN) && since >= interval {
                status = true;
            }
            if status {
                self.qstate(c2h, q).since_wb = 0;
            }
        }
        if status {
            self.queue_status(c2h, q, cidx, 0, host);
        }
        if (mrkr || (!byp && !s.flag(sw::MRKR_DIS) && cidx == pidx)) && !(byp && !mrkr) {
            let op = match (c2h, s.flag(sw::IS_MM)) {
                (false, false) => 1,
                (true, true) => 2,
                (false, true) => 3,
                (true, false) => 1,
            };
            self.events.push_back(Event::Qsts(Qsts { op, data: u64::from(cidx), port_id: s.get(sw::PORT_ID) as u8, qid: q }));
        }
        if cidx == pidx {
            self.hw[d][q as usize].set(hw::DSC_PND, 0);
        } else {
            self.hw[d][q as usize].set(hw::DSC_PND, 1);
        }
    }

    /// Writeback of the status descriptor (if `wbk_en`) and the interrupt (if `irq_en`, armed).
    fn queue_status(&mut self, c2h: bool, q: u16, cidx: u16, err: u64, host: &mut dyn Host) {
        let d = usize::from(c2h);
        let s = self.sw[d][q as usize];
        if s.flag(sw::ERR_WB_SENT) && err == 0 && s.get(sw::ERR) != 0 {
            return; // after an error status no further writebacks or interrupts are sent
        }
        let func = s.get(sw::FNC_ID) as u16;
        if s.flag(sw::WBK_EN) {
            let dsz = DSC_BYTES[s.get(sw::DSC_SZ) as usize] as u64;
            let entries = u64::from(self.ring_entries(s.get(sw::RNG_SZ)));
            let addr = s.get(sw::DSC_BASE) + (entries - 1) * dsz;
            let e = s.get(sw::ERR) | err;
            let w = (e & 3) | u64::from(cidx) << 16 | s.get(sw::PIDX) << 32;
            self.hwrite(host, func, addr, &w.to_le_bytes());
        }
        if s.flag(sw::IRQ_EN) {
            if s.flag(sw::IRQ_ARM) {
                self.sw[d][q as usize].set(sw::IRQ_ARM, 0);
                self.send_queue_irq(c2h, q, host);
            } else {
                self.sw[d][q as usize].set(sw::IRQ_REQ, 1);
            }
        }
    }

    /// An error on a queue: log the bit, invalidate the queue, one error status / interrupt, `tm_dsc_sts` with qinv and error.
    fn queue_error(&mut self, c2h: bool, q: u16, bits: u64, host: &mut dyn Host) {
        let d = usize::from(c2h);
        let s = &mut self.sw[d][q as usize];
        s.set(sw::ERR, s.get(sw::ERR) | bits);
        s.set(sw::QEN, 0);
        let cidx = self.hw[d][q as usize].get(hw::CIDX) as u16;
        self.log.push(format!("qdma: {} queue {q}: error {bits}", if c2h { "C2H" } else { "H2C" }));
        let sent = self.sw[d][q as usize].flag(sw::ERR_WB_SENT);
        if !sent {
            self.sw[d][q as usize].set(sw::ERR_WB_SENT, 1);
            self.sw[d][q as usize].set(sw::QEN, 1); // the status helpers act on enabled queues
            self.queue_status(c2h, q, cidx, bits, host);
            self.sw[d][q as usize].set(sw::QEN, 0);
        }
        self.tm_event(c2h, q, true, 0);
    }

    /// The interrupt of a descriptor queue: direct MSI-X or an entry in the interrupt aggregation ring.
    fn send_queue_irq(&mut self, c2h: bool, q: u16, host: &mut dyn Host) {
        let d = usize::from(c2h);
        let s = self.sw[d][q as usize];
        let func = s.get(sw::FNC_ID) as u16;
        let vec = s.get(sw::VEC);
        if s.flag(sw::INT_AGGR) {
            let h = self.hw[d][q as usize];
            let stat = (s.get(sw::ERR) & 3) << 35 | h.get(hw::CIDX) << 16 | s.get(sw::PIDX);
            self.intr_post(vec as usize, q, c2h, stat, host);
        } else {
            self.msix_q.push_back((func, vec as u16));
        }
    }

    // ------------------------------------------------------------------ interrupt aggregation

    fn intr_post(&mut self, ring: usize, q: u16, c2h: bool, stat: u64, host: &mut dyn Host) {
        let Some(c) = self.intr.get(ring).copied() else { return };
        if !c.flag(intr::VALID) {
            self.log.push(format!("qdma: interrupt aggregation ring {ring} not valid: entry for queue {q} dropped"));
            return;
        }
        let entries = (c.get(intr::PAGE_SIZE) + 1) * 4096 / 8;
        let pidx = c.get(intr::PIDX);
        let color = c.get(intr::COLOR);
        let func = c.get(intr::FUNC) as u16;
        let ent = color << 63 | u64::from(q) << 39 | u64::from(c2h) << 38 | (stat & ((1 << 37) - 1));
        let addr = (c.get(intr::BADDR_4K) << 12) + pidx * 8;
        self.hwrite(host, func, addr, &ent.to_le_bytes());
        let c = &mut self.intr[ring];
        let np = (pidx + 1) % entries;
        c.set(intr::PIDX, np);
        if np == 0 {
            c.set(intr::COLOR, color ^ 1);
        }
        if c.get(intr::INT_ST) == 0 {
            c.set(intr::INT_ST, 1);
            let vec = c.get(intr::VEC) as u16;
            self.msix_q.push_back((func, vec));
        }
    }

    pub(crate) fn int_cidx_update(&mut self, ring: usize, cidx: u16) {
        let Some(c) = self.intr.get_mut(ring) else { return };
        if !c.flag(intr::VALID) {
            return;
        }
        let entries = (c.get(intr::PAGE_SIZE) + 1) * 4096 / 8;
        let pidx = c.get(intr::PIDX);
        if u64::from(cidx) % entries == pidx {
            c.set(intr::INT_ST, 0);
        } else {
            let (func, vec) = (c.get(intr::FUNC) as u16, c.get(intr::VEC) as u16);
            self.msix_q.push_back((func, vec));
        }
    }

    pub(crate) fn pending_irq_on_arm(&mut self, c2h: bool, q: u16) {
        self.dirty.insert((c2h, q)); // `service` sends a pending interrupt once the arm bit is set
    }

    // ------------------------------------------------------------------ credits and bypass-in

    /// `dsc_crdt_in_*`: add fetch credits to a queue.
    pub fn dsc_credit(&mut self, c2h: bool, q: u16, n: u16, _fence: bool) {
        let c = &mut self.cr[usize::from(c2h)][q as usize];
        c.set(cr::CREDT, (c.get(cr::CREDT) + u64::from(n)) & 0xffff);
        if !self.sw[usize::from(c2h)][q as usize].flag(sw::QEN) {
            self.tm_event(c2h, q, true, n); // credits for a disabled queue come back with qinv (p. 40)
            return;
        }
        self.dirty.insert((c2h, q));
    }

    pub fn h2c_byp_in_mm(&mut self, b: BypInMm) {
        self.qstate(false, b.qid).byp_mm.push_back(b.clone());
        self.dirty.insert((false, b.qid));
    }

    pub fn c2h_byp_in_mm(&mut self, b: BypInMm) {
        self.qstate(true, b.qid).byp_mm.push_back(b.clone());
        self.dirty.insert((true, b.qid));
    }

    pub fn h2c_byp_in_st(&mut self, b: BypInSt) {
        self.qstate(false, b.qid).byp_st.push_back(b.clone());
        self.dirty.insert((false, b.qid));
    }

    /// `c2h_byp_in_st_csh_*`: a buffer address for a C2H stream queue in bypass mode (cache or simple).
    pub fn c2h_byp_in_st(&mut self, b: BypInC2hSt) {
        self.qstate(true, b.qid).byp_c2h.push_back((b.addr, b.error));
    }

    fn process_byp_in(&mut self, c2h: bool, q: u16, host: &mut dyn Host, user: &mut dyn User) -> bool {
        let mut any = false;
        let s = self.sw[usize::from(c2h)][q as usize];
        let func = s.get(sw::FNC_ID) as u16;
        loop {
            if s.flag(sw::IS_MM) {
                let Some(b) = self.qstate(c2h, q).byp_mm.pop_front() else { break };
                any = true;
                if b.error {
                    self.queue_error(c2h, q, 1, host);
                    return true;
                }
                if !b.no_dma && b.len > 0 {
                    if !self.mm_run(c2h) {
                        self.queue_error(c2h, q, 2, host);
                        return true;
                    }
                    let mut data = vec![0u8; b.len as usize & 0xffff];
                    let ok = if c2h {
                        user.axi_read(b.radr, &mut data) == 0 && self.hwrite(host, func, b.wadr, &data)
                    } else {
                        self.hread(host, func, b.radr, &mut data) && user.axi_write(b.wadr, &data) == 0
                    };
                    if !ok {
                        self.queue_error(c2h, q, 2, host);
                        return true;
                    }
                    if c2h {
                        self.stats.c2h_bytes += data.len() as u64;
                    } else {
                        self.stats.h2c_bytes += data.len() as u64;
                    }
                }
                if !b.no_dma || b.sdi || b.mrkr_req {
                    self.after_descriptor(c2h, q, b.cidx, b.sdi, b.mrkr_req, host);
                }
            } else if !c2h {
                let Some(b) = self.qstate(false, q).byp_st.pop_front() else { break };
                any = true;
                if b.error {
                    self.queue_error(false, q, 1, host);
                    return true;
                }
                if !b.no_dma {
                    let mut data = vec![0u8; b.len as usize & 0xffff];
                    let ok = b.len == 0 || self.hread(host, func, b.addr, &mut data);
                    let qs = self.qstate(false, q);
                    qs.pkt.extend_from_slice(&data);
                    qs.pkt_err |= !ok;
                    if b.eop {
                        let (pkt, err) = (std::mem::take(&mut qs.pkt), std::mem::take(&mut qs.pkt_err));
                        let zero = pkt.is_empty();
                        self.stats.h2c_bytes += pkt.len() as u64;
                        user.h2c_packet(H2cPacket { qid: q, port_id: s.get(sw::PORT_ID) as u8, data: pkt, mdata: 0, err, zero_byte: zero });
                    }
                } else {
                    // no_dma: no packet, only the status update below
                }
                if b.eop || b.no_dma {
                    self.after_descriptor(false, q, b.cidx, b.sdi, b.mrkr_req, host);
                }
            } else {
                break;
            }
        }
        any
    }

    // ------------------------------------------------------------------ C2H stream

    /// A C2H stream packet (`s_axis_c2h_*`). Returns the `axis_c2h_status` of the packet.
    pub fn c2h_packet(&mut self, p: C2hPacket, host: &mut dyn Host, user: &mut dyn User) -> C2hStatus {
        let _ = user;
        let q = p.qid;
        let mut st = C2hStatus { qid: q, drop: true, cmp: false, error: false };
        self.pkt_count = self.pkt_count.wrapping_add(1);
        if q >= self.cfg.queues {
            self.events.push_back(Event::C2h(st.clone()));
            return st;
        }
        let s = self.sw[1][q as usize];
        let pf = self.pfch[q as usize];
        if !s.flag(sw::QEN) || s.flag(sw::IS_MM) {
            self.log.push(format!("qdma: C2H packet for queue {q}: not an enabled C2H stream queue, dropped"));
            self.stats.dropped_pkts += 1;
            self.events.push_back(Event::C2h(st.clone()));
            self.release_held(host);
            return st;
        }
        let func = s.get(sw::FNC_ID) as u16;
        let bufsz = u64::from(self.buf_size(pf.get(pfch::BUF_SIZE_IDX))).max(1);
        let len = p.data.len() as u64;
        let n = if len == 0 { 1 } else { len.div_ceil(bufsz) };
        if n > 31 {
            self.log.push(format!("qdma: C2H packet of {len} bytes exceeds 31 x the buffer size {bufsz}: dropped"));
            self.stats.dropped_pkts += 1;
            self.events.push_back(Event::C2h(st.clone()));
            self.release_held(host);
            return st;
        }
        // descriptors: from the user's bypass list or fetched from the ring now
        let mut addrs: Vec<u64> = Vec::new();
        let mut err = false;
        if s.flag(sw::BYPASS) {
            let qs = self.qstate(true, q);
            if qs.byp_c2h.len() as u64 >= n {
                for _ in 0..n {
                    let (a, e) = qs.byp_c2h.pop_front().unwrap();
                    addrs.push(a);
                    err |= e;
                }
            }
        } else {
            let wrap = self.wrap_of(s.get(sw::RNG_SZ)) as u64;
            let cidx = self.hw[1][q as usize].get(hw::CIDX);
            let avail = (s.get(sw::PIDX) + wrap - cidx) % wrap;
            if avail >= n {
                let base = s.get(sw::DSC_BASE);
                for i in 0..n {
                    let idx = (cidx + i) % wrap;
                    let mut b = [0u8; 8];
                    if !self.hread(host, func, base + idx * 8, &mut b) {
                        err = true;
                    }
                    addrs.push(u64::from_le_bytes(b));
                }
                self.hw[1][q as usize].set(hw::CIDX, (cidx + n) % wrap);
            }
        }
        if addrs.is_empty() {
            self.log.push(format!("qdma: C2H packet of {len} bytes on queue {q}: not enough descriptors, dropped"));
            self.stats.dropped_pkts += 1;
            self.events.push_back(Event::C2h(st.clone()));
            self.release_held(host);
            return st;
        }
        st.drop = false;
        st.cmp = p.has_cmpt;
        st.error = err;
        if !p.marker {
            let mut off = 0usize;
            for a in &addrs {
                let chunk = (p.data.len() - off).min(bufsz as usize);
                if chunk > 0 && !self.hwrite(host, func, *a, &p.data[off..off + chunk]) {
                    st.error = true;
                }
                off += chunk;
            }
            self.stats.c2h_bytes += len;
        }
        self.events.push_back(Event::C2h(st.clone()));
        self.events.push_back(Event::C2hWrCmp);
        self.tm_event(true, q, false, 0);
        self.release_held(host);
        st
    }

    // ------------------------------------------------------------------ completion engine

    /// A CMPT beat (`s_axis_c2h_cmpt_*`): held while it waits for its payload packet, else written to the ring.
    pub fn c2h_cmpt(&mut self, b: CmptBeat, host: &mut dyn Host) {
        let wait = matches!(b.cmpt_type, 1 | 3);
        if wait && (self.pkt_count.wrapping_sub(b.wait_pld_pkt_id) as i16) < 0 {
            self.held_cmpt.push(b);
            return;
        }
        self.write_cmpt(b, host);
    }

    fn release_held(&mut self, host: &mut dyn Host) {
        let mut i = 0;
        while i < self.held_cmpt.len() {
            if (self.pkt_count.wrapping_sub(self.held_cmpt[i].wait_pld_pkt_id) as i16) >= 0 {
                let b = self.held_cmpt.remove(i);
                self.write_cmpt(b, host);
            } else {
                i += 1;
            }
        }
    }

    fn write_cmpt(&mut self, b: CmptBeat, host: &mut dyn Host) {
        let q = b.qid;
        if q >= self.cfg.queues || !self.cmpt[q as usize].flag(cmpt::VALID) {
            self.log.push(format!("qdma: CMPT for queue {q}: context not valid, dropped"));
            return;
        }
        let c = self.cmpt[q as usize];
        let entries = u64::from(self.ring_entries(c.get(cmpt::QSIZE_IDX)));
        let wrap = (entries - 1).max(1);
        let (pidx, cidx) = (c.get(cmpt::PIDX), c.get(cmpt::CIDX));
        if b.marker && b.no_wrb_marker {
            self.cmpt_marker(q, &b, 0);
            return;
        }
        if !c.flag(cmpt::OVF_CHK_DIS) && (pidx + 1) % wrap == cidx {
            // ring full: the entry is dropped, the queue invalidated, error 3 (p. 59-61)
            let m = &mut self.cmpt[q as usize];
            m.set(cmpt::ERR, 3);
            m.set(cmpt::VALID, 0);
            self.log.push(format!("qdma: CMPT ring of queue {q} full: entry dropped"));
            self.cmpt_marker(q, &b, 3);
            return;
        }
        let eb = DSC_BYTES[c.get(cmpt::DESC_SIZE) as usize];
        let mut ent = vec![0u8; eb];
        let nb = b.data.len().min(eb);
        ent[..nb].copy_from_slice(&b.data[..nb]);
        let set_bit = |ent: &mut Vec<u8>, loc: u16, v: bool| {
            if (loc as usize) < eb * 8 {
                if v {
                    ent[loc as usize / 8] |= 1 << (loc % 8);
                } else {
                    ent[loc as usize / 8] &= !(1 << (loc % 8));
                }
            }
        };
        if b.col_idx < 7 {
            set_bit(&mut ent, self.cfg.cmpt_fmt[b.col_idx as usize].0, c.flag(cmpt::COLOR));
        }
        if b.err_idx < 7 {
            set_bit(&mut ent, self.cfg.cmpt_fmt[b.err_idx as usize].1, false);
        }
        let func = c.get(cmpt::FNC_ID) as u16;
        let addr = (c.get(cmpt::BADDR) << 6) + pidx * eb as u64;
        self.hwrite(host, func, addr, &ent);
        let m = &mut self.cmpt[q as usize];
        let np = (pidx + 1) % wrap;
        m.set(cmpt::PIDX, np);
        if np == 0 {
            m.set(cmpt::COLOR, u64::from(!c.flag(cmpt::COLOR)));
        }
        if b.marker {
            self.cmpt_marker(q, &b, 0);
        }
        self.cmpt_trigger(q, b.user_trig, host);
    }

    fn cmpt_marker(&mut self, q: u16, b: &CmptBeat, err: u64) {
        let cookie = (u64::from(b.data.first().copied().unwrap_or(0))
            | u64::from(b.data.get(1).copied().unwrap_or(0)) << 8
            | u64::from(b.data.get(2).copied().unwrap_or(0)) << 16)
            & 0x7f_ffff;
        self.events.push_back(Event::Qsts(Qsts { op: 0, data: err | cookie << 3 | 1 << 26, port_id: b.port_id, qid: q }));
    }

    /// Unread entries of a completion ring.
    fn cmpt_unread(&self, q: u16) -> u64 {
        let c = &self.cmpt[q as usize];
        let wrap = u64::from(self.ring_entries(c.get(cmpt::QSIZE_IDX))).saturating_sub(1).max(1);
        (c.get(cmpt::PIDX) + wrap - c.get(cmpt::CIDX)) % wrap
    }

    /// Trigger evaluation after a CMPT entry was written (modes: PG302 p. 64-70).
    fn cmpt_trigger(&mut self, q: u16, user_trig: bool, host: &mut dyn Host) {
        let c = self.cmpt[q as usize];
        let unread = self.cmpt_unread(q);
        let th = u64::from(self.cnt_th(c.get(cmpt::COUNTER_IDX)));
        let cond = match c.get(cmpt::TRIG_MODE) {
            1 => unread > 0,
            3 => user_trig,
            2 => user_trig || unread >= th,
            4 => user_trig,
            5 => user_trig || unread >= th,
            _ => false,
        };
        if matches!(c.get(cmpt::TRIG_MODE), 4 | 5) && unread > 0 {
            let t = self.timer_cnt(c.get(cmpt::TIMER_IDX));
            self.timers.entry(q).or_insert(t);
        }
        if !cond {
            return;
        }
        if c.get(cmpt::INT_ST) == 1 {
            self.cmpt_fire(q, host);
        } else {
            self.cmpt[q as usize].set(cmpt::USER_TRIG_PEND, 1);
        }
    }

    /// Status write and interrupt of a completion queue; the queue then waits for the host's CIDX update.
    fn cmpt_fire(&mut self, q: u16, host: &mut dyn Host) {
        let c = self.cmpt[q as usize];
        self.cmpt[q as usize].set(cmpt::INT_ST, 0);
        self.cmpt[q as usize].set(cmpt::USER_TRIG_PEND, 0);
        self.timers.remove(&q);
        let func = c.get(cmpt::FNC_ID) as u16;
        let stat = c.get(cmpt::ERR) << 35 | 1 << 33 | c.get(cmpt::COLOR) << 32 | c.get(cmpt::CIDX) << 16 | c.get(cmpt::PIDX);
        if c.flag(cmpt::EN_STAT_DESC) {
            let eb = DSC_BYTES[c.get(cmpt::DESC_SIZE) as usize] as u64;
            let entries = u64::from(self.ring_entries(c.get(cmpt::QSIZE_IDX)));
            let addr = (c.get(cmpt::BADDR) << 6) + (entries - 1) * eb;
            self.hwrite(host, func, addr, &stat.to_le_bytes());
        }
        if c.flag(cmpt::EN_INT) {
            let vec = c.get(cmpt::VEC);
            if c.flag(cmpt::INT_AGGR) {
                self.intr_post(vec as usize, q, true, stat, host);
            } else {
                self.msix_q.push_back((func, vec as u16));
            }
        }
    }

    /// `QDMA_DMAP_SEL_CMPT_CIDX` (Table 89): the new consumer index and, with `full_upd`, the trigger configuration.
    pub(crate) fn cmpt_cidx_update(&mut self, q: u16, v: u32) {
        let c = self.cmpt[q as usize];
        if !c.flag(cmpt::VALID) {
            self.log.push(format!("qdma: CMPT CIDX update for invalid queue {q} dropped"));
            return;
        }
        let wrap = u64::from(self.ring_entries(c.get(cmpt::QSIZE_IDX))).saturating_sub(1).max(1);
        let (old, pidx) = (c.get(cmpt::CIDX), c.get(cmpt::PIDX));
        let new = u64::from(v & 0xffff);
        let m = &mut self.cmpt[q as usize];
        if new >= wrap || (new + wrap - old) % wrap > (pidx + wrap - old) % wrap {
            m.set(cmpt::ERR, 1); // bad CIDX update
            self.log.push(format!("qdma: bad CMPT CIDX update {new} on queue {q} (cidx {old}, pidx {pidx})"));
            return;
        }
        m.set(cmpt::CIDX, new);
        if c.flag(cmpt::FULL_UPD) {
            m.set(cmpt::EN_STAT_DESC, u64::from(v >> 27 & 1));
            m.set(cmpt::EN_INT, u64::from(v >> 28 & 1));
            m.set(cmpt::TRIG_MODE, u64::from(v >> 24 & 7));
            m.set(cmpt::TIMER_IDX, u64::from(v >> 20 & 15));
            m.set(cmpt::COUNTER_IDX, u64::from(v >> 16 & 15));
        }
        m.set(cmpt::INT_ST, 1); // armed: the update serviced the previous interrupt [I]
        self.cmpt_dirty.insert(q);
    }

    /// After a CIDX update: fire again if the trigger condition still holds.
    fn cmpt_resume(&mut self, q: u16, host: &mut dyn Host) -> bool {
        let c = self.cmpt[q as usize];
        if !c.flag(cmpt::VALID) || c.get(cmpt::INT_ST) != 1 {
            return false;
        }
        let unread = self.cmpt_unread(q);
        if unread == 0 {
            return false;
        }
        let th = u64::from(self.cnt_th(c.get(cmpt::COUNTER_IDX)));
        let fire = match c.get(cmpt::TRIG_MODE) {
            1 => true,
            2 | 5 => c.flag(cmpt::USER_TRIG_PEND) || unread >= th,
            3 | 4 => c.flag(cmpt::USER_TRIG_PEND),
            _ => false,
        };
        if fire {
            self.cmpt_fire(q, host);
            return true;
        }
        false
    }

    /// Advance the completion timers by `n` ticks (`QDMA_C2H_INT_TIMER_TICK` units [I]); an expired timer triggers the queue.
    pub fn tick_timers(&mut self, n: u32, host: &mut dyn Host) {
        let qs: Vec<u16> = self.timers.keys().copied().collect();
        for q in qs {
            let t = self.timers.get_mut(&q).unwrap();
            if *t <= n {
                self.timers.remove(&q);
                if self.cmpt[q as usize].get(cmpt::INT_ST) == 1 && self.cmpt_unread(q) > 0 {
                    self.cmpt_fire(q, host);
                } else {
                    self.cmpt[q as usize].set(cmpt::USER_TRIG_PEND, 1);
                }
            } else {
                *t -= n;
            }
        }
    }
}
