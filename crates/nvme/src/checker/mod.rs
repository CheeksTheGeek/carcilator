// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Driver-visible NVMe rule checker. It sees what a driver sees: its register reads and writes, the host memory it reads and writes
//! (including what the controller wrote, as far as the driver reads it) and the interrupts that arrive. From that it keeps a shadow
//! of the driver's queues, commands and namespace contents and checks, at the register write or doorbell that makes a structure
//! visible to the controller, the rules software has to follow (`NVME-R/D/Q/P/A/N/I5`), and, on every completion, register and
//! identify data the driver reads back, the rules the controller has to follow towards the driver (`NVME-V/C/I`).
//!
//! A scenario can mark commands it submits as deliberately invalid ([`HostIf::negative`]): the checker then does not report the
//! driver rule but expects the status code the specification names for that violation (`NVME-V10`).
//!
//! Numeric limits are written through [`lim`], which the mutation run (`NVME_MUTATE`, feature `mutation`) can shift.

mod ident;
pub mod rules;

use crate::cmd::*;
use crate::mem::{HostIf, Mem, block_on};
use crate::regs::*;
use crate::{Ps, Violation};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

pub use rules::Rule;

use crate::driver::DrvFault;
use crate::model::ModelFault;

impl Rule {
    /// The rule a driver defect breaks (every `DrvFault` but `None` breaks exactly one; exhaustive on purpose).
    pub fn of_driver_fault(f: DrvFault) -> Option<Rule> {
        use DrvFault as D;
        Some(match f {
            D::None => return None,
            D::EnableBeforeAq => Rule::EnBeforeAdminQueue,
            D::AqaWhileEnabled => Rule::AdminQueueWhileEnabled,
            D::AqaTooSmall => Rule::AdminQueueSize,
            D::AsqMisaligned | D::AcqMisaligned => Rule::AdminQueueAlign,
            D::MpsAboveMax => Rule::MpsRange,
            D::MpsWhileEnabled => Rule::CcWhileEnabled,
            D::NoQesBeforeQueues => Rule::QueueEntrySize,
            D::EnableWhileReady => Rule::EnableToggle,
            D::DoorbellBeforeReady => Rule::SubmitBeforeReady,
            D::StrayDoorbell => Rule::DoorbellStride,
            D::ShnWithoutDeletes => Rule::ShutdownQueues,
            D::SubmitAfterShn => Rule::SubmitAfterShutdown,
            D::ReadDoorbell => Rule::DoorbellRead,
            D::SqTailTooBig => Rule::SqTailRange,
            D::SqOverflow => Rule::SqFull,
            D::CqHeadTooBig => Rule::CqHeadRange,
            D::CqHeadAhead => Rule::CqHeadPast,
            D::DoorbellNoQueue => Rule::DoorbellNoQueue,
            D::CidReused => Rule::CidUnique,
            D::PsdtBad => Rule::PsdtReserved,
            D::SqBeforeCq => Rule::SqBeforeCq,
            D::CqDeleteBeforeSq => Rule::CqDeleteOrder,
            D::QsizeOverMqes | D::QsizeZero => Rule::QueueSize,
            D::QidZero | D::QidDuplicate | D::QidTooBig => Rule::QueueId,
            D::QueueBaseMisaligned => Rule::QueueAlign,
            D::SetNumQueuesLate => Rule::NumQueuesOnce,
            D::PcClearedCqr => Rule::QueueContiguous,
            D::IvTooBig => Rule::InterruptVector,
            D::Prp1Unaligned => Rule::Prp1Dword,
            D::Prp2Offset => Rule::Prp2Offset,
            D::PrpListUnaligned => Rule::PrpListAlign,
            D::PrpListEntryOffset => Rule::PrpListEntry,
            D::XferTooBig => Rule::TransferSize,
            D::SglSegmentNotLast => Rule::SglSegmentLast,
            D::SglLastHasSegment => Rule::SglLastSegment,
            D::SglSegLenOdd => Rule::SglSegmentLength,
            D::SglKeyed => Rule::SglType,
            D::SglTooShort => Rule::SglCoversTransfer,
            D::SglByteAligned => Rule::SglDwordAligned,
            D::Prp2Missing => Rule::PrpPresent,
            D::NumQueues65535 => Rule::NumQueuesMax,
            D::LogOffsetUnaligned => Rule::LogPageOffset,
            D::AerOverLimit => Rule::AerLimit,
            D::FormatBadLbaf => Rule::FormatLbaf,
            D::IdentifyNsZero => Rule::IdentifyNsid,
            D::SetFeaturesSv => Rule::FeatureSave,
            D::UnknownFid => Rule::FeatureId,
            D::UnknownLid => Rule::LogPageId,
            D::LbaBeyond => Rule::LbaRange,
            D::NsidInactive => Rule::NamespaceId,
            D::DsmBeyond => Rule::DsmRange,
            D::UnsupportedIoOpcode => Rule::UnsupportedOpcode,
            D::IntmsInMsix => Rule::IntmsInMsix,
            D::MsixLateProgram => Rule::MsixProgrammed,
            D::QueueListEntryOffset => Rule::QueueListEntry,
            D::QueueListShort => Rule::QueueListLength,
            D::PmrAccessEarly => Rule::PmrAccessReady,
            D::CmbCqUnsupported => Rule::CmbQueueSupport,
            D::CmbListInHostQueue => Rule::CmbListLocation,
        })
    }

    /// The rule a controller defect breaks.
    pub fn of_model_fault(f: ModelFault) -> Option<Rule> {
        use ModelFault as M;
        Some(match f {
            M::None => return None,
            M::RdyLate => Rule::RdyWithinTo,
            M::RdyClearLate => Rule::RdyClearWithinTo,
            M::ShutdownLate => Rule::ShutdownWithinTo,
            M::ResetClearsAq => Rule::AdminQueuePersist,
            M::CapReserved => Rule::CapSanity,
            M::BadVersion => Rule::VersionDefined,
            M::PhaseNotInverted => Rule::CqePhase,
            M::WrongSqid => Rule::CqeSqId,
            M::UnknownCid => Rule::CqeCid,
            M::SqhdBeyond => Rule::CqeSqHead,
            M::StatusBogus => Rule::StatusDefined,
            M::Dw1Nonzero => Rule::CqeReserved,
            M::ReadWrongData => Rule::ReadData,
            M::CompareWrong => Rule::CompareResult,
            M::RangeOffByOne => Rule::RangeAccept,
            M::SpuriousIrq => Rule::IrqUnusedVector,
            M::IgnoreMask => Rule::IrqMasked,
            M::IrqWhenDisabled => Rule::IrqDisabledQueue,
            M::NoCoalesceTimer => Rule::IrqAggTime,
            M::WrongStatusInvalid | M::QidNotChecked => Rule::StatusForInvalid,
            M::IdentifyBadEntrySize => Rule::IdentifyEntrySize,
            M::NumQueuesMore => Rule::QueueAlloc,
            M::SmartCounters => Rule::SmartCounters,
            M::AerBadType => Rule::AerEventType,
            M::MsixMaskIgnored => Rule::MsixMasked,
            M::MsixPbaNotSet => Rule::MsixPending,
            M::MsixUnmaskLost => Rule::MsixUnmask,
            M::QueueListIgnored => Rule::CqeCid,
            M::CmbSzBeforeCre => Rule::CmbRegisters,
            M::CmbBarShift => Rule::CmbReadback,
            M::CbaiNotSet => Rule::CmbBaseInvalid,
            M::CmbListAccepted => Rule::StatusForInvalid,
            M::CmbIgnoresCmse => Rule::ReadData,
            M::PmrLostOnReset | M::PmrPowerLoss => Rule::PmrReadback,
            M::PmrReadyLate => Rule::PmrReady,
            M::PmrcapReserved | M::PmrcapBirWrong | M::PmrcapNoBarrier | M::PmrcapTuReserved => Rule::PmrCapabilitiesDefined,
            M::PmrebsReserved | M::PmrebsUnitReserved => Rule::PmrElasticityDefined,
            M::CntrlTypeNotReported => Rule::CntrlType,
            M::IndependentReserved => Rule::IdentifyIndependent,
            M::IndependentRejected | M::ChangedNsRejected => Rule::StatusForInvalid,
            M::LogSupportMissing | M::CmdEffectsMissing | M::FeatEffectsMissing | M::CmdEffectsDirty => Rule::SupportedLists,
            M::CrtoZero => Rule::CrtoDefined,
            M::SerialNotAscii => Rule::IdentifyStrings,
            M::FirmwareRevisionMismatch => Rule::FirmwareRevisionMatch,
            M::IdentifyVersionDiffers => Rule::IdentifyVersion,
            M::OuiZero => Rule::IeeeOui,
            M::CntlidReserved => Rule::ControllerIdRange,
            M::CntlidNotListed => Rule::ControllerLists,
            M::Rtd3eExceeded => Rule::Rtd3Entry,
            M::Rtd3rExceeded => Rule::Rtd3Resume,
            M::OaesReserved | M::OaesNsanClear => Rule::OaesDefined,
            M::EventBeforeEnable => Rule::OptionalEventEnabled,
            M::CtrattReserved => Rule::CtrattDefined,
            M::RpmbBpwpsUnspecified => Rule::RpmbBpWriteProtection,
            M::LpaMlpsClear => Rule::LogPageAttributes,
            M::FrmwNoSlots => Rule::FirmwareSlots,
            M::CctempBelowWctemp => Rule::CompositeTemperature,
            M::AerlLow => Rule::RecommendedLimits,
            M::PsdRelativeOutOfRange => Rule::PowerStateDescriptor,
            M::NqnNotTerminated => Rule::SubsystemNqn,
            M::VwcFlushBehaviorWrong => Rule::VolatileWriteCache,
            M::FnaBroadcastWrong => Rule::FormatAttributes,
            M::AvsccReserved => Rule::IdentifyReserved,
            M::OacsFormatClear => Rule::OacsFormat,
        })
    }
}

/// A numeric limit of a rule; `name` identifies it for the mutation run, which can shift it by +1 / -1.
pub fn lim(name: &'static str, v: i64) -> i64 {
    #[cfg(feature = "mutation")]
    {
        if let Ok(s) = std::env::var("NVME_MUTATE") {
            if let Some((n, d)) = s.split_once(':') {
                if n == name {
                    if let Ok(d) = d.parse::<i64>() {
                        mark();
                        return v + d;
                    }
                }
            }
        }
    }
    let _ = name;
    v
}

/// Record that the mutated code ran (the mutation run tells a surviving mutant from one no test reached).
#[cfg(feature = "mutation")]
fn mark() {
    if let Ok(p) = std::env::var("NVME_MUTATE_MARK") {
        let _ = std::fs::write(p, "1");
    }
}

/// Mutation hook of a whole rule: true when the rule is switched off (`off:<id>`).
fn rule_off(r: Rule) -> bool {
    #[cfg(feature = "mutation")]
    {
        if let Ok(s) = std::env::var("NVME_MUTATE") {
            let off = s == format!("off:{}", r.id());
            if off {
                mark();
            }
            return off;
        }
    }
    let _ = r;
    false
}

struct SqS {
    base: u64,
    /// The pages of a non-contiguous queue (empty: contiguous at `base`).
    pages: Vec<u64>,
    size: u16,
    cqid: u16,
    /// Tail the host last rang, and the head the controller last reported (SQHD) as the driver read it.
    tail: u16,
    head: u16,
    /// The host broke the queue (an invalid doorbell value, a full queue overflowed): SQHD no longer means anything.
    broken: bool,
}

struct CqS {
    base: u64,
    pages: Vec<u64>,
    size: u16,
    ien: bool,
    iv: u16,
    /// Next slot the host consumes, and the phase it expects there.
    seen: u16,
    phase: bool,
    /// Head the host last rang.
    head: u16,
    prev: HashMap<u16, [u8; 16]>,
}

#[derive(Clone, Debug, Default)]
struct Cmd {
    sqe: Sqe,
    /// A rule was found violated (reported or turned into an expectation).
    invalid: bool,
    /// Statuses the specification allows for this deliberately invalid command (empty: any).
    allowed: Vec<Status>,
    /// Write / Compare data (taken from host memory at submission) and the LBA range.
    data: Vec<u8>,
    segs: Vec<Seg>,
    slba: u64,
    nlb: u64,
    in_range: bool,
}

#[derive(Clone, Debug)]
enum Pending {
    /// Identify of `cns`, with the CNTID of the command (Controller Lists).
    Identify { cns: u8, cntid: u16 },
    /// The Firmware Slot Information log page.
    FwSlot,
    ReadData { exp: Vec<u8>, segs: Vec<Seg>, done: u64 },
    Smart { hrc: u64, hwc: u64 },
    /// A log page whose entries list what the controller supports (00h, 05h, 12h).
    Lists { lid: u8 },
}

#[derive(Default, Clone, Debug)]
struct CtrlInfo {
    mdts_bytes: u64,
    nn: u32,
    oncs: u16,
    aerl: u8,
    known: bool,
}

#[derive(Clone, Copy, Debug)]
struct MxE {
    lo: u32,
    hi: u32,
    masked: bool,
}

pub struct Checker {
    pub viol: Vec<Violation<Rule>>,
    t: Ps,
    now: u64,
    pub ps_per_clock: u64,
    /// Interrupt vectors the host allocated, and whether MSI-X (true) or MSI / pin (false) is in use; set by whoever builds the checker.
    pub vectors: u16,
    pub msix: bool,
    shadow: Mem,
    /// The Identify Controller fields and the behaviour they have to match (`ident.rs`).
    idn: ident::Ident,
    // registers
    cap_lo: Option<u32>,
    cap: Option<Cap>,
    cc: u32,
    rdy: bool,
    aqa: Option<u32>,
    asq: [Option<u32>; 2],
    acq: [Option<u32>; 2],
    en_wait: Option<u64>,
    dis_wait: Option<u64>,
    shn_wait: Option<u64>,
    shn_seen: bool,
    intms: u32,
    // queues
    sqs: HashMap<u16, SqS>,
    cqs: HashMap<u16, CqS>,
    out: HashMap<(u16, u16), std::collections::VecDeque<Cmd>>,
    nq_alloc: Option<(u16, u16)>,
    io_created: bool,
    aers: u32,
    ctrl: CtrlInfo,
    nsze: u64,
    lbads: u8,
    ns_known: bool,
    active: Vec<u32>,
    nsdata: BTreeMap<u64, Vec<u8>>,
    pending: Vec<(u64, Pending)>,
    // interrupts
    cq_seen_at: HashMap<u16, u64>,
    /// Interrupts that arrived on a vector since the host last waited (they may belong to completions it is about to see) and the
    /// vectors whose completions of this reap burst were already accounted for.
    credit: HashMap<u16, u32>,
    burst: std::collections::HashSet<u16>,
    coal: u32,
    /// MSI-X Table in BAR 0 (the controller keeps its own table): entries as the driver programmed them, the vectors whose
    /// message is held back by a mask bit, the vectors that saw an interrupt since they were masked, the clock of each unmask that
    /// owes a message and the vectors whose PBA bit was already reported.
    pub msix_table: bool,
    mx: HashMap<u16, MxE>,
    mx_held: std::collections::HashSet<u16>,
    mx_irq: std::collections::HashSet<u16>,
    mx_unmask_at: HashMap<u16, u64>,
    mx_reported: std::collections::HashSet<u16>,
    /// Controller Memory Buffer / Persistent Memory Region as the checker sees them: CMBMSC, PMRMSC, the CMBSZ / CMBLOC values read,
    /// PMRCTL.EN and the last NRDY read, the clock PMRCTL.EN was set at, and the dwords the host wrote to the CMB scratch area / PMR.
    /// `pmr_bytes` is the BAR 2 size and `pmr_bar` the BAR the host reached the PMR through (set by whoever builds the checker).
    pub pmr_bytes: u64,
    pub pmr_bar: u8,
    cmbmsc: u64,
    pmrmsc: u64,
    cmbsz: u32,
    cmbloc: u32,
    pmr_en: bool,
    pmr_nrdy: Option<bool>,
    pmr_en_at: Option<u64>,
    /// The clocks PMRCAP promises for NRDY to change (`pmr_window_clks` of the last PMRCAP read).
    pmr_window: u64,
    cmb_sh: BTreeMap<u64, u32>,
    pmr_sh: BTreeMap<u64, u32>,
    // negative mode
    neg: bool,
    pub expectations_checked: u64,
    // counters (also what ran)
    pub events: u64,
    pub commands: u64,
    pub reads_ok: u64,
    pub writes_ok: u64,
    pub irqs: u64,
}

struct ShadowRd<'a>(&'a Mem);

impl Rd for ShadowRd<'_> {
    async fn rd(&mut self, addr: u64, len: usize) -> Vec<u8> {
        self.0.vec(addr, len)
    }
}

impl Default for Checker {
    fn default() -> Checker {
        Checker::new()
    }
}

/// Address of entry `idx` of a queue: contiguous at `base` or in the page of its PRP List.
fn q_slot_addr(base: u64, pages: &[u64], page: u64, idx: u64, ent: u64) -> u64 {
    if pages.is_empty() { base + idx * ent } else { pages[(idx * ent / page) as usize] + idx * ent % page }
}

/// The slot of a completion queue that `addr` is the address of (a 16-byte entry), if any.
fn cq_slot(q: &CqS, page: u64, addr: u64) -> Option<u16> {
    if q.pages.is_empty() {
        return (addr >= q.base && addr < q.base + q.size as u64 * 16 && (addr - q.base) % 16 == 0).then(|| ((addr - q.base) / 16) as u16);
    }
    let i = q.pages.iter().position(|&p| addr >= p && addr < p + page)?;
    let off = addr - q.pages[i];
    let slot = i as u64 * (page / 16) + off / 16;
    (off % 16 == 0 && slot < q.size as u64).then_some(slot as u16)
}

fn ranges_overlap(a: u64, al: u64, b: u64, bl: u64) -> bool {
    a < b + bl && b < a + al
}

impl Checker {
    pub fn new() -> Checker {
        Checker {
            viol: Vec::new(),
            t: 0,
            now: 0,
            ps_per_clock: 4000,
            vectors: 4,
            msix: true,
            shadow: Mem::new(),
            idn: ident::Ident::default(),
            cap_lo: None,
            cap: None,
            cc: 0,
            rdy: false,
            aqa: None,
            asq: [None; 2],
            acq: [None; 2],
            en_wait: None,
            dis_wait: None,
            shn_wait: None,
            shn_seen: false,
            intms: 0,
            sqs: HashMap::new(),
            cqs: HashMap::new(),
            out: HashMap::new(),
            nq_alloc: None,
            io_created: false,
            aers: 0,
            ctrl: CtrlInfo::default(),
            nsze: 0,
            lbads: 9,
            ns_known: false,
            active: Vec::new(),
            nsdata: BTreeMap::new(),
            pending: Vec::new(),
            cq_seen_at: HashMap::new(),
            credit: HashMap::new(),
            burst: std::collections::HashSet::new(),
            msix_table: false,
            mx: HashMap::new(),
            mx_held: std::collections::HashSet::new(),
            mx_irq: std::collections::HashSet::new(),
            mx_unmask_at: HashMap::new(),
            mx_reported: std::collections::HashSet::new(),
            pmr_bytes: 0,
            pmr_bar: 2,
            cmbmsc: 0,
            pmrmsc: 0,
            cmbsz: 0,
            cmbloc: 0,
            pmr_en: false,
            pmr_nrdy: None,
            pmr_en_at: None,
            pmr_window: 0,
            cmb_sh: BTreeMap::new(),
            pmr_sh: BTreeMap::new(),
            coal: 0,
            neg: false,
            expectations_checked: 0,
            events: 0,
            commands: 0,
            reads_ok: 0,
            writes_ok: 0,
            irqs: 0,
        }
    }

    pub fn rules(&self) -> Vec<Rule> {
        let mut v: Vec<Rule> = self.viol.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }

    pub fn set_time(&mut self, clocks: u64) {
        self.now = clocks;
        self.t = clocks * self.ps_per_clock;
    }

    fn v(&mut self, r: Rule, msg: String) {
        if rule_off(r) {
            return;
        }
        self.viol.push(Violation { rule: r, t: self.t, msg });
    }

    /// A rule of the host. In negative mode (a deliberately invalid command) the rule is not reported; the statuses in `allowed`
    /// (the ones the specification permits) are expected on the completion instead.
    fn drv(&mut self, key: Option<(u16, u16)>, r: Rule, allowed: &[Status], msg: String) {
        if self.neg && !allowed.is_empty() {
            if let Some(k) = key {
                if let Some(c) = self.out.get_mut(&k).and_then(|d| d.back_mut()) {
                    c.invalid = true;
                    c.allowed.extend_from_slice(allowed);
                }
            }
            return;
        }
        if let Some(k) = key {
            if let Some(c) = self.out.get_mut(&k).and_then(|d| d.back_mut()) {
                c.invalid = true;
            }
        }
        self.v(r, msg);
    }

    fn enabled(&self) -> bool {
        self.cc & cc::EN != 0
    }

    fn page(&self) -> u64 {
        1u64 << (12 + cc::mps(self.cc))
    }

    fn window(&self) -> u64 {
        self.cap.map_or(1, |c| c.to.max(1) as u64) * TO_UNIT_CLKS
    }

    // ---------------------------------------------------------------------------------------------------------------------------
    // registers
    // ---------------------------------------------------------------------------------------------------------------------------

    pub fn rd(&mut self, off: u64, v: u32) {
        match off {
            CMBLOC | CMBSZ => {
                if off == CMBLOC {
                    self.cmbloc = v;
                } else {
                    self.cmbsz = v;
                }
                if self.cmbmsc & 1 == 0 && v != 0 {
                    self.v(Rule::CmbRegisters, format!("{} reads {v:#x} while CMBMSC.CRE is 0", if off == CMBLOC { "CMBLOC" } else { "CMBSZ" }));
                }
            }
            0x58 => {
                let want = self.cmbmsc & 3 == 3 && self.cmb_base_invalid();
                if (v & 1 != 0) != want {
                    self.v(Rule::CmbBaseInvalid, format!("CMBSTS.CBAI reads {} with CMBMSC {:#x}, PMRMSC {:#x}", v & 1, self.cmbmsc, self.pmrmsc));
                }
            }
            CRTO => {
                if let Some(c) = self.cap {
                    if c.crms & 1 != 0 && v & 0xffff == 0 {
                        self.v(Rule::CrtoDefined, format!("CRTO {v:#x}: CRWMT is 0 although CAP.CRMS.CRWMS is set"));
                    }
                    if c.crms & 2 == 0 && v >> 16 != 0 {
                        self.v(Rule::CrtoDefined, format!("CRTO {v:#x}: CRIMT is nonzero although CAP.CRMS.CRIMS is clear"));
                    }
                }
            }
            PMRCAP => {
                self.pmr_window = pmr_window_clks(v);
                self.check_pmrcap(v);
            }
            PMREBS => self.check_pmrebs(v),
            PMRSTS => {
                let nrdy = v >> 8 & 1 != 0;
                self.pmr_nrdy = Some(nrdy);
                if let Some(at) = self.pmr_en_at {
                    let limit = self.pmr_window as i64 + lim("pmr_slack", 64);
                    if !nrdy {
                        self.pmr_en_at = None;
                    } else if self.now as i64 - at as i64 > limit {
                        self.pmr_en_at = None;
                        self.v(Rule::PmrReady, format!("PMRSTS.NRDY still 1 {} clocks after PMRCTL.EN was set (limit {limit})", self.now - at));
                    }
                }
            }
            o if self.cmb_win(o) => {
                if let Some(&w) = self.cmb_sh.get(&o) {
                    if w != v {
                        self.v(Rule::CmbReadback, format!("CMB offset {:#x} reads {v:#x}, the host wrote {w:#x}", o - CMB_OFST));
                    }
                }
            }
            o if self.pmr_win(o) => {
                self.pmr_access(o);
                if let Some(&w) = self.pmr_sh.get(&o) {
                    if w != v && self.pmr_ready() {
                        self.v(Rule::PmrReadback, format!("PMR offset {:#x} reads {v:#x}, the host wrote {w:#x}", o - bar2_base(self.pmr_bytes)));
                    }
                }
            }
            o if self.msix_table && (MSIX_PBA..MSIX_PBA + 8 * (self.vectors as u64).div_ceil(64)).contains(&o) => {
                // the PBA bit of every vector held back by a mask bit is 1 (Transport 1.4 3.5)
                let word = ((o - MSIX_PBA) / 4) as u16;
                let held: Vec<u16> = self.mx_held.iter().copied().filter(|x| x / 32 == word).collect();
                for x in held {
                    if v >> (x % 32) & 1 == 0 && self.mx_reported.insert(x) {
                        self.v(Rule::MsixPending, format!("PBA bit of vector {x} reads 0 while its message is held back by the mask bit"));
                    }
                }
            }
            0x00 => {
                self.cap_lo = Some(v);
                if v >> 19 & 0x1f != 0 {
                    self.v(Rule::CapSanity, format!("CAP reserved bits 23:19 read {:#x}", v >> 19 & 0x1f));
                }
            }
            0x04 => {
                let c = Cap::decode((v as u64) << 32 | self.cap_lo.unwrap_or(0) as u64);
                self.cap = Some(c);
                if v >> 30 != 0 {
                    self.v(Rule::CapSanity, format!("CAP reserved bits 63:62 read {}", v >> 30));
                }
                if (c.mqes as i64) < lim("mqes_min", 1) || c.mpsmin > c.mpsmax {
                    self.v(Rule::CapSanity, format!("CAP MQES {} MPSMIN {} MPSMAX {}", c.mqes, c.mpsmin, c.mpsmax));
                }
            }
            VS => {
                self.ident_vs(v);
                let ok = [0x0001_0000u32, 0x0001_0100, 0x0001_0200, 0x0001_0201, 0x0001_0300, 0x0001_0400, 0x0002_0000, 0x0002_0100, 0x0002_0200, 0x0002_0300, 0x0002_0400];
                if !ok.contains(&v) {
                    self.v(Rule::VersionDefined, format!("VS {v:#x}"));
                }
            }
            CSTS => {
                let rdy = v & csts::RDY != 0;
                self.rdy = rdy;
                self.ident_csts(v);
                let w = self.window() as i64;
                let slack = lim("rdy_slack", 64);
                if let Some(t0) = self.en_wait {
                    if rdy {
                        self.en_wait = None;
                    } else if self.now as i64 - t0 as i64 > w + slack {
                        self.en_wait = None;
                        self.ident_rdy_window();
                        self.v(Rule::RdyWithinTo, format!("CSTS.RDY still 0 {} clocks after CC.EN was set (window {w})", self.now - t0));
                    }
                }
                if let Some(t0) = self.dis_wait {
                    if !rdy {
                        self.dis_wait = None;
                    } else if self.now as i64 - t0 as i64 > w + slack {
                        self.dis_wait = None;
                        self.v(Rule::RdyClearWithinTo, format!("CSTS.RDY still 1 {} clocks after CC.EN was cleared (window {w})", self.now - t0));
                    }
                }
                if let Some(t0) = self.shn_wait {
                    if csts::shst(v) == 2 {
                        self.shn_wait = None;
                    } else if self.now as i64 - t0 as i64 > w + slack {
                        self.shn_wait = None;
                        self.ident_shst_window();
                        self.v(Rule::ShutdownWithinTo, format!("CSTS.SHST {} {} clocks after CC.SHN was written (window {w})", csts::shst(v), self.now - t0));
                    }
                }
            }
            AQA => {
                if let Some(w) = self.aqa {
                    if w & 0x0fff_0fff != v {
                        self.v(Rule::AdminQueuePersist, format!("AQA reads {v:#x}, written {w:#x}"));
                    }
                }
            }
            ASQ | 0x2c | ACQ | 0x34 => {
                let (arr, i) = if off < ACQ { (&self.asq, ((off - ASQ) / 4) as usize) } else { (&self.acq, ((off - ACQ) / 4) as usize) };
                if let Some(w) = arr[i] {
                    let mask = if i == 0 { 0xffff_f000 } else { 0xffff_ffff };
                    if w & mask != v {
                        self.v(Rule::AdminQueuePersist, format!("register {off:#x} reads {v:#x}, written {w:#x}"));
                    }
                }
            }
            o if o >= DOORBELLS => self.v(Rule::DoorbellRead, format!("read of the doorbell at {o:#x}")),
            _ => {}
        }
    }

    pub fn wr(&mut self, off: u64, v: u32) {
        match off {
            CMBMSC => self.cmbmsc = self.cmbmsc & !0xffff_ffff | v as u64,
            0x54 => self.cmbmsc = self.cmbmsc & 0xffff_ffff | (v as u64) << 32,
            PMRMSCL => self.pmrmsc = self.pmrmsc & !0xffff_ffff | v as u64,
            PMRMSCU => self.pmrmsc = self.pmrmsc & 0xffff_ffff | (v as u64) << 32,
            PMRCTL => {
                let en = v & 1 != 0;
                if en && !self.pmr_en {
                    self.pmr_en_at = Some(self.now);
                    self.pmr_nrdy = None;
                }
                if !en {
                    self.pmr_nrdy = None;
                }
                self.pmr_en = en;
            }
            o if self.cmb_win(o) => {
                self.cmb_sh.insert(o, v);
            }
            o if self.pmr_win(o) => {
                self.pmr_access(o);
                if self.pmr_ready() {
                    self.pmr_sh.insert(o, v);
                }
            }
            CC => self.write_cc(v),
            AQA | ASQ | 0x2c | ACQ | 0x34 => {
                if self.enabled() {
                    self.v(Rule::AdminQueueWhileEnabled, format!("register {off:#x} written while CC.EN is 1"));
                }
                match off {
                    AQA => self.aqa = Some(v),
                    ASQ => self.asq[0] = Some(v),
                    0x2c => self.asq[1] = Some(v),
                    ACQ => self.acq[0] = Some(v),
                    _ => self.acq[1] = Some(v),
                }
            }
            INTMS | INTMC => {
                if self.msix {
                    self.v(Rule::IntmsInMsix, format!("INTMS / INTMC {off:#x} written with MSI-X in use"));
                }
                if off == INTMS {
                    self.intms |= v;
                } else {
                    self.intms &= !v;
                }
            }
            o if self.msix_table && (MSIX_TABLE..MSIX_TABLE + 16 * self.vectors as u64).contains(&o) => self.mx_write(o, v),
            o if o >= DOORBELLS => {
                // a doorbell write starts a new burst of completions: interrupts seen so far belonged to earlier ones
                self.wait_start();
                self.doorbell(o, v)
            }
            _ => {}
        }
    }

    fn write_cc(&mut self, v: u32) {
        let old = self.cc;
        let (oe, ne) = (old & cc::EN != 0, v & cc::EN != 0);
        let cap = self.cap.unwrap_or(Cap::decode(0));
        if oe && ne {
            if cc::mps(old) != cc::mps(v) || cc::css(old) != cc::css(v) || cc::ams(old) != cc::ams(v) {
                self.v(Rule::CcWhileEnabled, format!("CC {old:#x} -> {v:#x} with CC.EN set"));
            }
        }
        if !oe && ne {
            // enable
            let have_aq = self.aqa.is_some() && self.asq[0].is_some() && self.acq[0].is_some();
            if !have_aq {
                self.v(Rule::EnBeforeAdminQueue, format!("CC.EN set with AQA {:?} ASQ {:?} ACQ {:?} programmed", self.aqa.is_some(), self.asq[0].is_some(), self.acq[0].is_some()));
            }
            if self.rdy {
                self.v(Rule::EnableToggle, "CC.EN set while CSTS.RDY is 1".into());
            }
            if let Some(a) = self.aqa {
                if (a & 0xfff) as i64 + 1 < lim("aq_min", 2) || (a >> 16 & 0xfff) as i64 + 1 < lim("aq_min", 2) {
                    self.v(Rule::AdminQueueSize, format!("AQA {a:#x}: an Admin queue of fewer than two entries"));
                }
            }
            let mps = cc::mps(v);
            if cap.mpsmin <= cap.mpsmax && ((mps as i64) < lim("mps_min", cap.mpsmin as i64) || (mps as i64) > lim("mps_max", cap.mpsmax as i64)) {
                self.v(Rule::MpsRange, format!("CC.MPS {mps} outside CAP.MPSMIN {} .. MPSMAX {}", cap.mpsmin, cap.mpsmax));
            }
            let page = 1u64 << (12 + mps);
            for (n, w) in [("ASQ", self.asq[0]), ("ACQ", self.acq[0])] {
                if let Some(w) = w {
                    if w as u64 % page != 0 && (w & 0xfff != 0 || (w as u64) % page != 0) {
                        self.v(Rule::AdminQueueAlign, format!("{n} {w:#x} is not aligned to the {page:#x} byte memory page"));
                    }
                }
            }
            self.en_wait = Some(self.now);
            self.ident_enable();
            self.dis_wait = None;
            self.shn_seen = false;
            self.shn_wait = None;
            // the Admin queues come into being
            let sqs = self.aqa.map_or(2, |a| (a & 0xfff) as u16 + 1);
            let cqs = self.aqa.map_or(2, |a| (a >> 16 & 0xfff) as u16 + 1);
            let asq = (self.asq[0].unwrap_or(0) as u64 & !0xfff) | (self.asq[1].unwrap_or(0) as u64) << 32;
            let acq = (self.acq[0].unwrap_or(0) as u64 & !0xfff) | (self.acq[1].unwrap_or(0) as u64) << 32;
            self.sqs.clear();
            self.cqs.clear();
            self.sqs.insert(0, SqS { base: asq, pages: Vec::new(), size: sqs, cqid: 0, tail: 0, head: 0, broken: false });
            self.cqs.insert(0, CqS { base: acq, pages: Vec::new(), size: cqs, ien: true, iv: 0, seen: 0, phase: true, head: 0, prev: HashMap::new() });
        }
        if oe && !ne {
            if !self.rdy {
                self.v(Rule::EnableToggle, "CC.EN cleared while CSTS.RDY is 0".into());
            }
            self.dis_wait = Some(self.now);
            self.en_wait = None;
            self.reset_state();
        }
        self.cc = v;
        if cc::shn(v) != 0 && cc::shn(old) == 0 {
            if cc::shn(v) == 1 && self.sqs.keys().any(|&q| q != 0) {
                self.v(Rule::ShutdownQueues, "CC.SHN = 01b with I/O queues still created".into());
            }
            self.shn_seen = true;
            self.shn_wait = Some(self.now);
            self.ident_shn(cc::shn(v));
        }
        if cc::shn(v) == 0 {
            self.shn_seen = false;
        }
    }

    /// A Controller Reset: the controller's queues, features and outstanding commands are gone.
    fn reset_state(&mut self) {
        self.sqs.clear();
        self.cqs.clear();
        self.out.clear();
        self.nq_alloc = None;
        self.io_created = false;
        self.aers = 0;
        self.coal = 0;
        self.cq_seen_at.clear();
        self.ident_reset();
    }

    // ---------------------------------------------------------------------------------------------------------------------------
    // doorbells
    // ---------------------------------------------------------------------------------------------------------------------------

    fn doorbell(&mut self, off: u64, v: u32) {
        let dstrd = self.cap.map_or(0, |c| c.dstrd);
        let stride = 4u64 << dstrd;
        let rel = off - DOORBELLS;
        if rel % stride != 0 {
            self.v(Rule::DoorbellStride, format!("doorbell write at {off:#x}: not 1000h + n * {stride}"));
            return;
        }
        let idx = rel / stride;
        let qid = (idx / 2) as u16;
        let val = (v & 0xffff) as u16;
        if idx & 1 == 0 {
            self.sq_doorbell(qid, val);
        } else {
            self.cq_doorbell(qid, val);
        }
    }

    fn sq_doorbell(&mut self, qid: u16, val: u16) {
        if !self.sqs.contains_key(&qid) {
            self.v(Rule::DoorbellNoQueue, format!("tail doorbell of submission queue {qid}, which does not exist"));
            return;
        }
        if !self.rdy && self.enabled() {
            self.v(Rule::SubmitBeforeReady, format!("submission queue {qid} doorbell written while CSTS.RDY is 0"));
        }
        if self.shn_seen {
            self.v(Rule::SubmitAfterShutdown, format!("submission queue {qid} doorbell written after CC.SHN"));
        }
        let (size, tail, head) = {
            let q = &self.sqs[&qid];
            (q.size, q.tail, q.head)
        };
        if val as i64 >= lim("sq_size", size as i64) {
            self.v(Rule::SqTailRange, format!("queue {qid} tail doorbell {val} with {size} entries"));
            self.sqs.get_mut(&qid).unwrap().broken = true;
            return;
        }
        let new = (val + size - tail) % size;
        let used = (tail + size - head) % size;
        if (new + used) as i64 > lim("sq_cap", size as i64 - 1) {
            self.v(Rule::SqFull, format!("queue {qid}: {new} new entries with {used} of {} in use", size - 1));
            self.sqs.get_mut(&qid).unwrap().broken = true;
        }
        let (base, mut i) = (self.sqs[&qid].base, tail);
        while i != val {
            let at = q_slot_addr(base, &self.sqs[&qid].pages, self.page(), i as u64, 64);
            let raw = self.shadow.vec(at, 64);
            let sqe = Sqe::from_bytes(&raw);
            self.check_sqe(qid, sqe);
            i = (i + 1) % size;
        }
        self.sqs.get_mut(&qid).unwrap().tail = val;
    }

    /// The `n` page addresses of a PRP List at `ptr` as the driver wrote them (the last entry of a full list page chains to the next).
    fn list_pages(&self, ptr: u64, n: u64) -> Vec<u64> {
        let per = self.page() / 8;
        let (mut list, mut out) = (ptr, Vec::new());
        while (out.len() as u64) < n {
            let more = n - out.len() as u64 > per;
            let take = if more { per - 1 } else { n - out.len() as u64 };
            let raw = self.shadow.vec(list, 8 * (take + u64::from(more)) as usize);
            let ent = |i: usize| u64::from_le_bytes(raw[8 * i..8 * i + 8].try_into().unwrap());
            out.extend((0..take as usize).map(ent));
            if more {
                list = ent(take as usize);
            }
        }
        out
    }

    fn cq_doorbell(&mut self, qid: u16, val: u16) {
        let Some(q) = self.cqs.get(&qid) else {
            self.v(Rule::DoorbellNoQueue, format!("head doorbell of completion queue {qid}, which does not exist"));
            return;
        };
        let (size, seen, head) = (q.size, q.seen, q.head);
        if val as i64 >= lim("cq_size", size as i64) {
            self.v(Rule::CqHeadRange, format!("queue {qid} head doorbell {val} with {size} entries"));
            return;
        }
        // the head may move up to the next slot the host has not seen posted
        let adv = (val + size - head) % size;
        let avail = (seen + size - head) % size;
        if adv as i64 > lim("cq_avail", avail as i64) {
            self.v(Rule::CqHeadPast, format!("queue {qid} head doorbell {val}: only {avail} entries seen posted since {head}"));
        }
        let q = self.cqs.get_mut(&qid).unwrap();
        q.head = val;
        // every completion the host has seen is acknowledged: no interrupt is owed for it any more (Transport 3.5.1)
        if q.head == q.seen {
            let iv = q.iv;
            self.cq_seen_at.remove(&iv);
        }
    }

    // ---------------------------------------------------------------------------------------------------------------------------
    // memory
    // ---------------------------------------------------------------------------------------------------------------------------

    pub fn mem_wr(&mut self, addr: u64, data: &[u8]) {
        self.shadow.write(addr, data);
    }

    pub fn mem_rd(&mut self, addr: u64, data: &[u8]) {
        self.shadow.write(addr, data);
        // a completion queue slot?
        let page = self.page();
        let hit = if data.len() == 16 { self.cqs.iter().find_map(|(&id, q)| cq_slot(q, page, addr).map(|s| (id, s))) } else { None };
        if let Some((cqid, slot)) = hit {
            self.cqe(cqid, slot, data);
            return;
        }
        self.read_pending(addr, data);
    }

    /// The Supported Log Pages (00h), Commands Supported and Effects (05h) and Feature Identifiers Supported and Effects (12h) log pages:
    /// every mandatory entry has bit 0 set, an entry with bit 0 clear is all zero (Figures 211, 217, 271).
    fn parse_lists(&mut self, lid: u8, d: &[u8]) {
        let dw = |i: usize| u32::from_le_bytes(d[4 * i..4 * i + 4].try_into().unwrap());
        let mut missing: Vec<usize> = Vec::new();
        let mandatory: &[usize] = match lid {
            lid::SUPPORTED => &[0x00, 0x01, 0x02, 0x03, 0x05, 0x12],
            // Admin: Delete / Create I/O SQ, Get Log Page, Delete / Create I/O CQ, Identify, Abort, Set / Get Features, AER;
            // I/O (NVM command set): Flush, Write, Read (Figures 28, 30)
            lid::CMD_EFFECTS => &[0x00, 0x01, 0x02, 0x04, 0x05, 0x06, 0x08, 0x09, 0x0a, 0x0c, 256, 257, 258],
            _ => &[0x01, 0x02, 0x04, 0x07, 0x08, 0x09, 0x0b],
        };
        for &i in mandatory {
            if dw(i) & 1 == 0 {
                missing.push(i);
            }
        }
        let dirty: Vec<usize> = (0..if lid == lid::CMD_EFFECTS { 512 } else { 256 }).filter(|&i| dw(i) & 1 == 0 && dw(i) != 0).collect();
        if !missing.is_empty() || !dirty.is_empty() {
            self.v(Rule::SupportedLists, format!("log page {lid:#x}: mandatory entries not marked supported {missing:x?}, unsupported entries with other fields set {dirty:x?}"));
        }
    }

    fn read_pending(&mut self, addr: u64, data: &[u8]) {
        let mut i = 0;
        while i < self.pending.len() {
            let (pa, p) = self.pending[i].clone();
            let mut remove = false;
            match p {
                Pending::Identify { cns, cntid } => {
                    if addr == pa && data.len() >= 4096 {
                        self.parse_identify(cns, cntid, data);
                        remove = true;
                    }
                }
                Pending::FwSlot => {
                    if addr == pa && data.len() >= 512 {
                        self.check_fw_slot(data);
                        remove = true;
                    }
                }
                Pending::Lists { lid } => {
                    if addr == pa && data.len() >= 4096 {
                        self.parse_lists(lid, data);
                        remove = true;
                    }
                }
                Pending::Smart { hrc, hwc } => {
                    if addr == pa && data.len() >= 96 {
                        let r = u64::from_le_bytes(data[64..72].try_into().unwrap());
                        let w = u64::from_le_bytes(data[80..88].try_into().unwrap());
                        if r != hrc || w != hwc {
                            self.v(Rule::SmartCounters, format!("SMART Host Read / Write Commands {r} / {w}, the controller completed {hrc} / {hwc}"));
                        }
                        remove = true;
                    }
                }
                Pending::ReadData { exp, segs, mut done } => {
                    // compare what the host read against what the logical blocks hold
                    let mut off = 0usize;
                    let mut bad = None;
                    for s in &segs {
                        if !s.bucket && ranges_overlap(addr, data.len() as u64, s.addr, s.len as u64) {
                            let lo = addr.max(s.addr);
                            let hi = (addr + data.len() as u64).min(s.addr + s.len as u64);
                            let (a, b) = ((lo - addr) as usize, (hi - addr) as usize);
                            let e0 = off + (lo - s.addr) as usize;
                            if data[a..b] != exp[e0..e0 + (b - a)] {
                                bad = Some(lo);
                            }
                            done += hi - lo;
                        }
                        off += s.len;
                    }
                    if let Some(at) = bad {
                        self.v(Rule::ReadData, format!("Read data at host address {at:#x} differs from what was written"));
                        remove = true;
                    } else if done >= segs.iter().filter(|s| !s.bucket).map(|s| s.len as u64).sum::<u64>() {
                        remove = true;
                    } else {
                        self.pending[i].1 = Pending::ReadData { exp, segs, done };
                    }
                }
            }
            if remove {
                self.pending.remove(i);
            } else {
                i += 1;
            }
        }
    }

    fn parse_identify(&mut self, cns: u8, cntid: u16, d: &[u8]) {
        match cns {
            0x12 | 0x13 => self.check_controller_list(cns, cntid, d),
            1 => {
                let mdts = d[77];
                let min_page = 4096u64 << self.cap.map_or(0, |c| c.mpsmin);
                self.ctrl = CtrlInfo {
                    mdts_bytes: if mdts == 0 { 0 } else { min_page << mdts },
                    nn: u32::from_le_bytes(d[516..520].try_into().unwrap()),
                    oncs: u16::from_le_bytes(d[520..522].try_into().unwrap()),
                    aerl: d[259],
                    known: true,
                };
                if d[512] != 0x66 || d[513] != 0x44 {
                    self.v(Rule::IdentifyEntrySize, format!("SQES {:#x} CQES {:#x}", d[512], d[513]));
                }
                if d[111] == 0 {
                    self.v(Rule::CntrlType, "CNTRLTYPE 0h: the controller type is not reported".into());
                }
                self.check_identify_controller(d);
            }
            8 => {
                // NSFEAT bits 7:6 and 2:0, NMIC bits 7:2 are reserved
                if d[0] & 0xc7 != 0 || d[1] & 0xfc != 0 {
                    self.v(Rule::IdentifyIndependent, format!("reserved bits set: NSFEAT {:#x} NMIC {:#x}", d[0], d[1]));
                }
            }
            0 => {
                let nsze = u64::from_le_bytes(d[0..8].try_into().unwrap());
                if nsze != 0 {
                    let flbas = (d[26] & 0xf) as usize;
                    self.nsze = nsze;
                    self.lbads = d[128 + 4 * flbas + 2];
                    self.ns_known = true;
                }
            }
            2 => {
                self.active = (0..1024).map(|i| u32::from_le_bytes(d[4 * i..4 * i + 4].try_into().unwrap())).take_while(|&n| n != 0).collect();
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------------------------------------------------------------------------
    // commands
    // ---------------------------------------------------------------------------------------------------------------------------

    /// Check the data pointer of `s` for `len` bytes; the violations are the host's.
    fn check_dptr(&mut self, key: (u16, u16), s: &Sqe, len: usize, read_dir: bool) -> Vec<Seg> {
        if len == 0 {
            return Vec::new();
        }
        let page = self.page();
        let mut rd = ShadowRd(&self.shadow);
        if s.uses_sgl() {
            match block_on(sgl_segments(&mut rd, s.dptr(), len, true, 0, read_dir)) {
                Ok(v) => v,
                Err(e) => {
                    let (r, a): (Rule, &[Status]) = match e {
                        SglErr::SegmentNotLast => (Rule::SglSegmentLast, &[Status::INVALID_SGL_SEG, Status::INVALID_SGL_COUNT]),
                        SglErr::LastSegmentHasSegment => (Rule::SglLastSegment, &[Status::INVALID_SGL_SEG, Status::INVALID_SGL_COUNT]),
                        SglErr::SegLength => (Rule::SglSegmentLength, &[Status::INVALID_SGL_SEG, Status::DATA_SGL_LEN]),
                        SglErr::BadType => (Rule::SglType, &[Status::SGL_TYPE_INVALID]),
                        SglErr::TooShort | SglErr::Overflow | SglErr::TooMany => (Rule::SglCoversTransfer, &[Status::DATA_SGL_LEN]),
                        SglErr::DwordAlign => (Rule::SglDwordAligned, &[Status::SUCCESS, Status::INVALID_FIELD]),
                    };
                    self.drv(Some(key), r, a, format!("{e:?}"));
                    Vec::new()
                }
            }
        } else {
            let list = len as u64 > (page - s.prp1 % page) + page;
            let host_sq = self.sqs.get(&key.0).is_some_and(|q| !self.cmb_range().is_some_and(|(cba, size)| q.base >= cba && q.base < cba + size));
            if let Some((cba, size)) = self.cmb_range() {
                if list && key.0 != 0 && host_sq && s.prp2 >= cba && s.prp2 < cba + size {
                    self.drv(Some(key), Rule::CmbListLocation, &[Status::INVALID_CMB_USE], format!("PRP List at {:#x} in the CMB for a command of host queue {}", s.prp2, key.0));
                }
            }
            let mut rd = ShadowRd(&self.shadow);
            match block_on(prp_segments(&mut rd, s.prp1, s.prp2, len, page)) {
                Ok(v) => v,
                Err(e) => {
                    let (r, a): (Rule, &[Status]) = match e {
                        PrpErr::Prp1Dword => (Rule::Prp1Dword, &[Status::SUCCESS, Status::PRP_OFFSET_INVALID]),
                        PrpErr::Prp2Offset => (Rule::Prp2Offset, &[Status::PRP_OFFSET_INVALID]),
                        PrpErr::ListQword => (Rule::PrpListAlign, &[]),
                        PrpErr::ListEntryOffset => (Rule::PrpListEntry, &[Status::PRP_OFFSET_INVALID]),
                        PrpErr::NullEntry => (Rule::PrpPresent, &[]),
                    };
                    self.drv(Some(key), r, a, format!("{e:?}"));
                    Vec::new()
                }
            }
        }
    }

    fn check_sqe(&mut self, qid: u16, s: Sqe) {
        let key = (qid, s.cid);
        self.commands += 1;
        if self.out.contains_key(&key) {
            self.v(Rule::CidUnique, format!("queue {qid}: command identifier {:#x} is still outstanding", s.cid));
        }
        let mut cmd = Cmd { sqe: s, ..Cmd::default() };
        cmd.in_range = true;
        self.out.entry(key).or_default().push_back(cmd);
        if s.psdt == 3 {
            self.drv(Some(key), Rule::PsdtReserved, &[Status::INVALID_FIELD], "PSDT 11b".into());
        }
        if qid == 0 {
            self.check_admin(key, s);
        } else {
            self.check_io(key, s);
        }
    }

    fn check_admin(&mut self, key: (u16, u16), s: Sqe) {
        let cap = self.cap.unwrap_or(Cap::decode(0));
        match s.opc {
            aop::IDENTIFY => {
                let _ = self.check_dptr(key, &s, 4096, true);
                let cns = s.cdw10 as u8;
                if cns == 0 && s.nsid == 0 {
                    self.drv(Some(key), Rule::IdentifyNsid, &[Status::INVALID_NS_OR_FORMAT], "Identify Namespace of NSID 0".into());
                }
            }
            aop::CREATE_IOCQ | aop::CREATE_IOSQ => {
                let is_cq = s.opc == aop::CREATE_IOCQ;
                let qid = s.cdw10 as u16;
                let qsize = (s.cdw10 >> 16) as u16;
                let pc = s.cdw11 & 1 != 0;
                let want = if is_cq { CQES_LOG2 as u32 } else { SQES_LOG2 as u32 };
                let have = if is_cq { cc::iocqes(self.cc) } else { cc::iosqes(self.cc) };
                if have != want {
                    self.drv(Some(key), Rule::QueueEntrySize, &[Status::INVALID_QSIZE], format!("CC entry size {have}, queue entries need {want}"));
                }
                if (qsize as i64) < lim("qsize_min", 1) || (qsize as i64) > lim("qsize_max", cap.mqes as i64) {
                    self.drv(Some(key), Rule::QueueSize, &[Status::INVALID_QSIZE], format!("QSIZE {qsize} with CAP.MQES {}", cap.mqes));
                }
                let (alloc_s, alloc_c) = self.nq_alloc.unwrap_or((0, 0));
                let alloc = if is_cq { alloc_c } else { alloc_s } as i64 + 1;
                let used = if is_cq { self.cqs.contains_key(&qid) } else { self.sqs.contains_key(&qid) };
                if qid == 0 || (qid as i64) > lim("qid_max", alloc) || used {
                    self.drv(Some(key), Rule::QueueId, &[Status::INVALID_QID], format!("queue identifier {qid} (allocated {alloc})"));
                }
                if !pc && cap.cqr {
                    self.drv(Some(key), Rule::QueueContiguous, &[Status::INVALID_FIELD], "PC cleared with CAP.CQR set".into());
                }
                if let Some((cba, size)) = self.cmb_range() {
                    if s.prp1 >= cba && s.prp1 < cba + size {
                        let flag = if is_cq { 1 << 1 } else { 1 };
                        if self.cmbsz & flag == 0 {
                            self.drv(Some(key), Rule::CmbQueueSupport, &[], format!("queue placed in the CMB with CMBSZ {:#x}", self.cmbsz));
                        }
                    }
                }
                if !pc && !cap.cqr && qsize > 0 && s.prp1 % self.page() == 0 {
                    // a non-contiguous queue: PRP1 names a PRP List with one page address per page of the queue
                    let n = ((qsize as u64 + 1) * if is_cq { 16 } else { 64 }).div_ceil(self.page());
                    let pages = self.list_pages(s.prp1, n);
                    if pages.iter().any(|e| e % self.page() != 0) {
                        self.drv(Some(key), Rule::QueueListEntry, &[Status::PRP_OFFSET_INVALID], format!("a PRP List entry of queue {qid} is not page aligned: {pages:x?}"));
                    }
                    if pages.contains(&0) {
                        self.drv(Some(key), Rule::QueueListLength, &[], format!("the PRP List of queue {qid} has fewer than {n} page entries"));
                    }
                }
                if s.prp1 % self.page() != 0 {
                    self.drv(Some(key), Rule::QueueAlign, &[Status::PRP_OFFSET_INVALID], format!("queue PRP1 {:#x}", s.prp1));
                }
                if is_cq {
                    let iv = (s.cdw11 >> 16) as i64;
                    if iv >= lim("vectors", self.vectors as i64) {
                        self.drv(Some(key), Rule::InterruptVector, &[Status::INVALID_IV], format!("IV {iv} with {} vectors", self.vectors));
                    } else if self.msix_table && self.mx.get(&(iv as u16)).is_none_or(|e| e.lo == 0 && e.hi == 0) {
                        self.drv(Some(key), Rule::MsixProgrammed, &[], format!("vector {iv} has no MSI-X message address when its Completion Queue is created"));
                    }
                } else {
                    let cqid = (s.cdw11 >> 16) as u16;
                    if !self.cqs.contains_key(&cqid) && cqid != 0 && cqid as i64 <= alloc_c as i64 + 1 {
                        self.drv(Some(key), Rule::SqBeforeCq, &[Status::CQ_INVALID], format!("completion queue {cqid} is not created"));
                    }
                }
            }
            aop::DELETE_IOCQ => {
                let qid = s.cdw10 as u16;
                if self.sqs.values().any(|q| q.cqid == qid) && self.cqs.contains_key(&qid) {
                    self.drv(Some(key), Rule::CqDeleteOrder, &[Status::INVALID_QDELETION], format!("completion queue {qid} still has submission queues"));
                }
            }
            aop::SET_FEATURES | aop::GET_FEATURES => {
                let fid = s.cdw10 as u8;
                let known = matches!(fid, 1 | 2 | 4 | 5 | 6 | 7 | 8 | 9 | 0x0a | 0x0b);
                if !known {
                    self.drv(Some(key), Rule::FeatureId, &[Status::INVALID_FIELD], format!("feature identifier {fid:#x}"));
                } else if s.opc == aop::SET_FEATURES {
                    if s.cdw10 >> 31 & 1 != 0 {
                        self.drv(Some(key), Rule::FeatureSave, &[Status::FEATURE_NOT_SAVEABLE], format!("SV set for feature {fid:#x}"));
                    }
                    if fid == fid::NUM_QUEUES {
                        if s.cdw11 & 0xffff == 0xffff || s.cdw11 >> 16 == 0xffff {
                            self.drv(Some(key), Rule::NumQueuesMax, &[Status::INVALID_FIELD], "Number of Queues Requested 65535".into());
                        }
                        if self.io_created || self.nq_alloc.is_some() && self.sqs.len() + self.cqs.len() > 2 {
                            self.drv(Some(key), Rule::NumQueuesOnce, &[Status::new(0, 0x0c)], "Number of Queues set after I/O queues exist".into());
                        }
                    }
                    if fid == fid::IRQ_COALESCING {
                        self.coal = s.cdw11 & 0xffff;
                    }
                }
            }
            aop::GET_LOG_PAGE => {
                let lid = s.cdw10 as u8;
                let numd = ((s.cdw10 >> 16) as u64 | (s.cdw11 as u64 & 0xffff) << 16) + 1;
                if !matches!(lid, lid::ERROR | lid::SMART | lid::FW_SLOT | lid::SUPPORTED | lid::CHANGED_NS | lid::CMD_EFFECTS | lid::FEAT_EFFECTS) {
                    self.drv(Some(key), Rule::LogPageId, &[Status::INVALID_LOG_PAGE], format!("log page identifier {lid:#x}"));
                }
                if s.cdw12 & 3 != 0 {
                    self.drv(Some(key), Rule::LogPageOffset, &[Status::SUCCESS, Status::INVALID_FIELD], format!("log page offset {:#x}", s.cdw12));
                }
                let _ = self.check_dptr(key, &s, (numd * 4) as usize, true);
            }
            aop::ASYNC_EVENT => {
                self.aers += 1;
                if self.ctrl.known && self.aers as i64 > lim("aer_max", self.ctrl.aerl as i64 + 1) {
                    self.drv(Some(key), Rule::AerLimit, &[Status::AER_LIMIT], format!("{} outstanding Asynchronous Event Requests with AERL {}", self.aers, self.ctrl.aerl));
                }
            }
            aop::FORMAT_NVM => {
                let lbaf = (s.cdw10 & 0xf) as i64;
                if lbaf > lim("nlbaf", 1) {
                    self.drv(Some(key), Rule::FormatLbaf, &[Status::INVALID_FORMAT], format!("LBA format {lbaf}"));
                }
            }
            _ => {}
        }
    }

    fn check_io(&mut self, key: (u16, u16), s: Sqe) {
        let known_op = matches!(s.opc, nop::FLUSH | nop::WRITE | nop::READ) || (s.opc == nop::COMPARE && self.oncs_bit(0)) || (s.opc == nop::WRITE_ZEROES && self.oncs_bit(3)) || (s.opc == nop::DATASET_MGMT && self.oncs_bit(2));
        if !known_op {
            self.drv(Some(key), Rule::UnsupportedOpcode, &[Status::INVALID_OPCODE], format!("I/O opcode {:#x}", s.opc));
            return;
        }
        let nn = if self.ctrl.known { self.ctrl.nn } else { 1 };
        let active = if self.active.is_empty() { vec![1] } else { self.active.clone() };
        let _ = nn;
        let nsid_ok = active.contains(&s.nsid) || (s.opc == nop::FLUSH && s.nsid == 0xffff_ffff);
        if !nsid_ok {
            self.drv(Some(key), Rule::NamespaceId, &[Status::INVALID_NS_OR_FORMAT], format!("NSID {:#x} is not an active namespace", s.nsid));
            return;
        }
        let lbs = 1u64 << self.lbads;
        match s.opc {
            nop::READ | nop::WRITE | nop::COMPARE | nop::WRITE_ZEROES => {
                let slba = s.cdw10 as u64 | (s.cdw11 as u64) << 32;
                let nlb = (s.cdw12 & 0xffff) as u64 + 1;
                let bytes = nlb * lbs;
                let mut in_range = true;
                if self.ns_known && slba.saturating_add(nlb) as i64 > lim("nsze", self.nsze as i64) {
                    in_range = false;
                    self.drv(Some(key), Rule::LbaRange, &[Status::LBA_RANGE], format!("SLBA {slba} + {nlb} blocks beyond NSZE {}", self.nsze));
                }
                let mut segs = Vec::new();
                let mut data = Vec::new();
                if s.opc != nop::WRITE_ZEROES {
                    if self.ctrl.mdts_bytes != 0 && bytes as i64 > lim("mdts", self.ctrl.mdts_bytes as i64) {
                        self.drv(Some(key), Rule::TransferSize, &[Status::INVALID_FIELD], format!("{bytes} bytes with MDTS {} bytes", self.ctrl.mdts_bytes));
                    }
                    segs = self.check_dptr(key, &s, bytes as usize, s.opc == nop::READ);
                    if s.opc != nop::READ && !segs.is_empty() {
                        for sg in &segs {
                            if !sg.bucket {
                                data.extend_from_slice(&self.shadow.vec(sg.addr, sg.len));
                            }
                        }
                    }
                }
                if let Some(c) = self.out.get_mut(&key).and_then(|d| d.back_mut()) {
                    c.slba = slba;
                    c.nlb = nlb;
                    c.data = data;
                    c.segs = segs;
                    c.in_range = in_range;
                }
            }
            nop::DATASET_MGMT => {
                let nr = (s.cdw10 & 0xff) as usize + 1;
                let segs = self.check_dptr(key, &s, nr * 16, false);
                let mut data = Vec::new();
                for sg in &segs {
                    data.extend_from_slice(&self.shadow.vec(sg.addr, sg.len));
                }
                if data.len() >= nr * 16 && self.ns_known {
                    for i in 0..nr {
                        let llb = u32::from_le_bytes(data[16 * i + 4..16 * i + 8].try_into().unwrap()) as u64;
                        let slba = u64::from_le_bytes(data[16 * i + 8..16 * i + 16].try_into().unwrap());
                        if slba.saturating_add(llb) as i64 > lim("nsze_dsm", self.nsze as i64) {
                            self.drv(Some(key), Rule::DsmRange, &[Status::LBA_RANGE], format!("range {slba} + {llb} beyond NSZE {}", self.nsze));
                        }
                    }
                }
                if let Some(c) = self.out.get_mut(&key).and_then(|d| d.back_mut()) {
                    c.data = data;
                }
            }
            _ => {}
        }
    }

    fn oncs_bit(&self, b: u32) -> bool {
        !self.ctrl.known || self.ctrl.oncs >> b & 1 != 0
    }

    // ---------------------------------------------------------------------------------------------------------------------------
    // completions
    // ---------------------------------------------------------------------------------------------------------------------------

    fn cqe(&mut self, cqid: u16, slot: u16, raw: &[u8]) {
        let e = Cqe::from_bytes(raw);
        let arr: [u8; 16] = raw.try_into().unwrap();
        let (valid, prev) = {
            let q = self.cqs.get_mut(&cqid).unwrap();
            let prev = q.prev.insert(slot, arr);
            (slot == q.seen && e.phase == q.phase, prev)
        };
        if let Some(p) = prev {
            let pe = Cqe::from_bytes(&p);
            if p != arr && pe.phase == e.phase {
                self.v(Rule::CqePhase, format!("completion queue {cqid} slot {slot} rewritten with the same Phase Tag"));
                return;
            }
        }
        if !valid {
            return;
        }
        self.events += 1;
        {
            let q = self.cqs.get_mut(&cqid).unwrap();
            q.seen += 1;
            if q.seen == q.size {
                q.seen = 0;
                q.phase = !q.phase;
            }
            if q.ien {
                let iv = q.iv;
                if self.msix_table && self.mx.get(&iv).is_none_or(|e| e.masked) && !self.mx_irq.contains(&iv) {
                    self.mx_held.insert(iv);
                }
                // the first completion of a burst on a vector is covered by an interrupt that already arrived, or one is owed
                if self.burst.insert(iv) {
                    if self.credit.get(&iv).copied().unwrap_or(0) > 0 {
                        self.credit.insert(iv, 0);
                    } else if !(self.msix_table && self.mx.get(&iv).is_none_or(|e| e.masked)) {
                        // (a masked MSI-X vector sends no message: nothing is owed until it is unmasked, NVME-I8)
                        self.cq_seen_at.entry(iv).or_insert(self.now);
                    }
                }
            }
        }
        if e.dw1 != 0 {
            self.v(Rule::CqeReserved, format!("completion DW1 {:#x}", e.dw1));
        }
        if !e.status().is_defined() || e.status().sct > 2 {
            self.v(Rule::StatusDefined, format!("status type {} code {:#x}", e.status().sct, e.status().sc));
        }
        let mut e = e;
        let sq_cq = self.sqs.get(&e.sqid).map(|q| q.cqid);
        if sq_cq != Some(cqid) {
            self.v(Rule::CqeSqId, format!("completion on queue {cqid} names submission queue {}", e.sqid));
            // carry on with the submission queue of this completion queue that has the command outstanding
            let cand: Vec<u16> = self.sqs.iter().filter(|(id, q)| q.cqid == cqid && self.out.get(&(**id, e.cid)).is_some_and(|d| !d.is_empty())).map(|(id, _)| *id).collect();
            match cand.as_slice() {
                [one] => e.sqid = *one,
                _ => return,
            }
        }
        let key = (e.sqid, e.cid);
        let Some(cmd) = self.out.get_mut(&key).and_then(|d| d.pop_front()) else {
            self.v(Rule::CqeCid, format!("completion of command {:#x} on submission queue {}: not outstanding", e.cid, e.sqid));
            return;
        };
        {
            let q = self.sqs.get_mut(&e.sqid).unwrap();
            if q.broken {
                q.head = e.sqhd % q.size;
            } else if e.sqhd as i64 >= lim("sqhd_max", q.size as i64) || (e.sqhd + q.size - q.head) % q.size > (q.tail + q.size - q.head) % q.size {
                let (h, t, sz) = (q.head, q.tail, q.size);
                q.head = t;
                self.v(Rule::CqeSqHead, format!("SQHD {} on queue {} (head {h}, tail {t}, {sz} entries)", e.sqhd, e.sqid));
            } else {
                q.head = e.sqhd;
            }
        }
        if !e.status().is_defined() || e.status().sct > 2 {
            // an undefined status says nothing about the command
            return;
        }
        self.complete(e, cmd);
    }

    fn complete(&mut self, e: Cqe, cmd: Cmd) {
        let st = e.status();
        let s = cmd.sqe;
        let key = (e.sqid, e.cid);
        let _ = key;
        // statuses of deliberately invalid commands
        let mut checked = false;
        if !cmd.allowed.is_empty() {
            self.expectations_checked += 1;
            checked = true;
            if !cmd.allowed.contains(&st) {
                self.v(Rule::StatusForInvalid, format!("command {:#x} (opcode {:#x}) completed with status {:?}, the specification names {:?}", e.cid, s.opc, st, cmd.allowed));
            }
        }
        if e.sqid == 0 {
            self.complete_admin(e, &cmd, checked);
        } else {
            self.complete_io(e, &cmd, checked);
        }
    }

    fn complete_admin(&mut self, e: Cqe, cmd: &Cmd, checked: bool) {
        let st = e.status();
        let s = cmd.sqe;
        let ok = st == Status::SUCCESS;
        self.ident_admin(&s, st, cmd.invalid || checked);
        match s.opc {
            aop::ASYNC_EVENT => {
                self.aers = self.aers.saturating_sub(1);
                if ok && (e.dw0 & 7) == 5 {
                    self.v(Rule::AerEventType, format!("Asynchronous Event Type {} in dword 0 {:#x}", e.dw0 & 7, e.dw0));
                }
                if ok {
                    self.ident_event(e.dw0);
                }
                if st == Status::AER_LIMIT {
                    self.aers = self.aers.saturating_sub(0);
                }
                return;
            }
            aop::IDENTIFY if ok => {
                self.pending.push((s.prp1, Pending::Identify { cns: s.cdw10 as u8, cntid: (s.cdw10 >> 16) as u16 }));
            }
            aop::GET_LOG_PAGE if ok && matches!(s.cdw10 as u8, lid::SUPPORTED | lid::CMD_EFFECTS | lid::FEAT_EFFECTS) && s.cdw10 >> 16 >= 1023 && s.cdw12 == 0 => {
                self.pending.push((s.prp1, Pending::Lists { lid: s.cdw10 as u8 }));
                self.ident_log_served(s.cdw10 as u8);
            }
            aop::GET_LOG_PAGE if ok && s.cdw10 as u8 == lid::FW_SLOT && s.cdw10 >> 16 >= 127 && s.cdw12 == 0 => {
                self.pending.push((s.prp1, Pending::FwSlot));
            }
            aop::GET_LOG_PAGE if ok && s.cdw10 as u8 == lid::SMART => {
                self.pending.push((s.prp1, Pending::Smart { hrc: self.reads_ok, hwc: self.writes_ok }));
            }
            aop::SET_FEATURES | aop::GET_FEATURES if ok && s.cdw10 as u8 == fid::NUM_QUEUES => {
                self.nq_alloc = Some((e.dw0 as u16, (e.dw0 >> 16) as u16));
            }
            aop::CREATE_IOCQ | aop::CREATE_IOSQ => {
                let is_cq = s.opc == aop::CREATE_IOCQ;
                let qid = s.cdw10 as u16;
                if ok {
                    self.io_created = true;
                    let size = (s.cdw10 >> 16) + 1;
                    let pages = if s.cdw11 & 1 == 0 { self.list_pages(s.prp1, (size as u64 * if is_cq { 16 } else { 64 }).div_ceil(self.page())) } else { Vec::new() };
                    if is_cq {
                        self.cqs.insert(qid, CqS { base: pages.first().copied().unwrap_or(s.prp1), pages, size: size as u16, ien: s.cdw11 >> 1 & 1 != 0, iv: (s.cdw11 >> 16) as u16, seen: 0, phase: true, head: 0, prev: HashMap::new() });
                    } else {
                        self.sqs.insert(qid, SqS { base: pages.first().copied().unwrap_or(s.prp1), pages, size: size as u16, cqid: (s.cdw11 >> 16) as u16, tail: 0, head: 0, broken: false });
                    }
                } else if !cmd.invalid && !checked {
                    // a command the checker found valid: within the allocated queues it must succeed
                    self.v(Rule::QueueAlloc, format!("Create I/O queue {qid} within the {:?} allocated completed with {:?}", self.nq_alloc, st));
                }
            }
            aop::DELETE_IOCQ if ok => {
                self.cqs.remove(&(s.cdw10 as u16));
            }
            aop::DELETE_IOSQ if ok => {
                self.sqs.remove(&(s.cdw10 as u16));
            }
            aop::FORMAT_NVM if ok => {
                self.nsdata.clear();
                self.ns_known = false;
            }
            _ => {}
        }
        if !ok && !cmd.invalid && !checked && !matches!(s.opc, aop::CREATE_IOCQ | aop::CREATE_IOSQ) && !Checker::ident_admin_rejection(&s, st) {
            self.v(Rule::StatusForInvalid, format!("valid command {:#x} (opcode {:#x}) completed with {:?}", e.cid, s.opc, st));
        }
    }

    fn complete_io(&mut self, e: Cqe, cmd: &Cmd, checked: bool) {
        let st = e.status();
        let s = cmd.sqe;
        let ok = st == Status::SUCCESS;
        let lbs = 1u64 << self.lbads;
        match s.opc {
            nop::FLUSH => {
                self.ident_flush(&s, st, cmd.invalid || checked);
                if s.nsid == 0xffff_ffff && st == Status::INVALID_NS_OR_FORMAT && !cmd.invalid && !checked {
                    // a controller that does not support Flush with NSID FFFFFFFFh may reject it (VWC.FB = 10b, NVME-V43)
                    return;
                }
            }
            nop::READ => {
                if ok {
                    self.reads_ok += 1;
                    if !cmd.invalid {
                        let mut exp = Vec::new();
                        for i in 0..cmd.nlb {
                            exp.extend_from_slice(&self.nsdata.get(&(cmd.slba + i)).cloned().unwrap_or_else(|| vec![0; lbs as usize]));
                        }
                        if let Some(first) = cmd.segs.iter().find(|s| !s.bucket) {
                            let _ = first;
                            self.pending.push((0, Pending::ReadData { exp, segs: cmd.segs.clone(), done: 0 }));
                            if self.pending.len() > 64 {
                                self.pending.remove(0);
                            }
                        }
                    }
                }
            }
            nop::WRITE => {
                if ok {
                    self.writes_ok += 1;
                    for i in 0..cmd.nlb {
                        let o = (i * lbs) as usize;
                        if cmd.data.len() >= o + lbs as usize {
                            self.nsdata.insert(cmd.slba + i, cmd.data[o..o + lbs as usize].to_vec());
                        }
                    }
                }
            }
            nop::COMPARE => {
                if !cmd.invalid && !cmd.data.is_empty() {
                    let mut eq = true;
                    for i in 0..cmd.nlb {
                        let o = (i * lbs) as usize;
                        let have = self.nsdata.get(&(cmd.slba + i)).cloned().unwrap_or_else(|| vec![0; lbs as usize]);
                        eq &= cmd.data.len() >= o + lbs as usize && cmd.data[o..o + lbs as usize] == have[..];
                    }
                    let want = if eq { Status::SUCCESS } else { Status::COMPARE_FAILURE };
                    if st != want {
                        self.v(Rule::CompareResult, format!("Compare of {} blocks at {} completed with {:?}, expected {:?}", cmd.nlb, cmd.slba, st, want));
                    }
                    if ok {
                        self.reads_ok += 1;
                    }
                    return;
                }
            }
            nop::WRITE_ZEROES => {
                if ok {
                    for i in 0..cmd.nlb {
                        self.nsdata.remove(&(cmd.slba + i));
                    }
                }
            }
            nop::DATASET_MGMT => {
                if ok && cmd.sqe.cdw11 >> 2 & 1 != 0 {
                    let nr = (cmd.sqe.cdw10 & 0xff) as usize + 1;
                    for i in 0..nr.min(cmd.data.len() / 16) {
                        let llb = u32::from_le_bytes(cmd.data[16 * i + 4..16 * i + 8].try_into().unwrap()) as u64;
                        let slba = u64::from_le_bytes(cmd.data[16 * i + 8..16 * i + 16].try_into().unwrap());
                        let keys: Vec<u64> = self.nsdata.range(slba..slba.saturating_add(llb)).map(|(&k, _)| k).collect();
                        for k in keys {
                            self.nsdata.remove(&k);
                        }
                    }
                }
            }
            _ => {}
        }
        if !ok && !cmd.invalid && !checked {
            if st == Status::LBA_RANGE {
                self.v(Rule::RangeAccept, format!("command inside the namespace (SLBA {} + {} blocks of {}) rejected with LBA Out of Range", cmd.slba, cmd.nlb, self.nsze));
            } else {
                self.v(Rule::StatusForInvalid, format!("valid command {:#x} (opcode {:#x}) completed with {:?}", e.cid, s.opc, st));
            }
        }
    }

    // ---------------------------------------------------------------------------------------------------------------------------
    // interrupts
    // ---------------------------------------------------------------------------------------------------------------------------

    fn cmb_win(&self, o: u64) -> bool {
        o >= CMB_OFST && o < CMB_OFST + (self.cmbsz >> 12) as u64 * 4096
    }

    fn pmr_win(&self, o: u64) -> bool {
        let base = bar2_base(self.pmr_bytes);
        o >= base && o < base + self.pmr_bytes
    }

    /// NVME-V47: PMRCAP (Figure 58) as read.
    fn check_pmrcap(&mut self, v: u32) {
        let mut bad: Vec<String> = Vec::new();
        for (lo, hi) in [(25, 31), (14, 15), (0, 2)] {
            if v >> lo & ((1 << (hi - lo + 1)) - 1) != 0 {
                bad.push(format!("reserved bits {hi}:{lo} are not 0"));
            }
        }
        let tu = i64::from(v >> 8 & 3);
        if tu > lim("pmrtu_max", 1) {
            bad.push(format!("PMRTU {tu} is reserved"));
        }
        let bir = i64::from(v >> 5 & 7);
        if bir < lim("pmr_bir_min", 2) || bir > lim("pmr_bir_max", 5) {
            bad.push(format!("BIR {bir} is not 010b .. 101b"));
        } else if bir != i64::from(self.pmr_bar) {
            bad.push(format!("BIR {bir} is not the BAR {} the host used", self.pmr_bar));
        }
        let wbm = v >> 10 & 0xf;
        if wbm == 0 {
            bad.push("PMRWBM is 0 (at least one write barrier mechanism is required)".into());
        } else if wbm & 0xc != 0 {
            bad.push(format!("PMRWBM {wbm:#x} sets reserved bits 3:2"));
        }
        if v >> 24 & 1 == 0 && v & 0x18 != 0 {
            bad.push("RDS / WDS are set while CMSS is clear".into());
        }
        for b in bad {
            self.v(Rule::PmrCapabilitiesDefined, format!("PMRCAP {v:#x}: {b}"));
        }
    }

    /// NVME-V48: PMREBS (Figure 61) as read.
    fn check_pmrebs(&mut self, v: u32) {
        if v >> 5 & 7 != 0 {
            self.v(Rule::PmrElasticityDefined, format!("PMREBS {v:#x}: reserved bits 7:5 are not 0"));
        }
        if i64::from(v & 0xf) > lim("pmrszu_max", 3) {
            self.v(Rule::PmrElasticityDefined, format!("PMREBS {v:#x}: PMRSZU {} is reserved", v & 0xf));
        }
    }

    fn pmr_ready(&self) -> bool {
        self.pmr_en && self.pmr_nrdy == Some(false)
    }

    fn pmr_access(&mut self, o: u64) {
        if !self.pmr_ready() {
            self.v(Rule::PmrAccessReady, format!("PMR offset {:#x} accessed while PMRCTL.EN is {} and NRDY {:?}", o - bar2_base(self.pmr_bytes), u8::from(self.pmr_en), self.pmr_nrdy));
        }
    }

    /// The CMB controller address range (CBA, size) the host enabled, if any (CRE and CMSE set).
    fn cmb_range(&self) -> Option<(u64, u64)> {
        (self.cmbmsc & 3 == 3 && self.cmbsz != 0).then(|| (self.cmbmsc & !0xfff, (self.cmbsz >> 12) as u64 * 4096))
    }

    /// Would the controller call the CMB base address invalid (range past 2^64 - 1 or overlapping the enabled PMR range)?
    fn cmb_base_invalid(&self) -> bool {
        let (cba, size) = (self.cmbmsc & !0xfff, (self.cmbsz >> 12) as u64 * 4096);
        if cba.checked_add(size).is_none() {
            return true;
        }
        let p = self.pmrmsc & !0xfff;
        self.pmrmsc & 2 != 0 && self.pmr_bytes != 0 && cba < p.saturating_add(self.pmr_bytes) && p < cba + size
    }

    fn mx_write(&mut self, o: u64, v: u32) {
        let (e, d) = (((o - MSIX_TABLE) / 16) as u16, ((o - MSIX_TABLE) % 16) / 4);
        let ent = self.mx.entry(e).or_insert(MxE { lo: 0, hi: 0, masked: true });
        match d {
            0 => ent.lo = v,
            1 => ent.hi = v,
            3 => {
                let (was, now) = (ent.masked, v & 1 != 0);
                ent.masked = now;
                if was && !now && self.mx_held.remove(&e) {
                    self.mx_unmask_at.insert(e, self.now);
                }
                if now && !was {
                    self.mx_irq.remove(&e);
                    self.mx_reported.remove(&e);
                }
            }
            _ => {}
        }
    }

    pub fn set_negative(&mut self, on: bool) {
        self.neg = on;
    }

    /// An interrupt on `vector` reached the host.
    pub fn irq(&mut self, vector: u16) {
        self.irqs += 1;
        if self.msix_table {
            if self.mx.get(&vector).is_none_or(|e| e.masked) {
                self.v(Rule::MsixMasked, format!("MSI-X message on vector {vector} whose mask bit is set"));
            }
            self.mx_irq.insert(vector);
            self.mx_unmask_at.remove(&vector);
            // the message the host expected to be held (it saw the completion) arrived: nothing is held for this vector any more
            self.mx_held.remove(&vector);
        }
        let using: Vec<bool> = self.cqs.values().filter(|q| q.iv == vector).map(|q| q.ien).collect();
        if using.is_empty() {
            self.v(Rule::IrqUnusedVector, format!("interrupt on vector {vector}: no completion queue uses it"));
        } else if !using.iter().any(|&i| i) {
            self.v(Rule::IrqDisabledQueue, format!("interrupt on vector {vector}: only completion queues with interrupts disabled use it"));
        }
        if !self.msix && vector < 32 && self.intms >> vector & 1 != 0 {
            self.v(Rule::IrqMasked, format!("interrupt on vector {vector} masked by INTMS {:#x}", self.intms));
        }
        if self.cq_seen_at.remove(&vector).is_none() {
            *self.credit.entry(vector).or_insert(0) += 1;
        }
    }

    /// The host is about to wait: interrupts that arrived so far belong to completions it has handled, and a new reap burst starts.
    pub fn wait_start(&mut self) {
        self.credit.clear();
        self.burst.clear();
    }

    /// Time passes: an interrupt owed to a completion the host has seen posted must arrive within the aggregation time.
    pub fn tick(&mut self) {
        let win = lim("msix_unmask", 2048);
        let owed: Vec<u16> = self.mx_unmask_at.iter().filter(|(_, t)| self.now as i64 - **t as i64 > win).map(|(v, _)| *v).collect();
        for x in owed {
            self.mx_unmask_at.remove(&x);
            self.v(Rule::MsixUnmask, format!("no MSI-X message on vector {x} within {win} clocks of unmasking it"));
        }
        let thr_time = (self.coal >> 8 & 0xff) as i64;
        let limit = thr_time * AGG_UNIT_CLKS as i64 + lim("agg_slack", 96);
        let now = self.now as i64;
        let late: Vec<u16> = self.cq_seen_at.iter().filter(|(_, t)| now - **t as i64 > limit).map(|(v, _)| *v).collect();
        for v in late {
            self.cq_seen_at.remove(&v);
            self.v(Rule::IrqAggTime, format!("no interrupt on vector {v} within {limit} clocks of a posted completion"));
        }
    }
}

/// A [`HostIf`] that reports everything the driver does and sees to a shared [`Checker`].
pub struct Traced<H: HostIf> {
    pub h: H,
    pub chk: Rc<RefCell<Checker>>,
    /// Picoseconds per `wait` clock for the violation timestamps (defined here).
    pub ps_per_clock: u64,
    now: u64,
}

impl<H: HostIf> Traced<H> {
    pub fn new(h: H, chk: Rc<RefCell<Checker>>) -> Traced<H> {
        Traced { h, chk, ps_per_clock: 4000, now: 0 }
    }
    /// Hand the interrupts that arrived so far to the checker (before the next thing the driver does, so their order is right).
    fn deliver(&mut self) {
        let v = self.h.take_irqs();
        if !v.is_empty() {
            let mut c = self.chk.borrow_mut();
            c.set_time(self.now);
            for i in v {
                c.irq(i);
            }
        }
    }
    fn irqs(&mut self) {
        self.deliver();
        self.chk.borrow_mut().tick();
    }
}

impl<H: HostIf> HostIf for Traced<H> {
    async fn r32(&mut self, off: u64) -> Result<u32, String> {
        self.deliver();
        let v = self.h.r32(off).await?;
        let mut c = self.chk.borrow_mut();
        c.ps_per_clock = self.ps_per_clock;
        c.set_time(self.now);
        c.rd(off, v);
        Ok(v)
    }
    async fn w32(&mut self, off: u64, v: u32) -> Result<(), String> {
        self.deliver();
        {
            let mut c = self.chk.borrow_mut();
            c.ps_per_clock = self.ps_per_clock;
            c.set_time(self.now);
            c.wr(off, v);
        }
        self.h.w32(off, v).await
    }
    async fn sync_in(&mut self, addr: u64, len: usize) {
        self.h.sync_in(addr, len).await
    }
    fn cmb_window(&mut self, cba: u64, bar_off: u64, size: u64) {
        self.h.cmb_window(cba, bar_off, size)
    }
    fn mread(&mut self, addr: u64, len: usize) -> Vec<u8> {
        self.deliver();
        let d = self.h.mread(addr, len);
        let mut c = self.chk.borrow_mut();
        c.set_time(self.now);
        c.mem_rd(addr, &d);
        d
    }
    fn mwrite(&mut self, addr: u64, data: &[u8]) {
        self.chk.borrow_mut().mem_wr(addr, data);
        self.h.mwrite(addr, data)
    }
    async fn wait(&mut self, n: u64) {
        self.chk.borrow_mut().wait_start();
        self.now += n;
        self.h.wait(n).await;
        self.chk.borrow_mut().set_time(self.now);
        self.irqs();
    }
    async fn wait_irq(&mut self, n: u64) -> bool {
        self.chk.borrow_mut().wait_start();
        let r = self.h.wait_irq(n).await;
        self.now += n;
        self.chk.borrow_mut().set_time(self.now);
        self.irqs();
        r
    }
    fn take_irqs(&mut self) -> Vec<u16> {
        Vec::new()
    }
    fn negative(&mut self, on: bool) {
        self.chk.borrow_mut().set_negative(on);
        self.h.negative(on)
    }
    async fn hook(&mut self, code: u64, v: u32) -> Result<(), String> {
        self.h.hook(code, v).await
    }
}
