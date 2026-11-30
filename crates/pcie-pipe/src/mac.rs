// SPDX-License-Identifier: GPL-3.0-or-later
//! Reference MAC: a PIPE MAC (PCIe base specification LTSSM, 8b/10b rates) that trains a link over PIPE against the pcieVhost
//! partner, for the PHY's and the checker's self-tests. It is a downstream port (root complex side): it assigns link number 0 and
//! lane numbers, speed-changes when the partner asks, brings up the data link layer (flow-control initialisation, Ack) and sends
//! memory requests. The data path is 8, 16 or 32 bits wide (`MacCfg::width`, Width encoding 0 / 1 / 2: one, two or four symbols per
//! word, symbol 0 in the low byte, TxDataK bit i for byte i); PCLK 500 MHz by default: Table 3-1 rows "2.5 GT/s 500 MHz 8 bit 1 in 2",
//! "5.0 GT/s 500 MHz 8 bit", and for the wider interfaces 1 in 4 / 1 in 2 (16 bit) and 1 in 8 / 1 in 4 (32 bit); any `pclk_mhz` for which
//! Table 3-1's N is an integer works. The state machine runs per symbol time (one row of the lane stream); a word is `W` rows.
//! Scrambling lives here, as PIPE places it in the MAC (Rev 7.1 Figure 2-1 p.17).

use crate::enc::k;
use crate::mbus::{Dec, Msg};
use crate::pipe::*;
use pcievhost::codec::{pci_crc, BITREV8};
use std::collections::VecDeque;

/// The lane-to-lane skew the MAC's de-skew stage accepts, in symbols of queue behind a waiting COM (the base specification's receiver
/// skew is 20 ns at 2.5 GT/s and 8 ns at 5.0 GT/s, five and four symbols; the training sequences here are 16 symbols long, so a window
/// of 13 or more could not tell a skewed COM from the next sequence's).
const MAX_SKEW: usize = 12;
const NOLINK: u8 = 0xff; // PAD in a link/lane number field
const TS1: u8 = 0x4a;
const TS2: u8 = 0x45;

/// Faults the MAC can commit (the PIPE checker's negative matrix at link level).
#[derive(Clone, Debug, Default)]
pub struct MacFaults {
    /// Change the rate without waiting for the PhyStatus of the previous request (PWR-02).
    pub rate_change_no_wait: bool,
    /// Change the rate while TxElecIdle is low (RATE-01).
    pub rate_change_not_idle: bool,
    /// Deassert TxElecIdle right after the rate change request, before its PhyStatus (RATE-03).
    pub idle_drop_before_status: bool,
    /// TxElecIdle=0 in P1 (PWR-03).
    pub idle_low_in_p1: bool,
    /// Reserved Rate encoding (RATE-02).
    pub reserved_rate: bool,
    /// Power change P1 -> P2 (PWR-01).
    pub illegal_power_step: bool,
    /// Receiver detect requested with TxElecIdle low (DET-01).
    pub detect_not_idle: bool,
    /// Drop TxDetectRx before PhyStatus (DET-02).
    pub detect_early_drop: bool,
    /// TxDataValid cadence wrong at 2.5 GT/s (DV-01).
    pub bad_cadence: bool,
    /// TxDataValid low in a cycle where TxElecIdle changes (EI-01).
    pub idle_toggle_invalid: bool,
    /// Wrong values during reset (RST-01).
    pub bad_reset_values: bool,
    /// Start working at once after Reset# deasserts (RST-02).
    pub op_before_phystatus: bool,
    /// TxCompliance in P1 (PWR-04).
    pub compliance_in_p1: bool,
    /// A second power-change request while the first is pending (PWR-02).
    pub power_while_pending: bool,
    /// Rate driven differently on this lane for a few cycles (LNK-01).
    pub lane_rate: Option<usize>,
    /// Width driven differently on this lane for a few cycles (LNK-01).
    pub lane_width: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct MacCfg {
    pub lanes: usize,
    pub pclk_mhz: u32,
    /// Highest rate this MAC advertises (0 = 2.5 GT/s, 1 = 5.0 GT/s).
    pub max_rate: u8,
    pub faults: MacFaults,
    /// Send a memory write and a memory read once the data link is up.
    pub mem_test: bool,
    /// Exercise the message bus once (write TxDeemph, read it back).
    pub mb_test: bool,
    /// Width encoding (0: 8 bit, 1: 16 bit, 2: 32 bit data path).
    pub width: u8,
    /// Symbol times between SKP ordered sets (1180: the shortest interval of the base specification; a smaller value is a stress knob).
    pub skp_interval: u32,
    /// Enter loopback (TxDetectRx/Loopback with TxElecIdle low) for a while when the data link comes up, then leave it and resume
    /// with a SKP ordered set; the memory test follows.
    pub loopback_test: bool,
}

impl MacCfg {
    pub fn new(lanes: usize, max_rate: u8) -> Self {
        MacCfg { lanes, pclk_mhz: 500, max_rate, faults: MacFaults::default(), mem_test: true, mb_test: true, width: 0, skp_interval: 1180, loopback_test: false }
    }

    /// The same MAC on a 16-bit (`width` 1) or 32-bit (2) data path at `pclk_mhz`.
    pub fn with_width(mut self, width: u8, pclk_mhz: u32) -> Self {
        self.width = width;
        self.pclk_mhz = pclk_mhz;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum St {
    ResetAssert,
    ResetWait,
    Quiet,
    DetectActive,
    PowerUp,
    PollActive,
    PollConfig,
    CfgLwStart,
    CfgLwAccept,
    CfgComplete,
    CfgIdle,
    L0,
    RecLock,
    RecCfg,
    RecSpeed,
    RecIdle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Ts {
    id: u8,
    link: u8,
    lane: u8,
    rate: u8,
    ctl: u8,
}

#[derive(Default, Clone)]
struct RxLane {
    prev_com: bool,
    ts: Vec<(u8, bool)>,
    ts_left: u8,
    os: u8, // 0 none, 1 SKP, 2 IDL (EIOS), 3 other
    os_left: u8,
}

struct Scr {
    lfsr: u32,
}

impl Scr {
    fn key(&self) -> u8 {
        BITREV8[((self.lfsr & 0xff00) >> 8) as usize] as u8
    }
    fn advance(&mut self, reset: bool) {
        if reset {
            self.lfsr = 0xffff;
            return;
        }
        let l = self.lfsr;
        let mut n = ((l & 0xff) << 8) | ((l & 0xff00) >> 8);
        n ^= (l & 0xff00) >> 5;
        n ^= (l & 0xff00) >> 4;
        n ^= (l & 0xff00) >> 3;
        self.lfsr = n;
    }
}

/// What the data link layer has received.
#[derive(Default, Debug, Clone)]
pub struct DllStats {
    pub initfc1: [bool; 3],
    pub initfc2: [bool; 3],
    pub acks: Vec<u16>,
    pub tlps: Vec<Vec<u8>>,
    pub bad_lcrc: u32,
    pub bad_dllp_crc: u32,
    pub skps: u32,
}

type Sym = (u8, bool, bool); // byte, k, scramble-me

pub struct RefMac {
    pub cfg: MacCfg,
    pub st: St,
    pub log: Vec<String>,
    sigs: MacSigs,
    cycle: u64,
    cad: u32,
    rate: u8,
    ps_prev: bool,
    txq: Vec<VecDeque<Sym>>,
    tx_scr: Scr,
    rx_scr: Scr,
    rx: Vec<RxLane>,
    cols: VecDeque<Vec<(u8, bool)>>,
    /// De-skew stage: the symbols each lane delivered, not yet formed into rows (section 10: the MAC de-skews on COM).
    lq: Vec<VecDeque<(u8, bool)>>,
    /// After the first SKP of a SKP ordered set a lane drops the SKPs that follow (one lane's elastic buffer may have added or
    /// removed one): every lane's ordered set becomes COM, SKP.
    drop_skp: Vec<bool>,
    prev_sym: Vec<(u8, bool)>,
    /// PCLK of the first received symbol of each lane (the line skew shows as the difference).
    pub lane_first_rx: Vec<Option<u64>>,
    /// Rows that had to wait for a lane (lane-to-lane skew absorbed by the de-skew stage), and rows formed.
    pub deskew_waits: u64,
    /// Symbols dropped to bring the lanes' COMs into one row.
    pub deskew_drops: u64,
    pub rows: u64,
    /// Inverted training sequences seen per lane, and the RxPolarity writes (per lane message bus) the MAC made.
    pol_seen: Vec<bool>,
    pol_state: Vec<u8>,
    pub pol_written: Vec<bool>,
    lane_mb: Vec<crate::mbus::Sender>,
    lane_dec: Vec<crate::mbus::Decoder>,
    // loopback test
    lb_state: u8,
    lb_wait: u32,
    pub lb_done: bool,
    /// The symbols of the word being built, per lane (`w()` rows), and the position of the next row inside its word.
    cur_rows: Vec<Vec<(u8, bool)>>,
    /// PCLK of the last TxDataValid pulse, and a request to re-anchor the strobe cadence after a rate change.
    last_valid_cycle: u64,
    reanchor: bool,
    row_pos: usize,
    // training
    cnt: u32,
    sent_ts: u32,
    rx_ts: Vec<Option<Ts>>,
    ts_new: Vec<bool>,
    tcnt1: Vec<u32>,
    tcnt2: Vec<u32>,
    first_rx_ts2: bool,
    idle_rx: u32,
    idle_tx: u32,
    speed_change: bool,
    peer_speed: bool,
    wait: u32,
    sub: u8,
    // DLL
    pub dll: DllStats,
    /// Electrical idle ordered sets (COM, IDL) received on lane 0, whole or at least their first two symbols.
    pub eios_seen: u32,
    pkt: Option<(bool, Vec<u8>)>,
    fc_sent1: u32,
    fc_sent2: u32,
    pub dll_active: bool,
    next_seq: u16,
    skp_timer: u32,
    mem_state: u8,
    mem_wait: u32,
    ack_due: Vec<u16>,
    pub completions: Vec<Vec<u8>>,
    // message bus
    mb: crate::mbus::Sender,
    mb_dec: crate::mbus::Decoder,
    pub mb_log: Vec<Msg>,
    pub l0_cycle: Option<u64>,
    pub done_cycle: Option<u64>,
    prev_idle: bool,
    pub tx_words: u64,
    new_rate: u8,
    pub final_rate: u8,
    l0_ts1: bool,
    last_logged: Option<Ts>,
    mb_state: u8,
    pub mb_read_back: Option<u8>,
}

impl RefMac {
    pub fn new(cfg: MacCfg) -> Self {
        let l = cfg.lanes;
        let mut sigs = MacSigs::default();
        if cfg.faults.bad_reset_values {
            sigs.power_down = pd::P0;
        }
        RefMac {
            st: St::ResetAssert,
            log: Vec::new(),
            sigs,
            cycle: 0,
            cad: 0,
            rate: 0,
            ps_prev: false,
            txq: vec![VecDeque::new(); l],
            tx_scr: Scr { lfsr: 0xffff },
            rx_scr: Scr { lfsr: 0xffff },
            rx: vec![RxLane::default(); l],
            cols: VecDeque::new(),
            lq: vec![VecDeque::new(); l],
            drop_skp: vec![false; l],
            prev_sym: vec![(0, false); l],
            lane_first_rx: vec![None; l],
            deskew_waits: 0,
            deskew_drops: 0,
            rows: 0,
            pol_seen: vec![false; l],
            pol_state: vec![0; l],
            pol_written: vec![false; l],
            lane_mb: vec![Default::default(); l],
            lane_dec: vec![Default::default(); l],
            lb_state: 0,
            lb_wait: 0,
            lb_done: false,
            cur_rows: vec![vec![(0, false); 4]; l],
            last_valid_cycle: 0,
            reanchor: false,
            row_pos: 0,
            cnt: 0,
            sent_ts: 0,
            rx_ts: vec![None; l],
            ts_new: vec![false; l],
            tcnt1: vec![0; l],
            tcnt2: vec![0; l],
            first_rx_ts2: false,
            idle_rx: 0,
            idle_tx: 0,
            speed_change: false,
            peer_speed: false,
            wait: 0,
            sub: 0,
            dll: DllStats::default(),
            eios_seen: 0,
            pkt: None,
            fc_sent1: 0,
            fc_sent2: 0,
            dll_active: false,
            next_seq: 0,
            skp_timer: 0,
            mem_state: 0,
            mem_wait: 0,
            ack_due: Vec::new(),
            completions: Vec::new(),
            mb: Default::default(),
            mb_dec: Default::default(),
            mb_log: Vec::new(),
            l0_cycle: None,
            done_cycle: None,
            prev_idle: true,
            tx_words: 0,
            new_rate: 0,
            final_rate: 0,
            l0_ts1: false,
            last_logged: None,
            mb_state: 0,
            mb_read_back: None,
            cfg,
        }
    }

    fn lg(&mut self, s: String) {
        self.log.push(format!("{:>7} {}", self.cycle, s));
    }

    fn goto(&mut self, st: St) {
        let s = format!("{:?} -> {:?}", self.st, st);
        self.lg(s);
        self.st = st;
        self.cnt = 0;
        self.sent_ts = 0;
        self.first_rx_ts2 = false;
        self.idle_rx = 0;
        self.idle_tx = 0;
        self.tcnt1.iter_mut().for_each(|c| *c = 0);
        self.tcnt2.iter_mut().for_each(|c| *c = 0);
        self.sub = 0;
        self.wait = 0;
    }

    pub fn rate(&self) -> u8 {
        self.rate
    }

    fn n(&self) -> u32 {
        n_or_1(self.cfg.pclk_mhz, self.cfg.width, self.rate)
    }

    /// Symbols per data-path word.
    fn w(&self) -> usize {
        width_bytes(self.cfg.width).unwrap_or(1) as usize
    }

    /// Queue a committed message-bus write for the PHY.
    pub fn mb_write(&mut self, addr: u16, data: u8) {
        self.mb.send(Msg::WriteC { addr, data });
    }

    pub fn finished(&self) -> bool {
        self.done_cycle.is_some()
    }

    // ------------------------------------------------------------------ one PCLK

    /// The PHY's outputs of the previous edge in; the MAC's outputs for the next edge out (one entry per lane).
    pub fn step(&mut self, phy: &[PhySigs]) -> Vec<MacSigs> {
        self.cycle += 1;
        let lanes = self.cfg.lanes;
        let p0 = phy[0];
        if let Dec::Msg(m) = self.mb_dec.push(p0.p2m) {
            self.mb_log.push(m);
        }
        let n = self.n();
        for l in 0..lanes {
            if (n == 1 || phy[l].rx_data_valid) && phy[l].rx_valid {
                // one symbol per byte of the word, symbol 0 in the low byte (RxDataK bit i is byte i)
                if self.lane_first_rx[l].is_none() {
                    self.lane_first_rx[l] = Some(self.cycle);
                }
                for i in 0..self.w() {
                    self.lq[l].push_back(((phy[l].rx_data >> (8 * i)) as u8, phy[l].rx_data_k >> i & 1 != 0));
                }
            }
        }
        self.deskew();
        self.pol_step(phy);
        let strobe = self.cad % n == 0;
        self.cad = self.cad.wrapping_add(1);
        let ps_edge = p0.phy_status && !self.ps_prev;
        self.ps_prev = p0.phy_status;
        let f = self.cfg.faults.clone();

        self.sigs.m2p = if matches!(self.st, St::ResetAssert | St::ResetWait) { 0 } else { self.mb.next() };
        self.mb_script();
        self.sigs.pclk_change_ack = p0.pclk_change_ok;
        self.sigs.tx_compliance = f.compliance_in_p1 && self.st == St::Quiet && self.cnt == 3;

        self.sigs.width = self.cfg.width;
        self.ctl(phy, ps_edge, strobe);
        if strobe {
            for row in 0..self.w() {
                self.symbol_time(row);
            }
        }
        // TxDataValid
        let n = self.n();
        let valid = if n == 1 {
            true
        } else if f.bad_cadence && self.cycle % 11 == 0 {
            !strobe
        } else {
            strobe
        };
        let mut valid = valid;
        if f.idle_toggle_invalid && self.sigs.tx_elec_idle != self.prev_idle {
            valid = false;
        }
        self.prev_idle = self.sigs.tx_elec_idle;
        self.sigs.tx_data_valid = valid;
        if valid {
            self.last_valid_cycle = self.cycle;
        }
        if std::mem::take(&mut self.reanchor) {
            // The strobe cadence changed with the rate. TxDataValid is spaced exactly N PCLKs (Table 3-1) from the last pulse of the
            // old cadence too, so the next strobe is N PCLKs after it (at least the next cycle), not "now".
            let n = u64::from(self.n());
            let since = self.cycle + 1 - self.last_valid_cycle;
            let r = n.saturating_sub(since);
            self.cad = ((n - r % n) % n) as u32;
        }
        let mut out = Vec::with_capacity(lanes);
        for l in 0..lanes {
            let mut s = self.sigs;
            if self.lane_mb[l].busy() {
                s.m2p = self.lane_mb[l].next();
            }
            if f.lane_rate == Some(l) && self.st == St::PollActive && self.cycle % 97 < 2 {
                s.rate = 1;
            }
            if f.lane_width == Some(l) && self.st == St::PollActive && self.cycle % 97 < 2 {
                s.width = 1;
            }
            s.tx_data = (0..self.w()).fold(0u32, |a, i| a | u32::from(self.cur_rows[l][i].0) << (8 * i));
            s.tx_data_k = (0..self.w()).fold(0u8, |a, i| a | u8::from(self.cur_rows[l][i].1) << i);
            out.push(s);
        }
        out
    }

    /// The message-bus exercise: WriteC TxDeemph[5:0], wait for write_ack, Read it back, wait for the completion.
    fn mb_script(&mut self) {
        if !self.cfg.mb_test || !matches!(self.st, St::PollActive | St::PollConfig) {
            return;
        }
        match self.mb_state {
            0 => {
                self.mb.send(Msg::WriteU { addr: 0x403, data: 0x2a });
                self.mb.send(Msg::WriteC { addr: 0x402, data: 0x15 });
                self.mb_state = 1;
            }
            1 if self.mb_log.iter().any(|m| *m == Msg::WriteAck) => {
                self.mb.send(Msg::Read { addr: 0x402 });
                self.mb_state = 2;
            }
            2 => {
                if let Some(Msg::ReadCpl { data }) = self.mb_log.last().copied() {
                    self.mb_read_back = Some(data);
                    self.mb_state = 3;
                }
            }
            _ => {}
        }
    }

    /// PIPE-level control: reset, detect, power, rate change. Signals that qualify with TxDataValid change on strobes only.
    fn ctl(&mut self, phy: &[PhySigs], ps_edge: bool, strobe: bool) {
        let f = self.cfg.faults.clone();
        match self.st {
            St::ResetAssert => {
                self.cnt += 1;
                if self.cnt > 20 {
                    self.sigs.reset_n = true;
                    self.goto(St::ResetWait);
                    if f.op_before_phystatus {
                        // fault: ask for P0 at once, without waiting for PhyStatus to deassert
                        self.sigs.power_down = pd::P0;
                    }
                }
            }
            St::ResetWait => {
                if !phy[0].phy_status && !self.ps_prev_was_reset() {
                    self.goto(St::Quiet);
                }
            }
            St::Quiet => {
                self.cnt += 1;
                if f.idle_low_in_p1 && self.cnt >= 2 && self.cnt < 8 && strobe {
                    self.sigs.tx_elec_idle = false;
                }
                if self.cnt > 40 {
                    self.sigs.tx_elec_idle = true;
                    if f.detect_not_idle {
                        self.sigs.tx_elec_idle = false;
                    }
                    self.sigs.tx_detect_rx = true;
                    self.goto(St::DetectActive);
                }
            }
            St::DetectActive => {
                self.cnt += 1;
                if f.detect_early_drop && self.cnt == 3 {
                    self.sigs.tx_detect_rx = false;
                }
                if ps_edge {
                    let present = phy[0].rx_status == rxs::DETECTED;
                    self.sigs.tx_detect_rx = false;
                    self.sigs.tx_elec_idle = true;
                    if present {
                        self.lg("receiver detected".into());
                        if f.illegal_power_step {
                            self.sigs.power_down = pd::P2;
                        } else {
                            self.sigs.power_down = pd::P0;
                        }
                        self.goto(St::PowerUp);
                    } else {
                        self.goto(St::Quiet);
                    }
                }
            }
            St::PowerUp => {
                self.cnt += 1;
                if f.power_while_pending && self.cnt == 2 {
                    self.sigs.power_down = pd::P1;
                }
                if ps_edge {
                    self.wait = 1;
                }
                if self.wait == 1 && strobe {
                    self.sigs.rx_standby = false;
                    self.sigs.tx_elec_idle = false;
                    self.goto(St::PollActive);
                }
            }
            St::RecSpeed => self.ctl_speed(phy, ps_edge, strobe),
            St::L0 if self.cfg.loopback_test => self.ctl_loopback(),
            _ => {}
        }
    }

    /// Loopback (section 8.16): TxDetectRx/Loopback with TxElecIdle low makes the PHY send back what it receives; the MAC leaves it
    /// again by deasserting TxDetectRx/Loopback, and resumes with a SKP ordered set (it resets the scrambler of the partner, which
    /// descrambled its own looped stream meanwhile).
    fn ctl_loopback(&mut self) {
        match self.lb_state {
            0 if self.dll_active && self.mem_state == 0 => {
                self.sigs.tx_detect_rx = true;
                self.lb_state = 1;
                self.lb_wait = 0;
                self.lg("loopback entered".into());
            }
            1 => {
                self.lb_wait += 1;
                if self.lb_wait > 400 {
                    self.sigs.tx_detect_rx = false;
                    self.skp_timer = self.cfg.skp_interval;
                    self.lb_state = 2;
                    self.lb_done = true;
                    self.lg("loopback left".into());
                }
            }
            _ => {}
        }
    }

    /// RxPolarity (section 8.17): a lane whose training sequences arrive inverted (D21.5 / D26.5 for D10.2 / D5.2) is fixed by a write
    /// to that lane's message bus (register 3h bit 1) once the common message-bus exercise is over.
    fn pol_step(&mut self, phy: &[PhySigs]) {
        for l in 0..self.cfg.lanes {
            if let Dec::Msg(Msg::WriteAck) = self.lane_dec[l].push(phy[l].p2m) {
                if self.pol_state[l] == 1 {
                    self.pol_state[l] = 2;
                    self.pol_written[l] = true;
                    self.lg(format!("RxPolarity written on lane {l}"));
                }
            }
            let free = (self.mb_state >= 3 || !self.cfg.mb_test) && !self.mb.busy();
            if self.pol_seen[l] && self.pol_state[l] == 0 && free && !self.lane_mb[l].busy() && matches!(self.st, St::PollActive | St::PollConfig) {
                self.lane_mb[l].send(Msg::WriteC { addr: 0x3, data: 0x02 });
                self.pol_state[l] = 1;
            }
        }
    }

    /// The de-skew stage: rows of one symbol per lane, formed when every lane has one; a row with COM on some lanes waits for COM on all
    /// of them (lanes that are behind catch up), and the extra SKPs of a lane whose elastic buffer added one are dropped.
    fn deskew(&mut self) {
        let lanes = self.cfg.lanes;
        loop {
            for l in 0..lanes {
                while self.drop_skp[l] {
                    match self.lq[l].front() {
                        Some(&(b, true)) if b == k::SKP => {
                            self.lq[l].pop_front();
                        }
                        Some(_) => self.drop_skp[l] = false,
                        None => break,
                    }
                }
            }
            if self.lq.iter().any(VecDeque::is_empty) {
                // a lane without a symbol yet: the others wait (the skew of the line)
                if self.lq.iter().any(|q| !q.is_empty()) {
                    self.deskew_waits += 1;
                }
                return;
            }
            let ncom = self.lq.iter().filter(|q| q.front() == Some(&(k::COM, true))).count();
            if ncom != 0 && ncom != lanes {
                // COM on some lanes only: the lanes that have not reached theirs yet are behind; their symbols before it belong to no
                // row (this is how the first alignment is found, and how a lane that lost the row structure finds it again)
                // a lane whose COM has waited longer than the skew the MAC accepts holds a COM the others will never match
                for q in self.lq.iter_mut() {
                    if q.front() != Some(&(k::COM, true)) || q.len() > MAX_SKEW {
                        q.pop_front();
                        self.deskew_drops += 1;
                    }
                }
                continue;
            }
            let mut row = Vec::with_capacity(lanes);
            for l in 0..lanes {
                let sym = self.lq[l].pop_front().unwrap();
                if sym == (k::SKP, true) && self.prev_sym[l] == (k::COM, true) {
                    self.drop_skp[l] = true;
                }
                self.prev_sym[l] = sym;
                row.push(sym);
            }
            self.rows += 1;
            self.cols.push_back(row);
        }
    }

    fn ps_prev_was_reset(&self) -> bool {
        false
    }

    fn ctl_speed(&mut self, phy: &[PhySigs], ps_edge: bool, strobe: bool) {
        let f = self.cfg.faults.clone();
        match self.sub {
            0 => {
                // EIOS queued: wait until it has gone out and the PHY has drained it
                if self.txq[0].is_empty() && strobe {
                    self.sigs.tx_elec_idle = true;
                    self.sigs.rx_standby = true;
                    self.sub = 1;
                    self.wait = 0;
                }
            }
            1 => {
                self.wait += 1;
                if self.wait > 8 && strobe {
                    let new = self.cfg.max_rate.min(1);
                    if f.rate_change_not_idle {
                        self.sigs.tx_elec_idle = false;
                    }
                    self.sigs.rate = if f.reserved_rate { 9 } else { new };
                    self.rate_pending(new);
                    self.sub = 2;
                    self.wait = 0;
                }
            }
            2 => {
                if f.rate_change_no_wait && self.wait == 0 {
                    // fault: a second request before PhyStatus
                    self.sigs.rate = 0;
                }
                if f.idle_drop_before_status && self.wait >= 2 && strobe {
                    self.sigs.tx_elec_idle = false;
                }
                self.wait += 1;
                let _ = phy;
                if ps_edge || (f.reserved_rate && self.wait > 60) || (f.rate_change_no_wait && self.wait > 60) {
                    self.rate = self.new_rate;
                    self.cad = 0;
                    self.reanchor = true;
                    self.lg(format!("rate -> {}", self.rate));
                    self.sub = 3;
                    self.wait = 0;
                }
            }
            3 => {
                // electrical idle for at least 800 ns (the partner holds idle too): 1 us of PCLK
                self.wait += 1;
                if self.wait > 600 && strobe {
                    self.sigs.tx_elec_idle = false;
                    self.sigs.rx_standby = false;
                    self.tx_scr.advance(true);
                    self.rx_scr.advance(true);
                    for r in self.rx.iter_mut() {
                        *r = RxLane::default();
                    }
                    self.cols.clear();
                    // whatever the lanes still held of the electrical idle ordered set (it ends at different times on skewed lanes) is
                    // not part of the new stream
                    self.lq.iter_mut().for_each(VecDeque::clear);
                    self.drop_skp.iter_mut().for_each(|d| *d = false);
                    self.prev_sym.iter_mut().for_each(|p| *p = (0, false));
                    self.speed_change = false;
                    self.goto(St::RecLock);
                }
            }
            _ => {}
        }
    }

    fn rate_pending(&mut self, new: u8) {
        self.new_rate = new;
    }
}

// ---------------------------------------------------------------------------------------------- symbols

impl RefMac {
    fn ts_cond(&self, l: usize, t: &Ts) -> bool {
        match self.st {
            St::PollActive => t.link == NOLINK && t.lane == NOLINK,
            St::PollConfig => t.id == TS2 && t.link == NOLINK && t.lane == NOLINK,
            St::CfgLwStart => t.id == TS1 && t.link == 0 && t.lane == NOLINK,
            St::CfgLwAccept => t.id == TS1 && t.link == 0 && t.lane == l as u8,
            St::CfgComplete => t.id == TS2 && t.link == 0 && t.lane == l as u8,
            // Recovery.RcvrLock leaves on eight consecutive TS1 or TS2 (a partner that was faster has already moved on to TS2)
            St::RecLock => (t.id == TS1 || t.id == TS2) && t.link == 0 && t.lane == l as u8,
            St::RecCfg => t.id == TS2 && t.link == 0 && t.lane == l as u8,
            _ => false,
        }
    }

    /// Process every received column: descramble, parse ordered sets, training sequences and packets.
    fn rx_columns(&mut self) {
        let lanes = self.cfg.lanes;
        while let Some(col) = self.cols.pop_front() {
            let key = self.rx_scr.key();
            let mut in_ts = vec![false; lanes];
            for l in 0..lanes {
                let (b, kk) = col[l];
                let rl = &mut self.rx[l];
                if kk && b == k::COM {
                    rl.prev_com = true;
                    rl.ts.clear();
                    rl.ts_left = 0;
                    rl.os = 0;
                    continue;
                }
                if rl.prev_com {
                    rl.prev_com = false;
                    if (!kk) || b == k::PAD {
                        rl.ts_left = 15;
                    } else {
                        rl.os = if kk && b == k::SKP { 1 } else if kk && b == k::IDL { 2 } else { 3 };
                        // a SKP ordered set reaches here as COM, SKP (the de-skew stage dropped the other SKPs)
                        rl.os_left = if rl.os == 1 { 0 } else { 2 };
                        if rl.os == 1 && l == 0 {
                            self.dll.skps += 1;
                        }
                        if rl.os == 2 && l == 0 {
                            self.eios_seen += 1;
                        }
                        continue;
                    }
                }
                if rl.ts_left > 0 {
                    rl.ts.push((b, kk));
                    rl.ts_left -= 1;
                    in_ts[l] = true;
                    if rl.ts_left == 0 {
                        let s = &rl.ts;
                        let id = s[14].0;
                        let t = Ts {
                            id,
                            link: if s[0].1 { NOLINK } else { s[0].0 },
                            lane: if s[1].1 { NOLINK } else { s[1].0 },
                            rate: s[3].0,
                            ctl: s[4].0,
                        };
                        if id == TS1 || id == TS2 {
                            self.rx_ts[l] = Some(t);
                            self.ts_new[l] = true;
                        } else if id == 0xb5 || id == 0xba {
                            // TS1 / TS2 with every bit of the identifier inverted: the lane's polarity is swapped
                            self.pol_seen[l] = true;
                        }
                    }
                    continue;
                }
                if rl.os_left > 0 {
                    rl.os_left -= 1;
                    continue;
                }
            }
            // descramble data symbols that are not in a TS, and run the packet parser in lane order
            for l in 0..lanes {
                let (b, kk) = col[l];
                if in_ts[l] || (kk && b == k::COM) {
                    continue;
                }
                // ordered-set symbols that follow a COM are K symbols: nothing to descramble
                let d = if kk { b } else { b ^ key };
                self.rx_symbol(l, d, kk);
            }
            let l0 = col[0];
            if l0.1 && l0.0 == k::COM {
                self.rx_scr.advance(true);
            } else if !(l0.1 && l0.0 == k::SKP) {
                self.rx_scr.advance(false);
            }
        }
    }

    fn rx_symbol(&mut self, l: usize, b: u8, kk: bool) {
        if kk {
            match b {
                k::STP => self.pkt = Some((true, Vec::new())),
                k::SDP => self.pkt = Some((false, Vec::new())),
                k::END => {
                    if let Some((tlp, v)) = self.pkt.take() {
                        self.finish_pkt(tlp, v);
                    }
                }
                k::EDB => self.pkt = None,
                _ => {}
            }
            return;
        }
        if let Some((_, v)) = self.pkt.as_mut() {
            v.push(b);
        } else if l == 0 && b == 0 {
            self.idle_rx += 1;
        }
    }

    fn finish_pkt(&mut self, tlp: bool, v: Vec<u8>) {
        if !tlp {
            if v.len() != 6 {
                self.dll.bad_dllp_crc += 1;
                return;
            }
            let mut crc = 0xffffu32;
            for &d in &v[0..4] {
                crc = pci_crc(u32::from(d), crc, 8, 0x100b, 16);
            }
            let c0 = (BITREV8[((crc >> 8) & 0xff) as usize] ^ 0xff) as u8;
            let c1 = (BITREV8[(crc & 0xff) as usize] ^ 0xff) as u8;
            if c0 != v[4] || c1 != v[5] {
                self.dll.bad_dllp_crc += 1;
                return;
            }
            let ty = v[0];
            match ty {
                0x00 => self.dll.acks.push((u16::from(v[2] & 0xf) << 8) | u16::from(v[3])),
                0x40 | 0x50 | 0x60 => self.dll.initfc1[((ty >> 4) - 4) as usize] = true,
                0xc0 | 0xd0 | 0xe0 => self.dll.initfc2[((ty >> 4) - 0xc) as usize] = true,
                _ => {}
            }
            return;
        }
        if v.len() < 2 + 12 + 4 {
            self.dll.bad_lcrc += 1;
            return;
        }
        let body = &v[..v.len() - 4];
        let mut crc = 0xffff_ffffu32;
        for &d in body {
            crc = pci_crc(u32::from(d), crc, 8, 0x04c1_1db7, 32);
        }
        let want: Vec<u8> = [24, 16, 8, 0].iter().map(|s| (BITREV8[((crc >> s) & 0xff) as usize] ^ 0xff) as u8).collect();
        if want != v[v.len() - 4..] {
            self.dll.bad_lcrc += 1;
            return;
        }
        let seq = (u16::from(v[0] & 0xf) << 8) | u16::from(v[1]);
        self.ack_due.push(seq);
        let t = v[2..v.len() - 4].to_vec();
        if t[0] == 0x4a || t[0] == 0x0a {
            self.completions.push(t.clone());
        }
        self.dll.tlps.push(t);
    }

    fn rx_ts_update(&mut self) {
        for l in 0..self.cfg.lanes {
            if !self.ts_new[l] {
                continue;
            }
            self.ts_new[l] = false;
            let t = self.rx_ts[l].unwrap();
            if self.st == St::L0 && t.id == TS1 {
                self.l0_ts1 = true;
            }
            if matches!(self.st, St::L0 | St::RecLock | St::RecCfg | St::RecIdle) && l == 0 && self.last_logged != Some(t) {
                self.last_logged = Some(t);
                self.lg(format!("rx {:x?} in {:?}", t, self.st));
            }
            if t.id == TS2 && matches!(self.st, St::PollConfig | St::CfgComplete | St::RecCfg) {
                self.first_rx_ts2 = true;
            }
            if self.ts_cond(l, &t) {
                if t.id == TS1 {
                    self.tcnt1[l] += 1;
                } else {
                    self.tcnt2[l] += 1;
                }
            } else if matches!(self.st, St::PollActive) {
                // (TS1 and TS2 both count in Polling.Active only through ts_cond)
            } else {
                if t.id == TS1 {
                    self.tcnt1[l] = 0;
                } else {
                    self.tcnt2[l] = 0;
                }
            }
            if matches!(self.st, St::RecLock | St::RecCfg) && t.rate & 0x80 != 0 && t.id == TS1 || t.id == TS2 && t.rate & 0x80 != 0 && self.st == St::RecCfg {
                self.peer_speed = true;
            }
            if self.st == St::RecLock && t.rate & 0x80 != 0 {
                self.peer_speed = true;
            }
        }
    }

    fn rate_field(&self) -> u8 {
        if self.cfg.max_rate >= 1 { 0x06 } else { 0x02 }
    }

    fn enq_ts(&mut self, id: u8, link: Option<u8>, lane_of: impl Fn(usize) -> Option<u8>, ctl: u8) {
        let rate_field = self.rate_field();
        for l in 0..self.cfg.lanes {
            let q = &mut self.txq[l];
            q.push_back((k::COM, true, false));
            match link {
                Some(n) => q.push_back((n, false, false)),
                None => q.push_back((k::PAD, true, false)),
            }
            match lane_of(l) {
                Some(n) => q.push_back((n, false, false)),
                None => q.push_back((k::PAD, true, false)),
            }
            q.push_back((0x40, false, false)); // N_FTS
            q.push_back((rate_field | (ctl & 0x80), false, false));
            q.push_back((ctl & 0x7f, false, false));
            for _ in 0..10 {
                q.push_back((id, false, false));
            }
            // symbols 6..15 are 10; fill the 16 total: COM + link + lane + nfts + rate + ctl + 10 ids = 16
        }
    }

    fn enq_idle(&mut self) {
        for l in 0..self.cfg.lanes {
            self.txq[l].push_back((0x00, false, true));
        }
    }

    fn enq_skp(&mut self) {
        for l in 0..self.cfg.lanes {
            let q = &mut self.txq[l];
            q.push_back((k::COM, true, false));
            for _ in 0..3 {
                q.push_back((k::SKP, true, false));
            }
        }
    }

    fn enq_eios(&mut self) {
        // PIPE 8.19: on a 16- or 32-bit interface the MAC aligns the electrical idle ordered set so that COM is on the low-order lanes
        // (symbol 0 of a word): pad with logical idle up to the next word boundary
        let pad = (self.w() - (self.row_pos + self.txq[0].len()) % self.w()) % self.w();
        for _ in 0..pad {
            self.enq_idle();
        }
        for l in 0..self.cfg.lanes {
            let q = &mut self.txq[l];
            q.push_back((k::COM, true, false));
            for _ in 0..3 {
                q.push_back((k::IDL, true, false));
            }
        }
    }

    /// Enqueue a packet (framing included), striped over the lanes, padded to a whole column with PAD.
    fn enq_pkt(&mut self, syms: Vec<Sym>) {
        let lanes = self.cfg.lanes;
        let mut i = 0;
        for s in syms.iter() {
            self.txq[i % lanes].push_back(*s);
            i += 1;
        }
        while i % lanes != 0 {
            self.txq[i % lanes].push_back((k::PAD, true, false));
            i += 1;
        }
    }

    fn dllp(ty: u8, b1: u8, b2: u8, b3: u8) -> Vec<Sym> {
        let d = [ty, b1, b2, b3];
        let mut crc = 0xffffu32;
        for &x in &d {
            crc = pci_crc(u32::from(x), crc, 8, 0x100b, 16);
        }
        let mut v = vec![(k::SDP, true, false)];
        for &x in &d {
            v.push((x, false, true));
        }
        v.push(((BITREV8[((crc >> 8) & 0xff) as usize] ^ 0xff) as u8, false, true));
        v.push(((BITREV8[(crc & 0xff) as usize] ^ 0xff) as u8, false, true));
        v.push((k::END, true, false));
        v
    }

    fn tlp(seq: u16, t: &[u8]) -> Vec<Sym> {
        let mut body = vec![(seq >> 8) as u8 & 0xf, seq as u8];
        body.extend_from_slice(t);
        let mut crc = 0xffff_ffffu32;
        for &x in &body {
            crc = pci_crc(u32::from(x), crc, 8, 0x04c1_1db7, 32);
        }
        let mut v = vec![(k::STP, true, false)];
        for &x in &body {
            v.push((x, false, true));
        }
        for s in [24, 16, 8, 0] {
            v.push(((BITREV8[((crc >> s) & 0xff) as usize] ^ 0xff) as u8, false, true));
        }
        v.push((k::END, true, false));
        v
    }

    fn initfc(ty: u8) -> Vec<Sym> {
        // header credits 32, data credits 256 (scale 01 for headers)
        let (h, dcr) = (32u16, 256u16);
        let b1 = ((h >> 2) & 0x3f) as u8;
        let b2 = (((h & 3) << 6) as u8) | ((dcr >> 8) as u8 & 0xf);
        let b3 = dcr as u8;
        Self::dllp(ty, b1, b2, b3)
    }

    /// One symbol time: receive, run the state transitions, then produce the next transmit word.
    fn symbol_time(&mut self, row: usize) {
        self.rx_columns();
        self.rx_ts_update();
        self.transitions();
        let sending = !self.sigs.tx_elec_idle;
        if self.txq[0].is_empty() && sending {
            self.refill();
        }
        let raw0 = self.txq[0].front().copied().unwrap_or((0, false, false));
        let key = self.tx_scr.key();
        for l in 0..self.cfg.lanes {
            let (b, kk, scr) = self.txq[l].pop_front().unwrap_or((0, false, false));
            self.cur_rows[l][row] = (if scr && !kk { b ^ key } else { b }, kk);
        }
        self.row_pos = (self.row_pos + 1) % self.w();
        if sending {
            self.tx_words += 1;
            if raw0.1 && raw0.0 == k::COM {
                self.tx_scr.advance(true);
            } else if !(raw0.1 && raw0.0 == k::SKP) {
                self.tx_scr.advance(false);
            }
        }
        self.skp_timer += 1;
    }

    fn all(&self, v: &[u32], t: u32) -> bool {
        v.iter().all(|&c| c >= t)
    }

    fn any_ts(&self) -> bool {
        (0..self.cfg.lanes).all(|l| self.tcnt1[l] + self.tcnt2[l] >= 8)
    }

    fn transitions(&mut self) {
        let t2_8 = self.all(&self.tcnt2, 8);
        match self.st {
            St::PollActive => {
                if self.sent_ts >= 16 && self.any_ts() {
                    self.goto(St::PollConfig);
                }
            }
            St::PollConfig => {
                if t2_8 && self.sent_ts >= 16 {
                    self.goto(St::CfgLwStart);
                }
            }
            St::CfgLwStart => {
                if self.tcnt1[0] >= 2 {
                    self.goto(St::CfgLwAccept);
                }
            }
            St::CfgLwAccept => {
                if self.all(&self.tcnt1, 2) {
                    self.goto(St::CfgComplete);
                }
            }
            St::CfgComplete => {
                if t2_8 && self.sent_ts >= 16 {
                    self.goto(St::CfgIdle);
                }
            }
            St::CfgIdle => {
                if (self.idle_rx >= 8 && self.idle_tx >= 16) || self.pkt.is_some() {
                    self.on_l0();
                }
            }
            St::L0 => {
                if self.l0_ts1 {
                    self.l0_ts1 = false;
                    self.peer_speed = false;
                    self.goto(St::RecLock);
                    self.rx_ts_update_from_last();
                }
            }
            St::RecLock => {
                if self.peer_speed && self.cfg.max_rate >= 1 && self.rate < 1 {
                    self.speed_change = true;
                }
                if self.any_ts() {
                    self.goto_keep_speed(St::RecCfg);
                }
            }
            St::RecCfg => {
                if self.peer_speed && self.cfg.max_rate >= 1 && self.rate < 1 {
                    self.speed_change = true;
                }
                // PCIe Base 6.0 4.2.7.4.4: with speed_change set at the 8b/10b rates at least 32 TS2 follow the first one received
                let need = if self.speed_change { 32 } else { 16 };
                if t2_8 && self.sent_ts >= need {
                    if self.speed_change && self.cfg.max_rate > self.rate {
                        self.goto(St::RecSpeed);
                        self.enq_eios();
                        self.new_rate = self.cfg.max_rate.min(1);
                    } else {
                        self.goto(St::RecIdle);
                    }
                }
            }
            St::RecIdle => {
                if self.idle_rx >= 8 && self.idle_tx >= 16 {
                    self.on_l0();
                }
            }
            _ => {}
        }
    }

    fn rx_ts_update_from_last(&mut self) {
        for l in 0..self.cfg.lanes {
            if let Some(t) = self.rx_ts[l] {
                if t.id == TS1 && self.ts_cond(l, &t) {
                    self.tcnt1[l] += 1;
                }
                if t.rate & 0x80 != 0 {
                    self.peer_speed = true;
                }
            }
        }
    }

    fn goto_keep_speed(&mut self, st: St) {
        let sc = self.speed_change;
        self.goto(st);
        self.speed_change = sc;
    }

    fn on_l0(&mut self) {
        self.goto(St::L0);
        self.speed_change = false;
        self.final_rate = self.rate;
        if self.l0_cycle.is_none() {
            self.l0_cycle = Some(self.cycle);
        }
        self.lg(format!("L0 at rate {}", self.rate));
    }

    fn refill(&mut self) {
        match self.st {
            St::PollActive => {
                self.enq_ts(TS1, None, |_| None, 0);
                self.sent_ts += 1;
            }
            St::PollConfig => {
                self.enq_ts(TS2, None, |_| None, 0);
                if self.first_rx_ts2 {
                    self.sent_ts += 1;
                }
            }
            St::CfgLwStart => {
                self.enq_ts(TS1, Some(0), |_| None, 0);
            }
            St::CfgLwAccept => {
                self.enq_ts(TS1, Some(0), |l| Some(l as u8), 0);
            }
            St::CfgComplete => {
                self.enq_ts(TS2, Some(0), |l| Some(l as u8), 0);
                if self.first_rx_ts2 {
                    self.sent_ts += 1;
                }
            }
            St::CfgIdle | St::RecIdle => {
                self.enq_idle();
                self.idle_tx += 1;
            }
            St::RecLock => {
                let ctl = if self.speed_change { 0x80 } else { 0 };
                self.enq_ts(TS1, Some(0), |l| Some(l as u8), ctl);
            }
            St::RecCfg => {
                let ctl = if self.speed_change { 0x80 } else { 0 };
                self.enq_ts(TS2, Some(0), |l| Some(l as u8), ctl);
                if self.first_rx_ts2 {
                    self.sent_ts += 1;
                }
            }
            St::L0 => self.dll_refill(),
            _ => {}
        }
    }

    fn dll_refill(&mut self) {
        if let Some(&s) = self.ack_due.last() {
            self.ack_due.clear();
            let v = Self::dllp(0x00, 0, (s >> 8) as u8 & 0xf, s as u8);
            self.enq_pkt(v);
            return;
        }
        if self.skp_timer >= self.cfg.skp_interval {
            self.skp_timer = 0;
            self.enq_skp();
            return;
        }
        if !self.dll_active {
            let all1 = self.dll.initfc1.iter().all(|&b| b);
            let all2 = self.dll.initfc2.iter().all(|&b| b);
            if all1 && self.fc_sent1 >= 3 && !all2 {
                let ty = 0xc0 + 0x10 * (self.fc_sent2 % 3) as u8;
                self.fc_sent2 += 1;
                self.enq_pkt(Self::initfc(ty));
            } else if all1 && all2 && self.fc_sent2 >= 3 {
                self.dll_active = true;
                self.lg("data link active".into());
            } else {
                let ty = 0x40 + 0x10 * (self.fc_sent1 % 3) as u8;
                self.fc_sent1 += 1;
                self.enq_pkt(Self::initfc(ty));
            }
            return;
        }
        if self.cfg.mem_test && self.rate >= self.cfg.max_rate.min(1) && (!self.cfg.loopback_test || self.lb_state == 2) {
            self.mem_wait += 1;
            match self.mem_state {
                0 if self.mem_wait > 40 => {
                    let t = [0x40, 0, 0, 1, 0, 1, 0, 0x0f, 0, 0, 0x01, 0, 0xde, 0xad, 0xbe, 0xef];
                    let seq = self.next_seq;
                    self.next_seq += 1;
                    self.enq_pkt(Self::tlp(seq, &t));
                    self.mem_state = 1;
                    self.mem_wait = 0;
                    return;
                }
                1 if !self.dll.acks.is_empty() && self.mem_wait > 40 => {
                    let t = [0x00, 0, 0, 1, 0, 1, 5, 0x0f, 0, 0, 0x01, 0];
                    let seq = self.next_seq;
                    self.next_seq += 1;
                    self.enq_pkt(Self::tlp(seq, &t));
                    self.mem_state = 2;
                    self.mem_wait = 0;
                    return;
                }
                2 if !self.completions.is_empty() => {
                    self.mem_state = 3;
                    self.done_cycle = Some(self.cycle);
                    self.lg("memory test done".into());
                }
                _ => {}
            }
        }
        self.enq_idle();
    }

    /// Debug: the last training sequence seen per lane and the counters.
    pub fn debug_rx(&self) -> String {
        format!(
            "rx_ts {:?} tcnt1 {:?} tcnt2 {:?} first_rx_ts2 {} sent_ts {} idle_rx {} idle_tx {}",
            self.rx_ts, self.tcnt1, self.tcnt2, self.first_rx_ts2, self.sent_ts, self.idle_rx, self.idle_tx
        )
    }
}
