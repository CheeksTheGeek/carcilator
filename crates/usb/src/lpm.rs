// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB 2.0 Link Power Management (L1): the EXT / LPM extended token, the device and host state machines, BESL, and the checker.
//! Source: `USB2_LinkPowerMangement_ECN[final]` ("LPM ECN", Table 2-1, Tables 2-2 and 2-3, sections 2 - 4, Table 4-6) and
//! `USB2-LPM-Errata-final` ("LPM errata", 2011-09-28: BESL, Table X-X1), `USB 2.0 Phase-Locked SOFs ECN`. Which text applies is
//! the [`Rev`] of the checker ([`Ecn::Lpm`], [`Ecn::LpmErrata`]).
//!
//! The checker is fed *link events*: decoded packets with their SYNC-start / end times, K drive intervals with their driver, and the
//! moment a port removes its high-speed termination. This is the event view of the line that the existing `Checker` builds from
//! edges (`line.rs`); it is "defined here" as the interface of this module (times in ps; HS bit = `1e12 / 480e6` ps rounded once).
//! The model-to-model and Carcilator runs produce the same events from [`LpmHost`] and a device ([`LpmDevice`] in Rust, the
//! reference RTL `rtl/usb2x_ref/lpm_dev.sv`).

use crate::line::{Speed, Src, TxOpts, encode};
use crate::pkt::Pid;
use crate::rev::{Ecn, Rev};
use crate::{Ps, Violation};
use periph::rule_enum;

pub const US: Ps = 1_000_000;
pub const MS: Ps = 1_000_000_000;

/// SubPID of the LPM extended token (LPM ECN Table 2-2: LPM 0011B).
pub const SUBPID_LPM: u8 = 0b0011;
/// bLinkState values (LPM ECN Table 2-3): 0001B is L1 (Sleep); everything else is reserved and answered STALL (2.2.2).
pub const LINK_L1: u8 = 0b0001;

/// TL1TokenRetry (Table 4-6): the device starts the transition to L1 8 to 10 us after the ACK.
pub const T_L1_TOKEN_RETRY_MIN: Ps = 8 * US;
pub const T_L1_TOKEN_RETRY_MAX: Ps = 10 * US;
/// TL1Residency (Table 4-6): 50 us before resume signalling may start.
pub const T_L1_RESIDENCY: Ps = 50 * US;
/// TL1DevDrvResume (Table 4-6): the device drives resume for at least 50 us.
pub const T_L1_DEV_DRV_RESUME_MIN: Ps = 50 * US;
/// TL1ExitDevRecovery (Table 4-6): 10 us between the end of resume and the first transaction to the device.
pub const T_L1_EXIT_DEV_RECOVERY: Ps = 10 * US;
/// TL1HubReflect (Table 4-6): the host reflects a device resume within 48 us.
pub const T_L1_HUB_REFLECT_MAX: Ps = 48 * US;
/// TL1HubDrvResume2 (Table 4-6): 60 to 990 us of host resume signalling after a device-initiated exit.
pub const T_L1_HUB_DRV_RESUME2_MIN: Ps = 60 * US;
pub const T_L1_HUB_DRV_RESUME2_MAX: Ps = 990 * US;
/// TL1ExitLatency2 (Table 4-6): device-initiated exit at most 1000 us.
pub const T_L1_EXIT_LATENCY2_MAX: Ps = 1000 * US;
/// A microframe (the BESL service delay is counted in them).
pub const UFRAME: Ps = 125 * US;
/// THSIPDSD: a high-speed host sending two packets in a row leaves at least 88 bit times (USB 2.0 7.1.18.2).
pub const HS_IPG_SAME_DIR: f64 = 88.0;
/// THSIPDOD / THSRSPIPD1 (7.1.18.2): a response comes after 8 to 192 bit times.
pub const HS_RESP_MIN: f64 = 8.0;
pub const HS_RESP_MAX: f64 = 192.0;

/// BESL encodings in microseconds (LPM errata Table X-X1).
pub const BESL_US: [u32; 16] = [125, 150, 200, 300, 400, 500, 1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000, 9000, 10000];
/// The HIRD encodings that go with the BESL values in microseconds (LPM errata Table X-X1).
pub const HIRD_ERRATA_US: [u32; 16] = [75, 100, 150, 250, 350, 450, 950, 1950, 2950, 3950, 4950, 5950, 6950, 7950, 8950, 9950];

/// HIRD in microseconds as the host drives resume for it: `50 + 75 n` before the errata (LPM ECN 4.1: "0000B is 50 us, each
/// value up adds 75 us"), Table X-X1 after.
pub fn hird_us(enc: u8, rev: Rev) -> Ps {
    let n = Ps::from(enc & 0xF);
    if rev.has(Ecn::LpmErrata) { Ps::from(HIRD_ERRATA_US[usize::from(enc & 0xF)]) * US } else { (50 + 75 * n) * US }
}

/// The BESL of an encoding in microseconds (errata only; before it the field is HIRD and the value is the HIRD time).
pub fn besl_us(enc: u8, rev: Rev) -> Ps {
    if rev.has(Ecn::LpmErrata) { Ps::from(BESL_US[usize::from(enc & 0xF)]) * US } else { hird_us(enc, rev) }
}

/// TL1HubDrvResume1 limits of a host-initiated exit: 50 - 1200 us (ECN), 75 - 9960 us (errata, Table 4-6 change).
pub fn host_drv_resume1(rev: Rev) -> (Ps, Ps) {
    if rev.has(Ecn::LpmErrata) { (75 * US, 9960 * US) } else { (50 * US, 1200 * US) }
}

/// TL1ExitLatency1 (host-initiated exit): 60 to 1210 us (ECN); "defined here" with the errata: the maximum moves with TL1HubDrvResume1
/// (1210 = 1200 + TL1ExitDevRecovery, so 9960 + 10 = 9970 us).
pub fn exit_latency1_max(rev: Rev) -> Ps {
    host_drv_resume1(rev).1 + T_L1_EXIT_DEV_RECOVERY
}

rule_enum! {
    /// A Link Power Management rule (`LPM ECN` and `LPM errata`).
    pub enum LpmRule {
        TokenFormat => ("LPM-1", "LPM ECN 2.1.1 Figure 2-1, 2.2.1 Figure 2-2; USB 2.0 8.3.1, 8.3.5.1", "the EXT token and the extended token are well-formed token packets: PID check bits, exactly three bytes, CRC5 over the 11 bits between the PID and the CRC5"),
        ExtEndp => ("LPM-2", "LPM errata (section 2.2.1 paragraph added after Figure 2-2)", "the ENDP field of the EXT token is zero"),
        ExtGap => ("LPM-3", "LPM ECN 2.1.1 (standard back-to-back inter-packet timing), USB 2.0 7.1.18.2 (THSIPDSD)", "the extended token follows the EXT token from the same host after at least 88 high-speed bit times"),
        SubPid => ("LPM-4", "LPM ECN Table 2-2", "the SubPID of an extended token the host sends is LPM (0011B); the other values are reserved"),
        Attributes => ("LPM-5", "LPM ECN Table 2-3 (\"Reserved for future use\")", "bmAttributes bits 10:9 of an LPM token the host sends are zero (a bLinkState other than L1 is a legal stimulus: the device answers STALL, LPM-7)"),
        Handshake => ("LPM-6", "LPM ECN 2.2.2 Figure 2-3; errata (STALL completion)", "the answer to a good LPM token is ACK, NYET or STALL"),
        UnsupportedState => ("LPM-7", "LPM ECN 2.2.2", "a device answers STALL when the requested link state is not supported (bLinkState other than 0001B); it never answers ACK or NYET"),
        ResponseTime => ("LPM-8", "USB 2.0 7.1.18.2 (THSIPDOD, THSRSPIPD1); LPM ECN 2.2.2", "the handshake to an LPM token starts 8 to 192 high-speed bit times after the end of the extended token"),
        EntryDelay => ("LPM-9", "LPM ECN 4.1.1, Figure 4-2, Table 4-6 (TL1TokenRetry)", "after the ACK the device starts the transition to L1 (removes its high-speed termination) not before 8 us and not later than 10 us after the ACK"),
        EntryWithoutAck => ("LPM-10", "LPM ECN 4.1.1 (the transition occurs only when a device responds with an ACK)", "a port enters L1 only after an ACK to an LPM token (no transition after NYET, STALL or no answer)"),
        Residency => ("LPM-11", "LPM ECN 4.1.1, Table 4-6 (TL1Residency)", "resume signalling (host or device) does not start earlier than 50 us after the ACK"),
        RemoteWake => ("LPM-12", "LPM ECN 4.2.1 (a device is not allowed to assert remote wake from L1 unless enabled in the LPM transaction), Table 2-3 bRemoteWake", "a device drives resume from L1 only when the LPM token that put it into L1 had bRemoteWake set"),
        DeviceResume => ("LPM-13", "LPM ECN 4.2.1, Table 4-6 (TL1DevDrvResume)", "a device drives resume signalling for at least 50 us"),
        HostResume => ("LPM-14", "LPM ECN 4.1, 4.2.2, Table 4-6 (TL1HubDrvResume1); errata Table X-X1 (HIRD) and Table 4-6 change", "a host-initiated exit drives K for at least the time the HIRD of the LPM token encodes and within TL1HubDrvResume1 (50 - 1200 us; 75 - 9960 us with the errata)"),
        Reflect => ("LPM-15", "LPM ECN 4.2.1, Figure 4-3, Table 4-6 (TL1HubReflect)", "the host drives resume within 48 us of the start of a device-initiated resume"),
        ReflectDrive => ("LPM-16", "LPM ECN 4.2.1, Table 4-6 (TL1HubDrvResume2)", "after reflecting a device resume the host drives K for 60 to 990 us"),
        ExitRecovery => ("LPM-17", "LPM ECN 4.2.1 (\"at least TL1ExitDevRecovery before addressing any transactions\"), Table 4-6", "the host sends no transaction to the device within 10 us of the end of resume signalling"),
        ExitLatency => ("LPM-18", "LPM ECN 4.2.1, 4.2.2, Table 4-6 (TL1ExitLatency1 / 2)", "the L1 to L0 latency (start of resume to end of resume plus recovery) is at most 1000 us for a device-initiated and 1210 us (errata: 9970 us, defined here) for a host-initiated exit"),
        BeslService => ("LPM-19", "LPM errata section 4.1 (\"within two micro-frames after BESL\")", "the first transaction to the device after a resume starts within BESL plus two microframes of the start of resume"),
        SofPhase => ("LPM-20", "USB 2.0 Phase-Locked SOFs ECN (7.1.7.7, 10.2.3; \"suspend or L1\")", "the SOFs after L1 stay on the 125 us grid of the SOFs before it (each interval allowed 62.5 ns)"),
        ExtDescriptor => ("LPM-21", "LPM ECN Table 3-1; errata Table 3-1", "the USB 2.0 Extension descriptor is 7 bytes of type 10H / capability 02H; bmAttributes bit 0 and bits 31:16 are zero, the LPM bit is one when the BESL bit is, and the baseline BESL is below the deep BESL when both are valid"),
    }
}

/// bmAttributes of the LPM token (Table 2-3): bLinkState 3:0, HIRD / BESL 7:4, bRemoteWake 8, reserved 10:9.
pub fn attr(link_state: u8, enc: u8, remote_wake: bool) -> u16 {
    u16::from(link_state & 0xF) | (u16::from(enc & 0xF) << 4) | (u16::from(remote_wake) << 8)
}

/// The EXT token: PID EXT (0000B), ADDR, ENDP, CRC5 (`Packet::token` shape, bytes after SYNC).
pub fn ext_bytes(addr: u8, endp: u8) -> Vec<u8> {
    token_like(Pid::Ext.byte(), u16::from(addr & 0x7F) | (u16::from(endp & 0xF) << 7))
}

/// The extended token: SubPID byte, the 11-bit bmAttributes, CRC5.
pub fn ext_token_bytes(subpid: u8, attr11: u16) -> Vec<u8> {
    token_like(subpid & 0xF | (!subpid << 4), attr11 & 0x7FF)
}

fn token_like(pid_byte: u8, v: u16) -> Vec<u8> {
    vec![pid_byte, v as u8, (crate::crc::crc5_wire(v) << 3) | (v >> 8) as u8]
}

/// A three-byte token-shaped packet parsed to (PID nibble, 11-bit field), or what is wrong with it.
pub fn parse_token_like(b: &[u8]) -> Result<(u8, u16), &'static str> {
    let Some(&p0) = b.first() else { return Err("empty") };
    if (p0 & 0xF) != (!p0 >> 4) & 0xF {
        return Err("PID check bits");
    }
    if b.len() != 3 {
        return Err("length");
    }
    let v = u16::from(b[1]) | (u16::from(b[2] & 7) << 8);
    if crate::crc::crc5_wire(v) != b[2] >> 3 {
        return Err("CRC5");
    }
    Ok((p0 & 0xF, v))
}

/// Link events the checker consumes (times in ps).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LpmEv {
    /// A packet: start of SYNC, end of the EOP (return to idle), the bytes after SYNC (PID first).
    Pkt { src: Src, sop: Ps, end: Ps, bytes: Vec<u8> },
    /// K driven by `src` from `t0` to `t1` (resume signalling); `eop_end` is the end of the EOP that closes resume (set on the last
    /// K of a resume).
    K { src: Src, t0: Ps, t1: Ps, eop_end: Option<Ps> },
    /// The port removes its high-speed termination (L1 entry transition).
    Hs2Fs { t: Ps },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    L0,
    /// ACK seen at `ack_end`, no transition yet.
    Acked,
    L1,
}

/// The LPM checker.
pub struct LpmChecker {
    rev: Rev,
    v: Vec<Violation<LpmRule>>,
    st: St,
    /// EXT token waiting for its extended token: (end, addr).
    ext: Option<Ps>,
    /// The extended token waiting for its handshake: (end, bLinkState, hird/besl, bRemoteWake).
    tok: Option<(Ps, u8, u8, bool)>,
    ack_end: Ps,
    rwake: bool,
    enc: u8,
    dev_k: Option<(Ps, Ps)>,
    host_k_start: Option<Ps>,
    resume_t0: Option<(Ps, Src)>,
    /// the end of resume recovery: first non-SOF packet before it is LPM-17
    recov_until: Option<Ps>,
    /// start of resume (for BESL service): armed until the first transaction
    besl_deadline: Option<Ps>,
    last_sof: Option<Ps>,
    sof_before_l1: Option<Ps>,
    sof_after_resume_pending: bool,
    pub entries: u32,
    pub exits: u32,
    pub dev_exits: u32,
}

impl LpmChecker {
    pub fn new(rev: Rev) -> LpmChecker {
        LpmChecker {
            rev,
            v: Vec::new(),
            st: St::L0,
            ext: None,
            tok: None,
            ack_end: 0,
            rwake: false,
            enc: 0,
            dev_k: None,
            host_k_start: None,
            resume_t0: None,
            recov_until: None,
            besl_deadline: None,
            last_sof: None,
            sof_before_l1: None,
            sof_after_resume_pending: false,
            entries: 0,
            exits: 0,
            dev_exits: 0,
        }
    }

    pub fn violations(&self) -> &[Violation<LpmRule>] {
        &self.v
    }

    pub fn rules(&self) -> Vec<LpmRule> {
        let mut r: Vec<LpmRule> = self.v.iter().map(|x| x.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn viol(&mut self, rule: LpmRule, t: Ps, msg: String) {
        self.v.push(Violation { rule, t, msg });
    }

    pub fn ev(&mut self, e: &LpmEv) {
        match e {
            LpmEv::Pkt { src, sop, end, bytes } => self.pkt(*src, *sop, *end, bytes),
            LpmEv::K { src, t0, t1, eop_end } => self.k(*src, *t0, *t1, *eop_end),
            LpmEv::Hs2Fs { t } => self.hs2fs(*t),
        }
    }

    fn pkt(&mut self, src: Src, sop: Ps, end: Ps, b: &[u8]) {
        let pid = b.first().map(|&p0| p0 & 0xF);
        // SOF bookkeeping (the grid before and after L1)
        if src == Src::Host && pid == Some(Pid::Sof.nibble()) && b.len() == 3 {
            self.sof(sop);
            return;
        }
        match src {
            Src::Host => {
                // recovery after resume
                if let Some(until) = self.recov_until {
                    if sop < until {
                        self.viol(LpmRule::ExitRecovery, sop, format!("transaction {} ps after the end of resume (limit {} ps)", sop - (until - T_L1_EXIT_DEV_RECOVERY), T_L1_EXIT_DEV_RECOVERY));
                    }
                    self.recov_until = None;
                }
                if let Some(dl) = self.besl_deadline.take()
                    && sop > dl {
                        self.viol(LpmRule::BeslService, sop, format!("first transaction at {sop} ps, BESL service deadline {dl} ps"));
                    }
                if pid == Some(Pid::Ext.nibble()) {
                    self.host_ext(sop, end, b);
                } else if let Some(ext_end) = self.ext {
                    // the packet after an EXT token is the extended token
                    self.ext = None;
                    self.host_ext_token(ext_end, sop, end, b);
                }
            }
            Src::Device => self.dev_pkt(sop, end, b),
        }
    }

    fn host_ext(&mut self, _sop: Ps, end: Ps, b: &[u8]) {
        match parse_token_like(b) {
            Err(m) => self.viol(LpmRule::TokenFormat, end, format!("EXT token: {m}")),
            Ok((_, v)) => {
                // the address is any device's; only the ENDP field is constrained
                let endp = ((v >> 7) & 0xF) as u8;
                if endp != 0 && self.rev.has(Ecn::LpmErrata) {
                    self.viol(LpmRule::ExtEndp, end, format!("EXT token ENDP {endp}"));
                }
                self.ext = Some(end);
            }
        }
    }

    fn host_ext_token(&mut self, ext_end: Ps, sop: Ps, end: Ps, b: &[u8]) {
        let gap = sop.saturating_sub(ext_end);
        if gap < Speed::Hs.bits_f(HS_IPG_SAME_DIR) {
            self.viol(LpmRule::ExtGap, sop, format!("extended token {gap} ps after the EXT token (minimum {} ps)", Speed::Hs.bits_f(HS_IPG_SAME_DIR)));
        }
        match parse_token_like(b) {
            Err(m) => self.viol(LpmRule::TokenFormat, end, format!("extended token: {m}")),
            Ok((sub, v)) => {
                if sub != SUBPID_LPM {
                    self.viol(LpmRule::SubPid, end, format!("SubPID {sub:04b}"));
                    return;
                }
                let (ls, enc, rw, rsv) = ((v & 0xF) as u8, ((v >> 4) & 0xF) as u8, v & 0x100 != 0, (v >> 9) & 3);
                if rsv != 0 {
                    self.viol(LpmRule::Attributes, end, format!("bmAttributes {v:#05x}: reserved bits {rsv:02b}"));
                }
                self.tok = Some((end, ls, enc, rw));
            }
        }
    }

    fn dev_pkt(&mut self, sop: Ps, end: Ps, b: &[u8]) {
        let Some((tok_end, ls, enc, rw)) = self.tok.take() else { return };
        let Some(&p0) = b.first() else { return };
        let pid = Pid::from_nibble(p0);
        let gap = sop.saturating_sub(tok_end);
        if gap < Speed::Hs.bits_f(HS_RESP_MIN) || gap > Speed::Hs.bits_f(HS_RESP_MAX) {
            self.viol(LpmRule::ResponseTime, sop, format!("handshake {gap} ps after the extended token (8 to 192 bit times)"));
        }
        if !matches!(pid, Pid::Ack | Pid::Nyet | Pid::Stall) || b.len() != 1 {
            self.viol(LpmRule::Handshake, sop, format!("{} after an LPM token", pid.name()));
            return;
        }
        if ls != LINK_L1 && pid != Pid::Stall {
            self.viol(LpmRule::UnsupportedState, sop, format!("{} to bLinkState {ls:04b}", pid.name()));
        }
        if pid == Pid::Ack {
            self.st = St::Acked;
            self.ack_end = end;
            self.rwake = rw;
            self.enc = enc;
            self.sof_before_l1 = self.last_sof;
        }
    }

    fn hs2fs(&mut self, t: Ps) {
        match self.st {
            St::Acked => {
                let d = t.saturating_sub(self.ack_end);
                if !(T_L1_TOKEN_RETRY_MIN..=T_L1_TOKEN_RETRY_MAX).contains(&d) {
                    self.viol(LpmRule::EntryDelay, t, format!("L1 entry {d} ps after the ACK (8 to 10 us)"));
                }
                self.st = St::L1;
                self.entries += 1;
            }
            St::L0 | St::L1 => {
                self.viol(LpmRule::EntryWithoutAck, t, "high-speed termination removed with no ACK to an LPM token".to_string());
            }
        }
    }

    fn sof(&mut self, sop: Ps) {
        if self.sof_after_resume_pending {
            self.sof_after_resume_pending = false;
            if let Some(b) = self.sof_before_l1 {
                // whole microframes, each interval allowed 62.5 ns (USB 2.0 7.1.12)
                let (n, dev) = sof_grid(sop.saturating_sub(b));
                if dev > n * 62_500 {
                    self.viol(LpmRule::SofPhase, sop, format!("first SOF after L1 is {dev} ps off the grid of the SOFs before it ({n} microframes)"));
                }
            }
        }
        self.last_sof = Some(sop);
    }

    fn k(&mut self, src: Src, t0: Ps, t1: Ps, eop_end: Option<Ps>) {
        if self.st != St::L1 {
            return;
        }
        // resume signalling runs to the end of its EOP (t2 / t4 of Figures 4-3 and 4-6): a host K segment counts with its EOP
        let dur = eop_end.unwrap_or(t1) - t0;
        // first K of the resume: residency, remote wake flag, role
        if self.resume_t0.is_none() {
            let since = t0.saturating_sub(self.ack_end);
            if since < T_L1_RESIDENCY {
                self.viol(LpmRule::Residency, t0, format!("resume {since} ps after the ACK (50 us)"));
            }
            self.resume_t0 = Some((t0, src));
            if src == Src::Device {
                if !self.rwake {
                    self.viol(LpmRule::RemoteWake, t0, "device resume although bRemoteWake was 0".to_string());
                }
                if dur < T_L1_DEV_DRV_RESUME_MIN {
                    self.viol(LpmRule::DeviceResume, t0, format!("device K lasts {dur} ps (50 us)"));
                }
                self.dev_k = Some((t0, t1));
            } else {
                let (lo, hi) = host_drv_resume1(self.rev);
                let need = hird_us(self.enc, self.rev).max(lo);
                if dur < need || dur > hi {
                    self.viol(LpmRule::HostResume, t0, format!("host resume K lasts {dur} ps (HIRD {} ps, limits {lo} - {hi} ps)", hird_us(self.enc, self.rev)));
                }
                self.host_k_start = Some(t0);
            }
        } else if src == Src::Host && self.host_k_start.is_none() {
            // the host's reflection of a device resume
            let (d0, _) = self.dev_k.unwrap_or((t0, t0));
            if t0 - d0 > T_L1_HUB_REFLECT_MAX {
                self.viol(LpmRule::Reflect, t0, format!("host reflects the device resume after {} ps (48 us)", t0 - d0));
            }
            if !(T_L1_HUB_DRV_RESUME2_MIN..=T_L1_HUB_DRV_RESUME2_MAX).contains(&dur) {
                self.viol(LpmRule::ReflectDrive, t0, format!("host K after a device resume lasts {dur} ps (60 to 990 us)"));
            }
            self.host_k_start = Some(t0);
        }
        if let Some(e) = eop_end {
            // end of resume: latency, recovery, BESL service
            let (r0, rsrc) = self.resume_t0.unwrap_or((t0, src));
            let ready = e + T_L1_EXIT_DEV_RECOVERY;
            let lat = ready - r0;
            let max = if rsrc == Src::Device { T_L1_EXIT_LATENCY2_MAX } else { exit_latency1_max(self.rev) };
            if lat > max {
                self.viol(LpmRule::ExitLatency, e, format!("L1 exit latency {lat} ps ({} initiated, limit {max} ps)", if rsrc == Src::Device { "device" } else { "host" }));
            }
            self.recov_until = Some(ready);
            if self.rev.has(Ecn::LpmErrata) {
                self.besl_deadline = Some(r0 + besl_us(self.enc, self.rev) + 2 * UFRAME);
            }
            if rsrc == Src::Device {
                self.dev_exits += 1;
            }
            self.exits += 1;
            self.st = St::L0;
            self.resume_t0 = None;
            self.host_k_start = None;
            self.dev_k = None;
            self.sof_after_resume_pending = true;
        }
    }

    /// A USB 2.0 Extension descriptor the device returned.
    pub fn descriptor(&mut self, d: &[u8], t: Ps) {
        let v = check_ext_descriptor(d, self.rev, t);
        self.v.extend(v);
    }

    /// End of the run (nothing is pending that a rule could still report).
    pub fn finish(&mut self) {}
}

/// The number of whole microframes (at least 1) a gap between two SOFs is nearest to, and the distance of the gap from that grid (ps).
pub fn sof_grid(gap: Ps) -> (u64, Ps) {
    let n = ((gap + UFRAME / 2) / UFRAME).max(1);
    (n, gap.abs_diff(n * UFRAME))
}

/// Check the USB 2.0 Extension device capability descriptor (LPM ECN Table 3-1, errata Table 3-1) and return the violations.
pub fn check_ext_descriptor(d: &[u8], rev: Rev, t: Ps) -> Vec<Violation<LpmRule>> {
    let mut v = Vec::new();
    let mut bad = |m: String| v.push(Violation { rule: LpmRule::ExtDescriptor, t, msg: m });
    if d.len() != 7 || d[0] != 7 || d[1] != 0x10 || d[2] != 2 {
        bad(format!("USB 2.0 Extension descriptor of {} bytes: bLength/type/capability {:02x?}", d.len(), &d[..d.len().min(3)]));
        return v;
    }
    let a = u32::from_le_bytes([d[3], d[4], d[5], d[6]]);
    if a & 1 != 0 {
        bad("bmAttributes bit 0 is reserved".to_string());
    }
    // bit 16 "includes an eUSB2 repeater" exists with the eUSB2 repeater effects ECN (diagnostics only, reporting optional)
    let rep: u32 = if rev.has(Ecn::EusbRepeater) { 1 << 16 } else { 0 };
    if (a & !rep) >> 16 != 0 {
        bad(format!("bmAttributes reserved bits {}:16 are {:#x}", 31, (a & !rep) >> 16));
    }
    if rev.has(Ecn::LpmErrata) {
        if a & 4 != 0 && a & 2 == 0 {
            bad("BESL bit set without the LPM bit".to_string());
        }
        let (base, deep) = ((a >> 8) & 0xF, (a >> 12) & 0xF);
        if a & 0x18 == 0x18 && base >= deep {
            bad(format!("baseline BESL {base} is not below deep BESL {deep}"));
        }
    } else if a & !(2 | rep) != 0 {
        bad(format!("bmAttributes {a:#x}: only bit 1 (LPM) is defined before the errata"));
    }
    v
}

/// The end of a high-speed packet whose SYNC starts at `sop` (return to idle, after the 8-symbol EOP; 40 for a SOF).
pub fn pkt_end(sop: Ps, bytes: &[u8]) -> Ps {
    let is_sof = bytes.first() == Some(&Pid::Sof.byte());
    encode(Speed::Hs, sop, bytes, is_sof, &TxOpts::default()).end
}
