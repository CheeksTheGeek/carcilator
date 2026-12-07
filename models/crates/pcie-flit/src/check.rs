// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Flit Mode rule checker. Every rule is a named [`Rule`] with a stable ID, a citation into PCIe 6.0 and a one-line text; the
//! catalogue in `docs/ref/pcie-flit/rules.md` is generated from this table and gated by `tests/catalogue.rs`, and every rule has a
//! negative scenario in `tests/negatives.rs` that must report exactly that ID.
//!
//! The checker is a passive monitor. Feed it, per direction (0 = A -> B, 1 = B -> A), every flit **as transmitted**
//! ([`Checker::flit`]), optionally loose TLPs ([`Checker::tlp`]) and the like. From the flit stream it derives everything else: the
//! implicit sequence numbers, which flits are replays, the TLP stream (by cutting the TLPs out of first-time flits), flow control
//! credits (from the partner's InitFC / UpdateFC), the L0p exchange and the bring-up DLLP timing. It never blocks anything and it
//! is deliberately conservative: where it cannot see a state (the partner's receive buffers, the PHY) it does not guess.
//!
//! Rules marked "defined here" in their citation choose a number or a reading the specification leaves open.

use std::collections::HashMap;

use crate::dll::{dec, inc, sub};
use crate::dlp::{Dllp, DlpPayload, FcClass, FcKind, Flit, FlitKind, FlitStatus, L0pCmd, ReplayCmd, l0p_width_lanes};
use crate::fc::{Adv, FcTx, VcAdv, credits_of};
use crate::ohc::OhcA;
use crate::stream::{PlacementViolation, Scan, SlotKind, TlpDeframer, scan_violations};
use crate::tlp::{Base, FmTlp};
use crate::typetab::{BaseKind, base_kind, ty, type_info};

macro_rules! rules {
    ($( $v:ident, $id:literal, $cite:literal, $text:literal; )*) => {
        /// A checked rule.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Rule { $( #[doc = $text] $v, )* }
        impl Rule {
            /// Every rule, in catalogue order.
            pub const ALL: &'static [Rule] = &[ $( Rule::$v, )* ];
            /// Stable ID.
            pub fn id(self) -> &'static str { match self { $( Rule::$v => $id, )* } }
            /// Citation into the PCI Express Base Specification Revision 6.0 (section, table, page) or `defined here`.
            pub fn cite(self) -> &'static str { match self { $( Rule::$v => $cite, )* } }
            /// One-line rule text.
            pub fn text(self) -> &'static str { match self { $( Rule::$v => $text, )* } }
        }
    };
}

rules! {
    // ---- Transaction Layer: TLP grammar and header content
    ReservedType, "TL-01", "2.2.1.2 Table 2-5 pp.123-130", "a transmitter uses a Reserved Type[7:0] encoding (the table rows marked Reserved)";
    PayloadLength, "TL-02", "2.2.1.2 grammar p.122, Table 2-5 Data Payload column, Table 2-4", "the data payload has a DW count other than Length (1024 for Length 0), or a payload follows a Type that carries none";
    NopReservedFields, "TL-03", "2.2.1.2 p.122 (all fields other than Type are Reserved for NOP), 2.2.2 (Reserved fields)", "a NOP TLP has a non-zero byte after its Type byte";
    IoNeedsOhcA2, "TL-04", "2.2.5.2 p.152", "an I/O request has no OHC-A2";
    CfgNeedsOhcA3, "TL-05", "2.2.5.2 p.152, 2.2.7.2 p.168", "a Configuration request has no OHC-A3";
    CplNeedsOhcA5, "TL-06", "2.2.9.2 p.199", "a Completion with a status other than Successful or with Lower Address[1:0] other than 00b has no OHC-A5";
    IoCfgShape, "TL-07", "2.2.7.2 Figures 2-41, 2-42 p.169", "an I/O or Configuration request does not have TC = 0 and Length = 1";
    BeFirstZero, "TL-08", "2.2.5.1 p.150 (kept by 2.2.5.2)", "a Memory request of more than 1 DW has First DW BE = 0000b";
    BeLastLen1, "TL-09", "2.2.5.1 p.150 (kept by 2.2.5.2)", "a Memory request of 1 DW has Last DW BE other than 0000b";
    BeLastZero, "TL-10", "2.2.5.1 p.150 (kept by 2.2.5.2)", "a Memory request of more than 1 DW has Last DW BE = 0000b";
    BeNotContiguous, "TL-11", "2.2.5.1 p.151", "a Memory request that is not a QW-aligned 2 DW request and is longer than 1 DW enables non-contiguous bytes";
    OhcBHvReserved, "TL-12", "2.2.1.2 OHC-B p.133", "OHC-B Hints Valid is the Reserved value 10b";
    OhcBReservedBits, "TL-13", "2.2.1.2 OHC-B p.133", "OHC-B carries non-zero Reserved content (PH / ST bits that HV says are not valid)";
    OhcBWrongType, "TL-14", "2.2.1.2 p.133 (OHC-B only for Memory Address Routed Requests)", "OHC-B on a TLP that is not a Memory request";
    IdeNeedsMacTrailer, "TL-15", "2.2.1.2 TS encodings p.131, p.133", "a TLP with OHC-C indicating IDE (Sub-Stream other than 0111b) has TS other than 101b / 110b";
    OhcCReservedNonIde, "TL-16", "2.2.1.2 Segment Rules p.134", "OHC-C on a non-IDE TLP has non-zero Stream ID, PR_Sent_Counter, K or T";
    IdeCplRsv, "TL-17", "2.2.1.2 p.134", "an IDE Completion has the RSV bit Set";
    IdeReqNeedsSegment, "TL-18", "2.2.1.2 Segment Rules p.135", "an IDE Request other than a Configuration Request has the RSV bit Clear";
    PasidReservedWhenInvalid, "TL-19", "2.2.1.2 OHC-A1 / OHC-A4 p.132", "ER or PMR is Set while PV is Clear";
    NwOnlyTranslation, "TL-20", "2.2.1.2 OHC-A1 p.132", "the NW flag is Set on a TLP that is not a Translation Request (Memory Read with AT = 01b)";
    DsvClearSegment, "TL-21", "2.2.1.2 Segment Rules p.135, 2.2.8 p.172", "a Destination Segment other than 00h with DSV Clear";
    RootPortCfgDsv, "TL-22", "2.2.1.2 Segment Rules p.135", "a Configuration request from a Root Port has no OHC-A3 with DSV Set";
    OhcEOrder, "TL-23", "2.2.11 p.204", "OHC-E is not populated in order from the first DW (an entry follows a No Entry DW)";
    OhcENotSmallest, "TL-24", "2.2.11 p.204", "a larger OHC-E than needed is used (E2 with one entry, E4 with two or fewer)";
    OhcEReservedCode, "TL-25", "2.2.11 p.204", "OHC-E byte 0 bits 7:4 hold a Reserved code (0010b..1111b)";
    EcrcMismatch, "TL-26", "2.7.1 pp.253-254", "TS = 001b but the trailer is not the ECRC of the TLP";
    IntxTc0, "TL-27", "2.2.8.1 p.173", "an Assert_INTx / Deassert_INTx message does not use TC0";
    MalformedTlpBytes, "TL-28", "2.2.1.2 grammar p.122, 2.2.10.1 p.199", "raw TLP bytes do not decode (prefix without a header, truncated, size mismatch)";
    // ---- placement in flits
    TooManyTlpsInHalf, "PL-01", "4.2.3.4.1 p.357", "more than 8 non-NOP TLPs, partial ones included, in a flit half";
    NopRunShort, "PL-02", "4.2.3.4.1 p.357", "a NOP run stopped before the next 4 DW aligned boundary or the flit boundary";
    SuffixAfterNop, "PL-03", "2.2.1.2 Table 2-5 p.128", "a Local Suffix directly follows a NOP";
    TlpAfterStatus, "PL-04", "4.2.3.4.1 p.357", "a TLP follows the TLP that Flit_Status nullified or poisoned in the same flit; only NOP TLPs may";
    // ---- Data Link Layer: flits, sequence numbers, replay
    IdleFlitContent, "DL-01", "4.2.3.4.2 Table 4-16 p.360", "an IDLE flit does not carry NOP TLPs in all 236 bytes and a NOP2 DLLP";
    NopFlitTlBytes, "DL-02", "4.2.3.4.2 Table 4-16 p.360", "a NOP flit carries a portion of a non-NOP TLP";
    PayloadFlitNeedsTlp, "DL-03", "4.2.3.4.2 Table 4-16 p.360", "a Payload flit carries no portion of a non-NOP TLP";
    PayloadSeqZero, "DL-04", "4.2.3.4.2 Table 4-16 p.360, 4.2.3.4.2.1 Flit Sequence Number Rules p.366", "a Payload flit with Replay Command 00b has Flit Sequence Number 0";
    NopExplicitSeq, "DL-05", "4.2.3.4.2 Table 4-16, 4.2.3.4.2.1 p.366", "an Explicit Sequence Number NOP flit does not carry NEXT_TX_FLIT_SEQ_NUM - 1 (1023 before any payload flit)";
    ReservedFlitUsage, "DL-06", "4.2.3.4.2 Table 4-17 p.360", "a transmitter uses a Reserved Flit Usage";
    ReservedFlitStatus, "DL-07", "4.2.3.4.2 Table 4-19 p.362", "a transmitter uses the Reserved Flit_Status 11b";
    PriorPayloadBit, "DL-08", "4.2.3.4.2 Table 4-17 p.360", "Prior Flit was Payload does not reflect whether the previous flit transmitted was a Payload flit";
    SeqGap, "DL-09", "4.2.3.4.2.1 Flit Sequence Number Rules p.366", "a new Payload flit does not carry the next sequence number (1023 rolls over to 1)";
    ReplayStart, "DL-10", "4.2.3.4.2.1.2 Flit Replay Transmit Rules p.370", "a replay does not begin on an Explicit Sequence Number flit that follows a non-explicit flit";
    HandshakeRhythm, "DL-11", "4.2.3.4.2.1.2 Flit Replay Command Rules p.369", "in the Sequence Number Handshake Phase the transmitter did not alternate three Explicit Sequence Number flits and one Ack / Nak flit";
    ExplicitRunLength, "DL-12", "4.2.3.4.2.1.3 p.370", "in the Normal Flit Exchange Phase an Explicit Sequence Number run was not exactly three flits (up to six after a replay timeout reset)";
    NakRunLength, "DL-13", "4.2.3.4.2.1.3 p.370", "a Nak was sent fewer than three consecutive times";
    AckBeyondSent, "DL-14", "4.2.3.4.2.1.4 p.372", "an Ack / Nak acknowledges a flit that the partner has not sent";
    TlpBeforeFcInit, "DL-15", "3.4.1 p.270, 4.2.3.4.2.1.2 p.369", "a Payload flit was sent before the Port received all six InitFC1 DLLPs of VC0";
    IdleAfterNonIdle, "DL-16", "4.2.3.4.2 p.359", "an IDLE flit follows a non-IDLE flit while the Link is in L0";
    NewFlitDuringReplay, "DL-17", "4.2.3.4.2.1 REPLAY_IN_PROGRESS Rules p.367", "a new Payload flit was sent while a replay was in progress";
    ReplayOrder, "DL-18", "4.2.3.4.2.1.7 Rule 0 p.380", "replayed flits are not in consecutive increasing sequence order";
    ReplayTlBytes, "DL-19", "4.2.3.4.2.1 Transmitter Rules p.366", "a replayed flit carries TLP bytes different from the original transmission";
    ReplayStatus, "DL-20", "3.6.2.3 p.300, 4.2.3.4.2.1 p.367", "a replayed flit carries a Flit_Status different from the original";
    MaxUnacked, "DL-21", "4.2.3.4.2.1 MAX_UNACKNOWLEDGED_FLITS p.367", "a new Payload flit was sent with more than MAX_UNACKNOWLEDGED_FLITS flits outstanding";
    ReservedDllpType, "DL-22", "3.5 Table 3-4 p.279, 3.6.2.3 p.300", "a transmitter sent a Reserved or Non-Flit Mode DLLP type";
    // ---- flow control
    InitFcOrder, "FC-01", "3.4.1 p.271", "the InitFC DLLPs of a VC were not sent in the order dedicated P, NP, Cpl, shared P, NP, Cpl";
    InitFcInterval, "FC-02", "3.4.1 pp.271, 273 (34 us)", "an InitFC DLLP of a VC was not repeated within 34 us";
    AdvEncoding, "FC-03", "3.4.1 Table 3-2 p.271-272", "the credit advertisement of a VC breaks Table 3-2 (value 0 with a finite scale, Merged outside shared Completions, scale 00b with credits, infinite shared with finite dedicated)";
    ZeroSharedVc0, "FC-04", "3.4.1 Table 3-2 note 7 p.272", "Zero shared credits advertised for Posted or Non-Posted on VC0";
    UpdateInfiniteNonZero, "FC-05", "2.6.1 p.240", "an UpdateFC / Optimized_Update_FC carries non-zero credit fields for a credit type advertised as infinite";
    UpdateScaleMismatch, "FC-06", "2.6.1 p.240", "the HdrScale / DataScale of an UpdateFC differs from the one advertised at initialisation";
    CreditLimitRegress, "FC-07", "2.6.1.1 CREDIT_LIMIT p.244", "an UpdateFC moves a credit limit backwards (credits withdrawn)";
    UpdateInterval, "FC-08", "4.2.3.4.2 p.362", "no UpdateFC DLLP for a VC within 10 us";
    TxGateShared, "FC-09", "2.6.1.1 Equations 2-7, 2-8 p.245", "a TLP without the Dedicated prefix was sent although the shared credits did not permit it";
    TxGateDedicated, "FC-10", "2.6.1.1 Equations 2-10, 2-11 pp.245-246", "a TLP marked as using dedicated credits was sent although the dedicated credits did not permit it";
    // ---- L0p
    L0pResponseLate, "LP-01", "4.2.6.7 p.446", "an L0p Ack / Nak was sent later than 1 us after the request (plus the link latency)";
    L0pEarlyRerequest, "LP-02", "4.2.6.7 p.446", "a new L0p request was sent before the previous one was answered or 2 us elapsed";
    L0pSpacing, "LP-03", "4.2.6.7 p.447", "a new L0p request was sent less than 1 us after the last resize completed";
    L0pDownsizeHwDisable, "LP-04", "4.2.6.7 p.446", "a down-size L0p request was sent while Hardware Autonomous Width Disable is set";
    L0pNakPriority, "LP-05", "4.2.6.7 p.446", "a high priority L0p request was Nak'ed";
    L0pNakNotDownsize, "LP-06", "4.2.6.7 p.446", "an L0p request that is not for a lower width than the current width was Nak'ed";
    L0pArbitration, "LP-07", "4.2.6.7 p.446", "the Port that lost the arbitration of simultaneous L0p requests did not Ack the winner";
    L0pRespPayload, "LP-08", "4.2.6.7 Table 4-44 p.448", "the Response Payload of an L0p Ack / Nak differs from the width of the request";
    L0pWidthIllegal, "LP-09", "4.2.6.7 p.445, Table 4-44", "an L0p request for a reserved width, a width above the configured width or the current width";
    L0pResponseWithoutRequest, "LP-10", "4.2.6.7 p.446", "an L0p Ack / Nak without an outstanding request";
    L0pReservedEncoding, "LP-11", "4.2.6.7.1 Table 4-44 p.449", "a transmitter sent a Link Management DLLP with a reserved Link Mgmt Type, L0p.Cmd or width";
    L0pNotNegotiated, "LP-12", "4.2.6.7 p.445", "an L0p DLLP was sent although L0p was not negotiated (Flit Mode and the L0p capability bits)";
    // ---- negotiation
    FeatureInterval, "NG-01", "3.3 p.269 (34 us)", "no Data Link Feature DLLP within 34 us while in DL_Feature";
    ScaledFcClearInFm, "NG-02", "3.3 Table 3-1 p.269", "Scaled Flow Control is Clear in the Feature Supported field of a Flit Mode Port";
    FeatureAckPremature, "NG-03", "3.3 p.269", "Feature Ack was Set before a Data Link Feature DLLP was received";
    FeatureSupportedChanged, "NG-04", "3.3 p.269", "the Feature Supported field changed while in DL_Feature";
}

/// One reported violation.
#[derive(Clone, Debug)]
pub struct Violation {
    /// The rule.
    pub rule: Rule,
    /// Direction (0 = A -> B, 1 = B -> A) or `None` for TLP-only calls.
    pub dir: Option<usize>,
    /// Time in ns (monitor time) when it was seen.
    pub at_ns: u64,
    /// Detail text.
    pub detail: String,
}

/// Checker configuration.
#[derive(Clone, Debug)]
pub struct CheckerConfig {
    /// The transmitter of direction `d` is a Root Port (TL-22).
    pub root_port: [bool; 2],
    /// MAX_UNACKNOWLEDGED_FLITS (DL-21).
    pub max_unacknowledged_flits: u16,
    /// L0p was negotiated (LP-12).
    pub l0p_enabled: bool,
    /// Hardware Autonomous Width Disable of the transmitter of direction `d` (LP-04).
    pub hw_autonomous_width_disable: [bool; 2],
    /// One-way link latency in ns, added to the L0p response deadline (the monitor sits at the transmit pins).
    pub link_latency_ns: u64,
    /// Configured link width for L0p.
    pub configured_width: u8,
    /// The Base Specification revision whose rules are reported (default 6.0: every rule, as before the setting existed). Flit Mode exists
    /// from 6.0, so below it only the rules whose text is the same in the non-Flit TLP (byte enables, ECRC, INTx on TC0) remain. The raw
    /// `violations` stay complete; [`Checker::rules_hit`], [`Checker::count`] and [`Checker::reported`] follow the revision.
    pub spec_rev: pcie_rev::SpecRev,
}

impl Default for CheckerConfig {
    fn default() -> Self {
        CheckerConfig { root_port: [false; 2], max_unacknowledged_flits: 511, l0p_enabled: true, hw_autonomous_width_disable: [false; 2], link_latency_ns: 0, configured_width: 16, spec_rev: pcie_rev::SpecRev::V6_0 }
    }
}

const INIT_INTERVAL_NS: u64 = 34_000;
const UPDATE_INTERVAL_NS: u64 = 10_000;
const FEATURE_INTERVAL_NS: u64 = 34_000;
const L0P_RESPONSE_NS: u64 = 1_000;
const L0P_TIMEOUT_NS: u64 = 2_000;
const L0P_SPACING_NS: u64 = 1_000;
const L0P_AFTER_REMOTE_ACK_NS: u64 = 2_000;
const L0P_SIMULTANEOUS_NS: u64 = 100;

/// `a <= b` on the 1023 ring (b is at most 511 ahead of a).
fn ring_le(a: u16, b: u16) -> bool {
    sub(b, a) <= 511
}

fn shift_of(scale: u8) -> u32 {
    match scale & 3 {
        2 => 2,
        3 => 4,
        _ => 0,
    }
}

#[derive(Default)]
struct DirState {
    prev_payload: Option<bool>,
    seen_non_idle: bool,
    // sequence tracking
    impl_seq: u16,
    max_sent: Option<u16>,
    explicit_run: u32,
    prev_explicit: bool,
    nak_run: u32,
    nak_cmd: Option<ReplayCmd>,
    last_nak: Option<ReplayCmd>,
    /// a Selective Nak was seen since the last Ack: the replay type the sender acted on is ambiguous (Nak Schedule 7, Replay Rule 2)
    sel_seen: bool,
    lenient: bool,
    replay_next: Option<u16>,
    retry: HashMap<u16, ([u8; 236], FlitStatus)>,
    deframer: TlpDeframer,
    /// highest flit the partner acknowledged
    acked: Option<u16>,
    // handshake
    hs_active: bool,
    hs_run: u32,
    hs_explicit: u32,
    hs_ack: u32,
    partner_explicit_seen: bool,
    // FC
    init_cursor: HashMap<(u8, bool), usize>,
    init_last: HashMap<(u8, bool, usize), u64>,
    adv_seen: HashMap<u8, [Option<(Adv, Adv)>; 6]>,
    update_last: HashMap<u8, u64>,
    limit_last: HashMap<(u8, usize, bool), (u32, u32)>,
    /// credits this direction's transmitter may use: built from the partner's advertisements
    fc: Option<FcTx>,
    // negotiation
    feature_last: Option<u64>,
    feature_supported: Option<u32>,
    // L0p
    l0p_req: Option<(u8, bool, u64)>,
}

/// The monitor.
pub struct Checker {
    /// Configuration.
    pub cfg: CheckerConfig,
    /// Violations found so far.
    pub violations: Vec<Violation>,
    dir: [DirState; 2],
    /// Flits seen per direction.
    pub flits: [u64; 2],
    /// TLPs checked per direction.
    pub tlps: [u64; 2],
    now: u64,
    l0p_width: u8,
    l0p_last_resize: Option<(u64, usize)>,
    l0p_abandoned: [bool; 2],
    /// responder direction that lost an arbitration and therefore must Ack
    l0p_loser: Option<usize>,
}

impl Checker {
    /// New monitor.
    pub fn new(cfg: CheckerConfig) -> Checker {
        let w = cfg.configured_width;
        Checker { cfg, violations: Vec::new(), dir: Default::default(), flits: [0; 2], tlps: [0; 2], now: 0, l0p_width: w, l0p_last_resize: None, l0p_abandoned: [false; 2], l0p_loser: None }
    }

    /// Violations of one rule.
    pub fn count(&self, r: Rule) -> usize {
        self.count_at(r, self.cfg.spec_rev)
    }

    /// [`Checker::count`] at another Base revision.
    pub fn count_at(&self, r: Rule, rev: pcie_rev::SpecRev) -> usize {
        if !pcie_rev::applies(r.id(), rev) {
            return 0;
        }
        self.violations.iter().filter(|v| v.rule == r).count()
    }

    /// The violations that exist at the checker's revision.
    pub fn reported(&self) -> Vec<&Violation> {
        self.violations.iter().filter(|v| pcie_rev::applies(v.rule.id(), self.cfg.spec_rev)).collect()
    }

    /// The distinct rules that were violated.
    pub fn rules_hit(&self) -> Vec<Rule> {
        self.rules_hit_at(self.cfg.spec_rev)
    }

    /// [`Checker::rules_hit`] at another Base revision.
    pub fn rules_hit_at(&self, rev: pcie_rev::SpecRev) -> Vec<Rule> {
        let mut v: Vec<Rule> = self.violations.iter().map(|x| x.rule).filter(|r| pcie_rev::applies(r.id(), rev)).collect();
        v.sort();
        v.dedup();
        v
    }

    fn hit(&mut self, rule: Rule, dir: Option<usize>, detail: impl Into<String>) {
        self.violations.push(Violation { rule, dir, at_ns: self.now, detail: detail.into() });
    }

    /// The link re-entered the IDLE Flit Handshake Phase (Recovery or Configuration): flit-stream expectations restart. Sequence
    /// state (what was sent and acknowledged) survives, as it does in the DLL.
    pub fn link_retrain(&mut self) {
        for d in &mut self.dir {
            d.seen_non_idle = false;
            d.prev_payload = None;
            d.hs_active = false;
            d.hs_run = 0;
            d.hs_explicit = 0;
            d.hs_ack = 0;
            d.partner_explicit_seen = false;
            d.explicit_run = 0;
            d.nak_run = 0;
            d.nak_cmd = None;
            d.deframer.reset();
        }
        self.l0p_width = self.cfg.configured_width;
    }

    // =====================================================================================================================
    // Transaction Layer
    // =====================================================================================================================

    /// Check one TLP. `dir` selects the Root Port configuration; `None` for a loose TLP.
    pub fn tlp(&mut self, dir: Option<usize>, t: &FmTlp) {
        if let Some(d) = dir {
            self.tlps[d] += 1;
        }
        if t.typ == ty::NOP {
            return;
        }
        let info = type_info(t.typ);
        if !info.defined() {
            self.hit(Rule::ReservedType, dir, format!("Type {}", t.typ));
        }
        if t.prefixes.iter().any(|p| matches!(p, crate::tlp::LocalPrefix::Other { .. })) || !t.suffixes.is_empty() {
            self.hit(Rule::ReservedType, dir, "reserved local prefix / suffix");
        }
        if (info.data && t.payload.len() / 4 != t.length_dw()) || (!info.data && !t.payload.is_empty()) {
            self.hit(Rule::PayloadLength, dir, format!("Length {} payload {} DW", t.length_dw(), t.payload.len() / 4));
        }
        let kind = base_kind(t.typ);
        let a = t.ohc_a;
        match kind {
            BaseKind::Io => {
                if !matches!(a, Some(OhcA::A2(_))) {
                    self.hit(Rule::IoNeedsOhcA2, dir, "");
                }
                if t.tc != 0 || t.len_field != 1 {
                    self.hit(Rule::IoCfgShape, dir, "I/O");
                }
            }
            BaseKind::Cfg => {
                let a3 = if let Some(OhcA::A3(x)) = a { Some(x) } else { None };
                if a3.is_none() {
                    self.hit(Rule::CfgNeedsOhcA3, dir, "");
                }
                if t.tc != 0 || t.len_field != 1 {
                    self.hit(Rule::IoCfgShape, dir, "Cfg");
                }
                if dir.is_some_and(|d| self.cfg.root_port[d]) && !a3.is_some_and(|x| x.dsv) {
                    self.hit(Rule::RootPortCfgDsv, dir, "");
                }
            }
            BaseKind::Mem32 | BaseKind::Mem64 => self.mem_rules(dir, t),
            BaseKind::Msg => {
                if let Base::Msg { code, .. } = &t.base
                    && (0x20..=0x27).contains(code)
                    && t.tc != 0
                {
                    self.hit(Rule::IntxTc0, dir, format!("code {code:#x} TC {}", t.tc));
                }
            }
            _ => {}
        }
        match a {
            Some(OhcA::A1(x)) if !x.pv && (x.er || x.pmr) => self.hit(Rule::PasidReservedWhenInvalid, dir, "A1"),
            Some(OhcA::A4(x)) if !x.pv && x.pmr => self.hit(Rule::PasidReservedWhenInvalid, dir, "A4"),
            _ => {}
        }
        match a {
            Some(OhcA::A3(x)) if !x.dsv && x.dest_seg != 0 => self.hit(Rule::DsvClearSegment, dir, "A3"),
            Some(OhcA::A4(x)) if !x.dsv && x.dest_seg != 0 => self.hit(Rule::DsvClearSegment, dir, "A4"),
            Some(OhcA::A5(x)) if !x.dsv && x.dest_seg != 0 => self.hit(Rule::DsvClearSegment, dir, "A5"),
            _ => {}
        }
        if let Some(b) = t.ohc_b {
            if b.hv == 2 {
                self.hit(Rule::OhcBHvReserved, dir, "");
            }
            if (b.hv == 0 && (b.ph != 0 || b.st != 0)) || (b.hv == 1 && b.st >> 8 != 0) {
                self.hit(Rule::OhcBReservedBits, dir, format!("hv {} ph {} st {:#x}", b.hv, b.ph, b.st));
            }
            if !matches!(kind, BaseKind::Mem32 | BaseKind::Mem64) {
                self.hit(Rule::OhcBWrongType, dir, format!("Type {}", t.typ));
            }
        }
        if let Some(c) = t.ohc_c {
            if c.is_ide() {
                if !(t.ts == 5 || t.ts == 6) {
                    self.hit(Rule::IdeNeedsMacTrailer, dir, format!("TS {}", t.ts));
                }
                if kind == BaseKind::Cpl && c.rsv {
                    self.hit(Rule::IdeCplRsv, dir, "");
                }
                if !matches!(kind, BaseKind::Cpl | BaseKind::Cfg | BaseKind::Raw) && !c.rsv {
                    self.hit(Rule::IdeReqNeedsSegment, dir, "");
                }
            } else if c.stream_id != 0 || c.pr_sent != 0 || c.k || c.t {
                self.hit(Rule::OhcCReservedNonIde, dir, "");
            }
        }
        let present = t.ohc_e.iter().filter(|e| e.present).count();
        let mut seen_none = false;
        for e in &t.ohc_e {
            if !e.present {
                seen_none = true;
            } else if seen_none {
                self.hit(Rule::OhcEOrder, dir, "");
                break;
            }
        }
        if (t.ohc_e.len() == 2 && present < 2) || (t.ohc_e.len() == 4 && present <= 2) {
            self.hit(Rule::OhcENotSmallest, dir, format!("{} DW for {} entries", t.ohc_e.len(), present));
        }
        if t.ohc_e.iter().any(|e| e.reserved_code) {
            self.hit(Rule::OhcEReservedCode, dir, "");
        }
        if t.ts == 1 && !t.ecrc_ok() {
            self.hit(Rule::EcrcMismatch, dir, "");
        }
    }

    fn mem_rules(&mut self, dir: Option<usize>, t: &FmTlp) {
        let dw = t.length_dw();
        let (last, first) = t.ohc_a.and_then(|x| x.byte_enables()).unwrap_or((if dw >= 2 { 0xf } else { 0 }, 0xf));
        let atomic_or_dmwr = matches!(t.typ, ty::FETCHADD32 | ty::SWAP32 | ty::CAS32 | ty::FETCHADD64 | ty::SWAP64 | ty::CAS64 | ty::DMWR32 | ty::DMWR64);
        if !atomic_or_dmwr {
            if dw > 1 && first == 0 {
                self.hit(Rule::BeFirstZero, dir, "");
            }
            if dw == 1 && last != 0 {
                self.hit(Rule::BeLastLen1, dir, "");
            }
            if dw > 1 && last == 0 {
                self.hit(Rule::BeLastZero, dir, "");
            }
            let qw_aligned = matches!(&t.base, Base::Mem { addr, .. } if addr & 7 == 0);
            let contiguous = [0xfu8, 0xe, 0xc, 0x8].contains(&first) && [0xfu8, 0x7, 0x3, 0x1].contains(&last);
            // zero BEs are reported by the rules above
            if first != 0 && (dw >= 3 || (dw == 2 && !qw_aligned)) && (last != 0 || dw >= 3) && !contiguous && !(dw >= 2 && last == 0) {
                self.hit(Rule::BeNotContiguous, dir, format!("first {first:#x} last {last:#x}"));
            }
        }
        if let Some(OhcA::A1(x)) = t.ohc_a {
            let translation_req = matches!(t.base, Base::Mem { at: 1, .. }) && matches!(t.typ, ty::MRD32 | ty::MRD64);
            if x.nw && !translation_req {
                self.hit(Rule::NwOnlyTranslation, dir, "");
            }
        }
    }

    /// Check a Completion's OHC-A5 requirement against the status and Lower Address the caller knows (the header alone does not
    /// say what the Completer meant to report): `status` / `la_lo` are the intended Completion Status and Lower Address[1:0].
    pub fn completion_intent(&mut self, dir: Option<usize>, t: &FmTlp, status: u8, la_lo: u8) {
        if (status != 0 || la_lo & 3 != 0) && !matches!(t.ohc_a, Some(OhcA::A5(_))) {
            self.hit(Rule::CplNeedsOhcA5, dir, format!("status {status} LA[1:0] {la_lo}"));
        }
    }

    /// Check raw TLP bytes (one whole TLP including prefixes) for decode problems, then the decoded TLP.
    pub fn tlp_bytes(&mut self, dir: Option<usize>, b: &[u8]) {
        match FmTlp::decode(b) {
            Ok((t, n)) => {
                if n != b.len() {
                    self.hit(Rule::MalformedTlpBytes, dir, format!("{} trailing bytes", b.len() - n));
                }
                self.tlp(dir, &t);
            }
            Err(e) => self.hit(Rule::MalformedTlpBytes, dir, format!("{e:?}")),
        }
    }

    fn placement(&mut self, d: usize, scan: &Scan, status: FlitStatus) {
        for v in scan_violations(scan) {
            match v {
                PlacementViolation::TooManyTlpsInHalf { half } => self.hit(Rule::TooManyTlpsInHalf, Some(d), format!("half {half}")),
                PlacementViolation::NopRunShort { off } => self.hit(Rule::NopRunShort, Some(d), format!("offset {off}")),
                PlacementViolation::SuffixAfterNop { off } => self.hit(Rule::SuffixAfterNop, Some(d), format!("offset {off}")),
            }
        }
        if scan.nop_reserved_nonzero > 0 {
            self.hit(Rule::NopReservedFields, Some(d), format!("{} NOP DW", scan.nop_reserved_nonzero));
        }
        if matches!(status, FlitStatus::Nullified | FlitStatus::Poisoned) {
            // after the last TLP that ends in this flit only NOPs may follow
            let last_end = scan.slots.iter().rposition(|s| matches!(s.kind, SlotKind::Tlp { ends: true, .. }));
            if let Some(i) = last_end
                && scan.slots[i + 1..].iter().any(|s| matches!(s.kind, SlotKind::Tlp { .. } | SlotKind::Suffix))
            {
                self.hit(Rule::TlpAfterStatus, Some(d), format!("{status:?}"));
            }
        }
    }

    // =====================================================================================================================
    // Flits
    // =====================================================================================================================

    /// True when direction `d`'s transmitter has itself received all six InitFC1 of VC0 (they travel in direction `1 - d`).
    fn partner_init1_complete(&self, d: usize) -> bool {
        self.dir[1 - d].adv_seen.get(&0).is_some_and(|a| a.iter().all(|x| x.is_some()))
    }

    /// Observe one flit as transmitted in direction `d` at monitor time `now_ns`.
    pub fn flit(&mut self, d: usize, now_ns: u64, f: &Flit) {
        self.now = now_ns;
        self.advance_l0p_timers();
        self.flits[d] += 1;
        let dlp = f.dlp;
        let Some(kind) = dlp.kind() else {
            self.hit(Rule::ReservedFlitUsage, Some(d), format!("{:?}", dlp.usage));
            self.dir[d].prev_payload = None;
            return;
        };
        let payload_dlp = dlp.dlp_payload();
        let status = match payload_dlp {
            DlpPayload::FlitMarker(m) => {
                if m.status == FlitStatus::Reserved {
                    self.hit(Rule::ReservedFlitStatus, Some(d), "");
                }
                m.status
            }
            _ => FlitStatus::None,
        };
        let is_payload = kind == FlitKind::Payload;
        if let Some(prev) = self.dir[d].prev_payload
            && dlp.prior_payload != prev
        {
            self.hit(Rule::PriorPayloadBit, Some(d), format!("bit {} previous payload {}", dlp.prior_payload, prev));
        }
        self.dir[d].prev_payload = Some(is_payload);
        if kind == FlitKind::Idle {
            if self.dir[d].seen_non_idle {
                self.hit(Rule::IdleAfterNonIdle, Some(d), "");
            }
            if f.tl.iter().any(|&b| b != 0) || dlp.dllp != [0; 4] || dlp.dllp_special {
                self.hit(Rule::IdleFlitContent, Some(d), "");
            }
            return;
        }
        if let DlpPayload::Dllp(x @ Dllp::Unknown(_)) = payload_dlp {
            self.hit(Rule::ReservedDllpType, Some(d), format!("{x:?}"));
        }
        if !self.dir[d].seen_non_idle {
            self.dir[d].seen_non_idle = true;
            self.dir[d].hs_active = true;
        }
        let tl_all_nop = f.tl.iter().all(|&b| b == 0);
        if kind == FlitKind::Nop && !tl_all_nop {
            self.hit(Rule::NopFlitTlBytes, Some(d), "");
        }
        if is_payload && tl_all_nop {
            self.hit(Rule::PayloadFlitNeedsTlp, Some(d), "");
        }
        let explicit = dlp.is_explicit();
        if explicit && dlp.seq != 0 {
            self.dir[1 - d].partner_explicit_seen = true;
        }
        if explicit && dlp.seq == 0 && is_payload {
            self.hit(Rule::PayloadSeqZero, Some(d), "");
        }
        // ---- the sequence number of this flit, replay detection
        let mut seq = dlp.seq;
        let mut new_flit = false;
        if is_payload {
            let st = &mut self.dir[d];
            if !explicit {
                seq = inc(st.impl_seq);
            }
            let class = match st.max_sent {
                None => {
                    if seq == 1 || !explicit {
                        0
                    } else {
                        2
                    }
                }
                Some(m) => {
                    if seq == inc(m) {
                        0
                    } else if sub(m, seq) < 511 {
                        1
                    } else {
                        2
                    }
                }
            };
            new_flit = class == 0;
            let replayed = class == 1;
            let (gap, during_replay, start_bad, order_bad) = {
                let mut during = false;
                let mut start_bad = false;
                let mut order_bad = false;
                if new_flit {
                    during = st.replay_next.is_some() && !st.lenient;
                    st.replay_next = None;
                    st.lenient = false;
                    st.max_sent = Some(seq);
                }
                if replayed {
                    match st.replay_next {
                        None => {
                            // only a replay that follows a Standard Nak (and no Selective one) is judged strictly: with latency the monitor cannot
                            // tell which Nak (or a timeout) a replay answers once Acks have resumed
                            st.lenient = st.sel_seen || st.last_nak != Some(ReplayCmd::NakStandard);
                            // a replay started by a Nak must begin when CONSECUTIVE_TX_EXPLICIT_SEQ_NUM_FLITS is 0, i.e. after a
                            // non-explicit flit; a timeout replay (no Nak seen) may follow a counter reset (Replay Schedule Rule 0)
                            start_bad = st.prev_explicit && st.last_nak.is_some() && !st.lenient;
                        }
                        Some(exp) => {
                            // an Ack may have skipped flits meanwhile: then the replay continues at the first unacknowledged one
                            let skipped_ok = sub(seq, exp) < 511 && st.acked.is_some_and(|a| ring_le(dec(seq), a));
                            order_bad = seq != exp && !skipped_ok && !st.lenient;
                        }
                    }
                    let selective = st.replay_next.is_none() && st.last_nak == Some(ReplayCmd::NakSelective);
                    let end = st.max_sent.unwrap_or(seq);
                    st.replay_next = if seq == end || selective { None } else { Some(inc(seq)) };
                }
                (class == 2, during, start_bad, order_bad)
            };
            st.impl_seq = seq;
            if gap {
                self.hit(Rule::SeqGap, Some(d), format!("seq {seq}"));
            }
            if during_replay {
                self.hit(Rule::NewFlitDuringReplay, Some(d), format!("seq {seq}"));
            }
            if start_bad {
                self.hit(Rule::ReplayStart, Some(d), format!("seq {seq}"));
            }
            if order_bad {
                self.hit(Rule::ReplayOrder, Some(d), format!("seq {seq}"));
            }
            if replayed {
                if let Some((tl, stt)) = self.dir[d].retry.get(&seq).cloned() {
                    if tl != f.tl {
                        self.hit(Rule::ReplayTlBytes, Some(d), format!("seq {seq}"));
                    }
                    if stt != status {
                        self.hit(Rule::ReplayStatus, Some(d), format!("seq {seq}"));
                    }
                }
            } else if new_flit {
                self.dir[d].retry.insert(seq, (f.tl, status));
                let a = self.dir[d].acked.unwrap_or(1023);
                if sub(seq, a) > self.cfg.max_unacknowledged_flits as i32 && sub(seq, a) < 600 {
                    self.hit(Rule::MaxUnacked, Some(d), format!("seq {seq} acked {a}"));
                }
            }
        } else if explicit && dlp.seq != 0 {
            let st = &mut self.dir[d];
            let expect = st.max_sent.unwrap_or(1023);
            let bad = dlp.seq != expect;
            st.impl_seq = dlp.seq;
            if bad {
                self.hit(Rule::NopExplicitSeq, Some(d), format!("seq {} expected {}", dlp.seq, expect));
            }
        }
        // ---- run lengths and the handshake rhythm
        self.runs(d, explicit, dlp.replay, dlp.seq);
        self.dir[d].prev_explicit = explicit;
        // ---- Ack / Nak
        if dlp.replay.is_ack_nak() && dlp.seq != 0 {
            let partner_max = self.dir[1 - d].max_sent.unwrap_or(1023);
            if sub(partner_max, dlp.seq) > 511 {
                self.hit(Rule::AckBeyondSent, Some(d), format!("ack {} partner sent up to {}", dlp.seq, partner_max));
            } else {
                let seq = dlp.seq;
                let p = &mut self.dir[1 - d];
                p.acked = Some(seq);
                p.retry.retain(|&s, _| !ring_le(s, seq));
            }
            self.dir[1 - d].last_nak = if dlp.replay.is_nak() { Some(dlp.replay) } else { None };
            if dlp.replay == ReplayCmd::NakSelective {
                self.dir[1 - d].sel_seen = true;
            } else if dlp.replay == ReplayCmd::Ack {
                self.dir[1 - d].sel_seen = false;
            }
        }
        if is_payload && new_flit && !self.partner_init1_complete(d) {
            self.hit(Rule::TlpBeforeFcInit, Some(d), "");
        }
        match payload_dlp {
            DlpPayload::Dllp(x) => self.dllp(d, x),
            DlpPayload::OptUpdateFc(u) => self.opt_update(d, u),
            DlpPayload::FlitMarker(_) => {}
        }
        // ---- the TLP stream (first-time flits only), placement and TLP rules
        if is_payload && new_flit {
            let scan = self.dir[d].deframer.push_flit(&f.tl);
            self.placement(d, &scan, status);
            for t in scan.tlps {
                match t {
                    Ok(t) => {
                        self.tlp(Some(d), &t);
                        self.fc_tlp(d, &t);
                    }
                    Err(e) => self.hit(Rule::MalformedTlpBytes, Some(d), format!("{e:?}")),
                }
            }
        }
    }

    fn runs(&mut self, d: usize, explicit: bool, cmd: ReplayCmd, seq: u16) {
        if self.dir[d].hs_active {
            let (run, bad_ack, bad_exp);
            {
                let st = &mut self.dir[d];
                bad_exp = explicit && st.hs_run >= 3;
                bad_ack = !explicit && st.hs_run < 3;
                if explicit {
                    st.hs_run += 1;
                    if seq != 0 {
                        st.hs_explicit += 1;
                    }
                } else {
                    st.hs_run = 0;
                    if cmd == ReplayCmd::Ack && seq != 0 && st.partner_explicit_seen {
                        st.hs_ack += 1;
                    }
                }
                run = st.hs_run;
                if st.hs_ack >= 3 && st.hs_explicit >= 9 {
                    st.hs_active = false;
                    st.explicit_run = 0;
                }
            }
            if bad_exp || bad_ack {
                self.hit(Rule::HandshakeRhythm, Some(d), format!("run {run}"));
                self.dir[d].hs_run = 0;
            }
            return;
        }
        let mut hits: Vec<(Rule, String)> = Vec::new();
        {
            let st = &mut self.dir[d];
            if explicit {
                st.explicit_run += 1;
                if st.explicit_run > 6 {
                    hits.push((Rule::ExplicitRunLength, format!("{} explicit flits in a row", st.explicit_run)));
                    st.explicit_run = 0;
                }
            } else if st.explicit_run != 0 {
                if st.explicit_run < 3 {
                    hits.push((Rule::ExplicitRunLength, format!("run of {}", st.explicit_run)));
                }
                st.explicit_run = 0;
            }
            if cmd.is_nak() {
                // CONSECUTIVE_TX_NAK_FLITS counts Nak flits of either type
                st.nak_cmd = Some(cmd);
                st.nak_run += 1;
            } else if st.nak_run != 0 {
                if st.nak_run < 3 {
                    hits.push((Rule::NakRunLength, format!("run of {}", st.nak_run)));
                }
                st.nak_run = 0;
                st.nak_cmd = None;
            }
        }
        for (r, s) in hits {
            self.hit(r, Some(d), s);
        }
    }

    // =====================================================================================================================
    // DLLP content
    // =====================================================================================================================

    fn dllp(&mut self, d: usize, x: Dllp) {
        match x {
            Dllp::Fc { kind, class, shared, vc, f } => self.fc_dllp(d, kind, class, shared, vc, f),
            Dllp::Feature { ack, supported } => self.feature(d, ack, supported),
            Dllp::L0p { cmd, priority, resp, width } => self.l0p(d, cmd, priority, resp, width),
            Dllp::LinkMgmtIgnored => self.hit(Rule::L0pReservedEncoding, Some(d), ""),
            _ => {}
        }
    }

    fn fc_dllp(&mut self, d: usize, kind: FcKind, class: FcClass, shared: bool, vc: u8, f: crate::dlp::FcFields) {
        let now = self.now;
        let (hs, hf, ds, df) = (f.hdr_scale, f.hdr_fc as u16, f.data_scale, f.data_fc);
        let slot = class.idx() + if shared { 3 } else { 0 };
        match kind {
            FcKind::Init1 | FcKind::Init2 => {
                let is1 = kind == FcKind::Init1;
                if let Some(&last) = self.dir[d].init_last.get(&(vc, is1, slot))
                    && now > last + INIT_INTERVAL_NS
                {
                    self.hit(Rule::InitFcInterval, Some(d), format!("VC{vc} {class:?} shared={shared}"));
                }
                self.dir[d].init_last.insert((vc, is1, slot), now);
                let cur = *self.dir[d].init_cursor.entry((vc, is1)).or_insert(slot);
                if cur != slot {
                    self.hit(Rule::InitFcOrder, Some(d), format!("VC{vc} expected slot {cur} got {slot}"));
                }
                self.dir[d].init_cursor.insert((vc, is1), (slot + 1) % 6);
                if is1 {
                    let a = (Adv::from_wire(hs, hf), Adv::from_wire(ds, df));
                    let e = self.dir[d].adv_seen.entry(vc).or_insert([None; 6]);
                    e[slot] = Some(a);
                    if e.iter().all(|x| x.is_some()) {
                        let g = |i: usize| e[i].expect("all set");
                        let adv = VcAdv { ded: [g(0), g(1), g(2)], shared: [g(3), g(4), g(5)] };
                        if let Some(p) = adv.problem() {
                            self.hit(Rule::AdvEncoding, Some(d), p);
                        }
                        if vc == 0 && adv.shared[..2].iter().any(|(h, dd)| *h == Adv::Zero || *dd == Adv::Zero) {
                            self.hit(Rule::ZeroSharedVc0, Some(d), "");
                        }
                        let mut tx = FcTx::new();
                        tx.init_vc(vc as usize, &adv);
                        self.dir[1 - d].fc = Some(tx);
                    }
                }
            }
            FcKind::Update => {
                if let Some(&last) = self.dir[d].update_last.get(&vc)
                    && now > last + UPDATE_INTERVAL_NS
                {
                    self.hit(Rule::UpdateInterval, Some(d), format!("VC{vc}"));
                }
                self.dir[d].update_last.insert(vc, now);
                let adv = self.dir[d].adv_seen.get(&vc).and_then(|e| e[slot]);
                if let Some((ah, ad)) = adv {
                    if (ah.infinite() && hf != 0) || (ad.infinite() && df != 0) {
                        self.hit(Rule::UpdateInfiniteNonZero, Some(d), "");
                    }
                    let (sh, sd) = (ah.wire().0, ad.wire().0);
                    if (!ah.infinite() && hs != sh) || (!ad.infinite() && ds != sd) {
                        self.hit(Rule::UpdateScaleMismatch, Some(d), format!("hdr {hs}/{sh} data {ds}/{sd}"));
                    }
                    let (bits_h, bits_d) = (crate::fc::hdr_field_bits(sh.max(1)), crate::fc::data_field_bits(sd.max(1)));
                    let key = (vc, class.idx(), shared);
                    let (nh, nd) = ((hf as u32) << shift_of(sh), (df as u32) << shift_of(sd));
                    if let Some(&(oh, od)) = self.dir[d].limit_last.get(&key) {
                        let back = |old: u32, new: u32, bits: u32| -> bool {
                            let m = (1u64 << bits) - 1;
                            (new as u64).wrapping_sub(old as u64) & m > (1u64 << bits) / 2
                        };
                        if (!ah.infinite() && back(oh, nh, bits_h)) || (!ad.infinite() && back(od, nd, bits_d)) {
                            self.hit(Rule::CreditLimitRegress, Some(d), format!("VC{vc} {class:?}"));
                        }
                    }
                    self.dir[d].limit_last.insert(key, (nh, nd));
                    if let Some(tx) = self.dir[1 - d].fc.as_mut() {
                        tx.on_update(vc as usize, class, shared, &f);
                    }
                }
            }
        }
    }

    fn opt_update(&mut self, d: usize, u: crate::dlp::OptUpdateFc) {
        if let Some(e) = self.dir[d].adv_seen.get(&u.vc) {
            let inf_h = |s: usize| e[s].is_some_and(|(h, _)| h.infinite());
            let inf_d = e[3].is_some_and(|(_, dd)| dd.infinite());
            if (inf_h(3) && u.ph != 0) || (inf_h(4) && u.nph != 0) || (inf_d && u.pd != 0) {
                self.hit(Rule::UpdateInfiniteNonZero, Some(d), "Optimized_Update_FC");
            }
        }
        // keep the limits the periodic UpdateFC is compared against in step with the Optimized_Update_FC (shared PH, NPH, PD)
        if let Some(e) = self.dir[d].adv_seen.get(&u.vc).copied() {
            for (class, slot, h) in [(FcClass::P, 3usize, Some(u.ph as u32)), (FcClass::Np, 4, Some(u.nph as u32))] {
                if let Some((ah, ad)) = e[slot] {
                    let (sh, sd) = (ah.wire().0, ad.wire().0);
                    let key = (u.vc, class.idx(), true);
                    let old = self.dir[d].limit_last.get(&key).copied().unwrap_or((0, 0));
                    let nd = if class == FcClass::P { (u.pd as u32) << shift_of(sd) } else { old.1 };
                    self.dir[d].limit_last.insert(key, (h.unwrap_or(0) << shift_of(sh), nd));
                }
            }
        }
        if let Some(tx) = self.dir[1 - d].fc.as_mut() {
            tx.on_opt_update(&u);
        }
    }

    fn fc_tlp(&mut self, d: usize, t: &FmTlp) {
        let Some((class, h, dd)) = credits_of(t) else { return };
        let ded = t.uses_dedicated_credits();
        let Some(tx) = self.dir[d].fc.as_mut() else { return };
        let vc = 0usize;
        let ok = if ded { tx.ded_ok(vc, class, h, dd) } else { tx.shared_ok(vc, class, h, dd) };
        tx.consume(vc, class, h, dd, ded);
        if !ok {
            self.hit(if ded { Rule::TxGateDedicated } else { Rule::TxGateShared }, Some(d), format!("{class:?} h{h} d{dd}"));
        }
    }

    fn feature(&mut self, d: usize, ack: bool, supported: u32) {
        let now = self.now;
        if let Some(last) = self.dir[d].feature_last
            && now > last + FEATURE_INTERVAL_NS
        {
            self.hit(Rule::FeatureInterval, Some(d), "");
        }
        if supported & 1 == 0 {
            self.hit(Rule::ScaledFcClearInFm, Some(d), "");
        }
        if ack && self.dir[1 - d].feature_last.is_none() {
            self.hit(Rule::FeatureAckPremature, Some(d), "");
        }
        if let Some(old) = self.dir[d].feature_supported
            && old != supported
        {
            self.hit(Rule::FeatureSupportedChanged, Some(d), format!("{old:#x} -> {supported:#x}"));
        }
        self.dir[d].feature_last = Some(now);
        self.dir[d].feature_supported = Some(supported);
    }

    // =====================================================================================================================
    // L0p
    // =====================================================================================================================

    fn advance_l0p_timers(&mut self) {
        for d in 0..2 {
            if let Some((_, _, at)) = self.dir[d].l0p_req
                && self.now >= at + L0P_TIMEOUT_NS
            {
                self.dir[d].l0p_req = None;
                self.l0p_abandoned[d] = true;
            }
        }
    }

    fn l0p(&mut self, d: usize, cmd: L0pCmd, priority: bool, resp: u8, width: u8) {
        let now = self.now;
        if !self.cfg.l0p_enabled {
            self.hit(Rule::L0pNotNegotiated, Some(d), "");
        }
        match cmd {
            L0pCmd::Request => {
                let lanes = l0p_width_lanes(width);
                if lanes.is_none() || lanes.is_some_and(|l| l > self.cfg.configured_width || l == self.l0p_width) {
                    self.hit(Rule::L0pWidthIllegal, Some(d), format!("width code {width:#x}"));
                }
                if self.cfg.hw_autonomous_width_disable[d] && lanes.is_some_and(|l| l < self.l0p_width) {
                    self.hit(Rule::L0pDownsizeHwDisable, Some(d), "");
                }
                if self.dir[d].l0p_req.is_some() {
                    self.hit(Rule::L0pEarlyRerequest, Some(d), "");
                }
                if let Some((t, by)) = self.l0p_last_resize {
                    let ok = if by == d {
                        now >= t + L0P_SPACING_NS
                    } else {
                        now >= t + L0P_AFTER_REMOTE_ACK_NS
                    };
                    if !ok && !self.l0p_abandoned[d] {
                        self.hit(Rule::L0pSpacing, Some(d), "");
                    }
                }
                self.l0p_abandoned[d] = false;
                // simultaneous requests: both within 100 ns of each other (plus the link latency, the monitor sits at the pins)
                if let Some((pw, pp, pat)) = self.dir[1 - d].l0p_req
                    && now <= pat + L0P_SIMULTANEOUS_NS + 2 * self.cfg.link_latency_ns
                    && let (Some(pl), Some(ml)) = (l0p_width_lanes(pw), lanes)
                {
                    let me_wins = match (priority, pp) {
                        (true, true) => ml < pl,
                        (true, false) => true,
                        (false, true) => false,
                        (false, false) => ml > pl || (ml == pl && d == 0),
                    };
                    // the loser must Ack the winner's request: record who that is (the loser's direction)
                    self.l0p_loser = Some(if me_wins { 1 - d } else { d });
                }
                self.dir[d].l0p_req = Some((width, priority, now));
            }
            L0pCmd::Ack | L0pCmd::Nak => {
                let Some((rw, rp, rat)) = self.dir[1 - d].l0p_req else {
                    self.hit(Rule::L0pResponseWithoutRequest, Some(d), "");
                    return;
                };
                if resp != rw {
                    self.hit(Rule::L0pRespPayload, Some(d), format!("resp {resp:#x} request {rw:#x}"));
                }
                if now > rat + self.cfg.link_latency_ns + L0P_RESPONSE_NS {
                    self.hit(Rule::L0pResponseLate, Some(d), format!("{} ns", now - rat));
                }
                if cmd == L0pCmd::Nak {
                    if rp {
                        self.hit(Rule::L0pNakPriority, Some(d), "");
                    }
                    if l0p_width_lanes(rw).is_some_and(|l| l >= self.l0p_width) {
                        self.hit(Rule::L0pNakNotDownsize, Some(d), "");
                    }
                    if self.l0p_loser == Some(d) {
                        self.hit(Rule::L0pArbitration, Some(d), "Nak to the winner");
                    }
                } else if let Some(l) = l0p_width_lanes(rw) {
                    self.l0p_width = l;
                    self.l0p_last_resize = Some((now, 1 - d));
                }
                if self.l0p_loser == Some(d) {
                    self.l0p_loser = None;
                }
                self.dir[1 - d].l0p_req = None;
            }
        }
    }

    /// Advance the monitor clock without a flit.
    pub fn advance(&mut self, now_ns: u64) {
        self.now = now_ns;
        self.advance_l0p_timers();
    }

    /// Report an L0p request that never got a response in time; call at the end of a run.
    pub fn finish(&mut self, now_ns: u64) {
        self.now = now_ns;
        for d in 0..2 {
            if let Some((_, _, at)) = self.dir[d].l0p_req
                && now_ns > at + self.cfg.link_latency_ns + L0P_RESPONSE_NS
            {
                self.hit(Rule::L0pResponseLate, Some(1 - d), "no response");
                self.dir[d].l0p_req = None;
            }
        }
    }
}
