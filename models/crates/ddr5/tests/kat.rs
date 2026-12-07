// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-DDR5: command decode against docs/ref/ddr5/commands.toml (Table 241), CRC (4.37.1), 13.2 rounding, burst order (Tables 242-245).
mod common;
use common::*;
use ddr5::command::{decode_first, First};
use ddr5::crc;
use ddr5::timing::nck_13_2;
use ddr5::Width;

struct Cmd {
    name: String,
    c1: String,
}

fn commands() -> Vec<Cmd> {
    let t = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/ddr5/commands.toml")).unwrap();
    let (mut v, mut name) = (vec![], None::<String>);
    for l in t.lines() {
        let l = l.split('#').next().unwrap().trim();
        if let Some(r) = l.strip_prefix("name = \"") {
            name = Some(r.trim_end_matches('"').to_string());
        } else if let Some(r) = l.strip_prefix("c1 = \"") {
            v.push(Cmd { name: name.take().unwrap(), c1: r.trim_end_matches('"').replace(' ', "") });
        }
    }
    v
}

fn lcg(s: &mut u64) -> u64 {
    *s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *s >> 33
}

/// A frame from the pattern with every operand/don't-care pin randomised (CA0 = first char).
fn fill(p: &str, s: &mut u64) -> u16 {
    let mut f = 0u16;
    for (i, ch) in p.chars().enumerate().take(14) {
        let bit = match ch {
            '0' => 0,
            '1' => 1,
            _ => (lcg(s) & 1) as u16,
        };
        f |= bit << i;
    }
    f
}

fn class(name: &str, f: &First, fr: u16) -> bool {
    let b = |i: u32| (fr >> i) & 1 == 1;
    match name {
        "ACT" => matches!(f, First::Act { .. }),
        "RFU_a" | "RFU_b" | "RFU_c" => matches!(f, First::Rfu2),
        "WRP" | "WRPA" => matches!(f, First::Wrp { .. }),
        "MRW" => matches!(f, First::Mrw { .. }),
        "MRR" => matches!(f, First::Mrr { .. }),
        "WR" | "WRA" => matches!(f, First::Wr { .. }),
        "RD" | "RDA" => matches!(f, First::Rd { .. }),
        "VrefCA" => matches!(f, First::VrefCa { .. }),
        "VrefCS" => matches!(f, First::VrefCs { .. }),
        "REFab" => matches!(f, First::RefAb { .. }),
        "RFMab" => matches!(f, First::RfmAb),
        "REFsb" => matches!(f, First::RefSb { .. }),
        "RFMsb" => matches!(f, First::RfmSb { .. }),
        "PREab" => matches!(f, First::PreAb),
        "PREsb" => matches!(f, First::PreSb { .. }),
        "PREpb" => matches!(f, First::PrePb { .. }),
        "RFU_d" => matches!(f, First::Rfu1),
        "SRE" => matches!(f, First::Sre),
        "SREF" => matches!(f, First::Sref),
        "PDE" => matches!(f, First::Pde { odt_persist } if *odt_persist == !b(11)),
        "MPC" => matches!(f, First::Mpc { op } if *op as u16 == (fr >> 5) & 0xff),
        "NOP" => matches!(f, First::Nop),
        _ => false,
    }
}

#[test]
fn command_decode_matches_table_241() {
    let cmds = commands();
    assert_eq!(cmds.iter().filter(|c| c.name != "DES").count(), 27, "commands.toml rows");
    let mut s = 12345u64;
    let mut checked = 0;
    for c in cmds.iter().filter(|c| c.name != "DES") {
        for _ in 0..200 {
            let fr = fill(&c.c1, &mut s);
            let f = decode_first(fr);
            assert!(class(&c.name, &f, fr), "{}: pattern {} frame {:#06x} decoded as {:?}", c.name, c.c1, fr, f);
            checked += 1;
        }
    }
    println!("KAT-DDR5: {checked} command frames decoded");
}

#[test]
fn bank_address_fields_roundtrip() {
    // ACT: BA on CA6..7, BG on CA8..10; PREpb the same (Table 241 notes 2-7)
    for bg in 0..8u8 {
        for ba in 0..4u8 {
            let (f0, _) = ddr5::command::enc_act(bank(bg, ba), 0x1234);
            assert!(matches!(decode_first(f0), First::Act { bank: b, .. } if b.bg == bg && b.ba == ba));
            let p = ddr5::command::enc_prepb(bank(bg, ba));
            assert!(matches!(decode_first(p), First::PrePb { bank: b } if b.bg == bg && b.ba == ba));
        }
    }
}

#[test]
fn crc_masks_match_the_polynomial() {
    let mut s = 7u64;
    for _ in 0..20000 {
        let d = (lcg(&mut s) << 32) ^ lcg(&mut s) ^ (lcg(&mut s) << 17);
        assert_eq!(crc::crc8(d), crc::crc8_ref(d), "{d:#x}");
    }
    assert_eq!(crc::crc8(0), 0);
    // Table 364: every single-bit error and every double-bit error within 64 bits changes the CRC
    let base = 0x0123_4567_89ab_cdefu64;
    let c0 = crc::crc8(base);
    for i in 0..64 {
        assert_ne!(crc::crc8(base ^ (1 << i)), c0);
        for j in i + 1..64 {
            assert_ne!(crc::crc8(base ^ (1 << i) ^ (1 << j)), c0);
        }
    }
}

#[test]
fn rounding_13_2() {
    // trunc((ps * 1000 / tCK + 990) / 1000): 13.2's 0.01 correction. tCK = 416.667 -> x1000
    assert_eq!(nck_13_2(5000, 416_667), 12); // 12.0 -> 12
    assert_eq!(nck_13_2(30_000, 416_667), 72);
    assert_eq!(nck_13_2(30_004, 416_667), 72); // 72.0096 is inside the 0.01 correction
    assert_eq!(nck_13_2(30_100, 416_667), 73); // 72.24
    assert_eq!(nck_13_2(0, 416_667), 0);
    assert_eq!(nck_13_2(32_000, 625_000), 52); // 51.2 -> 52
    assert_eq!(nck_13_2(31_990, 625_000), 52); // 51.184 + 0.99 = 52.17 -> 52
    assert_eq!(nck_13_2(31_200, 625_000), 50); // exactly 49.92 + 0.99 -> 50
}

/// Table 242 (BL16 read burst order): UI sequence of columns for C3,C2 = 00 / 01 / 10 / 11; writes always start at 0.
#[test]
fn burst_order_bl16() {
    let c = cfg(Width::X8, 4800, 'B');
    let mut b = ready(c);
    let bk = bank(0, 0);
    b.act(bk, 1);
    b.idle(b.dev.nck("tRCD") + 2);
    let data: Vec<u16> = (0..16).map(|i| 0x10 + i as u16).collect();
    b.wr(bk, 0, false, false, false, &data, None);
    b.idle(150);
    let want: [[usize; 4]; 4] = [[0, 1, 2, 3], [1, 0, 3, 2], [2, 3, 0, 1], [3, 2, 1, 0]];
    for (sel, w) in want.iter().enumerate() {
        let rd_t = b.rd(bk, (sel as u32) << 2, false, false);
        b.idle(80);
        let start = rd_t + b.dev.rl() * b.tck;
        let ui = b.tck / 2;
        let mut got = vec![];
        for k in 0..16 {
            let t = start + (k / 2) * b.tck + (k % 2) * ui;
            let (_, o) = b.log.iter().find(|(tt, _)| (*tt - t).abs() <= 1).unwrap();
            if o.dq_oe == 0 {
                println!("sel {sel} k {k}: DQ not driven at t={t} (rd at {rd_t}, rl {})", b.dev.rl());
            }
            got.push(o.dq.val as u16);
        }
        let exp: Vec<u16> = w.iter().flat_map(|&q| (0..4).map(move |i| 0x10 + (q * 4 + i) as u16)).collect();
        assert_eq!(got, exp, "C3C2 = {sel:02b}: {}", dump(b.dev.violations()));
    }
    assert!(b.dev.take_violations().is_empty());
}

// ---------------------------------------------------------------------------------------------------------------- 4.41 / 4.36 / 5 known answers
#[test]
fn rfm_and_refresh_encodings_follow_tables_241_and_377() {
    use ddr5::command::{decode_first, enc_refab, enc_refsb, enc_rfmab, enc_rfmsb};
    use ddr5::First;
    // Table 377: CA9 = H REF, CA9 = L RFM; CA10 = L all banks, CA10 = H same bank (BA on CA6/CA7)
    assert_eq!(decode_first(enc_refab(false, true)), First::RefAb { rir: false, rm: true });
    assert_eq!(decode_first(enc_rfmab()), First::RfmAb);
    assert_eq!(decode_first(enc_refsb(2, false, true)), First::RefSb { ba: 2, rir: false, rm: true });
    for ba in 0..4u8 {
        assert_eq!(decode_first(enc_rfmsb(ba)), First::RfmSb { ba });
    }
}

#[test]
fn ecs_code_word_count_and_interval_follow_tables_358_and_359() {
    // 2^23 x density(Gb) code words per pass (Table 358); tECSint as printed in Table 359
    for (d, cw, us) in [(8u32, 1u64 << 26, 1287u64), (16, 1 << 27, 644), (24, 3 << 26, 483), (32, 1 << 28, 322), (64, 1 << 29, 161)] {
        let dev = ddr5::Device::new(ddr5::Config::new(ddr5::Width::X8, d, 4800, 'B').unwrap());
        assert_eq!(dev.ecs_total(), cw, "{d} Gb");
        assert_eq!(dev.ecs_interval_ps(), (us * 1_000_000) as i64, "{d} Gb");
    }
}
