// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The ECC control / status registers of the Versal Soft DDR4 Memory Controller (PG353 v1.0, 2025-06-25, "AXI4-Lite Slave Control/Status Register Map",
//! Tables 35-50) as a pure register model: the AXI4-Lite control port behind `s_axi_ctrl_*` (PG353 Table 34) and the `interrupt` output.
//! Rules `V4-ECC-n` cite the table; the history column is PG353's Revision History (no entry names these registers: the earliest revision on disk, 2021-11-03, is the date).
//! Reads of reserved or write-only registers return 0xDEADDEAD, writes to read-only or reserved registers are ignored (the guide's own sentence above Table 35).

use std::sync::atomic::{AtomicUsize, Ordering};

pub const DEAD: u32 = 0xdead_dead;

macro_rules! rules {
    ($($v:ident, $id:literal, $clause:literal, $limit:literal, $text:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rule { $($v),* }
        impl Rule {
            pub const ALL: &'static [Rule] = &[$(Rule::$v),*];
            /// (id, clause, limit, text)
            pub fn info(self) -> (&'static str, &'static str, &'static str, &'static str) {
                match self { $(Rule::$v => ($id, $clause, $limit, $text)),* }
            }
        }
    };
}

rules! {
    Map, "V4-ECC-1", "Table 35 and the sentence above it", "offsets 0x00-0x0C, 0x100-0x10C, 0x180, 0x1C0-0x1C4, 0x200-0x20C, 0x280, 0x2C0-0x2C4, 0x300-0x30C, 0x380", "reads of reserved or write-only registers return 0xDEADDEAD; writes to read-only or reserved registers are ignored";
    Status, "V4-ECC-2", "Table 36 (ECC_STATUS)", "bit 1 CE_STATUS, bit 0 UE_STATUS", "each status bit is set by the first occurrence of its error type and cleared only by writing 1 to it; a write cannot set it";
    Irq, "V4-ECC-3", "Table 37 (ECC_EN_IRQ)", "bit 1 CE_EN_IRQ, bit 0 UE_EN_IRQ", "the Interrupt output is (CE_STATUS and CE_EN_IRQ) or (UE_STATUS and UE_EN_IRQ)";
    OnOff, "V4-ECC-4", "Table 38 (ECC_ON_OFF)", "reset value = C_ECC_ONOFF_RESET_VALUE", "with ECC_ON_OFF = 0 an error is neither corrected-and-counted nor recorded on read (generation on write stays on); with 1 every error is captured";
    CeCnt, "V4-ECC-5", "Table 39 (CE_CNT), \"CE_CNT\" text", "8 bits, saturating at 0xFF", "CE_CNT counts correctable errors, does not wrap at its maximum and can be cleared or preset by a write";
    CeFirst, "V4-ECC-6", "Tables 40-47 (CE_FFA, CE_FFD, CE_FFE)", "address bits [55:0], ecc_single in [63:56]", "the first correctable error's address, ecc_single, corrected data and ECC are held until CE_STATUS is cleared, which re-arms the capture";
    UeFirst, "V4-ECC-7", "Tables 48-51 (UE_FFA, UE_FFD, UE_FFE)", "address bits [55:0], ecc_multiple in [63:56]", "the first uncorrectable error's address, ecc_multiple, uncorrected data and ECC are held until UE_STATUS is cleared, which re-arms the capture";
    Inject, "V4-ECC-8", "Table 35 note 2", "ECC_TEST = 1", "FI_D* and FI_ECC exist only when the ECC_TEST parameter is 1: write-only, otherwise reserved";
    FiOff, "V4-ECC-10", "Chapter 5, ECC Enable/Disable", "ECC_ON_OFF = 0", "FI_D0-FI_D3 are not writable while ECC_ON_OFF = 0 (FI_ECC is, as the sentence names the data registers only)";
    FiClear, "V4-ECC-11", "Tables 56-61 (FI_D*, FI_ECC), Fault Injection", "after the injection", "FI_D and FI_ECC clear themselves after the fault has been injected into the datapath, not before";
    Wide, "V4-ECC-9", "Table 35 note 1, Tables 44-47", "DQ width 72 or 144", "data bits 64-127 (CE_FFD / UE_FFD [127:64], FI_D [127:64]) and the 16-bit ECC field exist only for a 144-bit DQ width";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    ReservedReadsZero,
    StatusSetByWrite,
    StatusWritesZeroClear,
    IrqIgnoresEnable,
    OnOffResetWrong,
    OffStillRecords,
    CntWraps,
    CeFirstOverwritten,
    CeNotRearmed,
    UeFirstOverwritten,
    InjectAlwaysThere,
    WideAlwaysThere,
    FiWritableWhenOff,
    FiNotCleared,
}

impl Fault {
    pub const ALL: &'static [Fault] = &[
        Fault::ReservedReadsZero, Fault::StatusSetByWrite, Fault::StatusWritesZeroClear, Fault::IrqIgnoresEnable, Fault::OnOffResetWrong, Fault::OffStillRecords,
        Fault::CntWraps, Fault::CeFirstOverwritten, Fault::CeNotRearmed, Fault::UeFirstOverwritten, Fault::InjectAlwaysThere, Fault::WideAlwaysThere,
        Fault::FiWritableWhenOff, Fault::FiNotCleared,
    ];
    pub fn rule(self) -> Option<Rule> {
        use Fault::*;
        Some(match self {
            None => return Option::None,
            ReservedReadsZero | StatusSetByWrite => Rule::Map,
            StatusWritesZeroClear => Rule::Status,
            IrqIgnoresEnable => Rule::Irq,
            OnOffResetWrong | OffStillRecords => Rule::OnOff,
            CntWraps => Rule::CeCnt,
            CeFirstOverwritten | CeNotRearmed => Rule::CeFirst,
            UeFirstOverwritten => Rule::UeFirst,
            InjectAlwaysThere => Rule::Inject,
            WideAlwaysThere => Rule::Wide,
            FiWritableWhenOff => Rule::FiOff,
            FiNotCleared => Rule::FiClear,
        })
    }
}

static CUR: AtomicUsize = AtomicUsize::new(0);

/// Select the process-wide fault (tests; only effective with the `fault` feature).
pub fn set_fault(f: Fault) {
    if cfg!(feature = "fault") {
        CUR.store(Fault::ALL.iter().position(|x| *x == f).map_or(0, |i| i + 1), Ordering::SeqCst);
    }
}

fn fault() -> Fault {
    if cfg!(feature = "fault") { Fault::ALL.get(CUR.load(Ordering::SeqCst).wrapping_sub(1)).copied().unwrap_or(Fault::None) } else { Fault::None }
}

/// Configuration of the controller that the register file depends on.
#[derive(Clone, Copy, Debug)]
pub struct Cfg {
    /// External memory DQ width including ECC: 72 or 144.
    pub dq_width: u32,
    /// `C_ECC_ONOFF_RESET_VALUE`.
    pub onoff_reset: bool,
    /// `ECC_TEST`: the fault-injection registers exist.
    pub ecc_test: bool,
}

/// The first error of one kind (CE or UE) the controller reports.
#[derive(Clone, Copy, Debug, Default)]
pub struct ErrEvent {
    /// Decoded DRAM address, bits [55:0].
    pub addr: u64,
    /// `ecc_single[7:0]` (CE) / `ecc_multiple[7:0]` (UE): which bursts of the BL8 transfer had the error.
    pub burst_mask: u8,
    pub data: [u32; 4],
    pub ecc: u16,
}

#[derive(Clone, Debug)]
pub struct EccRegs {
    cfg: Cfg,
    ce_status: bool,
    ue_status: bool,
    ce_irq: bool,
    ue_irq: bool,
    on: bool,
    ce_cnt: u8,
    ce: Option<ErrEvent>,
    ue: Option<ErrEvent>,
    /// Fault-inject registers as written (FI_D[127:0], FI_ECC).
    pub fi_d: [u32; 4],
    pub fi_ecc: u32,
    f: Fault,
}

impl EccRegs {
    pub fn new(cfg: Cfg) -> EccRegs {
        let f = fault();
        let on = if f == Fault::OnOffResetWrong { !cfg.onoff_reset } else { cfg.onoff_reset };
        EccRegs { cfg, ce_status: false, ue_status: false, ce_irq: false, ue_irq: false, on, ce_cnt: 0, ce: None, ue: None, fi_d: [0; 4], fi_ecc: 0, f }
    }

    /// The `Interrupt` output (Table 34, Table 37).
    pub fn interrupt(&self) -> bool {
        if self.f == Fault::IrqIgnoresEnable { return self.ce_status || self.ue_status }
        self.ce_status && self.ce_irq || self.ue_status && self.ue_irq
    }

    /// The pending fault injection (FI_D, FI_ECC) the controller XORs into the next write, if any bit is set.
    pub fn injection(&self) -> Option<([u32; 4], u16)> {
        if self.fi_d == [0; 4] && self.fi_ecc == 0 {
            return None;
        }
        Some((self.fi_d, self.fi_ecc as u16))
    }

    /// The controller has applied the injection: the registers clear themselves (V4-ECC-11).
    pub fn injected(&mut self) {
        if self.f == Fault::FiNotCleared {
            return;
        }
        self.fi_d = [0; 4];
        self.fi_ecc = 0;
    }

    /// ECC checking enabled on read.
    pub fn checking(&self) -> bool {
        self.on
    }

    /// A read with a correctable error (the data in `e` is the corrected data).
    pub fn correctable(&mut self, e: ErrEvent) {
        if !self.on && self.f != Fault::OffStillRecords {
            return;
        }
        self.ce_cnt = if self.f == Fault::CntWraps { self.ce_cnt.wrapping_add(1) } else { self.ce_cnt.saturating_add(1) };
        if self.ce.is_none() || self.f == Fault::CeFirstOverwritten {
            self.ce = Some(e);
        }
        self.ce_status = true;
    }

    /// A read with an uncorrectable error (the data in `e` is the uncorrected data).
    pub fn uncorrectable(&mut self, e: ErrEvent) {
        if !self.on && self.f != Fault::OffStillRecords {
            return;
        }
        if self.ue.is_none() || self.f == Fault::UeFirstOverwritten {
            self.ue = Some(e);
        }
        self.ue_status = true;
    }

    fn wide(&self) -> bool {
        self.cfg.dq_width == 144 || self.f == Fault::WideAlwaysThere
    }

    pub fn read(&self, off: u32) -> u32 {
        let (ce, ue) = (self.ce.unwrap_or_default(), self.ue.unwrap_or_default());
        let w = |ev: &ErrEvent, k: usize| if k < 2 || self.wide() { ev.data[k] } else { DEAD };
        match off & !3 {
            0x00 => u32::from(self.ce_status) << 1 | u32::from(self.ue_status),
            0x04 => u32::from(self.ce_irq) << 1 | u32::from(self.ue_irq),
            0x08 => u32::from(self.on),
            0x0c => u32::from(self.ce_cnt),
            0x100 => w(&ce, 0),
            0x104 => w(&ce, 1),
            0x108 => w(&ce, 2),
            0x10c => w(&ce, 3),
            0x180 => u32::from(ce.ecc & if self.wide() { 0xffff } else { 0xff }),
            0x1c0 => ce.addr as u32,
            0x1c4 => (ce.addr >> 32) as u32 & 0x00ff_ffff | u32::from(ce.burst_mask) << 24,
            0x200 => w(&ue, 0),
            0x204 => w(&ue, 1),
            0x208 => w(&ue, 2),
            0x20c => w(&ue, 3),
            0x280 => u32::from(ue.ecc & if self.wide() { 0xffff } else { 0xff }),
            0x2c0 => ue.addr as u32,
            0x2c4 => (ue.addr >> 32) as u32 & 0x00ff_ffff | u32::from(ue.burst_mask) << 24,
            // write-only fault injection and reserved registers
            _ if self.f == Fault::ReservedReadsZero => 0,
            _ => DEAD,
        }
    }

    pub fn write(&mut self, off: u32, v: u32) {
        let inject = self.cfg.ecc_test || self.f == Fault::InjectAlwaysThere;
        let fi_ok = self.on || self.f == Fault::FiWritableWhenOff;
        match off & !3 {
            0x00 => {
                // write 1 to clear; clearing re-arms the capture of the next error of that kind
                if self.f == Fault::StatusWritesZeroClear && v & 2 == 0 {
                    self.ce_status = false;
                }
                if v & 2 != 0 {
                    self.ce_status = false;
                    if self.f != Fault::CeNotRearmed {
                        self.ce = None;
                    }
                }
                if v & 1 != 0 {
                    self.ue_status = false;
                    self.ue = None;
                }
                if self.f == Fault::StatusSetByWrite {
                    self.ce_status |= v >> 4 & 1 != 0;
                }
            }
            0x04 => {
                self.ce_irq = v & 2 != 0;
                self.ue_irq = v & 1 != 0;
            }
            0x08 => self.on = v & 1 != 0,
            0x0c => self.ce_cnt = v as u8,
            0x300 if inject && fi_ok => self.fi_d[0] = v,
            0x304 if inject && fi_ok => self.fi_d[1] = v,
            0x308 if inject && fi_ok && self.wide() => self.fi_d[2] = v,
            0x30c if inject && fi_ok && self.wide() => self.fi_d[3] = v,
            0x380 if inject => self.fi_ecc = v,
            _ => {}
        }
    }
}

/// The conformance suite: probes of the register file against constants written from Tables 35-50. Returns the rules the model breaks right now.
fn on(c: Cfg) -> EccRegs {
    let mut r = EccRegs::new(c);
    r.write(0x08, 1);
    r
}

pub fn conformance() -> Vec<Rule> {
    let mut bad = Vec::new();
    let mut chk = |ok: bool, r: Rule| {
        if !ok {
            bad.push(r);
        }
    };
    let ev = |a: u64, m: u8, d: u32| ErrEvent { addr: a, burst_mask: m, data: [d, d + 1, d + 2, d + 3], ecc: 0xa5 };
    let c72 = Cfg { dq_width: 72, onoff_reset: true, ecc_test: true };
    // Table 35: reserved and write-only read DEADDEAD, read-only registers ignore writes
    let mut r = on(c72);
    chk(r.read(0x10) == DEAD && r.read(0x300) == DEAD && r.read(0x380) == DEAD && r.read(0x340) == DEAD, Rule::Map);
    r.correctable(ev(0x1_2345_6789, 0x81, 0x10));
    r.write(0x100, 0);
    r.write(0x1c0, 0);
    chk(r.read(0x100) == 0x10 && r.read(0x1c0) == 0x2345_6789, Rule::Map);
    // a status bit cannot be set by a write (a fresh file: nothing to clear either)
    let mut r2 = on(c72);
    r2.write(0x00, 0x10);
    r2.write(0x00, 0xffff_fffc);
    chk(r2.read(0x00) == 0, Rule::Map);
    // Table 36: first occurrence sets, write 1 clears only that bit, write 0 changes nothing
    let mut r = on(c72);
    r.correctable(ev(1, 1, 1));
    r.uncorrectable(ev(2, 1, 2));
    chk(r.read(0x00) == 3, Rule::Status);
    r.write(0x00, 0);
    chk(r.read(0x00) == 3, Rule::Status);
    r.write(0x00, 0xffff_fffc);
    chk(r.read(0x00) == 3, Rule::Status);
    r.write(0x00, 2);
    chk(r.read(0x00) == 1, Rule::Status);
    r.write(0x00, 1);
    chk(r.read(0x00) == 0, Rule::Status);
    // Table 37: the interrupt follows status AND enable
    let mut r = on(c72);
    r.correctable(ev(1, 1, 1));
    let mut ok = !r.interrupt();
    r.write(0x04, 1);
    ok &= !r.interrupt();
    r.write(0x04, 2);
    ok &= r.interrupt() && r.read(0x04) == 2;
    r.write(0x00, 2);
    ok &= !r.interrupt();
    r.uncorrectable(ev(2, 1, 2));
    r.write(0x04, 3);
    ok &= r.interrupt();
    chk(ok, Rule::Irq);
    // Table 38: reset value follows the parameter; off = no error recorded (generation is a write-side matter), on = captured
    let off = Cfg { onoff_reset: false, ..c72 };
    let mut r = EccRegs::new(off);
    let mut ok = r.read(0x08) == 0 && !r.checking() && EccRegs::new(c72).read(0x08) == 1;
    r.correctable(ev(1, 1, 1));
    r.uncorrectable(ev(2, 1, 2));
    ok &= r.read(0x00) == 0 && r.read(0x0c) == 0;
    r.write(0x08, 1);
    r.correctable(ev(3, 1, 3));
    ok &= r.read(0x00) == 2 && r.read(0x0c) == 1;
    chk(ok, Rule::OnOff);
    // Table 39: eight bits, saturating, writable
    let mut r = on(c72);
    for k in 0..300 {
        r.correctable(ev(k, 1, 1));
    }
    let mut ok = r.read(0x0c) == 0xff;
    r.write(0x0c, 0x7f);
    r.correctable(ev(1, 1, 1));
    ok &= r.read(0x0c) == 0x80;
    r.write(0x0c, 0x1_00);
    ok &= r.read(0x0c) == 0;
    chk(ok, Rule::CeCnt);
    // Tables 40-47: the first correctable error is held, the burst mask is in the top byte of FFA[63:32], clearing CE_STATUS re-arms
    let mut r = on(c72);
    r.correctable(ev(0x00ab_cdef_0123_4567, 0x81, 0x40));
    r.correctable(ev(0x0099_9999_9999_9999, 0x02, 0x50));
    let mut ok = r.read(0x1c0) == 0x0123_4567 && r.read(0x1c4) == 0x81ab_cdef && r.read(0x100) == 0x40 && r.read(0x104) == 0x41 && r.read(0x180) == 0xa5;
    r.write(0x00, 2);
    r.correctable(ev(0x0011_2233_4455_6677, 0x04, 0x60));
    ok &= r.read(0x1c0) == 0x4455_6677 && r.read(0x1c4) == 0x0411_2233 && r.read(0x100) == 0x60;
    chk(ok, Rule::CeFirst);
    // the same for uncorrectable errors, with ecc_multiple
    let mut r = on(c72);
    r.uncorrectable(ev(0x0012_3456_89ab_cdef, 0xc0, 0x70));
    r.uncorrectable(ev(0x0099_9999_9999_9999, 0x01, 0x80));
    let mut ok = r.read(0x2c0) == 0x89ab_cdef && r.read(0x2c4) == 0xc012_3456 && r.read(0x200) == 0x70 && r.read(0x280) == 0xa5;
    r.write(0x00, 1);
    r.uncorrectable(ev(0x0000_0001_0000_0002, 0x08, 0x90));
    ok &= r.read(0x2c0) == 2 && r.read(0x2c4) == 0x0800_0001 && r.read(0x200) == 0x90;
    chk(ok, Rule::UeFirst);
    // Table 35 note 2: FI registers exist only with ECC_TEST (write-only: reads are DEADDEAD either way, the write is kept or dropped)
    let mut r = on(Cfg { ecc_test: false, ..c72 });
    r.write(0x300, 0x1234);
    r.write(0x380, 0x55);
    let mut ok = r.fi_d[0] == 0 && r.fi_ecc == 0;
    let mut r = on(c72);
    r.write(0x300, 0x1234);
    r.write(0x380, 0x55);
    ok &= r.fi_d[0] == 0x1234 && r.fi_ecc == 0x55;
    chk(ok, Rule::Inject);
    // Table 35 note 1: bits 64-127 and the 16-bit ECC only for 144
    let mut r = on(c72);
    r.correctable(ErrEvent { ecc: 0x10a5, ..ev(1, 1, 0x10) });
    r.write(0x308, 9);
    let mut ok = r.read(0x108) == DEAD && r.read(0x10c) == DEAD && r.read(0x180) == 0xa5 && r.fi_d[2] == 0;
    let mut r = on(Cfg { dq_width: 144, ..c72 });
    r.correctable(ErrEvent { ecc: 0x10a5, ..ev(1, 1, 0x10) });
    r.write(0x308, 9);
    ok &= r.read(0x108) == 0x12 && r.read(0x10c) == 0x13 && r.read(0x180) == 0x10a5 && r.fi_d[2] == 9;
    chk(ok, Rule::Wide);
    // Chapter 5: FI_D not writable while ECC_ON_OFF = 0; FI registers clear after the injection (and not before)
    let mut r = on(c72);
    r.write(0x08, 0);
    r.write(0x300, 0x1234);
    r.write(0x304, 0x5678);
    chk(r.fi_d == [0; 4], Rule::FiOff);
    let mut r = on(c72);
    r.write(0x300, 0x1234);
    r.write(0x380, 0x81);
    let pending = r.injection();
    let kept = r.injection();
    chk(pending == Some(([0x1234, 0, 0, 0], 0x81)) && kept == pending, Rule::FiClear);
    r.injected();
    chk(r.injection().is_none() && r.fi_ecc == 0 && r.fi_d == [0; 4], Rule::FiClear);
    bad.sort();
    bad.dedup();
    bad
}
