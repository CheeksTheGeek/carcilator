// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The logical card (`periph::sd::Core`) without pins: state machine against Table 4-11, registers, status bits and error reporting,
//! SDSC and high-capacity addressing, erase, write protect, SPI mode responses.

use periph::sd::cmds::{State, status};
use periph::sd::model::{CardCfg, Core, Data, Mode, RdBlk, Rsp, WrAck};
use periph::sd::regs::{ACMD41_HCS, Cid, Csd, OCR_CCS, OCR_READY, OCR_WINDOW, Scr, crc_ok};

fn r1_status(r: Rsp) -> u32 {
    match r {
        Rsp::R1 { status, .. } | Rsp::R1b { status, .. } => status,
        o => panic!("not an R1: {o:?}"),
    }
}

fn app(c: &mut Core, idx: u8, arg: u32) -> periph::sd::model::Reply {
    let r = c.command(55, 0, true, false);
    let _ = r;
    c.command(idx, arg, true, false)
}

/// A card taken through the identification and selected: transfer state, RCA returned.
fn ready_card(cfg: CardCfg) -> (Core, u16) {
    let mut c = Core::new(cfg);
    c.command(0, 0, true, false);
    for _ in 0..10 {
        let r = app(&mut c, 41, OCR_WINDOW | ACMD41_HCS);
        if let Rsp::R3(o) = r.rsp
            && o & OCR_READY != 0
        {
            break;
        }
    }
    assert_eq!(c.command(2, 0, true, false).rsp, Rsp::R2(c.cfg.cid.encode()));
    let Rsp::R6 { rca, .. } = c.command(3, 0, true, false).rsp else { panic!("no R6") };
    assert_eq!(c.command(9, u32::from(rca) << 16, true, false).rsp, Rsp::R2(c.csd.encode()));
    let r = c.command(7, u32::from(rca) << 16, true, false);
    assert!(matches!(r.rsp, Rsp::R1 { .. }));
    assert_eq!(c.st, State::Tran);
    (c, rca)
}

#[test]
fn identification_follows_table_4_11() {
    let mut c = Core::new(CardCfg::sdsc());
    assert_eq!(c.st, State::Idle);
    // illegal in the idle state: no response, ILLEGAL_COMMAND in the next response
    assert_eq!(c.command(13, 0, true, false).rsp, Rsp::None);
    assert_eq!(c.command(2, 0, true, false).rsp, Rsp::None);
    // ACMD41: busy for the first polls, ready afterwards; the busy bit is the OCR's bit 31
    let mut busy = 0;
    loop {
        let Rsp::R3(o) = app(&mut c, 41, OCR_WINDOW).rsp else { panic!("no R3") };
        assert_eq!(o & 0x00ff_ffff, OCR_WINDOW);
        if o & OCR_READY != 0 {
            break;
        }
        busy += 1;
        assert_eq!(c.st, State::Idle);
    }
    assert_eq!(busy, c.cfg.init_polls);
    assert_eq!(c.st, State::Ready);
    let r = c.command(2, 0, true, false);
    assert!(r.ident);
    assert_eq!(c.st, State::Ident);
    // every CMD3 publishes a new RCA
    let Rsp::R6 { rca: a, .. } = c.command(3, 0, true, false).rsp else { panic!() };
    assert_eq!(c.st, State::Stby);
    let Rsp::R6 { rca: b, .. } = c.command(3, 0, true, false).rsp else { panic!() };
    assert_ne!(a, b);
    assert_eq!(c.rca, b);
    // CMD9 / CMD10 only in stand-by, addressed by the RCA
    assert_eq!(c.command(9, u32::from(a) << 16, true, false).rsp, Rsp::None);
    assert!(matches!(c.command(10, u32::from(b) << 16, true, false).rsp, Rsp::R2(_)));
    // CMD7 selects (R1), another RCA deselects (no response)
    assert!(matches!(c.command(7, u32::from(b) << 16, true, false).rsp, Rsp::R1 { .. }));
    assert_eq!(c.st, State::Tran);
    assert_eq!(c.command(9, u32::from(b) << 16, true, false).rsp, Rsp::None, "CMD9 in the transfer state is illegal");
    assert_eq!(c.command(7, 0, true, false).rsp, Rsp::None);
    assert_eq!(c.st, State::Stby);
    // the illegal command of a while ago shows in the first response and is cleared by it
    let s = r1_status(c.command(13, u32::from(b) << 16, true, false).rsp);
    assert_ne!(s & status::ILLEGAL_COMMAND, 0);
    let s = r1_status(c.command(13, u32::from(b) << 16, true, false).rsp);
    assert_eq!(s & status::ILLEGAL_COMMAND, 0);
    // CMD55 reports APP_CMD in its own response; a command without an ACMD of the same number is the plain command
    let s = r1_status(c.command(55, u32::from(b) << 16, true, false).rsp);
    assert_ne!(s & status::APP_CMD, 0);
    assert!(matches!(c.command(10, u32::from(b) << 16, true, false).rsp, Rsp::R2(_)));
    // a command with a wrong CRC: no response, COM_CRC_ERROR next
    assert_eq!(c.command(13, u32::from(b) << 16, false, false).rsp, Rsp::None);
    let s = r1_status(c.command(13, u32::from(b) << 16, true, false).rsp);
    assert_ne!(s & status::COM_CRC_ERROR, 0);
    assert_eq!(status::state_field(s), State::Stby.code());
    // CMD15 makes the card inactive: nothing but a power cycle helps
    c.command(15, u32::from(b) << 16, true, false);
    assert_eq!(c.st, State::Ina);
    assert_eq!(c.command(0, 0, true, false).rsp, Rsp::None);
    c.power_cycle();
    assert_eq!(c.st, State::Idle);
}

#[test]
fn acmd41_window_and_inquiry() {
    let mut c = Core::new(CardCfg::sdsc());
    // inquiry: no window bits; the OCR comes back, nothing is counted
    for _ in 0..5 {
        assert_eq!(app(&mut c, 41, 0).rsp, Rsp::R3(OCR_WINDOW));
    }
    assert!(!c.is_ready());
    // a window that does not overlap: the card discards itself (inactive state, SD-PM 4.3.2)
    let r = app(&mut c, 41, 0x0000_0080);
    assert_eq!(r.rsp, Rsp::None);
    assert_eq!(c.st, State::Ina);
}

#[test]
fn registers_and_status_word() {
    let (mut c, rca) = ready_card(CardCfg::sdsc());
    let s = r1_status(c.command(13, u32::from(rca) << 16, true, false).rsp);
    assert_eq!(status::state_field(s), 4);
    assert_ne!(s & status::READY_FOR_DATA, 0);
    // the CSD describes the card
    let csd = Csd::decode(c.csd.encode());
    assert_eq!(csd.blocks512(), 8192);
    assert_eq!(csd.read_bl_len, 9);
    assert!(crc_ok(c.csd.encode()));
    // SCR through ACMD51
    c.command(55, u32::from(rca) << 16, true, false);
    let r = c.command(51, 0, true, false);
    assert_eq!(r.data, Data::Read);
    assert_eq!(c.st, State::Data);
    let RdBlk::Block { data, last } = c.read_next() else { panic!() };
    assert!(last);
    assert_eq!(Scr::decode(data[..8].try_into().unwrap()), Scr::sandisk());
    assert_eq!(c.st, State::Tran);
    // the CID
    assert_eq!(Cid::decode(c.cfg.cid.encode()), Cid::default());
}

#[test]
fn block_read_write_addressing_sdsc() {
    let (mut c, rca) = ready_card(CardCfg::sdsc());
    let _ = rca;
    // write block 3 (byte address 1536)
    let r = c.command(24, 3 * 512, true, false);
    assert_eq!(r.data, Data::Write);
    assert_eq!(c.st, State::Rcv);
    let data: Vec<u8> = (0..512u32).map(|i| (i * 7) as u8).collect();
    assert_eq!(c.write_block(&data, true), WrAck::Accepted { busy: c.cfg.prog_clks });
    assert_eq!(c.st, State::Prg);
    // programming: READY_FOR_DATA is 0 and the state is prg
    let s = r1_status(c.command(13, u32::from(c.rca) << 16, true, false).rsp);
    assert_eq!(status::state_field(s), State::Prg.code());
    assert_eq!(s & status::READY_FOR_DATA, 0);
    c.prog_done();
    assert_eq!(c.st, State::Tran);
    // read it back: whole block, and a partial block (READ_BL_PARTIAL) at a byte offset
    c.command(17, 3 * 512, true, false);
    let RdBlk::Block { data: d, last } = c.read_next() else { panic!() };
    assert!(last);
    assert_eq!(d, data);
    c.command(16, 10, true, false);
    c.command(17, 3 * 512 + 100, true, false);
    let RdBlk::Block { data: d, .. } = c.read_next() else { panic!() };
    assert_eq!(d, data[100..110]);
    // a partial block that crosses a 512-byte boundary: ADDRESS_ERROR
    let r = c.command(17, 3 * 512 + 505, true, false);
    assert_ne!(r1_status(r.rsp) & status::ADDRESS_ERROR, 0);
    // block length 0 and above 512 are refused
    let r = c.command(16, 513, true, false);
    assert_ne!(r1_status(r.rsp) & status::BLOCK_LEN_ERROR, 0);
    // a write with a block length of 10 is a BLOCK_LEN_ERROR (SD-PM 4.4.3: only 512 is valid)
    c.command(16, 10, true, false);
    let r = c.command(24, 0, true, false);
    assert_ne!(r1_status(r.rsp) & status::BLOCK_LEN_ERROR, 0);
    c.command(16, 512, true, false);
    // out of range: the last block is 8191
    let r = c.command(17, 8192 * 512, true, false);
    assert_ne!(r1_status(r.rsp) & status::OUT_OF_RANGE, 0);
    assert_eq!(c.st, State::Tran);
    let r = c.command(24, 3 * 512 + 1, true, false);
    assert_ne!(r1_status(r.rsp) & status::ADDRESS_ERROR, 0);
}

#[test]
fn write_crc_error_and_stop() {
    let (mut c, _) = ready_card(CardCfg::sdsc());
    c.command(25, 0, true, false);
    let d = vec![0x5au8; 512];
    assert!(matches!(c.write_block(&d, true), WrAck::Accepted { .. }));
    c.prog_done();
    assert_eq!(c.st, State::Rcv, "a multiple block write stays in the receive state");
    // a block with a CRC error is discarded and the rest of the transfer is ignored
    assert_eq!(c.write_block(&d, false), WrAck::CrcError);
    assert_eq!(c.write_block(&d, true), WrAck::Ignored);
    // CMD12: busy (R1b), prg, then tran
    let r = c.command(12, 0, true, false);
    assert!(matches!(r.rsp, Rsp::R1b { busy, .. } if busy > 0));
    assert_eq!(c.st, State::Prg);
    c.prog_done();
    assert_eq!(c.st, State::Tran);
    // ACMD22: one block was written without error
    c.command(55, u32::from(c.rca) << 16, true, false);
    c.command(22, 0, true, false);
    let RdBlk::Block { data, .. } = c.read_next() else { panic!() };
    assert_eq!(data, vec![0, 0, 0, 1]);
}

#[test]
fn erase_sequence_and_write_protect() {
    let (mut c, rca) = ready_card(CardCfg::sdsc());
    let rca = u32::from(rca) << 16;
    for b in 0..8u32 {
        c.command(24, b * 512, true, false);
        c.write_block(&[0xa0 + b as u8; 512], true);
        c.prog_done();
    }
    // out of sequence: CMD33 without CMD32, CMD38 without both
    let s = r1_status(c.command(33, 0, true, false).rsp);
    assert_ne!(s & status::ERASE_SEQ_ERROR, 0);
    let s = r1_status(c.command(32, 0, true, false).rsp);
    assert_eq!(s & status::ERASE_SEQ_ERROR, 0);
    let s = r1_status(c.command(38, 0, true, false).rsp);
    assert_ne!(s & status::ERASE_SEQ_ERROR, 0, "CMD38 with only the start address");
    // another command inside the sequence resets it (ERASE_RESET), CMD13 does not
    c.command(32, 0, true, false);
    c.command(13, rca, true, false);
    let s = r1_status(c.command(16, 512, true, false).rsp);
    assert_ne!(s & status::ERASE_RESET, 0);
    // end before start: ERASE_PARAM
    c.command(32, 4 * 512, true, false);
    c.command(33, 2 * 512, true, false);
    let s = r1_status(c.command(38, 0, true, false).rsp);
    assert_ne!(s & status::ERASE_PARAM, 0);
    // a good erase of blocks 2..=3: busy, then they read as 0 and the others are intact
    c.command(32, 2 * 512, true, false);
    c.command(33, 3 * 512, true, false);
    let r = c.command(38, 0, true, false);
    assert!(matches!(r.rsp, Rsp::R1b { busy: 4, .. }));
    c.prog_done();
    assert_eq!(c.block(2), [0u8; 512]);
    assert_eq!(c.block(3), [0u8; 512]);
    assert_eq!(c.block(4), [0xa4u8; 512]);
    // write protect: groups of 32 blocks * 16 sectors; protect the group of block 0
    let gb = c.csd.wp_group_blocks();
    assert_eq!(gb, 512);
    let r = c.command(28, 0, true, false);
    assert!(matches!(r.rsp, Rsp::R1b { .. }));
    c.prog_done();
    let r = c.command(30, 0, true, false);
    assert_eq!(r.data, Data::Read);
    let RdBlk::Block { data, .. } = c.read_next() else { panic!() };
    assert_eq!(data, vec![0, 0, 0, 1]);
    // a write into the protected group: WP_VIOLATION, the card waits in rcv for CMD12, nothing is written
    let r = c.command(24, 5 * 512, true, false);
    assert_ne!(r1_status(r.rsp) & status::WP_VIOLATION, 0);
    assert_eq!(c.st, State::Rcv);
    assert_eq!(c.write_block(&[1u8; 512], true), WrAck::Ignored);
    assert_eq!(c.block(5), [0xa5u8; 512]);
    c.command(12, 0, true, false);
    c.prog_done();
    // an erase over protected blocks leaves them intact and says so
    c.command(32, 4 * 512, true, false);
    c.command(33, 5 * 512, true, false);
    let r = c.command(38, 0, true, false);
    assert!(r1_status(r.rsp) & status::WP_ERASE_SKIP != 0);
    c.prog_done();
    assert_eq!(c.block(5), [0xa5u8; 512]);
    // clear the protection again
    c.command(29, 0, true, false);
    c.prog_done();
    assert!(c.wp_groups_set().is_empty());
}

#[test]
fn csd_programming_and_card_wide_protection() {
    let (mut c, _) = ready_card(CardCfg::sdsc());
    // CMD27: set TMP_WRITE_PROTECT (the read-only part must match)
    let mut v = c.csd.encode();
    v |= 1 << 12;
    c.command(27, 0, true, false);
    assert_eq!(c.write_len(), 16);
    assert!(matches!(c.write_block(&v.to_be_bytes(), true), WrAck::Accepted { .. }));
    c.prog_done();
    assert!(c.csd.tmp_write_protect);
    // the whole card is write protected now
    let s = r1_status(c.command(24, 0, true, false).rsp);
    assert_ne!(s & status::WP_VIOLATION, 0);
    c.command(12, 0, true, false);
    c.prog_done();
    // a CSD whose read-only part differs is refused: CSD_OVERWRITE
    let mut bad = c.csd.encode();
    bad ^= 1 << 100;
    c.command(27, 0, true, false);
    c.write_block(&bad.to_be_bytes(), true);
    c.prog_done();
    let s = r1_status(c.command(13, u32::from(c.rca) << 16, true, false).rsp);
    assert_ne!(s & status::CSD_OVERWRITE, 0);
    // COPY cannot go back to original
    let mut v = c.csd.encode();
    v &= !(1 << 14);
    c.command(27, 0, true, false);
    c.write_block(&v.to_be_bytes(), true);
    c.prog_done();
    assert!(c.csd.copy);
}

#[test]
fn bus_width_and_card_detect() {
    let (mut c, rca) = ready_card(CardCfg::sdsc());
    c.command(55, u32::from(rca) << 16, true, false);
    let s = r1_status(c.command(6, 2, true, false).rsp);
    assert_ne!(s & status::APP_CMD, 0);
    assert!(c.bus4);
    c.command(55, u32::from(rca) << 16, true, false);
    c.command(6, 3, true, false);
    assert!(c.bus4, "an invalid bus width changes nothing");
    c.command(55, u32::from(rca) << 16, true, false);
    c.command(6, 0, true, false);
    assert!(!c.bus4);
    c.command(55, u32::from(rca) << 16, true, false);
    c.command(42, 0, true, false);
    assert!(!c.card_detect);
    // an ACMD number without the CMD55 prefix is the plain command: CMD6 and CMD13 are not ACMDs here
    let s = r1_status(c.command(13, u32::from(rca) << 16, true, false).rsp);
    assert_eq!(s & status::APP_CMD, 0);
}

#[test]
fn spi_mode_responses() {
    let mut c = Core::new(CardCfg::sdsc());
    // CMD0 with chip select low selects SPI mode: R1 = 01h
    let r = c.command(0, 0, true, true);
    assert_eq!(r.rsp, Rsp::S1(0x01));
    assert_eq!(c.mode, Mode::Spi);
    // idle: only CMD0 / 1 / 55 / 58 / 59 and ACMD41 are legal; others get the illegal command bit
    assert_eq!(c.command(17, 0, true, true).rsp, Rsp::S1(0x05));
    // CRC is off: a wrong CRC is accepted; CMD0 always needs it
    assert_eq!(c.command(59, 0, false, true).rsp, Rsp::S1(0x01));
    assert_eq!(c.command(0, 0, false, true).rsp, Rsp::S1(0x09));
    // READ_OCR in the idle state
    let Rsp::S3(r1, ocr) = c.command(58, 0, true, true).rsp else { panic!() };
    assert_eq!((r1, ocr), (0x01, OCR_WINDOW));
    // initialisation by ACMD41 (R1) until the idle bit clears
    let mut n = 0;
    loop {
        c.command(55, 0, true, true);
        let Rsp::S1(r) = c.command(41, 0, true, true).rsp else { panic!() };
        if r == 0 {
            break;
        }
        assert_eq!(r, 1);
        n += 1;
    }
    assert_eq!(n, c.cfg.init_polls);
    let Rsp::S3(r1, ocr) = c.command(58, 0, true, true).rsp else { panic!() };
    assert_eq!(r1, 0);
    assert_eq!(ocr, OCR_WINDOW | OCR_READY);
    // CRC on: a bad CRC is rejected with the communication CRC error bit
    c.command(59, 1, true, true);
    assert!(c.crc_on);
    assert_eq!(c.command(13, 0, false, true).rsp, Rsp::S1(0x08));
    // CMD13 answers R2; error bits are cleared when read
    assert_eq!(c.command(13, 0, true, true).rsp, Rsp::S2(0, 0));
    // commands that do not exist in SPI mode: illegal command bit
    for idx in [2u8, 3, 7, 15] {
        assert_eq!(c.command(idx, 0, true, true).rsp, Rsp::S1(0x04), "CMD{idx}");
    }
    // out of range read: parameter error bit (R1 bit 6)
    assert_eq!(c.command(17, 0xffff_fe00, true, true).rsp, Rsp::S1(0x40));
    // CMD25 in SPI mode: R1, then blocks; the stop tran token ends it
    assert_eq!(c.command(25, 0, true, true).rsp, Rsp::S1(0));
    assert!(c.write_multi());
    assert!(matches!(c.write_block(&[7u8; 512], true), WrAck::Accepted { .. }));
    c.prog_done();
    assert!(c.write_active());
    let busy = c.spi_stop_tran();
    assert!(busy > 0);
    c.prog_done();
    assert_eq!(c.block(0), [7u8; 512]);
}

#[test]
fn high_capacity_addressing_and_ccs() {
    let mut c = Core::new(CardCfg::sdhc(1 << 20));
    c.command(0, 0, true, false);
    // CMD8 echoes the check pattern; a wrong voltage range gets no answer
    assert_eq!(c.command(8, 0x1aa, true, false).rsp, Rsp::R7(0x1aa));
    assert_eq!(c.command(8, 0x2aa, true, false).rsp, Rsp::None);
    let ocr = loop {
        let Rsp::R3(o) = app(&mut c, 41, OCR_WINDOW | ACMD41_HCS).rsp else { panic!() };
        if o & OCR_READY != 0 {
            break o;
        }
    };
    assert_ne!(ocr & OCR_CCS, 0);
    c.command(2, 0, true, false);
    let Rsp::R6 { rca, .. } = c.command(3, 0, true, false).rsp else { panic!() };
    c.command(7, u32::from(rca) << 16, true, false);
    // block addresses; the CSD has the 22-bit C_SIZE
    assert_eq!(c.csd.blocks512(), 1 << 20);
    c.command(24, 900_000, true, false);
    c.write_block(&[9u8; 512], true);
    c.prog_done();
    assert_eq!(c.block(900_000), [9u8; 512]);
    c.command(17, 900_000, true, false);
    let RdBlk::Block { data, .. } = c.read_next() else { panic!() };
    assert_eq!(data, vec![9u8; 512]);
    // CMD16 changes nothing; an address past the end is out of range
    c.command(16, 100, true, false);
    assert_eq!(c.blocklen, 512);
    let s = r1_status(c.command(17, 1 << 20, true, false).rsp);
    assert_ne!(s & status::OUT_OF_RANGE, 0);
    // CMD23: three blocks without CMD12
    c.command(23, 3, true, false);
    c.command(18, 900_000, true, false);
    for i in 0..3 {
        let RdBlk::Block { last, .. } = c.read_next() else { panic!() };
        assert_eq!(last, i == 2);
    }
    assert_eq!(c.st, State::Tran);
    // a layer 1.01 card does not know CMD8, CMD6 or CMD23 (reserved in the manual)
    let mut old = Core::new(CardCfg::sdsc());
    old.command(0, 0, true, false);
    assert_eq!(old.command(8, 0x1aa, true, false).rsp, Rsp::None);
    // without CMD8 the HCS bit is not honoured (defined here): a standard-capacity answer
    let mut c2 = Core::new(CardCfg::sdhc(1 << 20));
    c2.command(0, 0, true, false);
    let ocr = loop {
        let Rsp::R3(o) = app(&mut c2, 41, OCR_WINDOW | ACMD41_HCS).rsp else { panic!() };
        if o & OCR_READY != 0 {
            break o;
        }
    };
    assert_eq!(ocr & OCR_CCS, 0);
}

#[test]
fn switch_function_high_speed() {
    let (mut c, _) = ready_card({
        let mut cfg = CardCfg::sdhc(1 << 20);
        cfg.init_polls = 1;
        cfg
    });
    // mode 0 (check): nothing changes
    let r = c.command(6, 0x00ff_fff1, true, false);
    assert_eq!(r.data, Data::Read);
    let RdBlk::Block { data, .. } = c.read_next() else { panic!() };
    assert_eq!(data.len(), 64);
    assert_eq!(data[16] & 15, 1);
    assert!(!c.high_speed);
    // mode 1 (switch) to function 1: high speed
    c.command(6, 0x80ff_fff1, true, false);
    c.read_next();
    assert!(c.high_speed);
    // a function that does not exist: selected nibble F
    c.command(6, 0x80ff_fff3, true, false);
    let RdBlk::Block { data, .. } = c.read_next() else { panic!() };
    assert_eq!(data[16] & 15, 15);
}
