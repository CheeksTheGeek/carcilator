// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Reed-Solomon known answers: USB4 App. A.5.1 Example 1 (RS(198,194)), the Gen 4 generator polynomial of 4.3.2.3, correction limits t and t+1.
use usb4_ll::rs::{Decode, Rs};

fn ex1() -> Vec<u32> {
    let mut m: Vec<u32> = (1..=192).collect();
    m.extend([0x03, 0x33]);
    m
}

#[test]
fn gen23_generator_polynomial() {
    // USB4 4.3.1.6: g(x) = x^4 + 15x^3 + 54x^2 + 120x + 64
    assert_eq!(Rs::gen23().g, vec![1, 15, 54, 120, 64]);
}

#[test]
fn gen23_example1_redundancy() {
    // USB4 A.5.1 Table A-5: serial bytes 194..197 are 196, 215, 142, 109
    assert_eq!(Rs::gen23().parity(&ex1()), vec![196, 215, 142, 109]);
}

#[test]
fn gen23_example2_redundancy_is_a_codeword() {
    let rs = Rs::gen23();
    let mut m = vec![0u32; 191];
    m.push(1);
    m.extend([0x03, 0x33]);
    let mut cw = rs.encode(&m);
    assert_eq!(rs.decode(&mut cw), Decode::Clean);
}

#[test]
fn gen4_generator_polynomial() {
    // USB4 4.3.2.3: g = [1,1984,701,1575,1495,996,1879,1362,979,1524,640,897,645,1812,1605,1096,1173,173,1891,286,1498,457,1788,722,1455]
    let want = [1u32, 1984, 701, 1575, 1495, 996, 1879, 1362, 979, 1524, 640, 897, 645, 1812, 1605, 1096, 1173, 173, 1891, 286, 1498, 457, 1788, 722, 1455];
    assert_eq!(Rs::gen4().g, want);
}

fn corrupt(cw: &mut [u32], n: usize, mask: u32, seed: usize) {
    for i in 0..n {
        cw[(seed + i * 37) % cw.len()] ^= mask;
    }
}

#[test]
fn gen23_corrects_two_and_flags_three() {
    let rs = Rs::gen23();
    let good = rs.encode(&ex1());
    for seed in 0..40 {
        let mut cw = good.clone();
        corrupt(&mut cw, 2, 0x5a, seed);
        assert_eq!(rs.decode(&mut cw), Decode::Corrected(2));
        assert_eq!(cw, good);
        let mut cw = good.clone();
        corrupt(&mut cw, 1, 0xff, seed);
        assert_eq!(rs.decode(&mut cw), Decode::Corrected(1));
        assert_eq!(cw, good);
    }
    // three errors are never silently turned back into the original word
    let mut flagged = 0;
    for seed in 0..40 {
        let mut cw = good.clone();
        corrupt(&mut cw, 3, 0x21, seed);
        let r = rs.decode(&mut cw);
        assert_ne!(cw, good);
        if r == Decode::Uncorrectable {
            flagged += 1;
        }
    }
    assert!(flagged > 20, "most 3-error blocks are detected: {flagged}");
}

#[test]
fn gen4_corrects_twelve_and_flags_thirteen() {
    let rs = Rs::gen4();
    let msg: Vec<u32> = (0..480u32).map(|i| (i * 7 + 3) & 0x7ff).collect();
    let good = rs.encode(&msg);
    for seed in [0usize, 5, 111] {
        let mut cw = good.clone();
        corrupt(&mut cw, 12, 0x2a5, seed);
        assert_eq!(rs.decode(&mut cw), Decode::Corrected(12));
        assert_eq!(cw, good);
        let mut cw = good.clone();
        corrupt(&mut cw, 13, 0x2a5, seed);
        assert_eq!(rs.decode(&mut cw), Decode::Uncorrectable);
    }
}
