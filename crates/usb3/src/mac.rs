// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Gen 1x1 MAC: LTSSM (USB 3.2 7.5) and link layer (7.2) of one port, one symbol per tick (2000 ps). The same code is the downstream (host) and the upstream
//! (device) port. Interface to the line: per tick one [`Item`] each way (electrical idle, an LFPS tick, or one 8b/10b-decoded symbol, scrambling done here);
//! `far_term` is the receiver-detect answer. Interface to the protocol layer: [`Mac::send`], [`Mac::poll_rx`], [`Mac::request_ux`].
//! Not modelled (README section 9): Compliance Mode, Loopback, Warm Reset, SuperSpeedPlus.

use crate::code::*;
use crate::hdr::*;
use crate::neg::*;
use crate::sym::*;
use crate::lanes::{LaneRx, LaneTx};
use crate::lanes2::{LaneRx2, LaneTx2};
use crate::sym2::{SymRx2, SymTx2};
use std::collections::VecDeque;

mod loopback;
pub use loopback::{Cmd as LbCmd, LoopState};

/// Symbol time: 10 bits at 5 Gb/s (ps).
pub const TICK_PS: u64 = 2000;
/// Convert nanoseconds / microseconds / milliseconds to ticks.
pub const fn us(n: u64) -> u64 {
    n * 500
}
pub const fn ms(n: u64) -> u64 {
    n * 500_000
}

/// Gen 2 symbol time (ps): 132 bits per 16-symbol block at 10 Gb/s (README section 8, defined here).
pub const G2_TICK_PS: u64 = 825;
pub const fn us2(n: u64) -> u64 {
    n * 1_000_000 / G2_TICK_PS
}
pub const fn ms2(n: u64) -> u64 {
    n * 1_000_000_000 / G2_TICK_PS
}

/// The transmit serializer of either generation behind one interface.
pub struct TxAny {
    pub g1: SymTx,
    pub g2: SymTx2,
    pub gen2: bool,
    /// Dual-lane operation (Gen 1x2, Gen 2x2): the units go through the lane layer, `pop2` takes the two lane symbols of a tick.
    pub x2: bool,
    pub lt: LaneTx,
    pub lt2: LaneTx2,
}

impl TxAny {
    pub fn with_lanes(gen2: bool, x2: bool) -> TxAny {
        TxAny { g1: SymTx::default(), g2: SymTx2::default(), gen2, x2, lt: LaneTx::new(), lt2: LaneTx2::new() }
    }
    pub fn is_empty(&self) -> bool {
        if self.x2 && self.gen2 {
            self.lt2.is_empty()
        } else if self.x2 {
            self.lt.is_empty()
        } else if self.gen2 {
            self.g2.is_empty()
        } else {
            self.g1.is_empty()
        }
    }
    pub fn clear(&mut self) {
        if self.x2 && self.gen2 {
            self.lt2.clear()
        } else if self.x2 {
            self.lt.clear()
        } else if self.gen2 {
            self.g2.clear()
        } else {
            self.g1.clear()
        }
    }
    pub fn ts(&mut self, two: bool, linkfn: u8) {
        if self.x2 && self.gen2 { self.lt2.ts(two, linkfn) } else if self.x2 { self.lt.ts(two, linkfn) } else if self.gen2 { self.g2.ts(two, linkfn) } else { self.g1.ts(two, linkfn) }
    }
    pub fn tseq(&mut self) {
        if self.x2 && self.gen2 { self.lt2.tseq() } else if self.x2 { self.lt.tseq() } else if self.gen2 { self.g2.tseq() } else { self.g1.tseq() }
    }
    pub fn skp(&mut self) {
        if self.x2 && self.gen2 { self.lt2.skp() } else if self.x2 { self.lt.skp() } else if self.gen2 { self.g2.skp() } else { self.g1.skp() }
    }
    pub fn idle(&mut self) {
        if self.x2 && self.gen2 { self.lt2.idle() } else if self.x2 { self.lt.idle() } else if self.gen2 { self.g2.idle() } else { self.g1.idle() }
    }
    pub fn hp(&mut self, b: &[u8; 16]) {
        if self.x2 && self.gen2 { self.lt2.hp(b) } else if self.x2 { self.lt.hp(b) } else if self.gen2 { self.g2.hp(b) } else { self.g1.hp(b) }
    }
    /// A data packet header (Gen 2: DPHSTART and the length replica).
    pub fn dph(&mut self, b: &[u8; 16], len: u16) {
        if self.x2 && self.gen2 { self.lt2.dph(b, len) } else if self.x2 { self.lt.hp(b) } else if self.gen2 { self.g2.dph(b, len) } else { self.g1.hp(b) }
    }
    pub fn lc(&mut self, w: u16) {
        if self.x2 && self.gen2 { self.lt2.lc(w) } else if self.x2 { self.lt.lc(w) } else if self.gen2 { self.g2.lc(w) } else { self.g1.lc(w) }
    }
    pub fn dpp(&mut self, d: &[u8], crc: u32, abort: bool) {
        if self.x2 && self.gen2 { self.lt2.dpp(d, crc, abort) } else if self.x2 { self.lt.dpp(d, crc, abort) } else if self.gen2 { self.g2.dpp(d, crc, abort) } else { self.g1.dpp(d, crc, abort) }
    }
    /// A nullified data packet payload (Gen 2, 7.2.1.2.2): DPPABORT directly after the header.
    pub fn dpp_nullified(&mut self) {
        if self.x2 { self.lt2.dpp_nullified() } else if self.gen2 { self.g2.dpp_nullified() }
    }
    /// A SYNC ordered set (Gen 2 only).
    pub fn sync(&mut self) {
        if self.x2 { self.lt2.sync() } else { self.g2.sync() }
    }
    /// Gen 2: data scrambling off / on from the end of the next SDS ordered set (7.5.4.10.1, Disable Scrambling).
    pub fn want_scr_off(&mut self, off: bool) {
        self.g2.want_scr_off(off);
        self.lt2.want_scr_off(off);
    }
    /// Gen 1: data scrambling disabled / enabled (Disable Scrambling bit, from the Idle state on).
    pub fn set_scr_off1(&mut self, off: bool) {
        self.g1.set_scr_off(off);
        self.lt.set_scr_off(off);
    }
    /// An SDS ordered set (Gen 2 only).
    pub fn sds(&mut self) {
        if self.x2 { self.lt2.sds() } else { self.g2.sds() }
    }
    /// The line was idle: the Gen 2 block alignment starts afresh with the next symbol.
    pub fn restart(&mut self) {
        if self.x2 { self.lt2.restart() } else { self.g2.restart() }
    }
    pub fn pop(&mut self) -> Option<Sym> {
        if self.gen2 { self.g2.pop() } else { self.g1.pop() }
    }
    /// The two lane symbols of the next lane tick (Gen 1x2, Gen 2x2).
    pub fn pop2(&mut self) -> Option<[Sym; 2]> {
        if self.gen2 { self.lt2.pop2() } else { self.lt.pop2() }
    }
    /// The symbol popped last belongs to a SKP ordered set.
    pub fn last_skp(&self, s: Sym) -> bool {
        if self.x2 && self.gen2 { self.lt2.last_skp } else if self.gen2 { self.g2.last_skp } else { s.k && s.d == SKP }
    }
}

/// The receive parser of either generation behind one interface.
pub struct RxAny {
    pub g1: SymRx,
    pub g2: SymRx2,
    pub gen2: bool,
    /// Dual-lane operation (Gen 1x2, Gen 2x2): both lanes are de-skewed, descrambled and merged by the lane layer.
    pub x2: bool,
    pub lr: LaneRx,
    pub lr2: LaneRx2,
}

impl RxAny {
    pub fn new(gen2: bool) -> RxAny {
        RxAny::with_lanes(gen2, false)
    }
    pub fn with_lanes(gen2: bool, x2: bool) -> RxAny {
        let mut r = RxAny { g1: SymRx::default(), g2: SymRx2::default(), gen2, x2, lr: LaneRx::default(), lr2: LaneRx2::new() };
        r.lr.rx.ssp = x2;
        r
    }
    /// Gen 2: the data scrambling expected from the next SDS ordered set on.
    pub fn want_scr_off(&mut self, off: bool) {
        self.g2.want_scr_off(off);
        self.lr2.want_scr_off(off);
    }
    /// Gen 1: data scrambling expected off / on.
    pub fn set_scr_off1(&mut self, off: bool) {
        self.g1.set_scr_off(off);
        self.lr.set_scr_off(off);
    }
    pub fn reset(&mut self) {
        if self.x2 && self.gen2 {
            self.lr2.reset()
        } else if self.x2 {
            self.lr.reset()
        } else if self.gen2 {
            self.g2.reset()
        } else {
            self.g1.reset()
        }
    }
    pub fn push(&mut self, s: Sym, now: u64) {
        if self.gen2 { self.g2.push(s, now) } else { self.g1.push(s, now) }
    }
    /// One lane tick of a dual-lane line at time `t` (the parser sees `t` on lane 0 and `t` on lane 1: `LaneRx::div` is 1).
    pub fn push2(&mut self, a: Sym, b: Sym, t: u64) {
        if self.gen2 {
            self.lr2.push(0, a, t);
            self.lr2.push(1, b, t);
            self.lr2.step();
        } else {
            self.lr.push(0, a, t);
            self.lr.push(1, b, t);
            self.lr.step();
        }
    }
    /// A symbol on one lane only (the other lane is in electrical idle: Gen 2x2 lane skew at the start or end of a stream).
    pub fn push_lane(&mut self, lane: usize, s: Sym, t: u64) {
        if self.gen2 {
            self.lr2.push(lane, s, t);
            self.lr2.step();
        } else {
            self.lr.push(lane, s, t);
            self.lr.step();
        }
    }
    pub fn pop_ev(&mut self) -> Option<Ev> {
        if self.x2 && self.gen2 {
            self.lr2.pop_ev()
        } else if self.x2 {
            self.lr.rx.out.pop_front()
        } else if self.gen2 {
            self.g2.out.pop_front()
        } else {
            self.g1.out.pop_front()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Down,
    Up,
}

/// What is on the line during one symbol time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Idle,
    Lfps,
    Sym(Sym),
    /// Gen 1x2: the symbols of lane 0 and lane 1 of one lane tick (LFPS and electrical idle are on lane 0 only, 6.13.1).
    Sym2(Sym, Sym),
    /// LFPS on both lanes: a defect of the transmitter (rule `U3-W4`); a receiver sees LFPS.
    Lfps2,
    /// Gen 2x2: one lane carries a symbol, the other is in electrical idle (the head and the tail of a stream whose lanes are skewed, or the other lane's PHY still in P2).
    Sym2One(u8, Sym),
    /// Gen 2: the first symbol of a block (`Sym2(a, b)`: Gen 2x2, only `a` at Gen 2x1) whose block header(s) a line error corrupted: `mask` bits 1:0 = errors in BH0, bits 3:2 in BH1 (0 none,
    /// 1 a single-bit error that the PHY corrects, 2 an uncorrectable one: the header is invalid), USB3 7.3.12, 7.3.13. Only a channel produces it (`Link::chan`).
    Sym2Bh(Sym, Sym, u8),
}

/// Link states (7.5). Substates of Polling / Recovery / Hot Reset are separate variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum L {
    Disabled,
    Inactive,
    RxDetectQuiet,
    RxDetectActive,
    /// A downstream port signalling Warm Reset: LFPS for tReset (6.9.3, Table 6-30).
    WarmReset,
    PollLfps,
    /// Polling.LFPSPlus (7.5.4.4), Polling.PortMatch (7.5.4.5), Polling.PortConfig (7.5.4.6): SuperSpeedPlus ports only.
    PollLfpsPlus,
    PollPortMatch,
    PollPortConfig,
    PollRxEq,
    PollActive,
    PollConfig,
    PollIdle,
    U0,
    U1,
    U2,
    U3,
    RecActive,
    RecConfig,
    RecIdle,
    HotActive,
    HotExit,
    /// Loopback.Active / Loopback.Exit (7.5.11, Gen 1x1): `mac/loopback.rs`.
    LoopActive,
    LoopExit,
}

/// A low-power link state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ux {
    U1,
    U2,
    U3,
}

/// All timer values in ticks; the default is the specification value (Tables 6-30, 7-7, 7-8, 7-12).
#[derive(Clone, Debug)]
pub struct Timing {
    pub rxdetect_quiet: u64,
    pub polling_lfps_timeout: u64,
    pub tseq_sets: u32,
    pub active_timeout: u64,
    pub config_timeout: u64,
    pub idle_timeout: u64,
    pub rec_active_timeout: u64,
    pub rec_config_timeout: u64,
    pub rec_idle_timeout: u64,
    pub hot_active_timeout: u64,
    pub hot_exit_timeout: u64,
    pub u0_recovery: u64,
    pub u0l: u64,
    pub pending_hp: u64,
    pub credit_hp: u64,
    pub pm_lc: u64,
    pub pm_entry: u64,
    pub u1_min_residency: u64,
    pub ux_exit: u64,
    pub no_lfps_resp: u64,
    pub u3_no_lfps_resp: u64,
    /// U1 -> U2 inactivity timeout (0 = disabled).
    pub u2_inactivity: u64,
    /// tReset: the LFPS a downstream port sends as Warm Reset (80..120 ms, typical 100 ms) and the time an upstream port needs to detect it (tResetDelay 18..50 ms).
    pub t_reset: u64,
    pub warm_detect: u64,
    pub ping_repeat: u64,
    pub u1_ping_timeout: u64,
    pub polling_burst: u64,
    pub polling_repeat: u64,
    pub u1_exit_burst: u64,
    pub u2_exit_burst: u64,
    /// Loopback master: send BRST probes until the slave's echo comes back before the program starts (the entry handshake, README 7.16); off = the program starts at once.
    pub lb_wait_slave: bool,
    /// Loopback slave: stay in Polling.Idle this many ticks longer before entering Loopback (a slave that is late: the race the entry handshake covers).
    pub lb_slave_late: u64,
    /// Loopback slave clock tolerance compensation (6.8.4, 7.5.11.3.1; optional): 0 = SKP ordered sets are retransmitted as received, 1 = every one gets one unit added (Gen 1: one SKP OS, Gen 2: four SKP
    /// symbols), 2 = every one has one unit removed, 3 = alternately add and remove.
    pub lb_skp: u8,
    /// The PHY of this Gen 2x2 port associates BH0 and BH1 (7.3.13, optional): one invalid header next to a valid one is a valid header, not an error that takes the port to Recovery.
    pub bh_assoc: bool,
    /// A master directed to enter Loopback from Recovery (`Mac::set_loopback_master_from_recovery`) goes to Recovery this long after it entered U0.
    pub lb_rec_delay: u64,
    pub skp_interval: u32,
    /// The revision of the specification the port follows where the text differs (`usb3::rev`; today: the eSS.Disabled exit events, `ess::exits`).
    pub rev: crate::rev::Rev,
    /// Gen 1x2: the number of re-timers this port detected in the re-timer presence announcement (E.3.4.2.1; the announcement itself is not modelled, the number is given): a scheduled
    /// insertion is the integer result of Y/354 times one plus this number of SKP ordered sets (6.4.3.2, ECN Gen 1x2 SKP OS Correction).
    pub retimers: u8,
    /// Gen 2: every TS1 / TS2 this port sends carries a re-timer's odd DC-balance pair in symbols 14 / 15 (`SymTx2::odd_dc`, ECN TSx Symbols 14 & 15 No Check; fault injection for U3-T7).
    pub odd_dc: bool,
    /// SuperSpeedPlus Gen 2x1 operation (128b/132b, 4-bit sequence numbers, Type 1 / Type 2 credits).
    pub gen2: bool,
    /// Symbol time of this MAC (ps): 2000 (Gen 1) or 825 (Gen 2).
    pub tick_ps: u64,
    /// SuperSpeedPlus capable port: Polling runs the capability negotiation (SCD1, Polling.LFPSPlus with SCD2, Polling.PortMatch / PortConfig with LBPM, 7.5.4) at the Gen 1
    /// tick and switches to the matched rate at Polling.RxEQ (README 8.11). `cap_gen2` is its highest PHY capability (Gen 2x1; false = Gen 1x1), `alt` the Gen 2 timing it
    /// switches to (`Timing::gen2()` with the run's scaled values).
    pub ssp: bool,
    pub cap_gen2: bool,
    /// The port's highest PHY capability is dual-lane (Table 7-13 b6): with `cap_gen2` false that is Gen 1x2. Gen 2x2 (both set) is operated by the Gen 2 block striping of
    /// `lanes2`; until that exists a port with both set panics in `Mac::new`.
    pub cap_x2: bool,
    pub alt: Option<Box<Timing>>,
    /// Dual-lane (x2) operation from the start (Gen 1x2: the lane layer of `lanes.rs`, one lane tick = one `Item::Sym2`, LFPS on lane 0 only). Without `ssp` this is a fixed
    /// configuration of the model-to-model benches; with `ssp` the width is negotiated (`cap_x2`).
    pub x2: bool,
    /// A negotiating port that fails Polling.Active / Configuration / Idle goes to Polling.PortMatch and advertises the next PHY capability of Table 7-15 (7.5.4.8.1, 7.3.10)
    /// instead of Rx.Detect (**defined here**: off by default, the plain-timeout behaviour of the earlier runs; the fallback runs turn it on at both ports).
    pub fb: bool,
}

impl Timing {
    /// `n` nanoseconds in ticks (rounded).
    pub fn ns(&self, n: u64) -> u64 {
        (n * 1000 + self.tick_ps / 2) / self.tick_ps
    }

    /// The specification timer values of Gen 2x1 operation (Tables 6-30, 7-7, 7-8, 7-12) in 825 ps ticks; the SKP interval is 40 blocks = 640 symbols (6.4.3.3).
    pub fn gen2() -> Timing {
        Timing {
            rxdetect_quiet: ms2(12),
            polling_lfps_timeout: ms2(360),
            tseq_sets: 524_288,
            active_timeout: ms2(12),
            config_timeout: ms2(12),
            idle_timeout: ms2(2),
            rec_active_timeout: ms2(12),
            rec_config_timeout: ms2(6),
            rec_idle_timeout: ms2(2),
            hot_active_timeout: ms2(12),
            hot_exit_timeout: ms2(2),
            u0_recovery: ms2(1),
            u0l: us2(10),
            pending_hp: us2(10),
            credit_hp: us2(5000),
            pm_lc: us2(4),
            pm_entry: us2(8),
            u1_min_residency: us2(3),
            ux_exit: us2(6000),
            no_lfps_resp: ms2(2),
            u3_no_lfps_resp: ms2(10),
            u2_inactivity: 0,
            t_reset: ms2(100),
            warm_detect: ms2(30),
            ping_repeat: ms2(200),
            u1_ping_timeout: ms2(300),
            polling_burst: us2(1),
            polling_repeat: us2(10),
            u1_exit_burst: us2(1),
            u2_exit_burst: us2(81),
            lb_wait_slave: true,
            lb_slave_late: 0,
            lb_skp: 0,
            bh_assoc: false,
            lb_rec_delay: 0,
            skp_interval: 640,
            rev: crate::rev::Rev::LATEST,
            retimers: 0,
            odd_dc: false,
            gen2: true,
            tick_ps: G2_TICK_PS,
            ssp: false,
            cap_gen2: true,
            cap_x2: false,
            alt: None,
            x2: false,
            fb: false,
        }
    }
}

impl Timing {
    /// A SuperSpeedPlus capable port (highest PHY capability Gen 2x1 when `cap_gen2`, else Gen 1x1) with the specification values at both rates.
    pub fn ssp(cap_gen2: bool) -> Timing {
        Timing { ssp: true, cap_gen2, alt: Some(Box::new(Timing::gen2())), ..Timing::default() }
    }

    /// A SuperSpeedPlus port with the given highest PHY capability (Table 7-13: Gen 1x1 / Gen 1x2 / Gen 2x1; Gen 2x2 needs `lanes2`).
    pub fn ssp_cap(gen2: bool, x2: bool) -> Timing {
        Timing { cap_x2: x2, ..Timing::ssp(gen2) }
    }
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            rxdetect_quiet: ms(12),
            polling_lfps_timeout: ms(360),
            tseq_sets: 65536,
            active_timeout: ms(12),
            config_timeout: ms(12),
            idle_timeout: ms(2),
            rec_active_timeout: ms(12),
            rec_config_timeout: ms(6),
            rec_idle_timeout: ms(2),
            hot_active_timeout: ms(12),
            hot_exit_timeout: ms(2),
            u0_recovery: ms(1),
            u0l: us(10),
            pending_hp: us(10),
            credit_hp: us(5000),
            pm_lc: us(4),
            pm_entry: us(8),
            u1_min_residency: us(3),
            ux_exit: us(6000),
            no_lfps_resp: ms(2),
            u3_no_lfps_resp: ms(10),
            u2_inactivity: 0,
            t_reset: ms(100),
            warm_detect: ms(30),
            ping_repeat: ms(200),
            u1_ping_timeout: ms(300),
            polling_burst: 500,
            polling_repeat: 5000,
            u1_exit_burst: 480,
            u2_exit_burst: 40_500,
            lb_wait_slave: true,
            lb_slave_late: 0,
            lb_skp: 0,
            bh_assoc: false,
            lb_rec_delay: 0,
            skp_interval: 354,
            rev: crate::rev::Rev::LATEST,
            retimers: 0,
            odd_dc: false,
            gen2: false,
            tick_ps: TICK_PS,
            ssp: false,
            cap_gen2: false,
            cap_x2: false,
            alt: None,
            x2: false,
            fb: false,
        }
    }
}

/// Faults the MAC can inject (nth occurrence, counted from 1), for the model-to-model negative runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Fault {
    #[default]
    None,
    /// Corrupt the CRC-16 of the nth first-time header packet sent.
    BadCrc16(u32),
    /// Corrupt the CRC-5 of the nth link control word.
    BadCrc5Lcw(u32),
    /// Send the nth header packet with a skipped sequence number.
    SeqSkip(u32),
    /// Send an extra LCRD after the nth credit return (credit count overflows).
    ExtraLcrd(u32),
    /// Skip a letter in the nth LCRD.
    LcrdSkip(u32),
    /// Send a TS2 with a TS1 identifier symbol as the nth training set.
    WrongTs(u32),
    /// Corrupt the CRC-32 of the nth data packet payload.
    BadCrc32(u32),
    /// Send the nth header packet without a remote credit.
    NoCredit(u32),
    /// Skip the SKP ordered sets entirely.
    NoSkp,
    /// Gen 1x2: lane 1 leaves its signal `n` lane ticks behind lane 0 (rule `U3-W1`; 3 ticks = 6000 ps is within Table 6-34).
    LaneSkew(u32),
    /// Gen 1x2: lane 1 carries another K symbol in the `n`th SKP ordered set (rule `U3-W2`).
    LaneSkp(u32),
    /// Gen 1x2: one bit of lane 1's `n`th idle symbol pair is flipped after scrambling (rule `U3-W3`).
    LaneIdle(u32),
    /// Gen 1x2: the `n`th LFPS burst is also driven on lane 1 (rule `U3-W4`).
    LaneLfps(u32),
    /// Gen 2x2: the header of the `n`th data block of lane 1 reads "control" while lane 0 sends "data" (rule `U3-W5`).
    LaneHeader(u32),
    /// Loopback master: the `n`th BDAT symbol is sent with one bit flipped (rule `U3-B2`).
    LoopBdat(u32),
    /// Loopback slave: a BERC is looped back as received instead of being replaced by a BCNT (rule `U3-B1`).
    LoopBerc,
    /// Loopback slave: the BCNT carries EC + 1 (rule `U3-B3`).
    LoopEc,
    /// Loopback slave: the `n`th BDAT symbol is sent back corrupted (and counted in EC, so that only the retransmission rule `U3-B4` fires).
    LoopCorrupt(u32),
    /// Gen 1x2: this port wraps the header sequence numbers it sends modulo 8, as a SuperSpeed port does (the SuperSpeedPlus rule is modulo 16, USB 3.2 7.2.4.1).
    Ss3Bit,
    /// Gen 2 loopback slave: it never retransmits what it receives, every data symbol it sends is idle (rule `U3-B6`: none of its blocks is a block of the master's).
    LoopMute,
    /// Loopback slave: an invalid SKP ordered set (Gen 1: a single extra SKP symbol, Gen 2: 20 extra SKP symbols, 40 in all) (rule `U3-B7`).
    LoopSkp,
    /// Gen 2: the port ignores a block header error that 7.3.12 / 7.3.13 send to Recovery (rule `U3-W6`).
    BhIgnore,
    /// Gen 2: the port goes to Recovery on a block header error that the PHY corrects (rule `U3-W6`).
    BhOverreact,
    /// A port that requested a low power state and ignores its PM_LC_TIMER (it keeps waiting for the LAU / LXU instead of going to Recovery, 7.2.4.2.3; rule `U3-P1`).
    NoPmTimeout,
    /// Dual-lane operation: lane 1 never carries a symbol (a failed lane: Polling.Active cannot complete, the port falls back, Table 7-15).
    LaneDead,
    /// A port that initiated a U1 / U2 exit ignores its Ux_EXIT_TIMER (7.2.4.2.1, 7.2.4.2.7): it stays in Recovery until the Recovery timers expire (rule `U3-P13`).
    NoUxExitTimer,
    /// A downstream port that requested U3 ignores the LAU it receives (a receiver-side drop: the LAU is on the line, the requester times out and goes on, 7.2.4.2.4).
    IgnoreLau,
    /// A port in Recovery sends nothing (a stuck partner: the other port's Ux_EXIT_TIMER is the only bound on its exit, rule `U3-P13`).
    MuteRecovery,
    /// A requester that accepted the LAU enters Ux without sending LPMA (the LPMA is lost: the LAU sender enters Ux at PM_ENTRY_TIMER, 7.2.4.2.3).
    NoLpma,
    /// Gen 1: the port does not correct a lane whose pair is swapped (it never drives `RxPolarity`: the link does not come up).
    NoPolarity,
    /// Gen 2: the port keeps scrambling its data blocks although scrambling was disabled (rule `U3-G10`; its receiver follows the specification).
    KeepScrambling,
}

/// A packet received from the link partner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RxPkt {
    pub pkt: Pkt,
    pub class: u8,
    /// Payload of a data packet: bytes and whether the payload is bad (CRC-32 error, aborted, missing, length mismatch).
    pub dpp: Option<(Vec<u8>, bool)>,
    pub dl: bool,
    /// The Deferred bit of the link control word (8.3.1: set only by a hub; a deferred data packet header has no payload, 8.12.1.4.3).
    pub df: bool,
    /// The Hub Depth field of the link control word (valid with DF).
    pub depth: u8,
}

/// Counters the testbenches print.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    /// Data packet payloads a hub port did not send again with a re-sent data packet header (10.9.2.3, 7.2.4.1.12).
    pub dpp_dropped: u32,
    /// Gen 2 idle states entered with data scrambling disabled (this port stops scrambling after its SDS).
    pub scr_off: u32,
    /// Lanes whose polarity this port found inverted and corrected (`rx_pol`).
    pub polarity_fixes: u32,
    pub u0_entries: u32,
    pub recoveries: u32,
    pub hp_tx: u32,
    pub hp_rx: u32,
    pub lbad_tx: u32,
    pub retries: u32,
    pub u1_entries: u32,
    pub u2_entries: u32,
    pub u3_entries: u32,
    pub ux_exits: u32,
    pub lup_ldn_tx: u32,
    pub skp_tx: u32,
    pub sync_tx: u32,
    pub sds_tx: u32,
    /// LGO_Ux link commands this port sent (low power entries it initiated).
    pub lgo_tx: u32,
    /// LFPS exit / wakeup handshakes this port initiated.
    pub exits_initiated: u32,
    /// Entries to Hot Reset.Active (either role).
    pub hot_resets: u32,
    /// Warm Resets signalled (downstream) or detected (upstream).
    pub warm_resets: u32,
    /// Polling.Active / Configuration / Idle failures that sent the port to Polling.PortMatch with the next PHY capability (Table 7-15).
    pub fallbacks: u32,
    /// Loopback exit handshakes completed (7.5.11.4).
    pub lb_exits: u32,
    /// Block header errors a PHY corrected (single-bit, or one invalid header next to a valid one with BH0 / BH1 association) and those that took the port to Recovery (7.3.12, 7.3.13).
    pub bh_soft: u32,
    pub bh_recoveries: u32,
}

/// The link control word bits a hub sets on a header packet it forwards (USB3 8.3, Table 8-2, 10.9.4.4.1): Deferred, Delayed, and the Hub Depth field (only valid with DF).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    pub df: bool,
    pub dl: bool,
    /// The hub depth written with DF (`None`: the stand-in `df_next` value 1).
    pub depth: Option<u8>,
}

#[derive(Clone, Debug)]
struct Slot {
    /// Delayed bit set by a hub (kept on the first transmission; a resend sets it anyway) and the Hub Depth field written with DF.
    dl0: bool,
    depth: u8,
    seq: u8,
    dw: [u32; 3],
    dpp: Option<Vec<u8>>,
    resent: bool,
    sent_u0: bool,
    /// Credit class: 0 = Type 1 (TP, ITP, LMP, periodic DP; the only class in SuperSpeed), 1 = Type 2 (asynchronous DP).
    class: u8,
    /// Sent as a deferred header packet (DF = 1, hub depth 1, no data packet payload): the stand-in for a hub's deferred packet (`Mac::df_next`).
    df: bool,
}

/// Symbols of a link command on the line (LCSTART: 4, two words of 2 symbols: 8; here counted per lane tick, rounded up).
const LC_SYMS: u64 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pm {
    Idle,
    /// LGO_Ux sent, waiting for LAU / LXU (deadline).
    Requested(Ux, u64),
    /// LAU sent, waiting for LPMA (deadline).
    Accepted(Ux, u64),
    /// LAU received, LPMA queued: enter Ux when it is on the wire.
    Entering(Ux),
}

/// One LFPS-handshake / burst driver state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lf {
    None,
    /// Exit initiated by us: `start` of our burst.
    Init { start: u64, min: u64 },
    /// Responding: our burst started at `start`.
    Resp { start: u64, min: u64 },
}

pub struct Mac {
    pub role: Role,
    pub cfg: Timing,
    pub fault: Fault,
    /// The port of a hub (README 7.48): a re-sent data packet header goes without its payload, "a hub shall not retransmit a DPP under any circumstances" (10.9.2.3, 7.2.4.1.12: "when
    /// retransmitting a DP in SuperSpeed operation, a hub shall drop the DPP"; in SuperSpeedPlus operation it is replaced by a nullified DPP, 7.2.1.2.2). `hub_dpp_retry` is the defect.
    pub hub_port: bool,
    pub hub_dpp_retry: bool,
    pub st: L,
    pub now: u64,
    t_st: u64,
    pub tx: TxAny,
    rx: RxAny,
    pub stats: Stats,
    pub term_on: bool,
    // training
    tx_linkfn: u8,
    rx_linkfn: u8,
    ts_consec: u32,
    ts_last: Option<(bool, u8)>,
    first_seen: bool,
    after_first: u32,
    sent_units: u32,
    ts_since_sync: u32,
    tseq_since_sync: u32,
    sds_sent: bool,
    tseq_sent: u32,
    idle_consec: u32,
    hot_reset_attempt: bool,
    reset_clean_seen: u32,
    reset_sent: u32,
    // lfps
    lfps_tx_burst: u32,
    lfps_rx_bursts: u32,
    lfps_rx_len: u64,
    lfps_rx_prev: bool,
    lfps_sent_at_first_rx: u32,
    burst_phase: u64,
    // SuperSpeedPlus negotiation (Polling.LFPS with SCD, LFPSPlus, PortMatch, PortConfig)
    neg: bool,
    alt: Option<Box<Timing>>,
    script: Script,
    poll_start: u64,
    lfps_rx_start: u64,
    lfps_idle_len: u64,
    scd_rx: ScdRx,
    lbpm_rx: LbpmRx,
    /// SCD1 / SCD2 / plain bursts sent in the current substate, SCD seen, first SCD received after this many SCD1 sent.
    scd_tx_units: u32,
    scd_tx_after_rx: u32,
    scd2_tx_after_rx: u32,
    plain_mode: bool,
    plain_tx: u32,
    scd_bit: usize,
    end_scd_due: bool,
    lbpm_open: bool,
    lbpm_t0: u64,
    cap_gen2: bool,
    /// Highest / current announced PHY capability is dual-lane, and the operating width (Gen 1x2 in force).
    cap_x2: bool,
    x2_on: bool,
    /// Fault bookkeeping of Gen 1x2: was the last item LFPS, LFPS bursts so far, lane 1 delay line.
    lfps_out: bool,
    lfps_bursts: u32,
    lane_delay: VecDeque<Sym>,
    pm_rx_match: u32,
    pm_tx_after: u32,
    cfg_rx_run: u32,
    cfg_tx_after: u32,
    cfg_extra: u32,
    hold_since: Option<u64>,
    /// First tick at which the port's own PHY Ready train had ended (after the extra messages): the 60 us of quiet count from there and from the partner's last burst.
    own_quiet: Option<u64>,
    lf: Lf,
    ux_entry_t: u64,
    ping_next: u64,
    ping_left: u64,
    last_ping_rx: u64,
    poll_timeout_count: u32,
    // skp
    skp_y: u32,
    /// eSS.Disabled (7.5.1): the exit table and tDisabledCount of the port, once it has been directed into the state (`go_disabled`).
    ess: Option<crate::ess::Disabled>,
    // link layer
    tx_pending: VecDeque<(Pkt, Option<Vec<u8>>, Mark)>,
    /// Route string of the downstream directed packets a downstream facing port (the host) sends: the device is behind hubs (8.9, README 7.31).
    pub tx_route: u32,
    txbuf: VecDeque<Slot>,
    next_tx_idx: usize,
    tx_seq: u8,
    ack_seq: u8,
    rx_seq: u8,
    remote_credit: [u8; 2],
    tx_cred_idx: [u8; 2],
    rx_cred_idx: [u8; 2],
    local_free: [u8; 2],
    /// Rx buffers per credit class and the credit letters in use: 4 (A..D), 7 (A..G) in Gen 2x2 (7.2.4.1, Table 7-5).
    ncred: u8,
    lb: LoopState,
    /// `Timing::fb` of the port as built (the timing set in `cfg` is exchanged at each rate change).
    fb: bool,
    got_adv: bool,
    got_cred: [bool; 2],
    /// Header sequence number mask (7 SuperSpeed, 15 SuperSpeedPlus).
    smask: u8,
    rx_q: VecDeque<RxPkt>,
    pre_u0: VecDeque<Ev>,
    awaiting_dpp: Option<(Pkt, bool)>,
    lc_q: VecDeque<Lc>,
    rx_bad: bool,
    hp_fail: u32,
    pm: Pm,
    pm_req: Option<Ux>,
    /// Ux_EXIT_TIMER (7.2.4.2.1): the tick a U1 / U2 exit this port initiated started (cleared when the port is no longer exiting: U0 or any other state).
    ux_exit_start: Option<u64>,
    /// Directed to disable scrambling (the Disable Scrambling bit of the TS2 link function, Table 6-6 bit 3; Gen 2: both ports stop scrambling their data blocks after the SDS when
    /// either TS2 had the bit, 7.5.4.10.1 / 7.5.10.5.1; **defined here**: the port directed asserts it, the partner disables on reception).
    pub disable_scrambling: bool,
    /// `RxPolarity` per lane (PIPE 8.17): the lane's pair arrives swapped, found from the D21.5 symbols a swapped TSEQ shows instead of D10.2 (6.4.2.1, 6.13.7); cleared in Rx.Detect.
    pub rx_pol: [bool; 2],
    pol_run: [u32; 2],
    /// Gen 1: the scrambling mode the receiver was last told (Disable Scrambling).
    scr1_rx_off: bool,
    /// Consecutive failed U3 entry attempts of a downstream port (7.2.4.2.4: the third failure is eSS.Inactive).
    u3_fails: u8,
    /// Defect (rule `U3-P15`): a downstream port that goes on trying U3 entry after three consecutive failed attempts instead of going to eSS.Inactive.
    pub no_u3_limit: bool,
    pm_pending_go: Option<Ux>,
    force_pm_accept: bool,
    /// Test hook (a slow responder): the LAU that accepts a low power request is sent this many ticks after the request arrived (0: at once). `lau_due` is the tick it is due.
    pub lau_delay: u64,
    lau_due: u64,
    pend_deadline: Option<u64>,
    pend_fail: u32,
    cred_deadline: [Option<u64>; 2],
    rx_activity: u64,
    last_tx_unit: u64,
    pub last_traffic: u64,
    want_recovery: Option<&'static str>,
    pub link_errors: u32,
    // fault counters
    n_hp: u32,
    n_lcw: u32,
    n_cred: u32,
    n_ts: u32,
    n_dpp: u32,
    pub rx_hold: bool,
    /// Test knob (defined here): when the first device notification arrives, stop consuming received packets (no Rx buffer is released, no credit returned) for this many ticks.
    pub dn_hold: u64,
    /// The next header packet sent for the first time carries DF = 1 (hub depth 1) and, if it is a data packet header, no payload (stand-in for a hub, README 7.12).
    pub df_next: bool,
    hold_until: u64,
    dn_hold_used: bool,
    want_warm: bool,
    warm_armed: bool,
    pub log: Vec<String>,
    pub verbose: bool,
}

impl Mac {
    pub fn new(role: Role, mut cfg: Timing) -> Mac {
        let gen2 = cfg.gen2;
        let alt = cfg.alt.take();
        let (neg, cap_gen2) = (cfg.ssp && !gen2, cfg.cap_gen2);
        let x2 = cfg.x2 && !cfg.ssp;
        let mut m = Mac {
            role,
            cfg,
            fault: Fault::None,
            hub_port: false,
            hub_dpp_retry: false,
            st: L::RxDetectQuiet,
            now: 0,
            t_st: 0,
            tx: TxAny::with_lanes(gen2, x2),
            rx: RxAny::with_lanes(gen2, x2),
            stats: Stats::default(),
            term_on: true,
            tx_linkfn: 0,
            rx_linkfn: 0,
            ts_consec: 0,
            ts_last: None,
            first_seen: false,
            after_first: 0,
            sent_units: 0,
            ts_since_sync: 32,
            tseq_since_sync: 16384,
            sds_sent: false,
            tseq_sent: 0,
            idle_consec: 0,
            hot_reset_attempt: false,
            reset_clean_seen: 0,
            reset_sent: 0,
            lfps_tx_burst: 0,
            lfps_rx_bursts: 0,
            lfps_rx_len: 0,
            lfps_rx_prev: false,
            lfps_sent_at_first_rx: 0,
            burst_phase: 0,
            neg: false,
            alt: None,
            script: Script::default(),
            poll_start: 0,
            lfps_rx_start: 0,
            lfps_idle_len: 0,
            scd_rx: ScdRx::default(),
            lbpm_rx: LbpmRx::default(),
            scd_tx_units: 0,
            scd_tx_after_rx: 0,
            scd2_tx_after_rx: 0,
            plain_mode: false,
            plain_tx: 0,
            scd_bit: 0,
            end_scd_due: false,
            lbpm_open: false,
            lbpm_t0: 0,
            cap_gen2: false,
            cap_x2: false,
            x2_on: x2,
            pm_rx_match: 0,
            lfps_out: false,
            lfps_bursts: 0,
            lane_delay: VecDeque::new(),
            pm_tx_after: 0,
            cfg_rx_run: 0,
            cfg_tx_after: 0,
            cfg_extra: 0,
            hold_since: None,
            own_quiet: None,
            lf: Lf::None,
            ux_entry_t: 0,
            ping_next: 0,
            ping_left: 0,
            last_ping_rx: 0,
            poll_timeout_count: 0,
            skp_y: 0,
            ess: None,
            tx_pending: VecDeque::new(),
            tx_route: 0,
            txbuf: VecDeque::new(),
            next_tx_idx: 0,
            tx_seq: 0,
            ack_seq: 0,
            rx_seq: 0,
            remote_credit: [0; 2],
            tx_cred_idx: [0; 2],
            rx_cred_idx: [0; 2],
            local_free: [4; 2],
            ncred: 4,
            lb: LoopState::default(),
            fb: false,
            got_adv: false,
            got_cred: [false; 2],
            smask: if gen2 || x2 { 15 } else { 7 },
            rx_q: VecDeque::new(),
            pre_u0: VecDeque::new(),
            awaiting_dpp: None,
            lc_q: VecDeque::new(),
            rx_bad: false,
            hp_fail: 0,
            pm: Pm::Idle,
            pm_req: None,
            ux_exit_start: None,
            rx_pol: [false; 2],
            disable_scrambling: false,
            pol_run: [0; 2],
            scr1_rx_off: false,
            u3_fails: 0,
            no_u3_limit: false,
            pm_pending_go: None,
            force_pm_accept: false,
            lau_delay: 0,
            lau_due: 0,
            pend_deadline: None,
            pend_fail: 0,
            cred_deadline: [None; 2],
            rx_activity: 0,
            last_tx_unit: 0,
            last_traffic: 0,
            want_recovery: None,
            link_errors: 0,
            n_hp: 0,
            n_lcw: 0,
            n_cred: 0,
            n_ts: 0,
            n_dpp: 0,
            rx_hold: false,
            dn_hold: 0,
            df_next: false,
            hold_until: 0,
            dn_hold_used: false,
            want_warm: false,
            warm_armed: true,
            log: Vec::new(),
            verbose: false,
        };
        m.neg = neg;
        m.alt = alt;
        m.cap_gen2 = cap_gen2 && m.alt.is_some();
        m.fb = m.cfg.fb;
        m.tx.g2.odd_dc = m.cfg.odd_dc;
        m.ncred = if m.cfg.gen2 && x2 { 7 } else { 4 };
        m.local_free = [m.ncred; 2];
        m.set(L::RxDetectQuiet);
        m
    }

    /// Dual-lane operation doubles the link flow control timers PM_LC_TIMER (4 -> 8 us) and PM_ENTRY_TIMER (8 -> 16 us, Table 7-8) and the Polling.Active / Polling.Configuration
    /// timeouts (12 -> 24 ms, Table 7-12, 7.5.4.8.1, 7.5.4.9.1); the other values are those of x1 operation.
    /// SuperSpeedPlus link layer: Gen 2 and Gen 1x2 (USB 3.2 7.1.1: "The Gen 1x2 operation shall be based on SuperSpeedPlus USB"): 4-bit header sequence numbers (7.2.2.1, 7.2.4.1),
    /// Type 1 / Type 2 Rx buffer credits LCRD1_x / LCRD2_x (7.2.4.1.8), the SuperSpeedPlus link command rule (7.3.5) and Link Control Word, Port Capability LMP fields. Gen 1x1 only is SuperSpeed.
    pub fn splus(&self) -> bool {
        self.cfg.gen2 || self.x2_on
    }

    fn x2f(&self) -> u64 {
        if self.x2_on { 2 } else { 1 }
    }
    /// The factor the x2 timers carry (2 on two lanes).
    pub fn x2_timer_scale(&self) -> u64 {
        self.x2f()
    }

    /// Operate at the other rate (SuperSpeedPlus ports only): the timing set, the serializer and the parser are exchanged, the tick counters are rescaled to the new tick.
    fn switch_rate(&mut self, gen2: bool, x2: bool) {
        if self.cfg.gen2 == gen2 && self.x2_on == x2 {
            return;
        }
        if self.cfg.gen2 != gen2 {
            let Some(mut other) = self.alt.take() else { return };
            let old = self.cfg.tick_ps;
            std::mem::swap(&mut self.cfg, &mut *other);
            self.alt = Some(other);
            let new = self.cfg.tick_ps;
            self.now = self.now * old / new;
            self.t_st = self.t_st * old / new;
        }
        self.x2_on = x2;
        self.tx = TxAny::with_lanes(gen2, x2);
        self.tx.g2.odd_dc = self.cfg.odd_dc;
        self.rx = RxAny::with_lanes(gen2, x2);
        self.smask = if gen2 || x2 { 15 } else { 7 };
        self.ncred = if gen2 && x2 { 7 } else { 4 };
        self.local_free = [self.ncred; 2];
        self.lfps_rx_len = 0;
        self.lfps_rx_prev = false;
        self.lfps_idle_len = 0;
        self.script.clear();
    }

    /// Enter eSS.Disabled as a port of this kind (7.5.1: a downstream port when directed, a hub's upstream port, a peripheral's eSS.Disabled.Default, whose tDisabledCount counts the entries).
    pub fn go_disabled(&mut self, kind: crate::ess::Kind) {
        let count = self.ess.map_or(0, |e| e.count);
        self.ess = Some(crate::ess::Disabled::enter(kind, self.cfg.rev, count));
        self.set(L::Disabled);
    }

    /// An event of eSS.Disabled (VBUS, a USB 2.0 bus reset, "directed", a successful port configuration): true when the port left the state for Rx.Detect.
    pub fn ess_event(&mut self, ev: crate::ess::Ev) -> bool {
        let Some(d) = self.ess.as_mut() else { return false };
        let exit = d.event(ev);
        if self.st == L::Disabled && exit == crate::ess::Exit::RxDetect {
            self.set(L::RxDetectQuiet);
            return true;
        }
        false
    }

    fn set(&mut self, s: L) {
        if self.neg && matches!(s, L::RxDetectQuiet | L::Inactive | L::Disabled) {
            self.switch_rate(false, false);
        }
        if self.verbose {
            self.log.push(format!("t={} {:?} {:?} -> {:?}", self.now, self.role, self.st, s));
        }
        self.st = s;
        if matches!(s, L::RxDetectQuiet | L::Inactive | L::Disabled) {
            self.rx_pol = [false; 2];
            self.scr1_rx_off = self.rx.g1.scr_off();
        }
        if matches!(s, L::PollIdle | L::RecIdle | L::HotExit) && !self.cfg.gen2 {
            // Gen 1: scrambling is disabled if directed or if the TS2 received had the Disable Scrambling bit (7.5.4.10.1, 7.5.10.5.1); it takes effect with the idle symbols
            let off = self.disable_scrambling || self.rx_linkfn & 8 != 0;
            self.tx.set_scr_off1(off && self.fault != Fault::KeepScrambling);
            if off {
                self.stats.scr_off += 1;
            }
        }
        if matches!(s, L::PollIdle | L::RecIdle | L::HotExit) && self.cfg.gen2 {
            // Gen 2: the Disable Scrambling bit of the TS2 sent or received decides the scrambling of the data blocks that follow the SDS (7.5.4.10.1, 7.5.10.5.1; Hot Reset.Exit
            // sends an SDS as well and takes the decision again from the last TS2, as the checker and the RTL do)
            let off = self.disable_scrambling || self.rx_linkfn & 8 != 0;            self.tx.want_scr_off(off && self.fault != Fault::KeepScrambling);
            self.rx.want_scr_off(off);
            if off {
                self.stats.scr_off += 1;
            }
        }
        if !matches!(s, L::U1 | L::U2 | L::RecActive | L::RecConfig | L::RecIdle) {
            self.ux_exit_start = None;
        }
        self.t_st = self.now;
        self.ts_consec = 0;
        self.ts_last = None;
        self.first_seen = false;
        self.after_first = 0;
        self.sent_units = 0;
        self.ts_since_sync = 32;
        self.tseq_since_sync = 16384;
        self.sds_sent = false;
        self.idle_consec = 0;
        self.tx.clear();
        self.script.clear();
        self.lf = Lf::None;
    }

    /// The remote Rx header buffer credit counts of the two classes (Type 1, Type 2) and the number of Rx header buffers per class (4; 7 in Gen 2x2).
    pub fn credit_state(&self) -> ([u8; 2], u8) {
        (self.remote_credit, self.ncred)
    }

    /// The port operates on two lanes (Gen 1x2, Gen 2x2).
    pub fn x2_on(&self) -> bool {
        self.x2_on
    }

    pub fn in_u0(&self) -> bool {
        self.st == L::U0
    }

    /// Ticks since the last header packet / data packet moved in either direction.
    pub fn idle_for(&self) -> u64 {
        self.now.saturating_sub(self.last_traffic)
    }

    /// Queue a header packet (and a payload for a data packet header). `false` when the queue is full.
    pub fn send(&mut self, p: Pkt, dpp: Option<Vec<u8>>) -> bool {
        self.send_marked(p, dpp, Mark::default())
    }

    /// `send` with the Deferred / Delayed / Hub Depth bits of a hub that forwards the packet.
    pub fn send_marked(&mut self, mut p: Pkt, dpp: Option<Vec<u8>>, mark: Mark) -> bool {
        if self.tx_pending.len() >= 8 {
            return false;
        }
        if self.splus() {
            // SuperSpeedPlus: the transfer type field of ACK TPs and data packet headers (Tables 8-13, 8-25); control endpoint = control, else bulk
            match &mut p {
                Pkt::Dp(d) if d.tt == 0 => d.tt = if d.ep == 0 { TT_CONTROL } else { TT_BULK },
                Pkt::Tp(t) if t.sub == SUB_ACK && t.tt == 0 => t.tt = if t.ep == 0 { TT_CONTROL } else { TT_BULK },
                _ => {}
            }
        }
        if self.role == Role::Down && self.tx_route != 0 {
            match &mut p {
                Pkt::Tp(t) if t.route == 0 => t.route = self.tx_route,
                Pkt::Dp(d) if d.route == 0 => d.route = self.tx_route,
                _ => {}
            }
        }
        self.tx_pending.push_back((p, dpp, mark));
        true
    }

    /// The number of credit classes in use (2 in SuperSpeedPlus: Type 1 and Type 2).
    fn ncls(&self) -> usize {
        if self.splus() { 2 } else { 1 }
    }

    /// Credit class of a header packet: Type 2 = asynchronous (control / bulk) data packets; Type 1 = everything else (7.2.4.1).
    pub fn class_of(&self, p: &Pkt) -> u8 {
        match p {
            Pkt::Dp(d) if self.splus() && d.tt != TT_ISO && d.tt != TT_INT => 1,
            _ => 0,
        }
    }

    fn lcrd(&self, class: usize, x: u8) -> Lc {
        if class == 0 { Lc::Lcrd(x) } else { Lc::Lcrd2(x) }
    }

    pub fn tx_backlog(&self) -> usize {
        self.tx_pending.len() + self.txbuf.len()
    }

    /// Take one received packet; its Rx buffer is released and the credit is returned to the partner.
    pub fn poll_rx(&mut self) -> Option<RxPkt> {
        if self.rx_hold {
            return None;
        }
        let p = self.rx_q.front()?;
        if let Pkt::Dp(_) = p.pkt {
            if p.dpp.is_none() && !p.df {
                return None;
            }
        }
        let p = self.rx_q.pop_front()?;
        let c = p.class as usize;
        self.local_free[c] += 1;
        let mut x = self.tx_cred_idx[c];
        if self.fault == Fault::LcrdSkip(self.n_cred + 1) {
            x = (x + 1) % self.ncred;
            self.tx_cred_idx[c] = (self.tx_cred_idx[c] + 1) % self.ncred;
        }
        self.n_cred += 1;
        let l = self.lcrd(c, x);
        self.lc_q.push_back(l);
        self.tx_cred_idx[c] = (self.tx_cred_idx[c] + 1) % self.ncred;
        if self.fault == Fault::ExtraLcrd(self.n_cred) {
            // one more credit than there are buffers, in the right letter order: the partner's credit count would exceed four
            let l = self.lcrd(c, self.tx_cred_idx[c]);
            self.lc_q.push_back(l);
            self.tx_cred_idx[c] = (self.tx_cred_idx[c] + 1) % self.ncred;
        }
        Some(p)
    }

    /// Ask for a low-power link state; done when the entry conditions hold (7.2.4.2.2).
    pub fn request_ux(&mut self, u: Ux) {
        // only a downstream port can initiate U3 entry (7.2.4.2.4)
        if u == Ux::U3 && self.role == Role::Up {
            return;
        }
        self.pm_req = Some(u);
    }

    /// Ticks since this port entered its present link state.
    pub fn state_age(&self) -> u64 {
        self.now - self.t_st
    }

    /// Direct a downstream port to issue a Warm Reset (any state but eSS.Disabled): LFPS for tReset, then Rx.Detect (7.4.2).
    pub fn warm_reset(&mut self) {
        if self.role == Role::Down {
            self.want_warm = true;
        }
    }

    /// Everything a Warm Reset throws away on either port: link state, flow control, queues, error counters (7.4.2).
    fn warm_reset_port(&mut self) {
        self.stats.warm_resets += 1;
        self.link_errors = 0;
        self.tx_pending.clear();
        self.txbuf.clear();
        self.rx_q.clear();
        self.lc_q.clear();
        self.pre_u0.clear();
        self.awaiting_dpp = None;
        self.pm = Pm::Idle;
        self.pm_req = None;
        self.u3_fails = 0;
        self.pm_pending_go = None;
        self.hot_reset_attempt = false;
        self.want_recovery = None;
        self.poll_timeout_count = 0;
        self.set(L::RxDetectQuiet);
    }

    /// Direct the port to Recovery (and to a Hot Reset attempt when `hot`).
    pub fn request_recovery(&mut self, hot: bool) {
        self.hot_reset_attempt = hot;
        self.want_recovery = Some("directed");
    }

    /// True while a packet or link-layer exchange is still in flight (all packets acknowledged, all credits back).
    pub fn quiescent(&self) -> bool {
        self.txbuf.is_empty()
            && self.tx_pending.is_empty()
            && self.rx_q.is_empty()
            && self.lc_q.is_empty()
            && self.local_free[..self.ncls()].iter().all(|&x| x == self.ncred)
            && self.remote_credit[..self.ncls()].iter().all(|&x| x == self.ncred)
            && self.got_adv
            && self.got_cred[..self.ncls()].iter().all(|&x| x)
            && self.awaiting_dpp.is_none()
            && self.tx.is_empty()
    }

    pub fn ux_state(&self) -> Option<Ux> {
        match self.st {
            L::U1 => Some(Ux::U1),
            L::U2 => Some(Ux::U2),
            L::U3 => Some(Ux::U3),
            _ => None,
        }
    }

    /// Wake from U1/U2/U3 (the protocol layer has something to send).
    pub fn request_exit(&mut self) {
        if self.ux_state().is_some() && self.lf == Lf::None {
            let (min, _) = self.exit_params();
            self.stats.exits_initiated += 1;
            // Ux_EXIT_TIMER starts with the exit LFPS of a U1 / U2 exit; it is not applied to a U3 wakeup (7.2.4.2.7)
            self.ux_exit_start = (self.st != L::U3).then_some(self.now);
            self.lf = Lf::Init { start: self.now, min };
        }
    }

    fn exit_params(&self) -> (u64, u64) {
        match self.st {
            L::U1 => (self.cfg.u1_exit_burst, self.cfg.no_lfps_resp),
            L::U2 => (self.cfg.u2_exit_burst, self.cfg.no_lfps_resp),
            _ => (self.cfg.u2_exit_burst, self.cfg.u3_no_lfps_resp),
        }
    }

    fn recovery(&mut self, why: &'static str) {
        if self.verbose {
            self.log.push(format!("t={} {:?} recovery: {}", self.now, self.role, why));
        }
        self.stats.recoveries += 1;
        if self.st == L::U0 {
            self.link_errors += 1;
        }
        self.pm = Pm::Idle;
        self.set(L::RecActive);
        self.tx_linkfn = if self.hot_reset_attempt && self.role == Role::Down { 1 } else { 0 };
        self.reset_sent = 0;
    }

    fn enter_u0(&mut self, from_recovery: bool) {
        self.stats.u0_entries += 1;
        self.set(L::U0);
        self.rx_activity = self.now;
        self.last_tx_unit = self.now;
        self.last_traffic = self.now;
        if !from_recovery {
            self.tx_seq = 0;
            self.ack_seq = 0;
            self.rx_seq = 0;
            self.txbuf.clear();
            self.rx_q.clear();
            self.awaiting_dpp = None;
            self.local_free = [self.ncred; 2];
        }
        self.next_tx_idx = 0;
        for s in &mut self.txbuf {
            s.sent_u0 = false;
            s.resent = true;
        }
        self.tx_cred_idx = [0; 2];
        self.rx_cred_idx = [0; 2];
        self.remote_credit = [0; 2];
        self.got_adv = false;
        self.got_cred = [false; 2];
        self.rx_bad = false;
        self.hp_fail = 0;
        self.pm = Pm::Idle;
        self.pm_pending_go = None;
        self.lc_q.clear();
        self.lc_q.push_back(Lc::Good(self.rx_seq.wrapping_sub(1) & self.smask));
        for c in 0..self.ncls() {
            for i in 0..self.local_free[c] {
                let l = self.lcrd(c, i);
                self.lc_q.push_back(l);
            }
            self.tx_cred_idx[c] = self.local_free[c] % self.ncred;
        }
        self.pend_deadline = Some(self.now + self.cfg.pending_hp);
        self.cred_deadline = [Some(self.now + self.cfg.credit_hp), if self.splus() { Some(self.now + self.cfg.credit_hp) } else { None }];
        self.hot_reset_attempt = false;
        self.pend_fail = 0;
        self.poll_timeout_count = 0;
    }

    /// Lane polarity (6.4.2.1, 6.13.7): in Polling.RxEQ the sixteen D10.2 symbols of a TSEQ arrive as D21.5 (B5h) when the lane's pair is swapped; a run of eight of them makes the
    /// port drive `RxPolarity` for that lane (per lane at Gen 1x2). Gen 2 finds it from the SYNC ordered set in the PHY / RTL (README 7.17).
    fn pol_note(&mut self, rx: Item) {
        if !(self.st == L::PollRxEq || (self.cfg.gen2 && self.st == L::PollActive)) {
            return;
        }
        let lanes = match rx {
            Item::Sym(s) => [Some(s), None],
            Item::Sym2(a, b) => [Some(a), Some(b)],
            Item::Sym2One(l, s) => if l == 0 { [Some(s), None] } else { [None, Some(s)] },
            _ => return,
        };
        for (l, s) in lanes.into_iter().enumerate() {
            let Some(s) = s else { continue };
            if self.cfg.gen2 {
                // Gen 2 (6.4.2.2): Polling.RxEQ / Polling.Active carry control blocks only; a block whose symbols arrive in data blocks is a control block with the pair swapped (SYNC
                // arrives as FFh instead of 00h): invert the lane, drop what was parsed and look for the next SYNC
                if !s.k {
                    self.pol_run[l] += 1;
                    if self.pol_run[l] >= 16 && !self.rx_pol[l] && self.fault != Fault::NoPolarity {
                        self.rx_pol[l] = true;
                        self.stats.polarity_fixes += 1;
                        self.rx.reset();
                    }
                } else {
                    self.pol_run[l] = 0;
                }
                continue;
            }
            if !s.k && s.d == 0xb5 {
                self.pol_run[l] += 1;
                if self.pol_run[l] >= 8 && !self.rx_pol[l] && self.fault != Fault::NoPolarity {
                    self.rx_pol[l] = true;
                    self.stats.polarity_fixes += 1;
                }
            } else {
                self.pol_run[l] = 0;
            }
        }
    }

    /// A block header error on the line (7.3.12 Gen 2x1, 7.3.13 Gen 2x2; `mask` as in `Item::Sym2Bh`). A single-bit error is corrected by the PHY and counted (Soft Error Count); at Gen 2x1 a
    /// two-bit error, at Gen 2x2 both headers invalid, or one invalid header without BH0 / BH1 association (`Timing::bh_assoc`), takes a port in U0 to Recovery.
    fn bh_rx(&mut self, mask: u8) {
        let (e0, e1) = (mask & 3, (mask >> 2) & 3);
        let x2 = self.rx.x2;
        let recover = if x2 { e0 == 2 && e1 == 2 || (e0 == 2 || e1 == 2) && !self.cfg.bh_assoc } else { e0 == 2 };
        let corrected = !recover && (e0 != 0 || (x2 && e1 != 0));
        if corrected {
            self.stats.bh_soft += 1;
        }
        let go = match self.fault {
            Fault::BhIgnore => false,
            Fault::BhOverreact => recover || corrected,
            _ => recover,
        };
        if go && self.st == L::U0 && self.want_recovery.is_none() {
            self.stats.bh_recoveries += 1;
            self.want_recovery = Some("block header error");
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    /// One tick: consume the item received this tick, produce the item to transmit.
    pub fn tick(&mut self, rx: Item, far_term: bool) -> Item {
        self.now += 1;
        let rx = if let Item::Sym2Bh(a, b, m) = rx {
            self.bh_rx(m);
            if self.rx.x2 { Item::Sym2(a, b) } else { Item::Sym(a) }
        } else {
            rx
        };
        if self.rx_hold && self.hold_until != 0 && self.now >= self.hold_until {
            self.rx_hold = false;
            self.hold_until = 0;
        }
        self.pol_note(rx);
        // receive side
        match rx {
            Item::Sym(s) if self.st == L::LoopActive => {
                self.lfps_rx_note(false);
                self.lb_rx(s);
            }
            // Gen 2x2 and Gen 1x2 loopback: every lane is looped back on its own (7.5.11.2)
            Item::Sym2(a, b) if self.st == L::LoopActive => {
                self.lfps_rx_note(false);
                self.lb_rx2(0, a);
                self.lb_rx2(1, b);
            }
            Item::Sym2One(l, s) if self.st == L::LoopActive => {
                self.lfps_rx_note(false);
                self.lb_rx2(usize::from(l != 0), s);
            }
            Item::Sym(s) => {
                self.lfps_rx_note(false);
                self.rx.push(s, self.now);
            }
            Item::Sym2(a, b) => {
                self.lfps_rx_note(false);
                self.rx.push2(a, b, self.now);
            }
            Item::Sym2One(0, s) if !self.rx.x2 => {
                // a single-lane port: lane 1 of the PHY pair is idle, lane 0 carries the stream
                self.lfps_rx_note(false);
                self.rx.push(s, self.now);
            }
            Item::Sym2One(l, s) => {
                self.lfps_rx_note(false);
                self.rx.push_lane(l as usize, s, self.now);
            }
            Item::Sym2Bh(..) => unreachable!("converted at the top of tick"),
            Item::Lfps | Item::Lfps2 => {
                self.lfps_rx_note(true);
                self.rx.reset();
            }
            Item::Idle => {
                self.lfps_rx_note(false);
                self.rx.reset();
            }
        }
        while let Some(e) = self.rx.pop_ev() {
            self.on_ev(e);
        }
        if self.rx.x2 && self.rx.gen2 && !self.rx.lr2.lane_ev.is_empty() {
            // 7.3.13: two valid block headers that differ (BH0 != BH1) take the port to Recovery; the other lane findings are the checker's business
            let bad = self.rx.lr2.lane_ev.iter().any(|e| matches!(e, crate::lanes::LaneEv::HeaderMismatch));
            self.rx.lr2.lane_ev.clear();
            if bad && self.st == L::U0 && self.want_recovery.is_none() {
                self.want_recovery = Some("BH0 != BH1");
            }
        }
        // an upstream port detects a Warm Reset in every state but eSS.Disabled: LFPS of at least tResetDelay (6.9.3)
        if self.role == Role::Up && self.st != L::Disabled {
            if !self.lfps_rx_prev {
                self.warm_armed = true;
            } else if self.warm_armed && self.lfps_rx_len >= self.cfg.warm_detect {
                self.warm_armed = false;
                self.warm_reset_port();
                // the upstream port keeps asserting the Warm Reset LFPS until it no longer receives LFPS from the downstream port (6.9.3)
                self.set(L::WarmReset);
                return Item::Lfps;
            }
        }
        if self.role == Role::Down && self.want_warm && self.st != L::Disabled {
            self.want_warm = false;
            self.tx.clear();
            self.warm_reset_port();
            self.stats.warm_resets -= 1;
            self.set(L::WarmReset);
        }
        let mut out = self.run(far_term);
        out = self.lane_faults(out);
        if self.cfg.gen2 && !matches!(out, Item::Sym(_) | Item::Sym2(..) | Item::Sym2One(..)) && self.tx.is_empty() {
            // electrical idle / LFPS: the block alignment starts afresh with the next symbol
            self.tx.restart();
        }
        out
    }

    fn lfps_rx_note(&mut self, on: bool) {
        if on {
            if !self.lfps_rx_prev {
                self.lfps_rx_start = self.now;
            }
            self.lfps_rx_len += 1;
            self.lfps_idle_len = 0;
        } else {
            self.lfps_idle_len += 1;
            if self.lfps_rx_prev {
                // a burst ended
                if matches!(self.st, L::PollLfps | L::PollLfpsPlus) && (self.cfg.ns(200)..=self.cfg.ns(3000)).contains(&self.lfps_rx_len) {
                    if self.lfps_rx_bursts == 0 {
                        self.lfps_sent_at_first_rx = self.lfps_tx_burst;
                    }
                    self.lfps_rx_bursts += 1;
                }
                if self.neg {
                    self.on_neg_burst(self.lfps_rx_start, self.lfps_rx_len);
                }
                self.lfps_rx_len = 0;
            }
        }
        if !on && !self.lfps_rx_prev {
            self.lfps_rx_len = 0;
        }
        self.lfps_rx_prev = on;
    }

    /// A received LFPS burst (start tick, length in ticks) of a negotiating port: SCD trains in Polling.LFPS / LFPSPlus, LBPM in PortMatch / PortConfig.
    fn on_neg_burst(&mut self, start: u64, len: u64) {
        let (sp, lp) = (start * self.cfg.tick_ps, len * self.cfg.tick_ps);
        match self.st {
            L::PollLfps | L::PollLfpsPlus => {
                if let Some(k) = self.scd_rx.burst(sp, lp) {
                    if self.verbose {
                        self.log.push(format!("t={} {:?} SCD{k} received", self.now, self.role));
                    }
                }
            }
            L::PollPortMatch | L::PollPortConfig => {
                if let Some(b) = self.lbpm_rx.burst(lp) {
                    self.on_lbpm(b);
                }
            }
            _ => {}
        }
    }

    fn on_lbpm(&mut self, b: u8) {
        match (self.st, decode_lbpm(b)) {
            (L::PollPortMatch, Lbpm::Cap { gen2, x2 }) => {
                let own = (self.cap_gen2, self.cap_x2);
                if (gen2, x2) == own {
                    self.pm_rx_match += 1;
                } else {
                    // the port with the higher capability adjusts to the partner's (7.5.4.5.2): the common capability of Table 7-14 (per component the lower speed and the lower
                    // lane count); the partner, now lower than the announcement it receives, matches it in turn
                    let common = startup_match(own, (gen2, x2));
                    if common != own {
                        (self.cap_gen2, self.cap_x2) = common;
                        self.pm_tx_after = 0;
                    }
                    self.pm_rx_match = 0;
                }
            }
            (L::PollPortMatch, Lbpm::Ready) => self.pm_rx_match += 1,
            (L::PollPortConfig, Lbpm::Ready) => self.cfg_rx_run += 1,
            (L::PollPortMatch, _) => self.pm_rx_match = 0,
            (L::PollPortConfig, _) => self.cfg_rx_run = 0,
            _ => {}
        }
    }

    // ---------------- receive events ----------------
    fn on_ev(&mut self, e: Ev) {
        match self.st {
            L::PollActive | L::PollConfig | L::RecActive | L::RecConfig | L::HotActive => {
                if let RxEv::Ts { two, linkfn, ok, .. } = e.ev {
                    self.on_ts(two, linkfn, ok);
                }
            }
            L::PollIdle | L::RecIdle | L::HotExit => match e.ev {
                RxEv::Idle => {
                    self.idle_consec += 1;
                    if self.idle_consec == 1 {
                        self.first_seen = true;
                    }
                }
                RxEv::Ts { .. } => {
                    self.idle_consec = 0;
                    self.first_seen = false;
                }
                RxEv::Lc { .. } | RxEv::Hp(_) => {
                    // the partner is already in U0: its advertisement may arrive before we get there; U0 entry replays it
                    if self.idle_consec >= 8 || self.first_seen {
                        self.pre_u0.push_back(e);
                    }
                }
                _ => {}
            },
            L::U0 => self.on_u0_ev(e),
            _ => {}
        }
    }

    fn on_ts(&mut self, two: bool, linkfn: u8, ok: bool) {
        if !ok {
            self.ts_consec = 0;
            return;
        }
        let key = if matches!(self.st, L::PollActive | L::RecActive) { (false, linkfn) } else { (two, linkfn) };
        if matches!(self.st, L::PollConfig | L::RecConfig | L::HotActive) && !two {
            // TS1 in Configuration: not counted towards the eight TS2
            if self.st == L::HotActive {
                self.ts_consec = 0;
            }
            return;
        }
        if self.ts_last == Some(key) {
            self.ts_consec += 1;
        } else {
            self.ts_consec = 1;
            self.ts_last = Some(key);
            if self.st != L::HotActive {
                self.first_seen = true;
                self.after_first = 0;
            }
        }
        if two {
            self.rx_linkfn = linkfn;
            if !self.cfg.gen2 {
                // the training sets are not scrambled: the receive mode can follow the partner's bit as soon as it is seen (its idle symbols may be first)
                // (only a change of the decision moves the receiver: one that followed a transmitter in the other mode is not moved back by the next TS2)
                let off = self.disable_scrambling || linkfn & 8 != 0;
                if off != self.scr1_rx_off {
                    self.scr1_rx_off = off;
                    self.rx.set_scr_off1(off);
                }
            }
        }
        if self.st == L::HotActive {
            // count TS2 with the Reset bit de-asserted (the upstream port finished the reset)
            if linkfn & 1 == 0 {
                self.reset_clean_seen += 1;
                if self.reset_clean_seen == 1 {
                    self.after_first = 0;
                }
            } else {
                self.reset_clean_seen = 0;
            }
        }
    }

    fn on_u0_ev(&mut self, e: Ev) {
        let skip_missing = matches!(e.ev, RxEv::Dpp { .. } | RxEv::Err(_) | RxEv::Hp(_));
        match e.ev {
            RxEv::Ts { .. } | RxEv::Tseq { .. } | RxEv::Sync { .. } | RxEv::Sds { .. } => {
                if self.want_recovery.is_none() {
                    self.want_recovery = Some("TS1 received in U0");
                }
            }
            RxEv::Lc { w0, w1 } => {
                let ssp = self.splus();
                let x22 = self.cfg.gen2 && self.x2_on;
                // SuperSpeed: both words equal and good; SuperSpeedPlus: one good word is enough (7.3.5)
                let c = if ssp {
                    Lc::from_word_x(w0, true, x22).or_else(|_| Lc::from_word_x(w1, true, x22))
                } else if w0 == w1 {
                    Lc::from_word(w0)
                } else {
                    return;
                };
                if let Ok(c) = c {
                    self.rx_activity = self.now;
                    self.on_lc(c);
                }
            }
            RxEv::Hp(b) => {
                self.rx_activity = self.now;
                self.on_hp(*b, e.t1);
            }
            RxEv::Dpp { data, crc_ok, abort, short } => {
                if let Some((pkt, ok)) = self.awaiting_dpp.take() {
                    if let Pkt::Dp(d) = pkt {
                        let bad = !crc_ok || abort || short || d.len as usize != data.len() || !ok;
                        if let Some(q) = self.rx_q.back_mut() {
                            if q.dpp.is_none() {
                                q.dpp = Some((data, bad));
                            }
                        }
                    }
                }
            }
            RxEv::Err(RxErr::Framing) | RxEv::Err(_) | RxEv::Idle | RxEv::Skp => {}
        }
        if !skip_missing {
            // anything between a data packet header and its payload is a missing payload
            self.awaiting_dpp_missing();
        }
    }

    fn awaiting_dpp_missing(&mut self) {
        if let Some((_, _)) = self.awaiting_dpp.take() {
            if let Some(q) = self.rx_q.back_mut() {
                if q.dpp.is_none() {
                    q.dpp = Some((Vec::new(), true));
                }
            }
        }
    }

    fn on_hp(&mut self, b: HpBody, _t1: u64) {
        self.awaiting_dpp_missing();
        self.stats.hp_rx += 1;
        let p = b.p;
        if !p.crc16_ok || !p.crc5_ok {
            if self.rx_bad {
                return;
            }
            self.hp_fail += 1;
            if self.hp_fail >= 3 {
                self.want_recovery = Some("three header packet errors");
                return;
            }
            self.stats.lbad_tx += 1;
            self.lc_q.push_back(Lc::Lbad);
            self.rx_bad = true;
            return;
        }
        if self.rx_bad {
            return;
        }
        if !self.got_adv && self.lc_q.iter().all(|c| !matches!(c, Lc::Good(_))) {
            // a header packet before our advertisement went out: Header Sequence Number Advertisement error (7.3.7)
        }
        if p.lcw.seq != self.rx_seq {
            self.want_recovery = Some("Rx header sequence number mismatch");
            return;
        }
        let class = Pkt::from_dw(p.dw).map(|k| self.class_of(&k)).unwrap_or(0) as usize;
        if self.local_free[class] == 0 {
            self.want_recovery = Some("no Rx header buffer");
            return;
        }
        self.hp_fail = 0;
        self.last_traffic = self.now;
        self.lc_q.push_back(Lc::Good(self.rx_seq));
        self.rx_seq = (self.rx_seq + 1) & self.smask;
        self.local_free[class] -= 1;
        match Pkt::from_dw(p.dw) {
            Ok(pkt) => {
                let is_dp = matches!(pkt, Pkt::Dp(_));
                if self.dn_hold != 0 && !self.dn_hold_used && matches!(pkt, Pkt::Tp(t) if t.sub == SUB_DEVNOTIF) {
                    self.dn_hold_used = true;
                    self.rx_hold = true;
                    self.hold_until = self.now + self.dn_hold;
                }
                self.rx_q.push_back(RxPkt { pkt, class: class as u8, dpp: None, dl: p.lcw.dl, df: p.lcw.df, depth: p.lcw.hub });
                if is_dp && !p.lcw.df {
                    self.awaiting_dpp = Some((pkt, true));
                } else if let Pkt::Lmp(_) | Pkt::Itp { .. } = pkt {
                    // consumed at once
                }
            }
            Err(_) => {
                // reserved type / sub-type: acknowledge, drop, return the credit (8.3.1.1)
                self.local_free[class] += 1;
                let l = self.lcrd(class, self.tx_cred_idx[class]);
                self.lc_q.push_back(l);
                self.tx_cred_idx[class] = (self.tx_cred_idx[class] + 1) % self.ncred;
            }
        }
    }

    fn pm_conditions(&self) -> bool {
        let n = self.ncls();
        self.got_adv
            && self.got_cred[..n].iter().all(|&x| x)
            && self.remote_credit[..n].iter().all(|&x| x == self.ncred)
            && self.txbuf.is_empty()
            && self.tx_pending.is_empty()
            && self.local_free[..n].iter().all(|&x| x == self.ncred)
            && self.rx_q.is_empty()
            && self.awaiting_dpp.is_none()
            && self.lc_q.iter().all(|c| !matches!(c, Lc::Good(_) | Lc::Lcrd(_) | Lc::Lcrd2(_) | Lc::Lbad | Lc::Lrty))
    }

    fn on_lc(&mut self, c: Lc) {
        self.awaiting_dpp_missing();
        match c {
            Lc::Good(n) => {
                if !self.got_adv {
                    // Header Sequence Number Advertisement
                    self.got_adv = true;
                    let oldest = self.txbuf.front().map(|s| s.seq).unwrap_or(self.tx_seq);
                    let cnt = (n.wrapping_add(1).wrapping_sub(oldest) & self.smask) as usize;
                    if cnt <= self.txbuf.len() {
                        for _ in 0..cnt {
                            self.txbuf.pop_front();
                        }
                    }
                    self.ack_seq = (n + 1) & self.smask;
                    self.next_tx_idx = 0;
                    self.pend_deadline = if self.txbuf.is_empty() { None } else { Some(self.now + self.cfg.pending_hp) };
                    self.pend_fail = 0;
                } else if self.txbuf.is_empty() || n != self.ack_seq {
                    self.want_recovery = Some("LGOOD out of order");
                } else {
                    self.txbuf.pop_front();
                    self.next_tx_idx = self.next_tx_idx.saturating_sub(1);
                    self.ack_seq = (self.ack_seq + 1) & self.smask;
                    self.pend_fail = 0;
                    self.pend_deadline = if self.txbuf.is_empty() { None } else { Some(self.now + self.cfg.pending_hp) };
                }
            }
            Lc::Lcrd(x) | Lc::Lcrd2(x) => {
                let c = matches!(c, Lc::Lcrd2(_)) as usize;
                if !self.got_adv {
                    self.want_recovery = Some("LCRD before advertisement");
                } else if x != self.rx_cred_idx[c] {
                    self.want_recovery = Some("LCRD out of order");
                } else {
                    self.rx_cred_idx[c] = (x + 1) % self.ncred;
                    self.got_cred[c] = true;
                    self.remote_credit[c] = (self.remote_credit[c] + 1).min(self.ncred);
                    self.cred_deadline[c] = if self.remote_credit[c] < self.ncred { Some(self.now + self.cfg.credit_hp) } else { None };
                }
            }
            Lc::Lbad => {
                self.lc_q.push_front(Lc::Lrty);
                self.stats.retries += 1;
                for s in &mut self.txbuf {
                    s.resent = true;
                }
                self.next_tx_idx = 0;
                self.pend_deadline = None;
            }
            Lc::Lrty => {
                self.rx_bad = false;
            }
            Lc::GoU1 | Lc::GoU2 | Lc::GoU3 => {
                let ux = match c {
                    Lc::GoU1 => Ux::U1,
                    Lc::GoU2 => Ux::U2,
                    _ => Ux::U3,
                };
                match self.pm {
                    Pm::Requested(mine, _) => {
                        // concurrent requests (7.2.4.2.5)
                        if self.role == Role::Down {
                            self.lc_q.push_back(Lc::Lxu);
                        } else {
                            self.pm_pending_go = Some(ux);
                            let _ = mine;
                        }
                    }
                    Pm::Idle => self.answer_go(ux),
                    _ => {}
                }
            }
            Lc::Lau => {
                if let (Pm::Requested(ux, _), true) = (self.pm, self.fault != Fault::IgnoreLau || !matches!(self.pm, Pm::Requested(Ux::U3, _))) {
                    self.lc_q.push_back(Lc::Lpma);
                    self.pm = Pm::Entering(ux);
                }
            }
            Lc::Lxu => {
                if let Pm::Requested(..) = self.pm {
                    self.pm = Pm::Idle;
                    if let Some(u) = self.pm_pending_go.take() {
                        self.answer_go(u);
                    }
                }
            }
            Lc::Lpma => {
                if let Pm::Accepted(ux, _) = self.pm {
                    self.enter_ux(ux);
                }
            }
            Lc::Lup | Lc::Ldn => {}
        }
    }

    fn answer_go(&mut self, ux: Ux) {
        let can = self.force_pm_accept && ux != Ux::U3 || self.pm_conditions() || ux == Ux::U3;
        if can {
            self.lc_q.clear();
            self.lc_q.push_back(Lc::Lau);
            self.lau_due = self.now + self.lau_delay;
            // PM_ENTRY_TIMER starts after the last symbol of the LAU is sent (7.2.4.2.1): the deadline is set when the LAU goes out (`u0_next_unit`)
            self.pm = Pm::Accepted(ux, u64::MAX);
        } else {
            self.lc_q.push_back(Lc::Lxu);
        }
    }

    fn enter_ux(&mut self, ux: Ux) {
        self.pm = Pm::Idle;
        self.lc_q.clear();
        match ux {
            Ux::U1 => {
                self.stats.u1_entries += 1;
                self.set(L::U1);
            }
            Ux::U2 => {
                self.stats.u2_entries += 1;
                self.set(L::U2);
            }
            Ux::U3 => {
                self.stats.u3_entries += 1;
                self.u3_fails = 0;
                self.set(L::U3);
            }
        }
        self.ux_entry_t = self.now;
        self.ping_next = self.now + self.cfg.ping_repeat / 2;
        self.last_ping_rx = self.now;
    }

    // ---------------- per-tick state machine / transmit ----------------
    fn run(&mut self, far_term: bool) -> Item {
        let age = self.now - self.t_st;
        match self.st {
            L::Disabled | L::Inactive => {
                self.term_on = self.st == L::Inactive;
                Item::Idle
            }
            L::RxDetectQuiet => {
                if age >= self.cfg.rxdetect_quiet {
                    self.set(L::RxDetectActive);
                }
                Item::Idle
            }
            L::WarmReset => {
                if self.role == Role::Up {
                    if !self.lfps_rx_prev {
                        self.set(L::RxDetectQuiet);
                        return Item::Idle;
                    }
                    return Item::Lfps;
                }
                if age >= self.cfg.t_reset {
                    self.stats.warm_resets += 1;
                    self.set(L::RxDetectQuiet);
                    return Item::Idle;
                }
                Item::Lfps
            }
            L::RxDetectActive => {
                if far_term {
                    self.lfps_tx_burst = 0;
                    self.lfps_rx_bursts = 0;
                    self.lfps_sent_at_first_rx = 0;
                    self.burst_phase = 0;
                    self.poll_enter();
                    self.set(L::PollLfps);
                } else {
                    self.set(L::RxDetectQuiet);
                }
                Item::Idle
            }
            L::PollLfps if self.neg => self.run_poll_ssp(age),
            L::PollLfps => self.run_poll_lfps(age),
            L::PollLfpsPlus => self.run_lfps_plus(),
            L::PollPortMatch => self.run_port_match(),
            L::PollPortConfig => self.run_port_config(),
            L::PollRxEq => {
                if self.tx.is_empty() {
                    if self.tseq_sent >= self.cfg.tseq_sets {
                        self.set(L::PollActive);
                        self.skp_y = 0;
                        return self.run(far_term);
                    }
                    if self.cfg.gen2 {
                        // a SYNC ordered set opens the TSEQ stream and follows every 16384 TSEQ (6.4.1.2.1); no SKP ordered set is sent in Polling.RxEQ (optional, ECN)
                        if self.tseq_since_sync >= 16384 {
                            self.tx.sync();
                            self.stats.sync_tx += 1;
                            self.tseq_since_sync = 0;
                        }
                        self.tseq_since_sync += 1;
                    }
                    self.tx.tseq();
                    self.tseq_sent += 1;
                }
                self.tx_pop()
            }
            L::PollActive => {
                if self.ts_consec >= 8 && self.tx.is_empty() {
                    // the Loopback bit of the TS2 link function (Table 6-6 bit 2) of a port directed to be the loopback master (7.5.11)
                    self.tx_linkfn = if self.lb.master_req { 4 } else { 0 };
                    self.set(L::PollConfig);
                    return self.run(far_term);
                }
                if age >= self.cfg.active_timeout * self.x2f() {
                    self.poll_train_fail();
                    return Item::Idle;
                }
                self.train_tx(false);
                self.tx_pop()
            }
            L::PollConfig => {
                if self.ts_consec >= 8 && self.after_first >= 16 && self.tx.is_empty() {
                    self.rx_linkfn = self.ts_last.map(|k| k.1).unwrap_or(0);
                    self.set(L::PollIdle);
                    return self.run(far_term);
                }
                if age >= self.cfg.config_timeout * self.x2f() {
                    self.poll_train_fail();
                    return Item::Idle;
                }
                self.train_tx(true);
                self.tx_pop()
            }
            L::PollIdle => {
                if self.idle_exit(false) {
                    return self.run(far_term);
                }
                if age >= self.cfg.idle_timeout {
                    self.poll_train_fail();
                    return Item::Idle;
                }
                self.idle_tx();
                self.tx_pop()
            }
            L::RecActive | L::RecConfig | L::RecIdle if self.fault == Fault::MuteRecovery => Item::Idle,
            L::RecActive => {
                if self.ts_consec >= 8 && self.tx.is_empty() {
                    self.set(L::RecConfig);
                    return self.run(far_term);
                }
                if age >= self.cfg.rec_active_timeout || self.ux_exit_expired() {
                    self.set(L::Inactive);
                    return Item::Idle;
                }
                self.train_tx(false);
                self.tx_pop()
            }
            L::RecConfig => {
                if self.ts_consec >= 8 && self.after_first >= 16 && self.tx.is_empty() {
                    self.set(L::RecIdle);
                    return self.run(far_term);
                }
                if age >= self.cfg.rec_config_timeout || self.ux_exit_expired() {
                    self.set(L::Inactive);
                    return Item::Idle;
                }
                self.train_tx(true);
                self.tx_pop()
            }
            L::RecIdle => {
                if self.idle_exit(true) {
                    return self.run(far_term);
                }
                if age >= self.cfg.rec_idle_timeout || self.ux_exit_expired() {
                    self.set(L::Inactive);
                    return Item::Idle;
                }
                self.idle_tx();
                self.tx_pop()
            }
            L::HotActive => self.run_hot_active(age),
            L::LoopActive => self.run_loop_active(),
            L::LoopExit => self.run_loop_exit(),
            L::HotExit => {
                if self.idle_exit(false) {
                    return self.run(far_term);
                }
                if age >= self.cfg.hot_exit_timeout {
                    self.set(L::Inactive);
                    return Item::Idle;
                }
                self.idle_tx();
                self.tx_pop()
            }
            L::U0 => self.run_u0(),
            L::U1 | L::U2 | L::U3 => self.run_ux(),
        }
    }

    fn poll_enter(&mut self) {
        self.poll_start = self.now;
        self.scd_rx = ScdRx::default();
        self.lbpm_rx = LbpmRx::default();
        self.scd_tx_units = 0;
        self.scd_tx_after_rx = 0;
        self.scd2_tx_after_rx = 0;
        self.plain_mode = false;
        self.plain_tx = 0;
        self.scd_bit = 0;
        self.end_scd_due = false;
        self.cap_gen2 = self.cfg.cap_gen2 && self.alt.is_some();
        self.cap_x2 = self.cfg.cap_x2;
        self.hold_since = None;
        self.own_quiet = None;
    }

    /// One tick of the script (or electrical idle when it is empty), counting the segments it starts.
    fn script_tick(&mut self) -> Item {
        match self.script.tick() {
            None => Item::Idle,
            Some((on, tag)) => {
                match tag {
                    Tag::Plain => self.lfps_tx_burst += 1,
                    Tag::ScdLast => {
                        self.scd_tx_units += 1;
                        if self.st == L::PollLfps && self.scd_rx.scd1 + self.scd_rx.scd2 > 0 {
                            self.scd_tx_after_rx += 1;
                        }
                        if self.st == L::PollLfpsPlus && self.scd_rx.scd2 > 0 {
                            self.scd2_tx_after_rx += 1;
                        }
                    }
                    Tag::LbpmEnd => {
                        if self.st == L::PollPortMatch && self.pm_rx_match >= 2 {
                            self.pm_tx_after += 1;
                        }
                        if self.st == L::PollPortConfig {
                            if self.cfg_rx_run >= 2 {
                                self.cfg_tx_after += 1;
                            }
                            if self.hold_since.is_some() || self.cfg_extra > 0 {
                                self.cfg_extra = self.cfg_extra.saturating_sub(1);
                            }
                        }
                    }
                    Tag::None => {}
                }
                if on { Item::Lfps } else { Item::Idle }
            }
        }
    }

    /// The 4 logic values of one SCD as bursts (6.9.4.2): the last burst of the unit is tagged.
    fn push_scd(&mut self, kind2: bool) {
        let bits = if kind2 { SCD2 } else { SCD1 };
        for (i, &b) in bits.iter().enumerate() {
            let rep = self.cfg.ns(repeat_ps(b) / 1000);
            let burst = self.cfg.polling_burst;
            self.script.push(true, burst, if i == 3 { Tag::ScdLast } else { Tag::None });
            self.script.push(false, rep.saturating_sub(burst), Tag::None);
        }
    }

    fn push_plain(&mut self) {
        self.script.push(true, self.cfg.polling_burst, Tag::Plain);
        self.script.push(false, self.cfg.polling_repeat - self.cfg.polling_burst, Tag::None);
    }

    fn push_end_scd(&mut self) {
        self.script.push(true, self.cfg.ns(END_SCD_BURST_PS / 1000), Tag::None);
        self.script.push(false, self.cfg.ns(END_SCD_IDLE_PS / 1000), Tag::None);
    }

    /// Polling.LFPS of a SuperSpeedPlus port (7.5.4.3): SCD1 trains; leaves to Polling.LFPSPlus after two SCD1 sent following one SCD received, or to Polling.RxEQ at Gen 1
    /// when the partner turns out to be SuperSpeed (no SCD, four SCD1 sent, partner's bursts seen, then 16 bursts without varying tRepeat or 60 us without LFPS).
    fn run_poll_ssp(&mut self, _age: u64) -> Item {
        let quiet60 = self.cfg.ns(60_000);
        if self.now - self.poll_start >= self.cfg.polling_lfps_timeout {
            self.poll_fail();
            return Item::Idle;
        }
        let scd_seen = self.scd_rx.scd1 + self.scd_rx.scd2 > 0;
        if scd_seen && self.scd_tx_after_rx >= 2 && self.script.is_empty() {
            self.end_scd_due = true;
            self.set(L::PollLfpsPlus);
            return Item::Idle;
        }
        if !scd_seen && self.plain_mode {
            // SuperSpeed fallback: sixteen bursts with non-varying tRepeat, or the partner already sends TSEQ (no LFPS for 60 us)
            if (self.plain_tx >= 16 || self.lfps_idle_len >= quiet60) && self.script.is_empty() && self.lfps_rx_bursts >= 2 {
                self.tseq_sent = 0;
                self.set(L::PollRxEq);
                return Item::Idle;
            }
        } else if !scd_seen && self.scd_tx_units >= 4 && self.lfps_rx_bursts >= 2 && self.script.is_empty() {
            self.plain_mode = true;
            self.plain_tx = 0;
        }
        if self.script.is_empty() {
            if self.plain_mode && !scd_seen {
                self.plain_tx += 1;
                self.push_plain();
            } else {
                self.plain_mode = false;
                self.push_scd(false);
            }
        }
        self.script_tick()
    }

    /// Polling.LFPSPlus (7.5.4.4): SCD2 trains behind an end-of-SCD marker; Polling.PortMatch after two SCD2 sent following one SCD2 received.
    fn run_lfps_plus(&mut self) -> Item {
        let quiet60 = self.cfg.ns(60_000);
        if self.now - self.poll_start >= self.cfg.polling_lfps_timeout {
            self.poll_fail();
            return Item::Idle;
        }
        if self.end_scd_due {
            self.end_scd_due = false;
            self.push_end_scd();
        }
        if self.scd_rx.scd2 > 0 && self.scd2_tx_after_rx >= 2 && self.script.is_empty() {
            self.end_scd_due = true;
            self.cap_gen2 = self.cfg.cap_gen2 && self.alt.is_some();
            self.cap_x2 = self.cfg.cap_x2;
            self.pm_rx_match = 0;
            self.pm_tx_after = 0;
            self.lbpm_t0 = self.now;
            self.lbpm_rx.reset();
            self.lbpm_open = false;
            self.set(L::PollPortMatch);
            return Item::Idle;
        }
        if self.scd_rx.scd2 == 0 {
            // SCD2 not found in 64 consecutive bursts: ordinary bursts instead, twenty of them, or the partner (SuperSpeed) already sends TSEQ (no LFPS for 60 us)
            if self.plain_mode && (self.plain_tx >= 20 || self.lfps_idle_len >= quiet60) && self.script.is_empty() {
                self.tseq_sent = 0;
                self.set(L::PollRxEq);
                return Item::Idle;
            }
            if !self.plain_mode && self.lfps_rx_bursts >= 64 && self.script.is_empty() {
                self.plain_mode = true;
                self.plain_tx = 0;
            }
        }
        if self.script.is_empty() {
            if self.plain_mode && self.scd_rx.scd2 == 0 {
                self.plain_tx += 1;
                self.push_plain();
            } else {
                self.plain_mode = false;
                self.push_scd(true);
            }
        }
        self.script_tick()
    }

    /// One LBPM byte as segments (LSb first, 6.9.5.2); the shared delimiter opens the stream.
    fn push_lbpm(&mut self, byte: u8) {
        let t = |m: &Mac, ps: u64| m.cfg.ns(ps / 1000);
        let pwm = t(self, PWM_PS);
        if !self.lbpm_open {
            self.lbpm_open = true;
            self.script.push(true, pwm, Tag::None);
            self.script.push(false, pwm, Tag::None);
        }
        for i in 0..8 {
            let lb = if byte >> i & 1 == 1 { Lb::One } else { Lb::Zero };
            let on = t(self, lbps_burst_ps(lb));
            self.script.push(true, on, if i == 7 { Tag::LbpmEnd } else { Tag::None });
            self.script.push(false, pwm.saturating_sub(on), Tag::None);
        }
        self.script.push(true, pwm, Tag::None);
        self.script.push(false, pwm, Tag::None);
    }

    /// Polling.PortMatch (7.5.4.5): PHY Capability LBPMs announce the highest capability and adjust down to the partner's; Polling.PortConfig after four matched capability
    /// LBPMs sent following two matched ones (or Ready LBPMs) received.
    fn run_port_match(&mut self) -> Item {
        if self.now - self.lbpm_t0 >= self.cfg.ns(12_000_000) || self.now - self.poll_start >= self.cfg.polling_lfps_timeout {
            self.poll_fail();
            return Item::Idle;
        }
        if self.end_scd_due {
            self.end_scd_due = false;
            self.push_end_scd();
        }
        if self.pm_rx_match >= 2 && self.pm_tx_after >= 4 && self.script.is_empty() {
            self.cfg_rx_run = 0;
            self.cfg_tx_after = 0;
            self.cfg_extra = 0;
            self.hold_since = None;
            self.own_quiet = None;
            self.lbpm_open = false;
            self.set(L::PollPortConfig);
            return Item::Idle;
        }
        if self.script.is_empty() {
            self.push_lbpm(cap_byte2(self.cap_gen2, self.cap_x2));
        }
        self.script_tick()
    }

    /// Polling.PortConfig (7.5.4.6): PHY Ready LBPMs; the handshake is four identical ones sent after two received. The port then sends four more (defined here: it covers a
    /// partner that finishes later), goes quiet, and starts Polling.RxEQ at the matched rate once the line has been quiet for 60 us both ways (defined here: both ports start
    /// their first TSEQ symbol within one Gen 1 tick of each other, which the block alignment of a Gen 2 receiver relies on, README 8.11).
    fn run_port_config(&mut self) -> Item {
        if self.now - self.lbpm_t0 >= self.cfg.ns(12_000_000) || self.now - self.poll_start >= self.cfg.polling_lfps_timeout {
            self.poll_fail();
            return Item::Idle;
        }
        if self.hold_since.is_none() && self.cfg_rx_run >= 2 && self.cfg_tx_after >= 4 {
            self.hold_since = Some(self.now);
            self.cfg_extra = 4;
        }
        if let Some(h) = self.hold_since {
            if self.cfg_extra == 0 && self.script.is_empty() {
                let q = self.cfg.ns(60_000);
                let own = *self.own_quiet.get_or_insert(self.now);
                let _ = h;
                if self.now - own >= q && self.lfps_idle_len >= q {
                    self.tseq_sent = 0;
                    let (g2, x2) = (self.cap_gen2, self.cap_x2);
                    self.switch_rate(g2, x2);
                    self.set(L::PollRxEq);
                    return Item::Idle;
                }
                return Item::Idle;
            }
        }
        if self.script.is_empty() {
            self.push_lbpm(READY_BYTE);
        }
        self.script_tick()
    }

    /// A Training Sequence error in Polling (7.3.10): a SuperSpeedPlus port goes to Polling.PortMatch to negotiate the next PHY capability (7.5.4.8.2, Table 7-15: Gen 2x2 -> Gen 2x1
    /// -> Gen 1x2 -> Gen 1x1, "operate on the Configuration Lane" when a lane count is dropped); with `fb` unset, or below Gen 1x1, the plain timeout of `poll_fail` applies.
    fn poll_train_fail(&mut self) {
        if self.fb && self.neg {
            if let Some((g2, x2)) = fallback((self.cap_gen2, self.cap_x2)) {
                self.stats.fallbacks += 1;
                if self.verbose {
                    self.log.push(format!("t={} {:?} fallback {:?} -> {:?}", self.now, self.role, (self.cap_gen2, self.cap_x2), (g2, x2)));
                }
                self.switch_rate(false, false);
                self.cap_gen2 = g2 && self.alt.is_some();
                self.cap_x2 = x2;
                self.pm_rx_match = 0;
                self.pm_tx_after = 0;
                self.lbpm_t0 = self.now;
                self.lbpm_rx.reset();
                self.lbpm_open = false;
                self.end_scd_due = false;
                self.set(L::PollPortMatch);
                return;
            }
        }
        self.poll_fail();
    }

    fn poll_fail(&mut self) {
        self.poll_timeout_count += 1;
        let c = self.poll_timeout_count;
        if self.role == Role::Down && c >= 2 {
            self.set(L::Inactive);
        } else {
            self.set(L::RxDetectQuiet);
        }
    }

    fn run_poll_lfps(&mut self, age: u64) -> Item {
        // Polling.LFPS: bursts of polling_burst ticks every polling_repeat ticks (Table 6-30 typical 1 us / 10 us)
        let ph = self.burst_phase;
        self.burst_phase = (self.burst_phase + 1) % self.cfg.polling_repeat;
        let on = ph < self.cfg.polling_burst;
        if ph == self.cfg.polling_burst {
            self.lfps_tx_burst += 1;
        }
        let ready = self.lfps_tx_burst >= 16 && self.lfps_rx_bursts >= 2 && self.lfps_tx_burst >= self.lfps_sent_at_first_rx + 4;
        if ready && !on {
            self.tseq_sent = 0;
            self.set(L::PollRxEq);
            return Item::Idle;
        }
        if age >= self.cfg.polling_lfps_timeout {
            self.poll_fail();
            return Item::Idle;
        }
        if on { Item::Lfps } else { Item::Idle }
    }

    fn run_hot_active(&mut self, age: u64) -> Item {
        // Hot Reset.Active: downstream sends TS2 with Reset=1 until the upstream sends Reset=0; the upstream sends Reset=1 for at least 16 sets, then 0.
        let done = self.reset_sent >= 16 && self.reset_clean_seen >= 2 && self.after_first >= 4 && self.tx.is_empty();
        if done {
            self.reset_clean_seen = 0;
            self.set(L::HotExit);
            return self.run(false);
        }
        if age >= self.cfg.hot_active_timeout {
            self.set(L::Inactive);
            return Item::Idle;
        }
        if self.tx.is_empty() {
            let reset = match self.role {
                Role::Down => self.reset_sent < 16 || self.reset_clean_seen == 0,
                Role::Up => self.reset_sent < 16 + 2,
            };
            if reset {
                self.reset_sent += 1;
            } else if self.reset_clean_seen > 0 || self.role == Role::Up {
                self.after_first += (self.reset_clean_seen > 0) as u32;
            }
            // a port directed to disable scrambling asserts the bit in every TS2 it sends, the Hot Reset ones included (Gen 2: Hot Reset.Exit decides again from the last TS2)
            self.send_ts(true, u8::from(reset) | if self.disable_scrambling { 8 } else { 0 });
            self.skp_after_unit(false);
        }
        self.tx_pop()
    }

    fn train_tx(&mut self, two: bool) {
        if !self.tx.is_empty() {
            return;
        }
        let mut wrong = false;
        self.n_ts += 1;
        if self.fault == Fault::WrongTs(self.n_ts) {
            wrong = true;
        }
        if wrong {
            // a TS2 whose identifier symbols are TS1's D10.2
            self.send_ts(false, self.tx_linkfn);
        } else {
            let lb = two && self.lb.master_req;
            let lf = self.tx_linkfn | if two && self.disable_scrambling { 8 } else { 0 } | if lb { 4 } else { 0 };
            self.send_ts(two, lf);
        }
        if self.first_seen {
            self.after_first += 1;
        }
        self.sent_units += 1;
        self.skp_after_unit(false);
    }

    /// One TS1 / TS2 ordered set; in Gen 2 a SYNC ordered set precedes the first one and every 32nd (6.4.1.2.1 rules 3, 4).
    fn send_ts(&mut self, two: bool, linkfn: u8) {
        if self.cfg.gen2 {
            if self.ts_since_sync >= 32 {
                self.tx.sync();
                self.stats.sync_tx += 1;
                self.ts_since_sync = 0;
            }
            self.ts_since_sync += 1;
        }
        self.tx.ts(two, linkfn);
    }

    fn idle_tx(&mut self) {
        if !self.tx.is_empty() {
            return;
        }
        if self.cfg.gen2 && !self.sds_sent {
            // a single SDS ordered set before the first data block of the idle stream (7.5.4.10.1, 7.5.10.5.1)
            self.sds_sent = true;
            self.tx.sds();
            self.stats.sds_tx += 1;
            return;
        }
        self.tx.idle();
        if self.first_seen {
            self.after_first += 1;
        }
        self.skp_after_unit(true);
    }

    fn idle_exit(&mut self, from_rec: bool) -> bool {
        if self.idle_consec >= 8 && self.after_first >= 16 && self.tx.is_empty() {
            let lf = self.rx_linkfn;
            if self.st == L::HotExit {
                self.enter_u0(false);
                self.replay_pre_u0();
                return true;
            }
            if lf & 1 == 0 {
                // Polling.Idle and Recovery.Idle (7.5.10.5.2) exit to Loopback: as the master when directed, as the slave when the partner's TS2 had the Loopback bit (7.5.4.10.2)
                if self.lb.master_req {
                    self.lb_enter(true);
                    return true;
                }
                if lf & 4 != 0 {
                    if self.now - self.t_st < self.cfg.lb_slave_late {
                        return false;
                    }
                    self.lb_enter(false);
                    return true;
                }
            }
            if lf & 1 == 1 && self.role == Role::Up {
                self.stats.hot_resets += 1;
                self.set(L::HotActive);
                self.reset_sent = 0;
                self.reset_clean_seen = 0;
                return true;
            }
            if from_rec && self.hot_reset_attempt && self.role == Role::Down {
                self.stats.hot_resets += 1;
                self.set(L::HotActive);
                self.reset_sent = 0;
                self.reset_clean_seen = 0;
                return true;
            }
            self.enter_u0(from_rec);
            self.replay_pre_u0();
            return true;
        }
        false
    }

    fn replay_pre_u0(&mut self) {
        let evs: Vec<Ev> = self.pre_u0.drain(..).collect();
        for e in evs {
            self.on_u0_ev(e);
        }
    }

    /// SKP insertion after a unit (7.4.3.1): `floor(Y/354)` SKP ordered sets, remainder carried.
    fn skp_after_unit(&mut self, _idle: bool) {
        if self.fault == Fault::NoSkp {
            return;
        }
        let m = self.skp_y / self.cfg.skp_interval;
        for _ in 0..m * self.skp_factor() {
            self.tx.skp();
            self.stats.skp_tx += 1;
        }
        self.skp_y -= m * self.cfg.skp_interval;
    }

    /// SKP ordered sets per scheduled insertion: 1, at Gen 1x2 one plus the number of re-timers (6.4.3.2).
    fn skp_factor(&self) -> u32 {
        if self.tx.x2 && !self.cfg.gen2 { 1 + self.cfg.retimers as u32 } else { 1 }
    }

    /// Gen 1x2 transmit faults (`Fault::Lane*`) applied to the item of this tick.
    fn lane_faults(&mut self, out: Item) -> Item {
        self.tx.lt.skp_lane1 = if let Fault::LaneSkp(n) = self.fault { Some(n) } else { None };
        self.tx.lt.idle_flip = if let Fault::LaneIdle(n) = self.fault { Some(n) } else { None };
        self.tx.lt2.skp_lane1 = self.tx.lt.skp_lane1;
        self.tx.lt2.idle_flip = self.tx.lt.idle_flip;
        self.tx.lt2.hdr_lane1 = if let Fault::LaneHeader(n) = self.fault { Some(n) } else { None };
        let was_lfps = self.lfps_out;
        self.lfps_out = out == Item::Lfps;
        if let Fault::LaneLfps(n) = self.fault {
            if out == Item::Lfps {
                if !was_lfps {
                    self.lfps_bursts += 1;
                }
                if self.lfps_bursts == n {
                    return Item::Lfps2;
                }
            }
        }
        if self.fault == Fault::LaneDead {
            return match out {
                Item::Sym2(a, _) if self.cfg.gen2 => Item::Sym2One(0, a),
                Item::Sym2(a, _) => Item::Sym2(a, Sym::d(0)),
                other => other,
            };
        }
        if let Fault::LaneSkew(k) = self.fault {
            let g2 = self.cfg.gen2;
            return match out {
                Item::Sym2(a, b) => {
                    self.lane_delay.push_back(b);
                    if self.lane_delay.len() > k as usize {
                        Item::Sym2(a, self.lane_delay.pop_front().unwrap())
                    } else if g2 {
                        // a 128b/132b lane has no filler symbol: lane 1 is silent until its delayed stream starts
                        Item::Sym2One(0, a)
                    } else {
                        Item::Sym2(a, Sym::d(0))
                    }
                }
                // Gen 2x2: the delayed tail of lane 1 goes out while lane 0 is already idle
                Item::Idle if g2 && !self.lane_delay.is_empty() => Item::Sym2One(1, self.lane_delay.pop_front().unwrap()),
                other => {
                    self.lane_delay.clear();
                    other
                }
            };
        }
        out
    }

    fn tx_pop(&mut self) -> Item {
        if self.tx.x2 {
            return match self.tx.pop2() {
                Some([a, b]) => {
                    if !self.tx.last_skp(a) {
                        self.skp_y += 1;
                    }
                    Item::Sym2(a, b)
                }
                None => Item::Idle,
            };
        }
        match self.tx.pop() {
            Some(s) => {
                if !self.tx.last_skp(s) {
                    self.skp_y += 1;
                }
                Item::Sym(s)
            }
            None => Item::Idle,
        }
    }

    // ---------------- U0 ----------------
    fn run_u0(&mut self) -> Item {
        if self.tx.is_empty() {
            if self.lb.rec_program.is_some() && self.now - self.t_st >= self.cfg.lb_rec_delay {
                // directed to be the loopback master from Recovery (7.5.10.5.2): Recovery, with the Loopback bit in the TS2 of Recovery.Configuration
                self.lb.master_req = true;
                self.lb.program = self.lb.rec_program.take().unwrap_or_default();
                self.want_recovery = Some("directed (Loopback)");
            }
            if let Some(w) = self.want_recovery.take() {
                self.recovery(w);
                return Item::Idle;
            }
            // timers
            if self.now - self.rx_activity > self.cfg.u0_recovery {
                self.recovery("tU0RecoveryTimeout");
                return Item::Idle;
            }
            if let Some(d) = self.pend_deadline {
                if self.now > d {
                    self.pend_fail += 1;
                    self.recovery("PENDING_HP_TIMER");
                    return Item::Idle;
                }
            }
            for c in 0..self.ncls() {
                if let Some(d) = self.cred_deadline[c] {
                    if self.now > d {
                        self.recovery("CREDIT_HP_TIMER");
                        return Item::Idle;
                    }
                }
            }
            if let Pm::Requested(ux, d) = self.pm {
                if self.now > d && self.fault != Fault::NoPmTimeout {
                    if ux == Ux::U3 && self.role == Role::Down {
                        // 7.2.4.2.4: no LAU -> Recovery and U3 entry is initiated again after re-entry to U0, unless this was the third consecutive failed attempt (eSS.Inactive)
                        self.u3_fails = self.u3_fails.saturating_add(1);
                        if self.u3_fails >= 3 && !self.no_u3_limit {
                            self.u3_fails = 0;
                            self.pm = Pm::Idle;
                            self.set(L::Inactive);
                            return Item::Idle;
                        }
                        self.pm_req = Some(Ux::U3);
                    }
                    self.recovery("PM_LC_TIMER");
                    return Item::Idle;
                }
            }
            if let Pm::Accepted(ux, d) = self.pm {
                if self.now > d {
                    self.enter_ux(ux);
                    return Item::Idle;
                }
            }
            self.u0_next_unit();
        }
        self.tx_pop()
    }

    fn u0_next_unit(&mut self) {
        // SKP first (7.2.2.3: link commands wait for scheduled SKPs)
        let m = if self.fault == Fault::NoSkp { 0 } else { self.skp_y / self.cfg.skp_interval };
        if m > 0 {
            for _ in 0..m * self.skp_factor() {
                self.tx.skp();
                self.stats.skp_tx += 1;
            }
            self.skp_y -= m * self.cfg.skp_interval;
            return;
        }
        if let Pm::Entering(ux) = self.pm {
            if self.lc_q.is_empty() {
                self.enter_ux(ux);
                return;
            }
        }
        if matches!(self.lc_q.front(), Some(Lc::Lau)) && self.now < self.lau_due {
            // a slow responder: logical idle until the LAU is due
            self.tx.idle();
            return;
        }
        if let Some(c) = self.lc_q.pop_front() {
            if let (Lc::Lpma, Fault::NoLpma) = (c, self.fault) {
                if let Pm::Entering(ux) = self.pm {
                    self.enter_ux(ux);
                } else {
                    self.enter_ux(Ux::U1);
                }
                return;
            }
            if let Lc::Lpma = c {
                self.push_lc(c);
                self.pm = Pm::Entering(match self.pm {
                    Pm::Entering(u) => u,
                    _ => Ux::U1,
                });
                return;
            }
            self.push_lc(c);
            if let Lc::Lau = c {
                if let Pm::Accepted(ux, _) = self.pm {
                    // the symbols of the link command take `LC_SYMS` ticks; the timer starts after the last one
                    self.pm = Pm::Accepted(ux, self.now + LC_SYMS + self.cfg.pm_entry * self.x2f());
                }
                // nothing further is sent after LAU until LPMA
            }
            return;
        }
        let blocked = matches!(self.pm, Pm::Requested(..) | Pm::Accepted(..) | Pm::Entering(_));
        if !blocked && self.try_send_hp() {
            return;
        }
        // power management request
        if let Some(ux) = self.pm_req {
            if self.pm == Pm::Idle && self.pm_conditions() && self.lc_q.is_empty() {
                self.pm_req = None;
                self.stats.lgo_tx += 1;
                self.pm = Pm::Requested(ux, self.now + self.cfg.pm_lc * self.x2f() + self.cfg.ns(40));
                self.push_lc(match ux {
                    Ux::U1 => Lc::GoU1,
                    Ux::U2 => Lc::GoU2,
                    Ux::U3 => Lc::GoU3,
                });
                return;
            }
        }
        if self.now - self.last_tx_unit >= self.cfg.u0l && !blocked {
            self.stats.lup_ldn_tx += 1;
            self.push_lc(if self.role == Role::Down { Lc::Ldn } else { Lc::Lup });
            return;
        }
        self.tx.idle();
        self.skp_after_idle();
    }

    fn skp_after_idle(&mut self) {}

    fn push_lc(&mut self, c: Lc) {
        let mut w = c.word_x(self.cfg.gen2 && self.x2_on);
        self.n_lcw += 1;
        if self.fault == Fault::BadCrc5Lcw(self.n_lcw) {
            w ^= 0x8000;
        }
        self.tx.lc(w);
        self.last_tx_unit = self.now;
    }

    fn try_send_hp(&mut self) -> bool {
        if !self.got_adv {
            return false;
        }
        // a slot to (re)send
        if self.next_tx_idx >= self.txbuf.len() {
            // the first pending packet whose credit class has a free Tx header buffer (four unacknowledged per class)
            let mut pick = None;
            for (i, (pkt, _, _)) in self.tx_pending.iter().enumerate() {
                let c = self.class_of(pkt) as usize;
                if self.txbuf.iter().filter(|s| s.class as usize == c).count() < self.ncred as usize {
                    pick = Some(i);
                    break;
                }
            }
            let Some(i) = pick else { return false };
            let (pkt, dpp, mark) = self.tx_pending.remove(i).unwrap();
            let class = self.class_of(&pkt);
            let mut seq = self.tx_seq;
            self.n_hp += 1;
            let tm = if self.fault == Fault::Ss3Bit { 7 } else { self.smask };
            if self.fault == Fault::SeqSkip(self.n_hp) {
                seq = (seq + 1) & self.smask;
            }
            let stand_in = std::mem::take(&mut self.df_next);
            let df = stand_in || mark.df;
            let depth = if stand_in { 1 } else { mark.depth.unwrap_or(1) };
            self.txbuf.push_back(Slot { seq, dw: pkt.to_dw(), dpp: if df { None } else { dpp }, resent: false, sent_u0: false, class, df, dl0: mark.dl, depth });
            self.tx_seq = (seq + 1) & tm;
        }
        let i = self.next_tx_idx;
        let c = self.txbuf[i].class as usize;
        let need_credit = !self.txbuf[i].sent_u0;
        if need_credit && self.remote_credit[c] == 0 && self.fault != Fault::NoCredit(self.n_hp) {
            return false;
        }
        if need_credit && self.remote_credit[c] > 0 {
            self.remote_credit[c] -= 1;
            if self.cred_deadline[c].is_none() {
                self.cred_deadline[c] = Some(self.now + self.cfg.credit_hp);
            }
        }
        self.txbuf[i].sent_u0 = true;
        self.next_tx_idx += 1;
        let s = self.txbuf[i].clone();
        let lcw = Lcw { seq: s.seq, hub: if s.df { s.depth } else { 0 }, dl: s.resent || s.dl0, df: s.df };
        let mut b = if self.splus() { hp_bytes_ssp(s.dw, lcw) } else { hp_bytes(s.dw, lcw) };
        if !s.resent {
            if self.fault == Fault::BadCrc16(self.n_hp) {
                b[12] ^= 0xff;
            }
            self.n_lcw += 1;
            if self.fault == Fault::BadCrc5Lcw(self.n_lcw) {
                b[15] ^= 0x80;
            }
        }
        if s.dw[0] & 31 == TYPE_DP && !s.df {
            self.tx.dph(&b, (s.dw[1] >> 16) as u16);
        } else {
            self.tx.hp(&b);
        }
        let drop_dpp = s.resent && self.hub_port && !self.hub_dpp_retry;
        if drop_dpp && s.dpp.is_some() {
            self.stats.dpp_dropped += 1;
            if self.splus() {
                self.tx.dpp_nullified();
            }
        }
        if let Some(d) = s.dpp.as_ref().filter(|_| !drop_dpp) {
            self.n_dpp += 1;
            let mut crc = crc32(d);
            if self.fault == Fault::BadCrc32(self.n_dpp) && !s.resent {
                crc ^= 0xdead_beef;
            }
            self.tx.dpp(d, crc, false);
        }
        self.stats.hp_tx += 1;
        self.last_tx_unit = self.now;
        self.last_traffic = self.now;
        if self.pend_deadline.is_none() {
            self.pend_deadline = Some(self.now + self.cfg.pending_hp);
        }
        true
    }

    // ---------------- U1 / U2 / U3 ----------------
    fn run_ux(&mut self) -> Item {
        let age = self.now - self.t_st;
        let ux = self.ux_state().unwrap();
        // own exit when the protocol layer has traffic (after U1 minimum residency)
        if self.lf == Lf::None && !self.tx_pending.is_empty() && (ux != Ux::U1 || age >= self.cfg.u1_min_residency) {
            self.request_exit();
        }
        let (min, timeout) = self.exit_params();
        match self.lf {
            Lf::None => {
                // receive: LFPS longer than 300 ns (150 ticks) = exit; shorter = Ping (U1)
                if self.lfps_rx_prev && self.lfps_rx_len >= self.cfg.ns(300) {
                    self.lf = Lf::Resp { start: self.now, min: min.max(if ux == Ux::U1 { self.cfg.ns(1200) } else { min }) };
                    return Item::Lfps;
                }
                // U1: the upstream port sends Ping.LFPS, the downstream port expects it (7.5.7.1)
                if ux == Ux::U1 {
                    if self.role == Role::Up {
                        if self.ping_left > 0 {
                            self.ping_left -= 1;
                            return Item::Lfps;
                        }
                        if self.now >= self.ping_next {
                            self.ping_next = self.now + self.cfg.ping_repeat;
                            self.ping_left = self.cfg.ns(120);
                        }
                    } else {
                        if self.lfps_rx_prev && self.lfps_rx_len == 1 {
                            self.last_ping_rx = self.now;
                        }
                        if self.now - self.last_ping_rx > self.cfg.u1_ping_timeout {
                            self.set(L::RxDetectQuiet);
                            return Item::Idle;
                        }
                    }
                    if self.cfg.u2_inactivity != 0 && age >= self.cfg.u2_inactivity {
                        self.stats.u2_entries += 1;
                        self.set(L::U2);
                        self.ux_entry_t = self.now;
                    }
                }
                Item::Idle
            }
            Lf::Init { start, min } => {
                let len = self.now - start;
                let rx_on = self.lfps_rx_prev;
                if len >= min && rx_on && self.lfps_rx_len >= self.cfg.ns(120) {
                    self.stats.ux_exits += 1;
                    self.recover_from_ux();
                    return Item::Idle;
                }
                if len > timeout {
                    self.set(L::Inactive);
                    return Item::Idle;
                }
                Item::Lfps
            }
            Lf::Resp { start, min } => {
                let len = self.now - start;
                if len >= min && self.now - start >= 1 {
                    self.stats.ux_exits += 1;
                    self.recover_from_ux();
                    return Item::Idle;
                }
                Item::Lfps
            }
        }
    }

    /// Ux_EXIT_TIMER of a U1 / U2 exit this port initiated has run out before the link is back in U0: the port goes to eSS.Inactive (7.2.4.2.7).
    fn ux_exit_expired(&self) -> bool {
        self.fault != Fault::NoUxExitTimer && self.ux_exit_start.is_some_and(|s| self.now - s >= self.cfg.ux_exit)
    }

    fn recover_from_ux(&mut self) {
        self.set(L::RecActive);
        self.tx_linkfn = 0;
        self.reset_sent = 0;
    }
}
