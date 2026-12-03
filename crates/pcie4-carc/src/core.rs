// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The shell core, independent of any simulator: one [`Core::tick`] per `user_clk` rising edge, the sampled inputs in and
//! the outputs for the next cycle out (the clocked-foreign contract: outputs apply like nonblocking assignments, so a
//! handshake at this edge is the input sampled now AND the value driven by the previous tick).
//!
//! Inside (TL2, composed path): node 0 the root complex running the host program, node 1 the endpoint in pass-through +
//! FC-by-consumption mode, their lanes exchanged here each symbol clock exactly as `pcievhost-scenarios` `bin/b2b.rs` wires
//! them, `ratio` symbol clocks per `user_clk` (TL3). The AXI side moves at most one beat per interface per tick.

use crate::cfg::{gen_of_ts_rate, symbol_ratio_at, CoreCfg, STRADDLE_CC, STRADDLE_CQ, STRADDLE_RC, STRADDLE_RC4, STRADDLE_RQ};
use crate::cfgspace::{self, bar_decode};
use crate::ep::{data_credits, endpoint, endpoint_fast, is_cfg0, EpMail, MgmtReq, TxKind, TxReq};
use crate::fast::{cost, Dir, FastCfg, FastLink};
use crate::host::{host_main, host_main_fast, HostMail};
use pcie4_axis::check::{AxisSample, AxisX, Checker, CheckerConfig, Sample, Sideband, SidebandX};
use pcie4_axis::{
    tuser_width, Alignment, Interface,
    cq_descriptor_from_tlp, descriptor_request_type, rc_descriptor_from_tlp, rq_descriptor_tag, tlp_from_cc_descriptor,
    tlp_from_rq_descriptor, AxiConfig, Beat, CcDesc, CcUnpacker, CqItem, CqPacker, RcDesc, RcErrorCode, RcItem, RcPacker,
    RequestType, RqUnpacker, Width,
};
use pcievhost::bus::{Control, Params, PinsIn, PinsOut};
use pcievhost::consts::PKT_STATUS_GOOD;
use pcievhost::exec::Runner;
use pcievhost::tl::{classify, tlp_fields, TlTlp, TlpClass};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

/// Flow-control credits a TLP returns when it transfers: (class 0 P / 1 NP / 2 Cpl, header credits, data credits).
type FcCredit = (usize, u32, u32);
/// Stream beats, each with the credits of the TLPs that end in it.
type BeatsWithCredits = VecDeque<(Beat, Vec<FcCredit>)>;

/// One user-driven AXI4-Stream interface as sampled at the edge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StreamIn {
    pub tvalid: bool,
    pub tdata: Vec<u64>,
    pub tkeep: u32,
    pub tlast: bool,
    pub tuser: Vec<u64>,
}

/// The inputs the core reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    /// `sys_reset` deasserted (the shell converts its polarity).
    pub sys_reset_n: bool,
    pub cq_tready: bool,
    pub rc_tready: bool,
    pub cc: StreamIn,
    pub rq: StreamIn,
    pub cq_np_req: u8,
    pub mgmt_addr: u16,
    pub mgmt_write: bool,
    pub mgmt_read: bool,
    pub mgmt_wdata: u32,
    pub mgmt_be: u8,
    pub mgmt_debug: bool,
    pub msi_int: u32,
    /// `cfg_interrupt_int` (legacy INTA..INTD levels).
    pub intx_int: u8,
    /// Legacy INTA level of the PFs 1..7 of a multi-function core (bit n = PF n; bit 0 unused: PF0 is `intx_int`). The message carries the
    /// PF's requester ID and is masked by that PF's Interrupt Disable.
    pub intx_pf: u8,
    /// `cfg_interrupt_msix_int` with the address and data it latches on its 0 -> 1 transition.
    pub msix_int: bool,
    pub msix_addr: u64,
    pub msix_data: u32,
    /// `cfg_flr_done` (bit 0: PF0).
    pub flr_done: u8,
    /// Multi-function core: the function a `msix_int` request belongs to (`cfg_interrupt_msix_function`), and `cfg_flr_done` / VF
    /// FLR done as one bit per function number.
    pub msix_func: u16,
    pub flr_done_mask: u64,
    /// The same for functions 64.. (word k = functions 64 (k + 1) ..; any length: with SR-IOV VFs on further bus numbers a core has more than
    /// 256 functions, PCIe Base 6.0 Table 9-1).
    pub flr_done_hi: Vec<u64>,
    /// `cfg_dsn`.
    pub dsn: u64,
    /// A PTM Request message is sent (a single-cycle pulse: the shell's PTM requester).
    pub ptm_req: bool,
    /// Unknown (X/Z) bits seen on the inputs, for the CHK-TL checker (the glue fills these).
    pub x_cc: AxisX,
    pub x_rq: AxisX,
    pub x_cq_tready: bool,
    pub x_rc_tready: bool,
    pub x_np_req: bool,
}

/// The outputs for the next cycle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outputs {
    pub cq: Option<Beat>,
    /// A PTM Response / ResponseD message arrived (PCIe Base 6.0 2.2.8.10): (carries timing, PTM Master Time, Propagation Delay).
    pub ptm_resp: Option<(bool, u64, u32)>,
    /// Sideband of `cq`: bits 15:8 of the function offset of the request in flight (0 below 256 functions; one TLP at a time: the core of a
    /// configuration with more than 256 functions has no CQ straddle).
    pub cq_fn_hi: u8,
    pub rc: Option<Beat>,
    pub cc_tready: bool,
    pub rq_tready: bool,
    pub rq_tag0: Option<u8>,
    pub rq_seq0: Option<u8>,
    pub rq_tag_av: u8,
    pub tfc_nph_av: u8,
    pub tfc_npd_av: u8,
    /// `cfg_fc_*` with `cfg_fc_sel` = 100 (transmit credits available), per class P / NP / Cpl: (header, data) in the PG213 encoding
    /// (infinite credit 8'h80 / 12'h800).
    pub fc_tx_avail: [(u16, u16); 3],
    pub cq_np_req_count: u8,
    pub lnk_up: bool,
    pub phy_link_status: u8,
    pub ltssm: u8,
    pub neg_width: u8,
    pub speed: u8,
    pub max_payload: u8,
    pub max_read_req: u8,
    pub function_status: u16,
    pub bus_number: u8,
    pub rcb_status: u8,
    pub mgmt_done: Option<u32>,
    pub msi_enable: bool,
    pub msi_mmenable: u8,
    pub msi_sent: bool,
    pub msi_fail: bool,
    pub intx_sent: bool,
    pub msix_enable: bool,
    pub msix_mask: bool,
    /// `cfg_flr_in_process` bit 0.
    pub flr_in_process: bool,
    /// Multi-function core (empty otherwise): per function number the command bits as `function_status`, the MSI-X enable and
    /// function mask, whether the function exists (PFs, enabled VFs); and the functions in FLR as a bit mask (bit 0 = PF0).
    pub fn_status: Vec<u16>,
    pub fn_msix_enable: Vec<bool>,
    pub fn_msix_mask: Vec<bool>,
    pub fn_present: Vec<bool>,
    pub flr_fn: u64,
    /// The same for functions 64.. (one word per 64 functions).
    pub flr_fn_hi: Vec<u64>,
    /// Lines to print (host program output, core diagnostics).
    pub log: Vec<String>,
    /// The host program ended: `Some(pass)`.
    pub done: Option<bool>,
    /// A protocol or model error: stop the simulation with this message.
    pub fatal: Option<String>,
}

struct PendingCq {
    seq: u64,
    item: CqItem,
    fc: (usize, u32, u32),
    /// Bits 15:8 of the function offset the request was decoded to (the descriptor's `Target Function` carries the low byte: PG213 has no
    /// room for more; a core with more than 256 functions reports the rest beside the stream, [`Outputs::cq_fn_hi`]).
    fn_hi: u8,
}

/// An outstanding non-posted request of the endpoint (the Split Completion Table).
#[derive(Clone, Copy, Debug)]
struct Outst {
    /// Byte address of the first requested byte.
    addr: u64,
    /// Bytes requested.
    total: u32,
}

/// `user_clk` cycles the core runs on after the host program has ended, on both paths (the composed path's last TLPs
/// need that long to reach the endpoint; the fast path keeps the same minimum so the two end alike).
pub const END_DRAIN: u64 = 512;

/// An interrupt request waiting for the transmit path (one in flight at a time, in request order).
#[derive(Clone, Copy, Debug)]
enum Irq {
    Msi(u32),
    Msix { addr: u64, data: u32, func: u16 },
    Intx { assert: bool, pin: u8 },
    /// Assert / Deassert INTA of a PF other than 0 (a multi-function core; `Inputs::intx_pf`).
    IntxPf { assert: bool, pf: u8 },
}

/// Consecutive quiet `user_clk` cycles (nothing open anywhere in the core, the engines' mailboxes or the host) before the core
/// reports the system quiescent: the time a TLP that was just handed to a lane needs to reach the receiving engine's callback
/// (one symbol clock of lane latency plus the framing; a few `user_clk` cycles at every supported ratio).
pub const QUIET_TICKS: u32 = 8;

/// TX queue depth (complete TLPs waiting for the endpoint engine) above which CC/RQ `tready` drops.
pub const TX_DEPTH: usize = 4;

/// Which transport connects the root complex and the endpoint (`+PCIE4_PATH=composed|fast`).
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Path {
    /// Two pcieVhost engines exchanging lane symbols: DL/PL fully simulated (the default).
    #[default]
    Composed,
    /// TLPs handed straight across, with modelled latency, bandwidth and credits ([`crate::fast`]).
    Fast(FastCfg),
}

/// The TLP sequences of a run (header DWs, payload DWs), per direction, for the differential harness
/// ([`Core::enable_trace`]): what the host sent, what the endpoint's transaction layer received from the link and turned into
/// CQ/RC traffic (Type-0 configuration requests are serviced by the endpoint's configuration space and excluded), what the
/// endpoint sent, and what the host received.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trace {
    pub host_tx: Vec<(Vec<u32>, Vec<u32>)>,
    pub ep_rx: Vec<(Vec<u32>, Vec<u32>)>,
    pub ep_tx: Vec<(Vec<u32>, Vec<u32>)>,
    pub host_rx: Vec<(Vec<u32>, Vec<u32>)>,
    /// The completions the host received for its configuration requests (made by the endpoint's configuration space).
    pub host_rx_cfg: Vec<(Vec<u32>, Vec<u32>)>,
    /// Digest of the host memory when the host program ended.
    pub mem_digest: Option<u64>,
    /// `user_clk` cycle at which each entry of `host_tx`, `ep_rx`, `ep_tx`, `host_rx` and `host_rx_cfg` (in that order) was
    /// recorded: the host program queueing the TLP, the endpoint's transaction layer receiving it, the endpoint queueing it
    /// (composed: its engine starting to send it), the host receiving it.
    pub stamps: [Vec<u64>; 5],
    /// The engine symbol clock (`Core::symbol_clocks`) at which the host queued each entry of `host_tx` and at which the
    /// endpoint's transaction layer received each entry of `ep_rx` (composed path; empty on the fast path): the exact
    /// serialization time of a TLP in engine clocks, which `user_clk` stamps cannot resolve at the high rates.
    pub host_tx_clk: Vec<u64>,
    pub ep_rx_clk: Vec<u64>,
}

/// A configuration request (Type 0, or Type 1 on the composed path, see `Host::cfg_access`) for function `f` != 0 of a multi-function
/// core, served from `MultiFn`: the completion (CplD with the register, or a Cpl without data for a write; Unsupported Request when the
/// function does not exist). The completer ID is the core's bus with the ARI function number.
fn serve_fn_cfg(multi: &Rc<RefCell<crate::multifn::MultiFn>>, cpl_id: u16, t: &TlTlp, f: usize) -> TlTlp {
    // the completer ID is the function's Routing ID: the core's bus plus the function offset, 16-bit (PCIe Base 6.0 Table 9-1)
    let fl = tlp_fields(&t.hdr);
    let off = (fl.address & 0xffc) as u32;
    let cid = u32::from(pcie4_axis::routing::routing_id(cpl_id & 0xff00, f as u16)) << 16;
    let id = u32::from(fl.requester_id) << 16 | (fl.tag as u32 & 0xff) << 8;
    let tc = t.hdr[0] & 0x0070_0000;
    let (hdr, payload) = if fl.fmt & 2 == 0 {
        match multi.borrow_mut().cfg_read(f, off) {
            Some(v) => (vec![0x4a00_0001 | tc, cid | 4, id], vec![v.swap_bytes()]),
            None => (vec![0x0a00_0000 | tc, cid | 1 << 13, id], vec![]),
        }
    } else {
        let v = t.payload.first().copied().unwrap_or(0).swap_bytes();
        if multi.borrow_mut().cfg_write(f, off, v, fl.first_be) {
            (vec![0x0a00_0000 | tc, cid | 4, id], vec![])
        } else {
            (vec![0x0a00_0000 | tc, cid | 1 << 13, id], vec![])
        }
    };
    TlTlp { hdr, payload, digest: None, status: 0 }
}

/// The function a configuration request addresses: its completer ID minus the core's base Routing ID (`cpl_id & 0xff00`), 16-bit: the ARI
/// function number on the captured bus, a VF on a further bus number above 255 (PCIe Base 6.0 9.2.1.2).
fn cfg_target_fn(t: &TlTlp, cpl_id: u16) -> usize {
    // (before the first configuration write captured the bus number, `cpl_id` is 0: the request's own bus is the base)
    let cid = tlp_fields(&t.hdr).completer_id;
    let base = if cpl_id == 0 { cid & 0xff00 } else { cpl_id & 0xff00 };
    usize::from(pcie4_axis::routing::function_of(base, cid))
}

/// The shell core.
pub struct Core {
    fast: Option<FastLink>,
    fast_reset_cycles: u64,
    trace_ep_rx: Option<Vec<(Vec<u32>, Vec<u32>)>>,
    stamps: [Vec<u64>; 5],
    pub cfg: CoreCfg,
    runners: [Runner; 2],
    last: [PinsOut; 2],
    edges: u64,
    ep: Rc<RefCell<EpMail>>,
    host: Rc<RefCell<HostMail>>,
    /// The engine symbol clock, shared with the mailboxes (trace stamps).
    clk: Rc<std::cell::Cell<u64>>,
    /// Engine symbol clocks per `user_clk` at the rate the link runs at now (`cfg::symbol_ratio_at`).
    ratio: (u128, u128),
    /// The generation `ratio` is for.
    cur_gen: u32,
    acc: u128,
    cycle: u64,
    /// CC/RQ `tready` drops when this many TLPs wait for the engine.
    pub tx_depth: usize,
    // CQ
    cq_packer: CqPacker,
    cq_p: VecDeque<PendingCq>,
    cq_np: VecDeque<PendingCq>,
    arrival: u64,
    /// The CQ beats being driven, each with the credits of the TLPs that end in it (returned when it transfers).
    cq_cur: BeatsWithCredits,
    cq_cur_hi: u8,
    ptm_resp_q: VecDeque<(bool, u64, u32)>,
    ptm_req_prev: bool,
    np_credit: u8,
    // CC
    cc_unpacker: CcUnpacker,
    cc_tready: bool,
    cc_mid: bool,
    // RQ
    rq_unpacker: RqUnpacker,
    rq_tready: bool,
    rq_mid: bool,
    free_tags: VecDeque<u8>,
    ext_tags_added: bool,
    outstanding: HashMap<u8, Outst>,
    tag_reports: VecDeque<u8>,
    seq_reports: VecDeque<u8>,
    // RC
    rc_packer: RcPacker,
    rc_q: VecDeque<(RcItem, FcCredit)>,
    rc_cur: BeatsWithCredits,
    // cfg
    mgmt_busy: bool,
    mgmt_holdoff: bool,
    msi_prev: u32,
    intx_prev: u8,
    intx_pf_prev: u8,
    msix_prev: bool,
    irq_q: VecDeque<Irq>,
    irq_inflight: bool,
    /// FLR sequence of PF0: `flr_active` from the Device Control write until the engine has restored the configuration
    /// space after `cfg_flr_done`; `flr_restoring` is the endpoint's `reseeded` count when the restore was requested.
    flr_active: bool,
    flr_restoring: Option<u64>,
    /// `user_clk` cycles the current FLR has been in process (the guard of [`CoreCfg::flr_timeout`]).
    flr_cycles: u64,
    /// Multi-function core: the functions (other than 0) in FLR, one bit per function number.
    multi: Option<Rc<RefCell<crate::multifn::MultiFn>>>,
    fn_flr: Vec<u64>,
    flr_pf0_seen: bool,
    /// Command register Interrupt Disable seen last tick, and how many times it toggled while the application held a line high
    /// (each toggle changes the level the engine acts on: a Deassert / Assert_INTx the application did not ask for).
    intx_dis_prev: bool,
    pub intx_gated: u64,
    dsn_prev: Option<u64>,
    /// Consecutive quiet cycles (see [`QUIET_TICKS`]).
    quiet_ticks: u32,
    /// The vfio-user bridge of the `vfio_user` host program (bound at construction).
    vfio: Option<Rc<RefCell<crate::vfio::Bridge>>>,
    /// Idle cycles left in the current burst before the next sleeping poll.
    idle_run: u32,
    /// Test aid (`+PCIE4_VFIO_HOLD_LINK`): `sys_reset` stays asserted inside the core until the vfio-user client has sent its
    /// first config or BAR access, so the realize-time traffic is guaranteed to arrive while the link is down.
    pub hold_link: bool,
    done: bool,
    log: Vec<String>,
    /// CHK-TL (`+PCIE4_CHECK`): every interface and the sideband sampled each edge.
    checker: Option<Checker>,
    /// `+PCIE4_CTO_CHECK`: the checker observes the Completion Timeout of the application's requester with the Completion Timeout Value and Disable
    /// bit the endpoint's own Device Control 2 holds (CHK-TL:CplTimeout).
    cto_observe: bool,
    checked: usize,
    /// CQ and RC beats that transferred the ends of two or more TLPs (straddle coverage).
    pub multi_end_beats: [u64; 2],
    /// CC and RQ beats that carry dwords of two TLPs (a TLP that was open ends in the beat and another starts in it, or two start
    /// in it: output straddle coverage, the application really packed two TLPs into a beat).
    pub out_multi_tlp_beats: [u64; 2],
    /// What the previous tick drove (the values present at this edge).
    last_out: Outputs,
    /// Ticks since the host program ended (the run ends once its last TLPs have been delivered).
    drain: u64,
}

fn wire(v: &[u32]) -> Vec<u32> {
    v.iter().map(|d| d.swap_bytes()).collect()
}

/// Bytes a memory read requests (PCIe byte-count rules), for the RC Split Completion Table.
fn request_bytes(dws: u32, fbe: u8, lbe: u8) -> u32 {
    if dws == 1 {
        if fbe == 0 {
            return 1;
        }
        let lo = fbe.trailing_zeros();
        let hi = 7 - fbe.leading_zeros();
        return hi - lo + 1;
    }
    let lead = if fbe == 0 { 0 } else { fbe.trailing_zeros() };
    let trail = if lbe == 0 { 0 } else { lbe.leading_zeros() - 4 };
    4 * dws - lead - trail
}

/// Pack `items` as one stream and attach each TLP's credits to the beat it ends in (greedy packing places a prefix the
/// same way on its own, so TLP j ends in the last beat of the prefix `..=j`).
fn stream_ends<T: Clone>(
    items: &[T],
    fcs: Vec<FcCredit>,
    pack: impl Fn(&[T]) -> Result<Vec<Beat>, pcie4_axis::Error>,
) -> Result<BeatsWithCredits, pcie4_axis::Error> {
    if items.is_empty() {
        return Ok(VecDeque::new());
    }
    let beats = pack(items)?;
    let mut out: BeatsWithCredits = beats.into_iter().map(|b| (b, Vec::new())).collect();
    for (j, fc) in fcs.into_iter().enumerate() {
        let end = if j + 1 == items.len() { out.len() } else { pack(&items[..=j])?.len() };
        out[end - 1].1.push(fc);
    }
    Ok(out)
}

fn first_byte_off(fbe: u8) -> u64 {
    if fbe == 0 { 0 } else { u64::from(fbe.trailing_zeros()) }
}

impl Core {
    /// Build the core: both engines and their programs (`host` names the node-0 program).
    pub fn new(cfg: CoreCfg, host: &str) -> Result<Core, String> {
        Core::new_path(cfg, host, Path::Composed)
    }

    /// Build the core on transport `path`.
    pub fn new_path(cfg: CoreCfg, host: &str, path: Path) -> Result<Core, String> {
        cfg.validate().map_err(|e| e.0)?;
        if !crate::programs::is_known(host) {
            return Err(format!("no host program '{host}' (known: {})", crate::host::names().join(", ")));
        }
        let ep = Rc::new(RefCell::new(EpMail::default()));
        let hm = Rc::new(RefCell::new(HostMail::default()));
        hm.borrow_mut().ptm_cap = cfg.ptm;
        if cfg.ptm {
            ep.borrow_mut().snap_words = cfgspace::SNAPSHOT_WORDS_MULTI; // the PTM capability is above 0x100
        }
        let multi = cfg.multi.as_ref().map(|_| Rc::new(RefCell::new(crate::multifn::MultiFn::new(&cfg))));
        if multi.is_some() {
            ep.borrow_mut().snap_words = cfgspace::SNAPSHOT_WORDS_MULTI;
            hm.borrow_mut().multi = multi.clone();
        }
        let vfio = if host == "vfio_user" {
            let path = crate::host::vfio_sock().ok_or("the vfio_user program needs +PCIE4_VFIO_SOCK=<socket path>")?;
            let b = Rc::new(RefCell::new(crate::vfio::Bridge::new(&path, &cfg)?));
            hm.borrow_mut().vfio = Some(b.clone());
            Some(b)
        } else {
            None
        };
        let lw = cfg.link_width;
        let params = |node| Params {
            node,
            link_width: if node == 0 { cfg.rc_width() } else { lw },
            endpoint: node,
            disable_scrambling: 0,
            disable_8b10b: 0,
        };
        let (h2, name) = (hm.clone(), host.to_string());
        let (e2, c2) = (ep.clone(), cfg.clone());
        let h3 = cfg.clone();
        let (r0, r1, fast) = match path {
            Path::Composed => (
                Runner::new(params(0), move |port| host_main(port, h2, name, h3)),
                Runner::new(params(1), move |port| endpoint(port, e2, c2)),
                None,
            ),
            Path::Fast(fc) => {
                let speed = cfg.negotiated_gen();
                let ratio = symbol_ratio_at(speed, cfg.user_clk_khz);
                let nw = cfg.negotiated_width();
                let link_up = crate::fast::FastCfg::default_link_up(speed, cfg.user_clk_khz, nw);
                let step = ratio.0.div_ceil(ratio.1) as u64;
                (
                    Runner::new(params(0), move |port| host_main_fast(port, h2, name, step)),
                    Runner::new(params(1), move |port| endpoint_fast(port, e2, c2)),
                    Some(FastLink::new(fc, ratio, nw, link_up)),
                )
            }
        };
        let clk = Rc::new(std::cell::Cell::new(0u64));
        ep.borrow_mut().clk = Some(clk.clone());
        hm.borrow_mut().clk = Some(clk.clone());
        let mut last = [PinsOut::default(), PinsOut::default()];
        last[0].elec_idle_out = 0xffff;
        last[1].elec_idle_out = 0xffff;
        let e = |x: pcie4_axis::Error| x.to_string();
        Ok(Core {
            fast,
            fast_reset_cycles: 0,
            trace_ep_rx: None,
            stamps: Default::default(),
            clk,
            // the engines start at 2.5 GT/s (Gen1 training); `update_rate` follows the LTSSM from there
            ratio: symbol_ratio_at(1, cfg.user_clk_khz),
            cur_gen: 1,
            cq_packer: CqPacker::new(cfg.axi(Interface::Cq)).map_err(e)?,
            cc_unpacker: CcUnpacker::new(cfg.axi(Interface::Cc)).map_err(e)?,
            rq_unpacker: RqUnpacker::new(cfg.axi(Interface::Rq)).map_err(e)?,
            rc_packer: RcPacker::new(cfg.axi(Interface::Rc)).map_err(e)?,
            cfg,
            runners: [r0, r1],
            last,
            edges: 0,
            ep,
            host: hm,
            acc: 0,
            cycle: 0,
            tx_depth: TX_DEPTH,
            cq_p: VecDeque::new(),
            cq_np: VecDeque::new(),
            arrival: 0,
            cq_cur: VecDeque::new(),
            cq_cur_hi: 0,
            ptm_resp_q: VecDeque::new(),
            ptm_req_prev: false,
            np_credit: 0,
            cc_tready: false,
            cc_mid: false,
            rq_tready: false,
            rq_mid: false,
            free_tags: (0..32).collect(),
            ext_tags_added: false,
            outstanding: HashMap::new(),
            tag_reports: VecDeque::new(),
            seq_reports: VecDeque::new(),
            rc_q: VecDeque::new(),
            rc_cur: VecDeque::new(),
            mgmt_busy: false,
            mgmt_holdoff: false,
            msi_prev: 0,
            intx_prev: 0,
            intx_pf_prev: 0,
            msix_prev: false,
            irq_q: VecDeque::new(),
            irq_inflight: false,
            flr_active: false,
            flr_restoring: None,
            flr_cycles: 0,
            multi,
            fn_flr: vec![0; 4],
            flr_pf0_seen: false,
            intx_dis_prev: false,
            intx_gated: 0,
            dsn_prev: None,
            quiet_ticks: 0,
            vfio,
            idle_run: 0,
            hold_link: false,
            done: false,
            log: Vec::new(),
            checker: None,
            cto_observe: false,
            checked: 0,
            multi_end_beats: [0; 2],
            out_multi_tlp_beats: [0; 2],
            last_out: Outputs::default(),
            drain: 0,
        })
    }

    /// Turn on the CHK-TL protocol checker (PG213 rules on all four interfaces + sideband, every edge). Each violation is
    /// printed as it happens; any violation fails the run.
    pub fn enable_check(&mut self) -> Result<(), String> {
        let cc = CheckerConfig {
            cq: self.cfg.axi(Interface::Cq),
            cc: self.cfg.axi(Interface::Cc),
            rq: self.cfg.axi(Interface::Rq),
            rc: self.cfg.axi(Interface::Rc),
            client_tags: self.cfg.client_tag,
        };
        self.checker = Some(Checker::with_config(cc).map_err(|e| e.to_string())?);
        Ok(())
    }

    /// Observe the Completion Timeout of the application's requester (`+PCIE4_CTO_CHECK`, [`pcie4_axis::check::Checker::set_cto`]): every edge the
    /// checker takes the Completion Timeout Value (Device Control 2 bits 3:0) and Completion Timeout Disable (bit 4) from the endpoint's configuration
    /// space, which a host program writes (they are RW only where Device Capabilities 2 advertises a range, `CoreCfg::cto_ranges`).
    pub fn observe_cto(&mut self, on: bool) {
        self.cto_observe = on;
    }

    /// Check against Base Specification revision `rev` (`+PCIE4_SPEC_REV=`, default 6.0): the CHK-TL rules and limits of that revision.
    pub fn set_spec_rev(&mut self, rev: pcie_rev::SpecRev) {
        if let Some(c) = self.checker.as_mut() {
            c.set_spec_rev(rev);
        }
    }

    /// Record the TLP sequences of the run ([`Core::trace`]).
    pub fn enable_trace(&mut self) {
        self.trace_ep_rx = Some(Vec::new());
        {
            let mut e = self.ep.borrow_mut();
            e.trace_tx = Some(Vec::new());
            e.trace_rx_clk = Some(Vec::new());
        }
        let mut h = self.host.borrow_mut();
        h.trace_tx = Some(Vec::new());
        h.trace_tx_clk = Some(Vec::new());
        h.trace_rx = Some(Vec::new());
        h.trace_rx_cfg = Some(Vec::new());
    }

    /// The recorded TLP sequences (empty unless [`Core::enable_trace`] was called).
    pub fn trace(&self) -> Trace {
        let h = self.host.borrow();
        Trace {
            host_tx: h.trace_tx.clone().unwrap_or_default(),
            ep_rx: self.trace_ep_rx.clone().unwrap_or_default(),
            ep_tx: self.ep.borrow().trace_tx.clone().unwrap_or_default(),
            host_rx: h.trace_rx.clone().unwrap_or_default(),
            host_rx_cfg: h.trace_rx_cfg.clone().unwrap_or_default(),
            mem_digest: h.mem_digest,
            stamps: self.stamps.clone(),
            host_tx_clk: h.trace_tx_clk.clone().unwrap_or_default(),
            ep_rx_clk: self.ep.borrow().trace_rx_clk.clone().unwrap_or_default(),
        }
    }

    /// The fast path's link model (`None` on the composed path).
    pub fn fast_link(&self) -> Option<&FastLink> {
        self.fast.as_ref()
    }

    /// Return receive credits: when the RTL took a TLP's last beat (or the core consumed it itself).
    fn give_credits(&mut self, fcs: impl IntoIterator<Item = (usize, u32, u32)>) {
        match self.fast.as_mut() {
            Some(f) => {
                for (c, h, d) in fcs {
                    f.give_credits(self.cycle, true, c, h, d);
                }
            }
            None => self.ep.borrow_mut().consume.extend(fcs),
        }
    }

    /// One `user_clk` of the fast path: the two programs, TLPs arriving, TLPs entering the channels.
    fn fast_step(&mut self, sys_reset_n: bool) -> Result<(), String> {
        let now = self.cycle;
        let up = self.ep.borrow().link_up;
        if !up {
            self.fast_reset_cycles = if sys_reset_n { self.fast_reset_cycles + 1 } else { 0 };
            let delay = self.fast.as_ref().map_or(0, |f| f.link_up_cycles);
            if self.fast_reset_cycles > delay {
                self.ep.borrow_mut().link_up = true;
                self.host.borrow_mut().link_up = true;
            }
        }
        let pins = PinsIn { not_reset: true, ..Default::default() };
        for k in 0..2 {
            let o = self.runners[k].clock(pins);
            if o.control != Control::Run {
                return Err(format!(
                    "pcie4: the {} program stopped ({:?}) at cycle {now}",
                    if k == 0 { "root-complex" } else { "endpoint" },
                    o.control
                ));
            }
        }
        let multi = self.multi.clone();
        let cpl_id = self.ep.borrow().cpl_id;
        let f = self.fast.as_mut().expect("fast path");
        f.apply_returns(now);
        // entering the channels, in order
        loop {
            let Some(t) = self.host.borrow().tx.front().cloned() else { break };
            if !f.send(now, Dir::ToEp, &t, true)? {
                break;
            }
            self.host.borrow_mut().tx.pop_front();
        }
        loop {
            let Some(t) = self.ep.borrow().cfg_cpl.front().cloned() else { break };
            if !f.send(now, Dir::ToHost, &t, false)? {
                break;
            }
            self.ep.borrow_mut().cfg_cpl.pop_front();
        }
        loop {
            let Some(r) = self.ep.borrow().tx.front().map(|r| TlTlp {
                hdr: r.hdr.clone(),
                payload: r.payload.clone(),
                digest: None,
                status: PKT_STATUS_GOOD as i32,
            }) else {
                break;
            };
            if !f.send(now, Dir::ToHost, &r, true)? {
                break;
            }
            let mut ep = self.ep.borrow_mut();
            let q = ep.tx.pop_front().expect("tx front");
            if let Some(tr) = ep.trace_tx.as_mut() {
                tr.push((q.hdr, q.payload));
            }
            ep.tx_done.push_back(q.kind);
        }
        // (after the sends: a TLP short enough to leave the wire within this cycle is delivered in it, as the composed
        // path's engines run within the tick)
        // arrivals at the endpoint: configuration requests go to its configuration space, the rest to the TL
        for t in f.arrivals(now, Dir::ToEp) {
            if is_cfg0(&t) {
                let (c, h, d) = cost(&t);
                f.give_credits(now, true, c, h, d);
                match &multi {
                    Some(m) if cfg_target_fn(&t, cpl_id) != 0 => {
                        let cpl = serve_fn_cfg(m, cpl_id, &t, cfg_target_fn(&t, cpl_id));
                        self.ep.borrow_mut().cfg_cpl.push_back(cpl);
                    }
                    _ => self.ep.borrow_mut().cfg_req.push_back(t),
                }
            } else {
                self.ep.borrow_mut().rx.push_back(t);
            }
        }
        for t in f.arrivals(now, Dir::ToHost) {
            let (c, h, d) = cost(&t);
            f.give_credits(now, false, c, h, d);
            self.host.borrow_mut().rx.push_back(t);
        }
        let mut ep = self.ep.borrow_mut();
        for c in 0..3 {
            ep.tx_credit[c] = f.host_pool.avail(c);
        }
        Ok(())
    }

    /// Violations the checker found so far.
    pub fn violations(&self) -> usize {
        self.checker.as_ref().map_or(0, |c| c.violations().len())
    }

    /// The edge as the checker sees it: the sampled inputs and what the previous tick drove.
    fn check_edge(&mut self, i: &Inputs) {
        let cto = self.cto_observe.then(|| {
            let d2 = self.cfg_word(self.cfg.caps.pcie + 0x28);
            pcie4_axis::check::Cto { value: (d2 & 0xf) as u8, disable: d2 & 0x10 != 0, clk_khz: self.cfg.user_clk_khz as u32 }
        });
        let Some(ch) = self.checker.as_mut() else { return };
        ch.set_cto(cto);
        // only while user_reset is low (the edges where the previous tick drove link-up): the application's registers
        // are legitimately X until it has seen user_reset
        if !self.last_out.lnk_up {
            return;
        }
        let w = self.cfg.width;
        let dwords = w.bits() / 64;
        let words = |ifc| tuser_width(ifc, w).div_ceil(64);
        let fit = |v: &[u64], n: usize| {
            let mut x = v.to_vec();
            x.resize(n, 0);
            x
        };
        let drv = |b: &Option<Beat>, ready: bool, ifc: Interface, x: bool| match b {
            Some(b) => {
                let mut s = AxisSample::with_beat(b, ready);
                s.has_x.tready = x;
                s
            }
            None => {
                let mut s = AxisSample::idle(&AxiConfig::new(w, Alignment::DwordAligned), ifc);
                s.tready = ready;
                s.has_x.tready = x;
                s
            }
        };
        let usr = |s: &StreamIn, ready: bool, ifc: Interface, x: AxisX| AxisSample {
            tvalid: s.tvalid,
            tready: ready,
            tdata: fit(&s.tdata, dwords),
            tkeep: s.tkeep,
            tlast: s.tlast,
            tuser: fit(&s.tuser, words(ifc)),
            has_x: x,
        };
        let lo = &self.last_out;
        let side = Sideband {
            pcie_cq_np_req: i.cq_np_req,
            pcie_cq_np_req_count: lo.cq_np_req_count,
            pcie_rq_tag_av: lo.rq_tag_av,
            pcie_rq_tag0: lo.rq_tag0.unwrap_or(0),
            pcie_rq_tag_vld0: lo.rq_tag0.is_some(),
            pcie_rq_seq_num0: lo.rq_seq0.unwrap_or(0),
            pcie_rq_seq_num_vld0: lo.rq_seq0.is_some(),
            cfg_max_payload: lo.max_payload,
            cfg_max_read_req: lo.max_read_req,
            has_x: SidebandX { np_req: i.x_np_req, ..Default::default() },
            ..Default::default()
        };
        let s = Sample {
            cq: drv(&lo.cq, i.cq_tready, Interface::Cq, i.x_cq_tready),
            cc: usr(&i.cc, lo.cc_tready, Interface::Cc, i.x_cc),
            rq: usr(&i.rq, lo.rq_tready, Interface::Rq, i.x_rq),
            rc: drv(&lo.rc, i.rc_tready, Interface::Rc, i.x_rc_tready),
            side,
        };
        ch.sample(&s);
        self.report_violations();
    }

    fn report_violations(&mut self) {
        let Some(ch) = self.checker.as_ref() else { return };
        for v in &ch.violations()[self.checked..] {
            self.log.push(format!("CHK-TL: violation: {v}"));
        }
        self.checked = ch.violations().len();
    }

    /// Follow the LTSSM's rate: the symbol clocks per `user_clk` change when both engines have committed a new rate (a
    /// disagreement of a symbol clock or two while the second one gets there keeps the previous ratio).
    fn update_rate(&mut self) {
        let (Some(h), Some(e)) = (self.host.borrow().obs.clone(), self.ep.borrow().obs.clone()) else { return };
        let (gh, ge) = (gen_of_ts_rate(h.rate.get()), gen_of_ts_rate(e.rate.get()));
        if gh == ge && ge != self.cur_gen {
            let old = self.ratio.1;
            self.ratio = symbol_ratio_at(ge, self.cfg.user_clk_khz);
            self.acc = self.acc * self.ratio.1 / old;
            self.cur_gen = ge;
        }
    }

    /// `(cfg_ltssm_state, cfg_negotiated_width, cfg_current_speed)` as PG213 encodes them (`docs/ref/pg213-axis.md` 5.3):
    /// the endpoint engine's LTSSM sub-state, the lanes of the link once L0 was reached (x1 code before), and the rate the
    /// link runs at now (00 2.5, 01 5.0, 10 8.0, 11 16.0 GT/s; the 32/64/128 GT/s rates of the model saturate at 11).
    ///
    /// The fast path has no LTSSM: Detect.Quiet in reset, Polling.Active from `sys_reset` release until the modelled link-up,
    /// L0 at the settled rate and width from then on.
    fn link_status(&self, sys_reset_n: bool) -> (u8, u8, u8) {
        let code = |g: u32| (g.clamp(1, 4) - 1) as u8;
        if self.fast.is_some() {
            return if self.ep.borrow().link_up {
                (0x10, self.cfg.width_code() as u8, code(self.cfg.negotiated_gen()))
            } else {
                (if sys_reset_n { 0x02 } else { 0x00 }, 0, 0)
            };
        }
        let Some(obs) = self.ep.borrow().obs.clone() else { return (0, 0, 0) };
        let w = obs.width.get();
        let width = if w == 0 { 0 } else { crate::cfg::width_code_of(u32::from(w)) as u8 };
        (obs.state.get(), width, code(gen_of_ts_rate(obs.rate.get())))
    }

    /// Ask both engines to run a speed change to generation `to` now (L0 -> Recovery -> L0, `ltssm_change_rate`, as
    /// `uc_dyn_rate` does): `cfg_ltssm_state` leaves L0 and `cfg_current_speed` follows. Composed path only; the link must be
    /// up and quiet (the engines stop servicing the application while they retrain).
    pub fn request_rate_change(&mut self, to: u32) -> Result<(), String> {
        if self.fast.is_some() {
            return Err("pcie4: a rate change needs the composed path (the fast path has no LTSSM)".into());
        }
        if !(1..=8).contains(&to) {
            return Err(format!("pcie4: rate change to generation {to}: not 1..8"));
        }
        let now = self.ep.borrow().obs.as_ref().map_or(1, |o| gen_of_ts_rate(o.rate.get()));
        if to < now && !self.cfg.allow_downshift {
            return Err(format!("pcie4: rate change from generation {now} down to {to} needs CoreCfg::allow_downshift (+PCIE4_ALLOW_DOWNSHIFT=1)"));
        }
        let ts = crate::cfg::rate_ids(to).1;
        self.ep.borrow_mut().rate_req = Some(ts);
        self.host.borrow_mut().rate_req = Some(ts);
        Ok(())
    }

    /// The endpoint asks for a speed change to generation `to` on its own account (`CoreCfg::autonomous`): both engines run the change,
    /// the endpoint's training sequences carry the Autonomous Change bit and Link Status shows Link Autonomous Bandwidth Status
    /// afterwards (not Link Bandwidth Management Status). Refused when Link Control 2's Hardware Autonomous Speed Disable is set. Composed
    /// path only; the link must be up and quiet.
    pub fn request_autonomous_change(&mut self, to: u32) -> Result<(), String> {
        if self.fast.is_some() {
            return Err("pcie4: an autonomous speed change needs the composed path (the fast path has no LTSSM)".into());
        }
        if !self.cfg.autonomous {
            return Err("pcie4: an autonomous speed change needs CoreCfg::autonomous (+PCIE4_AUTONOMOUS=1)".into());
        }
        if !(1..=8).contains(&to) {
            return Err(format!("pcie4: rate change to generation {to}: not 1..8"));
        }
        if self.cfg_word(self.cfg.caps.link_ctl2()) & cfgspace::LINKCTL2_HASD != 0 {
            return Err("pcie4: Hardware Autonomous Speed Disable is set: the endpoint does not change speed on its own".into());
        }
        let now = self.ep.borrow().obs.as_ref().map_or(1, |o| gen_of_ts_rate(o.rate.get()));
        if to < now && !self.cfg.allow_downshift {
            return Err(format!("pcie4: rate change from generation {now} down to {to} needs CoreCfg::allow_downshift (+PCIE4_ALLOW_DOWNSHIFT=1)"));
        }
        let ts = crate::cfg::rate_ids(to).1;
        self.ep.borrow_mut().auto_req = Some(ts);
        self.host.borrow_mut().rate_req = Some(ts);
        Ok(())
    }

    /// The endpoint asks for a width change to at most `lanes` on its own account (needs `autonomous` and `negotiate_width`); a
    /// reduction is refused when Link Control's Hardware Autonomous Width Disable is set, a widening is not.
    pub fn request_autonomous_width(&mut self, lanes: u32) -> Result<(), String> {
        if self.fast.is_some() {
            return Err("pcie4: an autonomous width change needs the composed path (the fast path has no LTSSM)".into());
        }
        if !self.cfg.autonomous || !self.cfg.negotiate_width {
            return Err("pcie4: an autonomous width change needs CoreCfg::autonomous and negotiate_width".into());
        }
        // Hardware Autonomous Width Disable forbids a width *reduction* for non-reliability reasons only (PCIe Base 6.0 4.2.7.5)
        let current = (self.cfg_word(self.cfg.caps.link_ctl()) >> 20) & 0x3f; // Link Status, Negotiated Link Width
        if self.cfg_word(self.cfg.caps.link_ctl()) & cfgspace::LINKCTL_HAWD != 0 && lanes < current {
            return Err("pcie4: Hardware Autonomous Width Disable is set: the endpoint does not narrow the link on its own".into());
        }
        self.ep.borrow_mut().auto_width_req = Some(lanes as i32);
        self.host.borrow_mut().width_req = Some(lanes as i32);
        Ok(())
    }

    /// Width changes both engines have completed (`min` of the two).
    pub fn width_changes(&self) -> u64 {
        self.ep.borrow().width_changes.min(self.host.borrow().width_changes)
    }

    /// The coding the endpoint engine runs now, `(128b/130b, flit mode)` (composed path; `(false, false)` before link-up).
    pub fn ep_coding(&self) -> (bool, bool) {
        self.ep.borrow().coding
    }

    /// Rate changes both engines have completed (`min` of the two).
    pub fn rate_changes(&self) -> u64 {
        self.ep.borrow().rate_changes.min(self.host.borrow().rate_changes)
    }

    /// `user_clk` cycles so far.
    /// The endpoint engine's absolute transmit flow-control counters per class `[P, NP, Cpl]`: `[header limit, header consumed, data
    /// limit, data consumed]` (limit 0 = infinite).
    pub fn tx_fc(&self) -> [[u32; 4]; 3] {
        self.ep.borrow().tx_fc
    }

    pub fn cycle(&self) -> u64 {
        self.cycle
    }

    /// Engine symbol clocks so far.
    pub fn symbol_clocks(&self) -> u64 {
        self.edges
    }

    /// The lanes as the other end's pins see them: the board crosses the lowest `negotiated_width` lanes under
    /// `CoreCfg::lane_reversal` (the root complex's lane i meets the endpoint's lane W-1-i).
    fn cross(&self, mut l: [u16; 16]) -> [u16; 16] {
        if self.cfg.lane_reversal {
            let w = self.cfg.negotiated_width() as usize;
            l[..w].reverse();
        }
        l
    }

    fn step_link(&mut self, sys_reset_n: bool) -> Option<String> {
        self.edges += 1;
        self.clk.set(self.edges);
        let not_reset = sys_reset_n && self.edges > 3;
        let l = self.last;
        let out0 = self.runners[0].clock(PinsIn {
            link_in: self.cross(l[1].link_out),
            elec_idle_in: l[1].elec_idle_out & 1,
            rx_detect: 0,
            not_reset,
        });
        let out1 = self.runners[1].clock(PinsIn {
            link_in: self.cross(l[0].link_out),
            elec_idle_in: out0.elec_idle_out & 1,
            rx_detect: 0,
            not_reset,
        });
        self.last = [out0, out1];
        for (k, o) in self.last.iter().enumerate() {
            if o.control != Control::Run {
                return Some(format!(
                    "pcie4: the {} engine stopped ({:?}) at symbol clock {}",
                    if k == 0 { "root-complex" } else { "endpoint" },
                    o.control,
                    self.edges
                ));
            }
        }
        None
    }

    /// The Requester/Completer ID (bus, device, function 0) the endpoint captured from the host's configuration writes.
    pub fn cpl_id(&self) -> u16 {
        self.ep.borrow().cpl_id
    }

    pub fn cfg_word(&self, byte: u32) -> u32 {
        self.ep.borrow().cfg.get((byte / 4) as usize).copied().unwrap_or(0)
    }

    /// The mailbox between the core and the host program (the CII queue of an Intel shell lives there).
    pub fn host_mail(&self) -> &Rc<RefCell<HostMail>> {
        &self.host
    }

    /// The multi-function state (a multi-function configuration only): PF and VF configuration spaces, the SR-IOV map.
    pub fn multi_fn(&self) -> Option<&Rc<RefCell<crate::multifn::MultiFn>>> {
        self.multi.as_ref()
    }

    /// One `user_clk` rising edge.
    pub fn tick(&mut self, i: &Inputs) -> Outputs {
        let mut o = Outputs::default();
        self.cycle += 1;
        if self.done {
            return o;
        }
        self.check_edge(i);
        if let Some(m) = &self.multi {
            m.borrow_mut().sync_pf0(&self.ep.borrow().cfg);
        }
        let mut fatal: Option<String> = None;
        if let Some(e) = self.pump_vfio() {
            fatal.get_or_insert(e);
        }

        // ---- handshakes of this edge (with what the previous tick drove)
        if !self.cq_cur.is_empty() && i.cq_tready {
            let (_, fcs) = self.cq_cur.pop_front().expect("current CQ beat");
            self.multi_end_beats[0] += u64::from(fcs.len() >= 2);
            self.give_credits(fcs);
        }
        if !self.rc_cur.is_empty() && i.rc_tready {
            let (_, fcs) = self.rc_cur.pop_front().expect("current RC beat");
            self.multi_end_beats[1] += u64::from(fcs.len() >= 2);
            self.give_credits(fcs);
        }
        if self.cc_tready && i.cc.tvalid {
            let b = Beat { tdata: i.cc.tdata.clone(), tkeep: i.cc.tkeep, tlast: i.cc.tlast, tuser: i.cc.tuser.clone() };
            // (512 bits: CC tuser `is_sop` is bits 1:0, thermometer coded)
            if self.cfg.width == Width::W512 && self.cfg.straddle & STRADDLE_CC != 0 {
                let sop = b.tuser[0] & 3;
                self.out_multi_tlp_beats[0] += u64::from(sop == 3 || (self.cc_mid && sop != 0));
            }
            match self.cc_unpacker.push_all(&b) {
                Ok(items) => {
                    for item in items {
                        if let Err(e) = self.cc_complete(item) {
                            fatal.get_or_insert(e);
                        }
                    }
                }
                Err(e) => {
                    fatal.get_or_insert(format!("pcie4: s_axis_cc beat at cycle {}: {e}", self.cycle));
                }
            }
            self.cc_mid = !self.cc_unpacker.is_idle();
        }
        if self.rq_tready && i.rq.tvalid {
            let b = Beat { tdata: i.rq.tdata.clone(), tkeep: i.rq.tkeep, tlast: i.rq.tlast, tuser: i.rq.tuser.clone() };
            // (512 bits: RQ tuser `is_sop` is bits 21:20)
            if self.cfg.width == Width::W512 && self.cfg.straddle & STRADDLE_RQ != 0 {
                let sop = b.tuser[0] >> 20 & 3;
                self.out_multi_tlp_beats[1] += u64::from(sop == 3 || (self.rq_mid && sop != 0));
            }
            match self.rq_unpacker.push_all(&b) {
                Ok(items) => {
                    for item in items {
                        if let Err(e) = self.rq_complete(item) {
                            fatal.get_or_insert(e);
                        }
                    }
                }
                Err(e) => {
                    fatal.get_or_insert(format!("pcie4: s_axis_rq beat at cycle {}: {e}", self.cycle));
                }
            }
            self.rq_mid = !self.rq_unpacker.is_idle();
        }
        // cfg_mgmt: one access at a time; requests are ignored the cycle after done (the user deasserts then)
        let holdoff = std::mem::take(&mut self.mgmt_holdoff);
        if (i.mgmt_read || i.mgmt_write) && !self.mgmt_busy && !holdoff {
            self.mgmt_busy = true;
            self.ep.borrow_mut().mgmt = Some(MgmtReq {
                addr: u32::from(i.mgmt_addr & 0x3ff) * 4,
                write: if i.mgmt_write { Some((i.mgmt_wdata, i.mgmt_be)) } else { None },
                debug: i.mgmt_debug,
            });
        }
        // speed changes: the host program asks, the endpoint program runs its half
        {
            let (mut h, mut e) = (self.host.borrow_mut(), self.ep.borrow_mut());
            if let Some(r) = h.rate_to_ep.take() {
                e.rate_req = Some(r);
            }
            if let Some(w) = h.width_to_ep.take() {
                e.width_req = Some(w);
            }
            h.ep_rate_changes = e.rate_changes;
            h.ep_width_changes = e.width_changes;
        }
        // Link Control's Retrain Link bit, written by the host through configuration space: both engines retrain toward the Target Link
        // Speed of Link Control 2 (capped at the speed the endpoint's Link Capabilities give, and not below the current speed
        // without `allow_downshift`)
        let retrain = self.ep.borrow_mut().cfg_retrain.take();
        if let Some(target) = retrain
            && self.ep.borrow().link_up
            && self.fast.is_none()
        {
            let now = self.ep.borrow().obs.as_ref().map_or(1, |o| gen_of_ts_rate(o.rate.get()));
            let mut to = if target == 0 { now } else { target.min(self.cfg.link_gen) };
            if to < now && !self.cfg.allow_downshift {
                to = now;
            }
            if let Some(o) = self.ep.borrow().obs.as_ref() {
                o.bw_events.set(o.bw_events.get() | pcievhost::ltssm::BW_MGMT);
            }
            // (cannot fail: composed path, 1..=8, a downshift only with the option)
            let _ = self.request_rate_change(to);
        }
        // interrupts: each 0 -> 1 bit of cfg_interrupt_msi_int is one MSI request, a 0 -> 1 transition of
        // cfg_interrupt_msix_int one MSI-X request (address and data latched then), every change of a cfg_interrupt_int bit one
        // Assert_INTx / Deassert_INTx message. The Command register's Interrupt Disable bit (bit 10) masks the legacy path: the
        // level the engine acts on is `cfg_interrupt_int` with it forced to 0, so setting the bit while a line is asserted sends
        // Deassert_INTx and clearing it with the application still asserting sends Assert_INTx again (PCI 3.0 6.2.2).
        let rise = i.msi_int & !self.msi_prev;
        self.msi_prev = i.msi_int;
        for v in 0..32 {
            if rise >> v & 1 != 0 {
                self.irq_q.push_back(Irq::Msi(v));
            }
        }
        if i.msix_int && !self.msix_prev {
            self.irq_q.push_back(Irq::Msix { addr: i.msix_addr, data: i.msix_data, func: i.msix_func });
        }
        self.msix_prev = i.msix_int;
        let intx_dis = self.cfg_word(cfgspace::COMMAND) & cfgspace::CMD_INTX_DISABLE != 0;
        if intx_dis != self.intx_dis_prev && i.intx_int & 0xf != 0 {
            self.intx_gated += 1;
        }
        self.intx_dis_prev = intx_dis;
        let intx_eff = if intx_dis { 0 } else { i.intx_int };
        let chg = (intx_eff ^ self.intx_prev) & 0xf;
        for pin in 0..4u8 {
            if chg >> pin & 1 != 0 {
                self.irq_q.push_back(Irq::Intx { assert: intx_eff >> pin & 1 != 0, pin });
            }
        }
        self.intx_prev = intx_eff;
        if let Some(m) = &self.multi {
            let mut eff = 0u8;
            for pf in 1..8usize {
                if i.intx_pf >> pf & 1 != 0 && pf < usize::from(m.borrow().multi().pfs) && !m.borrow().state(pf).intx_dis {
                    eff |= 1 << pf;
                }
            }
            let chg = eff ^ self.intx_pf_prev;
            for pf in 1..8u8 {
                if chg >> pf & 1 != 0 {
                    self.irq_q.push_back(Irq::IntxPf { assert: eff >> pf & 1 != 0, pf });
                }
            }
            self.intx_pf_prev = eff;
        }
        self.ep.borrow_mut().intx_pending = i.intx_int & 0xf != 0;
        if self.dsn_prev != Some(i.dsn) {
            self.dsn_prev = Some(i.dsn);
            let mut ep = self.ep.borrow_mut();
            ep.dsn = i.dsn;
            ep.dsn_dirty = true;
        }

        // ---- the link: ratio symbol clocks
        let held = self.hold_link && self.vfio.as_ref().is_some_and(|b| !b.borrow().seen_access());
        if self.fast.is_some() {
            if let Err(e) = self.fast_step(i.sys_reset_n && !held) {
                fatal.get_or_insert(e);
            }
        } else {
            self.update_rate();
            let (n, d) = self.ratio;
            self.acc += n;
            let steps = self.acc / d;
            self.acc %= d;
            for _ in 0..steps {
                if let Some(e) = self.step_link(i.sys_reset_n && !held) {
                    fatal.get_or_insert(e);
                    break;
                }
            }
        }

        // ---- what the engines produced
        let lnk_up = self.ep.borrow().link_up;
        let rx: Vec<TlTlp> = self.ep.borrow_mut().rx.drain(..).collect();
        for t in rx {
            if let Err(e) = self.receive(t) {
                fatal.get_or_insert(e);
            }
        }
        let done_tx: Vec<TxKind> = self.ep.borrow_mut().tx_done.drain(..).collect();
        for k in done_tx {
            match k {
                TxKind::Rq { seq } => self.seq_reports.extend(seq),
                TxKind::Msi => {
                    self.irq_inflight = false;
                    o.msi_sent = true;
                }
                TxKind::Intx => {
                    self.irq_inflight = false;
                    o.intx_sent = true;
                }
                TxKind::Cc => {}
            }
        }
        if let Some(v) = self.ep.borrow_mut().mgmt_done.take() {
            o.mgmt_done = Some(v);
            self.mgmt_busy = false;
            self.mgmt_holdoff = true;
        }
        if !self.irq_inflight && !o.msi_sent && !o.intx_sent && let Some(q) = self.irq_q.pop_front() {
            let t = match q {
                Irq::Msi(v) => self.msi_tlp(v),
                Irq::Msix { addr, data, func } => self.msix_tlp(addr, data, func),
                Irq::Intx { assert, pin } => Some(self.intx_tlp(assert, pin)),
                Irq::IntxPf { assert, pf } => Some(self.intx_pf_tlp(assert, pf)),
            };
            match t {
                Some(t) => {
                    self.ep.borrow_mut().tx.push_back(t);
                    self.irq_inflight = true;
                }
                None => o.msi_fail = true,
            }
        }
        // PTM Request (message code 0x52, Msg, Type 10100: local, terminates at the receiver; PCIe Base 6.0 Table 2-35): one per pulse of `ptm_req`
        if i.ptm_req && !self.ptm_req_prev && lnk_up {
            let hdr = vec![0x3400_0000, u32::from(self.cpl_id()) << 16 | 0x52, 0, 0];
            self.ep.borrow_mut().tx.push_back(TxReq { hdr, payload: vec![], kind: TxKind::Cc });
        }
        self.ptm_req_prev = i.ptm_req;
        let devctl = self.cfg_word(self.cfg.caps.dev_ctl());
        // function-level reset (PG213 `cfg_flr_in_process` / `cfg_flr_done`): Device Control bit 15 written 1 starts it; the
        // application resets its function and pulses `cfg_flr_done`; the engine then writes the seeded configuration space
        // back (which also clears the bit) and the in-process output falls
        if !self.flr_active && lnk_up && devctl & cfgspace::DEVCTL_FLR != 0 {
            self.flr_active = true;
            self.flr_restoring = None;
            self.irq_q.clear();
            self.host.borrow_mut().flr_active = true;
        }
        if self.flr_active {
            match self.flr_restoring {
                None if i.flr_done & 1 != 0 => {
                    let mut ep = self.ep.borrow_mut();
                    ep.reseed = true;
                    self.flr_restoring = Some(ep.reseeded);
                }
                Some(n) if self.ep.borrow().reseeded > n => {
                    self.flr_active = false;
                    self.flr_restoring = None;
                    let mut h = self.host.borrow_mut();
                    h.flr_active = false;
                    h.flr_count += 1;
                }
                _ => {}
            }
        }
        // multi-function core: the functions other than 0 run the same sequence (Device Control FLR written -> cfg_flr_in_process
        // bit -> the application pulses its done bit -> the function's registers return to their reset values); an FLR of PF0
        // takes its VFs along
        if let Some(m) = self.multi.clone() {
            while let Some(f) = m.borrow_mut().take_flr() {
                if self.fn_flr.len() <= f / 64 {
                    self.fn_flr.resize(f / 64 + 1, 0);
                }
                self.fn_flr[f / 64] |= 1 << (f % 64);
                self.irq_q.clear();
            }
            let nf = m.borrow().functions();
            for f in 1..nf {
                let word = if f < 64 { i.flr_done_mask } else { i.flr_done_hi.get(f / 64 - 1).copied().unwrap_or(0) };
                if word >> (f % 64) & 1 != 0 && self.fn_flr.get(f / 64).is_some_and(|w| w >> (f % 64) & 1 != 0) {
                    m.borrow_mut().reset_function(f);
                    self.fn_flr[f / 64] &= !(1 << (f % 64));
                }
            }
            if !self.flr_active && self.flr_pf0_seen {
                m.borrow_mut().reset_vfs(0);
            }
            self.flr_pf0_seen = self.flr_active;
        }
        // FLR guard: the application must pulse cfg_flr_done; a function that never does would hold the reset (and the host
        // waiting on it) forever, so the run stops with the reason after `flr_timeout` cycles (0 = unbounded)
        if self.flr_active {
            self.flr_cycles += 1;
            if self.cfg.flr_timeout != 0 && self.flr_cycles > self.cfg.flr_timeout {
                fatal.get_or_insert(format!(
                    "pcie4: FLR: the application did not pulse cfg_flr_done within {} user_clk cycles of cfg_flr_in_process rising \
                     (cfg_flr_done is required to end the reset; +PCIE4_FLR_TIMEOUT / FLR_TIMEOUT sets the bound, 0 = unbounded)",
                    self.cfg.flr_timeout
                ));
            }
        } else {
            self.flr_cycles = 0;
        }
        o.flr_in_process = self.flr_active;
        o.flr_fn = self.fn_flr[0] | u64::from(self.flr_active);
        o.flr_fn_hi = self.fn_flr[1..].to_vec();
        if !self.ext_tags_added && devctl >> 8 & 1 != 0 {
            self.ext_tags_added = true;
            self.free_tags.extend(32..=255u8);
        }

        // ---- CQ: next TLP (NP requests gated by the pcie_cq_np_req credit)
        // with straddle every TLP pending now goes into one continuous stream; without, one TLP at a time
        let mut np_delivered = 0u8;
        if self.cq_cur.is_empty() {
            let max = if self.cfg.straddle & STRADDLE_CQ != 0 { 8 } else { 1 };
            let mut batch: Vec<PendingCq> = Vec::new();
            while batch.len() < max {
                let hp = self.cq_p.front().map(|p| p.seq);
                let hn = self.cq_np.front().map(|p| p.seq);
                let np_ok = self.np_credit > np_delivered;
                let take_np = match (hp, hn) {
                    (_, None) => false,
                    (None, Some(_)) => np_ok,
                    (Some(p), Some(n)) => n < p && np_ok,
                };
                let next = if take_np { self.cq_np.pop_front() } else { self.cq_p.pop_front() };
                let Some(p) = next else { break };
                np_delivered += u8::from(take_np);
                batch.push(p);
            }
            let items: Vec<CqItem> = batch.iter().map(|p| p.item.clone()).collect();
            let fcs: Vec<(usize, u32, u32)> = batch.iter().map(|p| p.fc).collect();
            match stream_ends(&items, fcs, |x| self.cq_packer.pack_stream(x)) {
                Ok(b) => {
                    self.cq_cur = b;
                    self.cq_cur_hi = batch.first().map_or(0, |p| p.fn_hi);
                }
                Err(e) => {
                    fatal.get_or_insert(format!("pcie4: CQ pack: {e}"));
                }
            }
        }
        if !lnk_up {
            self.np_credit = 0;
        } else if i.cq_np_req != 0 && np_delivered == 0 {
            self.np_credit = (self.np_credit + if i.cq_np_req == 1 { 1 } else { 2 }).min(32);
        } else if i.cq_np_req == 0 {
            self.np_credit = self.np_credit.saturating_sub(np_delivered);
        }
        if self.rc_cur.is_empty() && !self.rc_q.is_empty() {
            let n = if self.cfg.straddle & (STRADDLE_RC | STRADDLE_RC4) != 0 { 8 } else { 1 };
            let batch: Vec<(RcItem, (usize, u32, u32))> = (0..n).map_while(|_| self.rc_q.pop_front()).collect();
            let items: Vec<RcItem> = batch.iter().map(|b| b.0.clone()).collect();
            let fcs = batch.iter().map(|b| b.1).collect();
            match stream_ends(&items, fcs, |x| self.rc_packer.pack_stream(x)) {
                Ok(b) => self.rc_cur = b,
                Err(e) => {
                    fatal.get_or_insert(format!("pcie4: RC pack: {e}"));
                }
            }
        }

        // ---- outputs for the next cycle
        let txq = self.ep.borrow().tx.len();
        self.cc_tready = lnk_up && (self.cc_mid || txq < self.tx_depth);
        self.rq_tready = lnk_up && (self.rq_mid || (txq < self.tx_depth && (self.cfg.client_tag || !self.free_tags.is_empty())));
        o.cc_tready = self.cc_tready;
        o.rq_tready = self.rq_tready;
        o.cq = self.cq_cur.front().map(|b| b.0.clone());
        o.cq_fn_hi = self.cq_cur_hi;
        o.ptm_resp = self.ptm_resp_q.pop_front();
        o.rc = self.rc_cur.front().map(|b| b.0.clone());
        o.rq_tag0 = self.tag_reports.pop_front();
        o.rq_seq0 = self.seq_reports.pop_front();
        o.rq_tag_av = if self.cfg.client_tag { 15 } else { self.free_tags.len().min(15) as u8 };
        let tc = self.ep.borrow().tx_credit;
        let av = |x: Option<u32>| x.map_or(15, |v| v.min(15) as u8);
        o.tfc_nph_av = if lnk_up { av(tc[1].hdr) } else { 0 };
        o.tfc_npd_av = if lnk_up { av(tc[1].data) } else { 0 };
        let fc = |c: &crate::ep::TxCredit| (c.hdr.map_or(0x80, |v| v.min(0x7f) as u16), c.data.map_or(0x800, |v| v.min(0x7ff) as u16));
        o.fc_tx_avail = if lnk_up { [fc(&tc[0]), fc(&tc[1]), fc(&tc[2])] } else { [(0, 0); 3] };
        o.cq_np_req_count = self.np_credit;
        o.lnk_up = lnk_up;
        o.phy_link_status = if lnk_up {
            3
        } else if i.sys_reset_n {
            1
        } else {
            0
        };
        (o.ltssm, o.neg_width, o.speed) = self.link_status(i.sys_reset_n);
        o.max_payload = ((devctl >> 5) & 7).min(3) as u8;
        o.max_read_req = ((devctl >> 12) & 7) as u8;
        let cmd = self.cfg_word(0x04);
        o.function_status = (cmd & 1 | (cmd >> 1 & 1) << 1 | (cmd >> 2 & 1) << 2 | (cmd >> 10 & 1) << 3) as u16;
        o.bus_number = (self.cpl_id() >> 8) as u8;
        o.rcb_status = (self.cfg_word(self.cfg.caps.link_ctl()) >> 3 & 1) as u8;
        if self.cfg.msi_enabled {
            let mc = self.cfg_word(cfgspace::MSI_CAP) >> 16;
            o.msi_enable = mc & 1 != 0;
            o.msi_mmenable = ((mc >> 4) & 7) as u8;
        }
        if self.cfg.msix_enabled {
            let mc = self.cfg_word(self.cfg.caps.msix) >> 16;
            o.msix_enable = mc >> 15 & 1 != 0;
            o.msix_mask = mc >> 14 & 1 != 0;
        }
        if let Some(m) = &self.multi {
            let m = m.borrow();
            // (the per-function vectors are the QDMA / XDMA shells' view, 256 functions at most; a larger core is read through `Host` / `MultiFn::state`)
            for f in 0..m.functions().min(256) {
                let st = m.state(f);
                o.fn_status.push(u16::from(st.io_en) | u16::from(st.mem_en) << 1 | u16::from(st.bme) << 2 | u16::from(st.intx_dis) << 3);
                o.fn_msix_enable.push(st.msix_enable);
                o.fn_msix_mask.push(st.msix_mask);
                o.fn_present.push(m.exists(f));
            }
        }
        let host_done = {
            let mut h = self.host.borrow_mut();
            let lines: Vec<String> = h.log.drain(..).collect();
            self.log.extend(lines);
            h.done
        };
        // the host program has ended: let its last TLPs reach the endpoint first (so both paths deliver the same sequence)
        let host_done = host_done.filter(|_| {
            self.drain += 1;
            if self.drain > 200_000 {
                return true;
            }
            match self.fast.as_ref() {
                Some(f) => self.drain > END_DRAIN && f.is_idle() && self.host.borrow().tx.is_empty() && self.ep.borrow().rx.is_empty(),
                None => self.drain > END_DRAIN,
            }
        });
        if let Some(mut p) = host_done {
            self.done = true;
            if self.intx_gated > 0 {
                self.log.push(format!("PCIE4: INTx Disable gated {} line change(s)", self.intx_gated));
            }
            if let Some(m) = &self.multi {
                let n = m.borrow().accesses;
                if n > 0 {
                    self.log.push(format!("PCIE4: {n} configuration TLP(s) served for functions other than 0"));
                }
            }
            if self.cfg.straddle != 0 {
                // straddle coverage, one line: beats the core sent that ended two or more TLPs (CQ, RC) and beats the application sent
                // that carry dwords of two TLPs (CC, RQ): `tools/pcie4/run_all.sh` requires CC / RQ > 0 for configurations whose
                // CC / RQ straddle is enabled and exercised
                self.log.push(format!(
                    "PCIE4: straddle coverage: CQ/RC beats with two or more TLP ends {} {}; CC/RQ beats with two TLPs CC {} RQ {}",
                    self.multi_end_beats[0], self.multi_end_beats[1], self.out_multi_tlp_beats[0], self.out_multi_tlp_beats[1]
                ));
            }
            if let Some(ch) = self.checker.as_mut() {
                // one verdict line, after the checker's: the host's PASS becomes FAIL on any protocol violation
                let verdict = self.log.iter().rposition(|l| l.starts_with("PCIE4: PASS (") || l.starts_with("PCIE4: FAIL ("));
                let verdict = verdict.map(|k| self.log.remove(k));
                ch.finish();
                self.report_violations();
                let ch = self.checker.as_ref().expect("checker");
                self.log.push(ch.summary());
                let n = ch.violations().len();
                match verdict {
                    Some(v) if n > 0 && v.starts_with("PCIE4: PASS (") => {
                        p = false;
                        let inner = v.trim_start_matches("PCIE4: PASS (").trim_end_matches(')');
                        self.log.push(format!("PCIE4: FAIL ({inner}, CHK-TL: {n} protocol violation(s))"));
                    }
                    Some(v) => self.log.push(v),
                    None => {}
                }
            }
            o.done = Some(p);
        }
        let quiet = self.is_quiet(i, &o);
        self.quiet_ticks = if quiet { self.quiet_ticks.saturating_add(1) } else { 0 };
        o.log = std::mem::take(&mut self.log);
        if let Some(f) = fatal {
            self.done = true;
            o.fatal = Some(f);
        }
        self.last_out = Outputs { log: Vec::new(), ..o.clone() };
        if self.trace_ep_rx.is_some() {
            self.stamp_trace();
        }
        o
    }

    /// Stamp the trace entries recorded during this tick with the current cycle.
    fn stamp_trace(&mut self) {
        let lens = {
            let h = self.host.borrow();
            let n = |v: &Option<Vec<_>>| v.as_ref().map_or(0, Vec::len);
            [
                n(&h.trace_tx),
                self.trace_ep_rx.as_ref().map_or(0, Vec::len),
                self.ep.borrow().trace_tx.as_ref().map_or(0, Vec::len),
                n(&h.trace_rx),
                n(&h.trace_rx_cfg),
            ]
        };
        for (s, l) in self.stamps.iter_mut().zip(lens) {
            s.resize(l, self.cycle);
        }
    }

    /// A TLP the endpoint engine received: to CQ (requests that hit a BAR), RC (completions), or handled here.
    fn receive(&mut self, t: TlTlp) -> Result<(), String> {
        if let Some(tr) = self.trace_ep_rx.as_mut() {
            tr.push((t.hdr.clone(), t.payload.clone()));
        }
        let f = tlp_fields(&t.hdr);
        let class = classify(f.fmt, f.type_);
        let fc = |c: usize| (c, 1u32, data_credits(t.payload.len()));
        if t.status != PKT_STATUS_GOOD as i32 {
            self.log.push(format!("pcie4: dropped a received TLP with status {:#x}: {:08x?}", t.status, t.hdr));
            let c = match class {
                Some(TlpClass::Posted) => 0,
                Some(TlpClass::NonPosted) => 1,
                _ => 2,
            };
            self.give_credits([fc(c)]);
            return Ok(());
        }
        match class {
            Some(TlpClass::Completion) => self.completion(t),
            Some(TlpClass::NonPosted) if f.type_ == 0b00101 && self.multi.is_some() => {
                // a configuration request for a function other than 0 (the composed path's encoding, see `Host::cfg_access`)
                self.give_credits([fc(1)]);
                let m = self.multi.clone().expect("multi");
                let cpl = serve_fn_cfg(&m, self.cpl_id(), &t, cfg_target_fn(&t, self.cpl_id()));
                self.ep.borrow_mut().tx.push_back(TxReq { hdr: cpl.hdr, payload: cpl.payload, kind: TxKind::Cc });
                Ok(())
            }
            Some(TlpClass::Posted) if f.type_ >> 3 == 0b10 => {
                // messages: the receive-message interface is not enabled, so the core consumes them (a PTM Response / ResponseD goes to the shell's PTM requester)
                if f.msg_code == 0x53 && self.cfg.ptm {
                    let data = t.hdr[0] >> 30 & 1 != 0;
                    let master = u64::from(t.hdr.get(2).copied().unwrap_or(0)) << 32 | u64::from(t.hdr.get(3).copied().unwrap_or(0));
                    self.ptm_resp_q.push_back((data, master, t.payload.first().copied().unwrap_or(0)));
                }
                self.give_credits([fc(0)]);
                Ok(())
            }
            Some(c) => {
                let np = c == TlpClass::NonPosted;
                let io = f.type_ == 0b00010;
                let rt = pcie4_axis::RequestType::from_fmt_type(f.fmt, f.type_, f.msg_code);
                let hit = match rt {
                    Some(r) if r.has_address() => {
                        let cfg = self.ep.borrow().cfg.clone();
                        match bar_decode(&self.cfg, &cfg, f.address, io) {
                            Some((b, a)) => Some((0u16, b, a)),
                            None => self.multi.as_ref().and_then(|m| m.borrow().decode(f.address, io)),
                        }
                    }
                    _ => None,
                };
                let Some((func, bar, aperture)) = hit else {
                    self.log.push(format!(
                        "pcie4: request {:08x?} hits no enabled BAR: {}",
                        t.hdr,
                        if np { "Unsupported Request completion" } else { "dropped" }
                    ));
                    self.give_credits([fc(if np { 1 } else { 0 })]);
                    if np {
                        let h = vec![
                            0x0a00_0000,
                            u32::from(self.cpl_id()) << 16 | 1 << 13 | 4, // Byte Count 4: an Unsupported Request completion carries no data (PCIe Base 6.0 2.2.9.1)
                            u32::from(f.requester_id) << 16 | u32::from(f.tag & 0xff) << 8 | (f.address & 0x7f) as u32,
                        ];
                        self.ep.borrow_mut().tx.push_back(TxReq { hdr: h, payload: vec![], kind: TxKind::Cc });
                    }
                    return Ok(());
                };
                let desc = cq_descriptor_from_tlp(&t.hdr, bar, aperture, func as u8).map_err(|e| format!("pcie4: CQ descriptor: {e}"))?;
                let item = CqItem {
                    desc,
                    payload: wire(&t.payload),
                    first_be: f.first_be,
                    last_be: f.last_be,
                    tph: None,
                    discontinue: false,
                };
                self.arrival += 1;
                let p = PendingCq { seq: self.arrival, item, fc: fc(if np { 1 } else { 0 }), fn_hi: (func >> 8) as u8 };
                if np { self.cq_np.push_back(p) } else { self.cq_p.push_back(p) }
                Ok(())
            }
            None => {
                self.log.push(format!("pcie4: dropped an unclassifiable TLP {:08x?}", t.hdr));
                Ok(())
            }
        }
    }

    /// A completion for one of the endpoint's requests: RC descriptor + payload (Split Completion Table match).
    fn completion(&mut self, t: TlTlp) -> Result<(), String> {
        let f = tlp_fields(&t.hdr);
        let tag = f.tag as u8;
        let fc = (2usize, 1u32, data_credits(t.payload.len()));
        let remaining = if f.byte_count == 0 { 4096 } else { u32::from(f.byte_count) };
        let (code, completed, lower) = match self.outstanding.get(&tag).copied() {
            None => (RcErrorCode::InvalidTag, false, u16::from(f.lower_addr)),
            Some(o) => {
                let lower = ((o.addr + u64::from(o.total.saturating_sub(remaining))) & 0xfff) as u16;
                if f.cpl_status != 0 {
                    (RcErrorCode::UrCaCrs, true, lower)
                } else if f.ep {
                    let here = (4 * t.payload.len() as u32).saturating_sub(u32::from(f.lower_addr & 3));
                    (RcErrorCode::Poisoned, here >= remaining, lower)
                } else if t.payload.is_empty() {
                    (RcErrorCode::NoDataOrByteCount, true, lower)
                } else if remaining > o.total || u16::from(f.lower_addr) != lower & 0x7f {
                    (if remaining > o.total { RcErrorCode::NoDataOrByteCount } else { RcErrorCode::AddressError }, true, lower)
                } else {
                    let here = (4 * t.payload.len() as u32).saturating_sub(u32::from(f.lower_addr & 3));
                    (RcErrorCode::Normal, here >= remaining, lower)
                }
            }
        };
        let d = rc_descriptor_from_tlp(&t.hdr, code, completed).map_err(|e| format!("pcie4: RC descriptor: {e}"))?;
        let mut rd = RcDesc::unpack(&d);
        rd.lower_addr = lower;
        let off = match self.cfg.rq_align {
            pcie4_axis::Alignment::DwordAligned => 0,
            pcie4_axis::Alignment::AddressAligned => {
                let m = if self.cfg.width == Width::W512 { 4 } else { self.cfg.width.dws() };
                usize::from(lower >> 2) % m
            }
        };
        let item = RcItem { desc: rd.pack(), payload: wire(&t.payload), payload_dw_offset: off, discontinue: false };
        self.rc_q.push_back((item, fc));
        if completed && self.outstanding.remove(&tag).is_some() && !self.cfg.client_tag {
            self.free_tags.push_back(tag);
        }
        Ok(())
    }

    /// A complete CC packet: the completion TLP to the engine.
    fn cc_complete(&mut self, item: pcie4_axis::CcItem) -> Result<(), String> {
        let hdr = tlp_from_cc_descriptor(&item.desc, self.cpl_id())
            .map_err(|e| format!("pcie4: s_axis_cc descriptor at cycle {}: {e}", self.cycle))?;
        let d = CcDesc::unpack(&item.desc);
        let dc = usize::from(d.dword_count);
        if item.payload.len() < dc {
            return Err(format!(
                "pcie4: s_axis_cc at cycle {}: Dword Count {dc} but {} payload DW(s)",
                self.cycle,
                item.payload.len()
            ));
        }
        if item.discontinue {
            self.log.push(format!("pcie4: s_axis_cc completion tag {:#x} discontinued: nullified", d.tag));
            return Ok(());
        }
        let payload = wire(&item.payload[..dc]);
        self.ep.borrow_mut().tx.push_back(TxReq { hdr, payload, kind: TxKind::Cc });
        Ok(())
    }

    /// A complete RQ packet: the request TLP to the engine (tag management, Split Completion Table entry).
    fn rq_complete(&mut self, item: pcie4_axis::RqItem) -> Result<(), String> {
        let rt = descriptor_request_type(&item.desc).map_err(|e| format!("pcie4: s_axis_rq descriptor: {e}"))?;
        let posted = rt == RequestType::MemWrite || rt.is_message();
        let dc = (item.desc[2] & 0x7ff) as usize;
        let tag = if posted || self.cfg.client_tag {
            rq_descriptor_tag(&item.desc)
        } else {
            let Some(t) = self.free_tags.pop_front() else {
                return Err(format!("pcie4: s_axis_rq at cycle {}: no free tag (tready was high)", self.cycle));
            };
            self.tag_reports.push_back(t);
            t
        };
        if item.discontinue {
            self.log.push("pcie4: s_axis_rq request discontinued: dropped".to_string());
            if !posted && !self.cfg.client_tag {
                self.free_tags.push_back(tag);
            }
            return Ok(());
        }
        let hdr = tlp_from_rq_descriptor(&item.desc, self.cpl_id(), tag, item.first_be, item.last_be)
            .map_err(|e| format!("pcie4: s_axis_rq descriptor at cycle {}: {e}", self.cycle))?;
        let has_data = rt.carries_data() || (rt.is_message() && dc > 0);
        let payload = if has_data {
            if item.payload.len() < dc {
                return Err(format!(
                    "pcie4: s_axis_rq at cycle {}: Dword Count {dc} but {} payload DW(s)",
                    self.cycle,
                    item.payload.len()
                ));
            }
            wire(&item.payload[..dc])
        } else {
            vec![]
        };
        if !posted {
            let addr = (u64::from(item.desc[1]) << 32 | u64::from(item.desc[0] & !3)) + first_byte_off(item.first_be);
            let total = match rt {
                RequestType::MemRead | RequestType::LockedRead => request_bytes(dc as u32, item.first_be, item.last_be),
                _ => 4,
            };
            if self.outstanding.insert(tag, Outst { addr, total }).is_some() {
                self.log.push(format!("pcie4: s_axis_rq reused outstanding tag {tag:#x}"));
            }
        }
        // A posted request always echoes its sequence number. A non-posted one echoes a non-zero number too: verilog-pcie's DMA
        // engine tags its reads seq_num = 32 | n, counts them in flight and stalls at its limit of 32 without the echo, and it
        // runs on the real hard block, so that echoes reads. PG213 only says posted; zero stays "not tracked"
        // (docs/ref/oss-verilog-pcie.md).
        let echo = posted || item.seq_num != 0;
        self.ep.borrow_mut().tx.push_back(TxReq { hdr, payload, kind: TxKind::Rq { seq: echo.then_some(item.seq_num) } });
        Ok(())
    }

    /// Nothing is open anywhere: no TLP queued, in transmission or awaiting its completion in either engine, the core's queues
    /// or the application's interfaces, and the bridge (if any) has no request open. See [`QUIET_TICKS`].
    fn is_quiet(&self, i: &Inputs, o: &Outputs) -> bool {
        let ep = self.ep.borrow();
        let hm = self.host.borrow();
        let bridge_idle = self.vfio.as_ref().is_none_or(|b| b.borrow().is_idle());
        self.cq_p.is_empty()
            && self.cq_np.is_empty()
            && self.cq_cur.is_empty()
            && self.rc_q.is_empty()
            && self.rc_cur.is_empty()
            && self.outstanding.is_empty()
            && self.irq_q.is_empty()
            && !self.irq_inflight
            && !self.flr_active
            && !self.cc_mid
            && !self.rq_mid
            && !self.mgmt_busy
            && !i.cc.tvalid
            && !i.rq.tvalid
            && o.cq.is_none()
            && o.rc.is_none()
            && ep.tx.is_empty()
            && ep.rx.is_empty()
            && ep.tx_done.is_empty()
            && ep.consume.is_empty()
            && ep.mgmt.is_none()
            && !ep.sending
            && hm.rx.is_empty()
            && !hm.sending
            // the fast path's queues and wires: TLPs the host sent, configuration requests/completions, TLPs in flight
            && hm.tx.is_empty()
            && ep.cfg_req.is_empty()
            && ep.cfg_cpl.is_empty()
            && self.fast.as_ref().is_none_or(FastLink::is_idle)
            && bridge_idle
    }

    /// Serve the vfio-user socket from the clock edge. While anything is open the poll never waits (every
    /// [`vfio::POLL_EVERY`] cycles); once [`QUIET_TICKS`] quiet cycles have passed it sleeps in `poll` for up to a millisecond,
    /// so a guest that is thinking costs no CPU, and wakes the moment the client sends something. Simulated time is never
    /// frozen: after each sleep [`vfio::IDLE_BURST`] cycles run, so an application's internal activity (a timer, a state
    /// machine that shows nothing on a port) still completes.
    fn pump_vfio(&mut self) -> Option<String> {
        let b = self.vfio.clone()?;
        let held = self.hold_link && !b.borrow().seen_access();
        let sleep = held || (self.quiet_ticks >= QUIET_TICKS && b.borrow().ready());
        let wait = if sleep {
            if self.idle_run > 0 {
                self.idle_run -= 1;
                return None;
            }
            self.idle_run = crate::vfio::IDLE_BURST;
            std::time::Duration::from_millis(1)
        } else {
            self.idle_run = 0;
            if !self.cycle.is_multiple_of(crate::vfio::POLL_EVERY) {
                return None;
            }
            std::time::Duration::ZERO
        };
        b.borrow_mut().poll(wait).err()
    }

    /// The MSI memory write for vector `v`, from the MSI capability the host programmed; `None` if MSI is disabled or the
    /// vector is not enabled (`cfg_interrupt_msi_fail`).
    fn msi_tlp(&self, v: u32) -> Option<TxReq> {
        if !self.cfg.msi_enabled {
            return None;
        }
        let b = cfgspace::MSI_CAP;
        let ctl = self.cfg_word(b) >> 16;
        let mme = (ctl >> 4) & 7;
        if ctl & 1 == 0 || v >= 1 << mme {
            return None;
        }
        let lo = self.cfg_word(b + 4) & !3;
        let hi = self.cfg_word(b + 8);
        let data = (self.cfg_word(b + 12) & 0xffff & !((1 << mme) - 1)) | v;
        let dw1 = u32::from(self.cpl_id()) << 16 | 0xf;
        let hdr = if hi != 0 { vec![0x6000_0001, dw1, hi, lo] } else { vec![0x4000_0001, dw1, lo] };
        Some(TxReq { hdr, payload: vec![data.swap_bytes()], kind: TxKind::Msi })
    }

    /// The MSI-X memory write the application asked for (`cfg_interrupt_msix_*`: the table is in its memory); `None` if MSI-X
    /// is disabled (`cfg_interrupt_msi_fail`).
    fn msix_tlp(&self, addr: u64, data: u32, func: u16) -> Option<TxReq> {
        // function 0 (and a single-function core): the engine's capability; other functions: their own (multifn.rs), with their
        // ARI routing ID as the requester
        let (enabled, rid) = match (&self.multi, func) {
            (Some(m), f) if f != 0 => (m.borrow().state(usize::from(f)).msix_enable, pcie4_axis::routing::routing_id(self.cpl_id() & 0xff00, f)),
            _ => (self.cfg_word(self.cfg.caps.msix) >> 31 != 0, self.cpl_id()),
        };
        if !self.cfg.msix_enabled || !enabled {
            return None;
        }
        let dw1 = u32::from(rid) << 16 | 0xf;
        let (hi, lo) = ((addr >> 32) as u32, addr as u32 & !3);
        let hdr = if hi != 0 { vec![0x6000_0001, dw1, hi, lo] } else { vec![0x4000_0001, dw1, lo] };
        Some(TxReq { hdr, payload: vec![data.swap_bytes()], kind: TxKind::Msi })
    }

    /// Assert_INTx (message code 0x20 + pin) or Deassert_INTx (0x24 + pin): a "local, terminate at receiver" message
    /// (Fmt 001, Type 10100) from the endpoint.
    /// The same message for PF `pf` (INTA), with the PF's ARI routing ID as the requester.
    fn intx_pf_tlp(&self, assert: bool, pf: u8) -> TxReq {
        let code = if assert { 0x20 } else { 0x24 };
        let rid = (self.cpl_id() & 0xff00) | u16::from(pf);
        TxReq { hdr: vec![0x3400_0000, u32::from(rid) << 16 | code, 0, 0], payload: vec![], kind: TxKind::Intx }
    }

    fn intx_tlp(&self, assert: bool, pin: u8) -> TxReq {
        let code = u32::from(if assert { 0x20 } else { 0x24 } + pin);
        let hdr = vec![0x3400_0000, u32::from(self.cpl_id()) << 16 | code, 0, 0];
        TxReq { hdr, payload: vec![], kind: TxKind::Intx }
    }
}
