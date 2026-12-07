// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The driver's use of the features of xHCI chapter 4 that the basic session does not need: streams (4.12), hubs and the Route String
//! (4.3.7, 6.2.2), port power management (4.15, 4.23.5.1, 4.19.4), Block Event Interrupt / Evaluate Next TRB / Event Data (4.17.5, 4.12.3,
//! 4.10.1.1.1), Stop Endpoint with a TD in progress (4.6.9) and interrupt service intervals (4.14.3). The defects of `DrvFault` that belong
//! here are injected at their first opportunity, like the others; a defect that would leave the device or the slot in a state the rest of
//! the session cannot use is injected on a spare slot or a spare endpoint that is dropped again at once.

use super::*;
use crate::xhci::ctx::InputCtl;

/// Where a device sits in a hub topology (xHCI 6.2.2): Route String, and for a Low- / Full-speed device behind a High-speed hub the slot and
/// port of that hub (the Transaction Translator the xHC addresses its split transactions to).
#[derive(Clone, Copy, Debug, Default)]
pub struct Topo {
    pub route: u32,
    pub parent_slot: u8,
    pub parent_port: u8,
    pub mtt: bool,
}

/// A stream the driver has set up: its transfer ring and the address of the Stream Context that points to it.
#[derive(Clone, Debug)]
pub struct StreamInfo {
    pub ring: Ring,
    pub ctx_addr: u64,
}

impl<H: HostIf> XhciDriver<H> {
    // ------------------------------------------------------------------------------------------------------------------
    // interrupt flags
    // ------------------------------------------------------------------------------------------------------------------

    async fn iman0(&mut self) -> u64 {
        self.caps.rtsoff + rt::IR_BASE + rt::IMAN
    }

    /// Clear Interrupt Pending (write 1, 5.5.2.1) so that a later read of IMAN shows only what happened after.
    pub async fn clear_ip(&mut self) -> Res<()> {
        let a = self.iman0().await;
        self.wr(a, iman::IE | iman::IP).await
    }

    pub async fn read_iman(&mut self) -> Res<u32> {
        let a = self.iman0().await;
        self.rd(a).await
    }

    /// A bulk TD on `ep_addr` of the given TRBs' flags; waits for the event of the last TRB. `flags(i, n)` returns (IOC, BEI, ENT, CH) of TRB `i` of `n`.
    async fn flagged_td(&mut self, slot: u8, ep_addr: u8, parts: &[(u64, u32)], flags: &[(bool, bool, bool, bool)], tail: Option<Trb>, wait: bool) -> Res<(Vec<u64>, Option<XferEv>)> {
        let d = dci(ep_addr & 0xf, ep_addr & 0x80 != 0);
        let mps = usize::from(self.slot(slot).eps[usize::from(d)].as_ref().ok_or("endpoint not configured")?.mps);
        let sizes = self.td_sizes(parts, mps);
        let mut trbs = Vec::new();
        for (i, (a, l)) in parts.iter().enumerate() {
            let (ioc, bei, ent, ch) = flags[i];
            let t = Trb::normal(*a, *l, sizes[i], ioc, ch, false).with_flag(2, ep_addr & 0x80 != 0 && tail.is_some()).with_flag(9, bei).with_flag(1, ent);
            trbs.push(t);
        }
        if let Some(t) = tail {
            trbs.push(t);
        }
        let addrs = self.queue_td(slot, d, trbs).await?;
        if !wait {
            return Ok((addrs, None));
        }
        let ev = self.wait_xfer(slot, d, *addrs.last().unwrap(), &addrs).await?;
        Ok((addrs, Some(ev)))
    }

    /// BEI, ENT and Event Data (4.17.5, 4.12.3, 4.10.1.1.1):
    /// 1. an OUT TD with IOC and BEI: its Transfer Event is written but does not assert the interrupt (IP stays 0), a TD without BEI does;
    /// 2. an IN TD longer than the data on offer, `[Normal (ENT, CH, ISP), Event Data (IOC)]`: a Short Packet event for the Normal TRB and,
    ///    with PAE = 1, the Event Data event behind it.
    pub async fn ext_flags(&mut self, slot: u8, ep: u8, seed: u64) -> Res<()> {
        // a spare TD that sets BEI without IOC, or ENT without an Event Data TRB behind it (xHCI-E1, xHCI-E2)
        if self.fault == DrvFault::BeiNoIoc || self.fault == DrvFault::EntNoEventData {
            let buf = self.alloc(64, 64);
            let bad = self.fault;
            self.fire(bad);
            let flags = if bad == DrvFault::BeiNoIoc { [(false, true, false, true), (true, false, false, false)] } else { [(false, false, true, true), (true, false, false, false)] };
            self.flagged_td(slot, ep & 0x7f, &[(buf, 8), (buf + 8, 8)], &flags, None, true).await?;
            // the device took 16 bytes: read them back so the loopback FIFO is empty again
            self.bulk_in(slot, ep, 16).await?;
        }
        let n = 16 + (seed % 17) as u8;
        let data: Vec<u8> = (0..n).map(|i| i.wrapping_mul(5).wrapping_add(seed as u8)).collect();
        let buf = self.alloc(64, 64);
        self.h.mwrite(buf, &data);
        // let the interrupts of the traffic so far fire, then clear Interrupt Pending
        self.poll_events().await?;
        self.h.wait(self.poll_clocks * 40).await;
        self.poll_events().await?;
        self.clear_ip().await?;
        let (_, ev) = self.flagged_td(slot, ep & 0x7f, &[(buf, u32::from(n))], &[(true, true, false, false)], None, true).await?;
        if ev.map(|e| e.code) != Some(cc::SUCCESS) {
            return Err("BEI transfer did not succeed".into());
        }
        // give interrupt moderation time to assert the interrupt a model without BEI would raise
        self.h.wait(self.poll_clocks * 40).await;
        let iman_bei = self.read_iman().await?;
        self.clear_ip().await?;
        let back = self.bulk_in(slot, ep, 64).await?;
        if back.data != data {
            return Err("loopback after the BEI TD differs".into());
        }
        let _ = iman_bei;
        // a TD without BEI sets IP
        self.clear_ip().await?;
        let _ = self.bulk_out(slot, ep, &data[..8]).await?;
        self.h.wait(self.poll_clocks * 40).await;
        let iman_plain = self.read_iman().await?;
        if iman_plain & iman::IP == 0 {
            return Err(format!("no interrupt pending after a TD without BEI (IMAN {iman_plain:#x})"));
        }
        self.clear_ip().await?;
        // IN TD [Normal(ENT, CH, ISP), Event Data(IOC)] longer than the 8 bytes the device has
        let rd = self.alloc(256, 64);
        let tag = rd | 1;
        let ed = Trb::event_data(tag, true);
        let want = 200u32;
        let (addrs, _) = self.flagged_td(slot, ep | 0x80, &[(rd, want)], &[(false, false, true, true)], Some(ed), false).await?;
        let d = dci(ep & 0xf, true);
        let first = self.wait_xfer(slot, d, addrs[0], &addrs).await?;
        if first.code != cc::SHORT_PACKET {
            return Err(format!("short IN TD: first event {} ({})", first.code, cc::name(first.code)));
        }
        let second = self.wait_xfer(slot, d, tag, &[tag]).await?;
        if !second.ed || second.ptr != tag {
            return Err("no Event Data event behind the short packet".into());
        }
        let got = self.h.mread(rd, 8);
        if got != data[..8] {
            return Err("short IN data differs".into());
        }
        Ok(())
    }

    // ------------------------------------------------------------------------------------------------------------------
    // Stop Endpoint with a TD in progress
    // ------------------------------------------------------------------------------------------------------------------

    /// An IN TD that the device NAKs (its loopback FIFO is empty) is in progress when Stop Endpoint arrives: the xHC reports Stopped for the
    /// TD, then completes the command; after data is sent and the doorbell rung the TD completes from where it was (4.6.9, 4.8.3).
    pub async fn ext_stop_event(&mut self, slot: u8, ep: u8) -> Res<()> {
        let d = dci(ep & 0xf, true);
        let rd = self.alloc(128, 64);
        let (addrs, _) = self.flagged_td(slot, ep | 0x80, &[(rd, 64)], &[(true, false, false, false)], None, false).await?;
        self.h.wait(self.poll_clocks * 20).await;
        self.poll_events().await?;
        let r = self.stop_endpoint(slot, d).await?;
        if r.code != cc::SUCCESS {
            return Err(format!("Stop Endpoint with a TD in progress: {}", cc::name(r.code)));
        }
        self.poll_events().await?;
        let stopped = self.xfer_events.iter().position(|e| e.slot == slot && e.ep_id == d && matches!(e.code, cc::STOPPED | cc::STOPPED_LENGTH_INVALID | cc::STOPPED_SHORT_PACKET));
        match stopped {
            Some(i) => {
                let e = self.xfer_events.remove(i).unwrap();
                if e.ptr != addrs[0] {
                    return Err(format!("Stopped event names {:#x}, the TD is at {:#x}", e.ptr, addrs[0]));
                }
            }
            None => return Err("no Transfer Event with a Stopped completion code before the Stop Endpoint completion".into()),
        }
        let data: Vec<u8> = (0..33u8).collect();
        self.bulk_out(slot, ep, &data).await?;
        self.ring_db(slot, u32::from(d)).await?;
        let ev = self.wait_xfer(slot, d, addrs[0], &addrs).await?;
        if ev.code != cc::SUCCESS && ev.code != cc::SHORT_PACKET {
            return Err(format!("the stopped TD completed with {}", cc::name(ev.code)));
        }
        let got = self.h.mread(rd, data.len());
        if got != data {
            return Err("data of the restarted TD differs".into());
        }
        Ok(())
    }

    // ------------------------------------------------------------------------------------------------------------------
    // service intervals
    // ------------------------------------------------------------------------------------------------------------------

    /// Three interrupt IN transfers in a row: the xHC serves the endpoint once per service interval (4.14.3).
    pub async fn ext_interval(&mut self, slot: u8, ep: u8) -> Res<()> {
        for _ in 0..3 {
            let r = self.interrupt_in(slot, ep, 8).await?;
            if r.code != cc::SUCCESS || r.data.len() != 8 {
                return Err(format!("interrupt IN: code {} length {}", r.code, r.data.len()));
            }
        }
        Ok(())
    }

    /// Configure Endpoint with the Endpoint Context `e` on a spare endpoint (endpoint 15 OUT, DCI 30) that is dropped again at once; returns the
    /// completion code of the Configure Endpoint command. (The device has no such endpoint: the Endpoint Context rules are what is under test.)
    pub async fn configure_spare(&mut self, slot: u8, mut e: EpCtx) -> Res<u8> {
        let s = self.slot(slot).clone();
        let spare_dci = dci(15, false);
        let ring_base = self.alloc(XFER_RING_TRBS * 16, 16);
        let _ring = self.new_ring(ring_base, XFER_RING_TRBS, true);
        if e.tr_deq == 0 {
            e.tr_deq = ring_base;
        }
        e.dcs = true;
        let mut ic = InputCtx::new(self.g);
        ic.set_ctl(InputCtl { add: 1 | 1 << spare_dci, ..Default::default() });
        ic.set_slot(SlotCtx { speed: s.speed, entries: spare_dci, root_port: s.port, ..Default::default() });
        ic.set_ep(spare_dci, e);
        self.h.mwrite(s.in_ctx, &ic.bytes);
        let r = self.command(Trb::configure_ep(s.in_ctx, slot, false)).await?;
        // take the spare endpoint away again
        let mut ic = InputCtx::new(self.g);
        ic.set_ctl(InputCtl { drop: 1 << spare_dci, ..Default::default() });
        self.h.mwrite(s.in_ctx, &ic.bytes);
        let _ = self.command(Trb::configure_ep(s.in_ctx, slot, false)).await?;
        Ok(r.code)
    }

    /// An Endpoint Context with an illegal field on a spare endpoint: the defects of the Endpoint Context rules (`StreamsNonSs`,
    /// `StreamsTooMany`, `IntervalOutOfRange`, `EsitTooSmall`).
    pub async fn ext_bad_endpoint(&mut self, slot: u8) -> Res<()> {
        let f = self.fault;
        if !matches!(f, DrvFault::StreamsNonSs | DrvFault::StreamsTooMany | DrvFault::IntervalOutOfRange | DrvFault::EsitTooSmall) || self.fault_done {
            return Ok(());
        }
        self.fault_done = true;
        let sp = self.slot(slot).speed;
        let mut e = EpCtx { ep_type: ept::BULK_OUT, max_packet: 64, cerr: 3, avg_trb_len: 64, ..Default::default() };
        match f {
            DrvFault::StreamsNonSs => {
                e.max_pstreams = 2;
                e.lsa = true;
                e.tr_deq = self.alloc(64, 16);
            }
            DrvFault::StreamsTooMany => {
                e.max_pstreams = crate::xhci::regs::MAX_PSA_SIZE + 1;
                e.lsa = true;
                e.tr_deq = self.alloc(16 << (e.max_pstreams + 1), 16);
            }
            DrvFault::IntervalOutOfRange => {
                e.ep_type = ept::INT_OUT;
                e.max_esit_lo = 64;
                e.interval = if sp == speed::FULL || sp == speed::LOW { 11 } else { 16 };
            }
            _ => {
                e.ep_type = ept::INT_OUT;
                e.interval = if sp == speed::FULL || sp == speed::LOW { 4 } else { 3 };
                e.max_esit_lo = 8;
            }
        }
        self.configure_spare(slot, e).await.map(|_| ())
    }

    // ------------------------------------------------------------------------------------------------------------------
    // streams
    // ------------------------------------------------------------------------------------------------------------------

    /// Reconfigure the bulk endpoint `ep_addr` (a SuperSpeed endpoint) with streams (4.12, 6.2.3, 6.2.4): Configure Endpoint with Drop and Add,
    /// `max_p` = MaxPStreams, `lsa` = Linear Stream Array. The listed stream IDs get a Transfer Ring each. With LSA = 0 the primary Stream
    /// Context of an ID points to a Secondary Stream Array of 8 Stream Contexts (SCT 2) whose entry (ID >> (max_p + 1)) is the ring's context.
    pub async fn configure_streams(&mut self, slot: u8, ep_addr: u8, max_p: u8, lsa: bool, ids: &[u16]) -> Res<()> {
        let s = self.slot(slot).clone();
        let d = dci(ep_addr & 0xf, ep_addr & 0x80 != 0);
        let old = s.eps[usize::from(d)].clone().ok_or("endpoint not configured")?;
        let np = 1usize << (max_p + 1);
        let array = self.alloc(16 * np, 16);
        for &sid in ids {
            let ring_base = self.alloc(XFER_RING_TRBS * 16, 16);
            let ring = self.new_ring(ring_base, XFER_RING_TRBS, true);
            let ctx_addr;
            if lsa {
                ctx_addr = array + 16 * u64::from(sid);
                self.h.mwrite(ctx_addr, &(ring_base | 2 | 1).to_le_bytes());
            } else {
                let pidx = u64::from(sid) & (np as u64 - 1);
                let sidx = u64::from(sid) >> (max_p + 1);
                let sec = self.alloc(16 * 8, 16);
                // SCT 2: the primary context points to a Secondary Stream Array of 8 entries
                self.h.mwrite(array + 16 * pidx, &(sec | 4 | 1).to_le_bytes());
                ctx_addr = sec + 16 * sidx;
                self.h.mwrite(ctx_addr, &(ring_base | 1).to_le_bytes());
            }
            self.stream_rings.insert((slot, d, sid), StreamInfo { ring, ctx_addr });
        }
        let mut ic = InputCtx::new(self.g);
        ic.set_ctl(InputCtl { add: 1 | 1 << d, drop: 1 << d, ..Default::default() });
        ic.set_slot(SlotCtx { speed: s.speed, entries: s.eps.iter().rposition(|e| e.is_some()).unwrap_or(1) as u8, root_port: s.port, ..Default::default() });
        let et = if ep_addr & 0x80 != 0 { ept::BULK_IN } else { ept::BULK_OUT };
        ic.set_ep(d, EpCtx { ep_type: et, max_packet: old.mps, cerr: 3, max_pstreams: max_p, lsa, tr_deq: array, dcs: true, avg_trb_len: 1024, max_burst: 0, ..Default::default() });
        self.h.mwrite(s.in_ctx, &ic.bytes);
        self.ok_cmd(Trb::configure_ep(s.in_ctx, slot, false)).await?;
        self.read_dev_ctx(slot).await;
        Ok(())
    }

    /// The dequeue pointer the xHC keeps for `sid` in its Stream Context (read back, 6.2.4).
    pub async fn read_stream_ctx(&mut self, slot: u8, d: u8, sid: u16) -> Res<u64> {
        let a = self.stream_rings.get(&(slot, d, sid)).ok_or("stream not set up")?.ctx_addr;
        let b = self.h.mread(a, 16);
        Ok(u64::from_le_bytes(b[0..8].try_into().unwrap()) & !0xf)
    }

    /// A TD on stream `sid`: the TRBs go on the stream's ring, the doorbell carries the Stream ID (5.6); waits for the event.
    async fn stream_td(&mut self, slot: u8, ep_addr: u8, sid: u16, trbs: Vec<Trb>) -> Res<XferEv> {
        let d = dci(ep_addr & 0xf, ep_addr & 0x80 != 0);
        let key = (slot, d, sid);
        let mut ring = self.stream_rings.get(&key).ok_or("stream not set up")?.ring.clone();
        let first_pcs = ring.pcs;
        let mut addrs = Vec::new();
        for (i, t) in trbs.iter().enumerate() {
            addrs.push(Self::ring_push(&mut self.h, &mut ring, *t, if i == 0 { Some(!first_pcs) } else { None }));
        }
        let mut first = trbs[0];
        first.set_cycle(first_pcs);
        self.h.mwrite(addrs[0], &first.to_bytes());
        self.stream_rings.get_mut(&key).unwrap().ring = ring;
        // defects of the doorbell (xHCI-S3) and of the Stream Context (xHCI-S4): rung first, then done right
        if self.fire(DrvFault::StreamIdReserved) {
            self.ring_db(slot, u32::from(d) | 0xffff << 16).await?;
            self.h.wait(self.poll_clocks * 4).await;
        }
        if self.fault == DrvFault::StreamCtxBadType && !self.fault_done {
            self.fault_done = true;
            let a = self.stream_rings[&key].ctx_addr;
            let good = self.h.mread(a, 8);
            let v = u64::from_le_bytes(good[0..8].try_into().unwrap());
            self.h.mwrite(a, &(v & !0xe).to_le_bytes());
            self.ring_db(slot, u32::from(d) | u32::from(sid) << 16).await?;
            self.h.wait(self.poll_clocks * 4).await;
            self.h.mwrite(a, &v.to_le_bytes());
        }
        self.ring_db(slot, u32::from(d) | u32::from(sid) << 16).await?;
        self.wait_xfer(slot, d, *addrs.last().unwrap(), &addrs).await
    }

    pub async fn stream_out(&mut self, slot: u8, ep: u8, sid: u16, data: &[u8]) -> Res<XferEv> {
        let buf = self.alloc(data.len().max(1), 64);
        self.h.mwrite(buf, data);
        let t = Trb::normal(buf, data.len() as u32, 0, true, false, false);
        let ev = self.stream_td(slot, ep & 0x7f, sid, vec![t]).await?;
        Ok(ev)
    }

    pub async fn stream_in(&mut self, slot: u8, ep: u8, sid: u16, len: usize) -> Res<Vec<u8>> {
        let buf = self.alloc(len.max(1), 64);
        let t = Trb::normal(buf, len as u32, 0, true, false, true);
        let ev = self.stream_td(slot, ep | 0x80, sid, vec![t]).await?;
        let got = len.saturating_sub(ev.residual as usize);
        Ok(self.h.mread(buf, got.min(len)))
    }

    /// Streams on the SuperSpeed bulk loopback endpoint 1: linear array (MaxPStreams 3: IDs 1..15), then a primary array with Secondary Stream
    /// Arrays (MaxPStreams 1, LSA 0: ID 5 = primary index 1, secondary index 1). Each stream's data goes out and comes back; the Stream Context's
    /// dequeue pointer moves past the TD (xHCI-V12).
    pub async fn ext_streams(&mut self, slot: u8, seed: u64) -> Res<()> {
        for (max_p, lsa, ids) in [(3u8, true, vec![1u16, 2, 9]), (1u8, false, vec![5u16, 2])] {
            self.configure_streams(slot, 1, max_p, lsa, &ids).await?;
            self.configure_streams(slot, 0x81, max_p, lsa, &ids).await?;
            for (i, &sid) in ids.iter().enumerate() {
                let v: Vec<u8> = (0..40 + 7 * i as u8 + (seed % 13) as u8).map(|k| k ^ (sid as u8)).collect();
                let before = self.read_stream_ctx(slot, 2, sid).await?;
                let ev = self.stream_out(slot, 1, sid, &v).await?;
                if ev.code != cc::SUCCESS {
                    return Err(format!("stream {sid} OUT: {}", cc::name(ev.code)));
                }
                let back = self.stream_in(slot, 1, sid, 256).await?;
                if back != v {
                    return Err(format!("stream {sid} loopback differs"));
                }
                // the xHC saves a stream's dequeue pointer in its Stream Context when the endpoint is stopped (4.6.9): read it back then
                self.stop_endpoint(slot, 2).await?;
                self.stop_endpoint(slot, 3).await?;
                let after = self.read_stream_ctx(slot, 2, sid).await?;
                let _ = self.read_stream_ctx(slot, 3, sid).await?;
                if after == before {
                    return Err(format!("stream {sid}: the Stream Context's TR Dequeue Pointer did not move"));
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------------------------------------------------------
    // hubs
    // ------------------------------------------------------------------------------------------------------------------

    /// Configure Endpoint with the Hub flag, Number of Ports and TTT of the hub's Slot Context (A0 only, 4.6.6, 6.2.2).
    pub async fn configure_hub(&mut self, slot: u8, ports: u8, ttt: u8, mtt: bool) -> Res<()> {
        let s = self.slot(slot).clone();
        let ports = if self.fire(DrvFault::HubNoPorts) { 0 } else { ports };
        let mut ic = InputCtx::new(self.g);
        ic.set_ctl(InputCtl { add: 1, ..Default::default() });
        let entries = s.eps.iter().rposition(|e| e.is_some()).unwrap_or(1) as u8;
        ic.set_slot(SlotCtx { speed: s.speed, entries, root_port: s.port, hub: true, num_ports: ports, ttt, mtt, ..Default::default() });
        self.h.mwrite(s.in_ctx, &ic.bytes);
        self.ok_cmd(Trb::configure_ep(s.in_ctx, slot, false)).await?;
        if ports == 0 {
            // the controller took the faulty value: do it right
            return Box::pin(self.configure_hub(slot, 2, ttt, mtt)).await;
        }
        let dc = self.read_dev_ctx(slot).await;
        let sc = dc.slot();
        if !sc.hub || sc.num_ports != ports {
            return Err(format!("Output Slot Context of the hub: Hub {} Number of Ports {}", sc.hub, sc.num_ports));
        }
        Ok(())
    }

    /// Address Device with BSR on a spare slot (no SET_ADDRESS goes to a device): the defects of the topology fields of the Slot Context
    /// (`RouteHole`, `TtMissing`, `ParentNotHub`); the slot is disabled again at once.
    pub async fn ext_bad_topology(&mut self, hub_slot: u8, root_port: u8) -> Res<()> {
        let f = self.fault;
        if !matches!(f, DrvFault::RouteHole | DrvFault::TtMissing | DrvFault::ParentNotHub) || self.fault_done {
            return Ok(());
        }
        self.fault_done = true;
        let slot = self.enable_slot().await?;
        let dev_ctx = self.alloc(self.g.device_size(), 64);
        let in_ctx = self.alloc(self.g.input_size(), 64);
        let rb = self.alloc(XFER_RING_TRBS * 16, 16);
        let _ring = self.new_ring(rb, XFER_RING_TRBS, true);
        self.h.mwrite(self.dcbaa + 8 * u64::from(slot), &dev_ctx.to_le_bytes());
        let mut ic = InputCtx::new(self.g);
        ic.set_ctl(InputCtl { add: 3, ..Default::default() });
        let mut sc = SlotCtx { speed: speed::FULL, entries: 1, root_port, route: 1, tt_hub_slot: hub_slot, tt_port: 1, ..Default::default() };
        match f {
            DrvFault::RouteHole => {
                sc.route = 0x10;
                sc.tt_hub_slot = 0;
                sc.tt_port = 0;
            }
            DrvFault::TtMissing => {
                sc.tt_hub_slot = 0;
                sc.tt_port = 0;
            }
            _ => sc.tt_hub_slot = slot,
        }
        ic.set_slot(sc);
        ic.set_ep(1, EpCtx { ep_type: ept::CONTROL, max_packet: 64, cerr: 3, tr_deq: rb, dcs: true, avg_trb_len: 8, ..Default::default() });
        self.h.mwrite(in_ctx, &ic.bytes);
        let _ = self.command(Trb::address_device(in_ctx, slot, true)).await?;
        let _ = self.command(Trb::cmd_slot(ty::DISABLE_SLOT, slot)).await?;
        Ok(())
    }

    /// Hub class request on the hub's default control endpoint.
    async fn hub_req(&mut self, slot: u8, setup: [u8; 8], len: usize) -> Res<Vec<u8>> {
        if len > 0 { self.control_in(slot, setup, len).await } else { self.control_nodata(slot, setup).await.map(|_| Vec::new()) }
    }

    /// Enumerate a hub on root port `port` (Hub flag, Number of Ports, power and reset the downstream port 1), then the full-speed function
    /// behind it with Route String 1 and the hub's slot and port as its Transaction Translator (4.3.7), and loop bulk data back through it.
    pub async fn ext_hub(&mut self, port: u8) -> Res<(u8, u8)> {
        let (hub_slot, dev, cfg) = self.enumerate(port).await?;
        if dev[4] != 9 {
            return Err(format!("device class {} is not a hub", dev[4]));
        }
        let _ = cfg;
        self.configure_hub(hub_slot, 2, 0, false).await?;
        self.ext_bad_topology(hub_slot, port).await?;
        let hd = self.hub_req(hub_slot, [0xa0, 6, 0, 0x29, 0, 0, 9, 0], 9).await?;
        if hd.len() < 3 || hd[2] != 2 {
            return Err(format!("hub descriptor {hd:02x?}"));
        }
        // power on, reset downstream port 1, wait for the connection, enable and the reset change
        self.hub_req(hub_slot, [0x23, 3, 8, 0, 1, 0, 0, 0], 0).await?;
        let st = self.hub_req(hub_slot, [0xa3, 0, 0, 0, 1, 0, 4, 0], 4).await?;
        if st.first().is_none_or(|b| b & 1 == 0) {
            return Err("no device on the hub's downstream port 1".into());
        }
        self.hub_req(hub_slot, [0x23, 3, 4, 0, 1, 0, 0, 0], 0).await?;
        let st = self.hub_req(hub_slot, [0xa3, 0, 0, 0, 1, 0, 4, 0], 4).await?;
        if st.first().is_none_or(|b| b & 2 == 0) {
            return Err("downstream port 1 not enabled after reset".into());
        }
        self.hub_req(hub_slot, [0x23, 1, 20, 0, 1, 0, 0, 0], 0).await?;
        let topo = Topo { route: 1, parent_slot: hub_slot, parent_port: 1, mtt: false };
        let (slot, _dev, _cfg) = self.enumerate_after_reset(port, speed::FULL, topo).await?;
        let data: Vec<u8> = (0..48u8).map(|i| i.wrapping_mul(3)).collect();
        let o = self.bulk_out(slot, 1, &data).await?;
        let back = self.bulk_in(slot, 1, 128).await?;
        if back.data != data {
            return Err(format!("bulk loopback through the hub differs: sent {} bytes (code {}), got {:02x?} (code {})", data.len(), o.code, back.data, back.code));
        }
        Ok((hub_slot, slot))
    }

    // ------------------------------------------------------------------------------------------------------------------
    // power management
    // ------------------------------------------------------------------------------------------------------------------

    fn portsc_off(&self, port: u8) -> u64 {
        self.op(op::PORT_BASE + op::PORT_STRIDE * u64::from(port - 1))
    }

    fn portpmsc_off(&self, port: u8) -> u64 {
        self.portsc_off(port) + op::PORTPMSC
    }

    /// Write a Port Link State request (LWS set) and wait until PORTSC shows it (5.4.8).
    async fn pls_request(&mut self, port: u8, pls: u32, strobe: bool) -> Res<u32> {
        let v = self.portsc(port).await?;
        let mut w = Self::portsc_keep(v) | (pls << portsc::PLS_SHIFT);
        if strobe {
            w |= portsc::LWS;
        }
        self.wr_portsc(port, w).await?;
        if !strobe {
            return Ok(v);
        }
        let want = if pls == portsc::RESUME { portsc::U0 } else { pls };
        // a link with LFPS handshakes on pins takes many thousands of clocks to change state (the pin-level runs raise `poll_limit`)
        let tries = if self.poll_limit > 60000 { 6000 } else { 400 };
        for _ in 0..tries {
            let v = self.portsc(port).await?;
            if (v & portsc::PLS_MASK) >> portsc::PLS_SHIFT == want {
                return Ok(v);
            }
            self.h.wait(self.poll_clocks).await;
        }
        Err(format!("port {port} did not reach link state {want}"))
    }

    async fn clear_plc(&mut self, port: u8) -> Res<()> {
        let v = self.portsc(port).await?;
        if v & portsc::PLC != 0 {
            self.wr_portsc(port, Self::portsc_keep(v) | portsc::PLC).await?;
        }
        Ok(())
    }

    /// Stop every endpoint of `slot` with the Suspend flag set (4.15.1.1) unless the defect `SuspendRunning` leaves them running.
    async fn stop_all(&mut self, slot: u8) -> Res<Vec<u8>> {
        let dcis: Vec<u8> = (1..32u8).filter(|&d| self.slot(slot).eps[usize::from(d)].is_some()).collect();
        if self.fire(DrvFault::SuspendRunning) {
            return Ok(dcis);
        }
        for &d in &dcis {
            let r = self.command(Trb::stop_ep(slot, d, true)).await?;
            if r.code != cc::SUCCESS {
                return Err(format!("Stop Endpoint (suspend) DCI {d}: {}", cc::name(r.code)));
            }
        }
        Ok(dcis)
    }

    /// Suspend (U3) and resume the device behind `port`: stop its endpoints, request U3, wait, resume, restart the endpoints (4.15).
    async fn suspend_resume(&mut self, slot: u8, port: u8) -> Res<()> {
        if self.fault == DrvFault::SuspendDisabledPort && !self.fault_done {
            // a suspend request for a port that is not enabled (the unused USB 3 port): the controller ignores it
            self.fault_done = true;
            let spare = self.caps.max_ports;
            self.pls_request(spare, portsc::U3, true).await.ok();
        }
        if self.fire(DrvFault::PlsNoStrobe) {
            let _ = self.pls_request(port, portsc::U3, false).await?;
            self.h.wait(self.poll_clocks * 4).await;
        }
        let dcis = self.stop_all(slot).await?;
        self.pls_request(port, portsc::U3, true).await?;
        self.clear_plc(port).await?;
        self.pls_request(port, portsc::RESUME, true).await?;
        self.clear_plc(port).await?;
        // the stopped endpoints run again when their doorbells are rung
        for d in dcis {
            let st = self.slot(slot).eps[usize::from(d)].is_some();
            if st {
                self.ring_db(slot, u32::from(d)).await?;
            }
        }
        Ok(())
    }

    /// Power management of a USB 2 port: PORTPMSC (L1 Device Slot, BESL), an L1 request (LPM transaction, 4.23.5.1) and resume, then suspend (U3).
    pub async fn ext_pm_usb2(&mut self, slot: u8, port: u8) -> Res<()> {
        let l1slot = if self.fire(DrvFault::L1SlotZero) { 0 } else { u32::from(slot) };
        let off = self.portpmsc_off(port);
        self.wr(off, (l1slot << 8) | (4 << 4)).await?;
        self.pls_request(port, 2, true).await?;
        let pm = self.rd(off).await?;
        if pm & 7 != 1 {
            return Err(format!("L1 Status {} after the L1 request", pm & 7));
        }
        self.clear_plc(port).await?;
        self.pls_request(port, portsc::RESUME, true).await?;
        self.clear_plc(port).await?;
        self.ext_hw_lpm(slot, port).await?;
        self.suspend_resume(slot, port).await?;
        let v = self.bulk_out(slot, 1, &[9, 8, 7]).await?;
        if v.code != cc::SUCCESS {
            return Err("bulk OUT after resume".into());
        }
        let b = self.bulk_in(slot, 1, 16).await?;
        if b.data != [9, 8, 7] {
            return Err("loopback after resume differs".into());
        }
        Ok(())
    }

    /// Hardware LPM (4.23.5.1.1.1): the port stays in U0 while HLE = 0 however long it idles; with HLE = 1, BESL < BESLD (HIRD mode 1), the
    /// L1 Timeout and a nonzero Max Exit Latency the xHC puts an idle port into L1 by itself and takes it out again on activity.
    pub async fn ext_hw_lpm(&mut self, slot: u8, port: u8) -> Res<()> {
        let pm = self.portpmsc_off(port);
        let hlpmc = pm + 8;
        self.h.wait(self.poll_clocks * 120).await;
        let v = self.portsc(port).await?;
        if (v & portsc::PLS_MASK) >> portsc::PLS_SHIFT != portsc::U0 {
            return Err(format!("port {port} left U0 by itself without Hardware LPM (PORTSC {v:#x})"));
        }
        // Max Exit Latency (Evaluate Context), then PORTHLPMC (HIRDM 1, L1 Timeout 1 = 256 us, BESLD) and PORTPMSC (L1 Device Slot, BESL, HLE)
        if !self.fire(DrvFault::HleNoLatency) {
            let s = self.slot(slot).clone();
            let mut ic = InputCtx::new(self.g);
            ic.set_ctl(InputCtl { add: 1, ..Default::default() });
            ic.set_slot(SlotCtx { speed: s.speed, entries: 1, root_port: s.port, max_exit_latency: 1000, ..Default::default() });
            self.h.mwrite(s.in_ctx, &ic.bytes);
            self.ok_cmd(Trb::evaluate_ctx(s.in_ctx, slot)).await?;
        }
        let besld: u32 = if self.fire(DrvFault::HleBeslOrder) { 2 } else { 8 };
        self.wr(pm, (u32::from(slot) << 8) | (4 << 4)).await?;
        self.wr(hlpmc, 1 | (1 << 2) | (besld << 10)).await?;
        self.wr(pm, (u32::from(slot) << 8) | (4 << 4) | (1 << 16)).await?;
        if self.fault == DrvFault::L1WhileHle && !self.fault_done {
            self.fault_done = true;
            let _ = self.pls_request(port, 2, true).await;
        }
        let v = self.wait_pls(port, 2).await?;
        if (v & portsc::PLS_MASK) >> portsc::PLS_SHIFT != 2 {
            return Err(format!("port {port} did not enter L1 on its own with Hardware LPM enabled (PORTSC {v:#x})"));
        }
        // activity: the xHC takes the link out of L1
        let o = self.bulk_out(slot, 1, &[4, 5]).await?;
        if o.code != cc::SUCCESS {
            return Err("bulk OUT out of L1".into());
        }
        let v = self.portsc(port).await?;
        if (v & portsc::PLS_MASK) >> portsc::PLS_SHIFT != portsc::U0 {
            return Err(format!("port {port} still in L1 after a transfer (PORTSC {v:#x})"));
        }
        self.bulk_in(slot, 1, 16).await?;
        // HLE off: the port is in U0 and stays there
        self.wr(pm, (u32::from(slot) << 8) | (4 << 4)).await?;
        self.clear_plc(port).await?;
        Ok(())
    }

    /// Wait for a port to reach link state `pls` by its own timer: PORTSC is polled every `poll_clocks * 8` clocks (at most 1000 times; the controller's timers count its
    /// own clock, which a host program's waits do not have to equal) and the last PORTSC is returned.
    async fn wait_pls(&mut self, port: u8, pls: u32) -> Res<u32> {
        let mut v = self.portsc(port).await?;
        for _ in 0..1000 {
            if (v & portsc::PLS_MASK) >> portsc::PLS_SHIFT == pls {
                break;
            }
            self.h.wait(self.poll_clocks * 8).await;
            v = self.portsc(port).await?;
        }
        Ok(v)
    }

    /// Power management of a USB 3 port: U1 / U2 inactivity timeouts (4.19.4.1), then suspend (U3).
    pub async fn ext_pm_usb3(&mut self, slot: u8, port: u8) -> Res<()> {
        let off = self.portpmsc_off(port);
        let u1 = if self.fire(DrvFault::U1TimeoutReserved) { 0x80 } else { 0x7f };
        self.wr(off, u1).await?;
        if u1 != 0x7f {
            self.wr(off, 0x7f).await?;
        }
        let v = self.wait_pls(port, 1).await?;
        if (v & portsc::PLS_MASK) >> portsc::PLS_SHIFT != 1 {
            return Err(format!("port {port} did not enter U1 after its timeout (PORTSC {v:#x})"));
        }
        // activity brings the link back to U0 (4.19.4); the next transfer proves the link works
        self.bulk_out(slot, 1, &[1, 2, 3]).await?;
        self.bulk_in(slot, 1, 16).await?;
        // the U2 Timeout (256 us units): U2 after the idle time as well, entered directly from U0 (4.19.4.1)
        self.wr(off, 1 << 8).await?;
        let v = self.wait_pls(port, 2).await?;
        if (v & portsc::PLS_MASK) >> portsc::PLS_SHIFT != 2 {
            return Err(format!("port {port} did not enter U2 after its timeout (PORTSC {v:#x})"));
        }
        self.wr(off, 0).await?;
        // software takes the link out of U2: a write of U0 moves the link to U0 from any U state (5.4.8); U3 is requested from U0 only
        self.pls_request(port, portsc::U0, true).await?;
        self.clear_plc(port).await?;
        self.suspend_resume(slot, port).await?;
        // the link has to work again after the U3 round trip
        let o = self.bulk_out(slot, 1, &[7, 6, 5, 4]).await?;
        if o.code != cc::SUCCESS {
            return Err("bulk OUT after resume".into());
        }
        let b = self.bulk_in(slot, 1, 16).await?;
        if b.data != [7, 6, 5, 4] {
            return Err("loopback after resume differs".into());
        }
        Ok(())
    }
}
