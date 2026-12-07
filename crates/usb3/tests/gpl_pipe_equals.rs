// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The GPL `usb3-pipe` crate carries its own 8b/10b codec and compliance-pattern primitives (written from USB 3.2 Appendix A and Table 6-14, with no dependency on this crate). This
//! test proves them equal to `usb3`'s over every symbol, running disparity, code group and pattern: the PHY model of `usb3-pipe` and the host model of `usb3` agree on the line.

use usb3::code as uc;
use usb3::comp as ucomp;
use usb3_pipe::code as pc;
use usb3_pipe::comp as pcomp;

fn rd_p(r: uc::Rd) -> pc::Rd {
    match r {
        uc::Rd::Minus => pc::Rd::Minus,
        uc::Rd::Plus => pc::Rd::Plus,
    }
}
fn rd_u(r: pc::Rd) -> uc::Rd {
    match r {
        pc::Rd::Minus => uc::Rd::Minus,
        pc::Rd::Plus => uc::Rd::Plus,
    }
}

#[test]
fn encode_equals_for_every_symbol_k_flag_and_disparity() {
    let mut n = 0;
    let mut defined = 0;
    for rd in [uc::Rd::Minus, uc::Rd::Plus] {
        for k in [false, true] {
            for d in 0..=255u8 {
                let a = uc::encode(d, k, rd);
                let b = pc::encode(d, k, rd_p(rd)).map(|(g, r)| (g, rd_u(r)));
                assert_eq!(a, b, "encode d={d:#04x} k={k} rd={rd:?}");
                n += 1;
                defined += usize::from(a.is_some());
            }
        }
    }
    // 2 disparities x (256 D + 12 K defined, 244 K undefined)
    assert_eq!((n, defined), (1024, 2 * (256 + 12)));
}

#[test]
fn decode_equals_for_every_group_and_disparity() {
    let (mut ok, mut disp, mut inv) = (0, 0, 0);
    for rd in [uc::Rd::Minus, uc::Rd::Plus] {
        // every 10-bit group, plus the same groups with the bits above bit 9 set (both decoders mask them)
        for hi in [0u16, 0xfc00] {
            for g in 0..1024u16 {
                let (da, ra) = uc::decode(g | hi, rd);
                let (db, rb) = pc::decode(g | hi, rd_p(rd));
                let da2 = match da {
                    uc::Dec::Ok { d, k } => {
                        ok += 1;
                        pc::Dec::Ok { d, k }
                    }
                    uc::Dec::Disp { d, k } => {
                        disp += 1;
                        pc::Dec::Disp { d, k }
                    }
                    uc::Dec::Invalid => {
                        inv += 1;
                        pc::Dec::Invalid
                    }
                };
                assert_eq!((da2, rd_p(ra)), (db, rb), "decode g={g:#05x} hi={hi:#x} rd={rd:?}");
            }
        }
    }
    assert_eq!(ok + disp + inv, 4 * 1024);
    assert!(ok > 0 && disp > 0 && inv > 0, "every outcome class was exercised: ok {ok} disp {disp} invalid {inv}");
}

#[test]
fn special_symbol_constants_are_equal() {
    assert_eq!(
        [uc::COM, uc::SKP, uc::SUB, uc::SDP, uc::EDB, uc::BRST, uc::SHP, uc::END, uc::SLC, uc::EPF],
        [pc::COM, pc::SKP, pc::SUB, pc::SDP, pc::EDB, pc::BRST, pc::SHP, pc::END, pc::SLC, pc::EPF]
    );
}

#[test]
fn compliance_constants_and_every_pattern_bit_are_equal() {
    assert_eq!((ucomp::ONES_RUN, ucomp::GROUP_ONES, ucomp::GROUP_ZEROS), (pcomp::ONES_RUN, pcomp::GROUP_ONES, pcomp::GROUP_ZEROS));
    // patterns 0..=20 (the defined ones are 10..=16; the rest are all-zero in both), over two periods of CP12 (32,767 bits) and the wrap
    for n in 0..=20u8 {
        for i in 0..70_000u64 {
            assert_eq!(ucomp::cp_bit(n, i), pcomp::cp_bit(n, i), "cp_bit n={n} i={i}");
        }
    }
}

#[test]
fn pattern_generators_produce_the_same_bits_per_symbol_time() {
    let (mut a, mut b) = (ucomp::PatGen::default(), pcomp::PatGen::default());
    let mut count = 0;
    // every pattern for 9,000 symbol times (past one CP12 period of 32,767 bits), then switching patterns every few symbols and stop / restart
    for n in 10..=16u8 {
        for _ in 0..9_000 {
            assert_eq!(a.next(n), b.next(n), "pattern {n} symbol {count}");
            count += 1;
        }
        a.stop();
        b.stop();
    }
    for i in 0..2_000usize {
        let n = 10 + (i / 3 % 7) as u8;
        assert_eq!(a.next(n), b.next(n), "switching, step {i}");
        if i % 11 == 0 {
            a.stop();
            b.stop();
        }
        count += 1;
    }
    assert!(count > 60_000);
}
