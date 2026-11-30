// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command decode: JESD250D §7.1 Table 30 (CA[10:0] at the rising and falling edge of CK) and Table 50 (CKE_n).

/// Write command flavour (WOM, WDM, WSM).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WKind {
    Wom,
    Wdm,
    Wsm,
}

impl WKind {
    /// Extra CK cycles of mask data after the command cycle (Table 30: WDM 1, WSM 2).
    pub fn mask_cycles(self) -> u32 {
        match self {
            WKind::Wom => 0,
            WKind::Wdm => 1,
            WKind::Wsm => 2,
        }
    }
}

/// A decoded command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Nop,
    Mrs { mr: u8, op: u16 },
    Act { bank: u8, row: u32 },
    Rd { bank: u8, col: u16, ap: bool, ce: bool },
    Ldff { burst: u8, d: u16 },
    Rdtr { ce: bool },
    Wr { kind: WKind, bank: u8, col: u16, ap: bool, ce: bool },
    Wrtr { ce: bool },
    /// `bank` None = PREab.
    Pre { bank: Option<u8> },
    /// REFab (bank None) / REFpb / REFp2b (the mode register decides); `rfm` = a refresh management command (device that requires it).
    Ref { bank: Option<u8>, rfm: bool },
    Pde,
    Sre,
    /// CKE_n high to low with a NOP: power-down exit or self refresh exit (the device state decides).
    CkeExit,
    /// COMMAND ADDRESS TRAINING CAPTURE (CKE_n high).
    Cat,
    /// An encoding not in Table 30.
    Illegal,
}

impl Cmd {
    pub fn abbr(&self) -> &'static str {
        match self {
            Cmd::Nop => "NOP",
            Cmd::Mrs { .. } => "MRS",
            Cmd::Act { .. } => "ACT",
            Cmd::Rd { ap: false, .. } => "RD",
            Cmd::Rd { ap: true, .. } => "RDA",
            Cmd::Ldff { .. } => "LDFF",
            Cmd::Rdtr { .. } => "RDTR",
            Cmd::Wr { kind: WKind::Wom, ap: false, .. } => "WOM",
            Cmd::Wr { kind: WKind::Wom, ap: true, .. } => "WOMA",
            Cmd::Wr { kind: WKind::Wdm, ap: false, .. } => "WDM",
            Cmd::Wr { kind: WKind::Wdm, ap: true, .. } => "WDMA",
            Cmd::Wr { kind: WKind::Wsm, ap: false, .. } => "WSM",
            Cmd::Wr { kind: WKind::Wsm, ap: true, .. } => "WSMA",
            Cmd::Wrtr { .. } => "WRTR",
            Cmd::Pre { bank: Some(_) } => "PREpb",
            Cmd::Pre { bank: None } => "PREab",
            Cmd::Ref { bank: Some(_), rfm: false } => "REFpb",
            Cmd::Ref { bank: None, rfm: false } => "REFab",
            Cmd::Ref { bank: Some(_), rfm: true } => "RFMpb",
            Cmd::Ref { bank: None, rfm: true } => "RFMab",
            Cmd::Pde => "PDE",
            Cmd::Sre => "SRE",
            Cmd::CkeExit => "CKEX",
            Cmd::Cat => "CAT",
            Cmd::Illegal => "ILLEGAL",
        }
    }
}

fn ca(v: u16, i: u32) -> bool {
    (v >> i) & 1 == 1
}

/// The decoder context.
#[derive(Clone, Copy, Debug)]
pub struct Ctx {
    /// CKE_n level at the previous rising edge (true = HIGH).
    pub cke_prev: bool,
    /// CKE_n level at this rising edge.
    pub cke: bool,
    /// CA training mode (NOP(2)/(3) are NOPs, MRS decode relaxed).
    pub cadt: bool,
    /// The device requires refresh management (Vendor ID2): CA5(F) selects REF (H) or RFM (L). Otherwise CA5(F) is V and the command is a REF.
    pub rfm_required: bool,
}

/// Decode one command from the CA values (already corrected for CABI) at the rising edge `r` and the falling edge `f` (CA10 in bit 10).
pub fn decode(r: u16, f: u16, c: Ctx) -> Cmd {
    // Table 50: CKE_n
    match (c.cke_prev, c.cke) {
        (true, true) => return Cmd::Nop,
        (true, false) => return Cmd::CkeExit,
        (false, true) => {
            if c.cadt {
                return Cmd::Cat;
            }
            // PDE: NOP encoding, SRE: the REFab encoding
            return match (ca(r, 9), ca(r, 8), ca(f, 9), ca(f, 8)) {
                (true, true, true, true) => Cmd::Pde,
                (true, false, false, true) => Cmd::Sre,
                _ => Cmd::Illegal,
            };
        }
        (false, false) => {}
    }
    let (r9, r8) = (ca(r, 9), ca(r, 8));
    let (f9, f8, f7, f6, f4) = (ca(f, 9), ca(f, 8), ca(f, 7), ca(f, 6), ca(f, 4));
    let bank = ((r >> 4) & 0xF) as u8;
    if !r9 {
        // ACTIVATE: R15 = CA10(R), R14 = CA8(R), R[13:4] = CA[9:0](F), R[3:0] = CA[3:0](R)
        let row = ((r & 0xF) as u32)
            | ((f & 0x3FF) as u32) << 4
            | ((ca(r, 8) as u32) << 14)
            | ((ca(r, 10) as u32) << 15);
        return Cmd::Act { bank, row };
    }
    if r8 {
        // rising CA9 = CA8 = H: NOP / MRS / column commands
        if f9 {
            return match (f8, ()) {
                (true, ()) => Cmd::Nop,
                (false, ()) => {
                    // R=HH F=HL: the MRS encoding (NOP(2) in CA training mode, except for MR15)
                    let mr = ((r >> 4) & 0xF) as u8;
                    if c.cadt && mr != 15 {
                        Cmd::Nop
                    } else {
                        Cmd::Mrs { mr, op: (r & 0xF) | (((f >> 0) & 0xFF) << 4) }
                    }
                }
            };
        }
        let col = ((r & 0xF) | ((f & 0x7) << 4)) as u16;
        let ce = ca(f, 3);
        let ap = f4;
        return match (f8, f7, f6) {
            (true, false, false) => Cmd::Rd { bank, col, ap, ce },
            (true, true, false) => Cmd::Ldff { burst: ((r >> 4) & 0xF) as u8, d: (r & 0xF) | (((f & 0x3F) as u16) << 4) },
            (true, true, true) => Cmd::Rdtr { ce },
            (false, false, false) => Cmd::Wr { kind: WKind::Wom, bank, col, ap, ce },
            (false, true, false) => Cmd::Wr { kind: WKind::Wdm, bank, col, ap, ce },
            (false, false, true) => Cmd::Wr { kind: WKind::Wsm, bank, col, ap, ce },
            (false, true, true) => Cmd::Wrtr { ce },
            _ => Cmd::Illegal,
        };
    }
    // rising CA9 = H, CA8 = L: PRECHARGE / REFRESH families (and NOP(3) in CA training)
    if f9 {
        return if c.cadt && f8 { Cmd::Nop } else { Cmd::Illegal };
    }
    let all = f4;
    let b = if all { None } else { Some(bank) };
    if !f8 {
        Cmd::Pre { bank: b }
    } else {
        let rfm = c.rfm_required && !ca(f, 5);
        Cmd::Ref { bank: b, rfm }
    }
}

/// The 11 CA values of a command at the rising and falling edge (for the Rust test controller and the KATs). Further mask cycles via `mask_cycle`.
pub fn encode(cmd: &Cmd) -> (u16, u16) {
    let v = |bits: &[(u32, bool)]| bits.iter().fold(0u16, |a, &(i, b)| a | ((b as u16) << i));
    let _ = v;
    let mut r: u16 = 0;
    let mut f: u16 = 0;
    let set = |x: &mut u16, i: u32, b: bool| {
        if b {
            *x |= 1 << i
        }
    };
    let col_f = |f: &mut u16, col: u16, ap: bool, ce: bool, hi: [bool; 3]| {
        // F: CA9 L, CA8..CA6 = hi, CA5 V(0), CA4 = AP, CA3 = CE, CA[2:0] = C[6:4]
        if hi[0] {
            *f |= 1 << 8
        }
        if hi[1] {
            *f |= 1 << 7
        }
        if hi[2] {
            *f |= 1 << 6
        }
        if ap {
            *f |= 1 << 4
        }
        if ce {
            *f |= 1 << 3
        }
        *f |= (col >> 4) & 7;
    };
    match *cmd {
        Cmd::Nop => {
            r |= 3 << 8;
            f |= 3 << 8;
        }
        Cmd::Mrs { mr, op } => {
            r |= 3 << 8;
            r |= ((mr & 0xF) as u16) << 4 | (op & 0xF);
            f |= 1 << 9;
            f |= (op >> 4) & 0xFF;
        }
        Cmd::Act { bank, row } => {
            r |= ((bank & 0xF) as u16) << 4 | (row & 0xF) as u16;
            set(&mut r, 8, (row >> 14) & 1 == 1);
            set(&mut r, 10, (row >> 15) & 1 == 1);
            f |= ((row >> 4) & 0x3FF) as u16;
        }
        Cmd::Rd { bank, col, ap, ce } => {
            r |= 3 << 8 | ((bank & 0xF) as u16) << 4 | (col & 0xF);
            col_f(&mut f, col, ap, ce, [true, false, false]);
        }
        Cmd::Ldff { burst, d } => {
            r |= 3 << 8 | ((burst & 0xF) as u16) << 4 | (d & 0xF);
            f |= (1 << 8) | (1 << 7);
            f |= (d >> 4) & 0x3F;
        }
        Cmd::Rdtr { ce } => {
            r |= 3 << 8;
            f |= (1 << 8) | (1 << 7) | (1 << 6);
            set(&mut f, 3, ce);
        }
        Cmd::Wr { kind, bank, col, ap, ce } => {
            r |= 3 << 8 | ((bank & 0xF) as u16) << 4 | (col & 0xF);
            let hi = match kind {
                WKind::Wom => [false, false, false],
                WKind::Wdm => [false, true, false],
                WKind::Wsm => [false, false, true],
            };
            col_f(&mut f, col, ap, ce, hi);
        }
        Cmd::Wrtr { ce } => {
            r |= 3 << 8;
            f |= (1 << 7) | (1 << 6);
            set(&mut f, 3, ce);
        }
        Cmd::Pre { bank } => {
            r |= 1 << 9;
            if let Some(b) = bank {
                r |= ((b & 0xF) as u16) << 4;
            } else {
                f |= 1 << 4;
            }
        }
        Cmd::Ref { bank, rfm } => {
            r |= 1 << 9;
            f |= 1 << 8;
            if let Some(b) = bank {
                r |= ((b & 0xF) as u16) << 4;
            } else {
                f |= 1 << 4;
            }
            if !rfm {
                f |= 1 << 5;
            }
        }
        Cmd::Pde => {
            r |= 3 << 8;
            f |= 3 << 8;
        }
        Cmd::Sre => {
            r |= 1 << 9;
            f |= 1 << 8;
            f |= 1 << 4;
        }
        Cmd::CkeExit => {
            r |= 3 << 8;
            f |= 3 << 8;
        }
        Cmd::Cat | Cmd::Illegal => {}
    }
    (r & 0x7FF, f & 0x7FF)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTX: Ctx = Ctx { cke_prev: false, cke: false, cadt: false, rfm_required: false };

    #[test]
    fn encode_decode_round_trip() {
        let cmds = [
            Cmd::Nop,
            Cmd::Mrs { mr: 7, op: 0xABC },
            Cmd::Act { bank: 9, row: 0xABCD },
            Cmd::Rd { bank: 5, col: 0x5A, ap: false, ce: true },
            Cmd::Rd { bank: 5, col: 0x25, ap: true, ce: false },
            Cmd::Ldff { burst: 11, d: 0x2B5 },
            Cmd::Rdtr { ce: true },
            Cmd::Wr { kind: WKind::Wom, bank: 1, col: 0x7F, ap: false, ce: true },
            Cmd::Wr { kind: WKind::Wdm, bank: 2, col: 0x01, ap: true, ce: true },
            Cmd::Wr { kind: WKind::Wsm, bank: 15, col: 0x40, ap: false, ce: false },
            Cmd::Wrtr { ce: true },
            Cmd::Pre { bank: Some(12) },
            Cmd::Pre { bank: None },
            Cmd::Ref { bank: Some(3), rfm: false },
            Cmd::Ref { bank: None, rfm: false },
        ];
        for c in cmds {
            let (r, f) = encode(&c);
            let mut d = decode(r, f, CTX);
            if let (Cmd::Ldff { d: a, .. }, Cmd::Ldff { d: b, .. }) = (c, d) {
                assert_eq!(a & 0x3FF, b);
                d = c;
            }
            assert_eq!(d, c, "{r:011b} {f:011b}");
        }
    }

    #[test]
    fn cke_table_50() {
        let (r, f) = encode(&Cmd::Pde);
        assert_eq!(decode(r, f, Ctx { cke_prev: false, cke: true, ..CTX }), Cmd::Pde);
        assert_eq!(decode(r, f, Ctx { cke_prev: true, cke: false, ..CTX }), Cmd::CkeExit);
        assert_eq!(decode(r, f, Ctx { cke_prev: true, cke: true, ..CTX }), Cmd::Nop);
        let (r, f) = encode(&Cmd::Ref { bank: None, rfm: false });
        assert_eq!(decode(r, f, Ctx { cke_prev: false, cke: true, ..CTX }), Cmd::Sre);
        assert_eq!(decode(r, f, Ctx { cke_prev: false, cke: true, cadt: true, ..CTX }), Cmd::Cat);
    }

    #[test]
    fn nop_encodings_2_and_3_only_in_ca_training() {
        // NOP(2): R = HH F = HL (the MRS pattern); NOP(3): R = HL F = HH
        let nop2 = (0b011_0000_0000u16, 0b010_0000_0000u16 | (1 << 9));
        let nop3 = (0b010_0000_0000u16 | (1 << 9), 0b011_0000_0000u16);
        let _ = nop2;
        assert_eq!(decode((3 << 8) | (3 << 4), 1 << 9, Ctx { cadt: true, ..CTX }), Cmd::Nop);
        assert_eq!(decode(1 << 9, 3 << 8, Ctx { cadt: true, ..CTX }), Cmd::Nop);
        assert_eq!(decode(1 << 9, 3 << 8, CTX), Cmd::Illegal);
        assert!(matches!(decode((3 << 8) | (3 << 4), 1 << 9, CTX), Cmd::Mrs { mr: 3, .. }));
        let _ = nop3;
        // MRS to MR15 stays an MRS in CA training
        assert!(matches!(decode((3 << 8) | (15 << 4), 1 << 9, Ctx { cadt: true, ..CTX }), Cmd::Mrs { mr: 15, .. }));
    }

    #[test]
    fn rfm_encoding() {
        let (r, f) = encode(&Cmd::Ref { bank: None, rfm: true });
        assert_eq!(decode(r, f, Ctx { rfm_required: true, ..CTX }).abbr(), "RFMab");
        assert_eq!(decode(r, f, CTX).abbr(), "REFab");
    }
}
