// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Four-state pin groups (HD4) and the channel's input / output pin sets (JESD270-4A §3.1.1 Table 1, §11.1 Table 109).

/// A four-state pin group of up to 64 pins: bit i is unknown (X or Z) when `unk` bit i is set, else it is `val` bit i.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Bits {
    pub val: u64,
    pub unk: u64,
}

impl Bits {
    pub const fn new(val: u64, unk: u64) -> Bits {
        Bits { val: val & !unk, unk }
    }
    pub const fn known(val: u64) -> Bits {
        Bits { val, unk: 0 }
    }
    /// `n` unknown bits.
    pub const fn x(n: u32) -> Bits {
        Bits { val: 0, unk: if n >= 64 { u64::MAX } else { (1u64 << n) - 1 } }
    }
    pub const fn bit(b: bool) -> Bits {
        Bits { val: b as u64, unk: 0 }
    }
    pub fn get(&self, i: u32) -> Option<bool> {
        if (self.unk >> i) & 1 == 1 { None } else { Some((self.val >> i) & 1 == 1) }
    }
    pub fn level(&self) -> Option<bool> {
        self.get(0)
    }
    pub fn is_known(&self, mask: u64) -> bool {
        self.unk & mask == 0
    }
    /// Bits of `mask` that differ (value or knownness).
    pub fn diff(&self, o: &Bits, mask: u64) -> u64 {
        ((self.val ^ o.val) | (self.unk ^ o.unk)) & mask
    }
    pub fn masked(&self, mask: u64) -> Bits {
        Bits { val: self.val & mask, unk: self.unk & mask }
    }
    /// Bits `lo..lo+n`.
    pub fn field(&self, lo: u32, n: u32) -> Bits {
        let m = if n >= 64 { u64::MAX } else { (1u64 << n) - 1 };
        Bits { val: (self.val >> lo) & m, unk: (self.unk >> lo) & m }
    }
}

/// Channel inputs, sampled on every [`crate::Device::eval`]. Bidirectional pins (DQ, DBI, ECC, DPAR) are the resolved net values (the
/// device ignores them while it drives them). SEV is an output only (inputs on SEV during writes are ignored, §5 Table 20 note 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub ck_t: Bits,
    pub ck_c: Bits,
    pub reset_n: Bits,
    /// R[9:0].
    pub r: Bits,
    /// C[7:0].
    pub c: Bits,
    pub apar: Bits,
    pub arfu: Bits,
    /// DQ[63:0] (DQ[31:0] = PC0).
    pub dq: Bits,
    /// DBI[7:0] (DBI[3:0] = PC0).
    pub dbi: Bits,
    /// ECC[3:0] (ECC[1:0] = PC0).
    pub ecc: Bits,
    /// DPAR[1:0].
    pub dpar: Bits,
    /// SEV[3:0]: driven by the device, except that the pins are bidirectional in the DWORD loopback modes (§6.8.2 f): PC0 = [1:0], PC1 = [3:2].
    pub sev: Bits,
    /// WDQS0/1 _t and _c, bit = pseudo channel.
    pub wdqs_t: Bits,
    pub wdqs_c: Bits,
    /// RA: the redundant command / address lane; RD[3:0]: the redundant data lanes (lane repair, §6.7).
    pub ra: Bits,
    pub rd: Bits,
    /// The IEEE 1500 port (§13.2): WRCK, WRST_n, WSI, SelectWIR, CaptureWR, ShiftWR, UpdateWR.
    pub wrck: Bits,
    pub wrst_n: Bits,
    pub wsi: Bits,
    pub select_wir: Bits,
    pub capture_wr: Bits,
    pub shift_wr: Bits,
    pub update_wr: Bits,
}

impl Default for PinsIn {
    /// Power-on state: RESET_n low, clock low/high, everything else unknown (undriven), strobes static.
    fn default() -> Self {
        PinsIn {
            ck_t: Bits::known(0),
            ck_c: Bits::known(1),
            reset_n: Bits::known(0),
            r: Bits::x(10),
            c: Bits::x(8),
            apar: Bits::x(1),
            arfu: Bits::x(1),
            dq: Bits::x(64),
            dbi: Bits::x(8),
            ecc: Bits::x(4),
            dpar: Bits::x(2),
            sev: Bits::x(4),
            wdqs_t: Bits::known(0),
            wdqs_c: Bits::known(3),
            ra: Bits::x(1),
            rd: Bits::x(4),
            wrck: Bits::known(0),
            wrst_n: Bits::known(0),
            wsi: Bits::known(0),
            select_wir: Bits::known(0),
            capture_wr: Bits::known(0),
            shift_wr: Bits::known(0),
            update_wr: Bits::known(0),
        }
    }
}

/// Channel outputs with output enables (the shell does `assign DQ = dq_oe ? dq : 'z` per bit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    pub dq: Bits,
    pub dq_oe: u64,
    pub dbi: Bits,
    pub dbi_oe: u64,
    pub ecc: Bits,
    pub ecc_oe: u64,
    pub sev: Bits,
    pub sev_oe: u64,
    pub dpar: Bits,
    pub dpar_oe: u64,
    pub rdqs_t: Bits,
    pub rdqs_c: Bits,
    /// The RDQS pair, AERR, DERR and CATTRIP are driven (valid) from tINIT6 after RESET_n assertion on (§4.1 step 2).
    pub ctl_drv: bool,
    pub aerr: Bits,
    pub derr: Bits,
    pub cattrip: Bits,
    /// RD[3:0] with output enables (a lane repair shifts a data lane onto the redundant pin) and WSO.
    pub rd: Bits,
    pub rd_oe: u64,
    pub wso: Bits,
}
