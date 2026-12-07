// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Replay Protected Memory Block, Normal RPMB mode of region 0 (JESD220 clause 12.4): message frames of 512 bytes (Table 12.12), request and
//! response message types (Tables 12.8, 12.9), result codes (Table 12.11), HMAC SHA-256 over bytes 228..511 of every frame of the message
//! (12.4.4.2), delivered with SECURITY PROTOCOL OUT (request) and SECURITY PROTOCOL IN (response) on the RPMB well known logical unit.
//! (The text of 12.4.4.3 names the two commands the other way round; 12.4.7.1 / 12.4.7.2 and Figures 12.3 / 12.4 are used.)
//! Round 2 adds the Secure Write Protect Configuration Block (12.4.3.1, Tables 12.1 - 12.4, request types 0006h / 0007h), RPMB Purge (Tables
//! 12.5 / 12.6, request types 0008h / 0009h) and Advanced RPMB (12.4.5: meta information and MAC / key in the EHS of the COMMAND and RESPONSE
//! UPIU, data in DATA OUT / DATA IN, MAC over data + meta bytes 0..27 + four zero bytes, 12.4.3.3). Not modelled: regions 1 - 3, the expired
//! write counter. Defined here: the region is 16 blocks of 256 bytes (Normal) or 8 blocks of 4 KB (Advanced), bRPMB_ReadWriteSize is 2 in
//! Advanced mode, bNumSecureWPArea is 4, the purge takes `PURGE_PS`, bRPMBLifeTimeEst is 01h.

use crate::sha::hmac_sha256;

pub const BLOCKS: u16 = 16;
pub const FRAME: usize = 512;

pub mod req {
    pub const KEY: u16 = 0x0001;
    pub const COUNTER: u16 = 0x0002;
    pub const WRITE: u16 = 0x0003;
    pub const READ: u16 = 0x0004;
    pub const RESULT: u16 = 0x0005;
    pub const SWP_WRITE: u16 = 0x0006;
    pub const SWP_READ: u16 = 0x0007;
    pub const PURGE: u16 = 0x0008;
    pub const PURGE_STATUS: u16 = 0x0009;
}
pub mod res {
    pub const OK: u16 = 0x0000;
    pub const GENERAL: u16 = 0x0001;
    pub const AUTH: u16 = 0x0002;
    pub const COUNTER: u16 = 0x0003;
    pub const ADDRESS: u16 = 0x0004;
    pub const NO_KEY: u16 = 0x0007;
    pub const SWP_PARAM: u16 = 0x0009;
    pub const UNSUPPORTED: u16 = 0x000b;
    pub const PURGING: u16 = 0x000c;
}

/// Advanced RPMB: block of 4 KB, region of 8 blocks, bRPMB_ReadWriteSize (defined here).
pub const ADV_BLOCK: usize = 4096;
pub const ADV_BLOCKS: u16 = 8;
pub const ADV_RW: u16 = 2;
/// The purge takes this long (defined here), the Secure Write Protect areas the device supports (bNumSecureWPArea, defined here).
pub const PURGE_PS: u64 = 2_000_000_000;
pub const SWP_MAX_AREAS: usize = 4;

/// Write Protect Type (Table 12.4)
pub mod wpt {
    pub const NV: u8 = 0;
    pub const P: u8 = 1;
    pub const NV_AWP: u8 = 2;
}

/// One Secure Write Protect Entry (Table 12.3): byte 0 bit 0 WPF, bits 2:1 WPT; bytes 4..11 LBA; bytes 12..15 number of blocks (0 = the whole unit).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct SwpEntry {
    pub wpt: u8,
    pub wpf: bool,
    pub lba: u64,
    pub n: u32,
}

impl SwpEntry {
    pub fn to_bytes(self) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[0] = u8::from(self.wpf) | self.wpt << 1;
        b[4..12].copy_from_slice(&self.lba.to_be_bytes());
        b[12..16].copy_from_slice(&self.n.to_be_bytes());
        b
    }
    pub fn from_bytes(b: &[u8]) -> SwpEntry {
        SwpEntry { wpf: b[0] & 1 != 0, wpt: b[0] >> 1 & 3, lba: u64::from_be_bytes(b[4..12].try_into().unwrap()), n: u32::from_be_bytes(b[12..16].try_into().unwrap()) }
    }
    pub fn range(self, cap: u64) -> (u64, u64) {
        if self.n == 0 { (0, cap) } else { (self.lba, self.lba + u64::from(self.n)) }
    }
}

/// A Secure Write Protect Configuration Block (Tables 12.1 / 12.2) of `size` bytes for logical unit `lun`.
pub fn swp_block(lun: u8, entries: &[SwpEntry], size: usize) -> Vec<u8> {
    let mut b = vec![0u8; size];
    b[0] = lun;
    b[1] = (entries.len() * 16) as u8;
    for (i, e) in entries.iter().enumerate() {
        b[16 + 16 * i..32 + 16 * i].copy_from_slice(&e.to_bytes());
    }
    b
}

/// An RPMB message independent of its mode (Table 12.7): Normal frames and the Advanced meta information both map onto it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Msg {
    pub typ: u16,
    pub nonce: [u8; 16],
    pub counter: u32,
    pub addr: u16,
    pub count: u16,
    pub result: u16,
    pub mac: [u8; 32],
    pub data: Vec<u8>,
}

impl Msg {
    pub fn new(typ: u16) -> Msg {
        Msg { typ, nonce: [0; 16], counter: 0, addr: 0, count: 0, result: 0, mac: [0; 32], data: Vec::new() }
    }
    /// Advanced RPMB Meta Information, Table 12.13 (28 bytes).
    pub fn meta(&self) -> [u8; 28] {
        let mut m = [0u8; 28];
        m[0..2].copy_from_slice(&self.typ.to_be_bytes());
        m[2..18].copy_from_slice(&self.nonce);
        m[18..22].copy_from_slice(&self.counter.to_be_bytes());
        m[22..24].copy_from_slice(&self.addr.to_be_bytes());
        m[24..26].copy_from_slice(&self.count.to_be_bytes());
        m[26..28].copy_from_slice(&self.result.to_be_bytes());
        m
    }
    pub fn from_meta(m: &[u8], mac: &[u8], data: Vec<u8>) -> Msg {
        Msg {
            typ: u16::from_be_bytes([m[0], m[1]]),
            nonce: m[2..18].try_into().unwrap(),
            counter: u32::from_be_bytes(m[18..22].try_into().unwrap()),
            addr: u16::from_be_bytes([m[22], m[23]]),
            count: u16::from_be_bytes([m[24], m[25]]),
            result: u16::from_be_bytes([m[26], m[27]]),
            mac: mac.try_into().unwrap(),
            data,
        }
    }
}

/// The EHS of an Advanced RPMB COMMAND / RESPONSE UPIU (Figure 12.2): bLength 02h, bEHSType 01h, wEHSSubType 0, then the 28 byte meta
/// information and the 32 byte MAC / key (64 bytes, Total EHS Length 2).
pub fn adv_ehs(m: &Msg) -> Vec<u8> {
    let mut e = vec![0u8; 64];
    e[0] = 2;
    e[1] = 1;
    e[4..32].copy_from_slice(&m.meta());
    e[32..64].copy_from_slice(&m.mac);
    e
}

/// Parse the EHS of an Advanced RPMB UPIU; None when it is not one (bLength 02h, bEHSType 01h, 64 bytes).
pub fn adv_from_ehs(e: &[u8], data: Vec<u8>) -> Option<Msg> {
    (e.len() == 64 && e[0] == 2 && e[1] == 1).then(|| Msg::from_meta(&e[4..32], &e[32..64], data))
}

/// MAC of an Advanced RPMB message: the data of the DATA IN / DATA OUT UPIUs, meta information bytes 0..27, four 00h bytes (12.4.3.3).
pub fn adv_mac(key: &[u8; 32], data: &[u8], meta: &[u8; 28]) -> [u8; 32] {
    let mut m = data.to_vec();
    m.extend_from_slice(meta);
    m.extend_from_slice(&[0; 4]);
    hmac_sha256(key, &m)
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
    pub swp_accepts_invalid: bool,
    pub swp_read_wrong: bool,
    pub swp_not_enforced: bool,
    pub swp_ptype_kept: bool,
    pub purge_instant: bool,
    pub purge_auth_allowed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Rpmb {
    pub key: Option<[u8; 32]>,
    pub counter: u32,
    pub data: Vec<[u8; 256]>,
    /// the response message that SECURITY PROTOCOL IN delivers
    pub resp: Vec<Frame>,
    pub d: Defect,
    /// Advanced RPMB data area (`ADV_BLOCKS` blocks of 4 KB)
    pub adv_data: Vec<u8>,
    /// capacity in blocks of every logical unit (0 = not enabled), and the Secure Write Protect entries of each (see `rpmb_adv.rs`)
    pub caps: Vec<u64>,
    pub swp: Vec<Vec<SwpEntry>>,
    /// the device time of the request being processed (set by the device)
    pub now: u64,
    pub(crate) purge_end: Option<u64>,
    pub(crate) purge_report: Option<u16>,
}

impl Rpmb {
    pub fn new() -> Rpmb {
        Rpmb { data: vec![[0u8; 256]; BLOCKS as usize], adv_data: vec![0u8; ADV_BLOCK * ADV_BLOCKS as usize], ..Rpmb::default() }
    }

    pub fn reset(&mut self) {
        // the key, the counter and the data are non volatile; a pending response is not
        self.resp.clear();
    }

    pub(crate) fn seal(&self, mut frames: Vec<Frame>) -> Vec<Frame> {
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
                if self.key.is_some() && self.purging() {
                    r = res::PURGING;
                } else if let Some(key) = self.key.filter(|_| n != 0 && frames.len() == n as usize) {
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
                let purging = self.purging();
                let ok = self.key.is_some() && !purging && u32::from(addr) + u32::from(n) <= u32::from(BLOCKS);
                let r = if self.key.is_none() { res::NO_KEY } else if purging { res::PURGING } else if ok { res::OK } else { res::ADDRESS };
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
            req::SWP_WRITE | req::SWP_READ | req::PURGE | req::PURGE_STATUS => self.resp = self.normal_ext(frames),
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
