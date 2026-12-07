// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The port monitor of the Versal Soft DDR4 shell: one [`Snap`] per rising `ui_clk` edge (every pin sampled just before the edge), the
//! rules of `crate::rules` and the register file's `V4-ECC-n` observed at the pins. The monitor keeps its own shadow of the memory contents,
//! of the poisoned words (fault injection written through the control port, applied to the next write) and of the ECC registers: it is
//! written from the guide, not from the model, and reports a rule when the pins disagree with its shadow.
//!
//! Register compares are made when the shell is settled (no AXI transfer outstanding for `settle` cycles): an ECC error of a read-modify-write
//! is logged some cycles after the write response (defined here).
#![allow(clippy::needless_range_loop)]

use crate::core::{LiteIn, LiteOut};
use ddr4_mig::axi::{AxiIn, AxiOut, beat_addrs};
use std::collections::{HashMap, VecDeque};

pub struct Snap {
    pub axi: AxiIn,
    pub axo: AxiOut,
    pub lite: LiteIn,
    pub lout: LiteOut,
    pub irq: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub id: &'static str,
    pub cycle: u64,
    pub what: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Ce,
    Ue,
    Other,
}

#[derive(Clone, Copy, Debug)]
struct Poison {
    kind: Kind,
    fd: u64,
    fe: u8,
    /// The beat of the BL8 word the flips are in (0 = the first).
    beat: u8,
}

#[derive(Clone, Debug)]
struct Word {
    data: [u8; 64],
    known: u64,
    poison: Option<Poison>,
    /// What the word would hold if FI_D / FI_ECC were never cleared (V4-INJ-3).
    alt: Option<Poison>,
    /// Last written through a FIXED / reserved burst (V4-AXI-1 attribution of data mismatches).
    fixed: bool,
}

impl Word {
    fn new() -> Word {
        Word { data: [0; 64], known: 0, poison: None, alt: None, fixed: false }
    }
    fn beat(&self, n: usize) -> u64 {
        u64::from_le_bytes(self.data[8 * n..8 * n + 8].try_into().unwrap())
    }
    /// The bytes a read returns for the current ECC state: `raw` as read from the DRAM, else corrected.
    fn view(&self, on: bool) -> [u8; 64] {
        let mut d = self.data;
        if let Some(p) = self.poison {
            let raw = match p.kind {
                Kind::Ce => !on,
                _ => true,
            };
            if raw {
                let n = p.beat as usize;
                let v = self.beat(n) ^ p.fd;
                d[8 * n..8 * n + 8].copy_from_slice(&v.to_le_bytes());
            }
        }
        d
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cap {
    addr: u64,
    mask: u8,
    data: u64,
    chk: u8,
}

#[derive(Clone, Debug)]
struct Bt {
    raw: u8,
    addr: u64,
    len: u8,
    size: u8,
    burst: u8,
    fixed: bool,
    beat: usize,
}

impl Bt {
    fn new(addr: u64, len: u8, size: u8, burst: u8) -> Bt {
        let fixed = burst == 0 || burst == 3;
        Bt { raw: burst, addr, len, size, burst: if fixed { 1 } else { burst }, fixed, beat: 0 }
    }
    fn beat_addr(&self) -> u64 {
        beat_addrs(self.addr, self.len, self.size, self.burst)[self.beat]
    }
    /// The byte window of the current beat inside its 64-byte word.
    fn window(&self) -> (usize, usize) {
        let a = self.beat_addr();
        let sz = 1usize << self.size;
        let lo = (a as usize % 64) / sz * sz;
        ((a as usize % 64).max(lo), lo + sz)
    }
}

/// The address of the current beat of `b` if burst type `literal` (0 or 3) were executed as FIXED and the other unsupported type as INCR.
fn alt_beat(b: &Bt, literal: u8) -> u64 {
    let burst = if b.raw == literal { 0 } else if b.fixed { 1 } else { b.burst };
    beat_addrs(b.addr, b.len, b.size, burst)[b.beat]
}

#[derive(Clone, Debug, Default)]
struct Side {
    status: bool,
    cap: Option<Cap>,
    hist: Vec<Cap>,
    reads: u32,
    rmws: u32,
    /// A write to ECC_STATUS that did not carry this side's bit while it was set.
    zero_written: bool,
}

pub struct Monitor {
    pub cycle: u64,
    pub violations: Vec<Violation>,
    /// Register compares made / skipped for lack of settling.
    pub compares: u64,
    pub skipped: u64,
    settle: u64,
    ecc_test: bool,
    mem: HashMap<u64, Word>,
    // AXI4
    aw: VecDeque<Bt>,
    w_buf: VecDeque<(Vec<u8>, u64)>,
    ar: VecDeque<Bt>,
    b_due: u32,
    last_axi: Option<u64>,
    // control port shadow
    ce: Side,
    ue: Side,
    cnt: u8,
    events: u64,
    irq_ce: bool,
    irq_ue: bool,
    wrote_irq: bool,
    on: bool,
    wrote_on: bool,
    fi: Option<(u64, u8)>,
    fi_d: [u32; 2],
    fi_e: u8,
    off_reads: u32,
    /// Byte data and known masks per word of a slave that executes FIXED (0) / the reserved type (3) literally.
    alt: [HashMap<u64, ([u8; 64], u64)>; 2],
    /// FI_D / FI_ECC as written, never cleared (the V4-INJ-3 hypothesis): (FI_D[31:0], FI_D[63:32], FI_ECC).
    fi_hold: (u32, u32, u8),
    rep: bool,
    /// Ambiguous read observations awaiting the status registers: (side is CE, rule if the event was logged, rule if it was not).
    pending: Vec<(bool, &'static str, &'static str)>,
    /// A side whose capture registers can no longer be predicted (events were lost or extra).
    sup: [bool; 2],
    /// An injected error was seen to vanish (V4-INJ-2): from here on the injections are taken as baked into the data.
    lost_seen: bool,
    mask_bad: [bool; 2],
    // control port protocol
    l_aw: VecDeque<u32>,
    l_w: VecDeque<u32>,
    l_ar: VecDeque<u32>,
    l_b_due: u32,
    prev_b: (bool, bool),
    prev_r: (bool, bool),
}

const DEAD: u32 = 0xdead_dead;

impl Monitor {
    pub fn new(onoff_reset: bool, ecc_test: bool, settle: u64) -> Monitor {
        Monitor {
            cycle: 0,
            violations: vec![],
            compares: 0,
            skipped: 0,
            settle,
            ecc_test,
            mem: HashMap::new(),
            aw: VecDeque::new(),
            w_buf: VecDeque::new(),
            ar: VecDeque::new(),
            b_due: 0,
            last_axi: None,
            ce: Side::default(),
            ue: Side::default(),
            cnt: 0,
            events: 0,
            irq_ce: false,
            irq_ue: false,
            wrote_irq: false,
            on: onoff_reset,
            wrote_on: false,
            fi: None,
            fi_d: [0; 2],
            fi_e: 0,
            off_reads: 0,
            alt: [HashMap::new(), HashMap::new()],
            fi_hold: (0, 0, 0),
            rep: false,
            pending: vec![],
            sup: [false; 2],
            lost_seen: false,
            mask_bad: [false; 2],
            l_aw: VecDeque::new(),
            l_w: VecDeque::new(),
            l_ar: VecDeque::new(),
            l_b_due: 0,
            prev_b: (false, false),
            prev_r: (false, false),
        }
    }

    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<_> = self.violations.iter().map(|x| x.id).collect();
        v.sort();
        v.dedup();
        v
    }

    fn flag(&mut self, id: &'static str, what: String) {
        self.violations.push(Violation { id, cycle: self.cycle, what });
    }

    fn settled(&self) -> bool {
        self.aw.is_empty() && self.w_buf.is_empty() && self.ar.is_empty() && self.b_due == 0 && self.last_axi.is_none_or(|l| self.cycle >= l + self.settle)
    }

    pub fn step(&mut self, s: &Snap) {
        self.cycle += 1;
        self.lite(s);
        self.axi(s);
    }

    // ------------------------------------------------------------------------------------------------ AXI4 data port
    fn axi(&mut self, s: &Snap) {
        let (a, o) = (&s.axi, &s.axo);
        if a.awvalid && o.awready {
            self.aw.push_back(Bt::new(a.awaddr, a.awlen, a.awsize, a.awburst));
            self.last_axi = Some(self.cycle);
        }
        if a.arvalid && o.arready {
            self.ar.push_back(Bt::new(a.araddr, a.arlen, a.arsize, a.arburst));
            self.last_axi = Some(self.cycle);
        }
        if a.wvalid && o.wready {
            self.w_buf.push_back((a.wdata.to_vec(), a.wstrb));
            self.last_axi = Some(self.cycle);
        }
        if o.bvalid && a.bready {
            self.b_due = self.b_due.saturating_sub(1);
            self.last_axi = Some(self.cycle);
        }
        while !self.aw.is_empty() && !self.w_buf.is_empty() {
            let (data, strb) = self.w_buf.pop_front().unwrap();
            self.write_beat(&data, strb);
        }
        if o.rvalid && a.rready {
            self.last_axi = Some(self.cycle);
            self.read_beat(o.rdata.as_slice(), o.rresp);
        }
    }

    fn write_beat(&mut self, data: &[u8], strb: u64) {
        let b = self.aw.front_mut().unwrap();
        let (st, hi) = b.window();
        let word_addr = b.beat_addr() >> 6;
        let fixed = b.fixed;
        // the same beat as a MIG-like slave that executes FIXED (0) or the reserved type (3) literally would place it (V4-AXI-1 attribution)
        let alt_addr = [alt_beat(b, 0), alt_beat(b, 3)];
        b.beat += 1;
        let last = b.beat == b.len as usize + 1;
        if last {
            self.aw.pop_front();
            self.b_due += 1;
        }
        for (k, ad) in alt_addr.iter().enumerate() {
            // the slave places the strobed bytes into the word of the literal address (the strobes follow the INCR lanes the master drives)
            let e = self.alt[k].entry(ad >> 6).or_insert(([0; 64], 0));
            for i in 0..64 {
                if (strb >> i) & 1 == 1 {
                    e.0[i] = data[i];
                    e.1 |= 1 << i;
                }
            }
        }
        let full = strb == u64::MAX;
        let on = self.on;
        let mut w = self.mem.remove(&word_addr).unwrap_or_else(Word::new);
        if !full {
            // wr_bytes: the read phase of the read-modify-write finds the old word's error (PG353 "Read-Modify-Write Flow")
            if let Some(p) = w.poison
                && on
            {
                self.event(word_addr, &w, p, true);
            }
            // the unstrobed bytes are what the read phase returned (corrected unless ECC is off)
            w.data = w.view(on);
        }
        for i in st..hi {
            if (strb >> i) & 1 == 1 {
                w.data[i] = data[i];
                w.known |= 1 << i;
            }
        }
        w.poison = None;
        w.alt = None;
        w.fixed = fixed;
        let hold = self.fi_hold.0 as u64 | (self.fi_hold.1 as u64) << 32;
        let mk = |fd: u64, fe: u8| {
            let n = fd.count_ones() + fe.count_ones();
            Poison { kind: match n { 1 => Kind::Ce, 2 => Kind::Ue, _ => Kind::Other }, fd, fe, beat: 0 }
        };
        if let Some((fd, fe)) = self.fi.take() {
            self.fi_d = [0; 2];
            self.fi_e = 0;
            if self.lost_seen {
                // the XOR is before the encoding: the flipped data is valid data
                let v = w.beat(0) ^ fd;
                w.data[..8].copy_from_slice(&v.to_le_bytes());
            } else {
                w.poison = Some(mk(fd, fe));
            }
        }
        // the hypothesis that FI_D / FI_ECC never clear (V4-INJ-3): the register contents are injected into every write
        if hold != 0 || self.fi_hold.2 != 0 {
            let p = mk(hold, self.fi_hold.2);
            if self.rep {
                w.poison = Some(p);
            } else {
                w.alt = Some(p);
            }
        }
        self.mem.insert(word_addr, w);
    }

    fn event(&mut self, word_addr: u64, w: &Word, p: Poison, rmw: bool) {
        let b0 = w.beat(p.beat as usize);
        let chk = ddr4_mig::ecc::encode(b0) ^ p.fe;
        match p.kind {
            Kind::Ce => {
                self.cnt = self.cnt.saturating_add(1);
                self.events += 1;
                let cap = Cap { addr: word_addr << 6, mask: 1 << p.beat, data: b0, chk };
                let s = &mut self.ce;
                s.status = true;
                if rmw { s.rmws += 1 } else { s.reads += 1 }
                if s.cap.is_none() {
                    s.cap = Some(cap);
                }
                s.hist.push(cap);
            }
            Kind::Ue => {
                let cap = Cap { addr: word_addr << 6, mask: 1 << p.beat, data: b0 ^ p.fd, chk };
                let s = &mut self.ue;
                s.status = true;
                if rmw { s.rmws += 1 } else { s.reads += 1 }
                if s.cap.is_none() {
                    s.cap = Some(cap);
                }
                s.hist.push(cap);
            }
            Kind::Other => {}
        }
    }

    fn read_beat(&mut self, rdata: &[u8], rresp: u8) {
        let Some(b) = self.ar.front_mut() else { return };
        let (st, hi) = b.window();
        let word_addr = b.beat_addr() >> 6;
        let alt_addr = [alt_beat(b, 0) >> 6, alt_beat(b, 3) >> 6];
        b.beat += 1;
        if b.beat == b.len as usize + 1 {
            self.ar.pop_front();
        }
        let on = self.on;
        let Some(mut w) = self.mem.get(&word_addr).cloned() else { return };
        let known = |i: usize| (w.known >> i) & 1 == 1;
        let fits = |want: &[u8; 64], resp: u8| resp == rresp && (st..hi).all(|i| !known(i) || rdata[i] == want[i]);
        let on_pred = |p: Option<Poison>| -> (u8, [u8; 64]) {
            let mut x = w.clone();
            x.poison = p;
            (if p.is_some_and(|p| p.kind == Kind::Ue) && on { 2 } else { 0 }, x.view(on))
        };
        let (want_resp, want) = on_pred(w.poison);
        if !fits(&want, want_resp) {
            // not what the shadow says: which rule does the observation fit
            let raw0 = |p: Poison| {
                let mut d = w.data;
                d[..8].copy_from_slice(&(w.beat(0) ^ p.fd).to_le_bytes());
                d
            };
            let mut verdict: Option<&'static str> = None;
            let mut adopt: Option<Poison> = None;
            if let Some(p) = w.poison.filter(|p| p.kind != Kind::Other) {
                let beat1 = Poison { beat: 1, ..p };
                let (r1, d1) = on_pred(Some(beat1));
                let silent = fits(&raw0(p), 0);
                if (p.kind == Kind::Ue || !on) && fits(&d1, r1) {
                    verdict = Some("V4-INJ-1");
                } else if p.kind == Kind::Ce && on && rresp == 2 && fits(&w.data, 2) {
                    verdict = Some("V4-AXI-2");
                } else if p.kind == Kind::Ce && !on && fits(&w.data, 0) {
                    verdict = Some("V4-DEC-1");
                } else if on && silent {
                    // the data is the corrupted data with no error signalled: the shell lost the error (INJ-2), or answered OKAY (UE) / did not correct (CE):
                    // the status registers say which
                    self.pending.push((p.kind == Kind::Ce, if p.kind == Kind::Ue { "V4-AXI-2" } else { "V4-DEC-1" }, "V4-INJ-2"));
                    verdict = Some("");
                }
            }
            if verdict.is_none()
                && let Some(p) = w.alt
            {
                let (r, d) = on_pred(Some(p));
                if fits(&d, r) {
                    // an injection nobody asked for: the registers were not cleared after the first injection
                    self.rep = true;
                    verdict = Some("V4-INJ-3");
                    adopt = Some(p);
                }
            }
            if verdict.is_none() && rresp == 0 {
                // the word as a FIXED- or reserved-burst-literal slave would hold it
                for k in 0..2 {
                    let (d, kn) = self.alt[k].get(&alt_addr[k]).copied().unwrap_or(([0; 64], 0));
                    let lit = |i: usize| if (kn >> i) & 1 == 1 { d[i] } else { 0 };
                    if (st..hi).all(|i| !known(i) || rdata[i] == lit(i)) && (st..hi).any(|i| known(i) && lit(i) != w.data[i]) {
                        verdict = Some("V4-AXI-1");
                    }
                }
            }
            if let Some(p) = adopt {
                // the shadow takes the shell's behaviour from here on, so that one fault is one report
                w.poison = Some(p);
                if let Some(m) = self.mem.get_mut(&word_addr) {
                    m.poison = Some(p);
                }
            }
            match verdict {
                Some("") => {}
                Some(id) => self.flag(id, format!("word {word_addr:#x}: resp {rresp}, data as the {id} behaviour")),
                // a response the rule does not allow: not OKAY on a word with nothing to report, or neither OKAY nor SLVERR
                None if rresp != 0 && (w.poison.is_none() || rresp != 2) => self.flag("V4-AXI-2", format!("word {word_addr:#x}: rresp {rresp}")),
                None if w.poison.is_none() && rresp == 0 => {
                    let i = (st..hi).find(|&i| known(i) && rdata[i] != w.data[i]).unwrap_or(st);
                    self.flag("V4-DATA-1", format!("word {word_addr:#x} byte {i} (window {st}..{hi}): read {:#x}, written {:#x}, known {:#x}", rdata[i], w.data[i], w.known))
                }
                None => {
                    let bytes = |d: &[u8]| d[st..(st + 8).min(hi)].iter().map(|b| format!("{b:02x}")).collect::<String>();
                    self.flag("V4-DEC-1", format!("word {word_addr:#x}: read data not as ECC_ON_OFF={on} gives, resp {rresp}: got {} want {} (window {st}..{hi}, poison {:?}, known {:#x})", bytes(rdata), bytes(&want), w.poison, w.known))
                }
            }
        }
        if let Some(p) = w.poison {
            if on {
                self.event(word_addr, &w, p, false);
            } else if p.kind != Kind::Other {
                self.off_reads += 1;
            }
        }
    }

    // ------------------------------------------------------------------------------------------------ AXI4-Lite
    fn lite(&mut self, s: &Snap) {
        let (i, o) = (&s.lite, &s.lout);
        if i.awvalid && o.awready {
            self.l_aw.push_back(i.awaddr);
        }
        if i.wvalid && o.wready {
            self.l_w.push_back(i.wdata);
        }
        while !self.l_aw.is_empty() && !self.l_w.is_empty() {
            let (a, d) = (self.l_aw.pop_front().unwrap(), self.l_w.pop_front().unwrap());
            self.reg_write(a, d);
            self.l_b_due += 1;
        }
        if i.arvalid && o.arready {
            self.l_ar.push_back(i.araddr);
        }
        // protocol: a response only after its request, held until accepted
        if o.bvalid && self.l_b_due == 0 {
            self.flag("V4-LITE-2", "bvalid without a completed write".into());
        }
        if self.prev_b.0 && !self.prev_b.1 && !o.bvalid {
            self.flag("V4-LITE-2", "bvalid dropped before bready".into());
        }
        if o.rvalid && self.l_ar.is_empty() && !self.prev_r.0 {
            self.flag("V4-LITE-2", "rvalid without a read request".into());
        }
        if self.prev_r.0 && !self.prev_r.1 && !o.rvalid {
            self.flag("V4-LITE-2", "rvalid dropped before rready".into());
        }
        if o.bvalid && i.bready {
            self.l_b_due = self.l_b_due.saturating_sub(1);
            if o.bresp != 0 {
                self.flag("V4-LITE-1", format!("bresp {}", o.bresp));
            }
        }
        if o.rvalid && i.rready {
            let addr = self.l_ar.pop_front().unwrap_or(0);
            if o.rresp != 0 {
                self.flag("V4-LITE-1", format!("rresp {} for {addr:#x}", o.rresp));
            }
            self.reg_read(addr, o.rdata, s.irq);
        }
        self.prev_b = (o.bvalid, i.bready);
        self.prev_r = (o.rvalid, i.rready);
    }

    fn reg_write(&mut self, a: u32, v: u32) {
        match a & !3 {
            0x00 => {
                if self.ce.status && v & 2 == 0 {
                    self.ce.zero_written = true;
                }
                if self.ue.status && v & 1 == 0 {
                    self.ue.zero_written = true;
                }
                if v & 2 != 0 {
                    self.ce.status = false;
                    self.ce.cap = None;
                    self.ce.reads = 0;
                    self.ce.rmws = 0;
                    self.ce.zero_written = false;
                    self.sup[0] = false;
                    self.mask_bad[0] = false;
                }
                if v & 1 != 0 {
                    self.ue.status = false;
                    self.ue.cap = None;
                    self.ue.reads = 0;
                    self.ue.rmws = 0;
                    self.ue.zero_written = false;
                    self.sup[1] = false;
                    self.mask_bad[1] = false;
                }
            }
            0x04 => {
                self.irq_ce = v & 2 != 0;
                self.irq_ue = v & 1 != 0;
                self.wrote_irq = true;
            }
            0x08 => {
                self.on = v & 1 != 0;
                self.wrote_on = true;
            }
            0x0c => self.cnt = v as u8,
            0x300 if self.ecc_test && self.on => self.fi_d[0] = v,
            0x304 if self.ecc_test && self.on => self.fi_d[1] = v,
            0x380 if self.ecc_test => self.fi_e = v as u8,
            _ => {}
        }
        if matches!(a & !3, 0x300 | 0x304 | 0x380) && self.ecc_test {
            let d = self.fi_d[0] as u64 | (self.fi_d[1] as u64) << 32;
            self.fi = if d != 0 || self.fi_e != 0 { Some((d, self.fi_e)) } else { None };
            // the never-cleared hypothesis follows the writes with no clearing
            match a & !3 {
                0x300 if self.on => self.fi_hold.0 = v,
                0x304 if self.on => self.fi_hold.1 = v,
                0x380 => self.fi_hold.2 = v as u8,
                _ => {}
            }
        }
    }

    fn reg_read(&mut self, a: u32, v: u32, irq: bool) {
        let a = a & !3;
        let settled = self.settled();
        let known_reg = matches!(a, 0x00 | 0x04 | 0x08 | 0x0c | 0x100 | 0x104 | 0x180 | 0x1c0 | 0x1c4 | 0x200 | 0x204 | 0x280 | 0x2c0 | 0x2c4);
        if !known_reg {
            // reserved, write-only (FI_*) and the 144-bit words
            self.compares += 1;
            if v != DEAD {
                self.flag("V4-ECC-1", format!("read of {a:#x} returned {v:#x}, want 0xDEADDEAD"));
            }
            return;
        }
        if !settled {
            self.skipped += 1;
            return;
        }
        self.compares += 1;
        match a {
            0x00 => {
                // ambiguous read observations: the event was logged (the first rule) or it was not (the second)
                for (ce, logged, lost) in std::mem::take(&mut self.pending) {
                    let bit = if ce { 2 } else { 1 };
                    let id = if v & bit != 0 { logged } else { lost };
                    self.flag(id, format!("an error was read without the expected signalling (status {v:#x})"));
                    if id == lost {
                        self.sup[if ce { 0 } else { 1 }] = true;
                        self.lost_seen = true;
                        self.cnt = 0;
                        for sd in [&mut self.ce, &mut self.ue] {
                            sd.status = false;
                            sd.cap = None;
                            sd.reads = 0;
                            sd.rmws = 0;
                        }
                    }
                }
                let want = (self.ce.status as u32) << 1 | self.ue.status as u32;
                if v != want {
                    self.status_mismatch(v, want);
                }
                // the interrupt output follows the status the register shows and the enables (Table 37)
                let want_irq = (v & 2 != 0 && self.irq_ce) || (v & 1 != 0 && self.irq_ue);
                if irq != want_irq {
                    self.flag("V4-ECC-3", format!("interrupt {irq} with ECC_STATUS {v:#x}, EN_IRQ ce {} ue {}", self.irq_ce, self.irq_ue));
                }
            }
            0x04 => {
                let want = (self.irq_ce as u32) << 1 | self.irq_ue as u32;
                if v != want {
                    self.flag(if self.wrote_irq { "V4-LITE-3" } else { "V4-ECC-3" }, format!("ECC_EN_IRQ read {v:#x}, want {want:#x}"));
                    // the shadow follows what the shell holds from here on
                    self.irq_ce = v & 2 != 0;
                    self.irq_ue = v & 1 != 0;
                }
            }
            0x08 => {
                let want = self.on as u32;
                if v != want {
                    self.flag(if self.wrote_on { "V4-LITE-3" } else { "V4-ECC-4" }, format!("ECC_ON_OFF read {v:#x}, want {want:#x}"));
                    self.on = v & 1 != 0;
                    self.fi = None;
                    self.fi_d = [0; 2];
                    self.fi_e = 0;
                }
            }
            0x0c => {
                let want = self.cnt as u32;
                if v != want {
                    let id = if v < want {
                        if self.events > 255 && want == 255 {
                            "V4-ECC-5"
                        } else if self.ce.reads == 0 && self.ce.rmws > 0 && !self.lost_seen {
                            "V4-CAP-3"
                        } else {
                            "V4-INJ-2"
                        }
                    } else if self.off_reads > 0 {
                        "V4-ECC-4"
                    } else {
                        self.rep = true;
                        "V4-INJ-3"
                    };
                    self.flag(id, format!("CE_CNT read {v}, want {want}"));
                    if id != "V4-ECC-5" {
                        self.sup[0] = true;
                        self.cnt = v as u8;
                    } else {
                        self.cnt = 255;
                    }
                }
                self.off_reads = 0;
            }
            0x100 | 0x104 | 0x180 | 0x1c0 | 0x1c4 => self.cap_read(a, v, true),
            _ => self.cap_read(a, v, false),
        }
    }

    fn status_mismatch(&mut self, got: u32, want: u32) {
        for (bit, side) in [(2u32, 0usize), (1, 1)] {
            let (g, w) = (got & bit != 0, want & bit != 0);
            if g == w {
                continue;
            }
            let s = if side == 0 { &self.ce } else { &self.ue };
            let id = if w && !g {
                if s.reads == 0 && s.rmws > 0 && !self.lost_seen {
                    "V4-CAP-3"
                } else if s.zero_written {
                    "V4-ECC-2"
                } else {
                    "V4-INJ-2"
                }
            } else if self.off_reads > 0 {
                "V4-ECC-4"
            } else {
                self.rep = true;
                "V4-INJ-3"
            };
            let msg = format!("ECC_STATUS read {got:#x}, want {want:#x}");
            self.flag(id, msg);
            self.sup[side] = true;
            if side == 0 { self.ce.status = g } else { self.ue.status = g }
        }
    }

    fn cap_read(&mut self, a: u32, v: u32, ce: bool) {
        let si = if ce { 0 } else { 1 };
        let side = if ce { &self.ce } else { &self.ue };
        let Some(cap) = side.cap else { return };
        if self.sup[si] {
            return;
        }
        let hist: Vec<Cap> = side.hist.iter().filter(|h| **h != cap).copied().collect();
        let first = if ce { "V4-ECC-6" } else { "V4-ECC-7" };
        let off = a & 0xff;
        let hi = |c: &Cap| (c.addr >> 32) as u32 & 0x00ff_ffff | (c.mask as u32) << 24;
        let (want, other): (u32, Vec<u32>) = match off {
            0x00 => (cap.data as u32, hist.iter().map(|h| h.data as u32).collect()),
            0x04 => ((cap.data >> 32) as u32, hist.iter().map(|h| (h.data >> 32) as u32).collect()),
            0x80 => (cap.chk as u32, hist.iter().map(|h| h.chk as u32).collect()),
            0xc0 => (cap.addr as u32, hist.iter().map(|h| h.addr as u32).collect()),
            _ => (hi(&cap), hist.iter().map(hi).collect()),
        };
        if v == want {
            return;
        }
        if off == 0xc4 && v & 0x00ff_ffff == want & 0x00ff_ffff {
            let gm = v >> 24;
            self.flag(if gm == 0 { "V4-CAP-2" } else { "V4-INJ-1" }, format!("{a:#x}: burst mask {gm:#x}, want {:#x}", want >> 24));
            self.mask_bad[si] = true;
            return;
        }
        if self.mask_bad[si] && matches!(off, 0x00 | 0x04 | 0x80) {
            // the error is in another beat than the first: its data and check bits are that beat's
            return;
        }
        if other.contains(&v) && v != 0 {
            self.flag(first, format!("{a:#x}: read {v:#x}, want the first error's {want:#x}"));
        } else if off == 0xc0 || off == 0xc4 {
            self.flag("V4-CAP-1", format!("{a:#x}: read {v:#x}, want {want:#x}"));
        } else {
            self.flag("V4-CAP-4", format!("{a:#x}: read {v:#x}, want {want:#x}"));
        }
    }
}
