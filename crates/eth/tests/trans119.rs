// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 64B/66B to 256B/257B transcoder of IEEE 802.3-2022 119.2.4.2 (and 172.2.4.4) against Figure 119-3 (the examples of the construction of tx_xcoded) and its rules: all data blocks,
//! a control block first, a control block last, all control blocks; unlike 91.5.2.5 the first five bits are not scrambled; the omitted nibble is the second nibble of the block type.
#![allow(clippy::needless_range_loop)]
use eth::pcs::{BT_S, BT_T, Block, HDR_CTRL, HDR_DATA};
use eth::trans257::{decode_119, encode, encode_119};

fn data(n: u64) -> Block {
    Block { hdr: HDR_DATA, payload: 0x0123_4567_89AB_CDEF ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15) }
}

fn ctl(ty: u8, rest: u64) -> Block {
    Block { hdr: HDR_CTRL, payload: u64::from(ty) | rest << 8 }
}

fn bit(b: &Block, i: usize) -> u8 {
    (b.payload >> i & 1) as u8
}

#[test]
fn example_1_all_data_blocks() {
    let b = [data(0), data(1), data(2), data(3)];
    let x = encode_119(&b);
    assert_eq!(x[0], 1, "tx_xcoded<0> = 1");
    for j in 0..4 {
        for i in 0..64 {
            assert_eq!(x[64 * j + 1 + i], bit(&b[j], i), "block {j} bit {i}");
        }
    }
}

#[test]
fn example_2_a_control_block_followed_by_three_data_blocks() {
    let c = ctl(BT_S, 0x00AB_CDEF_0123_4567);
    let b = [c, data(1), data(2), data(3)];
    let x = encode_119(&b);
    // header bits <4:0> = 0 0111: tx_xcoded<0> = 0, <j+1> = tx_coded_j<1> (0 for a control block, 1 for a data block)
    assert_eq!(x[..5], [0, 0, 1, 1, 1]);
    // f_0 (the first nibble of the type) follows, the second nibble s_0 is omitted, then c_0 (payload bits 8 ..), then d_1, d_2, d_3
    for i in 0..4 {
        assert_eq!(x[5 + i], bit(&c, i), "f_0 bit {i}");
    }
    for i in 0..56 {
        assert_eq!(x[9 + i], bit(&c, 8 + i), "c_0 bit {i}");
    }
    for j in 1..4 {
        for i in 0..64 {
            assert_eq!(x[65 + 64 * (j - 1) + i], bit(&b[j], i), "d_{j} bit {i}");
        }
    }
}

#[test]
fn example_3_three_data_blocks_followed_by_a_control_block() {
    let c = ctl(BT_T[3], 0x0011_2233_4455_6677);
    let b = [data(4), data(5), data(6), c];
    let x = encode_119(&b);
    assert_eq!(x[..5], [0, 1, 1, 1, 0], "0 1110");
    for j in 0..3 {
        for i in 0..64 {
            assert_eq!(x[5 + 64 * j + i], bit(&b[j], i));
        }
    }
    for i in 0..4 {
        assert_eq!(x[5 + 192 + i], bit(&c, i), "f_3");
    }
    for i in 0..56 {
        assert_eq!(x[5 + 192 + 4 + i], bit(&c, 8 + i), "c_3");
    }
}

#[test]
fn example_4_all_control_blocks_and_the_round_trip() {
    let b = [ctl(BT_S, 0x1111), ctl(BT_T[1], 0x2222), ctl(BT_T[5], 0x3333), ctl(0x1E, 0)];
    let x = encode_119(&b);
    assert_eq!(x[..5], [0, 0, 0, 0, 0], "0 0000");
    // every block loses the second nibble of its type only for the first control block of the group: c = 0
    for i in 0..4 {
        assert_eq!(x[5 + i], bit(&b[0], i));
    }
    // the receive transcoder restores the four blocks
    assert_eq!(decode_119(&x), b);
    for blocks in [[data(0), data(1), data(2), data(3)], [ctl(BT_S, 5), data(1), data(2), data(3)], [data(0), data(1), data(2), ctl(BT_T[7], 7)], [data(0), ctl(0x1E, 0), data(2), ctl(BT_T[0], 0)]] {
        assert_eq!(decode_119(&encode_119(&blocks)), blocks);
    }
}

#[test]
fn unlike_91_5_2_5_the_first_five_bits_are_not_scrambled() {
    let b = [ctl(BT_S, 0x77), data(1), data(2), data(3)];
    let (a, c) = (encode(&b), encode_119(&b));
    // the Clause 91 transcoder XORs bits <4:0> with <12:8>; everything else is the same
    assert_eq!(a[5..], c[5..]);
    for i in 0..5 {
        assert_eq!(a[i], c[i] ^ c[8 + i]);
    }
    assert_ne!(a[..5], c[..5]);
}
