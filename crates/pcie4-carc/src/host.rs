// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Node 0: the root complex, and the async host-program API over its engine (pass-through mode: every TLP the endpoint
//! sends reaches [`Host`]; nothing is serviced by the engine itself).
//!
//! A host program is an `async fn(&mut Host) -> Result<(), String>` registered by name in [`run`]; `+PCIE4_HOST=<name>`
//! picks it. Every wait is bounded by [`Host::timeout`] engine clocks and fails the run when it expires; the run ends with
//! the scoreboard line `PCIE4: PASS (<name>: <n> checks)` or `PCIE4: FAIL (<name>: <errors> error(s), <n> checks)`.
//!
//! Byte order: TLP payload DWs are wire order (byte 0 of the DW in bits 31:24); host memory and the API take byte slices.

use pcievhost::bus::addr;
use pcievhost::consts::*;
use pcievhost::exec::{Port, Tick};
use pcievhost::node::Engine;
use pcievhost::tl::{classify, tlp_fields, TlTlp, TlpClass, CONFIG_TL_PASSTHROUGH};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

/// The tunnel of a Root Port shell (`ptile-carc`'s `rp`): the user's logic is the root port, so the host program serves nothing; the shell queues the TLPs the
/// application sends in `tx` (header DWs, payload DWs in wire order) and takes the TLPs the link delivered from `rx`. Disabled (the default) it changes nothing.
#[derive(Default)]
pub struct RpTunnel {
    pub enabled: bool,
    pub tx: VecDeque<(Vec<u32>, Vec<u32>)>,
    pub rx: VecDeque<(Vec<u32>, Vec<u32>)>,
}

/// The shell core <-> host program mailbox.
#[derive(Default)]
pub struct HostMail {
    /// A Root Port shell's tunnel ([`Host::rp_pump`]).
    pub rp: RpTunnel,
    /// TLPs received from the endpoint (TL callback).
    pub rx: VecDeque<TlTlp>,
    /// Lines for the simulator's output (printed by the core through `Io::print`).
    pub log: Vec<String>,
    /// Set when the program has ended: `Some(pass)`.
    pub done: Option<bool>,
    pub link_up: bool,
    /// Fast path: TLPs the host sent, waiting for the core to put them on the modelled link.
    pub tx: VecDeque<TlTlp>,
    /// Differential harness: every TLP the host sent / received (header, payload), when `Some`.
    pub trace_tx: Option<Vec<(Vec<u32>, Vec<u32>)>>,
    pub trace_rx: Option<Vec<(Vec<u32>, Vec<u32>)>>,
    pub trace_rx_cfg: Option<Vec<(Vec<u32>, Vec<u32>)>>,
    /// Differential harness: FNV-1a digest of the host memory when the program ended.
    pub mem_digest: Option<u64>,
    /// The host is inside `send_raw_tlp` (a TLP is being transmitted).
    pub sending: bool,
    /// The endpoint's function-level reset is in progress; `flr_count` counts the completed ones (set by the core).
    pub flr_active: bool,
    pub flr_count: u64,
    /// Functions other than 0 of a multi-function core: their configuration spaces (the core serves the configuration TLPs addressed to them from here).
    pub multi: Option<Rc<RefCell<crate::multifn::MultiFn>>>,
    /// The vfio-user bridge of the `vfio_user` program (created with the core so the socket is bound at time 0).
    pub vfio: Option<Rc<RefCell<crate::vfio::Bridge>>>,
    /// The engine symbol clock the core is at (shared with the core).
    pub clk: Option<Rc<Cell<u64>>>,
    /// Differential harness: the engine symbol clock at which the host queued each TLP (`trace_tx` order).
    pub trace_tx_clk: Option<Vec<u64>>,
    /// The root complex engine's LTSSM window (composed path; set when the engine starts).
    pub obs: Option<Rc<pcievhost::ltssm::LtssmObs>>,
    /// A rate change the core asks the root complex to run (TS data-rate identifier; `Core::request_rate_change`).
    pub rate_req: Option<i32>,
    /// Rate changes the root complex has completed.
    pub rate_changes: u64,
    /// A rate change the host program asks the core to pass on to the endpoint ([`Host::change_rate`]).
    pub rate_to_ep: Option<i32>,
    /// Rate changes the endpoint has completed (set by the core).
    pub ep_rate_changes: u64,
    /// A width change the core asks the root complex to run (`Core::request_autonomous_width`), and one the host program asks the
    /// core to pass on to the endpoint ([`Host::change_width`]).
    pub width_req: Option<i32>,
    pub width_to_ep: Option<i32>,
    /// Width changes the root complex has completed, and the endpoint's (set by the core).
    pub width_changes: u64,
    pub ep_width_changes: u64,
    /// The configuration intercept interface of an Intel shell (`crate::cii`): every configuration request is posted here before it is sent.
    pub cii: crate::cii::Cii,
    /// PTM (PCIe Base 6.0 6.21): the endpoint has the PTM capability (the host enables it when it enumerates) and the root complex is the PTM Root: `ptm_now_ns` is its
    /// master time now (the shell sets it every edge); `ptm_dialogs` counts the PTM Requests it answered.
    pub ptm_cap: bool,
    pub ptm_now_ns: u64,
    pub ptm_dialogs: u64,
}

/// The PTM responder's turnaround, t3 - t2, in ns `[I]`.
pub const PTM_TURNAROUND_NS: u64 = 8;

/// TLPs the host may have queued toward the modelled link (fast path) before its sends wait.
const HOST_TXQ: usize = 4;

/// A replacement for the host's sparse memory and MSI sink: the vfio-user bridge (`vfio.rs`) serves the endpoint's DMA from a
/// QEMU guest's memory and turns its MSI writes into interrupts.
pub trait HostBackend {
    /// Read guest memory (the endpoint's memory read).
    fn dma_read(&mut self, addr: u64, buf: &mut [u8]) -> Result<(), String>;
    /// Write guest memory (the endpoint's memory write).
    fn dma_write(&mut self, addr: u64, data: &[u8]) -> Result<(), String>;
    /// An endpoint 4-byte memory write of `data` to `addr`: `Some(result)` when it is an MSI (consumed), `None` otherwise.
    fn msi(&mut self, addr: u64, data: u32) -> Option<Result<(), String>>;
    /// An Assert_INTx (`assert`) or Deassert_INTx message from the endpoint for pin `pin` (0 = INTA).
    fn intx(&mut self, assert: bool, pin: u8) -> Result<(), String>;
}

thread_local! {
    static VFIO_SOCK: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Record `+PCIE4_VFIO_SOCK=<path>` for the `vfio_user` host program (a simulation is one thread).
pub fn set_vfio_sock(path: String) {
    VFIO_SOCK.with(|s| *s.borrow_mut() = Some(path));
}

thread_local! {
    static RETRAIN_TO: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Record `+PCIE4_RETRAIN_TO=<generation>` for the `retrain` host program.
pub fn set_retrain_to(g: u32) {
    RETRAIN_TO.with(|c| c.set(g));
}

thread_local! {
    static RETRAIN_SEQ: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// Record `+PCIE4_RETRAIN_SEQ=<g1>,<g2>,...` for the `retrain_seq` host program: the generations it changes the link to, in order.
pub fn set_retrain_seq(seq: Vec<u32>) {
    RETRAIN_SEQ.with(|c| *c.borrow_mut() = seq);
}

/// The generations the `retrain_seq` program changes the link through (empty: not set).
pub fn retrain_seq() -> Vec<u32> {
    RETRAIN_SEQ.with(|c| c.borrow().clone())
}

thread_local! {
    static QUIET_DISABLE: std::cell::Cell<(bool, bool)> = const { std::cell::Cell::new((false, false)) };
}

/// For the `quiet_status` program: set Hardware Autonomous Speed Disable (Link Control 2 bit 5) and/or Hardware Autonomous Width
/// Disable (Link Control bit 9) before the quiet period.
pub fn set_quiet_disable(speed: bool, width: bool) {
    QUIET_DISABLE.with(|c| c.set((speed, width)));
}

/// What [`set_quiet_disable`] recorded.
pub fn quiet_disable() -> (bool, bool) {
    QUIET_DISABLE.with(|c| c.get())
}

thread_local! {
    static CTO_CLK: std::cell::Cell<(u32, f64)> = const { std::cell::Cell::new((0, 0.0)) };
}

/// Record the user clock (kHz) and the engine clocks per user clock cycle for the `cto_fault` host program (`+PCIE4_CTO_CHECK`).
pub fn set_cto_clk(khz: u32, engine_per_user: f64) {
    CTO_CLK.with(|c| c.set((khz, engine_per_user)));
}

/// The user clock (kHz) and engine clocks per user cycle recorded by [`set_cto_clk`] (0 kHz: `+PCIE4_CTO_CHECK` not given).
pub fn cto_clk() -> (u32, f64) {
    CTO_CLK.with(|c| c.get())
}

/// The generation the `retrain` program changes the link to (0: not set).
pub fn retrain_to() -> u32 {
    RETRAIN_TO.with(|c| c.get())
}

/// The vfio-user socket path, if given.
pub fn vfio_sock() -> Option<String> {
    VFIO_SOCK.with(|s| s.borrow().clone())
}

/// The names `+PCIE4_HOST=` accepts.
pub fn names() -> &'static [&'static str] {
    crate::programs::NAMES
}

/// Bus/device/function of the root port (requester ID of the host's requests) and the endpoint (bus 1, device 0, fn 0).
pub const HOST_ID: u16 = 0x0000;
pub const EP_ID: u16 = 0x0100;

/// The MSI address the enumeration programs (and the host recognises).
pub const MSI_ADDR: u64 = 0xfee0_0000;
pub const MSI_DATA: u16 = 0x4000;
/// The MSI-X message the root complex programs into the endpoint's table, as the host kernel does for a vfio device: vector v
/// is address `MSIX_ADDR`, data `MSIX_DATA | v` (the bridge turns an endpoint write of it into the vfio-user MSI-X interrupt).
pub const MSIX_ADDR: u64 = 0xfee0_1000;
pub const MSIX_DATA: u32 = 0x6000;

#[derive(Clone, Debug)]
struct ReadAcc {
    /// Byte address of the request.
    addr: u64,
    len: usize,
    buf: Vec<u8>,
    got: usize,
    status: u8,
    done: bool,
}

/// Results of enumeration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Enumerated {
    pub vendor_id: u16,
    pub device_id: u16,
    /// Assigned base address and size of each BAR (0 = absent; the upper half of a 64-bit BAR is 0).
    pub bars: [(u64, u64); 6],
    pub bar_is_io: [bool; 6],
    pub msi_cap: Option<u32>,
    pub pcie_cap: Option<u32>,
    /// The MSI-X capability: (offset, table size in vectors, table BAR, table byte offset).
    pub msix: Option<(u32, u32, usize, u64)>,
    /// The BAR registers as the endpoint reported them before assignment (type and prefetch bits, for restoring).
    pub bar_flags: [u32; 6],
    /// Max payload and max read request size the host programmed (bytes).
    pub mps: usize,
    pub mrrs: usize,
    /// MSI vectors enabled.
    pub msi_vectors: u32,
}

/// One enabled SR-IOV virtual function as [`Host::sriov_enable`] leaves it: its function number and the address and size of its BARs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VfInfo {
    pub func: u16,
    pub bars: [(u64, u64); 6],
}

/// The root complex as a host program sees it.
pub struct Host {
    /// The root complex's engine (composed path); `None` on the fast path.
    e: Option<Engine>,
    port: Port,
    mail: Rc<RefCell<HostMail>>,
    pub name: String,
    mem: HashMap<u64, Box<[u8; 4096]>>,
    next_tag: u8,
    reads: HashMap<u8, ReadAcc>,
    cfg_cpl: HashMap<u8, Option<(u8, u32)>>,
    msis: VecDeque<(u64, u32)>,
    /// Assert_INTx (true) / Deassert_INTx (false) messages received and the pin (0 = INTA), when no backend takes them.
    pub intx_log: Vec<(bool, u8)>,
    /// The requester ID of each message of `intx_log` (the PF of a multi-function core: ARI function number in the low byte).
    pub intx_rid_log: Vec<u16>,
    pub checks: u64,
    pub errors: u64,
    /// Engine clocks a wait may take before it fails.
    pub timeout: u64,
    /// Max payload size the host programs (bytes, <= the endpoint's capability) and uses for its writes.
    pub mps: usize,
    /// Max read request size the host uses for its reads (and programs in the endpoint).
    pub mrrs: usize,
    /// Read completion boundary for completions to the endpoint's reads.
    pub rcb: usize,
    pub en: Enumerated,
    pub(crate) clocks: u64,
    /// Engine clocks one `tick` stands for (1 composed; the symbol clocks per `user_clk` on the fast path).
    step: u64,
    /// Endpoint requests served: (memory reads, memory writes, MSIs).
    pub served: (u64, u64, u64),
    /// Fault: the next this many endpoint memory reads are swallowed (no Completion is sent: a completer that never completes).
    pub drop_reads: u32,
    /// Address ranges `(first, last, kind)` the host answers endpoint reads of with an error instead of data: 0 = Unsupported Request, 1 = Completer Abort,
    /// 2 = a completion with data and the EP (poisoned) bit set (PG194 Table 55 tests).
    pub err_ranges: Vec<(u64, u64, u8)>,
    /// TLPs received from the endpoint plus TLPs sent in answer to them (a liveness counter for the vfio-user bridge).
    pub activity: u64,
    /// When set, endpoint DMA and MSIs go here instead of the sparse host memory.
    pub backend: Option<Rc<RefCell<dyn HostBackend>>>,
    /// `enumerate`/`restore` also program the endpoint's MSI-X table (the vfio-user bridge: the host kernel's job).
    pub msix_table: bool,
    /// The function configuration accesses address (0 = the endpoint engine's, over the link; 1.. = [`crate::multifn::MultiFn`]).
    pub cfg_fn: u16,
    /// Next free addresses of the enumeration: 32-bit memory, 64-bit memory, I/O (shared by every function enumerated).
    alloc: (u64, u64, u64),
    /// The previous PTM dialog's (t2, t3) at this root complex.
    ptm_prev: Option<(u64, u64)>,
}

fn dw0(fmt: u32, ty: u32, len_dw: usize) -> u32 {
    (fmt << 29) | (ty << 24) | (len_dw as u32 & 0x3ff)
}

/// Wire-order payload DWs of `bytes` (a multiple of 4 long).
fn to_dws(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks(4).map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]])).collect()
}

fn from_dws(dws: &[u32]) -> Vec<u8> {
    dws.iter().flat_map(|d| d.to_be_bytes()).collect()
}

/// First/last DW byte enables of `len` bytes at `addr` (`len` >= 1).
fn byte_enables(addr: u64, len: usize) -> (usize, u8, u8) {
    let start = addr & !3;
    let end = (addr + len as u64 + 3) & !3;
    let ndw = ((end - start) / 4) as usize;
    let fbe = (0xfu8 << (addr & 3)) & 0xf;
    let lpad = (end - (addr + len as u64)) as u8;
    let lbe = 0xfu8 >> lpad;
    if ndw == 1 { (1, fbe & lbe, 0) } else { (ndw, fbe, lbe) }
}

impl Host {
    fn log(&self, s: String) {
        self.mail.borrow_mut().log.push(s);
    }

    /// Print a line through the simulator's output.
    pub fn print(&self, s: &str) {
        self.log(s.to_string());
    }

    /// Record a check: `ok` false counts an error and prints `what`.
    pub fn check(&mut self, ok: bool, what: &str) -> bool {
        self.checks += 1;
        if !ok {
            self.errors += 1;
            self.log(format!("PCIE4: ***Error --- {}: {what}", self.name));
        }
        ok
    }

    /// Engine clocks since link-up.
    pub fn clocks(&self) -> u64 {
        self.clocks
    }

    /// Function-level resets of the endpoint completed so far (counted by the shell core).
    pub fn flr_count(&self) -> u64 {
        self.mail.borrow().flr_count
    }

    /// The vfio-user bridge the shell core bound at construction (the `vfio_user` program only).
    pub fn vfio_bridge(&self) -> Option<Rc<RefCell<crate::vfio::Bridge>>> {
        self.mail.borrow().vfio.clone()
    }

    /// Wait (at most [`Host::timeout`] engine clocks) for a function-level reset that completes after `n0` completed ones.
    pub async fn wait_flr(&mut self, n0: u64) -> Result<(), String> {
        self.wait_until("the function-level reset to complete (the application must pulse cfg_flr_done)", move |h| h.flr_count() > n0).await
    }

    /// Change the speed of the running link to generation `to` (1..=8): both engines run L0 -> Recovery -> L0 at the new rate
    /// (`ltssm_change_rate`, the `uc_dyn_rate` sequence; Recovery.Equalization at Gen3+), and this returns when both are back at
    /// L0. The link must be idle (nothing in flight). Composed path only.
    pub async fn change_rate(&mut self, to: u32) -> Result<(), String> {
        if self.e.is_none() {
            return Err("a speed change needs the composed path (the fast path has no LTSSM)".into());
        }
        if !(1..=8).contains(&to) {
            return Err(format!("speed change to generation {to}: not 1..8"));
        }
        let ts = crate::cfg::rate_ids(to).1;
        if let Some(e) = &self.e {
            let now = crate::cfg::gen_of_ts_rate(e.ltssm_x.obs.rate.get());
            if to < now && e.usrconf.allow_downshift == 0 {
                return Err(format!("speed change from generation {now} down to {to} needs +PCIE4_ALLOW_DOWNSHIFT=1 (CoreCfg::allow_downshift)"));
            }
        }
        let n0 = {
            let mut m = self.mail.borrow_mut();
            let n0 = (m.rate_changes, m.ep_rate_changes);
            m.rate_req = Some(ts);
            m.rate_to_ep = Some(ts);
            n0
        };
        self.wait_until("the speed change to complete", move |h| {
            let m = h.mail.borrow();
            m.rate_changes > n0.0 && m.ep_rate_changes > n0.1
        })
        .await
    }

    /// Change the speed of the running link through the PCI Express capability, as software does: write the Target Link Speed of
    /// Link Control 2 and then 1 to the Retrain Link bit of Link Control (two configuration writes to the endpoint). The endpoint's
    /// capability stands for the link's registers (the model's root complex has none): the core sees the Retrain Link bit and both
    /// engines run L0 -> Recovery -> L0 toward the target (capped at what both ends support; a target below the current speed
    /// retrains at the current speed unless `allow_downshift`). Returns when both are back at L0; Link Status then shows the new
    /// speed and the Link Bandwidth Management Status bit. The link must be idle. Composed path only.
    pub async fn retrain_via_config(&mut self, target: u32) -> Result<(), String> {
        if self.e.is_none() {
            return Err("a retrain through Link Control needs the composed path (the fast path has no LTSSM)".into());
        }
        if !(1..=8).contains(&target) {
            return Err(format!("retrain to generation {target}: not 1..8"));
        }
        let pc = self.en.pcie_cap.unwrap_or(crate::cfgspace::PCIE_CAP);
        let (link_ctl, link_ctl2) = (pc + 0x10, pc + 0x30);
        let lc2 = self.cfg_read(link_ctl2).await?;
        self.cfg_write(link_ctl2, lc2 & 0xffff & !0xf | target, 0x3).await?;
        let n0 = {
            let m = self.mail.borrow();
            (m.rate_changes, m.ep_rate_changes)
        };
        let lc = self.cfg_read(link_ctl).await?;
        // (the low half only: the byte enables keep the write-1-to-clear status bits out of it)
        self.cfg_write(link_ctl, lc & 0xffff | crate::cfgspace::LINKCTL_RETRAIN, 0x3).await?;
        self.wait_until("the retrain to complete", move |h| {
            let m = h.mail.borrow();
            m.rate_changes > n0.0 && m.ep_rate_changes > n0.1
        })
        .await
    }

    /// Change the width of the running link to at most `lanes` (L0 -> Recovery -> Configuration -> L0 on both engines;
    /// `CoreCfg::negotiate_width`). The link must be idle. Composed path only.
    pub async fn change_width(&mut self, lanes: u32) -> Result<(), String> {
        if self.e.is_none() {
            return Err("a width change needs the composed path (the fast path has no LTSSM)".into());
        }
        if self.e.as_ref().is_some_and(|e| e.usrconf.negotiate_width == 0) {
            return Err("a width change needs +PCIE4_NEGOTIATE_WIDTH=1 (CoreCfg::negotiate_width)".into());
        }
        let n0 = {
            let mut m = self.mail.borrow_mut();
            let n0 = (m.width_changes, m.ep_width_changes);
            m.width_req = Some(lanes as i32);
            m.width_to_ep = Some(lanes as i32);
            n0
        };
        self.wait_until("the width change to complete", move |h| {
            let m = h.mail.borrow();
            m.width_changes > n0.0 && m.ep_width_changes > n0.1
        })
        .await
    }

    fn alloc_tag(&mut self) -> u8 {
        // 5-bit tags (the endpoint may not enable extended tags), skipping any still pending
        for _ in 0..32 {
            let t = self.next_tag;
            self.next_tag = (self.next_tag + 1) % 32;
            if !self.reads.contains_key(&t) && !self.cfg_cpl.contains_key(&t) {
                return t;
            }
        }
        self.next_tag
    }

    /// One engine clock, then serve whatever the endpoint sent.
    pub async fn tick(&mut self) {
        match self.e.as_mut() {
            Some(e) => {
                let req = self.mail.borrow_mut().rate_req.take();
                if let Some(rate) = req {
                    // the symmetric half of the endpoint's `ltssm_change_rate` (L0 -> Recovery -> L0 at the new rate)
                    e.ltssm_change_rate(rate).await;
                    self.mail.borrow_mut().rate_changes += 1;
                }
                let wreq = self.mail.borrow_mut().width_req.take();
                if let Some(w) = wreq {
                    e.ltssm_change_width(w, false).await;
                    self.mail.borrow_mut().width_changes += 1;
                }
                e.send_idle(1).await
            }
            None => Tick::default().await,
        }
        self.clocks += self.step;
        if self.mail.borrow().rp.enabled {
            // a Root Port shell: nothing is served here; what the link delivered goes to the shell, what the shell queued goes onto the link
            let tx: Vec<(Vec<u32>, Vec<u32>)> = {
                let mut m = self.mail.borrow_mut();
                let rx: Vec<(Vec<u32>, Vec<u32>)> = m.rx.drain(..).map(|t| (t.hdr, t.payload)).collect();
                m.rp.rx.extend(rx);
                m.rp.tx.drain(..).collect()
            };
            for (h, p) in tx {
                self.send_tlp(&h, &p).await;
            }
            return;
        }
        let rx: Vec<TlTlp> = self.mail.borrow_mut().rx.drain(..).collect();
        let mut replies: Vec<(Vec<u32>, Vec<u32>)> = Vec::new();
        for t in rx {
            self.activity += 1;
            self.receive(t, &mut replies);
        }
        for (h, p) in replies {
            self.send_tlp(&h, &p).await;
            self.activity += 1;
        }
    }

    /// Send one TLP (header and payload DWs in wire order): through the engine, or onto the fast path's link.
    /// Send a TLP exactly as given (header DWs `h`, payload DWs `p`): the host programs that inject a defect (`tl_fault_*`).
    pub async fn send_raw_tlp(&mut self, h: &[u32], p: &[u32]) {
        self.send_tlp(h, p).await;
    }

    async fn send_tlp(&mut self, h: &[u32], p: &[u32]) {
        {
            let mut m = self.mail.borrow_mut();
            let now = m.clk.as_ref().map_or(0, |c| c.get());
            if let Some(t) = m.trace_tx.as_mut() {
                t.push((h.to_vec(), p.to_vec()));
            }
            if let Some(t) = m.trace_tx_clk.as_mut() {
                t.push(now);
            }
        }
        match self.e.as_mut() {
            Some(e) => {
                // (the shell core's quiescence check sees `sending`)
                self.mail.borrow_mut().sending = true;
                e.send_raw_tlp(h, p, false, false).await;
                self.mail.borrow_mut().sending = false;
            }
            None => {
                while self.mail.borrow().tx.len() >= HOST_TXQ {
                    Tick::default().await;
                    if self.port.stopped() {
                        return;
                    }
                }
                let t = TlTlp { hdr: h.to_vec(), payload: p.to_vec(), digest: None, status: PKT_STATUS_GOOD as i32 };
                self.mail.borrow_mut().tx.push_back(t);
            }
        }
    }

    /// A Root Port shell's host program: tunnel the application's TLPs onto the link and the link's TLPs to the application until the run ends.
    pub async fn rp_pump(&mut self) -> Result<(), String> {
        self.mail.borrow_mut().rp.enabled = true;
        loop {
            self.tick().await;
            if self.port.stopped() {
                return Ok(());
            }
        }
    }

    /// Idle `n` engine clocks (serving the endpoint meanwhile).
    /// Engine clocks per `user_clk` cycle: [`Host::idle`] takes engine clocks, so `idle(cycles * step())` idles `cycles` user clock cycles.
    pub fn step(&self) -> u64 {
        self.step
    }

    pub async fn idle(&mut self, n: u64) {
        for _ in 0..n.div_ceil(self.step) {
            self.tick().await;
        }
    }

    fn receive(&mut self, t: TlTlp, replies: &mut Vec<(Vec<u32>, Vec<u32>)>) {
        let f = tlp_fields(&t.hdr);
        {
            // (the endpoint's own completions of the host's configuration requests are a separate sequence: they interleave
            // with the application's TLPs in a timing-dependent order)
            let is_cfg = classify(f.fmt, f.type_) == Some(TlpClass::Completion) && self.cfg_cpl.contains_key(&(f.tag as u8));
            let mut m = self.mail.borrow_mut();
            let tr = if is_cfg { m.trace_rx_cfg.as_mut() } else { m.trace_rx.as_mut() };
            if let Some(tr) = tr {
                tr.push((t.hdr.clone(), t.payload.clone()));
            }
        }
        if t.status != PKT_STATUS_GOOD as i32 {
            self.check(false, &format!("received a TLP with status {:#x}: {:08x?}", t.status, t.hdr));
            return;
        }
        match classify(f.fmt, f.type_) {
            Some(TlpClass::Completion) => {
                let tag = f.tag as u8;
                let bytes = from_dws(&t.payload);
                if let Some(slot) = self.cfg_cpl.get_mut(&tag) {
                    let v = bytes.get(..4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
                    *slot = Some((f.cpl_status, v));
                    return;
                }
                let Some(acc) = self.reads.get_mut(&tag) else {
                    self.check(false, &format!("unexpected completion tag {tag:#x}: {:08x?}", t.hdr));
                    return;
                };
                if f.cpl_status != 0 {
                    acc.status = f.cpl_status;
                    acc.done = true;
                    return;
                }
                let remaining = if f.byte_count == 0 { 4096 } else { usize::from(f.byte_count) };
                let pos = acc.len.saturating_sub(remaining);
                let want_la = ((acc.addr + pos as u64) & 0x7f) as u8;
                let off = usize::from(f.lower_addr & 3);
                let n = remaining.min(bytes.len().saturating_sub(off));
                let (la_ok, len_ok) = (f.lower_addr == want_la, remaining <= acc.len && pos + n <= acc.len);
                let (addr, len) = (acc.addr, acc.len);
                if la_ok && len_ok {
                    acc.buf[pos..pos + n].copy_from_slice(&bytes[off..off + n]);
                    acc.got += n;
                    if n == remaining {
                        acc.done = true;
                    }
                } else {
                    acc.done = true;
                    acc.status = 0xff;
                }
                if !la_ok || !len_ok {
                    self.check(
                        false,
                        &format!(
                            "completion tag {tag:#x} for {len} bytes at {addr:#x}: lower address {:#x} (want {want_la:#x}), \
                             byte count {remaining}, {} payload bytes",
                            f.lower_addr,
                            bytes.len()
                        ),
                    );
                }
            }
            Some(TlpClass::Posted) if f.type_ == 0 => {
                // memory write from the endpoint: an MSI, or host memory
                let (ndw, fbe, lbe) = (t.payload.len(), f.first_be, if t.payload.len() == 1 { f.first_be } else { f.last_be });
                let bytes = from_dws(&t.payload);
                if let Some(be) = self.backend.clone() {
                    if ndw == 1 && fbe == 0xf {
                        let v = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                        let r = be.borrow_mut().msi(f.address, v);
                        if let Some(r) = r {
                            self.served.2 += 1;
                            if let Err(e) = r {
                                self.check(false, &format!("MSI {v:#x} to {:#x}: {e}", f.address));
                            }
                            return;
                        }
                    }
                    // contiguous runs of enabled bytes
                    let en = |i: usize| (if i < 4 { fbe } else if i >= 4 * (ndw - 1) { lbe } else { 0xf }) >> (i % 4) & 1 != 0;
                    let mut i = 0usize;
                    while i < 4 * ndw {
                        if !en(i) {
                            i += 1;
                            continue;
                        }
                        let j0 = i;
                        while i < 4 * ndw && en(i) {
                            i += 1;
                        }
                        let at = f.address + j0 as u64;
                        if let Err(e) = be.borrow_mut().dma_write(at, &bytes[j0..i]) {
                            self.check(false, &format!("endpoint write of {} bytes at {at:#x}: {e}", i - j0));
                        }
                    }
                    self.served.1 += 1;
                    return;
                }
                if f.address == MSI_ADDR || f.address == self.en_msi_addr() {
                    let v = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                    self.msis.push_back((f.address, v));
                    self.served.2 += 1;
                    return;
                }
                for (i, &b) in bytes.iter().enumerate().take(4 * ndw) {
                    let be = if i < 4 { fbe } else if i >= 4 * (ndw - 1) { lbe } else { 0xf };
                    if be >> (i % 4) & 1 != 0 {
                        self.mem_put(f.address + i as u64, b);
                    }
                }
                self.served.1 += 1;
            }
            Some(TlpClass::Posted) => {
                if let (Some(be), 0x20..=0x27) = (self.backend.clone(), f.msg_code) {
                    let r = be.borrow_mut().intx(f.msg_code < 0x24, f.msg_code & 3);
                    if let Err(e) = r {
                        self.check(false, &format!("INTx message {:#04x}: {e}", f.msg_code));
                    }
                } else if (0x20..=0x27).contains(&f.msg_code) {
                    self.intx_log.push((f.msg_code < 0x24, f.msg_code & 3));
                    self.intx_rid_log.push(f.requester_id);
                } else if f.msg_code == 0x52 && self.mail.borrow().ptm_cap {
                    // PTM Request: t2 = the master time now, t3 = t2 + the responder's turnaround; the response carries the timestamps of the PREVIOUS dialog (t2', t3' - t2') (6.21.3.2):
                    // the first dialog is answered without timing (a PTM Response)
                    let (t2, t3) = (self.mail.borrow().ptm_now_ns, self.mail.borrow().ptm_now_ns + PTM_TURNAROUND_NS);
                    let h = match self.ptm_prev.replace((t2, t3)) {
                        Some((p2, p3)) => (vec![0x7400_0001, u32::from(HOST_ID) << 16 | 0x53, (p2 >> 32) as u32, p2 as u32], vec![(p3 - p2) as u32]),
                        None => (vec![0x3400_0000, u32::from(HOST_ID) << 16 | 0x53, 0, 0], vec![]),
                    };
                    self.mail.borrow_mut().ptm_dialogs += 1;
                    replies.push(h);
                } else {
                    self.log(format!("PCIE4: {}: message code {:#04x} from the endpoint (ignored)", self.name, f.msg_code));
                }
            }
            Some(TlpClass::NonPosted) if f.type_ == 0 => {
                self.serve_read(&f, replies);
                self.served.0 += 1;
            }
            _ => {
                // anything else: Unsupported Request
                let h = vec![
                    dw0(0, 0b01010, 0),
                    u32::from(HOST_ID) << 16 | 1 << 13,
                    u32::from(f.requester_id) << 16 | u32::from(f.tag & 0xff) << 8,
                ];
                self.check(false, &format!("unsupported request from the endpoint: {:08x?}", t.hdr));
                replies.push((h, vec![]));
            }
        }
    }

    fn en_msi_addr(&self) -> u64 {
        MSI_ADDR
    }

    /// Answer an endpoint memory read from host memory: CplDs split at the RCB-aligned max-payload boundaries.
    fn serve_read(&mut self, f: &pcievhost::tl::TlpFields, replies: &mut Vec<(Vec<u32>, Vec<u32>)>) {
        if self.drop_reads > 0 {
            self.drop_reads -= 1;
            return;
        }
        if let Some(&(_, _, kind)) = self.err_ranges.iter().find(|r| f.address >= r.0 && f.address <= r.1) {
            let rid = u32::from(f.requester_id) << 16 | u32::from(f.tag & 0xff) << 8;
            if kind == 2 {
                let ndw = f.length_dw as usize;
                let bc = (4 * ndw) as u32 & 0xfff;
                let h = vec![dw0(2, 0b01010, ndw) | 1 << 14, u32::from(HOST_ID) << 16 | bc, rid | (f.address & 0x7f) as u32];
                replies.push((h, vec![0; ndw]));
            } else {
                let status = if kind == 0 { 1u32 } else { 4 };
                replies.push((vec![dw0(0, 0b01010, 0), u32::from(HOST_ID) << 16 | status << 13, rid], vec![]));
            }
            return;
        }
        let len_dw = f.length_dw as usize;
        let fbe = f.first_be;
        let lbe = if len_dw == 1 { fbe } else { f.last_be };
        let first = if fbe == 0 { 0 } else { fbe.trailing_zeros() as u64 };
        let last_hi = if lbe == 0 { 0 } else { 3 - u64::from(lbe.leading_zeros().saturating_sub(4)) };
        let start = f.address + first;
        let end = if len_dw == 1 && fbe == 0 { f.address + 1 } else { f.address + 4 * (len_dw as u64 - 1) + last_hi + 1 };
        let total = (end - start) as usize;
        let mut a = start;
        let chunk = self.mps.max(self.rcb);
        while a < end {
            let lim = ((a / chunk as u64) + 1) * chunk as u64;
            let b = lim.min(end);
            let remaining = (end - a) as usize;
            let dstart = a & !3;
            let dend = (b + 3) & !3;
            let mut bytes = vec![0u8; (dend - dstart) as usize];
            if let Some(be) = self.backend.clone() {
                let off = (a - dstart) as usize;
                let r = be.borrow_mut().dma_read(a, &mut bytes[off..off + (b - a) as usize]);
                if let Err(e) = r {
                    self.check(false, &format!("endpoint read of {} bytes at {a:#x}: {e}", b - a));
                    let h = vec![
                        dw0(0, 0b01010, 0),
                        u32::from(HOST_ID) << 16 | 1 << 13,
                        u32::from(f.requester_id) << 16 | u32::from(f.tag & 0xff) << 8,
                    ];
                    replies.push((h, vec![]));
                    return;
                }
            } else {
                for (i, x) in bytes.iter_mut().enumerate() {
                    *x = self.mem_get(dstart + i as u64);
                }
            }
            let ndw = bytes.len() / 4;
            let bc = if remaining == 4096 { 0 } else { remaining as u32 };
            let h = vec![
                dw0(2, 0b01010, ndw),
                u32::from(HOST_ID) << 16 | (bc & 0xfff),
                u32::from(f.requester_id) << 16 | u32::from(f.tag & 0xff) << 8 | (a & 0x7f) as u32,
            ];
            replies.push((h, to_dws(&bytes)));
            a = b;
        }
        let _ = total;
    }

    fn mem_put(&mut self, a: u64, v: u8) {
        self.mem.entry(a >> 12).or_insert_with(|| Box::new([0u8; 4096]))[(a & 0xfff) as usize] = v;
    }

    fn mem_get(&self, a: u64) -> u8 {
        self.mem.get(&(a >> 12)).map_or(0, |p| p[(a & 0xfff) as usize])
    }

    /// Host memory (what the endpoint's DMA reads and writes): write `data` at `addr`.
    pub fn host_mem_write(&mut self, addr: u64, data: &[u8]) {
        for (i, &b) in data.iter().enumerate() {
            self.mem_put(addr + i as u64, b);
        }
    }

    /// Host memory: read `len` bytes at `addr` (never-written bytes read 0).
    pub fn host_mem_read(&self, addr: u64, len: usize) -> Vec<u8> {
        (0..len).map(|i| self.mem_get(addr + i as u64)).collect()
    }

    /// Tick until `done` holds, at most [`Host::timeout`] engine clocks (an error naming `what` otherwise).
    pub async fn wait_until(&mut self, what: &str, done: impl Fn(&Host) -> bool) -> Result<(), String> {
        let t0 = self.clocks;
        while !done(self) {
            if self.clocks - t0 > self.timeout {
                return Err(format!("timeout after {} engine clocks waiting for {what}", self.timeout));
            }
            self.tick().await;
        }
        Ok(())
    }

    // ------------------------------------------------------------------ configuration

    async fn cfg_access(&mut self, reg: u32, mut write: Option<(u32, u8)>) -> Result<u32, String> {
        if self.cfg_fn != 0 && self.mail.borrow().multi.is_none() {
            return Err(format!("configuration access to function {}: the core has one function", self.cfg_fn));
        }
        // the configuration intercept interface: the shell shows the request to the application first; the application may delay it and may
        // replace the data of a write (here) or of a read's completion (below)
        let mut cii_read_override = None;
        if self.mail.borrow().cii.enabled {
            let r = crate::cii::CiiReq { id: 0, func: self.cfg_fn, reg: reg & 0xffc, write: write.is_some(), data: write.map_or(0, |w| w.0), be: write.map_or(0xf, |w| w.1) & 0xf };
            let id = self.mail.borrow_mut().cii.post(r);
            self.wait_until("the configuration intercept interface to release the request", move |h| h.mail.borrow().cii.is_answered(id)).await?;
            let over = self.mail.borrow_mut().cii.result(id).flatten();
            match (&mut write, over) {
                (Some(w), Some(o)) => w.0 = o,
                (None, Some(o)) => cii_read_override = Some(o),
                _ => {}
            }
        }
        let tag = self.alloc_tag();
        self.cfg_cpl.insert(tag, None);
        let (fmt, be, payload) = match write {
            Some((v, be)) => (2, be, vec![u32::from_be_bytes(v.to_le_bytes())]),
            None => (0, 0xf, vec![]),
        };
        // a function other than 0 (multi-function core, ARI: the completer ID's low byte is the function number): the pcievhost
        // endpoint engine of the composed path answers every Type 0 request from function 0's configuration space and cannot be
        // changed, so there the request goes out as a Type 1 configuration TLP, which the engine passes to the core ([I]: a Type 1
        // request to an endpoint is not what a root complex sends; the core serves it from `MultiFn`). On the fast path it is the
        // Type 0 request of the ARI function.
        // A function offset of 256 or more is a VF on a further bus number: "A Device receiving a Type 1 Configuration Request targeting an Enabled VF
        // not located on the captured Bus Number must process the Request normally" (PCIe Base 6.0 9.2.1.2), so it is a Type 1 request on both paths.
        let ty = if self.cfg_fn != 0 && (self.e.is_some() || self.cfg_fn >= 256) { 0b00101 } else { 0b00100 };
        let h = vec![
            dw0(fmt, ty, 1),
            u32::from(HOST_ID) << 16 | u32::from(tag) << 8 | u32::from(be & 0xf),
            u32::from(EP_ID.wrapping_add(self.cfg_fn)) << 16 | (reg & 0xffc),
        ];
        self.send_tlp(&h, &payload).await;
        let what = format!("the completion of a configuration {} at {reg:#x}", if write.is_some() { "write" } else { "read" });
        let r = self.wait_until(&what, |h| h.cfg_cpl.get(&tag).is_some_and(Option::is_some)).await;
        let got = self.cfg_cpl.remove(&tag).flatten();
        r?;
        let (status, v) = got.unwrap_or((0xff, 0));
        if status != 0 {
            return Err(format!("{what}: completion status {status}"));
        }
        Ok(cii_read_override.unwrap_or(v))
    }

    /// Type-0 configuration read of the DW at byte offset `reg`.
    pub async fn cfg_read(&mut self, reg: u32) -> Result<u32, String> {
        self.cfg_access(reg, None).await
    }

    /// Type-0 configuration reads of the DWs at `regs`, up to 16 requests outstanding (the endpoint's engine services them
    /// itself and answers by tag).
    pub async fn cfg_read_many(&mut self, regs: &[u32]) -> Result<Vec<u32>, String> {
        if self.cfg_fn != 0 || self.mail.borrow().cii.enabled {
            let mut out = Vec::with_capacity(regs.len());
            for &r in regs {
                out.push(self.cfg_read(r).await?);
            }
            return Ok(out);
        }
        let mut out = Vec::with_capacity(regs.len());
        for chunk in regs.chunks(16) {
            let mut tags = Vec::with_capacity(chunk.len());
            for &reg in chunk {
                let tag = self.alloc_tag();
                self.cfg_cpl.insert(tag, None);
                let h = vec![
                    dw0(0, 0b00100, 1),
                    u32::from(HOST_ID) << 16 | u32::from(tag) << 8 | 0xf,
                    u32::from(EP_ID) << 16 | (reg & 0xffc),
                ];
                self.send_tlp(&h, &[]).await;
                tags.push(tag);
            }
            let last = *tags.last().expect("chunk");
            // (completions may arrive in any order: wait for every tag)
            let t = tags.clone();
            let r = self
                .wait_until("configuration read completions", move |h| t.iter().all(|x| h.cfg_cpl.get(x).is_some_and(Option::is_some)))
                .await;
            let _ = last;
            for (k, tag) in tags.iter().enumerate() {
                let got = self.cfg_cpl.remove(tag).flatten();
                if r.is_ok() {
                    let (status, v) = got.unwrap_or((0xff, 0));
                    if status != 0 {
                        return Err(format!("configuration read at {:#x}: completion status {status}", chunk[k]));
                    }
                    out.push(v);
                }
            }
            r?;
        }
        Ok(out)
    }

    /// Type-0 configuration write of the DW at byte offset `reg` with byte enables `be`.
    pub async fn cfg_write(&mut self, reg: u32, v: u32, be: u8) -> Result<(), String> {
        self.cfg_access(reg, Some((v, be))).await.map(|_| ())
    }

    /// Enumerate the endpoint: identify it, size and assign every BAR (32-bit memory from 0x8000_0000, 64-bit memory from
    /// 0x1_0000_0000, I/O from 0x1000), program max payload (min of `mps` and the capability) and max read request (`mrrs`,
    /// capped at the max payload so one completion per read is legal), the MSI address/data with every capable vector
    /// enabled, then memory space, I/O space (if any I/O BAR) and bus master.
    pub async fn enumerate(&mut self) -> Result<Enumerated, String> {
        self.cfg_fn = 0;
        // function 0 starts the address allocation over (as it always did); `enumerate_fn` / `sriov_enable` continue after it
        self.alloc = (0x8000_0000, 0x1_0000_0000, 0x1000);
        self.enumerate_inner().await
    }

    /// `TotalVFs` of every PF slot of a multi-function core (all 0 for a single-function core).
    pub fn vf_counts(&self) -> [u16; 8] {
        self.mail.borrow().multi.as_ref().map_or([0; 8], |m| m.borrow().multi().vf_counts())
    }

    /// Physical functions of the core (1 for a single-function core).
    pub fn pf_count(&self) -> u8 {
        self.mail.borrow().multi.as_ref().map_or(1, |m| m.borrow().multi().pfs)
    }

    /// [`Self::enumerate`] for function `f` of a multi-function core (PF 1..): the same sequence on that function's configuration
    /// space, BARs allocated after the ones enumerated before; the `en` of function 0 is left as it was.
    pub async fn enumerate_fn(&mut self, f: u16) -> Result<Enumerated, String> {
        if f == 0 {
            return self.enumerate().await;
        }
        let saved = self.en.clone();
        self.cfg_fn = f;
        let r = self.enumerate_inner().await;
        self.cfg_fn = 0;
        self.en = saved;
        r
    }

    /// Enable `n` VFs of PF `pf` (a multi-function core with SR-IOV): size and place the VF BARs after the addresses handed out so
    /// far, write NumVFs, VF Enable and VF Memory Space Enable, then enable bus mastering and MSI-X in each VF. Returns the VFs.
    pub async fn sriov_enable(&mut self, pf: u8, n: u16) -> Result<Vec<VfInfo>, String> {
        self.sriov_enable_with(pf, n, &|_| true).await
    }

    /// [`Self::sriov_enable`] with the per-VF bring-up (bus master, MSI-X enable: three configuration round trips each) only for the VFs
    /// `bring_up` accepts (by index within the PF); the others are enabled by the PF's VF Enable alone (2048 VFs: a driver brings up the ones it uses).
    pub async fn sriov_enable_with(&mut self, pf: u8, n: u16, bring_up: &dyn Fn(usize) -> bool) -> Result<Vec<VfInfo>, String> {
        let multi = self.mail.borrow().multi.clone().ok_or("sriov_enable: the core has one function")?;
        let mc = multi.borrow().multi().clone();
        let saved = self.cfg_fn;
        self.cfg_fn = u16::from(pf);
        let r = self.sriov_enable_inner(pf, n, &mc, bring_up).await;
        self.cfg_fn = saved;
        r
    }

    async fn sriov_enable_inner(&mut self, pf: u8, n: u16, mc: &crate::cfg::MultiCfg, bring_up: &dyn Fn(usize) -> bool) -> Result<Vec<VfInfo>, String> {
        let (mut off, mut sr, mut guard) = (0x100u32, None, 0);
        while off != 0 && guard < 16 {
            let h = self.cfg_read(off).await?;
            if h & 0xffff == 0x0010 {
                sr = Some(off);
                break;
            }
            off = (h >> 20) & 0xffc;
            guard += 1;
        }
        let sr = sr.ok_or_else(|| format!("PF{pf} has no SR-IOV capability"))?;
        let total = u64::from(self.cfg_read(sr + 0x0c).await? >> 16);
        if u64::from(n) > total {
            return Err(format!("PF{pf}: {n} VFs asked, TotalVFs is {total}"));
        }
        let (mut m32, mut m64, io) = self.alloc;
        let mut bars = [(0u64, 0u64); 6];
        let mut i = 0usize;
        while i < 6 {
            let reg = sr + 0x24 + 4 * i as u32;
            let orig = self.cfg_read(reg).await?;
            self.cfg_write(reg, 0xffff_ffff, 0xf).await?;
            let v = self.cfg_read(reg).await?;
            if v == 0 {
                i += 1;
                continue;
            }
            if (orig >> 1) & 3 == 2 {
                self.cfg_write(reg + 4, 0xffff_ffff, 0xf).await?;
                let hi = self.cfg_read(reg + 4).await?;
                let size = (!((u64::from(hi) << 32) | u64::from(v & !0xf))).wrapping_add(1);
                let region = (size * total).next_power_of_two();
                let base = m64.div_ceil(region) * region;
                m64 = base + region;
                self.cfg_write(reg, base as u32 | (orig & 0xf), 0xf).await?;
                self.cfg_write(reg + 4, (base >> 32) as u32, 0xf).await?;
                bars[i] = (base, size);
                i += 2;
            } else {
                let size = u64::from(!(v & !0xf)).wrapping_add(1) & 0xffff_ffff;
                let region = (size * total).next_power_of_two();
                let base = m32.div_ceil(region) * region;
                m32 = base + region;
                self.cfg_write(reg, base as u32 | (orig & 0xf), 0xf).await?;
                bars[i] = (base, size);
                i += 1;
            }
        }
        self.alloc = (m32, m64, io);
        self.cfg_write(sr + 0x10, u32::from(n), 0x3).await?;
        self.cfg_write(sr + 0x20, 1, 0xf).await?;
        // VFs beyond function offset 255 sit on further bus numbers: software sets ARI Capable Hierarchy (bit 4, in the lowest-numbered PF) before
        // it enables them (PCIe Base 6.0 9.2.1.2); it may only be changed while VF Enable is clear in every PF
        let mut ctl = 1 | 1 << 3; // VF Enable, VF Memory Space Enable
        if mc.functions() > 256 {
            if pf == 0 {
                ctl |= 1 << 4;
            } else {
                let saved = self.cfg_fn;
                self.cfg_fn = 0;
                let c0 = self.cfg_read(sr + 0x08).await?;
                if c0 & 1 << 4 == 0 {
                    self.cfg_write(sr + 0x08, (c0 | 1 << 4) & 0xffff, 0x3).await?;
                }
                self.cfg_fn = saved;
            }
        }
        self.cfg_write(sr + 0x08, ctl, 0x3).await?;
        // the VFs appear once the core has seen the capability (it mirrors PF0's words every clock)
        let last = mc.vf_func(usize::from(pf), usize::from(n).saturating_sub(1));
        self.wait_until("the VFs to appear", move |h| h.mail.borrow().multi.as_ref().is_some_and(|m| m.borrow().exists(last))).await?;
        let mut out = Vec::new();
        for k in 0..usize::from(n) {
            let func = mc.vf_func(usize::from(pf), k) as u16;
            if bring_up(k) {
                self.cfg_fn = func;
                self.cfg_write(0x04, 0x4, 0x3).await?; // bus master (memory space follows the PF's VF MSE)
                let ctl = self.cfg_read(crate::cfgspace::MSIX_CAP).await? >> 16;
                self.cfg_write(crate::cfgspace::MSIX_CAP, (ctl | 0x8000) << 16, 0xc).await?;
            }
            let mut vb = bars;
            for b in vb.iter_mut().filter(|b| b.1 != 0) {
                b.0 += k as u64 * b.1;
            }
            out.push(VfInfo { func, bars: vb });
            self.cfg_fn = u16::from(pf);
        }
        Ok(out)
    }

    async fn enumerate_inner(&mut self) -> Result<Enumerated, String> {
        let mut en = Enumerated::default();
        let id = self.cfg_read(0).await?;
        en.vendor_id = id as u16;
        en.device_id = (id >> 16) as u16;
        if en.vendor_id == 0xffff || en.vendor_id == 0 {
            return Err(format!("no endpoint: vendor/device {id:#010x}"));
        }
        let (mut m32, mut m64, mut io) = self.alloc;
        let mut i = 0usize;
        while i < 6 {
            let reg = 0x10 + 4 * i as u32;
            let orig = self.cfg_read(reg).await?;
            en.bar_flags[i] = orig;
            self.cfg_write(reg, 0xffff_ffff, 0xf).await?;
            let v = self.cfg_read(reg).await?;
            if v == 0 {
                i += 1;
                continue;
            }
            if orig & 1 != 0 {
                let size = u64::from(!(v & !0x3)).wrapping_add(1) & 0xffff_ffff;
                let base = io.div_ceil(size) * size;
                io = base + size;
                self.cfg_write(reg, base as u32 | 1, 0xf).await?;
                en.bars[i] = (base, size);
                en.bar_is_io[i] = true;
                i += 1;
            } else if (orig >> 1) & 3 == 2 {
                self.cfg_write(reg + 4, 0xffff_ffff, 0xf).await?;
                let hi = self.cfg_read(reg + 4).await?;
                let mask = (u64::from(hi) << 32) | u64::from(v & !0xf);
                let size = (!mask).wrapping_add(1);
                let base = m64.div_ceil(size) * size;
                m64 = base + size;
                self.cfg_write(reg, base as u32 | (orig & 0xf), 0xf).await?;
                self.cfg_write(reg + 4, (base >> 32) as u32, 0xf).await?;
                en.bars[i] = (base, size);
                i += 2;
            } else {
                let size = u64::from(!(v & !0xf)).wrapping_add(1) & 0xffff_ffff;
                let base = m32.div_ceil(size) * size;
                m32 = base + size;
                self.cfg_write(reg, base as u32 | (orig & 0xf), 0xf).await?;
                en.bars[i] = (base, size);
                i += 1;
            }
        }
        self.alloc = (m32, m64, io);
        // capability list
        let mut ptr = self.cfg_read(0x34).await? & 0xfc;
        let mut guard = 0;
        while ptr != 0 && guard < 48 {
            let cap = self.cfg_read(ptr).await?;
            match cap & 0xff {
                0x05 => en.msi_cap = Some(ptr),
                0x10 => en.pcie_cap = Some(ptr),
                0x11 => {
                    let ctl = cap >> 16;
                    let tbl = self.cfg_read(ptr + 4).await?;
                    let bir = (tbl & 7) as usize;
                    en.msix = Some((ptr, (ctl & 0x7ff) + 1, bir, u64::from(tbl & !7)));
                }
                _ => {}
            }
            ptr = (cap >> 8) & 0xfc;
            guard += 1;
        }
        self.en = en;
        self.program().await?;
        let en = self.en.clone();
        let mut s = format!(
            "PCIE4: {}: enumerated {:04x}:{:04x}, MPS {} MRRS {}",
            self.name, en.vendor_id, en.device_id, en.mps, en.mrrs
        );
        for (k, (b, sz)) in en.bars.iter().enumerate() {
            if *sz != 0 {
                s.push_str(&format!(", BAR{k} {b:#x}/{sz:#x}{}", if en.bar_is_io[k] { " io" } else { "" }));
            }
        }
        if en.msi_cap.is_some() {
            s.push_str(&format!(", MSI x{}", en.msi_vectors));
        }
        self.log(s);
        self.en = en.clone();
        Ok(en)
    }

    /// Program what the host owns after the BARs are assigned: max payload, max read request and extended tags in Device
    /// Control, the MSI address/data with every capable vector enabled, memory space, I/O space (if any I/O BAR) and bus master
    /// (and, with `msix_table`, the MSI-X table of the endpoint with the host-kernel messages of [`MSIX_ADDR`]).
    async fn program(&mut self) -> Result<(), String> {
        if let Some(pc) = self.en.pcie_cap {
            let devcap = self.cfg_read(pc + 4).await?;
            let mps_code = (devcap & 7).min(match self.mps {
                0..=128 => 0,
                129..=256 => 1,
                257..=512 => 2,
                _ => 3,
            });
            let mps = 128usize << mps_code;
            let mrrs = self.mrrs.min(mps).max(128);
            let mrrs_code = mrrs.trailing_zeros() - 7;
            let ctl = self.cfg_read(pc + 8).await? & 0xffff;
            let ext = if devcap >> 5 & 1 != 0 { 1 << 8 } else { 0 };
            let ctl = (ctl & !(0x7 << 5) & !(0x7 << 12) & !(1 << 8) & !(1 << 15)) | mps_code << 5 | mrrs_code << 12 | ext;
            self.cfg_write(pc + 8, ctl, 0x3).await?;
            self.mps = mps;
            self.mrrs = mrrs;
            self.en.mps = mps;
            self.en.mrrs = mrrs;
        } else {
            self.en.mps = 128;
            self.en.mrrs = 128;
            self.mps = 128;
            self.mrrs = 128;
        }
        if let Some(mc) = self.en.msi_cap {
            let ctl = self.cfg_read(mc).await? >> 16;
            let mmc = (ctl >> 1) & 7;
            let is64 = ctl >> 7 & 1 != 0;
            self.cfg_write(mc + 4, MSI_ADDR as u32, 0xf).await?;
            let data_reg = if is64 {
                self.cfg_write(mc + 8, (MSI_ADDR >> 32) as u32, 0xf).await?;
                mc + 12
            } else {
                mc + 8
            };
            self.cfg_write(data_reg, u32::from(MSI_DATA), 0x3).await?;
            self.cfg_write(mc, ((mmc << 4) | 1) << 16, 0x4).await?;
            self.en.msi_vectors = 1 << mmc;
        }
        let io_en = u32::from(self.en.bar_is_io.iter().any(|&b| b));
        self.cfg_write(0x04, io_en | 0x2 | 0x4, 0x3).await?;
        let cmd = self.cfg_read(0x04).await?;
        self.check(cmd & 6 == 6, &format!("memory space + bus master enabled (command {cmd:#06x})"));
        // PTM: software enables the Requester through the PTM Control register of the extended capability (found by walking the list from 0x100; only when the core has one)
        if self.mail.borrow().ptm_cap && self.cfg_fn == 0 {
            let (mut off, mut guard) = (0x100u32, 0);
            while off != 0 && guard < 16 {
                let h = self.cfg_read(off).await?;
                if h & 0xffff == 0x001f {
                    self.cfg_write(off + 8, 1 | 4 << 8, 0x3).await?; // PTM Enable, Effective Granularity 4 ns
                    break;
                }
                off = (h >> 20) & 0xffc;
                guard += 1;
            }
        }
        if self.msix_table
            && let Some((_, n, bir, off)) = self.en.msix
        {
            let (base, size) = self.en.bars[bir];
            if size == 0 || off + 16 * u64::from(n) > size {
                return Err(format!("MSI-X table of {n} vectors at BAR{bir}+{off:#x} is outside the BAR"));
            }
            let mut tbl = Vec::with_capacity(16 * n as usize);
            for v in 0..n {
                for dw in [MSIX_ADDR as u32, (MSIX_ADDR >> 32) as u32, MSIX_DATA | v, 0] {
                    tbl.extend_from_slice(&dw.to_le_bytes());
                }
            }
            self.mem_write(base + off, &tbl).await?;
            // (a read after the writes: both go the same way, so they have reached the application before the command
            // register is cleared again)
            self.mem_read(base + off, 4).await?;
        }
        Ok(())
    }

    /// Restore what [`Host::enumerate`] did after the endpoint's configuration space went back to its reset values (a
    /// function-level reset): the BAR registers at the same addresses, then [`Host::program`].
    pub async fn restore(&mut self) -> Result<(), String> {
        let en = self.en.clone();
        let mut i = 0usize;
        while i < 6 {
            let (base, size) = en.bars[i];
            let reg = 0x10 + 4 * i as u32;
            if size == 0 {
                i += 1;
            } else if en.bar_is_io[i] {
                self.cfg_write(reg, base as u32 | 1, 0xf).await?;
                i += 1;
            } else if (en.bar_flags[i] >> 1) & 3 == 2 {
                self.cfg_write(reg, base as u32 | (en.bar_flags[i] & 0xf), 0xf).await?;
                self.cfg_write(reg + 4, (base >> 32) as u32, 0xf).await?;
                i += 2;
            } else {
                self.cfg_write(reg, base as u32 | (en.bar_flags[i] & 0xf), 0xf).await?;
                i += 1;
            }
        }
        self.program().await
    }

    // ------------------------------------------------------------------ memory

    /// Memory write of `data` at `addr` (any length/alignment), split at the max payload size and at 4 KB boundaries.
    pub async fn mem_write(&mut self, addr: u64, data: &[u8]) -> Result<(), String> {
        let mut off = 0usize;
        while off < data.len() {
            let a = addr + off as u64;
            let lim = ((a / self.mps as u64) + 1) * self.mps as u64;
            let lim = lim.min(((a >> 12) + 1) << 12);
            let n = ((lim - a) as usize).min(data.len() - off);
            let (ndw, fbe, lbe) = byte_enables(a, n);
            let mut bytes = vec![0u8; 4 * ndw];
            bytes[(a & 3) as usize..(a & 3) as usize + n].copy_from_slice(&data[off..off + n]);
            let tag = 0u32;
            let dw1 = u32::from(HOST_ID) << 16 | tag << 8 | u32::from(lbe) << 4 | u32::from(fbe);
            let h = if a + 4 * ndw as u64 > 1 << 32 {
                vec![dw0(3, 0, ndw), dw1, (a >> 32) as u32, a as u32 & !3]
            } else {
                vec![dw0(2, 0, ndw), dw1, a as u32 & !3]
            };
            self.send_tlp(&h, &to_dws(&bytes)).await;
            off += n;
        }
        Ok(())
    }

    /// Memory read of `len` bytes at `addr` (any length/alignment), split at the max read request size and at 4 KB
    /// boundaries, up to 8 requests outstanding, completions reassembled by tag.
    pub async fn mem_read(&mut self, addr: u64, len: usize) -> Result<Vec<u8>, String> {
        let mut out = vec![0u8; len];
        let mut pending: Vec<(u8, usize)> = Vec::new();
        let mut off = 0usize;
        while off < len || !pending.is_empty() {
            while off < len && pending.len() < 8 {
                let a = addr + off as u64;
                let lim = ((a / self.mrrs as u64) + 1) * self.mrrs as u64;
                let lim = lim.min(((a >> 12) + 1) << 12);
                let n = ((lim - a) as usize).min(len - off);
                let (ndw, fbe, lbe) = byte_enables(a, n);
                let tag = self.alloc_tag();
                self.reads.insert(tag, ReadAcc { addr: a, len: n, buf: vec![0; n], got: 0, status: 0, done: false });
                let dw1 = u32::from(HOST_ID) << 16 | u32::from(tag) << 8 | u32::from(lbe) << 4 | u32::from(fbe);
                let h = if a + 4 * ndw as u64 > 1 << 32 {
                    vec![dw0(1, 0, ndw), dw1, (a >> 32) as u32, a as u32 & !3]
                } else {
                    vec![dw0(0, 0, ndw), dw1, a as u32 & !3]
                };
                self.send_tlp(&h, &[]).await;
                pending.push((tag, off));
                off += n;
            }
            let (tag, at) = pending[0];
            let r = self.wait_until(&format!("read completion tag {tag:#x}"), |h| h.reads.get(&tag).is_some_and(|a| a.done)).await;
            if let Err(e) = r {
                for (t, _) in &pending {
                    self.reads.remove(t);
                }
                return Err(e);
            }
            let acc = self.reads.remove(&tag).expect("pending read");
            pending.remove(0);
            if acc.status != 0 {
                for (t, _) in &pending {
                    self.reads.remove(t);
                }
                return Err(format!("read of {} bytes at {:#x}: completion status {:#x}", acc.len, acc.addr, acc.status));
            }
            out[at..at + acc.len].copy_from_slice(&acc.buf);
        }
        Ok(out)
    }

    /// Wait for MSI vector `vector` (the data the enumeration programmed | vector), at most `timeout` engine clocks.
    pub async fn wait_msi(&mut self, vector: u32, timeout: u64) -> Result<(), String> {
        let want = u32::from(MSI_DATA) | vector;
        let t0 = self.clocks;
        loop {
            if let Some(i) = self.msis.iter().position(|&(_, d)| d == want) {
                self.msis.remove(i);
                return Ok(());
            }
            if self.clocks - t0 > timeout {
                return Err(format!("no MSI vector {vector} within {timeout} engine clocks (seen: {:x?})", self.msis));
            }
            self.tick().await;
        }
    }

    /// MSIs received and not yet waited for (address, data).
    pub fn pending_msis(&self) -> Vec<(u64, u32)> {
        self.msis.iter().copied().collect()
    }

    /// End the run with the scoreboard line.
    fn finish(&mut self) {
        let pass = self.errors == 0 && self.checks > 0;
        let line = if pass {
            format!("PCIE4: PASS ({}: {} checks)", self.name, self.checks)
        } else {
            format!("PCIE4: FAIL ({}: {} error(s), {} checks)", self.name, self.errors.max(u64::from(!pass)), self.checks)
        };
        let mut digest = 0xcbf2_9ce4_8422_2325u64;
        let mut pages: Vec<_> = self.mem.iter().collect();
        pages.sort_by_key(|p| *p.0);
        for (k, pg) in pages {
            for b in k.to_le_bytes().iter().chain(pg.iter()) {
                digest = (digest ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        let mut m = self.mail.borrow_mut();
        m.log.push(line);
        if m.trace_tx.is_some() {
            m.mem_digest = Some(digest);
        }
        m.done = Some(pass);
    }
}

/// The host program of node 0: bring the link up, run program `name`, report.
pub async fn host_main(port: Port, mail: Rc<RefCell<HostMail>>, name: String, cfg: crate::cfg::CoreCfg) {
    let (link_width, speed, settled) = (cfg.rc_width(), cfg.rc_gen(), cfg.negotiated_gen());
    let mut e = Engine::new(port.clone());
    mail.borrow_mut().obs = Some(e.ltssm_x.obs.clone());
    e.initialise_pcie(Some(Box::new(|_, _| {})));
    let m = mail.clone();
    e.register_tl_callback(Box::new(move |t: TlTlp| m.borrow_mut().rx.push_back(t)));
    port.vwrite(addr::LINK_STATE, 0, false).await;
    let irq = Rc::new(Cell::new(0u32));
    let i2 = irq.clone();
    port.register_irq(Box::new(move |v| i2.set(i2.get() | (v & 4))));
    e.pcie_seed(0);
    e.configure_pcie(CONFIG_TL_PASSTHROUGH, 1);
    crate::ep::apply_link_opts(&mut e, &cfg, false);
    loop {
        e.send_os(IDL as i32).await;
        if irq.get() != 0 {
            break;
        }
    }
    crate::ep::train_link(&mut e, link_width, speed, settled, true).await;
    e.init_fc().await;
    mail.borrow_mut().link_up = true;
    run_program(Some(e), port, mail, name, 1).await;
}

/// The host program on the fast path: wait for the core's link-up, then run program `name`. `step` is the number of engine
/// clocks one `user_clk` stands for (the engine-clock timeouts of the host API keep their meaning).
pub async fn host_main_fast(port: Port, mail: Rc<RefCell<HostMail>>, name: String, step: u64) {
    while !mail.borrow().link_up {
        Tick::default().await;
        if port.stopped() {
            return;
        }
    }
    run_program(None, port, mail, name, step.max(1)).await;
}

async fn run_program(e: Option<Engine>, port: Port, mail: Rc<RefCell<HostMail>>, name: String, step: u64) {
    let mut h = Host {
        e,
        port: port.clone(),
        mail: mail.clone(),
        name: name.clone(),
        mem: HashMap::new(),
        next_tag: 0,
        reads: HashMap::new(),
        cfg_cpl: HashMap::new(),
        msis: VecDeque::new(),
        intx_log: Vec::new(),
        intx_rid_log: Vec::new(),
        checks: 0,
        errors: 0,
        timeout: 200_000,
        mps: 256,
        mrrs: 256,
        rcb: 64,
        en: Enumerated::default(),
        clocks: 0,
        step,
        served: (0, 0, 0),
        drop_reads: 0,
        err_ranges: Vec::new(),
        activity: 0,
        backend: None,
        msix_table: false,
        cfg_fn: 0,
        ptm_prev: None,
        alloc: (0x8000_0000, 0x1_0000_0000, 0x1000),
    };
    // a short settle so the endpoint's first UpdateFCs are in
    h.idle(64).await;
    let r = crate::programs::run(&name, &mut h).await;
    if let Err(msg) = r {
        h.errors += 1;
        h.log(format!("PCIE4: ***Error --- {name}: {msg}"));
    }
    h.finish();
    loop {
        h.tick().await;
        if h.port.stopped() {
            return;
        }
    }
}
