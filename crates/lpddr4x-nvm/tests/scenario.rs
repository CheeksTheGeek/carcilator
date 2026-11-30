// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SPI program -> LPDDR4X read round trips per read protocol through the address translation of Tables 136-139 (written out bit by bit
//! here, independently of `memory::Geometry`) and the data / ECCO mapping of Tables 141-142.
mod common;
use common::*;
use lpddr4x_nvm::*;

/// (bank, row, column bits C2..C4 as a number with bit n = Cn) of the linear SPI address `a` of a part of `abits` address bits, written
/// from the SPI-address columns of Tables 136 (Legacy), 137 / 138 (Modified) and 139 (NVR).
fn table_map(proto: ReadProto, bl: u32, row64: bool, abits: u32, a: u64) -> (u8, u32, u32) {
    let bank = ((a >> (abits - 3)) & 7) as u8;
    let bit = |n: u32| ((a >> n) & 1) as u32;
    match proto {
        ReadProto::Legacy => {
            // BL16: A3 = C2, A4 = C3, A5 = R0 ...; BL32: A3 = C2, A4 = C3, A5 = C4, A6 = R0 ...
            let (c, first_row) = if bl == 16 { (bit(3) << 2 | bit(4) << 3, 5) } else { (bit(3) << 2 | bit(4) << 3 | bit(5) << 4, 6) };
            let mut row = 0;
            for i in 0..(abits - 3 - first_row) {
                row |= bit(first_row + i) << i;
            }
            (bank, row, c)
        }
        ReadProto::Modified | ReadProto::ModifiedPre => {
            // 64 B rows: A3 = C2, A4 = C3, A5 = C4, A6 = R0; 32 B rows: A3 = C2, A4 = C3, A5 = R0
            let (c, first_row) = if row64 { (bit(3) << 2 | bit(4) << 3 | bit(5) << 4, 6) } else { (bit(3) << 2 | bit(4) << 3, 5) };
            let mut row = 0;
            for i in 0..(abits - 3 - first_row) {
                row |= bit(first_row + i) << i;
            }
            (bank, row, c)
        }
        ReadProto::Nvr => {
            // BL16: A5 = R0 (R22 holds the bank); BL32: A6 = R0
            let first_row = if bl == 16 { 5 } else { 6 };
            let mut row = 0;
            for i in 0..(abits - first_row) {
                row |= bit(first_row + i) << i;
            }
            (bank, row, 0)
        }
    }
}

fn round_trip(proto: ReadProto, bls: BlSupport, bl: u32, mbit: u64) {
    let (rate, tck) = (1600, 1250);
    let cfg = cfg_for(proto, bls, mbit, rate, tck);
    let abits = cfg.addr_bits();
    let row64 = cfg.row_bytes == 64;
    let mut b = Bench::new(cfg);
    b.power_up();
    b.mrw(2, rl_code_for(tck));
    if bl == 32 {
        b.mrw(1, 1);
    }
    b.idle(100_000);
    // program 128 bytes in bank 2 over SPI
    let base: u64 = (2u64 << (abits - 3)) + 0x4000;
    let data: Vec<u8> = (0..128u32).map(|i| (i * 7 + 3) as u8).collect();
    b.spi_program(base, &data[..64]);
    b.spi_program(base + 64, &data[64..]);
    b.spi_set_bar(0x04); // bank 2 to the LPDDR4X port
    b.clear_violations();
    // read both 64-byte units back over LPDDR4X
    let rl = rl_code_for(tck) as usize;
    let rl = lpddr4x_nvm::mr::RL_BY_CODE[rl] as u64;
    for unit in 0..2u64 {
        let a = base + unit * 64;
        let burst = (bl * 2) as u64;
        let mut got: Vec<u8> = Vec::new();
        for sub in 0..(64 / burst) {
            let aa = a + sub * burst;
            let (bank, row, col) = table_map(proto, bl, row64, abits, aa);
            assert_eq!(bank, 2);
            b.clear_log();
            b.idle(200_000);
            if proto == ReadProto::Nvr {
                b.nvr(row);
            } else {
                b.act(bank, row);
                if matches!(proto, ReadProto::Modified | ReadProto::ModifiedPre) {
                    b.idle(cfg.msv.trcd_ns as u64 * 1000);
                }
                b.rd(bank, row, col);
            }
            b.des((rl + 2 * bl as u64 + 12) as u32);
            let beats = b.beats();
            assert_eq!(beats.len() as u32, bl, "{proto:?} BL{bl}: burst length");
            for (dq, unk, _, _) in &beats {
                assert_eq!(*unk, 0);
                got.push(*dq as u8);
                got.push((*dq >> 8) as u8);
            }
        }
        // the burst starts at the aligned address: the beats come in address order
        assert_eq!(got, data[(unit * 64) as usize..((unit + 1) * 64) as usize], "{proto:?} BL{bl} unit {unit}");
    }
    b.assert_clean();
}

#[test]
fn legacy_bl16_round_trip() {
    round_trip(ReadProto::Legacy, BlSupport::Both, 16, 256);
}

#[test]
fn legacy_bl32_round_trip() {
    round_trip(ReadProto::Legacy, BlSupport::Both, 32, 256);
}

#[test]
fn modified_bl16_round_trip() {
    round_trip(ReadProto::Modified, BlSupport::Bl16, 16, 256);
}

#[test]
fn modified_bl32_round_trip() {
    round_trip(ReadProto::Modified, BlSupport::Bl32, 32, 256);
}

#[test]
fn modified_pre_round_trip() {
    round_trip(ReadProto::ModifiedPre, BlSupport::Bl16, 16, 4096);
}

#[test]
fn nvr_bl16_round_trip() {
    round_trip(ReadProto::Nvr, BlSupport::Bl16, 16, 256);
}

#[test]
fn nvr_bl32_round_trip() {
    round_trip(ReadProto::Nvr, BlSupport::Bl32, 32, 256);
}
