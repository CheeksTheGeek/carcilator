// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Node 1: the endpoint engine (the hard block's PL/DL/TL) in pass-through + FC-by-consumption mode (TL4), and the mailbox
//! through which the shell core talks to it. The engine lives inside its program's future, so the core never touches it:
//! it queues work in [`EpMail`] and the program services the mailbox between engine clocks.

use crate::cfg::CoreCfg;
use crate::cfgspace;
use pcievhost::bus::addr;
use pcievhost::consts::*;
use pcievhost::exec::{Port, Tick};
use pcievhost::node::Engine;
use pcievhost::tl::{classify, tlp_fields, TlTlp, TlpClass, CONFIG_TL_FC_BY_CONSUMPTION, CONFIG_TL_PASSTHROUGH};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

/// What a transmitted TLP was, for the report the core makes when the engine has issued it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxKind {
    /// A completion from CC.
    Cc,
    /// A request from RQ with its `seq_num` (posted requests only: PG213 4.4 echoes posted requests).
    Rq { seq: Option<u8> },
    /// An MSI or MSI-X memory write (`cfg_interrupt_msi_int`, `cfg_interrupt_msix_int`).
    Msi,
    /// An Assert_INTx / Deassert_INTx message (`cfg_interrupt_int`).
    Intx,
}

/// A TLP for the engine to send.
#[derive(Clone, Debug)]
pub struct TxReq {
    pub hdr: Vec<u32>,
    /// Wire-order payload DWs (big-endian packing of the wire bytes, as `send_raw_tlp` takes them).
    pub payload: Vec<u32>,
    pub kind: TxKind,
}

/// A `cfg_mgmt` access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MgmtReq {
    /// Byte address of the DW.
    pub addr: u32,
    pub write: Option<(u32, u8)>,
    /// `cfg_mgmt_debug_access`: write read-only bits too.
    pub debug: bool,
}

/// Transmit credit state of one class as the engine sees it: `None` = infinite.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TxCredit {
    pub hdr: Option<u32>,
    pub data: Option<u32>,
}

/// The shell core <-> endpoint program mailbox.
#[derive(Default)]
pub struct EpMail {
    /// Received TLPs (everything except the Type-0 configuration requests the engine services itself).
    pub rx: VecDeque<TlTlp>,
    /// TLPs to transmit, in order.
    pub tx: VecDeque<TxReq>,
    /// Issued TLPs (in issue order).
    pub tx_done: VecDeque<TxKind>,
    /// Receive credits to return: (class 0 P / 1 NP / 2 Cpl, header, data).
    pub consume: Vec<(usize, u32, u32)>,
    pub link_up: bool,
    /// The configuration space words 0x00..0x100, refreshed every engine clock after link-up.
    pub cfg: Vec<u32>,
    /// The completer/requester ID the engine captured from the host's configuration writes.
    pub cpl_id: u16,
    pub mgmt: Option<MgmtReq>,
    pub mgmt_done: Option<u32>,
    /// Transmit credits [P, NP, Cpl].
    pub tx_credit: [TxCredit; 3],
    /// The engine's absolute transmit flow-control counters per class [P, NP, Cpl]: `[header limit, header consumed, data limit,
    /// data consumed]` (limit 0 = infinite). The Intel P-tile shell reports them as `tx_cdts_limit_o`.
    pub tx_fc: [[u32; 4]; 3],
    /// Engine symbol clocks since reset (the program's view).
    pub clocks: u64,
    /// Function-level reset: the core sets this when the FLR sequence ends (`cfg_flr_done`); the program writes the seeded
    /// configuration space (values and masks) back and counts it in `reseeded`.
    pub reseed: bool,
    pub reseeded: u64,
    /// `cfg_dsn` as the application drives it; `dsn_dirty` asks the program to write the DSN capability's data words.
    pub dsn: u64,
    pub dsn_dirty: bool,
    /// An INTx line the application asserts (`cfg_interrupt_int` != 0): Status bit 3, Interrupt Status. `pm_state`: the PowerState last
    /// seen in PM Control/Status (a write of an unsupported state is undone).
    pub intx_pending: bool,
    pub pm_state: u32,
    /// Symbol clocks during which the program was inside `send_raw_tlp` (a TLP being transmitted); set by the program.
    pub sending: bool,
    /// Non-posted credits of the TLPs the TL callback delivered (header, data), cumulative.
    np_delivered: (u32, u32),
    /// Fast path: Type-0 configuration requests for the endpoint's configuration space, and the completions it made.
    pub cfg_req: VecDeque<TlTlp>,
    pub cfg_cpl: VecDeque<TlTlp>,
    /// Words of configuration space mirrored into `cfg` (a multi-function core mirrors up to the SR-IOV capability).
    pub snap_words: usize,
    /// Differential harness: every TLP the endpoint transmitted (header, payload), when `Some`.
    pub trace_tx: Option<Vec<(Vec<u32>, Vec<u32>)>>,
    /// The engine symbol clock the core is at (shared with the core; the engines run inside it).
    pub clk: Option<Rc<Cell<u64>>>,
    /// Differential harness: the engine symbol clock at which the transaction layer received each TLP (`trace_ep_rx` order).
    pub trace_rx_clk: Option<Vec<u64>>,
    /// The endpoint engine's LTSSM window (composed path; set when the engine starts).
    pub obs: Option<Rc<pcievhost::ltssm::LtssmObs>>,
    /// A rate change the core asks the endpoint to run (TS data-rate identifier; `Core::request_rate_change`).
    pub rate_req: Option<i32>,
    /// Rate changes the endpoint has completed.
    pub rate_changes: u64,
    /// The coding the endpoint engine runs now: `(128b/130b, flit mode)`, refreshed every engine clock after link-up.
    pub coding: (bool, bool),
    /// A speed change the endpoint asks for on its own account (TS data-rate identifier; `Core::request_autonomous_change`).
    pub auto_req: Option<i32>,
    /// A width change the endpoint asks for on its own account (`Core::request_autonomous_width`), and one the core asks it to run
    /// as the partner of the root complex's (`Host::change_width`).
    pub auto_width_req: Option<i32>,
    pub width_req: Option<i32>,
    /// Width changes the endpoint has completed.
    pub width_changes: u64,
    /// The Retrain Link bit of Link Control was written: the Target Link Speed of Link Control 2 (0 = none), for the core to pass on.
    pub cfg_retrain: Option<u32>,
    /// What the Link Status registers reflect: `(l0_entries, training)` (`cfgspace::sync_link_status`).
    ls_seen: (u32, bool),
}

/// Data credits (16-byte units) of a TLP with `dws` payload DWs.
pub fn data_credits(dws: usize) -> u32 {
    dws.div_ceil(4) as u32
}

/// Bring the link of `e` (one end, `host` the root complex) up to generation `speed` (1..=8) through the real LTSSM path, as the
/// `pcievhost-scenarios` `uc_gen*` programs do:
///
/// * Gen1: `init_link_gen` at 2.5 GT/s (Detect, Polling, Configuration, L0);
/// * Gen2: that, then `ltssm_change_rate` (L0 -> Recovery -> L0 at 5 GT/s; 8b/10b stays);
/// * Gen3 and up: `CONFIG_DATA_RATE_GENn` and `init_link_gen` at the target rate, which trains at Gen1 and diverts once
///   through Recovery: speed change, Recovery.Equalization phases 0..3 and the switch to 128b/130b (flit mode at Gen6+).
///
/// The skip-ordered-set interval is 20000 symbol times at Gen3+ on the root complex, as `uc_gen3`/`uc_gen4` configure it.
///
/// `own` is this end's speed capability and `settled` the lower of the two ends' (`CoreCfg::negotiated_gen`), which is where
/// the link settles. When both ends reach Gen3 the engines negotiate it themselves (each advertises its own rate in the TS data-rate
/// symbol and commits the minimum in Recovery). Below Gen3 the engine's `init_link_gen` has no speed change to hand a
/// higher-capable end over to (it would wait in Recovery for a partner that never comes), so both ends train as `settled`.
pub async fn train_link(e: &mut Engine, link_width: u32, own: u32, settled: u32, host: bool) {
    let speed = if settled >= 3 { own } else { settled };
    let (config, ts) = crate::cfg::rate_ids(speed);
    let w = link_width as i32;
    if speed >= 3 {
        if host {
            e.configure_pcie(CONFIG_ENABLE_SKIPS as i32, 20000);
        }
        e.configure_pcie(config, 0);
        e.init_link_gen(w, ts).await;
    } else {
        e.init_link_gen(w, TS_DATA_RATE_GEN1 as i32).await;
        if speed == 2 {
            e.ltssm_change_rate(ts).await;
        }
    }
}

/// The opt-in link options of `cfg` on engine `e` (before training): downward speed changes and width negotiation with its failed
/// lanes. Off by default: nothing is configured and the engine runs its C-exact path.
pub fn apply_link_opts(e: &mut Engine, cfg: &CoreCfg, endpoint: bool) {
    use pcievhost::link_opts as lo;
    if cfg.allow_downshift {
        e.configure_pcie(lo::CONFIG_TL_ALLOW_DOWNSHIFT, 1);
    }
    if cfg.negotiate_width {
        e.configure_pcie(lo::CONFIG_TL_NEGOTIATE_WIDTH, 1);
        if cfg.lane_fail != 0 {
            e.configure_pcie(pcievhost::pcie::CONFIG_GEN6_LANE_FAIL, cfg.lane_fail as i32);
        }
        if cfg.lane_reversal {
            e.configure_pcie(lo::CONFIG_TL_LANE_REVERSAL, 1);
        }
        if cfg.x12 {
            e.configure_pcie(lo::CONFIG_TL_X12, 1);
        }
    }
    if cfg.speed_ei {
        e.configure_pcie(lo::CONFIG_TL_SPEED_EI, 1);
        if endpoint && cfg.speed_fail_rate != 0 {
            e.configure_pcie(lo::CONFIG_TL_FAIL_RATE, cfg.speed_fail_rate as i32);
        }
    }
    if endpoint && cfg.autonomous {
        e.configure_pcie(lo::CONFIG_TL_AUTONOMOUS, cfg.caps.pcie as i32);
    }
}

/// The endpoint program: bring the link up, then service the mailbox each engine clock.
pub async fn endpoint(port: Port, mail: Rc<RefCell<EpMail>>, cfg: CoreCfg) {
    let mut e = Engine::new(port.clone());
    mail.borrow_mut().obs = Some(e.ltssm_x.obs.clone());
    e.initialise_pcie(Some(Box::new(|_, _| {})));
    let m = mail.clone();
    e.register_tl_callback(Box::new(move |t: TlTlp| {
        let f = tlp_fields(&t.hdr);
        let mut mb = m.borrow_mut();
        if classify(f.fmt, f.type_) == Some(TlpClass::NonPosted) {
            mb.np_delivered.0 = mb.np_delivered.0.wrapping_add(1);
            mb.np_delivered.1 = mb.np_delivered.1.wrapping_add(data_credits(t.payload.len()));
        }
        let now = mb.clk.as_ref().map_or(0, |c| c.get());
        if let Some(v) = mb.trace_rx_clk.as_mut() {
            v.push(now);
        }
        mb.rx.push_back(t);
    }));
    port.vwrite(addr::LINK_STATE, 0, false).await;
    let irq = Rc::new(Cell::new(0u32));
    let i2 = irq.clone();
    port.register_irq(Box::new(move |v| i2.set(i2.get() | (v & 4))));
    e.pcie_seed(1);
    cfgspace::seed(&mut e, &cfg, 0);
    e.configure_pcie(CONFIG_TL_PASSTHROUGH, 1);
    e.configure_pcie(CONFIG_TL_FC_BY_CONSUMPTION, 1);
    apply_link_opts(&mut e, &cfg, true);
    loop {
        e.send_os(IDL as i32).await;
        if irq.get() != 0 {
            break;
        }
    }
    train_link(&mut e, cfg.link_width, cfg.link_gen, cfg.negotiated_gen(), false).await;
    e.init_fc().await;
    // the engine counts received credits from 0; every NP credit it received that the TL callback did not deliver was a
    // Type-0 configuration request it serviced itself: those are returned here, the rest when the RTL takes the TLP
    let mut cfg_returned = (0u32, 0u32);
    mail.borrow_mut().link_up = true;
    loop {
        e.send_idle(1).await;
        if port.stopped() {
            return;
        }
        service(&mut e, &mail, &mut cfg_returned, &cfg);
        let req = mail.borrow_mut().rate_req.take();
        if let Some(rate) = req {
            e.ltssm_change_rate(rate).await;
            mail.borrow_mut().rate_changes += 1;
        }
        let auto = mail.borrow_mut().auto_req.take();
        if let Some(rate) = auto {
            // (the core checked Hardware Autonomous Speed Disable; the engine does again)
            if e.ltssm_autonomous_change(rate).await {
                mail.borrow_mut().rate_changes += 1;
            }
        }
        let (w, auto_w) = {
            let mut mb = mail.borrow_mut();
            (mb.width_req.take(), mb.auto_width_req.take())
        };
        if let Some(w) = w {
            e.ltssm_change_width(w, false).await;
            mail.borrow_mut().width_changes += 1;
        }
        if let Some(w) = auto_w
            && e.ltssm_autonomous_width(w).await
        {
            mail.borrow_mut().width_changes += 1;
        }
        let next = mail.borrow_mut().tx.pop_front();
        if let Some(t) = next {
            if let Some(tr) = mail.borrow_mut().trace_tx.as_mut() {
                tr.push((t.hdr.clone(), t.payload.clone()));
            }
            mail.borrow_mut().sending = true;
            e.send_raw_tlp(&t.hdr, &t.payload, false, false).await;
            let mut mb = mail.borrow_mut();
            mb.sending = false;
            mb.tx_done.push_back(t.kind);
            drop(mb);
            service(&mut e, &mail, &mut cfg_returned, &cfg);
        }
    }
}

fn mgmt_access(e: &mut Engine, mb: &mut EpMail) -> bool {
    let Some(r) = mb.mgmt.take() else { return false };
    let a = r.addr & 0xffc;
    let old = e.read_config_space(a);
    if let Some((v, be)) = r.write {
        let bytes: Vec<pcievhost::types::PktData> = v.to_le_bytes().iter().map(|&b| b.into()).collect();
        e.write_config_space_buf(a, &bytes, i32::from(be & 0xf), 0, 4, !r.debug);
    }
    mb.mgmt_done = Some(old);
    r.write.is_some()
}

fn service(e: &mut Engine, mail: &Rc<RefCell<EpMail>>, cfg_returned: &mut (u32, u32), cfg: &CoreCfg) {
    let mut mb = mail.borrow_mut();
    if std::mem::take(&mut mb.reseed) {
        cfgspace::seed_flr(e, cfg, mb.dsn);
        mb.reseeded += 1;
        mb.dsn_dirty = false;
        mb.ls_seen = (u32::MAX, false); // the registers are back at their reset values: refresh Link Status
    }
    if std::mem::take(&mut mb.dsn_dirty) && cfg.dsn_enabled {
        for (o, v) in cfgspace::dsn_words(mb.dsn) {
            e.write_config_space(o, v);
        }
    }
    let _ = cfgspace::filter_power_state(e, &mut mb.pm_state);
    let _ = cfgspace::set_intx_status(e, mb.intx_pending);
    // Link Status follows the LTSSM; a write of 1 to Retrain Link starts a retraining (the core passes it on)
    let mut seen = mb.ls_seen;
    cfgspace::sync_link_status(e, cfg.caps, &mut seen);
    mb.ls_seen = seen;
    if mb.cfg_retrain.is_none() && !seen.1 {
        mb.cfg_retrain = cfgspace::take_retrain(e, cfg.caps);
    }
    let np = FC_NONPOST as usize;
    let rx_h = e.flwcntl.rx_hdr_credits[0][np];
    let rx_d = e.flwcntl.rx_data_credits[0][np];
    let extra_h = rx_h.wrapping_sub(mb.np_delivered.0).wrapping_sub(cfg_returned.0);
    let extra_d = rx_d.wrapping_sub(mb.np_delivered.1).wrapping_sub(cfg_returned.1);
    if extra_h != 0 || extra_d != 0 {
        e.consume_credits(np, extra_h, extra_d);
        cfg_returned.0 = cfg_returned.0.wrapping_add(extra_h);
        cfg_returned.1 = cfg_returned.1.wrapping_add(extra_d);
    }
    for (t, h, d) in mb.consume.drain(..) {
        e.consume_credits(t, h, d);
    }
    mgmt_access(e, &mut mb);
    let n = mb.snap_words.max(cfgspace::SNAPSHOT_WORDS);
    mb.cfg.resize(n, 0);
    for i in 0..n {
        mb.cfg[i] = e.read_config_space(4 * i as u32);
    }
    mb.cpl_id = e.cpl_id as u16;
    let f = &e.flwcntl;
    for t in 0..3 {
        let (lh, ld) = (f.flow_cntl_hdr_credits[0][t], f.flow_cntl_data_credits[0][t]);
        mb.tx_fc[t] = [lh, f.tx_hdr_credits[0][t], ld, f.tx_data_credits[0][t]];
        mb.tx_credit[t] = TxCredit {
            hdr: if lh == 0 { None } else { Some(lh.wrapping_sub(f.tx_hdr_credits[0][t]) & 0xff) },
            data: if ld == 0 { None } else { Some(ld.wrapping_sub(f.tx_data_credits[0][t]) & 0xfff) },
        };
    }
    mb.coding = (e.usrconf.use_128b130b != 0, e.usrconf.flit_mode_enable != 0);
    mb.clocks += 1;
}

/// Is `t` a Type-0 configuration request (the engine services those itself)?
pub fn is_cfg0(t: &TlTlp) -> bool {
    let f = tlp_fields(&t.hdr);
    f.type_ == 0b00100 && f.fmt & 1 == 0
}

fn snapshot(e: &mut Engine, mb: &mut EpMail) {
    let n = mb.snap_words.max(cfgspace::SNAPSHOT_WORDS);
    mb.cfg.resize(n, 0);
    for i in 0..n {
        mb.cfg[i] = e.read_config_space(4 * i as u32);
    }
    mb.cpl_id = e.cpl_id as u16;
}

/// The engine's servicing of one Type-0 configuration request, without DL/PL (`utils.rs` ProcessInput, endpoint branch):
/// the completion as the engine builds it (a write's carries the completer ID from before the write). Returns the
/// completion and whether the configuration space changed.
fn cfg_serve(e: &mut Engine, t: &TlTlp) -> (TlTlp, bool) {
    let f = tlp_fields(&t.hdr);
    let addr = (f.address & 0xfff) as u32;
    let tc = t.hdr[0] & 0x0070_0000;
    let cid = (e.cpl_id as u32 & 0xffff) << 16;
    let id = u32::from(f.requester_id) << 16 | (f.tag as u32 & 0xff) << 8;
    if f.fmt & 2 == 0 {
        let v = e.read_config_space(addr);
        let hdr = vec![0x4a00_0001 | tc, cid | 4, id];
        (TlTlp { hdr, payload: vec![v.swap_bytes()], digest: None, status: 0 }, false)
    } else {
        e.cpl_id = (t.hdr.get(2).copied().unwrap_or(0) >> 16) as i32;
        let w = t.payload.first().copied().unwrap_or(0);
        let bytes: Vec<pcievhost::types::PktData> = w.to_be_bytes().iter().map(|&b| b.into()).collect();
        e.write_config_space_buf(addr, &bytes, i32::from(f.first_be), 0, 4, true);
        (TlTlp { hdr: vec![0x0a00_0000 | tc, cid | 4, id], payload: vec![], digest: None, status: 0 }, true)
    }
}

/// The endpoint program of the fast path: no link, only the configuration space (the engine's, seeded from the IP
/// configuration) and the `cfg_mgmt` port, serviced once per `user_clk`.
pub async fn endpoint_fast(port: Port, mail: Rc<RefCell<EpMail>>, cfg: CoreCfg) {
    let mut e = Engine::new(port.clone());
    cfgspace::seed(&mut e, &cfg, 0);
    snapshot(&mut e, &mut mail.borrow_mut());
    // Link Status 2 is written once the link is up (and again after a reset of the configuration space), with the equalization
    // bits the composed path's LTSSM sets when the link settles at Gen3 or higher (Recovery.Equalization runs there)
    let eq_done = cfg.negotiated_gen() >= 3;
    let mut ls2_written = false;
    loop {
        {
            let mut mb = mail.borrow_mut();
            let mut dirty = false;
            // function-level reset (`cfg_flr_done`) and `cfg_dsn`, as `service` does on the composed path
            if std::mem::take(&mut mb.reseed) {
                cfgspace::seed_flr(&mut e, &cfg, mb.dsn);
                mb.reseeded += 1;
                mb.dsn_dirty = false;
                ls2_written = false;
                dirty = true;
            }
            if mb.link_up && !ls2_written {
                cfgspace::write_link_status2(&mut e, cfg.caps, eq_done);
                ls2_written = true;
                dirty = true;
            }
            if std::mem::take(&mut mb.dsn_dirty) && cfg.dsn_enabled {
                for (o, v) in cfgspace::dsn_words(mb.dsn) {
                    e.write_config_space(o, v);
                }
                dirty = true;
            }
            dirty |= mgmt_access(&mut e, &mut mb);
            while let Some(t) = mb.cfg_req.pop_front() {
                let (cpl, changed) = cfg_serve(&mut e, &t);
                dirty |= changed;
                // (the completion is made before the filters below run, as the engine's own completion is on the composed path)
                dirty |= cfgspace::filter_power_state(&mut e, &mut mb.pm_state);
                mb.cfg_cpl.push_back(cpl);
            }
            dirty |= cfgspace::set_intx_status(&mut e, mb.intx_pending);
            if dirty {
                snapshot(&mut e, &mut mb);
            }
            mb.clocks += 1;
        }
        Tick::default().await;
        if port.stopped() {
            return;
        }
    }
}
