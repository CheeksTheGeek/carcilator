// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known answers of the character layer: Appendix A (CRC, scrambler, example frame), Table 86 (encoding examples), Table 92 (primitives).

use sata::code::*;

#[test]
fn crc_known_answers_of_a1_5() {
    // A.1.5: the running CRC after each of the five Dwords of the sample input
    let input = [0x0030_8027u32, 0xE123_4567, 0, 2, 0];
    let want = [0x11E3_53FDu32, 0x0F65_6DA7, 0x3D14_369C, 0x92D0_D681, 0x319F_FF6F];
    let mut c = CRC_INIT;
    for (w, x) in input.iter().zip(want) {
        c = crc_dword(c, *w);
        assert_eq!(c, x);
    }
    assert_eq!(crc_fis(&input), 0x319F_FF6F);
}

#[test]
fn scrambler_first_32_dwords_of_a2_4() {
    let want: [u32; 32] = [
        0xC2D2768D, 0x1F26B368, 0xA508436C, 0x3452D354, 0x8A559502, 0xBB1ABE1B, 0xFA56B73D, 0x53F60B1B, 0xF0809C41, 0x747FC34A, 0xBE865291, 0x7A6FA7B6,
        0x3163E6D6, 0xF036FE0C, 0x1EF3EA29, 0xEB342694, 0x53853B17, 0xE94ADC4D, 0x5D200E88, 0x6901EDD0, 0xFA9E38DE, 0x68DB4B07, 0x450A437B, 0x960DD708,
        0x3F35E698, 0xFE7698A5, 0xC80EF715, 0x666090AF, 0xFAF0D5CB, 0x2B82009F, 0x0E317491, 0x76F46A1E,
    ];
    let mut s = Scrambler::default();
    for w in want {
        assert_eq!(s.next_dword(), w);
    }
    // the sequence has 65535 Dwords (A.2.2) and then repeats
    let mut s = Scrambler::default();
    let first = s.next_dword();
    for _ in 1..65535 {
        s.next_dword();
    }
    assert_eq!(s.next_dword(), first);
}

#[test]
fn example_frame_of_table_a1() {
    // Table A.1: Register Host to Device FIS, PIO write, LBA 1 234 567, count 2
    let fis = [0x0030_8027u32, 0xE123_4567, 0, 2, 0];
    let want_scr = [0xC2D2_768Du32, 0x1F26_B368, 0xA508_436C, 0x3452_D354, 0x8A55_9502, 0xBB1A_BE1B];
    let want_tx = [0xC2E2_F6AAu32, 0xFE05_F60F, 0xA508_436C, 0x3452_D356, 0x8A55_9502, 0x8A85_4174];
    let crc = crc_fis(&fis);
    assert_eq!(crc, 0x319F_FF6F);
    let mut s = Scrambler::default();
    for (i, w) in fis.iter().chain(std::iter::once(&crc)).enumerate() {
        let sc = s.next_dword();
        assert_eq!(sc, want_scr[i]);
        assert_eq!(w ^ sc, want_tx[i]);
    }
    assert_eq!(Prim::Sof.dword(), Dword { v: 0x3737_B57C, k: 1 });
    assert_eq!(Prim::Eof.dword(), Dword { v: 0xD5D5_B57C, k: 1 });
}

fn bits(c: u16) -> String {
    format!("{:06b} {:04b}", c >> 4, c & 15)
}

#[test]
fn encoding_examples_of_table_86() {
    // D10.2 from either disparity: 010101 0101, neutral
    let mut e = Enc { rd: false };
    assert_eq!(bits(e.char(d(10, 2), false)), "010101 0101");
    assert!(!e.rd);
    let mut e = Enc { rd: true };
    assert_eq!(bits(e.char(d(10, 2), false)), "010101 0101");
    assert!(e.rd);
    // D11.7 from rd+: 110100 1000 (the Dx.A7 substitution), ending rd-
    let mut e = Enc { rd: true };
    assert_eq!(bits(e.char(d(11, 7), false)), "110100 1000");
    assert!(!e.rd);
}

#[test]
fn table_88_control_characters_and_disparity() {
    let mut e = Enc { rd: false };
    assert_eq!(bits(e.char(K28_5_BYTE, true)), "001111 1010");
    assert!(e.rd, "K28.5 inverts the running disparity");
    assert_eq!(bits(e.char(K28_5_BYTE, true)), "110000 0101");
    let mut e = Enc { rd: false };
    assert_eq!(bits(e.char(K28_3_BYTE, true)), "001111 0011");
}

#[test]
fn every_character_round_trips_from_both_disparities() {
    for rd in [false, true] {
        for b in 0..=255u8 {
            let mut e = Enc { rd };
            let c = e.char(b, false);
            let mut dd = Dec { rd };
            assert_eq!(dd.char(c), Ok((b, false)), "D byte {b:02X} rd {rd}");
            assert_eq!(dd.rd, e.rd, "disparity of D byte {b:02X}");
            // the code of the other disparity is a disparity error unless both are the same code
            let mut e2 = Enc { rd: !rd };
            let c2 = e2.char(b, false);
            let mut dd2 = Dec { rd };
            if c2 != c {
                assert_eq!(dd2.char(c2), Err(DecErr::Disparity), "D byte {b:02X}");
            }
        }
    }
    let mut dd = Dec { rd: false };
    assert_eq!(dd.char(0b0000000000), Err(DecErr::InvalidCode));
}

#[test]
fn all_primitives_round_trip_and_follow_table_92() {
    for p in Prim::ALL {
        let w = p.dword();
        assert_eq!(classify(w), Rx::Prim(p));
        assert_eq!(w.k, 1, "{} has its control character in byte 0 only", p.name());
        assert_eq!(w.byte(0), if p == Prim::Align { K28_5_BYTE } else { K28_3_BYTE });
        for rd in [false, true] {
            let mut e = Enc { rd };
            let c = e.dword(w);
            let mut dd = Dec { rd };
            assert_eq!(dd.dword(c), (w, None), "{}", p.name());
            if p == Prim::Align {
                assert_eq!(e.rd, rd, "ALIGNP is neutral: the disparity after it is the one before it (9.4.2)");
            }
        }
    }
    // spot checks against Table 92 (byte 3 .. byte 0)
    assert_eq!(Prim::Sync.dword().v, 0xB5B5_957C);
    assert_eq!(Prim::Align.dword().v, 0x7B4A_4ABC);
    assert_eq!(Prim::Cont.dword().v, 0x9999_AA7C);
    let mut seen = std::collections::HashSet::new();
    for p in Prim::ALL {
        assert!(seen.insert(p.dword().v));
    }
}

#[test]
fn classification_of_malformed_dwords() {
    assert_eq!(classify(Dword::data(0x1234_5678)), Rx::Data(0x1234_5678));
    assert_eq!(classify(Dword { v: Prim::Sync.dword().v, k: 3 }), Rx::Bad, "control character in another byte");
    assert_eq!(classify(Dword { v: 0x7C00_0000 | 0x7C, k: 1 }), Rx::Bad, "unknown tail after K28.3");
}
