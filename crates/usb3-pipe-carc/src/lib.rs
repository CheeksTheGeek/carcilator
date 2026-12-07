// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `usb3` host controller behind the `usb3-pipe` PHY as a Carcilator foreign module.
//!
//! `Usb3PipeHost` is CLOCKED (`carc_clock = "pclk"`): on each rising edge of PCLK it takes the MAC's PIPE signals (the user's device-controller RTL), steps the PHY model,
//! decodes what the PHY puts on the line for the host model, steps the host (enumeration over the default control pipe, bulk loopback, U1 / U2 entry and exit, ITPs) and
//! encodes the host's line output for the PHY. The link checker (`usb3::checker`) watches both directions of the line, the PIPE checker (`usb3_pipe::checker`) the
//! PIPE pins. PCLK is an input the testbench generates ("defined here": a real PHY drives it); one PCLK is one symbol time (2 ns, 500 MHz class, 8-bit PIPE; 825 ps at 10 GT/s, the testbench follows the `phy_g2` output).
//!
//! Parameters: `ADDR` (device address the host assigns), `SEED`, `TSEQ_SETS` (TSEQ ordered sets in Polling.RxEQ, spec 65536), `QUIET` (Rx.Detect.Quiet in cycles, spec 6000000),
//! `UX` (1: run the U1 / U2 phase after the bulk transfers), `NEG` / `HCAP2` (the host negotiates SuperSpeedPlus: SCD / LBPM, Gen 2x1 capable unless `HCAP2` is 0). Plusargs: `+USB3_SIZES=1,64,1024,3000` (bulk loopback sizes), `+USB3_SEED=n`, `+USB3_SETTLE=n` (cycles to run
//! after the first violation before ending a fault run, default 20000), `+USB3_QUIET` (do not print each violation), `+USB3_NOUX`. Host-side knobs of the power management / reset / training
//! work (docs/ref/usb3/README.md 7.20 .. 7.24): `+USB3_NOLPMA` (the host enters Ux without sending the LPMA), `+USB3_U3FAULT=1 / 2` (the host ignores the LAU of its U3 requests / and does not stop
//! after three failures), `+USB3_NOUXTIMER` and `+USB3_UXEXIT=us` (the host ignores Ux_EXIT_TIMER; the timer of host and checker in microseconds), `+USB3_HOSTPOL=m` (the host's receive pair of
//! lane 0 / 1 is swapped on the board), `+USB3_NOSCR` (the host is directed to disable scrambling, Gen 2), `+USB3_LOOPREC` (the loopback master goes to Loopback from Recovery),
//! `+USB3_PHYFAULT=5` (one bit of an unencoded compliance pattern is inverted). Counters in the PASS line: `hpol scr_off`.
//!
//! Output lines: `USB3 VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>` and `PIPE VIOLATION [..] ...` per violation (at most 40 printed per checker);
//! at the end `USB3 E2E PASS [<instance>] <counters>` or `USB3 E2E FAIL [<instance>]: <reason>` followed by `USB3 RULES [<instance>] <sorted ids>`, then `$finish`.
//! Every output is set on every evaluation (docs/ref/carcilator-findings.md 6); an `X` on a PIPE input is treated as Reset# asserted.

use carcilator_rt::foreign::{Foreign, Init, Io};
use std::collections::VecDeque;
use usb3::checker::{CheckCfg, Checker, Encoder, LineItem};
use usb3::code::{Dec, Rd, SUB, decode};
use usb3::hdr::NOTIF_FUNCTION_WAKE;
use usb3::hub::{BH_PORT_RESET, C_BH_PORT_RESET, PC_BH_RESET, PORT_U1_TIMEOUT, PORT_U2_TIMEOUT, C_PORT_CONNECTION, C_PORT_LINK_STATE, C_PORT_RESET, Hub, PC_CONNECTION, PC_LINK_STATE, PC_RESET, PORT_LINK_STATE, PORT_POWER, PORT_RESET, PS_CONNECTION, PS_ENABLE, PS_POWER, hub_descriptor, hub_device_descriptor};
use usb3::mac::{Fault, G2_TICK_PS, Item, L, LbCmd, TICK_PS, Timing, Ux};
use usb3::proto::{EP_ISO, EP_ISO_OUT, EP_STREAM, EP_STREAM_OUT, Host, ISO_MPS, Job};
use usb3::ess::{EssChecker, Ev as EssEv, Kind as EssKind};
use usb3::otg3::{Ev as OtgEv, OtgRule, RspChecker, check_otg_descriptor};
use usb3::retimer::{Observer, ReTimer, RetimerChecker, RtFault, RtMode};
use usb3::sym::Sym;
use bridge::{Phy, Phy2, PipeChecker, split_lanes};
use usb3::hubchk::{HubCfg, HubChecker, HubEv};
use usb3_pipe::phy::{PhyFault, PhyTiming};
use usb3_pipe::pipe::{MacSigs, PhySigs};

/// wHubDelay of the RTL hub's descriptor (10.15.2.1): the delay it reports for forwarding header packets (README 7.47: measured and checked against tHubDelay, 400 ns).
const RTL_HUB_DELAY_NS: u16 = 400;

/// What a hub adds to the response time seen above it (ns, defined here from Table 10-19): tHubDelay (400 ns) for the request and for the response, and the header packet time (40 ns) by which
/// a payload that follows its forwarded header is later than at the sender (README 7.47). The link checkers use this times the hubs below the link instead of a fixed allowance.
const HUB_RESP_EXTRA_NS: u64 = 2 * 400 + 40;

/// Links (a PHY pair, a link checker and two PIPE checkers each) of the hub topologies: the downstream ports of up to six hub ports (README 7.47).
const NLINKS: usize = 6;

const PRINT_LIMIT: usize = 40;

mod bridge;
mod ssic_mon;
pub use ssic_mon::SsicMon;

/// A PIPE checker; `assoc`: the MAC associates BH0 and BH1 (README 7.44).
fn pipe_chk(assoc: bool) -> PipeChecker {
    PipeChecker::with_bh_assoc(assoc)
}

/// PIPE pins of one more PHY inside the foreign module (the hub's downstream port `d_`, the RTL device behind it `v_`: lane 0, 5 GT/s, README 7.43).
struct SidePorts {
    reset_n: usize,
    power_down: usize,
    tx_data: usize,
    tx_data_k: usize,
    tx_elec_idle: usize,
    tx_detect_rx: usize,
    rx_termination: usize,
    rx_polarity: usize,
    phy_status: usize,
    rx_valid: usize,
    rx_data: usize,
    rx_data_k: usize,
    rx_elec_idle: usize,
    rx_status: usize,
}

impl SidePorts {
    fn new(init: &Init<'_>, p: &str) -> SidePorts {
        let i = |n: &str| idx_in(init, &format!("{p}{n}"));
        let o = |n: &str| idx_out(init, &format!("{p}{n}"));
        SidePorts {
            reset_n: i("reset_n"),
            power_down: i("power_down"),
            tx_data: i("tx_data"),
            tx_data_k: i("tx_data_k"),
            tx_elec_idle: i("tx_elec_idle"),
            tx_detect_rx: i("tx_detect_rx"),
            rx_termination: i("rx_termination"),
            rx_polarity: i("rx_polarity"),
            phy_status: o("phy_status"),
            rx_valid: o("rx_valid"),
            rx_data: o("rx_data"),
            rx_data_k: o("rx_data_k"),
            rx_elec_idle: o("rx_elec_idle"),
            rx_status: o("rx_status"),
        }
    }

    fn mac(&self, io: &Io<'_>) -> MacSigs {
        let x = |i: usize| io.input_has_x(i);
        MacSigs {
            reset_n: !x(self.reset_n) && io.input_u64(self.reset_n) & 1 != 0,
            power_down: if x(self.power_down) { 2 } else { (io.input_u64(self.power_down) & 3) as u8 },
            tx_data: (io.input_u64(self.tx_data) & 0xff) as u8,
            tx_data_k: io.input_u64(self.tx_data_k) & 1 != 0,
            tx_elec_idle: x(self.tx_elec_idle) || io.input_u64(self.tx_elec_idle) & 1 != 0,
            tx_detect_rx: !x(self.tx_detect_rx) && io.input_u64(self.tx_detect_rx) & 1 != 0,
            rate: 0,
            tx_start_block: false,
            tx_sync_header: 0,
            tx_data_valid: true,
            tx_ones_zeros: false,
            rx_termination: !x(self.rx_termination) && io.input_u64(self.rx_termination) & 1 != 0,
            rx_polarity: !x(self.rx_polarity) && io.input_u64(self.rx_polarity) & 1 != 0,
            rx_eidetect_disable: false,
            serdes_arch: false,
            tx_data10: 0,
        }
    }

    fn drive(&self, io: &mut Io<'_>, o: &PhySigs) {
        io.set_output(self.phy_status, u64::from(o.phy_status));
        io.set_output(self.rx_valid, u64::from(o.rx_valid));
        io.set_output(self.rx_data, u64::from(o.rx_data));
        io.set_output(self.rx_data_k, u64::from(o.rx_data_k));
        io.set_output(self.rx_elec_idle, u64::from(o.rx_elec_idle));
        io.set_output(self.rx_status, u64::from(o.rx_status));
    }
}

/// The link below the RTL hub (README 7.43, `HUBR`): the hub's downstream port (PIPE `d_`) and the RTL device (PIPE `v_`) each sit behind a PHY of their own, the two PHYs face each
/// other over one symbol time of wire, a link checker watches both directions (0: the hub's port, 1: the device) and a PIPE checker each MAC.
struct DownRig {
    phy_d: Phy,
    phy_v: Phy,
    pchk_d: PipeChecker,
    pchk_v: PipeChecker,
    chk: Checker,
    ld: LineItem,
    lv: LineItem,
    od: PhySigs,
    ov: PhySigs,
}

pub(crate) fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("usb3-pipe-carc: instance {} has no input port `{n}`", init.instance))
}

pub(crate) fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("usb3-pipe-carc: instance {} has no output port `{n}`", init.instance))
}

struct Ports {
    reset_n: usize,
    power_down: usize,
    tx_data: usize,
    tx_data_k: usize,
    tx_elec_idle: usize,
    tx_detect_rx: usize,
    rx_termination: usize,
    rx_polarity: usize,
    rate: usize,
    tx_start_block: usize,
    tx_sync_header: usize,
    tx_data_valid: usize,
    tx_ones_zeros: usize,
    /// SerDes architecture (PIPE 7.1 4.2): the MAC encodes and decodes; one 10-bit code group per PCLK on `tx_data10` / `rx_data10`.
    serdes_arch: usize,
    tx_data10: usize,
    rx_data10: usize,
    phy_status: usize,
    rx_valid: usize,
    rx_data: usize,
    rx_data_k: usize,
    rx_elec_idle: usize,
    rx_status: usize,
    rx_start_block: usize,
    rx_sync_header: usize,
    rx_data_valid: usize,
    phy_g2: usize,
    /// Lane 1 of a dual-lane PHY (PIPE 7.1 Table 10-1: the per-lane signals; `Rate`, `Reset#`, `TxDataValid` are shared and taken from lane 0).
    power_down1: usize,
    tx_data1: usize,
    tx_data_k1: usize,
    tx_elec_idle1: usize,
    tx_detect_rx1: usize,
    rx_termination1: usize,
    rx_polarity1: usize,
    phy_status1: usize,
    rx_valid1: usize,
    rx_data1: usize,
    rx_data_k1: usize,
    rx_elec_idle1: usize,
    rx_status1: usize,
    /// 128b/132b block pins of lane 1 (per lane: defined here, see `Phy2`).
    tx_start_block1: usize,
    tx_sync_header1: usize,
    rx_start_block1: usize,
    rx_sync_header1: usize,
    rx_data_valid1: usize,
}

/// Decoder of the host's receive side (8b/10b with the free first disparity after idle).
struct LineDec {
    /// Gen 1: the net inversion of lane 0 / lane 1 at the host's receiver (board swap XOR the host MAC's `RxPolarity`, `+USB3_HOSTPOL`): the groups arrive complemented.
    inv: [bool; 2],
    rd: Rd,
    free: bool,
    /// Gen 1x2: running disparity of lane 0 and lane 1 and their free first groups.
    rd2: [Rd; 2],
    free2: [bool; 2],
}

impl LineDec {
    fn dec(&mut self, li: LineItem) -> Item {
        match li {
            LineItem::Idle => {
                self.free = true;
                self.free2 = [true; 2];
                Item::Idle
            }
            LineItem::Lfps | LineItem::Lfps1 => {
                self.free = true;
                self.free2 = [true; 2];
                Item::Lfps
            }
            // an unencoded compliance pattern (CP10..CP16): the host is a compliance tester and never decodes it
            LineItem::Pat(_) | LineItem::PatBits(..) | LineItem::PatBits22(..) => Item::Idle,
            LineItem::LfpsBoth => {
                self.free = true;
                self.free2 = [true; 2];
                Item::Lfps2
            }
            LineItem::Code2(g) => {
                let mut o = [Sym::d(0); 2];
                for l in 0..2 {
                    let g = [if self.inv[0] { !g[0] & 0x3ff } else { g[0] }, if self.inv[1] { !g[1] & 0x3ff } else { g[1] }];
                    let (mut d, mut rd) = decode(g[l], self.rd2[l]);
                    if self.free2[l] && !matches!(d, Dec::Ok { .. }) {
                        let alt = if self.rd2[l] == Rd::Minus { Rd::Plus } else { Rd::Minus };
                        let (d2, r2) = decode(g[l], alt);
                        if matches!(d2, Dec::Ok { .. }) {
                            d = d2;
                            rd = r2;
                        }
                    }
                    self.free2[l] = false;
                    self.rd2[l] = rd;
                    o[l] = match d {
                        Dec::Ok { d, k } | Dec::Disp { d, k } => Sym { d, k },
                        Dec::Invalid => Sym { d: SUB, k: true },
                    };
                }
                Item::Sym2(o[0], o[1])
            }
            LineItem::Sym2(s) => {
                self.free = true;
                Item::Sym(s)
            }
            LineItem::Sym22(a, b) => {
                self.free = true;
                Item::Sym2(a, b)
            }
            LineItem::Sym22One(l, s) => {
                self.free = true;
                Item::Sym2One(l, s)
            }
            LineItem::Code(g) => {
                let g = if self.inv[0] { !g & 0x3ff } else { g };
                let (mut d, mut rd) = decode(g, self.rd);
                if self.free && !matches!(d, Dec::Ok { .. }) {
                    let o = if self.rd == Rd::Minus { Rd::Plus } else { Rd::Minus };
                    let (d2, r2) = decode(g, o);
                    if matches!(d2, Dec::Ok { .. }) {
                        d = d2;
                        rd = r2;
                    }
                }
                self.free = false;
                self.rd = rd;
                match d {
                    Dec::Ok { d, k } | Dec::Disp { d, k } => Item::Sym(Sym { d, k }),
                    Dec::Invalid => Item::Sym(Sym { d: SUB, k: true }),
                }
            }
        }
    }
}


/// One direction of the line in picoseconds (as `usb3::sim::Wire`, for line items): a level (idle / LFPS) is valid for the sender's tick period after its start, symbols are
/// delivered in order, one per receiver sample, and none is lost (the PHY's symbol lock).
#[derive(Default)]
struct LWire {
    item: Option<LineItem>,
    start: u64,
    period: u64,
    syms: VecDeque<(u64, LineItem)>,
    /// A cable of this one-way flight time (ps, README 7.48: the delay the hub's LDM measures): what is put on the wire appears at the far end `flight` later, in order.
    flight: u64,
    pend: VecDeque<(u64, LineItem, u64)>,
}

impl LWire {
    fn with_flight(flight: u64) -> LWire {
        LWire { flight, ..Default::default() }
    }

    fn put(&mut self, item: LineItem, start: u64, period: u64) {
        if self.flight != 0 {
            self.pend.push_back((start + self.flight, item, period));
        } else {
            self.put_now(item, start, period);
        }
    }

    fn put_now(&mut self, item: LineItem, start: u64, period: u64) {
        if matches!(item, LineItem::Code(_) | LineItem::Sym2(_) | LineItem::Code2(_) | LineItem::Sym22(..) | LineItem::Sym22One(..)) {
            self.item = None;
            self.syms.push_back((start, item));
        } else {
            self.item = Some(item);
            self.start = start;
            self.period = period;
        }
    }

    fn sample(&mut self, t: u64) -> LineItem {
        while let Some(&(s, it, p)) = self.pend.front() {
            if s >= t {
                break;
            }
            self.pend.pop_front();
            self.put_now(it, s, p);
        }
        if let Some(&(s, it)) = self.syms.front()
            && s < t
        {
            self.syms.pop_front();
            return it;
        }
        match self.item {
            Some(it) if t > self.start && t <= self.start + self.period => it,
            _ => LineItem::Idle,
        }
    }
}

pub struct Usb3PipeHost {
    p: Ports,
    name: String,
    host: Host,
    phy: Phy,
    /// `LANES` 2: the dual-lane PHY (it replaces `phy`) and the PIPE checker of lane 1.
    phy2: Option<Phy2>,
    pchk1: PipeChecker,
    out1: PhySigs,
    pchk: PipeChecker,
    /// The PIPE 7.1 mode checker (`pipe71`, rules `P71-*`) on lane 0's pins: USB mode, original PIPE architecture, PCLK generated by the PHY side (rate changes need no handshake).
    p71: pipe71::checker::Checker,
    lchk: Checker,
    enc: Encoder,
    dec: LineDec,
    h2d: LWire,
    d2h: LWire,
    host_next: u64,
    enc_gen2: bool,
    out: PhySigs,
    g2_out: bool,
    now_ps: u64,
    trace: bool,
    host_delay: u64,
    neg: bool,
    g2_seen: bool,
    /// The host ran two-lane operation at some point.
    x2_seen: bool,
    trace_log: Vec<String>,
    ring: VecDeque<(u64, u8, bool)>,
    last_st: L,
    cyc: u64,
    quiet: bool,
    printed_l: usize,
    printed_p: usize,
    first_violation: Option<u64>,
    settle: u64,
    reported: bool,
    ux_phase: bool,
    /// `LOOP` 1: the host is the loopback master (README 7.16): no enumeration; the run ends 60000 cycles after the host's Loopback LFPS exit handshake.
    looped: bool,
    /// The RTL is the loopback master, the host the slave (`LOOPM`).
    lb_slave: bool,
    loop_end: Option<u64>,
    /// `+USB3_POLARITY=m`: the device's receive pair of lane 0 / lane 1 (bit 0 / bit 1) is swapped on the board (`Phy::pair_swapped`: every bit arrives complemented until the RTL asserts RxPolarity; the
    /// line checker taps the line before it, so it sees the logical stream; Gen 1: the 10-bit groups, Gen 2: the 132-bit blocks).
    pol_mask: u8,
    /// `+USB3_LOOPREC`: the loopback master is directed from Recovery.
    loop_rec: bool,
    /// `+USB3_HOSTPOL=m`: the host's receive pair of lane 0 / lane 1 (bit 0 / bit 1) is swapped on the board; the host MAC corrects it with `RxPolarity` (Gen 1, README 7.21).
    host_pol: [bool; 2],
    /// `+USB3_BHERR=m[,lane]`: once the host has sent its first bulk OUT data at 10 GT/s the header bits of the next data block that reaches the device's PHY (lane `lane`, default 0; 2 = both lanes of a Gen 2x2 link) are XORed with `m`
    /// (README 7.18). Cleared once injected.
    bh_mask: u8,
    bh_lane: usize,
    /// `+USB3_BHDECL`: the injected header error is declared to the line checker (`U3-W6`, README 7.33 / 7.44); `BHASSOC`: the RTL associates BH0 and BH1 (7.3.13), declared as such.
    bh_decl: bool,
    bh_assoc: bool,
    /// Cycle of the declared header error: the run goes on until the line checker's 1024 symbol window of `U3-W6` has passed.
    bh_decl_cyc: Option<u64>,
    /// `+USB3_COMPLIANCE`: the partner is a compliance tester, not a host (README 7.10)
    comp: Option<CompTester>,
    /// `HUB` 1: a hub between the host model and the PHY (README 7.31): the device is behind its port 1.
    rig: Option<HubRig>,
    /// `HUBR`: the link below the RTL hub, and the pins of the two extra PHYs (always driven).
    down: Vec<DownRig>,
    sp: Vec<[SidePorts; 2]>,
    printed_h: usize,
    /// `+USB3_RETIMER`: a re-timer in the line (README 13, `usb3::retimer`).
    rt: Option<RtRig>,
    ess: Option<EssRig>,
    otg: Option<OtgRig>,
    /// Violations of the rule sets that are not `usb3::rules::Rule` (OTG3-n, SSIC-n): (rule ID, message); they end the run like a link violation.
    ext_v: Vec<(&'static str, String)>,
    ext_printed: usize,
    /// `+USB3_LINEERR=n`: the line corrupts the nth 10-bit group the loopback master sends in Loopback.Active (an all-zero group, invalid in 8b/10b) on its way to the slave's PHY; the link checker taps the
    /// line before it (the master's logical stream), so what the slave sends back for it is visible there (README 7.51, rule `U3-B8`).
    line_err: u32,
    line_err_n: u32,
    /// Counters of the features of this file appended to the PASS line.
    extra_cnt: Vec<(&'static str, u64)>,
    /// One hub checker per RTL hub (README 7.47): fed with the events of the link checkers above and below it.
    hubchk: Vec<HubChecker>,
    n_hub_ports: usize,
    /// `EXT` 1: the host program is not scripted here: another foreign module (the xHCI controller's pin-level link, `usbhc-carc`) pushes the host's jobs
    /// and takes its results; the link and PIPE checkers run as always, and the run is never ended from here.
    ext: bool,
}

/// The hub in front of the device (Gen 1 only): the host model talks to its upstream port over a wire of its own (checked by `chk`), its downstream port 1 is the PHY's partner.
/// A re-timer between the host's line and the PHY of the RTL (`+USB3_RETIMER[=r1.0]`, `+USB3_RTFAULT=1 / 2`): the host's line `h2d` ends at its port 0, its port 1 puts the line of the PHY, the
/// PHY's output goes to its port 1 and port 0 puts `d2h`. `mon` and `chk` are the observer and rule `U3-R1` over the line items at its ports.
struct RtRig {
    rt: ReTimer,
    to_phy: LWire,
    from_phy: LWire,
    mon: Observer,
    chk: RetimerChecker,
    dbg: (usb3::retimer::SpeedDetect, Option<u64>),
}

/// eSS.Disabled of the RTL (README 7.49, `ESS`): the sideband script (cycle, code) the testbench gives the RTL as `+SBT<i>` / `+SBC<i>` is the log of the events the checker is told; the instant the port
/// starts Rx.Detect is the PowerDown pins leaving P3 (defined here: eSS.Disabled = P3, receiver termination removed) or a receiver detection request.
struct EssRig {
    chk: EssChecker,
    evs: Vec<(u64, u8)>,
    next: usize,
    prev_pd: u8,
    prev_det: bool,
    exits: u64,
}

/// The role swap protocol over the USB 3 bench (README 7.52, `+USB3_OTGPROG`): the host program leaves marks (`Job::Mark`) at the steps of the protocol and this turns each into an event of the checker
/// of `usb3::otg3` at the cycle it appears; the Table 5-4 times are divided by `+USB3_OTG_SCALE` (default 10000).
struct OtgRig {
    chk: RspChecker,
    seen: usize,
    nseen: usize,
    events: u64,
}

struct HubRig {
    hub: Hub,
    h2u: usb3::sim::Wire,
    u2h: usb3::sim::Wire,
    chk: Checker,
    enc_h: Encoder,
    enc_u: Encoder,
    /// 0: waiting for the downstream port to enable, 1: Port Reset in progress, 2: running.
    state: u8,
}

/// The compliance tester (README 7.10): a downstream port that answers nothing on Polling.LFPS (a passive test load with a receiver termination), waits for the upstream port's
/// compliance patterns and sends a Ping.LFPS every `dwell` cycles; after nine pings (CP0 .. CP8 and back to CP0) and one more dwell the run ends.
struct CompTester {
    dwell: u64,
    /// Cycle of the first compliance symbol seen (the device entered Compliance Mode).
    started: Option<u64>,
    pings: u32,
    next_ping: u64,
    ping_until: u64,
    done: bool,
    /// Patterns the port under test runs (17 for a Gen 2 capable one, 9 otherwise) and where the Ping.LFPS go: 0 lane 0, 1 alternating lane 0 / lane 1, 2 lane 1 (`+USB3_PINGLANE`, two-lane PHY).
    npat: u32,
    ping_lane: u8,
}

impl Foreign for Usb3PipeHost {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let tseq = init.param_int("TSEQ_SETS").unwrap_or(65536) as u32;
        let quiet_cycles = init.param_int("QUIET").unwrap_or(6_000_000) as u64;
        let warm = init.param_int("WARM").unwrap_or(0) as u64;
        // +USB3_WIRE=ns: the cable between the host and the first RTL hub has this one-way flight time (README 7.48: the Link Delay the hub's LDM measures and puts into its ITPs)
        let wire_ps = init.plusarg("USB3_WIRE=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) * 1000;
        // NEG: the host is a SuperSpeedPlus port that negotiates (SCD1 / SCD2, LBPM, README 7.6) and capable of Gen 2x1 unless HCAP2 is 0; 0: the plain Gen 1x1 host
        let neg = init.param_int("NEG").unwrap_or(0) != 0;
        let hcap2 = init.param_int("HCAP2").unwrap_or(1) != 0;
        // HX2: the host is dual-lane capable (Gen 1x2 with HCAP2 0; Gen 2x2 is not modelled yet)
        let hx2 = init.param_int("HX2").unwrap_or(0) != 0;
        let mut timing = if neg { Timing::ssp_cap(hcap2, hx2) } else { Timing::default() };
        timing.rxdetect_quiet = quiet_cycles;
        // FB: PHY capability fallback after a failed training (Table 7-15, defined here: off unless asked for)
        timing.fb = init.param_int("FB").unwrap_or(0) != 0;
        // POLL_TO: tPollingLFPSTimeout in cycles (scaled runs; specification 360 ms = 180,000,000 cycles), used by the host model and the checker, and by the RTL
        let poll_to = init.param_int("POLL_TO").unwrap_or(180_000_000) as u64;
        timing.polling_lfps_timeout = poll_to;
        if let Some(alt) = timing.alt.as_mut() {
            alt.polling_lfps_timeout = poll_to * TICK_PS / G2_TICK_PS;
        }
        // +USB3_REV=<r1.0 | r1.1 | latest>[+<ECN name>...]: the revision of the specification the checkers hold the link to (usb3::rev, docs/ref/usb3/versions.md; default: the latest)
        let rev = match init.plusarg("USB3_REV=") {
            Some(v) => usb3::rev::Rev::parse(v).unwrap_or_else(|| panic!("+USB3_REV={v}: expected r1.0, r1.1 or latest, optionally followed by +<ECN name>")),
            None => usb3::rev::Rev::LATEST,
        };
        // +USB3_RETIMERS=h,d: the number of re-timers the host / the device port detected in the presence announcement (Gen 1x2, ECN Gen 1x2 SKP OS Correction): the host model inserts Y/354 x
        // (1 + h) SKP ordered sets, the checker (rule U3-C7) expects (1 + h) from the host and (1 + d) from the device (the RTL sends Y/354: a d above zero is its defect)
        let retimers: [u8; 2] = init.plusarg("USB3_RETIMERS=").map_or([0, 0], |v| {
            let mut it = v.split(',').map(|x| x.parse::<u8>().unwrap_or(0));
            [it.next().unwrap_or(0), it.next().unwrap_or(0)]
        });
        timing.retimers = retimers[0];
        if let Some(alt) = timing.alt.as_mut() {
            alt.retimers = retimers[0];
        }
        // +USB3_TSXODD: every TS1 / TS2 of the host at Gen 2 carries a re-timer's odd DC-balance pair in symbols 14 / 15 (ECN TSx Symbols 14 & 15 No Check); the RTL does not check them, its
        // fault 110 does (rule U3-T7)
        timing.odd_dc = init.test_plusarg("USB3_TSXODD");
        if let Some(alt) = timing.alt.as_mut() {
            alt.odd_dc = timing.odd_dc;
        }
        let compliance = init.test_plusarg("USB3_COMPLIANCE");
        let berr = init.plusarg("USB3_BERTERR=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
        // ACT_TO: tPollingActiveTimeout / tPollingConfigurationTimeout in cycles (specification 12 ms = 6,000,000), Polling.Idle a sixth of it (2 ms)
        let act_to = init.param_int("ACT_TO").unwrap_or(6_000_000) as u64;
        timing.active_timeout = act_to;
        timing.config_timeout = act_to;
        timing.idle_timeout = act_to / 6;
        if let Some(alt) = timing.alt.as_mut() {
            alt.active_timeout = act_to * TICK_PS / G2_TICK_PS;
            alt.config_timeout = alt.active_timeout;
            alt.idle_timeout = alt.active_timeout / 6;
        }
        timing.tseq_sets = tseq;
        if let Some(alt) = timing.alt.as_mut() {
            alt.tseq_sets = tseq;
        }
        if warm != 0 {
            // scaled Warm Reset (defined here, README): tReset = WARM cycles instead of 100 ms; the checker limits scale with it
            // +USB3_WARMSHORT: the Warm Reset LFPS is 0.4 x WARM, below the 0.8 x WARM the checker allows (rule U3-P10)
            timing.t_reset = if init.test_plusarg("USB3_WARMSHORT") { warm * 4 / 10 } else { warm };
            if let Some(alt) = timing.alt.as_mut() {
                alt.t_reset = timing.t_reset * TICK_PS / G2_TICK_PS;
            }
        }
        // +USB3_UXEXIT=us: Ux_EXIT_TIMER of the host and of the checker in microseconds instead of 6000 (scaled run, Gen 1 timing set); +USB3_NOUXTIMER: the host ignores it (U3-P13 with the
        // RTL's fault 78, which keeps the device silent in Recovery after a host-initiated exit); +USB3_U3FAULT=1: the host ignores the LAU of its U3 requests, =2: and goes on after three
        // failed attempts (U3-P15)
        // +USB3_LOOPREC: the loopback master is directed from Recovery (7.5.10.5.2): the ports train to U0, 40 us later the host goes to Recovery with the Loopback bit in its TS2 (README 7.16)
        let loop_rec = init.test_plusarg("USB3_LOOPREC");
        if loop_rec {
            timing.lb_rec_delay = 20_000;
            if let Some(alt) = timing.alt.as_mut() {
                alt.lb_rec_delay = 20_000 * TICK_PS / G2_TICK_PS;
            }
        }
        let ux_exit_us = init.plusarg("USB3_UXEXIT=").and_then(|v| v.parse::<u64>().ok());
        if let Some(u) = ux_exit_us {
            timing.ux_exit = usb3::mac::us(u);
        }
        let hub_on = init.param_int("HUB").unwrap_or(0) != 0;
        let rig = hub_on.then(|| {
            let mut hub = Hub::new(1, timing.clone(), timing.clone());
            hub.set_port_feature(1, PORT_POWER).ok();
            hub.set_hub_depth(0).ok();
            HubRig {
                hub,
                h2u: Default::default(),
                u2h: Default::default(),
                chk: Checker::new(CheckCfg { tseq_sets: tseq, hub: true, resp_extra_ns: 4000, ..Default::default() }),
                enc_h: Encoder::default(),
                enc_u: Encoder::default(),
                state: 0,
            }
        });
        let mut host = Host::new(timing);
        host.hold = rig.is_some();
        if rig.is_some() {
            // the device is behind port 1 of the hub at depth 0: the route string of every downstream packet names it (8.9)
            host.mac.tx_route = 1;
        }
        host.mac.verbose = init.test_plusarg("USB3_TRACE");
        if init.test_plusarg("USB3_NOUXTIMER") {
            host.mac.fault = Fault::NoUxExitTimer;
        }
        // +USB3_NOSCR: the host is directed to disable scrambling (Gen 2: the Disable Scrambling bit in its TS2; both ports stop scrambling their data blocks after the SDS, README 7.23);
        // the RTL's +FAULT=79 keeps scrambling its own data blocks (rule U3-G10)
        host.mac.disable_scrambling = init.test_plusarg("USB3_NOSCR");
        // +USB3_NOLPMA: the host enters Ux without sending the LPMA (it was lost): the LAU sender enters Ux at its PM_ENTRY_TIMER (7.2.4.2.3, rule U3-P14 watches its exit answer)
        if init.test_plusarg("USB3_NOLPMA") {
            host.mac.fault = Fault::NoLpma;
        }
        match init.plusarg("USB3_U3FAULT=").and_then(|v| v.parse::<u8>().ok()) {
            Some(1) => host.mac.fault = Fault::IgnoreLau,
            Some(2) => {
                host.mac.fault = Fault::IgnoreLau;
                host.mac.no_u3_limit = true;
            }
            _ => {}
        }
        // +USB3_DNHOLD=n: the host stops releasing Rx header buffers for n ticks once the first device notification has arrived (credits are not returned; used with the RTL's NOTIFY_BURST)
        host.mac.dn_hold = init.plusarg("USB3_DNHOLD=").and_then(|v| v.parse().ok()).unwrap_or(0);
        let seed = init.plusarg("USB3_SEED=").and_then(|v| v.parse().ok()).unwrap_or(init.param_int("SEED").unwrap_or(1) as u64);
        let mut sizes = vec![1usize, 64, 1023, 1024, 1025, 3000, 0];
        if let Some(s) = init.plusarg("USB3_SIZES=") {
            let v: Vec<usize> = s.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if !v.is_empty() {
                sizes = v;
            }
        }
        // LOOPM: the RTL is the loopback master (README 7.38); the host is the slave and runs no program
        let lb_slave = init.param_int("LOOPM").unwrap_or(0) != 0;
        let looped = init.param_int("LOOP").unwrap_or(0) != 0 || lb_slave;
        // HUBR RTL hubs in series (README 7.43, 7.47), NDP downstream ports each, DEV2: a second device behind port 2 of the first hub
        let hubs = init.param_int("HUBR").unwrap_or(0).max(0) as usize;
        let hubr = hubs != 0;
        let ndp = init.param_int("NDP").unwrap_or(1).clamp(1, 3) as usize;
        let dev2 = init.param_int("DEV2").unwrap_or(0) != 0 && ndp >= 2;
        if hubr {
            // the RTL hub (README 7.43): enumerate and operate it by control transfers (descriptor, SET_HUB_DEPTH, port power, port status, port reset, change bits), then the device behind
            // its port 1 through the route string
            let setup = |rt: u8, req: u8, val: u16, idx: u16, len: u16| {
                let mut s = [rt, req, 0, 0, 0, 0, 0, 0];
                s[2..4].copy_from_slice(&val.to_le_bytes());
                s[4..6].copy_from_slice(&idx.to_le_bytes());
                s[6..8].copy_from_slice(&len.to_le_bytes());
                Job::Control { setup: s, out: Vec::new() }
            };
            let ps = |st: u16, ch: u16| {
                let mut v = st.to_le_bytes().to_vec();
                v.extend_from_slice(&ch.to_le_bytes());
                v
            };
            let up = PS_CONNECTION | PS_ENABLE | PS_POWER;
            host.mac.tx_route = 0;
            // the hubs in series: hub k (depth k, address 9 + k) is reached through the route string of the ports 1 of the hubs above it
            for k in 0..hubs {
                let route: u32 = (0..k).map(|j| 1u32 << (4 * j)).sum();
                // the ports of hub k: port 1 leads on (the next hub or the device), port 2 of the first hub to the second device when DEV2, the others have nothing behind them
                let populated = |port: usize| port == 1 || (k == 0 && dev2 && port == 2);
                let mut js = vec![
                    Job::SetRoute(route),
                    setup(0x80, 6, 0x0100, 0, 18),
                    Job::ExpectIn(hub_device_descriptor()),
                    setup(0x00, 5, 9 + k as u16, 0, 0),
                    setup(0x20, 12, k as u16, 0, 0),
                    setup(0x00, 9, 1, 0, 0),
                    setup(0xa0, 6, 0x2a00, 0, 12),
                    Job::ExpectIn(hub_descriptor(ndp as u8, RTL_HUB_DELAY_NS)),
                ];
                for port in 1..=ndp {
                    js.push(setup(0xa3, 0, 0, port as u16, 4));
                    js.push(Job::ExpectIn(ps(5 << 5, 0)));
                    js.push(setup(0x23, 3, u16::from(PORT_POWER), port as u16, 0));
                }
                // the downstream links come up (Rx.Detect, Polling, U0: about 320 us in the scaled configuration) after the ports are powered
                js.push(Job::Delay(host.mac.cfg.ns(600_000)));
                for port in 1..=ndp {
                    js.push(setup(0xa3, 0, 0, port as u16, 4));
                    if populated(port) {
                        js.push(Job::ExpectIn(ps(up, PC_CONNECTION | PC_LINK_STATE)));
                        js.push(setup(0x23, 1, u16::from(C_PORT_CONNECTION), port as u16, 0));
                        // PORT_RESET: a Hot Reset of the downstream link; C_PORT_RESET is set when the link is back in U0 (10.3.1.6)
                        js.push(setup(0x23, 3, u16::from(PORT_RESET), port as u16, 0));
                        js.push(Job::Delay(host.mac.cfg.ns(100_000)));
                        js.push(setup(0xa3, 0, 0, port as u16, 4));
                        js.push(Job::ExpectIn(ps(up, PC_RESET | PC_LINK_STATE)));
                        js.push(setup(0x23, 1, u16::from(C_PORT_RESET), port as u16, 0));
                        js.push(setup(0x23, 1, u16::from(C_PORT_LINK_STATE), port as u16, 0));
                        js.push(setup(0xa3, 0, 0, port as u16, 4));
                        js.push(Job::ExpectIn(ps(up, 0)));
                    } else {
                        // nothing behind the port: powered, in Rx.Detect, no connection
                        js.push(Job::ExpectIn(ps(PS_POWER | (5 << 5), 0)));
                    }
                }
                for j in js {
                    host.jobs.push_back(j);
                }
            }
            let end_route: u32 = (0..hubs).map(|j| 1u32 << (4 * j)).sum();
            host.jobs.push_back(Job::SetRoute(end_route));
            host.enumerate_and_loopback(&sizes, init.param_int("ADDR").unwrap_or(5) as u8, seed);
            if init.param_int("HUBUX").unwrap_or(0) != 0 {
                // the last hub puts the link of its port 1 to U1, then to U2 (SetPortFeature(PORT_LINK_STATE), 10.16.2.10): a stream request for the sleeping port makes the hub wake the link and
                // defer the packet (Table 10-3, 10.9.4.4.1); the device stays enumerated at the address `ADDR`
                let (dev_addr, hub_addr) = (init.param_int("ADDR").unwrap_or(5) as u8, 9 + hubs as u16 - 1);
                let hub_route: u32 = (0..hubs - 1).map(|j| 1u32 << (4 * j)).sum();
                for (st, name) in [(1u16, "U1"), (2, "U2")] {
                    let _ = name;
                    host.jobs.push_back(Job::SetTarget { route: end_route, addr: dev_addr });
                    let mut v = [0x40, 0x55, 0, 0, 0, 0, 0, 0];
                    v[2..4].copy_from_slice(&4u16.to_le_bytes());
                    host.jobs.push_back(Job::Control { setup: v, out: Vec::new() });
                    host.jobs.push_back(Job::SetTarget { route: hub_route, addr: hub_addr as u8 });
                    host.jobs.push_back(setup(0x23, 3, u16::from(PORT_LINK_STATE), 1 | (st << 8), 0));
                    host.jobs.push_back(Job::Delay(host.mac.cfg.ns(20_000)));
                    host.jobs.push_back(setup(0xa3, 0, 0, 1, 4));
                    host.jobs.push_back(Job::ExpectIn(ps(up | (st << 5), 0)));
                    host.jobs.push_back(Job::SetTarget { route: end_route, addr: dev_addr });
                    host.jobs.push_back(Job::StreamsBurst { sid: 4, burst: 2, retry_at: None, retry_end: false, defer: false });
                    host.jobs.push_back(Job::SetTarget { route: hub_route, addr: hub_addr as u8 });
                    host.jobs.push_back(setup(0xa3, 0, 0, 1, 4));
                    host.jobs.push_back(Job::ExpectIn(ps(up, 0)));
                }
            }
            let hubt = init.param_int("HUBT").unwrap_or(0);
            if hubt & 1 != 0 {
                // README 7.48: PORT_U1_TIMEOUT / PORT_U2_TIMEOUT of the last hub's port 1 (10.4.2.1, 10.16.2.10): the idle link enters U1 after 4 us and U2 after 256 us (the status is U1 / U2), the
                // timeout is cleared (0) before the link is woken by PORT_LINK_STATE U0, which a timer that is still armed would undo at once
                let hub_addr = 9 + hubs as u16 - 1;
                let hub_route: u32 = (0..hubs - 1).map(|j| 1u32 << (4 * j)).sum();
                host.jobs.push_back(Job::SetTarget { route: hub_route, addr: hub_addr as u8 });
                for (feature, value, wait_ns, wake_ns, st) in [(PORT_U1_TIMEOUT, 4u16, 30_000u64, 20_000u64, 1u16), (PORT_U2_TIMEOUT, 1, 700_000, 150_000, 2)] {
                    host.jobs.push_back(setup(0x23, 3, u16::from(feature), 1 | (value << 8), 0));
                    host.jobs.push_back(Job::Delay(host.mac.cfg.ns(wait_ns)));
                    host.jobs.push_back(setup(0xa3, 0, 0, 1, 4));
                    host.jobs.push_back(Job::ExpectIn(ps(up | (st << 5), 0)));
                    host.jobs.push_back(setup(0x23, 3, u16::from(feature), 1, 0));
                    host.jobs.push_back(setup(0x23, 3, u16::from(PORT_LINK_STATE), 1, 0));
                    host.jobs.push_back(Job::Delay(host.mac.cfg.ns(wake_ns)));
                    host.jobs.push_back(setup(0xa3, 0, 0, 1, 4));
                    host.jobs.push_back(Job::ExpectIn(ps(up, 0)));
                }
            }
            if hubt & 2 != 0 {
                // README 7.48: BH_PORT_RESET of the last hub's port 1 (10.16.2.10): a Warm Reset of the downstream link (the device behind loses its address), C_BH_PORT_RESET once the link is back
                // in U0 (the status shows no C_PORT_CONNECTION: the port is in its reset), then the device is enumerated again
                let (dev_addr, hub_addr) = (init.param_int("ADDR").unwrap_or(5) as u8, 9 + hubs as u16 - 1);
                let hub_route: u32 = (0..hubs - 1).map(|j| 1u32 << (4 * j)).sum();
                host.jobs.push_back(Job::SetTarget { route: hub_route, addr: hub_addr as u8 });
                host.jobs.push_back(setup(0x23, 3, u16::from(BH_PORT_RESET), 1, 0));
                host.jobs.push_back(Job::Delay(host.mac.cfg.ns(700_000)));
                host.jobs.push_back(setup(0xa3, 0, 0, 1, 4));
                host.jobs.push_back(Job::ExpectIn(ps(up, PC_BH_RESET)));
                host.jobs.push_back(setup(0x23, 1, u16::from(C_BH_PORT_RESET), 1, 0));
                host.jobs.push_back(setup(0xa3, 0, 0, 1, 4));
                host.jobs.push_back(Job::ExpectIn(ps(up, 0)));
                host.jobs.push_back(Job::SetRoute(end_route));
                host.enumerate_and_loopback(&sizes, dev_addr, seed + 2);
            }
            if hubt & 4 != 0 && hubs == 1 {
                // README 7.48: a Hot Reset and a Warm Reset of the hub's own upstream link (10.3.1.6, 10.11): the hub is enumerated again (its address and depth are gone) and every downstream port
                // reset its link as well (the device behind has lost its address too: it is enumerated again and loops data back)
                let dev_addr = init.param_int("ADDR").unwrap_or(5) as u8;
                for warm_reset in [false, true] {
                    host.jobs.push_back(Job::Delay(host.mac.cfg.ns(30_000)));
                    host.jobs.push_back(Job::SetRoute(0));
                    host.jobs.push_back(if warm_reset { Job::WarmReset } else { Job::HotReset });
                    for j in [
                        setup(0x80, 6, 0x0100, 0, 18),
                        Job::ExpectIn(hub_device_descriptor()),
                        setup(0x00, 5, 9, 0, 0),
                        setup(0x20, 12, 0, 0, 0),
                        setup(0x00, 9, 1, 0, 0),
                        setup(0x23, 3, u16::from(PORT_POWER), 1, 0),
                        Job::Delay(host.mac.cfg.ns(if warm_reset { 900_000 } else { 400_000 })),
                    ] {
                        host.jobs.push_back(j);
                    }
                    host.jobs.push_back(Job::SetRoute(end_route));
                    host.enumerate_and_loopback(&sizes, dev_addr, seed + 3);
                }
            }
            if hubt & 8 != 0 {
                // README 7.48: the Status Change endpoint of the last hub (10.13): no change bit set, the IN request is answered with NRDY; a PORT_RESET that completes sets C_PORT_RESET and the hub
                // sends the ERDY; the bitmap names port 1 (twice: a change bit that is not cleared is reported again); after ClearPortFeature the endpoint answers NRDY again
                let (dev_addr, hub_addr) = (init.param_int("ADDR").unwrap_or(5) as u8, 9 + hubs as u16 - 1);
                let hub_route: u32 = (0..hubs - 1).map(|j| 1u32 << (4 * j)).sum();
                host.jobs.push_back(Job::SetTarget { route: hub_route, addr: hub_addr as u8 });
                for j in [
                    Job::InArm,
                    Job::Delay(host.mac.cfg.ns(5_000)),
                    setup(0x23, 3, u16::from(PORT_RESET), 1, 0),
                    Job::WaitErdy,
                    setup(0xa3, 0, 0, 1, 4),
                    Job::ExpectIn(ps(up, PC_RESET)),
                    Job::BulkIn { expect: vec![0b10] },
                    Job::BulkIn { expect: vec![0b10] },
                    setup(0x23, 1, u16::from(C_PORT_RESET), 1, 0),
                    Job::InArm,
                    Job::Delay(host.mac.cfg.ns(5_000)),
                ] {
                    host.jobs.push_back(j);
                }
                host.jobs.push_back(Job::SetRoute(end_route));
                host.enumerate_and_loopback(&sizes, dev_addr, seed + 4);
            }
            if hubt & 16 != 0 && hubs == 1 {
                // README 7.48: remote wake through the hub (10.10): the device behind port 1 is suspended by the hub (PORT_LINK_STATE U3) and wakes by itself (U3_WAKE) with the upstream link awake
                // (the hub answers at once) and with the upstream link in U3 as well (the hub wakes its own upstream link, then completes the downstream wake-up); FUNCTION_WAKE reaches the host
                let (dev_addr, hub_addr) = (init.param_int("ADDR").unwrap_or(5) as u8, 9u16);
                let data: Vec<u8> = (0..300u32).map(|i| (i * 5) as u8).collect();
                let wake_en = Job::Control { setup: [0x01, 3, 0, 0, 0, 2, 0, 0], out: Vec::new() };
                for hub_u3 in [false, true] {
                    host.jobs.push_back(Job::SetTarget { route: end_route, addr: dev_addr });
                    host.jobs.push_back(wake_en.clone());
                    host.jobs.push_back(Job::SetTarget { route: 0, addr: hub_addr as u8 });
                    if hub_u3 {
                        host.jobs.push_back(wake_en.clone());
                    }
                    host.jobs.push_back(setup(0x23, 3, u16::from(PORT_LINK_STATE), 1 | (3 << 8), 0));
                    if hub_u3 {
                        host.jobs.push_back(Job::GoUx(Ux::U3));
                        host.jobs.push_back(Job::WaitNotification(NOTIF_FUNCTION_WAKE));
                        host.jobs.push_back(Job::WaitU0);
                    } else {
                        host.jobs.push_back(Job::WaitNotification(NOTIF_FUNCTION_WAKE));
                    }
                    host.jobs.push_back(Job::Delay(host.mac.cfg.ns(200_000)));
                    host.jobs.push_back(Job::SetTarget { route: end_route, addr: dev_addr });
                    host.jobs.push_back(Job::BulkOut(data.clone()));
                    host.jobs.push_back(Job::BulkIn { expect: data.clone() });
                }
            }
            if dev2 {
            host.jobs.push_back(Job::SetRoute(2));
                host.enumerate_and_loopback(&sizes, init.param_int("ADDR").unwrap_or(5) as u8 + 1, seed + 1);
            }
            if hubt & 32 != 0 && hubs == 1 && dev2 {
                // README 7.48: the header packet buffers of the hub (10.7.4): the link of port 1 sleeps in U1; eight PINGs for the device behind it arrive while it wakes up (the hub holds them all: the Tx
                // queue of four and the receive queue of four), then seven for port 1 and one for the device behind port 2: that one is routed at once although the Tx queue of port 1 is full
                let (a1, a2) = (init.param_int("ADDR").unwrap_or(5) as u8, init.param_int("ADDR").unwrap_or(5) as u8 + 1);
                host.jobs.push_back(Job::SetTarget { route: 0, addr: 9 });
                host.jobs.push_back(setup(0x23, 3, u16::from(PORT_LINK_STATE), 1 | (1 << 8), 0));
                host.jobs.push_back(Job::Delay(host.mac.cfg.ns(30_000)));
                host.jobs.push_back(Job::PingBurst(vec![(1, a1, 0, -1); 8]));
                host.jobs.push_back(Job::Delay(host.mac.cfg.ns(50_000)));
                host.jobs.push_back(setup(0x23, 3, u16::from(PORT_LINK_STATE), 1 | (1 << 8), 0));
                host.jobs.push_back(Job::Delay(host.mac.cfg.ns(30_000)));
                let mut b = vec![(1u32, a1, 0u64, -1i16); 7];
                b.push((2, a2, 1500, -1));
                host.jobs.push_back(Job::PingBurst(b));
                // both links asleep, PINGs for both devices alternate: their responses come back together and the upstream port arbitrates (10.8.6.2: the TP of the lower port first, the checker replays it)
                host.jobs.push_back(Job::Delay(host.mac.cfg.ns(50_000)));
                for port in [1u16, 2] {
                    host.jobs.push_back(setup(0x23, 3, u16::from(PORT_LINK_STATE), port | (1 << 8), 0));
                }
                host.jobs.push_back(Job::Delay(host.mac.cfg.ns(30_000)));
                let c: Vec<(u32, u8, u64, i16)> = (0..8).map(|i| if i % 2 == 0 { (1, a1, 0, -1) } else { (2, a2, 0, -1) }).collect();
                host.jobs.push_back(Job::PingBurst(c));
            }
            host.job_timeout = 500_000_000;
        }
        if hubr {
        } else if lb_slave {
            host.hold = false;
            // +USB3_SLAVEFAULT=1 / 2 / 3: the host (the slave) loops a BERC back (U3-B1), reports EC + 1 (U3-B3), sends its 200th BDAT symbol back corrupted (U3-B4)
            host.mac.fault = match init.plusarg("USB3_SLAVEFAULT=").and_then(|v| v.parse::<u8>().ok()) {
                Some(1) => Fault::LoopBerc,
                Some(2) => Fault::LoopEc,
                Some(3) => Fault::LoopCorrupt(200),
                _ => host.mac.fault,
            };
        } else if looped {
            // the Loopback bit in the host's Polling.Configuration TS2: BRST, BDAT, BERC (the slave answers BCNT), BDAT, BERC, exit (README 7.16)
            let prog = [LbCmd::Brst, LbCmd::Bdat(500), LbCmd::Berc, LbCmd::Bdat(400), LbCmd::Berc, LbCmd::Exit];
            if loop_rec {
                host.mac.set_loopback_master_from_recovery(&prog);
            } else {
                host.mac.set_loopback_master(&prog);
            }
            // +USB3_LOOPFAULT=n: the master's nth BDAT symbol has a bit flipped (U3-B2); +USB3_NOWAIT: the program starts at once, without the entry handshake
            if let Some(n) = init.plusarg("USB3_LOOPFAULT=").and_then(|v| v.parse::<u32>().ok()) {
                host.mac.fault = Fault::LoopBdat(n);
            }
            host.mac.cfg.lb_wait_slave = !init.test_plusarg("USB3_NOWAIT");
            // +USB3_EXITBURST=n: the master's Loopback exit LFPS burst lasts n cycles instead of 81 us (U3-B5)
            if let Some(n) = init.plusarg("USB3_EXITBURST=").and_then(|v| v.parse::<u64>().ok()) {
                host.mac.cfg.u2_exit_burst = n;
            }
        } else if init.param_int("EXT").unwrap_or(0) == 0 {
            host.enumerate_and_loopback(&sizes, init.param_int("ADDR").unwrap_or(5) as u8, seed);
        }
        let ux_phase = !looped && init.param_int("EXT").unwrap_or(0) == 0 && init.param_int("UX").unwrap_or(1) != 0 && !init.test_plusarg("USB3_NOUX");
        if ux_phase {
            for (ux, fill) in [(Ux::U1, 0x31u8), (Ux::U2, 0x32)] {
                let data: Vec<u8> = (0..100u32).map(|i| (i as u8).wrapping_add(fill)).collect();
                host.jobs.push_back(Job::GoUx(ux));
                // stay in the low power state long enough for the PHY to reach P1 / P2 (the host would otherwise wake the link at once)
                // +USB3_UXDELAY=n: the delay in ticks (default 5000 = 10 us; a delay under 8 us puts the host's exit inside the LAU sender's PM_ENTRY_TIMER, U3-P14)
                host.jobs.push_back(Job::Delay(init.plusarg("USB3_UXDELAY=").and_then(|v| v.parse().ok()).unwrap_or(5000)));
                host.jobs.push_back(Job::BulkOut(data.clone()));
                host.jobs.push_back(Job::BulkIn { expect: data });
            }
        }
        // +USB3_FWPROG (the RTL needs FWS, README 7.50): the firmware status ECN's requests: GET_DESCRIPTOR(BOS), GET_FW_STATUS (state, hash), SET_FW_STATUS (disallow), GET_FW_STATUS, SET_FW_STATUS (allow)
        if init.test_plusarg("USB3_FWPROG") {
            let ctl = |s: [u8; 8]| Job::Control { setup: s, out: Vec::new() };
            host.jobs.push_back(ctl([0x80, 6, 0, 0x0f, 0, 0, 0xff, 0]));
            host.jobs.push_back(Job::ExpectIn(vec![5, 0x0f, 13, 0, 1, 8, 0x10, 0x11, 1, 3, 0, 0, 0]));
            host.jobs.push_back(ctl([0x80, 0x1a, 0, 0, 0, 0, 1, 0]));
            host.jobs.push_back(Job::ExpectIn(vec![1]));
            host.jobs.push_back(ctl([0x80, 0x1a, 1, 0, 0, 0, 32, 0]));
            host.jobs.push_back(Job::ExpectIn((0..32u8).map(|i| i.wrapping_mul(7).wrapping_add(3)).collect()));
            host.jobs.push_back(ctl([0x00, 0x1b, 0, 0, 0, 0, 0, 0]));
            host.jobs.push_back(ctl([0x80, 0x1a, 0, 0, 0, 0, 1, 0]));
            host.jobs.push_back(Job::ExpectIn(vec![0]));
            host.jobs.push_back(ctl([0x00, 0x1b, 1, 0, 0, 0, 0, 0]));
            host.jobs.push_back(ctl([0x80, 0x1a, 0, 0, 0, 0, 1, 0]));
            host.jobs.push_back(Job::ExpectIn(vec![1]));
        }
        // +USB3_OTGPROG (the RTL needs OTG, README 7.52): the role swap of OTG supplement 3.0 5.4.1: the OTG descriptor, SET_FEATURE(B3_RSP_ENABLE), the device's INITIATE notification,
        // SET_FEATURE(NTF_HOST_REL) (+USB3_OTG_HOSTLATE=ticks later), the device's CONFIRM, a Warm Reset
        if init.test_plusarg("USB3_OTGPROG") {
            let ctl = |s: [u8; 8]| Job::Control { setup: s, out: Vec::new() };
            host.jobs.push_back(Job::Mark(1));
            host.jobs.push_back(ctl([0x80, 6, 0, 9, 0, 0, 5, 0]));
            host.jobs.push_back(Job::Mark(2));
            host.jobs.push_back(ctl([0x00, 3, 52, 0, 0, 0, 0, 0]));
            host.jobs.push_back(Job::Mark(3));
            host.jobs.push_back(Job::WaitNotification(4));
            host.jobs.push_back(Job::Mark(4));
            host.jobs.push_back(Job::Delay(init.plusarg("USB3_OTG_HOSTLATE=").and_then(|v| v.parse().ok()).unwrap_or(10)));
            host.jobs.push_back(ctl([0x00, 3, 51, 0, 0, 0, 0, 0]));
            host.jobs.push_back(Job::Mark(5));
            host.jobs.push_back(Job::WaitNotification(4));
            host.jobs.push_back(Job::Mark(6));
            host.jobs.push_back(Job::Mark(7));
            host.jobs.push_back(Job::WarmReset);
        }
        // +USB3_LANESKEW=n (two-lane runs): the host's lane 1 trails lane 0 by n lane ticks of 2000 ps; 3 is within Table 6-34 (the RTL de-skews), 4 is not (U3-W1)
        if let Some(n) = init.plusarg("USB3_LANESKEW=").and_then(|v| v.parse::<u32>().ok()) {
            host.mac.fault = usb3::mac::Fault::LaneSkew(n);
        }
        host.fault_retry_nrdy = init.test_plusarg("USB3_HOSTFAULT");
        host.fault_skip_ping = init.test_plusarg("USB3_ISOFAULT");
        host.fault_prime_nump0 = init.test_plusarg("USB3_STREAMFAULT");
        // +USB3_ISOOUTFAULT=1 / 2: the isochronous OUT packets carry sequence number 2 / the last one has LPF 0 (U3-I5 / U3-I6)
        host.fault_iso_out = init.plusarg("USB3_ISOOUTFAULT=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0);
        // +USB3_ISOPKTS=n +USB3_ISOBURST=b: isochronous service intervals of n data packets (the RTL's ISO_PKTS), read with ACK TPs of at most b packets (README 7.29)
        host.iso_pkts = init.plusarg("USB3_ISOPKTS=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(2);
        host.iso_burst = init.plusarg("USB3_ISOBURST=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(2);
        host.fault_iso_seq = init.test_plusarg("USB3_ISOSEQFAULT");
        let iso = init.param_int("ISO").unwrap_or(0) != 0;
        // SINB: multi-packet bulk IN streams (README 7.34, 7.42): four programs (bursts, a retry inside a burst, a retry at a burst end with a Deferred restart); the Deferred ACK is the stand-in for a hub
        let sinb = init.param_int("SINB").unwrap_or(0) != 0;
        host.fault_sin_retry = init.test_plusarg("USB3_SINFAULT");
        let hub = (iso || sinb) && !init.test_plusarg("USB3_NOHUB");
        if sinb {
            host.streams_burst_program(4, 2, None, false, false);
            host.streams_burst_program(5, 2, Some(2), true, true);
            host.streams_burst_program(4, 2, Some(1), false, false);
            host.streams_burst_program(5, 1, None, false, false);
        }
        if iso {
            // bulk IN streams (device-started streams, then a rejected proposal followed by a host initiated Move Data) and isochronous IN service intervals (PING first)
            host.streams_program(3, false);
            host.streams_program(2, true);
            host.jobs.push_back(Job::IsoIn { intervals: 6 });
            // isochronous OUT service intervals (no PING, no handshake) and the device's report of what it accepted
            host.iso_out_program(6);
            // bulk OUT streams (README 7.12): three streams with a burst end and a retry, then two with a rejected proposal (NoStream, host initiated Move Data) whose Prime is a deferred
            // data packet header (the stand-in for a hub, so the checker is told there is one; +USB3_NOHUB tells it there is none: fault run for U3-S6)
            host.streams_out_program(3, false, false);
            host.streams_out_program(2, true, true);
        }
        let pm = init.param_int("PM").unwrap_or(0);
        if pm == 3 {
            // inband reset scenario: a Hot Reset in the middle of a flow-controlled IN, the device enumerated again, a Warm Reset, enumerated again
            let data: Vec<u8> = (0..300u32).map(|i| (i * 3) as u8).collect();
            host.jobs.push_back(Job::BulkOut(data.clone()));
            host.jobs.push_back(Job::BulkInHotReset { expect: data });
            host.enumerate_and_loopback(&[64], init.param_int("ADDR").unwrap_or(5) as u8 + 4, seed ^ 5);
            if let Some(u) = init.plusarg("USB3_WARMUX=").and_then(|v| v.parse::<u8>().ok()) {
                // Warm Reset out of a low power state (Figure 6-34): the upstream port first answers the LFPS as an exit handshake, then declares the Warm Reset
                host.jobs.push_back(Job::GoUx(match u {
                    1 => Ux::U1,
                    2 => Ux::U2,
                    _ => Ux::U3,
                }));
                host.jobs.push_back(Job::Delay(5000));
            }
            host.jobs.push_back(Job::WarmReset);
            host.enumerate_and_loopback(&[64], init.param_int("ADDR").unwrap_or(5) as u8 + 8, seed ^ 9);
            host.job_timeout = 500_000_000;
        } else if pm != 0 {
            // device-initiated power management scenario (the RTL needs DEV_PM_IDLE / ECHO_DELAY / DEV_WAKE / U3_WAKE): enable function remote wake, let the device request U1,
            // leave U1 / U2 by the device's ERDY, suspend to U3 and let the device wake the link and send FUNCTION_WAKE. PM 2 (or +USB3_NOWAKE_ENABLE) does not enable remote wake.
            let nowake = pm == 2 || init.test_plusarg("USB3_NOWAKE_ENABLE");
            let data: Vec<u8> = (0..300u32).map(|i| (i * 3) as u8).collect();
            let idx: u16 = if nowake { 0x0100 } else { 0x0200 };
            let mut s = [0x01u8, 3, 0, 0, 0, 0, 0, 0];
            s[4..6].copy_from_slice(&idx.to_le_bytes());
            // U1_ENABLE (selector 48, device recipient): lets the device initiate U1 entry (9.4.9)
            if !nowake {
                host.jobs.push_back(Job::Control { setup: [0x00, 3, 48, 0, 0, 0, 0, 0], out: Vec::new() });
            }
            host.jobs.push_back(Job::Control { setup: s, out: Vec::new() });
            if !nowake {
                host.jobs.push_back(Job::WaitLink(L::U1));
                host.jobs.push_back(Job::Delay(4000));
                host.jobs.push_back(Job::BulkOut(data.clone()));
                host.jobs.push_back(Job::BulkIn { expect: data.clone() });
                for ux in [Ux::U1, Ux::U2] {
                    host.jobs.push_back(Job::BulkOut(data.clone()));
                    host.jobs.push_back(Job::BulkInUx { expect: data.clone(), ux });
                }
            }
            host.jobs.push_back(Job::GoUx(Ux::U3));
            if !nowake {
                host.jobs.push_back(Job::WaitNotification(NOTIF_FUNCTION_WAKE));
            }
            host.jobs.push_back(Job::WaitU0);
            host.jobs.push_back(Job::BulkOut(data.clone()));
            host.jobs.push_back(Job::BulkIn { expect: data });
            host.job_timeout = 500_000_000;
        }
        Usb3PipeHost {
            p: Ports {
                reset_n: idx_in(init, "reset_n"),
                power_down: idx_in(init, "power_down"),
                tx_data: idx_in(init, "tx_data"),
                tx_data_k: idx_in(init, "tx_data_k"),
                tx_elec_idle: idx_in(init, "tx_elec_idle"),
                tx_detect_rx: idx_in(init, "tx_detect_rx"),
                rx_termination: idx_in(init, "rx_termination"),
                rx_polarity: idx_in(init, "rx_polarity"),
                rate: idx_in(init, "rate"),
                tx_start_block: idx_in(init, "tx_start_block"),
                tx_sync_header: idx_in(init, "tx_sync_header"),
                tx_data_valid: idx_in(init, "tx_data_valid"),
                tx_ones_zeros: idx_in(init, "tx_ones_zeros"),
                serdes_arch: idx_in(init, "serdes_arch"),
                tx_data10: idx_in(init, "tx_data10"),
                rx_data10: idx_out(init, "rx_data10"),
                phy_status: idx_out(init, "phy_status"),
                rx_valid: idx_out(init, "rx_valid"),
                rx_data: idx_out(init, "rx_data"),
                rx_data_k: idx_out(init, "rx_data_k"),
                rx_elec_idle: idx_out(init, "rx_elec_idle"),
                rx_status: idx_out(init, "rx_status"),
                rx_start_block: idx_out(init, "rx_start_block"),
                rx_sync_header: idx_out(init, "rx_sync_header"),
                rx_data_valid: idx_out(init, "rx_data_valid"),
                phy_g2: idx_out(init, "phy_g2"),
                power_down1: idx_in(init, "power_down1"),
                tx_data1: idx_in(init, "tx_data1"),
                tx_data_k1: idx_in(init, "tx_data_k1"),
                tx_elec_idle1: idx_in(init, "tx_elec_idle1"),
                tx_detect_rx1: idx_in(init, "tx_detect_rx1"),
                rx_termination1: idx_in(init, "rx_termination1"),
                rx_polarity1: idx_in(init, "rx_polarity1"),
                phy_status1: idx_out(init, "phy_status1"),
                rx_valid1: idx_out(init, "rx_valid1"),
                rx_data1: idx_out(init, "rx_data1"),
                rx_data_k1: idx_out(init, "rx_data_k1"),
                rx_elec_idle1: idx_out(init, "rx_elec_idle1"),
                rx_status1: idx_out(init, "rx_status1"),
                tx_start_block1: idx_in(init, "tx_start_block1"),
                tx_sync_header1: idx_in(init, "tx_sync_header1"),
                rx_start_block1: idx_out(init, "rx_start_block1"),
                rx_sync_header1: idx_out(init, "rx_sync_header1"),
                rx_data_valid1: idx_out(init, "rx_data_valid1"),
            },
            name: init.instance.to_string(),
            host,
            phy: {
                let mut p = Phy::new(PhyTiming::default());
                p.pair_swapped = init.plusarg("USB3_POLARITY=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0) & 1 != 0;
                p.fault = match init.plusarg("USB3_PHYFAULT=").and_then(|v| v.parse::<u8>().ok()) {
                    Some(1) => PhyFault::RxBadSyncHeader,
                    Some(2) => PhyFault::RxStartEveryByte,
                    Some(3) => PhyFault::TxBlockMix,
                    Some(4) => PhyFault::TxBlockMixCtl,
                    Some(5) => PhyFault::TxPatBit,
                    Some(9) => PhyFault::SerdesRxStatus,
                    _ => PhyFault::None,
                };
                p
            },
            phy2: (init.param_int("LANES").unwrap_or(1) == 2).then(|| {
                let mut p = Phy2::new(PhyTiming::default());
                let m = init.plusarg("USB3_POLARITY=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0);
                p.lane[0].pair_swapped = m & 1 != 0;
                p.lane[1].pair_swapped = m & 2 != 0;
                // +USB3_PHYFAULT=5 / +USB3_PHYFAULT1=5: one bit of an unencoded compliance pattern of lane 0 / lane 1 is inverted (README 7.46)
                for (l, key) in ["USB3_PHYFAULT=", "USB3_PHYFAULT1="].into_iter().enumerate() {
                    if init.plusarg(key).and_then(|v| v.parse::<u8>().ok()) == Some(5) {
                        p.lane[l].fault = PhyFault::TxPatBit;
                    }
                }
                p
            }),
            pchk1: pipe_chk(init.param_int("BHASSOC").unwrap_or(0) != 0),
            out1: PhySigs { rx_elec_idle: true, phy_status: true, ..Default::default() },
            pchk: pipe_chk(init.param_int("BHASSOC").unwrap_or(0) != 0),
            p71: p71_checker(),
            lchk: Checker::new({
                let mk = |mut c: CheckCfg, ticks_ps: u64| {
                    c.rev = rev;
                    c.retimers = retimers;
                    c.tseq_sets = tseq;
                    c.stream_eps = 1 << EP_STREAM;
                    c.stream_out_eps = 1 << EP_STREAM_OUT;
                    c.hub = hub || hubr;
                    c.hub_events = hubr;
                    c.hub_ports = [false, hubr];
                    c.header_errors = u32::from(init.test_plusarg("USB3_HDRDECL"));
                    if hubr {
                        // the forwarding latency of the hubs below this link, in both directions (tHubDelay each way, README 7.47)
                        c.resp_extra_ns = HUB_RESP_EXTRA_NS * hubs as u64;
                        if init.param_int("HUBT").unwrap_or(0) & 32 != 0 {
                            // a PING for a link in U1 is answered after its exit (defined here: 20 us)
                            c.resp_extra_ns += 20_000;
                        }
                    }
                    c.iso_eps = 1 << EP_ISO;
                    c.iso_out_eps = 1 << EP_ISO_OUT;
                    c.iso_mps = ISO_MPS as u16;
                    c.poll_timeout = poll_to * TICK_PS / ticks_ps;
                    c.compliance = compliance;
                    c.comp_max = if neg && hcap2 { 16 } else { 8 };
                    // +USB3_BERTERR=n: line errors the harness declares (U3-B4 allows this many differing BDAT symbols in the slave's retransmission)
                    c.bert_channel_errors = berr;
                    if let Some(u) = ux_exit_us {
                        c.ux_exit_ps = u * 1_000_000;
                    }
                    c.act_timeout = act_to * TICK_PS / ticks_ps;
                    if warm != 0 {
                        // scaled Warm Reset limits (defined here): tReset 0.8..1.2 x WARM, the upstream declares the detection within 0.1..0.5 x WARM, bursts of at least WARM / 12 are read as Warm Reset
                        let w = warm * TICK_PS / ticks_ps;
                        c.warm_class = w / 12;
                        c.treset = (w * 8 / 10, w * 12 / 10);
                        c.treset_delay = (w / 10, w / 2);
                    }
                    c
                };
                let g1 = mk(CheckCfg::default(), TICK_PS);
                if neg { CheckCfg::auto(g1, mk(CheckCfg::gen2(), G2_TICK_PS)) } else { g1 }
            }),
            enc: Encoder::default(),
            dec: LineDec { inv: [false; 2], rd: Rd::Minus, free: true, rd2: [Rd::Minus; 2], free2: [true; 2] },
            h2d: LWire::with_flight(if hubr { wire_ps } else { 0 }),
            d2h: LWire::with_flight(if hubr { wire_ps } else { 0 }),
            host_next: 0,
            enc_gen2: false,
            g2_out: false,
            now_ps: 0,
            trace: init.test_plusarg("USB3_TRACE"),
            host_delay: init.plusarg("USB3_HOSTDELAY=").and_then(|v| v.parse().ok()).unwrap_or(0),
            neg,
            g2_seen: false,
            x2_seen: false,
            trace_log: Vec::new(),
            ring: VecDeque::new(),
            last_st: L::Disabled,
            out: PhySigs { rx_elec_idle: true, phy_status: true, ..Default::default() },
            cyc: 0,
            quiet: init.test_plusarg("USB3_QUIET"),
            printed_l: 0,
            printed_p: 0,
            first_violation: None,
            settle: init.plusarg("USB3_SETTLE=").and_then(|v| v.parse().ok()).unwrap_or(20_000),
            reported: false,
            ux_phase,
            looped,
            lb_slave,
            loop_end: None,
            pol_mask: init.plusarg("USB3_POLARITY=").and_then(|v| v.parse().ok()).unwrap_or(0),
            loop_rec,
            host_pol: { let m = init.plusarg("USB3_HOSTPOL=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0); [m & 1 != 0, m & 2 != 0] },
            bh_mask: init.plusarg("USB3_BHERR=").and_then(|v| v.split(',').next().and_then(|x| x.parse().ok())).unwrap_or(0),
            bh_decl: init.test_plusarg("USB3_BHDECL"),
            bh_decl_cyc: None,
            bh_assoc: init.param_int("BHASSOC").unwrap_or(0) != 0,
            bh_lane: init.plusarg("USB3_BHERR=").and_then(|v| v.split(',').nth(1).and_then(|x| x.parse().ok())).unwrap_or(0),
            rig,
            down: if !hubr { Vec::new() } else { (0..NLINKS).map(|li| DownRig {
                phy_d: Phy::new(PhyTiming::default()),
                phy_v: Phy::new(PhyTiming::default()),
                pchk_d: PipeChecker::default(),
                pchk_v: PipeChecker::default(),
                chk: Checker::new(CheckCfg { tseq_sets: tseq, poll_timeout: poll_to, act_timeout: act_to, hub: true, hub_events: true, hub_ports: [true, li % ndp == 0 && li / ndp + 1 < hubs], warm_class: if warm != 0 { warm / 12 } else { CheckCfg::default().warm_class }, treset: if warm != 0 { (warm * 8 / 10, warm * 12 / 10) } else { CheckCfg::default().treset }, treset_delay: if warm != 0 { (warm / 10, warm / 2) } else { CheckCfg::default().treset_delay }, payload_errors: u32::from(init.test_plusarg("USB3_PAYDECL")), header_errors: u32::from(init.test_plusarg("USB3_HDRDECL")), resp_extra_ns: (if li % ndp == 0 && li / ndp < hubs { HUB_RESP_EXTRA_NS * (hubs - 1 - li / ndp) as u64 } else { 0 }) + if init.param_int("HUBT").unwrap_or(0) & 32 != 0 { 20_000 } else { 0 }, stream_eps: 1 << EP_STREAM, stream_out_eps: 1 << EP_STREAM_OUT, ..CheckCfg::default() }),
                ld: LineItem::Idle,
                lv: LineItem::Idle,
                od: PhySigs { rx_elec_idle: true, phy_status: true, ..Default::default() },
                ov: PhySigs { rx_elec_idle: true, phy_status: true, ..Default::default() },
            }).collect() },
            sp: (0..NLINKS).map(|i| [SidePorts::new(init, &format!("d{i}_")), SidePorts::new(init, &format!("v{i}_"))]).collect(),
            printed_h: 0,
            rt: init.test_plusarg("USB3_RETIMER").then(|| RtRig {
                // +USB3_RETIMER: a re-timer implementing the ECNs (a timer per port); +USB3_RETIMER=r1.0 the single timer of R1.0; +USB3_RTFAULT=1 / 2 its exit 30 us / 75 us after the handshake
                rt: ReTimer::new(
                    if init.plusarg("USB3_RETIMER=").is_some_and(|v| v == "r1.0") { RtMode::Single } else { RtMode::PerPort },
                    match init.plusarg("USB3_RTFAULT=").and_then(|v| v.parse::<u8>().ok()) { Some(1) => RtFault::Early, Some(2) => RtFault::Late, _ => RtFault::None },
                    tseq,
                ),
                to_phy: LWire::default(),
                from_phy: LWire::default(),
                mon: Observer::default(),
                chk: RetimerChecker::new(rev),
                dbg: Default::default(),
            }),
            extra_cnt: Vec::new(),
            ext_v: Vec::new(),
            ext_printed: 0,
            otg: init.test_plusarg("USB3_OTGPROG").then(|| OtgRig { chk: RspChecker::with_scale(init.plusarg("USB3_OTG_SCALE=").and_then(|v| v.parse().ok()).unwrap_or(10000)), seen: 0, nseen: 0, events: 0 }),
            line_err: init.plusarg("USB3_LINEERR=").and_then(|v| v.parse().ok()).unwrap_or(0),
            line_err_n: 0,
            ess: (init.param_int("ESS").unwrap_or(0) != 0).then(|| {
                let mut evs: Vec<(u64, u8)> = (0..8)
                    .filter_map(|i| Some((init.plusarg(&format!("SBT{i}="))?.parse::<u64>().ok()?, init.plusarg(&format!("SBC{i}="))?.parse::<u8>().ok()?)))
                    .collect();
                evs.sort();
                let mut chk = EssChecker::new(if init.param_int("ESSK").unwrap_or(0) != 0 { EssKind::HubUfp } else { EssKind::PeriphUfp }, rev);
                chk.enter(0);
                EssRig { chk, evs, next: 0, prev_pd: 2, prev_det: false, exits: 0 }
            }),
            hubchk: (0..hubs).map(|h| HubChecker::new(HubCfg { depth: h as u8, nports: ndp, w_hub_delay_ns: u64::from(RTL_HUB_DELAY_NS), link_delay_units: 0, ldm_flight_ps: wire_ps, q_probe: if init.param_int("HUBT").unwrap_or(0) & 32 != 0 { 8 } else { 0 }, port_mbps: Vec::new(), warm_ps: if warm != 0 { warm * TICK_PS * 12 / 10 } else { 120_000_000_000 } })).collect(),
            n_hub_ports: ndp,
            ext: init.param_int("EXT").unwrap_or(0) != 0,
            comp: init.test_plusarg("USB3_COMPLIANCE").then(|| CompTester { dwell: init.plusarg("USB3_DWELL=").and_then(|v| v.parse().ok()).unwrap_or(8000), started: None, pings: 0, next_ping: 0, ping_until: 0, done: false, npat: if neg && hcap2 { 17 } else { 9 }, ping_lane: init.plusarg("USB3_PINGLANE=").and_then(|v| v.parse().ok()).unwrap_or(0) }),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive(io);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let p = &self.p;
        let x = [p.reset_n, p.power_down, p.tx_data, p.tx_data_k, p.tx_elec_idle, p.tx_detect_rx, p.rx_termination, p.rx_polarity].iter().any(|&i| io.input_has_x(i));
        let reset_n = !io.input_has_x(p.reset_n) && io.input_u64(p.reset_n) & 1 != 0;
        let m = MacSigs {
            reset_n,
            power_down: if io.input_has_x(p.power_down) { 2 } else { (io.input_u64(p.power_down) & 3) as u8 },
            tx_data: (io.input_u64(p.tx_data) & 0xff) as u8,
            tx_data_k: io.input_u64(p.tx_data_k) & 1 != 0,
            tx_elec_idle: io.input_has_x(p.tx_elec_idle) || io.input_u64(p.tx_elec_idle) & 1 != 0,
            tx_detect_rx: !io.input_has_x(p.tx_detect_rx) && io.input_u64(p.tx_detect_rx) & 1 != 0,
            rate: if io.input_has_x(p.rate) { 0 } else { (io.input_u64(p.rate) & 15) as u8 },
            tx_start_block: !io.input_has_x(p.tx_start_block) && io.input_u64(p.tx_start_block) & 1 != 0,
            tx_sync_header: if io.input_has_x(p.tx_sync_header) { 0 } else { (io.input_u64(p.tx_sync_header) & 15) as u8 },
            tx_data_valid: io.input_has_x(p.tx_data_valid) || io.input_u64(p.tx_data_valid) & 1 != 0,
            tx_ones_zeros: !io.input_has_x(p.tx_ones_zeros) && io.input_u64(p.tx_ones_zeros) & 1 != 0,
            rx_termination: !io.input_has_x(p.rx_termination) && io.input_u64(p.rx_termination) & 1 != 0,
            rx_polarity: !io.input_has_x(p.rx_polarity) && io.input_u64(p.rx_polarity) & 1 != 0,
            rx_eidetect_disable: false,
            serdes_arch: !io.input_has_x(p.serdes_arch) && io.input_u64(p.serdes_arch) & 1 != 0,
            tx_data10: (io.input_u64(p.tx_data10) & 0x3ff) as u16,
        };
        let _ = x;
        let t_now = io.time();
        if let Some(o) = self.otg.as_mut() {
            // a HOST_ROLE_REQUEST device notification (Notification Type 4) at the cycle it arrives
            while o.nseen < self.host.stats.notifications.len() {
                let (ntype, dnp) = self.host.stats.notifications[o.nseen];
                o.nseen += 1;
                if ntype == 4 {
                    o.chk.ev(t_now, OtgEv::HostRoleRequest { ntype, phase: (dnp & 3) as u8, reserved_zero: dnp >> 2 == 0 });
                }
            }
            while o.seen < self.host.stats.marks.len() {
                let (code, desc, _) = self.host.stats.marks[o.seen].clone();
                o.seen += 1;
                o.events += 1;
                match code {
                    1 => o.chk.ev(t_now, OtgEv::Configured),
                    2 => {
                        if let Some(m) = check_otg_descriptor(&desc, true) {
                            self.ext_v.push((OtgRule::Descriptor.id(), m));
                        }
                    }
                    3 => o.chk.ev(t_now, OtgEv::SetB3RspEnable { ok: true, device_rsp_capable: true }),
                    5 => o.chk.ev(t_now, OtgEv::SetNtfHostRel),
                    7 => o.chk.ev(t_now, OtgEv::WarmReset),
                    _ => {}
                }
            }
            o.chk.advance(t_now);
            let v = std::mem::take(&mut o.chk.v);
            self.ext_v.extend(v.into_iter().map(|x| (x.rule.id(), x.msg)));
        }
        if let Some(e) = self.ess.as_mut() {
            while e.next < e.evs.len() && self.cyc >= e.evs[e.next].0 {
                let c = e.evs[e.next].1;
                e.next += 1;
                match c {
                    1 => e.chk.ev(t_now, EssEv::VbusValid),
                    2 => {
                        e.chk.ev(t_now, EssEv::VbusInvalid);
                        e.chk.enter(t_now);
                    }
                    3 => e.chk.ev(t_now, EssEv::Usb2BusReset),
                    4 => e.chk.ev(t_now, EssEv::Directed),
                    5 => e.chk.enter(t_now),
                    _ => {}
                }
            }
            if (e.prev_pd == 3 && m.power_down != 3) || (m.tx_detect_rx && !e.prev_det) {
                e.exits += u64::from(e.chk.disabled());
                e.chk.rx_detect(t_now);
            }
            e.chk.advance(t_now);
            let v = std::mem::take(&mut e.chk.v);
            self.ext_v.extend(v.into_iter().map(|x| (x.rule.id(), x.msg)));
            e.prev_pd = m.power_down;
            e.prev_det = m.tx_detect_rx;
        }
        let m1 = MacSigs {
            power_down: if io.input_has_x(p.power_down1) { 2 } else { (io.input_u64(p.power_down1) & 3) as u8 },
            tx_data: (io.input_u64(p.tx_data1) & 0xff) as u8,
            tx_data_k: io.input_u64(p.tx_data_k1) & 1 != 0,
            tx_elec_idle: io.input_has_x(p.tx_elec_idle1) || io.input_u64(p.tx_elec_idle1) & 1 != 0,
            tx_detect_rx: !io.input_has_x(p.tx_detect_rx1) && io.input_u64(p.tx_detect_rx1) & 1 != 0,
            rx_termination: !io.input_has_x(p.rx_termination1) && io.input_u64(p.rx_termination1) & 1 != 0,
            rx_polarity: !io.input_has_x(p.rx_polarity1) && io.input_u64(p.rx_polarity1) & 1 != 0,
            tx_start_block: !io.input_has_x(p.tx_start_block1) && io.input_u64(p.tx_start_block1) & 1 != 0,
            tx_sync_header: if io.input_has_x(p.tx_sync_header1) { 0 } else { (io.input_u64(p.tx_sync_header1) & 15) as u8 },
            ..m
        };
        self.cyc += 1;
        let t = io.time();
        // the host runs once the MAC is out of reset (its link starts when the device terminates); it ticks at its own period (2000 ps, 825 ps once it negotiated Gen 2) and
        // samples the PHY's output at its own instants, before this edge's PHY output is put on the wire
        // +USB3_HOSTDELAY=n: the host keeps silent for n cycles after Reset# (a partner that is late: fault run for U3-N3)
        let host_on = reset_n && self.cyc > self.host_delay && self.comp.is_none();
        if !host_on {
            self.host_next = t;
        }
        while host_on && self.host_next < t {
            self.host_step();
        }
        // the PHY samples the host's line at this edge before a host tick at this very instant puts its output (a receiver sees what was put strictly before its instant)
        let mut rt_tx0: Option<LineItem> = None;
        let rt_per = if self.rate() == 1 { G2_TICK_PS } else { TICK_PS };
        let line_in = if let Some(r) = self.rt.as_mut() {
            let per = rt_per;
            let rx0 = self.h2d.sample(t);
            let rx1 = r.from_phy.sample(t);
            // what the re-timer put at an earlier tick reaches the PHY now (a receiver sees what was put strictly before its instant)
            let to_phy = r.to_phy.sample(t);
            let tx = r.rt.step(t, [rx0, rx1]);
            r.mon.step(t, [rx0, rx1], tx);
            if self.trace {
                let l = r.rt.log();
                if r.dbg != (l, r.rt.open_at()) {
                    r.dbg = (l, r.rt.open_at());
                    self.trace_log.push(format!("RETIMER t={t} hs={:?} bursts={:?} open={:?}", l.hs, l.bursts, r.rt.open_at()));
                }
            }
            r.to_phy.put(tx[1], t, per);
            rt_tx0 = Some(tx[0]);
            to_phy
        } else {
            self.h2d.sample(t)
        };
        let line_in = match line_in {
            LineItem::Code(_) if self.line_err > 0 && self.host.mac.st == L::LoopActive => {
                self.line_err_n += 1;
                if self.line_err_n == self.line_err { LineItem::Code(0) } else { line_in }
            }
            other => other,
        };
        // the compliance tester puts its output after the PHY sampled this edge (as a host tick at the same instant does)
        if self.comp.is_some() {
            self.comp_step(t);
        }
        while host_on && self.host_next <= t {
            self.host_step();
        }
        if self.bh_mask != 0 && self.rate() == 1 && self.host.stats.bulk_out_bytes > 0 {
            let m = std::mem::take(&mut self.bh_mask);
            if self.bh_decl {
                // kind of error per lane: 1 a single-bit error the PHY corrects, 2 an uncorrectable one (the mask of `Checker::declare_bh_error`: bits 1:0 BH0, 3:2 BH1)
                let k: u8 = if m.count_ones() >= 2 { 2 } else { 1 };
                let mask = match (self.phy2.is_some(), self.bh_lane) {
                    (false, _) | (true, 0) => k,
                    (true, l) if l >= 2 => k | (k << 2),
                    _ => k << 2,
                };
                self.lchk.declare_bh_error(0, t, mask, self.bh_assoc);
                self.bh_decl_cyc = Some(self.cyc);
            }
            match self.phy2.as_mut() {
                Some(p2) if self.bh_lane >= 2 => {
                    // both lanes' headers of one block pair are wrong (7.3.13: BH0 and BH1 both invalid)
                    p2.lane[0].bh_inject = Some(m);
                    p2.lane[1].bh_inject = Some(m);
                }
                Some(p2) => p2.lane[self.bh_lane.min(1)].bh_inject = Some(m),
                None => self.phy.bh_inject = Some(m),
            }
        }
        let far = if self.comp.is_some() { reset_n && self.cyc > 64 } else { self.host.mac.term_on };
        let (ph, line_out) = if let Some(p2) = self.phy2.as_mut() {
            let (o, line_out) = p2.tick(&[m, m1], line_in, far);
            let (li, lo) = (split_lanes(line_in), split_lanes(line_out));
            self.pchk.cycle(&m, &o[0], li[0], lo[0], far);
            let rate_now = self.rate();
            p71_cycle(&mut self.p71, t, &m, &o[0], li[0], lo[0], far, rate_now);
            self.pchk1.cycle(&m1, &o[1], li[1], lo[1], far);
            self.out1 = o[1];
            (o[0], line_out)
        } else {
            let (ph, line_out) = self.phy.tick(&m, line_in, far);
            self.pchk.cycle(&m, &ph, line_in, line_out, far);
            let rate_now = self.rate();
            p71_cycle(&mut self.p71, t, &m, &ph, line_in, line_out, far, rate_now);
            (ph, line_out)
        };
        self.lchk.feed_ps(1, t, line_out);
        let per_out = if self.rate() == 1 { G2_TICK_PS } else { TICK_PS };
        if let Some(x) = rt_tx0 {
            // the re-timer's output towards the host goes on the line after the host's ticks of this instant (as the PHY's output does)
            self.d2h.put(x, t, per_out);
        }
        if let Some(r) = self.rt.as_mut() {
            r.from_phy.put(line_out, t, per_out);
        } else {
            self.d2h.put(line_out, t, per_out);
        }
        for (li, d) in self.down.iter_mut().enumerate() {
            // a link below an RTL hub: the hub's downstream port and the device (or the next hub), each behind a PHY, the PHYs facing each other (one symbol time of wire)
            let md = self.sp[li][0].mac(io);
            let mv = self.sp[li][1].mac(io);
            let (far_d, far_v) = (d.phy_v.term_out, d.phy_d.term_out);
            let (od, lo_d) = d.phy_d.tick(&md, d.lv, far_d);
            let (ov, lo_v) = d.phy_v.tick(&mv, d.ld, far_v);
            d.pchk_d.cycle(&md, &od, d.lv, lo_d, far_d);
            d.pchk_v.cycle(&mv, &ov, d.ld, lo_v, far_v);
            d.chk.feed_ps(0, t, lo_d);
            d.chk.feed_ps(1, t, lo_v);
            d.ld = lo_d;
            d.lv = lo_v;
            d.od = od;
            d.ov = ov;
        }
        if !self.hubchk.is_empty() {
            self.hub_step(t);
        }
        if self.trace && self.host.mac.st != self.last_st {
            self.last_st = self.host.mac.st;
            io.print(&format!("HOST t={t} ps st={:?} rate_g2={} phy_g2={}\n", self.last_st, self.host.mac.cfg.gen2, self.rate()));
        }
        for l in self.trace_log.drain(..) {
            io.print(&format!("{l}\n"));
        }
        self.now_ps = t;
        self.g2_out = self.rate() == 1;
        self.g2_seen |= self.g2_out;
        self.x2_seen |= self.host.mac.x2_on();
        self.out = ph;
        self.report(io);
        self.drive(io);
    }
}

impl Usb3PipeHost {
    /// The host model (an external driver pushes its jobs and reads its statistics).
    pub fn host_mut(&mut self) -> &mut Host {
        &mut self.host
    }

    /// How many violations the link checker and the PIPE checker hold (the owner of an external-mode instance looks at the IDs when it changes).
    pub fn violation_count(&self) -> usize {
        self.lchk.v.len() + self.pchk.v.len()
    }

    /// The rule IDs of the violations the link checker and the PIPE checker have reported so far (external mode: the owner merges them into its own lists).
    pub fn violation_ids(&self) -> Vec<&'static str> {
        self.lchk.v.iter().map(|v| v.rule.id()).chain(self.pchk.v.iter().map(|v| v.rule.id())).collect()
    }

    /// The hub checkers: the events of the link above and of each link below every hub, in time order, then the timers.
    fn hub_step(&mut self, t: u64) {
        let nd = self.n_hub_ports;
        // the events of every link once (the link below a hub is the link above the next one: both checkers need them)
        let host_ev = self.lchk.take_hub_events();
        let link_ev: Vec<Vec<HubEv>> = self.down.iter_mut().map(|d| d.chk.take_hub_events()).collect();
        for h in 0..self.hubchk.len() {
            let up = if h == 0 { host_ev.clone() } else { link_ev[(h - 1) * nd].clone() };
            let mut evs: Vec<(usize, HubEv)> = up.into_iter().map(|e| (usize::MAX, e)).collect();
            for p in 0..nd {
                evs.extend(link_ev[h * nd + p].iter().cloned().map(|e| (p, e)));
            }
            let end = |e: &HubEv| match e {
                HubEv::Hp { t1, .. } | HubEv::Dpp { t1, .. } | HubEv::Lfps { t1, .. } => *t1,
                HubEv::Link { t, .. } | HubEv::Lgo { t, .. } => *t,
            };
            evs.sort_by_key(|(_, e)| end(e));
            let hc = &mut self.hubchk[h];
            for (l, e) in &evs {
                if *l == usize::MAX {
                    hc.up_event(e);
                } else {
                    hc.down_event(*l, e);
                }
            }
            hc.advance(t);
            let v = std::mem::take(&mut hc.v);
            self.lchk.v.extend(v);
        }
    }

    /// One cycle of the compliance tester: the downstream line is idle, except for a Ping.LFPS burst (60 cycles = 120 ns, inside the 40..200 ns of 6.9.1) every `dwell` cycles
    /// once the device's compliance patterns have started (the checker saw CP0 symbols).
    fn comp_step(&mut self, t: u64) {
        let cyc = self.cyc;
        let seen = self.lchk.comp_patterns() > 0;
        let Some(c) = self.comp.as_mut() else { return };
        if c.started.is_none() && seen {
            c.started = Some(cyc);
            c.next_ping = cyc + c.dwell;
        }
        let mut item = LineItem::Idle;
        if c.started.is_some() && !c.done {
            // a Gen 2 capable port (NEG) runs CP0..CP16 (17 patterns, Table 6-14, 7.5.5.1), a Gen 1 port CP0..CP8; CP9 is dwelt on for more than its 65,536 symbol period so that the SYNC
            // ordered set repeats under the checker's eyes
            let npat = c.npat;
            if cyc >= c.next_ping && c.pings < npat {
                c.pings += 1;
                c.ping_until = cyc + 60;
                c.next_ping = cyc + if c.pings == 9 { c.dwell.max(70_000) } else { c.dwell };
            } else if c.pings >= npat && cyc >= c.next_ping {
                c.done = true;
            }
            if cyc < c.ping_until {
                // a Ping.LFPS on lane 1 (6.13.9: "upon receiving a Ping.LFPS on either lane") when the PHY has two lanes: odd numbered ones (mode 1) or all (mode 2)
                let on1 = self.phy2.is_some() && (c.ping_lane == 2 || (c.ping_lane == 1 && c.pings % 2 == 0));
                item = if on1 { LineItem::Lfps1 } else { LineItem::Lfps };
            }
        }
        self.lchk.feed_ps(0, t, item);
        self.h2d.put(item, t, TICK_PS);
    }

    /// One tick of the host at its own instant `host_next`: it samples what the PHY put on the line before that instant and puts its output on the host's line.
    fn host_step(&mut self) {
        let th = self.host_next;
        let rx_line = self.d2h.sample(th);
        let inv = [self.host_pol[0] ^ self.host.mac.rx_pol[0], self.host_pol[1] ^ self.host.mac.rx_pol[1]];
        if inv != self.dec.inv {
            // the groups change polarity here: the next group may start at either disparity
            self.dec.inv = inv;
            self.dec.free = true;
            self.dec.free2 = [true; 2];
        }
        let rx_item = self.dec.dec(rx_line);
        if self.trace
            && let Item::Sym(sy) = rx_item
        {
            self.ring.push_back((th, sy.d, sy.k));
            if self.ring.len() > 60 {
                self.ring.pop_front();
            }
        }
        let hp = self.host.mac.cfg.tick_ps;
        let term = self.phy2.as_ref().map_or(self.phy.term_out, |p| p.term_out());
        let tx_item = if let Some(rig) = self.rig.as_mut() {
            // host -- hub upstream port over a wire of their own; the hub's downstream port 1 is the device's partner
            let hrx = rig.u2h.sample(th);
            let urx = rig.h2u.sample(th);
            let to_hub = self.host.tick(hrx, rig.hub.up.term_on);
            rig.h2u.put(to_hub, th, hp);
            rig.chk.feed_ps(0, th, rig.enc_h.enc(to_hub));
            let to_host = rig.hub.tick_up(urx, self.host.mac.term_on, th);
            rig.u2h.put(to_host, th, hp);
            rig.chk.feed_ps(1, th, rig.enc_u.enc(to_host));
            let out = rig.hub.tick_down(0, rx_item, term, th);
            // the host's program starts when the port is enabled and has been reset (SetPortFeature(PORT_RESET), a Hot Reset of the device link, C_PORT_RESET)
            match rig.state {
                0 if self.host.mac.in_u0() && rig.hub.up.in_u0() && rig.hub.get_port_status(1).is_some_and(|(s, _)| s & PS_ENABLE != 0) => {
                    rig.hub.clear_port_feature(1, C_PORT_CONNECTION).ok();
                    rig.hub.set_port_feature(1, PORT_RESET).ok();
                    rig.state = 1;
                }
                1 if rig.hub.get_port_status(1).is_some_and(|(_, c)| c & PC_RESET != 0) => {
                    rig.hub.clear_port_feature(1, C_PORT_RESET).ok();
                    self.host.hold = false;
                    rig.state = 2;
                }
                _ => {}
            }
            out
        } else {
            self.host.tick(rx_item, term)
        };
        let g2 = self.host.mac.cfg.gen2;
        if g2 != self.enc_gen2 {
            self.enc_gen2 = g2;
            self.enc = if g2 { Encoder::new_gen2() } else { Encoder::default() };
        }
        let host_line = self.enc.enc(tx_item);
        self.lchk.feed_ps(0, th, host_line);
        self.h2d.put(host_line, th, hp);
        if self.trace {
            let lines: Vec<String> = self.host.mac.log.drain(..).collect();
            for l in lines {
                if l.contains("recovery") {
                    let r: Vec<String> = self.ring.iter().map(|(t, d, k)| format!("{t}:{d:02x}{}", if *k { "K" } else { "" })).collect();
                    self.trace_log.push(format!("RING {}", r.join(" ")));
                }
                self.trace_log.push(format!("HOSTLOG th={th} {l}"));
            }
        }
        self.host_next = th + self.host.mac.cfg.tick_ps;
    }

    /// The signalling rate of the PHY (lane 0 of a dual-lane PHY).
    fn rate(&self) -> u8 {
        self.phy2.as_ref().map_or_else(|| self.phy.rate(), |p| p.rate())
    }

    fn drive(&self, io: &mut Io<'_>) {
        let idle = PhySigs { rx_elec_idle: true, phy_status: true, ..Default::default() };
        for (li, sp) in self.sp.iter().enumerate() {
            match self.down.get(li) {
                Some(d) => {
                    sp[0].drive(io, &d.od);
                    sp[1].drive(io, &d.ov);
                }
                None => {
                    sp[0].drive(io, &idle);
                    sp[1].drive(io, &idle);
                }
            }
        }
        let o1 = &self.out1;
        io.set_output(self.p.phy_status1, u64::from(o1.phy_status));
        io.set_output(self.p.rx_valid1, u64::from(o1.rx_valid));
        io.set_output(self.p.rx_data1, u64::from(o1.rx_data));
        io.set_output(self.p.rx_data_k1, u64::from(o1.rx_data_k));
        io.set_output(self.p.rx_elec_idle1, u64::from(o1.rx_elec_idle));
        io.set_output(self.p.rx_status1, u64::from(o1.rx_status));
        io.set_output(self.p.rx_start_block1, u64::from(o1.rx_start_block));
        io.set_output(self.p.rx_sync_header1, u64::from(o1.rx_sync_header));
        io.set_output(self.p.rx_data_valid1, u64::from(o1.rx_data_valid));
        let o = &self.out;
        io.set_output(self.p.phy_status, u64::from(o.phy_status));
        io.set_output(self.p.rx_valid, u64::from(o.rx_valid));
        io.set_output(self.p.rx_data, u64::from(o.rx_data));
        io.set_output(self.p.rx_data_k, u64::from(o.rx_data_k));
        io.set_output(self.p.rx_elec_idle, u64::from(o.rx_elec_idle));
        io.set_output(self.p.rx_status, u64::from(o.rx_status));
        io.set_output(self.p.rx_data10, u64::from(o.rx_data10));
        io.set_output(self.p.rx_start_block, u64::from(o.rx_start_block));
        io.set_output(self.p.rx_sync_header, u64::from(o.rx_sync_header));
        io.set_output(self.p.rx_data_valid, u64::from(o.rx_data_valid));
        io.set_output(self.p.phy_g2, u64::from(self.g2_out));
    }

    /// Lane 1's PIPE violations join lane 0's list (the rule IDs are the same; the run ends on the first one like any other).
    fn pchk1_flush(&mut self, _io: &mut Io<'_>) {
        for v in std::mem::take(&mut self.pchk1.v) {
            self.pchk.v.push(v);
        }
    }

    fn report(&mut self, io: &mut Io<'_>) {
        self.pchk1_flush(io);
        for (li, d) in self.down.iter_mut().enumerate() {
            // the links below the RTL hubs: their violations join the run's lists
            let (mut nl, np, nq) = (std::mem::take(&mut d.chk.v), std::mem::take(&mut d.pchk_d.v), std::mem::take(&mut d.pchk_v.v));
            for v in &mut nl {
                v.msg = format!("[link {li}] {}", v.msg);
            }
            self.lchk.v.extend(nl);
            self.pchk.v.extend(np);
            self.pchk.v.extend(nq);
        }
        let lv = &self.lchk.v;
        while self.printed_l < lv.len() {
            if !self.quiet && self.printed_l < PRINT_LIMIT {
                io.print(&format!("USB3 VIOLATION [{}] {}\n", self.name, lv[self.printed_l]));
            }
            self.printed_l += 1;
            self.first_violation.get_or_insert(self.cyc);
        }
        if let Some(rig) = self.rig.as_ref() {
            while self.printed_h < rig.chk.v.len() {
                if !self.quiet && self.printed_h < PRINT_LIMIT {
                    io.print(&format!("USB3 VIOLATION [{}] hub link: {}\n", self.name, rig.chk.v[self.printed_h]));
                }
                self.printed_h += 1;
                self.first_violation.get_or_insert(self.cyc);
            }
        }
        while self.ext_printed < self.ext_v.len() {
            if !self.quiet && self.ext_printed < PRINT_LIMIT {
                io.print(&format!("USB3 VIOLATION [{}] {}: {}\n", self.name, self.ext_v[self.ext_printed].0, self.ext_v[self.ext_printed].1));
            }
            self.ext_printed += 1;
            self.first_violation.get_or_insert(self.cyc);
        }
        let pv = &self.pchk.v;
        while self.printed_p < pv.len() {
            if !self.quiet && self.printed_p < PRINT_LIMIT {
                io.print(&format!("PIPE VIOLATION [{}] {}\n", self.name, pv[self.printed_p]));
            }
            self.printed_p += 1;
            self.first_violation.get_or_insert(self.cyc);
        }
        if self.reported || self.ext {
            return;
        }
        let violated = self.first_violation.is_some();
        // a loopback run goes on for 60000 cycles after the host's exit handshake so that the slave's exit burst is measured too (U3-B5), and has a limit of its own
        if self.looped {
            // from Recovery (+USB3_LOOPREC) the host program is "done" at the U0 entry: the run waits for the host's Loopback exit (or 6,000,000 cycles)
            let exited = !self.loop_rec || self.host.mac.stats.lb_exits > 0 || self.cyc > 6_000_000;
            if self.lb_slave {
                // the RTL is the master: the run ends 60000 cycles after the host (the slave) left Loopback
                self.host.stats.done = self.host.mac.stats.lb_exits > 0;
            }
            if self.host.stats.done && exited && self.loop_end.is_none() {
                self.loop_end = Some(self.cyc + 60_000);
            }
            if self.cyc > 6_000_000 && !self.host.stats.done {
                self.host.stats.failed.get_or_insert("loopback did not finish in 6,000,000 cycles".into());
                self.host.stats.done = true;
                self.loop_end = Some(self.cyc);
            }
        }
        // a device that does not correct an inverted lane never completes the training (there is no rule for it: the symptom is a link that does not come up)
        if self.pol_mask != 0 && self.cyc > 3_000_000 && !self.host.stats.done && !self.reported {
            self.host.stats.failed.get_or_insert("polarity: the link did not come up with an inverted lane".into());
            self.host.stats.done = true;
        }
        let ended = if self.looped { self.loop_end.is_some_and(|e| self.cyc >= e) } else { self.host.stats.done } || self.comp.as_ref().is_some_and(|c| c.done);
        let ended = ended && self.bh_decl_cyc.is_none_or(|c| self.cyc > c + 4000);
        let settled = self.first_violation.is_some_and(|c| self.cyc > c + self.settle);
        if !(ended || settled) {
            return;
        }
        self.reported = true;
        if self.looped && ended && self.host.stats.failed.is_none() {
            // every BERC the master sent must have been answered with a BCNT (a slave that was not in Loopback.Active when the BRST arrived never answers)
            let (sent, got) = (self.host.mac.loopback().berc_tx as usize, self.host.mac.bert_reports().len());
            if got < sent {
                self.host.stats.failed = Some(format!("BERT: {sent} BERC sent, {got} BCNT received"));
            }
            // Gen 2 (no BERT): the blocks the master sent have to come back, none wrong
            if self.g2_seen && !self.lb_slave {
                let lb = self.host.mac.loopback();
                if lb.g2_rx_ok < 100 || lb.g2_rx_err > 0 {
                    self.host.stats.failed = Some(format!("Gen 2 loopback: {} blocks came back right, {} wrong", lb.g2_rx_ok, lb.g2_rx_err));
                }
            }
        }
        for d in self.down.iter_mut() {
            d.chk.finish_ps(self.now_ps);
            let nl = std::mem::take(&mut d.chk.v);
            self.lchk.v.extend(nl);
        }
        self.lchk.finish_ps(self.now_ps);
        if !self.hubchk.is_empty() {
            self.hub_step(self.now_ps);
        }
        if let Some(rig) = self.rig.as_mut() {
            rig.chk.finish_ps(self.now_ps);
            let v = std::mem::take(&mut rig.chk.v);
            self.lchk.v.extend(v);
        }
        if let Some(o) = self.otg.as_ref() {
            self.extra_cnt.push(("otg_marks", o.events));
        }
        if let Some(e) = self.ess.as_mut() {
            e.chk.advance(self.now_ps);
            let v = std::mem::take(&mut e.chk.v);
            self.ext_v.extend(v.into_iter().map(|x| (x.rule.id(), x.msg)));
            self.extra_cnt.push(("ess_exits", e.exits));
            self.extra_cnt.push(("ess_events", e.next as u64));
        }
        if let Some(r) = self.rt.as_mut() {
            r.chk.observe(&r.mon.log, r.mon.rx_eq, self.now_ps);
            let v = std::mem::take(&mut r.chk.v);
            self.lchk.v.extend(v);
            self.extra_cnt.push(("rt", u64::from(r.mon.rx_eq.is_some())));
            self.extra_cnt.push(("rt_skew_ns", r.mon.log.hs[0].zip(r.mon.log.hs[1]).map_or(0, |(a, b)| a.abs_diff(b) / 1000)));
        }
        // the re-timer and eSS.Disabled checks above add violations at the end of the run
        let violated = violated || !self.lchk.v.is_empty() || !self.ext_v.is_empty();
        let (nl, np) = (self.lchk.v.len() + self.ext_v.len(), self.pchk.v.len());
        for v in &self.lchk.v[self.printed_l.min(nl)..] {
            io.print(&format!("USB3 VIOLATION [{}] {v}\n", self.name));
        }
        let mut ids: Vec<&str> = self.lchk.v.iter().map(|v| v.rule.id()).chain(self.pchk.v.iter().map(|v| v.rule.id())).chain(self.ext_v.iter().map(|v| v.0)).collect();
        ids.sort_unstable();
        ids.dedup();
        let extra: String = self.extra_cnt.iter().map(|(k, v)| format!(" {k}={v}")).collect();
        let s = &self.host.stats;
        let m = &self.host.mac.stats;
        if violated || s.failed.is_some() {
            let why = match (&s.failed, violated) {
                (Some(f), true) => format!("{f}; link violations {nl}, PIPE violations {np}"),
                (Some(f), false) => f.clone(),
                (None, _) => format!("link violations {nl}, PIPE violations {np}"),
            };
            let hub = if self.hubchk.is_empty() {
                String::new()
            } else {
                format!(" [hub fwd {} def {} itp {} rst {} abt {} max {} ns]", self.hubchk.iter().map(|h| h.forwarded).sum::<u64>(), self.hubchk.iter().map(|h| h.deferred).sum::<u64>(), self.hubchk.iter().map(|h| h.itps).sum::<u64>(), self.hubchk.iter().map(|h| h.resets).sum::<u64>(), self.hubchk.iter().map(|h| h.aborted).sum::<u64>(), self.hubchk.iter().map(|h| h.max_delay_ps).max().unwrap_or(0) / 1000)
            };
            io.print(&format!("USB3 E2E FAIL [{}]: {why}{hub}\n", self.name));
        } else {
            io.print(&format!(
                "USB3 E2E PASS [{}] controls={} bulk_out={} bulk_in={} u1_entries={} u2_entries={} ux_exits={} recoveries={} itps={} hp_tx={} hp_rx={} ux_phase={} u3_entries={} dev_ux_entries={} dev_exits={} notifs={} hot_resets={} warm_resets={} streams={} iso_intervals={} iso_out={} streams_out={} so_retries={} so_bursts={} neg={} gen2={} gen1={} x2={} fb={} x1_end={} scd_dev={} comp_pats={} train_dev={} lb_exits={} bcnt={} bdat={} probes={} ec={} pol={} hpol={} scr_off={} lb_blk={} lb_berr={} hubfwd={} ldm={} sin_streams={} sin_pkts={} sin_bursts={} sin_retries={} sin_deferred={} sl_bcnt={} sl_bdat={} sl_brst={} hub_fwd={} hub_def={} hub_itp={} hub_rst={} hub_abt={} hub_ns={} hub_pm={} hub_prop={} hub_map={} hub_arb={} cycles={}{} link_violations=0 pipe_violations=0\n",
                self.name, s.controls, s.bulk_out_bytes, s.bulk_in_bytes, m.u1_entries, m.u2_entries, m.ux_exits, m.recoveries, s.itps, m.hp_tx, m.hp_rx, self.ux_phase as u8,
                m.u3_entries, (m.u1_entries + m.u2_entries + m.u3_entries).saturating_sub(m.lgo_tx), m.ux_exits.saturating_sub(m.exits_initiated), s.notifications.len(), s.hot_resets, s.warm_resets, s.streams, s.iso_intervals, s.iso_out_intervals, s.streams_out, s.so_retries, s.so_bursts, self.neg as u8, self.g2_seen as u8, (self.neg && !self.g2_seen) as u8, self.x2_seen as u8, m.fallbacks, (!self.host.mac.x2_on()) as u8, self.lchk.scd_count(1), self.lchk.comp_patterns(), self.lchk.attempts[1], m.lb_exits, self.host.mac.bert_reports().len(), self.host.mac.loopback().bdat_tx, self.host.mac.loopback().probes, self.host.mac.bert_reports().iter().copied().max().unwrap_or(0), self.pol_mask, m.polarity_fixes, m.scr_off, self.host.mac.loopback().g2_rx_ok, self.host.mac.loopback().g2_rx_err, self.rig.as_ref().map_or(0, |r| r.hub.stats.down_forwarded + r.hub.stats.up_forwarded), self.host.ldm_resp.answered, s.sin_streams, s.sin_pkts, s.sin_bursts, s.sin_retries, s.sin_deferred, self.host.mac.loopback().bcnt_tx, self.host.mac.loopback().bdat_rx, self.host.mac.loopback().brst_rx, self.hubchk.iter().map(|h| h.forwarded).sum::<u64>(), self.hubchk.iter().map(|h| h.deferred).sum::<u64>(), self.hubchk.iter().map(|h| h.itps).sum::<u64>(), self.hubchk.iter().map(|h| h.resets).sum::<u64>(), self.hubchk.iter().map(|h| h.aborted).sum::<u64>(), self.hubchk.iter().map(|h| h.max_delay_ps).max().unwrap_or(0) / 1000, self.hubchk.iter().map(|h| h.pm_entries).sum::<u64>(), self.hubchk.iter().map(|h| h.props).sum::<u64>(), self.hubchk.iter().map(|h| h.status_maps).sum::<u64>(), self.hubchk.iter().map(|h| h.arbitrations).sum::<u64>(), self.cyc, extra
            ));
        }
        io.print(&format!("USB3 RULES [{}] {}\n", self.name, ids.join(" ")));
        io.print(&format!("P71 RULES [{}] {}\n", self.name, self.p71.rule_set().join(" ")));
        for v in self.p71.v.iter().take(5) {
            io.print(&format!("P71 VIOLATION [{}] {} t={} ps: {}\n", self.name, v.rule.id(), v.t, v.msg));
        }
        io.finish();
    }
}

/// The PIPE 7.1 mode checker for a USB 3.x lane: USB mode, original PIPE architecture, 8-bit data path, PCLK generated on the PHY side ("defined here", `tb_usb3.sv`).
fn p71_checker() -> pipe71::checker::Checker {
    let mut cfg = pipe71::checker::Cfg::new(pipe71::Mode::Usb, pipe71::Arch::Original);
    cfg.pclk_input = false;
    cfg.deep_pm = false;
    pipe71::checker::Checker::new(cfg)
}

/// Map the usb3-pipe pins onto the PIPE 7.1 pins and run one PCLK of the mode checker. The model has no Width, PCLK Rate or RxStandby pins: the 8-bit path and the PCLK of the rate
/// (5 GT/s: 500 MHz, encoding 3; 10 GT/s: 1250 MHz, encoding 5, Table 6-5 sheet 12) follow Rate, RxStandby is asserted.
#[allow(clippy::too_many_arguments)]
fn p71_cycle(chk: &mut pipe71::checker::Checker, t: u64, m: &MacSigs, p: &PhySigs, line_in: LineItem, line_out: LineItem, far: bool, rate: u8) {
    use pipe71::pins::{Env, MacPins, PhyPins};
    let mp = MacPins {
        reset_n: m.reset_n,
        phy_mode: 1,
        serdes_arch: m.serdes_arch,
        power_down: m.power_down,
        rate: m.rate,
        width: 0,
        rx_width: 0,
        pclk_rate: if m.rate == 0 { 3 } else { 5 },
        tx_elec_idle: m.tx_elec_idle as u8,
        tx_detect_rx: m.tx_detect_rx,
        rx_standby: true,
        rx_termination: m.rx_termination,
        rx_ei_detect_disable: m.rx_eidetect_disable,
        tx_data_valid: m.tx_data_valid,
        tx_start_block: m.tx_start_block,
        deep_pm_req_n: true,
        ..MacPins::default()
    };
    let pp = PhyPins { phy_status: p.phy_status, rx_valid: p.rx_valid, rx_elec_idle: p.rx_elec_idle, rx_status: p.rx_status, rx_data_valid: p.rx_data_valid, rx_start_block: p.rx_start_block, power_present: true, ..PhyPins::default() };
    let hz = if rate == 0 { 500_000_000 } else { 1_212_121_212 };
    let env = Env { pclk_hz: hz, far_end: far, line_rx_idle: matches!(line_in, LineItem::Idle), line_rx_lfps: matches!(line_in, LineItem::Lfps | LineItem::Lfps1 | LineItem::LfpsBoth), line_tx_oob: matches!(line_out, LineItem::Lfps), ..Env::default() };
    chk.cycle(t, &mp, &pp, &env);
}
