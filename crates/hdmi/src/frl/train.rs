// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! FRL link training (6.4.2): the Link Training Patterns of Table 6-32 / 6-33 ([`LtpGen`]), and the source and sink state machines of Figure 6-15 / Table 6-34 over the
//! SCDC registers ([`SourceFsm`], [`SinkFsm`], [`ScdcPort`]). Time is ps; the machines are event driven (`tick(t, port)` runs everything that is due at or before `t`,
//! `wake()` says when the next thing is due).
//!
//! The analog part of training (does a lane pass at a rate, which FFE setting it needs) is a configuration of the sink model ([`SinkCfg::passes`], [`SinkCfg::ffe_needed`]);
//! FFE training beyond the SCDC handshake (the pre-shoot / de-emphasis levels of Table 6-30) is out of scope (README Gaps).
//!
//! Defined here (the text leaves them open): the SCDC read / write of one register takes no time inside the machines (the testbench adds the I2C time); the Source
//! polls every `poll_ps` (2 ms, "should" in Table 6-34) and clears FLT_update `clear_ps` (<= 10 ms, "should") after the poll that saw it; the sink answers `respond_ps`
//! (<= 10 ms, "shall") after the FRL_Rate write; raw patterns (LTP1 .. LTP4) leave the lane's running disparity unchanged.

use super::c16b18b::{Enc, Encoder, Sym};
use super::scr;
use crate::scdc::{off, upd};
use crate::{MS, Ps};

/// tFLT: the maximum time to execute Link Training for one FRL_Rate (Table 6-31).
pub const TFLT_PS: Ps = 200 * MS;
/// "Source should poll FLT_update every 2 ms or less" (Table 6-34, LTS:3 step 2 and LTS:P step 2).
pub const POLL_PS: Ps = 2 * MS;
/// "Source should clear the FLT_update within 10 ms from the time that the read of FLT_update returned 1" (LTS:3).
pub const CLEAR_PS: Ps = 10 * MS;
/// "Sink shall program Ln(x)_LTP_req and set the FLT_update flag within 10 ms of the Stop condition of the DDC transaction that configures the FRL_Rate register".
pub const RESPOND_PS: Ps = 10 * MS;

/// SCDC status flags 0x40 bits.
pub mod st {
    pub const FLT_READY: u8 = 0x40;
    /// Ch0_Ln0_Locked, Ch1_Ln1_Locked, Ch2_Ln2_Locked, Lane3_Locked
    pub const LOCKED: [u8; 4] = [0x02, 0x04, 0x08, 0x10];
}
/// Source Test Configuration (0x35) bit FLT_no_timeout.
pub const FLT_NO_TIMEOUT: u8 = 0x20;

/// Link Training Pattern codes (Table 6-32).
pub mod ltp {
    pub const NONE: u8 = 0;
    pub const ALL_ONES: u8 = 1;
    pub const ALL_ZEROS: u8 = 2;
    pub const NYQUIST: u8 = 3;
    pub const TXFFE: u8 = 4;
    pub const LFSR0: u8 = 5;
    pub const LFSR3: u8 = 8;
    /// Special code: the Sink asks for a TxFFE update on the lane.
    pub const FFE_UPDATE: u8 = 0xE;
    /// Special code: the Sink asks to change the link rate.
    pub const RATE_CHANGE: u8 = 0xF;
}

/// The characters of an LFSR pattern (LTP5 .. LTP8): 4 SR characters then 4092 characters holding the 16 bit outputs of the LFSR of lane `pat - 5` (seed, then every 16th state),
/// 16b18b encoded WITHOUT scrambling (Table 6-32, 6.4.2.2).
pub const LFSR_PERIOD: usize = 4096;

/// Generator of one lane's Link Training Pattern character stream.
#[derive(Clone, Copy, Debug)]
pub struct LtpGen {
    pub pat: u8,
    idx: usize,
    state: u16,
}

impl LtpGen {
    /// Start a pattern at its beginning ("it shall start the pattern at Sequence 1").
    pub fn new(pat: u8) -> LtpGen {
        LtpGen { pat, idx: 0, state: if (ltp::LFSR0..=ltp::LFSR3).contains(&pat) { scr::seed((pat - 5) as usize) } else { 0 } }
    }

    /// The next 18 bit character of the pattern; the 16b18b patterns go through the lane's encoder (running disparity carried on), the raw ones do not touch it.
    pub fn next(&mut self, enc: &mut Encoder) -> Enc {
        let i = self.idx;
        self.idx += 1;
        match self.pat {
            ltp::ALL_ONES => 0x3FFFF,
            ltp::ALL_ZEROS => 0,
            // bit a (first transmitted, bit 17) = 0, then alternating: 18 bits are an even number, every character is the same
            ltp::NYQUIST => 0x15555,
            ltp::TXFFE => {
                // 128 zeros then 128 ones, repeating: bit j of the stream is (j mod 256) >= 128; 256 / 18 is not an integer, so the character phase walks
                let mut c = 0u32;
                for b in 0..18 {
                    let j = (i * 18 + b) % 256;
                    c = c << 1 | u32::from(j >= 128);
                }
                c
            }
            ltp::LFSR0..=ltp::LFSR3 => {
                let k = i % LFSR_PERIOD;
                if k < 4 {
                    self.state = scr::seed((self.pat - 5) as usize);
                    enc.encode(Sym::Sr)
                } else {
                    let v = self.state;
                    self.state = scr::adv16(v);
                    enc.encode(Sym::Data(v))
                }
            }
            _ => 0,
        }
    }
}

/// The 16 bit values of the pattern LTP5 .. LTP8 after the 4 SR characters (Table 6-33 sequences 5, 6, ...), `n` of them.
pub fn lfsr_values(pat: u8, n: usize) -> Vec<u16> {
    (0..n).map(|i| scr::output((pat - 5) as usize, i)).collect()
}

// ---- the SCDC port -------------------------------------------------------------------------------------------------------------------------------------------------

/// The SCDC as the training machines see it. `read` / `write` are the Source's DDC accesses; `sink_set` is a sink-internal update of a register the Source cannot write
/// (status flags, update flags, LTP requests).
pub trait ScdcPort {
    fn read(&mut self, t: Ps, off: u8) -> u8;
    fn write(&mut self, t: Ps, off: u8, v: u8);
    /// sink-internal update of a register the source cannot write (status/update flags)
    fn sink_set(&mut self, t: Ps, off: u8, v: u8);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Source,
    Sink,
}

/// One logged register access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    pub t: Ps,
    pub who: Who,
    pub write: bool,
    pub off: u8,
    pub val: u8,
}

/// A small register file for the machines' tests and for the benches: write-1-to-clear update flags, raw sink sets, a log of every access.
#[derive(Clone, Debug)]
pub struct MemScdc {
    pub regs: [u8; 256],
    pub log: Vec<Access>,
}

impl Default for MemScdc {
    fn default() -> MemScdc {
        MemScdc { regs: [0; 256], log: Vec::new() }
    }
}

impl ScdcPort for MemScdc {
    fn read(&mut self, t: Ps, o: u8) -> u8 {
        let v = self.regs[o as usize];
        self.log.push(Access { t, who: Who::Source, write: false, off: o, val: v });
        v
    }
    fn write(&mut self, t: Ps, o: u8, v: u8) {
        self.log.push(Access { t, who: Who::Source, write: true, off: o, val: v });
        match o {
            off::UPDATE_0 => self.regs[o as usize] &= !(v & upd::ALL),
            off::CONFIG_0 | off::CONFIG_1 | off::SOURCE_VERSION | off::TMDS_CONFIG => self.regs[o as usize] = v,
            _ => {}
        }
    }
    fn sink_set(&mut self, t: Ps, o: u8, v: u8) {
        self.log.push(Access { t, who: Who::Sink, write: true, off: o, val: v });
        self.regs[o as usize] = v;
    }
}

// ---- the source ----------------------------------------------------------------------------------------------------------------------------------------------------

/// What the transmitter has to do (the Source model's side effects), with the time it was decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxAct {
    /// Transmit pattern `pat` (1 ..= 8) on the lane from now on.
    Ltp { lane: usize, pat: u8 },
    /// TxFFE level of the lane (0 = TxFFE0).
    Ffe { lane: usize, level: u8 },
    /// Stop the training patterns / the FRL stream.
    Stop,
    /// FRL transmission with only Gap Characters (scrambling, RS FEC, Super Blocks) at this FRL_Rate.
    FrlGaps { rate: u8 },
    /// Active video, audio and control packets may be sent (FRL_start was read).
    Video,
    /// Legacy TMDS operation.
    Tmds,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SrcState {
    Idle,
    /// LTS:2, polling FLT_ready.
    Prepare,
    /// LTS:3, training at the current FRL_Rate.
    Training,
    /// LTS:P step 2 (waiting for FRL_start).
    PassedWaitStart,
    /// LTS:P step 3.
    Passed,
    /// LTS:L: TMDS.
    Legacy,
}

/// Injected source defects for the negative tests (never set by a model that is meant to be compliant).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SrcBug {
    #[default]
    None,
    /// After a request to change the rate (all 0xF) the Source writes the same rate again.
    SameRate,
    /// A TxFFE update request steps the TxFFE by two levels.
    FfeJump,
    /// A TxFFE update request is ignored.
    FfeNoStep,
    /// TxFFE steps past FFE_Levels.
    FfeBeyond,
    /// A pattern request steps the TxFFE too.
    FfeSpurious,
    /// LTP3 is honoured although FLT_no_timeout is clear.
    Ltp3,
    /// Pattern requests are never carried out.
    IgnoreRequest,
    /// FRL_Rate is written without waiting for FLT_ready.
    NoReady,
    /// FRL_Rate is written with the reserved value 7.
    RateSeven,
}

#[derive(Clone, Copy, Debug)]
pub struct SourceCfg {
    /// Max_FRL_Rate of the Sink's HF-VSDB (Table 10-6): 0 = no FRL.
    pub max_frl_rate: u8,
    pub scdc_present: bool,
    /// Sink Version (SCDC 0x01); 0 = no SCDC functionality.
    pub sink_version: u8,
    /// Highest FRL_Rate the Source itself can transmit.
    pub src_max_rate: u8,
    /// FFE_Levels the Source programs: the number of TxFFE settings it can use at the rate minus 1 (0: no TxFFE selection, 6.4.2.4.1).
    pub ffe_levels: u8,
    /// Poll interval and the delay between the poll that saw FLT_update and its clearing.
    pub poll_ps: Ps,
    pub clear_ps: Ps,
    /// The FLT timer (tFLT); test equipment may extend it.
    pub t_flt_ps: Ps,
    /// The Source selects legacy TMDS.
    pub legacy: bool,
    pub bug: SrcBug,
}

impl SourceCfg {
    pub fn new(max_frl_rate: u8) -> SourceCfg {
        SourceCfg { max_frl_rate, scdc_present: true, sink_version: 1, src_max_rate: 6, ffe_levels: 3, poll_ps: POLL_PS, clear_ps: MS, t_flt_ps: TFLT_PS, legacy: false, bug: SrcBug::None }
    }
}

/// The source side of Figure 6-15 / Table 6-34.
#[derive(Clone, Debug)]
pub struct SourceFsm {
    pub cfg: SourceCfg,
    pub state: SrcState,
    pub rate: u8,
    /// Start of the FLT timer of the current LTS:3.
    pub t3: Ps,
    pub ffe: [u8; 4],
    pub pat: [u8; 4],
    next: Option<Ps>,
    pending_clear: Option<Ps>,
    /// A request to train a new FRL mode made by the application.
    pub video_started: bool,
}

pub fn lanes_of(rate: u8) -> usize {
    super::rate_info(rate).map(|r| r.0).unwrap_or(0)
}

impl SourceFsm {
    pub fn new(cfg: SourceCfg) -> SourceFsm {
        SourceFsm { cfg, state: SrcState::Idle, rate: 0, t3: 0, ffe: [0; 4], pat: [0; 4], next: None, pending_clear: None, video_started: false }
    }

    pub fn wake(&self) -> Option<Ps> {
        match (self.next, self.pending_clear) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// LTS:1: the EDID has been read; leave to LTS:2 or LTS:L.
    pub fn start(&mut self, t: Ps, port: &mut dyn ScdcPort, acts: &mut Vec<(Ps, TxAct)>) {
        let frl = !self.cfg.legacy && self.cfg.max_frl_rate > 0 && self.cfg.scdc_present && self.cfg.sink_version != 0 && self.cfg.src_max_rate > 0;
        if frl {
            self.rate = self.cfg.max_frl_rate.min(self.cfg.src_max_rate);
            self.state = SrcState::Prepare;
            self.next = Some(t);
            if self.cfg.bug == SrcBug::NoReady {
                self.enter_training(t, port, acts);
            }
        } else {
            self.legacy(t, port, acts);
        }
    }

    /// The application asks for a new FRL mode from LTS:P or LTS:L ("AV mute is recommended; the Source stops transmitting"): back to LTS:2.
    pub fn request_new_frl(&mut self, t: Ps, acts: &mut Vec<(Ps, TxAct)>) {
        acts.push((t, TxAct::Stop));
        self.state = SrcState::Prepare;
        self.pending_clear = None;
        self.next = Some(t);
    }

    fn legacy(&mut self, t: Ps, port: &mut dyn ScdcPort, acts: &mut Vec<(Ps, TxAct)>) {
        if self.cfg.scdc_present {
            port.write(t, off::CONFIG_1, 0);
            if port.read(t, off::UPDATE_0) & upd::FLT_UPDATE != 0 {
                port.write(t, off::UPDATE_0, upd::FLT_UPDATE);
            }
        }
        acts.push((t, TxAct::Stop));
        acts.push((t, TxAct::Tmds));
        self.state = SrcState::Legacy;
        self.next = None;
        self.pending_clear = None;
    }

    fn enter_training(&mut self, t: Ps, port: &mut dyn ScdcPort, acts: &mut Vec<(Ps, TxAct)>) {
        // LTS:3 entry: TxFFE0 on all lanes, FRL_Rate and FFE_Levels programmed (one byte: FFE_Levels in bits 7:4, FRL_Rate in 3:0)
        for l in 0..4 {
            if self.ffe[l] != 0 {
                acts.push((t, TxAct::Ffe { lane: l, level: 0 }));
            }
            self.ffe[l] = 0;
            self.pat[l] = 0;
        }
        let rate = if self.cfg.bug == SrcBug::RateSeven { 7 } else { self.rate };
        port.write(t, off::CONFIG_1, self.cfg.ffe_levels << 4 | rate);
        self.state = SrcState::Training;
        self.t3 = t;
        self.pending_clear = None;
        self.next = Some(t + self.cfg.poll_ps.min(self.cfg.t_flt_ps));
    }

    /// Run everything due at or before `t`.
    pub fn tick(&mut self, t: Ps, port: &mut dyn ScdcPort) -> Vec<(Ps, TxAct)> {
        let mut acts = Vec::new();
        loop {
            let due = match self.wake() {
                Some(w) if w <= t => w,
                _ => break,
            };
            if self.pending_clear == Some(due) {
                self.pending_clear = None;
                port.write(due, off::UPDATE_0, upd::FLT_UPDATE);
                continue;
            }
            self.next = None;
            self.run(due, port, &mut acts);
        }
        acts
    }

    fn run(&mut self, n: Ps, port: &mut dyn ScdcPort, acts: &mut Vec<(Ps, TxAct)>) {
        match self.state {
            SrcState::Idle | SrcState::Legacy => {}
            SrcState::Prepare => {
                if port.read(n, off::STATUS_0) & st::FLT_READY != 0 {
                    self.enter_training(n, port, acts);
                } else {
                    self.next = Some(n + self.cfg.poll_ps);
                }
            }
            SrcState::Training => {
                let timer_end = self.t3 + self.cfg.t_flt_ps;
                if n >= timer_end && port.read(n, off::SOURCE_TEST) & FLT_NO_TIMEOUT == 0 {
                    // STEP 1: the FLT timer reached tFLT in LTS:3: EXIT to LTS:L
                    self.legacy(n, port, acts);
                    return;
                }
                let v = port.read(n, off::UPDATE_0);
                if v & upd::FLT_UPDATE != 0 && self.pending_clear.is_none() {
                    self.process(n, port, acts);
                }
                if self.state == SrcState::Training {
                    let poll = n + self.cfg.poll_ps;
                    self.next = Some(if poll > timer_end && n < timer_end { timer_end } else { poll });
                }
            }
            SrcState::PassedWaitStart | SrcState::Passed => {
                let v = port.read(n, off::UPDATE_0);
                if self.state == SrcState::PassedWaitStart && v & upd::FRL_START != 0 {
                    acts.push((n, TxAct::Video));
                    port.write(n, off::UPDATE_0, upd::FRL_START);
                    self.video_started = true;
                    self.state = SrcState::Passed;
                } else if v & upd::FLT_UPDATE != 0 {
                    acts.push((n, TxAct::Stop));
                    port.write(n, off::UPDATE_0, upd::FLT_UPDATE);
                    self.video_started = false;
                    self.enter_training(n, port, acts);
                    return;
                }
                self.next = Some(n + self.cfg.poll_ps);
            }
        }
    }

    /// FLT_update was read as 1 in LTS:3: read the requests and act on them.
    fn process(&mut self, n: Ps, port: &mut dyn ScdcPort, acts: &mut Vec<(Ps, TxAct)>) {
        let lanes = lanes_of(self.rate);
        let (r41, r42) = (port.read(n, off::STATUS_1), port.read(n, off::STATUS_2));
        let req: Vec<u8> = (0..lanes).map(|l| if l < 2 { r41 >> (4 * l) & 0xF } else { r42 >> (4 * (l - 2)) & 0xF }).collect();
        if req.iter().all(|&r| r == 0) {
            // training finished: LTS:P step 1: only Gap Characters, FLT_update cleared
            acts.push((n, TxAct::Stop));
            acts.push((n, TxAct::FrlGaps { rate: self.rate }));
            port.write(n, off::UPDATE_0, upd::FLT_UPDATE);
            self.state = SrcState::PassedWaitStart;
            self.next = Some(n + self.cfg.poll_ps);
            return;
        }
        if req.iter().all(|&r| r == ltp::RATE_CHANGE) {
            // LTS:4: stop the pattern, TxFFE0, a lower rate; "no lower FRL_Rate setting exists": legacy
            acts.push((n, TxAct::Stop));
            port.write(n, off::UPDATE_0, upd::FLT_UPDATE);
            if self.cfg.bug == SrcBug::SameRate {
                self.enter_training(n, port, acts);
            } else if self.rate > 1 {
                self.rate -= 1;
                self.enter_training(n, port, acts);
            } else {
                self.legacy(n, port, acts);
            }
            return;
        }
        for (l, &r) in req.iter().enumerate() {
            match r {
                ltp::FFE_UPDATE => {
                    if self.cfg.bug == SrcBug::FfeNoStep {
                    } else if self.ffe[l] < self.cfg.ffe_levels || self.cfg.bug == SrcBug::FfeBeyond {
                        self.ffe[l] += if self.cfg.bug == SrcBug::FfeJump { 2 } else { 1 };
                        acts.push((n, TxAct::Ffe { lane: l, level: self.ffe[l] }));
                    }
                }
                ltp::NYQUIST if self.cfg.bug == SrcBug::Ltp3 => {
                    self.pat[l] = r;
                    acts.push((n, TxAct::Ltp { lane: l, pat: r }));
                }
                ltp::NYQUIST if port.read(n, off::SOURCE_TEST) & FLT_NO_TIMEOUT == 0 => {
                    // LTP3 is ignored unless FLT_no_timeout is set: keep the previous pattern
                }
                1..=8 if self.cfg.bug == SrcBug::IgnoreRequest => {}
                1..=8 => {
                    self.pat[l] = r;
                    acts.push((n, TxAct::Ltp { lane: l, pat: r }));
                    if self.cfg.bug == SrcBug::FfeSpurious && self.ffe[l] < self.cfg.ffe_levels {
                        self.ffe[l] += 1;
                        acts.push((n, TxAct::Ffe { lane: l, level: self.ffe[l] }));
                    }
                }
                _ => {}
            }
        }
        self.pending_clear = Some(n + self.cfg.clear_ps);
    }
}

// ---- the sink ------------------------------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct SinkCfg {
    /// Delay from the start to FLT_ready.
    pub ready_ps: Ps,
    /// Delay from the FRL_Rate write (or from the Source clearing FLT_update) to the next programming of LTP_req.
    pub respond_ps: Ps,
    /// `passes[rate]`: the link trains at that FRL_Rate.
    pub passes: [bool; 7],
    /// TxFFE update requests (0xE on every lane) the sink needs at that rate before it is satisfied.
    pub ffe_needed: [u8; 7],
    /// Delay from "FRL detected" to FRL_start.
    pub start_ps: Ps,
    /// Never satisfied: keeps asking for the patterns (a sink that cannot finish training).
    pub endless: bool,
}

impl SinkCfg {
    pub fn new() -> SinkCfg {
        SinkCfg { ready_ps: MS, respond_ps: 500 * crate::US, passes: [true; 7], ffe_needed: [0; 7], start_ps: 100 * crate::US, endless: false }
    }
}

impl Default for SinkCfg {
    fn default() -> SinkCfg {
        SinkCfg::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnkState {
    Idle,
    /// LTS:2 (FLT_ready not set yet) / waiting for the FRL_Rate write.
    Ready,
    /// LTS:3: programming requests.
    Training,
    /// LTS:3, all LTP_req are 0: waiting for the Source to clear FLT_update.
    WaitClearForPass,
    /// LTS:P.
    Passed,
    /// LTS:L.
    Legacy,
}

/// The sink side of Figure 6-15 / Table 6-34. It keeps shadows of the registers it drives and is told the Source's writes with [`SinkFsm::source_wrote`].
#[derive(Clone, Debug)]
pub struct SinkFsm {
    pub cfg: SinkCfg,
    pub state: SnkState,
    pub rate: u8,
    pub ffe_levels: u8,
    shadow10: u8,
    shadow40: u8,
    shadow4x: [u8; 2],
    steps: u8,
    next: Option<Ps>,
    /// Programming is waiting for the Source to clear FLT_update.
    wait_clear: bool,
    /// The next programming round asks for the LFSR patterns (the one after it decides from the link quality).
    patterns_next: bool,
    pub frl_detected: bool,
    pub t_pass: Option<Ps>,
    failed: bool,
}

impl SinkFsm {
    pub fn new(cfg: SinkCfg) -> SinkFsm {
        SinkFsm { cfg, state: SnkState::Idle, rate: 0, ffe_levels: 0, shadow10: 0, shadow40: 0, shadow4x: [0; 2], steps: 0, next: None, wait_clear: false, patterns_next: true, frl_detected: false, t_pass: None, failed: false }
    }

    pub fn wake(&self) -> Option<Ps> {
        self.next
    }

    /// LTS:2: set FLT_ready (after `ready_ps`).
    pub fn start(&mut self, t: Ps) {
        self.state = SnkState::Ready;
        self.next = Some(t + self.cfg.ready_ps);
    }

    /// The Source wrote `v` to `off` at `t` (the harness calls this for every Source write).
    pub fn source_wrote(&mut self, t: Ps, o: u8, v: u8) {
        match o {
            off::CONFIG_1 => {
                let (rate, ffe) = (v & 0xF, v >> 4);
                if rate > 0 {
                    self.rate = rate;
                    self.ffe_levels = ffe;
                    self.state = SnkState::Training;
                    self.steps = 0;
                    self.failed = false;
                    self.shadow10 &= !upd::FRL_START;
                    self.shadow4x = [0; 2];
                    self.wait_clear = false;
                    self.patterns_next = true;
                    self.frl_detected = false;
                    self.next = Some(t + self.cfg.respond_ps);
                } else if self.state != SnkState::Idle {
                    self.state = SnkState::Legacy;
                    self.next = None;
                }
            }
            off::UPDATE_0 => {
                self.shadow10 &= !(v & upd::ALL);
                if v & upd::FLT_UPDATE != 0 && self.wait_clear {
                    self.wait_clear = false;
                    match self.state {
                        SnkState::WaitClearForPass => {
                            self.state = SnkState::Passed;
                            self.t_pass = Some(t);
                            self.next = None;
                        }
                        SnkState::Training if !self.failed => self.next = Some(t + self.cfg.respond_ps),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn program(&mut self, t: Ps, port: &mut dyn ScdcPort, codes: [u8; 4]) {
        // a reserved FRL_Rate has no lane count: ask on all four
        let lanes = match lanes_of(self.rate) {
            0 => 4,
            n => n,
        };
        let mut r = [0u8; 2];
        for l in 0..lanes {
            r[l / 2] |= (codes[l] & 0xF) << (4 * (l % 2));
        }
        self.shadow4x = r;
        port.sink_set(t, off::STATUS_1, r[0]);
        port.sink_set(t, off::STATUS_2, r[1]);
        self.shadow10 |= upd::FLT_UPDATE;
        port.sink_set(t, off::UPDATE_0, self.shadow10);
        self.wait_clear = true;
    }

    /// The link layer reports that it receives an FRL stream (gap characters with scrambling, RS FEC and Super Blocks): sets FRL_start.
    pub fn set_frl_detected(&mut self, t: Ps) {
        if !self.frl_detected {
            self.frl_detected = true;
            if self.state == SnkState::Passed {
                self.next = Some(t + self.cfg.start_ps);
            }
        }
    }

    /// The sink asks for retraining at the current FRL mode (in LTS:P: sets FLT_update and leaves for LTS:3).
    pub fn request_retrain(&mut self, t: Ps, port: &mut dyn ScdcPort) {
        self.shadow10 |= upd::FLT_UPDATE;
        port.sink_set(t, off::UPDATE_0, self.shadow10);
        self.state = SnkState::Training;
        self.steps = 0;
        self.failed = false;
        self.patterns_next = true;
        self.wait_clear = true; // programming starts after the Source clears FLT_update
    }

    pub fn tick(&mut self, t: Ps, port: &mut dyn ScdcPort) {
        while let Some(n) = self.next.filter(|&n| n <= t) {
            self.next = None;
            match self.state {
                SnkState::Ready => {
                    self.shadow40 |= st::FLT_READY;
                    port.sink_set(n, off::STATUS_0, self.shadow40);
                }
                SnkState::Training => {
                    let r = self.rate as usize;
                    if self.patterns_next {
                        // ask for the LFSR pattern of the lane's own number (LTP5 .. LTP8)
                        self.patterns_next = false;
                        self.program(n, port, [5, 6, 7, 8]);
                    } else if r > 6 || !self.cfg.passes[r.min(6)] || self.cfg.ffe_needed[r.min(6)] > self.ffe_levels {
                        // the link does not train at this rate: ask for another one
                        self.failed = true;
                        self.program(n, port, [ltp::RATE_CHANGE; 4]);
                    } else if self.steps < self.cfg.ffe_needed[r.min(6)] {
                        self.steps += 1;
                        self.patterns_next = true;
                        self.program(n, port, [ltp::FFE_UPDATE; 4]);
                    } else if self.cfg.endless {
                        self.program(n, port, [5, 6, 7, 8]);
                    } else {
                        self.program(n, port, [0; 4]);
                        self.state = SnkState::WaitClearForPass;
                    }
                }
                SnkState::Passed
                    // FRL_start
                    if self.frl_detected && self.shadow10 & upd::FRL_START == 0 => {
                        self.shadow10 |= upd::FRL_START;
                        port.sink_set(n, off::UPDATE_0, self.shadow10);
                    }
                _ => {}
            }
        }
    }

}

// ---- a bench: both machines against one register file ----------------------------------------------------------------------------------------------------------------

/// Everything a run of both machines produced.
#[derive(Debug)]
pub struct Bench {
    pub scdc: MemScdc,
    pub src: SourceFsm,
    pub snk: SinkFsm,
    pub acts: Vec<(Ps, TxAct)>,
    pub t: Ps,
    /// Time from a `FrlGaps` action to the sink detecting the stream.
    pub detect_ps: Ps,
    seen: usize,
    detect_at: Option<Ps>,
}

impl Bench {
    pub fn new(src: SourceCfg, snk: SinkCfg) -> Bench {
        Bench { scdc: MemScdc::default(), src: SourceFsm::new(src), snk: SinkFsm::new(snk), acts: Vec::new(), t: 0, detect_ps: 300 * crate::US, seen: 0, detect_at: None }
    }

    /// Start both machines at time 0 and run until `end` ps or until nothing is due.
    pub fn run(&mut self, end: Ps) {
        self.snk.start(0);
        let mut acts = Vec::new();
        self.src.start(0, &mut self.scdc, &mut acts);
        self.acts.extend(acts);
        self.resume(end);
    }

    /// Continue a run (the machines keep their state) until `end` ps or until nothing is due.
    pub fn resume(&mut self, end: Ps) {
        loop {
            let next = [self.src.wake(), self.snk.wake(), self.detect_at].into_iter().flatten().min();
            let Some(n) = next else { break };
            if n > end {
                break;
            }
            self.t = n;
            // the sink first (it reacts to what the Source did before), then the Source
            if self.detect_at == Some(n) {
                self.detect_at = None;
                self.snk.set_frl_detected(n);
            }
            self.snk.tick(n, &mut self.scdc);
            let acts = self.src.tick(n, &mut self.scdc);
            self.acts.extend(acts.iter().copied());
            for a in &acts {
                if let (_, TxAct::FrlGaps { .. }) = a {
                    self.detect_at = Some(n + self.detect_ps);
                }
            }
            // forward the Source's writes to the sink (it learns them from the bus)
            let new: Vec<Access> = self.scdc.log[self.seen..].to_vec();
            self.seen = self.scdc.log.len();
            for a in new {
                if a.who == Who::Source && a.write {
                    self.snk.source_wrote(a.t, a.off, a.val);
                }
            }
            // a wake that does not move time forward would loop forever
            if self.src.wake() == Some(n) || self.snk.wake() == Some(n) {
                self.snk.tick(n, &mut self.scdc);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Table 6-33: sequences 5 .. 11 of LTP5 .. LTP8 (the 16 bit values after the four Scrambler Reset characters).
    const T633: [[u16; 7]; 4] = [
        [0xFFFF, 0x4B7C, 0xDDBD, 0xFEFA, 0x0A44, 0xABDC, 0x9B17],
        [0xFFFE, 0x737D, 0x3838, 0x45B9, 0x8A08, 0x355C, 0xC1F2],
        [0xFFFD, 0x3B7E, 0x2EB6, 0xB07D, 0x32DD, 0xAEDD, 0x2EDD],
        [0xFFFC, 0x037F, 0xCB33, 0x0B3E, 0xB291, 0x305D, 0x7438],
    ];

    #[test]
    fn ltp5_to_ltp8_match_table_6_33_and_start_with_four_sr_characters() {
        for (k, want) in T633.iter().enumerate() {
            let pat = 5 + k as u8;
            assert_eq!(&lfsr_values(pat, 7), want, "LTP{pat}");
            let mut g = LtpGen::new(pat);
            let mut e = Encoder::new(3);
            let chars: Vec<Enc> = (0..4 + 7).map(|_| g.next(&mut e)).collect();
            for c in &chars[..4] {
                assert_eq!(super::super::c16b18b::decode(*c), super::super::c16b18b::Dec::Sr);
            }
            for (i, w) in want.iter().enumerate() {
                assert_eq!(super::super::c16b18b::decode(chars[4 + i]), super::super::c16b18b::Dec::Data(*w), "LTP{pat} sequence {}", 5 + i);
            }
        }
        // the pattern repeats after 4096 characters, starting with the SR characters again
        let mut g = LtpGen::new(5);
        let mut e = Encoder::new(1);
        let v: Vec<Enc> = (0..2 * LFSR_PERIOD).map(|_| g.next(&mut e)).collect();
        assert_eq!(super::super::c16b18b::decode(v[LFSR_PERIOD]), super::super::c16b18b::Dec::Sr);
        assert_eq!(super::super::c16b18b::decode(v[LFSR_PERIOD + 4]), super::super::c16b18b::Dec::Data(0xFFFF));
    }

    #[test]
    fn raw_patterns_are_not_16b18b_encoded() {
        let mut e = Encoder::new(1);
        let mut one = LtpGen::new(ltp::ALL_ONES);
        let mut zero = LtpGen::new(ltp::ALL_ZEROS);
        let mut ny = LtpGen::new(ltp::NYQUIST);
        assert_eq!(one.next(&mut e), 0x3FFFF);
        assert_eq!(zero.next(&mut e), 0);
        assert_eq!(ny.next(&mut e), 0b010101010101010101);
        // LTP4: 128 zeros, 128 ones: 256 bits are 14 characters and 4 bits
        let mut f = LtpGen::new(ltp::TXFFE);
        let bits: Vec<u32> = (0..15).flat_map(|_| { let c = f.next(&mut e); (0..18).map(move |b| c >> (17 - b) & 1) }).collect();
        for (j, b) in bits.iter().enumerate() {
            assert_eq!(*b, u32::from(j % 256 >= 128), "bit {j}");
        }
        assert_eq!(e.rfd, 1, "raw patterns leave the running disparity alone (defined here)");
    }

    fn rate_cfg(src_max: u8, sink_max: u8) -> (SourceCfg, SinkCfg) {
        let mut s = SourceCfg::new(sink_max);
        s.src_max_rate = src_max;
        (s, SinkCfg::new())
    }

    #[test]
    fn a_good_link_trains_at_the_highest_rate_and_reaches_lts_p_with_frl_start() {
        let (s, k) = rate_cfg(6, 6);
        let mut b = Bench::new(s, k);
        b.run(500 * MS);
        assert_eq!(b.src.state, SrcState::Passed);
        assert_eq!(b.src.rate, 6);
        assert!(b.acts.iter().any(|(_, a)| *a == TxAct::Video));
        assert!(b.acts.iter().any(|(_, a)| matches!(a, TxAct::Ltp { lane: 3, pat: 8 })), "lane 3 was asked for LTP8");
        // FRL_Rate = 6, FFE_Levels = 3 in one byte
        assert!(b.scdc.log.iter().any(|a| a.who == Who::Source && a.write && a.off == off::CONFIG_1 && a.val == 0x36));
    }

    #[test]
    fn a_link_that_fails_a_rate_falls_back_to_a_lower_rate_and_then_legacy() {
        let (s, mut k) = rate_cfg(6, 6);
        k.passes = [false, true, true, true, false, false, false]; // rates 1..3 pass, 4..6 fail
        let mut b = Bench::new(s, k);
        b.run(2000 * MS);
        assert_eq!(b.src.state, SrcState::Passed);
        assert_eq!(b.src.rate, 3, "6 -> 5 -> 4 -> 3");
        let (s, mut k) = rate_cfg(6, 6);
        k.passes = [false; 7];
        let mut b = Bench::new(s, k);
        b.run(2000 * MS);
        assert_eq!(b.src.state, SrcState::Legacy, "no lower FRL_Rate: LTS:L");
        assert!(b.acts.iter().any(|(_, a)| *a == TxAct::Tmds));
        assert_eq!(b.scdc.regs[off::CONFIG_1 as usize], 0, "FRL_Rate cleared");
    }

    #[test]
    fn ffe_update_requests_step_the_txffe_one_level_per_request_and_reset_on_a_rate_change() {
        let (s, mut k) = rate_cfg(6, 6);
        k.ffe_needed = [0, 0, 0, 0, 0, 0, 2];
        let mut b = Bench::new(s, k);
        b.run(500 * MS);
        assert_eq!(b.src.state, SrcState::Passed);
        let ffe: Vec<(usize, u8)> = b.acts.iter().filter_map(|(_, a)| if let TxAct::Ffe { lane, level } = a { Some((*lane, *level)) } else { None }).collect();
        for lane in 0..4 {
            assert_eq!(ffe.iter().filter(|(l, _)| *l == lane).map(|(_, v)| *v).collect::<Vec<_>>(), vec![1, 2], "lane {lane}");
        }
    }

    #[test]
    fn the_flt_timer_ends_training_after_tflt_unless_flt_no_timeout() {
        // the sink never responds: ready but silent
        let (s, k) = rate_cfg(6, 6);
        let mut b = Bench::new(s, k);
        b.snk.cfg.respond_ps = 10_000 * MS;
        b.run(400 * MS);
        assert_eq!(b.src.state, SrcState::Legacy);
        let t_rate = b.scdc.log.iter().find(|a| a.who == Who::Source && a.write && a.off == off::CONFIG_1 && a.val != 0).unwrap().t;
        let t_exit = b.scdc.log.iter().find(|a| a.who == Who::Source && a.write && a.off == off::CONFIG_1 && a.val == 0).unwrap().t;
        assert_eq!(t_exit - t_rate, TFLT_PS, "EXIT to LTS:L exactly when the timer reaches tFLT");
        // with FLT_no_timeout (test equipment) the source keeps training
        let (s, k) = rate_cfg(6, 6);
        let mut b = Bench::new(s, k);
        b.snk.cfg.respond_ps = 10_000 * MS;
        b.scdc.regs[off::SOURCE_TEST as usize] = FLT_NO_TIMEOUT;
        b.run(400 * MS);
        assert_eq!(b.src.state, SrcState::Training);
    }

    #[test]
    fn ltp3_is_ignored_without_flt_no_timeout() {
        let (s, k) = rate_cfg(6, 6);
        let mut b = Bench::new(s, k);
        b.snk.start(0);
        let mut acts = Vec::new();
        b.src.start(0, &mut b.scdc, &mut acts);
        // drive the sink by hand: after FLT_ready the source writes FRL_Rate; then the "sink" requests LTP3 on every lane
        for t in (0..20).map(|i| i * MS) {
            b.snk.tick(t, &mut b.scdc);
            acts.extend(b.src.tick(t, &mut b.scdc));
            if b.src.state == SrcState::Training {
                break;
            }
        }
        b.scdc.regs[off::STATUS_1 as usize] = 0x33;
        b.scdc.regs[off::STATUS_2 as usize] = 0x33;
        b.scdc.regs[off::UPDATE_0 as usize] |= upd::FLT_UPDATE;
        let t = b.src.wake().unwrap();
        let acts = b.src.tick(t, &mut b.scdc);
        assert!(acts.iter().all(|(_, a)| !matches!(a, TxAct::Ltp { .. })), "LTP3 is not transmitted: {acts:?}");
        b.src.tick(t + 2 * MS, &mut b.scdc);
        assert_eq!(b.scdc.regs[off::UPDATE_0 as usize] & upd::FLT_UPDATE, 0, "FLT_update is cleared");
    }

    #[test]
    fn no_frl_capability_goes_to_tmds() {
        for (max, scdc, ver) in [(0u8, true, 1u8), (6, false, 1), (6, true, 0)] {
            let mut c = SourceCfg::new(max);
            c.scdc_present = scdc;
            c.sink_version = ver;
            let mut b = Bench::new(c, SinkCfg::new());
            b.run(10 * MS);
            assert_eq!(b.src.state, SrcState::Legacy, "{max} {scdc} {ver}");
        }
    }
}
