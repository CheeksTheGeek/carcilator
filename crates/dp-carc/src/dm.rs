// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DP++ dual-mode fixture of the end-to-end run (README section 37): the Source-side or Sink-side cable adaptor (`dp::dual::AdaptorDdc` on the DDC pins, the CA_DET level, the
//! pin 13 / 14 levels of a tethered cable) around a dual-mode device written in SystemVerilog (`rtl/dp_ref/dp_dm.sv`), and the checker (`dp::dual::DmChk`, rules DP-E1 .. DP-E7).
//! The analogue quantities of the guideline (voltages, capacitance) cross the pins as integers (mV, pF): the digital abstraction of a pin level, judged against the same limits.
//! The I2C bus is judged at wire level: a passive decoder reads the resolved SCL / SDA of the device and the adaptor and reports the ID read (the bytes the adaptor drove).

use carcilator_rt::foreign::{Foreign, Init, Io};
use dp::aux::{self, Burst, Rep, Req, Rx, Side, Tx, UI_PS};
use dp::chk::Checker;
use dp::connoff::{ConnOff, ENTRY_REQUESTED, ESI0};
use dp::dual::{Adaptor, AdaptorDdc, AdaptorType, DmChk, ID, ID_ADDR7, Mode, Supply, ca_det_mv};
use periph::i2c::controller::Bus;
use std::collections::VecDeque;

const PRINT_LIMIT: usize = 40;
const EDID_LEN: usize = 128;

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("dp-carc: dm_port instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("dp-carc: dm_port instance {} has no output port `{n}`", init.instance))
}

/// Passive I2C decoder of the resolved bus: START / STOP, the address byte, its ACK, the data bytes.
#[derive(Default)]
struct Decoder {
    prev: Option<Bus>,
    bits: Vec<bool>,
    addr: Option<u8>,
    acked: bool,
    data: Vec<u8>,
    active: bool,
}

/// A finished transaction: the address byte (with R/W), whether it was acknowledged, the data bytes.
struct Txn {
    addr: u8,
    acked: bool,
    data: Vec<u8>,
}

impl Decoder {
    fn step(&mut self, b: Bus) -> Option<Txn> {
        let p = self.prev.replace(b)?;
        let mut done = None;
        if p.scl && b.scl && p.sda && !b.sda {
            // START or repeated START
            done = self.finish();
            self.active = true;
            self.bits.clear();
            self.addr = None;
            self.data.clear();
            self.acked = false;
        } else if p.scl && b.scl && !p.sda && b.sda {
            done = self.finish();
            self.active = false;
        } else if !p.scl && b.scl && self.active {
            self.bits.push(b.sda);
            if self.bits.len() == 9 {
                let byte = self.bits[..8].iter().fold(0u8, |a, &x| (a << 1) | u8::from(x));
                let ack = !self.bits[8];
                if self.addr.is_none() {
                    self.addr = Some(byte);
                    self.acked = ack;
                } else if self.addr.is_some_and(|a| a & 1 == 1) {
                    self.data.push(byte);
                }
                self.bits.clear();
            }
        }
        done
    }

    fn finish(&mut self) -> Option<Txn> {
        if !self.active {
            return None;
        }
        self.addr.map(|addr| Txn { addr, acked: self.acked, data: std::mem::take(&mut self.data) })
    }
}

/// The upstream device's side of the AUX_CH: a queue of requests, the burst on the line, the request waiting for its reply, and the receiver of the sink's bursts.
struct Master {
    queue: VecDeque<(u64, Req)>,
    tx: Option<Tx>,
    waiting: Option<(Req, u64, u64)>,
    rx: Rx,
    irq_t: Option<u64>,
    wrote: bool,
    lost: u64,
}

pub struct DmPort {
    name: String,
    sink_role: bool,
    /// ROLE 2: the CONNECTED_OFF entry request of a sink (`dp::connoff`, DP-W6): the fixture is the upstream device, which clears the request `clear_us` after it (0: never).
    co_role: bool,
    co: ConnOff,
    clear_us: u64,
    /// The upstream device's AUX_CH master (the request and the clear of CONNECTED_OFF_ENTRY_REQUESTED are DPCD accesses of the AUX_CH: reads and a write of 02005h) and the AUX line checker.
    m: Master,
    achk: Checker,
    aux_txns: u64,
    i_auxs_o: usize,
    i_auxs_oe: usize,
    o_aux_i: usize,
    o_aux_ie: usize,
    aux_level: Option<bool>,
    adaptor: Option<Adaptor>,
    dev: AdaptorDdc,
    edid: Vec<u8>,
    chk: DmChk,
    dec: Decoder,
    pin13_h: bool,
    pin14_h: bool,
    bus: Bus,
    quiet: bool,
    // port indices
    i_scl_lo: usize,
    i_sda_lo: usize,
    i_ddc_en: usize,
    i_aux_en: usize,
    i_mode: usize,
    i_mode_v: usize,
    i_pwr_mv: usize,
    i_pull_mv: usize,
    i_term_mv: usize,
    i_cap_pf: usize,
    i_lane_map: usize,
    i_aux_map: usize,
    i_hpd: usize,
    i_pwr_en: usize,
    i_pwr_v: usize,
    i_done: usize,
    o_ca_det: usize,
    o_scl: usize,
    o_sda: usize,
    o_pin13: usize,
    o_pin14: usize,
    // last sampled values
    ddc_en: bool,
    aux_en: bool,
    hpd: bool,
    mode_v: bool,
    pwr_v: bool,
    printed: usize,
    edid_ok: u64,
    id_ok: u64,
    reported: bool,
    done_at: Option<u64>,
    ca_judged: bool,
    /// The TMDS side (README section 37): the source's TMDS enable, its refusal, the clock the link receiver measured on the wire, and what was seen.
    i_tmds_en: usize,
    i_tmds_ref: usize,
    i_tmds_khz: usize,
    tmds_seen: bool,
    tmds_refused: bool,
    tmds_khz: u64,
    reg_reads: u64,
}

fn adaptor_of(v: i64) -> Option<Adaptor> {
    match v {
        1 => Some(Adaptor::Hdmi),
        2 => Some(Adaptor::Dvi),
        _ => None,
    }
}

impl Foreign for DmPort {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let g = |n: &str, d: i64| init.param_int(n).unwrap_or(d);
        let pa = |n: &str, d: i64| init.plusarg(n).and_then(|v| v.parse::<i64>().ok()).unwrap_or(d);
        // `+DP_ROLE=n` / `+DP_ADAPTOR=n` override the parameters: one build serves every run
        let role = pa("DP_ROLE=", g("ROLE", 0));
        let adaptor = adaptor_of(pa("DP_ADAPTOR=", g("ADAPTOR", 1)));
        let edid: Vec<u8> = (0..EDID_LEN as u32).map(|i| (i * 3) as u8).collect();
        let ad_fault = init.plusarg("DP_ADFAULT=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0) != 0;
        // an adaptor that is not plugged still needs a device object: a DVI one (it never answers at 80h)
        let mut dev = AdaptorDdc::new(adaptor.unwrap_or(Adaptor::Dvi), ad_fault && adaptor.is_some(), &edid);
        // `+DP_ADAPTYPE=2`: a type 2 adaptor (REG_ADAPTOR_ID A0h), `=3` an LSPCON (A8h), reporting `+DP_MAXCLK=n` (decimal, units of 2.5 MHz, default 120 = 300 MHz; 66 = 0x42 = 165 MHz,
        // 136 = 0x88 = 340 MHz, 0 and 255 report no limit) in register 1Dh (Linux drm_dp_dual_mode_helper, defined here: DP++ standard not in hand); `+DP_ADAID=n` (decimal) sets
        // REG_ADAPTOR_ID to any value (a source takes everything but 160 / 168 for a type 1 adaptor); `+DP_ADAPTYPE=1` (default) reads 00h.
        let maxclk = pa("DP_MAXCLK=", 120) as u8;
        let adaid = match pa("DP_ADAPTYPE=", 1) {
            2 => Some(dp::dual::ADAPTOR_ID_TYPE2),
            3 => Some(dp::dual::ADAPTOR_ID_LSPCON),
            _ => None,
        }
        .or_else(|| init.plusarg("DP_ADAID=").and_then(|v| v.parse::<u8>().ok()));
        if let Some(id) = adaid {
            dev = dev.with_adaptor_id(id, maxclk);
        }
        let pin = |n: &str, d: u32| init.plusarg(n).and_then(|v| v.parse::<u32>().ok()).unwrap_or(d) != 0;
        DmPort {
            name: init.instance.to_string(),
            sink_role: role == 1,
            co_role: role == 2,
            co: ConnOff::new(),
            clear_us: init.plusarg("DP_CLEAR_US=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(500_000),
            m: Master { queue: VecDeque::new(), tx: None, waiting: None, rx: Rx::default(), irq_t: None, wrote: false, lost: 0 },
            achk: {
                // the DUT is the sink: the source's own bursts are not judged, the sink's replies and the transaction syntax are
                let mut c = Checker::new(4);
                c.dut_is_sink = true;
                c
            },
            aux_txns: 0,
            i_auxs_o: idx_in(init, "auxs_o"),
            i_auxs_oe: idx_in(init, "auxs_oe"),
            o_aux_i: idx_out(init, "aux_i"),
            o_aux_ie: idx_out(init, "aux_ie"),
            aux_level: None,
            adaptor,
            dev,
            edid,
            chk: match adaid {
                Some(id) => DmChk::new(adaptor).with_adaptor_id(id, maxclk),
                None => DmChk::new(adaptor),
            },
            dec: Decoder::default(),
            pin13_h: pin("DP_PIN13=", 0),
            pin14_h: pin("DP_PIN14=", 0),
            bus: Bus { scl: true, sda: true },
            quiet: init.test_plusarg("DP_QUIET"),
            i_scl_lo: idx_in(init, "scl_lo"),
            i_sda_lo: idx_in(init, "sda_lo"),
            i_ddc_en: idx_in(init, "ddc_en"),
            i_aux_en: idx_in(init, "aux_en"),
            i_mode: idx_in(init, "mode"),
            i_mode_v: idx_in(init, "mode_v"),
            i_pwr_mv: idx_in(init, "pwr_mv"),
            i_pull_mv: idx_in(init, "pull_mv"),
            i_term_mv: idx_in(init, "term_mv"),
            i_cap_pf: idx_in(init, "cap_pf"),
            i_lane_map: idx_in(init, "lane_map"),
            i_aux_map: idx_in(init, "aux_map"),
            i_hpd: idx_in(init, "hpd"),
            i_pwr_en: idx_in(init, "pwr_en"),
            i_pwr_v: idx_in(init, "pwr_v"),
            i_done: idx_in(init, "done"),
            o_ca_det: idx_out(init, "ca_det_mv"),
            o_scl: idx_out(init, "scl_i"),
            o_sda: idx_out(init, "sda_i"),
            o_pin13: idx_out(init, "pin13"),
            o_pin14: idx_out(init, "pin14"),
            ddc_en: false,
            aux_en: false,
            hpd: false,
            mode_v: false,
            pwr_v: false,
            printed: 0,
            edid_ok: 0,
            id_ok: 0,
            reported: false,
            done_at: None,
            ca_judged: false,
            i_tmds_en: idx_in(init, "tmds_en"),
            i_tmds_ref: idx_in(init, "tmds_ref"),
            i_tmds_khz: idx_in(init, "tmds_khz"),
            tmds_seen: false,
            tmds_refused: false,
            tmds_khz: 0,
            reg_reads: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive(io);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = io.time();
        let u = |i: usize| -> u64 { if io.input_has_x(i) { 0 } else { io.input_u64(i) } };
        let (scl_lo, sda_lo) = (u(self.i_scl_lo) & 1 != 0, u(self.i_sda_lo) & 1 != 0);
        let (ddc, aux) = (u(self.i_ddc_en) & 1 != 0, u(self.i_aux_en) & 1 != 0);
        let mode_v = u(self.i_mode_v) & 1 != 0;
        let hpd = u(self.i_hpd) & 1 != 0;
        let pwr_v = u(self.i_pwr_v) & 1 != 0;
        let done = u(self.i_done) & 1 != 0;
        let (pwr_mv, pull_mv, term_mv, cap_pf) = (u(self.i_pwr_mv), u(self.i_pull_mv), u(self.i_term_mv), u(self.i_cap_pf));
        let (mode, lane_map, aux_map, pwr_en) = (u(self.i_mode), u(self.i_lane_map), u(self.i_aux_map), u(self.i_pwr_en) & 1 != 0);

        // CA_DET is a level the fixture drives: judge it once per run, at the first clock
        if !self.ca_judged {
            self.ca_judged = true;
            self.chk.ca_det(t, ca_det_mv(self.adaptor.is_some()));
        }
        if (ddc, aux) != (self.ddc_en, self.aux_en) {
            self.ddc_en = ddc;
            self.aux_en = aux;
            self.chk.enables(t, ddc, aux);
        }
        // the I2C bus: the device's pulls and the adaptor's drive (wired-AND)
        let d = self.dev.eval(t, self.bus);
        self.bus = Bus { scl: !(scl_lo || d.scl_lo), sda: !(sda_lo || d.sda_lo) };
        if let Some(tx) = self.dec.step(self.bus) {
            self.on_txn(t, tx);
        }
        if mode_v && !self.mode_v {
            let m = match mode {
                1 => Mode::Dp,
                2 => Mode::Dvi,
                3 => Mode::Hdmi,
                _ => Mode::Off,
            };
            self.chk.mode(t, m);
            if self.sink_role {
                self.chk.supply(t, Supply::SinkTerm, term_mv);
                self.chk.ddc_capacitance(t, cap_pf, false);
            } else {
                self.chk.supply(t, Supply::DpPwr, pwr_mv);
                if matches!(m, Mode::Dvi | Mode::Hdmi) {
                    self.chk.supply(t, Supply::DdcPullup, pull_mv);
                    let lane_channel = [(lane_map & 3) as u8, ((lane_map >> 2) & 3) as u8, ((lane_map >> 4) & 3) as u8, ((lane_map >> 6) & 3) as u8];
                    self.chk.pin_map(t, lane_channel, [(aux_map & 3) as u8, ((aux_map >> 2) & 3) as u8]);
                }
            }
        }
        self.mode_v = mode_v;
        // the TMDS stream of a source in DVI / HDMI mode: started (or refused), and the clock the link receiver measured on the wire judged against the adaptor's limit
        if u(self.i_tmds_en) & 1 != 0 {
            if !self.tmds_seen {
                // the source starts its TMDS output: the adaptor's TMDS_OEN bit 0 (TMDS_DISABLE) must be 0 by now
                self.chk.tmds_output(t, self.dev.id.beh.tmds_disabled());
            }
            self.tmds_seen = true;
        }
        if u(self.i_tmds_ref) & 1 != 0 {
            self.tmds_refused = true;
        }
        let khz = u(self.i_tmds_khz);
        if self.tmds_seen && khz != 0 && khz != self.tmds_khz && self.chk.tmds_judged < 3 {
            self.chk.tmds_clock(t, khz);
        }
        if khz != 0 {
            self.tmds_khz = khz;
        }
        if hpd != self.hpd {
            self.hpd = hpd;
            if self.sink_role {
                self.chk.sink_hpd(t, hpd);
            }
            if self.co_role {
                self.co.hpd(t, hpd);
            }
        }
        if self.co_role {
            self.connected_off(t, u(self.i_auxs_oe) & 1 != 0, u(self.i_auxs_o) & 1 != 0, done);
        }
        if pwr_v && !self.pwr_v {
            self.chk.pwr_user(t, self.pin13_h, self.pin14_h, pwr_en);
        }
        self.pwr_v = pwr_v;
        if done && self.done_at.is_none() {
            self.done_at = Some(t);
        }
        self.drive(io);
        self.report(t, io);
    }
}

impl DmPort {
    fn drive(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_ca_det, ca_det_mv(self.adaptor.is_some()));
        io.set_output(self.o_scl, u64::from(self.bus.scl));
        io.set_output(self.o_sda, u64::from(self.bus.sda));
        io.set_output(self.o_pin13, u64::from(self.pin13_h));
        io.set_output(self.o_pin14, u64::from(self.pin14_h));
        io.set_output(self.o_aux_i, u64::from(self.aux_level.unwrap_or(false)));
        io.set_output(self.o_aux_ie, u64::from(self.aux_level.is_some()));
    }

    /// The upstream device of the CONNECTED_OFF run, over the AUX_CH: after the IRQ_HPD it reads 02005h; when the request bit is set it writes 1 to the bit `clear_us` after the IRQ_HPD
    /// (never when 0) and reads the register back. Every transaction is judged by `ConnOff` and, as AUX syntax / timing, by the AUX checker.
    fn connected_off(&mut self, t: u64, auxs_oe: bool, auxs_o: bool, done: bool) {
        self.co.tick(t);
        if let Some(t0) = self.co.irq_at()
            && self.m.irq_t.is_none()
        {
            self.m.irq_t = Some(t0);
            self.m.queue.push_back((t + 1_000_000_000, Req::native_read(ESI0, 1)));
        }
        if let Some(b) = self.m.rx.sample(t, auxs_oe, auxs_o, Side::Sink) {
            self.on_reply(&b);
        }
        // the burst of the request on the line, the next request, a reply that never came
        if let Some(tx) = &self.m.tx
            && t >= tx.end
        {
            self.m.tx = None;
        }
        if let Some((_, _, dl)) = &self.m.waiting
            && t > *dl
            && self.m.tx.is_none()
        {
            self.m.waiting = None;
            self.m.lost += 1;
        }
        if self.m.tx.is_none() && self.m.waiting.is_none() && !self.m.rx.busy() && self.m.queue.front().is_some_and(|q| q.0 <= t) {
            let (_, req) = self.m.queue.pop_front().unwrap_or_default();
            let body = req.to_bytes();
            let tx = Tx::new(t, &body, 28, UI_PS);
            self.achk.burst(&Burst::new(Side::Source, t, &body, 28, UI_PS));
            self.m.waiting = Some((req, tx.end, tx.end + 5_000_000_000));
            self.m.tx = Some(tx);
        }
        self.aux_level = self.m.tx.as_ref().and_then(|x| x.at(t));
        if done && self.done_at.is_none() {
            self.co.finish(t);
        }
        self.chk.viol.append(&mut self.co.viol);
        for v in self.achk.viol.drain(..) {
            self.chk.viol.push((v.rule, v.msg));
        }
    }

    fn on_reply(&mut self, b: &Burst) {
        self.achk.burst(b);
        let d = aux::decode(b);
        let Some((req, rend, _)) = self.m.waiting.take() else { return };
        let rep = if d.sync_end && d.stop && d.bits.is_multiple_of(8) { Rep::parse(&d.body) } else { None };
        let Some(rep) = rep else {
            self.m.lost += 1;
            return;
        };
        self.aux_txns += 1;
        self.co.aux(rend, &req, &rep);
        if req.is_read() && rep.native == 0 {
            if rep.data.first().is_some_and(|v| v & ENTRY_REQUESTED != 0) && self.clear_us != 0 && !self.m.wrote {
                self.m.wrote = true;
                let at = self.m.irq_t.unwrap_or(b.end) + self.clear_us * 1_000_000;
                self.m.queue.push_back((at, Req::native_write(ESI0, &[ENTRY_REQUESTED])));
            }
        } else if req.is_write() {
            self.m.queue.push_back((b.end + 100_000_000, Req::native_read(ESI0, 1)));
        }
    }

    fn on_txn(&mut self, t: u64, tx: Txn) {
        if tx.addr == (ID_ADDR7 << 1) | 1 && tx.acked && tx.data.len() == 1 {
            // a one byte read at 81h: a register of the adaptor behind the ID (type, maximum TMDS clock)
            self.reg_reads += 1;
        } else if tx.addr == (ID_ADDR7 << 1) | 1 {
            // a read of the 16 byte ID at 81h
            self.chk.id_read(t, tx.acked, &tx.data);
            if tx.acked && tx.data == ID {
                self.id_ok += 1;
            }
        } else if tx.addr == 0xa1 && tx.acked && tx.data.len() == 4 && tx.data == self.edid[8..12] {
            self.edid_ok += 1;
        }
    }

    fn report(&mut self, t: u64, io: &mut Io<'_>) {
        while self.printed < self.chk.viol.len() {
            if !self.quiet && self.printed < PRINT_LIMIT {
                io.print(&format!("DP VIOLATION [{}] {}\n", self.name, self.chk.viol[self.printed].1));
            }
            self.printed += 1;
        }
        let Some(d) = self.done_at else { return };
        // the run ends 50 us after the device finished its sequence
        if self.reported || t < d + 50_000_000 {
            return;
        }
        self.reported = true;
        let nl = self.chk.viol.len();
        let mut ids: Vec<&str> = self.chk.viol.iter().map(|v| v.0.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        if nl == 0 && self.m.lost > 0 {
            io.print(&format!("DP E2E FAIL [{}]: {} AUX request(s) without a valid reply\n", self.name, self.m.lost));
        } else if nl > 0 {
            io.print(&format!("DP E2E FAIL [{}]: dual-mode violations {nl}\n", self.name));
        } else {
            io.print(&format!(
                "DP E2E PASS [{}] id_reads={} id_ok={} edid_ok={} modes={} mode_dp={} mode_dvi={} mode_hdmi={} co_entered={} co_timed_out={} aux_txns={} co_bit_reads={} co_clears={} reg_reads={} tmds_started={} tmds_refused={} tmds_khz={} tmds_judged={} link_violations=0\n",
                self.name,
                self.chk.id_reads,
                self.id_ok,
                self.edid_ok,
                self.chk.modes,
                u64::from(self.chk.mode == Mode::Dp),
                u64::from(self.chk.mode == Mode::Dvi),
                u64::from(self.chk.mode == Mode::Hdmi),
                self.co.entered,
                self.co.timed_out,
                self.aux_txns,
                self.co.bit_reads,
                self.co.clears,
                self.reg_reads,
                u64::from(self.tmds_seen),
                u64::from(self.tmds_refused),
                self.tmds_khz,
                self.chk.tmds_judged
            ));
        }
        io.print(&format!("DP RULES [{}] {}\n", self.name, ids.join(" ")));
        // with a TMDS stream running the link receiver (the HDMI sink, which checks the frames and the InfoFrames) ends the run
        if !self.tmds_seen {
            io.finish();
        }
    }
}
