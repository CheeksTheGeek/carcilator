// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! RPMB engine, round 2: Secure Write Protect Configuration Block (JESD220 12.4.3.1, 12.4.7.3.5, 12.4.7.3.6), RPMB Purge (12.4.2.4, 12.4.7.3.7,
//! 12.4.7.3.8, Tables 12.5 / 12.6) and every request of Advanced RPMB mode (12.4.5, 12.4.7.4). Both modes run through [`Rpmb::run`]; the old
//! Normal mode path in `rpmb.rs` handles request types 0001h - 0005h of Normal mode.

use crate::rpmb::*;

impl Rpmb {
    /// Declare the logical units (capacity in blocks, 0 for a unit that is not enabled).
    pub fn set_lus(&mut self, caps: Vec<u64>) {
        self.swp = vec![Vec::new(); caps.len()];
        self.caps = caps;
    }

    fn settle(&mut self) {
        if self.purge_end.is_some_and(|e| e <= self.now) {
            self.purge_end = None;
            self.purge_report = Some(2);
        }
    }

    /// True while an RPMB Purge is in progress: authenticated reads and writes are rejected with 000Ch then (Table 12.11).
    pub fn purging(&mut self) -> bool {
        self.settle();
        self.purge_end.is_some() && !self.d.purge_auth_allowed
    }

    /// Whether a write of blocks `lba .. lba + n` of logical unit `lu` is inhibited by a Secure Write Protect area with WPF = 1 (12.4.3.1 e).
    pub fn write_protected(&self, lu: usize, lba: u64, n: u64) -> bool {
        if self.d.swp_not_enforced {
            return false;
        }
        let cap = self.caps.get(lu).copied().unwrap_or(0);
        self.swp.get(lu).is_some_and(|v| {
            v.iter().any(|e| {
                let (a, b) = e.range(cap);
                e.wpf && lba < b && a < lba + n
            })
        })
    }

    /// Power cycle or hardware reset: P-type entries lose WPF, NV-AWP entries gain it (Table 12.4).
    pub fn power_reset(&mut self) {
        let keep_p = self.d.swp_ptype_kept;
        for e in self.swp.iter_mut().flatten() {
            if e.wpt == wpt::P && !keep_p {
                e.wpf = false;
            }
            if e.wpt == wpt::NV_AWP {
                e.wpf = true;
            }
        }
    }

    /// Validate the Secure Write Protect Configuration Block of a write request (12.4.7.3.5): None = invalid parameter (0009h).
    fn swp_params(&self, d: &[u8]) -> Option<(usize, Vec<SwpEntry>)> {
        let (lun, len) = (d[0] as usize, d[1] as usize);
        let cap = self.caps.get(lun).copied().filter(|&c| c > 0)?;
        if ![0, 16, 32, 48, 64].contains(&len) {
            return None;
        }
        let ents: Vec<SwpEntry> = (0..len / 16).map(|i| SwpEntry::from_bytes(&d[16 + 16 * i..32 + 16 * i])).collect();
        if ents.iter().any(|e| e.wpt == 3 || e.lba >= cap || e.lba + u64::from(e.n) > cap) {
            return None;
        }
        for i in 0..ents.len() {
            for j in i + 1..ents.len() {
                let ((a0, a1), (b0, b1)) = (ents[i].range(cap), ents[j].range(cap));
                if a0 < b1 && b0 < a1 {
                    return None;
                }
            }
        }
        let others: usize = self.swp.iter().enumerate().filter(|(i, _)| *i != lun).map(|(_, v)| v.len()).sum();
        (others + ents.len() <= SWP_MAX_AREAS).then_some((lun, ents))
    }

    fn bump(&mut self) {
        if !self.d.counter_stuck {
            self.counter = self.counter.wrapping_add(1);
        }
    }

    /// Execute one request message of either mode (`mac_ok`: the MAC of the request matched). Normal mode routes request types 0006h - 0009h
    /// here, Advanced mode all of them. The returned message is not sealed.
    pub fn run(&mut self, adv: bool, r: &Msg, mac_ok: bool) -> Msg {
        let (bs, nblk) = if adv { (ADV_BLOCK, ADV_BLOCKS) } else { (256, BLOCKS) };
        let mut o = Msg::new(r.typ << 8);
        if !self.d.nonce_lost && r.typ != req::KEY {
            o.nonce = r.nonce;
        }
        let key = self.key.is_some();
        let purging = self.purging();
        o.result = match r.typ {
            req::KEY => {
                if !key || self.d.key_twice {
                    self.key = Some(r.mac);
                    res::OK
                } else {
                    res::GENERAL
                }
            }
            req::COUNTER => {
                if key { res::OK } else { res::NO_KEY }
            }
            req::WRITE if adv => {
                let (addr, n) = (u32::from(r.addr), u32::from(r.count));
                o.addr = r.addr;
                o.count = r.count;
                if !key {
                    res::NO_KEY
                } else if purging {
                    res::PURGING
                } else if (addr >= u32::from(nblk) || addr + n > u32::from(nblk)) && !self.d.no_address_check {
                    res::ADDRESS
                } else if n == 0 || n > u32::from(ADV_RW) || r.data.len() != n as usize * ADV_BLOCK {
                    res::GENERAL
                } else if !mac_ok && !self.d.accepts_bad_mac {
                    res::AUTH
                } else if r.counter != self.counter && !self.d.accepts_stale_counter {
                    res::COUNTER
                } else {
                    let at = addr as usize * ADV_BLOCK;
                    if at + r.data.len() <= self.adv_data.len() {
                        self.adv_data[at..at + r.data.len()].copy_from_slice(&r.data);
                    }
                    self.bump();
                    res::OK
                }
            }
            req::READ if adv => {
                let (addr, n) = (u32::from(r.addr), u32::from(r.count).max(1));
                o.addr = r.addr;
                o.count = r.count;
                o.data = vec![0u8; n.min(u32::from(ADV_RW)) as usize * ADV_BLOCK];
                if !key {
                    res::NO_KEY
                } else if purging {
                    res::PURGING
                } else if addr + n > u32::from(nblk) && !self.d.no_address_check {
                    res::ADDRESS
                } else if n > u32::from(ADV_RW) {
                    res::GENERAL
                } else {
                    let at = addr as usize * ADV_BLOCK;
                    let len = o.data.len();
                    if !self.d.read_stale && at + len <= self.adv_data.len() {
                        o.data.copy_from_slice(&self.adv_data[at..at + len]);
                    }
                    res::OK
                }
            }
            req::SWP_WRITE => {
                o.count = 1;
                if !key {
                    res::NO_KEY
                } else if !mac_ok && !self.d.accepts_bad_mac {
                    res::AUTH
                } else if r.counter != self.counter && !self.d.accepts_stale_counter {
                    res::COUNTER
                } else if r.data.len() < 80 {
                    res::GENERAL
                } else {
                    let mut parsed = self.swp_params(&r.data);
                    if parsed.is_none() && self.d.swp_accepts_invalid {
                        // defect: the parameters are not validated (the entries are taken as they stand)
                        let lun = (r.data[0] as usize).min(self.caps.len().saturating_sub(1));
                        parsed = Some((lun, (0..(r.data[1] as usize / 16).min(4)).map(|i| SwpEntry::from_bytes(&r.data[16 + 16 * i..32 + 16 * i])).collect()));
                    }
                    match parsed {
                        None => res::SWP_PARAM,
                        Some((lun, ents)) => {
                            if let Some(slot) = self.swp.get_mut(lun) {
                                *slot = ents;
                            }
                            self.bump();
                            res::OK
                        }
                    }
                }
            }
            req::SWP_READ => {
                o.count = 1;
                let lun = if adv { r.addr as usize } else { r.data.first().copied().unwrap_or(0) as usize };
                o.data = vec![0u8; bs];
                if !key {
                    res::NO_KEY
                } else if self.caps.get(lun).copied().unwrap_or(0) == 0 {
                    res::SWP_PARAM
                } else {
                    let ents: &[SwpEntry] = if self.d.swp_read_wrong { &[] } else { &self.swp[lun] };
                    o.data = swp_block(lun as u8, ents, bs);
                    res::OK
                }
            }
            req::PURGE => {
                if !key {
                    res::NO_KEY
                } else if !mac_ok && !self.d.accepts_bad_mac {
                    res::AUTH
                } else if r.counter != self.counter && !self.d.accepts_stale_counter {
                    res::COUNTER
                } else {
                    self.bump();
                    if self.d.purge_instant {
                        self.purge_report = Some(2);
                    } else {
                        self.purge_end = Some(self.now + PURGE_PS);
                    }
                    res::OK
                }
            }
            req::PURGE_STATUS => {
                o.data = vec![0u8; bs];
                if !key {
                    res::NO_KEY
                } else {
                    self.settle();
                    // Tables 12.5 / 12.6: STATUS in byte 0, bRPMBLifeTimeEst in byte 1; a finished purge is reported once, then 00h
                    o.data[0] = if self.purge_end.is_some() { 1 } else { self.purge_report.take().unwrap_or(0) as u8 };
                    o.data[1] = 1;
                    res::OK
                }
            }
            _ => {
                o.typ = 0;
                res::UNSUPPORTED
            }
        };
        o.counter = self.counter;
        o
    }

    /// An Advanced RPMB request (meta information and MAC / key of the EHS, data of the DATA OUT UPIUs); the sealed response message.
    pub fn adv_request(&mut self, r: &Msg) -> Msg {
        let mac_ok = self.key.is_some_and(|k| adv_mac(&k, &r.data, &r.meta()) == r.mac);
        let mut o = self.run(true, r, mac_ok);
        if let Some(k) = self.key.filter(|_| r.typ != req::KEY) {
            o.mac = adv_mac(&k, &o.data, &o.meta());
            if self.d.mac_bad {
                o.mac[0] ^= 1;
            }
        }
        o
    }

    /// A Normal mode request of type 0006h - 0009h (one frame): the response frame, sealed.
    pub fn normal_ext(&mut self, frames: &[Frame]) -> Vec<Frame> {
        let f0 = &frames[0];
        let mut r = Msg::new(get16(f0, OFF_TYPE));
        r.nonce.copy_from_slice(&f0[OFF_NONCE..OFF_NONCE + 16]);
        r.counter = get32(f0, OFF_COUNTER);
        r.addr = get16(f0, OFF_ADDR);
        r.count = get16(f0, OFF_COUNT);
        r.data = f0[OFF_DATA..OFF_DATA + 256].to_vec();
        let mac_ok = frames.len() == 1 && self.key.is_some_and(|k| mac(&k, frames)[..] == f0[OFF_MAC..OFF_MAC + 32]);
        let o = if frames.len() == 1 {
            self.run(false, &r, mac_ok)
        } else {
            let mut o = Msg::new(r.typ << 8);
            o.result = res::GENERAL;
            o.counter = self.counter;
            o
        };
        let mut f = frame();
        set16(&mut f, OFF_TYPE, o.typ);
        f[OFF_NONCE..OFF_NONCE + 16].copy_from_slice(&o.nonce);
        set32(&mut f, OFF_COUNTER, o.counter);
        set16(&mut f, OFF_ADDR, o.addr);
        set16(&mut f, OFF_COUNT, o.count);
        set16(&mut f, OFF_RESULT, o.result);
        if o.data.len() == 256 {
            f[OFF_DATA..OFF_DATA + 256].copy_from_slice(&o.data);
        }
        self.seal(vec![f])
    }
}
