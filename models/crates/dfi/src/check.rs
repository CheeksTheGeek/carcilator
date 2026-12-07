// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The protocol checker, generic over the memory type. It watches one [`McCycle`] / [`PhyCycle`] pair per DFI clock and reports the rules of
//! `rules.rs` (cited in docs/ref/dfi/rules-dfi6.md).
//!
//! Time is kept in ticks, `L = lcm(command phases, data phases)` per DFI clock: command phase `p` of cycle `n` is tick `n*L + p*(L/Rc)`, data
//! phase `q` is tick `n*L + q*(L/Rd)`; a data-clock parameter is multiplied by `L/Rd` (DFI 6.0.1 s3.1.1, s3.2.6, s3.3.8, Tables 29 and 32).
//!
//! What a command is (READ, WRITE, other) is the memory's: a [`Classifier`] maps the command words of a command to a [`CmdKind`]. The device crates
//! supply one for their encoding (JESD79-5 / JESD209-5 / JESD209-6); this crate does not carry those encodings. The enable of a command can come
//! no earlier than the clock the command's last word is sampled, so `tphy_wrlat` and `trddata_en` must be at least one data clock (checked by
//! [`Checker::new`]).

use std::collections::{HashSet, VecDeque};

use crate::mem::MemType;
use crate::rules::{self, Violation};
use crate::types::{CmdKind, LinkCfg, McCycle, PhyCycle};

/// Maps the `dfi_cmdaddr` words of one command (one per command clock, `cmd_phases` of them) to its kind.
pub trait Classifier: Send {
    fn classify(&self, mem: MemType, words: &[u32]) -> CmdKind;
}

impl<F: Fn(MemType, &[u32]) -> CmdKind + Send> Classifier for F {
    fn classify(&self, mem: MemType, words: &[u32]) -> CmdKind {
        self(mem, words)
    }
}

struct Build {
    start_k: u64,
    cs: u32,
    words: Vec<u32>,
    /// `dfi_phymngd_ack` was asserted when the command started.
    phm: bool,
}

struct Pend {
    expect: u64,
    cs: u32,
}

#[derive(Default)]
struct Run {
    count: u32,
    cs: Option<u32>,
    cs_reported: bool,
}

struct Lp {
    ids: [&'static str; 8],
    req_prev: bool,
    ack_prev: bool,
    age: u32,
    acked: bool,
    wake_last: u8,
    release: Option<u64>,
}

impl Lp {
    fn new(ids: [&'static str; 8]) -> Lp {
        Lp { ids, req_prev: false, ack_prev: false, age: 0, acked: false, wake_last: 0, release: None }
    }

    fn step(&mut self, c: u64, (req, ack, wake): (bool, bool, u8), (resp, opts): (u32, &[u32; 8]), out: &mut Vec<(&'static str, String)>) {
        let rising = req && !self.req_prev;
        if rising {
            self.age = 0;
            self.acked = false;
            self.wake_last = wake;
            self.release = None;
        }
        if req {
            self.age += 1;
        }
        if ack && !self.ack_prev {
            if !req {
                out.push((self.ids[0], "acknowledge asserted while the request is low".into()));
            } else {
                self.acked = true;
                if self.age - 1 > resp {
                    out.push((self.ids[2], format!("acknowledge {} clocks after the request, tlp_resp = {resp}", self.age - 1)));
                }
            }
        }
        if !ack && self.ack_prev && req {
            out.push((self.ids[3], "acknowledge de-asserted while the request is asserted".into()));
        }
        if req && !rising {
            if self.acked {
                if wake < self.wake_last {
                    out.push((self.ids[6], format!("wakeup {wake} below {} after the acknowledge", self.wake_last)));
                } else {
                    self.wake_last = wake;
                }
            } else if wake != self.wake_last {
                out.push((self.ids[5], format!("wakeup changed {} -> {wake} before the acknowledge", self.wake_last)));
                self.wake_last = wake;
            }
        }
        if !req && self.req_prev {
            if !self.acked && self.age < resp {
                out.push((self.ids[1], format!("request asserted {} clocks, tlp_resp = {resp}", self.age)));
            }
            if ack {
                self.release = Some(c + opts[(self.wake_last & 7) as usize] as u64);
            }
        }
        if let Some(d) = self.release {
            if !ack {
                self.release = None;
            } else if c >= d {
                out.push((self.ids[4], format!("acknowledge still asserted after the wakeup time (deadline cycle {d})")));
                self.release = None;
            }
        }
        self.req_prev = req;
        self.ack_prev = ack;
    }
}

/// The PHY managed handshake (Table 44, 45).
#[derive(Default)]
struct Phm {
    req_prev: bool,
    ack_prev: bool,
    /// Clock of the rising request, and whether an exception of Table 45 applies.
    wait: Option<(u64, bool)>,
    /// The values of type / state_sel / cs_state when the request rose.
    held: (u8, bool, u32),
    /// Clock of the rising acknowledge and its type.
    acked: Option<(u64, u8)>,
}

/// The MC to PHY message handshake (Table 47, 48).
#[derive(Default)]
struct Msg {
    req_prev: bool,
    ack_prev: bool,
    req_at: u64,
    ack_at: u64,
}

#[derive(Default)]
struct Init {
    complete_prev: bool,
    start_prev: bool,
    /// A request (frequency change or sleep) is in progress: the cycle it started and whether it is a sleep.
    req: Option<(u64, bool)>,
    /// complete fell as the acknowledge.
    acked: bool,
    fell_at: Option<(u64, bool)>,
    late_reported: bool,
    freq_prev: u8,
    fsp_prev: u8,
    ratio_prev: (u8, u8),
}

/// The generic checker. Create one per link, feed it with [`Checker::step`], read [`Checker::violations`].
pub struct Checker {
    cfg: LinkCfg,
    cls: Box<dyn Classifier>,
    cycle: u64,
    l: u64,
    cc: u64,
    dc: u64,
    out: Vec<Violation>,
    seen: HashSet<(&'static str, u64)>,
    building: Option<Build>,
    wr_pend: VecDeque<Pend>,
    rd_pend: VecDeque<Pend>,
    wr_run: Run,
    rd_run: Run,
    rd_en_q: VecDeque<u64>,
    init: Init,
    phm: Phm,
    msg: Msg,
    /// `dfi_cmd_en` of every command clock so far (the last `tphy_cmd_en + 1` are kept).
    en_hist: VecDeque<bool>,
    /// Read data word pointer (s4.8.4) and the previous values of the four signals that reset it.
    rd_ptr: usize,
    rst_prev: [bool; 4],
    lpc: Lp,
    lpd: Lp,
    cu_len: u32,
    cu_max_reported: bool,
    pu_wait: Option<(u64, bool)>,
    cu_req_prev: bool,
    cu_ack_prev: bool,
    pu_req_prev: bool,
    n_cmds: u64,
    n_wr: u64,
    n_rd: u64,
    /// Data clocks (ticks) in which the WCK must be enabled for a data transfer.
    wck_need: HashSet<u64>,
}

impl Checker {
    /// `Err` when the configuration cannot be checked: `tphy_wrlat` or `trddata_en` of 0 (see the module text).
    #[allow(unused_mut)]
    pub fn new(mut cfg: LinkCfg, cls: Box<dyn Classifier>) -> Result<Checker, String> {
        #[cfg(feature = "mutation")]
        crate::mutation::apply(&mut cfg);
        if cfg.timing.tphy_wrlat == 0 || cfg.timing.trddata_en == 0 {
            return Err("tphy_wrlat and trddata_en must be at least 1 data clock for the generic checker".into());
        }
        if cfg.timing.dfirw_length == 0 {
            return Err("dfirw_length must be at least 1".into());
        }
        let l = cfg.ticks();
        let cc = l / cfg.cmd_ratio.phases() as u64;
        let dc = l / cfg.data_ratio.phases() as u64;
        Ok(Checker {
            cfg,
            cls,
            cycle: 0,
            l,
            cc,
            dc,
            out: Vec::new(),
            seen: HashSet::new(),
            building: None,
            wr_pend: VecDeque::new(),
            rd_pend: VecDeque::new(),
            wr_run: Run::default(),
            rd_run: Run::default(),
            rd_en_q: VecDeque::new(),
            init: Init::default(),
            phm: Phm::default(),
            msg: Msg::default(),
            en_hist: VecDeque::new(),
            rd_ptr: 0,
            rst_prev: [false; 4],
            lpc: Lp::new(["DFI6-LPC-1", "DFI6-LPC-2", "DFI6-LPC-3", "DFI6-LPC-4", "DFI6-LPC-5", "DFI6-LPC-6", "DFI6-LPC-7", "DFI6-LPC-8"]),
            lpd: Lp::new(["DFI6-LPD-1", "DFI6-LPD-2", "DFI6-LPD-3", "DFI6-LPD-4", "DFI6-LPD-5", "DFI6-LPD-6", "DFI6-LPD-7", "DFI6-LPD-8"]),
            cu_len: 0,
            cu_max_reported: false,
            pu_wait: None,
            cu_req_prev: false,
            cu_ack_prev: false,
            pu_req_prev: false,
            n_cmds: 0,
            n_wr: 0,
            n_rd: 0,
            wck_need: HashSet::new(),
        })
    }

    pub fn violations(&self) -> &[Violation] {
        &self.out
    }

    /// Commands, writes and reads seen (a check that the stimulus did something).
    pub fn counts(&self) -> (u64, u64, u64) {
        (self.n_cmds, self.n_wr, self.n_rd)
    }

    fn v(&mut self, rule: &'static str, detail: String) {
        debug_assert!(rules::known(rule), "{rule}");
        if self.seen.insert((rule, self.cycle)) {
            self.out.push(Violation { rule, cycle: self.cycle, detail });
        }
    }

    fn busy(&mut self, mc: &McCycle, phy: &PhyCycle, command: bool, what: &str) {
        if !phy.init_complete {
            self.v("DFI6-INIT-1", format!("{what} while dfi_init_complete is low"));
        } else if mc.init_start {
            self.v("DFI6-INIT-8", format!("{what} while dfi_init_start is asserted with dfi_init_complete"));
        }
        if !command && mc.phymngd_ack {
            self.v("DFI6-PHM-4", format!("{what} while dfi_phymngd_ack is asserted"));
        }
        if phy.ctrlupd_ack {
            self.v("DFI6-UPD-2", format!("{what} while dfi_ctrlupd_ack is asserted"));
        }
        if mc.phyupd_ack {
            self.v("DFI6-UPD-6", format!("{what} while dfi_phyupd_ack is asserted"));
        }
        if command && mc.lp_ctrl_req {
            self.v("DFI6-LPC-8", format!("{what} while dfi_lp_ctrl_req is asserted"));
        }
        if !command && mc.lp_data_req {
            self.v("DFI6-LPD-8", format!("{what} while dfi_lp_data_req is asserted"));
        }
    }

    fn finalize(&mut self, b: Build) {
        let mem = self.cfg.mem;
        self.n_cmds += 1;
        let kind = self.cls.classify(mem, &b.words);
        if b.phm && kind != CmdKind::Refresh {
            self.v("DFI6-PHM-4", "a command other than refresh while dfi_phymngd_ack is asserted".into());
        }
        match kind {
            CmdKind::Other | CmdKind::Refresh => {}
            kind => {
                let reft = (b.start_k + mem.cmd_ref_offset(self.cfg.two_n) as u64) * self.cc;
                let (lat, q) = if kind == CmdKind::Write { (self.cfg.timing.tphy_wrlat, &mut self.wr_pend) } else { (self.cfg.timing.trddata_en, &mut self.rd_pend) };
                q.push_back(Pend { expect: reft + lat as u64 * self.dc, cs: b.cs });
                if kind == CmdKind::Write {
                    self.n_wr += 1;
                } else {
                    self.n_rd += 1;
                }
            }
        }
    }

    fn data_en(&mut self, write: bool, t: u64, en: bool, cs: u32) {
        let len = self.cfg.timing.dfirw_length;
        let (id_early, id_none, id_len, id_cs, name) = if write {
            ("DFI6-WR-1", "DFI6-WR-2", "DFI6-WR-3", "DFI6-WR-4", "dfi_wrdata_en")
        } else {
            ("DFI6-RD-1", "DFI6-RD-2", "DFI6-RD-3", "DFI6-RD-6", "dfi_rddata_en")
        };
        let mut start: Option<Option<Pend>> = None;
        {
            let run = if write { &mut self.wr_run } else { &mut self.rd_run };
            if en && run.count == 0 {
                let q = if write { &mut self.wr_pend } else { &mut self.rd_pend };
                start = Some(q.pop_front());
            }
        }
        if let Some(p) = start {
            let run = if write { &mut self.wr_run } else { &mut self.rd_run };
            run.cs_reported = false;
            match p {
                None => {
                    run.cs = None;
                    self.v(id_none, format!("{name} starts at tick {t} with no pending command"));
                }
                Some(p) => {
                    run.cs = Some(p.cs);
                    if p.expect != t {
                        self.v(id_early, format!("{name} at tick {t}, expected tick {}", p.expect));
                    }
                }
            }
        }
        let run = if write { &mut self.wr_run } else { &mut self.rd_run };
        if en {
            let bad_cs = run.cs.is_some_and(|c| c != cs) && !run.cs_reported;
            if bad_cs {
                run.cs_reported = true;
            }
            run.count += 1;
            if run.count == len {
                run.count = 0;
            }
            if bad_cs {
                self.v(id_cs, format!("chip select {cs:#x} during {name}"));
            }
        } else if run.count != 0 {
            let c = run.count;
            run.count = 0;
            self.v(id_len, format!("{name} lasted {c} data clocks, dfirw_length = {len}"));
        }
    }

    /// Process one DFI clock.
    pub fn step(&mut self, mc: &McCycle, phy: &PhyCycle) {
        let rc = self.cfg.cmd_ratio.phases();
        let n = self.cycle;
        let mem = self.cfg.mem;
        let span = mem.cmd_phases(self.cfg.two_n);

        self.status(mc, phy);

        let mut valids: Vec<u64> = Vec::new();
        for t in 0..self.l {
            let abs = n * self.l + t;
            if t % self.cc == 0 {
                let p = (t / self.cc) as usize;
                let k = n * rc as u64 + p as u64;
                let ph = mc.cmd[p];
                let in_cmd = self.building.is_some();
                if let Some(lead) = self.cfg.cmd_en {
                    self.en_hist.push_back(mc.cmd_en[p]);
                    if self.en_hist.len() > lead as usize + 1 {
                        self.en_hist.pop_front();
                    }
                    if (in_cmd || ph.cs != 0) && !(self.en_hist.len() == lead as usize + 1 && self.en_hist[0]) {
                        self.v("DFI6-CMDEN-1", format!("command clock {k} without dfi_cmd_en {lead} command clocks earlier"));
                    }
                }
                if in_cmd || ph.cs != 0 {
                    if let Some(b) = self.building.as_mut() {
                        b.words.push(ph.cmdaddr);
                        let idx = b.words.len() - 1;
                        let started = b.cs;
                        let bad = if matches!(mem, MemType::Lpddr6 { .. }) {
                            // LPDDR6: "CS is driven high for the 2 (4) DFI command cycles" (s4.3.5.2, F31 to F38): every clock of the command carries the chip select
                            (ph.cs != started).then(|| format!("dfi_cs {:#x} in clock {idx} of a {span}-clock command that started with {started:#x}", ph.cs))
                        } else {
                            (ph.cs != 0).then(|| format!("dfi_cs asserted in clock {idx} of a {span}-clock command"))
                        };
                        if let Some(d) = bad {
                            self.v("DFI6-CA-1", d);
                        }
                    } else {
                        self.busy(mc, phy, true, "command");
                        self.building = Some(Build { start_k: k, cs: ph.cs, words: vec![ph.cmdaddr], phm: mc.phymngd_ack });
                    }
                    if self.cfg.two_n && mem == (MemType::Ddr5 { rcd: true }) && (ph.cmdaddr >> 7) & 0x7f != ph.cmdaddr & 0x7f {
                        self.v("DFI6-CA-3", format!("dfi_cmdaddr {:#x}: bits 13:7 are not a replica of 6:0", ph.cmdaddr));
                    }
                }
                if self.building.as_ref().is_some_and(|b| b.words.len() as u32 >= span) {
                    let b = self.building.take().unwrap();
                    if self.cfg.two_n && mem == (MemType::Ddr5 { rcd: false }) && (b.words[0] != b.words[1] || b.words[2] != b.words[3]) {
                        self.v("DFI6-CA-2", format!("2N command words {:x?} are not held for two clocks", b.words));
                    }
                    self.finalize(b);
                }
            }
            if t % self.dc == 0 {
                let q = (t / self.dc) as usize;
                let d = mc.data[q];
                if d.wrdata_en || d.rddata_en {
                    self.busy(mc, phy, false, "data enable");
                    if mem.has_wck() {
                        // the WCK is needed in the data clock in which the data of this enable clock is at the pins (the PHY's own lead, defined here)
                        if d.wrdata_en {
                            self.wck_need.insert(abs + self.cfg.timing.wck_wr_lead as u64 * self.dc);
                        }
                        if d.rddata_en {
                            self.wck_need.insert(abs + self.cfg.timing.wck_rd_lead as u64 * self.dc);
                        }
                    }
                }
                if self.wck_need.remove(&abs) && !d.wck_en {
                    self.v("DFI6-WCK-3", format!("dfi_wck_en low at tick {abs}, the data clock of a data transfer at the pins"));
                }
                if d.wck_en {
                    if !mem.has_wck() {
                        self.v("DFI6-WCK-1", format!("dfi_wck_en on {}", mem.name()));
                    }
                    if mc.init_start || phy.ctrlupd_ack || mc.phyupd_ack {
                        self.v("DFI6-WCK-2", "dfi_wck_en asserted while ownership of the DFI changes".into());
                    }
                }
                self.data_en(true, abs, d.wrdata_en, d.wrdata_cs);
                self.data_en(false, abs, d.rddata_en, d.rddata_cs);
                if d.rddata_en {
                    self.rd_en_q.push_back(abs);
                }
                if phy.rddata_valid[q] {
                    valids.push(abs);
                }
            }
        }
        // valid words are paired with the enables in order after the enables of the whole DFI clock are known: with the rolling order (s4.8.4) the first word of
        // a read that starts in data phase p comes back on the word of the pointer, which can be a lower word than p in the same DFI clock
        for abs in valids {
            match self.rd_en_q.pop_front() {
                None => self.v("DFI6-RD-5", format!("dfi_rddata_valid at tick {abs} with no enable outstanding")),
                Some(te) => {
                    let lim = te + self.cfg.timing.tphy_rdlat as u64 * self.dc;
                    if abs > lim {
                        self.v("DFI6-RD-4", format!("dfi_rddata_valid at tick {abs}, enable at {te}, limit {lim}"));
                    }
                }
            }
        }
        let end = (n + 1) * self.l - 1;
        while let Some(p) = self.wr_pend.front() {
            if p.expect > end {
                break;
            }
            let e = p.expect;
            self.wr_pend.pop_front();
            self.v("DFI6-WR-1", format!("no dfi_wrdata_en at expected tick {e}"));
        }
        while let Some(p) = self.rd_pend.front() {
            if p.expect > end {
                break;
            }
            let e = p.expect;
            self.rd_pend.pop_front();
            self.v("DFI6-RD-1", format!("no dfi_rddata_en at expected tick {e}"));
        }
        while let Some(&te) = self.rd_en_q.front() {
            if te + self.cfg.timing.tphy_rdlat as u64 * self.dc >= end {
                break;
            }
            self.rd_en_q.pop_front();
            self.v("DFI6-RD-4", format!("no dfi_rddata_valid within tphy_rdlat of the enable at tick {te}"));
        }
        self.read_order(mc, phy);
        self.cycle += 1;
    }

    /// DFI6-RD-7 (s4.8.4, s4.8.4.2): with the rotating order enabled the valid words of a clock are a cyclic run starting at the word pointer.
    fn read_order(&mut self, mc: &McCycle, phy: &PhyCycle) {
        let rst = [mc.init_start, mc.ctrlupd_req, mc.phyupd_ack, mc.phymngd_ack];
        if (0..4).any(|i| rst[i] && !self.rst_prev[i]) {
            self.rd_ptr = 0;
        }
        self.rst_prev = rst;
        if !self.cfg.rolling_read {
            return;
        }
        let r = self.cfg.data_ratio.phases();
        let n = phy.rddata_valid[..r].iter().filter(|&&b| b).count();
        if n == 0 {
            return;
        }
        let ok = (0..r).all(|w| phy.rddata_valid[w] == ((w + r - self.rd_ptr) % r < n));
        if !ok {
            self.v("DFI6-RD-7", format!("valid words {:?} are not a run of {n} starting at word {}", &phy.rddata_valid[..r], self.rd_ptr));
        }
        self.rd_ptr = (self.rd_ptr + n) % r;
    }

    fn status(&mut self, mc: &McCycle, phy: &PhyCycle) {
        let c = self.cycle;
        let t = self.cfg.timing.clone();
        // initialization, frequency change, sleep (Table 36, s4.1)
        if mc.init_start {
            let ok = |code: u8, r: crate::ratio::Ratio| code == r.code();
            if !ok(mc.cmd_freq_ratio, self.cfg.cmd_ratio) || !ok(mc.data_freq_ratio, self.cfg.data_ratio) {
                self.v("DFI6-INIT-2", format!("ratio codes {}/{} do not encode the link ratios {}/{}", mc.cmd_freq_ratio, mc.data_freq_ratio, self.cfg.cmd_ratio.code(), self.cfg.data_ratio.code()));
            }
        }
        if mc.init_start
            && self.init.start_prev
            && (mc.frequency != self.init.freq_prev || mc.freq_fsp != self.init.fsp_prev || mc.cmd_freq_ratio != self.init.ratio_prev.0 || mc.data_freq_ratio != self.init.ratio_prev.1)
        {
            self.v("DFI6-INIT-7", "dfi_frequency, dfi_freq_fsp or a ratio changed while dfi_init_start is asserted".into());
        }
        let fell = self.init.complete_prev && !phy.init_complete;
        let rose = !self.init.complete_prev && phy.init_complete;
        if mc.init_start && !self.init.start_prev && self.init.complete_prev {
            self.init.req = Some((c, mc.sleep));
            self.init.acked = false;
            self.init.late_reported = false;
        }
        if fell {
            if self.init.req.is_some() && mc.init_start {
                self.init.acked = true;
            } else if !mc.init_start && !self.init.start_prev {
                self.v("DFI6-INIT-4", "dfi_init_complete fell with no request".into());
            }
        }
        if let Some((r, sleep)) = self.init.req {
            if !self.init.acked && phy.init_complete && c >= r + (if sleep { t.tsleep_start } else { t.tinit_start }) as u64 && !self.init.late_reported {
                self.init.late_reported = true;
                self.v("DFI6-INIT-3", format!("dfi_init_complete still high {} clocks after the request", c - r));
            }
            if self.init.acked && rose && mc.init_start {
                self.v("DFI6-INIT-5", "dfi_init_complete re-asserted while dfi_init_start is asserted".into());
            }
            if self.init.acked && !mc.init_start && self.init.start_prev {
                self.init.fell_at = Some((c, sleep));
            }
            if let Some((f, sl)) = self.init.fell_at {
                if phy.init_complete {
                    self.init.req = None;
                    self.init.fell_at = None;
                } else if c >= f + (if sl { t.tsleep_complete } else { t.tinit_complete }) as u64 {
                    self.v("DFI6-INIT-6", format!("dfi_init_complete still low {} clocks after dfi_init_start fell", c - f));
                    self.init.req = None;
                    self.init.fell_at = None;
                }
            }
        }
        self.init.complete_prev = phy.init_complete;
        self.init.start_prev = mc.init_start;
        self.init.freq_prev = mc.frequency;
        self.init.fsp_prev = mc.freq_fsp;
        self.init.ratio_prev = (mc.cmd_freq_ratio, mc.data_freq_ratio);

        // PHY managed interface (Table 44, 45)
        {
            let ex_now = mc.init_start || mc.lp_ctrl_req || mc.lp_data_req || phy.lp_ctrl_ack || phy.lp_data_ack;
            let held = (phy.phymngd_type, phy.phymngd_state_sel, phy.phymngd_cs_state);
            if phy.phymngd_req && !self.phm.req_prev {
                self.phm.wait = Some((c, false));
                self.phm.held = held;
                self.phm.acked = None;
            }
            if phy.phymngd_req {
                if held != self.phm.held && self.phm.req_prev {
                    self.v("DFI6-PHM-2", format!("dfi_phymngd_type / state_sel / cs_state changed while dfi_phymngd_req is asserted: {:?} -> {:?}", self.phm.held, held));
                    self.phm.held = held;
                }
                if let Some((r, ex)) = self.phm.wait {
                    let ex = ex || ex_now;
                    self.phm.wait = Some((r, ex));
                    let late = c > r + t.tphymngd_resp as u64;
                    if late && !ex {
                        self.v("DFI6-PHM-1", format!("dfi_phymngd_ack {} clocks after dfi_phymngd_req, tphymngd_resp = {}", c - r, t.tphymngd_resp));
                    }
                    if mc.phymngd_ack {
                        self.phm.wait = None;
                        if self.phm.acked.is_none() {
                            self.phm.acked = Some((c, phy.phymngd_type & 3));
                        }
                    } else if late {
                        self.phm.wait = None;
                    }
                }
                if let Some((a, ty)) = self.phm.acked {
                    let lim = t.tphymngd_type[ty as usize];
                    if c > a + lim as u64 {
                        self.v("DFI6-PHM-3", format!("dfi_phymngd_req still asserted {} clocks after the acknowledge, tphymngd_type{ty} = {lim}", c - a));
                        self.phm.acked = None;
                    }
                }
            } else {
                self.phm.wait = None;
                self.phm.acked = None;
            }
            self.phm.req_prev = phy.phymngd_req;
            self.phm.ack_prev = mc.phymngd_ack;
        }

        // MC to PHY message (Table 47, 48)
        {
            if mc.ctrlmsg_req && !self.msg.req_prev {
                self.msg.req_at = c;
            }
            if phy.ctrlmsg_ack && !self.msg.ack_prev {
                self.msg.ack_at = c;
                if mc.ctrlmsg_req && c - self.msg.req_at > t.tctrlmsg_resp as u64 {
                    self.v("DFI6-MSG-1", format!("dfi_ctrlmsg_ack {} clocks after dfi_ctrlmsg_req, tctrlmsg_resp = {}", c - self.msg.req_at, t.tctrlmsg_resp));
                }
            }
            if phy.ctrlmsg_ack && self.msg.ack_prev && c - self.msg.ack_at >= t.tctrlmsg_max as u64 {
                self.v("DFI6-MSG-3", format!("dfi_ctrlmsg_ack asserted {} clocks, tctrlmsg_max = {}", c - self.msg.ack_at + 1, t.tctrlmsg_max));
            }
            if !mc.ctrlmsg_req && self.msg.req_prev && phy.ctrlmsg_ack {
                self.v("DFI6-MSG-2", "dfi_ctrlmsg_req withdrawn while dfi_ctrlmsg_ack is asserted".into());
            }
            self.msg.req_prev = mc.ctrlmsg_req;
            self.msg.ack_prev = phy.ctrlmsg_ack;
        }

        // low power (Table 39)
        let mut o = Vec::new();
        self.lpc.step(c, (mc.lp_ctrl_req, phy.lp_ctrl_ack, mc.lp_ctrl_wakeup), (t.tlp_resp, &t.tlp_ctrl_wakeup_option), &mut o);
        self.lpd.step(c, (mc.lp_data_req, phy.lp_data_ack, mc.lp_data_wakeup), (t.tlp_resp, &t.tlp_data_wakeup_option), &mut o);
        for (id, d) in o {
            self.v(id, d);
        }

        // updates (Table 42)
        if phy.ctrlupd_ack && !self.cu_ack_prev && !mc.ctrlupd_req {
            self.v("DFI6-UPD-1", "dfi_ctrlupd_ack asserted without dfi_ctrlupd_req".into());
        }
        if mc.ctrlupd_req {
            self.cu_len = if self.cu_req_prev { self.cu_len + 1 } else { 1 };
            if self.cu_len > t.tctrlupd_max && !self.cu_max_reported {
                self.cu_max_reported = true;
                self.v("DFI6-UPD-4", format!("dfi_ctrlupd_req asserted {} clocks, tctrlupd_max = {}", self.cu_len, t.tctrlupd_max));
            }
        } else {
            if self.cu_req_prev && self.cu_len < t.tctrlupd_min {
                self.v("DFI6-UPD-3", format!("dfi_ctrlupd_req asserted {} clocks, tctrlupd_min = {}", self.cu_len, t.tctrlupd_min));
            }
            self.cu_max_reported = false;
        }
        if phy.phyupd_req {
            if !self.pu_req_prev {
                self.pu_wait = Some((c, false));
            }
            if let Some((r, excused)) = self.pu_wait {
                let ex = excused || mc.ctrlupd_req || mc.init_start;
                self.pu_wait = Some((r, ex));
                let late = c > r + t.tphyupd_resp as u64;
                if late && !ex {
                    self.v("DFI6-UPD-5", format!("dfi_phyupd_ack {} clocks after dfi_phyupd_req, tphyupd_resp = {}", c - r, t.tphyupd_resp));
                }
                if mc.phyupd_ack || late {
                    self.pu_wait = None;
                }
            }
        } else {
            self.pu_wait = None;
        }
        self.cu_req_prev = mc.ctrlupd_req;
        self.cu_ack_prev = phy.ctrlupd_ack;
        self.pu_req_prev = phy.phyupd_req;
    }
}
