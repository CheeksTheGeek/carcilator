// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Gen 4 coding known answers: the binary / ternary conversion (USB4 4.3.2.5 and its two worked examples), the control Symbols of App. F Table F-1, the
//! pseudo-random patterns of App. A.9, scrambler / pre-coder, Training Sequence headers, RS-FEC block and De-skew Block structure.
use usb4_ll::gen4::*;
use usb4_ll::rs::{Decode, Rs};

fn tstr(t: &[Trit]) -> String {
    t.iter().map(|x| char::from(b'0' + x)).collect()
}

#[test]
fn conversion_round_trips_all_2048_symbols() {
    let mut seen = std::collections::HashSet::new();
    for v in 0..2048u16 {
        let t = sym_to_trits(v, false);
        assert_eq!(trits_to_sym(t), Some((v, false)), "symbol {v:03x}");
        assert!(seen.insert(t), "two Symbols convert to the same trits: {v:03x}");
        // a data Symbol never has 111t in trits 6:4 (so a control Symbol is distinguishable)
        assert_ne!(t[0..3], [1, 1, 1]);
    }
}

#[test]
fn conversion_worked_examples_of_4_3_2_5() {
    // 10101110110b -> 2202121t ; 2102011t -> 11010011101b
    assert_eq!(tstr(&sym_to_trits(0b101_0111_0110, false)), "2202121");
    assert_eq!(trits_to_sym([2, 1, 0, 2, 0, 1, 1]), Some((0b110_1001_1101, false)));
}

#[test]
fn control_symbols_of_table_f1() {
    let rows: [(Ctl, &str, u16); 40] = [
        (Ctl::Deskew(0), "1110000", 0x4C0),
        (Ctl::Deskew(1), "1110001", 0x4C1),
        (Ctl::Deskew(2), "1110002", 0x4C2),
        (Ctl::Deskew(3), "1110010", 0x4C3),
        (Ctl::Deskew(4), "1110011", 0x698),
        (Ctl::Deskew(5), "1110012", 0x4C4),
        (Ctl::Deskew(6), "1110020", 0x4C5),
        (Ctl::Deskew(7), "1110021", 0x4C6),
        (Ctl::Deskew(8), "1110022", 0x4C7),
        (Ctl::Deskew(9), "1110100", 0x4C8),
        (Ctl::Deskew(10), "1110101", 0x4C9),
        (Ctl::Deskew(11), "1110102", 0x4CA),
        (Ctl::Deskew(12), "1110110", 0x4CB),
        (Ctl::Deskew(13), "1110111", 0x699),
        (Ctl::Deskew(14), "1110112", 0x4CC),
        (Ctl::Deskew(15), "1110120", 0x4CD),
        (Ctl::Deskew(16), "1110121", 0x4CE),
        (Ctl::Deskew(17), "1110122", 0x4CF),
        (Ctl::Tsnos, "1110211", 0x69A),
        (Ctl::Ignore, "1110212", 0x4D4),
        (Ctl::Unbond, "1110220", 0x4D5),
        (Ctl::Cl0sExit(0), "1112000", 0x4E8),
        (Ctl::Cl0sExit(1), "1112001", 0x4E9),
        (Ctl::Cl0sExit(2), "1112002", 0x4EA),
        (Ctl::Cl0sExit(3), "1112010", 0x4EB),
        (Ctl::ClOff(1, 0), "1112100", 0x4F0),
        (Ctl::ClOff(1, 1), "1112101", 0x4F1),
        (Ctl::ClOff(1, 2), "1112102", 0x4F2),
        (Ctl::ClOff(1, 3), "1112110", 0x4F3),
        (Ctl::ClOff(1, 4), "1112111", 0x69E),
        (Ctl::ClOff(1, 5), "1112112", 0x4F4),
        (Ctl::ClOff(1, 6), "1112120", 0x4F5),
        (Ctl::ClOff(2, 0), "1112200", 0x4F8),
        (Ctl::ClOff(2, 1), "1112201", 0x4F9),
        (Ctl::ClOff(2, 2), "1112202", 0x4FA),
        (Ctl::ClOff(2, 3), "1112210", 0x4FB),
        (Ctl::ClOff(2, 4), "1112211", 0x69F),
        (Ctl::ClOff(2, 5), "1112212", 0x4FC),
        (Ctl::ClOff(2, 6), "1112220", 0x4FD),
        (Ctl::Deskew(17), "1110122", 0x4CF),
    ];
    for (c, t, b) in rows {
        assert_eq!(tstr(&c.trits()), t, "{c:?}");
        assert_eq!(c.binary(), b, "{c:?}");
        assert_eq!(sym_to_trits(b, true), c.trits());
        assert_eq!(Ctl::from_trits(c.trits()), Some(c));
    }
    assert_eq!(Ctl::all().len(), 39);
}

fn bits_of<F: FnMut() -> u8>(mut f: F, n: usize) -> String {
    (0..n).map(|_| char::from(b'0' + f())).collect()
}

#[test]
fn a9_pseudo_random_patterns() {
    let mut p = Prbs11::for_tx(0);
    assert_eq!(bits_of(|| p.next(), 56), "11111111111000000000110000000111100000110011000111111110");
    let mut p = Prbs11::for_tx(1);
    assert_eq!(bits_of(|| p.next(), 32), "11101110000010101100010000111010");
    let mut t = Prts::prts7(0);
    assert_eq!(bits_of(|| t.next(), 28), "1111111002211010211012100201");
    let mut t = Prts::prts7(1);
    assert_eq!(bits_of(|| t.next(), 28), "0120210122201001121111001201");
    let sp = |x: &str| x.replace(' ', "");
    let mut t = Prts::prts19(0);
    assert_eq!(bits_of(|| t.next(), 56), sp("1111111 1111111 1111100 2211002 2110022 1101021 1010211 0102110"));
    let mut t = Prts::prts19(1);
    assert_eq!(bits_of(|| t.next(), 42), sp("1210120 2120210 1210122 1200012 2201001 2112210"));
}

#[test]
fn scrambler_precoder_round_trip_and_function_f() {
    assert_eq!([func_f(0, 0), func_f(1, 0), func_f(2, 0), func_f(0, 1), func_f(1, 1), func_f(2, 1)], [2, 1, 0, 0, 1, 2]);
    for tx in 0..3 {
        let (mut s, mut d) = (Scr4::new(tx), Scr4::new(tx));
        let (mut pe, mut pd) = (Precode::default(), Precode::default());
        for i in 0..5000u32 {
            let t = ((i * 7 + i / 3) % 3) as u8;
            let o = pe.encode(s.scramble(t));
            assert_eq!(d.descramble(pd.decode(o)), t);
        }
    }
    // pre-coder worked behaviour: the first trit subtracts 0
    let mut p = Precode::default();
    assert_eq!(p.encode(2), 2);
    assert_eq!(p.encode(2), 0);
    assert_eq!(p.encode(1), 1);
}

#[test]
fn ts_headers() {
    let h = ts_header(TsKind::Ts1, 2);
    // 7E0h = 0111 1110 0000 then Indication 2h = 0010, complement Dh = 1101, Counter 0Fh = 0000 1111 (PAM2: 1 -> 2t)
    assert_eq!(tstr(&h), "0222222000000020220200002222");
    assert_eq!(parse_ts_header(&h), Some((TsKind::Ts1, 2)));
    for (k, v) in [(TsKind::Ts1, 1), (TsKind::Ts1, 2), (TsKind::Ts2, 3), (TsKind::Ts2, 4), (TsKind::Ts3, 5), (TsKind::Ts3, 6)] {
        assert_eq!(parse_ts_header(&ts_header(k, v)), Some((k, v)));
    }
    for c in 0..16 {
        assert_eq!(parse_ts_header(&ts_header(TsKind::Ts4, c)), Some((TsKind::Ts4, c)));
    }
    // a damaged complement or a reserved Indication is ignored (4.2.1.3.5)
    let mut bad = ts_header(TsKind::Ts2, 3);
    bad[20] = 2 - bad[20];
    assert_eq!(parse_ts_header(&bad), None);
    assert_eq!(parse_ts_header(&ts_header(TsKind::Ts1, 7)), None);
    assert_eq!(parse_ts_header(&ts_header(TsKind::Ts1, 0)), None);
}

#[test]
fn ts_body_advances_448_per_sequence() {
    // Figure 4-15: the second TS uses the pseudo-random values that follow the first TS's 448, header positions included
    let mut g = TsGen::new(0);
    let a = g.ts(TsKind::Ts1, 1);
    let b = g.ts(TsKind::Ts1, 1);
    let mut p = Prbs11::for_tx(0);
    let all: Vec<u8> = (0..896).map(|_| 2 * p.next()).collect();
    assert_eq!(&a[28..], &all[28..448]);
    assert_eq!(&b[28..], &all[448 + 28..]);
    assert_eq!(a.len(), 448);
    let mut g = TsGen::new(0);
    let t2 = g.ts(TsKind::Ts2, 3);
    let mut q = Prts::prts7(0);
    let want: Vec<u8> = (0..448).map(|_| q.next()).collect();
    assert_eq!(&t2[28..], &want[28..]);
}

#[test]
fn set_packing() {
    let mut s = [0u8; 28];
    for (i, t) in s.iter_mut().enumerate() {
        *t = (i % 3) as u8;
    }
    let v = pack_set(&s);
    assert_eq!(unpack_set(v), Some(s));
    assert_eq!(v >> 54, (s[0] as u64)); // first trit in bits 55:54
    assert_eq!(unpack_set(0b11), None);
    let syms = [(0x123u16, false), (0x4C0, true), (0x7FF, false), (0x698, true)];
    assert_eq!(syms_from_set(&set_from_syms(&syms)), Some(syms));
}

#[test]
fn fec_block_is_a_codeword_and_distributes() {
    let payload: Vec<(u16, bool)> = (0..480u16).map(|i| ((i * 13 + 5) & 0x7FF, false)).collect();
    let b = fec_block(&payload);
    assert_eq!(b.sets.len(), BLOCK_SETS);
    let mut cw: Vec<u32> = b.sets.iter().flatten().map(|&(v, _)| v as u32).collect();
    assert_eq!(cw.len(), BLOCK_SYMS);
    assert_eq!(Rs::gen4().decode(&mut cw), Decode::Clean);
    let d = b.distribute(3);
    assert_eq!(d.iter().map(|x| x.len()).collect::<Vec<_>>(), vec![42, 42, 42]);
    assert_eq!(d[1][0], b.sets[1]);
    assert_eq!(d[2][1], b.sets[5]);
}

#[test]
fn deskew_block_table_4_70() {
    for n in 1..=3usize {
        let b = deskew_block(n);
        let per_tx = b.distribute(n);
        for tx in 0..n {
            let sets = &per_tx[tx][..(BLOCK_PAYLOAD_SETS / n)];
            // the first 18 Sets of each transmitter are DESKEW.0 .. DESKEW.17, the rest DESKEW.17
            for (k, s) in sets.iter().enumerate() {
                let x = if k < 18 { k as u8 } else { 17 };
                assert!(s.iter().all(|&(v, c)| c && v == Ctl::Deskew(x).binary()), "n={n} tx={tx} set {k}");
            }
            let n17 = sets.iter().filter(|s| s[0].0 == Ctl::Deskew(17).binary()).count();
            assert_eq!(n17, BLOCK_PAYLOAD_SETS / n - 17, "n={n}: DESKEW.17 count per transmitter (the last of the ramp plus the tail)");
        }
        // total: 18 n ramp Sets and (120 - 18 n) tail Sets (Table 4-70: 18/102, 36/84, 54/66)
        let tail = 120 - 18 * n;
        assert_eq!(tail, [102, 84, 66][n - 1]);
    }
}
