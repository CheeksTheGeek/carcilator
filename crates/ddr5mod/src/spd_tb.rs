// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Sideband scoreboard scenarios for the SPD5118 hub: a host script with expected results; every mismatch is a finding of the rule the
//! check belongs to. One scenario per rule; the device defect (`HubFault`) of the rule must make exactly that rule fail.

use crate::sb::{SbBus, ccc};
use crate::spd5::{LEN, ModType, Spd5};
use crate::spd5118::{Hub, HubFault, HubRule, TWC_PS};
use periph::Ps;

pub const HUB_ADDR: u8 = 0x50;

fn bus(fault: Option<HubFault>, img: Option<&[u8; LEN]>) -> SbBus {
    let mut h = Hub::new(0);
    h.fault = fault;
    if let Some(i) = img {
        h = h.with_nvm(i);
    }
    let mut b = SbBus::new();
    b.add(Box::new(h));
    b
}

fn rd_reg(b: &mut SbBus, a: u8, reg: u8, n: usize) -> Vec<u8> {
    b.i2c_write_read(a, &[reg], n).data
}

fn wait_idle(b: &mut SbBus) {
    b.advance(TWC_PS + 1);
}

/// A scenario for `rule` with the defect `fault`; returns the failed checks (rule, message).
pub fn run(rule: HubRule, fault: Option<HubFault>) -> Vec<(HubRule, String)> {
    let mut out = Vec::new();
    let mut chk = |ok: bool, r: HubRule, m: &str| {
        if !ok {
            out.push((r, m.to_string()));
        }
    };
    let img = Spd5::reference(ModType::Rdimm).0;
    let mut b = bus(fault, Some(&img));
    let a = HUB_ADDR;
    match rule {
        HubRule::O1 => {
            // protect block 0, then try to change byte 3 of it
            b.i2c_write(a, &[0x0C, 0x01], true);
            wait_idle(&mut b);
            let before = b.i2c_write_read(a, &[0x80 | 0x03], 1).data;
            let tx = b.i2c_write(a, &[0x80 | 0x03, 0x5A], true);
            wait_idle(&mut b);
            let after = b.i2c_write_read(a, &[0x80 | 0x03], 1).data;
            chk(tx.acks.get(1) == Some(&false), HubRule::O1, "data byte to a protected block was accepted");
            chk(before == after, HubRule::O1, "protected block changed");
            let st = rd_reg(&mut b, a, 0x34, 1);
            chk(st.first().is_some_and(|s| s & 0x40 != 0), HubRule::O1, "MR52[6] not set");
        }
        HubRule::O2 => {
            b.i2c_write(a, &[0x0C, 0x05], true);
            b.i2c_write(a, &[0x0C, 0x00], true);
            let v = rd_reg(&mut b, a, 0x0C, 1);
            chk(v == [0x05], HubRule::O2, "a set protect bit was cleared");
            let st = rd_reg(&mut b, a, 0x34, 1);
            chk(st.first().is_some_and(|s| s & 0x20 != 0), HubRule::O2, "MR52[5] not set");
        }
        HubRule::O3 => {
            let id = rd_reg(&mut b, a, 0x00, 7);
            chk(id.first() == Some(&0x51) && id.get(1) == Some(&0x18), HubRule::O3, "MR0 / MR1 device type");
            chk(id.get(5) == Some(&0x03), HubRule::O3, "MR5 capability");
            chk(id.get(6) == Some(&0x52), HubRule::O3, "MR6 write recovery");
        }
        HubRule::O4 => {
            // page 2 of the NVM through MR11, one-byte addressing: write 0xC3 at page 2 offset 5 then read it back; page 0 is untouched
            b.i2c_write(a, &[0x0B, 0x02], true);
            b.i2c_write(a, &[0x80 | 0x05, 0xC3], true);
            wait_idle(&mut b);
            let p2 = b.i2c_write_read(a, &[0x80 | 0x05], 1).data;
            chk(p2 == [0xC3], HubRule::O4, "page 2 byte did not read back");
            b.i2c_write(a, &[0x0B, 0x00], true);
            let p0 = b.i2c_write_read(a, &[0x80 | 0x05], 1).data;
            chk(p0.first() != Some(&0xC3) || img[5] == 0xC3, HubRule::O4, "page 0 shows the page 2 write");
            // two-byte addressing: block 9 (0x240) offset 3
            b.i2c_write(a, &[0x0B, 0x08], true);
            b.i2c_write(a, &[0x80 | 0x40 | 0x03, 0x04, 0x77], true);
            wait_idle(&mut b);
            let r = b.i2c_write_read(a, &[0x80 | 0x40 | 0x03, 0x04], 1).data;
            chk(r == [0x77], HubRule::O4, "two-byte addressed byte did not read back");
        }
        HubRule::O5 => {
            for (c, lo, hi) in [(95.0f64, 0xF0u8, 0x05u8), (85.0, 0x50, 0x05), (-40.0, 0x80, 0x1D), (0.75, 0x0C, 0x00), (1.0, 0x10, 0x00)] {
                set_temp(&mut b, c);
                let v = rd_reg(&mut b, a, 0x31, 2);
                chk(v == [lo, hi], HubRule::O5, &format!("{c} C read {v:02X?}, want {lo:02X} {hi:02X}"));
            }
        }
        HubRule::O6 => {
            // high limit 75 C (MR28/29), critical high 90 C (MR32/33), low limit 5 C (MR30/31)
            let enc = |c: f64| {
                let q = ((c * 4.0).round() as i16) & 0x7ff;
                [(((q & 0x3f) << 2) as u8), ((q >> 6) & 0x1f) as u8]
            };
            for (reg, c) in [(0x1C, 75.0), (0x1E, 5.0), (0x20, 90.0), (0x22, 0.0)] {
                let e = enc(c);
                b.i2c_write(a, &[reg, e[0], e[1]], true);
            }
            set_temp(&mut b, 80.0);
            let s = rd_reg(&mut b, a, 0x33, 1);
            chk(s == [0x01], HubRule::O6, &format!("MR51 at 80 C is {s:02X?}, want 01"));
            b.i2c_write(a, &[0x13, 0x01], true);
            let s = rd_reg(&mut b, a, 0x33, 1);
            chk(s == [0x00], HubRule::O6, "MR19 did not clear the high status");
            set_temp(&mut b, 3.0);
            let s = rd_reg(&mut b, a, 0x33, 1);
            chk(s == [0x02], HubRule::O6, &format!("MR51 at 3 C is {s:02X?}, want 02"));
        }
        HubRule::O7 => {
            chk(!b.sdr_read(a, 1).addr_ack, HubRule::O7, "I3C access accepted before SETAASA");
            b.broadcast(ccc::SETAASA, &[]);
            let r = b.sdr_read(a, 1);
            chk(r.addr_ack, HubRule::O7, "SETAASA did not switch the hub to I3C Basic mode");
            let i = rd_reg(&mut b, a, 0x12, 1);
            chk(i.first().is_some_and(|v| v & 0x20 != 0), HubRule::O7, "MR18[5] not set in I3C mode");
            b.broadcast(ccc::RSTDAA, &[]);
            chk(!b.sdr_read(a, 1).addr_ack, HubRule::O7, "RSTDAA did not return to I2C mode");
        }
        HubRule::O8 => {
            b.broadcast(ccc::SETHID, &[0x03]);
            chk(b.i2c_write(0x53, &[0x00], false).addr_ack, HubRule::O8, "no answer at the new HID address");
            chk(!b.i2c_write(0x50, &[0x00], false).addr_ack, HubRule::O8, "the old address still answers");
        }
        HubRule::O9 => {
            // 20 bytes from offset 0x0E of block 10 (0x280..): the write wraps inside the 16-byte block
            // two-byte addressing, block 10 (second address byte 5), offset 0x0E
            b.i2c_write(a, &[0x0B, 0x08], true);
            let mut w = vec![0x80 | 0x0E, 0x05];
            w.extend((0..20u8).map(|i| 0xA0 + i));
            b.i2c_write(a, &w, true);
            wait_idle(&mut b);
            let r = b.i2c_write_read(a, &[0x80, 0x05], 16).data;
            let mut want = [0u8; 16];
            let mut p = 0x0E;
            for i in 0..20u8 {
                want[p] = 0xA0 + i;
                p = (p + 1) & 15;
            }
            chk(r == want, HubRule::O9, &format!("page wrap read-back {r:02X?}, want {want:02X?}"));
            let mem = rd_all(&mut b, a);
            chk(mem[..64] == img[..64], HubRule::O9, "NVM contents changed by a read");
        }
        HubRule::O10 => {
            b.broadcast(ccc::SETAASA, &[]);
            b.sdr_write(a, &[0x0B, 0x02], false, Some(1));
            let st = rd_reg(&mut b, a, 0x34, 1);
            chk(st.first().is_some_and(|s| s & 0x01 != 0), HubRule::O10, "parity error not flagged in MR52[0]");
            let v = rd_reg(&mut b, a, 0x0B, 1);
            chk(v == [0x00], HubRule::O10, "the byte with the bad T bit was accepted");
        }
        HubRule::O11 => {
            b.i2c_write(a, &[0x80 | 0x07, 0x11], true);
            let tx = b.i2c_write(a, &[0x80 | 0x07], false);
            chk(!tx.addr_ack, HubRule::O11, "access during the write cycle was acknowledged");
            wait_idle(&mut b);
            let st = rd_reg(&mut b, a, 0x34, 1);
            chk(st.first().is_some_and(|s| s & 0x80 != 0), HubRule::O11, "MR52[7] not set");
        }
        HubRule::O12 => {
            let d = b.direct(ccc::DEVCAP, a, &[]).unwrap_or_default();
            chk(d == [0x03, 0x01], HubRule::O12, &format!("DEVCAP {d:02X?}"));
        }
    }
    out
}

fn set_temp(b: &mut SbBus, c: f64) {
    // the temperature is an input of the model (the sensed die temperature)
    b.devs[0].set_temp_c(c);
}

fn rd_all(b: &mut SbBus, a: u8) -> Vec<u8> {
    b.i2c_write(0x50, &[0x0B, 0x00], true);
    let mut v = Vec::new();
    for page in 0..8u8 {
        b.i2c_write(a, &[0x0B, page], true);
        v.extend(b.i2c_write_read(a, &[0x80], 128).data);
    }
    b.i2c_write(a, &[0x0B, 0x00], true);
    v
}

/// The whole 1024-byte NVM read back through the hub.
pub fn read_image(fault: Option<HubFault>) -> [u8; LEN] {
    let img = Spd5::reference(ModType::Rdimm).0;
    let mut b = bus(fault, Some(&img));
    let v = rd_all(&mut b, HUB_ADDR);
    v.try_into().unwrap()
}

pub fn twc() -> Ps {
    TWC_PS
}
