// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Foreign modules of the CHI coherent system on real flit pins (`amba::chi_nodes`): [`ChiRnfF`] (caching Request Node), [`ChiHnF`] (Home with
//! directory and Request Retry, one link end per Request Node plus one to the memory), [`ChiSnF`] (memory) and [`ChiMonitorF`] (the monitor on
//! every link: checker, data / single-writer scoreboard, run controller, verdict). Nothing but the flit, credit and `LINKACTIVE` pins connects
//! them; the golden scoreboard and the cache-state reports travel in the `CWorld` of `amba::chi_nodes`, shared by every instance with the same
//! `SYS` parameter.
//!
//! Port names of a link end (`PFX` = the prefix the shell gives it): `PFXtx{req,rsp,dat,snp}flit{pend,v,}` out and `...lcrdv` in for the channels the end
//! transmits, `PFXrx...flit{pend,v,}` in and `...lcrdv` out for the channels it receives, `PFXtxlinkactivereq` / `...ack`, `PFXrxlinkactivereq` / `...ack`,
//! `PFXtxsactive` / `rxsactive`. Flit widths are those of IHI0050 E.b Tables 13-6 .. 13-9 (REQ 135, RSP 65, SNP 96, DAT 370; `amba::chi_pin`).
//! An X or Z on `FLITV`, `FLITPEND`, `LCRDV`, `LINKACTIVE*` (and on the fields of a flit whose `FLITV` is set) is read as 0 (idle) by the nodes
//! and reported by the monitor as rule X-1 (`amba::chi::Rule::UnknownCtl`; model rule of PLAN.md D4); unknown data bits of a valid flit are carried.
//! `tools/amba/gen_chi.py` generates the shell.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use amba::chi::{Ch, Ev, Flit, St, Why};
use amba::chi_link::{ChanOut, LinkIn, LinkOut};
use amba::chi_nodes::*;
use amba::chi_pin::{flit_width, pack, unpack};
use carcilator_rt::foreign::{Foreign, Init, Io};

use crate::pins::{param, rd};

type Shared = Arc<Mutex<CWorld>>;

fn world(init: &Init<'_>) -> Shared {
    static W: OnceLock<Mutex<HashMap<i64, Shared>>> = OnceLock::new();
    let map = W.get_or_init(|| Mutex::new(HashMap::new()));
    let (sys, n_rnf, n_lines) = (param(init, "SYS", 0), param(init, "N_RNF", 1) as usize, param(init, "N_LINES", 8) as usize);
    let mut g = map.lock().unwrap_or_else(|e| e.into_inner());
    g.entry(sys).or_insert_with(|| Arc::new(Mutex::new(CWorld::new(n_rnf, n_lines)))).clone()
}

fn lock(w: &Shared) -> MutexGuard<'_, CWorld> {
    w.lock().unwrap_or_else(|e| e.into_inner())
}

fn port_in(init: &Init<'_>, name: &str) -> usize {
    init.input_index(name).unwrap_or_else(|| panic!("amba: {}: no input port `{name}`", init.instance))
}

fn reset_n(io: &Io<'_>, i: usize) -> bool {
    io.input_u64(i) & 1 != 0 && !io.input_has_x(i)
}

fn chname(c: Ch) -> &'static str {
    match c {
        Ch::Req => "req",
        Ch::Rsp => "rsp",
        Ch::Snp => "snp",
        Ch::Dat => "dat",
    }
}

fn fault_code(init: &Init<'_>) -> u32 {
    init.plusarg("AMBA_FAULT=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(param(init, "FAULT", 0) as u32)
}

fn seed_of(init: &Init<'_>) -> u64 {
    // `+AMBA_SEED=n` moves the seed of every instance by 977 * n and keeps the instances apart: each has its own `SEED` parameter (the generator gives the managers
    // 11 + 7 i), and one seed for all of them would make the managers issue the same operations at the same time
    let base = param(init, "SEED", 1) as u64;
    init.plusarg("AMBA_SEED=").and_then(|v| v.parse::<u64>().ok()).map_or(base, |n| base + 977 * n)
}

/// A single-bit input; an unknown bit reads 0 (the monitor reports it).
fn bit(io: &Io<'_>, p: Option<usize>) -> bool {
    p.is_some_and(|i| io.input_u64(i) & 1 != 0 && !io.input_has_x(i))
}

fn wbit(io: &mut Io<'_>, p: Option<usize>, v: bool) {
    if let Some(i) = p {
        io.set_output(i, u64::from(v));
    }
}

/// The bit range of the data field of a flit (carried when unknown, not an error).
fn data_range(ch: Ch) -> Option<(usize, usize)> {
    (ch == Ch::Dat).then_some((114, 370))
}

/// (value words with unknown bits read as 0, unknown plane words).
fn planes(io: &Io<'_>, i: usize, width: usize) -> (Vec<u64>, Vec<u64>) {
    let b = io.input(i);
    let (v, u) = (b.val_plane(), b.unk_plane());
    let n = width.div_ceil(64);
    let u: Vec<u64> = (0..n).map(|k| u.get(k).copied().unwrap_or(0)).collect();
    let v: Vec<u64> = (0..n).map(|k| v.get(k).copied().unwrap_or(0) & !u[k]).collect();
    (v, u)
}

fn bits_set(u: &[u64], lo: usize, hi: usize) -> bool {
    (lo..hi).any(|p| u.get(p / 64).copied().unwrap_or(0) >> (p % 64) & 1 != 0)
}

/// A flit read from its pins: the unpacked flit (unknown bits as 0, unknown data bits in `xd`) and whether a field other than data has unknown bits.
fn read_flit(io: &Io<'_>, p: Option<usize>, ch: Ch) -> (Flit, bool) {
    let Some(i) = p else { return (Flit { ch, ..Flit::default() }, false) };
    let w = flit_width(ch);
    let (v, u) = planes(io, i, w);
    let mut f = unpack(ch, &v);
    let (lo, hi) = data_range(ch).unwrap_or((w, w));
    f.xd = unpack(ch, &u).data;
    if ch != Ch::Dat {
        f.xd = [0; 4];
    }
    let ctrl_x = bits_set(&u, 0, lo) || bits_set(&u, hi, w);
    (f, ctrl_x)
}


fn write_flit(io: &mut Io<'_>, p: Option<usize>, f: &Flit) {
    if let Some(i) = p {
        let w = pack(f);
        let u = pack(&Flit { ch: f.ch, data: f.xd, ..Flit::default() });
        io.set_output_planes(i, &w, &u);
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// one link end

struct End {
    tx_en: [bool; 4],
    rx_en: [bool; 4],
    tpend: [Option<usize>; 4],
    tv: [Option<usize>; 4],
    tflit: [Option<usize>; 4],
    tcr: [Option<usize>; 4],
    rpend: [Option<usize>; 4],
    rv: [Option<usize>; 4],
    rflit: [Option<usize>; 4],
    rcr: [Option<usize>; 4],
    txreq: Option<usize>,
    txack: Option<usize>,
    rxreq: Option<usize>,
    rxack: Option<usize>,
    txsact: Option<usize>,
    rxsact: Option<usize>,
}

impl End {
    fn resolve(init: &Init<'_>, p: &str, tx: &[Ch], rx: &[Ch]) -> End {
        let mut e = End {
            tx_en: [false; 4],
            rx_en: [false; 4],
            tpend: [None; 4],
            tv: [None; 4],
            tflit: [None; 4],
            tcr: [None; 4],
            rpend: [None; 4],
            rv: [None; 4],
            rflit: [None; 4],
            rcr: [None; 4],
            txreq: init.output_index(&format!("{p}txlinkactivereq")),
            txack: init.input_index(&format!("{p}txlinkactiveack")),
            rxreq: init.input_index(&format!("{p}rxlinkactivereq")),
            rxack: init.output_index(&format!("{p}rxlinkactiveack")),
            txsact: init.output_index(&format!("{p}txsactive")),
            rxsact: init.input_index(&format!("{p}rxsactive")),
        };
        for &c in tx {
            let (i, n) = (c as usize, chname(c));
            e.tx_en[i] = true;
            e.tpend[i] = init.output_index(&format!("{p}tx{n}flitpend"));
            e.tv[i] = init.output_index(&format!("{p}tx{n}flitv"));
            e.tflit[i] = init.output_index(&format!("{p}tx{n}flit"));
            e.tcr[i] = init.input_index(&format!("{p}tx{n}lcrdv"));
        }
        for &c in rx {
            let (i, n) = (c as usize, chname(c));
            e.rx_en[i] = true;
            e.rpend[i] = init.input_index(&format!("{p}rx{n}flitpend"));
            e.rv[i] = init.input_index(&format!("{p}rx{n}flitv"));
            e.rflit[i] = init.input_index(&format!("{p}rx{n}flit"));
            e.rcr[i] = init.output_index(&format!("{p}rx{n}lcrdv"));
        }
        e
    }

    fn read(&self, io: &Io<'_>) -> LinkIn {
        let mut l = LinkIn::default();
        for c in Ch::ALL {
            let i = c as usize;
            if self.rx_en[i] {
                let v = bit(io, self.rv[i]);
                let (flit, ctrl_x) = read_flit(io, self.rflit[i], c);
                l.rx[i] = ChanOut { pend: bit(io, self.rpend[i]), v: v && !ctrl_x, flit };
            }
            if self.tx_en[i] {
                l.tx_lcrdv[i] = bit(io, self.tcr[i]);
            }
        }
        l.rxlinkactivereq = bit(io, self.rxreq);
        l.txlinkactiveack = bit(io, self.txack);
        l.rxsactive = bit(io, self.rxsact);
        l
    }

    fn drive(&self, io: &mut Io<'_>, o: &LinkOut) {
        for c in Ch::ALL {
            let i = c as usize;
            if self.tx_en[i] {
                wbit(io, self.tpend[i], o.tx[i].pend);
                wbit(io, self.tv[i], o.tx[i].v);
                write_flit(io, self.tflit[i], &o.tx[i].flit);
            }
            if self.rx_en[i] {
                wbit(io, self.rcr[i], o.rx_lcrdv[i]);
            }
        }
        wbit(io, self.txreq, o.txlinkactivereq);
        wbit(io, self.rxack, o.rxlinkactiveack);
        wbit(io, self.txsact, o.txsactive);
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// RN-F

/// A percentage given as a plusarg (`+CHI_DMT=50`) or as a module parameter.
fn pct_arg(init: &Init<'_>, plus: &str, param_name: &str) -> u32 {
    init.plusarg(plus).and_then(|v| v.parse::<u32>().ok()).unwrap_or(param(init, param_name, 0) as u32).min(100)
}

pub struct ChiRnfF {
    w: Shared,
    n: RnF,
    end: End,
    aresetn: usize,
}

impl Foreign for ChiRnfF {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let idx = param(init, "IDX", 0) as usize;
        let cfg = RnFCfg {
            idx,
            n_lines: param(init, "N_LINES", 8) as usize,
            store_lines: param(init, "STORE_LINES", 5) as usize,
            issue_pct: param(init, "ISSUE_PCT", 20) as u32,
            seed: seed_of(init) + 17 * idx as u64,
            fault: fault_code(init),
            excl_pct: pct_arg(init, "CHI_EXCL=", "EXCL_PCT"),
            atomic_pct: pct_arg(init, "CHI_ATOMIC=", "ATOMIC_PCT"),
            dvm_pct: pct_arg(init, "CHI_DVM=", "DVM_PCT"),
        };
        ChiRnfF { w: world(init), n: RnF::new(cfg), end: End::resolve(init, "", &[Ch::Req, Ch::Rsp, Ch::Dat], &[Ch::Rsp, Ch::Dat, Ch::Snp]), aresetn: port_in(init, "aresetn") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.end.drive(io, &LinkOut::default());
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let inp = self.end.read(io);
        self.n.clock(&mut lock(&self.w), rn, &inp);
        let out = if rn { self.n.out.clone() } else { LinkOut::default() };
        self.end.drive(io, &out);
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// HN-F

pub struct ChiHnF {
    w: Shared,
    n: HnF,
    ends: Vec<End>,
    aresetn: usize,
}

impl Foreign for ChiHnF {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let n_rn = param(init, "N_RN", 2) as usize;
        let cfg = HnFCfg {
            n_rn,
            n_rnf: param(init, "N_RNF", 1) as usize,
            n_lines: param(init, "N_LINES", 8) as usize,
            retry_pct: param(init, "RETRY_PCT", 4) as u32,
            dmt_pct: pct_arg(init, "CHI_DMT=", "DMT_PCT"),
            dct_pct: pct_arg(init, "CHI_DCT=", "DCT_PCT"),
            dwt_pct: pct_arg(init, "CHI_DWT=", "DWT_PCT"),
            fwd_mask: param(init, "FWD_MASK", 0) as u32,
            seed: seed_of(init) + 1000,
            fault: fault_code(init),
        };
        // links 0..n_rn: Request Nodes (this end is the Home: receives REQ); the last link: to the SN-F (this end sends REQ)
        let mut ends: Vec<End> = (0..n_rn).map(|i| End::resolve(init, &format!("l{i}_"), &[Ch::Rsp, Ch::Dat, Ch::Snp], &[Ch::Req, Ch::Rsp, Ch::Dat])).collect();
        ends.push(End::resolve(init, &format!("l{n_rn}_"), &[Ch::Req, Ch::Dat], &[Ch::Rsp, Ch::Dat]));
        ChiHnF { w: world(init), n: HnF::new(cfg), ends, aresetn: port_in(init, "aresetn") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        for e in &self.ends {
            e.drive(io, &LinkOut::default());
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let ins: Vec<LinkIn> = self.ends.iter().map(|e| e.read(io)).collect();
        self.n.clock(&mut lock(&self.w), rn, &ins);
        for (l, e) in self.ends.iter().enumerate() {
            let out = if rn { self.n.out[l].clone() } else { LinkOut::default() };
            e.drive(io, &out);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// SN-F

pub struct ChiSnF {
    w: Shared,
    n: SnF,
    end: End,
    aresetn: usize,
}

impl Foreign for ChiSnF {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = SnFCfg { n_lines: param(init, "N_LINES", 8) as usize, seed: seed_of(init) + 2000, fault: fault_code(init) };
        ChiSnF { w: world(init), n: SnF::new(cfg), end: End::resolve(init, "", &[Ch::Rsp, Ch::Dat], &[Ch::Req, Ch::Dat]), aresetn: port_in(init, "aresetn") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.end.drive(io, &LinkOut::default());
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let inp = self.end.read(io);
        self.n.clock(&mut lock(&self.w), rn, &inp);
        let out = if rn { self.n.out.clone() } else { LinkOut::default() };
        self.end.drive(io, &out);
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the monitor

/// The nets of one direction of one link (`l{i}{a|b}_...`): the channels' flit pins and credits, the `LINKACTIVE` pair, `SACTIVE`.
struct Dirn {
    pend: [Option<usize>; 4],
    v: [Option<usize>; 4],
    flit: [Option<usize>; 4],
    lcrdv: [Option<usize>; 4],
    req: Option<usize>,
    ack: Option<usize>,
    sact: Option<usize>,
}

impl Dirn {
    fn resolve(init: &Init<'_>, link: usize, side: char) -> Dirn {
        let mut d = Dirn { pend: [None; 4], v: [None; 4], flit: [None; 4], lcrdv: [None; 4], req: None, ack: None, sact: None };
        let p = format!("l{link}{side}_");
        for c in Ch::ALL {
            let (i, n) = (c as usize, chname(c));
            d.pend[i] = init.input_index(&format!("{p}{n}_flitpend"));
            d.v[i] = init.input_index(&format!("{p}{n}_flitv"));
            d.flit[i] = init.input_index(&format!("{p}{n}_flit"));
            d.lcrdv[i] = init.input_index(&format!("{p}{n}_lcrdv"));
        }
        d.req = init.input_index(&format!("{p}lareq"));
        d.ack = init.input_index(&format!("{p}laack"));
        d.sact = init.input_index(&format!("{p}sact"));
        d
    }

    /// (flits the sender drives, credits the receiver pulses, request, acknowledge); unknown values are read as idle / 0 and named in `x`.
    fn read(&self, io: &Io<'_>, link: usize, side: char, x: &mut Vec<Ev>) -> ([ChanOut; 4], [bool; 4], bool, bool) {
        let mut tx: [ChanOut; 4] = Default::default();
        let mut cr = [false; 4];
        let flag = |what: String, x: &mut Vec<Ev>| x.push(Ev::Unknown { link, what });
        for c in Ch::ALL {
            let i = c as usize;
            let n = chname(c);
            if let Some(pi) = self.pend[i] {
                if io.input_has_x(pi) {
                    flag(format!("l{link}{side} {n} flitpend"), x);
                }
                tx[i].pend = bit(io, Some(pi));
            }
            if let Some(vi) = self.v[i] {
                if io.input_has_x(vi) {
                    flag(format!("l{link}{side} {n} flitv"), x);
                } else if bit(io, Some(vi)) {
                    let (f, ctrl_x) = read_flit(io, self.flit[i], c);
                    if ctrl_x {
                        flag(format!("l{link}{side} {n} flit (field of a valid flit)"), x);
                    } else {
                        tx[i].v = true;
                        tx[i].flit = f;
                    }
                }
            }
            if let Some(li) = self.lcrdv[i] {
                if io.input_has_x(li) {
                    flag(format!("l{link}{side} {n} lcrdv"), x);
                }
                cr[i] = bit(io, Some(li));
            }
        }
        for (p, what) in [(self.req, "linkactivereq"), (self.ack, "linkactiveack"), (self.sact, "sactive")] {
            if let Some(pi) = p
                && io.input_has_x(pi)
            {
                flag(format!("l{link}{side} {what}"), x);
            }
        }
        (tx, cr, bit(io, self.req), bit(io, self.ack))
    }
}

/// The RTL cache-state report port of one RTL RN-F (`rf{k}_rep_*`).
struct RepPort {
    link: usize,
    v: usize,
    kind: usize,
    line: usize,
    from: usize,
    to: usize,
    opc: usize,
    resp: usize,
    dat: usize,
    dngsd: usize,
    txn: usize,
    mask: usize,
    data: usize,
    fnid: usize,
    ftxn: usize,
}

fn st_of(c: u64) -> St {
    match c {
        1 => St::UC,
        2 => St::UD,
        3 => St::SC,
        4 => St::SD,
        5 => St::UCE,
        _ => St::I,
    }
}

pub struct ChiMonitorF {
    w: Shared,
    mon: ChiMon,
    links: Vec<(Dirn, Dirn)>,
    reps: Vec<RepPort>,
    aresetn: usize,
    flush: Option<usize>,
    rtl_done: Option<usize>,
    rtl_err: Option<usize>,
    rtl_ops: Option<usize>,
    rtl_checked: Option<usize>,
    n_rtl: usize,
    out_viol: Option<usize>,
    out_done: Option<usize>,
    out_fail: Option<usize>,
    name: String,
    printed_v: usize,
    printed_e: usize,
    announced: bool,
    flushed: bool,
    /// forwarding snoops (DCT) and SnpDVMOp the RTL RN-Fs answered, as they reported them
    rtl_dct: u64,
    rtl_dvm: u64,
}

fn word32(io: &Io<'_>, p: Option<usize>, k: usize) -> u64 {
    let Some(i) = p else { return 0 };
    let v = io.input(i).val_plane().to_vec();
    v.get(k / 2).copied().unwrap_or(0) >> (32 * (k % 2)) & 0xFFFF_FFFF
}

impl Foreign for ChiMonitorF {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let n_links = param(init, "N_LINKS", 3) as usize;
        let n_model = param(init, "N_RNF_MODEL", 1) as usize;
        let n_rtl_rnf = param(init, "N_RTL_RNF", 0) as usize;
        let cfg = MonCfg {
            n_links,
            ops_target: init.plusarg("AMBA_TXNS=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(param(init, "OPS", 3000) as u64),
            quiet: param(init, "QUIET", 100) as u64,
            max_cycles: param(init, "MAX_CYCLES", 3_000_000) as u64,
            fault: fault_code(init),
            // the links that receive SnpDVMOp: the RN-F models, and the RTL RN-Fs when the Home is told to send them to those too
            dvm_links: ((1u32 << n_model.min(31)) - 1) | if param(init, "DVM_RTL", 0) != 0 { ((1u32 << n_rtl_rnf.min(31)) - 1) << n_model.min(31) } else { 0 },
        };
        let mut cfg = cfg;
        if n_model == 0 {
            cfg.ops_target = 0;
        }
        let reps = (0..n_rtl_rnf)
            .map(|k| {
                let g = |n: &str| port_in(init, &format!("rf{k}_rep_{n}"));
                RepPort {
                    link: n_model + k,
                    v: g("v"),
                    kind: g("kind"),
                    line: g("line"),
                    from: g("from"),
                    to: g("to"),
                    opc: g("opc"),
                    resp: g("resp"),
                    dat: g("dat"),
                    dngsd: g("dngsd"),
                    txn: g("txn"),
                    mask: g("mask"),
                    data: g("data"),
                    fnid: g("fnid"),
                    ftxn: g("ftxn"),
                }
            })
            .collect();
        ChiMonitorF {
            w: world(init),
            mon: ChiMon::new(cfg),
            links: (0..n_links).map(|l| (Dirn::resolve(init, l, 'a'), Dirn::resolve(init, l, 'b'))).collect(),
            reps,
            aresetn: port_in(init, "aresetn"),
            flush: init.input_index("flush"),
            rtl_done: init.input_index("rtl_done"),
            rtl_err: init.input_index("rtl_err"),
            rtl_ops: init.input_index("rtl_ops"),
            rtl_checked: init.input_index("rtl_checked"),
            n_rtl: param(init, "N_RTL", 1) as usize,
            out_viol: init.output_index("violations"),
            out_done: init.output_index("done"),
            out_fail: init.output_index("fail"),
            name: init.instance.to_string(),
            printed_v: 0,
            printed_e: 0,
            announced: false,
            flushed: false,
            rtl_dct: 0,
            rtl_dvm: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        wr(io, self.out_viol, 0);
        wr(io, self.out_done, 0);
        wr(io, self.out_fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        if !rn {
            let mut w = lock(&self.w);
            self.mon.clock(&mut w, false, &[], Vec::new(), false);
            return;
        }
        // the pins of every link
        let mut x = Vec::new();
        let ends: Vec<(LinkOut, LinkOut)> = self
            .links
            .iter()
            .enumerate()
            .map(|(l, (a, b))| {
                let (atx, acr, areq, aack) = a.read(io, l, 'a', &mut x);
                let (btx, bcr, breq, back) = b.read(io, l, 'b', &mut x);
                (
                    LinkOut { tx: atx, rx_lcrdv: bcr, txlinkactivereq: areq, rxlinkactiveack: back, txsactive: true },
                    LinkOut { tx: btx, rx_lcrdv: acr, txlinkactivereq: breq, rxlinkactiveack: aack, txsactive: true },
                )
            })
            .collect();
        let (rdone, rerr) = (rd(io, self.rtl_done), rd(io, self.rtl_err));
        let all_done = (0..self.n_rtl).all(|k| rdone >> k & 1 != 0);
        let rtl_err = (0..self.n_rtl).any(|k| rerr >> k & 1 != 0);
        let mut w = lock(&self.w);
        // the cache-state reports of the RTL RN-Fs become world updates and reports of the previous edge (their registers changed then)
        let c = self.mon.cyc + 1;
        for r in &self.reps {
            if rd(io, Some(r.v)) & 1 == 0 || io.input_has_x(r.v) {
                continue;
            }
            let (kind, line) = (rd(io, Some(r.kind)), rd(io, Some(r.line)) as usize);
            let (from, to) = (st_of(rd(io, Some(r.from))), st_of(rd(io, Some(r.to))));
            let (opc, resp) = (rd(io, Some(r.opc)) as u8, rd(io, Some(r.resp)) as u8);
            let id = 1 + r.link as u16;
            let mut data = [0u64; 8];
            for (k, d) in data.iter_mut().enumerate() {
                let v = io.input(r.data).val_plane().to_vec();
                *d = v.get(k).copied().unwrap_or(0);
            }
            if kind == 3 {
                // a SnpDVMOp answered: no cache event
                self.rtl_dvm += 1;
                continue;
            }
            if line >= w.golden.len() {
                continue;
            }
            let why = match kind {
                0 => Why::Store,
                1 => Why::Req { opc, resp },
                _ => Why::Snoop { opc, dat: rd(io, Some(r.dat)) & 1 != 0, resp, dngsd: rd(io, Some(r.dngsd)) & 1 != 0 },
            };
            if kind == 2 {
                let txn = rd(io, Some(r.txn)) as u16;
                let g = w.golden[line];
                w.snoop_snaps.insert((r.link, txn), g);
                if resp & 8 != 0 {
                    // Direct Cache Transfer: the line also went to the Requester named by FwdNID / FwdTxnID; its CompData is checked against this snapshot
                    let (fnid, ftxn) = (rd(io, Some(r.fnid)) as usize, rd(io, Some(r.ftxn)) as u16);
                    w.snaps.entry((fnid.wrapping_sub(1), ftxn)).or_insert(g);
                    self.rtl_dct += 1;
                }
            }
            if kind == 0 {
                let mask = rd(io, Some(r.mask)) as u8;
                for (k, d) in data.iter().enumerate() {
                    if mask >> k & 1 != 0 {
                        w.golden[line][k] = *d;
                    }
                }
            }
            w.st[r.link][line] = to;
            w.data[r.link][line] = data;
            w.touched.push(line);
            if from != to {
                w.report(c - 1, id, Ev::State { node: id, addr: addr_of(line), from, to, why });
            }
        }
        self.mon.clock(&mut w, true, &ends, x, all_done);
        for v in &self.mon.ck.violations[self.printed_v..] {
            io.print(&format!("AMBA-CHI {}: VIOLATION {v}\n", self.name));
        }
        self.printed_v = self.mon.ck.violations.len();
        for e in &w.errors[self.printed_e.min(w.errors.len())..] {
            io.print(&format!("AMBA-CHI {}: SCOREBOARD {e}\n", self.name));
        }
        self.printed_e = w.errors.len();
        // read-backs the RN-I compared (client 0): an RN-I that compared none proved nothing about the lines it owns
        let rtl_ops: Vec<u64> = (0..self.n_rtl).map(|k| word32(io, self.rtl_ops, k)).collect();
        let rtl_checked: Vec<u64> = (0..self.n_rtl).map(|k| word32(io, self.rtl_checked, k)).collect();
        let unchecked = self.mon.done() && self.mon.stalled.is_none() && rtl_checked.first() == Some(&0);
        let fail = self.mon.stalled.is_some() || self.mon.violations(&w) > 0 || rtl_err || unchecked;
        if self.mon.done() && !self.announced {
            self.announced = true;
            if let Some(why) = &self.mon.stalled {
                io.print(&format!("AMBA-CHI {}: STALLED {why} at cycle {}\n", self.name, self.mon.cyc));
            }
            if unchecked {
                io.print(&format!("AMBA-CHI {}: UNCHECKED the RN-I compared no read-back line (rtl_checked {rtl_checked:?})\n", self.name));
            }
            if !fail {
                let st = &w.stats;
                io.print(&format!(
                    "AMBA-CHI {}: CLEAN cycles={} rnf_ops={} snoops={} retries={} dmt={} dct={} dwt={} rtl_ops={rtl_ops:?} rtl_checked={rtl_checked:?} flits={} excl={}/{} atm={} dvm={} rtl_dct={} rtl_dvm={}\n",
                    self.name,
                    self.mon.cyc,
                    st.ops,
                    st.snoops,
                    st.retries,
                    st.dmt,
                    st.dct,
                    st.dwt,
                    self.mon.flits(),
                    st.excl_pass,
                    st.excl_fail,
                    st.atomics,
                    st.dvm,
                    self.rtl_dct,
                    self.rtl_dvm
                ));
            }
        }
        let _ = (self.flush, self.flushed);
        wr(io, self.out_viol, self.mon.violations(&w) as u64);
        wr(io, self.out_done, u64::from(self.mon.done()));
        wr(io, self.out_fail, u64::from(fail));
    }
}

fn wr(io: &mut Io<'_>, p: Option<usize>, v: u64) {
    if let Some(i) = p {
        io.set_output(i, v);
    }
}
