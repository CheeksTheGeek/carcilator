// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Gen 1x1 link / protocol checker. It watches both directions of the line (direction 0 = downstream, host to device; 1 = upstream) as timed 10-bit code groups,
//! electrical idle and LFPS, decodes them with its own 8b/10b decoder, descrambler and packet parser ([`SymRx`]) and reports violations of the rules in
//! [`crate::rules::Rule`] with the rule ID. It is independent of the MAC models: it re-derives link state (training, U0, Ux) from what is on the wire.
//! Times are ticks of 2000 ps (one symbol time).

use crate::code::*;
use crate::comp::{self, Cp0, Cp9};
use crate::hdr::*;
use crate::lanes::LaneEv;
use crate::mac::{G2_TICK_PS, Item, RxAny, TICK_PS, ms, us};
use crate::neg::*;
use crate::rev::Ecn;
use crate::rules::Rule;
use crate::sym::*;
use periph::Violation;
use std::collections::VecDeque;

/// What is on the line during one symbol time, 8b/10b-encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineItem {
    Idle,
    Lfps,
    Code(u16),
    /// Gen 2: one symbol of a 128b/132b block stream (`k` = symbol of a control block).
    Sym2(Sym),
    /// Gen 1x2: the 10-bit code groups of lane 0 and lane 1 of one lane tick.
    Code2([u16; 2]),
    /// An LFPS burst on lane 1 only, and on both lanes (the Configuration Lane is lane 0, rule `U3-W4`).
    Lfps1,
    LfpsBoth,
    /// Gen 2x2: one symbol of each lane's 128b/132b block stream in one lane tick (`k` = symbol of a control block).
    Sym22(Sym, Sym),
    /// Gen 2x2: one lane carries a symbol, the other is in electrical idle (skewed lane start / end).
    Sym22One(u8, Sym),
    /// Gen 2 compliance patterns CP10..CP16 ("not 128b132b encoded", Table 6-14): one symbol time of the unencoded pattern `n` (defined here, `comp.rs`).
    Pat(u8),
    /// The bits of one symbol time of the unencoded pattern CP`n` (8 or 9 of them, the first on the line in bit 0): the content is checked against `comp::cp_bit` (rule `U3-Q1`).
    PatBits(u8, u16, u8),
    /// Gen 2x2: the two lanes' unencoded patterns of one symbol time, each as `PatBits` (6.13.9: "compliance patterns shall be transmitted independently on each lane": a defect of one lane is its own).
    PatBits22([(u8, u16, u8); 2]),
}

/// 8b/10b encoder with running disparity: turns the MAC-domain items into line items.
#[derive(Default)]
pub struct Encoder {
    rd: Rd,
    gen2: bool,
    /// Gen 1x2: the running disparity of each lane.
    rd2: [Rd; 2],
}

impl Encoder {
    /// An encoder for a Gen 2 line (no 8b/10b: symbols pass through as block-stream symbols).
    pub fn new_gen2() -> Encoder {
        Encoder { rd: Rd::Minus, gen2: true, rd2: [Rd::Minus; 2] }
    }

    pub fn enc(&mut self, it: Item) -> LineItem {
        match it {
            Item::Idle => LineItem::Idle,
            Item::Lfps => LineItem::Lfps,
            Item::Lfps2 => LineItem::LfpsBoth,
            Item::Sym(s) if self.gen2 => LineItem::Sym2(s),
            Item::Sym2(a, b) | Item::Sym2Bh(a, b, _) if self.gen2 => LineItem::Sym22(a, b),
            Item::Sym2Bh(..) => LineItem::Idle,
            Item::Sym2One(l, s) if self.gen2 => LineItem::Sym22One(l, s),
            Item::Sym2One(..) => LineItem::Idle,
            Item::Sym2(a, b) => {
                let mut g = [0u16; 2];
                for (l, s) in [a, b].into_iter().enumerate() {
                    let (c, rd) = encode(s.d, s.k, self.rd2[l]).unwrap_or((0, self.rd2[l]));
                    self.rd2[l] = rd;
                    g[l] = c;
                }
                LineItem::Code2(g)
            }
            Item::Sym(s) => {
                let (g, rd) = encode(s.d, s.k, self.rd).unwrap_or((0, self.rd));
                self.rd = rd;
                LineItem::Code(g)
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct CheckCfg {
    /// Number of TSEQ ordered sets Polling.RxEQ must send (65,536; scaled test runs lower it).
    pub tseq_sets: u32,
    pub skp_limit: u32,
    /// tPortConfiguration in ticks (20 ms; unit tests shorten it).
    pub portcap_timeout: u64,
    /// SuperSpeedPlus Gen 2x1 line (128b/132b, 825 ps symbol time, 4-bit sequence numbers, Type 1 / Type 2 credits); `tseq_sets` 524,288 and
    /// `skp_limit` 2352 symbols (2 x 40 blocks plus one maximum data packet, defined here) apply.
    pub gen2: bool,
    /// The configuration of the other line rate, adopted when the checker infers a rate change from the SCD / LBPM it observed (see `Checker::set_gen2`); `None` = the rate
    /// is fixed by `gen2` (the Gen 2 shortcut runs, which carry no negotiation).
    pub alt: Option<Box<CheckCfg>>,
    /// The line rate is inferred from the SCD / LBPM observed (starts as Gen 1; at the first symbol after a PHY Ready LBPM exchange the matched capability decides).
    pub auto: bool,
    /// Warm Reset (ticks): bursts of at least `warm_class` from the downstream port are Warm Resets; their length must be in `treset` (80..120 ms); the upstream port stops
    /// transmitting within `treset_delay` (50 ms) of the start. Scaled runs (documented per run) lower them; the defaults are the specification values.
    pub warm_class: u64,
    pub treset: (u64, u64),
    /// tResetDelay: the upstream port's detection time window (18..50 ms) and the slack of its de-assertion after the downstream LFPS ended (2 us, defined here).
    pub treset_delay: (u64, u64),
    pub treset_end_slack: u64,
    /// Endpoint numbers (bit n) of bulk IN endpoints with streams and of isochronous IN endpoints (the device's endpoint descriptors; defined here: the harness tells the checker),
    /// and the MaxPacketSize of the isochronous endpoints.
    pub stream_eps: u16,
    /// Endpoint numbers (bit n) of bulk OUT endpoints with streams (defined here, as `stream_eps`), and whether a hub is part of the topology (only a hub sets the Deferred bit, 8.3; defined
    /// here: the harness tells the checker; the models have no hub, the Deferred stand-in of `Mac::df_next` declares one).
    pub stream_out_eps: u16,
    pub hub: bool,
    /// Endpoint numbers (bit n) of isochronous OUT endpoints (defined here, as `iso_eps`).
    pub iso_out_eps: u16,
    pub iso_eps: u16,
    pub iso_mps: u16,
    /// Gen 1x2 line (two lanes, 8b/10b): the checker's tick is half a lane tick (1000 ps, one tick per striped symbol), the lane layer destripes, de-skews and descrambles per lane and
    /// reports the lane rules `U3-W1..W4`; `skp_limit` counts lane ticks (= symbols per lane).
    pub x2: bool,
    /// tPollingLFPSTimeout (Table 7-12) in ticks of this configuration's rate; rule `U3-T5` allows 1.5 times (the timer's tolerance is 0..+50 %). Scaled runs lower it.
    pub poll_timeout: u64,
    /// The partner of the upstream port is a compliance tester (no host MAC): after the upstream port's Polling.LFPS timeout its symbols are Gen 1 compliance patterns and the downstream
    /// port's short LFPS bursts are Ping.LFPS (7.5.5, 6.4.4); rules `U3-Q1..Q3` apply to them.
    pub compliance: bool,
    /// The last compliance pattern of the port under test (7.5.5.1: after it the first pattern is sent again): 8 for a Gen 1 port, 16 for a Gen 2 capable port.
    pub comp_max: u32,
    /// tPollingActiveTimeout (12 ms, Table 7-12) in ticks of this configuration's rate; rule `U3-T6` allows 1.5 times. Scaled runs lower it.
    pub act_timeout: u64,
    /// Loopback BERT: the number of BDAT symbols the channel between the master and the slave is known to corrupt (the harness injects them; rule `U3-B4`).
    pub bert_channel_errors: u32,
    /// Ux_EXIT_TIMER of Table 7-8 in ps (6000 us; scaled runs lower it): rule `U3-P13` allows 1.5 times (the timers run 0 to +50 %).
    pub ux_exit_ps: u64,
    /// Extra time (ns) a device's response may take on this link because a hub sits between the tap and the device and forwards store-and-forward in both directions (10.7; the
    /// latency is implementation specific, `bHubHdrDecLat`): **defined here**, added to the 400 ns of `U3-X6`.
    pub resp_extra_ns: u64,
    /// Direction `d` is sent by the port of a hub (README 7.48): a data packet header it re-sends after a link retry carries no payload (10.9.2.3, 7.2.4.1.12).
    pub hub_ports: [bool; 2],
    /// Record the events a hub checker needs (`Checker::take_hub_events`).
    pub hub_events: bool,
    /// Payload errors (CRC-32) the channel is known to cause on this link: `U3-K4` is not reported for that many data packet payloads.
    pub payload_errors: u32,
    /// Header packet CRC-16 errors the harness injected and declares (README 7.48): each is not reported as `U3-K1`.
    pub header_errors: u32,
    /// The revision of the specification the link is held to (`usb3::rev`): R1.0, R1.1 as printed, or the latest (default); copied across a line-rate change.
    pub rev: crate::rev::Rev,
    /// Gen 1x2: the number of re-timers each direction's sender detected in the presence announcement (index = sender: 0 downstream, 1 upstream; defined here: the harness tells the checker, the
    /// announcement is not decoded); rule `U3-C7`.
    pub retimers: [u8; 2],
}

impl CheckCfg {
    /// The configuration of a Gen 2x1 line with the specification values (`tseq_sets` can be scaled for short runs).
    pub fn gen2() -> CheckCfg {
        let k = |v: u64| v * TICK_PS / G2_TICK_PS;
        CheckCfg { tseq_sets: 524_288, skp_limit: 2352, alt: None, auto: false, portcap_timeout: k(ms(20)), gen2: true, warm_class: k(ms(10)), treset: (k(ms(80)), k(ms(120))), treset_delay: (k(ms(18)), k(ms(50))), treset_end_slack: k(us(2)), stream_eps: 0, stream_out_eps: 0, hub: false, iso_eps: 0, iso_out_eps: 0, iso_mps: 64, x2: false, poll_timeout: k(ms(360)), compliance: false, comp_max: 8, act_timeout: k(ms(12)), bert_channel_errors: 0, ux_exit_ps: crate::pm2::UX_EXIT_PS, resp_extra_ns: 0, hub_events: false, hub_ports: [false; 2], payload_errors: 0, header_errors: 0, rev: crate::rev::Rev::LATEST, retimers: [0; 2] }
    }
}

impl CheckCfg {
    /// A Gen 1x2 line: the Gen 1 limits with the SKP interval counted per lane (2 x 354 symbols plus half a maximum data packet, 1258 lane ticks, defined here; the
    /// specification states only the transmitter algorithm Y / 354 per lane, README 8).
    pub fn gen1x2() -> CheckCfg {
        let mut c = CheckCfg { x2: true, skp_limit: 1258, ..CheckCfg::default() };
        c.scale_ticks(2, 1);
        c
    }

    /// The limits counted in ticks, times `num / den`: a Gen 1x2 checker ticks once per striped symbol (1000 ps, half a lane tick), so a limit of the x1 line (2000 ps ticks)
    /// doubles when the width is two lanes and halves again when it falls back; Gen 2x2 keeps its 825 ps tick (README 7.14).
    pub fn scale_ticks(&mut self, num: u64, den: u64) {
        let f = |v: u64| v * num / den;
        self.portcap_timeout = f(self.portcap_timeout);
        self.warm_class = f(self.warm_class);
        self.treset = (f(self.treset.0), f(self.treset.1));
        self.treset_delay = (f(self.treset_delay.0), f(self.treset_delay.1));
        self.treset_end_slack = f(self.treset_end_slack);
        self.poll_timeout = f(self.poll_timeout);
        self.act_timeout = f(self.act_timeout);
    }

    /// A Gen 2x2 line: the Gen 2 limits counted in 825 ps lane ticks (one tick carries one symbol of each lane). The SKP limit stays 2352 lane ticks (2 x 40 blocks plus one maximum
    /// data packet, which takes only 512 lane ticks on two lanes: the limit is the Gen 2x1 value, defined here); Table 7-12 gives the Polling.Active timeout as 24 ms in x2 operation.
    pub fn gen2x2() -> CheckCfg {
        CheckCfg { x2: true, ..CheckCfg::gen2() }
    }

    /// A checker that infers Gen 1 vs Gen 2 from the SCD / LBPM it observes. `gen1` and `gen2` carry the run's scaled limits of each rate.
    /// The same configuration held to another revision of the specification (the other rate's configuration of an `auto` pair too).
    pub fn with_rev(mut self, rev: crate::rev::Rev) -> CheckCfg {
        self.rev = rev;
        if let Some(a) = self.alt.take() {
            self.alt = Some(Box::new(a.with_rev(rev)));
        }
        self
    }
    pub fn auto(gen1: CheckCfg, gen2: CheckCfg) -> CheckCfg {
        CheckCfg { gen2: false, auto: true, alt: Some(Box::new(CheckCfg { gen2: true, auto: true, alt: None, ..gen2 })), ..gen1 }
    }
}

impl Default for CheckCfg {
    fn default() -> Self {
        CheckCfg { tseq_sets: 65536, skp_limit: 1808, alt: None, auto: false, portcap_timeout: ms(20), gen2: false, warm_class: ms(10), treset: (ms(80), ms(120)), treset_delay: (ms(18), ms(50)), treset_end_slack: us(2), stream_eps: 0, stream_out_eps: 0, hub: false, iso_eps: 0, iso_out_eps: 0, iso_mps: 64, x2: false, poll_timeout: ms(360), compliance: false, comp_max: 8, act_timeout: ms(12), bert_channel_errors: 0, ux_exit_ps: crate::pm2::UX_EXIT_PS, resp_extra_ns: 0, hub_events: false, hub_ports: [false; 2], payload_errors: 0, header_errors: 0, rev: crate::rev::Rev::LATEST, retimers: [0; 2] }
    }
}

/// The checker's view of the device OUT Stream Protocol State Machine of one endpoint (8.12.1.4.3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Spo {
    Disabled,
    /// DP(Prime) seen, NRDY(Prime) due.
    Prime,
    Idle,
    Start(u16),
    /// DP(NoStream) seen, NRDY(NoStream) due.
    StartEnd,
    Move(u16),
}

/// The checker's view of the device IN Stream Protocol State Machine of one endpoint (8.12.1.4.2).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sps {
    Disabled,
    /// ACK(Prime) seen, NRDY(Prime) due.
    Prime,
    Idle,
    Start(u16),
    Move(u16),
    /// INMvData Burst End (8.12.1.4.2.10): the host ended a burst (ACK NumP 0, PP 1); the next ACK of CStream restarts it.
    BurstEnd(u16),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ph {
    Quiet,
    Tseq,
    Train,
    Active,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum UxK {
    U1,
    U2,
    U3,
}

#[derive(Default)]
struct Req {
    t1: u64,
    start: u64,
}

/// What the last unit of a direction was (the unit a SKP ordered set follows, rule `U3-C6`).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Unit {
    #[default]
    None,
    Ts,
    Lmp,
    Tp,
    Itp,
    Dph,
    Dpp,
    Lc,
    Idle,
    Other,
}

/// A control transfer of the firmware status ECN under way (rule `U3-X11`): GET_FW_STATUS, SET_FW_STATUS or GET_DESCRIPTOR(BOS).
struct FwReq {
    /// 0 GET_FW_STATUS, 1 SET_FW_STATUS, 2 GET_DESCRIPTOR(BOS).
    kind: u8,
    wvalue: u16,
    windex: u16,
    wlength: u16,
    data: Vec<u8>,
    next: u8,
    stalled: bool,
}

/// TS1 ordered sets one direction sent while the other port was still sending TS1 (rule `U3-T7`).
#[derive(Clone, Copy, Default)]
struct Tsx {
    run: u32,
    odd: bool,
    flagged: bool,
}

struct Dir {
    rd: Rd,
    rd_free: bool,
    /// Gen 1x2: running disparity of each lane and whether the next code group of the lane may use either (after electrical idle).
    rd2: [Rd; 2],
    rd2_free: [bool; 2],
    rx: RxAny,
    phase: Ph,
    prev_code: bool,
    lfps_start: Option<u64>,
    /// The burst started while the other direction's LFPS was already on: an answer to it (exit handshake response), not an exit initiation.
    lfps_resp: bool,
    lfps_last_start: Option<u64>,
    ping_last_start: Option<u64>,
    tseq_n: u32,
    /// Start (ps) of the TS1 train of the current Polling.Active / Recovery.Active attempt and whether `U3-T6` was reported for it.
    act0: Option<u64>,
    act_flagged: bool,
    tseq_seen: bool,
    hot_seen: bool,
    y: u32,
    y_flagged: bool,
    /// Gen 2x2: consecutive lane ticks with a symbol on lane 0 only.
    lone: u32,
    expect_dpp: Option<(u64, Dph, bool)>,
    /// A data packet header a hub port re-sent: its payload must not follow (U3-H12).
    resend_dph: bool,
    // flow tracking with this direction as the sender
    adv_sent: bool,
    next_seq: u8,
    unacked: VecDeque<u8>,
    consumed: [bool; 16],
    seen_ok: [bool; 16],
    credits: [i32; 2],
    cred_next: [u8; 2],
    // Gen 2 ordered sets
    ts_since_sync: u32,
    tseq_since_sync: u32,
    tseq_since_skp: u32,
    /// TSEQ ordered sets since the last SKP OS of Polling.RxEQ or since the phase began (the R1.0 text: a SKP OS once every 128 of them).
    skp_due: u32,
    /// The last unit received from this direction, and the SKP ordered sets of the group that follows it (Gen 1: `U3-C6`, Gen 1x2: `U3-C7`).
    unit: Unit,
    skp_group: u32,
    after_sds: bool,
    saw_sds: bool,
    reset_run: u32,
    last_good: Option<u8>,
    lbad_t: Option<u64>,
    bad_t: Option<u64>,
    ack_q: VecDeque<u64>,
    last_act: u64,
    entry_t: u64,
    u0_t: u64,
    portcap: bool,
    portcap_flagged: bool,
    // power management
    go: Option<(UxK, u64)>,
    lau_t: Option<u64>,
    done_silent: bool,
    // X
    out_next: [Option<u8>; 16],
    in_expect: [Option<u8>; 16],
    /// Data packets still requested by the last ACK TP (NumP) of each IN endpoint.
    in_left: [u8; 16],
    last_itp: Option<u64>,
    itp_flagged: bool,
    reqs: VecDeque<Req>,
}

impl Dir {
    fn new(gen2: bool, x2: bool) -> Dir {
        let mut rx = RxAny::with_lanes(gen2, x2);
        rx.lr.div = 1;
        Dir {
            rd: Rd::Minus,
            rd2: [Rd::Minus; 2],
            rd_free: true,
            rd2_free: [true; 2],
            rx,
            phase: Ph::Quiet,
            prev_code: false,
            lfps_start: None,
            lfps_resp: false,
            lfps_last_start: None,
            ping_last_start: None,
            tseq_n: 0,
            act0: None,
            act_flagged: false,
            tseq_seen: false,
            hot_seen: false,
            y: 0,
            y_flagged: false,
            lone: 0,
            expect_dpp: None,
            resend_dph: false,
            adv_sent: false,
            next_seq: 0,
            unacked: VecDeque::new(),
            consumed: [false; 16],
            seen_ok: [false; 16],
            credits: [0; 2],
            cred_next: [0; 2],
            ts_since_sync: 0,
            tseq_since_sync: 0,
            tseq_since_skp: 0,
            skp_due: 0,
            unit: Unit::None,
            skp_group: 0,
            after_sds: false,
            saw_sds: false,
            reset_run: 0,
            last_good: None,
            lbad_t: None,
            bad_t: None,
            ack_q: VecDeque::new(),
            last_act: 0,
            entry_t: 0,
            u0_t: 0,
            portcap: false,
            portcap_flagged: false,
            go: None,
            lau_t: None,
            done_silent: false,
            out_next: [None; 16],
            in_expect: [None; 16],
            in_left: [0; 16],
            last_itp: None,
            itp_flagged: false,
            reqs: VecDeque::new(),
        }
    }
}

/// Per-direction state of the SuperSpeedPlus negotiation decoder (it lives across a rate change).
#[derive(Default)]
struct NegDir {
    prev_start: Option<u64>,
    prev_kind: Option<Lb>,
    /// Logic values of the current SCD train.
    train: Vec<bool>,
    end_t: Option<u64>,
    lbpm: bool,
    nbits: u8,
    lbpm_rx: LbpmRx,
    scd_units: u32,
    scd2_seen: bool,
    first_cap: Option<(bool, bool)>,
    last_cap: Option<(bool, bool)>,
    ready: bool,
    sym_ps: Option<u64>,
    rate_flagged: bool,
}

/// The checker's per-direction view of a Loopback BERT (`U3-B1..B4`).
#[derive(Default)]
struct BertDir {
    active: bool,
    lfsr: Scr1,
    pending_com: bool,
    /// Position in a BERC / BCNT (0..3) and the first count symbol of a BCNT.
    seq: u8,
    ec0: u8,
    /// BDAT symbols that differ from the sequence since the last BRST, symbols compared.
    mism: u32,
    bdat: u64,
    flagged_loop: bool,
}

/// Data blocks a loopback slave may send before its first retransmitted block (its own idle blocks; defined here).
const ECHO_START_BLOCKS: u32 = 64;

/// The checker's view of a Gen 2 loopback (`U3-B6`): the data blocks of each direction after its SDS, and the slave's position in the master's sequence.
#[derive(Default)]
struct G2Loop {
    active: [bool; 2],
    /// The symbols of the block being collected, per direction.
    acc: [Vec<u8>; 2],
    /// The data blocks of the master (direction 0) and the number of the slave's (direction 1) data blocks compared.
    blocks: Vec<[u8; 16]>,
    echo: usize,
    /// The slave's echo started (its first block that is not the master's block of the same number) at this master block.
    pos: Option<usize>,
    /// Slave data blocks sent before its echo was found.
    pre: u32,
    mism: u32,
    flagged: bool,
    compared: u64,
    /// Gen 1x2 (`g1_loop_sym`): per direction, the first COM was seen (the blocks are cut from the symbols after it).
    go: [bool; 2],
    /// The SKP symbols of the run in progress per direction, and the length of the master's last SKP run (`U3-B7`).
    skp_run: [u32; 2],
    skp_m: u32,
    skp_flagged: bool,
}

/// A block header error a channel put on the line, declared to the checker (`Checker::declare_bh_error`): the receiving port's transmit direction, the time, and whether 7.3.12 / 7.3.13
/// send the receiver to Recovery.
struct BhPend {
    rx: usize,
    t_ps: u64,
    expect: bool,
    done: bool,
}

/// Transmitted symbols per lane within which the receiver of an uncorrectable block header starts Recovery (a TS1 ordered set; defined here, as `U3-PIPE-13`).
const BH_WINDOW: u64 = 1024;

pub struct Checker {
    /// The Deferred bit of the header packet being judged, and the sequence number of the last IN data packet of each endpoint (`U3-S7`).
    pkt_df: bool,
    in_last: [Option<u8>; 16],
    /// The TS1 run of each direction towards a port that still sends TS1 (rule `U3-T7`).
    tsx: [Tsx; 2],
    /// The group just decoded was a valid 8b/10b code group (not substituted by K28.4 for an invalid one).
    code_valid: bool,
    bh_pend: Vec<BhPend>,
    pub(crate) pm2: crate::pm2::Pm2,
    neg: [NegDir; 2],
    /// One per lane (a Gen 2x2 loopback is per lane, 7.5.11.2; lane 1 is unused on a one-lane line).
    g2l: [G2Loop; 2],
    /// A TS2 with the Loopback bit was seen: the link is entering Loopback (Gen 1x1).
    lb_seen: bool,
    /// The direction of the loopback master (the port whose TS2 carried the Loopback bit): 0 the host, 1 the device.
    lb_m: usize,
    bert: [BertDir; 2],
    lb_exit: Option<(usize, u64)>,
    /// BCNT ordered sets and BERC ordered sets the checker saw (counters for the harness).
    pub bcnt_seen: u32,
    pub berc_seen: u32,
    /// The matched capability (`true` = Gen 2x1) once the PHY Ready handshake started, and whether the checker has applied it.
    negotiated: Option<bool>,
    /// The negotiated width is two lanes (Table 7-14).
    negotiated_x2: bool,
    applied: bool,
    pub cfg: CheckCfg,
    pub v: Vec<Violation<Rule>>,
    hub_ev: Vec<crate::hubchk::HubEv>,
    /// The device address of the last data packet per endpoint (`U3-X3` follows the sequence numbers of one device).
    ep_addr: [u8; 16],
    d: [Dir; 2],
    ux: Option<UxK>,
    silent_after: Option<u64>,
    lpma_t: Option<u64>,
    func_wake_en: bool,
    /// A GET_DESCRIPTOR(Configuration) control transfer in progress: wLength, the data returned so far, the next IN sequence number expected.
    cfg_get: Option<(u16, Vec<u8>, u8)>,
    fw: Option<FwReq>,
    /// U1_ENABLE / U2_ENABLE set by the host (SET_FEATURE selector 48 / 49, device recipient; cleared by ClearFeature and by a reset).
    ux_en: [bool; 2],
    post_reset: bool,
    allowed_addr: Vec<u8>,
    /// Stream Protocol State Machine of each stream IN endpoint, isochronous interval state (next expected sequence number of an open interval), PINGs answered since the
    /// last isochronous ACK TP, the PING waiting for its response.
    sp: [Sps; 16],
    /// OUT stream endpoints: the state machine, the data packets of Move Data not yet answered (sequence number, PP), the sequence number of the last data packet.
    so: [Spo; 16],
    so_q: [Vec<(u8, bool)>; 16],
    so_last_seq: [u8; 16],
    iso_open: [Option<u8>; 16],
    /// Isochronous IN: the ACK TP being served per endpoint: (Seq + NumP, NumP, data packets delivered for it).
    iso_ack: [Option<(u8, u8, u8)>; 16],
    /// Isochronous OUT endpoints: next expected sequence number of an open service interval.
    iso_out_open: [Option<u8>; 16],
    iso_pinged: [bool; 16],
    ping_pend: std::collections::VecDeque<(u8, bool)>,
    /// IN endpoints (index = ep) in flow control after an NRDY (ECN NRDY ERDY Behavior).
    in_fc: [bool; 16],
    /// The warm reset LFPS of the downstream port in progress or just ended: (start, end).
    warm: Option<(u64, Option<u64>)>,
    warm_echo: Option<u64>,
    warm_echo_end: Option<u64>,
    exit_t10: Option<(usize, u64)>,
    now: u64,
    /// Number of 10-bit codes seen per direction.
    pub symbols: [u64; 2],
    /// Training attempts (a TS1 train after TSEQ ordered sets) seen per direction.
    pub attempts: [u32; 2],
    pub u0_entries: u32,
    pub hp: [u32; 2],
    /// Largest header sequence number sent per direction (7 on a SuperSpeed link, 15 on a SuperSpeedPlus link: Gen 1x2, Gen 2) and LCRD2_x (Type 2 credit) commands per direction.
    pub max_seq: [u8; 2],
    pub lcrd2: [u32; 2],
    next_adv: u64,
    /// Polling.LFPS attempt of each direction: start of its first burst, start of its last burst, whether `U3-T5` was reported, the start of the attempt that a symbol ended.
    poll0: [Option<u64>; 2],
    poll_last: [Option<u64>; 2],
    poll_flagged: [bool; 2],
    poll_done: [Option<u64>; 2],
    comp: CompSt,
    /// LDM: the sequence number of the previous TS Request and the end time of the one that is unanswered.
    ldm_prev: Option<u8>,
    ldm_open: Option<(u8, u64)>,
}

/// Compliance Mode state of the checker (`CheckCfg::compliance`).
#[derive(Default)]
struct CompSt {
    entered: bool,
    /// Ping.LFPS seen since the entry; the current pattern is `pings mod 9`.
    pings: u32,
    ping_end: u64,
    /// CP0 per lane (Gen 1x2: lane 1 starts its LFSR at 8000h, 6.13.5 / 6.13.9) and whether the lane's CP0 has started.
    cp0: [Cp0; 2],
    cp0_locked: [bool; 2],
    cp9: Cp9,
    /// Gen 2x2: lane 1 sends CP9 with its own scrambler seed (6.13.9, 6.13.5).
    cp9_1: Cp9,
    rd: [Rd; 2],
    rd_free: [bool; 2],
    /// Current run of all-ones / all-zeros groups (CP7, CP8) per lane: (ones, length in groups, first run of the pattern).
    run: [Option<(bool, usize, bool)>; 2],
    /// A violation of the rule index (0: Q1, 1: Q2) was reported in the ping epoch (the value is the epoch).
    flagged: [Option<u32>; 2],
    /// Patterns whose symbols (CP4: bursts) were seen as expected.
    seen: u32,
    /// Unencoded pattern bits: the pattern, the bit position of the next bit and the tick of the last item (contiguous items continue the pattern).
    bits: [Option<(u8, u64, u64)>; 2],
}

fn ps_of(t: u64, tick_ps: u64) -> u64 {
    t * tick_ps
}

impl Checker {
    pub fn new(cfg: CheckCfg) -> Checker {
        let (g, x2) = (cfg.gen2, cfg.x2);
        Checker { hub_ev: Vec::new(), ep_addr: [0; 16], pm2: Default::default(), neg: [NegDir::default(), NegDir::default()], negotiated: None, negotiated_x2: false, applied: false, cfg, v: Vec::new(), d: [Dir::new(g, x2), Dir::new(g, x2)], ux: None, silent_after: None, lpma_t: None, func_wake_en: false, cfg_get: None, fw: None, ux_en: [false; 2], post_reset: false, allowed_addr: Vec::new(), sp: [Sps::Disabled; 16], so: [Spo::Disabled; 16], so_q: Default::default(), so_last_seq: [0; 16], iso_open: [None; 16], iso_ack: [None; 16], iso_out_open: [None; 16], iso_pinged: [false; 16], ping_pend: Default::default(), in_fc: [false; 16], warm: None, warm_echo: None, warm_echo_end: None, exit_t10: None, now: 0, symbols: [0; 2], attempts: [0; 2], u0_entries: 0, hp: [0; 2], max_seq: [0; 2], lcrd2: [0; 2], next_adv: 0, poll0: [None; 2], poll_last: [None; 2], poll_flagged: [false; 2], poll_done: [None; 2], ldm_prev: None, ldm_open: None, comp: CompSt { cp9_1: Cp9::with_seed(crate::gen2::SEED_LANE1), ..CompSt::default() }, lb_seen: false, lb_m: 0, g2l: Default::default(), bert: [BertDir::default(), BertDir::default()], lb_exit: None, bcnt_seen: 0, berc_seen: 0, bh_pend: Vec::new(), pkt_df: false, in_last: [None; 16], tsx: [Tsx::default(); 2], code_valid: true }
    }

    pub fn rule_set(&self) -> Vec<&'static str> {
        let mut s: Vec<&'static str> = self.v.iter().map(|x| x.rule.id()).collect();
        s.sort_unstable();
        s.dedup();
        s
    }

    /// The events a hub checker needs since the last call (`CheckCfg::hub_events`).
    pub fn take_hub_events(&mut self) -> Vec<crate::hubchk::HubEv> {
        std::mem::take(&mut self.hub_ev)
    }

    fn hub_ux(&mut self, k: UxK, t: u64) {
        if self.cfg.hub_events {
            let tp = self.tick_ps();
            let kind = match k {
                UxK::U1 => crate::hubchk::LinkKind::U1,
                UxK::U2 => crate::hubchk::LinkKind::U2,
                UxK::U3 => crate::hubchk::LinkKind::U3,
            };
            self.hub_ev.push(crate::hubchk::HubEv::Link { t: ps_of(t, tp), kind });
        }
    }

    fn flag(&mut self, r: Rule, t: u64, msg: String) {
        let tp = self.tick_ps();
        self.v.push(Violation { rule: r, t: ps_of(t, tp), msg });
    }

    fn tick_ps(&self) -> u64 {
        if self.cfg.gen2 {
            G2_TICK_PS
        } else if self.cfg.x2 {
            TICK_PS / 2
        } else {
            TICK_PS
        }
    }

    /// A time given in Gen 1 symbol times (2000 ps), converted to this line's ticks.
    fn k(&self, g1_ticks: u64) -> u64 {
        g1_ticks * TICK_PS / self.tick_ps()
    }

    /// tDHPResponse in ticks: 2540 ns at Gen 1x1 (Table 7-7), 1610 ns at Gen 2x1; the checker allows the latter plus the same 0.4 us settling margin.
    fn t_dhp(&self) -> u64 {
        if self.cfg.gen2 && self.cfg.x2 {
            // Gen 2x2: tDHPResponse 1355 ns (USB3 7.5.6.1), counted in 825 ps lane ticks
            1_355_000 / G2_TICK_PS
        } else if self.cfg.gen2 {
            self.k(1270) * 1610 / 2540
        } else if self.cfg.x2 {
            // Gen 1x2: tDHPResponse 2270 ns (USB3 7.5.6.1), counted in the checker's 1000 ps ticks
            2270
        } else {
            1270
        }
    }

    /// SuperSpeedPlus link layer: Gen 2 and Gen 1x2 (USB 3.2 7.1.1: "The Gen 1x2 operation shall be based on SuperSpeedPlus USB"). Header sequence numbers are modulo 16 (7.2.2.1, 7.2.4.1),
    /// credits are Type 1 / Type 2 (7.2.4.1.8, LCRD1_x / LCRD2_x), the Link Control Word is the SuperSpeedPlus one (Figure 7-6), and the Port Capability LMP reserves speed / buffers (Table 8-7).
    fn splus(&self) -> bool {
        self.cfg.gen2 || self.cfg.x2
    }

    fn smask(&self) -> u8 {
        if self.splus() { 15 } else { 7 }
    }

    fn ncls(&self) -> usize {
        if self.splus() { 2 } else { 1 }
    }

    /// Header buffer credits per class: four, seven in Gen 2x2 (LCRD1_A..G, LCRD2_A..G, 7.2.4.1.2, Table 7-5).
    fn ncred(&self) -> i32 {
        if self.cfg.gen2 && self.cfg.x2 { 7 } else { 4 }
    }

    /// 7.2.4.2.1 / Table 7-8: PM_LC_TIMER is 4 us (x1) and 8 us (x2); the checker allows the timer plus the settling margin it always had.
    fn pm_factor(&self) -> u64 {
        if self.cfg.x2 { 2 } else { 1 }
    }

    fn class_of(&self, p: &Result<Pkt, BadHdr>) -> usize {
        match p {
            Ok(Pkt::Dp(d)) if self.splus() && d.tt != TT_ISO && d.tt != TT_INT => 1,
            _ => 0,
        }
    }

    /// Feed one tick of direction `dir`.
    pub fn feed(&mut self, dir: usize, t: u64, it: LineItem) {
        if matches!(it, LineItem::Code(_) | LineItem::Sym2(_) | LineItem::Code2(_) | LineItem::Sym22(..) | LineItem::Sym22One(..)) {
            let t_ps = t * self.tick_ps();
            return self.feed_ps(dir, t_ps, it);
        }
        self.feed_inner(dir, t, it)
    }

    fn feed_inner(&mut self, dir: usize, t: u64, it: LineItem) {
        // a one-lane stream seen through a two-lane PHY pair (lane 1 idle) is a plain Gen 2 stream
        let it = match it {
            LineItem::Sym22One(0, s) if !self.cfg.x2 => LineItem::Sym2(s),
            other => other,
        };
        let it = if it == LineItem::LfpsBoth && self.cfg.compliance && dir == 1 {
            // CP4 is transmitted on all lanes (6.13.9)
            LineItem::Lfps
        } else if matches!(it, LineItem::Lfps1 | LineItem::LfpsBoth) && self.cfg.compliance && dir == 0 {
            // a Ping.LFPS of the tester on lane 1 (or on both lanes) advances the pattern of all lanes (6.13.9: "upon receiving a Ping.LFPS on either lane")
            LineItem::Lfps
        } else if it == LineItem::LfpsBoth {
            self.flag(Rule::ConfigLane, t, format!("LFPS on lane 1 of the {} port: the Configuration Lane is lane 0", ["downstream", "upstream"][dir]));
            LineItem::Lfps
        } else {
            it
        };
        if !matches!(it, LineItem::Code(_) | LineItem::Sym2(_) | LineItem::Code2(_) | LineItem::Sym22(..) | LineItem::Sym22One(..)) {
            self.neg[dir].sym_ps = None;
            // the direction left the symbol stream: its next block starts afresh (a partial block of test data is dropped)
            for l in &mut self.g2l {
                l.acc[dir].clear();
            }
        }
        if t >= self.next_adv {
            self.advance(t);
            self.next_adv = t + 64;
        }
        self.now = t;
        let was_code = self.d[dir].prev_code;
        match it {
            LineItem::Sym2(sym) => {
                self.symbols[dir] += 1;
                self.poll_done[dir] = self.poll0[dir].take();
                if self.d[dir].lfps_start.is_some() {
                    self.end_burst(dir, t);
                }
                if self.cfg.compliance && dir == 1 && self.comp.entered {
                    self.d[dir].prev_code = true;
                    self.comp_sym2(t, sym);
                    return;
                }
                if let Some(t0) = self.silent_after {
                    // Gen 2: 150 ns (the block padding of the last unit and the PHY pipeline at 10 GT/s add up to about 100 ns, defined here; Gen 1: 100 ns)
                    if t > t0 + self.k(75) && self.ux.is_some() {
                        self.flag(Rule::UxSilence, t, format!("symbol on the {} line after LPMA, before any LFPS exit", ["downstream", "upstream"][dir]));
                        self.silent_after = None;
                    }
                }
                self.d[dir].prev_code = true;
                if self.d[dir].phase == Ph::Quiet {
                    self.d[dir].phase = Ph::Train;
                }
                if self.d[dir].phase != Ph::Tseq {
                    self.d[dir].y += 1;
                    if self.d[dir].y > self.cfg.skp_limit && !self.d[dir].y_flagged {
                        self.d[dir].y_flagged = true;
                        self.flag(Rule::SkpInterval, t, format!("{} symbols without a SKP ordered set", self.d[dir].y));
                    }
                }
                if self.g2l[0].active[dir] {
                    // Gen 2 Loopback.Active: the blocks are test data, not packets
                    self.d[dir].y = 0;
                    self.d[dir].last_act = t;
                    self.g2_loop_sym(dir, 0, sym, t);
                    return;
                }
                self.d[dir].rx.push(sym, t);
                while let Some(e) = self.d[dir].rx.pop_ev() {
                    self.on_ev(dir, e);
                }
            }
            LineItem::Code(g) => {
                self.symbols[dir] += 1;
                self.poll_done[dir] = self.poll0[dir].take();
                if self.d[dir].lfps_start.is_some() {
                    self.end_burst(dir, t);
                }
                if let Some(t0) = self.silent_after {
                    if t > t0 + 50 && self.ux.is_some() {
                        self.flag(Rule::UxSilence, t, format!("symbol on the {} line after LPMA, before any LFPS exit", ["downstream", "upstream"][dir]));
                        self.silent_after = None;
                    }
                }
                self.d[dir].prev_code = true;
                if self.cfg.compliance && dir == 1 {
                    self.comp_code(t, g, 0);
                    return;
                }
                let (mut dec, mut rd) = decode(g, self.d[dir].rd);
                self.code_valid = !matches!(dec, Dec::Invalid);
                if self.d[dir].rd_free {
                    // the first group after electrical idle may use either disparity (6.3.1.2 rule 1)
                    if !matches!(dec, Dec::Ok { .. }) {
                        let other = if self.d[dir].rd == Rd::Minus { Rd::Plus } else { Rd::Minus };
                        let (d2, r2) = decode(g, other);
                        if matches!(d2, Dec::Ok { .. }) {
                            dec = d2;
                            rd = r2;
                        }
                    }
                    self.d[dir].rd_free = false;
                }
                self.d[dir].rd = rd;
                let sym = match dec {
                    Dec::Ok { d, k } => Sym { d, k },
                    Dec::Disp { d, k } => {
                        self.flag(Rule::DecodeError, t, format!("running disparity error on code group {g:010b}"));
                        Sym { d, k }
                    }
                    Dec::Invalid => {
                        self.flag(Rule::DecodeError, t, format!("invalid code group {g:010b}"));
                        Sym { d: SUB, k: true }
                    }
                };
                if self.lb_seen && self.bert_sym(dir, sym, t) {
                    return;
                }
                if self.d[dir].phase == Ph::Quiet {
                    self.d[dir].phase = Ph::Train;
                }
                // a one-lane stream on a line the checker believes two lanes wide is a port that fell back (Table 7-15) or whose lane 1 failed: it is training, not counting SKP intervals
                if self.d[dir].phase != Ph::Tseq && !self.cfg.x2 && !(sym.k && sym.d == SKP) {
                    self.d[dir].y += 1;
                    if self.d[dir].y > self.cfg.skp_limit && !self.d[dir].y_flagged {
                        self.d[dir].y_flagged = true;
                        self.flag(Rule::SkpInterval, t, format!("{} symbols without a SKP ordered set", self.d[dir].y));
                    }
                }
                self.d[dir].rx.push(sym, t);
                while let Some(e) = self.d[dir].rx.pop_ev() {
                    self.on_ev(dir, e);
                }
            }
            LineItem::Code2(g) => {
                self.symbols[dir] += 1;
                self.poll_done[dir] = self.poll0[dir].take();
                if self.d[dir].lfps_start.is_some() {
                    self.end_burst(dir, t);
                }
                if let Some(t0) = self.silent_after {
                    if t > t0 + self.k(50) && self.ux.is_some() {
                        self.flag(Rule::UxSilence, t, format!("symbol on the {} line after LPMA, before any LFPS exit", ["downstream", "upstream"][dir]));
                        self.silent_after = None;
                    }
                }
                self.d[dir].prev_code = true;
                if self.cfg.compliance && dir == 1 {
                    // Gen 1x2 Compliance Mode (6.13.9): every lane sends the same pattern, CP0 with the lane's own LFSR seed (6.13.5); one tick judges both lanes
                    self.comp_code(t, g[0], 0);
                    self.comp_code(t, g[1], 1);
                    return;
                }
                let mut syms = [Sym::d(0); 2];
                for lane in 0..2 {
                    let (mut dec, mut rd) = decode(g[lane], self.d[dir].rd2[lane]);
                    if self.d[dir].rd2_free[lane] {
                        if !matches!(dec, Dec::Ok { .. }) {
                            let other = if self.d[dir].rd2[lane] == Rd::Minus { Rd::Plus } else { Rd::Minus };
                            let (d2, r2) = decode(g[lane], other);
                            if matches!(d2, Dec::Ok { .. }) {
                                dec = d2;
                                rd = r2;
                            }
                        }
                        self.d[dir].rd2_free[lane] = false;
                    }
                    self.d[dir].rd2[lane] = rd;
                    syms[lane] = match dec {
                        Dec::Ok { d, k } => Sym { d, k },
                        Dec::Disp { d, k } => {
                            self.flag(Rule::DecodeError, t, format!("lane {lane}: running disparity error on code group {:010b}", g[lane]));
                            Sym { d, k }
                        }
                        Dec::Invalid => {
                            self.flag(Rule::DecodeError, t, format!("lane {lane}: invalid code group {:010b}", g[lane]));
                            Sym { d: SUB, k: true }
                        }
                    };
                }
                if self.g2l[0].active[dir] {
                    self.d[dir].y = 0;
                    self.d[dir].last_act = t;
                    self.g1_loop_sym(dir, 0, syms[0], t);
                    self.g1_loop_sym(dir, 1, syms[1], t);
                    return;
                }
                if self.d[dir].phase == Ph::Quiet {
                    self.d[dir].phase = Ph::Train;
                }
                if self.d[dir].phase != Ph::Tseq && !(syms[0].k && syms[0].d == SKP) {
                    self.d[dir].y += 1;
                    if self.d[dir].y > self.cfg.skp_limit && !self.d[dir].y_flagged {
                        self.d[dir].y_flagged = true;
                        self.flag(Rule::SkpInterval, t, format!("{} lane ticks without a SKP ordered set", self.d[dir].y));
                    }
                }
                self.d[dir].rx.push2(syms[0], syms[1], t);
                while let Some(e) = self.d[dir].rx.pop_ev() {
                    self.on_ev(dir, e);
                }
                self.lane_events(dir, t);
            }
            LineItem::Sym22(a, b) if self.cfg.compliance && dir == 1 && self.comp.entered => {
                self.symbols[dir] += 1;
                self.poll_done[dir] = self.poll0[dir].take();
                if self.d[dir].lfps_start.is_some() {
                    self.end_burst(dir, t);
                }
                self.d[dir].prev_code = true;
                self.comp_sym22(t, a, b);
            }
            LineItem::Sym22(a, b) => {
                self.d[dir].lone = 0;
                self.sym22_common(dir, t);
                if self.g2l[0].active[dir] {
                    // Gen 2x2 Loopback.Active: per lane (7.5.11.2), the blocks of each lane are test data
                    self.d[dir].y = 0;
                    self.d[dir].last_act = t;
                    self.g2_loop_sym(dir, 0, a, t);
                    self.g2_loop_sym(dir, 1, b, t);
                    return;
                }
                self.d[dir].rx.push2(a, b, t);
                self.sym22_events(dir, t);
            }
            LineItem::Sym22One(l, s) => {
                self.sym22_common(dir, t);
                if self.g2l[0].active[dir] {
                    self.d[dir].y = 0;
                    self.d[dir].last_act = t;
                    self.g2_loop_sym(dir, usize::from(l != 0), s, t);
                    return;
                }
                if l == 0 {
                    self.d[dir].lone += 1;
                } else {
                    self.d[dir].lone = 0;
                }
                if l == 0 && self.d[dir].lone > 16 && !self.d[dir].rx.lr2.aligned() {
                    // lane 1 has been silent for longer than any legal skew (7 lane ticks) and the lanes never aligned: a failed lane, the control blocks of lane 0 are still checked
                    self.d[dir].rx.lr2.solo(s, t);
                } else {
                    self.d[dir].rx.push_lane(l as usize, s, t);
                }
                self.sym22_events(dir, t);
            }
            LineItem::LfpsBoth => unreachable!("mapped to Lfps above"),
            LineItem::Pat(n) => {
                self.symbols[dir] += 1;
                if self.d[dir].lfps_start.is_some() {
                    self.end_burst(dir, t);
                }
                self.d[dir].prev_code = true;
                if self.cfg.compliance && dir == 1 && self.comp.entered {
                    self.comp_pat(t, n, 0);
                }
            }
            LineItem::PatBits(n, bits, len) => {
                self.symbols[dir] += 1;
                if self.d[dir].lfps_start.is_some() {
                    self.end_burst(dir, t);
                }
                self.d[dir].prev_code = true;
                if self.cfg.compliance && dir == 1 && self.comp.entered {
                    self.comp_pat(t, n, 0);
                    self.comp_bits(t, n, bits, len, 0);
                }
            }
            LineItem::PatBits22(p) => {
                self.symbols[dir] += 1;
                if self.d[dir].lfps_start.is_some() {
                    self.end_burst(dir, t);
                }
                self.d[dir].prev_code = true;
                if self.cfg.compliance && dir == 1 && self.comp.entered {
                    for (lane, (n, bits, len)) in p.into_iter().enumerate() {
                        self.comp_pat(t, n, lane);
                        self.comp_bits(t, n, bits, len, lane);
                    }
                }
            }
            LineItem::Lfps1 => {
                self.flag(Rule::ConfigLane, t, format!("LFPS on lane 1 of the {} port: the Configuration Lane is lane 0", ["downstream", "upstream"][dir]));
            }
            LineItem::Lfps => {
                if was_code {
                    self.leave_active(dir, t);
                }
                self.d[dir].prev_code = false;
                if self.d[dir].lfps_start.is_none() {
                    self.d[dir].lfps_start = Some(t);
                    self.d[dir].lfps_resp = self.d[1 - dir].lfps_start.is_some();
                    self.begin_burst(dir, t);
                }
                self.d[dir].rx.reset();
            }
            LineItem::Idle => {
                if self.d[dir].lfps_start.is_some() {
                    self.end_burst(dir, t);
                }
                if was_code {
                    self.leave_active(dir, t);
                }
                self.d[dir].prev_code = false;
                self.d[dir].rx.reset();
            }
        }
    }

    /// A symbol of direction `dir` in a link that entered Loopback (Gen 1x1): from the K28.7 of a BRST on, the BERT tracker takes the symbols instead of the packet parser (the looped
    /// BDAT is not logical idle in the sense of the packet rules). Returns whether the symbol was consumed.
    fn bert_sym(&mut self, dir: usize, sym: Sym, t: u64) -> bool {
        const K28_3: u8 = 0x7c;
        const K28_7: u8 = 0xfc;
        if self.bert[dir].active {
            self.loop_skp(dir, 0, sym, t);
        }
        if sym.k && sym.d == COM {
            self.bert[dir].pending_com = true;
            self.bert[dir].lfsr.lfsr = 0xffff;
            return self.bert[dir].active;
        }
        let pend = std::mem::take(&mut self.bert[dir].pending_com);
        if sym.k && sym.d == K28_7 && pend {
            // BRST: EC = 0, LFSR = FFFFh at the first BDAT symbol (the K28.7 does not advance it, defined here)
            let b = &mut self.bert[dir];
            b.active = true;
            b.lfsr.lfsr = 0xffff;
            b.seq = 0;
            b.mism = 0;
            b.bdat = 0;
            b.flagged_loop = false;
            return true;
        }
        if !self.bert[dir].active {
            return false;
        }
        self.d[dir].y = 0;
        self.d[dir].last_act = t;
        let role = ["master", "slave"][usize::from(dir != self.lb_m)];
        if sym.k && sym.d == SKP {
            return true;
        }
        let in_seq = self.bert[dir].seq;
        if in_seq >= 2 {
            // the count symbols of a BCNT (slave) / the third and fourth K28.3 of a BERC (master)
            self.bert[dir].lfsr.step(0, true, false);
            if dir != self.lb_m {
                if sym.k {
                    self.flag(Rule::BertFormat, t, format!("{role}: {} after K28.3 K28.3 of a BCNT (a BERC is replaced, never looped back)", if sym.d == K28_3 { "K28.3" } else { "K symbol" }));
                    self.bert[dir].seq = 0;
                } else if in_seq == 2 {
                    self.bert[dir].ec0 = sym.d;
                    self.bert[dir].seq = 3;
                } else {
                    if sym.d != self.bert[dir].ec0 {
                        self.flag(Rule::BertFormat, t, format!("BCNT with two different error counts {:02x}h / {:02x}h", self.bert[dir].ec0, sym.d));
                    }
                    let want = self.bert[dir].mism.min(255) as u8;
                    if self.bert[dir].ec0 != want {
                        self.flag(Rule::BertCount, t, format!("BCNT error count {:02x}h, {want} BDAT symbols differ from the sequence", self.bert[dir].ec0));
                    }
                    self.bcnt_seen += 1;
                    self.bert[dir].seq = 0;
                }
            } else if sym.k && sym.d == K28_3 {
                self.bert[dir].seq = if in_seq == 3 { 0 } else { 3 };
                if in_seq == 3 {
                    self.berc_seen += 1;
                }
            } else {
                self.flag(Rule::BertFormat, t, "master: a BERC is four K28.3".into());
                self.bert[dir].seq = 0;
            }
            return true;
        }
        if sym.k && sym.d == K28_3 {
            self.bert[dir].lfsr.step(0, true, false);
            self.bert[dir].seq = in_seq + 1;
            return true;
        }
        if in_seq == 1 {
            self.flag(Rule::BertFormat, t, format!("{role}: a single K28.3 inside the BERT"));
            self.bert[dir].seq = 0;
        }
        if sym.k && sym.d == SUB && dir != self.lb_m {
            // a Gen 1 slave in the 8b domain returns an invalid group of the master's stream as K28.4 (7.5.11.3.1, ECN Gen1 Passthrough Loopback): it is a corrupted BDAT symbol; at R1.0 the
            // slave retransmits the groups unmodified, so a valid K28.4 is a substitution (an invalid group that came back as one is the channel's, already a decode error)
            let substituted = self.code_valid && !self.cfg.rev.has(Ecn::Gen1Passthrough);
            if substituted {
                self.flag(Rule::LoopbackDomain, t, "the slave replaced a received code group by K28.4 (R1.0: it retransmits the received symbols unmodified)".into());
            }
            self.bert[dir].lfsr.step(0, false, true);
            self.bert[dir].bdat += 1;
            self.bert[dir].mism += 1;
            if !substituted && self.bert[dir].mism > self.cfg.bert_channel_errors && !self.bert[dir].flagged_loop {
                self.bert[dir].flagged_loop = true;
                self.flag(Rule::BertLoop, t, format!("the slave sent {} BDAT symbols that differ from the sequence, the channel corrupted {}", self.bert[dir].mism, self.cfg.bert_channel_errors));
            }
            return true;
        }
        if sym.k {
            self.flag(Rule::BertFormat, t, format!("{role}: K symbol {:02x}h inside the BERT", sym.d));
            self.bert[dir].lfsr.step(0, true, false);
            return true;
        }
        let want = self.bert[dir].lfsr.step(0, false, true);
        self.bert[dir].bdat += 1;
        if sym.d != want {
            if dir == self.lb_m {
                self.flag(Rule::BertData, t, format!("BDAT symbol {:02x}h, the sequence has {want:02x}h", sym.d));
            } else {
                self.bert[dir].mism += 1;
                if self.bert[dir].mism > self.cfg.bert_channel_errors && !self.bert[dir].flagged_loop {
                    self.bert[dir].flagged_loop = true;
                    self.flag(Rule::BertLoop, t, format!("the slave sent {} BDAT symbols that differ from the sequence, the channel corrupted {}", self.bert[dir].mism, self.cfg.bert_channel_errors));
                }
            }
        }
        true
    }

    /// The SKP ordered sets of a loopback (`U3-B7`): `sym` of lane `lane` in direction `dir` ends or extends a run of SKP symbols. The master's run is remembered; the slave's run (it may
    /// add or remove one unit, 6.8.4: Gen 1 a whole SKP ordered set of two symbols, Gen 2 four SKP symbols) has to be a whole number of units, within 4..36 symbols at Gen 2
    /// (6.4.3.3), and at most one unit away from the master's.
    fn loop_skp(&mut self, dir: usize, lane: usize, sym: Sym, t: u64) {
        let gen2 = self.cfg.gen2;
        let g = &mut self.g2l[lane];
        if sym.k && sym.d == if gen2 { 0xcc } else { SKP } {
            g.skp_run[dir] += 1;
            return;
        }
        let run = std::mem::take(&mut g.skp_run[dir]);
        if run == 0 {
            return;
        }
        // Gen 2: a slave that enters Loopback.Active in the middle of the master's stream retransmits the tail of the ordered set it came in on (a short run of SKP symbols that is no
        // clock tolerance compensation): the slave's runs count once its echo of the master's data blocks has been found (defined here)
        if gen2 && dir != self.lb_m && g.pos.is_none() {
            return;
        }
        if dir == self.lb_m {
            g.skp_m = run;
            return;
        }
        let unit = if gen2 { 4 } else { 2 };
        let bad = run % unit != 0 || (gen2 && !(4..=36).contains(&run)) || (g.skp_m != 0 && run.abs_diff(g.skp_m) > unit);
        if bad && !g.skp_flagged {
            g.skp_flagged = true;
            let m = g.skp_m;
            self.flag(Rule::LoopSkp, t, format!("the loopback slave sent a SKP ordered set of {run} SKP symbols (the master's: {m}; one unit of {unit} may be added or removed)"));
        }
    }

    /// One symbol of lane `lane` of a Gen 1x2 loopback (7.5.11.2: per lane; BERT is Gen 1x1 only, 7.5.11.3.1): test blocks of 16 data symbols cut at every control symbol, the master's
    /// blocks (direction 0) kept, the slave's (direction 1) compared with them in order (`U3-B6`). Blocks start at the COM that follows the idle (defined here); everything before the first
    /// COM of a direction is the port's own idle.
    fn g1_loop_sym(&mut self, dir: usize, lane: usize, sym: Sym, t: u64) {
        self.loop_skp(dir, lane, sym, t);
        let g = &mut self.g2l[lane];
        if !g.go[dir] {
            g.go[dir] = sym.k && sym.d == COM;
            return;
        }
        if sym.k {
            g.acc[dir].clear();
            return;
        }
        g.acc[dir].push(sym.d);
        if g.acc[dir].len() < 16 {
            return;
        }
        let mut blk = [0u8; 16];
        blk.copy_from_slice(&g.acc[dir]);
        g.acc[dir].clear();
        if dir == self.lb_m {
            g.blocks.push(blk);
            return;
        }
        let limit = self.cfg.bert_channel_errors;
        let g = &mut self.g2l[lane];
        let i = g.echo;
        g.echo += 1;
        g.compared += 1;
        if g.blocks.get(i) != Some(&blk) {
            g.mism += 1;
            if g.mism > limit && !g.flagged {
                g.flagged = true;
                self.flag(Rule::LoopBlocks, t, format!("lane {lane}: block {i} sent back differs from the master's"));
            }
        }
    }

    /// One symbol of direction `dir` in a Gen 2 loopback (x1): data blocks of 16 data symbols are collected (a control symbol is a SKP ordered set or other ordered set: not compared);
    /// the master's blocks are kept, the slave's are compared with them (`U3-B6`). The slave's own idle blocks before it starts to loop back (it has the same scrambler seed and so sends
    /// the same idle sequence) equal the master's block of the same number; its echo starts at the first block that does not, and has to be a block the master sent.
    fn g2_loop_sym(&mut self, dir: usize, lane: usize, sym: Sym, t: u64) {
        self.loop_skp(dir, lane, sym, t);
        let g = &mut self.g2l[lane];
        if sym.k {
            g.acc[dir].clear();
            return;
        }
        g.acc[dir].push(sym.d);
        if g.acc[dir].len() < 16 {
            return;
        }
        let mut blk = [0u8; 16];
        blk.copy_from_slice(&g.acc[dir]);
        g.acc[dir].clear();
        if dir == self.lb_m {
            g.blocks.push(blk);
            return;
        }
        let limit = self.cfg.bert_channel_errors;
        let g = &mut self.g2l[lane];
        let i = g.echo;
        g.echo += 1;
        let msg = match g.pos {
            // Before the echo starts the slave sends its own blocks (idle blocks of Polling.Idle: a slave behind a PHY goes quiet for a moment before it retransmits, the Rust slave
            // sends idle blocks equal to the master's): the echo starts at the first block that is one the master sent. A slave that sends none of the master's blocks within
            // `ECHO_START_BLOCKS` data blocks does not retransmit (defined here; the first retransmitted block cannot be told from the slave's own idle block when it is altered, so it
            // counts as the alignment).
            None => {
                if g.blocks.get(i) == Some(&blk) {
                    // the slave's own idle block of the same number as the master's (both ports send the same scrambled idle sequence): not the echo yet
                    None
                } else if let Some(m) = g.blocks.iter().position(|b| *b == blk) {
                    g.pos = Some(m + 1);
                    g.compared += 1;
                    None
                } else {
                    g.pre += 1;
                    if g.pre > ECHO_START_BLOCKS {
                        g.mism += 1;
                        (g.mism > limit && !g.flagged).then(|| format!("{} blocks the slave sent are none of the blocks the master sent (the last: {blk:02x?})", g.pre))
                    } else {
                        None
                    }
                }
            }
            Some(p) => {
                g.compared += 1;
                let ok = g.blocks.get(p) == Some(&blk);
                g.pos = Some(p + 1);
                if ok {
                    None
                } else {
                    g.mism += 1;
                    (g.mism > limit && !g.flagged).then(|| format!("block {} sent back differs from the master's block {p}", g.compared))
                }
            }
        };
        if let Some(m) = msg {
            self.g2l[lane].flagged = true;
            self.flag(Rule::LoopBlocks, t, if self.cfg.x2 { format!("lane {lane}: {m}") } else { m });
        }
    }

    /// An LFPS burst of a link in Loopback: the Loopback LFPS exit handshake (80 us .. 2 ms, `U3-B5`). Returns whether it was one.
    fn lb_burst(&mut self, dir: usize, s: u64, len: u64) -> bool {
        if !self.lb_seen || !(self.bert[0].active || self.bert[1].active || self.g2l[0].active[0] || self.g2l[0].active[1]) {
            return false;
        }
        // the port that started the handshake may be back in Polling.LFPS while the other port's burst still goes on: its next burst is not part of the handshake
        if matches!(self.lb_exit, Some((d0, _)) if d0 == dir) {
            return false;
        }
        // the exit burst is not a Polling.LFPS burst: the repeat of the next Polling.LFPS burst is not measured against it
        self.d[dir].lfps_last_start = None;
        if len < self.k(us(80)) || len > self.k(ms(2)) {
            self.flag(Rule::LoopExit, s, format!("Loopback exit LFPS burst of {} ns", len * self.tick_ps() / 1000));
        }
        match self.lb_exit {
            None => self.lb_exit = Some((dir, s)),
            Some(_) => {
                // answered: the handshake is done, both ports go to Rx.Detect
                self.lb_exit = None;
                self.lb_seen = false;
                self.g2l = Default::default();
                self.bert = [BertDir::default(), BertDir::default()];
            }
        }
        true
    }

    /// What every Gen 2x2 lane tick does before the symbols reach the lane layer: the symbol counters, the end of an LFPS burst, the silence after LPMA, the SKP interval.
    fn sym22_common(&mut self, dir: usize, t: u64) {
        self.symbols[dir] += 1;
        self.poll_done[dir] = self.poll0[dir].take();
        if self.d[dir].lfps_start.is_some() {
            self.end_burst(dir, t);
        }
        if let Some(t0) = self.silent_after {
            if t > t0 + self.k(75) && self.ux.is_some() {
                self.flag(Rule::UxSilence, t, format!("symbol on the {} line after LPMA, before any LFPS exit", ["downstream", "upstream"][dir]));
                self.silent_after = None;
            }
        }
        self.d[dir].prev_code = true;
        if self.d[dir].phase == Ph::Quiet {
            self.d[dir].phase = Ph::Train;
        }
        if self.d[dir].phase != Ph::Tseq {
            self.d[dir].y += 1;
            if self.d[dir].y > self.cfg.skp_limit && !self.d[dir].y_flagged {
                self.d[dir].y_flagged = true;
                self.flag(Rule::SkpInterval, t, format!("{} lane ticks without a SKP ordered set", self.d[dir].y));
            }
        }
    }

    fn sym22_events(&mut self, dir: usize, t: u64) {
        while let Some(e) = self.d[dir].rx.pop_ev() {
            self.on_ev(dir, e);
        }
        self.lane_events(dir, t);
    }

    /// The lane layer's findings of direction `dir` as rules (`U3-W1..W5`; the parser's own "not idle" report is replaced by `U3-W3`, which names the lane).
    fn lane_events(&mut self, dir: usize, t: u64) {
        let evs: Vec<LaneEv> = if self.cfg.gen2 { std::mem::take(&mut self.d[dir].rx.lr2.lane_ev) } else { std::mem::take(&mut self.d[dir].rx.lr.lane_ev) };
        for e in evs {
            if let Some((r, m)) = crate::lanes::lane_violation(&e, self.tick_ps()) {
                self.flag(r, t, format!("{} port: {m}", ["downstream", "upstream"][dir]));
            }
        }
    }

    /// Convenience for synthetic tests: a whole LFPS burst `[t0, t1)` as events.
    pub fn feed_burst(&mut self, dir: usize, t0: u64, t1: u64) {
        self.feed(dir, t0, LineItem::Lfps);
        self.feed(dir, t1, LineItem::Idle);
    }

    fn leave_active(&mut self, dir: usize, t: u64) {
        let d = &mut self.d[dir];
        d.phase = Ph::Quiet;
        // the SKP count Y restarts with each stream (6.4.3.1, 6.4.3.3: Y is reset when the transmitter enters Polling.Active)
        d.y = 0;
        d.y_flagged = false;
        d.lone = 0;
        d.act0 = None;
        d.act_flagged = false;
        d.ack_q.clear();
        d.expect_dpp = None;
        d.lbad_t = None;
        d.reqs.clear();
        d.rd_free = true;
        d.rd2_free = [true; 2];
        let _ = t;
    }

    // ---------------- SuperSpeedPlus negotiation ----------------
    /// Close the SCD train of `dir` at a boundary (end-of-SCD burst or an interval that is not a logic value) and check it (U3-N1).
    fn eval_train(&mut self, dir: usize, s_ps: u64) {
        let train = std::mem::take(&mut self.neg[dir].train);
        if train.is_empty() {
            return;
        }
        let ok = train.len() % 4 == 0 && train.chunks(4).all(|c| c == SCD1 || c == SCD2);
        if !ok {
            let txt: String = train.iter().map(|&b| if b { '1' } else { '0' }).collect();
            self.flag_ps(Rule::ScdFormat, s_ps, format!("SCD train of {} logic values ({txt}) is not made of whole SCD1 / SCD2 units", train.len()));
        }
    }

    /// An LFPS burst in the Polling.LFPS phase of `dir`; returns whether the negotiation decoder consumed it (the Polling.LFPS burst / repeat limits do not apply to it).
    fn neg_burst(&mut self, dir: usize, s_ps: u64, len_ps: u64) -> bool {
        if let Some(e) = self.neg[dir].end_t.take() {
            if s_ps < e + END_SCD_MIN_PS {
                self.flag_ps(Rule::ScdEnd, s_ps, format!("LFPS {} ns after an end-of-SCD burst (at least 28 us of idle required)", (s_ps - e) / 1000));
            }
        }
        if self.neg[dir].lbpm {
            if self.neg[dir].prev_start.is_some_and(|p| s_ps - p > 100_000_000) {
                // a new Polling attempt: the LBPM phase is over
                self.neg[dir].lbpm = false;
                self.neg[dir].prev_start = None;
            } else {
                self.lbpm_burst(dir, s_ps, len_ps);
                return true;
            }
        }
        if len_ps > END_SCD_MIN_PS {
            // end-of-SCD: the interval up to this burst is the last logic value
            if let Some(p) = self.neg[dir].prev_start {
                if let Some(b) = bit_of_repeat_ps(s_ps - p) {
                    self.neg[dir].train.push(b);
                    self.scd_units(dir, s_ps);
                }
            }
            self.eval_train(dir, s_ps);
            self.neg[dir].end_t = Some(s_ps + len_ps);
            self.neg[dir].prev_start = None;
            return true;
        }
        if (1_950_000..=2_600_000).contains(&len_ps) {
            // an LBPM delimiter: the LBPM phase starts
            self.eval_train(dir, s_ps);
            self.neg[dir].lbpm = true;
            self.neg[dir].nbits = 0;
            self.neg[dir].lbpm_rx.reset();
            self.neg[dir].prev_start = None;
            self.lbpm_burst(dir, s_ps, len_ps);
            return true;
        }
        if (600_000..=1_400_000).contains(&len_ps) {
            if let Some(p) = self.neg[dir].prev_start {
                match bit_of_repeat_ps(s_ps - p) {
                    Some(b) => {
                        self.neg[dir].train.push(b);
                        self.scd_units(dir, s_ps);
                    }
                    None => self.eval_train(dir, s_ps),
                }
            }
            self.neg[dir].prev_start = Some(s_ps);
        }
        false
    }

    /// Count a completed SCD unit and check that the first SCD2 follows an SCD received from the partner (U3-N3).
    /// Whole SCD1 / SCD2 units seen so far in direction `dir` (0 host to device, 1 device to host).
    pub fn scd_count(&self, dir: usize) -> u32 {
        self.neg[dir].scd_units
    }

    fn scd_units(&mut self, dir: usize, t_ps: u64) {
        let n = self.neg[dir].train.len();
        if n % 4 != 0 {
            return;
        }
        if self.neg[dir].train[n - 4..] == SCD2 && !self.neg[dir].scd2_seen {
            self.neg[dir].scd2_seen = true;
            if self.neg[1 - dir].scd_units == 0 {
                self.flag_ps(Rule::ScdOrder, t_ps, "SCD2 sent before any SCD of the partner was received".into());
            }
        }
        self.neg[dir].scd_units += 1;
    }

    fn lbpm_burst(&mut self, dir: usize, s_ps: u64, len_ps: u64) {
        let kind = lb_of_burst_ps(len_ps);
        let (prev, pk) = (self.neg[dir].prev_start, self.neg[dir].prev_kind);
        match kind {
            None => {
                self.flag_ps(Rule::LbpmFormat, s_ps, format!("LBPS burst of {} ns", len_ps / 1000));
                self.neg[dir].lbpm_rx.reset();
                self.neg[dir].nbits = 0;
            }
            Some(k) => {
                if let Some(p) = prev {
                    let gap = s_ps - p;
                    if gap < 10_000_000 {
                        let ok = if pk == Some(Lb::Delim) { (4_000_000..=4_800_000).contains(&gap) } else { (2_000_000..=2_400_000).contains(&gap) };
                        if !ok {
                            self.flag_ps(Rule::LbpmFormat, s_ps, format!("LBPS burst {} ns after the previous one (tPWM 2.0..2.4 us, a delimiter 2 x tPWM)", gap / 1000));
                        }
                    } else {
                        self.neg[dir].lbpm_rx.reset();
                        self.neg[dir].nbits = 0;
                    }
                }
                if k == Lb::Delim {
                    let n = self.neg[dir].nbits;
                    if n != 0 && n != 8 {
                        self.flag_ps(Rule::LbpmFormat, s_ps, format!("an LBPM of {n} logic values"));
                    }
                    self.neg[dir].nbits = 0;
                } else {
                    self.neg[dir].nbits += 1;
                    if self.neg[dir].nbits > 8 {
                        self.flag_ps(Rule::LbpmFormat, s_ps, "an LBPM of more than eight logic values".into());
                        self.neg[dir].nbits = 0;
                    }
                }
                if let Some(b) = self.neg[dir].lbpm_rx.burst(len_ps) {
                    self.lbpm_msg(dir, s_ps, b);
                }
            }
        }
        self.neg[dir].prev_start = Some(s_ps);
        self.neg[dir].prev_kind = kind;
    }

    fn lbpm_msg(&mut self, dir: usize, t_ps: u64, b: u8) {
        match decode_lbpm(b) {
            Lbpm::Bad => self.flag_ps(Rule::LbpmFields, t_ps, format!("LBPM {b:02x} is not a defined PHY Capability / PHY Ready LBPM")),
            Lbpm::Cap { gen2, x2 } => {
                let n = &mut self.neg[dir];
                n.first_cap.get_or_insert((gen2, x2));
                n.last_cap = Some((gen2, x2));
            }
            Lbpm::Ready => {
                if !self.neg[dir].ready {
                    self.neg[dir].ready = true;
                    if let (Some(a), Some(b)) = (self.neg[0].first_cap, self.neg[1].first_cap) {
                        let want = startup_match(a, b);
                        if self.neg[dir].last_cap != Some(want) {
                            self.flag_ps(Rule::CapMatch, t_ps, format!("PHY Ready after announcing {:?}, the start-up match of {a:?} and {b:?} is {want:?}", self.neg[dir].last_cap));
                        }
                        if self.negotiated.is_none() {
                            self.negotiated = Some(want.0);
                            self.negotiated_x2 = want.1;
                        }
                    }
                }
            }
        }
    }

    /// Before the first symbol of the run after the negotiation: adopt the matched rate (auto mode).
    fn pre_symbol(&mut self, t_ps: u64) {
        if self.cfg.auto && !self.applied {
            self.applied = true;
            if let Some(g) = self.negotiated {
                self.set_gen2(g, t_ps);
                if self.negotiated_x2 {
                    self.set_x2(true, t_ps);
                }
            }
        }
    }

    /// The symbols of a direction come at the matched rate (U3-N7).
    fn sym_spacing(&mut self, dir: usize, t_ps: u64) {
        if !self.cfg.auto {
            return;
        }
        let want = if self.cfg.compliance { self.tick_ps() } else if self.negotiated == Some(true) { G2_TICK_PS } else { TICK_PS };
        if let Some(p) = self.neg[dir].sym_ps {
            let d = t_ps - p;
            if d != want && d < 4 * TICK_PS && !self.neg[dir].rate_flagged {
                self.neg[dir].rate_flagged = true;
                self.flag_ps(Rule::NegRate, t_ps, format!("symbols {d} ps apart, the negotiated rate is one per {want} ps"));
            }
        }
        self.neg[dir].sym_ps = Some(t_ps);
    }

    pub(crate) fn flag_ps(&mut self, r: Rule, t_ps: u64, msg: String) {
        self.v.push(Violation { rule: r, t: t_ps, msg });
    }

    // ---------------- LFPS ----------------
    fn begin_burst(&mut self, dir: usize, t: u64) {
        if self.cfg.hub_events {
            let tp = self.tick_ps();
            self.hub_ev.push(crate::hubchk::HubEv::Lfps { dir, t0: ps_of(t, tp), t1: ps_of(t, tp) });
        }
        if let (Some((k, lpma_ps)), true) = (self.pm2_burst(dir, ps_of(t, self.tick_ps())), self.ux.is_none()) {
            // the LPMA never came (lost): the ports are in Ux all the same (the requester after the LAU, the LAU sender at its PM_ENTRY_TIMER, 7.2.4.2.3)
            self.lpma_t = Some(lpma_ps / self.tick_ps());
            self.ux = Some(k);
            self.hub_ux(k, t);
            self.silent_after = None;
            for d in &mut self.d {
                d.done_silent = true;
                d.go = None;
                d.lau_t = None;
            }
        }
        self.poll_note(dir, t);
        if dir == 1 {
            if let Some(s0) = self.d[0].lfps_start {
                if t - s0 >= self.cfg.warm_class {
                    self.warm_echo = Some(t);
                    self.warm_echo_end = None;
                    return;
                }
            }
        }
        if self.ux.is_some() {
            self.silent_after = None;
            if self.exit_t10.is_none() {
                self.exit_t10 = Some((dir, t));
                self.pm2_exit_start(dir, ps_of(t, self.tick_ps()), self.ux == Some(UxK::U3));
            } else if let Some((d0, t10)) = self.exit_t10 {
                if d0 != dir {
                    let lim = if self.ux == Some(UxK::U3) { self.k(ms(10)) } else { self.k(ms(2)) };
                    if t - t10 > lim {
                        self.flag(Rule::ExitResponse, t, format!("LFPS answer {} ticks after the exit burst", t - t10));
                    }
                    self.exit_t10 = None;
                }
            }
        }
    }


    /// A Warm Reset returns both ports to Rx.Detect at Gen 1 (the MACs drop to the Gen 1 rate and negotiate again): an inferring checker believes Gen 1 again and forgets the
    /// negotiation, so the next SCD / LBPM exchange decides the rate afresh. Times of the Warm Reset in progress (the upstream echo may still be on) are converted to the new tick.
    fn follow_warm_reset(&mut self, t: u64) {
        if !self.cfg.auto {
            return;
        }
        let old = self.tick_ps();
        let keep = (self.warm, self.warm_echo, self.warm_echo_end, [self.d[0].lfps_start, self.d[1].lfps_start]);
        self.negotiated = None;
        self.negotiated_x2 = false;
        self.applied = false;
        // the semantic state of the negotiation starts afresh; the LBPM framing (the delimiter that opens a message stream, the bits so far) is kept, so that a reset in the middle of a
        // partner's LBPM stream (it fell back before the other port did) does not make the bursts that follow look like Polling.LFPS
        for n in &mut self.neg {
            n.train.clear();
            n.end_t = None;
            n.scd_units = 0;
            n.scd2_seen = false;
            n.first_cap = None;
            n.last_cap = None;
            n.ready = false;
            n.sym_ps = None;
            n.rate_flagged = false;
        }
        if self.cfg.gen2 || self.cfg.x2 {
            self.set_gen2(false, t * old);
            self.set_x2(false, t * old);
            let new = self.tick_ps();
            let cv = |v: u64| v * old / new;
            self.warm = keep.0.map(|(a, b)| (cv(a), b.map(cv)));
            self.warm_echo = keep.1.map(cv);
            self.warm_echo_end = keep.2.map(cv);
            for dir in 0..2 {
                self.d[dir].lfps_start = keep.3[dir].map(cv);
            }
        }
    }

    /// `U3-T5`: Polling.LFPS bursts of one direction that go on past 1.5 x tPollingLFPSTimeout. Bursts at most 64 us apart belong to one attempt (the end-of-SCD idle is 30 us); a longer
    /// break, a symbol, Compliance Mode or a low power state ends it.
    fn poll_note(&mut self, dir: usize, t: u64) {
        if self.comp.entered || self.ux.is_some() {
            self.poll0[dir] = None;
            self.poll_last[dir] = None;
            return;
        }
        // the attempt times are kept in picoseconds: the line rate (and with it the tick) can change under an inferring checker
        let tp = self.tick_ps();
        let now = t * tp;
        if self.poll_last[dir].is_some_and(|l| now > l + self.k(us(64)) * tp) {
            self.poll0[dir] = None;
            self.poll_flagged[dir] = false;
        }
        self.poll_last[dir] = Some(now);
        let t0 = *self.poll0[dir].get_or_insert(now);
        let lim = (self.cfg.poll_timeout * 3 / 2 + self.k(us(20))) * tp;
        if !self.poll_flagged[dir] && now.saturating_sub(t0) > lim {
            self.poll_flagged[dir] = true;
            self.flag(Rule::PollTimeout, t, format!("Polling.LFPS of the {} port still going on {} us after its start (limit 1.5 x tPollingLFPSTimeout)", ["downstream", "upstream"][dir], (now - t0) / 1_000_000));
        }
    }

    /// Compliance Mode: a code group of the upstream port. The pattern is `pings mod 9`; for a short time after a Ping.LFPS the previous pattern may still be on the line.
    fn comp_code(&mut self, t: u64, g: u16, lane: usize) {
        if !self.comp.entered {
            self.comp.entered = true;
            self.comp.rd_free = [true; 2];
            self.comp.pings = 0;
            self.comp.cp9.restart();
            self.comp.cp9_1.restart();
            let tp = self.tick_ps();
            let ok = self.poll_done[1].is_some_and(|t0| (t + self.k(us(2))) * tp >= t0 + self.cfg.poll_timeout * tp);
            if !ok {
                self.flag(Rule::CompEntry, t, "compliance patterns before the 360 ms Polling.LFPS timer expired (or without a Polling.LFPS attempt)".into());
            }
        }
        let dec = if g == comp::GROUP_ONES || g == comp::GROUP_ZEROS {
            self.comp.rd_free[lane] = true;
            None
        } else {
            let (mut dec, mut rd) = decode(g, self.comp.rd[lane]);
            if self.comp.rd_free[lane] && !matches!(dec, Dec::Ok { .. }) {
                let other = if self.comp.rd[lane] == Rd::Minus { Rd::Plus } else { Rd::Minus };
                let (d2, r2) = decode(g, other);
                if matches!(d2, Dec::Ok { .. }) {
                    dec = d2;
                    rd = r2;
                }
            }
            self.comp.rd_free[lane] = false;
            self.comp.rd[lane] = rd;
            match dec {
                Dec::Ok { d, k } => Some((d, k)),
                _ => None,
            }
        };
        let n = self.comp_n();
        let idx = (self.comp.pings % n as u32) as usize;
        let prev = (idx + n - 1) % n;
        let grace = t <= self.comp.ping_end + self.k(us(1));
        let mask = comp::classify(g, dec);
        let mut cur_ok = mask & (1 << idx) != 0;
        if cur_ok && idx == 0 {
            if !self.comp.cp0_locked[lane] {
                self.comp.cp0[lane].restart(if lane == 0 { 0xffff } else { 0x8000 });
                self.comp.cp0_locked[lane] = true;
            }
            cur_ok = dec.is_some_and(|(d, _)| d == self.comp.cp0[lane].next_sym());
        }
        if cur_ok {
            self.comp.seen |= 1 << idx;
            if idx == 7 || idx == 8 {
                let ones = g == comp::GROUP_ONES;
                match self.comp.run[lane] {
                    Some((o, n, first)) if o == ones => self.comp.run[lane] = Some((o, n + 1, first)),
                    Some((_, n, first)) => {
                        if !first && !(5..=25).contains(&n) {
                            self.comp_flag(Rule::CompPattern, t, format!("a run of {} ones / zeros groups ({} bits; 50..250 bits allowed)", n, n * 10));
                        }
                        self.comp.run[lane] = Some((ones, 1, false));
                    }
                    None => self.comp.run[lane] = Some((ones, 1, true)),
                }
            }
        } else if grace && mask & (1 << prev) != 0 {
            // the previous pattern's symbols still on the line right after the Ping.LFPS
        } else if mask & (1 << idx) != 0 || mask == 0 {
            self.comp_flag(Rule::CompPattern, t, format!("symbol {:?} is not part of compliance pattern CP{idx}", dec));
        } else {
            self.comp_flag(Rule::CompSequence, t, format!("symbols of another compliance pattern (mask {mask:03x}) while CP{idx} is due after {} Ping.LFPS", self.comp.pings));
        }
    }

    /// Number of patterns in the compliance sequence of the port under test (CP0..`comp_max`).
    fn comp_n(&self) -> usize {
        self.cfg.comp_max as usize + 1
    }

    /// Compliance Mode at 10 GT/s: one symbol of the upstream port. Only CP9 is 128b/132b encoded (SYNC ordered set, then scrambled 00h, Table 6-15); its symbols must be exactly the
    /// pattern's (U3-Q1: a SKP ordered set, a data symbol of another value, a SYNC out of place), and a 128b/132b symbol while another pattern is due is U3-Q2.
    fn comp_sym2(&mut self, t: u64, sym: Sym) {
        self.comp_sym2_lane(t, sym, 0);
    }

    /// Gen 2x2 Compliance Mode (6.13.9): every lane sends the same pattern, CP9 with the lane's own scrambler seed (6.13.5), the unencoded patterns the same number on every lane (a `PatBits22` item carries each lane's own pattern
    /// number and bits, so a defect of one lane is its own); a Ping.LFPS on the Configuration Lane advances all lanes.
    fn comp_sym22(&mut self, t: u64, a: Sym, b: Sym) {
        self.comp_sym2_lane(t, a, 0);
        self.comp_sym2_lane(t, b, 1);
    }

    /// Start (or continue) Compliance Mode at a Gen 2 line, the first patterns having been judged on the Gen 1 line before: `pings` Ping.LFPS were received.
    pub fn comp_attach(&mut self, pings: u32) {
        self.comp.entered = true;
        self.comp.pings = pings;
        self.comp.cp9.restart();
        self.comp.cp9_1.restart();
    }

    fn comp_sym2_lane(&mut self, t: u64, sym: Sym, lane: usize) {
        let n = self.comp_n();
        let idx = (self.comp.pings % n as u32) as usize;
        let prev = (idx + n - 1) % n;
        let grace = t <= self.comp.ping_end + self.k(us(1));
        if idx != 9 {
            if grace && prev == 9 {
                return;
            }
            self.comp_flag(Rule::CompSequence, t, format!("a 128b/132b symbol (compliance pattern CP9) while CP{idx} is due after {} Ping.LFPS", self.comp.pings));
            return;
        }
        let g = if lane == 0 { &mut self.comp.cp9 } else { &mut self.comp.cp9_1 };
        let pos = g.pos();
        let (d, k) = g.next_sym();
        if sym.d != d || sym.k != k {
            self.comp_flag(Rule::CompPattern, t, format!("lane {lane}: CP9 symbol {pos} is {:02x}h ({}), the pattern has {d:02x}h ({})", sym.d, if sym.k { "control" } else { "data" }, if k { "control" } else { "data" }));
        } else {
            self.comp.seen |= 1 << 9;
        }
    }

    /// Compliance Mode at 10 GT/s: one symbol time of an unencoded pattern CP10..CP16.
    fn comp_pat(&mut self, t: u64, pat: u8, lane: usize) {
        let n = self.comp_n();
        let idx = (self.comp.pings % n as u32) as usize;
        let prev = (idx + n - 1) % n;
        let grace = t <= self.comp.ping_end + self.k(us(1));
        if usize::from(pat) == idx {
            self.comp.seen |= 1 << pat;
        } else if grace && usize::from(pat) == prev {
            // the previous pattern's symbols still on the line right after the Ping.LFPS
        } else {
            self.comp_flag(Rule::CompSequence, t, format!("lane {lane}: compliance pattern CP{pat} while CP{idx} is due after {} Ping.LFPS", self.comp.pings));
        }
    }

    /// The content of an unencoded pattern (CP10..CP16): every bit is `comp::cp_bit` of the pattern at its position; a pattern starts at bit 0 when its number changes or the
    /// stream is not contiguous.
    fn comp_bits(&mut self, t: u64, n: u8, bits: u16, len: u8, lane: usize) {
        let mut pos = match self.comp.bits[lane] {
            Some((m, p, last)) if m == n && last + 1 == t => p,
            _ => 0,
        };
        for j in 0..len {
            if ((bits >> j) & 1 == 1) != comp::cp_bit(n, pos + u64::from(j)) {
                self.comp_flag(Rule::CompPattern, t, format!("lane {lane}: CP{n}: bit {} of the pattern is {}, the pattern has {}", pos + u64::from(j), (bits >> j) & 1, u8::from(comp::cp_bit(n, pos + u64::from(j)))));
                break;
            }
        }
        pos += u64::from(len);
        self.comp.bits[lane] = Some((n, pos, t));
    }

    fn comp_flag(&mut self, r: Rule, t: u64, msg: String) {
        let i = usize::from(r == Rule::CompSequence);
        if self.comp.flagged[i] != Some(self.comp.pings) {
            self.comp.flagged[i] = Some(self.comp.pings);
            self.flag(r, t, msg);
        }
    }

    /// Compliance Mode: an LFPS burst. The downstream port's short bursts are Ping.LFPS (40..200 ns, 6.9.1) and advance the pattern; the upstream port's bursts belong to CP4 (and to
    /// the Polling.LFPS before the entry, which the normal path checks). Returns whether the burst was consumed.
    fn comp_burst(&mut self, dir: usize, s: u64, len: u64) -> bool {
        if dir == 0 {
            if self.comp.entered && (self.k(20)..=self.k(100)).contains(&len) {
                self.comp.pings += 1;
                self.comp.ping_end = s + len;
                self.comp.cp0_locked = [false; 2];
                self.comp.cp9.restart();
                self.comp.cp9_1.restart();
                self.comp.run = [None; 2];
                return true;
            }
            return self.comp.entered;
        }
        if !self.comp.entered {
            return false;
        }
        // after electrical idle / LFPS the transmitter's running disparity starts afresh
        self.comp.rd_free = [true; 2];
        let n = self.comp_n();
        let idx = (self.comp.pings % n as u32) as usize;
        let prev = (idx + n - 1) % n;
        if idx == 4 {
            self.comp.seen |= 1 << 4;
        } else if !(s <= self.comp.ping_end + self.k(us(1)) && prev == 4) {
            self.comp_flag(Rule::CompSequence, s, format!("LFPS burst (compliance pattern CP4) while CP{idx} is due after {} Ping.LFPS", self.comp.pings));
        }
        true
    }

    /// Number of different compliance patterns seen so far (CP0..CP16).
    pub fn comp_patterns(&self) -> u32 {
        self.comp.seen.count_ones()
    }

    fn end_burst(&mut self, dir: usize, t: u64) {
        let Some(mut s) = self.d[dir].lfps_start.take() else { return };
        let mut t = t;
        if self.cfg.auto && (self.cfg.gen2 || self.cfg.x2) && self.ux.is_none() && self.warm.is_none() && self.warm_echo.is_none() && !self.d[1 - dir].prev_code && t - s < self.cfg.warm_class {
            // A short LFPS burst at 10 GT/s outside a low power state and a Warm Reset is Polling.LFPS of a new attempt: a Polling timeout (7.5.4, Table 7-12) sent both ports
            // through Rx.Detect, and a PHY in Rx.Detect is back at 5 GT/s (PIPE: Rate = 0 in P2). Like after a Warm Reset the checker believes Gen 1 again and the next
            // negotiation decides the rate. The burst is measured in the tick of the rate it was sent at, so the conversion happens before its length is judged.
            let old = self.tick_ps();
            self.follow_warm_reset(t);
            let new = self.tick_ps();
            s = s * old / new;
            t = t * old / new;
        }
        let len = t - s;
        if self.cfg.compliance && self.comp_burst(dir, s, len) {
            return;
        }
        if dir == 0 && len >= self.cfg.warm_class {
            // Warm Reset (6.9.3): the length is tReset; the upstream port answers by asserting LFPS itself 18..50 ms after the start
            let (lo, hi) = self.cfg.treset;
            if len < lo || len > hi {
                self.flag(Rule::WarmResetLfps, s, format!("Warm Reset LFPS of {} us", len * self.tick_ps() / 1_000_000));
            }
            self.warm = Some((s, Some(t)));
            if self.cfg.hub_events {
                let tp = self.tick_ps();
                self.hub_ev.push(crate::hubchk::HubEv::Link { t: ps_of(s, tp), kind: crate::hubchk::LinkKind::WarmReset });
            }
            // a Warm Reset takes the link out of any low power state (the upstream port proceeds with the exit handshake and then detects the reset, 6.9.2 note, 6.9.3)
            self.ux = None;
            self.pm2.u0(true);
            self.lpma_t = None;
            let (dmin, dmax) = self.cfg.treset_delay;
            match self.warm_echo {
                None => self.flag(Rule::WarmResetDetect, t, "the upstream port did not declare the detection of the Warm Reset".into()),
                Some(e) => {
                    if e < s + dmin || e > s + dmax {
                        self.flag(Rule::WarmResetDetect, e, format!("the upstream port declared the Warm Reset {} us after its start (18..50 ms allowed)", (e.saturating_sub(s)) * self.tick_ps() / 1_000_000));
                    }
                    if let Some(te) = self.warm_echo_end.take() {
                        // the upstream port stopped asserting before the downstream LFPS ended
                        if te + self.cfg.treset_end_slack < t {
                            self.flag(Rule::WarmResetDetect, te, "the upstream port stopped asserting the Warm Reset before the downstream LFPS ended".into());
                        }
                        self.warm_echo = None;
                    }
                }
            }
            self.exit_t10 = None;
            self.silent_after = None;
            self.follow_warm_reset(t);
            return;
        }
        if dir == 1 && self.warm_echo == Some(s) {
            // the upstream burst that answers a Warm Reset
            if self.d[0].lfps_start.is_some() {
                self.warm_echo_end = Some(t);
            } else {
                if let Some((_, Some(we))) = self.warm {
                    if t > we + self.cfg.treset_end_slack {
                        self.flag(Rule::WarmResetDetect, t, "the upstream port's Warm Reset LFPS ends after the downstream LFPS".into());
                    }
                }
                self.warm_echo = None;
                self.warm = None;
            }
            return;
        }
        if self.lb_burst(dir, s, len) {
            return;
        }
        match self.ux {
            None => {
                // Polling.LFPS (Table 6-30): 0.6..1.4 us bursts, repeat 6..14 us
                let tp = self.tick_ps();
                if self.neg_burst(dir, s * tp, len * tp) {
                    return;
                }
                if !(self.k(300)..=self.k(700)).contains(&len) {
                    self.flag(Rule::LfpsPolling, s, format!("Polling.LFPS burst of {} ns (direction {dir})", len * 2));
                }
                if let Some(p) = self.d[dir].lfps_last_start {
                    let rep = s - p;
                    if rep <= self.k(us(20)) && !(self.k(us(6))..=self.k(us(14))).contains(&rep) {
                        self.flag(Rule::LfpsPolling, s, format!("Polling.LFPS repeat {} ns", rep * 2));
                    }
                }
                self.d[dir].lfps_last_start = Some(s);
            }
            Some(ux) => {
                if ux == UxK::U1 && dir == 1 && len < self.k(150) {
                    // Ping.LFPS: 40..200 ns, repeat 160..240 ms
                    if !(self.k(20)..=self.k(100)).contains(&len) {
                        self.flag(Rule::LfpsPing, s, format!("Ping.LFPS burst of {} ns", len * 2));
                    }
                    if let Some(p) = self.d[dir].ping_last_start {
                        let rep = s - p;
                        if !(self.k(ms(160))..=self.k(ms(240))).contains(&rep) {
                            self.flag(Rule::LfpsPing, s, format!("Ping.LFPS repeat {} us", rep / 500));
                        }
                    }
                    self.d[dir].ping_last_start = Some(s);
                    if self.exit_t10 == Some((dir, s)) {
                        self.exit_t10 = None;
                    }
                } else {
                    let (min, max) = match ux {
                        UxK::U1 => (self.k(450), self.k(ms(2))),
                        UxK::U2 => (self.k(us(80)), self.k(ms(2))),
                        UxK::U3 => (self.k(us(80)), self.k(ms(10))),
                    };
                    if len < min || len > max {
                        self.flag(Rule::LfpsExit, s, format!("{ux:?} exit LFPS burst of {} ns", len * self.tick_ps() / 1000));
                    }
                    if ux == UxK::U1 && !self.d[dir].lfps_resp {
                        if let Some(l) = self.lpma_t {
                            if s < l + self.k(us(3)) {
                                self.flag(Rule::U1MinResidency, s, format!("U1 exit LFPS {} ns after the LPMA", (s - l) * self.tick_ps() / 1000));
                            }
                        }
                    }
                }
            }
        }
    }

    // ---------------- events ----------------
    fn on_ev(&mut self, dir: usize, e: Ev) {
        let Ev { t0, t1, ev } = e;
        let unit = match &ev {
            RxEv::Ts { .. } => Some(Unit::Ts),
            RxEv::Hp(b) => Some(match b.p.dw[0] & 0x1f {
                TYPE_LMP => Unit::Lmp,
                TYPE_TP => Unit::Tp,
                TYPE_ITP => Unit::Itp,
                TYPE_DP => Unit::Dph,
                _ => Unit::Other,
            }),
            RxEv::Dpp { .. } => Some(Unit::Dpp),
            RxEv::Lc { .. } => Some(Unit::Lc),
            RxEv::Idle => Some(Unit::Idle),
            RxEv::Tseq { .. } | RxEv::Sync { .. } | RxEv::Sds { .. } => Some(Unit::Other),
            _ => None,
        };
        let prev = self.d[dir].unit;
        if !matches!(ev, RxEv::Skp) && self.d[dir].skp_group > 0 {
            self.end_skp_group(dir, t0);
        }
        if let Some(u) = unit {
            self.d[dir].unit = u;
        }
        if self.d[dir].resend_dph && !matches!(ev, RxEv::Dpp { .. } | RxEv::Err(_)) {
            self.d[dir].resend_dph = false;
        }
        if self.d[dir].expect_dpp.is_some() && !matches!(ev, RxEv::Dpp { .. } | RxEv::Err(_)) {
            self.d[dir].expect_dpp.take();
            self.flag(Rule::DppFollowsDph, t0, "data packet header without its payload".into());
        }
        match ev {
            RxEv::Sync { ok } => {
                self.d[dir].ts_since_sync = 0;
                self.d[dir].tseq_since_sync = 0;
                if !ok {
                    self.flag(Rule::TsSymbols, t0, "malformed SYNC ordered set".into());
                }
                self.after_ctl(dir, t0);
            }
            RxEv::Sds { ok } => {
                if !ok {
                    self.flag(Rule::TsSymbols, t0, "malformed SDS ordered set".into());
                }
                if self.d[dir].phase == Ph::Active && self.d[dir].saw_sds {
                    self.flag(Rule::SdsOrder, t0, "SDS ordered set in a running data stream".into());
                }
                self.d[dir].saw_sds = true;
                self.d[dir].after_sds = true;
                if self.lb_seen && self.cfg.gen2 {
                    self.g2l[0].active[dir] = true;
                    self.g2l[1].active[dir] = true;
                }
            }
            RxEv::Ts { two, linkfn, ok, dc } => {
                if !two && !self.bh_pend.is_empty() {
                    self.bh_ts1(dir, t0);
                }
                if self.cfg.gen2 {
                    let d = &mut self.d[dir];
                    d.ts_since_sync += 1;
                    if d.ts_since_sync > 32 {
                        d.ts_since_sync = 0;
                        self.flag(Rule::SyncInterval, t0, "more than 32 TS1/TS2 ordered sets without SYNC".into());
                    }
                    self.after_ctl(dir, t0);
                }
                if two && linkfn & 0b101 == 0b100 {
                    self.lb_seen = true;
                    self.lb_m = dir;
                }
                if two && self.cfg.gen2 {
                    // the Disable Scrambling bit of either port's TS2 decides the data scrambling after the next SDS (7.5.4.10.1)
                    self.pm2.scr_bit[dir] = linkfn & 8 != 0;
                    let off = self.pm2.scr_bit[0] || self.pm2.scr_bit[1];
                    self.d[0].rx.want_scr_off(off);
                    self.d[1].rx.want_scr_off(off);
                } else if two {
                    // Gen 1: the idle symbols after the TS2 are plain 00h when either port's TS2 has the Disable Scrambling bit (7.5.4.10.1; training sets are not scrambled, so the
                    // receive mode follows the bits at once)
                    self.pm2.scr_bit[dir] = linkfn & 8 != 0;
                    let off = self.pm2.scr_bit[0] || self.pm2.scr_bit[1];
                    if off != self.pm2.scr_off1 {
                        // only a change of the bits moves the receivers: one that has followed a transmitter in the other mode (and reported it once) is not moved back by the next TS2
                        self.pm2.scr_off1 = off;
                        self.d[0].rx.set_scr_off1(off);
                        self.d[1].rx.set_scr_off1(off);
                    }
                }
                self.on_training(dir, t0);
                if self.cfg.gen2 && self.cfg.rev.has(Ecn::TsxNoCheck) {
                    // U3-T7: TS1 ordered sets with odd symbols 14 / 15 are valid ones; the port that receives them goes on to TS2
                    if two {
                        self.tsx[1 - dir] = Tsx::default();
                    } else if ok && self.d[1 - dir].act0.is_some() {
                        let t = &mut self.tsx[dir];
                        t.run += 1;
                        t.odd |= !dc;
                        if t.run > 8 + 16 && t.odd && !t.flagged {
                            t.flagged = true;
                            let n = t.run;
                            self.flag(Rule::TsxIgnore, t0, format!("the {} port received {n} consecutive TS1 ordered sets (some with odd symbols 14 / 15) and still sends TS1", ["upstream", "downstream"][dir]));
                        }
                    }
                }
                // U3-T6: the TS1 train of one attempt (Polling.Active, Recovery.Active) ends with the first TS2 within 1.5 x the 12 ms timer
                let tp = self.tick_ps();
                if two {
                    self.d[dir].act0 = None;
                    self.d[dir].act_flagged = false;
                } else {
                    let now = t0 * tp;
                    let a0 = *self.d[dir].act0.get_or_insert(now);
                    // Table 7-12: tPollingActiveTimeout is 12 ms (x1) and 24 ms (x2); the checker applies the Polling value to Recovery.Active too (an upper bound)
                    // `act_timeout` counts the ticks of the line rate (2000 ps at Gen 1 whatever the width, 825 ps at Gen 2)
                    let unit_ps = if self.cfg.gen2 { G2_TICK_PS } else { TICK_PS };
                    let lim = (self.cfg.act_timeout * self.pm_factor() * 3 / 2) * unit_ps + 20_000_000;
                    if !self.d[dir].act_flagged && now - a0 > lim {
                        self.d[dir].act_flagged = true;
                        self.flag(Rule::ActiveTimeout, t0, format!("TS1 ordered sets of the {} port for {} us without a TS2 (limit 1.5 x tPollingActiveTimeout)", ["downstream", "upstream"][dir], (now - a0) / 1_000_000));
                    }
                }
                if !ok || linkfn & 0b1100_0010 != 0 || (linkfn & 1 == 1 && linkfn & 4 == 4) {
                    self.flag(Rule::TsFormat, t0, format!("malformed {} (link function {linkfn:02x})", if two { "TS2" } else { "TS1" }));
                }
                if two && linkfn & 1 == 1 {
                    if self.cfg.hub_events && self.d[dir].reset_run == 0 {
                        let tp = self.tick_ps();
                        self.hub_ev.push(crate::hubchk::HubEv::Link { t: ps_of(t0, tp), kind: crate::hubchk::LinkKind::HotReset });
                    }
                    self.d[dir].hot_seen = true;
                    self.d[dir].reset_run += 1;
                } else if two && self.d[dir].reset_run > 0 {
                    let n = self.d[dir].reset_run;
                    self.d[dir].reset_run = 0;
                    if n < 16 {
                        self.flag(Rule::HotResetEntry, t0, format!("{n} TS2 ordered sets with the Reset bit before it was de-asserted"));
                    }
                }
            }
            RxEv::Tseq { ok } => {
                let g2 = self.cfg.gen2;
                let d = &mut self.d[dir];
                if d.phase != Ph::Tseq {
                    d.phase = Ph::Tseq;
                    d.tseq_n = 0;
                    d.tseq_seen = true;
                    d.tseq_since_skp = 128;
                    d.skp_due = 0;
                }
                d.tseq_n += 1;
                d.tseq_since_skp += 1;
                d.skp_due += 1;
                if g2 && d.skp_due > 128 && !self.cfg.rev.has(Ecn::Gen2SkpRxEq) {
                    // R1.0 (6.8.1): "A port shall transmit a SKP OS once every 128 TSEQ OS"; a SYNC OS delays the SKP OS but is no TSEQ OS, so the count is exact
                    d.skp_due = 0;
                    self.flag(Rule::SkpRxEq, t0, "no SKP ordered set within 128 TSEQ ordered sets (R1.0: once every 128)".into());
                }
                let d = &mut self.d[dir];
                if g2 {
                    d.tseq_since_sync += 1;
                    if d.tseq_since_sync > 16384 {
                        d.tseq_since_sync = 0;
                        self.flag(Rule::SyncInterval, t0, "more than 16384 TSEQ ordered sets without SYNC".into());
                    }
                    self.after_ctl(dir, t0);
                }
                if !ok {
                    self.flag(Rule::TseqFormat, t0, "malformed TSEQ ordered set".into());
                }
            }
            RxEv::Skp => {
                if !self.cfg.gen2 && self.d[dir].phase == Ph::Active {
                    if self.d[dir].skp_group == 0 && !self.cfg.rev.has(Ecn::Skp1x2Placement) && matches!(prev, Unit::Itp | Unit::Lc) {
                        // 6.4.3.1 as printed (R1.0, R1.1): after a TS1, TS2, LMP, TP, data packet payload or logical idle; the ECN adds the other header packets and the link commands
                        self.flag(Rule::SkpPlacement, t0, format!("SKP ordered set directly after {}", if prev == Unit::Itp { "an ITP" } else { "a link command" }));
                    }
                    self.d[dir].skp_group += 1;
                }
                let d = &mut self.d[dir];
                d.y = 0;
                d.y_flagged = false;
                if self.cfg.gen2 {
                    // ECN "Gen 2 SKP OS Insertion in Polling.RxEQ": a SKP ordered set no more often than once every 128 TSEQ ordered sets
                    if d.phase == Ph::Tseq {
                        // R1.0: exactly every 128, counted from the start of the phase; from the ECN on, no more often than every 128 (the first one may come at any time)
                        let n = if self.cfg.rev.has(Ecn::Gen2SkpRxEq) { d.tseq_since_skp } else { d.skp_due };
                        d.tseq_since_skp = 0;
                        d.skp_due = 0;
                        if n < 128 {
                            self.flag(Rule::SkpRxEq, t0, format!("SKP ordered set {n} TSEQ ordered sets after the previous one"));
                        }
                    }
                    self.after_ctl(dir, t0);
                } else if d.phase == Ph::Tseq {
                    self.flag(Rule::TseqSkp, t0, "SKP ordered set during TSEQ".into());
                }
            }
            RxEv::Idle => {
                self.d[dir].after_sds = false;
                if self.d[dir].phase != Ph::Active {
                    self.enter_active(dir, t0);
                }
                if self.lb_seen && self.cfg.x2 && !self.cfg.gen2 {
                    // Gen 1x2 Loopback.Active (7.5.11.2: per lane, no BERT): from the idle that follows the TS2s on, the symbols are test data, not packets
                    self.g2l[0].active[dir] = true;
                    self.g2l[1].active[dir] = true;
                }
            }
            RxEv::Hp(b) => {
                self.d[dir].after_sds = false;
                if self.d[dir].phase != Ph::Active {
                    self.enter_active(dir, t0);
                }
                self.on_hp(dir, t0, t1, *b);
            }
            RxEv::Lc { w0, w1 } => {
                self.d[dir].after_sds = false;
                if self.d[dir].phase != Ph::Active {
                    self.enter_active(dir, t0);
                }
                self.on_lc(dir, t0, t1, w0, w1);
            }
            RxEv::Dpp { data, crc_ok, abort, short } => self.on_dpp(dir, t0, t1, data, crc_ok, abort, short),
            RxEv::Err(er) => match er {
                RxErr::Framing => self.flag(Rule::FramingSet, t0, "malformed framing ordered set".into()),
                RxErr::PacketK => self.flag(Rule::HeaderLength, t0, "K symbol inside a packet body".into()),
                RxErr::Data if self.cfg.x2 => {} // reported with its lane as U3-W3 by the lane layer
                RxErr::Data => {
                    self.flag(Rule::IdleScramble, t0, "data symbol that is not scrambled idle outside a packet".into());
                }
                RxErr::ScrMode => self.flag(Rule::ScramblingMode, t0, "the idle symbols after the TS2 / SDS are in the other scrambling mode than the Disable Scrambling bits of the TS2 ordered sets say".into()),
                RxErr::SkpSingle | RxErr::SkpInPacket => self.flag(Rule::SkpInPacket, t0, format!("{er:?}")),
                RxErr::SkpMalformed => self.flag(Rule::SkpBlock, t0, "SKP ordered set is not 4N SKP symbols, SKPEND and the LFSR seed".into()),
                RxErr::BlockAlign => self.flag(Rule::BlockAlign, t0, "ordered set inside a data block / data symbol inside a control block".into()),
                RxErr::Babble => self.flag(Rule::DataLength, t0, "data packet payload longer than the maximum".into()),
                RxErr::UnknownK | RxErr::FramingTolerated => {}
            },
        }
    }

    /// A control block (ordered set) other than SDS right after an SDS: the block after an SDS is a data block (6.4.1.2.2).
    fn after_ctl(&mut self, dir: usize, t0: u64) {
        if self.d[dir].after_sds {
            self.d[dir].after_sds = false;
            self.flag(Rule::SdsOrder, t0, "ordered set directly after an SDS ordered set".into());
        }
    }

    fn on_training(&mut self, dir: usize, t0: u64) {
        self.d[dir].saw_sds = false;
        let want = self.cfg.tseq_sets;
        let d = &mut self.d[dir];
        if d.phase == Ph::Tseq {
            let n = d.tseq_n;
            d.phase = Ph::Train;
            d.y = 0;
            self.attempts[dir] += 1;
            if n != want {
                self.flag(Rule::TseqCount, t0, format!("{n} TSEQ ordered sets before the first TS1, want {want}"));
            }
        } else {
            d.phase = Ph::Train;
        }
    }

    fn enter_active(&mut self, dir: usize, t: u64) {
        let other_active = self.d[1 - dir].phase == Ph::Active;
        self.d[dir].phase = Ph::Active;
        if other_active {
            return;
        }
        self.u0_entries += 1;
        if self.cfg.hub_events {
            let tp = self.tick_ps();
            self.hub_ev.push(crate::hubchk::HubEv::Link { t: ps_of(t, tp), kind: crate::hubchk::LinkKind::U0 });
        }
        let fresh = self.d[0].tseq_seen || self.d[1].tseq_seen || self.d[0].hot_seen || self.d[1].hot_seen;
        if self.d[0].hot_seen || self.d[1].hot_seen {
            self.post_reset = true;
            self.allowed_addr = vec![0];
        }
        self.ux = None;
        self.silent_after = None;
        self.exit_t10 = None;
        self.pm2.u0(fresh);
        for i in 0..2 {
            let d = &mut self.d[i];
            d.adv_sent = false;
            d.consumed = [false; 16];
            d.credits = [0; 2];
            d.cred_next = [0; 2];
            d.last_good = None;
            d.lbad_t = None;
            d.ack_q.clear();
            d.last_act = t;
            d.u0_t = t;
            d.last_itp = None;
            d.itp_flagged = false;
            d.go = None;
            d.lau_t = None;
            d.done_silent = false;
            d.reqs.clear();
            d.y = 0;
            if fresh {
                self.func_wake_en = false;
                self.cfg_get = None;
                self.ux_en = [false; 2];
                self.sp = [Sps::Disabled; 16];
                self.so = [Spo::Disabled; 16];
                self.so_q = Default::default();
                self.iso_open = [None; 16];
                self.iso_ack = [None; 16];
                self.iso_pinged = [false; 16];
                self.ping_pend.clear();
                d.seen_ok = [false; 16];
                d.next_seq = 0;
                d.unacked.clear();
                d.entry_t = t;
                // 8.4.6: the Port Capability LMP is sent when a port enters U0 from Polling; a U0 entry after a Hot Reset needs none (the 20 ms of U3-X2 are not armed)
                d.portcap = d.hot_seen && !d.tseq_seen;
                d.portcap_flagged = false;
                d.out_next = [None; 16];
                d.in_expect = [None; 16];
                d.in_left = [0; 16];
                d.tseq_seen = false;
                d.hot_seen = false;
            }
        }
        self.d[dir].phase = Ph::Active;
    }

    // ---------------- header packets ----------------
    fn on_hp(&mut self, dir: usize, t0: u64, t1: u64, b: HpBody) {
        let o = 1 - dir;
        let p = b.p;
        if self.cfg.hub_events {
            let tp = self.tick_ps();
            self.hub_ev.push(crate::hubchk::HubEv::Hp { dir, t0: ps_of(t0, tp), t1: ps_of(t1, tp), dw: p.dw, df: p.lcw.df, dl: p.lcw.dl, depth: p.lcw.hub });
        }
        self.hp[dir] += 1;
        self.d[dir].last_act = t1;
        if !p.crc16_ok {
            if self.cfg.header_errors > 0 {
                self.cfg.header_errors -= 1;
            } else {
                self.flag(Rule::Crc16, t0, "header packet CRC-16".into());
            }
        }
        if !p.crc5_ok {
            self.flag(Rule::Crc5Lcw, t0, "link control word CRC-5".into());
        }
        let pkt = Pkt::from_dw(p.dw);
        if pkt.is_err() || Pkt::reserved_set(p.dw) || !p.lcw_rsvd_ok {
            self.flag(Rule::Reserved, t0, format!("reserved type / sub-type / field in header {:08x?}", p.dw));
        }
        let class = self.class_of(&pkt);
        if !self.splus() && matches!(pkt, Ok(Pkt::Dp(Dph { tt, .. })) | Ok(Pkt::Tp(Tp { tt, .. })) if tt != 0) {
            self.flag(Rule::Reserved, t0, "transfer type field set in a SuperSpeed header packet (reserved)".into());
        }
        if self.cfg.gen2 {
            // non-deferred data packet header: DPHSTART and two copies of the data length (7.2.1.1, Figure 7-4); a deferred one (DF = 1) uses HPSTART and has none
            let is_dp = p.dw[0] & 31 == TYPE_DP;
            let len = (p.dw[1] >> 16) as u16;
            match b.rep {
                Some((x, y)) => {
                    if !is_dp || x != len || y != len {
                        self.flag(Rule::DphReplica, t0, format!("data length {len} but copies {x} / {y} (data packet header: {is_dp})"));
                    }
                }
                None => {
                    if is_dp && !p.lcw.df {
                        self.flag(Rule::DphReplica, t0, "non-deferred data packet header without DPHSTART and the length field replica".into());
                    }
                }
            }
        }
        // power management: nothing from a port after LAU or LPMA, no packets after LGO_Ux until it is answered
        if self.d[dir].lau_t.is_some() || self.d[dir].done_silent {
            self.flag(Rule::PmHandshake, t0, "header packet after LAU / LPMA".into());
        } else if self.d[dir].go.is_some() {
            self.flag(Rule::PmHandshake, t0, "header packet after LGO_Ux before LAU / LXU".into());
        }
        // advertisement
        if !(self.d[dir].adv_sent && self.d[o].adv_sent) {
            self.flag(Rule::Advertisement, t0, "header packet before both advertisements".into());
        }
        // sequence / retry / credits
        let seq = p.lcw.seq;
        if let Some(lt) = self.d[dir].lbad_t {
            if t0 >= lt + self.k(100) {
                self.flag(Rule::Retry, t0, "header packet sent between LBAD and LRTY".into());
            }
        }
        let m = self.smask();
        self.max_seq[dir] = self.max_seq[dir].max(seq);
        let d = &mut self.d[dir];
        let resent = d.unacked.contains(&seq);
        if resent {
            if !p.lcw.dl {
                self.flag(Rule::Retry, t0, format!("re-sent header packet seq {seq} without the DL bit"));
            }
        } else {
            if seq != self.d[dir].next_seq {
                self.flag(Rule::HeaderSeq, t0, format!("header sequence number {seq}, expected {}", self.d[dir].next_seq));
            }
            let d = &mut self.d[dir];
            d.unacked.push_back(seq);
            d.next_seq = (seq + 1) & m;
        }
        let d = &mut self.d[dir];
        if !d.consumed[seq as usize] {
            d.consumed[seq as usize] = true;
            d.credits[class] -= 1;
            if d.credits[class] < 0 {
                d.credits[class] = 0;
                self.flag(Rule::CreditOverrun, t0, "header packet sent without a credit".into());
            }
        }
        if self.d[dir].lbad_t.is_none() {
            self.d[dir].ack_q.push_back(t0);
        }
        // protocol layer
        // a header packet with a bad CRC is not received (the partner answers LBAD): it takes part in the link layer bookkeeping only
        let good = p.crc16_ok && p.crc5_ok;
        if !good && self.d[dir].lbad_t.is_none() && self.d[dir].bad_t.is_none() {
            self.d[dir].bad_t = Some(t0);
            // The device's answer to a host request is the first transmission, even when its header arrives with an error: tDPResponse / tACKResponse /
            // tNRDYorSTALLResponse (USB 3.2 Table 8-36) run "between device reception of the last framing symbol" of the request "and the first framing symbol"
            // of the response, and the answer is measured there. What follows (LBAD, LRTY, the retransmission, 7.2.4.1.12) is link layer recovery of that same
            // answer and takes as long as it takes; the retransmitted header must not be measured against the request again.
            if dir == 1 {
                let answer = match pkt {
                    Ok(Pkt::Dp(_)) => !p.lcw.df,
                    Ok(Pkt::Tp(t)) => !matches!(t.sub, SUB_ERDY | SUB_DEVNOTIF),
                    _ => false,
                };
                if answer {
                    self.respond(t0, 0);
                }
            }
        }
        // packets sent while the partner is ignoring them (after the bad one, until LRTY) are not received and will be sent again
        let good = good && self.d[dir].lbad_t.is_none();
        // a packet that was received correctly before and is sent again (Recovery, retry) is not a new request / answer for the protocol checks
        let resend = good && self.d[dir].seen_ok[(seq & m) as usize] && p.lcw.dl;
        if good {
            self.d[dir].seen_ok[(seq & m) as usize] = true;
        }
        let good = good && !resend;
        if good && p.lcw.df && !self.cfg.hub && matches!(pkt, Ok(k) if !matches!(k, Pkt::Dp(_))) {
            self.flag(Rule::DeferredBit, t0, "Deferred bit set on a transaction packet in a link with no hub (only a hub may set it, 8.3)".into());
        }
        if good && ((!p.lcw.df && p.lcw.hub != 0) || p.lcw.hub > 4) {
            self.flag(Rule::DeferredDepth, t0, format!("Hub Depth {} with DF {} (valid only with DF, 0 through 4)", p.lcw.hub, u8::from(p.lcw.df)));
        }
        if let Ok(k) = pkt {
            match k {
                Pkt::Dp(dph) if p.lcw.df => {
                    // a deferred data packet header has no payload (8.12.1.4.3)
                    if good {
                        self.on_deferred(dir, t0, &dph);
                    }
                }
                Pkt::Dp(_) if resent && self.cfg.hub_ports[dir] => self.d[dir].resend_dph = true,
                Pkt::Dp(dph) => self.d[dir].expect_dpp = Some((t1, dph, good)),
                _ if good => {
                    self.pkt_df = p.lcw.df;
                    self.on_pkt(dir, t0, t1, k, None);
                    self.pkt_df = false;
                }
                _ => {}
            }
        }
    }

    fn on_dpp(&mut self, dir: usize, t0: u64, t1: u64, data: Vec<u8>, crc_ok: bool, abort: bool, short: bool) {
        if self.cfg.hub_events {
            let tp = self.tick_ps();
            self.hub_ev.push(crate::hubchk::HubEv::Dpp { dir, t0: ps_of(t0, tp), t1: ps_of(t1, tp), len: data.len(), good: crc_ok && !abort && !short, edb: abort, data: data.iter().copied().take(16).collect() });
        }
        if self.d[dir].resend_dph {
            self.d[dir].resend_dph = false;
            // the payload of a re-sent data packet header: nothing (SuperSpeed) or a nullified payload (SuperSpeedPlus, DPPABORT without data), never the data again
            if !(abort && data.is_empty()) {
                self.flag(Rule::HubDppRetry, t0, format!("a hub port re-sent a data packet header and its payload of {} bytes (10.9.2.3: a hub shall not retransmit a DPP)", data.len()));
            }
            return;
        }
        let Some((hp_t1, dph, good)) = self.d[dir].expect_dpp.take() else {
            self.flag(Rule::DppFollowsDph, t0, "data packet payload without a header".into());
            return;
        };
        if self.cfg.gen2 && abort && crc_ok && data.len() == dph.len as usize && self.cfg.rev.has(Ecn::SspNullDpp) {
            // partially nullified DPP: the CRC-32 field shall be invalidated (ECN "SSP partially nullified DPP CRC-32", 7.2.1.2.2)
            self.flag(Rule::NullCrc, t0, "partially nullified data packet payload with a valid CRC-32".into());
        }
        if t0 != hp_t1 + 1 {
            self.flag(Rule::DppFollowsDph, t0, "gap between the data packet header and its payload".into());
        }
        if !crc_ok && !abort && !short {
            if self.cfg.payload_errors > 0 {
                self.cfg.payload_errors -= 1;
            } else {
                self.flag(Rule::Crc32, t0, "data packet payload CRC-32".into());
            }
        }
        if short || (!abort && dph.len as usize != data.len()) || dph.len > 1024 {
            self.flag(Rule::DataLength, t0, format!("data length field {} but {} payload bytes", dph.len, data.len()));
        }
        if good && crc_ok && !abort && !short {
            self.on_pkt(dir, t0, t1, Pkt::Dp(dph), Some(data));
        } else if good {
            // a corrupt payload is still an answer (resp. request) on the wire, but it carries nothing the protocol checks can use
            if dir == 1 {
                self.respond(t0, SUB_ACK + 100);
                self.d[1].reqs.push_back(Req { t1, start: t0 });
            } else {
                self.d[0].reqs.push_back(Req { t1, start: t0 });
            }
        }
    }

    // ---------------- link commands ----------------
    fn on_lc(&mut self, dir: usize, t0: u64, t1: u64, w0: u16, w1: u16) {
        let o = 1 - dir;
        if w0 != w1 {
            self.flag(Rule::LcWords, t0, "link command words differ".into());
        }
        let x22 = self.cfg.gen2 && self.cfg.x2;
        let (r0, r1) = (Lc::from_word_x(w0, self.splus(), x22), Lc::from_word_x(w1, self.splus(), x22));
        for r in [r0, r1] {
            match r {
                Err(false) => self.flag(Rule::Crc5Lc, t0, "link command CRC-5".into()),
                Err(true) => self.flag(Rule::Reserved, t0, "reserved link command".into()),
                Ok(_) => {}
            }
        }
        let Ok(c) = r0.or(r1) else { return };
        let sets_activity = !matches!(c, Lc::Lup | Lc::Ldn);
        let _ = sets_activity;
        self.d[dir].last_act = t1;
        if matches!(c, Lc::Lup | Lc::Ldn) {
            let want_up = dir == 1;
            if (c == Lc::Lup) != want_up {
                self.flag(Rule::LinkAlive, t0, format!("{c:?} sent by the {} port", ["downstream", "upstream"][dir]));
            }
            return;
        }
        // silence after LAU / LPMA
        if self.d[dir].lau_t.is_some() || self.d[dir].done_silent {
            self.flag(Rule::PmHandshake, t0, format!("{c:?} after LAU / LPMA"));
        }
        // advertisement order
        match c {
            Lc::Good(n) => {
                if !self.d[dir].adv_sent {
                    self.d[dir].adv_sent = true;
                    self.d[dir].last_good = Some(n);
                    // flush the partner's unacknowledged packets up to n
                    let m = self.smask();
                    let fresh_expect = self.d[o].unacked.is_empty() && self.d[o].next_seq == 0;
                    if fresh_expect && n != m {
                        self.flag(Rule::Advertisement, t0, format!("first LGOOD after entering U0 carries {n}, want {m}"));
                    }
                    let oldest = self.d[o].unacked.front().copied().unwrap_or(self.d[o].next_seq);
                    let cnt = (n.wrapping_add(1).wrapping_sub(oldest) & m) as usize;
                    if cnt <= self.d[o].unacked.len() {
                        for _ in 0..cnt {
                            if let Some(s) = self.d[o].unacked.pop_front() {
                                self.d[o].consumed[s as usize] = false;
                                self.d[o].seen_ok[s as usize] = false;
                            }
                        }
                    }
                } else {
                    let exp = self.d[dir].last_good.map(|x| (x + 1) & self.smask());
                    let front = self.d[o].unacked.front().copied();
                    if Some(n) != exp || front != Some(n) {
                        self.flag(Rule::AckSeq, t0, format!("LGOOD_{n}: expected {:?}, oldest unacknowledged {:?}", exp, front));
                    }
                    if front == Some(n) {
                        self.d[o].unacked.pop_front();
                        self.d[o].consumed[n as usize] = false;
                        self.d[o].seen_ok[n as usize] = false;
                    }
                    self.d[dir].last_good = Some(n);
                    if let Some(t) = self.d[o].ack_q.pop_front() {
                        if t0 - t > self.t_dhp() {
                            self.flag(Rule::AckLatency, t0, format!("LGOOD {} ns after the header packet", (t0 - t) * self.tick_ps() / 1000));
                        }
                    }
                }
            }
            _ => {
                if !self.d[dir].adv_sent {
                    self.flag(Rule::Advertisement, t0, format!("{c:?} before the LGOOD advertisement"));
                }
            }
        }
        match c {
            Lc::Lcrd(x) | Lc::Lcrd2(x) => {
                let c = matches!(c, Lc::Lcrd2(_)) as usize;
                self.lcrd2[dir] += c as u32;
                if x != self.d[dir].cred_next[c] {
                    self.flag(Rule::CreditIndex, t0, format!("LCRD{}_{} where LCRD{0}_{} was due", c + 1, (b'A' + x) as char, (b'A' + self.d[dir].cred_next[c]) as char));
                }
                self.d[dir].cred_next[c] = ((x as i32 + 1) % self.ncred()) as u8;
                self.d[o].credits[c] += 1;
                if self.d[o].credits[c] > self.ncred() {
                    self.d[o].credits[c] = self.ncred();
                    self.flag(Rule::CreditOverflow, t0, format!("more than {} header buffer credits returned", self.ncred()));
                }
            }
            Lc::Lbad => {
                self.d[o].lbad_t = Some(t1);
                if let Some(b) = self.d[o].bad_t.take() {
                    self.d[o].reqs.retain(|r| r.start < b);
                }
                if let Some(t) = self.d[o].ack_q.pop_front() {
                    if t0 - t > self.t_dhp() {
                        self.flag(Rule::AckLatency, t0, format!("LBAD {} ns after the header packet", (t0 - t) * self.tick_ps() / 1000));
                    }
                }
                self.d[o].ack_q.clear();
            }
            Lc::Lrty => {
                if self.d[dir].lbad_t.take().is_none() {
                    self.flag(Rule::Retry, t0, "LRTY without LBAD".into());
                }
            }
            Lc::GoU1 | Lc::GoU2 | Lc::GoU3 => {
                let k = match c {
                    Lc::GoU1 => UxK::U1,
                    Lc::GoU2 => UxK::U2,
                    _ => UxK::U3,
                };
                if self.cfg.hub_events {
                    let tp = self.tick_ps();
                    let ux = match k {
                        UxK::U1 => 1,
                        UxK::U2 => 2,
                        UxK::U3 => 3,
                    };
                    self.hub_ev.push(crate::hubchk::HubEv::Lgo { dir, t: ps_of(t0, tp), ux });
                }
                if k == UxK::U3 && dir == 1 {
                    self.flag(Rule::U3Entry, t0, "LGO_U3 sent by the upstream port".into());
                }
                // a device-initiated entry needs the enable; an LGO that answers a host LGO_Ux (concurrent requests) is the rejection LXU, not an LGO, so any LGO from the device is its own request
                if dir == 1 && k != UxK::U3 && !self.ux_en[usize::from(k == UxK::U2)] {
                    self.flag(Rule::UxEnable, t0, format!("device sent LGO_{k:?} without {k:?}_ENABLE"));
                }
                let n = self.ncls();
                let ok = self.d[dir].unacked.is_empty()
                    && self.d[o].unacked.is_empty()
                    && self.d[dir].credits[..n].iter().all(|&c| c == self.ncred())
                    && self.d[o].credits[..n].iter().all(|&c| c == self.ncred())
                    && self.d[dir].adv_sent
                    && self.d[o].adv_sent;
                if !ok {
                    self.flag(Rule::PmPrecondition, t0, format!("LGO_Ux while packets or credits are outstanding (unacked {}/{}, credits {:?}/{:?}, adv {}/{})", self.d[dir].unacked.len(), self.d[o].unacked.len(), self.d[dir].credits, self.d[o].credits, self.d[dir].adv_sent, self.d[o].adv_sent));
                }
                self.d[dir].go = Some((k, t1));
                if k == UxK::U3 {
                    self.pm2_go_u3(dir, ps_of(t0, self.tick_ps()));
                }
            }
            Lc::Lau => {
                match self.d[o].go {
                    Some((_, tg)) => {
                        if t0 - tg > self.k(2000 * self.pm_factor()) {
                            self.flag(Rule::PmHandshake, t0, format!("LAU {} ns after LGO_Ux", (t0 - tg) * 2));
                        }
                    }
                    None => self.flag(Rule::PmHandshake, t0, "LAU without LGO_Ux".into()),
                }
                self.d[dir].lau_t = Some(t1);
                // a LAU without an LGO_Ux (reported above) is a LAU all the same: its sender stays silent for its PM_ENTRY_TIMER (no keep-alive due)
                let k = self.d[o].go.map(|g| g.0);
                self.pm2_lau(dir, ps_of(t1, self.tick_ps()), k);
            }
            Lc::Lxu => {
                match self.d[o].go.take() {
                    Some((k, tg)) => {
                        if k == UxK::U3 && dir == 1 {
                            self.flag(Rule::U3Entry, t0, "LXU in answer to LGO_U3 (an upstream port does not reject U3)".into());
                        }
                        if t0 - tg > self.k(2000 * self.pm_factor()) {
                            self.flag(Rule::PmHandshake, t0, format!("LXU {} ns after LGO_Ux", (t0 - tg) * 2));
                        }
                    }
                    None => self.flag(Rule::PmHandshake, t0, "LXU without LGO_Ux".into()),
                }
            }
            Lc::Lpma => {
                // LPMA answers LAU
                if let Some((k, _)) = self.d[dir].go {
                    if self.d[o].lau_t.is_some() {
                        self.lpma_t = Some(t1);
                        self.ux = Some(k);
                        self.hub_ux(k, t1);
                        self.pm2_lpma(k == UxK::U3);
                        self.silent_after = Some(t1);
                        self.d[dir].done_silent = true;
                        self.d[o].done_silent = true;
                        self.d[dir].go = None;
                        self.d[o].lau_t = None;
                    }
                } else if self.d[o].go.is_none() {
                    self.flag(Rule::PmHandshake, t0, "LPMA without LAU".into());
                }
            }
            _ => {}
        }
    }

    // ---------------- protocol layer ----------------
    fn on_pkt(&mut self, dir: usize, t0: u64, t1: u64, pkt: Pkt, dpp: Option<Vec<u8>>) {
        match pkt {
            Pkt::Lmp(l) => {
                if l.sub == LMP_PTM {
                    let (kind, seq, delay, rsv) = l.ldm_fields();
                    if kind > 1 || !rsv || (kind == 0 && delay != 0) {
                        self.flag(Rule::LdmFormat, t0, format!("LDM LMP type {kind}, sequence {seq}, response delay {delay}, reserved bits {}", if rsv { "zero" } else { "set" }));
                    } else if kind == 0 {
                        if dir != 1 {
                            self.flag(Rule::LdmExchange, t0, "LDM TS Request from the downstream facing port".into());
                        } else if matches!(self.ldm_prev, Some(p) if seq != (p + 1) & 3) {
                            self.flag(Rule::LdmExchange, t0, format!("LDM TS Request sequence number {seq} after {}", self.ldm_prev.unwrap_or(0)));
                        }
                        self.ldm_prev = Some(seq);
                        self.ldm_open = Some((seq, t1));
                    } else if dir != 0 {
                        self.flag(Rule::LdmExchange, t0, "LDM TS Response from the upstream facing port".into());
                    } else {
                        match self.ldm_open.take() {
                            None => self.flag(Rule::LdmExchange, t0, "LDM TS Response without a TS Request".into()),
                            Some((s, te)) => {
                                if s != seq {
                                    self.flag(Rule::LdmExchange, t0, format!("LDM TS Response sequence number {seq} answers request {s}"));
                                } else if t0.saturating_sub(te) > self.k(us(3)) {
                                    self.flag(Rule::LdmExchange, t0, format!("LDM TS Response {} ns after the request", t0.saturating_sub(te) * self.tick_ps() / 1000));
                                }
                            }
                        }
                    }
                }
                if l.sub == LMP_PORT_CAP {
                    self.d[dir].portcap = true;
                    // Gen 1x1: speed bit 0 and four buffers; otherwise both fields are reserved (zero) (Table 8-7)
                    let (speed, bufs) = if self.splus() { (0, 0) } else { (1, 4) };
                    let bad = (l.w0 & 0x7f) != speed || (l.dw1 & 0xff) != bufs || l.dir() == 0;
                    if bad {
                        self.flag(Rule::LmpFormat, t0, format!("Port Capability LMP speed {:02x} buffers {} direction {}", l.w0 & 0x7f, l.dw1 & 0xff, l.dir()));
                    }
                }
            }
            Pkt::Itp { .. } => {
                if dir == 1 {
                    self.flag(Rule::TpDirection, t0, "isochronous timestamp packet from a device".into());
                } else {
                    if let Pkt::Itp { ts, corr } = pkt {
                        let delta = (ts >> 14) & 0x1fff;
                        if delta >= 7500 || (corr != 0 && !self.cfg.hub) {
                            self.flag(Rule::ItpFields, t0, format!("ITP delta {delta} correction {corr}"));
                        }
                    }
                    if let Some(p) = self.d[0].last_itp {
                        let dt = t0 - p;
                        if !(self.k(us(125) - 4000)..=self.k(us(125) + 4000)).contains(&dt) {
                            self.flag(Rule::ItpInterval, t0, format!("ITP {} us after the previous one", dt / 500));
                        }
                    }
                    self.d[0].last_itp = Some(t0);
                }
            }
            Pkt::Tp(t) => {
                if t.sub == SUB_DEVNOTIF && dir == 1 {
                    if !(NOTIF_FUNCTION_WAKE..=NOTIF_SUBLINK_SPEED).contains(&t.ntype) || (t.ntype == NOTIF_FUNCTION_WAKE && t.dnp >> 8 != 0) {
                        self.flag(Rule::FunctionWake, t0, format!("device notification type {} payload {:03x}", t.ntype, t.dnp));
                    } else if t.ntype == NOTIF_FUNCTION_WAKE && !self.func_wake_en {
                        self.flag(Rule::FunctionWake, t0, "FUNCTION_WAKE although function remote wake was not enabled".into());
                    }
                }
                if self.post_reset && dir == 1 && !self.allowed_addr.contains(&t.addr) {
                    self.flag(Rule::StaleAddress, t0, format!("device packet to address {} after a Hot Reset", t.addr));
                }
                self.iso_stream_tp(dir, t0, &t);
                let host_only = matches!(t.sub, SUB_STATUS | SUB_PING);
                let dev_only = matches!(t.sub, SUB_NRDY | SUB_ERDY | SUB_STALL | SUB_PINGRESP | SUB_DEVNOTIF);
                if (host_only && dir == 1) || (dev_only && dir == 0) || (t.ep == 0 && t.dir_in && matches!(t.sub, SUB_ACK | SUB_STATUS | SUB_NRDY | SUB_ERDY | SUB_STALL)) {
                    self.flag(Rule::TpDirection, t0, format!("TP sub-type {} from the {} / direction bit {}", t.sub, ["host", "device"][dir], t.dir_in));
                }
                let e = (t.ep & 15) as usize;
                if dir == 1 && t.dir_in {
                    match t.sub {
                        SUB_NRDY => self.in_fc[e] = true,
                        // the copy of the host's ACK with Retry that a hub sends back with the Deferred bit set: the retry is discarded as well (ECN NRDY ERDY Behavior)
                        SUB_ACK if self.pkt_df && t.rty => self.in_fc[e] = true,
                        SUB_ERDY => self.in_fc[e] = false,
                        _ => {}
                    }
                }
                if dir == 0 && t.sub == SUB_ACK && t.dir_in && t.rty && self.in_fc[e] && self.cfg.rev.has(Ecn::NrdyErdy) {
                    self.flag(Rule::RetryAfterNrdy, t0, format!("ACK TP with Retry to IN endpoint {e} after its NRDY"));
                }
                if dir == 0 && t.sub == SUB_STATUS && t.ep == 0 {
                    self.end_cfg_get(t0);
                    self.end_fw(t0);
                }
                if dir == 1 && t.sub == SUB_STALL && t.ep == 0 {
                    if let Some(f) = self.fw.as_mut() {
                        f.stalled = true;
                    }
                }
                if dir == 0 {
                    // an ACK(Deferred) of a stream (DF set by a hub) is not answered by a data packet: the device proposes a stream again with an ERDY (8.12.1.4.2.4)
                    if t.sub == SUB_ACK && t.nump > 0 && !self.pkt_df {
                        if self.cfg.iso_eps >> e & 1 == 0 {
                            self.d[0].in_expect[e] = Some(t.seq);
                            self.d[0].in_left[e] = t.nump;
                        }
                        self.d[0].reqs.push_back(Req { t1, start: t0 });
                    } else if t.sub == SUB_STATUS || t.sub == SUB_PING {
                        self.d[0].reqs.push_back(Req { t1, start: t0 });
                    }
                    // host ACK within 3 us of a device data packet
                    if t.sub == SUB_ACK {
                        if let Some(r) = self.d[1].reqs.pop_front() {
                            if t0 - r.t1 > self.k(1500) + self.cfg.resp_extra_ns * 1000 / self.tick_ps() {
                                self.flag(Rule::ResponseTime, t0, format!("host ACK {} ns after the device data packet", (t0 - r.t1) * 2));
                            }
                        }
                    }
                } else {
                    if t.sub == SUB_ACK && t.rty {
                        self.d[0].out_next[e] = Some(t.seq);
                    }
                    if !matches!(t.sub, SUB_ERDY | SUB_DEVNOTIF) {
                        self.respond(t0, t.sub);
                    }
                }
            }
            Pkt::Dp(d) => {
                if self.post_reset && dir == 1 && !self.allowed_addr.contains(&d.addr) {
                    self.flag(Rule::StaleAddress, t0, format!("device data packet to address {} after a Hot Reset", d.addr));
                }
                if d.setup && dir == 0 {
                    self.end_cfg_get(t0);
                    self.end_fw(t0);
                    if let Some(sd) = &dpp {
                        let (rt, rq) = (sd.first().copied().unwrap_or(0), sd.get(1).copied().unwrap_or(0));
                        let kind = match (rt, rq) {
                            (0x80, 0x1a) => Some(0),
                            (0x00, 0x1b) => Some(1),
                            (0x80, 6) if sd.get(3) == Some(&0x0f) => Some(2),
                            _ => None,
                        };
                        if let (Some(kind), 8) = (kind, sd.len()) {
                            self.fw = Some(FwReq { kind, wvalue: u16::from_le_bytes([sd[2], sd[3]]), windex: u16::from_le_bytes([sd[4], sd[5]]), wlength: u16::from_le_bytes([sd[6], sd[7]]), data: Vec::new(), next: 0, stalled: false });
                        }
                    }
                    if let Some(sd) = &dpp {
                        if sd.len() == 8 && sd[0] == 0x80 && sd[1] == 6 && sd[3] == 2 {
                            self.cfg_get = Some((u16::from_le_bytes([sd[6], sd[7]]), Vec::new(), 0));
                        }
                    }
                }
                if dir == 1 && d.ep == 0 && !d.setup {
                    // data stage of a control read: the device sends it, in sequence (a repeated packet is not counted twice)
                    if let (Some((_, buf, next)), Some(data)) = (self.cfg_get.as_mut(), &dpp) {
                        if d.seq == *next {
                            buf.extend_from_slice(data);
                            *next = (*next + 1) & 31;
                        }
                    }
                    if let (Some(f), Some(data)) = (self.fw.as_mut(), &dpp) {
                        if d.seq == f.next {
                            f.data.extend_from_slice(data);
                            f.next = (f.next + 1) & 31;
                        }
                    }
                }
                if d.setup && dir == 0 {
                    if let Some(sd) = &dpp {
                        if sd.len() == 8 && sd[0] == 0x00 && (sd[1] == 3 || sd[1] == 1) && sd[3] == 0 && (sd[2] == 48 || sd[2] == 49) {
                            // SET_FEATURE / CLEAR_FEATURE(U1_ENABLE / U2_ENABLE), device recipient (9.4.1, 9.4.9)
                            self.ux_en[usize::from(sd[2] == 49)] = sd[1] == 3;
                        }
                        if sd.len() == 8 && sd[0] == 0x00 && sd[1] == 5 {
                            self.allowed_addr.push(sd[2] & 0x7f);
                            // a device that is addressed afresh starts every endpoint afresh (a hub above it may have reset it with a Hot Reset the link checker did not see)
                            for e in 0..16 {
                                self.d[0].out_next[e] = None;
                                self.d[0].in_expect[e] = None;
                            }
                        }
                    }
                }
                let e = (d.ep & 15) as usize;
                // the sequence numbers belong to the endpoint of one device: a data packet for another device address (a second device behind a hub) starts that endpoint afresh
                if self.ep_addr[e] != d.addr {
                    self.ep_addr[e] = d.addr;
                    self.d[0].out_next[e] = None;
                }
                self.iso_stream_dp(dir, t0, &d);
                if d.setup {
                    if dir == 1 {
                        self.flag(Rule::TpDirection, t0, "Setup bit set by a device".into());
                    }
                    if d.ep != 0 || d.dir_in || d.seq != 0 || d.len != 8 {
                        self.flag(Rule::SetupPacket, t0, format!("SETUP data packet ep {} dir {} seq {} len {}", d.ep, d.dir_in, d.seq, d.len));
                    }
                    self.d[0].out_next[0] = Some(0);
                    self.d[0].in_expect[0] = None;
                } else if d.ep == 0 && d.dir_in {
                    self.flag(Rule::TpDirection, t0, "control endpoint packet with direction 1".into());
                }
                if d.setup && dir == 0 {
                    if let Some(sd) = &dpp {
                        if sd.len() == 8 && sd[0] == 0x01 && sd[1] == 3 && sd[2] == 0 && sd[3] == 0 {
                            // SET_FEATURE(FUNCTION_SUSPEND): bit 9 of wIndex enables function remote wake
                            self.func_wake_en = u16::from_le_bytes([sd[4], sd[5]]) & 0x200 != 0;
                        }
                    }
                }
                if dir == 0 && !d.setup && !d.dir_in && self.cfg.iso_out_eps >> e & 1 == 1 {
                    // isochronous OUT: no handshake follows (8.12.6.7), the sequence numbers are rule U3-I5's
                    return;
                }
                if dir == 0 && !d.setup {
                    let exp = self.d[0].out_next[e];
                    if let Some(x) = exp {
                        if x != d.seq {
                            self.flag(Rule::DataSeq, t0, format!("OUT data packet seq {} on ep {e}, expected {x}", d.seq));
                        }
                    }
                    self.d[0].out_next[e] = Some((d.seq + 1) & 31);
                }
                if dir == 0 {
                    self.d[0].reqs.push_back(Req { t1, start: t0 });
                } else {
                    self.in_fc[e] = false;
                    self.in_last[e] = Some(d.seq);
                    if self.cfg.iso_eps >> e & 1 == 1 {
                        // isochronous: no handshake follows the data packets, the sequence numbers are rule U3-I3's
                        self.respond(t0, SUB_ACK + 100);
                        return;
                    }
                    match self.d[0].in_expect[e] {
                        Some(x) if x == d.seq => {}
                        Some(x) => self.flag(Rule::DataSeq, t0, format!("IN data packet seq {} on ep {e}, requested {x}", d.seq)),
                        None => self.flag(Rule::DataSeq, t0, format!("IN data packet seq {} on ep {e} without a request", d.seq)),
                    }
                    // a burst of NumP packets answers one ACK TP: the next packet is expected until NumP were received
                    self.d[0].in_left[e] = self.d[0].in_left[e].saturating_sub(1);
                    self.d[0].in_expect[e] = if self.d[0].in_left[e] > 0 { Some((d.seq + 1) & 31) } else { None };
                    self.respond(t0, SUB_ACK + 100);
                    self.d[1].reqs.push_back(Req { t1, start: t0 });
                }
            }
        }
    }

    /// Isochronous and stream rules for a transaction packet (`dir` 0 = host, 1 = device).
    fn iso_stream_tp(&mut self, dir: usize, t0: u64, t: &Tp) {
        let e = (t.ep & 15) as usize;
        let is_stream = self.cfg.stream_eps >> e & 1 == 1;
        let is_iso = self.cfg.iso_eps >> e & 1 == 1;
        if dir == 1 && !t.dir_in && self.cfg.iso_out_eps >> e & 1 == 1 && matches!(t.sub, SUB_ACK | SUB_NRDY | SUB_STALL) {
            self.flag(Rule::IsoOutNoHandshake, t0, format!("device TP sub-type {} for isochronous OUT endpoint {e}: isochronous transactions have no handshake", t.sub));
        }
        if dir == 0 && t.sub == SUB_PING {
            self.ping_pend.push_back((t.ep, t.dir_in));
        }
        if dir == 1 && t.sub == SUB_PINGRESP {
            match self.ping_pend.pop_front() {
                None => self.flag(Rule::PingResponse, t0, "PING_RESPONSE without a PING".into()),
                Some((ep, d)) => {
                    if ep != t.ep || d != t.dir_in {
                        self.flag(Rule::PingResponse, t0, format!("PING_RESPONSE ep {} dir {} answers a PING of ep {ep} dir {d}", t.ep, t.dir_in));
                    }
                    self.iso_pinged[(ep & 15) as usize] = true;
                }
            }
        }
        if dir == 0 && t.sub == SUB_ACK && t.dir_in && is_iso && t.nump > 0 {
            // a further ACK TP of the service interval in progress (the previous burst was delivered in full, no data packet had LPF and no PING started a new interval): Seq = Seq + NumP
            let cont = match (self.iso_open[e], self.iso_ack[e]) {
                (Some(_), Some((nx, n, got))) if got == n && !self.iso_pinged[e] => Some(nx),
                _ => None,
            };
            if let Some(nx) = cont {
                if t.seq != nx {
                    self.flag(Rule::IsoSeq, t0, format!("further isochronous ACK TP of ep {e} with sequence number {}, Seq + NumP of the previous one is {nx}", t.seq));
                }
            } else {
                if !self.iso_pinged[e] {
                    self.flag(Rule::PingBeforeIso, t0, format!("isochronous ACK TP to ep {e} without a PING and PING_RESPONSE before it"));
                }
                self.iso_pinged[e] = false;
                if self.iso_open[e].take().is_some() {
                    self.flag(Rule::IsoLpf, t0, format!("the previous service interval of ep {e} was not closed by a data packet with LPF 1"));
                }
                if t.seq != 0 {
                    self.flag(Rule::IsoSeq, t0, format!("isochronous ACK TP with sequence number {}", t.seq));
                }
            }
            self.iso_ack[e] = Some(((t.seq + t.nump) & 31, t.nump, 0));
        }
        if dir == 1 && !t.dir_in && self.cfg.stream_out_eps >> e & 1 == 1 && matches!(t.sub, SUB_ACK | SUB_NRDY | SUB_ERDY) {
            return self.stream_out_tp(t0, t);
        }
        if !t.dir_in || !matches!(t.sub, SUB_ACK | SUB_NRDY | SUB_ERDY) {
            return;
        }
        if !is_stream {
            if t.sid != 0 {
                self.flag(Rule::StreamId, t0, format!("Stream ID {:04x} on ep {e}, an endpoint without streams", t.sid));
            }
            return;
        }
        let valid = |s: u16| (1..=SID_MAX).contains(&s);
        let st = self.sp[e];
        match (dir, t.sub) {
            (1, SUB_ACK) if self.pkt_df => {
                // a hub sends a copy of the host's deferred ACK back to the host (10.9.4.4.1): the device took it as ACK(Deferred), so the pipe is Idle (the device sends no NRDY(Prime))
                self.sp[e] = Sps::Idle;
            }
            (0, SUB_ACK) if self.pkt_df => {
                // ACK(Deferred) (8.12.1.4.2.1, .4, .5, .10): Disabled / Idle / Start Stream -> Deferred Prime Pipe -> Idle, Burst End -> Idle; not defined in Move Data
                match st {
                    Sps::Move(_) => self.flag(Rule::StreamState, t0, format!("ACK(Deferred) in {st:?}")),
                    _ => self.sp[e] = Sps::Idle,
                }
            }
            (0, SUB_ACK) => {
                if t.rty && t.sid != SID_PRIME && t.sid != SID_NOSTREAM {
                    // Retry on the IN stream endpoint (8.12.1.4.2.6: never set in a packet that causes a Move Data exit; 8.12.1.4.2.8, .9: the device resends the DP)
                    if t.nump == 0 && !t.pp {
                        self.flag(Rule::StreamRetry, t0, "Retry in an ACK that exits Move Data (NumP 0, PP 0)".into());
                    } else if self.in_last[e].is_some_and(|l| l != t.seq) {
                        self.flag(Rule::StreamRetry, t0, format!("ACK with Retry carries sequence number {}, the data packet to resend is {}", t.seq, self.in_last[e].unwrap_or(0)));
                    }
                }
                if t.sid == SID_PRIME {
                    if t.nump == 0 || t.pp {
                        self.flag(Rule::PrimeAck, t0, format!("ACK(Prime) with NumP {} PP {}", t.nump, t.pp));
                    }
                    self.sp[e] = Sps::Prime;
                } else if t.sid == SID_NOSTREAM {
                    if t.nump != 0 || t.pp {
                        self.flag(Rule::PrimeAck, t0, format!("ACK(NoStream) with NumP {} PP {}", t.nump, t.pp));
                    }
                    match st {
                        Sps::Start(_) => self.sp[e] = Sps::Idle,
                        _ => self.flag(Rule::StreamState, t0, format!("ACK(NoStream) in {st:?}: it rejects only a proposal")),
                    }
                } else if !valid(t.sid) {
                    self.flag(Rule::StreamId, t0, format!("ACK TP with Stream ID {:04x}", t.sid));
                } else if t.nump > 0 {
                    if !t.pp {
                        self.flag(Rule::PrimeAck, t0, format!("ACK(Stream {}) with NumP {} and PP 0", t.sid, t.nump));
                    }
                    match st {
                        Sps::Idle | Sps::Start(_) => self.sp[e] = Sps::Move(t.sid),
                        Sps::Move(c) | Sps::BurstEnd(c) if c == t.sid => self.sp[e] = Sps::Move(c),
                        _ => self.flag(Rule::StreamState, t0, format!("ACK(Stream {}) in {st:?}", t.sid)),
                    }
                } else {
                    // NumP 0: the terminating ACK of the current stream (PP 0: Idle), or the end of a burst (PP 1: INMvData Burst End)
                    match st {
                        Sps::Move(c) if c == t.sid => self.sp[e] = if t.pp { Sps::BurstEnd(c) } else { Sps::Idle },
                        _ => self.flag(Rule::StreamState, t0, format!("ACK(Stream {}, NumP 0) in {st:?}", t.sid)),
                    }
                }
            }
            (1, SUB_NRDY) => match (st, t.sid) {
                (Sps::Prime, SID_PRIME) => self.sp[e] = Sps::Idle,
                (Sps::Move(c), s) if s == c => self.sp[e] = Sps::Idle,
                (_, s) if s != SID_PRIME && !valid(s) => self.flag(Rule::StreamId, t0, format!("NRDY with Stream ID {s:04x}")),
                _ => self.flag(Rule::StreamState, t0, format!("NRDY(Stream {:04x}) in {st:?}", t.sid)),
            },
            (1, SUB_ERDY) => {
                if !valid(t.sid) {
                    self.flag(Rule::StreamId, t0, format!("ERDY with Stream ID {:04x}", t.sid));
                } else if t.nump == 0 || st != Sps::Idle {
                    self.flag(Rule::StreamState, t0, format!("ERDY(Stream {}, NumP {}) in {st:?}", t.sid, t.nump));
                } else {
                    self.sp[e] = Sps::Start(t.sid);
                }
            }
            _ => {}
        }
    }

    /// End of a GET_DESCRIPTOR(Configuration) data stage: rules `U3-D1`..`U3-D4` on the bytes the device returned (9.4.3: the device returns min(wLength, size of the descriptor set)).
    /// The control transfer of the firmware status ECN has ended (the next SETUP or the host's STATUS): the device answered it as the revision says (rule `U3-X11`).
    fn end_fw(&mut self, t0: u64) {
        let Some(f) = self.fw.take() else { return };
        let has = self.cfg.rev.has(Ecn::FwUpdate);
        let what = ["GET_FW_STATUS", "SET_FW_STATUS", "GET_DESCRIPTOR(BOS)"][f.kind as usize];
        if f.kind == 2 {
            // the BOS descriptor: its device capabilities (9.6.2); the FWStatus capability, type 11H, exists from the ECN on (reserved at R1.0)
            let d = &f.data;
            if f.stalled || d.len() < 5 || d[1] != 0x0f || (f.wlength as usize) < u16::from_le_bytes([d[2], d[3]]) as usize {
                return;
            }
            let mut pos = d[0] as usize;
            while pos + 3 <= d.len() {
                let l = d[pos] as usize;
                if l < 3 || pos + l > d.len() {
                    return;
                }
                if d[pos + 1] == 0x10 && d[pos + 2] == 0x11 {
                    if !has {
                        self.flag(Rule::FwStatus, t0, "a BOS descriptor with a capability of type 11H (reserved in R1.0)".into());
                    } else if l != 8 || d[pos + 3] != 1 || d[pos + 5..pos + 8] != [0, 0, 0] || d[pos + 4] & 0xfc != 0 {
                        self.flag(Rule::FwStatus, t0, format!("FWStatus capability {:02x?} (8 bytes, bcdDescriptorVersion 1, bmAttributes bits 2..31 zero)", &d[pos..pos + l]));
                    }
                }
                pos += l;
            }
            return;
        }
        let answered = !f.stalled;
        let well_formed = if f.kind == 0 {
            f.windex == 0 && ((f.wvalue == 0 && f.wlength == 1) || (f.wvalue == 1 && f.wlength == 32))
        } else {
            f.windex == 0 && f.wlength == 0 && f.wvalue <= 1
        };
        if !has && answered {
            self.flag(Rule::FwStatus, t0, format!("{what} answered, not STALLed (request code reserved in R1.0)"));
        } else if has && answered && !well_formed {
            self.flag(Rule::FwStatus, t0, format!("{what} with wValue {:04x} wIndex {:04x} wLength {} answered, not STALLed", f.wvalue, f.windex, f.wlength));
        } else if has && answered && f.kind == 0 {
            if f.data.len() != f.wlength as usize {
                self.flag(Rule::FwStatus, t0, format!("{what} answered with {} bytes for wLength {}", f.data.len(), f.wlength));
            } else if f.wvalue == 0 && f.data[0] > 1 {
                self.flag(Rule::FwStatus, t0, format!("GET_FW_STATUS update state {:02x} (00H disallowed, 01H allowed)", f.data[0]));
            }
        }
    }

    fn end_cfg_get(&mut self, t0: u64) {
        let Some((wlen, data, _)) = self.cfg_get.take() else { return };
        if data.len() < 4 {
            return;
        }
        let total = u16::from_le_bytes([data[2], data[3]]);
        let want = wlen.min(total) as usize;
        if data.len() != want {
            self.flag(Rule::DescTotalLength, t0, format!("wTotalLength {total} but the device returned {} bytes for wLength {wlen}", data.len()));
            return;
        }
        if wlen < total {
            return; // a partial read (the host's first look at the 9 byte header): the structure is not complete
        }
        // walk the descriptors by bLength: the lengths add up to wTotalLength exactly
        let mut descs: Vec<&[u8]> = Vec::new();
        let mut pos = 0usize;
        while pos < data.len() {
            let l = data[pos] as usize;
            if l < 2 || pos + l > data.len() {
                self.flag(Rule::DescTotalLength, t0, format!("descriptor at offset {pos} has bLength {l} (set of {} bytes)", data.len()));
                return;
            }
            descs.push(&data[pos..pos + l]);
            pos += l;
        }
        let ty = |d: &[u8]| d.get(1).copied().unwrap_or(0);
        if descs.first().map(|d| ty(d)) != Some(2) || descs[0].len() < 9 {
            return;
        }
        let mut ifs: Vec<u8> = Vec::new();
        for d in descs.iter().filter(|d| ty(d) == 4 && d.len() >= 9) {
            if !ifs.contains(&d[2]) {
                ifs.push(d[2]);
            }
        }
        if ifs.len() != descs[0][4] as usize {
            self.flag(Rule::DescNumInterfaces, t0, format!("bNumInterfaces {} but {} interfaces are described", descs[0][4], ifs.len()));
        }
        for i in 1..descs.len() {
            if ty(descs[i]) == 4 && descs[i].len() >= 9 {
                let want = descs[i][4] as usize;
                let n = descs[i + 1..].iter().take_while(|d| ty(d) != 4).filter(|d| ty(d) == 5).count();
                let at_end = descs[i + 1..].iter().all(|d| ty(d) != 4);
                if n < want && at_end && data.len() == wlen as usize {
                    // The set ends inside the endpoint list of its last interface and the data stage filled wLength exactly (the host asked for wTotalLength bytes and
                    // got them), so the end of the set is where the host cut it, not where the device ended it (a data stage shorter than wLength ends with the device's
                    // set, 9.4.3). 9.4.3: the request returns the interface descriptors "and endpoint descriptors for all of the interfaces", 9.6.3: wTotalLength covers
                    // all descriptors returned for the configuration; a set that stops short of the endpoints its own interface descriptor declares is cut by
                    // wTotalLength (U3-D1). A count mismatch seen with the device's own end of data, or before the next interface begins, or with too many endpoint
                    // descriptors stays U3-D3. Defined here: a cut set alone cannot tell this from a count that is too large; the longer read of the data stage can.
                    self.flag(Rule::DescTotalLength, t0, format!("wTotalLength {total} ends the set after {n} of the {want} endpoint descriptors of interface {} alternate {}", descs[i][2], descs[i][3]));
                } else if n != want {
                    self.flag(Rule::DescNumEndpoints, t0, format!("interface {} alternate {}: bNumEndpoints {want} but {n} endpoint descriptors follow", descs[i][2], descs[i][3]));
                }
            }
            if ty(descs[i]) == 5 && !descs.get(i + 1).is_some_and(|n| ty(n) == 0x30 && n.len() == 6) {
                self.flag(Rule::DescCompanion, t0, format!("endpoint descriptor {i} (address {:02x}) is not followed by an Endpoint Companion descriptor", descs[i].get(2).copied().unwrap_or(0)));
            }
            if ty(descs[i]) == 0x30 && ty(descs[i - 1]) != 5 {
                self.flag(Rule::DescCompanion, t0, format!("Endpoint Companion descriptor {i} does not follow an endpoint descriptor"));
            }
            if ty(descs[i]) == 5 && descs[i].len() >= 7 {
                if let Some(c) = descs.get(i + 1).filter(|n| ty(n) == 0x30 && n.len() == 6) {
                    if let Some(why) = ep_size_fault(descs[i], c) {
                        self.flag(Rule::DescEpSize, t0, format!("endpoint descriptor {i} (address {:02x}): {why}", descs[i][2]));
                    }
                }
            }
        }
    }

    /// The Device OUT Stream Protocol State Machine on the line (8.12.1.4.3, Figures 8-41, 8-42): a data packet of the host on a bulk OUT stream endpoint.
    fn stream_out_dp(&mut self, t0: u64, d: &Dph) {
        let e = (d.ep & 15) as usize;
        let st = self.so[e];
        self.so_last_seq[e] = d.seq;
        match d.sid {
            SID_PRIME | SID_NOSTREAM => {
                let name = if d.sid == SID_PRIME { "Prime" } else { "NoStream" };
                if d.len != 0 || d.pp {
                    self.flag(Rule::StreamOutFields, t0, format!("DP({name}) with {} data bytes and PP {}: a zero-length data packet with PP 0", d.len, d.pp));
                }
                match (d.sid, st) {
                    (SID_PRIME, Spo::Disabled | Spo::Idle | Spo::Start(_)) => self.so[e] = Spo::Prime,
                    (SID_NOSTREAM, Spo::Start(_)) => self.so[e] = Spo::StartEnd,
                    _ => self.flag(Rule::StreamOutState, t0, format!("DP({name}) in {st:?}")),
                }
            }
            s if (1..=SID_MAX).contains(&s) => {
                match st {
                    Spo::Idle | Spo::Start(_) => self.so[e] = Spo::Move(s),
                    Spo::Move(c) if c == s => {}
                    _ => self.flag(Rule::StreamOutState, t0, format!("DP(Stream {s}) in {st:?}")),
                }
                if matches!(self.so[e], Spo::Move(_)) {
                    self.so_q[e].push((d.seq, d.pp));
                }
            }
            s => self.flag(Rule::StreamId, t0, format!("data packet with Stream ID {s:04x} on stream OUT endpoint {e}")),
        }
    }

    /// A DPH with the Deferred bit (a hub deferred the packet: the port it leads to is in U1 / U2; no payload follows): Deferred Prime Pipe / Idle (8.12.1.4.3.1, .4, .5) or an exit from Move Data.
    fn on_deferred(&mut self, dir: usize, t0: u64, dph: &Dph) {
        if !self.cfg.hub {
            self.flag(Rule::DeferredBit, t0, "Deferred bit set in a link with no hub (only a hub may set it, 8.3)".into());
        }
        let e = (dph.ep & 15) as usize;
        if dir == 0 && !dph.dir_in && self.cfg.stream_out_eps >> e & 1 == 1 {
            self.so[e] = Spo::Idle;
            self.so_q[e].clear();
        }
    }

    /// A TP of the device on a bulk OUT stream endpoint.
    fn stream_out_tp(&mut self, t0: u64, t: &Tp) {
        let e = (t.ep & 15) as usize;
        let st = self.so[e];
        let valid = |s: u16| (1..=SID_MAX).contains(&s);
        match t.sub {
            SUB_NRDY => match (st, t.sid) {
                (Spo::Prime, SID_PRIME) | (Spo::StartEnd, SID_NOSTREAM) => {
                    self.so[e] = Spo::Idle;
                    self.d[0].out_next[e] = Some(self.so_last_seq[e]);
                }
                (Spo::Move(c), s) if s == c => {
                    self.so[e] = Spo::Idle;
                    if !self.so_q[e].is_empty() {
                        self.so_q[e].remove(0);
                    }
                    self.d[0].out_next[e] = Some(self.so_last_seq[e]);
                }
                _ => self.flag(Rule::StreamOutState, t0, format!("NRDY(Stream {:04x}) in {st:?}", t.sid)),
            },
            SUB_ERDY => {
                if !valid(t.sid) {
                    self.flag(Rule::StreamId, t0, format!("ERDY with Stream ID {:04x} on stream OUT endpoint {e}", t.sid));
                } else if t.nump == 0 || st != Spo::Idle {
                    self.flag(Rule::StreamOutState, t0, format!("ERDY(Stream {}, NumP {}) in {st:?}", t.sid, t.nump));
                } else {
                    self.so[e] = Spo::Start(t.sid);
                }
            }
            SUB_ACK => match st {
                Spo::Move(c) if t.sid == c => {
                    let Some(&(seq, pp)) = self.so_q[e].first() else {
                        self.flag(Rule::StreamOutState, t0, "ACK TP in Move Data with no data packet to acknowledge".into());
                        return;
                    };
                    self.so_q[e].remove(0);
                    if t.rty {
                        // the host shall send the packet again (a retry never exits Move Data: NumP > 0)
                        if t.nump == 0 || t.seq != seq {
                            self.flag(Rule::StreamOutFields, t0, format!("ACK with Retry, NumP {} and sequence number {} for a packet with sequence number {seq}", t.nump, t.seq));
                        }
                        if t.nump == 0 {
                            self.so[e] = Spo::Idle;
                        }
                    } else {
                        if t.seq != (seq + 1) & 31 {
                            self.flag(Rule::StreamOutFields, t0, format!("ACK sequence number {} after a packet with sequence number {seq}", t.seq));
                        }
                        if t.nump == 0 || !pp {
                            self.so[e] = Spo::Idle;
                        }
                    }
                }
                Spo::Move(_) => self.flag(Rule::StreamOutState, t0, format!("ACK(Stream {:04x}) in {st:?}: all packets of Move Data carry CStream", t.sid)),
                // a payload error in DP(Prime) / DP(NoStream): ACK with Retry and NumP > 0, the state does not change (8.12.1.4.3.1, .5)
                _ if t.rty && t.nump > 0 && (t.sid == SID_PRIME || t.sid == SID_NOSTREAM) => {}
                _ => self.flag(Rule::StreamOutState, t0, format!("ACK(Stream {:04x}) in {st:?}", t.sid)),
            },
            _ => {}
        }
    }

    /// Isochronous and stream rules for a data packet.
    fn iso_stream_dp(&mut self, dir: usize, t0: u64, d: &Dph) {
        let e = (d.ep & 15) as usize;
        if dir == 0 && !d.dir_in && !d.setup && self.cfg.iso_out_eps >> e & 1 == 1 {
            let mut want = self.iso_out_open[e].unwrap_or(0);
            if d.seq == 0 && self.iso_out_open[e].is_some() {
                self.flag(Rule::IsoOutLpf, t0, format!("the previous service interval of OUT endpoint {e} was not closed by a data packet with LPF 1"));
                want = 0;
            }
            if d.seq != want {
                self.flag(Rule::IsoOutSeq, t0, format!("isochronous OUT data packet with sequence number {}, expected {want}", d.seq));
            }
            let mps = self.cfg.iso_mps;
            if d.len > mps || (!d.eob && d.len != mps) {
                self.flag(Rule::IsoOutLpf, t0, format!("isochronous OUT data packet of {} bytes with LPF {} (MaxPacketSize {mps})", d.len, d.eob));
            }
            self.iso_out_open[e] = if d.eob { None } else { Some((d.seq + 1) & 31) };
            return;
        }
        if dir == 0 && !d.dir_in && !d.setup && self.cfg.stream_out_eps >> e & 1 == 1 {
            return self.stream_out_dp(t0, d);
        }
        if dir != 1 || !d.dir_in {
            return;
        }
        if self.cfg.iso_eps >> e & 1 == 1 {
            let want = self.iso_open[e].unwrap_or(0);
            if d.seq != want {
                self.flag(Rule::IsoSeq, t0, format!("isochronous data packet with sequence number {}, expected {want}", d.seq));
            }
            let mps = self.cfg.iso_mps;
            if d.len > mps || (!d.eob && d.len != mps) {
                self.flag(Rule::IsoLpf, t0, format!("isochronous data packet of {} bytes with LPF {} (MaxPacketSize {mps})", d.len, d.eob));
            }
            self.iso_open[e] = if d.eob { None } else { Some((d.seq + 1) & 31) };
            if let Some((_, n, got)) = self.iso_ack[e].as_mut() {
                *got += 1;
                if *got > *n {
                    let (g, n) = (*got, *n);
                    self.flag(Rule::IsoBurst, t0, format!("data packet {g} of ep {e} for an ACK TP with NumP {n}"));
                    if let Some(a) = self.iso_ack[e].as_mut() {
                        a.2 = a.1;
                    }
                }
            }
            if d.eob {
                self.iso_ack[e] = None;
            }
            return;
        }
        if self.cfg.stream_eps >> e & 1 == 1 {
            let valid = (1..=SID_MAX).contains(&d.sid);
            if !valid {
                self.flag(Rule::StreamId, t0, format!("data packet with Stream ID {:04x} on stream endpoint {e}", d.sid));
            } else {
                match self.sp[e] {
                    Sps::Move(c) if c == d.sid => {}
                    st => self.flag(Rule::StreamState, t0, format!("data packet of Stream {} in {st:?}", d.sid)),
                }
            }
        } else if d.sid != 0 {
            self.flag(Rule::StreamId, t0, format!("Stream ID {:04x} in a data packet of ep {e}, an endpoint without streams", d.sid));
        }
    }

    /// A device response (TP or data packet) to the oldest host request: within 400 ns of the request's last symbol.
    fn respond(&mut self, t0: u64, _kind: u8) {
        while let Some(r) = self.d[0].reqs.front() {
            if t0.saturating_sub(r.start) > self.k(us(30)) {
                self.d[0].reqs.pop_front();
            } else {
                break;
            }
        }
        if let Some(r) = self.d[0].reqs.pop_front() {
            if t0 > r.t1 && t0 - r.t1 > self.k(200) + self.cfg.resp_extra_ns * 1000 / self.tick_ps() {
                self.flag(Rule::ResponseTime, t0, format!("device response {} ns after the request (request ticks {}..{}, response at {}, kind {_kind})", (t0 - r.t1) * 2, r.start, r.t1, t0));
            }
        }
    }

    /// Evaluate timeouts at time `t`.
    pub fn advance(&mut self, t: u64) {
        self.now = t;
        for dir in 0..2 {
            if self.d[dir].phase == Ph::Active {
                // a LAU sender sends nothing more until its PM_ENTRY_TIMER (8 us, 16 us in x2 operation, +50 %) ran out (7.2.4.2.3): no keep-alive is due
                let lau_wait = self.pm2_lau_wait(dir, ps_of(t, self.tick_ps()));
                if t > self.d[dir].last_act + self.k(7500) && !lau_wait {
                    let la = self.d[dir].last_act;
                    self.flag(Rule::LinkAlive, t, format!("no link command or packet from the {} port for {} us", ["downstream", "upstream"][dir], (t - la) / 500));
                    self.d[dir].last_act = t;
                }
                if !self.d[dir].portcap && !self.d[dir].portcap_flagged && t > self.d[dir].entry_t + self.cfg.portcap_timeout && self.d[dir].entry_t != 0 {
                    self.d[dir].portcap_flagged = true;
                    self.flag(Rule::PortConfigTime, t, "no Port Capability LMP within 20 ms of entering U0".into());
                }
                if let Some((_, tg)) = self.d[dir].go {
                    // an answered request (LAU seen, LPMA lost on the way) is not a missing LAU / LXU
                    if t > tg + self.k(2400 * self.pm_factor()) && self.d[1 - dir].lau_t.is_none() {
                        self.d[dir].go = None;
                        self.flag(Rule::PmHandshake, t, "no LAU / LXU within PM_LC_TIMER".into());
                    }
                }
                if dir == 0 && !self.d[0].itp_flagged && self.d[0].last_itp.is_none() && t > self.d[0].u0_t + self.k(us(250) + 200) && self.d[0].u0_t != 0 {
                    self.d[0].itp_flagged = true;
                    self.flag(Rule::ItpInterval, t, "no ITP within 250 us of entering U0".into());
                }
                if dir == 0 {
                    if let Some(p) = self.d[0].last_itp {
                        if t > p + self.k(us(125) + 4000 + 500) && !self.d[0].itp_flagged {
                            self.d[0].itp_flagged = true;
                            self.flag(Rule::ItpInterval, t, "ITP missing for a bus interval".into());
                        }
                    }
                }
                if let Some(&a) = self.d[1 - dir].ack_q.front() {
                    // header packets of the other direction awaiting LGOOD / LBAD from this port
                    if t > a + self.t_dhp() * 2 && self.d[1 - dir].lbad_t.is_none() && self.d[dir].phase == Ph::Active {
                        self.d[1 - dir].ack_q.pop_front();
                        self.flag(Rule::AckLatency, t, "header packet never acknowledged".into());
                    }
                }
            }
        }
        if let Some((_, t10)) = self.exit_t10 {
            let lim = if self.ux == Some(UxK::U3) { self.k(ms(10)) } else { self.k(ms(2)) };
            if t > t10 + lim {
                self.exit_t10 = None;
                self.flag(Rule::ExitResponse, t, "no LFPS answer to the exit burst".into());
            }
        }
    }

    /// End of run: close open bursts and evaluate timeouts at `t`.
    pub fn finish(&mut self, t: u64) {
        for dir in 0..2 {
            // a burst still running at the end of the run is not evaluated (its length is not known)
            self.d[dir].lfps_start = None;
        }
        self.advance(t);
    }

    /// Feed one item of direction `dir` observed at `t_ps` picoseconds (the checker's time base is the picosecond; its working unit is the tick of the line rate it currently believes in).
    pub fn feed_ps(&mut self, dir: usize, t_ps: u64, it: LineItem) {
        if self.cfg.compliance && self.cfg.auto && dir == 1 && self.comp.entered {
            // Compliance Mode runs CP0..CP8 at 5 GT/s and CP9..CP16 at 10 GT/s (Table 6-14): the line rate follows the patterns
            match it {
                LineItem::Sym2(_) | LineItem::Sym22(..) | LineItem::Sym22One(..) | LineItem::Pat(_) | LineItem::PatBits(..) | LineItem::PatBits22(..) if !self.cfg.gen2 => self.set_gen2(true, t_ps),
                LineItem::Code(_) | LineItem::Code2(_) if self.cfg.gen2 => self.set_gen2(false, t_ps),
                _ => {}
            }
        }
        if matches!(it, LineItem::Code(_) | LineItem::Sym2(_) | LineItem::Code2(_) | LineItem::Sym22(..) | LineItem::Sym22One(..)) {
            self.pre_symbol(t_ps);
            self.neg[dir].lbpm = false;
            self.neg[dir].prev_start = None;
            self.sym_spacing(dir, t_ps);
            self.pm2_symbol(dir, t_ps);
        }
        if !self.bh_pend.is_empty() {
            self.bh_expire(dir, t_ps);
        }
        let t = t_ps / self.tick_ps();
        self.feed_inner(dir, t, it);
    }

    /// A channel corrupted the block header(s) of the block that starts at `t_ps` on the line `into` (0 = downstream, the host's transmit direction; `mask` as in `Item::Sym2Bh`; `assoc`:
    /// the receiving PHY associates BH0 and BH1). The checker then judges the receiver's reaction (`U3-W6`): Gen 2x1 an uncorrectable header, Gen 2x2 two invalid headers or (without
    /// association) one invalid header: a TS1 ordered set from the receiver within 1024 symbols; a corrected header: none.
    pub fn declare_bh_error(&mut self, into: usize, t_ps: u64, mask: u8, assoc: bool) {
        let (e0, e1) = (mask & 3, (mask >> 2) & 3);
        let expect = if self.cfg.x2 { e0 == 2 && e1 == 2 || (e0 == 2 || e1 == 2) && !assoc } else { e0 == 2 };
        self.bh_pend.push(BhPend { rx: 1 - into, t_ps, expect, done: false });
    }

    fn bh_expire(&mut self, dir: usize, t_ps: u64) {
        let w = BH_WINDOW * self.tick_ps();
        for i in 0..self.bh_pend.len() {
            let p = &self.bh_pend[i];
            if p.done || p.rx != dir || t_ps <= p.t_ps + w {
                continue;
            }
            let (expect, t0) = (p.expect, p.t_ps);
            self.bh_pend[i].done = true;
            if expect {
                self.flag(Rule::BhRecovery, t_ps / self.tick_ps(), format!("no Recovery (TS1) within {BH_WINDOW} symbols of the uncorrectable block header error at {t0} ps"));
            }
        }
    }

    fn bh_ts1(&mut self, dir: usize, t: u64) {
        for i in 0..self.bh_pend.len() {
            let p = &self.bh_pend[i];
            if p.done || p.rx != dir || t * self.tick_ps() < p.t_ps {
                continue;
            }
            let (expect, t0) = (p.expect, p.t_ps);
            self.bh_pend[i].done = true;
            if !expect {
                self.flag(Rule::BhRecovery, t, format!("Recovery (TS1) after the block header error at {t0} ps that the PHY corrects (7.3.12, 7.3.13)"));
            }
        }
    }

    /// End of run at `t_ps`.
    pub fn finish_ps(&mut self, t_ps: u64) {
        for dir in 0..2 {
            self.bh_expire(dir, t_ps);
        }
        let t = t_ps / self.tick_ps();
        self.finish(t);
    }

    /// The line width the checker currently believes in (`true` = two lanes).
    pub fn is_x2(&self) -> bool {
        self.cfg.x2
    }

    /// The line rate the checker currently believes in (`true` = Gen 2x1).
    pub fn is_gen2(&self) -> bool {
        self.cfg.gen2
    }

    /// The group of SKP ordered sets that followed a unit has ended (Gen 1x2, rule `U3-C7`).
    fn end_skp_group(&mut self, dir: usize, t0: u64) {
        let k = std::mem::take(&mut self.d[dir].skp_group);
        if !self.cfg.x2 || self.cfg.gen2 {
            return;
        }
        let n = self.cfg.retimers[dir] as u32;
        let f = if self.cfg.rev.has(Ecn::Skp1x2Count) { 1 + n } else { n };
        if f > 0 && (k % f != 0 || k > 4 * f) {
            self.flag(Rule::SkpCountX2, t0, format!("{k} SKP ordered sets in a row with {n} re-timers (a multiple of {f}, at most {} expected)", 4 * f));
        }
    }

    /// The revision of the specification the link is held to.
    pub fn cfg_rev(&self) -> crate::rev::Rev {
        self.cfg.rev
    }

    /// Change the believed line rate at `t_ps`: the configuration of the other rate (`CheckCfg::alt`) is adopted whole, so scaled limits of a run survive and nothing is
    /// converted. Both directions' state restarts (the ports leave the LFPS-only phase together, README 8.11); violations and counters are kept.
    pub fn set_gen2(&mut self, gen2: bool, t_ps: u64) {
        if self.cfg.gen2 == gen2 {
            return;
        }
        let old_tick = self.tick_ps();
        let rev = self.cfg.rev;
        let Some(mut next) = self.cfg.alt.take() else { return };
        next.alt = Some(Box::new(std::mem::take(&mut self.cfg)));
        self.cfg = *next;
        // the revision the link is held to survives the rate change
        self.cfg.rev = rev;
        if let Some(a) = self.cfg.alt.as_mut() {
            a.rev = rev;
        }
        self.cfg.gen2 = gen2;
        // Compliance Mode keeps its last Ping.LFPS time across the rate change of CP8 -> CP9 and CP16 -> CP0, in ticks of the new rate
        self.comp.ping_end = self.comp.ping_end * old_tick / self.tick_ps();
        // the configuration of the other rate was parked with the width it had then: a new negotiation decides the width afresh (`set_x2`)
        if self.cfg.x2 {
            self.cfg.x2 = false;
            if !gen2 {
                // a Gen 1x2 configuration parked by a fallback: back to the one-lane limits (the width change of `set_x2`)
                self.cfg.skp_limit = 1808;
                self.cfg.scale_ticks(1, 2);
            }
        }
        self.restart(gen2, t_ps);
    }

    /// Both directions' state restarts at `t_ps` after a change of line rate or width (violations and counters are kept).
    fn restart(&mut self, gen2: bool, t_ps: u64) {
        self.d = [Dir::new(gen2, self.cfg.x2), Dir::new(gen2, self.cfg.x2)];
        self.ux = None;
        self.silent_after = None;
        self.lpma_t = None;
        self.warm = None;
        self.warm_echo = None;
        self.warm_echo_end = None;
        self.exit_t10 = None;
        self.pm2.u0(true);
        self.pm2.scr_bit = [false; 2];
        self.pm2.scr_off1 = false;
        self.ping_pend.clear();
        self.sp = [Sps::Disabled; 16];
        self.iso_open = [None; 16];
        self.iso_ack = [None; 16];
        self.iso_out_open = [None; 16];
        self.iso_pinged = [false; 16];
        self.in_fc = [false; 16];
        self.now = t_ps / self.tick_ps();
        self.next_adv = self.now;
    }

    /// Change the believed line width at `t_ps` (Gen 1 only: Gen 2x2 comes with its own striping): the checker's tick is half a lane tick on two lanes, the SKP limit counts lane ticks.
    pub fn set_x2(&mut self, x2: bool, t_ps: u64) {
        if self.cfg.x2 == x2 {
            return;
        }
        self.cfg.x2 = x2;
        if !self.cfg.gen2 {
            self.cfg.skp_limit = if x2 { 1258 } else { 1808 };
            if x2 { self.cfg.scale_ticks(2, 1) } else { self.cfg.scale_ticks(1, 2) }
        }
        let g = self.cfg.gen2;
        self.restart(g, t_ps);
    }

    /// Feed both recorded taps (`(ps, item)` at each sender's own instants) through the encoder in time order; electrical idle is inserted where a tap has a gap
    /// (more than the sender's tick period after its last item). The encoder follows the checker's current line rate, so an inferred switch applies to later items.
    pub fn feed_taps(&mut self, down: &crate::sim::Tap, up: &crate::sim::Tap, end_ps: u64) {
        let mut ev: Vec<(u64, usize, Option<Item>)> = Vec::with_capacity(down.items.len() + up.items.len() + 1024);
        for (dir, tap) in [(0usize, down), (1usize, up)] {
            let mut last: Option<(u64, u64)> = None;
            for (i, &(t, it)) in tap.items.iter().enumerate() {
                if let Some((lt, lp)) = last {
                    if t > lt + lp {
                        ev.push((lt + lp, dir, None));
                    }
                }
                ev.push((t, dir, Some(it)));
                last = Some((t, tap.periods[i]));
            }
            if let Some((lt, lp)) = last {
                ev.push((lt + lp, dir, None));
            }
        }
        ev.sort_by_key(|e| e.0);
        let mut enc = [Encoder::default(), Encoder::default()];
        for (t, dir, it) in ev {
            if matches!(it, Some(Item::Sym(_) | Item::Sym2(..) | Item::Sym2One(..))) {
                self.pre_symbol(t);
            }
            let e = &mut enc[dir];
            e.gen2 = self.cfg.gen2;
            let li = match it {
                Some(it) => e.enc(it),
                None => LineItem::Idle,
            };
            self.feed_ps(dir, t, li);
        }
        self.finish_ps(end_ps);
    }
}

/// Rule `U3-D5` on one endpoint descriptor `e` (Table 9-24) and its companion `c` (Table 9-28): the first illegal combination, if any.
fn ep_size_fault(e: &[u8], c: &[u8]) -> Option<String> {
    let (ty, mps) = (e[3] & 3, u16::from_le_bytes([e[4], e[5]]));
    let (burst, attr) = (c[2], c[3]);
    if burst > 15 {
        return Some(format!("bMaxBurst {burst} above 15"));
    }
    match ty {
        0 if mps != 512 || burst != 0 => Some(format!("control endpoint with wMaxPacketSize {mps} / bMaxBurst {burst}")),
        2 if mps != 1024 => Some(format!("bulk endpoint with wMaxPacketSize {mps}")),
        2 if attr & 0xe0 != 0 || attr & 0x1f > 16 => Some(format!("bulk bmAttributes {attr:02x} (MaxStreams above 16 or reserved bits set)")),
        1 | 3 if burst > 0 && mps != 1024 => Some(format!("bMaxBurst {burst} with wMaxPacketSize {mps} (must be 1024)")),
        1 | 3 if mps > 1024 || (ty == 3 && mps == 0) => Some(format!("wMaxPacketSize {mps} out of range")),
        1 => {
            let (mult, bpi) = (u32::from(attr & 3), u32::from(u16::from_le_bytes([c[4], c[5]])));
            if attr & 0x7c != 0 {
                Some(format!("isochronous bmAttributes {attr:02x} has reserved bits set"))
            } else if mult > 2 || (burst == 0 && mult != 0) {
                Some(format!("Mult {mult} with bMaxBurst {burst}"))
            } else if attr & 0x80 == 0 && bpi > u32::from(mps) * (u32::from(burst) + 1) * (mult + 1) {
                Some(format!("wBytesPerInterval {bpi} exceeds {mps} x {} x {}", burst + 1, mult + 1))
            } else {
                None
            }
        }
        3 if attr != 0 => Some(format!("interrupt bmAttributes {attr:02x} not zero")),
        _ => None,
    }
}
