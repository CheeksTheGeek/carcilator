// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The mandatory fields of Identify Controller (Base 2.4 Figure 338, I/O controller column) and what the driver can observe of them:
//! rules `NVME-V25` .. `NVME-V46`. A field that has to agree with something the host sees elsewhere (VS, the Firmware Slot Information
//! log page, the outcome of Flush with NSID FFFFFFFFh, Format NVM, the Volatile Write Cache feature, the shutdown and enable
//! latencies, the asynchronous event the controller sends) is compared when both sides are known, whichever arrives last.

use super::*;

/// OAES bits 30:28, 26:23, 18, 10 and 7:0 are reserved (Figure 338; 7:0 are "reserved, used by" the Asynchronous Event Configuration bits).
const OAES_RESERVED: u32 = 0x7000_0000 | 0x0780_0000 | 1 << 18 | 1 << 10 | 0xff;
/// CTRATT bits 31:25 are reserved.
const CTRATT_RESERVED: u32 = 0xfe00_0000;
/// Asynchronous Event Configuration bit 8 and OAES bit 8 (Attached Namespace Attribute Notices).
pub(super) const NAN: u32 = 1 << 8;
/// Revision 1.2.0, 1.4.0 and 2.1.0 as the VS property reports them.
const VS_1_2: u32 = 0x0001_0200;
const VS_1_4: u32 = 0x0001_0400;
const VS_LATEST: u32 = 0x0002_0400;

/// What the checker knows of the controller's Identify Controller data and of the behaviour the data has to match.
#[derive(Default, Clone, Debug)]
pub(super) struct Ident {
    pub known: bool,
    pub vs: Option<u32>,
    pub fr: [u8; 8],
    pub nofs: u8,
    pub cntlid: u16,
    pub oaes: u32,
    pub oacs: u16,
    pub lpa: u8,
    pub vwc: u8,
    pub fna: u8,
    pub rtd3r_us: u32,
    pub rtd3e_us: u32,
    /// Asynchronous Event Configuration the host set (reset by a Controller Reset).
    pub aec: u32,
    /// Log pages 00h (bit 0), 05h (bit 1) and 12h (bit 2) the controller returned.
    pub served: u8,
    /// Flush with NSID FFFFFFFFh: succeeded (true) or was rejected with Invalid Namespace or Format (false).
    pub flush_all: Option<bool>,
    /// The Volatile Write Cache feature succeeded (true) or was rejected with Invalid Field in Command (false).
    pub vwcp: Option<bool>,
    /// Format NVM with NSID FFFFFFFFh succeeded (true) or was rejected with Invalid Namespace or Format (false).
    pub format_all: Option<bool>,
    /// Format NVM succeeded (true) or was rejected with Invalid Command Opcode (false).
    pub format_ok: Option<bool>,
    /// The clock of the last CC.EN = 1 write and the CSTS reads with RDY = 0 since (clocks since the write, clock of the read).
    pub en_at: Option<u64>,
    pub rdy: Wait,
    /// The same for CC.SHN = 01b and the CSTS reads with SHST != 10b.
    pub shn_at: Option<u64>,
    pub shst: Wait,
}

/// The reads of CSTS during one wait (enable to ready, shutdown notification to shutdown complete).
#[derive(Default, Clone, Debug)]
pub(super) struct Wait {
    /// (clocks since the start, clock of the read) of every read that did not show the end of the wait.
    pub reads: Vec<(u64, u64)>,
    /// A read showed the end of the wait.
    pub finished: bool,
    /// The window rule (NVME-V1, V3) already reported this wait: the latency rule has nothing to add.
    pub skip: bool,
    /// Reported.
    pub done: bool,
}

fn le16(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(d[o..o + 2].try_into().unwrap())
}

fn le32(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

/// Bits `hi:lo` of the little endian bit string `d`.
fn bits(d: &[u8], hi: usize, lo: usize) -> u64 {
    (lo..=hi).fold(0u64, |acc, i| acc | u64::from(d[i / 8] >> (i % 8) & 1) << (i - lo))
}

/// The problem an NVMe Qualified Name field has (Base 2.4 4.7), if any: `nqn.yyyy-mm.reverse-domain[:identifier]` as a NUL terminated
/// string of at most 223 bytes with NUL bytes after it.
fn nqn_problem(f: &[u8]) -> Option<String> {
    let Some(n) = f.iter().position(|&b| b == 0) else {
        return Some(format!("no NUL terminator in the {} bytes of the field", f.len()));
    };
    if n as i64 > lim("nqn_max", 223) {
        return Some(format!("{n} bytes before the NUL"));
    }
    if f[n..].iter().any(|&b| b != 0) {
        return Some("a nonzero byte after the NUL".into());
    }
    let s = &f[..n];
    let Some(rest) = s.strip_prefix(b"nqn.") else { return Some("does not start with \"nqn.\"".into()) };
    if rest.len() < 8 || !rest[..4].iter().all(u8::is_ascii_digit) || rest[4] != b'-' || !rest[5..7].iter().all(u8::is_ascii_digit) || rest[7] != b'.' {
        return Some("the date code is not yyyy-mm followed by a dot".into());
    }
    let month = (rest[5] - b'0') * 10 + (rest[6] - b'0');
    if !(1..=12).contains(&month) {
        return Some(format!("month {month}"));
    }
    let tail = &rest[8..];
    let (domain, id) = match tail.iter().position(|&b| b == b':') {
        Some(i) => (&tail[..i], Some(&tail[i + 1..])),
        None => (tail, None),
    };
    if domain.is_empty() || domain.split(|&b| b == b'.').any(|l| l.is_empty() || !l.iter().all(|&b| b.is_ascii_alphanumeric() || b == b'-')) {
        return Some("the reverse domain name is empty or has an empty or malformed label".into());
    }
    if id.is_some_and(|i| !i.iter().all(|&b| b.is_ascii_alphanumeric() || b".:-_".contains(&b))) {
        return Some("the identifier after the colon has a character outside [A-Za-z0-9.:_-]".into());
    }
    None
}

/// The problem a Power State Descriptor (Figure 340, 32 bytes) has for a controller with `ps` power states and the CTRATT value `ctratt`.
fn psd_problem(p: &[u8], ps: i64, ctratt: u32) -> Option<String> {
    // reserved bits
    for (hi, lo) in [(31, 26), (23, 16), (127, 125), (119, 117), (111, 109), (103, 101), (149, 144), (159, 152), (181, 179), (223, 220), (239, 235)] {
        if bits(p, hi, lo) != 0 {
            return Some(format!("reserved bits {hi}:{lo} are {:#x}", bits(p, hi, lo)));
        }
    }
    // defined values
    if bits(p, 151, 150) == 3 {
        return Some("IPS is the reserved value 11b".into());
    }
    if bits(p, 183, 182) == 3 {
        return Some("APS is the reserved value 11b".into());
    }
    if bits(p, 234, 232) > 5 {
        return Some(format!("MBWS {} is reserved", bits(p, 234, 232)));
    }
    for (hi, lo, n) in [(207, 200, "EPFVT"), (199, 192, "FQVT"), (191, 184, "EPFRT")] {
        if bits(p, hi, lo) > 99 {
            return Some(format!("{n} {} is reserved (100 to 255)", bits(p, hi, lo)));
        }
    }
    for (hi, lo, n) in [(219, 216, "EPFVTS"), (215, 212, "FQVTS"), (211, 208, "EPFRTS")] {
        if bits(p, hi, lo) > 0xc {
            return Some(format!("{n} {:#x} is reserved", bits(p, hi, lo)));
        }
    }
    if ctratt >> 23 & 3 == 0 && bits(p, 255, 240) != 0 {
        return Some("MIIELL is nonzero although the Idle I/O Exit Latency Limit is not supported".into());
    }
    // the relative values name a power state
    for (hi, lo, n) in [(100, 96, "RRT"), (108, 104, "RRL"), (116, 112, "RWT"), (124, 120, "RWL")] {
        if bits(p, hi, lo) as i64 >= lim("psd_rel", ps) {
            return Some(format!("{n} {} with {ps} power state(s)", bits(p, hi, lo)));
        }
    }
    None
}

impl Checker {
    fn clocks_ps(&self, clocks: u64) -> i64 {
        (clocks * self.ps_per_clock) as i64
    }

    /// A violation stamped with the clock `at` instead of the current one.
    fn v_at(&mut self, r: Rule, at: u64, msg: String) {
        let keep = self.t;
        self.t = at * self.ps_per_clock;
        self.v(r, msg);
        self.t = keep;
    }

    pub(super) fn ident_vs(&mut self, v: u32) {
        self.idn.vs = Some(v);
    }

    /// A Controller Reset: the Asynchronous Event Configuration is back to its default.
    pub(super) fn ident_reset(&mut self) {
        self.idn.aec = 0;
        self.idn.shn_at = None;
    }

    // ---------------------------------------------------------------------------------------------------------------------------
    // the data structure
    // ---------------------------------------------------------------------------------------------------------------------------

    /// The 4096 bytes of Identify Controller as the host read them.
    pub(super) fn check_identify_controller(&mut self, d: &[u8]) {
        let vs = self.idn.vs;
        let vs_or_latest = vs.unwrap_or(VS_LATEST);
        // V25
        for (n, lo, hi) in [("SN", 4, 24), ("MN", 24, 64), ("FR", 64, 72)] {
            let f = &d[lo..hi];
            if let Some(i) = f.iter().position(|&b| (b as i64) < lim("ascii_lo", 0x20) || (b as i64) > lim("ascii_hi", 0x7e)) {
                self.v(Rule::IdentifyStrings, format!("{n} byte {i} is {:#04x}: not 7-bit ASCII 20h to 7Eh", f[i]));
            } else if f.iter().all(|&b| b == b' ') {
                self.v(Rule::IdentifyStrings, format!("{n} is all spaces"));
            }
        }
        // V27
        let ver = le32(d, 80);
        if ver == 0 || vs.is_some_and(|v| v != ver) {
            self.v(Rule::IdentifyVersion, format!("VER {ver:#x}, VS {:#x?}", vs));
        }
        // V28
        if d[73..76] == [0, 0, 0] {
            self.v(Rule::IeeeOui, "the IEEE OUI Identifier is 0".into());
        }
        // V29
        let cntlid = le16(d, 78);
        if cntlid as i64 >= lim("cntlid_rsv", 0xfff0) {
            self.v(Rule::ControllerIdRange, format!("CNTLID {cntlid:#x} is in FFF0h to FFFFh"));
        }
        // V33 (static part)
        let oaes = le32(d, 92);
        if oaes & OAES_RESERVED != 0 {
            self.v(Rule::OaesDefined, format!("OAES {oaes:#x} sets the reserved bits {:#x}", oaes & OAES_RESERVED));
        }
        // V35
        let ctratt = le32(d, 96);
        let oacs = le16(d, 256);
        let bad = if ctratt & CTRATT_RESERVED != 0 {
            Some("a reserved bit (31:25)")
        } else if ctratt >> 23 & 3 == 3 {
            Some("IIELLSS 11b")
        } else if ctratt >> 19 & 1 != 0 && ctratt >> 11 & 1 != 0 {
            Some("FDPS and FCM")
        } else if ctratt >> 7 & 1 != 0 && oacs >> 3 & 1 == 0 {
            Some("NG without OACS.NMS")
        } else {
            None
        };
        if let Some(b) = bad {
            self.v(Rule::CtrattDefined, format!("CTRATT {ctratt:#x}: {b}"));
        }
        // V36
        let rp = d[102] & 3;
        if rp == 3 || (rp == 0 && vs_or_latest as i64 >= lim("vs_rpmb", 0x0002_0100)) {
            self.v(Rule::RpmbBpWriteProtection, format!("RPMBBPWPS {rp:02b} with VS {vs_or_latest:#x}"));
        }
        // V37 (static part)
        let lpa = d[261];
        if lpa & 0x80 != 0 || (lpa >> 5 & 1 != 0 && lpa >> 1 & 1 == 0) {
            self.v(Rule::LogPageAttributes, format!("LPA {lpa:#x}: bit 7 is reserved, MLPS needs CSES"));
        }
        // V38 (static part)
        let frmw = d[260];
        let nofs = frmw >> 1 & 7;
        // (NOFS is 3 bits: its upper limit of 7 cannot be exceeded)
        if frmw & 0xc0 != 0 || (nofs as i64) < lim("nofs_min", 1) {
            self.v(Rule::FirmwareSlots, format!("FRMW {frmw:#x}: reserved bits 7:6 or NOFS {nofs} outside 1 to 7"));
        }
        // V39
        let (wc, cc) = (le16(d, 266), le16(d, 268));
        if vs_or_latest >= VS_1_2 && (wc == 0 || cc == 0) {
            self.v(Rule::CompositeTemperature, format!("WCTEMP {wc:#x} CCTEMP {cc:#x}: a threshold is not reported"));
        } else if wc as i64 > lim("cctemp_wc", cc as i64) {
            self.v(Rule::CompositeTemperature, format!("WCTEMP {wc:#x} above CCTEMP {cc:#x}"));
        }
        // V40
        for (n, v) in [("ACL", d[258]), ("AERL", d[259])] {
            if (v as i64) + 1 < lim("rec_min", 4) {
                self.v(Rule::RecommendedLimits, format!("{n} {v}: {} commands, fewer than four", v as u32 + 1));
            }
        }
        // V41
        let npss = d[263] as i64;
        if npss > lim("npss_max", 31) {
            self.v(Rule::PowerStateDescriptor, format!("NPSS {npss} above 31"));
        } else if let Some(p) = psd_problem(&d[2048..2080], npss + 1, ctratt) {
            self.v(Rule::PowerStateDescriptor, format!("PSD0: {p}"));
        }
        // V42
        if let Some(p) = nqn_problem(&d[768..1024]) {
            self.v(Rule::SubsystemNqn, format!("SUBNQN: {p}"));
        }
        // V43 (static part)
        let fb = d[525] >> 1 & 3;
        if fb == 1 || (fb == 0 && vs_or_latest >= VS_1_4) {
            self.v(Rule::VolatileWriteCache, format!("VWC {:#x}: FB {fb:02b} is not defined for revision {vs_or_latest:#x}", d[525]));
        }
        // V44 (static part)
        let fna = d[524];
        if fna & 0xf0 != 0 || (fna >> 3 & 1 != 0 && fna & 3 != 0) {
            self.v(Rule::FormatAttributes, format!("FNA {fna:#x}: reserved bits 7:4 or SENS / FNS set with FNVMBS"));
        }
        // V45
        self.check_reserved(d);
        self.idn = Ident {
            known: true,
            fr: d[64..72].try_into().unwrap(),
            nofs,
            cntlid,
            oaes,
            oacs,
            lpa,
            vwc: d[525],
            fna,
            rtd3r_us: le32(d, 84),
            rtd3e_us: le32(d, 88),
            ..self.idn.clone()
        };
        self.recheck();
    }

    /// V45: reserved bits and bytes, and the fields of capabilities this controller family does not offer.
    fn check_reserved(&mut self, d: &[u8]) {
        let mut bad: Vec<String> = Vec::new();
        let mut chk = |n: &str, v: u64, mask: u64| {
            if v & mask != 0 {
                bad.push(format!("{n} {v:#x} sets the reserved bits {:#x}", v & mask));
            }
        };
        chk("CMIC", d[76] as u64, 0xf0);
        chk("BPCAP", d[102] as u64, 0xf8);
        chk("NVMSR", d[253] as u64, 0xfc);
        chk("VWCI", d[254] as u64, if d[254] >> 7 == 0 { 0x7f } else { 0 }); // VWCR is 0 while VWCRV is clear
        chk("MEC", d[255] as u64, 0xfc);
        chk("OACS", le16(d, 256) as u64, 0xc000);
        chk("AVSCC", d[264] as u64, 0xfe);
        chk("ONCS", le16(d, 520) as u64, 0xe000);
        chk("FUSES", le16(d, 522) as u64, 0xfffe);
        chk("FNA", d[524] as u64, 0xf0);
        chk("VWC", d[525] as u64, 0xf8);
        chk("ICSVSCC", d[530] as u64, 0xfe);
        chk("NWPC", d[531] as u64, 0xf8);
        chk("CDFS", le16(d, 534) as u64, 0xffe0);
        chk("SGLS", le32(d, 536) as u64, 0xffc0_00f8);
        // capabilities the controller does not offer
        chk("KAS", le16(d, 320) as u64, 0xffff);
        chk("CQT", le16(d, 386) as u64, 0xffff);
        chk("CCRL", d[1807] as u64, 0xff);
        // reserved byte ranges
        for (lo, hi) in [(108, 109), (144, 239), (359, 359), (363, 367), (424, 511), (1024, 1791), (1792, 1806), (1808, 2047)] {
            if let Some(i) = (lo..=hi).find(|&i| d[i] != 0) {
                bad.push(format!("byte {i} of the reserved range {hi}:{lo} is {:#x}", d[i]));
            }
        }
        if !bad.is_empty() {
            self.v(Rule::IdentifyReserved, bad.join("; "));
        }
    }

    // ---------------------------------------------------------------------------------------------------------------------------
    // what has to agree with the data, whichever side arrives last
    // ---------------------------------------------------------------------------------------------------------------------------

    pub(super) fn recheck(&mut self) {
        if !self.idn.known {
            return;
        }
        let i = self.idn.clone();
        let vs = i.vs.unwrap_or(VS_LATEST);
        // V37: a controller that returned the three log pages
        if i.served == 7 && (i.lpa >> 5 & 1 == 0 || i.lpa >> 1 & 1 == 0) {
            self.v(Rule::LogPageAttributes, format!("LPA {:#x} lacks MLPS or CSES although log pages 00h, 05h and 12h were returned", i.lpa));
        } else if i.served & 2 != 0 && i.lpa >> 1 & 1 == 0 {
            self.v(Rule::LogPageAttributes, format!("LPA {:#x} lacks CSES although log page 05h was returned", i.lpa));
        }
        // V43: Flush with NSID FFFFFFFFh and the Volatile Write Cache feature
        let fb = i.vwc >> 1 & 3;
        if let Some(f) = i.flush_all {
            if (fb != 0 || vs >= VS_1_4) && fb != if f { 3 } else { 2 } {
                self.v(Rule::VolatileWriteCache, format!("VWC.FB {fb:02b} while Flush with NSID FFFFFFFFh {}", if f { "succeeded" } else { "was rejected" }));
            }
        }
        if let Some(p) = i.vwcp {
            if (i.vwc & 1 != 0) != p {
                self.v(Rule::VolatileWriteCache, format!("VWC.VWCP {} while the Volatile Write Cache feature {}", i.vwc & 1, if p { "works" } else { "is rejected" }));
            }
        }
        // V44: Format NVM with NSID FFFFFFFFh
        if let Some(f) = i.format_all {
            if (i.fna >> 3 & 1 == 0) != f {
                self.v(Rule::FormatAttributes, format!("FNA.FNVMBS {} while Format NVM with NSID FFFFFFFFh {}", i.fna >> 3 & 1, if f { "succeeded" } else { "was rejected" }));
            }
        }
        // V46: Format NVM
        if let Some(f) = i.format_ok {
            if (i.oacs >> 1 & 1 != 0) != f {
                self.v(Rule::OacsFormat, format!("OACS.FNVMS {} while Format NVM {}", i.oacs >> 1 & 1, if f { "succeeded" } else { "was rejected with Invalid Command Opcode" }));
            }
        }
        self.rtd3r_check();
        self.rtd3e_check();
    }

    // ---------------------------------------------------------------------------------------------------------------------------
    // RTD3 latencies (V31, V32)
    // ---------------------------------------------------------------------------------------------------------------------------

    /// CC.EN was set at the current clock.
    pub(super) fn ident_enable(&mut self) {
        self.idn.en_at = Some(self.now);
        self.idn.rdy = Wait::default();
        self.idn.shn_at = None;
    }

    /// CC.SHN was written (`shn` the new value).
    pub(super) fn ident_shn(&mut self, shn: u32) {
        self.idn.shn_at = (shn == 1).then_some(self.now);
        self.idn.shst = Wait::default();
    }

    /// A CSTS read at the current clock. A latency violation is judged on the reads that show the wait still going, and reported when the
    /// wait ends (a controller that exceeds the whole CAP.TO window is NVME-V1 / V3 and nothing more).
    pub(super) fn ident_csts(&mut self, v: u32) {
        if let Some(at) = self.idn.en_at {
            if self.enabled() && !self.idn.rdy.finished {
                if v & csts::RDY == 0 {
                    self.idn.rdy.reads.push((self.now - at, self.now));
                } else {
                    self.idn.rdy.finished = true;
                }
                self.rtd3r_check();
            }
        }
        if let Some(at) = self.idn.shn_at {
            if !self.idn.shst.finished {
                if csts::shst(v) != 2 {
                    self.idn.shst.reads.push((self.now - at, self.now));
                } else {
                    self.idn.shst.finished = true;
                }
                self.rtd3e_check();
            }
        }
    }

    /// The window rule NVME-V1 reported the wait for CSTS.RDY.
    pub(super) fn ident_rdy_window(&mut self) {
        self.idn.rdy.skip = true;
    }

    /// The window rule NVME-V3 reported the wait for CSTS.SHST.
    pub(super) fn ident_shst_window(&mut self) {
        self.idn.shst.skip = true;
    }

    /// The first read of `w` later than `us` microseconds after the start, if the wait is over and the window rule did not report it.
    fn first_late(&self, w: &Wait, us: u32, name: &'static str) -> Option<(u64, u64)> {
        if !self.idn.known || us == 0 || !w.finished || w.skip || w.done {
            return None;
        }
        w.reads.iter().copied().find(|&(dt, _)| self.clocks_ps(dt) > lim(name, us as i64 * 1_000_000))
    }

    fn rtd3r_check(&mut self) {
        let us = self.idn.rtd3r_us;
        if let Some((dt, t)) = self.first_late(&self.idn.rdy, us, "rtd3r_ps") {
            self.idn.rdy.done = true;
            self.v_at(Rule::Rtd3Resume, t, format!("CSTS.RDY still 0 {} ps after CC.EN was set (RTD3R {us} us)", self.clocks_ps(dt)));
        }
    }

    fn rtd3e_check(&mut self) {
        let us = self.idn.rtd3e_us;
        if let Some((dt, t)) = self.first_late(&self.idn.shst, us, "rtd3e_ps") {
            self.idn.shst.done = true;
            self.v_at(Rule::Rtd3Entry, t, format!("CSTS.SHST not 10b {} ps after CC.SHN = 01b (RTD3E {us} us)", self.clocks_ps(dt)));
        }
    }

    // ---------------------------------------------------------------------------------------------------------------------------
    // lists, log pages, events
    // ---------------------------------------------------------------------------------------------------------------------------

    /// A Controller List (CNS 12h, 13h) returned for a command with `cntid` in CDW10.CNTID.
    pub(super) fn check_controller_list(&mut self, cns: u8, cntid: u16, d: &[u8]) {
        let count = le16(d, 0) as usize;
        let ids: Vec<u16> = (0..count.min(2047)).map(|k| le16(d, 2 + 2 * k)).collect();
        if count as i64 > lim("cl_max", 2047) {
            self.v(Rule::ControllerLists, format!("CNS {cns:#x}: {count} controller identifiers, at most 2,047"));
        }
        if ids.windows(2).any(|w| w[0] >= w[1]) {
            self.v(Rule::ControllerLists, format!("CNS {cns:#x}: identifiers not in ascending order: {ids:x?}"));
        }
        if self.idn.known {
            let want = self.idn.cntlid >= cntid;
            if ids.contains(&self.idn.cntlid) != want {
                self.v(Rule::ControllerLists, format!("CNS {cns:#x}, CNTID {cntid}: the list {ids:x?} {} the controller {}", if want { "lacks" } else { "names" }, self.idn.cntlid));
            }
        }
    }

    /// The Firmware Slot Information log page (512 bytes).
    pub(super) fn check_fw_slot(&mut self, d: &[u8]) {
        if !self.idn.known {
            return;
        }
        let slot = (d[0] & 7) as i64;
        if slot < lim("afi_slot_min", 1) || slot > lim("afi_slot_max", self.idn.nofs as i64) {
            self.v(Rule::FirmwareSlots, format!("AFI {:#x}: active slot {slot} with {} firmware slot(s)", d[0], self.idn.nofs));
        } else {
            let s = slot as usize;
            let frs: &[u8] = &d[8 * s..8 * s + 8];
            if frs != self.idn.fr {
                self.v(Rule::FirmwareRevisionMatch, format!("Identify Controller FR {:?}, slot {slot} of the log page {:?}", String::from_utf8_lossy(&self.idn.fr), String::from_utf8_lossy(frs)));
            }
        }
    }

    /// A Get Log Page of `lid` completed successfully.
    pub(super) fn ident_log_served(&mut self, lid: u8) {
        self.idn.served |= match lid {
            lid::SUPPORTED => 1,
            lid::CMD_EFFECTS => 2,
            lid::FEAT_EFFECTS => 4,
            _ => 0,
        };
        self.recheck();
    }

    /// The Asynchronous Event Request completion `dw0`: a Namespace Attribute Changed notice (type 2, information 0) needs OAES.NSAN
    /// and a prior Set Features Asynchronous Event Configuration with bit 8.
    pub(super) fn ident_event(&mut self, dw0: u32) {
        if dw0 & 7 != 2 || dw0 >> 8 & 0xff != 0 {
            return;
        }
        if self.idn.known && self.idn.oaes & NAN == 0 {
            self.v(Rule::OaesDefined, format!("the Namespace Attribute Changed notice was sent with OAES {:#x}: NSAN is clear", self.idn.oaes));
        }
        if self.idn.aec & NAN == 0 {
            self.v(Rule::OptionalEventEnabled, format!("the Namespace Attribute Changed notice was sent with Asynchronous Event Configuration {:#x}: bit 8 is clear", self.idn.aec));
        }
    }

    /// An Admin command `s` completed with status `st` (`flagged`: the checker found it invalid or expects an error status).
    pub(super) fn ident_admin(&mut self, s: &Sqe, st: Status, flagged: bool) {
        let ok = st == Status::SUCCESS;
        match s.opc {
            aop::SET_FEATURES | aop::GET_FEATURES => {
                let f = s.cdw10 as u8;
                if f == fid::VOLATILE_WC && !flagged {
                    if ok {
                        self.idn.vwcp = Some(true);
                    } else if st == Status::INVALID_FIELD {
                        self.idn.vwcp = Some(false);
                    }
                }
                if f == fid::ASYNC_EVENT_CFG && s.opc == aop::SET_FEATURES && ok {
                    self.idn.aec = s.cdw11;
                }
            }
            aop::FORMAT_NVM if !flagged => {
                if ok {
                    self.idn.format_ok = Some(true);
                } else if st == Status::INVALID_OPCODE {
                    self.idn.format_ok = Some(false);
                }
                if s.nsid == 0xffff_ffff {
                    if ok {
                        self.idn.format_all = Some(true);
                    } else if st == Status::INVALID_NS_OR_FORMAT {
                        self.idn.format_all = Some(false);
                    }
                }
            }
            _ => {}
        }
        self.recheck();
    }

    /// An I/O Flush completed (`flagged` as above).
    pub(super) fn ident_flush(&mut self, s: &Sqe, st: Status, flagged: bool) {
        if s.nsid != 0xffff_ffff || flagged {
            return;
        }
        if st == Status::SUCCESS {
            self.idn.flush_all = Some(true);
        } else if st == Status::INVALID_NS_OR_FORMAT {
            self.idn.flush_all = Some(false);
        }
        self.recheck();
    }

    /// Is the failure of the Admin command `s` with `st` one a controller may legitimately return (V43, V44 or V46 judges it instead
    /// of NVME-V10)?
    pub(super) fn ident_admin_rejection(s: &Sqe, st: Status) -> bool {
        match s.opc {
            aop::FORMAT_NVM => st == Status::INVALID_OPCODE || (s.nsid == 0xffff_ffff && st == Status::INVALID_NS_OR_FORMAT),
            aop::SET_FEATURES | aop::GET_FEATURES => s.cdw10 as u8 == fid::VOLATILE_WC && st == Status::INVALID_FIELD,
            _ => false,
        }
    }
}
