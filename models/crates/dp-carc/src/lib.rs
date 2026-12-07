// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `dp` sink (DPCD, AUX replier, link-training status logic, main-link receiver) and the DisplayPort rule checker as a Carcilator foreign module.
//!
//! `DpSink` is CLOCKED (`carc_clock = "lclk"`): on each rising edge of the link symbol clock it takes the DPTX's AUX pin (drive + enable), HPD handling, the main link at the
//! logical-symbol level (8b/10b: a data byte and a K flag per lane; 128b/132b: a 32-bit link symbol per lane and the CDI of the first symbol of a super symbol), assembles AUX
//! bursts from the sampled line, answers them with the sink model after `REPLY_US` and feeds every burst, the HPD edges and the main link to the checker (`dp::Checker`).
//! The user's DPTX RTL talks to it exactly as it would to a sink: HPD, AUX, the main link and the drive levels it sets (`tx_vs` / `tx_pe`, four bits per lane: the swing / pre-emphasis level, or the TX FFE preset in `tx_vs` for 128b/132b).
//!
//! Parameters: `LANES` (lanes of the DPTX), `CODING` (0: 8b/10b, 1: 128b/132b), `SINK_RATE` / `SINK_LANES` (receiver capability field), `CR_MAX_RATE`, `EQ_MAX_RATE`,
//! `EQ_MAX_LANES`, `DPCD_REV`, `ENH_FRAME`, `NEED_VS`, `NEED_PE` (the channel of README section 10), `RD_INTERVAL`, `TPS3`, `TPS4`, `FRAMES` (video frames compared bit-exactly before PASS; 8b/10b),
//! `HPD_US` (HPD rises after this many us), `REPLY_US` (reply delay), `IDLE_SYNCS` (PHY sync symbols after training before PASS; 128b/132b), `RATES128`.
//! `FEC128` (128b/132b: after training the main link is the RS(198,194) FEC serial bit stream, 32 bits per lane per clock on `ml_sb0..3` / `ml_sbv`, README section 25).
//! Plusargs: `+DP_SINKFAULT=n` (a `dp::sink::SinkFault`, 1-based), `+DP_SETTLE=n` (us to run after the first violation, default 1500), `+DP_QUIET`, `+DP_IRQ=us`
//! (an IRQ_HPD pulse of 600 us once the first frame has been received, after `us`), `+DP_IRQW=us` (its width), `+DP_SLOWREPLY` (the reply starts 400 us late),
//! `+DP_HPDGLITCH` (a 300 us HPD low pulse).
//!
//! Output lines: `DP VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>` per violation (at most 5 per rule id), at the end `DP E2E PASS [<instance>] <counters>` or
//! `DP E2E FAIL [<instance>]: <reason>`, then `DP RULES [<instance>] <sorted ids>`, then `$finish`.

mod dm;
pub use dm::DmPort;

use carcilator_rt::foreign::{Foreign, Init, Io};
use dp::Checker;
use dp::aux::{self, Burst, Req, Rx, Side, Tx, UI_PS};
use dp::c128::W;
use dp::ml::{Video, pixel};
use dp::lttpr::Lttpr;
use dp::sink::{LaneObs, Pat, Sink, SinkCfg, SinkFault};
use dp::sym::Sym;

/// Violation lines printed per rule id.
const PER_RULE_PRINT: u32 = 5;
const US: u64 = 1_000_000;

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("dp-carc: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("dp-carc: instance {} has no output port `{n}`", init.instance))
}

struct Ports {
    ml_on: usize,
    ml_d: usize,
    ml_k: usize,
    ml_w: [usize; 4],
    ml_cdi: usize,
    ml_cdiv: usize,
    ml_c: usize,
    ml_cv: usize,
    ml_sb: [usize; 4],
    ml_sbv: usize,
    ml_wv: usize,
    tx_vs: usize,
    tx_pe: usize,
    mst_mtp: usize,
    aux_tx: usize,
    aux_tx_oe: usize,
    aux_rx: usize,
    aux_rx_oe: usize,
    hpd: usize,
}

/// MSTB: the DPRX is an MST branch device (`dp::branch`, README section 29): the sideband messages and the VC payload table writes go to it, every upstream MTP is re-packed onto
/// its two downstream links, whose receivers (`MstChk`), the sinks behind the ports (`PortSink`) and the video receivers (`StreamRx`) judge the result; a message for a device
/// behind the branch is forwarded and its header judged (DP-T15).
struct BranchE2e {
    b: dp::branch::Branch,
    down_chk: [dp::mst::MstChk; 2],
    sink: [dp::branch::PortSink; 2],
    rx: [dp::mstvid::StreamRx; 2],
    staged: [bool; 2],
    fwd: u64,
}

/// The header and body of a sideband message packet (DP2 2.14.3): `None` when it is shorter than its header.
fn parse_sideband(p: &[u8]) -> Option<(dp::mst::SbHeader, Vec<u8>)> {
    let lct = usize::from(p.first()? >> 4);
    let lcr = p[0] & 15;
    let radb = lct.saturating_sub(1).div_ceil(2);
    let hl = 1 + radb + 2;
    if p.len() < hl + 1 {
        return None;
    }
    let mut rad = vec![];
    for i in 0..lct.saturating_sub(1) {
        let b = p[1 + i / 2];
        rad.push(if i % 2 == 0 { b >> 4 } else { b & 15 });
    }
    let h = dp::mst::SbHeader { lct: lct as u8, lcr, rad, broadcast: p[hl - 2] & 0x80 != 0, path: p[hl - 2] & 0x40 != 0, smt: p[hl - 1] & 0x80 != 0, emt: p[hl - 1] & 0x40 != 0, msn: p[hl - 1] & 0x10 != 0 };
    Some((h, p[hl..p.len() - 1].to_vec()))
}

pub struct DpSink {
    p: Ports,
    name: String,
    lanes: usize,
    c128: bool,
    frames_want: usize,
    idle_syncs: u64,
    /// Idle Pattern sequences seen when the first training succeeded (FRAMES = 0 runs).
    idle_at_train: Option<u64>,
    /// Secondary data packets equal to `dp::sdps::e2e_sdp()` received; `want_sdp` (parameter `SDP`): the source sends one per frame.
    sdp_ok: u64,
    /// SDP = 3: Audio_Stream SDPs received (`as_n`) and equal to the expected ones (`as_ok`).
    as_n: usize,
    as_ok: u64,
    want_sdp: bool,
    /// 128b/132b video (parameter `VIDEO`): the Link Layer frame every received frame must equal, how many were verified, how many are wanted.
    video128: Option<Vec<dp::v128::C>>,
    lframes_ok: usize,
    lframes_want: usize,
    lframes_checked: usize,
    /// LTTPR (parameter `LTTPR` = number of repeaters, 0 none): a chain of `n` LT-tunable PHY repeaters between the DPTX and the DPRX at the AUX / DPCD level (`dp::lttpr::Lttpr`, every
    /// repeater has a pseudo DPRX per link). The main link of the DPTX carries the training pattern of the link under training (DP2 3.6.6.1, 3.6.6.2: the DPTX drives the patterns and
    /// the LTTPRs pass them on) at the drive level the DPTX commands for it; every repeater's receiver is shown that. `lttpr_us` is the AUX delay every repeater adds
    /// (`LTTPR_US`, the request and response delays together, 3.6.5.3: at most 350 us).
    lttpr: Option<Lttpr>,
    lttpr_us: u64,
    /// FEC (parameter `FEC`, 8b/10b): the main link arrives as 10-bit code groups per lane (after the lane skew); `fskew` removes the skew for the FEC rules (`dp::fecchk`), the link layer
    /// symbols that come out of the FEC receiver are skewed again (`rskew`) for the main-link checker.
    fec: bool,
    /// FEC128 (128b/132b): after link training the main link is the serial bit stream of the RS(198,194) FEC (`dp::fec128::Rx` inside the checker), 32 bits per lane per clock;
    /// the word port carries the training patterns only (`ml_wv`).
    fec128: bool,
    /// PWR: the source puts the DPRX in a power-saving state and wakes it (`dp::pwr`); PASS needs the wake and `frames_want` frames after it.
    pwr: bool,
    frames_post: usize,
    /// PR: Panel Replay (`dp::pr`): the source enters, updates and leaves Panel Replay; PASS needs the exit and `PR_FRAMES` frames after it.
    pr: bool,
    pr_frames_after: usize,
    /// `+DP_LOSS=n` (with `+DP_IRQ`): the IRQ_HPD pulse comes with a lost lock (`Sink::lost`); PASS needs the re-training.
    loss: u8,
    /// `+DP_IRQ_WAIT=ms` (default 15): the run goes on this long after the IRQ_HPD pulse before it can pass.
    irq_wait_ps: u64,
    mstb: Option<BranchE2e>,
    fskew: [std::collections::VecDeque<u16>; 4],
    rskew: [std::collections::VecDeque<Sym>; 4],
    fec_en_n: u64,
    fec_dis_n: u64,
    fec_blocks_n: u64,
    /// Reads of FEC_ERROR_COUNT (00281h / 00282h) answered.
    fec_reads: u64,
    /// MST video (parameter `MSTVID`): per VC payload the receiver of its video frames and the index of the next symbol; `mst_want` MTPs are verified before PASS (`MSTMTPS`).
    mstvid: bool,
    mst_want: u64,
    /// SBM: the sideband program runs before the allocations.
    sbm: bool,
    /// MST over 128b/132b: ACTs seen in LLCPs so far.
    acts128: u64,
    vrx: [dp::mstvid::StreamRx; 2],
    vcnt: [u64; 3],
    /// MST (parameter `MST`): the receiver state of the time slot stream.
    mst: bool,
    mst_started: bool,
    mbuf: Vec<dp::mst::Slot>,
    mst_active: [u8; 64],
    mtp_n: u64,
    mst_ok: u64,
    acts_seen: u64,
    chk: Checker,
    sink: Sink,
    rx: Rx,
    reply: Option<(Tx, Burst)>,
    reply_us: u64,
    slow_reply: bool,
    hpd_at: u64,
    hpd_level: bool,
    hpd_started: bool,
    irq_after: Option<u64>,
    irq_w: u64,
    irq_at: Option<u64>,
    glitch: bool,
    /// LTTPR HPD pass-through: the DPRX's HPD (raw), the edges on their way and the delay per repeater (`+DP_LTTPR_HPD_US`, default 100 us).
    hpd_raw: bool,
    hpd_q: std::collections::VecDeque<(u64, bool)>,
    lt_hpd_ps: u64,
    glitched: bool,
    frames_ok: usize,
    frames_checked: usize,
    frames_bad: Vec<String>,
    first_frame_t: Option<u64>,
    n128_syncs0: Option<u64>,
    printed: usize,
    /// Violation lines printed per rule id (at most `PER_RULE_PRINT` each: a source that breaks one rule on every symbol must not hide the other rules).
    printed_by: std::collections::BTreeMap<&'static str, u32>,
    first_violation: Option<u64>,
    first_violation_t: u64,
    settle_ps: u64,
    quiet: bool,
    /// `+DP_PROGRESS`: a progress line every 100000 symbol cycles (debugging a run that does not end).
    progress: bool,
    trace: bool,
    cyc: u64,
    reported: bool,
    aux_bursts: u64,
    expect: Video,
    /// `FOREIGN = 1`: the source is not ours (an open-source design, tools/oss/dpv.sh): the video the sink expects is the documented 800x600 stream of that design, every pixel CCh (its constant PIX_80 is 9'b011001100 = 0CCh).
    foreign: bool,
    last_t: u64,
}

fn fault_of(n: u32) -> SinkFault {
    use SinkFault::*;
    [None, WriteRo, NackUnsupportedRead, EqWithoutCr, ReservedStatusBit, BadAdjustRequest, CrDoneEarly, DeferTooMuch, BadLaneCap, WriteAckData, ReservedReply, LongReadReply, I2cDeferData, ReplyToMalformed, FecCapPartial, FecNoRunning, FecSlowRunning, DscNoRgb, WakeSlow, PrReserved]
        .get(n as usize)
        .copied()
        .unwrap_or(None)
}

impl Foreign for DpSink {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let g = |n: &str, d: i64| init.param_int(n).unwrap_or(d);
        let lanes = g("LANES", 4) as usize;
        let c128 = g("CODING", 0) != 0;
        let mut cfg = SinkCfg { max_rate: g("SINK_RATE", 0x1e) as u8, max_lanes: g("SINK_LANES", 4) as u8, tps3: g("TPS3", 1) != 0, tps4: g("TPS4", 1) != 0, rd_interval: g("RD_INTERVAL", 0) as u8, rates128: g("RATES128", 7) as u8, ..Default::default() };
        // `DPCD_REV` (DPCD 00000h, default 14h) and `ENH_FRAME` (ENHANCED_FRAME_CAP, default 1): a DisplayPort 1.1 era sink has revision 11h and no enhanced framing
        cfg.dpcd_rev = g("DPCD_REV", 0x14) as u8;
        cfg.enh_frame = g("ENH_FRAME", 1) != 0;
        cfg.ch = dp::sink::Channel {
            lanes: cfg.max_lanes,
            cr_max_rate: g("CR_MAX_RATE", 0x1e) as u8,
            eq_max_rate: g("EQ_MAX_RATE", 0x1e) as u8,
            eq_max_lanes: g("EQ_MAX_LANES", 4) as u8,
            need_vs: g("NEED_VS", 1) as u8,
            need_pe: g("NEED_PE", 1) as u8,
        };
        let mut lttpr = match g("LTTPR", 0) {
            0 => None,
            n => Some(Lttpr::new(n as usize, cfg.clone())),
        };
        if let Some(t) = lttpr.as_mut() {
            t.rev = if g("CODING", 0) != 0 { 0x20 } else { 0x14 };
            t.rd_interval = g("LTTPR_RDI", 0) as u8;
            t.wake_units = g("LTTPR_WAKE", 0) as u8;
            t.fault = match init.plusarg("DP_LTTPRFAULT=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0) {
                1 => dp::lttpr::LttprFault::NackWrite,
                2 => dp::lttpr::LttprFault::BadCnt,
                3 => dp::lttpr::LttprFault::BadLanes,
                4 => dp::lttpr::LttprFault::BadWake,
                5 => dp::lttpr::LttprFault::LoseWake,
                _ => dp::lttpr::LttprFault::None,
            };
        }
        cfg.pr = g("PR", 0) != 0;
        cfg.pr_su = true;
        let mut sink = Sink::new(cfg);
        sink.wake_need_ps = init.plusarg("DP_WAKE_US=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(g("WAKE_US", 900) as u64) * US;
        sink.fault = fault_of(init.plusarg("DP_SINKFAULT=").and_then(|v| v.parse().ok()).unwrap_or(0));
        // SBM: the sideband program (`dp::sbdev::program`): the sink raises its up requests after the down requests of it; `+DP_SBFAULT=n` makes the device answer wrongly
        let sbm = g("SBM", 0) != 0;
        if sbm {
            sink.sb_up_after = dp::sbdev::program_downs();
            sink.sb.fault = match init.plusarg("DP_SBFAULT=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0) {
                1 => dp::sbdev::SbFault::TrailingByte,
                2 => dp::sbdev::SbFault::WrongId,
                3 => dp::sbdev::SbFault::NakReason,
                4 => dp::sbdev::SbFault::PortNotEchoed,
                5 => dp::sbdev::SbFault::OldVersion,
                6 => dp::sbdev::SbFault::ReservedBit,
                7 => dp::sbdev::SbFault::AvailAboveFull,
                _ => dp::sbdev::SbFault::None,
            };
        }
        sink.init_caps();
        let p = Ports {
            ml_on: idx_in(init, "ml_on"),
            ml_d: idx_in(init, "ml_d"),
            ml_k: idx_in(init, "ml_k"),
            ml_w: [idx_in(init, "ml_w0"), idx_in(init, "ml_w1"), idx_in(init, "ml_w2"), idx_in(init, "ml_w3")],
            ml_cdi: idx_in(init, "ml_cdi"),
            ml_cdiv: idx_in(init, "ml_cdiv"),
            ml_c: idx_in(init, "ml_c"),
            ml_cv: idx_in(init, "ml_cv"),
            ml_sb: [idx_in(init, "ml_sb0"), idx_in(init, "ml_sb1"), idx_in(init, "ml_sb2"), idx_in(init, "ml_sb3")],
            ml_sbv: idx_in(init, "ml_sbv"),
            ml_wv: idx_in(init, "ml_wv"),
            tx_vs: idx_in(init, "tx_vs"),
            tx_pe: idx_in(init, "tx_pe"),
            mst_mtp: idx_in(init, "mst_mtp"),
            aux_tx: idx_in(init, "aux_tx"),
            aux_tx_oe: idx_in(init, "aux_tx_oe"),
            aux_rx: idx_out(init, "aux_rx"),
            aux_rx_oe: idx_out(init, "aux_rx_oe"),
            hpd: idx_out(init, "hpd"),
        };
        let mut chk = Checker::new(lanes);
        // `+DP_REV=1.1` (1.1a, 1.2, 1.4, 2.0): the DisplayPort revision the devices are checked against (default: the latest); a feature of a newer revision is DP-Y1
        if let Some(r) = init.plusarg("DP_REV=").and_then(dp::rev::Rev::parse) {
            chk.set_spec_rev(r);
        }
        chk.hpd(0, false);
        chk.fec.collect_ll = g("FEC", 0) != 0;
        let fec128 = c128 && g("FEC128", 0) != 0;
        if fec128 {
            chk.enable_fec128();
        }
        chk.sdp_audio = g("SDP", 0) >= 2;
        let video128 = if c128 && g("VIDEO", 0) != 0 {
            let cfg = dp::v128::Cfg { slots: g("VSLOTS", 32) as usize, ..Default::default() };
            chk.v128 = Some(cfg);
            Some(dp::v128::link_frame(&cfg, false))
        } else {
            None
        };
        DpSink {
            p,
            name: init.instance.to_string(),
            lanes,
            c128,
            frames_want: g("FRAMES", 3) as usize,
            idle_syncs: g("IDLE_SYNCS", 1000) as u64,
            idle_at_train: None,
            lttpr,
            lttpr_us: init.plusarg("DP_LTTPR_US=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(g("LTTPR_US", 100) as u64),
            fec: g("FEC", 0) != 0,
            fec128,
            pwr: g("PWR", 0) != 0,
            frames_post: 0,
            pr: g("PR", 0) != 0,
            pr_frames_after: 0,
            irq_wait_ps: init.plusarg("DP_IRQ_WAIT=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(15) * 1_000_000_000,
            loss: init.plusarg("DP_LOSS=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0),
            mstb: (g("MSTB", 0) != 0).then(|| {
                let mut b = dp::branch::Branch::new();
                b.fault = match init.plusarg("DP_BRFAULT=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0) {
                    1 => dp::branch::BranchFault::WrongPort,
                    2 => dp::branch::BranchFault::DropSymbol,
                    3 => dp::branch::BranchFault::DownstreamGap,
                    4 => dp::branch::BranchFault::RadNotShifted,
                    5 => dp::branch::BranchFault::LcrNotDecremented,
                    6 => dp::branch::BranchFault::InputPortMissing,
                    _ => dp::branch::BranchFault::None,
                };
                BranchE2e {
                    b,
                    down_chk: [dp::mst::MstChk::new(), dp::mst::MstChk::new()],
                    sink: [dp::branch::PortSink::new(1), dp::branch::PortSink::new(2)],
                    rx: [dp::mstvid::StreamRx::new(1), dp::mstvid::StreamRx::new(2)],
                    staged: [false; 2],
                    fwd: 0,
                }
            }),
            fskew: Default::default(),
            rskew: Default::default(),
            fec_en_n: 0,
            fec_dis_n: 0,
            fec_blocks_n: 0,
            fec_reads: 0,
            mstvid: g("MSTVID", 0) != 0,
            mst_want: g("MSTMTPS", 300) as u64,
            sbm: g("SBM", 0) != 0,
            acts128: 0,
            vrx: [dp::mstvid::StreamRx::new(1), dp::mstvid::StreamRx::new(2)],
            vcnt: [0; 3],
            video128,
            lframes_ok: 0,
            lframes_want: g("LFRAMES", 3) as usize,
            lframes_checked: 0,
            sdp_ok: 0,
            as_n: 0,
            as_ok: 0,
            want_sdp: g("SDP", 0) != 0,
            mst: g("MST", 0) != 0,
            mst_started: false,
            mbuf: vec![],
            mst_active: [0; 64],
            mtp_n: 0,
            mst_ok: 0,
            acts_seen: 0,
            chk,
            sink,
            rx: Rx::default(),
            reply: None,
            reply_us: g("REPLY_US", 60) as u64,
            slow_reply: init.test_plusarg("DP_SLOWREPLY"),
            hpd_at: g("HPD_US", 200) as u64 * US,
            hpd_level: false,
            hpd_started: false,
            irq_after: init.plusarg("DP_IRQ=").and_then(|v| v.parse::<u64>().ok()),
            irq_w: init.plusarg("DP_IRQW=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(600),
            irq_at: None,
            glitch: init.test_plusarg("DP_HPDGLITCH"),
            hpd_raw: false,
            hpd_q: Default::default(),
            lt_hpd_ps: init.plusarg("DP_LTTPR_HPD_US=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(100) * US,
            glitched: false,
            frames_ok: 0,
            frames_checked: 0,
            frames_bad: vec![],
            first_frame_t: None,
            n128_syncs0: None,
            printed: 0,
            printed_by: std::collections::BTreeMap::new(),
            first_violation: None,
            first_violation_t: 0,
            settle_ps: init.plusarg("DP_SETTLE=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(1500) * US,
            quiet: init.test_plusarg("DP_QUIET"),
            progress: init.test_plusarg("DP_PROGRESS"),
            trace: init.test_plusarg("DP_TRACE"),
            cyc: 0,
            reported: false,
            aux_bursts: 0,
            foreign: g("FOREIGN", 0) != 0,
            expect: if g("FOREIGN", 0) != 0 {
                // the header of hamsternz/DisplayPort_Verilog src/test_streams/test_source_800_600_RGB_444_ch2.v: 800x600 in 1056x628, sync 128 / 4, start 216 / 27 (V_start is 12'h01b = 27; the comment of the file says 37), active low syncs, M 012F68h N 080000h, synchronous clock RGB 8 bpc
                Video { hw: 800, vh: 600, htotal: 1056, vtotal: 628, hstart: 216, vstart: 27, hsw: 128, vsw: 4, hsp: false, vsp: false, misc0: 0x21, misc1: 0, mvid: 0x01_2F68, nvid: 0x08_0000 }
            } else {
                Video { vtotal: g("VTOT", 9) as u16, hw: g("HWP", 32) as u16, htotal: g("HWP", 32) as u16 + 16, vh: g("VHP", 6) as u16, vstart: if g("VTOT", 9) - g("VHP", 6) >= 2 { 2 } else { 1 }, misc1: u8::from(g("ILACE", 0) == 2), ..Video::default() }
            },
            last_t: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive(io, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = io.time();
        self.cyc += 1;
        self.last_t = t;
        self.hpd_step(t);
        // AUX: the DPTX's drive
        let oe = !io.input_has_x(self.p.aux_tx_oe) && io.input_u64(self.p.aux_tx_oe) & 1 != 0;
        let lv = !io.input_has_x(self.p.aux_tx) && io.input_u64(self.p.aux_tx) & 1 != 0;
        if let Some(b) = self.rx.sample(t, oe, lv, Side::Source) {
            self.on_burst(b, io);
        }
        if let Some((_, rb)) = &self.reply
            && t >= rb.end
        {
            let (_, rb) = self.reply.take().unwrap();
            self.chk.burst(&rb);
        }
        self.main_link(t, io);
        self.drive(io, t);
        self.report(t, io);
    }
}

impl DpSink {
    fn drive(&mut self, io: &mut Io<'_>, t: u64) {
        let r = self.reply.as_ref().and_then(|(tx, _)| tx.at(t));
        io.set_output(self.p.aux_rx_oe, u64::from(r.is_some()));
        io.set_output(self.p.aux_rx, u64::from(r.unwrap_or(false)));
        io.set_output(self.p.hpd, u64::from(self.hpd_level));
    }

    /// The HPD level the sink drives: low until `HPD_US`, high after (an IRQ_HPD pulse after the first frame when asked for).
    fn hpd_step(&mut self, t: u64) {
        let mut want = t >= self.hpd_at;
        if self.glitch && !self.glitched && t >= self.hpd_at + 300 * US && t < self.hpd_at + 600 * US {
            want = false;
        }
        if self.glitch && t >= self.hpd_at + 600 * US {
            self.glitched = true;
        }
        if let (Some(after), Some(ft)) = (self.irq_after, self.first_frame_t)
            && self.irq_at.is_none()
        {
            self.irq_at = Some(ft.max(t) + after * US);
        }
        if let Some(a) = self.irq_at
            && t >= a
            && t < a + self.irq_w * US
        {
            want = false;
            self.sink.lost = self.loss;
        }
        if let Some(n) = self.lttpr.as_ref().map(|l| l.n as u64) {
            if want != self.hpd_raw {
                self.hpd_raw = want;
                self.chk.hpd_dfp(t, want);
                self.hpd_q.push_back((t + n * self.lt_hpd_ps, want));
            }
            want = self.hpd_level;
            while let Some(&(due, l)) = self.hpd_q.front()
                && t >= due
            {
                want = l;
                self.hpd_q.pop_front();
            }
        }
        if !self.hpd_started || want != self.hpd_level {
            if self.hpd_started {
                self.chk.hpd(t, want);
            } else if want {
                self.chk.hpd(t, true);
            }
            self.hpd_started = true;
            self.hpd_level = want;
        }
    }

    fn on_burst(&mut self, b: Burst, io: &mut Io<'_>) {
        self.aux_bursts += 1;
        self.chk.burst(&b);
        let d = aux::decode(&b);
        let malformed = !(d.sync_end && d.stop && d.bits.is_multiple_of(8));
        let Some(req) = Req::parse(&d.body) else { return };
        let (vs, pe) = (io.input_u64(self.p.tx_vs), io.input_u64(self.p.tx_pe));
        let aligned;
        if self.c128 {
            for l in 0..4 {
                self.sink.obs.lanes[l] = LaneObs { pat: self.chk.rx128.pat, vs: ((vs >> (4 * l)) & 15) as u8, pe: ((pe >> (4 * l)) & 15) as u8 };
            }
            aligned = self.chk.rx128.aligned;
        } else {
            for l in 0..4 {
                self.sink.obs.lanes[l] = LaneObs { pat: self.chk.rx.pattern(l), vs: ((vs >> (4 * l)) & 15) as u8, pe: ((pe >> (4 * l)) & 15) as u8 };
            }
            aligned = self.chk.rx.aligned && self.chk.rx.align_ok;
        }
        self.sink.obs.aligned = aligned;
        self.sink.now = b.end;
        if req.is_native() && req.is_read() && matches!(req.addr, 0x281 | 0x282) {
            self.fec_reads += 1;
        }
        let rep = if let Some(t) = self.lttpr.as_mut() {
            // every repeater's receiver sees the pattern on the main link and the drive level of the link under training
            let pat = if self.c128 { self.chk.rx128.pat } else { self.chk.rx.pattern(0) };
            let (mut v4, mut p4) = ([0u8; 4], [0u8; 4]);
            for l in 0..4 {
                v4[l] = ((vs >> (4 * l)) & 15) as u8;
                p4[l] = ((pe >> (4 * l)) & 15) as u8;
            }
            for x in 1..=t.n {
                t.observe(x, pat, v4, p4);
            }
            t.aux(&req, malformed, &mut self.sink)
        } else {
            self.sink.aux(&req, malformed)
        };
        let Some(rep) = rep else {
            if self.trace {
                io.print(&format!("DP TRACE t={} {:?} -> no reply\n", b.end, req));
            }
            return;
        };
        if self.trace {
            io.print(&format!("DP TRACE t={} {:?} -> {:?}\n", b.end, req, rep));
        }
        // MST: the sideband messages written to DOWN_REQ and the allocations written to the VC payload ID table go to the checker (T8..T11)
        for p in std::mem::take(&mut self.sink.sideband_in) {
            self.chk.sideband(b.end, &p);
            if let Some(br) = self.mstb.as_mut()
                && let Some((mut h, body)) = parse_sideband(&p)
            {
                // a message for the branch itself (LCT 1) arrives with Link_Count_Remaining 0 (defined here: the first node counts the link it received it on)
                let own = h.lct == 1;
                if own {
                    h.lcr = 0;
                }
                if let dp::branch::Action::Forward { header, .. } = br.b.down_req(&h, &body) {
                    br.fwd += 1;
                    let v = dp::branch::check_forward(&h, &header, 0);
                    self.chk.mst_video(b.end, v);
                }
            }
        }
        if let Some(br) = self.mstb.as_mut() {
            for (id, start, count) in std::mem::take(&mut self.sink.table_writes) {
                br.b.table_write(id, start, count);
            }
        }
        let (rate, nl) = (u32::from(self.sink.mem[0x100]) * 270, u32::from(self.sink.mem[0x101] & 0x1f));
        for (pbn, slots) in std::mem::take(&mut self.sink.allocs) {
            self.chk.alloc(b.end, pbn, slots, rate, nl);
        }
        // a request to the LTTPR field is answered by the repeater nearest the DPTX, anything else by the DPRX behind all of them
        let hops = match &self.lttpr {
            Some(_) if (dp::lttpr::CAP..dp::lttpr::END).contains(&req.addr) => 1,
            Some(t) => t.n as u64,
            None => 0,
        };
        let delay = if self.slow_reply { 400 * US } else { (self.reply_us + hops * self.lttpr_us) * US };
        let start = b.end + delay;
        let body = rep.to_bytes();
        let rb = Burst::new(Side::Sink, start, &body, 28, UI_PS);
        self.reply = Some((Tx::new(start, &body, 28, UI_PS), rb));
    }

    fn main_link(&mut self, t: u64, io: &mut Io<'_>) {
        if io.input_has_x(self.p.ml_on) || io.input_u64(self.p.ml_on) & 1 == 0 {
            return;
        }
        if self.fec {
            self.main_link_fec(t, io);
            return;
        }
        if self.c128 {
            if self.fec128 {
                if !io.input_has_x(self.p.ml_sbv) && io.input_u64(self.p.ml_sbv) & 1 != 0 {
                    let mut w = [0u32; 4];
                    for (l, x) in w.iter_mut().enumerate().take(self.lanes) {
                        *x = io.input_u64(self.p.ml_sb[l]) as u32;
                    }
                    self.chk.fec128_cycle(t, w);
                    self.check_video128();
                    return;
                }
                if io.input_has_x(self.p.ml_wv) || io.input_u64(self.p.ml_wv) & 1 == 0 {
                    return;
                }
            }
            let cdiv = io.input_u64(self.p.ml_cdiv);
            let cdi = io.input_u64(self.p.ml_cdi);
            let mut c = [W::default(); 4];
            for (l, w) in c.iter_mut().enumerate().take(self.lanes) {
                w.v = io.input_u64(self.p.ml_w[l]) as u32;
                if (cdiv >> l) & 1 != 0 {
                    w.cdi = Some(((cdi >> (4 * l)) & 15) as u8);
                }
            }
            self.chk.ml128(t, c);
            // MST over 128b/132b: the DPRX handled the ACT of an LLCP (ACT handled, 002C0h bit 1: DP2 2.7.6.1)
            if self.chk.mst128.acts > self.acts128 {
                self.acts128 = self.chk.mst128.acts;
                self.sink.mem[0x2c0] |= 2;
            }
            self.check_video128();
            if self.chk.rx128.pat == Pat::N128 && self.n128_syncs0.is_none() {
                self.n128_syncs0 = Some(self.chk.rx128.syncs);
            }
        } else if self.mst && (self.mst_started || io.input_u64(self.p.mst_mtp) & 1 != 0) {
            // MST: lane 0 carries one time slot per cycle; `mst_mtp` marks the first slot of an MTP
            self.mst_started = true;
            if io.input_u64(self.p.mst_mtp) & 1 != 0 {
                if self.mbuf.len() == 64 {
                    self.mst_mtp_done(t);
                }
                self.mbuf.clear();
            }
            let s = dp::mst::sym_slot((io.input_u64(self.p.ml_d) & 0xff) as u8, io.input_u64(self.p.ml_k) & 1 != 0);
            self.mbuf.push(s);
        } else {
            let d = io.input_u64(self.p.ml_d);
            let k = io.input_u64(self.p.ml_k);
            let mut c = [Sym::default(); 4];
            for (l, s) in c.iter_mut().enumerate().take(self.lanes) {
                *s = Sym { d: ((d >> (8 * l)) & 0xff) as u8, k: (k >> l) & 1 != 0 };
            }
            self.chk.ml(t, c);
            self.check_frames(t);
            let got: Vec<dp::sdp::Sdp> = self.chk.rx.sdp_out.drain(..).collect();
            for s in got {
                self.chk.sdp(t, &s);
                let ls = u64::from(self.sink.mem[0x100]) * 27_000_000;
                if s.header[1] == dp::sdps::ty::AUDIO_STREAM {
                    // SDP = 3: the Audio_Stream SDPs of the active lines follow the generator `dp::audio::stream_sdp` packet by packet
                    if s == dp::audio::stream_sdp(self.as_n) {
                        self.as_ok += 1;
                    } else {
                        self.frames_bad.push(format!("Audio_Stream SDP {} differs from the expected one", self.as_n));
                    }
                    self.as_n += 1;
                } else if s == dp::sdps::e2e_avi() || s == dp::sdps::e2e_sdp() {
                    self.sdp_ok += 1;
                } else if s == dp::sdps::e2e_audio_ts(ls) {
                    self.sdp_ok += 1;
                    self.chk.sdp_audio_ts(t, &s, 48_000, ls);
                } else {
                    if s.header[1] == dp::sdps::ty::AUDIO_TIMESTAMP {
                        self.chk.sdp_audio_ts(t, &s, 48_000, ls);
                    }
                    self.frames_bad.push(format!("secondary data packet {:02x?} differs from the expected one", s.header));
                }
            }
        }
    }

    /// The FEC build: 10-bit code groups per lane (lane `l` delayed by `2 l` cycles). The skew is removed for the FEC receiver (parity, CD_ADJ, FEC_PM, the EN / DIS sequences:
    /// `Checker::fec_cycle`), whose link layer symbols (the FEC control codes are not link layer symbols) are skewed again and handed to the main-link checker, so the same
    /// checks and the same bit-exact frame comparison as without FEC run on the stream.
    fn main_link_fec(&mut self, t: u64, io: &mut Io<'_>) {
        if io.input_has_x(self.p.ml_cv) || io.input_u64(self.p.ml_cv) & 1 == 0 || io.input_has_x(self.p.ml_c) {
            return;
        }
        let v = io.input_u64(self.p.ml_c);
        let n = self.lanes;
        let mut codes = [0u16; 4];
        let mut ready = true;
        for (l, code) in codes.iter_mut().enumerate().take(n) {
            let d = 2 * (n - 1 - l);
            let q = &mut self.fskew[l];
            q.push_back(((v >> (10 * l)) & 0x3ff) as u16);
            if q.len() > d {
                *code = q.pop_front().unwrap_or(0);
            } else {
                ready = false;
            }
        }
        if !ready {
            return;
        }
        self.chk.fec_cycle(t, &codes[..n]);
        let f = &self.chk.fec;
        if f.enables > self.fec_en_n {
            self.fec_en_n = f.enables;
            self.sink.fec_enable(f.en_t.unwrap_or(t));
        }
        if f.disables > self.fec_dis_n {
            self.fec_dis_n = f.disables;
            self.sink.fec_disable();
        }
        if f.blocks > self.fec_blocks_n {
            self.fec_blocks_n = f.blocks;
            self.sink.fec_cnt = f.counters;
        }
        while let Some(cyc) = self.chk.fec.ll_out.pop_front() {
            let mut c = [Sym::default(); 4];
            for (l, sym) in c.iter_mut().enumerate().take(n) {
                let d = 2 * l;
                let q = &mut self.rskew[l];
                q.push_back(Sym { d: cyc[l].0, k: cyc[l].1 });
                if q.len() > d {
                    *sym = q.pop_front().unwrap_or_default();
                }
            }
            self.chk.ml(t, c);
            self.check_frames(t);
        }
    }

    /// Every Link Layer frame the receiver recovered must be the transmitted one, cycle for cycle (the pixels, the MSA, the SDPs, the LLCP, the filler).
    fn check_video128(&mut self) {
        let Some(single) = self.video128.clone() else { return };
        if self.chk.v128_frames.is_empty() {
            return;
        }
        for f in std::mem::take(&mut self.chk.v128_frames) {
            self.lframes_checked += 1;
            // MST over 128b/132b: the frame the allocation after this frame's ACT describes (two streams, VCPF fill)
            let multi;
            let want: &Vec<dp::v128::C> = if self.chk.mst128.used {
                let act = matches!(f.get(1), Some(dp::v128::C::Data(d)) if d[0] & 1 != 0);
                multi = dp::mst128::link_frame(&self.chk.mst128.active(), act, &[dp::v128::Cfg::default(); 2]);
                &multi
            } else {
                &single
            };
            match f.iter().zip(want).position(|(a, b)| a != b) {
                None if f.len() == want.len() => self.lframes_ok += 1,
                None => self.frames_bad.push(format!("Link Layer frame {} has {} link symbol cycles, {} expected", self.lframes_checked, f.len(), want.len())),
                Some(i) => self.frames_bad.push(format!("Link Layer frame {}: cycle {i} is {:?}, {:?} expected", self.lframes_checked, f[i], want[i])),
            }
        }
    }

    /// One complete MTP: the time slot rules (T1..T7), the ACT handling of the sink (002C0h bit 1) and the payload of every allocated slot against `dp::mst::stream_byte`.
    fn mst_mtp_done(&mut self, t: u64) {
        let mut m = [dp::mst::Slot::Data(0); 64];
        m.copy_from_slice(&self.mbuf);
        self.chk.mtp(t, &m);
        if self.chk.mst.acts > self.acts_seen {
            self.acts_seen = self.chk.mst.acts;
            self.sink.mem[0x2c0] |= 2;
            for s in 1..64 {
                self.mst_active[s] = self.sink.mem[0x2c0 + s];
            }
            // the streams start with their first symbol at the ACT
            self.vcnt = [0; 3];
            for r in &mut self.vrx {
                r.restart();
            }
        }
        let mut kc = [0usize; 256];
        let mut bad = None;
        for (s, slot) in m.iter().enumerate().skip(1) {
            let id = self.mst_active[s];
            let want = if id == 0 {
                dp::mst::Slot::Data(0)
            } else if self.mstvid && (1..=2).contains(&id) {
                let w = dp::mstvid::symbol(id, self.vcnt[usize::from(id)]);
                self.vcnt[usize::from(id)] += 1;
                self.vrx[usize::from(id) - 1].push(*slot);
                w
            } else {
                let k = kc[id as usize];
                kc[id as usize] += 1;
                dp::mst::Slot::Data(dp::mst::stream_byte(id, k, self.mtp_n))
            };
            if *slot != want && bad.is_none() {
                bad = Some(format!("MTP {} slot {s}: {slot:?}, VC payload {id} expects {want:?}", self.mtp_n));
            }
        }
        match bad {
            Some(b) => self.frames_bad.push(b),
            None if self.mst_active.iter().any(|&i| i != 0) => self.mst_ok += 1,
            None => {}
        }
        if let Some(br) = self.mstb.as_mut() {
            let outs = br.b.mtp(&m);
            let mut viol = vec![];
            #[allow(clippy::needless_range_loop)]
            for p in 0..2 {
                if !br.staged[p] && br.b.rx.acts > 0 {
                    let tb = br.b.down_table(p);
                    if !tb.is_empty() {
                        for a in &tb {
                            br.down_chk[p].table_write(a.0, a.1, a.2);
                        }
                        br.staged[p] = true;
                    }
                }
                br.down_chk[p].mtp(&outs[p]);
                if br.staged[p] && br.down_chk[p].acts > 0 {
                    for s in br.b.payload(p, &outs[p]) {
                        br.sink[p].push(s);
                        br.rx[p].push(s);
                    }
                }
                viol.extend(std::mem::take(&mut br.down_chk[p].viol));
                viol.extend(std::mem::take(&mut br.sink[p].viol));
                // (the video receivers only count bit-exact frames: a wrong payload is DP-T14's, reported by the port sink)
                br.rx[p].viol.clear();
            }
            self.chk.mst_video(t, viol);
        }
        self.mtp_n += 1;
        if self.mstvid {
            for r in &mut self.vrx {
                let v = std::mem::take(&mut r.viol);
                if !v.is_empty() {
                    self.chk.mst_video(t, v);
                }
            }
        }
    }

    fn check_frames(&mut self, t: u64) {
        while self.frames_checked < self.chk.rx.frames.len() {
            let f = &self.chk.rx.frames[self.frames_checked];
            self.frames_checked += 1;
            let v = self.expect;
            let mut bad = None;
            if f.msa != v {
                bad = Some(format!("MSA {:?} differs from the expected video {:?}", f.msa, v));
            } else if f.rows.len() != usize::from(v.vh) {
                bad = Some(format!("frame has {} lines, {} expected", f.rows.len(), v.vh));
            } else {
                'o: for (y, row) in f.rows.iter().enumerate() {
                    if row.len() != usize::from(v.hw) {
                        bad = Some(format!("line {y} has {} pixels, {} expected", row.len(), v.hw));
                        break;
                    }
                    for (x, px) in row.iter().enumerate() {
                        // an interlaced field carries the frame lines 2 k + field
                        let fy = f.field.map_or(y, |fl| 2 * y + usize::from(fl));
                        let want = if self.foreign { [0xcc; 3] } else { pixel(x, fy) };
                        if *px != want {
                            bad = Some(format!("pixel ({x},{fy}) is {px:02x?}, {want:02x?} expected"));
                            break 'o;
                        }
                    }
                }
            }
            match bad {
                None => {
                    self.frames_ok += 1;
                    if self.sink.wakes >= 1 {
                        self.frames_post += 1;
                    }
                    if self.pr && self.chk.pr.exits >= 1 {
                        self.pr_frames_after += 1;
                    }
                    self.first_frame_t.get_or_insert(t);
                }
                Some(m) => self.frames_bad.push(m),
            }
        }
    }

    fn report(&mut self, t: u64, io: &mut Io<'_>) {
        if self.progress && self.cyc.is_multiple_of(100_000) {
            io.print(&format!(
                "DP PROGRESS cyc={} t={}ps trainings_ok={} lframes_ok={} lframes_checked={} acts={} stream_frames={} esi={:#x} frames_ok={} viol={}\n",
                self.cyc, t, self.chk.trainings_ok, self.lframes_ok, self.lframes_checked, self.chk.mst128.acts, self.chk.mst128.stream_frames.len(), self.sink.mem[0x2c0], self.frames_ok, self.chk.viol.len()
            ));
        }
        if (!self.chk.viol.is_empty() || !self.frames_bad.is_empty()) && self.first_violation.is_none() {
            self.first_violation = Some(self.cyc);
            self.first_violation_t = t;
        }
        while self.printed < self.chk.viol.len() {
            let id = self.chk.viol[self.printed].rule.id();
            let n = self.printed_by.entry(id).or_insert(0);
            *n += 1;
            if !self.quiet && *n <= PER_RULE_PRINT {
                io.print(&format!("DP VIOLATION [{}] {}\n", self.name, self.chk.viol[self.printed]));
            }
            self.printed += 1;
        }
        if self.reported {
            return;
        }
        let done = if self.pr {
            self.chk.pr.exits >= 1 && self.pr_frames_after >= 2 && self.reply.is_none()
        } else if self.pwr {
            // (the reply of the wake write is part of the run: the checker judges the wake attempts when the run ends)
            let retrained = self.chk.pwr.wakes >= 1 && !self.chk.pwr.awaiting_train;
            if self.c128 && retrained && self.idle_at_train.is_none() {
                self.idle_at_train = Some(self.cyc);
            }
            // 128b/132b has no video here: the run waits until the re-training has ended (pattern cleared, Idle Pattern on the link)
            retrained && self.frames_post >= self.frames_want && self.reply.is_none() && (!self.c128 || self.idle_at_train.is_some_and(|i| self.cyc >= i + 150_000))
        } else if self.mst && !self.c128 {
            self.mst_ok >= self.mst_want
                && (!self.sbm || (self.sink.sb.up_replies >= 3 && self.chk.sb.replies >= self.chk.sb.requests))
                && (!self.mstvid || self.vrx.iter().all(|r| r.bit_exact >= 2))
                && self.mstb.as_ref().is_none_or(|b| b.sink.iter().all(|s| s.ok > 0) && b.rx.iter().all(|r| r.bit_exact >= 2) && b.fwd >= 1)
        } else if self.fec {
            // the reply of the last read is part of the run (its burst reaches the checker one reply time after the request)
            self.chk.fec.disables >= 1 && self.frames_ok >= self.frames_want && self.fec_reads >= 1 && self.reply.is_none()
        } else if self.video128.is_some() {
            self.lframes_ok >= self.lframes_want && (!self.chk.mst128.used || (self.chk.mst128.acts >= 1 && self.chk.mst128.stream_frames.len() == 2 && self.acts128 >= 1))
        } else if self.c128 {
            self.n128_syncs0.is_some_and(|s0| self.chk.rx128.syncs >= s0 + self.idle_syncs)
        } else if self.frames_want == 0 {
            // `FRAMES = 0`: the run ends once a training succeeded and the Idle Pattern follows (link-training-only runs, e.g. the lane reduction: the video generator of the
            // reference source has the lane count of its build)
            if self.chk.trainings_ok > 0 && self.idle_at_train.is_none() {
                self.idle_at_train = Some(self.cyc);
            }
            self.idle_at_train.is_some_and(|i| self.cyc >= i + 150_000)
        } else {
            self.frames_ok >= self.frames_want
                && (self.loss == 0 || self.chk.trainings_ok >= 2)
                && (self.irq_after.is_none() || self.irq_at.is_some_and(|a| t > a + self.irq_w * US + self.irq_wait_ps))
        };
        let settled = self.first_violation.is_some() && t > self.first_violation_t + self.settle_ps;
        if !(done || settled) {
            return;
        }
        self.reported = true;
        if settled && !done {
            self.chk.end_cut(t);
        } else {
            self.chk.end(t);
        }
        let nl = self.chk.viol.len();
        for v in &self.chk.viol[self.printed.min(nl)..] {
            io.print(&format!("DP VIOLATION [{}] {v}\n", self.name));
        }
        let mut ids: Vec<&str> = self.chk.viol.iter().map(|v| v.rule.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        if self.want_sdp && self.sdp_ok == 0 && nl == 0 && self.frames_bad.is_empty() {
            self.frames_bad.push("no secondary data packet received".into());
        }
        if nl > 0 || !self.frames_bad.is_empty() {
            let rx = &self.chk.rx;
            let counters = format!("trainings_ok={} frames={} lines={} idle_seqs={} aux_bursts={}", self.chk.trainings_ok, self.frames_ok, rx.lines, rx.idle_seqs, self.aux_bursts);
            let why = if let Some(m) = self.frames_bad.first() { format!("{m}; link violations {nl} ({counters})") } else { format!("link violations {nl} ({counters})") };
            io.print(&format!("DP E2E FAIL [{}]: {why}\n", self.name));
        } else {
            let rx = &self.chk.rx;
            let r128 = &self.chk.rx128;
            io.print(&format!(
                "DP E2E PASS [{}] frames={} lines={} idle_seqs={} aux_bursts={} syncs={} data_syms={} ctl_syms={} sdp_ok={} as_ok={} mst_ok={} acts={} lframes={} lttpr_hops={} vid1={} vid2={} ecfs={} fec_blocks={} fec_en={} fec_dis={} fec_reads={} rs_blocks={} rs_frames={} wakes={} pr_vscs={} pr_entries={} pr_exits={} pr_su={} pr_crc={} br_ok1={} br_ok2={} br_vid1={} br_vid2={} br_fwd={} bw_windows={} sb_req={} sb_rep={} sb_up={} sb_nak={} cycles={} link_violations=0\n",
                self.name, self.frames_ok, rx.lines, rx.idle_seqs, self.aux_bursts, r128.syncs, r128.data_syms, r128.ctl_syms, self.sdp_ok, self.as_ok, self.mst_ok, self.chk.mst.acts + self.chk.mst128.acts, self.lframes_ok, self.chk.lttpr.hops_trained, self.vrx[0].bit_exact, self.vrx[1].bit_exact, self.chk.mst.ecfs, self.chk.fec.blocks, self.chk.fec.enables, self.chk.fec.disables, self.fec_reads, self.chk.fec128.as_ref().map_or(0, |r| r.blocks), self.chk.fec128.as_ref().map_or(0, |r| r.frames), self.sink.wakes, self.chk.pr.vscs, self.chk.pr.entries, self.chk.pr.exits, self.chk.pr.su_vscs, self.chk.pr.crc_vscs, self.mstb.as_ref().map_or(0, |b| b.sink[0].ok), self.mstb.as_ref().map_or(0, |b| b.sink[1].ok), self.mstb.as_ref().map_or(0, |b| b.rx[0].bit_exact), self.mstb.as_ref().map_or(0, |b| b.rx[1].bit_exact), self.mstb.as_ref().map_or(0, |b| b.fwd), self.chk.rx.bw.windows, self.chk.sb.requests, self.chk.sb.replies, self.chk.sb.up_requests, self.chk.sb.naks, self.cyc
            ));
        }
        io.print(&format!("DP RULES [{}] {}\n", self.name, ids.join(" ")));
        io.finish();
    }
}
