// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! 8b/10b MST at the time slot level (DP2 2.6, 2.14): the 64-slot multi-stream transport packet (MTP), the VC payload ID table and its ACT trigger, the PBN to time slot
//! arithmetic and the sideband message framing with its two CRCs. A time slot is one link symbol cycle (one symbol per lane); the model works on the logical slot content
//! (symbols before data scrambling, control index Cx before index scrambling: DP2 2.6.9.2, defined here as the model boundary).

use crate::mutation::limu;
use crate::rules::Rule;

pub const SR_INTERVAL_MTPS: u64 = 1024;
pub const ACT_SEQ: [u8; 4] = [0, 1, 1, 0];

/// The content of one time slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// The SR control link symbol (K28.5) in an MTPH.
    Sr,
    /// Data symbol (payload data byte before scrambling, or the non-SR MTPH symbol 00h).
    Data(u8),
    /// An indexed control link symbol Cx (x = 0..7) in a VC payload time slot or one symbol of the ACT sequence in an MTPH.
    Idx(u8),
}

/// Is MTPH position `p` (MTPs after the SR, 0..1023) in an ACT keep-out (DP2 2.6.5)?
pub fn keepout(p: u64) -> bool {
    p == 0 || (1..=limu("T_keep_after", 34)).contains(&p) || (SR_INTERVAL_MTPS - limu("T_keep_before_far", 36)..=SR_INTERVAL_MTPS - limu("T_keep_before_near", 5)).contains(&p)
}

/// May an ACT sequence start at MTPH position `p`?
pub fn act_start_ok(p: u64) -> bool {
    (0..4).all(|i| !keepout((p + i) % limu("T_sr_mtps", SR_INTERVAL_MTPS)))
}

/// The payload byte of VC `id` at its `k`-th payload slot of MTP number `n` (counted from the start of the stream) in the E2E source (`rtl/dp_ref/dp_src.sv`, defined here).
pub fn stream_byte(id: u8, k: usize, n: u64) -> u8 {
    ((u16::from(id) << 6) as u8) ^ (k as u8) ^ (n as u8)
}

/// The 8b/10b symbol of a time slot at the E2E interface: SR is K28.5, `Cx` the K code of Table 2-143 order (K23.7, K27.7, K28.0, K28.2, K28.3, K28.6, K29.7, K30.7), data as is.
pub fn slot_sym(s: Slot) -> (u8, bool) {
    const K: [u8; 8] = [0xf7, 0xfb, 0x1c, 0x5c, 0x7c, 0xdc, 0xfd, 0xfe];
    match s {
        Slot::Sr => (0xbc, true),
        Slot::Data(d) => (d, false),
        Slot::Idx(x) => (K[(x & 7) as usize], true),
    }
}

/// The inverse of `slot_sym`.
pub fn sym_slot(d: u8, k: bool) -> Slot {
    const KK: [u8; 8] = [0xf7, 0xfb, 0x1c, 0x5c, 0x7c, 0xdc, 0xfd, 0xfe];
    if !k {
        Slot::Data(d)
    } else if d == 0xbc {
        Slot::Sr
    } else {
        Slot::Idx(KK.iter().position(|&x| x == d).unwrap_or(7) as u8)
    }
}

/// Time slots needed by a VC payload (DP2 2.6.4): one PBN = 54/64 MBps, one slot = link bandwidth / 64, link bandwidth = lanes x rate x 0.8 / 8.
/// `rate_mbps` is the lane rate in Mbit/s (1620, 2700, 5400, 8100).
pub fn pbn_slots(pbn: u32, rate_mbps: u32, lanes: u32) -> u32 {
    let link_mbyte_s = u64::from(rate_mbps) * u64::from(lanes) / 10; // x 0.8 / 8
    // pbn per slot = link_mbyte_s / 64 / (54 / 64) = link_mbyte_s / 54
    (u64::from(pbn) * 54).div_ceil(link_mbyte_s) as u32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MstFault {
    #[default]
    None,
    /// A non-zero data symbol in a non-SR MTPH (T1).
    DataInMtph,
    /// The second SR comes after 1000 MTPs (T2).
    SrEarly,
    /// The ACT sequence is C0 C1 C0 C0 (T3).
    ActBadSeq,
    /// The ACT is placed at MTPH position 10 (T4).
    ActInKeepout,
    /// The ACT is sent although the table was never programmed (T5).
    ActNoUpdate,
    /// The staged table is applied before the ACT (T5).
    EarlyApply,
    /// A gap between two payloads (T6).
    Gap,
    /// An unallocated slot carries a non-zero symbol (T7).
    Unalloc,
    /// One byte of the third copy of the fixed-location ECF differs (T12).
    EcfCopy,
    /// The fixed-location ECF is left out of the second Link Frame (T12).
    EcfMissing,
    /// A complete ECF at MTPH position 100 that no ACT follows (T12).
    EcfLoose,
}

/// MTPH positions of the fixed ECF: 32 MTPHs starting 36 before the SR (DP2 2.6.11.1).
pub const ECF_FIXED: u64 = SR_INTERVAL_MTPS - 36;
/// MTPHs of four consecutive ECFs.
pub const ECF_LEN: u64 = 32;

/// VC payload ID table entries: (id, start slot 1..63, count).
pub type Alloc = (u8, u8, u8);

pub fn table_of(a: &[Alloc]) -> [u8; 64] {
    let mut t = [0u8; 64];
    for &(id, s, n) in a {
        for k in s..s.saturating_add(n) {
            if (1..64).contains(&k) {
                t[k as usize] = id;
            }
        }
    }
    t
}

/// The DPTX side: generates MTPs.
pub struct MstEnc {
    pub fault: MstFault,
    /// MTPs between two SRs (1024, DP2 2.6.2; a test hook).
    pub sr_interval: u64,
    /// MTPs since the last SR (the MTPH position).
    pub pos: u64,
    pub active: [u8; 64],
    pub staged: [u8; 64],
    /// The triplets as written to the VC payload ID table.
    pub programmed: Vec<Alloc>,
    act_left: u8,
    act_want: bool,
    sr_sent: bool,
    n: u64,
    /// The 64-bit Encryption Control Field word (DP2 2.6.11.1); when set, four consecutive ECFs are sent in the fixed location of every Link Frame.
    pub ecf: Option<u64>,
    /// Send the ECFs immediately in front of every ACT as well (the ACT then starts 32 MTPHs after the ECFs began).
    pub ecf_before_act: bool,
    ecf_run: u64,
    ecf_act_next: bool,
    frames: u64,
}

impl Default for MstEnc {
    fn default() -> Self {
        Self::new()
    }
}

impl MstEnc {
    pub fn new() -> MstEnc {
        MstEnc { fault: MstFault::None, sr_interval: SR_INTERVAL_MTPS, pos: 0, active: [0; 64], staged: [0; 64], programmed: vec![], act_left: 0, act_want: false, sr_sent: false, n: 0, ecf: None, ecf_before_act: false, ecf_run: 0, ecf_act_next: false, frames: 0 }
    }

    /// Program the staged table (what the DPTX writes to DPCD 001C0h..001C2h).
    pub fn stage(&mut self, a: &[Alloc]) {
        let mut a = a.to_vec();
        if self.fault == MstFault::Gap && a.len() >= 2 {
            a[1].1 += 1;
        }
        self.staged = table_of(&a);
        self.programmed = a;
        if self.fault == MstFault::EarlyApply {
            self.active = self.staged;
        }
    }

    /// The next ECF data symbol: byte `k mod 8` of the word (ECF0 = Data[7:0], DP2 2.6.11.1), `k` the index in the 32 MTPHs.
    fn ecf_byte(&self) -> u8 {
        let k = (ECF_LEN - self.ecf_run) as usize;
        let mut b = self.ecf.unwrap_or(0).to_le_bytes()[k % 8];
        if self.fault == MstFault::EcfCopy && k == 20 {
            b ^= 0x10;
        }
        b
    }

    /// Ask for an ACT at the next legal MTPH position.
    pub fn request_act(&mut self) {
        self.act_want = true;
    }

    pub fn act_pending(&self) -> bool {
        self.act_want || self.act_left > 0
    }

    /// The next MTP. `data(id, k)` gives the payload symbol of VC `id` (k-th payload slot of that VC in this MTP).
    pub fn next_mtp(&mut self, data: &mut dyn FnMut(u8, usize) -> Slot) -> [Slot; 64] {
        let mut m = [Slot::Data(0); 64];
        // MTPH
        let sr_at = if self.fault == MstFault::SrEarly { 1000 } else { self.sr_interval };
        let at_sr = !self.sr_sent || self.pos >= sr_at;
        if at_sr {
            self.pos = 0;
            self.sr_sent = true;
            self.frames += 1;
            self.ecf_run = 0;
            self.ecf_act_next = false;
            m[0] = Slot::Sr;
        } else if self.act_left > 0 {
            let i = 4 - self.act_left as usize;
            m[0] = Slot::Idx(if self.fault == MstFault::ActBadSeq && i == 2 { 0 } else { ACT_SEQ[i] });
            self.act_left -= 1;
            if self.act_left == 0 && !matches!(self.fault, MstFault::EarlyApply | MstFault::ActBadSeq) {
                self.active = self.staged;
            }
        } else if self.ecf_run > 0 {
            m[0] = Slot::Data(self.ecf_byte());
            self.ecf_run -= 1;
            if self.ecf_run == 0 && self.ecf_act_next {
                // the ACT follows the ECFs immediately
                self.ecf_act_next = false;
                self.act_left = 4;
            }
        } else if self.act_want {
            let ok = if self.fault == MstFault::ActInKeepout { self.pos == 10 } else { act_start_ok(self.pos) };
            if self.ecf_before_act && self.ecf.is_some() {
                // ECFs first, the ACT 32 MTPHs later; the ECFs stay out of the SR / LVP / ACT-reserved region (MTPH positions 3 .. 987)
                if self.pos >= 3 && act_start_ok(self.pos + ECF_LEN) {
                    self.act_want = false;
                    self.ecf_act_next = true;
                    self.ecf_run = ECF_LEN;
                    m[0] = Slot::Data(self.ecf_byte());
                    self.ecf_run -= 1;
                }
            } else if ok && (self.fault != MstFault::ActNoUpdate || self.pos > 40) {
                self.act_want = false;
                self.act_left = 3;
                m[0] = Slot::Idx(ACT_SEQ[0]);
            }
        } else if self.ecf.is_some() && ((self.pos == ECF_FIXED && !(self.fault == MstFault::EcfMissing && self.frames >= 2)) || (self.fault == MstFault::EcfLoose && self.pos == 100)) {
            // the fixed location, or (EcfLoose) a complete ECF that no ACT follows
            self.ecf_run = ECF_LEN;
            m[0] = Slot::Data(self.ecf_byte());
            self.ecf_run -= 1;
        } else if self.fault == MstFault::DataInMtph && self.pos == 77 {
            m[0] = Slot::Data(0x5a);
        }
        // payload
        let mut k = [0usize; 256];
        for (s, slot) in m.iter_mut().enumerate().skip(1) {
            let id = self.active[s];
            if id == 0 {
                *slot = if self.fault == MstFault::Unalloc && self.n == 9 && s == 63 { Slot::Data(0x11) } else { Slot::Data(0) };
            } else {
                *slot = data(id, k[id as usize]);
                k[id as usize] += 1;
            }
        }
        self.pos += 1;
        self.n += 1;
        m
    }
}

/// The time slot checker (DPRX view): rules T1..T7.
pub struct MstChk {
    pub viol: Vec<(Rule, String)>,
    locked: bool,
    pos: u64,
    slot: usize,
    act_i: u8,
    act_start: u64,
    staged: Vec<Alloc>,
    staged_tab: [u8; 64],
    active_tab: [u8; 64],
    updated: bool,
    pub mtps: u64,
    pub acts: u64,
    /// The data symbols of the MTPHs of the Link Frame under way (None: SR, ACT or nothing), by MTPH position.
    h: Vec<Option<u8>>,
    /// MTPH positions that carried a non-zero data symbol outside the fixed ECF location and are not (yet) explained by an ECF followed by an ACT.
    stray: Vec<u64>,
    ecf_seen: bool,
    ecf_cand: Option<u64>,
    pub ecfs: u64,
}

impl Default for MstChk {
    fn default() -> Self {
        Self::new()
    }
}

impl MstChk {
    pub fn new() -> MstChk {
        MstChk {
            viol: vec![],
            locked: false,
            pos: 0,
            slot: 0,
            act_i: 0,
            act_start: 0,
            staged: vec![],
            staged_tab: [0; 64],
            active_tab: [0; 64],
            updated: false,
            mtps: 0,
            acts: 0,
            h: vec![None; SR_INTERVAL_MTPS as usize + 64],
            stray: vec![],
            ecf_seen: false,
            ecf_cand: None,
            ecfs: 0,
        }
    }

    /// Four consecutive ECFs: 32 MTPHs from `start` carry the same eight data symbols four times (DP2 2.6.11.1; the DPRX corrects by majority voting, the DPTX sends identical copies).
    fn ecf_copies(&mut self, start: u64) -> bool {
        let b: Vec<u8> = (0..ECF_LEN).map(|i| self.h.get((start + i) as usize).copied().flatten().unwrap_or(0)).collect();
        let ok = (8..b.len()).all(|i| b[i] == b[i % 8]);
        if !ok {
            self.v(Rule::EcfFraming, format!("the four ECFs from MTPH position {start} are not four identical copies: {b:02x?}"));
        }
        ok
    }

    fn window_has_data(&self, start: u64) -> bool {
        (0..ECF_LEN).any(|i| self.h.get((start + i) as usize).copied().flatten().is_some_and(|d| d != 0))
    }

    /// After every MTPH: the fixed ECF location, the strays, an ECF not followed by an ACT.
    fn mtph_tick(&mut self, p: u64, is_act_start: bool) {
        if let Some(end) = self.ecf_cand.take() {
            if p == end + 1 && is_act_start {
                // an ECF immediately followed by the ACT: judged when the ACT started
            } else if p == end + 1 {
                self.v(Rule::EcfFraming, format!("four ECFs ending at MTPH position {end} are not followed by an ACT sequence"));
            }
            let lo = end + 1 - ECF_LEN;
            self.stray.retain(|&e| e < lo || e > end);
        }
        if p == ECF_FIXED + ECF_LEN - 1 {
            if self.window_has_data(ECF_FIXED) {
                self.ecf_copies(ECF_FIXED);
                self.ecf_seen = true;
                self.ecfs += 1;
            } else if self.ecf_seen {
                self.v(Rule::EcfFraming, format!("no ECF in the fixed location (MTPH positions {ECF_FIXED}..{}) of this Link Frame", ECF_FIXED + ECF_LEN - 1));
                self.ecf_seen = false;
            }
        }
        // a complete ECF outside the fixed location (periodic over 32 MTPHs, not all zero): an ACT has to follow it
        if (ECF_LEN + 2..ECF_FIXED).contains(&p) && self.window_has_data(p + 1 - ECF_LEN) && !is_act_start {
            let b: Vec<Option<u8>> = (0..ECF_LEN).map(|i| self.h[(p + 1 - ECF_LEN + i) as usize]).collect();
            if b.iter().all(|x| x.is_some()) && (8..b.len()).all(|i| b[i] == b[i % 8]) {
                self.ecf_cand = Some(p);
            }
        }
        // data that no ACT can explain any more
        let mut gone = vec![];
        self.stray.retain(|&e| {
            let old = p > e + ECF_LEN;
            if old {
                gone.push(e);
            }
            !old
        });
        for e in gone {
            self.v(Rule::MtpStructure, format!("MTPH time slot at position {e} carries data {:02x?} (SR, ACT or 00h expected)", self.h.get(e as usize).copied().flatten()));
        }
    }

    /// The first symbol of an ACT sequence at MTPH position `p`: ECFs in the 32 MTPHs in front of it belong to it.
    fn act_start_ecf(&mut self, p: u64) {
        if p >= ECF_LEN && self.window_has_data(p - ECF_LEN) {
            self.ecf_copies(p - ECF_LEN);
            self.ecfs += 1;
            self.ecf_seen = true;
            let lo = p - ECF_LEN;
            self.stray.retain(|&e| e < lo || e >= p);
        }
    }

    fn v(&mut self, r: Rule, m: String) {
        self.viol.push((r, m));
    }

    /// The VC payload ID of time slot `s` in the table the last ACT made active / in the staged table.
    pub fn active_id(&self, s: usize) -> u8 {
        self.active_tab.get(s).copied().unwrap_or(0)
    }

    pub fn staged_id(&self, s: usize) -> u8 {
        self.staged_tab.get(s).copied().unwrap_or(0)
    }

    /// A write to the VC payload ID table registers (DPCD 001C0h..001C2h, one (id, start, count) triplet).
    pub fn table_write(&mut self, id: u8, start: u8, count: u8) {
        if id == 0 && start == 0 && count == 0x3f {
            self.staged.clear();
        } else {
            self.staged.retain(|a| a.0 != id);
            if count != 0 {
                self.staged.push((id, start, count));
            }
        }
        self.staged_tab = table_of(&self.staged);
        self.updated = true;
    }

    /// The payload allocation compaction rule on a table that is about to become active (T6).
    fn compact(&mut self) {
        let mut a = self.staged.clone();
        a.sort_by_key(|x| x.1);
        let mut next = 1u32;
        for (id, s, n) in a {
            if u32::from(s) != next {
                self.v(Rule::PayloadCompact, format!("VC payload {id} starts at slot {s}, slot {next} expected (gap or overlap)"));
                return;
            }
            next += u32::from(n);
        }
        if next > limu("T_slots", 64) as u32 {
            self.v(Rule::PayloadCompact, format!("allocations end at slot {} (63 slots at most)", next - 1));
        }
    }

    /// One MTP (64 slots).
    pub fn mtp(&mut self, m: &[Slot; 64]) {
        for (i, s) in m.iter().enumerate() {
            self.slot_in(i, *s);
        }
        if self.locked {
            self.pos += 1;
        }
        self.mtps += 1;
    }

    fn slot_in(&mut self, i: usize, s: Slot) {
        self.slot = i;
        if i == 0 {
            match s {
                Slot::Sr => {
                    if self.locked && self.pos != limu("T_sr_mtps", SR_INTERVAL_MTPS) {
                        self.v(Rule::SrInterval, format!("SR after {} MTPs (1024 expected)", self.pos));
                    }
                    for e in std::mem::take(&mut self.stray) {
                        self.v(Rule::MtpStructure, format!("MTPH time slot at position {e} carries data {:02x?} (SR, ACT or 00h expected)", self.h.get(e as usize).copied().flatten()));
                    }
                    self.h.iter_mut().for_each(|x| *x = None);
                    self.ecf_cand = None;
                    self.locked = true;
                    self.pos = 0;
                    if self.act_i != 0 {
                        self.v(Rule::ActSequence, "the ACT sequence is interrupted by an SR".into());
                        self.act_i = 0;
                    }
                }
                Slot::Idx(c) => {
                    if self.act_i == 0 {
                        self.act_start = self.pos;
                        if c == ACT_SEQ[0] {
                            self.act_start_ecf(self.pos);
                        }
                    }
                    if c != ACT_SEQ[self.act_i as usize] {
                        self.v(Rule::ActSequence, format!("ACT symbol {} is C{c}, C{} expected", self.act_i, ACT_SEQ[self.act_i as usize]));
                        self.act_i = 0;
                    } else {
                        self.act_i += 1;
                        if self.act_i == 4 {
                            self.act_i = 0;
                            self.act_done();
                        }
                    }
                }
                Slot::Data(d) => {
                    if self.act_i != 0 {
                        self.v(Rule::ActSequence, "the ACT sequence is shorter than four MTPH time slots".into());
                        self.act_i = 0;
                    }
                    if self.locked {
                        if let Some(x) = self.h.get_mut(self.pos as usize) {
                            *x = Some(d);
                        }
                        // data outside the fixed ECF location is judged once it is clear whether an ECF and an ACT explain it
                        if d != 0 && !(ECF_FIXED..ECF_FIXED + ECF_LEN).contains(&self.pos) {
                            self.stray.push(self.pos);
                        }
                    } else if d != 0 {
                        self.v(Rule::MtpStructure, format!("MTPH time slot carries data {d:02x} (SR, ACT or 00h expected)"));
                    }
                }
            }
            if self.locked {
                let act_first = self.act_i == 1 && matches!(s, Slot::Idx(_));
                self.mtph_tick(self.pos, act_first);
            }
            if self.locked && self.pos >= limu("T_sr_mtps", SR_INTERVAL_MTPS) && s != Slot::Sr {
                self.v(Rule::SrInterval, format!("no SR in MTPH position {}", self.pos));
                self.pos = 0;
            }
            return;
        }
        if self.act_i != 0 {
            // ACT symbols were in MTPH slots only: payload slots proceed normally
        }
        match s {
            Slot::Sr => self.v(Rule::MtpStructure, format!("SR in payload time slot {i}")),
            Slot::Data(d) => {
                let id = self.active_tab[i];
                if id == 0 && d != 0 {
                    if self.staged_tab[i] != 0 {
                        self.v(Rule::ActAfterUpdate, format!("time slot {i} carries VC payload {} before the ACT", self.staged_tab[i]));
                    } else {
                        self.v(Rule::UnallocatedFill, format!("unallocated time slot {i} carries {d:02x}"));
                    }
                }
            }
            Slot::Idx(_) => {
                if self.active_tab[i] == 0 {
                    if self.staged_tab[i] != 0 {
                        self.v(Rule::ActAfterUpdate, format!("time slot {i} carries VC payload {} before the ACT", self.staged_tab[i]));
                    } else {
                        self.v(Rule::UnallocatedFill, format!("unallocated time slot {i} carries a control symbol"));
                    }
                }
            }
        }
    }

    fn act_done(&mut self) {
        self.acts += 1;
        let p = self.act_start;
        if !act_start_ok(p) {
            self.v(Rule::ActKeepout, format!("ACT sequence at MTPH position {p}"));
        }
        if !self.updated {
            self.v(Rule::ActAfterUpdate, "ACT sent although the VC payload ID table was not updated (002C0h bit 0 is 0)".into());
        } else {
            self.compact();
        }
        self.active_tab = self.staged_tab;
        self.updated = false;
    }
}

// ---- sideband messages (DP2 2.14.3) ------------------------------------------------------------------------------------------

/// CRC-4 (x^4 + x + 1) over `nibbles` nibbles of `data` (DP2 2.14.3.1.9).
pub fn crc4(data: &[u8], nibbles: usize) -> u8 {
    let mut rem = 0u8;
    for b in 0..nibbles * 4 {
        rem = rem << 1 | (data[b / 8] >> (7 - b % 8)) & 1;
        if rem & 0x10 != 0 {
            rem ^= 0x13;
        }
    }
    for _ in 0..4 {
        rem <<= 1;
        if rem & 0x10 != 0 {
            rem ^= 0x13;
        }
    }
    rem & 15
}

/// CRC-8 (x^8 + x^7 + x^6 + x^4 + x^2 + 1) over `data` (DP2 2.14.3.2.2).
pub fn crc8(data: &[u8]) -> u8 {
    let mut rem = 0u16;
    for b in 0..data.len() * 8 {
        rem = rem << 1 | u16::from((data[b / 8] >> (7 - b % 8)) & 1);
        if rem & 0x100 != 0 {
            rem ^= 0xd5;
        }
    }
    for _ in 0..8 {
        rem <<= 1;
        if rem & 0x100 != 0 {
            rem ^= 0xd5;
        }
    }
    (rem & 0xff) as u8
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SbHeader {
    pub lct: u8,
    pub lcr: u8,
    pub rad: Vec<u8>,
    pub broadcast: bool,
    pub path: bool,
    pub smt: bool,
    pub emt: bool,
    pub msn: bool,
}

/// Encode a sideband message packet (header, data, CRC-8). `fault`: 1 = bad CRC-4, 2 = bad CRC-8, 3 = body length is not data + 1, 4 = LCT 0.
pub fn encode(h: &SbHeader, data: &[u8], fault: u8) -> Vec<u8> {
    let mut nib: Vec<u8> = vec![h.lct & 15, h.lcr & 15];
    for i in 0..(h.lct as usize).saturating_sub(1) {
        nib.push(h.rad.get(i).copied().unwrap_or(0) & 15);
    }
    if nib.len() % 2 == 1 {
        nib.push(0);
    }
    let mut hdr: Vec<u8> = nib.chunks(2).map(|c| c[0] << 4 | c[1]).collect();
    let mut len = data.len() as u8 + 1;
    if fault == 3 {
        len += 1;
    }
    hdr.push(u8::from(h.broadcast) << 7 | u8::from(h.path) << 6 | (len & 0x3f));
    let b = u8::from(h.smt) << 7 | u8::from(h.emt) << 6 | u8::from(h.msn) << 4;
    hdr.push(b);
    let n = hdr.len() * 2 - 1;
    let mut c = crc4(&hdr, n);
    if fault == 1 {
        c ^= 1;
    }
    let l = hdr.len() - 1;
    hdr[l] |= c;
    let mut out = hdr;
    out.extend_from_slice(data);
    let mut c8 = crc8(data);
    if fault == 2 {
        c8 ^= 0x40;
    }
    out.push(c8);
    out
}

/// Check a sideband message packet; returns the violations T8..T10.
pub fn check(p: &[u8]) -> Vec<(Rule, String)> {
    let mut v = vec![];
    if p.len() < 4 {
        v.push((Rule::SidebandFraming, "packet shorter than a header".into()));
        return v;
    }
    let lct = (p[0] >> 4) as usize;
    let lcr = (p[0] & 15) as usize;
    let radb = lct.saturating_sub(1).div_ceil(2);
    let hl = 1 + radb + 2;
    if p.len() < hl + 1 {
        v.push((Rule::SidebandFraming, "packet shorter than its header".into()));
        return v;
    }
    let c = crc4(&p[..hl], hl * 2 - 1);
    if c != p[hl - 1] & 15 {
        v.push((Rule::SidebandCrc4, format!("header CRC-4 {:x}, {c:x} expected", p[hl - 1] & 15)));
    }
    let blen = (p[hl - 2] & 0x3f) as usize;
    let body = &p[hl..];
    // a broadcast message has LCT 1 and LCR 6 (DP2 2.14.6.1), every other message LCR <= LCT
    let broadcast = p[hl - 2] & 0x80 != 0;
    if lct == 0 || (lcr > lct && !broadcast) || blen != body.len() || p.len() > limu("T_sb_max", 48) as usize || p[hl - 1] & 0x20 != 0 {
        v.push((Rule::SidebandFraming, format!("LCT {lct} LCR {lcr} body length {blen} (body is {} bytes, packet {} bytes)", body.len(), p.len())));
    }
    if !body.is_empty() {
        let d = &body[..body.len() - 1];
        let c8 = crc8(d);
        if c8 != body[body.len() - 1] {
            v.push((Rule::SidebandCrc8, format!("data CRC-8 {:02x}, {c8:02x} expected", body[body.len() - 1])));
        }
    }
    v
}

/// SMT must be set on the first and EMT on the last packet of a transaction, and on no other (DP2 2.14.3.1.5, 2.14.3.1.6).
pub fn check_transaction(ps: &[Vec<u8>]) -> Vec<(Rule, String)> {
    let mut v = vec![];
    for (i, p) in ps.iter().enumerate() {
        v.extend(check(p));
        let hl = 1 + ((p[0] >> 4) as usize).saturating_sub(1).div_ceil(2) + 2;
        let (smt, emt) = (p[hl - 1] & 0x80 != 0, p[hl - 1] & 0x40 != 0);
        if smt != (i == 0) || emt != (i + 1 == ps.len()) {
            v.push((Rule::SidebandFraming, format!("packet {i} of {}: SMT {smt}, EMT {emt}", ps.len())));
        }
    }
    v
}

/// The slot count of an ALLOCATE_PAYLOAD (T11): `slots` is what the DPTX put into the VC payload ID table for a payload of `pbn`.
pub fn check_alloc(pbn: u32, slots: u32, rate_mbps: u32, lanes: u32) -> Vec<(Rule, String)> {
    let want = pbn_slots(pbn, rate_mbps, lanes);
    if want == slots { vec![] } else { vec![(Rule::PbnSlots, format!("PBN {pbn} at {rate_mbps} Mbit/s x{lanes} needs {want} time slots, {slots} allocated"))] }
}

/// Split a message transaction into sideband message packets of at most 48 bytes (SMT on the first, EMT on the last).
pub fn packets(h: &SbHeader, msg: &[u8]) -> Vec<Vec<u8>> {
    let hl = 1 + (h.lct as usize).saturating_sub(1).div_ceil(2) + 2;
    let chunk = 48 - hl - 1;
    let n = msg.len().div_ceil(chunk).max(1);
    (0..n)
        .map(|i| {
            let mut hh = h.clone();
            hh.smt = i == 0;
            hh.emt = i == n - 1;
            encode(&hh, &msg[i * chunk..((i + 1) * chunk).min(msg.len())], 0)
        })
        .collect()
}
