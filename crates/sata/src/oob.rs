// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Out-of-band signalling (7.7.1, Table 59, Table 76), the signal detectors and the speed negotiation numbers (8.4.4).
//!
//! All times are picoseconds. The Gen1 unit interval of OOB signalling is 666.67 ps (Table 59 UIOOB), so the Gen1 Dword (40 UI) is 26 666.67 ps; the
//! multiples the specification states in Dwords ("2 048 nominal Gen1 Dword times" = 54.6 us) are rounded to the nearest ps here (defined here).

use crate::Ps;

/// Table 59: transmit burst length of COMINIT / COMRESET / COMWAKE (min, nominal, max).
pub const BURST_MIN: Ps = 103_500;
pub const BURST_NOM: Ps = 106_700;
pub const BURST_MAX: Ps = 109_900;
/// Table 59: COMINIT / COMRESET transmit gap length.
pub const RESET_GAP_MIN: Ps = 310_400;
pub const RESET_GAP_NOM: Ps = 320_000;
pub const RESET_GAP_MAX: Ps = 329_600;
/// Table 59: COMWAKE transmit gap length.
pub const WAKE_GAP_MIN: Ps = 103_500;
pub const WAKE_GAP_NOM: Ps = 106_700;
pub const WAKE_GAP_MAX: Ps = 109_900;
/// Table 59: COMWAKE gap detection windows. Shall detect `SHALL`; may detect `MAY` (lower bound inclusive, upper exclusive); outside `MAY` shall not detect.
pub const WAKE_SHALL: (Ps, Ps) = (101_300, 112_000);
pub const WAKE_MAY: (Ps, Ps) = (35_000, 175_000);
/// Table 59: COMINIT / COMRESET gap detection windows.
pub const RESET_SHALL: (Ps, Ps) = (304_000, 336_000);
pub const RESET_MAY: (Ps, Ps) = (175_000, 525_000);
/// 7.7.1.3: the interface is held inactive for at least this long after the last burst of a COMRESET (the COMRESET detector off threshold).
pub const IDLE_AFTER_RESET: Ps = 525_000;
/// 7.7.1.5: the same for a COMWAKE.
pub const IDLE_AFTER_WAKE: Ps = 175_000;
/// Two Gen1 Dwords: 2 x 26 666.67 ps.
pub const TWO_DWORDS: Ps = 53_333;
/// 7.7.1.5: the device holds the interface inactive no more than 175 ns + two Gen1 Dwords after a COMWAKE (approximately 228.3 ns).
pub const WAKE_IDLE_DEVICE_MAX: Ps = IDLE_AFTER_WAKE + TWO_DWORDS;
/// Bursts of one signal (7.7.1.3, 7.7.1.5: no less than six).
pub const SIGNAL_BURSTS: usize = 6;
/// UI of OOB signalling (Table 59: 666.67 ps) in ps x 3, to keep the arithmetic exact.
pub const UI_OOB_X3: u64 = 2000;
/// One Gen1 Dword (40 UI) in ps, rounded.
pub const DWORD_G1: Ps = 26_667;
/// 8.4.3 DP6: the device sends ALIGNP at each speed for 2 048 Gen1 Dword times (54.6 us).
pub const ALIGN_DWELL: Ps = 54_613_333;
/// 8.4.2 HP6: the host waits 32 768 Gen1 Dword times (873.8 us) for the first ALIGNP.
pub const HOST_ALIGN_WAIT: Ps = 873_813_333;
/// 8.4.2 HP6 b: the host starts D10.2 no later than 20 Gen1 Dwords (533 ns) after COMWAKE is negated.
pub const HOST_D102_START_MAX: Ps = 533_333;
/// 8.4.3 DP6 d: the device may extend the wait for the host ALIGNP by 2 048 Gen1 Dwords (a total of 109.2 us).
pub const DEVICE_ALIGN_EXTENSION_MAX: Ps = 54_613_333;
/// 8.4.2 HP1 d, 8.4.3 DP2 b: 10 ms.
pub const MS10: Ps = 10_000_000_000;
/// Table 78: exit latency from Partial (10 us), from Slumber (10 ms), from DevSleep (20 ms, or DETO).
pub const PARTIAL_EXIT_MAX: Ps = 10_000_000;
pub const SLUMBER_EXIT_MAX: Ps = MS10;
pub const DEVSLEEP_EXIT_MAX: Ps = 20_000_000_000;
/// Table 79: MDAT (10 ms), DMDT (10 us), DETO (20 ms).
pub const MDAT: Ps = MS10;
pub const DMDT: Ps = 10_000_000;
pub const DETO: Ps = DEVSLEEP_EXIT_MAX;
/// 8.4.2 RetryInterval: no shorter than 10 ms.
pub const RETRY_INTERVAL_MIN: Ps = MS10;

/// Signalling speeds (Gen1 1.5 Gbps, Gen2 3 Gbps, Gen3 6 Gbps).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Speed {
    G1 = 1,
    G2 = 2,
    G3 = 3,
}

impl Speed {
    /// One Dword at this speed, rounded to ps.
    pub fn dword_ps(self) -> Ps {
        match self {
            Speed::G1 => 26_667,
            Speed::G2 => 13_333,
            Speed::G3 => 6_667,
        }
    }
    /// The next lower speed (device speed step-down in DR_ReduceSpeed).
    pub fn lower(self) -> Option<Speed> {
        match self {
            Speed::G3 => Some(Speed::G2),
            Speed::G2 => Some(Speed::G1),
            Speed::G1 => None,
        }
    }
    /// HOLDP to HOLDAP latency in Dwords (9.4.9.1): 20 at Gen1 / Gen2, 24 at Gen3.
    pub fn hold_latency(self) -> u32 {
        if self == Speed::G3 { 24 } else { 20 }
    }
}

/// The three OOB signals.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Oob {
    /// COMRESET (host) or COMINIT (device): they are electrically identical (7.7.1.4).
    ResetInit,
    ComWake,
}

/// The bursts of one OOB signal starting at `t0`: `(start, end)` pairs.
pub fn signal_bursts(kind: Oob, t0: Ps, n: usize, burst: Ps, gap: Ps) -> Vec<(Ps, Ps)> {
    let _ = kind;
    (0..n as u64).map(|i| (t0 + i * (burst + gap), t0 + i * (burst + gap) + burst)).collect()
}

/// The nominal bursts of a signal (Table 59 nominal values).
pub fn nominal(kind: Oob, t0: Ps, n: usize) -> Vec<(Ps, Ps)> {
    match kind {
        Oob::ResetInit => signal_bursts(kind, t0, n, BURST_NOM, RESET_GAP_NOM),
        Oob::ComWake => signal_bursts(kind, t0, n, BURST_NOM, WAKE_GAP_NOM),
    }
}

/// How the detector of a signal treats a gap (Table 59 "Shall detect / May detect / Shall not detect").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Shall,
    May,
    ShallNot,
}

/// Classify a gap for a signal against Table 59.
pub fn window(kind: Oob, gap: Ps) -> Window {
    let (shall, may) = match kind {
        Oob::ResetInit => (RESET_SHALL, RESET_MAY),
        Oob::ComWake => (WAKE_SHALL, WAKE_MAY),
    };
    if gap >= shall.0 && gap <= shall.1 {
        Window::Shall
    } else if gap >= may.0 && gap < may.1 {
        Window::May
    } else {
        Window::ShallNot
    }
}

/// The OOB signal detector (7.7.1.3, 7.7.1.5): four consecutive bursts with the signal's gap spacing assert the signal; a gap that is
/// neither window of the signal negates it. `lenient` lets the detector also take the "may detect" gaps.
#[derive(Clone, Debug)]
pub struct Detector {
    kind: Oob,
    lenient: bool,
    last_fall: Option<Ps>,
    in_burst: bool,
    run: u32,
    pub asserted: bool,
}

/// Bursts the detector wants in a row (7.7.1.3, 7.7.1.5).
pub const DETECT_BURSTS: u32 = 4;

impl Detector {
    pub fn new(kind: Oob, lenient: bool) -> Detector {
        Detector { kind, lenient, last_fall: None, in_burst: false, run: 0, asserted: false }
    }

    fn ok(&self, gap: Ps) -> bool {
        match window(self.kind, gap) {
            Window::Shall => true,
            Window::May => self.lenient,
            Window::ShallNot => false,
        }
    }

    /// A burst starts at `t` (the line leaves idle).
    pub fn rise(&mut self, t: Ps) {
        if self.in_burst {
            return;
        }
        self.in_burst = true;
        match self.last_fall {
            Some(f) => {
                let gap = t - f;
                if self.ok(gap) {
                    self.run += 1;
                } else {
                    self.run = 1;
                    self.asserted = false;
                }
            }
            None => self.run = 1,
        }
    }

    /// The burst ends at `t` (the detector counts a burst once it has ended).
    pub fn fall(&mut self, t: Ps) {
        if !self.in_burst {
            return;
        }
        self.in_burst = false;
        self.last_fall = Some(t);
        if self.run >= DETECT_BURSTS {
            self.asserted = true;
        }
    }

    /// The line has been idle up to `t`: negate the signal when the idle time exceeds the largest gap the signal accepts.
    pub fn idle(&mut self, t: Ps) {
        if let (Some(f), false) = (self.last_fall, self.in_burst) {
            let off = match self.kind {
                Oob::ResetInit => RESET_MAY.1,
                Oob::ComWake => WAKE_MAY.1,
            };
            if t.saturating_sub(f) >= off {
                self.asserted = false;
                self.run = 0;
                self.last_fall = None;
            }
        }
    }

    pub fn reset(&mut self) {
        *self = Detector::new(self.kind, self.lenient);
    }
}
