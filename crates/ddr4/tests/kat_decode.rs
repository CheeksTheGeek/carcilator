// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-DDR4 (command decode, burst order): every Table 35 row with every V/X cell randomised, every Table 36 row,
//! every unknown-pin case, and Table 37 transcribed independently of the implementation.

use ddr4::Bits;
use ddr4::command::{CaFrame, Command, DecodeCtx, decode};
use ddr4::generated::{CKE_ROWS, COMMAND_ROWS};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn bits(&mut self, n: u32) -> u32 {
        (self.next() as u32) & ((1 << n) - 1)
    }
}

/// One cell of the truth table -> pin values (value, unknown) for `n` pins.
fn cell(rng: &mut Rng, c: &str, n: u32) -> Bits {
    match c {
        "H" => Bits::known((1 << n) - 1),
        "L" => Bits::known(0),
        // X: any level including undefined.
        "X" => {
            let u = rng.bits(n);
            Bits::new(rng.bits(n), u)
        }
        // V, BG, BA, RA, CA, OP code, RFU, RA(...): a defined level.
        _ => Bits::known(rng.bits(n)),
    }
}

fn frame_for(row: &ddr4::spec::CommandRow, rng: &mut Rng) -> (CaFrame, bool) {
    let mut a = Bits::default();
    let mut put = |b: Bits, at: u32| {
        a.val |= b.val << at;
        a.unk |= b.unk << at;
    };
    put(cell(rng, row.a9_a0, 10), 0);
    put(cell(rng, row.a10_ap, 1), 10);
    // A17, A13, A11
    let x = cell(rng, row.a17_a13_a11, 3);
    put(Bits::new(x.val & 1, x.unk & 1), 11);
    put(Bits::new(x.val >> 1 & 1, x.unk >> 1 & 1), 13);
    put(Bits::new(x.val >> 2 & 1, x.unk >> 2 & 1), 17);
    put(cell(rng, row.a12_bc_n, 1), 12);
    put(cell(rng, row.we_n_a14, 1), 14);
    put(cell(rng, row.cas_n_a15, 1), 15);
    put(cell(rng, row.ras_n_a16, 1), 16);
    let f = CaFrame {
        t_ps: 0,
        cycle: 0,
        cke: cell(rng, row.cke_cur, 1),
        cs_n: cell(rng, row.cs_n, 1),
        act_n: cell(rng, row.act_n, 1),
        a,
        bg: cell(rng, row.bg, 2),
        ba: cell(rng, row.ba, 2),
        c: cell(rng, row.c2_c0, 3),
        par: Bits::known(0),
        odt: Bits::known(0),
    };
    (f, row.cke_prev == "H")
}

#[test]
fn every_truth_table_row_decodes() {
    let mut rng = Rng(0x9e3779b97f4a7c15);
    let mut n = 0;
    for row in COMMAND_ROWS {
        for _ in 0..200 {
            let (f, cke_prev) = frame_for(row, &mut rng);
            // RD/WR with A12 = V are the fixed-BL forms; L/H the on-the-fly forms.
            let otf = row.a12_bc_n == "L" || row.a12_bc_n == "H";
            let in_sr = row.abbr == "SRX";
            let cmd = decode(
                &f,
                DecodeCtx {
                    cke_prev,
                    otf,
                    in_self_refresh: in_sr,
                },
            );
            assert_eq!(
                cmd.abbr(),
                row.abbr,
                "row {} decoded as {cmd:?} from {f:?}",
                row.name
            );
            n += 1;
        }
    }
    assert_eq!(n, 27 * 200);
}

#[test]
fn decoded_fields() {
    let f = |a: u32, bg: u32, ba: u32| CaFrame {
        t_ps: 0,
        cycle: 0,
        cke: Bits::known(1),
        cs_n: Bits::known(0),
        act_n: Bits::known(1),
        a: Bits::known(a),
        bg: Bits::known(bg),
        ba: Bits::known(ba),
        c: Bits::known(0),
        par: Bits::known(0),
        odt: Bits::known(0),
    };
    let ctx = DecodeCtx {
        cke_prev: true,
        otf: true,
        in_self_refresh: false,
    };
    // RDAS4: RAS=H CAS=L WE=H, A10=1, A12=0, col 0x2a5.
    let c = decode(&f(1 << 16 | 1 << 14 | 1 << 10 | 0x2a5, 1, 3), ctx);
    assert_eq!(
        c,
        Command::Rd {
            bg: 1,
            ba: 3,
            col: 0x2a5,
            ap: true,
            burst: ddr4::BurstSel::Otf4
        }
    );
    // MRS to MR6 (BG0=1, BA=10) with opcode A13..A0 and A17.
    let c = decode(&f(1 << 17 | 0x2abc, 1, 2), ctx);
    assert_eq!(
        c,
        Command::Mrs {
            mr: 6,
            op: 1 << 17 | 0x2abc,
            bg1: false
        }
    );
    let c = decode(&f(0, 3, 2), ctx);
    assert!(matches!(
        c,
        Command::Mrs {
            mr: 6,
            bg1: true,
            ..
        }
    ));
    // ACT: RAS/CAS/WE are row A16..A14.
    let mut fa = f(0x3ffff, 0, 1);
    fa.act_n = Bits::known(0);
    assert_eq!(
        decode(&fa, ctx),
        Command::Act {
            bg: 0,
            ba: 1,
            row: 0x3ffff
        }
    );
    // REF with BG0 (FGR on-the-fly select).
    assert_eq!(decode(&f(1 << 14, 1, 0), ctx), Command::Ref { bg0: true });
}

#[test]
fn unknown_and_illegal_encodings() {
    let base = CaFrame {
        t_ps: 0,
        cycle: 0,
        cke: Bits::known(1),
        cs_n: Bits::known(0),
        act_n: Bits::known(1),
        a: Bits::known(1 << 16 | 1 << 15 | 1 << 14),
        bg: Bits::known(0),
        ba: Bits::known(0),
        c: Bits::known(0),
        par: Bits::known(0),
        odt: Bits::known(0),
    };
    let on = DecodeCtx {
        cke_prev: true,
        otf: false,
        in_self_refresh: false,
    };
    let mut f = base;
    f.cs_n = Bits::x(1);
    assert_eq!(decode(&f, on), Command::Unknown { pin: "CS_n" });
    let mut f = base;
    f.act_n = Bits::x(1);
    assert_eq!(decode(&f, on), Command::Unknown { pin: "ACT_n" });
    for (bit, pin) in [(16, "RAS_n/A16"), (15, "CAS_n/A15"), (14, "WE_n/A14")] {
        let mut f = base;
        f.a.unk |= 1 << bit;
        assert_eq!(decode(&f, on), Command::Unknown { pin });
    }
    let mut f = base;
    f.cke = Bits::x(1);
    assert_eq!(decode(&f, on), Command::Unknown { pin: "CKE" });
    // A10 selects PRE/PREA and ZQCL/ZQCS: unknown -> unknown command.
    let mut f = base;
    f.a = Bits::new(1 << 15, 1 << 10);
    assert_eq!(decode(&f, on), Command::Unknown { pin: "A10/AP" });
    // CKE H->L with an ACT: illegal; CKE L->H with a RD: illegal; CKE L->H with NOP outside SR: illegal.
    let mut f = base;
    f.cke = Bits::known(0);
    f.act_n = Bits::known(0);
    assert!(matches!(decode(&f, on), Command::Illegal { .. }));
    let off = DecodeCtx {
        cke_prev: false,
        otf: false,
        in_self_refresh: false,
    };
    let mut f = base;
    f.a = Bits::known(1 << 16 | 1 << 14);
    assert!(matches!(decode(&f, off), Command::Illegal { .. }));
    assert!(matches!(decode(&base, off), Command::Illegal { .. }));
    let sr = DecodeCtx {
        in_self_refresh: true,
        ..off
    };
    assert_eq!(decode(&base, sr), Command::Srx { nop: true });
    // RFU row.
    let mut f = base;
    f.a = Bits::known(1 << 15 | 1 << 14);
    assert_eq!(decode(&f, on), Command::Rfu);
}

/// Table 36: every CKE row maps to the decoded command for its state.
#[test]
fn cke_truth_table_rows() {
    for row in CKE_ROWS {
        let cke_prev = row.cke_prev == "H";
        let cke = row.cke_cur == "H";
        let in_sr = row.current_state == "Self Refresh";
        let mut f = CaFrame {
            t_ps: 0,
            cycle: 0,
            cke: Bits::bit(cke),
            cs_n: Bits::known(1),
            act_n: Bits::x(1),
            a: Bits::x(18),
            bg: Bits::x(2),
            ba: Bits::x(2),
            c: Bits::x(3),
            par: Bits::x(1),
            odt: Bits::known(0),
        };
        if row.cmd_n == "REFRESH" {
            f.cs_n = Bits::known(0);
            f.act_n = Bits::known(1);
            f.a = Bits::known(1 << 14);
            f.bg = Bits::known(0);
            f.ba = Bits::known(0);
        }
        if row.cmd_n == "X" {
            f.cs_n = Bits::x(1);
        }
        let c = decode(
            &f,
            DecodeCtx {
                cke_prev,
                otf: false,
                in_self_refresh: in_sr,
            },
        );
        let want = match row.action_n {
            "Maintain Power-Down" | "Maintain Self Refresh" => "CKE_L",
            "Power Down Exit" => "PDX",
            "Self Refresh Exit" => "SRX",
            "Self Refresh Entry" => "SRE",
            a if a.contains("Power Down Entry") => "PDE",
            a => panic!("unexpected action {a}"),
        };
        assert_eq!(c.abbr(), want, "{} / {}", row.current_state, row.action_n);
    }
}

/// Table 37 transcribed from docs/ref/ddr4/burst.md (independent of the implementation's formula).
#[test]
fn burst_order_table_37() {
    let bc4_read_seq = [
        "0123", "1230", "2301", "3012", "4567", "5674", "6745", "7456",
    ];
    let bc4_read_int = [
        "0123", "1032", "2301", "3210", "4567", "5476", "6745", "7654",
    ];
    let bl8_read_seq = [
        "01234567", "12305674", "23016745", "30127456", "45670123", "56741230", "67452301",
        "74563012",
    ];
    let bl8_read_int = [
        "01234567", "10325476", "23016745", "32107654", "45670123", "54761032", "67452301",
        "76543210",
    ];
    let digits = |s: &str| {
        s.chars()
            .map(|c| c.to_digit(10).unwrap())
            .collect::<Vec<u32>>()
    };
    for start in 0..8u32 {
        let got = |il: bool, bc4: bool| {
            ddr4::burst::read_order(start, il, bc4)
                .iter()
                .flatten()
                .copied()
                .collect::<Vec<u32>>()
        };
        assert_eq!(got(false, true), digits(bc4_read_seq[start as usize]));
        assert_eq!(got(true, true), digits(bc4_read_int[start as usize]));
        assert_eq!(got(false, false), digits(bl8_read_seq[start as usize]));
        assert_eq!(got(true, false), digits(bl8_read_int[start as usize]));
        assert!(
            ddr4::burst::read_order(start, false, true)[4..]
                .iter()
                .all(|x| x.is_none()),
            "BC4 beats 4-7 are T"
        );
        let w = |bc4: bool| {
            ddr4::burst::write_order(start, bc4)
                .iter()
                .flatten()
                .copied()
                .collect::<Vec<u32>>()
        };
        assert_eq!(w(false), digits("01234567"));
        assert_eq!(
            w(true),
            if start & 4 == 0 {
                digits("0123")
            } else {
                digits("4567")
            }
        );
    }
}

/// Read DBI rule (§4.11): more than four zeros in a byte -> invert, DBI_n low.
#[test]
fn read_dbi_rule() {
    use ddr4::Width;
    use ddr4::device::read_dbi_encode;
    for v in 0..=255u32 {
        let (d, dbi) = read_dbi_encode(Bits::known(v), Width::X8);
        let zeros = 8 - v.count_ones();
        if zeros > 4 {
            assert_eq!((d.val, dbi.val), (!v & 0xff, 0));
        } else {
            assert_eq!((d.val, dbi.val), (v, 1));
        }
        assert!(8 - d.val.count_ones() <= 4);
    }
    let (d, dbi) = read_dbi_encode(Bits::known(0x00ff), Width::X16);
    assert_eq!((d.val, dbi.val), (0xffff, 0b01));
    let (d, dbi) = read_dbi_encode(Bits::new(0x0f, 0x100), Width::X16);
    assert_eq!((d.unk & 0xff00, dbi.unk), (0xff00, 0b10));
}
