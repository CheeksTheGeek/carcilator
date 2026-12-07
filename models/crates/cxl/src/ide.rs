// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Link IDE for CXL.cachemem in 68B Flit mode (CXL 4.0 11.3): AES-256-GCM over MAC epochs of protocol flits, the 96-bit MAC in an H6 slot or an IDE.TMAC flit, Containment and
//! Skid mode, early MAC termination, key refresh with IDE.Start / IDE.Idle.
//!
//! Mapping (11.3.1): of each protocol flit the 4 header bytes (flit header and Slot 0 format fields) are the additional authenticated data A (integrity protected, not
//! encrypted), the remaining 60 bytes are the plaintext P (encrypted); of an all-data flit all 64 bytes are P; of a flit whose Slot 0 is the MAC header (H6) the 12 MAC bytes
//! are neither encrypted nor integrity protected, the other 48 bytes are P. One AES-GCM invocation covers one MAC epoch: A is the concatenation of the headers, P of the
//! plaintexts in transmit order; the tag is truncated to 96 bits. IV (11.3.4, default construction): bits 95:92 = 1000b, bits 91:64 = 0, bits 63:0 = invocation counter, 1 for
//! the first epoch after a key was established and incremented per epoch. The link CRC is computed after the encryption (`ll.rs`).
//!
//! "Defined here": the keys of a run are fixed test keys (the key exchange of 11.4, CXL_IDE_KM / SPDM, is not modelled), the model never sends a MAC header together with
//! messages in Slot 0 (the MAC flit's Slot 0 is the MAC; messages use Slots 1 to 3), the number of IDE.Idle flits before the first protocol flit of a new key (`KEY_REFRESH_IDLE`).

use crate::aesgcm::Gcm;

/// Aggregation Flit Count in Containment mode / Skid mode, 68B Flit mode (11.3.5).
pub const N_CONTAINMENT: usize = 5;
pub const N_SKID: usize = 128;
/// A MAC header must arrive within this many protocol flits after the end of its epoch (11.3.5.3: "within six protocol flits").
pub const MAC_WINDOW: usize = 6;
/// IDE.Idle flits a transmitter sends between IDE.Start and the first protocol flit of the new key (the Tx Key Refresh Time register; defined here).
pub const KEY_REFRESH_IDLE: u32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdeMode {
    Containment,
    Skid,
}

impl IdeMode {
    pub fn n(self) -> usize {
        match self {
            IdeMode::Containment => N_CONTAINMENT,
            IdeMode::Skid => N_SKID,
        }
    }
}

/// IDE control flit sub-types (Table 4-10).
pub const SUB_IDLE: u8 = 0;
pub const SUB_START: u8 = 1;
pub const SUB_TMAC: u8 = 2;

/// The IV of invocation `n` (default construction).
pub fn iv(n: u64) -> [u8; 12] {
    let mut v = [0u8; 12];
    v[0] = 0x80;
    v[4..].copy_from_slice(&n.to_be_bytes());
    v
}

/// The test keys of a run: `ide_key(dir_index, generation)`.
pub fn test_key(dir: usize, generation: u32) -> [u8; 32] {
    let mut k = [0u8; 32];
    for (i, b) in k.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(7).wrapping_add(0x30 + 17 * dir as u8 + 5 * generation as u8);
    }
    k
}

#[derive(Clone, Debug)]
struct Epoch {
    a: Vec<u8>,
    p: Vec<u8>,
    c: Vec<u8>,
    n: usize,
}

impl Epoch {
    fn new() -> Epoch {
        Epoch { a: vec![], p: vec![], c: vec![], n: 0 }
    }
}

/// The tag over the epoch: AAD = headers, text = the plaintext (encrypting it reproduces the ciphertext that was sent).
fn tag_of(key: &[u8; 32], counter: u64, a: &[u8], p: &[u8]) -> [u8; 12] {
    let mut g = Gcm::new(key, &iv(counter));
    g.aad(a);
    let mut buf = p.to_vec();
    g.crypt(&mut buf, true);
    let t = g.tag();
    t[..12].try_into().expect("12")
}

/// Which bytes of a 64-byte flit are plaintext P and which header bytes are A.
fn regions(adf: bool, mac_flit: bool) -> (std::ops::Range<usize>, Option<std::ops::Range<usize>>) {
    if adf {
        (0..64, None)
    } else if mac_flit {
        // the 12 MAC bytes (4..16) are neither encrypted nor protected
        (16..64, Some(0..4))
    } else {
        (4..64, Some(0..4))
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// transmitter
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct IdeTxFaults {
    /// Flip a bit of the MAC of the n-th epoch (0 based): CXL-ID1.
    pub bad_mac: Option<u64>,
    /// Send one IDE.TMAC flit while no epoch is under way (early termination of nothing): CXL-ID2.
    pub empty_tmac: bool,
    /// Never send the MACs from the n-th epoch on: the next epochs' flits go on (CXL-ID3).
    pub late_mac: Option<u64>,
    /// IDE.Start in the middle of an epoch (CXL-ID5).
    pub start_mid_epoch: bool,
    /// No IDE.Idle flits after IDE.Start (CXL-ID5).
    pub no_idle: bool,
}

#[derive(Clone, Debug)]
pub struct IdeTx {
    pub mode: IdeMode,
    key: [u8; 32],
    counter: u64,
    enc: Gcm,
    ep: Epoch,
    /// MACs of finished epochs waiting for a MAC header (in epoch order).
    macs: Vec<[u8; 12]>,
    n_epochs: u64,
    kgen: u32,
    dir: usize,
    pub active: bool,
    pub idle_left: u32,
    pub f: IdeTxFaults,
    pub stats_epochs: u64,
    /// (counter, flits, A bytes, P bytes) of each finished epoch (diagnostics).
    pub log: Vec<(u64, usize, usize, usize)>,
}

impl IdeTx {
    pub fn new(mode: IdeMode, dir: usize) -> IdeTx {
        let key = test_key(dir, 0);
        IdeTx { mode, key, counter: 1, enc: Gcm::new(&key, &iv(1)), ep: Epoch::new(), macs: vec![], n_epochs: 0, kgen: 0, dir, active: false, idle_left: 0, f: IdeTxFaults::default(), stats_epochs: 0, log: vec![] }
    }

    fn start_epoch(&mut self) {
        self.counter += 1;
        self.enc = Gcm::new(&self.key, &iv(self.counter));
        self.ep = Epoch::new();
    }

    /// Switch to the next key (after IDE.Start was sent): the invocation counter restarts at 1.
    pub fn new_key(&mut self) {
        self.kgen += 1;
        self.key = test_key(self.dir, self.kgen);
        self.counter = 1;
        self.enc = Gcm::new(&self.key, &iv(self.counter));
        self.ep = Epoch::new();
        self.idle_left = if self.f.no_idle { 0 } else { KEY_REFRESH_IDLE };
    }

    pub fn mid_epoch(&self) -> bool {
        self.ep.n > 0
    }

    pub fn mac_pending(&self) -> bool {
        !self.macs.is_empty()
    }

    pub fn take_mac(&mut self) -> [u8; 12] {
        self.macs.remove(0)
    }

    /// The number of protocol flits of the current epoch.
    pub fn epoch_flits(&self) -> usize {
        self.ep.n
    }

    fn finish_epoch(&mut self) {
        self.log.push((self.counter, self.ep.n, self.ep.a.len(), self.ep.p.len()));
        let mut mac = tag_of(&self.key, self.counter, &self.ep.a, &self.ep.p);
        if self.f.bad_mac == Some(self.n_epochs) {
            mac[0] ^= 1;
        }
        self.n_epochs += 1;
        self.stats_epochs += 1;
        if !self.f.late_mac.is_some_and(|n| self.n_epochs > n) {
            self.macs.push(mac);
        }
        self.start_epoch();
    }

    /// Early MAC termination (11.3.6): the MAC of the truncated epoch (fewer than N flits) for an IDE.TMAC flit.
    pub fn truncate(&mut self) -> Option<[u8; 12]> {
        // a finished epoch's MAC goes first: the MACs are consumed in epoch order
        if self.ep.n == 0 || self.ep.n >= self.mode.n() || !self.macs.is_empty() {
            return None;
        }
        if self.f.late_mac.is_some_and(|n| self.n_epochs >= n) {
            self.start_epoch();
            return None;
        }
        self.log.push((self.counter, self.ep.n, self.ep.a.len(), self.ep.p.len()));
        let mut mac = tag_of(&self.key, self.counter, &self.ep.a, &self.ep.p);
        if self.f.bad_mac == Some(self.n_epochs) {
            mac[0] ^= 1;
        }
        self.n_epochs += 1;
        self.stats_epochs += 1;
        self.start_epoch();
        Some(mac)
    }

    /// Protect a protocol flit (64 bytes, plaintext in, ciphertext out): encrypt P in place, account it in the epoch, finish the epoch when it has N flits.
    pub fn protect(&mut self, b: &mut [u8; 64], adf: bool, mac_flit: bool) {
        let (p, a) = regions(adf, mac_flit);
        if let Some(a) = a {
            self.ep.a.extend_from_slice(&b[a]);
        }
        self.ep.p.extend_from_slice(&b[p.clone()]);
        let mut part = b[p.clone()].to_vec();
        self.enc.crypt(&mut part, true);
        self.ep.c.extend_from_slice(&part);
        b[p].copy_from_slice(&part);
        self.ep.n += 1;
        if self.ep.n >= self.mode.n() {
            self.finish_epoch();
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// receiver
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdeRxState {
    Active,
    /// A MAC check failed, a MAC did not arrive in time or the stream broke (11.3.8): nothing is released any more.
    Insecure,
}

#[derive(Clone, Debug)]
pub struct IdeRx {
    pub mode: IdeMode,
    key: [u8; 32],
    counter: u64,
    dec: Gcm,
    ep: Epoch,
    /// Finished epochs whose MAC has not arrived: (counter, key, epoch, protocol flits received since).
    waiting: Vec<(u64, [u8; 32], Epoch, usize)>,
    kgen: u32,
    dir: usize,
    pub state: IdeRxState,
    pub verified_epochs: u64,
    pub failed: Option<&'static str>,
    pub log: Vec<(u64, usize, usize, usize)>,
    pub started: bool,
    /// Epoch ids: `epoch_id` is the id of the epoch the last decrypted flit belongs to; `verified_upto` the highest epoch id whose MAC passed.
    pub epoch_id: u64,
    pub verified_upto: u64,
    cur_id: u64,
    wait_ids: Vec<u64>,
}

impl IdeRx {
    pub fn new(mode: IdeMode, dir: usize) -> IdeRx {
        let key = test_key(dir, 0);
        IdeRx { mode, key, counter: 1, dec: Gcm::new(&key, &iv(1)), ep: Epoch::new(), waiting: vec![], kgen: 0, dir, state: IdeRxState::Active, verified_epochs: 0, failed: None, log: vec![], started: false, epoch_id: 0, verified_upto: 0, cur_id: 1, wait_ids: vec![] }
    }

    fn fail(&mut self, why: &'static str) {
        if self.state == IdeRxState::Active {
            self.state = IdeRxState::Insecure;
            self.failed = Some(why);
        }
    }

    fn close_epoch(&mut self) {
        let e = std::mem::replace(&mut self.ep, Epoch::new());
        self.waiting.push((self.counter, self.key, e, 0));
        self.wait_ids.push(self.cur_id);
        self.counter += 1;
        self.cur_id += 1;
        self.dec = Gcm::new(&self.key, &iv(self.counter));
    }

    /// Decrypt a protocol flit (ciphertext in, plaintext out). The flit belongs to epoch `self.epoch_id`.
    pub fn unprotect(&mut self, b: &mut [u8; 64], adf: bool, mac_flit: bool) {
        for w in self.waiting.iter_mut() {
            w.3 += 1;
        }
        if self.waiting.iter().any(|w| w.3 > MAC_WINDOW) {
            self.fail("MAC header not received within six protocol flits");
        }
        let (p, a) = regions(adf, mac_flit);
        if let Some(a) = a {
            self.ep.a.extend_from_slice(&b[a]);
        }
        let mut part = b[p.clone()].to_vec();
        self.ep.c.extend_from_slice(&part);
        self.dec.crypt(&mut part, false);
        self.ep.p.extend_from_slice(&part);
        b[p].copy_from_slice(&part);
        self.epoch_id = self.cur_id;
        self.ep.n += 1;
        if self.ep.n >= self.mode.n() {
            self.close_epoch();
        }
    }

    /// A MAC header (H6 slot) or IDE.TMAC arrived. `truncated`: it completes the current partial epoch.
    pub fn on_mac(&mut self, mac: &[u8; 12], truncated: bool) {
        if truncated {
            if self.ep.n == 0 || self.ep.n >= self.mode.n() {
                self.fail("IDE.TMAC without a partial epoch");
                return;
            }
            self.close_epoch();
        }
        if self.waiting.is_empty() {
            self.fail("MAC without a finished epoch");
            if self.ep.n == 0 {
                return;
            }
            // the transmitter ended its epoch early without IDE.TMAC: follow it
            self.close_epoch();
        }
        let (ctr, key, e, _) = self.waiting.remove(0);
        self.log.push((ctr, e.n, e.a.len(), e.p.len()));
        let id = self.wait_ids.remove(0);
        let want = tag_of(&key, ctr, &e.a, &e.p);
        if &want == mac {
            self.verified_epochs += 1;
            self.verified_upto = id;
        } else {
            self.fail("MAC mismatch");
        }
    }

    /// IDE.Start: the next protocol flits use the next key. Dropped (and an error) in the middle of an epoch.
    pub fn on_start(&mut self) {
        if !self.started {
            // the first IDE.Start begins encryption with the key established for the stream
            self.started = true;
            return;
        }
        if self.ep.n > 0 {
            self.fail("IDE.Start in the middle of a MAC epoch");
            return;
        }
        self.kgen += 1;
        self.key = test_key(self.dir, self.kgen);
        self.counter = 1;
        self.dec = Gcm::new(&self.key, &iv(1));
    }

    /// The checker's mirror follows the transmitter whatever it does: IDE.Start switches the key even in the middle of an epoch (the epoch under way is dropped).
    pub fn on_start_tracking(&mut self) {
        if !self.started {
            self.started = true;
            return;
        }
        if self.ep.n > 0 {
            self.fail("IDE.Start in the middle of a MAC epoch");
            self.ep = Epoch::new();
        }
        self.kgen += 1;
        self.key = test_key(self.dir, self.kgen);
        self.counter = 1;
        self.dec = Gcm::new(&self.key, &iv(1));
    }

    /// The ciphertext bytes of the epoch under way (checker use).
    pub fn epoch_flits(&self) -> usize {
        self.ep.n
    }
}
