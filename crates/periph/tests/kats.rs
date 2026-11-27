// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known-answer tests: values written down from the sources (UM10204 Tables 4, 11, 13; W25Q128JV 8.1; TL16C550D Tables 3-7;
//! TI primer chapter 3) or worked by hand, independent of the models' own code paths.

use periph::i2c::checker::{Checker, Event};
use periph::i2c::timing::{Mode, Timing};
use periph::jtag::State;
use periph::jtag::driver::Driver;
use periph::jtag::tap::idcode;
use periph::spi::{Width, chunk, unchunk};
use periph::uart::tx::{CharFault, Item, Tx, TxCfg};
use periph::uart::{Format, Parity, Stop, bit_ps};
use periph::{NS, Ps, US};

#[test]
fn i2c_timing_tables_as_printed() {
    // UM10204 rev 7.0 Table 11 (ns): (tHD;STA, tLOW, tHIGH, tSU;STA, tSU;DAT, tSU;STO, tBUF, tVD;DAT max)
    let want = [
        (Mode::Standard, 100_000u64, [4000u64, 4700, 4000, 4700, 250, 4000, 4700, 3450]),
        (Mode::Fast, 400_000, [600, 1300, 600, 600, 100, 600, 1300, 900]),
        (Mode::FastPlus, 1_000_000, [260, 500, 260, 260, 50, 260, 500, 450]),
    ];
    for (m, f, v) in want {
        let t = Timing::for_mode(m);
        assert_eq!(t.f_scl_max_hz, f);
        let got = [t.thd_sta, t.tlow, t.thigh, t.tsu_sta, t.tsu_dat, t.tsu_sto, t.tbuf, t.tvd_dat_max.expect("tVD;DAT")];
        let want_ps: Vec<Ps> = v.iter().map(|ns| ns * NS).collect();
        assert_eq!(got.to_vec(), want_ps, "{m:?}");
    }
    // Table 13 (ns), Cb = 100 pF and 400 pF: tSU;STA = tHD;STA = tSU;STO = 160, tLOW 160 / 320, tHIGH 60 / 120, tSU;DAT 10, tHD;DAT max 70 / 150
    for (m, low, high, hd) in [(Mode::Hs100, 160, 60, 70), (Mode::Hs400, 320, 120, 150)] {
        let t = Timing::for_mode(m);
        assert_eq!((t.tsu_sta, t.thd_sta, t.tsu_sto, t.tsu_dat), (160 * NS, 160 * NS, 160 * NS, 10 * NS));
        assert_eq!((t.tlow, t.thigh, t.thd_dat_max), (low * NS, high * NS, Some(hd * NS)));
    }
    assert_eq!(Timing::for_mode(Mode::Fast).min_period(), 2_500_000, "1 / 400 kHz = 2.5 us");
}

#[test]
fn i2c_checker_decodes_a_hand_built_write() {
    // S 0101010 W A  00001111 A  P at Fast-mode, 0x2A = 010 1010
    let t = Timing::for_mode(Mode::Fast);
    let mut ck = Checker::new(t);
    let mut now: Ps = 10 * US;
    let mut ev = |ck: &mut Checker, dt: Ps, scl: bool, sda: bool| {
        now += dt;
        ck.eval(now, scl, sda);
    };
    ev(&mut ck, t.tbuf, true, false); // START
    ev(&mut ck, t.thd_sta, false, false);
    for byte in [0x54u8, 0x0F] {
        for i in (0..8).rev() {
            let b = (byte >> i) & 1 == 1;
            ev(&mut ck, 100 * NS, false, b);
            ev(&mut ck, t.tlow - 100 * NS, true, b);
            ev(&mut ck, t.thigh, false, b);
        }
        // the acknowledge: SDA LOW
        ev(&mut ck, 100 * NS, false, false);
        ev(&mut ck, t.tlow - 100 * NS, true, false);
        ev(&mut ck, t.thigh, false, false);
    }
    ev(&mut ck, 100 * NS, false, false);
    ev(&mut ck, t.tlow - 100 * NS, true, false);
    ev(&mut ck, t.tsu_sto, true, true); // STOP
    assert!(ck.violations.is_empty(), "{:?}", ck.violations);
    assert_eq!(ck.events, vec![Event::Start, Event::Byte { value: 0x54, ack: true }, Event::Byte { value: 0x0F, ack: true }, Event::Stop]);
}

#[test]
fn spi_lane_mapping() {
    // W25Q128JV 8.2.8-8.2.11: dual IO0 carries bits 6 4 2 0 and IO1 bits 7 5 3 1; quad IO0 bits 4 0, IO1 5 1, IO2 6 2, IO3 7 3
    let b = 0b1011_0010u8; // 0xB2
    let dual: Vec<u8> = (0..4).map(|c| chunk(b, Width::Dual, c, false)).collect();
    assert_eq!(dual, vec![0b10, 0b11, 0b00, 0b10], "MSB first, two bits per clock, IO1 the upper bit");
    let quad: Vec<u8> = (0..2).map(|c| chunk(b, Width::Quad, c, false)).collect();
    assert_eq!(quad, vec![0b1011, 0b0010]);
    let single: Vec<u8> = (0..8).map(|c| chunk(b, Width::Single, c, false)).collect();
    assert_eq!(single, vec![1, 0, 1, 1, 0, 0, 1, 0]);
    let lsb: Vec<u8> = (0..8).map(|c| chunk(b, Width::Single, c, true)).collect();
    assert_eq!(lsb, vec![0, 1, 0, 0, 1, 1, 0, 1]);
    for w in [Width::Single, Width::Dual, Width::Quad] {
        for l in [false, true] {
            let mut acc = 0u8;
            for c in 0..w.clocks_per_byte() {
                acc = unchunk(acc, chunk(b, w, c, l), w, c, l);
            }
            assert_eq!(acc, b, "{w:?} lsb={l}");
        }
    }
    // W25Q128JV 8.1.1: manufacturer EFh, JEDEC ID 4018h, device ID 17h
    assert_eq!(periph::spi::flash::JEDEC_ID, [0xEF, 0x40, 0x18]);
    assert_eq!(periph::spi::flash::DEVICE_ID, 0x17);
}

#[test]
fn uart_frame_waveform_and_parity() {
    // 0x41 = 0100_0001 with even parity (two ones: parity bit 0), 8 data bits, 1 stop, at 1 Mbaud: LSB first
    let f = Format { data_bits: 8, parity: Parity::Even, stop: Stop::One };
    let mut tx = Tx::new(TxCfg::new(1_000 * NS, f));
    tx.push(Item::Char(0x41, CharFault::None));
    tx.eval(0);
    let mut levels = Vec::new();
    for k in 0..11u64 {
        levels.push(u8::from(tx.eval(k * 1_000 * NS + 500 * NS)));
    }
    // start, d0..d7, parity, stop
    assert_eq!(levels, vec![0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 1]);
    // parity of 0x55 / 0x00 / 0xFF / 0x01 for each type
    for (d, odd, even) in [(0x55u8, true, false), (0x00, true, false), (0xFF, true, false), (0x01, false, true)] {
        let o = Format { data_bits: 8, parity: Parity::Odd, stop: Stop::One };
        let e = Format { data_bits: 8, parity: Parity::Even, stop: Stop::One };
        let _ = (odd, even);
        assert_eq!(o.parity_bit(d), Some(d.count_ones() % 2 == 0), "odd parity bit of {d:#04x}");
        assert_eq!(e.parity_bit(d), Some(d.count_ones() % 2 == 1), "even parity bit of {d:#04x}");
    }
    assert_eq!(Format { data_bits: 7, parity: Parity::Mark, stop: Stop::One }.parity_bit(0), Some(true));
    assert_eq!(Format { data_bits: 7, parity: Parity::Space, stop: Stop::One }.parity_bit(0x7F), Some(false));
    // 5 data bits: only the low five bits count towards the parity (TL16C550D Table 6)
    assert_eq!(Format { data_bits: 5, parity: Parity::Even, stop: Stop::One }.parity_bit(0xE0), Some(false));
    // character times: 8N1 = 10 bits, 5N1.5 = 1 + 5 + 1.5 = 7.5 bits, 8E2 = 12 bits
    assert_eq!(Format::N81.frame_sixteenths(), 160);
    assert_eq!(Format { data_bits: 5, parity: Parity::None, stop: Stop::OnePointFive }.frame_sixteenths(), 120);
    assert_eq!(Format { data_bits: 8, parity: Parity::Even, stop: Stop::Two }.frame_sixteenths(), 192);
    // 115200 baud: 8680.555 ns per bit
    assert_eq!(bit_ps(115_200), 8_680_556);
}

#[test]
fn jtag_paths_and_idcode_layout() {
    // TI primer Figure 3-3: from Run-Test/Idle, Select-DR (1), Capture-DR (0), Shift-DR (0)
    assert_eq!(Driver::path(State::RunTestIdle, State::ShiftDr), vec![true, false, false]);
    assert_eq!(Driver::path(State::RunTestIdle, State::ShiftIr), vec![true, true, false, false]);
    assert_eq!(Driver::path(State::ShiftDr, State::RunTestIdle), vec![true, true, false]);
    assert_eq!(Driver::path(State::TestLogicReset, State::RunTestIdle), vec![false]);
    // Figure 3-8: version 31:28, part 27:12, manufacturer 11:1, bit 0 = 1
    assert_eq!(idcode(0x1, 0xCA7C, 0x0A5), 0x1CA7_C14B);
    assert_eq!(idcode(0xF, 0xFFFF, 0x7FF), 0xFFFF_FFFF);
    assert_eq!(idcode(0, 0, 0), 1);
}
