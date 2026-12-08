// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `hmc` models as a Carcilator foreign module.
//!
//! [`HmcHostMon`]: CLOCKED on the link clock. It is the HOST of the link: it drives the pins of the SV reference cube (`rtl/hmc_ref/hmc_cube.sv`), trains the link
//! (Power-On and Initialization steps 4 and 5), runs the seeded traffic of `hmc::host::Host` through its link end, optionally corrupts FLITs on the wire, performs
//! a link retraining pulse and a sleep (LxRXPS) and judges BOTH directions with `hmc::chk::Checker`. It ends the run with `$finish`.
//! The lane level: the host's beats go through `hmc::phy::Tx` and reach the cube as 128 line bits (`rx_lo` / `rx_hi`) that the SV PHY receiver (`rtl/hmc_ref/hmc_phy.sv`)
//! descrambles; the cube's beats are serialized and scrambled by the SV PHY transmitter, whose line bits arrive on `txl_lo` / `txl_hi` and are judged by `hmc::phy::LineChk`
//! (PH1 .. PH5 of the cube direction are therefore judged against an implementation that shares no code with `phy.rs`).
//!
//! Time frame: the host's own outputs are attributed to the edge they are set at; the cube's outputs sampled at the edge T were launched at T - CLK_PS.
//! Every output is set on EVERY evaluation. An unknown (X / Z) input is counted and fails the run (never indexed or trusted).
//!
//! Output lines: `HMC VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>`; at the end `HMC E2E PASS [<instance>] <counters>` or
//! `HMC E2E FAIL [<instance>]: <reason>`, then `HMC RULES [<instance>] <sorted ids>`, then `$finish`.
//!
//! Parameters (longint): CLK_PS, DENS, BLOCK, CUBE_ID, TOTAL (requests), WINDOW, PWR (0 none, 1 retraining pulse, 2 sleep, 3 both), LRP_NS, SLEEP_NS, OP_NS (high time before the
//! sleep), MAXC (watchdog in clocks), RXTOK. Plusargs: +SEED=n, +FLIPH=n / +FLIPC=n (corrupt the n-th non-NULL FLIT of that direction, counted from the link start; n=1 is the first), +HQ=n (host link
//! quirk: 1 no StartRetry, 2 no ClearErrorAbort, 3 altered replay, 4 new packet before replay), +PHYF=n (physical-layer defect: 1/2 PH1,
//! 3/4 PH2, 5/6 PH3, 7/8 PH4, 9/10 PH5; odd = host transmitter (`hmc::phy`), even = cube transmitter (`hmc_phy.sv`, which also has 12 = PH5 and 14 = PH4)), +PHYO=1 (legal board: lane
//! reversal and polarity inversion in both directions), +TS1HOLD=n (cube TS1 sequence increments every n characters, 1 / 2 / 4), +HMC_QUIET. Both directions are judged at line
//! level (`Checker::beat_line`). Without a PHYF the SV receiver's findings (`rxd_rev`, `rxd_inv`) must equal the host wire's reversal and inversion.

#![allow(clippy::too_many_arguments, clippy::collapsible_if)]

use carcilator_rt::foreign::{Foreign, Init, Io};
use hmc::addr::{Density, MaxBlock};
use hmc::chk::{C2H, ChkCfg, Checker, H2C, Pin};
use hmc::cube::CubeCfg;
use hmc::host::{Host, HostCfg};
use hmc::pkt::{Flit, Rev};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ph {
    /// waiting for the end of reset
    Reset,
    /// idle clocks before the first beat
    Pre(u32),
    /// host NULL FLITs (Figure 9); leaves when the cube's NULL FLITs were seen and `n` clocks passed
    Null1(u32),
    /// host TS1; leaves when the cube's TS1 was seen and `n` clocks passed
    Ts1(u32),
    /// host NULL FLITs after TS1 until the cube's NULL FLITs after its TS1 arrive
    Null2,
    /// link layer active, traffic; the host link keeps running
    Run,
    /// quiet clocks after the traffic (link running)
    Quiet(u32),
    /// LxRXPS low pulse
    Low(u32),
    /// down mode at initialization: LxRXPS is held LOW through the release of P_RST_N for this many clocks (HMC 2.1 Power State Management, Table 8)
    Down(u32),
    /// SLEEPQ: LxRXPS low, the host still runs until its open requests are answered and LxTXPS has fallen, then the sleep proper
    Drain,
    /// LxRXPS high, a few idle clocks, then retraining
    Wake(u32),
    /// LxRXPS high for this many clocks (tOP) before the next low (link running)
    High(u32),
    /// sleep (LxRXPS low) and the clocks left
    Sleep(u32),
    Done(u32),
}

pub struct HmcHostMon {
    name: String,
    quiet: bool,
    chk: Checker,
    host: Host,
    ph: Ph,
    pwr: u32,
    /// revision 1.1 run: FLIT-level link (no lane-level PHY)
    rev1: bool,
    /// +RESUME=1: half of the requests before the sleep, the host quiesces first, the other half after the wake (SEQ, tokens and the retry pointers continue across the sleep)
    resume: bool,
    /// +SLEEPQ=n (a host defect): 1 sleep entered with requests outstanding (PS1), 2 a request sent after LxRXPS fell (PS2)
    sleepq: u32,
    split: usize,
    down_clks: u32,
    down_pin: bool,
    pulse_done: bool,
    op_done: bool,
    sleep_done: bool,
    clk: u64,
    lrp: u32,
    sleep: u32,
    op: u32,
    maxc: u64,
    cyc: u64,
    seed: u64,
    flip: [Option<(u64, u128)>; 2],
    nflit: [u64; 2],
    /// HQ=4 (a packet before the retransmission ends): the host quirk needs a retry with room in the retry buffer, so the H2C flip re-arms until the early packet has been sent
    hq4: bool,
    /// a PHYF defect is active: the SV receiver's orientation findings are not cross-checked
    phyf: bool,
    /// after a retraining pulse or sleep the cube's NULL / TS1 are stale until its LxTXPS has fallen and risen again (HMC 2.1 Table 113: LxTXPS follows LxRXPS)
    txps_wait: Option<bool>,
    hits: u64,
    seen_cube_null: bool,
    seen_cube_ts1: bool,
    rxps: bool,
    txps_prev: bool,
    rst_prev: bool,
    rst_seen_low: bool,
    printed: usize,
    xs: u64,
    i: [usize; 13],
    o: [usize; 6],
    trains: u32,
    done: bool,
    link_failed_seen: bool,
    trace: u32,
    last_act: u64,
    /// the FLIT the host sent one clock ago (a packet in transmission)
    hf_prev: u128,
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("hmc: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("hmc: instance {} has no output port `{n}`", init.instance))
}

fn param(init: &Init<'_>, n: &str, d: i64) -> i64 {
    init.param_int(n).unwrap_or(d)
}

/// a parameter that a plusarg of the same name overrides (one build serves many runs)
fn pp(init: &Init<'_>, n: &str, d: i64) -> i64 {
    plus(init, &format!("{n}=")).map_or_else(|| param(init, n, d), |v| v as i64)
}

fn plus(init: &Init<'_>, n: &str) -> Option<u64> {
    init.plusarg(n).and_then(|v| v.parse().ok())
}

impl Foreign for HmcHostMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let clk = param(init, "CLK_PS", 640) as u64;
        let rev = if param(init, "REV", 2) == 1 { Rev::V1_1 } else { Rev::V2_1 };
        let seed = plus(init, "SEED=").unwrap_or(0);
        let mut cc = CubeCfg::new(rev);
        cc.cube_id = param(init, "CUBE_ID", 1) as u8;
        cc.density = if param(init, "DENS", 0) == 0 { Density::G4 } else { Density::G8 };
        cc.block = [MaxBlock::B32, MaxBlock::B64, MaxBlock::B128, MaxBlock::B256][(param(init, "BLOCK", 1) & 3) as usize];
        cc.link.rx_tokens = param(init, "RXTOK", 128) as u32;
        let mut hc = HostCfg::new(rev);
        hc.seed = seed.wrapping_add(1);
        hc.total = pp(init, "TOTAL", 300) as usize;
        hc.window = param(init, "WINDOW", 16) as usize;
        hc.only = command_class(plus(init, "CLASS=").unwrap_or(0) as u32);
        hc.only.retain(|n| rev == Rev::V2_1 || hmc::cmd::by_name(n).since == 1);
        let class256 = hc.only.iter().any(|n| n.contains("256"));
        hc.cub = cc.cube_id;
        hc.density = cc.density;
        hc.block = cc.block;
        hc.link.rx_tokens = param(init, "RXTOK", 128) as u32;
        let mut k = ChkCfg::new(rev);
        k.cube = cc.clone();
        k.cube_id = cc.cube_id;
        k.irtry_tx = [hc.link.irtry_tx, cc.link.irtry_tx];
        k.rx_cap = [cc.link.rx_tokens, hc.link.rx_tokens];
        k.clk_ps = clk;
        k.max_resp_flits = if class256 { 17 } else { 9 };
        let clocks = |ns: i64| ((ns as u64 * 1000) / clk) as u32;
        let hc_total = hc.total;
        let mut host = Host::new(hc);
        match plus(init, "HQ=").unwrap_or(0) {
            1 => host.link.quirks.no_start_retry = true,
            2 => host.link.quirks.no_clear_error = true,
            3 => host.link.quirks.replay_alter = true,
            4 => host.link.quirks.new_before_replay = true,
            _ => {}
        }
        let hold = plus(init, "TS1HOLD=").unwrap_or(1) as u32;
        k.ts1_hold[C2H] = hold;
        // +PHYO=1: a legal board (host lanes reversed, some lanes inverted); +PHYF=n: a physical-layer defect, one rule each (1/2 PH1, 3/4 PH2, 5/6 PH3, 7/8 PH4, 9/10 PH5; odd = host, even = cube)
        if plus(init, "PHYO=") == Some(1) {
            host.phy.orient = hmc::phy::Orient { reversed: true, invert: 0x8421 };
        }
        match plus(init, "PHYF=").unwrap_or(0) {
            1 => host.phy.quirks.poly_tap = Some(27),
            3 => host.phy.quirks.same_seed = true,
            5 => host.phy.quirks.zero_lane = Some(7),
            7 => host.phy.quirks.ts1_bad_field = true,
            9 => host.phy.quirks.flip_reversal_on_retrain = true,
            _ => {}
        }
        let mut flip = [None, None];
        if let Some(c) = plus(init, "FLIPH=") {
            flip[H2C] = Some((c, 1u128 << 70));
        }
        if let Some(c) = plus(init, "FLIPC=") {
            flip[C2H] = Some((c, 1u128 << 70));
        }
        HmcHostMon {
            name: init.instance.to_string(),
            quiet: init.test_plusarg("HMC_QUIET"),
            chk: Checker::new(k),
            host,
            ph: Ph::Reset,
            pwr: pp(init, "PWR", 0) as u32,
            rev1: rev == Rev::V1_1,
            resume: plus(init, "RESUME=") == Some(1) || plus(init, "SLEEPQ=").unwrap_or(0) != 0,
            sleepq: plus(init, "SLEEPQ=").unwrap_or(0) as u32,
            split: hc_total / 2,
            down_pin: false,
            down_clks: if plus(init, "DOWN=") == Some(1) { clocks(pp(init, "DOWN_NS", 1_100_000)) } else { 0 },
            pulse_done: false,
            op_done: false,
            sleep_done: false,
            clk,
            lrp: clocks(pp(init, "LRP_NS", 160)),
            sleep: clocks(pp(init, "SLEEP_NS", 1_100_000)),
            op: clocks(pp(init, "OP_NS", 1_100_000)),
            maxc: param(init, "MAXC", 8_000_000) as u64,
            cyc: 0,
            seed,
            flip,
            nflit: [0; 2],
            hq4: plus(init, "HQ=") == Some(4),
            phyf: plus(init, "PHYF=").unwrap_or(0) != 0,
            txps_wait: None,
            hits: 0,
            seen_cube_null: false,
            seen_cube_ts1: false,
            rxps: plus(init, "DOWN=") != Some(1),
            txps_prev: true,
            rst_prev: false,
            rst_seen_low: false,
            printed: 0,
            xs: 0,
            i: ["rst_n", "tx_k", "tx_lo", "tx_hi", "txps", "obs_v", "obs_vault", "obs_bank", "link_failed", "txl_lo", "txl_hi", "rxd_rev", "rxd_inv"].map(|n| idx_in(init, n)),
            o: ["rx_k", "rx_lo", "rx_hi", "rxps", "done", "viol"].map(|n| idx_out(init, n)),
            trains: 0,
            done: false,
            link_failed_seen: false,
            last_act: 0,
            hf_prev: 0,
            trace: plus(init, "HMC_TRACE=").unwrap_or(0) as u32,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive(io, 0, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if self.done {
            self.drive(io, 0, 0);
            return;
        }
        let t = io.time();
        if self.down_clks > 0 && !self.down_pin {
            // down mode at initialization: LxRXPS is LOW from the start, before P_RST_N rises (tIS)
            self.down_pin = true;
            self.chk.pin(t, Pin::Rxps, false);
        }
        let rst_x = io.input_has_x(self.i[0]);
        let rst = !rst_x && io.input_u64(self.i[0]) & 1 == 1;
        // P_RST_N of the testbench, observed at clock granularity
        if !rst && !rst_x && !self.rst_seen_low {
            self.rst_seen_low = true;
            self.chk.pin(t, Pin::Rst, false);
        }
        if rst && !self.rst_prev && self.rst_seen_low {
            self.chk.pin(t, Pin::Rst, true);
            if self.down_clks > 0 {
                self.txps_wait = Some(false);
                self.ph = Ph::Down(self.down_clks);
            } else {
                self.ph = Ph::Pre(20);
            }
        }
        self.rst_prev = rst;
        if !rst {
            self.drive(io, 0, 0);
            return;
        }
        self.cyc += 1;
        // ---- sample the cube: launched one clock ago
        let tc = t.saturating_sub(self.clk);
        // an unknown value counts only on a pin that carries information this clock: k, txps and link_failed always, the FLIT in a FLIT beat, vault / bank in an observation
        let xk = [1usize, 4, 5, 8].iter().any(|&j| io.input_has_x(self.i[j]));
        let xd = !xk && io.input_u64(self.i[1]) & 3 == 3 && (io.input_has_x(self.i[2]) || io.input_has_x(self.i[3]));
        let xo = !xk && io.input_u64(self.i[5]) & 1 == 1 && (io.input_has_x(self.i[6]) || io.input_has_x(self.i[7]));
        let xl = !xk && io.input_u64(self.i[1]) & 3 != 0 && (io.input_has_x(self.i[9]) || io.input_has_x(self.i[10]));
        let x = xk || xd || xo || xl;
        let (mut ck, mut cf, mut cl) = (0u8, 0u128, 0u128);
        if x {
            self.xs += 1;
        } else {
            ck = (io.input_u64(self.i[1]) & 3) as u8;
            cf = io.input_u64(self.i[2]) as u128 | (io.input_u64(self.i[3]) as u128) << 64;
            cl = io.input_u64(self.i[9]) as u128 | (io.input_u64(self.i[10]) as u128) << 64;
            if io.input_u64(self.i[8]) & 1 == 1 {
                self.link_failed_seen = true;
            }
            let txps = io.input_u64(self.i[4]) & 1 == 1;
            match self.txps_wait {
                Some(false) if !txps => self.txps_wait = Some(true),
                Some(true) if txps => self.txps_wait = None,
                _ => {}
            }
            if txps != self.txps_prev {
                self.txps_prev = txps;
                self.chk.pin(tc, Pin::Txps, txps);
            }
            if io.input_u64(self.i[5]) & 1 == 1 {
                self.chk.obs(tc, io.input_u64(self.i[6]) as u8, io.input_u64(self.i[7]) as u8);
            }
        }
        if ck == 3 && cf == 0 && matches!(self.ph, Ph::Null1(_)) && self.txps_wait.is_none() {
            self.seen_cube_null = true;
        }
        if ck == 2 && self.txps_wait.is_none() {
            self.seen_cube_ts1 = true;
        }
        if self.trace > 0 && ck == 3 && cf != 0 {
            self.trace -= 1;
            io.print(&format!("HMC TRACE C2H t={tc} {cf:032x}\n"));
        }
        if ck == 3 && cf != 0 {
            self.last_act = self.cyc;
        }
        // the receiver sees the wire (possibly corrupted); the checker the transmitter's FLIT
        let mut rx: Flit = if ck == 3 { cf } else { 0 };
        if let Some((at, m)) = self.flip[C2H] {
            if rx != 0 && matches!(self.ph, Ph::Run | Ph::Quiet(_) | Ph::High(_)) {
                self.nflit[C2H] += 1;
            }
            if self.nflit[C2H] >= at && rx != 0 && matches!(self.ph, Ph::Run | Ph::Quiet(_) | Ph::High(_)) {
                rx ^= m;
                self.flip[C2H] = None;
                self.hits += 1;
                self.chk.wire_hit(tc, C2H);
            }
        }
        // the wire hit is announced BEFORE the beat (as for H2C), so a hit on a single-FLIT packet belongs to that packet and not to the next one
        // revision 1.1: the bench has no lane-level PHY for it (PRBS15), the FLITs are judged directly
        if self.rev1 {
            self.chk.beat(tc, C2H, ck, cf);
        } else {
            self.chk.beat_line(tc, C2H, ck, cl);
        }
        // ---- host side
        let (mut hk, mut hf) = (0u8, 0u128);
        let mut rxps = self.rxps;
        match self.ph {
            Ph::Reset => {}
            Ph::Pre(n) => self.ph = if n == 0 { Ph::Null1(100) } else { Ph::Pre(n - 1) },
            Ph::Null1(n) => {
                hk = 3;
                if n > 0 {
                    self.ph = Ph::Null1(n - 1);
                } else if self.seen_cube_null {
                    self.ph = Ph::Ts1(100);
                }
            }
            Ph::Ts1(n) => {
                hk = 2;
                if n > 0 {
                    self.ph = Ph::Ts1(n - 1);
                } else if self.seen_cube_ts1 {
                    self.ph = Ph::Null2;
                }
            }
            Ph::Null2 => {
                hk = 3;
                if ck == 3 && self.seen_cube_ts1 {
                    // the cube's link layer is active: this host's link starts
                    self.trains += 1;
                    self.host.link.restart();
                    self.host.hold = false;
                    self.last_act = self.cyc;
                    self.ph = Ph::Run;
                }
            }
            Ph::Run => {
                hk = 3;
                if self.resume && !self.sleep_done && self.host.issued >= self.split {
                    self.host.hold = true;
                }
                hf = self.host.step(rx);
                if self.host.done() && self.host.link.idle() {
                    self.ph = Ph::Quiet(400);
                } else if self.resume && !self.sleep_done && self.host.hold {
                    let busy = !self.host.outstanding.is_empty();
                    if self.sleepq == 1 && busy && self.host.link.queued() == 0 && self.hf_prev == 0 {
                        // PS1 defect: LxRXPS falls with requests outstanding
                        self.ph = Ph::Drain;
                    } else if self.sleepq != 1 && !busy && self.host.link.idle() {
                        if self.sleepq == 2 {
                            // PS2 defect: LxRXPS falls, then one more request goes out
                            self.host.allow = 1;
                            self.ph = Ph::Drain;
                        } else {
                            self.ph = Ph::Quiet(400);
                        }
                    }
                }
            }
            Ph::Drain => {
                rxps = false;
                hk = 3;
                if self.txps_wait.is_none() {
                    self.txps_wait = Some(false);
                }
                hf = self.host.step(rx);
                if self.host.outstanding.is_empty() && self.host.allow == 0 && self.host.link.idle() && self.txps_wait == Some(true) {
                    self.sleep_done = true;
                    self.ph = Ph::Sleep(self.sleep);
                }
            }
            Ph::Down(n) => {
                rxps = false;
                if n > 0 {
                    self.ph = Ph::Down(n - 1);
                } else {
                    rxps = true;
                    self.ph = Ph::Wake(4);
                }
            }
            Ph::Quiet(n) => {
                hk = 3;
                hf = self.host.step(rx);
                self.ph = if n > 0 { Ph::Quiet(n - 1) } else { self.after_traffic() };
            }
            Ph::High(n) => {
                hk = 3;
                hf = self.host.step(rx);
                self.ph = if n > 0 { Ph::High(n - 1) } else { self.after_traffic() };
            }
            Ph::Low(n) => {
                rxps = false;
                if self.txps_wait.is_none() {
                    self.txps_wait = Some(false);
                }
                if n > 0 {
                    self.ph = Ph::Low(n - 1);
                } else {
                    rxps = true;
                    self.ph = Ph::Wake(4);
                }
            }
            Ph::Sleep(n) => {
                rxps = false;
                if self.txps_wait.is_none() {
                    self.txps_wait = Some(false);
                }
                if n > 0 {
                    self.ph = Ph::Sleep(n - 1);
                } else {
                    rxps = true;
                    self.ph = Ph::Wake(4);
                }
            }
            Ph::Wake(n) => {
                if n > 0 {
                    self.ph = Ph::Wake(n - 1);
                } else {
                    self.seen_cube_null = false;
                    self.seen_cube_ts1 = false;
                    self.ph = Ph::Null1(100);
                }
            }
            Ph::Done(n) => {
                hk = 3;
                hf = self.host.step(rx);
                if n > 0 {
                    self.ph = Ph::Done(n - 1);
                } else {
                    self.finish(io, t, None);
                    return;
                }
            }
        }
        if rxps != self.rxps {
            self.rxps = rxps;
            self.chk.pin(t, Pin::Rxps, rxps);
        }
        // host to wire: the lane bits of the host's transmitter; a corrupted FLIT is a flipped line bit (the receiver's descrambler is free running: one wire bit, one data bit)
        let hl = self.host.phy.beat(hk, hf);
        let mut wl = if self.rev1 { hf } else { hl };
        if let Some((at, m)) = self.flip[H2C] {
            if hf != 0 {
                self.nflit[H2C] += 1;
            }
            if self.nflit[H2C] >= at && hf != 0 {
                wl ^= m;
                // HQ=4: the early packet needs a retry with room in the retry buffer (link.rs); corrupt another packet until it has been sent
                self.flip[H2C] = if self.hq4 && self.host.link.quirks.new_before_replay { Some((self.nflit[H2C] + 40, m)) } else { None };
                self.hits += 1;
                self.chk.wire_hit(t, H2C);
            }
        }
        if self.trace > 0 && hk == 3 && hf != 0 {
            self.trace -= 1;
            io.print(&format!("HMC TRACE H2C t={t} {hf:032x}\n"));
        }
        if hk == 3 && hf != 0 {
            self.last_act = self.cyc;
        }
        if self.rev1 {
            self.chk.beat(t, H2C, hk, hf);
        } else {
            self.chk.beat_line(t, H2C, hk, hl);
        }
        self.hf_prev = hf;
        // a link that stopped carrying packets with requests still open (a dropped response, a lost packet) ends the run: the checker's own deadlines judge it
        if matches!(self.ph, Ph::Run) && !self.host.done() && self.cyc - self.last_act > 20_000 {
            self.finish(io, t, None);
            return;
        }
        self.drive(io, hk, wl);
        if self.cyc >= self.maxc && !self.done {
            let why = format!("watchdog: {} clocks without the run finishing (phase {:?}, {} of {} requests completed)", self.cyc, self.ph, self.host.completed, self.host.cfg.total);
            self.finish(io, t, Some(why));
        }
        self.print_new(io);
    }
}

impl HmcHostMon {
    /// What follows the traffic (or a retrain): the power script (pulse, tOP of high time, sleep).
    fn after_traffic(&mut self) -> Ph {
        if self.pwr & 1 != 0 && !self.pulse_done {
            self.pulse_done = true;
            return Ph::Low(self.lrp);
        }
        if self.pwr & 2 != 0 && !self.sleep_done {
            if self.pulse_done && !self.op_done {
                self.op_done = true;
                return Ph::High(self.op);
            }
            self.sleep_done = true;
            return Ph::Sleep(self.sleep);
        }
        Ph::Done(300)
    }

    fn drive(&mut self, io: &mut Io<'_>, k: u8, f: u128) {
        io.set_output(self.o[0], u64::from(k));
        io.set_output(self.o[1], f as u64);
        io.set_output(self.o[2], (f >> 64) as u64);
        io.set_output(self.o[3], u64::from(self.rxps));
        io.set_output(self.o[4], u64::from(self.done));
        io.set_output(self.o[5], self.chk.violations.len().min(0xFFFF) as u64);
    }

    fn print_new(&mut self, io: &mut Io<'_>) {
        while self.printed < self.chk.violations.len() {
            let v = &self.chk.violations[self.printed];
            self.printed += 1;
            if !self.quiet && self.printed <= 40 {
                io.print(&format!("HMC VIOLATION [{}] {v}\n", self.name));
            }
        }
    }

    fn finish(&mut self, io: &mut Io<'_>, t: u64, why: Option<String>) {
        self.done = true;
        let watchdog = why.is_some();
        if !watchdog {
            self.chk.finish(t + 10 * self.chk.cfg.watchdog_ps);
        }
        self.print_new(io);
        let mut why: Vec<String> = why.into_iter().collect();
        if self.xs > 0 {
            why.push(format!("{} clocks with X / Z on the cube's pins", self.xs));
        }
        if self.link_failed_seen {
            why.push("the cube's link layer reported link failure".into());
        }
        // the SV PHY receiver found the orientation of the host's wire (it is not told): it must be the wire's own
        let sv_rev = io.input_u64(self.i[11]) & 1;
        let sv_inv = io.input_u64(self.i[12]) & 0xFFFF;
        let want = &self.host.phy.orient;
        if !watchdog && self.trains > 0 && !self.phyf && !self.rev1 && ((sv_rev == 1) != want.reversed || sv_inv != u64::from(want.invert)) {
            why.push(format!("the SV PHY receiver found reversal={sv_rev} inversion={sv_inv:#06x}, the wire has reversal={} inversion={:#06x}", want.reversed, want.invert));
        }
        let ids = self.chk.ids();
        let st = &self.chk.stats;
        let counters = format!(
            "cmds_issued={} cmds_done={} rsp_kinds={} seed={} requests={} completed={} errors={} reqpk={} rsppk={} retries={} replayed={} irtry={} atomics={} reads_checked={} trains={} flips={} cycles={} phy_trainings={} ts1_chars={} inverted_lanes={} sv_rx_rev={} sv_rx_inv={}",
            self.host.issued_codes.count_ones(), st.req_codes.count_ones(), st.rsp_codes.count_ones(), self.seed, self.host.issued, self.host.completed, self.host.errors, st.packets[H2C], st.packets[C2H], st.retries, st.replayed, st.irtry_streams, st.atomics, st.reads_checked, self.trains, self.hits, self.cyc,
            self.chk.phy[H2C].trainings, self.chk.phy[H2C].ts1_chars + self.chk.phy[C2H].ts1_chars, self.chk.phy[H2C].inverted_lanes + self.chk.phy[C2H].inverted_lanes, sv_rev, sv_inv.count_ones()
        );
        if why.is_empty() && !self.host.done() {
            why.push(format!("stalled: {} of {} requests completed", self.host.completed + self.host.errors, self.host.issued));
        }
        if why.is_empty() && !ids.is_empty() {
            io.print(&format!("HMC E2E FAIL [{}]: rule violations ({counters})\n", self.name));
        } else if why.is_empty() {
            io.print(&format!("HMC E2E PASS [{}] {counters}\n", self.name));
        } else {
            io.print(&format!("HMC E2E FAIL [{}]: {} ({counters})\n", self.name, why.join("; ")));
        }
        io.print(&format!("HMC RULES [{}] {}\n", self.name, ids.join(" ")));
        io.finish();
    }
}

/// `+CLASS=n`: the request stream uses only the commands of one HMC 2.1 Table 23 class (0 = the default mixed stream).
/// 1 WRITE (WR16..WR128), 2 POSTED WRITE (P_WR16..P_WR128), 3 READ (RD16..RD128), 4 MODE (MD_WR, MD_RD), 5 ARITHMETIC ATOMICS, 6 BOOLEAN ATOMICS,
/// 7 COMPARISON ATOMICS, 8 BITWISE ATOMICS, 9 the 256-byte commands (WR256, P_WR256, RD256; needs a BLOCK=3 build).
fn command_class(n: u32) -> Vec<&'static str> {
    match n {
        1 => vec!["WR16", "WR32", "WR48", "WR64", "WR80", "WR96", "WR112", "WR128"],
        2 => vec!["P_WR16", "P_WR32", "P_WR48", "P_WR64", "P_WR80", "P_WR96", "P_WR112", "P_WR128"],
        3 => vec!["RD16", "RD32", "RD48", "RD64", "RD80", "RD96", "RD112", "RD128"],
        4 => vec!["MD_WR", "MD_RD"],
        5 => vec!["2ADD8", "ADD16", "P_2ADD8", "P_ADD16", "2ADDS8R", "ADDS16R", "INC8", "P_INC8"],
        6 => vec!["XOR16", "OR16", "NOR16", "AND16", "NAND16"],
        7 => vec!["CASGT8", "CASLT8", "CASGT16", "CASLT16", "CASEQ8", "CASZERO16", "EQ16", "EQ8"],
        8 => vec!["BWR", "P_BWR", "BWR8R", "SWAP16"],
        9 => vec!["WR256", "P_WR256", "RD256"],
        _ => Vec::new(),
    }
}
