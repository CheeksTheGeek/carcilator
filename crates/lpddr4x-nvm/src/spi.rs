// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SPI / QSPI port (JESD326-4A §10): mode 0 only, the mandatory commands of Table 134 in the 1S-1S-1S and 1S-1S-4S formats, READ-ID
//! (Table 135), the SPI timing rules of Table 133 and the program / erase / register semantics defined in docs/design/lpddr4x-nvm.md LD10.
//!
//! The port is event driven: [`Spi::eval`] sees every change of SPI_CS_n, SPI_CK and SPI_DQ with its time. Inputs are sampled at SPI_CK
//! rising edges, outputs change at falling edges (the shell adds tOV).

use crate::config::Config;
use crate::memory::B4;
use crate::nvm::{self, INT_BAR, INT_SPI, Nvm, Op, SR_ERR};
use crate::pins::{Bits, PinsIn};
use crate::report::Sink;
use crate::rules::Rule;
use crate::timing::{Limit, Timings};

pub const OP_SFDP: u8 = 0x5A;
pub const OP_READ: u8 = 0x03;
pub const OP_RDID: u8 = 0x9F;
pub const OP_RDSR: u8 = 0x05;
pub const OP_WREN: u8 = 0x06;
pub const OP_WRDI: u8 = 0x04;
/// Erase opcode: given by the SFDP in the standard (Table 134); defined here (LD10).
pub const OP_ERASE: u8 = 0xDC;
pub const OP_RDREG: u8 = 0x65;
pub const OP_WRREG: u8 = 0x71;
pub const OP_PROG: u8 = 0x12;
pub const OP_PROG_QUAD: u8 = 0x34;
pub const OP_FAST_QUAD: u8 = 0x6C;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Sfdp,
    Read,
    ReadId,
    ReadStatus,
    Wren,
    Wrdi,
    Erase,
    ReadReg,
    WriteReg,
    Program,
    FastRead,
}

#[derive(Clone, Copy, Debug)]
struct OpSpec {
    kind: Kind,
    name: &'static str,
    addr_bytes: u32,
    latency: u32,
    /// Data lines (1 or 4) of the data phase.
    data_lines: u32,
    /// The data phase is read (device drives).
    out: bool,
    /// Data-changing command (tCSHI_2 applies after it).
    writes: bool,
}

fn op_spec(code: u8, cfg: &Config) -> Option<OpSpec> {
    let s = |kind, name, addr_bytes, latency, data_lines, out, writes| Some(OpSpec { kind, name, addr_bytes, latency, data_lines, out, writes });
    match code {
        OP_SFDP => s(Kind::Sfdp, "Read SFDP", 3, 8, 1, true, false),
        OP_READ => s(Kind::Read, "Read Zero Latency", 3, 0, 1, true, false),
        OP_RDID => s(Kind::ReadId, "Read ID", 0, 0, 1, true, false),
        OP_RDSR => s(Kind::ReadStatus, "Read Status Register", 0, 0, 1, true, false),
        OP_WREN => s(Kind::Wren, "Write Enable", 0, 0, 1, false, true),
        OP_WRDI => s(Kind::Wrdi, "Write Disable", 0, 0, 1, false, true),
        OP_ERASE => s(Kind::Erase, "Erase", 4, 0, 1, false, true),
        OP_RDREG => s(Kind::ReadReg, "Read Any Register", 4, 0, 1, true, false),
        OP_WRREG => s(Kind::WriteReg, "Write Any Register", 4, 0, 1, false, true),
        OP_PROG => s(Kind::Program, "Program", 4, 0, 1, false, true),
        OP_PROG_QUAD => s(Kind::Program, "Program (quad)", 4, 0, 4, false, true),
        OP_FAST_QUAD => s(Kind::FastRead, "Read Fast", 4, cfg.nvm.fast_read_latency as u32, 4, true, false),
        _ => None,
    }
}

/// One transaction in flight.
#[derive(Clone, Debug)]
struct Xact {
    rises: u32,
    code: u8,
    spec: Option<OpSpec>,
    /// Commands the device does not accept right now (unknown, busy): the rest of the transaction is ignored.
    ignore: bool,
    addr: u64,
    /// The bytes of the data-in phase.
    data: Vec<u8>,
    cur: u8,
    cur_n: u32,
    /// Output state.
    out_byte: B4,
    out_idx: u32,
    /// The device sampled its inputs at the last rising edge (for tIHD).
    sampled_last: bool,
    /// The address (and its bank) was checked for the current output byte.
    bar_event_done: bool,
}

#[derive(Clone, Debug)]
pub struct Spi {
    prev: Option<(bool, bool, Bits)>,
    cs_low: bool,
    t_cs_fall: u64,
    t_cs_rise: Option<u64>,
    t_ck_rise: Option<u64>,
    t_ck_fall: Option<u64>,
    t_dq_change: u64,
    last_write: bool,
    x: Option<Xact>,
    out: Bits,
    oe: u32,
    /// SPI unavailable before this time (after DEVRST_n high) and the rule a use before it breaks.
    avail_at: u64,
    avail_rule: Rule,
    t_rise_prev_period: Option<u64>,
    page_bytes: u64,
    sector_bytes: u64,
    cfg: Config,
}

fn lim(rule: Rule, l: Limit) -> Limit {
    crate::lim(rule, l)
}

impl Spi {
    pub fn new(cfg: &Config) -> Spi {
        Spi {
            prev: None,
            cs_low: false,
            t_cs_fall: 0,
            t_cs_rise: None,
            t_ck_rise: None,
            t_ck_fall: None,
            t_dq_change: 0,
            last_write: false,
            x: None,
            out: Bits::x(4),
            oe: 0,
            avail_at: 0,
            avail_rule: Rule::tINIT3,
            t_rise_prev_period: None,
            page_bytes: cfg.nvm.page_bytes as u64,
            sector_bytes: cfg.nvm.sector_bytes as u64,
            cfg: *cfg,
        }
    }

    /// DEVRST_n high at `t`: the port is available at `t + after` (tINIT3 at power-up, tSPR later).
    pub fn set_available(&mut self, at: u64, rule: Rule) {
        self.avail_at = at;
        self.avail_rule = rule;
    }

    /// DEVRST_n low: the transaction in flight is abandoned.
    pub fn reset(&mut self) {
        self.x = None;
        self.cs_low = false;
        self.oe = 0;
        self.out = Bits::x(4);
        self.prev = None;
        self.t_cs_rise = None;
        self.t_ck_rise = None;
        self.t_ck_fall = None;
    }

    pub fn outputs(&self) -> (Bits, u32) {
        (self.out, self.oe)
    }

    /// Which SPI_DQ lines the device samples now (for tIHD / X checks).
    fn in_mask(&self) -> u32 {
        let Some(x) = &self.x else { return 0 };
        let Some(sp) = x.spec else {
            return if x.rises < 8 { 1 } else { 0 };
        };
        let cmd_addr = 8 + sp.addr_bytes * 8;
        if x.rises < cmd_addr {
            1
        } else if x.ignore || sp.out {
            0
        } else if sp.kind == Kind::Program || sp.kind == Kind::WriteReg {
            if sp.data_lines == 4 { 0xF } else { 1 }
        } else {
            0
        }
    }

    /// Evaluate the SPI pins at time `t`.
    pub fn eval(&mut self, t: u64, p: &PinsIn, nvm: &mut Nvm, tim: &Timings, sink: &mut Sink) {
        let cs = p.spi_cs_n.level();
        let ck = p.spi_ck.level();
        if cs.is_none() || ck.is_none() {
            // an unknown chip select or clock while the port is selected or the clock toggles
            if self.cs_low || cs.is_none() {
                if self.prev.map(|x| x.0 != cs.unwrap_or(true)).unwrap_or(true) || self.prev.is_none() {
                    sink.report(Rule::X_spi, None, None, format!("SPI_CS_n = {:?}, SPI_CK = {:?}", cs, ck));
                }
                self.prev = None;
                return;
            }
        }
        let (cs, ck) = (cs.unwrap_or(true), ck.unwrap_or(false));
        // the DQ lines the device samples must be known at the sampling edge (checked at the rise); remember changes
        let dq = p.spi_dq;
        let Some((pcs, pck, pdq)) = self.prev else {
            self.prev = Some((cs, ck, dq));
            self.cs_low = !cs;
            if !cs {
                self.begin(t, ck, nvm, tim, sink);
            }
            return;
        };
        self.prev = Some((cs, ck, dq));
        let tp = |ns: i64| ns * 1000;
        // 1. chip select falling
        if pcs && !cs {
            self.cs_low = true;
            self.begin(t, ck, nvm, tim, sink);
        }
        // 2. data line changes (tIHD)
        let mask = self.in_mask();
        let dq_changed = (dq.diff(&pdq, 0xF) & mask) != 0;
        if dq_changed {
            if self.cs_low && self.x.as_ref().is_some_and(|x| x.sampled_last) {
                if let Some(tr) = self.t_ck_rise {
                    let l = lim(Rule::tIHD, tim.min("tIHD"));
                    if (t - tr) as i64 <= l.ps - 1 && !pck {
                        // changed while CK is low shortly after the rise? (hold is measured from the rising edge)
                    }
                    if ((t - tr) as i64) < l.ps {
                        sink.report(Rule::tIHD, None, None, format!("SPI_DQ changed {} ps after the rising edge < tIHD {} ps", t - tr, l.ps));
                    }
                }
            }
            self.t_dq_change = t;
        }
        // 3. clock edges
        if !pck && ck {
            self.on_rise(t, cs, dq, nvm, tim, sink);
        } else if pck && !ck {
            self.on_fall(t, cs, nvm, tim, sink);
        }
        // 4. chip select rising
        if !pcs && cs {
            self.cs_low = false;
            self.end(t, ck, nvm, tim, sink);
        }
        let _ = tp;
    }

    fn begin(&mut self, t: u64, ck: bool, nvm: &mut Nvm, tim: &Timings, sink: &mut Sink) {
        nvm.tick(t);
        if t < self.avail_at {
            sink.report(self.avail_rule, None, None, format!("SPI_CS_n low at {t} ps, the SPI port is available at {} ps", self.avail_at));
        }
        // tCSHI between transactions
        if let Some(tr) = self.t_cs_rise {
            let (rule, name) = if self.last_write { (Rule::tCSHI_2, "tCSHI_2") } else { (Rule::tCSHI_1, "tCSHI_1") };
            let l = lim(rule, tim.min(name));
            if ((t - tr) as i64) < l.ps {
                sink.report(rule, None, None, format!("SPI_CS_n high for {} ps < {} {} ps", t - tr, name, l.ps));
            }
        }
        // CK must be low when CS# falls (mode 0), for tCKLCSL
        let l = lim(Rule::tCKLCSL, tim.min("tCKLCSL"));
        if ck {
            sink.report(Rule::tCKLCSL, None, None, "SPI_CK high when SPI_CS_n falls (only CPOL = CPHA = 0 is supported)".into());
        } else if let Some(tf) = self.t_ck_fall
            && ((t - tf) as i64) < l.ps
        {
            sink.report(Rule::tCKLCSL, None, None, format!("SPI_CK low for {} ps < tCKLCSL {} ps before SPI_CS_n falls", t - tf, l.ps));
        }
        self.t_cs_fall = t;
        self.t_ck_rise = None;
        self.t_rise_prev_period = None;
        self.oe = 0;
        self.out = Bits::x(4);
        self.x = Some(Xact {
            rises: 0,
            code: 0,
            spec: None,
            ignore: false,
            addr: 0,
            data: Vec::new(),
            cur: 0,
            cur_n: 0,
            out_byte: B4::default(),
            out_idx: u32::MAX,
            sampled_last: false,
            bar_event_done: false,
        });
    }

    fn on_rise(&mut self, t: u64, cs: bool, dq: Bits, nvm: &mut Nvm, tim: &Timings, sink: &mut Sink) {
        if cs {
            // a clock rise while CS# is high: tCSHCKH after CS# rising
            if let Some(tr) = self.t_cs_rise {
                let l = lim(Rule::tCSHCKH, tim.min("tCSHCKH"));
                if ((t - tr) as i64) < l.ps {
                    sink.report(Rule::tCSHCKH, None, None, format!("SPI_CK rose {} ps after SPI_CS_n went high < tCSHCKH {} ps", t - tr, l.ps));
                }
            }
            self.t_ck_rise = Some(t);
            return;
        }
        // tCSLCKH
        let l = lim(Rule::tCSLCKH, tim.min("tCSLCKH"));
        if ((t - self.t_cs_fall) as i64) < l.ps {
            sink.report(Rule::tCSLCKH, None, None, format!("SPI_CK rose {} ps after SPI_CS_n fell < tCSLCKH {} ps", t - self.t_cs_fall, l.ps));
        }
        // clock period and duty
        if let Some(tr) = self.t_ck_rise {
            let period = (t - tr) as i64;
            let l = lim(Rule::tSPI_CK, tim.min("tSPI_CK"));
            if period < l.ps {
                sink.report(Rule::tSPI_CK, None, None, format!("SPI_CK period {period} ps < {} ps", l.ps));
            }
            if let Some(tf) = self.t_ck_fall
                && tf > tr
                && tf >= self.t_cs_fall
            {
                // the high pulse against the period it starts (rise to rise); the low pulse is judged against its own period at the next fall
                let high = (tf - tr) as i64;
                let hp = high * 100_000 / period;
                let (hmin, hmax) = (crate::lim(Rule::tSPI_CKH, Limit::new(Self::pct(tim, "tSPI_CKH", false), 0)).ps, Self::pct(tim, "tSPI_CKH", true));
                if hp < hmin || hp > hmax {
                    sink.report(Rule::tSPI_CKH, None, None, format!("SPI_CK high {high} ps of the {period} ps period is {}.{:03} %, outside 45..55 %", hp / 1000, hp % 1000));
                }
            }
        }
        self.t_ck_rise = Some(t);
        let mask = self.in_mask();
        let Some(x) = self.x.as_mut() else { return };
        x.sampled_last = mask != 0;
        if mask != 0 {
            let l = lim(Rule::tISU, tim.min("tISU"));
            if (t.saturating_sub(self.t_dq_change) as i64) < l.ps && self.t_dq_change > self.t_cs_fall {
                sink.report(Rule::tISU, None, None, format!("SPI_DQ changed {} ps before the rising edge < tISU {} ps", t - self.t_dq_change, l.ps));
            }
            if dq.unk & mask != 0 {
                sink.report(Rule::X_spi, None, None, "SPI_DQ unknown at a sampling edge".to_string());
            }
        }
        let rises = x.rises;
        x.rises += 1;
        if rises < 8 {
            // command byte, MSB first on DQ0
            x.code = (x.code << 1) | (dq.val & 1) as u8;
            if rises == 7 {
                let code = x.code;
                self.decode(code, t, nvm, tim, sink);
            }
            return;
        }
        let Some(sp) = x.spec else { return };
        let ca = 8 + sp.addr_bytes * 8;
        if rises < ca {
            x.addr = (x.addr << 1) | (dq.val & 1) as u64;
            return;
        }
        if x.ignore || sp.out || rises < ca + sp.latency {
            return;
        }
        // data in
        let (bits, shift) = if sp.data_lines == 4 { (4u32, 4u32) } else { (1, 1) };
        x.cur = (x.cur << shift) | (dq.val & ((1 << bits) - 1)) as u8;
        x.cur_n += bits;
        if x.cur_n >= 8 {
            x.data.push(x.cur);
            x.cur = 0;
            x.cur_n = 0;
        }
    }

    fn decode(&mut self, code: u8, t: u64, nvm: &mut Nvm, _tim: &Timings, sink: &mut Sink) {
        let spec = op_spec(code, &self.cfg);
        let busy = nvm.busy(t);
        let Some(x) = self.x.as_mut() else { return };
        x.spec = spec;
        let Some(sp) = spec else {
            x.ignore = true;
            sink.report(Rule::SPI_opcode, None, None, format!("SPI opcode {code:#04x} is not a command of the part"));
            Self::refused(nvm, t);
            return;
        };
        let allowed_busy = matches!(sp.kind, Kind::ReadStatus | Kind::ReadId | Kind::Sfdp | Kind::ReadReg);
        if busy && !allowed_busy {
            x.ignore = true;
            sink.report(Rule::SPI_busy, None, None, format!("{} while the device is BUSY (embedded operation running)", sp.name));
            Self::refused(nvm, t);
        }
    }

    fn refused(nvm: &mut Nvm, t: u64) {
        nvm.err = true;
        nvm.event(INT_SPI, t);
    }

    fn pct(tim: &Timings, n: &str, max: bool) -> i64 {
        let p = tim.param(n);
        let c = if max { p.and_then(|p| p.max) } else { p.and_then(|p| p.min) };
        match c {
            Some(crate::timing::Resolved::Frac(m)) => m,
            _ => {
                if max { 100_000 } else { 0 }
            }
        }
    }

    fn on_fall(&mut self, t: u64, cs: bool, nvm: &mut Nvm, tim: &Timings, sink: &mut Sink) {
        let prev_fall = self.t_ck_fall;
        self.t_ck_fall = Some(t);
        if cs {
            return;
        }
        // tSPI_CKL: the low pulse (fall to the next rise) against the period it starts (fall to fall)
        if let (Some(tf0), Some(tr)) = (prev_fall, self.t_ck_rise)
            && tr > tf0
            && tf0 >= self.t_cs_fall
        {
            let (low, period) = ((tr - tf0) as i64, (t - tf0) as i64);
            let lp = low * 100_000 / period;
            let (lmin, lmax) = (crate::lim(Rule::tSPI_CKL, Limit::new(Self::pct(tim, "tSPI_CKL", false), 0)).ps, Self::pct(tim, "tSPI_CKL", true));
            if lp < lmin || lp > lmax {
                sink.report(Rule::tSPI_CKL, None, None, format!("SPI_CK low {low} ps of the {period} ps period is {}.{:03} %, outside 45..55 %", lp / 1000, lp % 1000));
            }
        }
        let cfg = self.cfg;
        let Some(sp) = self.x.as_ref().and_then(|x| x.spec) else { return };
        let (rises, ignore) = {
            let x = self.x.as_ref().expect("transaction");
            (x.rises, x.ignore)
        };
        let ds = 8 + sp.addr_bytes * 8 + sp.latency;
        if !sp.out || ignore || rises < ds {
            self.oe = 0;
            self.out = Bits::x(4);
            return;
        }
        nvm.tick(t);
        let b = rises - ds;
        let (byte_i, bit): (u32, u32) = if sp.data_lines == 4 { (b / 2, b % 2) } else { (b / 8, b % 8) };
        let first = if sp.data_lines == 4 { bit == 0 } else { bit == 0 };
        if first || self.x.as_ref().is_some_and(|x| x.out_idx != byte_i) {
            let byte = self.fetch(sp, byte_i, nvm, &cfg, t, sink);
            let x = self.x.as_mut().expect("transaction");
            x.out_byte = byte;
            x.out_idx = byte_i;
        }
        let x = self.x.as_ref().expect("transaction");
        let ob = x.out_byte;
        if sp.data_lines == 4 {
            let nib = if bit == 0 { ob.val >> 4 } else { ob.val & 0xF };
            let nu = if bit == 0 { ob.unk >> 4 } else { ob.unk & 0xF };
            self.out = Bits::new(nib as u32, nu as u32);
            self.oe = 0xF;
        } else {
            let sh = 7 - bit;
            self.out = Bits::new((((ob.val >> sh) & 1) as u32) << 1, (((ob.unk >> sh) & 1) as u32) << 1);
            self.oe = 0b0010;
        }
    }

    /// The byte `idx` of the read stream of `sp`.
    fn fetch(&mut self, sp: OpSpec, idx: u32, nvm: &mut Nvm, cfg: &Config, t: u64, sink: &mut Sink) -> B4 {
        let x = self.x.as_mut().expect("transaction");
        match sp.kind {
            Kind::ReadStatus => B4 { val: nvm.status(t), unk: 0 },
            Kind::ReadId => B4 { val: read_id(cfg, idx as usize), unk: 0 },
            Kind::Sfdp => B4 { val: sfdp(cfg, x.addr + idx as u64), unk: 0 },
            Kind::ReadReg => match nvm.read_reg(x.addr as u32, t) {
                Some(v) if x.addr <= u32::MAX as u64 => B4 { val: v, unk: 0 },
                _ => {
                    if x.addr > u32::MAX as u64 || !Nvm::is_reg(x.addr as u32) {
                        if idx == 0 {
                            sink.report(Rule::SPI_reg, None, None, format!("Read Any Register at {:#x}: not a register", x.addr));
                        }
                        B4 { val: 0, unk: 0xFF }
                    } else {
                        B4 { val: 0, unk: 0xFF }
                    }
                }
            },
            Kind::Read | Kind::FastRead => {
                let base = x.addr;
                // interleaved read: groups of 8 data bytes + 1 ECC byte (§10.7.2)
                let (addr, is_ecc) = if nvm.ior & 1 == 1 {
                    let g = (idx / 9) as u64;
                    let w = idx % 9;
                    (base + g * 8 + w.min(8) as u64, w == 8)
                } else {
                    (base + idx as u64, false)
                };
                if addr >= cfg.bytes() {
                    return B4 { val: 0, unk: 0xFF };
                }
                let bank = ((addr >> (cfg.addr_bits() - 3)) & 7) as u32;
                if nvm.bank_is_lpddr(bank) {
                    if !x.bar_event_done {
                        x.bar_event_done = true;
                        nvm.event(INT_BAR, t);
                    }
                    return B4 { val: 0, unk: 0xFF };
                }
                if is_ecc { nvm.array.ecc(base + (idx / 9) as u64 * 8) } else { nvm.array.get(addr) }
            }
            _ => B4::default(),
        }
    }

    fn end(&mut self, t: u64, ck: bool, nvm: &mut Nvm, tim: &Timings, sink: &mut Sink) {
        self.t_cs_rise = Some(t);
        self.oe = 0;
        self.out = Bits::x(4);
        // tCKLCSH: CK low for 8 ns before CS# rises
        let l = lim(Rule::tCKLCSH, tim.min("tCKLCSH"));
        if ck {
            sink.report(Rule::tCKLCSH, None, None, "SPI_CK high when SPI_CS_n rises".into());
        } else if let Some(tf) = self.t_ck_fall
            && self.t_ck_rise.is_some_and(|r| tf >= r)
            && ((t - tf) as i64) < l.ps
        {
            sink.report(Rule::tCKLCSH, None, None, format!("SPI_CK low for {} ps < tCKLCSH {} ps before SPI_CS_n rises", t - tf, l.ps));
        }
        let Some(x) = self.x.take() else { return };
        self.last_write = x.spec.is_some_and(|s| s.writes);
        nvm.tick(t);
        let Some(sp) = x.spec else {
            if x.rises < 8 && x.rises > 0 {
                sink.report(Rule::SPI_len, None, None, format!("SPI transaction of {} clocks ends inside the command byte", x.rises));
            }
            return;
        };
        let cfg = self.cfg;
        let fixed = 8 + sp.addr_bytes * 8;
        if x.ignore {
            return;
        }
        if x.rises < fixed || (x.rises - fixed) % 8 != 0 && !sp.out && sp.data_lines == 1 {
            sink.report(Rule::SPI_len, Some(sp.name), None, format!("{} ended after {} clocks, the command and address take {}", sp.name, x.rises, fixed));
            return;
        }
        let addr = x.addr;
        match sp.kind {
            Kind::Wren => {
                nvm.wel = true;
                nvm.err = false;
            }
            Kind::Wrdi => nvm.wel = false,
            Kind::Erase => {
                if !self.write_ok(nvm, sp, t, sink) {
                    return;
                }
                if addr >= cfg.bytes() {
                    sink.report(Rule::SPI_prog, Some(sp.name), None, format!("erase address {addr:#x} beyond the density"));
                    Self::refused(nvm, t);
                    return;
                }
                let bank = ((addr >> (cfg.addr_bits() - 3)) & 7) as u32;
                if nvm.bank_is_lpddr(bank) {
                    nvm.event(INT_BAR, t);
                    nvm.err = true;
                    nvm.wel = false;
                    return;
                }
                let base = addr & !(self.sector_bytes - 1);
                nvm.start(Op::Erase { base, len: self.sector_bytes }, t);
            }
            Kind::WriteReg => {
                if !self.write_ok(nvm, sp, t, sink) {
                    return;
                }
                if x.data.is_empty() {
                    sink.report(Rule::SPI_len, Some(sp.name), None, "Write Any Register without its data byte".into());
                    return;
                }
                let v = x.data[0];
                nvm.wel = false;
                if addr > u32::MAX as u64 || !Nvm::is_reg(addr as u32) {
                    sink.report(Rule::SPI_reg, Some(sp.name), None, format!("Write Any Register at {addr:#x}: not a register"));
                    nvm.err = true;
                    return;
                }
                match addr as u32 {
                    nvm::REG_STATUS => {
                        // read only; writing it clears the sticky error bit
                        nvm.err = nvm.err && v & SR_ERR == 0;
                    }
                    nvm::REG_BAR => nvm.bar = v,
                    nvm::REG_TEMP => nvm.start(Op::Temp, t),
                    nvm::REG_IOR => nvm.ior = v & 1,
                    nvm::REG_ICR => nvm.icr = v & 7,
                    nvm::REG_ISR => nvm.isr &= !v,
                    _ => {}
                }
            }
            Kind::Program => {
                if !self.write_ok(nvm, sp, t, sink) {
                    return;
                }
                self.program(&x, sp, t, nvm, sink);
            }
            _ => {}
        }
    }

    /// The WEL / busy gate of the operations that change data.
    fn write_ok(&mut self, nvm: &mut Nvm, sp: OpSpec, t: u64, sink: &mut Sink) -> bool {
        if !nvm.wel {
            sink.report(Rule::SPI_wel, Some(sp.name), None, format!("{} without a preceding Write Enable", sp.name));
            Self::refused(nvm, t);
            return false;
        }
        true
    }

    fn program(&mut self, x: &Xact, sp: OpSpec, t: u64, nvm: &mut Nvm, sink: &mut Sink) {
        let cfg = self.cfg;
        let addr = x.addr;
        if x.data.is_empty() {
            return;
        }
        if addr >= cfg.bytes() {
            sink.report(Rule::SPI_prog, Some(sp.name), None, format!("program address {addr:#x} beyond the density"));
            Self::refused(nvm, t);
            return;
        }
        let bank = ((addr >> (cfg.addr_bits() - 3)) & 7) as u32;
        if nvm.bank_is_lpddr(bank) {
            nvm.event(INT_BAR, t);
            nvm.err = true;
            nvm.wel = false;
            return;
        }
        let page_base = addr & !(self.page_bytes - 1);
        let off = addr - page_base;
        let mut data: Vec<(u64, B4)> = Vec::new();
        let mut ecc: Vec<(u64, B4)> = Vec::new();
        let mut poison = None;
        if nvm.ior & 1 == 1 {
            // interleaved: 8 data bytes + 1 ECC byte, multiples of 32 B of data on 32 B boundaries (§10.7.1)
            let groups = x.data.len() / 9;
            if !x.data.len().is_multiple_of(36) || !addr.is_multiple_of(32) {
                sink.report(Rule::SPI_prog, Some(sp.name), None, format!("interleaved program of {} bytes at {addr:#x}: needs multiples of 36 bytes (32 B data + 4 B ECC) on a 32 B boundary", x.data.len()));
                poison = Some((page_base, self.page_bytes));
            }
            for g in 0..groups {
                for k in 0..8 {
                    data.push((addr + (g * 8 + k) as u64, B4 { val: x.data[g * 9 + k], unk: 0 }));
                }
                ecc.push((addr + (g * 8) as u64, B4 { val: x.data[g * 9 + 8], unk: 0 }));
            }
        } else {
            for (i, b) in x.data.iter().enumerate() {
                data.push((addr + i as u64, B4 { val: *b, unk: 0 }));
            }
        }
        let end = off + if nvm.ior & 1 == 1 { (x.data.len() / 9 * 8) as u64 } else { x.data.len() as u64 };
        if end > self.page_bytes {
            sink.report(Rule::SPI_prog, Some(sp.name), None, format!("{} bytes loaded at page offset {off} overrun the {}-byte program buffer", x.data.len(), self.page_bytes));
            poison = Some((page_base, self.page_bytes));
            data.retain(|(a, _)| *a < page_base + self.page_bytes);
        }
        nvm.start(Op::Program { data, ecc, poison }, t);
    }
}

/// READ-ID (Table 135): byte `i`.
pub fn read_id(cfg: &Config, i: usize) -> u8 {
    let n = &cfg.nvm;
    let dens = (cfg.density_mbit / 32).saturating_sub(1).min(255) as u8;
    let bl = match cfg.bl {
        crate::config::BlSupport::Bl16 => 1,
        crate::config::BlSupport::Bl32 => 2,
        crate::config::BlSupport::Both => 3,
    };
    match i {
        0 => n.manufacturer_id,
        1 => n.device_id,
        2 => n.version[0],
        3 => n.version[1],
        4 => 47,
        5 => dens,
        6 => {
            if cfg.row_bytes == 32 {
                1
            } else {
                2
            }
        }
        7 => bl | 0b100 | 0b1000 | (cfg.proto.readid_code() << 5),
        8 => cfg.msv.trcd_ns.min(255) as u8,
        9 => n.fast_read_latency,
        10 => cfg.msv.trc_ns.min(255) as u8,
        11 => encode_tspr(cfg.msv.tspr_us),
        12 => {
            let f = 1_000_000 / cfg.tck_ps.max(1) as u64;
            let codes = [266u64, 533, 800, 1066, 1333, 1600, 1866, 2133];
            codes.iter().position(|c| f <= *c + 1).unwrap_or(7) as u8
        }
        13..=31 => 0xFF,
        32..=35 => nvm::REG_BAR.to_be_bytes()[i - 32],
        36..=39 => nvm::REG_TEMP.to_be_bytes()[i - 36],
        40..=43 => nvm::REG_IOR.to_be_bytes()[i - 40],
        44..=47 => nvm::REG_ICR.to_be_bytes()[i - 44],
        48..=51 => nvm::REG_ISR.to_be_bytes()[i - 48],
        _ => 0xFF,
    }
}

/// tSPR byte: [4:0] n, [7:5] m, value n x 10^m us (Table 135 byte 11).
pub fn encode_tspr(us: u32) -> u8 {
    for m in 0..8u32 {
        let d = 10u64.pow(m);
        if (us as u64).is_multiple_of(d) && us as u64 / d <= 31 {
            return ((m as u8) << 5) | (us as u64 / d) as u8;
        }
    }
    0xFF
}

pub fn decode_tspr(b: u8) -> u64 {
    (b & 31) as u64 * 10u64.pow((b >> 5) as u32)
}

/// SFDP byte (signature plus a short block defined here: erase opcode, sector / page sizes, status bit positions).
pub fn sfdp(cfg: &Config, a: u64) -> u8 {
    match a {
        0 => b'S',
        1 => b'F',
        2 => b'D',
        3 => b'P',
        4 => 0x06,
        5 => 0x01,
        6 => 0x00,
        7 => 0xFF,
        8 => OP_ERASE,
        9 => cfg.nvm.sector_bytes.trailing_zeros() as u8,
        10 => cfg.nvm.page_bytes.trailing_zeros() as u8,
        11 => 0,
        12 => 1,
        13 => 1,
        14 => 0,
        _ => 0xFF,
    }
}
