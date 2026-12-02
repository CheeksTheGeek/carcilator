// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! [`Pipe`] on the USB 2.0 host controller model of the `usb` crate (any [`Bus`]: the model-to-model line, the UTMI PHY of the
//! Carcilator foreign module).
//!
//! Gaps of the host model bridged here, without changing it: it keeps the endpoints of one interface table (`Host::endpoints`, found by
//! number and direction), so after every SET_INTERFACE the table is rewritten with the endpoints of the active alternate settings; its
//! `set_interface` always addresses interface 0, so SET_INTERFACE goes through `control` and the data toggles of the interface's
//! bulk / interrupt endpoints are resynchronised with CLEAR_FEATURE(ENDPOINT_HALT) (USB 2.0 9.4.5: it resets the toggle to DATA0 on
//! both sides); it cannot send a zero-length packet to end a bulk transfer, which [`H2::zlp_skipped`] counts.

use crate::Ps;
use crate::walk::Cfg;
use crate::xfer::{Pipe, R, Rate, XErr};
use usb::bus::Bus;
use usb::desc::Setup;
use usb::host::{Host, XferError};
use usb::line::Speed;

fn map_err(e: XferError) -> XErr {
    match e {
        XferError::Timeout => XErr::Timeout,
        XferError::Stall => XErr::Stall,
        XferError::Nak => XErr::Nak,
        XferError::Protocol(s) => XErr::Proto(s),
    }
}

pub struct H2<B: Bus> {
    pub host: Host<B>,
    pub cfg: Vec<u8>,
    pub alts: Vec<(u8, u8)>,
    /// Bulk transfers whose zero-length terminating packet the host model could not send.
    pub zlp_skipped: u64,
}

impl<B: Bus> H2<B> {
    pub fn new(host: Host<B>) -> H2<B> {
        H2 { host, cfg: Vec::new(), alts: Vec::new(), zlp_skipped: 0 }
    }

    /// Enumerate (reset, descriptors, SET_ADDRESS, SET_CONFIGURATION 1) and take the configuration.
    pub async fn enumerate(&mut self, addr: u8) -> Result<Rate, String> {
        let sp = self.host.enumerate(addr).await.map_err(|e| format!("enumeration: {e:?}"))?;
        self.cfg = self.host.cfg_desc.clone();
        let c = Cfg::parse(&self.cfg);
        self.alts = c.numbers().into_iter().map(|n| (n, 0)).collect();
        self.refresh(&c);
        Ok(match sp {
            Speed::Ls => Rate::Ls,
            Speed::Fs => Rate::Fs,
            Speed::Hs => Rate::Hs,
        })
    }

    fn refresh(&mut self, c: &Cfg) {
        self.host.endpoints = c.host_eps(&self.alts);
    }
}

impl<B: Bus> Pipe for H2<B> {
    fn now(&self) -> Ps {
        self.host.bus.now()
    }
    fn rate(&self) -> Rate {
        match self.host.bus.speed() {
            Speed::Ls => Rate::Ls,
            Speed::Fs => Rate::Fs,
            Speed::Hs => Rate::Hs,
        }
    }
    fn config(&self) -> Vec<u8> {
        self.cfg.clone()
    }
    fn device(&self) -> Vec<u8> {
        self.host.dev_desc.clone()
    }
    async fn control(&mut self, s: Setup, out: &[u8]) -> R<Vec<u8>> {
        self.host.control(s, out).await.map_err(map_err)
    }
    async fn bulk_out(&mut self, ep: u8, _sid: u16, data: &[u8], zlp: bool) -> R<()> {
        if self.host.endpoints.iter().any(|e| e.number() == ep & 0xF && !e.is_in() && e.max_packet == 0) {
            return Err(XErr::Proto("endpoint with wMaxPacketSize 0".into()));
        }
        if zlp && !data.is_empty() {
            let mps = self.host.endpoints.iter().find(|e| e.number() == ep & 0xF && !e.is_in()).map_or(64, |e| usize::from(e.max_packet)).max(1);
            if data.len().is_multiple_of(mps) {
                self.zlp_skipped += 1;
            }
        }
        self.host.bulk_out(ep & 0xF, data).await.map_err(map_err)
    }
    async fn bulk_in(&mut self, ep: u8, _sid: u16, max: usize) -> R<Vec<u8>> {
        if max == 0 {
            return Ok(Vec::new());
        }
        if self.host.endpoints.iter().any(|e| e.number() == ep & 0xF && e.is_in() && e.max_packet == 0) {
            return Err(XErr::Proto("endpoint with wMaxPacketSize 0".into()));
        }
        self.host.bulk_in(ep & 0xF, max).await.map_err(map_err)
    }
    async fn int_in(&mut self, ep: u8) -> R<Vec<u8>> {
        let limit = std::mem::replace(&mut self.host.cfg.nak_limit, 2);
        let r = self.host.interrupt_in(ep & 0xF).await;
        self.host.cfg.nak_limit = limit;
        r.map_err(map_err)
    }
    async fn iso_out(&mut self, ep: u8, data: &[u8]) -> R<()> {
        self.host.iso_out(ep & 0xF, data).await;
        Ok(())
    }
    async fn iso_in(&mut self, ep: u8) -> R<Option<Vec<u8>>> {
        Ok(self.host.iso_in(ep & 0xF).await)
    }
    async fn set_interface(&mut self, iface: u8, alt: u8) -> R<()> {
        self.host.control(Setup::new(0x01, 11, u16::from(alt), u16::from(iface), 0), &[]).await.map_err(map_err)?;
        let c = Cfg::parse(&self.cfg);
        match self.alts.iter_mut().find(|a| a.0 == iface) {
            Some(a) => a.1 = alt,
            None => self.alts.push((iface, alt)),
        }
        self.refresh(&c);
        // data toggles of the interface's non-isochronous endpoints restart at DATA0 on the device (9.1.1.5): the host follows
        let eps: Vec<u8> = c.iface(iface, alt).map(|f| f.eps.iter().filter(|e| e.ty() >= 2).map(|e| e.addr).collect()).unwrap_or_default();
        for a in eps {
            self.host.clear_halt(a).await.map_err(map_err)?;
        }
        Ok(())
    }
    async fn clear_halt(&mut self, ep: u8) -> R<()> {
        self.host.clear_halt(ep).await.map_err(map_err)
    }
    async fn wait(&mut self, ps: Ps) {
        self.host.run(ps).await;
    }
}
