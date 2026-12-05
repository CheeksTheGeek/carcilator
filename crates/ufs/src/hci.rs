// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UFS Host Controller (JESD223): register file (legacy single doorbell mode), UTP transfer request list, UTP task management request
//! list, UIC command interface and the UTP engine that turns descriptors into UPIUs and back. Written from JESD223G (UFSHCI 5.0), whose
//! Annex A names the revisions (JESD223C = 2.1, 223D = 3.0, 223E = 4.0): multi-circular queue mode (added in 4.0) is not modelled, see
//! `docs/ref/ufs/README.md`. All delays are "defined here" (see [`HciLat`]).

use crate::mcq::{self, Mcq, MAXQ};
use crate::mem::Mem;
use crate::upiu::{self, tc, Upiu};
use periph::Ps;

// ---- register offsets (Table 5.1)
pub mod reg {
    pub const CAP: u32 = 0x00;
    pub const MCQCAP: u32 = 0x04;
    pub const VER: u32 = 0x08;
    pub const EXT_CAP: u32 = 0x0c;
    pub const HCPID: u32 = 0x10;
    pub const HCMID: u32 = 0x14;
    pub const AHIT: u32 = 0x18;
    pub const IS: u32 = 0x20;
    pub const IE: u32 = 0x24;
    pub const HCSEXT: u32 = 0x2c;
    pub const HCS: u32 = 0x30;
    pub const HCE: u32 = 0x34;
    pub const UECPA: u32 = 0x38;
    pub const UECDL: u32 = 0x3c;
    pub const UECN: u32 = 0x40;
    pub const UECT: u32 = 0x44;
    pub const UECDME: u32 = 0x48;
    pub const UTRIACR: u32 = 0x4c;
    pub const UTRLBA: u32 = 0x50;
    pub const UTRLBAU: u32 = 0x54;
    pub const UTRLDBR: u32 = 0x58;
    pub const UTRLCLR: u32 = 0x5c;
    pub const UTRLRSR: u32 = 0x60;
    pub const UTRLCNR: u32 = 0x64;
    pub const UTMRLBA: u32 = 0x70;
    pub const UTMRLBAU: u32 = 0x74;
    pub const UTMRLDBR: u32 = 0x78;
    pub const UTMRLCLR: u32 = 0x7c;
    pub const UTMRLRSR: u32 = 0x80;
    pub const UICCMD: u32 = 0x90;
    pub const UCMDARG1: u32 = 0x94;
    pub const UCMDARG2: u32 = 0x98;
    pub const UCMDARG3: u32 = 0x9c;
    pub const CONFIG: u32 = 0x300;
    /// Registers a legacy mode host may touch (the defined, non reserved offsets).
    pub const ALL: [u32; 33] = [
        CAP, MCQCAP, VER, EXT_CAP, HCPID, HCMID, AHIT, IS, IE, HCSEXT, HCS, HCE, UECPA, UECDL, UECN, UECT, UECDME, UTRIACR, UTRLBA, UTRLBAU, UTRLDBR, UTRLCLR, UTRLRSR,
        UTRLCNR, UTMRLBA, UTMRLBAU, UTMRLDBR, UTMRLCLR, UTMRLRSR, UICCMD, UCMDARG1, UCMDARG2, UCMDARG3,
    ];
}

/// IS / IE bits (5.3.1, 5.3.2).
pub mod isb {
    pub const UTRCS: u32 = 1 << 0;
    pub const UDEPRI: u32 = 1 << 1;
    pub const UE: u32 = 1 << 2;
    pub const UTMS: u32 = 1 << 3;
    pub const UPMS: u32 = 1 << 4;
    pub const UHXS: u32 = 1 << 5;
    pub const UHES: u32 = 1 << 6;
    pub const ULLS: u32 = 1 << 7;
    pub const ULSS: u32 = 1 << 8;
    pub const UTMRCS: u32 = 1 << 9;
    pub const UCCS: u32 = 1 << 10;
    pub const DFES: u32 = 1 << 11;
    pub const UTPES: u32 = 1 << 12;
    pub const HCFES: u32 = 1 << 16;
    pub const SBFES: u32 = 1 << 17;
}

/// HCS bits (5.3.4).
pub mod hcsb {
    pub const DP: u32 = 1 << 0;
    pub const UTRLRDY: u32 = 1 << 1;
    pub const UTMRLRDY: u32 = 1 << 2;
    pub const UCRDY: u32 = 1 << 3;
}

/// UIC command opcodes (5.6.1).
pub mod uic {
    pub const DME_GET: u8 = 0x01;
    pub const DME_SET: u8 = 0x02;
    pub const DME_PEER_GET: u8 = 0x03;
    pub const DME_PEER_SET: u8 = 0x04;
    pub const DME_ENABLE: u8 = 0x12;
    pub const DME_RESET: u8 = 0x14;
    pub const DME_ENDPOINTRESET: u8 = 0x15;
    pub const DME_LINKSTARTUP: u8 = 0x16;
    pub const DME_HIBERNATE_ENTER: u8 = 0x17;
    pub const DME_HIBERNATE_EXIT: u8 = 0x18;
    pub const MANDATORY: [u8; 9] = [0x01, 0x02, 0x03, 0x04, 0x12, 0x14, 0x15, 0x16, 0x17];
}

/// Overall Command Status of a UTRD (Table in 6.1.1) and of a UTMRD (6.3.1).
pub mod ocs {
    pub const SUCCESS: u8 = 0x00;
    pub const INVALID_COMMAND_TABLE: u8 = 0x01;
    pub const INVALID_PRDT: u8 = 0x02;
    pub const MISMATCH_DATA_BUFFER: u8 = 0x03;
    pub const MISMATCH_RESPONSE_SIZE: u8 = 0x04;
    pub const COMM_FAILURE: u8 = 0x05;
    pub const ABORTED: u8 = 0x06;
    pub const INVALID: u8 = 0x0f;
}

/// Auto-hibernate (5.2.7, AHIT): the exit time of the controller (defined here) and the timer scales of AHIT.TS (000b - 101b).
pub const AH8_EXIT_PS: Ps = 10_000_000;
pub const AH8_SCALE_PS: [Ps; 6] = [1_000_000, 10_000_000, 100_000_000, 1_000_000_000, 10_000_000_000, 100_000_000_000];

pub const NUTRS: u32 = 32;
pub const NUTMRS: u32 = 8;
pub const UTRD_BYTES: u64 = 32;
pub const UTMRD_BYTES: u64 = 80;

#[derive(Clone, Copy, Debug)]
pub struct HciLat {
    /// the time the controller needs to bring the link out of an auto-hibernate state (defined here)
    pub ah8_exit: Ps,
    /// extra time between the idle timer running out and the link entering Hibernate (defined here: 0)
    pub ah8_delay: Ps,
    pub mmio: Ps,
    pub hce: Ps,
    pub uic: Ps,
    pub link_startup: Ps,
    pub fetch: Ps,
}

impl Default for HciLat {
    fn default() -> HciLat {
        HciLat { ah8_exit: AH8_EXIT_PS, ah8_delay: 0, mmio: 100_000, hce: 2_000_000, uic: 5_000_000, link_startup: 100_000_000, fetch: 500_000 }
    }
}

/// Defects of the host controller. Each one breaks exactly one rule of the catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HciFault {
    #[default]
    None,
    /// X1: HCE reads 1 only 1 ms + 1 ps after it was written
    HceSlow,
    /// X2: a valid request completes with OCS ABORTED
    OcsWrong,
    /// X3: UTRLCNR not set at completion
    NoCnr,
    /// X4: the aggregation timer fires 1 ps late
    IaTimerLate,
    /// X5: IS.UTRCS one response before IACTH
    IaCountEarly,
    /// X6: UTRD.I ignored
    InterruptCmdNoIs,
    /// X7: requests of one doorbell write sent in reverse slot order
    DispatchReverse,
    /// X8: the stored Response UPIU lacks its last byte
    ResponseNotStored,
    /// X9: DATA IN stored 4 bytes off
    DataInMisplaced,
    /// X10: a DATA OUT payload bit flipped
    DataOutCorrupt,
    /// X11: no IS.UCCS at a UIC command completion
    UicNoUccs,
    /// X12: QUERY RESPONSE completions counted for aggregation
    CountQuery,
    /// X13: the TM response not stored in the descriptor
    TmNoStore,
    /// W1: a second DATA OUT UPIU for one READY TO TRANSFER UPIU
    DataOutExtra,
    /// W2: Data Transfer Count of a DATA OUT UPIU 4 bytes above its Data Segment Length
    DataOutCount,
    /// X14: auto-hibernate starts 1 ps before the idle timer ran out
    Ah8Early,
    /// X15: the idle timer runs out and the link stays up
    Ah8Never,
    /// X16: a request in auto-hibernate does not bring the link up
    Ah8NoExit,
    /// X17: the Task Tag of a completion queue entry is one too high
    McqCqField,
    /// X21: CQISy.TEPS is not set when an entry is pushed
    McqNoTeps,
    /// X18: the completion queue tail does not wrap at the end of the queue (derails the host: see `DERAILING`)
    McqCqNoWrap,
    /// X18: the submission queue head register runs one entry ahead of the fetches
    McqHeadSkip,
    /// X19: strict priority arbitration serves the queues round robin
    McqStrictIgnored,
    /// X19: round robin arbitration always serves the lowest queue first
    McqRrStuck,
    /// X20: MaxActiveCommand is ignored
    McqMacIgnored,
}

impl HciFault {
    /// Defects that derail the host session (the completion queue tail register does not wrap, so software reads a stale entry): they are checked
    /// for the rule they break (`tests/boundaries.rs`) but are not part of the exact one rule per defect table.
    pub const DERAILING: &'static [HciFault] = &[HciFault::McqCqNoWrap];
    pub const ALL: &'static [HciFault] = &[
        HciFault::HceSlow,
        HciFault::OcsWrong,
        HciFault::NoCnr,
        HciFault::IaTimerLate,
        HciFault::IaCountEarly,
        HciFault::InterruptCmdNoIs,
        HciFault::DispatchReverse,
        HciFault::ResponseNotStored,
        HciFault::DataInMisplaced,
        HciFault::DataOutCorrupt,
        HciFault::UicNoUccs,
        HciFault::CountQuery,
        HciFault::TmNoStore,
        HciFault::DataOutExtra,
        HciFault::DataOutCount,
        HciFault::Ah8Early,
        HciFault::Ah8Never,
        HciFault::Ah8NoExit,
        HciFault::McqCqField,
        HciFault::McqNoTeps,
        HciFault::McqHeadSkip,
        HciFault::McqStrictIgnored,
        HciFault::McqRrStuck,
        HciFault::McqMacIgnored,
    ];
}

#[derive(Clone, Debug)]
struct Active {
    slot: u32,
    tm: bool,
    tag: u8,
    lun: u8,
    code: u8,
    prdt: Vec<(u64, u32)>,
    edtl: u32,
    ucd: u64,
    ruo: u32,
    rul: u32,
    rx_bytes: u32,
    ocs: u8,
    /// MCQ: the submission queue and the address of the SQ entry the command came from
    mcq: Option<(u8, u64)>,
    /// Initiator ID (EXT_IID, IID) of the command UPIU
    iid: u8,
}

pub struct Hci {
    pub fault: HciFault,
    pub lat: HciLat,
    pub ver: u32,
    pub nortt: u8,
    pub regs: Vec<(u32, u32)>,
    cap: u32,
    pub hce: bool,
    pub hcs: u32,
    pub is: u32,
    pub ie: u32,
    pub utriacr: u32,
    ia_counter: u32,
    ia_thr: u32,
    ia_val: u32,
    ia_timer_at: Option<Ps>,
    pub utrlba: u64,
    pub utmrlba: u64,
    pub utrldbr: u32,
    pub utrlcnr: u32,
    pub utrlrsr: bool,
    pub utmrldbr: u32,
    pub utmrlrsr: bool,
    pub uiccmd: u32,
    pub ucmdarg: [u32; 3],
    pub uec: [u32; 5],
    dispatched: u32,
    tm_dispatched: u32,
    active: Vec<Active>,
    events: Vec<(Ps, u64, Ev)>,
    seq: u64,
    pub tx: Vec<(Ps, Vec<u8>)>,
    mib: std::collections::BTreeMap<u32, u32>,
    pub hibernated: bool,
    pub link_up: bool,
    /// auto-hibernate: AHIT, whether the link is in the auto-hibernate state, the times it entered and left it
    pub ahit: u32,
    pub ah8_in: bool,
    ah8_waking: bool,
    pub ah8_enters: Vec<Ps>,
    pub ah8_exits: Vec<Ps>,
    /// multi-circular queue mode (`mcq.rs`)
    pub mcq: Mcq,
    mcq_seq: u32,
    pub stats: HciStats,
    pub utpec: u32,
    /// test hooks of the controller (not defects): hold back DATA OUT generation, send one DATA OUT whose offset differs from its RTT
    pub hold_data_out: bool,
    pub mismatch_next: bool,
    held: Vec<(Ps, Vec<u8>)>,
    /// time of the last request completion (for tests)
    pub last_complete_at: Ps,
}

#[derive(Clone, Debug, Default)]
pub struct HciStats {
    pub commands_done: u64,
    pub tm_done: u64,
    pub uic_done: u64,
    pub ia_timer_fires: u64,
    pub ia_count_fires: u64,
    pub interrupt_cmds: u64,
}

#[derive(Clone, Copy, Debug)]
enum Ev {
    HceUp,
    HceDown,
    Dispatch(u32),
    DispatchTm(u32),
    UicDone,
    IaTimer,
    Ah8Enter,
    Ah8Up,
    McqFetch,
    McqPush,
}

impl Hci {
    pub fn new() -> Hci {
        let cap = (NUTMRS - 1) << 16 | (NUTRS - 1) | 1 << 24 | 1 << 23 | 1 << 30; // MCQS, 64AS, AUTOH8 (CAP bit 29 = 0: legacy single doorbell supported)
        Hci {
            fault: HciFault::None,
            lat: HciLat::default(),
            ver: 0x0400,
            nortt: 4,
            regs: Vec::new(),
            cap: cap | (4 << 8),
            hce: false,
            hcs: 0,
            is: 0,
            ie: 0,
            utriacr: 0,
            ia_counter: 0,
            ia_thr: 0,
            ia_val: 0,
            ia_timer_at: None,
            utrlba: 0,
            utmrlba: 0,
            utrldbr: 0,
            utrlcnr: 0,
            utrlrsr: false,
            utmrldbr: 0,
            utmrlrsr: false,
            uiccmd: 0,
            ucmdarg: [0; 3],
            uec: [0; 5],
            dispatched: 0,
            tm_dispatched: 0,
            active: Vec::new(),
            events: Vec::new(),
            seq: 0,
            tx: Vec::new(),
            mib: std::collections::BTreeMap::new(),
            hibernated: false,
            link_up: false,
            ahit: 0,
            ah8_in: false,
            ah8_waking: false,
            ah8_enters: Vec::new(),
            ah8_exits: Vec::new(),
            mcq: Mcq::default(),
            mcq_seq: 0,
            stats: HciStats::default(),
            utpec: 0,
            hold_data_out: false,
            mismatch_next: false,
            held: Vec::new(),
            last_complete_at: 0,
        }
    }

    pub(crate) fn ev_mcq_fetch(&mut self, t: Ps) {
        self.ev(t, Ev::McqFetch);
    }

    pub(crate) fn ev_mcq_push(&mut self, t: Ps) {
        self.ev(t, Ev::McqPush);
    }

    /// Send the command of the submission queue entry at `b` (the entry stays in host memory; its address names the command until it completes).
    pub(crate) fn dispatch_mcq(&mut self, t: Ps, b: u64, y: u8, mem: &mut Mem) {
        self.mcq_seq += 1;
        self.dispatch_at(t, 0x100 + self.mcq_seq, b, Some((y, b)), mem);
    }

    /// The completion queue entry of a command of a submission queue (4.4.5 steps 6, 7; 6.2.2.1): the descriptor fields as the SQ entry holds
    /// them, the OCS and the nexus of the command UPIU.
    fn mcq_complete(&mut self, t: Ps, a: &Active, sq: usize, eb: u64, mem: &mut Mem, ocs_v: u8) {
        self.mcq.active = self.mcq.active.saturating_sub(1);
        let tag = if self.fault == HciFault::McqCqField { a.tag.wrapping_add(1) } else { a.tag };
        let e = [
            (mem.r32(eb + 16) & !0x7f) | sq as u32,
            mem.r32(eb + 20),
            mem.r32(eb + 24),
            mem.r32(eb + 28),
            u32::from(ocs_v),
            u32::from(a.iid) << 16 | u32::from(a.lun) << 8 | u32::from(tag),
            0,
            0,
        ];
        let cq = self.mcq.sq[sq].cqid;
        self.mcq.wait.push((cq, e));
        self.mcq_push(t, mem);
        if self.mcq.sq.iter().any(|s| s.en && !s.stop && s.hp != s.tp) {
            self.mcq_kick(t);
        }
    }

    fn ev(&mut self, t: Ps, e: Ev) {
        self.seq += 1;
        self.events.push((t, self.seq, e));
    }

    /// Interrupt output: IS & IE (5.3.1: the interrupt is asserted while an enabled status bit is set).
    pub fn irq(&self) -> bool {
        (self.is | self.mcq_is()) & self.ie != 0
    }

    pub fn next_event(&self) -> Option<Ps> {
        self.events.iter().map(|e| e.0).min()
    }

    // ---------------------------------------------------------------------------------------------------------------- registers
    pub fn mmio_read(&mut self, t: Ps, off: u32) -> u32 {
        // 5.2.7: the idle timer is stopped by software accesses to the host controller registers
        self.ah8_arm(t);
        match off {
            reg::CAP => self.cap,
            reg::MCQCAP => (MAXQ as u32 - 1) | (mcq::QCFGPTR << 16) | 1 << 9 | 1 << 8,
            reg::VER => self.ver,
            reg::EXT_CAP => 0,
            reg::HCPID => 0x5546_0001,
            reg::HCMID => 0x0000_0c4c,
            reg::AHIT => self.ahit,
            reg::IS => self.is | self.mcq_is(),
            reg::IE => self.ie,
            reg::HCS => self.hcs | (self.utpec << 12),
            reg::HCE => u32::from(self.hce),
            reg::UECPA..=reg::UECDME => self.uec[((off - reg::UECPA) / 4) as usize],
            reg::UTRIACR => self.utriacr | (u32::from(self.ia_counter > 0) << 20),
            reg::UTRLBA => self.utrlba as u32,
            reg::UTRLBAU => (self.utrlba >> 32) as u32,
            reg::UTRLDBR => self.utrldbr,
            reg::UTRLRSR => u32::from(self.utrlrsr),
            reg::UTRLCNR => self.utrlcnr,
            reg::UTMRLBA => self.utmrlba as u32,
            reg::UTMRLBAU => (self.utmrlba >> 32) as u32,
            reg::UTMRLDBR => self.utmrldbr,
            reg::UTMRLRSR => u32::from(self.utmrlrsr),
            reg::UICCMD => self.uiccmd,
            reg::UCMDARG1 => self.ucmdarg[0],
            reg::UCMDARG2 => self.ucmdarg[1],
            reg::UCMDARG3 => self.ucmdarg[2],
            reg::CONFIG => u32::from(self.mcq.qt),
            _ => self.mcq_read(off).unwrap_or(0),
        }
    }

    pub fn mmio_write(&mut self, t: Ps, off: u32, v: u32) {
        let ready = self.hce;
        let tail = (0..MAXQ).any(|y| off == mcq::sqdao(y) + 4);
        let wake = ready && (matches!(off, reg::UTRLDBR | reg::UTMRLDBR) && v != 0 || off == reg::UICCMD || tail) && self.ah8_in;
        let extra = if wake { self.ah8_wake(t) } else { 0 };
        match off {
            reg::HCE => {
                let en = v & 1 != 0;
                if en && !self.hce {
                    let d = if self.fault == HciFault::HceSlow { 1_000_000_001 } else { self.lat.hce };
                    self.ev(t + d, Ev::HceUp);
                } else if !en && self.hce {
                    self.ev(t + self.lat.hce, Ev::HceDown);
                }
            }
            reg::AHIT if ready => self.ahit = v & 0x1fff,
            reg::IS if ready => self.is &= !v,
            reg::IE if ready => self.ie = v & 0x3b_1fff,
            reg::UTRIACR if ready => {
                if v & (1 << 24) != 0 {
                    self.ia_thr = (v >> 8) & 0x1f;
                    self.ia_val = v & 0xff;
                }
                self.utriacr = (v & 0x8000_0000) | (self.ia_thr << 8) | self.ia_val;
                if v & (1 << 16) != 0 {
                    self.ia_counter = 0;
                    self.ia_timer_at = None;
                    self.events.retain(|e| !matches!(e.2, Ev::IaTimer));
                }
            }
            reg::UTRLBA if ready => self.utrlba = (self.utrlba & !0xffff_ffff) | u64::from(v & !0x3ff),
            reg::UTRLBAU if ready => self.utrlba = (self.utrlba & 0xffff_ffff) | u64::from(v) << 32,
            reg::UTMRLBA if ready => self.utmrlba = (self.utmrlba & !0xffff_ffff) | u64::from(v & !0x3ff),
            reg::UTMRLBAU if ready => self.utmrlba = (self.utmrlba & 0xffff_ffff) | u64::from(v) << 32,
            reg::UTRLRSR if ready => {
                let run = v & 1 != 0;
                if run && !self.utrlrsr {
                    self.utrlcnr = 0;
                }
                if !run && self.utrlrsr {
                    // stop: the outstanding requests complete, the doorbell is cleared (5.4.3, 5.4.5)
                    self.utrldbr &= self.dispatched;
                }
                self.utrlrsr = run && self.hcs & hcsb::UTRLRDY != 0;
            }
            reg::UTMRLRSR if ready => self.utmrlrsr = v & 1 != 0 && self.hcs & hcsb::UTMRLRDY != 0,
            reg::CONFIG if ready => {
                // 5.9.1: no pending task when the queue type changes (a write with requests outstanding is ignored: defined here)
                if self.utrldbr == 0 && self.mcq.active == 0 {
                    self.mcq.qt = v & 1 != 0;
                }
            }
            reg::UTRLDBR if ready && self.utrlrsr && !self.mcq.qt => {
                let new = v & !self.utrldbr;
                self.utrldbr |= new;
                for s in 0..NUTRS {
                    if new >> s & 1 != 0 {
                        // the controller dispatches in slot order (5.4.3)
                        let k = if self.fault == HciFault::DispatchReverse { 32 - s } else { s + 1 };
                        self.ev(t + extra + self.lat.fetch * u64::from(k), Ev::Dispatch(s));
                    }
                }
            }
            reg::UTMRLDBR if ready && self.utmrlrsr => {
                let new = v & 0xff & !self.utmrldbr;
                self.utmrldbr |= new;
                for s in 0..NUTMRS {
                    if new >> s & 1 != 0 {
                        self.ev(t + extra + self.lat.fetch * u64::from(s + 1), Ev::DispatchTm(s));
                    }
                }
            }
            reg::UTRLCLR if ready => {
                // bits written 0 clear the slot (5.4.4)
                for s in 0..NUTRS {
                    if v >> s & 1 == 0 && self.utrldbr >> s & 1 != 0 {
                        self.utrldbr &= !(1 << s);
                        self.dispatched &= !(1 << s);
                        self.active.retain(|a| a.tm || a.slot != s);
                        self.events.retain(|e| !matches!(e.2, Ev::Dispatch(x) if x == s));
                    }
                }
            }
            reg::UTMRLCLR if ready => {
                for s in 0..NUTMRS {
                    if v >> s & 1 == 0 && self.utmrldbr >> s & 1 != 0 {
                        self.utmrldbr &= !(1 << s);
                        self.tm_dispatched &= !(1 << s);
                        self.active.retain(|a| !a.tm || a.slot != s);
                    }
                }
            }
            reg::UTRLCNR if ready => self.utrlcnr &= !v,
            reg::UICCMD if ready && self.hcs & hcsb::UCRDY != 0 => {
                self.uiccmd = v & 0xff;
                self.hcs &= !hcsb::UCRDY;
                let d = match (v & 0xff) as u8 {
                    uic::DME_LINKSTARTUP => self.lat.link_startup,
                    _ => self.lat.uic,
                };
                self.ev(t + extra + d, Ev::UicDone);
            }
            reg::UCMDARG1 if ready => self.ucmdarg[0] = v,
            reg::UCMDARG2 if ready => self.ucmdarg[1] = v,
            reg::UCMDARG3 if ready => self.ucmdarg[2] = v,
            _ if ready && self.mcq_write(t + extra, off, v) => {}
            _ => {}
        }
        self.ah8_arm(t);
    }

    // ---------------------------------------------------------------------------------------------------------------- auto-hibernate (5.2.7)
    /// The idle timer value in ps: AHIT.AH8ITV x the scale of AHIT.TS; None when disabled (AH8ITV 0, reserved scale).
    pub fn ah8_timer(&self) -> Option<Ps> {
        let (itv, ts) = (u64::from(self.ahit & 0x3ff), (self.ahit >> 10 & 7) as usize);
        (itv != 0 && ts < AH8_SCALE_PS.len()).then(|| itv * AH8_SCALE_PS[ts])
    }

    /// The conditions that start the idle timer: no task management request, no UIC command, no transfer request outstanding (legacy mode).
    pub fn ah8_idle(&self) -> bool {
        self.utmrldbr == 0 && self.utrldbr == 0 && self.hcs & hcsb::UCRDY != 0 && self.hce && self.mcq_idle()
    }

    /// (Re)start the idle timer at `t` when the idle conditions hold (any register access restarts it), cancel it otherwise.
    fn ah8_arm(&mut self, t: Ps) {
        self.events.retain(|e| !matches!(e.2, Ev::Ah8Enter));
        if self.ah8_in || self.hibernated || !self.link_up || !self.ah8_idle() || self.fault == HciFault::Ah8Never {
            return;
        }
        if let Some(d) = self.ah8_timer() {
            let at = if self.fault == HciFault::Ah8Early { t + d - 1 } else { t + d + self.lat.ah8_delay };
            self.ev(at, Ev::Ah8Enter);
        }
    }

    /// A request or a UIC command while in auto-hibernate: the link comes up first (the extra time is the controller's exit latency).
    fn ah8_wake(&mut self, t: Ps) -> Ps {
        if self.fault == HciFault::Ah8NoExit {
            return 1 << 60;
        }
        if self.ah8_waking {
            return self.lat.ah8_exit;
        }
        self.ah8_waking = true;
        self.ah8_exits.push(t + self.lat.ah8_exit);
        self.ev(t + self.lat.ah8_exit, Ev::Ah8Up);
        self.lat.ah8_exit
    }

    fn set_is(&mut self, bits: u32) {
        self.is |= bits;
    }

    // ---------------------------------------------------------------------------------------------------------------- engine
    /// Run every internal event that is due at or before `t`.
    pub fn step(&mut self, t: Ps, mem: &mut Mem) {
        while let Some(i) = self.events.iter().enumerate().filter(|(_, e)| e.0 <= t).min_by_key(|(_, e)| (e.0, e.1)).map(|(i, _)| i) {
            let (et, _, e) = self.events.remove(i);
            match e {
                Ev::HceUp => {
                    self.reset_regs();
                    self.hce = true;
                    self.hcs |= hcsb::UCRDY;
                }
                Ev::HceDown => {
                    self.reset_regs();
                    self.hce = false;
                    self.active.clear();
                }
                Ev::UicDone => self.uic_done(et),
                Ev::Dispatch(s) => self.dispatch(et, s, mem),
                Ev::DispatchTm(s) => self.dispatch_tm(et, s, mem),
                Ev::Ah8Up => {
                    self.ah8_in = false;
                    self.ah8_waking = false;
                    self.ah8_arm(et);
                }
                Ev::McqFetch => self.mcq_fetch(et, mem),
                Ev::McqPush => self.mcq_push(et, mem),
                Ev::Ah8Enter => {
                    if self.ah8_idle() && self.ah8_timer().is_some() {
                        self.ah8_in = true;
                        self.ah8_enters.push(et);
                    }
                }
                Ev::IaTimer => {
                    self.ia_timer_at = None;
                    self.stats.ia_timer_fires += 1;
                    self.set_is(isb::UTRCS);
                }
            }
        }
    }

    fn reset_regs(&mut self) {
        self.hcs = 0;
        self.is = 0;
        self.ie = 0;
        self.utriacr = 0;
        self.ia_counter = 0;
        self.ia_thr = 0;
        self.ia_val = 0;
        self.ia_timer_at = None;
        self.utrlba = 0;
        self.utmrlba = 0;
        self.utrldbr = 0;
        self.utrlcnr = 0;
        self.utrlrsr = false;
        self.utmrldbr = 0;
        self.utmrlrsr = false;
        self.uiccmd = 0;
        self.ucmdarg = [0; 3];
        self.uec = [0; 5];
        self.dispatched = 0;
        self.tm_dispatched = 0;
        self.link_up = false;
        self.utpec = 0;
        self.ahit = 0;
        self.ah8_in = false;
        self.ah8_waking = false;
        self.mcq = Mcq::default();
        self.events.retain(|e| matches!(e.2, Ev::HceUp | Ev::HceDown));
    }

    fn uic_done(&mut self, t: Ps) {
        let op = (self.uiccmd & 0xff) as u8;
        let a1 = self.ucmdarg[0];
        let mut code = 0u32;
        match op {
            uic::DME_GET | uic::DME_PEER_GET => {
                let id = a1 >> 16;
                match self.mib.get(&id) {
                    Some(v) => self.ucmdarg[2] = *v,
                    None if id == 0x1500 => self.ucmdarg[2] = 1,
                    None => code = 1,
                }
            }
            uic::DME_SET | uic::DME_PEER_SET => {
                self.mib.insert(a1 >> 16, self.ucmdarg[2]);
            }
            uic::DME_ENABLE => {}
            uic::DME_RESET => self.link_up = false,
            uic::DME_ENDPOINTRESET => {
                self.link_up = false;
                self.hcs &= !hcsb::DP;
            }
            uic::DME_LINKSTARTUP => {
                self.link_up = true;
                self.hcs |= hcsb::DP | hcsb::UTRLRDY | hcsb::UTMRLRDY;
            }
            uic::DME_HIBERNATE_ENTER => self.hibernated = true,
            uic::DME_HIBERNATE_EXIT => self.hibernated = false,
            _ => code = 1,
        }
        // GET/SET: ConfigResultCode in ARG2[7:0]; control commands: GenericErrorCode in ARG2[7:0] (5.6.3)
        self.ucmdarg[1] = (self.ucmdarg[1] & !0xff) | code;
        self.hcs |= hcsb::UCRDY;
        self.stats.uic_done += 1;
        if self.fault != HciFault::UicNoUccs {
            self.set_is(isb::UCCS);
        }
        self.ah8_arm(t);
    }

    fn read_prdt(&self, mem: &Mem, ucd: u64, prdto: u32, prdtl: u32) -> Vec<(u64, u32)> {
        let mut v = Vec::new();
        for i in 0..prdtl {
            let b = ucd + u64::from(prdto) * 4 + 16 * u64::from(i);
            let lo = mem.r32(b) as u64 & !3;
            let hi = mem.r32(b + 4) as u64;
            let dbc = mem.r32(b + 12) & 0x3_ffff;
            v.push((hi << 32 | lo, dbc + 1));
        }
        v
    }

    fn complete(&mut self, t: Ps, a: &Active, mem: &mut Mem, regular: bool, ocs_v: u8) {
        self.complete_inner(t, a, mem, regular, ocs_v);
        self.ah8_arm(t);
    }

    fn complete_inner(&mut self, t: Ps, a: &Active, mem: &mut Mem, regular: bool, ocs_v: u8) {
        if let Some((y, eb)) = a.mcq {
            self.mcq_complete(t, a, y as usize, eb, mem, ocs_v);
            return;
        }
        if a.tm {
            let b = self.utmrlba + UTMRD_BYTES * u64::from(a.slot);
            let dw2 = mem.r32(b + 8) & !0xff | u32::from(ocs_v);
            mem.w32(b + 8, dw2);
            self.utmrldbr &= !(1 << a.slot);
            self.tm_dispatched &= !(1 << a.slot);
            self.stats.tm_done += 1;
            if mem.r32(b) >> 24 & 1 != 0 {
                self.set_is(isb::UTMRCS);
            }
        } else {
            let b = self.utrlba + UTRD_BYTES * u64::from(a.slot);
            let ocs_v = if self.fault == HciFault::OcsWrong && ocs_v == ocs::SUCCESS && self.stats.commands_done == 4 { ocs::ABORTED } else { ocs_v };
            let dw2 = mem.r32(b + 8) & !0xff | u32::from(ocs_v);
            mem.w32(b + 8, dw2);
            self.utrldbr &= !(1 << a.slot);
            self.dispatched &= !(1 << a.slot);
            if self.fault != HciFault::NoCnr {
                self.utrlcnr |= 1 << a.slot;
            }
            self.stats.commands_done += 1;
            self.last_complete_at = t;
            let interrupt_cmd = mem.r32(b) >> 24 & 1 != 0 && self.fault != HciFault::InterruptCmdNoIs;
            let regular = regular || (self.fault == HciFault::CountQuery && !regular);
            if interrupt_cmd {
                self.stats.interrupt_cmds += 1;
            }
            // 7.2.3: UTRCS is set for an Interrupt Command, a failed command, when the counter reaches IACTH or when the timer expires
            if interrupt_cmd || ocs_v != ocs::SUCCESS {
                self.set_is(isb::UTRCS);
            } else if regular && self.utriacr >> 31 != 0 {
                if self.ia_thr != 0 {
                    if self.ia_counter < self.ia_thr {
                        self.ia_counter += 1;
                    }
                    let at = if self.fault == HciFault::IaCountEarly && self.ia_thr > 1 { self.ia_thr - 1 } else { self.ia_thr };
                    if self.ia_counter == at {
                        self.stats.ia_count_fires += 1;
                        self.set_is(isb::UTRCS);
                    }
                } else {
                    self.ia_counter += 1;
                }
                if self.ia_counter == 1 && self.ia_val != 0 && self.ia_timer_at.is_none() {
                    // the timer starts with the first response after a reset, unit 40 us (5.3.11)
                    let at = t + u64::from(self.ia_val) * 40_000_000 + u64::from(self.fault == HciFault::IaTimerLate);
                    self.ia_timer_at = Some(at);
                    self.ev(at, Ev::IaTimer);
                }
            }
        }
        let _ = a;
    }

    fn dispatch(&mut self, t: Ps, s: u32, mem: &mut Mem) {
        if self.utrldbr >> s & 1 == 0 {
            return;
        }
        self.dispatched |= 1 << s;
        let b = self.utrlba + UTRD_BYTES * u64::from(s);
        self.dispatch_at(t, s, b, None, mem);
    }

    /// Fetch the UTRD at `b` (a slot of the legacy list or an entry of a submission queue `mcq`) and send its command.
    fn dispatch_at(&mut self, t: Ps, s: u32, b: u64, mcq: Option<(u8, u64)>, mem: &mut Mem) {
        let dw0 = mem.r32(b);
        let ct = dw0 >> 28;
        let dd = (dw0 >> 25) & 3;
        let ucd = u64::from(mem.r32(b + 20)) << 32 | u64::from(mem.r32(b + 16) & !0x7f);
        let ruo = mem.r32(b + 24) >> 16;
        let rul = mem.r32(b + 24) & 0xffff;
        let prdto = mem.r32(b + 28) >> 16;
        let prdtl = mem.r32(b + 28) & 0xffff;
        let mut a = Active { slot: s, tm: false, tag: 0, lun: 0, code: 0, prdt: Vec::new(), edtl: 0, ucd, ruo, rul, rx_bytes: 0, ocs: ocs::SUCCESS, mcq, iid: 0 };
        if ct == 0xf && mcq.is_some() {
            // 6.1.1 (CT = Fh): a nullified UTRD, valid in MCQ mode only, is answered with OCS = ABORTED
            self.complete(t, &a, mem, true, ocs::ABORTED);
            return;
        }
        if ct != 1 {
            self.complete(t, &a, mem, true, ocs::INVALID_COMMAND_TABLE);
            return;
        }
        if (dd == 0) != (prdtl == 0) || dd == 3 {
            self.complete(t, &a, mem, true, ocs::INVALID_PRDT);
            return;
        }
        // the command UPIU occupies the first RUO dwords of the command descriptor; its length comes from its own header
        let hdr = mem.vec(ucd, upiu::HDR);
        let Some(u) = Upiu::parse(&hdr) else { return };
        let total = upiu::HDR + u.ehs_len as usize * 32 + upiu::pad4(u.dsl as usize);
        let bytes = mem.vec(ucd, total);
        a.tag = u.tag;
        a.lun = u.lun;
        a.iid = u.ext_iid() << 4 | u.iid();
        a.code = u.code();
        a.edtl = if u.code() == tc::COMMAND { u.edtl() } else { 0 };
        a.prdt = self.read_prdt(mem, ucd, prdto, prdtl);
        self.active.push(a);
        self.tx.push((t, bytes));
    }

    fn dispatch_tm(&mut self, t: Ps, s: u32, mem: &mut Mem) {
        if self.utmrldbr >> s & 1 == 0 {
            return;
        }
        self.tm_dispatched |= 1 << s;
        let b = self.utmrlba + UTMRD_BYTES * u64::from(s);
        let bytes = mem.vec(b + 16, 32);
        let u = Upiu::parse(&bytes).unwrap();
        self.active.push(Active { slot: s, tm: true, tag: u.tag, lun: u.lun, code: u.code(), prdt: Vec::new(), edtl: 0, ucd: b, ruo: 0, rul: 0, rx_bytes: 0, ocs: 0, mcq: None, iid: 0 });
        self.tx.push((t, bytes));
    }

    /// Copy `n` bytes of data at buffer offset `off` to / from the memory the PRDT describes.
    fn prdt_io(prdt: &[(u64, u32)], mem: &mut Mem, off: u32, data: Option<&[u8]>, n: u32) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let mut base = 0u32;
        let mut done = 0u32;
        for &(addr, len) in prdt {
            let end = base + len;
            while done < n && off + done >= base && off + done < end {
                let o = off + done - base;
                let take = (len - o).min(n - done);
                match data {
                    Some(d) => mem.write(addr + u64::from(o), &d[done as usize..(done + take) as usize]),
                    None => out.extend(mem.vec(addr + u64::from(o), take as usize)),
                }
                done += take;
            }
            base = end;
        }
        if done == n { Some(out) } else { None }
    }

    /// A UPIU from the device (UniPro delivers it to the UTP engine, 7.2.2.3, 7.2.2.4).
    pub fn rx(&mut self, t: Ps, bytes: &[u8], mem: &mut Mem) {
        let Some(u) = Upiu::parse(bytes) else { return };
        let is_tm = u.code() == tc::TM_RESP;
        let pos = self.active.iter().position(|a| a.tm == is_tm && a.tag == u.tag && (a.tm || u.code() == tc::NOP_IN || u.code() == tc::QUERY_RESP || a.lun == u.lun || u.code() == tc::REJECT));
        let Some(p) = pos else {
            self.utpec = 2;
            self.set_is(isb::UTPES);
            return;
        };
        match u.code() {
            tc::DATA_IN => {
                let (off, cnt) = (u.buf_offset(), u.xfer_count());
                let a = &mut self.active[p];
                if Self::prdt_io(&a.prdt.clone(), mem, off, Some(&u.data[..cnt as usize]), cnt).is_none() {
                    a.ocs = ocs::MISMATCH_DATA_BUFFER;
                } else if self.fault == HciFault::DataInMisplaced {
                    if let Some(&(addr, _)) = a.prdt.first() {
                        let b = mem.vec(addr, 1)[0];
                        mem.write(addr, &[b ^ 1]);
                    }
                }
                a.rx_bytes += cnt;
            }
            tc::RTT if self.hold_data_out => self.held.push((t, bytes.to_vec())),
            tc::RTT => {
                let (off, cnt) = (u.buf_offset(), u.xfer_count());
                let a = self.active[p].clone();
                if let Some(d) = Self::prdt_io(&a.prdt, mem, off, None, cnt) {
                    let d = if self.mismatch_next && d.len() > 4 {
                        // the test hook: a DATA OUT UPIU four bytes short of what its READY TO TRANSFER UPIU asked for
                        self.mismatch_next = false;
                        d[..d.len() - 4].to_vec()
                    } else {
                        d
                    };
                    let mut d = d;
                    if self.fault == HciFault::DataOutCorrupt && !d.is_empty() {
                        d[0] ^= 1;
                    }
                    let mut o = Upiu::data_out(a.tag, a.lun, off, &d);
                    if self.fault == HciFault::DataOutCount {
                        o.tsf[4..8].copy_from_slice(&(cnt + 4).to_be_bytes());
                    }
                    o.b4 = u.b4 & 0xf0;
                    o.b7 = u.b5 & 0xf0;
                    if self.fault == HciFault::DataOutExtra && off + cnt == a.edtl {
                        self.tx.push((t, o.to_bytes()));
                    }
                    self.tx.push((t, o.to_bytes()));
                } else {
                    self.active[p].ocs = ocs::MISMATCH_DATA_BUFFER;
                }
            }
            tc::NOP_IN | tc::RESPONSE | tc::QUERY_RESP | tc::REJECT | tc::TM_RESP => {
                let a = self.active.remove(p);
                let mut ocs_v = a.ocs;
                if a.tm {
                    if self.fault != HciFault::TmNoStore {
                        mem.write(a.ucd + 48, &bytes[..bytes.len().min(32)]);
                    }
                } else {
                    if u64::from(bytes.len() as u32) > u64::from(a.rul) * 4 && a.rul != 0 {
                        ocs_v = ocs::MISMATCH_RESPONSE_SIZE;
                    }
                    let n = bytes.len().min(a.rul as usize * 4);
                    let mut stored = bytes[..n].to_vec();
                    if self.fault == HciFault::ResponseNotStored {
                        stored[1] ^= 1;
                    }
                    mem.write(a.ucd + u64::from(a.ruo) * 4, &stored);
                }
                let regular = !matches!(u.code(), tc::NOP_IN | tc::QUERY_RESP);
                self.complete(t, &a, mem, regular, ocs_v);
            }
            _ => {
                self.utpec = 1;
                self.set_is(isb::UTPES);
            }
        }
    }

    /// Release the DATA OUT generation held back by `hold_data_out`.
    pub fn release_data_out(&mut self, t: Ps, mem: &mut Mem) {
        self.hold_data_out = false;
        for (_, b) in std::mem::take(&mut self.held) {
            let tag = b[3];
            if self.active.iter().any(|a| !a.tm && a.tag == tag) {
                self.rx(t, &b, mem);
            }
        }
    }

    /// The IA control bits as the register reads them back (IAEN, IACTH, IATOVAL).
    pub fn mmio_read_ia(&self) -> u32 {
        self.utriacr
    }

    /// The device went through a hardware reset: the link is down until the host runs DME_LINKSTARTUP again (HCS.DP = 0, IS.ULLS).
    pub fn link_reset(&mut self, _t: Ps) {
        self.link_up = false;
        self.hcs &= !hcsb::DP;
        self.is |= isb::ULLS;
    }

    pub fn outstanding(&self) -> usize {
        self.active.len()
    }
}
