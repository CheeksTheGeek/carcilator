// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Scenarios and the fault table of the end-to-end runs: each fault is one defect of the host, the device, the Phy or the wire that exactly one
//! rule of the checker must report (`tests/faults.rs` runs them on [`Session`]; the Carcilator partner runs the same table with `+SATA_FAULT=<name>`).

use crate::checker::CheckCfg;
use crate::code::Dword;
use crate::device::{DevCfg, DevFaults, Device};
use crate::endpoint::{Endpoint, Pins, Session};
use crate::fis::*;
use crate::host::{Cmd, Host, HostFaults};
use crate::link::LinkCfg;
use crate::oob::*;
use crate::phy::PhyCfg;
use crate::Ps;

/// Mix a sweep seed into an odd xorshift seed: distinct sweep seeds give distinct generator seeds (`seed | 1` alone maps 2 and 3 to the same value).
pub fn mix_seed(s: u32) -> u32 {
    let mut x = s.wrapping_mul(0x9E37_79B1);
    x ^= x >> 15;
    x = x.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    x | 1
}

/// Time the power management handshake has to complete before the wake request (ps).
pub const PM_SETTLE: Ps = 200_000_000;

/// The wire hook: `(time, direction index, pins)`.
pub type Wire = fn(Ps, usize, &mut Pins);

/// One scenario.
#[derive(Clone)]
pub struct Scn {
    pub hphy: PhyCfg,
    pub dphy: PhyCfg,
    pub hlink: LinkCfg,
    pub dev: DevCfg,
    pub hf: HostFaults,
    pub df: DevFaults,
    pub check: CheckCfg,
    /// SET FEATURES 02h (auto-activate) and 01h (non-zero offsets) are enabled by the program.
    pub auto: bool,
    pub nz: bool,
    /// The program of the host (None: the standard one).
    pub cmds: Option<Vec<Cmd>>,
    pub run_ps: Ps,
    pub dev_reset_until: Ps,
    /// Ask for Partial at the end of the program (Slumber when `pm_slumber`).
    pub pm: bool,
    pub pm_slumber: bool,
    /// Ask at time 0, before the device signature (P3).
    pub pm_early: bool,
    /// Wake request 200 us after the power management request: 0 none, 1 the host, 2 the device; the run goes on `wake_tail` after it.
    pub wake: u8,
    pub wake_tail: Ps,
    /// The host asserts DEVSLP at the end of the program for this long (8.5.1.1), then negates it and the run goes on `devslp_tail`.
    pub devslp: Option<Ps>,
    pub devslp_tail: Ps,
    pub wire: Option<Wire>,
    pub seed: u32,
}

impl Scn {
    pub fn new() -> Scn {
        let mut dev = DevCfg::new();
        dev.link.host = false;
        Scn {
            hphy: PhyCfg::new(Speed::G3),
            dphy: PhyCfg::new(Speed::G3),
            hlink: LinkCfg::new(true),
            dev,
            hf: HostFaults::default(),
            df: DevFaults::default(),
            check: CheckCfg::default(),
            auto: true,
            nz: true,
            cmds: None,
            run_ps: 2_500_000_000,
            dev_reset_until: 4_000_000,
            pm: false,
            pm_slumber: false,
            pm_early: false,
            wake: 0,
            wake_tail: 0,
            devslp: None,
            devslp_tail: 0,
            wire: None,
            seed: 1,
        }
    }

    /// The standard program: IDENTIFY, SET FEATURES, DMA write and read, NCQ writes and reads, FLUSH, PIO write and read.
    pub fn program(&self) -> Vec<Cmd> {
        if let Some(c) = &self.cmds {
            return c.clone();
        }
        let mut v = vec![Cmd::Identify];
        if self.auto {
            v.push(Cmd::SetFeatures { feat: 0x10, code: 2 });
        }
        if self.nz {
            v.push(Cmd::SetFeatures { feat: 0x10, code: 1 });
        }
        v.push(Cmd::WriteDma { lba: 64, n: 4, addr: 0x1000 });
        v.push(Cmd::ReadDma { lba: 64, n: 4, addr: 0x4000 });
        for t in 0..3u8 {
            v.push(Cmd::WriteNcq { tag: t, lba: 200 + 8 * u64::from(t), n: 2, addr: 0x1000 });
        }
        for t in 0..3u8 {
            v.push(Cmd::ReadNcq { tag: t + 8, lba: 200 + 8 * u64::from(t), n: 2, addr: 0x10000 + 0x1000 * u64::from(t) });
        }
        v.push(Cmd::Flush);
        v.push(Cmd::WritePio { lba: 300, data: (0..1024u32).map(|i| (i * 5) as u8).collect() });
        v.push(Cmd::ReadPio { lba: 300, n: 2 });
        v
    }

    pub fn session(&self) -> Session {
        let mut hl = self.hlink;
        hl.seed = mix_seed(self.seed);
        let mut dc = self.dev;
        dc.link.seed = mix_seed(self.seed.wrapping_add(1000));
        dc.seed = mix_seed(self.seed.wrapping_add(2000));
        dc.link.host = false;
        let mut dev = Device::new(dc);
        dev.faults = self.df;
        let mut host = Host::new(hl);
        host.faults = self.hf;
        host.depth = dc.depth;
        for (i, b) in host.mem.iter_mut().take(1 << 16).enumerate() {
            *b = (i as u32).wrapping_mul(97).wrapping_add(i as u32 >> 8) as u8;
        }
        let mut he = Endpoint::host(self.hphy, host);
        let mut de = Endpoint::device(self.dphy, dev);
        he.reset_until = 0;
        de.reset_until = self.dev_reset_until;
        let mut s = Session::new(he, de, self.check);
        s.wire = self.wire;
        for c in self.program() {
            s.host.host_mut().unwrap().issue(c);
        }
        s
    }

    /// Run the scenario to its end and finish the checker.
    pub fn run(&self) -> Session {
        self.run_traced(false)
    }

    /// As `run`, recording the primitives of both directions in `session.tap.trace` when asked.
    pub fn run_traced(&self, trace: bool) -> Session {
        let mut s = self.session();
        if trace {
            s.tap.trace = Some(vec![]);
        }
        if self.pm_early {
            s.host.host_mut().unwrap().request_pm(self.pm_slumber);
        }
        if self.pm {
            s.run_until(self.run_ps);
            s.host.host_mut().unwrap().request_pm(self.pm_slumber);
            let end = s.now + PM_SETTLE;
            s.run_until(end);
            if let Some(hold) = self.devslp {
                // DEVSLP asserted in Partial / Slumber
                s.set_devslp(true);
                let end = s.now + hold;
                s.run_until(end);
                s.set_devslp(false);
                let end = s.now + self.devslp_tail;
                s.run_until(end);
            }
            match self.wake {
                1 => s.host.wake(),
                2 => s.dev.wake(),
                _ => {}
            }
            let end = s.now + self.wake_tail;
            s.run_until(end);
        } else if let Some(hold) = self.devslp {
            s.run_until(self.run_ps);
            s.set_devslp(true);
            let end = s.now + hold;
            s.run_until(end);
            s.set_devslp(false);
            let end = s.now + self.devslp_tail;
            s.run_until(end);
        } else {
            s.run_until(self.run_ps);
        }
        s.finish();
        s
    }
}

impl Default for Scn {
    fn default() -> Self {
        Scn::new()
    }
}

/// A defect and the rule it must trigger.
pub struct Fault {
    pub name: &'static str,
    /// The rule ID (`SATA-O1`).
    pub rule: &'static str,
    /// Where the defect sits: `phy`, `link`, `host`, `device` or `wire`.
    pub side: &'static str,
    pub apply: fn(&mut Scn),
}

/// Hold time of DEVSLP in the runs that need it asserted for longer than MDAT (10 ms): 20 ms.
const MDAT_HOLD: Ps = 20_000_000_000;
/// A shorter hold (12 ms, above MDAT) for the faults whose run must end inside the testbench watchdog (RUN_US + 60 ms).
const DS_HOLD: Ps = 12_000_000_000;

/// IDENTIFY, enable Device Sleep (SET FEATURES 10h Count 09h), a command: the program of the Device Sleep runs.
fn ds_cmds() -> Vec<Cmd> {
    vec![Cmd::Identify, Cmd::SetFeatures { feat: 0x10, code: 9 }, Cmd::Flush]
}

/// INQUIRY (12h) of an ATAPI device: 36 bytes back.
fn packet_inquiry() -> Cmd {
    let mut cdb = [0u8; 12];
    cdb[0] = 0x12;
    cdb[4] = 36;
    Cmd::Packet { cdb, len: 36 }
}

fn vendor_long() -> Vec<u32> {
    let mut v = vec![0xC7u32];
    v.extend((1..2100u32).map(|i| i * 0x0101_0101));
    v
}

/// An invalid neutral 10-bit code (found once).
fn invalid_code() -> u16 {
    use crate::code::*;
    for v in 0..1024u16 {
        if v.count_ones() != 6 {
            continue;
        }
        let a = Dec { rd: false }.char(v);
        let b = Dec { rd: true }.char(v);
        if a == Err(DecErr::InvalidCode) && b == Err(DecErr::InvalidCode) {
            return v;
        }
    }
    0
}

thread_local! {
    /// The wire hooks corrupt one Dword per run: the time of the Dword they changed.
    static HIT: std::cell::Cell<Ps> = const { std::cell::Cell::new(0) };
}

/// The first Dword of the device after 5 ms that starts with K28.3 (a primitive).
fn first_primitive_after(t: Ps, i: usize, p: &Pins) -> bool {
    i == 1 && p.dwv && p.mode == 3 && t > 1_200_000_000 && (p.sym[0] == crate::tables::K28_3[0] || p.sym[0] == crate::tables::K28_3[1]) && HIT.with(|h| h.get() == 0 || h.get() == t)
}

fn wire_e1(t: Ps, i: usize, p: &mut Pins) {
    if first_primitive_after(t, i, p) {
        HIT.with(|h| h.set(t));
        // an invalid code with the disparity effect of D21.4 (six ones), which the SYNCP Dword has in byte 1
        p.sym[1] = invalid_code();
    }
}

/// K28.3 in byte 1 and 2 of the Dword (valid codes, an even number of control characters so the disparity stays right).
fn wire_e2(t: Ps, i: usize, p: &mut Pins) {
    if first_primitive_after(t, i, p) {
        HIT.with(|h| h.set(t));
        // SYNCP is K28.3 D21.4 D21.5 D21.5: D21.4 and K28.3 both invert the running disparity, so K28.3 for byte 1 keeps it
        p.sym[1] = !p.sym[0] & 0x3FF;
    }
}

/// The fault table.
pub const FAULTS: &[Fault] = &[
    // ---- O: OOB, phy ----
    Fault { name: "BurstLong", rule: "SATA-O1", side: "phy", apply: |s| s.hphy.burst = 112_000 },
    Fault { name: "ResetGapLong", rule: "SATA-O2", side: "phy", apply: |s| s.hphy.reset_gap = 333_000 },
    Fault { name: "WakeGapLong", rule: "SATA-O3", side: "phy", apply: |s| s.hphy.wake_gap = 111_000 },
    Fault { name: "FiveBursts", rule: "SATA-O4", side: "phy", apply: |s| s.hphy.bursts = 5 },
    Fault { name: "ActiveAfterReset", rule: "SATA-O5", side: "phy", apply: |s| s.hphy.junk_after_reset = true },
    Fault { name: "AlignTooSoon", rule: "SATA-O6", side: "phy", apply: |s| s.dphy.early_align = true },
    Fault { name: "AlignTooLate", rule: "SATA-O7", side: "phy", apply: |s| s.dphy.start_delay = 100_000 },
    Fault { name: "ComInitLate", rule: "SATA-O8", side: "phy", apply: |s| {
        s.dphy.cominit_delay = 12_000_000_000;
        s.run_ps = 30_000_000_000;
    } },
    Fault { name: "D102Late", rule: "SATA-O9", side: "phy", apply: |s| s.hphy.start_delay = 600_000 },
    Fault { name: "AlignDwellShort", rule: "SATA-O10", side: "phy", apply: |s| {
        s.hphy.max = Speed::G1;
        s.dphy.align_dwell = 40_000_000;
    } },
    Fault { name: "HostRestartsEarly", rule: "SATA-O11", side: "phy", apply: |s| {
        s.hphy.max = Speed::G1;
        s.hphy.align_wait = 500_000_000;
        s.dphy.align_dwell = 2_000_000_000;
        s.run_ps = 4_000_000_000;
    } },
    Fault { name: "SpeedSkipped", rule: "SATA-O12", side: "phy", apply: |s| {
        s.hphy.max = Speed::G1;
        s.dphy.skip_speed = true;
    } },
    // ---- E ----
    Fault { name: "InvalidCode", rule: "SATA-E1", side: "wire", apply: |s| s.wire = Some(wire_e1) },
    Fault { name: "ControlInByte1", rule: "SATA-E2", side: "wire", apply: |s| s.wire = Some(wire_e2) },
    Fault { name: "BadCrc", rule: "SATA-E3", side: "link", apply: |s| s.hlink.f.crc_xor = 0x10 },
    Fault { name: "FrameTooLong", rule: "SATA-E4", side: "host", apply: |s| s.cmds = Some(vec![Cmd::Fis(vendor_long())]) },
    Fault { name: "SingleAlign", rule: "SATA-E5", side: "link", apply: |s| s.hlink.f.align_odd = true },
    Fault { name: "AlignLate", rule: "SATA-E6", side: "link", apply: |s| s.hlink.align_interval = 300 },
    Fault { name: "ContAfterOne", rule: "SATA-E7", side: "link", apply: |s| {
        s.hlink.cont = true;
        s.hlink.f.cont_repeat = 2;
    } },
    Fault { name: "ContAfterPmnak", rule: "SATA-E8", side: "link", apply: |s| {
        s.dev.link.pm_enabled = false;
        s.dev.link.cont = true;
        s.dev.link.f.cont_any = true;
        s.pm = true;
        s.cmds = Some(vec![Cmd::Flush]);
        s.run_ps = 6_000_000_000;
    } },
    Fault { name: "ContAtStartup", rule: "SATA-E9", side: "link", apply: |s| {
        s.hlink.cont = true;
        s.hlink.f.cont_no_guard = true;
    } },
    // ---- L ----
    Fault { name: "SofWithoutRrdy", rule: "SATA-L1", side: "link", apply: |s| s.hlink.f.no_rrdy_wait = true },
    Fault { name: "SofWithoutXrdy", rule: "SATA-L2", side: "link", apply: |s| s.hlink.f.skip_xrdy = true },
    Fault { name: "DataInIdle", rule: "SATA-L3", side: "link", apply: |s| s.hlink.f.stray_data = 300 },
    Fault { name: "HoldNotAnswered", rule: "SATA-L4", side: "link", apply: |s| {
        s.dev.link.f.no_holda = true;
        s.hlink.rx_stall = 90;
        s.cmds = Some(vec![Cmd::Identify, Cmd::ReadDma { lba: 0, n: 16, addr: 0x4000 }]);
    } },
    Fault { name: "NoCrcOneDwordFis", rule: "SATA-L5", side: "link", apply: |s| {
        s.dev.link.f.no_crc = true;
        s.cmds = Some(vec![Cmd::WriteDma { lba: 0, n: 2, addr: 0x1000 }]);
    } },
    Fault { name: "NoWtrm", rule: "SATA-L6", side: "link", apply: |s| s.dev.link.f.no_wtrm = true },
    Fault { name: "StatusAlwaysOk", rule: "SATA-L7", side: "link", apply: |s| {
        s.hlink.f.crc_xor = 0x10;
        s.dev.link.f.status_ok = true;
        s.check.inject_crc = true;
    } },
    Fault { name: "WtrmAfterStatus", rule: "SATA-L8", side: "link", apply: |s| s.dev.link.f.wtrm_extra = 14 },
    Fault { name: "EscapeIgnored", rule: "SATA-L9", side: "link", apply: |s| {
        s.hlink.f.escape_at = 10;
        s.dev.link.f.ignore_escape = true;
        s.cmds = Some(vec![Cmd::Identify]);
    } },
    Fault { name: "ReceiverPrimitiveInIdle", rule: "SATA-L10", side: "link", apply: |s| s.hlink.f.idle_prim = true },
    // ---- P ----
    Fault { name: "ThreePmack", rule: "SATA-P1", side: "link", apply: |s| {
        s.dev.link.pmack_count = 3;
        s.pm = true;
        s.cmds = Some(vec![Cmd::Flush]);
        s.run_ps = 6_000_000_000;
    } },
    Fault { name: "PmAckWithoutAccept", rule: "SATA-P2", side: "link", apply: |s| {
        s.check.pm_accept = false;
        s.pm = true;
        s.cmds = Some(vec![Cmd::Flush]);
        s.run_ps = 6_000_000_000;
    } },
    Fault { name: "PmBeforeSignature", rule: "SATA-P3", side: "host", apply: |s| {
        s.hf.pm_before_sig = true;
        s.pm_early = true;
        s.cmds = Some(vec![Cmd::Flush]);
    } },
    Fault { name: "SlowPartialExit", rule: "SATA-P4", side: "phy", apply: |s| {
        s.dphy.exit_partial = 30_000_000;
        s.pm = true;
        s.wake = 1;
        s.wake_tail = 3_000_000_000;
        s.cmds = Some(vec![Cmd::Flush]);
        s.run_ps = 6_000_000_000;
    } },
    Fault { name: "SlowSlumberExit", rule: "SATA-P5", side: "phy", apply: |s| {
        s.dphy.exit_slumber = 15_000_000_000;
        s.pm = true;
        s.pm_slumber = true;
        s.wake = 1;
        s.wake_tail = 30_000_000_000;
        s.cmds = Some(vec![Cmd::Flush]);
        s.run_ps = 6_000_000_000;
    } },
    Fault { name: "DevslpTooShort", rule: "SATA-P6", side: "host", apply: |s| {
        s.devslp = Some(5_000_000_000);
        s.devslp_tail = 40_000_000_000;
        s.cmds = Some(ds_cmds());
        s.run_ps = 6_000_000_000;
    } },
    Fault { name: "HostWakeInDevslp", rule: "SATA-P7", side: "phy", apply: |s| {
        s.hphy.wake_in_devslp = true;
        s.devslp = Some(MDAT_HOLD);
        s.devslp_tail = 30_000_000_000;
        s.cmds = Some(ds_cmds());
        s.run_ps = 6_000_000_000;
    } },
    Fault { name: "HostLinkInDevslp", rule: "SATA-P7", side: "phy", apply: |s| {
        s.hphy.keep_link_in_devslp = true;
        s.devslp = Some(DS_HOLD);
        s.devslp_tail = 30_000_000_000;
        s.cmds = Some(ds_cmds());
        s.run_ps = 6_000_000_000;
    } },
    Fault { name: "DevslpExitLate", rule: "SATA-P8", side: "phy", apply: |s| {
        s.dphy.exit_devsleep = 25_000_000_000;
        s.devslp = Some(DS_HOLD);
        s.devslp_tail = 32_000_000_000;
        s.cmds = Some(ds_cmds());
        s.run_ps = 6_000_000_000;
    } },
    Fault { name: "DevslpNotEnabled", rule: "SATA-P9", side: "phy", apply: |s| {
        s.dphy.devslp_ignores_enable = true;
        s.devslp = Some(DS_HOLD);
        s.devslp_tail = 30_000_000_000;
        s.cmds = Some(vec![Cmd::Identify, Cmd::Flush]);
        s.run_ps = 6_000_000_000;
    } },
    Fault { name: "DevslpDeaf", rule: "SATA-P9", side: "phy", apply: |s| {
        s.dphy.devslp_deaf = true;
        s.devslp = Some(DS_HOLD);
        s.devslp_tail = 30_000_000_000;
        s.cmds = Some(ds_cmds());
        s.run_ps = 6_000_000_000;
    } },
    Fault { name: "DevslpReducedReturn", rule: "SATA-P10", side: "phy", apply: |s| {
        s.dev.devsleep_reduced = true;
        s.pm = true;
        s.devslp = Some(DS_HOLD);
        s.devslp_tail = 35_000_000_000;
        s.cmds = Some(ds_cmds());
        s.run_ps = 6_000_000_000;
    } },
    Fault { name: "DevsleepWordClear", rule: "SATA-D9", side: "device", apply: |s| {
        s.df.id_ds_word79_clear = true;
        s.cmds = Some(vec![Cmd::Identify, Cmd::SetFeatures { feat: 0x10, code: 9 }, Cmd::Identify]);
    } },
    Fault { name: "DevsleepEnableUnsupported", rule: "SATA-D10", side: "device", apply: |s| {
        s.dev.devsleep = false;
        s.df.ds_enable_unsupported_ok = true;
        s.cmds = Some(vec![Cmd::Identify, Cmd::SetFeatures { feat: 0x10, code: 9 }, Cmd::Flush]);
    } },
    Fault { name: "DevsleepReducedNoSupport", rule: "SATA-D11", side: "device", apply: |s| {
        s.dev.devsleep = false;
        s.dev.devsleep_reduced = true;
        s.cmds = Some(vec![Cmd::Identify]);
    } },
    Fault { name: "WakeAtWrongSpeed", rule: "SATA-O13", side: "phy", apply: |s| {
        s.hphy = PhyCfg::new(Speed::G2);
        s.dphy.wake_speed_max = true;
        s.pm = true;
        s.wake = 1;
        s.wake_tail = 3_000_000_000;
        s.cmds = Some(vec![Cmd::Flush]);
        s.run_ps = 6_000_000_000;
    } },
    // ---- T ----
    Fault { name: "UnknownFis", rule: "SATA-T1", side: "device", apply: |s| {
        s.df.unknown_fis = true;
        s.cmds = Some(vec![Cmd::Flush]);
    } },
    Fault { name: "ShortRegisterFis", rule: "SATA-T2", side: "device", apply: |s| {
        s.df.reg_bad_len = true;
        s.cmds = Some(vec![Cmd::Flush]);
    } },
    Fault { name: "ReservedBitSet", rule: "SATA-T3", side: "device", apply: |s| {
        s.df.reg_reserved = true;
        s.cmds = Some(vec![Cmd::Flush]);
    } },
    Fault { name: "WrongDirectionFis", rule: "SATA-T4", side: "device", apply: |s| {
        s.df.wrong_dir_fis = true;
        s.cmds = Some(vec![Cmd::Flush]);
    } },
    Fault { name: "PmPortSet", rule: "SATA-T5", side: "device", apply: |s| {
        s.df.reg_pm_port = true;
        s.cmds = Some(vec![Cmd::Flush]);
    } },
    Fault { name: "DataFisTooBig", rule: "SATA-T6", side: "device", apply: |s| {
        s.df.data_too_long = true;
        s.cmds = Some(vec![Cmd::ReadDma { lba: 0, n: 2, addr: 0x4000 }]);
    } },
    Fault { name: "OffsetNotAligned", rule: "SATA-T7", side: "device", apply: |s| s.df.dma_setup_bad_offset = true },
    Fault { name: "BistFlagsConflict", rule: "SATA-T8", side: "host", apply: |s| {
        s.cmds = Some(vec![Cmd::Fis(Fis::Bist(Bist { pm: 0, pattern: Bist::F | Bist::L, data1: 0, data2: 0 }).dwords())]);
    } },
    Fault { name: "AutoActivateUnasked", rule: "SATA-T9", side: "device", apply: |s| {
        s.df.auto_act_unasked = true;
        s.auto = false;
    } },
    Fault { name: "OffsetUnasked", rule: "SATA-T10", side: "device", apply: |s| {
        s.df.nz_offset_unasked = true;
        s.nz = false;
    } },
    Fault { name: "DataWithoutContext", rule: "SATA-T11", side: "device", apply: |s| {
        s.df.data_without_context = true;
        s.cmds = Some(vec![Cmd::ReadDma { lba: 0, n: 2, addr: 0x4000 }]);
    } },
    Fault { name: "PioCountWrong", rule: "SATA-T12", side: "device", apply: |s| {
        s.df.pio_setup_wrong_count = true;
        s.cmds = Some(vec![Cmd::ReadPio { lba: 0, n: 1 }]);
    } },
    Fault { name: "FisInDataPhase", rule: "SATA-T13", side: "host", apply: |s| s.hf.fis_in_fpdma = true },
    Fault { name: "CommandWhileBusy", rule: "SATA-T14", side: "host", apply: |s| {
        s.hf.cmd_while_busy = true;
        s.dev.latency = 3000;
        s.cmds = Some(vec![Cmd::Flush, Cmd::Flush]);
    } },
    Fault { name: "CrcErrorStatusWrong", rule: "SATA-T15", side: "device", apply: |s| {
        s.hlink.f.crc_xor = 0x10;
        s.hlink.f.crc_data_only = true;
        s.df.bad_crc_status = true;
        s.check.inject_crc = true;
        s.cmds = Some(vec![Cmd::WriteDma { lba: 0, n: 2, addr: 0x1000 }]);
    } },
    // ---- C ----
    Fault { name: "PioOutFirstIrq", rule: "SATA-C3", side: "device", apply: |s| {
        s.df.pio_out_first_irq = true;
        s.cmds = Some(vec![Cmd::WritePio { lba: 0, data: vec![0x5A; 1024] }]);
    } },
    Fault { name: "SignatureBeforeClear", rule: "SATA-C11", side: "device", apply: |s| {
        s.df.sig_before_clear = true;
        s.cmds = Some(vec![Cmd::Flush, Cmd::SoftReset, Cmd::Flush]);
    } },
    Fault { name: "PacketCountWrong", rule: "SATA-C13", side: "device", apply: |s| {
        s.df.packet_count_wrong = true;
        s.dev.packet = true;
        s.cmds = Some(vec![packet_inquiry()]);
    } },    Fault { name: "NonDataNoInterrupt", rule: "SATA-C1", side: "device", apply: |s| {
        s.df.nondata_no_irq = true;
        s.cmds = Some(vec![Cmd::Flush]);
    } },
    Fault { name: "PioInNoInterrupt", rule: "SATA-C2", side: "device", apply: |s| {
        s.df.pio_in_no_irq = true;
        s.cmds = Some(vec![Cmd::ReadPio { lba: 0, n: 2 }]);
    } },
    Fault { name: "DmaInNoInterrupt", rule: "SATA-C4", side: "device", apply: |s| {
        s.df.dma_in_no_irq = true;
        s.cmds = Some(vec![Cmd::ReadDma { lba: 0, n: 2, addr: 0x4000 }]);
    } },
    Fault { name: "DmaOutNoInterrupt", rule: "SATA-C5", side: "device", apply: |s| {
        s.df.dma_out_no_irq = true;
        s.cmds = Some(vec![Cmd::WriteDma { lba: 0, n: 2, addr: 0x1000 }]);
    } },
    Fault { name: "NcqAckInterrupt", rule: "SATA-C6", side: "device", apply: |s| s.df.ncq_irq_clear = true },
    Fault { name: "NcqTagReused", rule: "SATA-C7", side: "host", apply: |s| {
        s.hf.ncq_dup_tag = true;
        s.dev.latency = 3000;
    } },
    Fault { name: "NcqSetupWrongBuffer", rule: "SATA-C8", side: "device", apply: |s| s.df.ncq_setup_bad_buf = true },
    Fault { name: "NcqStatusStrayTag", rule: "SATA-C9", side: "device", apply: |s| s.df.sdb_stray_act = true },
    Fault { name: "NcqReadAutoActivate", rule: "SATA-C14", side: "device", apply: |s| s.df.ncq_read_auto = true },
    Fault { name: "NcqSetupZeroCount", rule: "SATA-C15", side: "device", apply: |s| s.df.ncq_read_zero_count = true },
    Fault { name: "NcqNoLogRead", rule: "SATA-C10", side: "host", apply: |s| {
        s.hf.cmd_before_log = true;
        s.cmds = Some(vec![Cmd::ReadNcq { tag: 1, lba: 100_000, n: 1, addr: 0x4000 }, Cmd::Flush]);
    } },
    Fault { name: "SignatureWrong", rule: "SATA-C12", side: "device", apply: |s| s.df.sig_wrong = true },
    // ---- D ----
    Fault { name: "IdWord76Bit0", rule: "SATA-D1", side: "device", apply: |s| {
        s.df.id_bad_word76 = true;
        s.cmds = Some(vec![Cmd::Identify]);
    } },
    Fault { name: "IdQueueDepth32", rule: "SATA-D2", side: "device", apply: |s| {
        s.df.id_bad_word75 = true;
        s.cmds = Some(vec![Cmd::Identify]);
    } },
    Fault { name: "IdMajorRevision", rule: "SATA-D3", side: "device", apply: |s| {
        s.df.id_bad_word222 = true;
        s.cmds = Some(vec![Cmd::Identify]);
    } },
    Fault { name: "IdUdmaModes", rule: "SATA-D4", side: "device", apply: |s| {
        s.df.id_bad_word88 = true;
        s.cmds = Some(vec![Cmd::Identify]);
    } },
    Fault { name: "IdHardwareConfig", rule: "SATA-D5", side: "device", apply: |s| {
        s.df.id_bad_word93 = true;
        s.cmds = Some(vec![Cmd::Identify]);
    } },
    Fault { name: "IdEnabledNotSupported", rule: "SATA-D6", side: "device", apply: |s| {
        s.df.id_word79_extra = true;
        s.cmds = Some(vec![Cmd::Identify]);
    } },
    Fault { name: "SetFeaturesBadCount", rule: "SATA-D7", side: "host", apply: |s| {
        s.hf.setfeat_bad_code = true;
        s.cmds = Some(vec![Cmd::SetFeatures { feat: 0x10, code: 2 }]);
    } },
    Fault { name: "IdSpeedWrong", rule: "SATA-D8", side: "device", apply: |s| {
        s.df.id_bad_speed = true;
        s.cmds = Some(vec![Cmd::Identify]);
    } },
];

/// Apply a fault by name.
pub fn scenario_with(name: &str) -> Option<Scn> {
    let f = FAULTS.iter().find(|f| f.name == name)?;
    let mut s = Scn::new();
    (f.apply)(&mut s);
    Some(s)
}

/// Make a Dword out of a K28.3 character pair for tests of the wire hooks (kept for the doc tests of E2).
pub fn k_dword() -> Dword {
    Dword { v: 0x0000_7C7C, k: 0b0011 }
}
