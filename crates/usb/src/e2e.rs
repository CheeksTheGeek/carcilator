// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The standard end-to-end host program of the UTMI bench: enumerate, a few control requests, bulk loopback transfers, then the
//! feature phase (NAK / PING / NYET flow control, endpoint halt, a control write with an OUT data stage, interrupt and isochronous
//! endpoints) and the suspend phase (host suspend and resume, device remote wakeup, a bus reset from the high-speed state with a new
//! chirp handshake). The phases are generic over the [`Bus`], so the same code runs on the model-to-model line and on the UTMI PHY.

use crate::bus::Bus;
use crate::desc::Setup;
use crate::host::{Host, HostCfg, XferError};
use crate::line::Speed;
use crate::utmi::{HostProgram, PhyBus};

const MS: u64 = 1_000_000_000;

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
    /// Run [`feature_phase`] after the loopback transfers.
    pub features: bool,
    /// Run [`suspend_phase`] at the end.
    pub suspend: bool,
    /// Host-side defect for the suspend phase (negative runs): 1 resume K of 15 ms (USB-L17), 2 the host addresses the device 2 ms
    /// after the end of resume (USB-L20), 3 the SOFs restart on a new frame grid after the resume (USB-L10, Phase-locked SOFs ECN).
    pub hfault: u8,
    /// Run [`zlp_phase`] after the loopback transfers (zero-length packet termination, rule USB-X12). With `hfault` 4 the host leaves
    /// the zero-length packet out (the negative run of USB-X12).
    pub zlp: bool,
}

impl Default for E2eOpts {
    fn default() -> E2eOpts {
        E2eOpts { hs: false, addr: 5, seed: 1, sizes: vec![1, 9, 64, 67, 300, 700], extra_control: true, features: true, suspend: false, hfault: 0, zlp: false }
    }
}

fn pattern(n: usize, salt: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(7).wrapping_add(salt)).collect()
}

async fn loopback<B: Bus>(host: &mut Host<B>, n: usize, salt: u8, what: &str) -> Result<(), String> {
    let d = pattern(n, salt);
    host.bulk_out(1, &d).await.map_err(|e| format!("{what}: bulk OUT of {n} bytes: {e:?}"))?;
    let b = host.bulk_in(1, n).await.map_err(|e| format!("{what}: bulk IN of {n} bytes: {e:?}"))?;
    if b != d {
        return Err(format!("{what}: bulk loopback of {n} bytes differs (got {} bytes)", b.len()));
    }
    Ok(())
}

/// Flow control, halt, control write, interrupt and isochronous transfers, with the counters asserted: NAKs happened, the endpoint
/// STALLed while halted, and at high speed the PING / NYET flow control ran.
pub async fn feature_phase<B: Bus>(host: &mut Host<B>) -> Result<(), String> {
    let hs = host.bus.speed() == Speed::Hs;
    // ---- NAK, PING and NYET (8.5.1): fill the FIFO until the endpoint refuses, drain it, check the data
    let (nak0, ping0, nyet0) = (host.stat_nak, host.stat_ping, host.stat_nyet);
    let sent = host.bulk_fill(1).await.map_err(|e| format!("bulk fill: {e:?}"))?;
    if sent.len() < 64 {
        return Err(format!("the FIFO took only {} bytes", sent.len()));
    }
    if host.stat_nak == nak0 {
        return Err("a full FIFO never NAKed".into());
    }
    if hs && (host.stat_nyet == nyet0 || host.stat_ping == ping0) {
        return Err(format!("high speed without NYET / PING (nyet {} ping {})", host.stat_nyet - nyet0, host.stat_ping - ping0));
    }
    let back = host.bulk_in(1, sent.len()).await.map_err(|e| format!("drain: {e:?}"))?;
    let want: Vec<u8> = (0..sent.len()).map(|i| (i as u8) ^ 0x5a).collect();
    if back != sent || sent != want {
        return Err(format!("the filled FIFO read back differently ({} bytes)", back.len()));
    }
    if hs {
        host.ping_until_ack(1).await.map_err(|e| format!("PING after the drain: {e:?}"))?;
    }
    match host.bulk_in_nak(1).await {
        Err(XferError::Nak) => {}
        other => return Err(format!("an empty FIFO must NAK an IN, got {other:?}")),
    }
    loopback(host, 5, 1, "after the flow control").await?;
    // ---- endpoint halt: OUT 1 and IN 1 are halted separately; CLEAR_FEATURE resets the toggle (9.4.1, 5.8.5)
    host.set_halt(0x01).await.map_err(|e| format!("SET_FEATURE(halt, OUT 1): {e:?}"))?;
    if host.endpoint_status(0x01).await.map_err(|e| format!("GET_STATUS(OUT 1): {e:?}"))? & 1 != 1 {
        return Err("GET_STATUS does not show the halt of OUT 1".into());
    }
    if host.endpoint_status(0x81).await.map_err(|e| format!("GET_STATUS(IN 1): {e:?}"))? & 1 != 0 {
        return Err("GET_STATUS shows a halt of IN 1".into());
    }
    match host.bulk_out(1, &[1, 2, 3]).await {
        Err(XferError::Stall) => {}
        other => return Err(format!("a halted OUT endpoint must STALL, got {other:?}")),
    }
    host.set_halt(0x81).await.map_err(|e| format!("SET_FEATURE(halt, IN 1): {e:?}"))?;
    match host.bulk_in(1, 4).await {
        Err(XferError::Stall) => {}
        other => return Err(format!("a halted IN endpoint must STALL, got {other:?}")),
    }
    host.clear_halt(0x01).await.map_err(|e| format!("CLEAR_FEATURE(halt, OUT 1): {e:?}"))?;
    host.clear_halt(0x81).await.map_err(|e| format!("CLEAR_FEATURE(halt, IN 1): {e:?}"))?;
    if host.endpoint_status(0x01).await.map_err(|e| format!("GET_STATUS: {e:?}"))? & 1 != 0 {
        return Err("the halt of OUT 1 was not cleared".into());
    }
    loopback(host, 20, 2, "after the halt").await?;
    // ---- control write: a vendor request with an OUT data stage (two packets), read back with an IN data stage
    for (n, salt) in [(100usize, 3u8), (7, 9), (64, 5)] {
        let d = pattern(n, salt);
        host.vendor_write(&d).await.map_err(|e| format!("vendor write of {n} bytes: {e:?}"))?;
        let r = host.vendor_read(n).await.map_err(|e| format!("vendor read of {n} bytes: {e:?}"))?;
        if r != d {
            return Err(format!("the vendor register file of {n} bytes reads back differently (got {} bytes)", r.len()));
        }
    }
    // ---- interrupt IN: an 8-byte report whose counter advances with every acknowledged poll
    let a = host.interrupt_in(2).await.map_err(|e| format!("interrupt IN: {e:?}"))?;
    let b = host.interrupt_in(2).await.map_err(|e| format!("interrupt IN: {e:?}"))?;
    let c = host.interrupt_in(2).await.map_err(|e| format!("interrupt IN: {e:?}"))?;
    if a.len() != 8 || b[0] != a[0].wrapping_add(1) || c[0] != b[0].wrapping_add(1) {
        return Err(format!("interrupt reports {a:?} {b:?} {c:?}"));
    }
    // ---- SET_INTERFACE resets the Halt feature and the toggles of the interface's endpoints (9.4.5, 9.1.1.5)
    host.set_halt(0x01).await.map_err(|e| format!("SET_FEATURE(halt, OUT 1): {e:?}"))?;
    host.set_interface(0).await.map_err(|e| format!("SET_INTERFACE(0): {e:?}"))?;
    if host.endpoint_status(0x01).await.map_err(|e| format!("GET_STATUS: {e:?}"))? & 1 != 0 {
        return Err("SET_INTERFACE did not reset the Halt feature".into());
    }
    loopback(host, 6, 7, "after SET_INTERFACE").await?;
    match host.endpoint_status(0x07).await {
        Err(XferError::Stall) => {}
        other => return Err(format!("GET_STATUS of an endpoint that does not exist must STALL, got {other:?}")),
    }
    // ---- isochronous OUT 3 / IN 3 in alternate setting 1 (not in the default setting, 5.6.3)
    host.set_interface(1).await.map_err(|e| format!("SET_INTERFACE(1): {e:?}"))?;
    for (n, salt) in [(5usize, 1u8), (64, 2), (0, 3), (33, 4)] {
        let d = pattern(n, salt);
        host.iso_out(3, &d).await;
        host.run(MS / 4).await;
        match host.iso_in(3).await {
            Some(r) if r == d => {}
            other => return Err(format!("isochronous loopback of {n} bytes returned {other:?}")),
        }
    }
    host.set_interface(0).await.map_err(|e| format!("SET_INTERFACE(0): {e:?}"))?;
    loopback(host, 9, 4, "after the alternate setting").await?;
    Ok(())
}

/// Bulk transfers ended by a short packet (USB 2.0 5.8.3): sizes around the packet size with and without the zero-length packet,
/// written to OUT 1 and read back from IN 1 until the short packet. Returns the number of transfers that ended with a
/// zero-length packet.
pub async fn zlp_phase<B: Bus>(host: &mut Host<B>) -> Result<usize, String> {
    let mps = host.endpoints.iter().find(|e| e.number() == 1 && !e.is_in()).map(|e| usize::from(e.max_packet)).ok_or("no bulk OUT 1")?;
    // the loopback FIFO of the device models holds 1024 bytes: two full high-speed packets would fill it
    let sizes: Vec<usize> = if mps > 64 { vec![0, 1, mps - 1, mps, mps + 1] } else { vec![0, 1, mps - 1, mps, mps + 1, 2 * mps, 3 * mps + 7] };
    let mut zl = 0;
    for (k, &n) in sizes.iter().enumerate() {
        let d = pattern(n, 40 + k as u8);
        host.bulk_out_term(1, &d).await.map_err(|e| format!("bulk OUT of {n} bytes with termination: {e:?}"))?;
        let b = host.bulk_in_term(1, n + 2 * mps).await.map_err(|e| format!("bulk IN of {n} bytes until a short packet: {e:?}"))?;
        if b != d {
            return Err(format!("the terminated transfer of {n} bytes came back as {} bytes", b.len()));
        }
        zl += usize::from(n.is_multiple_of(mps));
    }
    Ok(zl)
}

/// Suspend and resume (7.1.7.6, 7.1.7.7): the device keeps its state across a host-driven suspend / resume; a device with remote
/// wakeup enabled wakes the suspended bus; a bus reset from the high-speed state is followed by a new chirp handshake and enumeration.
pub async fn suspend_phase<B: Bus>(host: &mut Host<B>, addr: u8, hs: bool) -> Result<String, String> {
    let sp0 = host.bus.speed();
    // ---- host-driven suspend / resume: data written before the suspend is still in the FIFO afterwards (the address survived too)
    let d = pattern(40, 11);
    host.bulk_out(1, &d).await.map_err(|e| format!("bulk OUT before the suspend: {e:?}"))?;
    host.suspend(9 * MS).await;
    host.resume().await;
    let b = host.bulk_in(1, 40).await.map_err(|e| format!("bulk IN after the resume: {e:?}"))?;
    if b != d {
        return Err("the FIFO content did not survive the suspend / resume".into());
    }
    if host.bus.speed() != sp0 {
        return Err("the bus speed changed over the resume".into());
    }
    // ---- remote wakeup: enable the feature, arm the device, suspend; the device drives resume K after 6 ms of idle
    host.control(Setup::new(0x00, 3, 1, 0, 0), &[]).await.map_err(|e| format!("SET_FEATURE(DEVICE_REMOTE_WAKEUP): {e:?}"))?;
    let st = host.control(Setup::new(0x80, 0, 0, 0, 2), &[]).await.map_err(|e| format!("GET_STATUS(device): {e:?}"))?;
    if st.first().is_none_or(|b| b & 2 == 0) {
        return Err(format!("GET_STATUS(device) {st:?} does not show remote wakeup enabled"));
    }
    host.control(Setup::new(0x40, 0x13, 1, 0, 0), &[]).await.map_err(|e| format!("arm remote wakeup: {e:?}"))?;
    host.bulk_out(1, &d).await.map_err(|e| format!("bulk OUT before the second suspend: {e:?}"))?;
    host.suspend(2 * MS).await;
    let deadline = host.bus.now() + 40 * MS;
    if !host.wait_remote_wakeup(deadline).await {
        return Err("the device did not wake the suspended bus".into());
    }
    let b = host.bulk_in(1, 40).await.map_err(|e| format!("bulk IN after the wakeup: {e:?}"))?;
    if b != d {
        return Err("the FIFO content did not survive the remote wakeup".into());
    }
    // ---- a bus reset from the current state (from high speed the device first notices the idle, reverts to full speed, and chirps)
    let sp = host.enumerate(addr + 1).await.map_err(|e| format!("re-enumeration after the reset: {e:?}"))?;
    if hs && sp != Speed::Hs {
        return Err(format!("the device did not re-enter high speed after the reset from high speed ({sp:?})"));
    }
    loopback(host, 100, 5, "after the second reset").await?;
    Ok(format!("suspend={} resume={} wakeup={} rechirp={}", host.stat_suspend, host.stat_resume, host.stat_wakeup, u8::from(hs && sp == Speed::Hs)))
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
            let mut cfg = HostCfg { hs_capable: o.hs, ..Default::default() };
            match o.hfault {
                1 => cfg.resume_ps = 15 * MS,
                2 => cfg.resume_recovery_ps = 2 * MS,
                3 => cfg.sof_lock = false,
                4 => cfg.zlp_omit = true,
                _ => {}
            }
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
            if o.features {
                feature_phase(&mut host).await?;
            }
            let mut extra = String::new();
            if o.zlp {
                let r = zlp_phase(&mut host).await;
                let v = crate::xfer::check(&host.xfer_log);
                host.bus.report(v);
                extra = format!("zlp={} ", r?);
            }
            if o.suspend {
                extra.push_str(&suspend_phase(&mut host, o.addr, o.hs).await?);
            }
            host.run(MS).await;
            Ok(format!(
                "speed={sp:?} bytes={total} txn={} nak={} ping={} nyet={} stall={} halts={} ctlw={} intr={} iso_out={} iso_in={} retry={} sof={} {extra}",
                host.stat_txn,
                host.stat_nak,
                host.stat_ping,
                host.stat_nyet,
                host.stat_stall,
                host.stat_halt,
                host.stat_ctl_w,
                host.stat_intr,
                host.stat_iso_out,
                host.stat_iso_in,
                host.stat_retry,
                host.stat_sof
            ))
        })
    }
}
