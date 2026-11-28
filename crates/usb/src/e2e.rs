// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The standard end-to-end host program of the UTMI bench: enumerate, a few control requests, bulk loopback transfers.

use crate::bus::Bus;
use crate::desc::Setup;
use crate::host::{Host, HostCfg, XferError};
use crate::line::Speed;
use crate::utmi::{HostProgram, PhyBus};

/// Options of the program ([`e2e_program`]).
#[derive(Clone, Debug)]
pub struct E2eOpts {
    pub hs: bool,
    pub addr: u8,
    pub seed: u64,
    /// Bulk loopback transfer sizes in bytes (each is written to OUT 1 and read back from IN 1).
    pub sizes: Vec<usize>,
    /// Extra control requests after enumeration: GET_STATUS, GET_CONFIGURATION, an unsupported request (must STALL).
    pub extra_control: bool,
}

impl Default for E2eOpts {
    fn default() -> E2eOpts {
        E2eOpts { hs: false, addr: 5, seed: 1, sizes: vec![1, 9, 64, 67, 300, 700], extra_control: true }
    }
}

/// Wait out the link's start-up, enumerate (reset, descriptors, SET_ADDRESS, SET_CONFIGURATION), run the control requests and the
/// bulk loopback transfers, compare the data. Returns a summary line or the failure.
pub fn e2e_program(o: E2eOpts) -> impl FnOnce(PhyBus) -> HostProgram {
    move |bus| {
        Box::pin(async move {
            let mut bus = bus;
            // the link needs a moment after reset to settle (defined here: 20 us)
            let t = bus.now() + 20_000_000;
            bus.sleep_until(t).await;
            let cfg = HostCfg { hs_capable: o.hs, ..Default::default() };
            let mut host = Host::new(bus, cfg);
            let sp = host.enumerate(o.addr).await.map_err(|e| format!("enumeration failed: {e:?}"))?;
            if o.hs && sp != Speed::Hs {
                return Err(format!("the device did not enter high speed (the bus runs at {sp:?})"));
            }
            if o.extra_control {
                let st = host.control(Setup::new(0x80, 0, 0, 0, 2), &[]).await.map_err(|e| format!("GET_STATUS: {e:?}"))?;
                if st.len() != 2 {
                    return Err(format!("GET_STATUS returned {} bytes", st.len()));
                }
                let c = host.control(Setup::new(0x80, 8, 0, 0, 1), &[]).await.map_err(|e| format!("GET_CONFIGURATION: {e:?}"))?;
                if c != [1] {
                    return Err(format!("GET_CONFIGURATION returned {c:?}"));
                }
                match host.control(Setup::new(0x80, 99, 0, 0, 4), &[]).await {
                    Err(XferError::Stall) => {}
                    other => return Err(format!("an unsupported request must STALL, got {other:?}")),
                }
            }
            let mut x = o.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let mut total = 0usize;
            for &n in &o.sizes {
                let mut d = Vec::with_capacity(n);
                for _ in 0..n {
                    x ^= x >> 12;
                    x ^= x << 25;
                    x ^= x >> 27;
                    d.push((x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 56) as u8);
                }
                host.bulk_out(1, &d).await.map_err(|e| format!("bulk OUT of {n} bytes: {e:?}"))?;
                let b = host.bulk_in(1, n).await.map_err(|e| format!("bulk IN of {n} bytes: {e:?}"))?;
                if b != d {
                    let at = b.iter().zip(&d).position(|(a, c)| a != c).unwrap_or(b.len().min(d.len()));
                    return Err(format!("bulk loopback of {n} bytes differs at byte {at} (got {} bytes)", b.len()));
                }
                total += n;
            }
            host.run(1_000_000_000).await;
            Ok(format!("speed={sp:?} bytes={total} txn={} nak={} ping={} retry={} sof={}", host.stat_txn, host.stat_nak, host.stat_ping, host.stat_retry, host.stat_sof))
        })
    }
}
