// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 10GBASE-R Physical Coding Sublayer of IEEE 802.3-2022 Clause 49: 64B/66B block encoding and decoding (49.2.4, Figure 49-7, Table 49-1), the self-synchronising
//! scrambler 1 + x^39 + x^58 (49.2.6), block lock (Figure 49-14), the BER monitor (Figure 49-15), the transmit / receive block classification (49.2.13.2.3), the
//! transmit and receive state diagrams (Figures 49-16 / 49-17), test patterns (49.2.8) and the block stream checker [`PcsChecker`] (rules `ETH-P*`).
//!
//! A [`Block`] is the 66-bit block as the PMA service interface carries it: `hdr` holds the two synchronisation header bits with bit 0 the first one transmitted
//! (a data block is `01` on the wire: hdr = 0b10; a control block is `10`: hdr = 0b01) and `payload` the 64 payload bits, bit 0 first. The payload is scrambled on the wire.

use crate::mutation::lim;
use crate::rules::{Log, PcsRule};
use crate::xgmii::{Col, ERR, IDLE, LPI, SEQ, START, TERM};
use periph::Ps;

/// Sync header of a data block (`01` on the wire).
pub const HDR_DATA: u8 = 0b10;
/// Sync header of a control block (`10` on the wire).
pub const HDR_CTRL: u8 = 0b01;

/// One 66-bit block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub hdr: u8,
    pub payload: u64,
}

/// The block type fields of Figure 49-7.
pub const BT_C: u8 = 0x1E; // C0..C7
pub const BT_C_O: u8 = 0x2D; // C0..C3 O4 D5..D7
pub const BT_C_S: u8 = 0x33; // C0..C3 S4 D5..D7
pub const BT_O_S: u8 = 0x66; // O0 D1..D3 S4 D5..D7
pub const BT_O_O: u8 = 0x55; // O0 D1..D3 O4 D5..D7
pub const BT_S: u8 = 0x78; // S0 D1..D7
pub const BT_O_C: u8 = 0x4B; // O0 D1..D3 C4..C7
/// Terminate block types, index = position of the /T/ (0..7).
pub const BT_T: [u8; 8] = [0x87, 0x99, 0xAA, 0xB4, 0xCC, 0xD2, 0xE1, 0xFF];

/// The 7-bit control code of an XGMII control character (Table 49-1), `None` for a value the table does not list.
pub fn c_code(x: u8) -> Option<u8> {
    Some(match x {
        IDLE => 0x00,
        LPI => 0x06,
        ERR => 0x1E,
        0x1C => 0x2D,
        0x3C => 0x33,
        0x7C => 0x4B,
        0xBC => 0x55,
        0xDC => 0x66,
        0xF7 => 0x78,
        _ => return None,
    })
}

/// The XGMII control character of a 7-bit control code (Table 49-1).
pub fn c_char(c: u8) -> Option<u8> {
    Some(match c {
        0x00 => IDLE,
        0x06 => LPI,
        0x1E => ERR,
        0x2D => 0x1C,
        0x33 => 0x3C,
        0x4B => 0x7C,
        0x55 => 0xBC,
        0x66 => 0xDC,
        0x78 => 0xF7,
        _ => return None,
    })
}

/// The 4-bit O code of an ordered set control character: Sequence 0x0 (Table 49-1); the signal ordered set 0xF is reserved and invalid on an Ethernet PHY (49.2.4.6 d).
pub fn o_code(x: u8) -> Option<u8> {
    (x == SEQ).then_some(0)
}

/// R_BLOCK_TYPE / T_BLOCK_TYPE (49.2.13.2.3). `LI` (EEE) is not supported here (defined here), a vector with /LI/ is `E`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BType {
    C,
    S,
    T,
    D,
    E,
}

fn put(p: &mut u64, at: u32, w: u32, v: u64) {
    *p |= (v & ((1u64 << w) - 1)) << at;
}

fn get(p: u64, at: u32, w: u32) -> u64 {
    (p >> at) & ((1u64 << w) - 1)
}

/// T_TYPE of eight XGMII characters (49.2.13.2.3).
pub fn t_type(col: &Col) -> BType {
    let ch: Vec<(u8, bool)> = (0..8).map(|k| col.lane(k)).collect();
    let valid_ctl = |k: usize| ch[k].1 && c_code(ch[k].0).is_some() && ch[k].0 != LPI;
    let is_o = |k: usize| ch[k].1 && o_code(ch[k].0).is_some();
    if ch.iter().all(|c| !c.1) {
        return BType::D;
    }
    // C: eight valid control characters other than /O/ /S/ /T/ (and /E/ is a valid control character); or an ordered set + four control characters; or two ordered sets
    let ctl_or_os = |a: usize| -> Option<usize> {
        // a valid control character, or a valid ordered set (O + 3 data) at a = 0 / 4: returns the number of lanes consumed
        if valid_ctl(a) {
            Some(1)
        } else if (a == 0 || a == 4) && is_o(a) && (1..4).all(|i| !ch[a + i].1) {
            Some(4)
        } else {
            None
        }
    };
    let mut k = 0;
    let mut ok = true;
    let mut os = 0;
    while k < 8 {
        match ctl_or_os(k) {
            Some(n) => {
                if n == 4 {
                    os += 1;
                }
                k += n;
            }
            None => {
                ok = false;
                break;
            }
        }
    }
    if ok && os <= 2 {
        return BType::C;
    }
    // S: /S/ in lane 0 or 4; before it valid control characters or an ordered set; after it data
    for s in [0usize, 4] {
        if ch[s] == (START, true) && (s + 1..8).all(|i| !ch[i].1) {
            let before_ok = if s == 0 {
                true
            } else {
                (0..4).all(valid_ctl) || (is_o(0) && (1..4).all(|i| !ch[i].1))
            };
            if before_ok {
                return BType::S;
            }
        }
    }
    // T: /T/ in one lane, data before, valid control characters after
    if let Some(t) = (0..8).find(|&i| ch[i] == (TERM, true))
        && (0..t).all(|i| !ch[i].1)
        && (t + 1..8).all(valid_ctl)
    {
        return BType::T;
    }
    BType::E
}

/// The error block: eight /E/ control characters (EBLOCK_T).
pub fn eblock() -> Block {
    let mut p = 0u64;
    put(&mut p, 0, 8, u64::from(BT_C));
    for i in 0..8 {
        put(&mut p, 8 + 7 * i, 7, 0x1E);
    }
    Block { hdr: HDR_CTRL, payload: p }
}

/// The block of two Local Fault ordered sets (LBLOCK_T; Local Fault is 9C 00 00 01, 46.3.4).
pub fn lblock() -> Block {
    encode(&{
        let mut c = Col::IDLE;
        for base in [0, 4] {
            c.set(base, SEQ, true);
            c.set(base + 1, 0, false);
            c.set(base + 2, 0, false);
            c.set(base + 3, 1, false);
        }
        c
    })
}

/// ENCODE (49.2.4, Figure 49-7) of the eight characters of two XGMII transfers; a vector that has no block format is encoded as the error block.
pub fn encode(col: &Col) -> Block {
    let ch: Vec<(u8, bool)> = (0..8).map(|k| col.lane(k)).collect();
    let mut p = 0u64;
    match t_type(col) {
        BType::D => {
            for (i, c) in ch.iter().enumerate() {
                put(&mut p, 8 * i as u32, 8, u64::from(c.0));
            }
            return Block { hdr: HDR_DATA, payload: p };
        }
        BType::E => return eblock(),
        BType::C => {
            let has_o0 = ch[0].1 && ch[0].0 == SEQ;
            let has_o4 = ch[4].1 && ch[4].0 == SEQ;
            match (has_o0, has_o4) {
                (false, false) => {
                    put(&mut p, 0, 8, u64::from(BT_C));
                    for (i, c) in ch.iter().enumerate() {
                        put(&mut p, 8 + 7 * i as u32, 7, u64::from(c_code(c.0).unwrap()));
                    }
                }
                (true, true) => {
                    put(&mut p, 0, 8, u64::from(BT_O_O));
                    for i in 1..4 {
                        put(&mut p, 8 * i, 8, u64::from(ch[i as usize].0));
                        put(&mut p, 8 * (i + 4), 8, u64::from(ch[i as usize + 4].0));
                    }
                    put(&mut p, 32, 4, 0);
                    put(&mut p, 36, 4, 0);
                }
                (true, false) => {
                    put(&mut p, 0, 8, u64::from(BT_O_C));
                    for i in 1..4 {
                        put(&mut p, 8 * i, 8, u64::from(ch[i as usize].0));
                    }
                    put(&mut p, 32, 4, 0);
                    for i in 4..8 {
                        put(&mut p, 36 + 7 * (i - 4), 7, u64::from(c_code(ch[i as usize].0).unwrap()));
                    }
                }
                (false, true) => {
                    put(&mut p, 0, 8, u64::from(BT_C_O));
                    for i in 0..4 {
                        put(&mut p, 8 + 7 * i, 7, u64::from(c_code(ch[i as usize].0).unwrap()));
                    }
                    put(&mut p, 36, 4, 0);
                    for i in 5..8 {
                        put(&mut p, 8 * i, 8, u64::from(ch[i as usize].0));
                    }
                }
            }
        }
        BType::S => {
            if ch[0] == (START, true) {
                put(&mut p, 0, 8, u64::from(BT_S));
                for i in 1..8 {
                    put(&mut p, 8 * i, 8, u64::from(ch[i as usize].0));
                }
            } else if ch[0].1 && ch[0].0 == SEQ {
                put(&mut p, 0, 8, u64::from(BT_O_S));
                for i in 1..4 {
                    put(&mut p, 8 * i, 8, u64::from(ch[i as usize].0));
                }
                put(&mut p, 32, 4, 0);
                for i in 5..8 {
                    put(&mut p, 8 * i, 8, u64::from(ch[i as usize].0));
                }
            } else {
                put(&mut p, 0, 8, u64::from(BT_C_S));
                for i in 0..4 {
                    put(&mut p, 8 + 7 * i, 7, u64::from(c_code(ch[i as usize].0).unwrap()));
                }
                for i in 5..8 {
                    put(&mut p, 8 * i, 8, u64::from(ch[i as usize].0));
                }
            }
        }
        BType::T => {
            let t = (0..8).find(|&i| ch[i] == (TERM, true)).unwrap();
            put(&mut p, 0, 8, u64::from(BT_T[t]));
            for (i, c) in ch.iter().enumerate().take(t) {
                put(&mut p, 8 + 8 * i as u32, 8, u64::from(c.0));
            }
            for (i, c) in ch.iter().enumerate().skip(t + 1) {
                put(&mut p, 8 + 8 * t as u32 + (7 - t as u32) + 7 * (i - t - 1) as u32, 7, u64::from(c_code(c.0).unwrap()));
            }
        }
    }
    Block { hdr: HDR_CTRL, payload: p }
}

/// R_TYPE and DECODE (49.2.13.2.3, 49.2.4): the type of a received block and the eight characters it carries (the error characters for an invalid block).
pub fn decode(b: &Block) -> (BType, Col) {
    let err = || {
        let mut c = Col::IDLE;
        for k in 0..8 {
            c.set(k, ERR, true);
        }
        (BType::E, c)
    };
    match b.hdr {
        HDR_DATA => {
            let mut c = Col::default();
            for k in 0..8 {
                c.set(k, get(b.payload, 8 * k as u32, 8) as u8, false);
            }
            (BType::D, c)
        }
        HDR_CTRL => {
            let bt = get(b.payload, 0, 8) as u8;
            let mut c = Col::IDLE;
            let cc = |at: u32| -> Option<u8> { c_char(get(b.payload, at, 7) as u8) };
            let oo = |at: u32| -> Option<u8> { (get(b.payload, at, 4) == 0).then_some(SEQ) };
            let d = |c: &mut Col, k: usize| c.set(k, get(b.payload, 8 * k as u32, 8) as u8, false);
            match bt {
                BT_C => {
                    for k in 0..8 {
                        match cc(8 + 7 * k as u32) {
                            Some(x) if x != ERR => c.set(k, x, true),
                            _ => return err(),
                        }
                    }
                    (BType::C, c)
                }
                BT_C_O => {
                    for k in 0..4 {
                        match cc(8 + 7 * k as u32) {
                            Some(x) if x != ERR => c.set(k, x, true),
                            _ => return err(),
                        }
                    }
                    let Some(o) = oo(36) else { return err() };
                    c.set(4, o, true);
                    for k in 5..8 {
                        d(&mut c, k);
                    }
                    (BType::C, c)
                }
                BT_O_C => {
                    let Some(o) = oo(32) else { return err() };
                    c.set(0, o, true);
                    for k in 1..4 {
                        d(&mut c, k);
                    }
                    for k in 4..8 {
                        match cc(36 + 7 * (k as u32 - 4)) {
                            Some(x) if x != ERR => c.set(k, x, true),
                            _ => return err(),
                        }
                    }
                    (BType::C, c)
                }
                BT_O_O => {
                    let (Some(a), Some(z)) = (oo(32), oo(36)) else { return err() };
                    c.set(0, a, true);
                    c.set(4, z, true);
                    for k in [1, 2, 3, 5, 6, 7] {
                        d(&mut c, k);
                    }
                    (BType::C, c)
                }
                BT_C_S => {
                    for k in 0..4 {
                        match cc(8 + 7 * k as u32) {
                            Some(x) if x != ERR => c.set(k, x, true),
                            _ => return err(),
                        }
                    }
                    c.set(4, START, true);
                    for k in 5..8 {
                        d(&mut c, k);
                    }
                    (BType::S, c)
                }
                BT_O_S => {
                    let Some(o) = oo(32) else { return err() };
                    c.set(0, o, true);
                    for k in 1..4 {
                        d(&mut c, k);
                    }
                    c.set(4, START, true);
                    for k in 5..8 {
                        d(&mut c, k);
                    }
                    (BType::S, c)
                }
                BT_S => {
                    c.set(0, START, true);
                    for k in 1..8 {
                        d(&mut c, k);
                    }
                    (BType::S, c)
                }
                _ => {
                    let Some(t) = BT_T.iter().position(|&x| x == bt) else { return err() };
                    for k in 0..t {
                        c.set(k, get(b.payload, 8 + 8 * k as u32, 8) as u8, false);
                    }
                    c.set(t, TERM, true);
                    for k in t + 1..8 {
                        match cc(8 + 8 * t as u32 + (7 - t as u32) + 7 * (k - t - 1) as u32) {
                            Some(x) if x != ERR => c.set(k, x, true),
                            _ => return err(),
                        }
                    }
                    (BType::T, c)
                }
            }
        }
        _ => err(),
    }
}

/// The self-synchronising scrambler of 49.2.6 (Figure 49-8): the output bit is the input bit XOR the output 39 and 58 bits ago; bit 0 of the payload goes first.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scrambler {
    pub s: u64,
}

const MASK58: u64 = (1 << 58) - 1;

impl Scrambler {
    pub fn new(seed: u64) -> Scrambler {
        Scrambler { s: seed & MASK58 }
    }

    pub fn scramble(&mut self, d: u64) -> u64 {
        let mut o = 0u64;
        for i in 0..64 {
            let x = (d >> i & 1) ^ (self.s >> 38 & 1) ^ (self.s >> 57 & 1);
            self.s = (self.s << 1 | x) & MASK58;
            o |= x << i;
        }
        o
    }

    /// The descrambler (Figure 49-10): the register takes the SCRAMBLED bits.
    pub fn descramble(&mut self, d: u64) -> u64 {
        let mut o = 0u64;
        for i in 0..64 {
            let b = d >> i & 1;
            o |= (b ^ (self.s >> 38 & 1) ^ (self.s >> 57 & 1)) << i;
            self.s = (self.s << 1 | b) & MASK58;
        }
        o
    }
}

/// Transmit side: columns in, scrambled blocks out.
#[derive(Default)]
pub struct PcsTx {
    pub scr: Scrambler,
}

impl PcsTx {
    pub fn new(seed: u64) -> PcsTx {
        PcsTx { scr: Scrambler::new(seed) }
    }
    pub fn block(&mut self, col: &Col) -> Block {
        let b = encode(col);
        Block { hdr: b.hdr, payload: self.scr.scramble(b.payload) }
    }
}

/// Receive side data path: scrambled blocks in, characters out.
#[derive(Default)]
pub struct PcsRx {
    pub scr: Scrambler,
}

impl PcsRx {
    pub fn block(&mut self, b: &Block) -> (BType, Col) {
        let p = self.scr.descramble(b.payload);
        decode(&Block { hdr: b.hdr, payload: p })
    }
}

/// The lock state diagram, Figure 49-14, one `header` call per block that is tested. `slip` is true on the evaluation that enters SLIP: the caller moves the block
/// boundary by one bit and calls `slip_done` before the next header is tested.
#[derive(Clone, Debug, Default)]
pub struct BlockLock {
    pub rx_block_lock: bool,
    sh_cnt: u32,
    sh_invalid_cnt: u32,
}

impl BlockLock {
    /// Headers tested in the current window of 64 (0: the next header opens a window).
    pub fn sh_cnt(&self) -> u32 {
        self.sh_cnt
    }

    /// Test one sync header; returns true when the diagram entered SLIP (the boundary has to move by one bit).
    pub fn header(&mut self, valid: bool) -> bool {
        self.sh_cnt += 1;
        if !valid {
            self.sh_invalid_cnt += 1;
        }
        let window = lim("P8.sh_cnt", 64) as u32;
        if valid {
            if self.sh_cnt >= window {
                if self.sh_invalid_cnt == 0 {
                    self.rx_block_lock = true; // 64_GOOD
                }
                self.reset_cnt();
            }
            false
        } else if self.sh_invalid_cnt >= lim("P8.sh_invalid", 16) as u32 || !self.rx_block_lock {
            self.rx_block_lock = false; // SLIP
            self.reset_cnt();
            true
        } else {
            if self.sh_cnt >= window {
                self.reset_cnt();
            }
            false
        }
    }

    fn reset_cnt(&mut self) {
        self.sh_cnt = 0;
        self.sh_invalid_cnt = 0;
    }
}

/// The BER monitor, Figure 49-15: `window` is the 125 us timer in blocks (nominal 19 531 blocks of 6.4 ns).
#[derive(Clone, Debug)]
pub struct BerMon {
    pub hi_ber: bool,
    ber_cnt: u32,
    elapsed: u64,
    pub window: u64,
}

/// 125 us in blocks at 10.3125 GBd / 66 = 156.25 MHz.
pub const WINDOW_BLOCKS: u64 = 19_531;
/// The timer is 125 us + 1%, - 25% (49.2.13.2.5): the shortest and the longest window in blocks.
pub const WINDOW_MIN: u64 = 14_648;
pub const WINDOW_MAX: u64 = 19_726;

impl BerMon {
    pub fn new(window: u64) -> BerMon {
        BerMon { hi_ber: false, ber_cnt: 0, elapsed: 0, window }
    }

    /// Reset conditions of the diagram: reset, test pattern mode, or no block lock (BER_MT_INIT).
    pub fn init(&mut self) {
        self.hi_ber = false;
        self.ber_cnt = 0;
        self.elapsed = 0;
    }

    /// One tested sync header (when block lock is up).
    pub fn header(&mut self, valid: bool) {
        self.elapsed += 1;
        if !valid {
            self.ber_cnt += 1;
            if self.ber_cnt >= lim("P9.ber_cnt", 16) as u32 {
                self.hi_ber = true; // HI_BER
            }
        }
        if self.elapsed >= self.window {
            if self.ber_cnt < lim("P9.ber_cnt", 16) as u32 {
                self.hi_ber = false; // GOOD_BER
            }
            self.ber_cnt = 0;
            self.elapsed = 0;
        }
    }
}

/// The receive side status as a whole: block lock + BER monitor, fed with the sync headers of the blocks at the current alignment.
#[derive(Clone, Debug)]
pub struct RxStatus {
    pub lock: BlockLock,
    pub ber: BerMon,
}

impl RxStatus {
    pub fn new(window: u64) -> RxStatus {
        RxStatus { lock: BlockLock::default(), ber: BerMon::new(window) }
    }
    pub fn block_lock(&self) -> bool {
        self.lock.rx_block_lock
    }
    pub fn hi_ber(&self) -> bool {
        self.ber.hi_ber
    }
    /// One block's sync header; returns true if the boundary must slip by one bit.
    pub fn header(&mut self, hdr: u8) -> bool {
        let valid = hdr == HDR_DATA || hdr == HDR_CTRL;
        let slip = self.lock.header(valid);
        if self.lock.rx_block_lock {
            self.ber.header(valid);
        } else {
            self.ber.init();
        }
        slip
    }
}

/// Test pattern generator (49.2.8): the pseudo-random pattern, 128 blocks per seed load: Seed A, Seed A inverted, Seed B, Seed B inverted; the scrambler input is the data
/// pattern (64 zeros, or the 64-bit encoding of two Local Fault ordered sets) after A and B, its inverse after the inverted seeds; the sync header is the control header.
pub struct TestPattern {
    pub seed_a: u64,
    pub seed_b: u64,
    pub zeros: bool,
    scr: Scrambler,
    n: u64,
}

impl TestPattern {
    pub fn new(seed_a: u64, seed_b: u64, zeros: bool) -> TestPattern {
        TestPattern { seed_a: seed_a & MASK58, seed_b: seed_b & MASK58, zeros, scr: Scrambler::default(), n: 0 }
    }

    pub fn data_pattern(&self) -> u64 {
        if self.zeros { 0 } else { lblock().payload }
    }

    /// The next block.
    pub fn block(&mut self) -> Block {
        let phase = (self.n / 128) % 4;
        if self.n.is_multiple_of(128) {
            let seed = if phase < 2 { self.seed_a } else { self.seed_b };
            self.scr = Scrambler::new(if phase % 2 == 1 { !seed & MASK58 } else { seed });
        }
        self.n += 1;
        let d = self.data_pattern();
        let d = if phase % 2 == 1 { !d } else { d };
        Block { hdr: HDR_CTRL, payload: self.scr.scramble(d) }
    }
}

/// The pseudo-random test pattern checker (49.2.12): runs the descrambler, compares with the data pattern or its inverse, counts mismatching blocks except the first
/// of each 128-block window.
pub struct TestChecker {
    rx: PcsRx,
    pub zeros: bool,
    n: u64,
    mism_in_window: u32,
    pub errors: u64,
}

impl TestChecker {
    pub fn new(zeros: bool) -> TestChecker {
        TestChecker { rx: PcsRx::default(), zeros, n: 0, mism_in_window: 0, errors: 0 }
    }
    pub fn block(&mut self, b: &Block) {
        if self.n.is_multiple_of(128) {
            self.mism_in_window = 0;
        }
        self.n += 1;
        let d = self.rx.scr.descramble(b.payload);
        let want = if self.zeros { 0 } else { lblock().payload };
        if d != want && d != !want {
            self.mism_in_window += 1;
            if self.mism_in_window > lim("P10.first", 1) as u32 {
                self.errors += 1;
            }
        }
    }
}

/// The block stream checker at the PMA service interface of a transmitting PCS: judges the descrambled blocks (rules `ETH-P1..P7`).
pub struct PcsChecker {
    pub log: Log<PcsRule>,
    rx: PcsRx,
    in_frame: bool,
    after_t: bool,
    /// Reports of invalid blocks held back for `RUN_WINDOW` blocks: when `RUN_LIMIT` invalid blocks fall into the window they are one scrambler violation instead.
    pending: std::collections::VecDeque<(u64, PcsRule, Ps, String)>,
    /// After a scrambler report: blocks still to pass without an invalid one before the stream is judged block by block again.
    quiet: u64,
    unsynced: bool,
    pub blocks: u64,
    pub cols: Vec<(Ps, Col)>,
}

/// The number of invalid blocks within `RUN_WINDOW` consecutive blocks that is taken for a scrambler mismatch rather than for individual bad blocks (defined here: a block
/// whose scrambled payload is wrong still decodes in a few percent of the cases, a Start or Terminate block accepts any data, so the run need not be unbroken).
pub const RUN_LIMIT: u64 = 8;
pub const RUN_WINDOW: u64 = 16;
/// Blocks a joining checker lets the descrambler synchronise on before it judges (defined here).
pub const SYNC_BLOCKS: u64 = 2;

impl PcsChecker {
    pub fn new() -> PcsChecker {
        PcsChecker { log: Log::default(), rx: PcsRx::default(), in_frame: false, after_t: false, pending: Default::default(), quiet: 0, unsynced: true, blocks: 0, cols: Vec::new() }
    }

    fn bad(&mut self, r: PcsRule, t: Ps, m: String) {
        self.pending.push_back((self.blocks, r, t, m));
    }

    /// Report the held back violations that are older than the window.
    fn age(&mut self) {
        while let Some((i, ..)) = self.pending.front() {
            if i + lim("P7.window", RUN_WINDOW as i64) as u64 >= self.blocks {
                break;
            }
            let (_, r, t, m) = self.pending.pop_front().unwrap();
            self.log.report(r, t, m);
        }
    }

    /// One block at time `t` as seen on the wire (scrambled payload).
    pub fn block(&mut self, t: Ps, b: &Block) {
        self.blocks += 1;
        let desc = Block { hdr: b.hdr, payload: self.rx.scr.descramble(b.payload) };
        if self.blocks <= SYNC_BLOCKS {
            // the descrambler synchronises itself with the first 58 bits (49.2.10): a monitor that joins a running stream (or sees the stream start after a reset value)
            // judges from the third block on (defined here)
            return;
        }
        self.judge(t, &desc);
    }

    /// One block whose payload is already descrambled (a stream collected from several scrambled flows, 172.2.5.8): judged as `block` judges one past its synchronisation.
    pub fn block_plain(&mut self, t: Ps, desc: &Block) {
        self.blocks += 1;
        self.judge(t, desc);
    }

    fn judge(&mut self, t: Ps, desc: &Block) {
        let desc = *desc;
        let (ty, col) = decode(&desc);
        let before = self.pending.len();
        let invalid = self.classify(t, &desc, ty);
        debug_assert_eq!(invalid, self.pending.len() > before);
        self.age();
        if invalid {
            self.in_frame = false;
            self.after_t = false;
            self.unsynced = true;
            if self.quiet > 0 {
                self.quiet = lim("P7.window", RUN_WINDOW as i64) as u64;
                self.pending.clear();
            } else if self.pending.len() as u64 >= lim("P7.run", RUN_LIMIT as i64) as u64 {
                self.pending.clear();
                self.quiet = lim("P7.window", RUN_WINDOW as i64) as u64;
                self.log.report(PcsRule::Scrambler, t, format!("{RUN_LIMIT} blocks of the last {RUN_WINDOW} do not decode after descrambling: the scrambler does not match 1 + x^39 + x^58"));
            }
        } else if self.quiet > 0 {
            self.quiet -= 1;
        } else {
            self.sequence(t, ty, &desc);
            self.cols.push((t, col));
        }
    }

    /// Flush the reports held back for a run of invalid blocks that ended with the stream (fewer than `RUN_LIMIT`).
    pub fn finish(&mut self) {
        for (_, r, tt, m) in std::mem::take(&mut self.pending) {
            self.log.report(r, tt, m);
        }
    }

    /// Validity of one block (P1 .. P4, P6): true if the block is invalid.
    fn classify(&mut self, t: Ps, b: &Block, ty: BType) -> bool {
        if b.hdr != HDR_DATA && b.hdr != HDR_CTRL {
            self.bad(PcsRule::SyncHeader, t, format!("sync header bits {:02b}", b.hdr));
            return true;
        }
        if b.hdr == HDR_DATA {
            return false;
        }
        let bt = get(b.payload, 0, 8) as u8;
        let known = matches!(bt, BT_C | BT_C_O | BT_C_S | BT_O_S | BT_O_O | BT_S | BT_O_C) || BT_T.contains(&bt);
        if !known {
            self.bad(PcsRule::BlockType, t, format!("block type field {bt:02x} is reserved"));
            return true;
        }
        if ty == BType::E {
            // a known block type whose control codes or O codes are not in Table 49-1: find which
            let mut why = None;
            let cc_at: Vec<u32> = match bt {
                BT_C => (0..8).map(|i| 8 + 7 * i).collect(),
                BT_C_O | BT_C_S => (0..4).map(|i| 8 + 7 * i).collect(),
                BT_O_C => (0..4).map(|i| 36 + 7 * i).collect(),
                x if BT_T.contains(&x) => {
                    let tt = BT_T.iter().position(|&y| y == x).unwrap() as u32;
                    (0..7 - tt).map(|i| 8 + 8 * tt + (7 - tt) + 7 * i).collect()
                }
                _ => vec![],
            };
            for at in cc_at {
                let c = get(b.payload, at, 7) as u8;
                if c_char(c).is_none() || (bt == BT_C && c == 0x1E) {
                    why = Some((PcsRule::ControlCode, format!("control code {c:02x} in a {bt:02x} block")));
                }
            }
            let o_at: Vec<u32> = match bt {
                BT_C_O => vec![36],
                BT_O_C | BT_O_S => vec![32],
                BT_O_O => vec![32, 36],
                _ => vec![],
            };
            for at in o_at {
                if get(b.payload, at, 4) != 0 {
                    why = Some((PcsRule::OrderedSet, format!("O code {:x} in a {bt:02x} block", get(b.payload, at, 4))));
                }
            }
            if let Some((r, m)) = why {
                self.bad(r, t, m);
                return true;
            }
        }
        // the blank bit fields are sent as zero (49.2.4.3)
        let blank: Option<(u32, u32)> = match bt {
            BT_C_S | BT_O_S => Some((36, 4)),
            x if BT_T.contains(&x) => {
                let tt = BT_T.iter().position(|&y| y == x).unwrap() as u32;
                Some((8 + 8 * tt, 7 - tt))
            }
            _ => None,
        };
        if let Some((at, w)) = blank
            && w > 0
            && get(b.payload, at, w) != 0
        {
            self.bad(PcsRule::Reserved, t, format!("blank field of a {bt:02x} block is {:x}", get(b.payload, at, w)));
            return true;
        }
        false
    }

    /// Block sequence (P5), the transmit state diagram of Figure 49-16 on block types.
    fn sequence(&mut self, t: Ps, ty: BType, b: &Block) {
        if self.unsynced {
            // after an invalid block the state is unknown until the next block that cannot be inside a frame
            if ty == BType::C || ty == BType::S {
                self.unsynced = false;
            } else {
                return;
            }
        }
        let bad = |s: &mut Self, why: &str| s.log.report(PcsRule::BlockSequence, t, why.to_string());
        match (self.in_frame, ty) {
            (false, BType::D) => bad(self, "data block outside a frame"),
            (false, BType::T) => bad(self, "terminate block outside a frame"),
            (false, BType::S) => self.in_frame = true,
            (true, BType::S) => bad(self, "start block inside a frame"),
            (true, BType::C) => {
                bad(self, "control block inside a frame");
                self.in_frame = false;
            }
            (true, BType::T) => self.in_frame = false,
            _ => {}
        }
        // a T block is followed by a control block: data or another T after it is "outside a frame" above (49.2.4.9)
        self.after_t = ty == BType::T;
        let _ = (b, self.after_t);
    }
}

impl Default for PcsChecker {
    fn default() -> Self {
        PcsChecker::new()
    }
}

/// The square wave test pattern (49.2.8): `len` bits of n ones followed by n zeros, n between 4 and 11 inclusive.
pub fn square_wave(n: usize, len: usize) -> Vec<bool> {
    assert!((4..=11).contains(&n), "the square wave half period is 4 to 11 bits");
    (0..len).map(|i| (i / n).is_multiple_of(2)).collect()
}
