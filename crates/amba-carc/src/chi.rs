// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Foreign modules of the pin-level CHI link (`amba::chi_fabric`): [`ChiFabricF`] (everything behind one RN-I interface: RN-F caches, HN-F
//! with Request Retry, SN-F memory, golden scoreboard, the pin monitor feeding the CHI checker and the run sequencing) and
//! [`ChiLinkMonitor`] (an independent flit / credit / `LINKACTIVE` monitor with its own checker on the same pins).
//!
//! The ports are named like the ports of an RN-I (`txreqflitv`, `rxdatflit`, `txlinkactivereq`...); the fabric drives what the RN-I receives
//! and reads what it transmits, so both connect to the same nets. Flits cross the pins as bit vectors packed with `amba::chi_pin` (E.b
//! Tables 13-6 .. 13-9: REQ 135, RSP 65, DAT 370 bits). `tools/amba/gen_coh.py` generates the shell from [`LINK`].

use amba::chi::{Ch, ChiCfg, Checker, Dir, Flit, LinkCfg};
use amba::chi_fabric::{ChanOut, ChiFabric, FabCfg, FabOut, N_CH, PinMon, RniOut};
use amba::chi_pin::{flit_width, pack, unpack};
use amba::chi_sys::{ChiFault, ChiSysCfg};
use carcilator_rt::foreign::{Foreign, Init, Io};

use crate::pins::{param, rd, wr};

/// (channel name, [`Ch`], `true` if the RN-I transmits it). The ports of channel `x` are `{tx|rx}x{flitpend,flitv,flit,lcrdv}`.
pub const CHANNELS: &[(&str, Ch, bool)] = &[("req", Ch::Req, true), ("rsp", Ch::Rsp, true), ("dat", Ch::Dat, true), ("rsp", Ch::Rsp, false), ("dat", Ch::Dat, false)];

pub fn flit_bits(ch: Ch) -> usize {
    flit_width(ch)
}

fn port_in(init: &Init<'_>, name: &str) -> usize {
    init.input_index(name).unwrap_or_else(|| panic!("amba: {}: no input port `{name}`", init.instance))
}

fn reset_n(io: &Io<'_>, i: usize) -> bool {
    io.input_u64(i) & 1 != 0 && !io.input_has_x(i)
}

fn bit(io: &Io<'_>, p: Option<usize>) -> bool {
    rd(io, p) & 1 != 0
}

fn read_flit(io: &Io<'_>, p: Option<usize>, ch: Ch) -> Flit {
    let Some(i) = p else { return Flit { ch, ..Flit::default() } };
    let b = io.input(i);
    let (v, u) = (b.val_plane(), b.unk_plane());
    let words: Vec<u64> = (0..v.len()).map(|k| v[k] & !u.get(k).copied().unwrap_or(0)).collect();
    unpack(ch, &words)
}

fn write_flit(io: &mut Io<'_>, p: Option<usize>, f: &Flit) {
    if let Some(i) = p {
        let w = pack(f);
        io.set_output_planes(i, &w, &vec![0u64; w.len()]);
    }
}

/// The pins of one RN-I interface, resolved by name; `None` = the shell does not have the port.
struct Link {
    flitpend: [[Option<usize>; N_CH]; 2],
    flitv: [[Option<usize>; N_CH]; 2],
    flit: [[Option<usize>; N_CH]; 2],
    lcrdv: [[Option<usize>; N_CH]; 2],
    txreq: Option<usize>,
    txack: Option<usize>,
    rxreq: Option<usize>,
    rxack: Option<usize>,
    txsactive: Option<usize>,
    rxsactive: Option<usize>,
}

impl Link {
    /// `drive_rx_side`: the module is the Home (drives what the RN-I receives); `monitor`: every port is an input.
    fn resolve(init: &Init<'_>, drive_rx_side: bool, monitor: bool) -> Link {
        let mut l = Link { flitpend: [[None; N_CH]; 2], flitv: [[None; N_CH]; 2], flit: [[None; N_CH]; 2], lcrdv: [[None; N_CH]; 2], txreq: None, txack: None, rxreq: None, rxack: None, txsactive: None, rxsactive: None };
        let get = |name: &str, own: bool, init: &Init<'_>| if own && !monitor { init.output_index(name) } else { init.input_index(name) };
        for &(n, ch, tx) in CHANNELS {
            let d = usize::from(!tx);
            let c = ch as usize;
            let dir = if tx { "tx" } else { "rx" };
            // flits of RX channels and credits of TX channels are driven by the Home; flits of TX channels and credits of RX channels by the RN-I
            let flit_own = drive_rx_side != tx;
            l.flitpend[d][c] = get(&format!("{dir}{n}flitpend"), flit_own, init);
            l.flitv[d][c] = get(&format!("{dir}{n}flitv"), flit_own, init);
            l.flit[d][c] = get(&format!("{dir}{n}flit"), flit_own, init);
            l.lcrdv[d][c] = get(&format!("{dir}{n}lcrdv"), !flit_own, init);
        }
        l.txreq = get("txlinkactivereq", !drive_rx_side, init);
        l.txack = get("txlinkactiveack", drive_rx_side, init);
        l.rxreq = get("rxlinkactivereq", drive_rx_side, init);
        l.rxack = get("rxlinkactiveack", !drive_rx_side, init);
        l.txsactive = get("txsactive", !drive_rx_side, init);
        l.rxsactive = get("rxsactive", drive_rx_side, init);
        l
    }

    fn read_rni(&self, io: &Io<'_>) -> RniOut {
        let mut r = RniOut::default();
        for c in [Ch::Req, Ch::Rsp, Ch::Dat] {
            let i = c as usize;
            r.tx[i] = ChanOut { pend: bit(io, self.flitpend[0][i]), v: bit(io, self.flitv[0][i]), flit: read_flit(io, self.flit[0][i], c) };
        }
        for c in [Ch::Rsp, Ch::Dat] {
            r.rx_lcrdv[c as usize] = bit(io, self.lcrdv[1][c as usize]);
        }
        r.txlinkactivereq = bit(io, self.txreq);
        r.rxlinkactiveack = bit(io, self.rxack);
        r.txsactive = bit(io, self.txsactive);
        r
    }

    fn read_fab(&self, io: &Io<'_>) -> FabOut {
        let mut f = FabOut::default();
        for c in [Ch::Rsp, Ch::Dat] {
            let i = c as usize;
            f.rx[i] = ChanOut { pend: bit(io, self.flitpend[1][i]), v: bit(io, self.flitv[1][i]), flit: read_flit(io, self.flit[1][i], c) };
        }
        for c in [Ch::Req, Ch::Rsp, Ch::Dat] {
            f.tx_lcrdv[c as usize] = bit(io, self.lcrdv[0][c as usize]);
        }
        f.rxlinkactivereq = bit(io, self.rxreq);
        f.txlinkactiveack = bit(io, self.txack);
        f.rxsactive = bit(io, self.rxsactive);
        f
    }

    fn drive_fab(&self, io: &mut Io<'_>, f: &FabOut) {
        for c in [Ch::Rsp, Ch::Dat] {
            let i = c as usize;
            wr(io, self.flitpend[1][i], u64::from(f.rx[i].pend));
            wr(io, self.flitv[1][i], u64::from(f.rx[i].v));
            write_flit(io, self.flit[1][i], &f.rx[i].flit);
        }
        for c in [Ch::Req, Ch::Rsp, Ch::Dat] {
            wr(io, self.lcrdv[0][c as usize], u64::from(f.tx_lcrdv[c as usize]));
        }
        wr(io, self.rxreq, u64::from(f.rxlinkactivereq));
        wr(io, self.txack, u64::from(f.txlinkactiveack));
        wr(io, self.rxsactive, u64::from(f.rxsactive));
    }
}

fn fault_of(init: &Init<'_>) -> Option<ChiFault> {
    let code = init.plusarg("AMBA_FAULT=").and_then(|v| v.parse::<i64>().ok()).unwrap_or(param(init, "FAULT", 0));
    match code {
        1 => Some(ChiFault::StaleData),
        2 => Some(ChiFault::IllegalState),
        3 => Some(ChiFault::MissingSnoop),
        4 => Some(ChiFault::CreditLeak),
        5 => Some(ChiFault::MissingCompAck),
        _ => None,
    }
}

/// The system behind one RN-I interface.
pub struct ChiFabricF {
    link: Link,
    fab: ChiFabric,
    aresetn: usize,
    rtl_done: Option<usize>,
    rtl_err: Option<usize>,
    rtl_ops: Option<usize>,
    rtl_checked: Option<usize>,
    out_viol: Option<usize>,
    out_done: Option<usize>,
    out_fail: Option<usize>,
    name: String,
    printed_v: usize,
    printed_e: usize,
    announced: bool,
    cyc: u64,
    debug: bool,
    last_dbg: String,
}

impl Foreign for ChiFabricF {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let n_rnf = param(init, "N_RNF", 2) as usize;
        let n_lines = param(init, "N_LINES", 8) as usize;
        let seed = init.plusarg("AMBA_SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(param(init, "SEED", 1) as u64);
        let mut sys = ChiSysCfg::new(n_rnf, true, n_lines, seed);
        sys.fault = fault_of(init);
        sys.issue_pct = param(init, "ISSUE_PCT", 20) as u32;
        sys.retry_pct = param(init, "RETRY_PCT", 4) as u32;
        sys.rnf_store_lines = param(init, "OWN_LO", (n_lines * 2 / 3) as i64) as usize;
        let ops = init.plusarg("AMBA_TXNS=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(param(init, "OPS", 3000) as u64);
        ChiFabricF {
            link: Link::resolve(init, true, false),
            fab: ChiFabric::new(FabCfg { sys, ops, stall: param(init, "STALL", 20_000) as u64 }),
            aresetn: port_in(init, "aresetn"),
            rtl_done: init.input_index("rtl_done"),
            rtl_err: init.input_index("rtl_err"),
            rtl_ops: init.input_index("rtl_ops"),
            rtl_checked: init.input_index("rtl_checked"),
            out_viol: init.output_index("violations"),
            out_done: init.output_index("done"),
            out_fail: init.output_index("fail"),
            name: init.instance.to_string(),
            printed_v: 0,
            printed_e: 0,
            announced: false,
            cyc: 0,
            debug: init.test_plusarg("CHI_DEBUG"),
            last_dbg: String::new(),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.link.drive_fab(io, &FabOut::default());
        wr(io, self.out_viol, 0);
        wr(io, self.out_done, 0);
        wr(io, self.out_fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let rni = self.link.read_rni(io);
        let done_in = bit(io, self.rtl_done);
        let rtl_err = bit(io, self.rtl_err);
        self.fab.clock(rn, &rni, done_in);
        if self.debug && rn {
            let d = format!(
                "rni: txreq={} rxack={} flits[{}{}{}] lcrd[{}{}] | fab: rxreq={} txack={} rx[{}{}] lcrd[{}{}{}] done_in={}",
                rni.txlinkactivereq as u8, rni.rxlinkactiveack as u8, rni.tx[0].v as u8, rni.tx[1].v as u8, rni.tx[3].v as u8, rni.rx_lcrdv[1] as u8, rni.rx_lcrdv[3] as u8,
                self.fab.out.rxlinkactivereq as u8, self.fab.out.txlinkactiveack as u8, self.fab.out.rx[1].v as u8, self.fab.out.rx[3].v as u8,
                self.fab.out.tx_lcrdv[0] as u8, self.fab.out.tx_lcrdv[1] as u8, self.fab.out.tx_lcrdv[3] as u8, done_in as u8
            );
            if d != self.last_dbg && self.cyc < 400 {
                io.print(&format!("CHI-DBG {} {d}\n", self.cyc));
            }
            self.last_dbg = d;
        }
        if self.debug && rn && self.cyc == 100_000 {
            io.print(&format!("CHI-DBG {} | pins: rni txreq {} rxack {} credits tx-req/rsp/dat from fab {:?}; fab rxreq {} txack {}\n", self.fab.describe(), rni.txlinkactivereq as u8, rni.rxlinkactiveack as u8, self.fab.out.tx_lcrdv, self.fab.out.rxlinkactivereq as u8, self.fab.out.txlinkactiveack as u8));
        }
        if self.debug && rn && self.cyc.is_multiple_of(20_000) {
            io.print(&format!("CHI-DBG cycle {} rnf_ops {} rtl_ops {} rtl_done {} pin_flits {} phase_done {} stalled {:?}\n", self.cyc, self.fab.sys.stats.ops, rd(io, self.rtl_ops), done_in, self.fab.rni_flits, self.fab.done(), self.fab.stalled));
        }
        if !rn {
            self.reset(io);
            return;
        }
        self.cyc += 1;
        self.link.drive_fab(io, &self.fab.out);
        for v in &self.fab.sys.ck.violations[self.printed_v..] {
            io.print(&format!("AMBA-CHI {}: VIOLATION {v}\n", self.name));
        }
        self.printed_v = self.fab.sys.ck.violations.len();
        for e in &self.fab.sys.errors[self.printed_e.min(self.fab.sys.errors.len())..] {
            io.print(&format!("AMBA-CHI {}: SCOREBOARD {e}\n", self.name));
        }
        self.printed_e = self.fab.sys.errors.len();
        let fail = self.fab.stalled.is_some() || self.fab.violations() > 0 || rtl_err;
        if self.fab.done() && !self.announced {
            self.announced = true;
            if let Some(why) = &self.fab.stalled {
                io.print(&format!("AMBA-CHI {}: STALLED {why} at cycle {}\n", self.name, self.cyc));
            }
            if !fail {
                let st = &self.fab.sys.stats;
                io.print(&format!(
                    "AMBA-CHI {}: CLEAN cycles={} rnf_ops={} snoops={} retries={} rtl_ops={} rtl_checked={} pin_flits={}\n",
                    self.name,
                    self.cyc,
                    st.ops,
                    st.snoops,
                    st.retries,
                    rd(io, self.rtl_ops),
                    rd(io, self.rtl_checked),
                    self.fab.rni_flits
                ));
            }
        }
        wr(io, self.out_viol, self.fab.violations() as u64);
        wr(io, self.out_done, u64::from(self.fab.done()));
        wr(io, self.out_fail, u64::from(fail));
    }
}

/// An independent monitor of the RN-I link: the pins only, its own checker, its own verdict.
pub struct ChiLinkMonitor {
    link: Link,
    mon: PinMon,
    ck: Checker,
    aresetn: usize,
    flush: Option<usize>,
    out_viol: Option<usize>,
    name: String,
    printed: usize,
    cyc: u64,
    flushed: bool,
}

impl Foreign for ChiLinkMonitor {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        ChiLinkMonitor {
            link: Link::resolve(init, false, true),
            mon: PinMon::default(),
            ck: Checker::new(ChiCfg::new(vec![LinkCfg { req_dir: Dir::AtoB }], 32)),
            aresetn: port_in(init, "aresetn"),
            flush: init.input_index("flush"),
            out_viol: init.output_index("violations"),
            name: init.instance.to_string(),
            printed: 0,
            cyc: 0,
            flushed: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        wr(io, self.out_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !reset_n(io, self.aresetn) {
            return;
        }
        self.cyc += 1;
        let (r, f) = (self.link.read_rni(io), self.link.read_fab(io));
        for e in self.mon.events(0, &r, &f) {
            self.ck.event(self.cyc, e);
        }
        if let Some(fl) = self.flush
            && rd(io, Some(fl)) & 1 != 0
            && !self.flushed
        {
            self.flushed = true;
            self.ck.finish();
            if self.ck.violations.is_empty() {
                io.print(&format!("AMBA-CHI {}: CLEAN link flits={} credits={}\n", self.name, self.mon.flits, self.mon.credits));
            }
        }
        for v in &self.ck.violations[self.printed..] {
            io.print(&format!("AMBA-CHI {}: VIOLATION {v}\n", self.name));
        }
        self.printed = self.ck.violations.len();
        wr(io, self.out_viol, self.ck.violations.len() as u64);
    }
}
