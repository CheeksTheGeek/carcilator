// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Time synchronization (USB4 Chapter 7): fixed point time formats, the Follow-Up Packet and the Inter-Domain Time Stamp Packet (7.3.3), the time stamp asymmetry corrections
//! (7.2.3), the Time Sync Handshakes (Bi-Directional, Uni-Directional, Enhanced Uni-Directional with Inversed Bi-Directional and Adaptive Uni-Directional modes, 7.3.1) between a
//! Downstream and an Upstream Facing Port with their own clocks, and the computations of 7.4.1 (propagation delay, time offset, frequency offset). ECN "Clarification about TMU on
//! Low Power States" (handshakes pause while the transmitter is in CL0s / CL1 / CL2) and ECN "Configuration and Behavior When TMU is Disabled" are implemented in `Handshake`
//! and `tmu_enable_allowed`.

use crate::codec;
use crate::router::{Ps, US};
use crate::tlp::{HOP_TMU, Tlp};

/// Local Time / time stamp: 80 bit, nanoseconds in bits 79:16, fraction in 15:0 (Figure 7-2).
pub type Ts = u128;
/// Signed time offset: 64 bit two's complement, nanoseconds in 63:16 (Figure 7-3).
pub type Off = i64;

pub const PDF_FOLLOW_UP: u8 = 1;
pub const PDF_ID_STAMP: u8 = 2;
pub const FOLLOW_UP_LEN: usize = 60;
pub const ID_STAMP_LEN: usize = 28;

/// Nanoseconds (with fraction in 16 bit) of a time in ps.
pub fn ts_of_ps(ps: u64) -> Ts {
    ((ps as u128) << 16) / 1000
}

/// One Frequency Offset unit: the register holds `(f - 1) * 2^41` (Equation 7-4).
pub const FREQ_SCALE: f64 = (1u64 << 41) as f64;

/// Follow-Up Packet payload (Table 7-8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FollowUp {
    pub request_ts: Ts,
    pub response_ts: Ts,
    pub offset_hr: Off,
    pub freq_hr: i32,
    pub s2u: bool,
    pub sleep_cycles: u16,
    pub id_ts: Ts,
    pub id_offset: Off,
    pub id_freq: i32,
}

fn put80(d: &mut [u32], i: usize, v: Ts) {
    // DW i: bits 15:0 = timestamp[79:64] in the low half (RequestTS) ... the layout is per field; the helpers below place [79:64] / [63:32] / [31:0]
    let _ = (d, i, v);
}

impl FollowUp {
    /// The payload DWs (15 DWs: 14 fields and the CRC32 over the first 14).
    pub fn dws(&self) -> Vec<u32> {
        let mut d = vec![0u32; 15];
        // DW0: RequestTS[79:64] in 15:0, ResponseTS[79:64] in 31:16; DW1/2: RequestTS[63:32] / [31:0]; DW3/4: ResponseTS; DW5/6: TimeOffsetFromHR; DW7: FreqOffsetFromHR
        d[0] = ((self.request_ts >> 64) as u32 & 0xffff) | (((self.response_ts >> 64) as u32 & 0xffff) << 16);
        d[1] = (self.request_ts >> 32) as u32;
        d[2] = self.request_ts as u32;
        d[3] = (self.response_ts >> 32) as u32;
        d[4] = self.response_ts as u32;
        d[5] = (self.offset_hr >> 32) as u32;
        d[6] = self.offset_hr as u32;
        d[7] = self.freq_hr as u32;
        d[8] = ((self.s2u as u32) << 31) | ((self.sleep_cycles as u32 & 0x7fff) << 16) | ((self.id_ts >> 64) as u32 & 0xffff);
        d[9] = (self.id_ts >> 32) as u32;
        d[10] = self.id_ts as u32;
        d[11] = (self.id_offset >> 32) as u32;
        d[12] = self.id_offset as u32;
        d[13] = self.id_freq as u32;
        d[14] = codec::ctrl_crc(&d[..14]);
        d
    }

    pub fn to_tlp(&self) -> Tlp {
        let mut b = vec![];
        for w in self.dws() {
            b.extend_from_slice(&w.to_le_bytes());
        }
        Tlp::tunneled(PDF_FOLLOW_UP, HOP_TMU, &b)
    }

    /// Parse the payload of a packet with HopID 3 and PDF 1; `Err(())` when the length or CRC is wrong.
    pub fn parse(p: &Tlp) -> Result<FollowUp, ()> {
        if p.payload.len() != FOLLOW_UP_LEN || p.pdf != PDF_FOLLOW_UP || p.hop != HOP_TMU || p.supp {
            return Err(());
        }
        let d: Vec<u32> = p.payload.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        if codec::ctrl_crc(&d[..14]) != d[14] {
            return Err(());
        }
        let t80 = |hi: u32, a: u32, b: u32| ((hi as u128 & 0xffff) << 64) | ((a as u128) << 32) | b as u128;
        Ok(FollowUp {
            request_ts: t80(d[0], d[1], d[2]),
            response_ts: t80(d[0] >> 16, d[3], d[4]),
            offset_hr: (((d[5] as u64) << 32) | d[6] as u64) as i64,
            freq_hr: d[7] as i32,
            s2u: d[8] >> 31 == 1,
            sleep_cycles: ((d[8] >> 16) & 0x7fff) as u16,
            id_ts: t80(d[8], d[9], d[10]),
            id_offset: (((d[11] as u64) << 32) | d[12] as u64) as i64,
            id_freq: d[13] as i32,
        })
    }
}

/// The Inter-Domain Time Stamp Packet (Figure 7-23, Table 7-9): IDTimeStamp, TimeOffsetFromInterDomainHR, FreqOffsetFromInterDomainHR, CRC32; 7 DWs (28 bytes).
pub fn id_stamp(ts: Ts, off: Off, freq: i32) -> Tlp {
    let d = [(ts >> 64) as u32 & 0xffff, (ts >> 32) as u32, ts as u32, (off >> 32) as u32, off as u32, freq as u32];
    let crc = codec::ctrl_crc(&d);
    let mut b = vec![];
    for w in d.iter().chain(std::iter::once(&crc)) {
        b.extend_from_slice(&w.to_le_bytes());
    }
    Tlp::tunneled(PDF_ID_STAMP, HOP_TMU, &b)
}

/// Is an Inter-Domain Time Stamp payload well formed (Length 28, reserved bits zero, CRC)?
pub fn id_stamp_ok(p: &Tlp) -> bool {
    if p.payload.len() != ID_STAMP_LEN || p.pdf != PDF_ID_STAMP || p.hop != HOP_TMU || p.supp {
        return false;
    }
    let d: Vec<u32> = p.payload.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    d[0] >> 16 == 0 && codec::ctrl_crc(&d[..6]) == d[6]
}

/// The time stamp asymmetry corrections of 7.2.3 for a Downstream Facing Port: (t2, t3) = (request received - RxTimeToWire, response sent + TxTimeToWire).
pub fn dfp_correct(req_rx: Ts, resp_tx: Ts, tx_time_to_wire: Ts, rx_time_to_wire: Ts) -> (Ts, Ts) {
    (req_rx - rx_time_to_wire, resp_tx + tx_time_to_wire)
}

/// Equation 7-7: propagation delay of a Bi-Directional handshake, `((t4 - t1) - (t3 - t2)) / 2`.
pub fn tpd_bidir(t1: i128, t2: i128, t3: i128, t4: i128) -> i128 {
    ((t4 - t1) - (t3 - t2)) / 2
}

/// Equation 7-8: propagation delay of an Inversed Bi-Directional handshake, `((tu1 - td1) + (td2 - tu2)) / 2` read with td1 sent by the DFP, tu1 received by the UFP, tu2 sent by the
/// UFP, td2 received by the DFP.
pub fn tpd_inversed(td1: i128, tu1: i128, tu2: i128, td2: i128) -> i128 {
    ((tu1 - td1) + (td2 - tu2)) / 2
}

/// Equation 7-10 / 7-11: the time offset of the DFP's clock from the UFP's, `t3 - t4 + Tpd` (`Const` for Uni-Directional).
pub fn offset_from_dfp(t3: i128, t4: i128, tpd: i128) -> i128 {
    t3 - t4 + tpd
}

/// Handshake modes (7.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    BiDir,
    UniDir,
    /// Enhanced Uni-Directional: Inversed Bi-Directional for the first DirSwitchN handshakes, then Adaptive Uni-Directional.
    Enhanced { dir_switch_n: u8 },
}

/// A clock: Local Time = `base + (t - t0) * (1 + ppm / 1e6)` with the Local Clock period quantization of 8 ns ("resolution at least 8 ns", 7.2.1).
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    pub ppm: f64,
    pub phase_ns: f64,
    pub res_ns: f64,
}

impl Clock {
    pub fn local_ns(&self, t_ps: Ps) -> f64 {
        let ns = t_ps as f64 / 1000.0 * (1.0 + self.ppm / 1e6) + self.phase_ns;
        (ns / self.res_ns).floor() * self.res_ns
    }
}

/// One Time Sync Handshake and what each side measured, as events of an ideal link of one-way delay `link_ns` with a fixed TX / RX time-to-wire.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stamps {
    pub t1: f64,
    pub t2: f64,
    pub t3: f64,
    pub t4: f64,
}

/// The two ends of a Link, as time sync sees them: the DFP's clock (reference) and the UFP's clock, a symmetric one-way delay.
pub struct Handshake {
    pub dfp: Clock,
    pub ufp: Clock,
    pub link_ns: f64,
    pub mode: Mode,
    pub n: u32,
    /// Estimated propagation delay (ns), the averaged value of Equation 7-8 in Inversed mode; kept as `Const` of Equation 7-11 for the Adaptive mode.
    pub tpd_est: f64,
    /// UFP's estimate of its clock minus the DFP's (ns): `O(U, D)`.
    pub offset_est: f64,
    pub s2u_sent: bool,
    pub sleep_cycles: u32,
    /// The transmitter is in a Low Power state (CL0s Tx, CL1, CL2): the DFP sends no Delay Response (ECN "Clarification about TMU on Low Power States").
    pub low_power: bool,
    pub missed: u32,
}

impl Handshake {
    pub fn new(dfp: Clock, ufp: Clock, link_ns: f64, mode: Mode) -> Handshake {
        Handshake { dfp, ufp, link_ns, mode, n: 0, tpd_est: 0.0, offset_est: 0.0, s2u_sent: false, sleep_cycles: 0, low_power: false, missed: 0 }
    }

    /// Run one handshake at true time `t_ps` (a Sync Event). Returns the Follow-Up Packet the DFP sends (`None`: handshake paused or none needed) and the kind of exchange
    /// ("bi", "inv", "uni", "none").
    pub fn run(&mut self, t_ps: Ps) -> (Option<FollowUp>, &'static str) {
        let d = self.link_ns;
        let ps = |ns: f64| (ns * 1000.0) as Ps;
        let tn = t_ps as f64 / 1000.0;
        match self.mode {
            Mode::Off => (None, "none"),
            Mode::BiDir => {
                // the UFP sends the Delay Request at t1 (UFP clock), the DFP receives at t2, answers (t3), the UFP receives at t4
                let t1 = self.ufp.local_ns(t_ps);
                let t2 = self.dfp.local_ns(ps(tn + d));
                let t3 = self.dfp.local_ns(ps(tn + d + 1000.0));
                let t4 = self.ufp.local_ns(ps(tn + 2.0 * d + 1000.0));
                let tpd = tpd_bidir(t1 as i128, t2 as i128, t3 as i128, t4 as i128) as f64;
                self.tpd_est = tpd;
                self.offset_est = t3 - t4 + tpd;
                self.n += 1;
                (Some(FollowUp { request_ts: ((t2 * 65536.0) as u128), response_ts: ((t3 * 65536.0) as u128), ..Default::default() }), "bi")
            }
            Mode::UniDir => {
                if self.low_power {
                    self.missed += 1;
                    return (None, "none");
                }
                let td1 = self.dfp.local_ns(t_ps);
                let tu1 = self.ufp.local_ns(ps(tn + d));
                self.offset_est = td1 - tu1 + self.tpd_est;
                self.n += 1;
                let ts = (td1 * 65536.0) as u128;
                (Some(FollowUp { request_ts: ts, response_ts: ts, ..Default::default() }), "uni")
            }
            Mode::Enhanced { dir_switch_n } => {
                if (self.n as u64) < dir_switch_n as u64 {
                    // Inversed Bi-Directional: DFP Delay Request (td1), UFP receives (tu1), UFP Delay Response (tu2), DFP receives (td2), Follow-Up
                    let td1 = self.dfp.local_ns(t_ps);
                    let tu1 = self.ufp.local_ns(ps(tn + d));
                    let tu2 = self.ufp.local_ns(ps(tn + d + 1000.0));
                    let td2 = self.dfp.local_ns(ps(tn + 2.0 * d + 1000.0));
                    let tpd = tpd_inversed(td1 as i128, tu1 as i128, tu2 as i128, td2 as i128) as f64;
                    // Const of Equation 7-11: the average of the propagation delays measured in Inversed mode
                    self.tpd_est = if self.n == 0 { tpd } else { (self.tpd_est * self.n as f64 + tpd) / (self.n as f64 + 1.0) };
                    self.offset_est = td1 - tu1 + tpd;
                    self.n += 1;
                    let last = self.n as u64 == dir_switch_n as u64;
                    if last {
                        self.s2u_sent = true;
                    }
                    return (Some(FollowUp { request_ts: (td1 * 65536.0) as u128, response_ts: (td2 * 65536.0) as u128, s2u: last, ..Default::default() }), "inv");
                }
                if self.low_power {
                    // ECN: no Delay Response while the transmitter is in a Low Power state; SleepCyclesN counts the missed handshakes
                    self.sleep_cycles = (self.sleep_cycles + 1).min(0x7fff);
                    return (None, "none");
                }
                let td1 = self.dfp.local_ns(t_ps);
                let tu1 = self.ufp.local_ns(ps(tn + d));
                self.offset_est = td1 - tu1 + self.tpd_est;
                self.n += 1;
                let ts = (td1 * 65536.0) as u128;
                let f = FollowUp { request_ts: ts, response_ts: ts, s2u: true, sleep_cycles: self.sleep_cycles as u16, ..Default::default() };
                self.sleep_cycles = 0;
                (Some(f), "adaptive")
            }
        }
    }
}

/// ECN "Configuration and Behavior When TMU is Disabled": the Connection Manager enables TMU on a Downstream Facing Port only when the Router behind it supports the Time
/// Synchronization Protocol (TMU_RTR_CS_0 bit 29 = 0) and, for Enhanced Uni-Directional, both Routers are Version 2.
pub fn tmu_enable_allowed(child_tmu_not_supported: bool, both_v2: bool, enhanced: bool) -> bool {
    !child_tmu_not_supported && (!enhanced || both_v2)
}

/// Unused helper kept for the doc references of the Follow-Up layout.
#[doc(hidden)]
pub fn _layout(d: &mut [u32]) {
    put80(d, 0, 0);
}

/// 1 us in the units the TSPacketInterval field counts (microseconds).
pub const TS_INTERVAL_UNIT: Ps = US;
