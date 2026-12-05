// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Replay Protected Memory Block, Normal RPMB mode of region 0 (JESD220 clause 12.4): message frames of 512 bytes (Table 12.12), request and
//! response message types (Tables 12.8, 12.9), result codes (Table 12.11), HMAC SHA-256 over bytes 228..511 of every frame of the message
//! (12.4.4.2), delivered with SECURITY PROTOCOL OUT (request) and SECURITY PROTOCOL IN (response) on the RPMB well known logical unit.
//! (The text of 12.4.4.3 names the two commands the other way round; 12.4.7.1 / 12.4.7.2 and Figures 12.3 / 12.4 are used.)
//! Not modelled: Advanced RPMB (EHS), Secure Write Protect Configuration Block, RPMB Purge, regions 1 - 3. The size of the region is
//! "defined here": 16 blocks of 256 bytes.

use crate::sha::hmac_sha256;

pub const BLOCKS: u16 = 16;
pub const FRAME: usize = 512;

pub mod req {
    pub const KEY: u16 = 0x0001;
    pub const COUNTER: u16 = 0x0002;
    pub const WRITE: u16 = 0x0003;
    pub const READ: u16 = 0x0004;
    pub const RESULT: u16 = 0x0005;
}
pub mod res {
    pub const OK: u16 = 0x0000;
    pub const GENERAL: u16 = 0x0001;
    pub const AUTH: u16 = 0x0002;
    pub const COUNTER: u16 = 0x0003;
    pub const ADDRESS: u16 = 0x0004;
    pub const NO_KEY: u16 = 0x0007;
}

pub type Frame = [u8; FRAME];

pub fn frame() -> Frame {
    [0u8; FRAME]
}
pub fn get16(f: &Frame, at: usize) -> u16 {
    u16::from_be_bytes([f[at], f[at + 1]])
}
pub fn set16(f: &mut Frame, at: usize, v: u16) {
    f[at..at + 2].copy_from_slice(&v.to_be_bytes());
}
pub fn get32(f: &Frame, at: usize) -> u32 {
    u32::from_be_bytes([f[at], f[at + 1], f[at + 2], f[at + 3]])
}
pub fn set32(f: &mut Frame, at: usize, v: u32) {
    f[at..at + 4].copy_from_slice(&v.to_be_bytes());
}
pub const OFF_MAC: usize = 196;
pub const OFF_DATA: usize = 228;
pub const OFF_NONCE: usize = 484;
pub const OFF_COUNTER: usize = 500;
pub const OFF_ADDR: usize = 504;
pub const OFF_COUNT: usize = 506;
pub const OFF_RESULT: usize = 508;
pub const OFF_TYPE: usize = 510;

/// MAC of a message: HMAC SHA-256 over bytes 228..511 of each frame in order (12.4.4.2).
pub fn mac(key: &[u8; 32], frames: &[Frame]) -> [u8; 32] {
    let mut m = Vec::new();
    for f in frames {
        m.extend_from_slice(&f[OFF_DATA..]);
    }
    hmac_sha256(key, &m)
}

/// Defects of the RPMB engine, set by the device model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Defect {
    pub mac_bad: bool,
    pub counter_stuck: bool,
    pub nonce_lost: bool,
    pub accepts_bad_mac: bool,
    pub accepts_stale_counter: bool,
    pub no_address_check: bool,
    pub key_twice: bool,
    pub read_stale: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Rpmb {
    pub key: Option<[u8; 32]>,
    pub counter: u32,
    pub data: Vec<[u8; 256]>,
    /// the response message that SECURITY PROTOCOL IN delivers
    pub resp: Vec<Frame>,
    pub d: Defect,
}

impl Rpmb {
    pub fn new() -> Rpmb {
        Rpmb { data: vec![[0u8; 256]; BLOCKS as usize], ..Rpmb::default() }
    }

    pub fn reset(&mut self) {
        // the key, the counter and the data are non volatile; a pending response is not
        self.resp.clear();
    }

    fn seal(&self, mut frames: Vec<Frame>) -> Vec<Frame> {
        let m = match self.key {
            Some(k) if !self.d.mac_bad => mac(&k, &frames),
            Some(k) => {
                let mut m = mac(&k, &frames);
                m[0] ^= 1;
                m
            }
            None => [0; 32],
        };
        if let Some(l) = frames.last_mut() {
            l[OFF_MAC..OFF_MAC + 32].copy_from_slice(&m);
        }
        frames
    }

    fn status(&self, r: u16) -> u16 {
        r
    }

    /// Process one request message (the frames a SECURITY PROTOCOL OUT command carried).
    pub fn request(&mut self, frames: &[Frame]) {
        let Some(f0) = frames.first() else { return };
        let typ = get16(f0, OFF_TYPE);
        let mut out = frame();
        match typ {
            req::RESULT => {}
            req::KEY => {
                set16(&mut out, OFF_TYPE, 0x0100);
                if self.key.is_none() || self.d.key_twice {
                    let mut k = [0u8; 32];
                    k.copy_from_slice(&f0[OFF_MAC..OFF_MAC + 32]);
                    self.key = Some(k);
                    set16(&mut out, OFF_RESULT, res::OK);
                } else {
                    set16(&mut out, OFF_RESULT, res::GENERAL);
                }
                set32(&mut out, OFF_COUNTER, self.counter);
                self.resp = vec![out];
            }
            req::COUNTER => {
                set16(&mut out, OFF_TYPE, 0x0200);
                if !self.d.nonce_lost {
                    out[OFF_NONCE..OFF_NONCE + 16].copy_from_slice(&f0[OFF_NONCE..OFF_NONCE + 16]);
                }
                set32(&mut out, OFF_COUNTER, self.counter);
                set16(&mut out, OFF_RESULT, if self.key.is_none() { res::NO_KEY } else { res::OK });
                self.resp = self.seal(vec![out]);
            }
            req::WRITE => {
                set16(&mut out, OFF_TYPE, 0x0300);
                let n = get16(f0, OFF_COUNT);
                let addr = get16(f0, OFF_ADDR);
                let mut r = res::OK;
                if let Some(key) = self.key.filter(|_| n != 0 && frames.len() == n as usize) {
                    let want = mac(&key, frames);
                    let got = &frames[frames.len() - 1][OFF_MAC..OFF_MAC + 32];
                    if want[..] != *got && !self.d.accepts_bad_mac {
                        r = res::AUTH;
                    } else if get32(f0, OFF_COUNTER) != self.counter && !self.d.accepts_stale_counter {
                        r = res::COUNTER;
                    } else if u32::from(addr) + u32::from(n) > u32::from(BLOCKS) && !self.d.no_address_check {
                        r = res::ADDRESS;
                    }
                } else if self.key.is_none() {
                    r = res::NO_KEY;
                } else {
                    r = res::GENERAL;
                }
                if r == res::OK {
                    for (i, f) in frames.iter().enumerate() {
                        let a = addr as usize + i;
                        if a < self.data.len() {
                            self.data[a].copy_from_slice(&f[OFF_DATA..OFF_DATA + 256]);
                        }
                    }
                    if !self.d.counter_stuck {
                        self.counter = self.counter.wrapping_add(1);
                    }
                }
                set32(&mut out, OFF_COUNTER, self.counter);
                set16(&mut out, OFF_RESULT, self.status(r));
                self.resp = self.seal(vec![out]);
            }
            req::READ => {
                let n = get16(f0, OFF_COUNT).max(1);
                let addr = get16(f0, OFF_ADDR);
                let ok = self.key.is_some() && u32::from(addr) + u32::from(n) <= u32::from(BLOCKS);
                let r = if self.key.is_none() { res::NO_KEY } else if ok { res::OK } else { res::ADDRESS };
                let mut v = Vec::new();
                for i in 0..n {
                    let mut f = frame();
                    set16(&mut f, OFF_TYPE, 0x0400);
                    if !self.d.nonce_lost {
                        f[OFF_NONCE..OFF_NONCE + 16].copy_from_slice(&f0[OFF_NONCE..OFF_NONCE + 16]);
                    }
                    set32(&mut f, OFF_COUNTER, self.counter);
                    set16(&mut f, OFF_ADDR, addr);
                    set16(&mut f, OFF_COUNT, n);
                    set16(&mut f, OFF_RESULT, r);
                    if ok && !self.d.read_stale {
                        f[OFF_DATA..OFF_DATA + 256].copy_from_slice(&self.data[(addr + i) as usize]);
                    }
                    v.push(f);
                }
                self.resp = self.seal(v);
            }
            _ => {
                set16(&mut out, OFF_TYPE, 0x0000);
                set16(&mut out, OFF_RESULT, 0x000b);
                self.resp = vec![out];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> [u8; 32] {
        let mut k = [0u8; 32];
        for (i, b) in k.iter_mut().enumerate() {
            *b = (i * 5 + 1) as u8;
        }
        k
    }

    fn program(r: &mut Rpmb) {
        let mut f = frame();
        set16(&mut f, OFF_TYPE, req::KEY);
        f[OFF_MAC..OFF_MAC + 32].copy_from_slice(&key());
        r.request(&[f]);
    }

    fn write(r: &mut Rpmb, addr: u16, counter: u32, fill: u8) {
        let mut f = frame();
        set16(&mut f, OFF_TYPE, req::WRITE);
        set16(&mut f, OFF_ADDR, addr);
        set16(&mut f, OFF_COUNT, 1);
        set32(&mut f, OFF_COUNTER, counter);
        f[OFF_DATA..OFF_DATA + 256].fill(fill);
        let m = mac(&key(), &[f]);
        f[OFF_MAC..OFF_MAC + 32].copy_from_slice(&m);
        r.request(&[f]);
    }

    #[test]
    fn key_counter_write_read() {
        let mut r = Rpmb::new();
        program(&mut r);
        assert_eq!(get16(&r.resp[0], OFF_RESULT), res::OK);
        write(&mut r, 3, 0, 0xa5);
        assert_eq!(get16(&r.resp[0], OFF_RESULT), res::OK);
        assert_eq!(get32(&r.resp[0], OFF_COUNTER), 1);
        assert_eq!(r.resp[0][OFF_MAC..OFF_MAC + 32], mac(&key(), &[{ let mut x = r.resp[0]; x[OFF_MAC..OFF_MAC + 32].fill(0); x }])[..]);
        write(&mut r, 3, 0, 0x11);
        assert_eq!(get16(&r.resp[0], OFF_RESULT), res::COUNTER);
        write(&mut r, 16, 1, 0x11);
        assert_eq!(get16(&r.resp[0], OFF_RESULT), res::ADDRESS);
        assert_eq!(r.data[3][0], 0xa5);
        program(&mut r);
        assert_eq!(get16(&r.resp[0], OFF_RESULT), res::GENERAL);
    }
}
