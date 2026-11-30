// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SPD device on an I2C bench: a host reads the whole image through `periph`'s controller, block protection refuses writes into blocks
//! 0~8 and accepts them in 10~15, acknowledge polling works after a write, and the device rules fire for a device that is protected wrongly.

use periph::i2c::checker::Checker;
use periph::i2c::{Bench, Controller, ControllerCfg, Mode, Target, Timing, Txn};
use periph::{MS, US};
use spd::hub::{DELIVERED_PROTECT, DEFAULT_ADDR, DeviceRule, Probe, SpdHub, device_check, target};
use spd::part::Part;
use spd::{IMAGE_LEN, check};

struct Rig {
    b: Bench,
    c: usize,
    t: usize,
    ck: usize,
}

fn rig(protect: u16) -> (Rig, [u8; IMAGE_LEN]) {
    let img = Part::camm2_16gb().build().unwrap().to_bytes();
    let mut b = Bench::new();
    let c = b.add(Controller::new(ControllerCfg::fast()));
    let mut tg = target(&img, protect, DEFAULT_ADDR);
    tg.beh.eeprom.twc = 300 * US;
    let t = b.add(tg);
    let ck = b.add(Checker::new(Timing::for_mode(Mode::Fast)));
    (Rig { b, c, t, ck }, img)
}

impl Rig {
    fn run(&mut self) {
        let c = self.c;
        self.b.run(2000 * MS, |b| b.get::<Controller>(c).idle());
        assert!(self.b.get::<Controller>(c).idle());
    }
    fn txn(&mut self, t: Txn) -> periph::i2c::TxnResult {
        let c = self.c;
        let n = self.b.get::<Controller>(c).results.len();
        self.b.get::<Controller>(c).push(t);
        self.run();
        self.b.get::<Controller>(c).results[n].clone()
    }
    fn settle(&mut self) {
        let t = self.b.t + 2 * MS;
        self.b.run(t, |_| false);
    }
    fn read(&mut self, addr: u16, n: usize) -> Vec<u8> {
        self.txn(Txn::write_read(DEFAULT_ADDR, &[(addr >> 8) as u8, addr as u8], n)).data
    }
    fn probe(&mut self, block: u8) -> Probe {
        let a = u16::from(block) * 64 + 3;
        let before = self.read(a, 1)[0];
        let r = self.txn(Txn::write(DEFAULT_ADDR, &[(a >> 8) as u8, a as u8, before]));
        self.settle();
        let after = self.read(a, 1)[0];
        Probe { block, data_acked: r.acks[3], unchanged: before == after }
    }
}

#[test]
fn a_host_reads_the_whole_image_and_checks_it() {
    let (mut r, img) = rig(DELIVERED_PROTECT);
    let got = r.read(0, IMAGE_LEN);
    assert_eq!(got, img.to_vec());
    assert!(check(&got).unwrap().is_empty());
    let ck = r.b.get::<Checker>(r.ck);
    assert!(ck.violations.is_empty(), "{:?}", ck.violations);
}

#[test]
fn reads_in_pieces_and_wraps_at_the_end() {
    let (mut r, img) = rig(DELIVERED_PROTECT);
    for (a, n) in [(0usize, 1usize), (63, 2), (500, 24), (510, 2), (1000, 24)] {
        assert_eq!(r.read(a as u16, n), img[a..a + n].to_vec(), "{a}+{n}");
    }
    // sequential read wraps from the last byte to byte 0
    let w = r.read(1023, 3);
    assert_eq!(w, vec![img[1023], img[0], img[1]]);
    // the address wraps modulo 1024
    assert_eq!(r.read(0x0403, 1), vec![img[3]]);
}

#[test]
fn protected_blocks_refuse_writes_and_user_blocks_accept_them() {
    let (mut r, img) = rig(DELIVERED_PROTECT);
    for block in 0..16u8 {
        let a = u16::from(block) * 64 + 5;
        let res = r.txn(Txn::write(DEFAULT_ADDR, &[(a >> 8) as u8, a as u8, 0x5A ^ img[usize::from(a)]]));
        r.settle();
        let now = r.read(a, 1)[0];
        let protected = block <= 8;
        assert_eq!(res.acks[3], !protected, "block {block}: data byte acknowledged");
        assert_eq!(now == img[usize::from(a)], protected, "block {block}: byte unchanged");
        assert_eq!(res.acks[..3], [true, true, true], "the address bytes are acknowledged regardless");
    }
    assert!(r.b.get::<Target<SpdHub>>(r.t).beh.refused >= 9);
    assert!(r.b.get::<Checker>(r.ck).violations.is_empty());
}

#[test]
fn a_page_write_crossing_into_a_protected_block_stops_at_the_boundary() {
    // pages are 8 bytes and 64 divides by 8, so a page never straddles a block; a write that starts in block 9 stays in block 9
    let (mut r, img) = rig(DELIVERED_PROTECT);
    let a = 9 * 64 + 60;
    r.txn(Txn::write(DEFAULT_ADDR, &[(a >> 8) as u8, a as u8, 1, 2, 3, 4, 5, 6]));
    r.settle();
    // wrote 60..63 then wrapped within the 8-byte page: 56..59 got bytes 5, 6; block 10 untouched
    let got = r.read(9 * 64 + 56, 8);
    assert_eq!(got, vec![5, 6, img[9 * 64 + 58], img[9 * 64 + 59], 1, 2, 3, 4]);
    assert_eq!(r.read(10 * 64, 4), img[10 * 64..10 * 64 + 4].to_vec());
}

#[test]
fn acknowledge_polling_after_a_write_cycle() {
    let (mut r, _) = rig(DELIVERED_PROTECT);
    let a = 12 * 64u16;
    let w = r.txn(Txn::write(DEFAULT_ADDR, &[(a >> 8) as u8, a as u8, 0xC3]));
    assert_eq!(w.acks, vec![true, true, true, true]);
    let poll = r.txn(Txn::write(DEFAULT_ADDR, &[(a >> 8) as u8, a as u8]));
    assert!(poll.nacked, "the device does not acknowledge its address during the write cycle");
    r.settle();
    assert_eq!(r.read(a, 1), vec![0xC3]);
    assert!(r.b.get::<Target<SpdHub>>(r.t).beh.eeprom.nacked_busy >= 1);
}

#[test]
fn a_delivered_module_passes_the_device_rules_and_a_mis_protected_one_fails_its_own_rule() {
    let probe_all = |protect: u16| {
        let (mut r, _) = rig(protect);
        let p: Vec<Probe> = (0..16).map(|b| r.probe(b)).collect();
        device_check(&p)
    };
    assert_eq!(probe_all(DELIVERED_PROTECT), vec![]);
    // block 9 is unconstrained: protected or not, no finding
    assert_eq!(probe_all(DELIVERED_PROTECT | 1 << 9), vec![]);
    // nothing protected: blocks 0~8 accept writes (P1) and the user blocks do too
    let f = probe_all(0);
    assert_eq!(f.iter().filter(|x| x.0 == DeviceRule::ProtectedBlocks).count(), 9);
    assert!(f.iter().all(|x| x.0 == DeviceRule::ProtectedBlocks));
    // one supplier block left open
    let f = probe_all(DELIVERED_PROTECT & !(1 << 8));
    assert_eq!(f.iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(), vec![(DeviceRule::ProtectedBlocks, 8)]);
    // an end-user block protected without request
    let f = probe_all(DELIVERED_PROTECT | 1 << 12);
    assert_eq!(f.iter().map(|x| (x.0, x.1)).collect::<Vec<_>>(), vec![(DeviceRule::UserBlocksOpen, 12)]);
    // every block protected: P2 for each of 10~15
    let f = probe_all(0xFFFF);
    assert_eq!(f.iter().filter(|x| x.0 == DeviceRule::UserBlocksOpen).count(), 6);
    assert_eq!(f.iter().filter(|x| x.0 == DeviceRule::ProtectedBlocks).count(), 0);
}

#[test]
fn device_rule_judge_uses_the_data_ack_and_the_readback() {
    // a block that acknowledges but keeps its data is still not a conforming protected block, and a refusal that changes data is impossible but judged
    let p = [Probe { block: 0, data_acked: true, unchanged: true }];
    assert_eq!(device_check(&p).len(), 1);
    let p = [Probe { block: 0, data_acked: false, unchanged: false }];
    assert_eq!(device_check(&p).len(), 1);
    let p = [Probe { block: 0, data_acked: false, unchanged: true }];
    assert_eq!(device_check(&p).len(), 0);
    let p = [Probe { block: 8, data_acked: true, unchanged: true }, Probe { block: 9, data_acked: true, unchanged: true }, Probe { block: 10, data_acked: false, unchanged: true }];
    assert_eq!(device_check(&p).iter().map(|x| x.1).collect::<Vec<_>>(), vec![8, 10]);
    let p = [Probe { block: 9, data_acked: false, unchanged: true }, Probe { block: 15, data_acked: true, unchanged: false }];
    assert_eq!(device_check(&p).len(), 0);
}

#[test]
fn the_device_address_follows_the_hid_pins() {
    let img = Part::camm2_16gb().build().unwrap().to_bytes();
    for hid in 0..8u8 {
        let mut b = Bench::new();
        let c = b.add(Controller::new(ControllerCfg::fast()));
        b.add(target(&img, DELIVERED_PROTECT, 0x50 | hid));
        b.get::<Controller>(c).push(Txn::write_read(0x50 | hid, &[0, 0], 2));
        b.get::<Controller>(c).push(Txn::write(0x50 | ((hid + 1) & 7), &[0, 0]));
        b.run(100 * MS, |b| b.get::<Controller>(c).idle());
        let res = &b.get::<Controller>(c).results;
        assert_eq!(res[0].data, img[..2].to_vec());
        assert!(res[1].nacked, "another HID is not this device");
    }
}

#[test]
fn the_glitch_defect_is_visible_only_to_a_second_read() {
    let (mut r, img) = rig(DELIVERED_PROTECT);
    r.b.get::<Target<SpdHub>>(r.t).beh.glitch = Some(100);
    assert_eq!(r.read(96, 8), img[96..104].to_vec());
    let again = r.read(96, 8);
    assert_ne!(again, img[96..104].to_vec());
    assert_eq!(again[4], img[100] ^ 1);
    assert_eq!(r.read(96, 8), img[96..104].to_vec());
}
