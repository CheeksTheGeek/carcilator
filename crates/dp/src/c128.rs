// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! 128b/132b channel coding at the 32-bit link symbol level (DP2 3.5.2): PHY sync symbols, the control data indicator (CDI) of each super symbol (four symbols), the per-lane
//! scrambler, 128b/132b_TPS1 and TPS2, and the idle stream after link training. RS(198,194) FEC, pre-coding and the 1-bit CDI / padding of the FEC frame are not modelled
//! (README section 11): the symbol stream here is the stream between the scrambler and the FEC block.

use crate::rules::Rule;
use crate::sink::Pat;
use crate::sym::Scr128;

pub const LT_RESET: u32 = 0x33cc_cccc;
pub const POST_LT_RESET: u32 = 0x33f0_f0f0;
pub const SYNC_LT: u32 = 0x333c_3c3c;
/// 128b/132b_TPS1 (a transition on every serial bit, `1010...` with the first bit transmitted being bit 0: defined here).
pub const TPS1: u32 = 0x5555_5555;
/// XY values of Table 3-22 (2nd, 3rd, 4th symbol control: bits 0, 1, 2 of the index into this list is not used; the byte is the table value).
pub const XY: [(u8, [bool; 3]); 8] = [
    (0x54, [false, false, false]),
    (0x5e, [true, false, false]),
    (0xaa, [false, true, false]),
    (0x22, [true, true, false]),
    (0xab, [false, false, true]),
    (0xff, [true, false, true]),
    (0x55, [false, true, true]),
    (0x89, [true, true, true]),
];

pub fn xy_of(ctl: [bool; 3]) -> u8 {
    XY.iter().find(|x| x.1 == ctl).unwrap().0
}

/// Control link symbol values (Table 3-21).
pub const C_BS: u8 = 0b0010;
pub const C_EOC: u8 = 0b0011;
pub const C_SE: u8 = 0b0101;
pub const C_SS: u8 = 0b0110;
pub const C_SF: u8 = 0b0111;
pub const C_BE: u8 = 0b1000;
pub const C_VCPF: u8 = 0b1001;
pub const C_LLCP: u8 = 0b1010;
pub const C_FILL: u8 = 0b1011;

pub fn ctl_defined(v: u8) -> bool {
    matches!(v, C_BS | C_EOC | C_SE | C_SS | C_SF | C_BE | C_VCPF | C_LLCP | C_FILL)
}

/// A control link symbol (Figure 3-32): byte 0 = value | type vector << 4, byte 1 = ~byte 0, byte 2 = byte 0, byte 3 = ~byte 0.
pub fn ctl_sym(value: u8, vector: u8) -> u32 {
    let b0 = u32::from(value & 15 | (vector & 15) << 4);
    b0 | (!b0 & 0xff) << 8 | b0 << 16 | (!b0 & 0xff) << 24
}

pub fn is_ctl_fmt(v: u32) -> bool {
    let b = v.to_le_bytes();
    b[1] == !b[0] && b[3] == !b[2] && b[2] == b[0]
}

/// A 32-bit lane symbol and, on the first symbol of a super symbol, its CDI field (4 bits 0011b / 1100b during training, 1 bit afterwards).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct W {
    pub v: u32,
    pub cdi: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode128 {
    Off,
    Tps1,
    Tps2,
    Idle,
    /// Link layer cycles from `Enc128::video` mapped to the PHY (lane conversion, sync symbols, intra-super-symbol shifting, scrambling; DP2 3.5.2.7 .. 3.5.2.10).
    Video,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Fault128 {
    #[default]
    None,
    /// The second sync of TPS2 is LT_SCRAMBLER_RESET instead of PHY_SYNC_ONLY (G3).
    ResetEarly,
    /// A sync symbol 33CCCCCDh (G1).
    BadSync,
    /// The sync interval is 380 symbols (G2).
    ShortFrame,
    /// A wrong CDI on one super symbol (G4).
    BadCdi,
    /// A control symbol whose byte 1 is not the inverse of byte 0 (G5).
    BadCtl,
    /// XY of the first idle sync claims control symbols (G6).
    BadXy,
    /// A non-zero data symbol in TPS2 (G7).
    DataNonZero,
    /// Lane 1 is one symbol late (G9).
    Skew,
    /// Video: the type vector of the first super symbol that starts with a control symbol followed by a data symbol claims the data symbol is control too (G6).
    VidVector,
    /// Video: CDI 0 on the first super symbol that starts with a control symbol (G4).
    VidCdiZero,
    /// Video: lane 1 carries a data symbol in the first Active Video Fill cycle (G11).
    VidLaneMix,
    /// TPS1 is 55555557h (G10).
    BadTps1,
}

pub struct Enc128 {
    pub lanes: usize,
    mode: Mode128,
    next_mode: Option<Mode128>,
    scr: [Scr128; 4],
    pos: u64,
    sync_k: u64,
    ending: bool,
    post: bool,
    pub fault: Fault128,
    /// The PHY logical frame length in link symbols (384, DP2 3.5.2.4; a test hook).
    pub frame: u64,
    delay: [Option<W>; 4],
    q: std::collections::VecDeque<[W; 4]>,
    fault_done: bool,
    fired: bool,
    ss_n: u64,
    /// Link layer cycles of the `Video` mode, consumed as the super symbols need them.
    pub video: std::collections::VecDeque<crate::v128::C>,
    lq: [std::collections::VecDeque<(bool, u32)>; 4],
}

impl Enc128 {
    pub fn new(lanes: usize) -> Enc128 {
        Enc128 {
            lanes,
            mode: Mode128::Off,
            next_mode: None,
            scr: std::array::from_fn(|l| Scr128::new(l as u8)),
            pos: 0,
            sync_k: 0,
            ending: false,
            post: false,
            fault: Fault128::None,
            frame: 384,
            delay: [None; 4],
            q: Default::default(),
            fault_done: false,
            fired: false,
            ss_n: 0,
            video: Default::default(),
            lq: Default::default(),
        }
    }

    pub fn mode(&self) -> Mode128 {
        self.mode
    }

    pub fn set_mode(&mut self, m: Mode128) {
        if m == self.mode {
            return;
        }
        if self.mode == Mode128::Tps2 && m == Mode128::Idle {
            // the training pattern ends at the next sync position with POST_LT_SCRAMBLER_RESET
            self.ending = true;
            return;
        }
        if self.mode == Mode128::Idle && m == Mode128::Video {
            // the stream goes on (sync position, scrambler state); video starts at the next super symbol
            self.mode = m;
            return;
        }
        self.apply(m);
    }

    fn apply(&mut self, m: Mode128) {
        self.mode = m;
        self.ending = false;
        self.pos = 0;
        self.sync_k = 0;
        self.fault_done = false;
        if m == Mode128::Tps2 {
            self.post = false;
        }
        self.next_mode = None;
    }

    /// The next cycle: one 32-bit symbol per lane.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> [W; 4] {
        let mut out = [W::default(); 4];
        if self.mode == Mode128::Off {
            return out;
        }
        if self.mode == Mode128::Tps1 {
            let v = if self.fault == Fault128::BadTps1 { 0x5555_5557 } else { TPS1 };
            return [W { v, cdi: None }; 4];
        }
        if self.q.is_empty() {
            self.super_symbol();
        }
        let c = self.q.pop_front().unwrap();
        for l in 0..self.lanes {
            let w = c[l];
            // lane skew fault: lane 1 one symbol late
            if self.fault == Fault128::Skew && l == 1 {
                out[1] = self.delay[1].replace(w).unwrap_or_default();
            } else {
                out[l] = w;
            }
        }
        out
    }

    /// Expand link layer cycles into the per-lane link symbol queues until every lane has `need` symbols (lane conversion, DP2 3.5.2.7).
    fn fill(&mut self, need: usize) {
        use crate::v128::{C, ctl};
        let nl = self.lanes;
        let r = 4 / nl;
        while self.lq[0].len() < need {
            let c = self.video.pop_front().expect("Enc128 video mode: no link layer cycles queued");
            for sub in 0..r {
                for p in 0..nl {
                    let ll = p + nl * sub;
                    let sym = match c {
                        C::Ctl(v) => {
                            if self.fault == Fault128::VidLaneMix && !self.fired && v == ctl::AVF && p == 1 {
                                self.fired = true;
                                (false, 0)
                            } else {
                                (true, u32::from(v))
                            }
                        }
                        C::Data(w) => (false, w[ll]),
                    };
                    self.lq[p].push_back(sym);
                }
            }
        }
    }

    /// One super symbol of the `Video` mode: the sync symbol at the PHY frame start, link symbols in the other slots, the shift of the nearest control symbol to the front of a
    /// super symbol that has control symbols but no sync symbol (the type vector then tells the types before the shift), the scrambler per lane in transmitted order.
    #[allow(clippy::needless_range_loop)]
    fn video_super(&mut self) {
        let nl = self.lanes;
        let sync_here = self.pos.is_multiple_of(self.frame);
        self.fill(4);
        let mut slot = [[(false, 0u32); 4]; 4];
        for i in 0..4 {
            if i == 0 && sync_here {
                continue;
            }
            for l in 0..nl {
                slot[l][i] = self.lq[l].pop_front().expect("filled");
            }
        }
        let xy = if sync_here { xy_of([slot[0][1].0, slot[0][2].0, slot[0][3].0]) } else { 0 };
        let mut rows = [[W::default(); 4]; 4];
        let mut fire_cdi = false;
        for l in 0..nl {
            let t: [bool; 4] = std::array::from_fn(|i| !(sync_here && i == 0) && slot[l][i].0);
            let any = t.iter().any(|&x| x);
            let mut order = [0usize, 1, 2, 3];
            let mut vec = t.iter().enumerate().fold(0u8, |a, (i, &x)| a | u8::from(x) << i);
            if !sync_here && any && !t[0] {
                let j = t.iter().position(|&x| x).unwrap_or(0);
                order = match j {
                    1 => [1, 0, 2, 3],
                    2 => [2, 0, 1, 3],
                    _ => [3, 0, 1, 2],
                };
            }
            if self.fault == Fault128::VidVector && !self.fired && l == 0 && !sync_here && t[0] && !t[1] {
                vec |= 0b0010;
                self.fired = true;
            }
            if self.fault == Fault128::VidCdiZero && !self.fired && l == 0 && !sync_here && t[0] {
                fire_cdi = true;
                self.fired = true;
            }
            let cdi = u8::from(sync_here || any) & !u8::from(fire_cdi);
            for (p, &src) in order.iter().enumerate() {
                let raw = if sync_here && p == 0 {
                    let k = self.sync_k;
                    if k.is_multiple_of(64) { u32::from(xy) << 24 | 0x11_1111 } else { u32::from(xy) << 24 | 0x44_4444 }
                } else if slot[l][src].0 {
                    ctl_sym((slot[l][src].1 & 15) as u8, vec)
                } else {
                    slot[l][src].1
                };
                let sc = &mut self.scr[l];
                let v = if sync_here && p == 0 {
                    if raw & 0xff_ffff == 0x11_1111 { sc.reset() } else { sc.advance() }
                    raw
                } else {
                    sc.apply(raw)
                };
                rows[p][l] = W { v, cdi: if p == 0 { Some(cdi) } else { None } };
            }
        }
        if sync_here {
            self.sync_k += 1;
        }
        self.pos += 4;
        self.q.extend(rows);
    }

    /// Generate one super symbol (four cycles) and queue it.
    #[allow(clippy::needless_range_loop)]
    fn super_symbol(&mut self) {
        if self.mode == Mode128::Video {
            self.video_super();
            return;
        }
        let sync_here = if self.fault == Fault128::ShortFrame && self.pos >= 384 { (self.pos - 384).is_multiple_of(380) } else { self.pos.is_multiple_of(self.frame) };
        let post_lt = self.post;
        let mut rows: Vec<[W; 4]> = Vec::new();
        let mut ctl_super = false;
        let mut types = [false; 4];
        if self.mode == Mode128::Idle && !sync_here && !post_lt {
            // post-LT cannot be reached without the POST_LT sync: start with it
        }
        if !sync_here && self.mode == Mode128::Idle && self.pos > 0 {
            self.ss_n += 1;
            ctl_super = self.ss_n.is_multiple_of(8);
        }
        if ctl_super {
            types = [true; 4];
        }
        // the symbols of this super symbol on lane 0 (the lanes carry the same logical content)
        let bad_xy = self.fault == Fault128::BadXy && !self.fired && self.sync_k > 0 && sync_here && self.mode == Mode128::Idle;
        for i in 0..4 {
            let mut lane_syms = [0u32; 4];
            let mut cdi = None;
            for l in 0..self.lanes {
                let sc = &mut self.scr[l];
                let v: u32;
                if i == 0 && sync_here {
                    let k = self.sync_k;
                    let raw = if self.mode == Mode128::Tps2 {
                        if self.ending {
                            POST_LT_RESET
                        } else if k == 0 || k.is_multiple_of(16) || (self.fault == Fault128::ResetEarly && k == 1) {
                            LT_RESET
                        } else if self.fault == Fault128::BadSync && k == 2 {
                            0x33cc_cccd
                        } else {
                            SYNC_LT
                        }
                    } else if k == 0 {
                        POST_LT_RESET
                    } else {
                        let xy: u8 = if bad_xy { 0x5e } else { 0x54 };
                        if k.is_multiple_of(64) { u32::from(xy) << 24 | 0x11_1111 } else { u32::from(xy) << 24 | 0x44_4444 }
                    };
                    match raw {
                        LT_RESET | POST_LT_RESET => sc.reset(),
                        x if x & 0xff_ffff == 0x11_1111 => sc.reset(),
                        _ => sc.advance(),
                    }
                    v = raw;
                } else if types[i] {
                    let val = [C_SF, C_SF, C_SF, C_SF][i];
                    let vec = if i == 0 { 0b1111 } else { 0 };
                    let mut s = ctl_sym(val, vec);
                    if self.fault == Fault128::BadCtl && !self.fired && i == 0 {
                        s ^= 0x0000_0100;
                        self.fired = true;
                    }
                    v = sc.apply(s);
                } else {
                    let d = if self.fault == Fault128::DataNonZero && self.mode == Mode128::Tps2 && self.pos == 40 + i as u64 { 0x5a5a_5a5a } else { 0 };
                    v = sc.apply(d);
                }
                lane_syms[l] = v;
                if i == 0 {
                    let lt = self.mode == Mode128::Tps2;
                    let anything = sync_here || ctl_super;
                    cdi = Some(if lt { if anything { 0xc } else { 0x3 } } else { u8::from(anything) });
                    if self.fault == Fault128::BadCdi && self.mode == Mode128::Tps2 && self.pos == 8 {
                        cdi = Some(if lt { 0xc } else { 1 });
                    }
                }
            }
            let mut row = [W::default(); 4];
            for l in 0..self.lanes {
                row[l] = W { v: lane_syms[l], cdi: if i == 0 { cdi } else { None } };
            }
            rows.push(row);
            self.pos += 1;
        }
        if bad_xy {
            self.fired = true;
        }
        if sync_here {
            self.sync_k += 1;
            if self.mode == Mode128::Tps2 && self.ending {
                self.post = true;
                self.sync_k = 1;
                self.mode = Mode128::Idle;
                self.ending = false;
                self.pos = 4;
            }
        }
        if ctl_super || sync_here {
            self.fault_done = true;
        }
        self.q.extend(rows);
    }
}

/// The receiver of one 128b/132b link: sync detection, descrambling, CDI / symbol type checks. Violations are reported as rules `G*`.
pub struct Rx128 {
    pub lanes: usize,
    scr: [Scr128; 4],
    pub pat: Pat,
    pub aligned: bool,
    started: bool,
    pos: u64,
    sync_k: u64,
    post: bool,
    tps1_run: u32,
    super_buf: Vec<[W; 4]>,
    sd: [u32; 4],
    /// The descrambled words of every lane and slot of the super symbol being received (sync symbols as received).
    sdl: [[u32; 4]; 4],
    sd_sync: [bool; 4],
    out: Vec<SuperOut>,
    /// Keep the typed super symbols for `take_out` (the checker does; a second receiver that only tracks the pattern does not).
    pub collect: bool,
    scr_ok: bool,
    super_lt: bool,
    skewed: bool,
    viol: Vec<(Rule, String)>,
    pub data_syms: u64,
    pub syncs: u64,
    pub ctl_syms: u64,
}

pub fn looks_sync(v: u32) -> bool {
    matches!(v, LT_RESET | POST_LT_RESET | SYNC_LT) || ((v & 0xff_ffff == 0x44_4444 || v & 0xff_ffff == 0x11_1111) && XY.iter().any(|x| u32::from(x.0) == v >> 24))
}

/// A symbol one to three bit flips away from a valid PHY sync symbol is a corrupted sync symbol (scrambled data hits this with probability about 1e-6).
fn sync_like(v: u32) -> bool {
    let mut all = vec![LT_RESET, POST_LT_RESET, SYNC_LT];
    for x in XY {
        all.push(u32::from(x.0) << 24 | 0x44_4444);
        all.push(u32::from(x.0) << 24 | 0x11_1111);
    }
    all.iter().any(|s| (1..=3).contains(&(s ^ v).count_ones()))
}

impl Rx128 {
    pub fn new(lanes: usize) -> Rx128 {
        Rx128 {
            lanes,
            scr: std::array::from_fn(|l| Scr128::new(l as u8)),
            pat: Pat::None,
            aligned: false,
            started: false,
            pos: 0,
            sync_k: 0,
            post: false,
            tps1_run: 0,
            super_buf: vec![],
            sd: [0; 4],
            sdl: [[0; 4]; 4],
            sd_sync: [false; 4],
            out: vec![],
            collect: false,
            scr_ok: true,
            super_lt: true,
            skewed: false,
            viol: vec![],
            data_syms: 0,
            syncs: 0,
            ctl_syms: 0,
        }
    }

    pub fn take_viol(&mut self) -> Vec<(Rule, String)> {
        std::mem::take(&mut self.viol)
    }

    /// The super symbols received after link training (reverse-shifted, with the symbol types), for the link layer decoder (`v128::LinkRx`).
    pub fn take_out(&mut self) -> Vec<SuperOut> {
        std::mem::take(&mut self.out)
    }

    fn v(&mut self, r: Rule, m: String) {
        self.viol.push((r, m));
    }

    pub fn push(&mut self, c: [W; 4]) {
        let n = self.lanes;
        // 128b/132b_TPS1: the constant on all lanes
        let near = |v: u32| (1..=2).contains(&(v ^ TPS1).count_ones());
        if (0..n).all(|l| c[l].v == c[0].v) && near(c[0].v) && !self.started {
            self.v(Rule::Tps1Pattern, format!("TPS1 symbol {:08x}", c[0].v));
            self.pat = Pat::T128_1;
            self.tps1_run = 4;
            return;
        }
        if (0..n).all(|l| c[l].v == TPS1) {
            self.tps1_run += 1;
            self.skewed = false;
            if self.tps1_run >= 4 {
                self.pat = Pat::T128_1;
                self.started = false;
                self.post = false;
                self.aligned = false;
                self.pos = 0;
                self.sync_k = 0;
                self.super_buf.clear();
                for l in 0..n {
                    self.scr[l].reset();
                }
            }
            return;
        }
        if self.skewed {
            return;
        }
        if self.pat == Pat::T128_1 && self.tps1_run > 0 && !self.started {
            if c[0].v & 0xffff_fff0 == 0xaaaa_aaa0 || c[0].v & 0xffff_fff0 == 0x5555_5550 {
                self.v(Rule::Tps1Pattern, format!("TPS1 symbol {:08x}", c[0].v));
                return;
            }
            self.started = true;
            self.pos = 0;
        }
        self.tps1_run = 0;
        if !self.started {
            return;
        }
        if self.pos.is_multiple_of(4) {
            self.super_lt = !self.post;
        }
        // sync symbols per lane
        let at_sync = self.pos.is_multiple_of(crate::mutation::limu("G_frame", 384));
        self.sd_sync[(self.pos % 4) as usize] = false;
        let syncs: Vec<bool> = (0..n).map(|l| looks_sync(c[l].v)).collect();
        let sync_like_any = (0..n).any(|l| sync_like(c[l].v));
        let any = syncs.iter().any(|&s| s);
        let all = syncs.iter().all(|&s| s);
        if any && !all {
            self.v(Rule::NoSkew128, format!("sync symbols on lanes {:?} only (cycle {})", syncs, self.pos));
            self.skewed = true;
            if self.pat != Pat::N128 {
                self.pat = Pat::T128_2;
            }
            return;
        }
        self.aligned = true;
        let v0 = c[0].v;
        if at_sync {
            if !all {
                if (0..n).any(|l| sync_like(c[l].v)) {
                    self.v(Rule::SyncSymbol, format!("sync symbol {v0:08x}"));
                    self.sd_sync[(self.pos % 4) as usize] = true;
                    self.sync_k += 1;
                } else {
                    self.v(Rule::SyncInterval, format!("no PHY sync symbol at symbol {}", self.pos));
                }
            } else {
                self.handle_sync(c);
            }
        } else if all {
            self.v(Rule::SyncInterval, format!("sync symbol {v0:08x} at symbol {} of the frame", self.pos % crate::mutation::limu("G_frame", 384)));
            self.handle_sync(c);
        } else {
            self.symbol(c);
        }
        if at_sync && !all && !sync_like_any {
            // a missing sync symbol: the symbol is data (the report above is the violation)
            self.symbol(c);
        } else if at_sync && !all {
            for l in 0..n {
                let _ = self.scr[l].next_mask();
            }
        }
        // super symbol completion
        if self.pos.is_multiple_of(4) {
            self.super_buf.clear();
        }
        self.super_buf.push(c);
        if self.super_buf.len() == 4 {
            self.check_super();
            self.super_buf.clear();
        }
        self.pos += 1;
    }

    #[allow(clippy::needless_range_loop)]
    fn handle_sync(&mut self, c: [W; 4]) {
        let n = self.lanes;
        let v = c[0].v;
        let i = (self.pos % 4) as usize;
        self.sd[i] = v;
        self.sd_sync[i] = true;
        for l in 0..n {
            self.sdl[l][i] = c[l].v;
        }
        if (1..n).any(|l| c[l].v != v) {
            self.v(Rule::SyncSymbol, "sync symbols differ between lanes".into());
        }
        self.syncs += 1;
        let k = self.sync_k;
        if !self.post {
            let want = if k == 0 || k.is_multiple_of(16) { LT_RESET } else { SYNC_LT };
            if v == POST_LT_RESET {
                self.post = true;
                self.pat = Pat::N128;
                self.sync_k = 0;
                for l in 0..n {
                    self.scr[l].reset();
                }
                return;
            }
            if v != want {
                self.v(Rule::LtScramblerReset, format!("sync {k} of the training pattern is {v:08x}, {want:08x} expected"));
            }
            self.pat = Pat::T128_2;
        } else {
            let xy_ok = v & 0xff_ffff == if (k + 1).is_multiple_of(64) { 0x11_1111 } else { 0x44_4444 };
            if !xy_ok && !(v & 0xff_ffff == 0x44_4444 || v & 0xff_ffff == 0x11_1111) {
                self.v(Rule::SyncSymbol, format!("sync {v:08x} after training"));
            }
        }
        for (l, w) in c.iter().enumerate().take(n) {
            match w.v {
                LT_RESET | POST_LT_RESET => self.scr[l].reset(),
                x if x & 0xff_ffff == 0x11_1111 => self.scr[l].reset(),
                _ => self.scr[l].advance(),
            }
        }
        self.sync_k += 1;
    }

    fn symbol(&mut self, c: [W; 4]) {
        let n = self.lanes;
        let lt = self.super_lt;
        let i = (self.pos % 4) as usize;
        for (l, w) in c.iter().enumerate().take(n) {
            let d = self.scr[l].apply(w.v);
            self.sdl[l][i] = d;
            if l == 0 {
                self.sd[i] = d;
                self.sd_sync[i] = false;
                // during training the symbols are judged here (data symbols are zero); after it `check_super` types every symbol from the CDI, the type vector or the sync XY
                if lt {
                    if d == 0 {
                        self.data_syms += 1;
                    } else {
                        self.v(Rule::LtDataZero, format!("data symbol {d:08x} in 128b/132b_TPS2 (00000000h expected)"));
                    }
                }
            } else if self.scr_ok && d != self.sd[i] && lt {
                self.v(Rule::LtDataZero, format!("lane {l} data symbol {d:08x}"));
            }
        }
    }

    #[allow(clippy::needless_range_loop)]
    fn check_super(&mut self) {
        let lt = self.super_lt;
        let Some(cdi) = self.super_buf[0][0].cdi else { return };
        let ctl: [bool; 4] = std::array::from_fn(|i| !self.sd_sync[i] && is_ctl_fmt(self.sd[i]));
        let any = self.sd_sync[0] || ctl.iter().any(|&x| x);
        let want = if lt { if any { 0xc } else { 0x3 } } else { u8::from(any) };
        if cdi != want {
            self.v(Rule::CdiField, format!("CDI {cdi:x} for a super symbol that {} (expected {want:x})", if any { "has a sync or control symbol" } else { "has four data symbols" }));
        }
        if self.sd_sync[0] {
            // XY of the sync symbol against the types of symbols 2..4 (a claimed control symbol must have the control format and a claimed data symbol must not)
            let xy = (self.sd[0] >> 24) as u8;
            if let Some(e) = XY.iter().find(|e| e.0 == xy)
                && e.1 != [ctl[1], ctl[2], ctl[3]]
            {
                self.v(Rule::SymbolTypeVector, format!("sync XY {xy:02x} against symbol types {:?}", &ctl[1..]));
            }
        }
        if lt {
            return;
        }
        // ---- after link training: the types of the four symbols of every lane, the intra-super-symbol reverse shift (DP2 3.5.2.9) ----
        let n = self.lanes;
        let sync = self.sd_sync[0];
        let mut o = SuperOut { sync, w: [[0; 4]; 4], ctl: [[false; 4]; 4] };
        for l in 0..n {
            let sw = self.sdl[l];
            let cdi = self.super_buf[0][l].cdi.unwrap_or(cdi);
            if sync {
                // symbol 0 is the sync symbol (no type); the XY of lane 0 gives the types of 1..3
                o.w[l] = sw;
                let xy = (self.sdl[0][0] >> 24) as u8;
                let claimed = XY.iter().find(|e| e.0 == xy).map_or([false; 3], |e| e.1);
                for i in 1..4 {
                    o.ctl[l][i] = if l == 0 { claimed[i - 1] && is_ctl_fmt(sw[i]) } else { is_ctl_fmt(sw[i]) };
                }
                if l == 0 {
                    for i in 1..4 {
                        if claimed[i - 1] && is_ctl_fmt(sw[i]) && !ctl_defined((sw[i] & 15) as u8) {
                            self.v(Rule::ControlSymbolFormat, format!("control symbol value {:x}", sw[i] & 15));
                        }
                    }
                }
                continue;
            }
            if cdi == 0 {
                o.w[l] = sw;
                o.ctl[l] = std::array::from_fn(|i| is_ctl_fmt(sw[i]));
                continue;
            }
            // CDI = 1: the first symbol is the control symbol that was shifted to the front; its type vector gives the types before the shift (bit i = symbol i)
            if !sw.iter().any(|&x| is_ctl_fmt(x)) {
                // no control symbol at all: the CDI is wrong (reported above), the symbols are data
                o.w[l] = sw;
                continue;
            }
            let first_ok = is_ctl_fmt(sw[0]);
            if !first_ok && l == 0 {
                self.v(Rule::ControlSymbolFormat, format!("first symbol {:08x} of a CDI = 1 super symbol is not a control link symbol", sw[0]));
            }
            let vec = (sw[0] >> 4) as u8 & 15;
            if vec == 0 {
                if l == 0 && first_ok {
                    self.v(Rule::SymbolTypeVector, "type vector 0000b in a CDI = 1 super symbol".into());
                }
                o.w[l] = sw;
                o.ctl[l] = std::array::from_fn(|i| is_ctl_fmt(sw[i]));
                continue;
            }
            let j = vec.trailing_zeros() as usize;
            // reverse shift: the symbol at the front goes back to position j, the ones before it move up by one place
            let mut w = [0u32; 4];
            w[j] = sw[0];
            for i in 0..4 {
                if i < j {
                    w[i] = sw[i + 1];
                } else if i > j {
                    w[i] = sw[i];
                }
            }
            let fmt: [bool; 4] = std::array::from_fn(|i| is_ctl_fmt(w[i]));
            let mut bad = false;
            for i in 0..4 {
                if i != j && (vec >> i) & 1 != u8::from(fmt[i]) {
                    bad = true;
                }
            }
            if bad && l == 0 {
                self.v(Rule::SymbolTypeVector, format!("type vector {vec:04b} against symbol types {fmt:?}"));
            }
            o.w[l] = w;
            // a vector that disagrees with the formats is reported once; the symbol types then follow the formats (slot j is the control symbol that carried the vector)
            o.ctl[l] = std::array::from_fn(|i| if i == j { true } else if bad { fmt[i] } else { (vec >> i) & 1 != 0 });
            if l == 0 && !bad {
                for i in 0..4 {
                    if o.ctl[0][i] && i != j && !ctl_defined((w[i] & 15) as u8) || i == j && first_ok && !ctl_defined((w[i] & 15) as u8) {
                        self.v(Rule::ControlSymbolFormat, format!("control symbol value {:x}", w[i] & 15));
                    }
                }
            }
        }
        for i in 0..4 {
            if !(sync && i == 0) {
                if o.ctl[0][i] {
                    self.ctl_syms += 1;
                } else {
                    self.data_syms += 1;
                }
            }
        }
        if self.collect {
            self.out.push(o);
        }
    }
}

/// One super symbol after training, as the link layer sees it: per lane the four 32-bit symbols in link order (reverse-shifted) and their types (`ctl`); with `sync` symbol 0 of
/// every lane is the PHY sync symbol and not a link symbol.
#[derive(Clone, Copy, Debug)]
pub struct SuperOut {
    pub sync: bool,
    pub w: [[u32; 4]; 4],
    pub ctl: [[bool; 4]; 4],
}
