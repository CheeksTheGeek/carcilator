// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `Hdmi2ExtMon`: the ALLM / EMP / VRR / FVA monitor of the end-to-end testbenches. CLOCKED on `clk` (the pixel clock of the reference source): it assembles the byte-serial
//! packets of `ext_src.sv` (`pkt_vld`, `pkt_sop`, `pkt_byte`), measures the transmitted frame timing from `vact`, `vs` and `line_tick`, and drives `hdmi::ext::checker::ExtChecker`
//! (HF-VSIF, EMP transport, Video Timing data set, VRR / FVA rules) and the sink's low-latency state (`ll`) against the HF-VSIF it saw.
//!
//! Parameters: `REV` (21), the sink's HF-VSDB `ALLM FVA VRRMIN VRRMAX CNMVRR CINEMA MDELTA FAPA`, the base video timing `H VA VF VS VB PCLK_HZ`, `VIC`, `BPS` (available unencoded
//! bit rate for FVA_FactorMAX, 0: not judged), `TARGET_PS` (M_CONST target frame period, 0: not judged), `VENDOR_OUI` (the vendor set OUI the sink supports),
//! `FRAMES` (minimum frames the run must have seen), `TIME_UNIT_FS`.
//! Ports: `clk`, `vact`, `vs`, `line_tick`, `l2a[15:0]`, `pkt_vld`, `pkt_sop`, `pkt_byte[7:0]`, `ll`, `done` in; `viol[31:0]` out. The run ends on the rising edge of `done`.

use crate::common::{Reporter, TimeBase, bit, finish, idx_in, idx_out, param};
use carcilator_rt::foreign::{Foreign, Init, Io};
use hdmi::ext::checker::ExtChecker;
use hdmi::ext::emp::Pos;
use hdmi::ext::vrr::{Base, Frame, check_edid};
use hdmi::hf_vsdb::HfVsdb;
use hdmi::packet::Packet;
use hdmi::rev::Rev;

/// A parameter that a plusarg of the same name overrides (one build serves every configuration).
fn arg(init: &Init<'_>, name: &str, def: i64) -> i64 {
    init.plusarg(&format!("{name}=")).and_then(|v| v.parse().ok()).unwrap_or_else(|| param(init, name, def))
}

pub struct Hdmi2ExtMon {
    chk: ExtChecker,
    rep: Reporter,
    tb: TimeBase,
    base: Base,
    frames_min: u64,
    // pins
    i_clk: usize,
    i_vact: usize,
    i_vs: usize,
    i_tick: usize,
    i_l2a: usize,
    i_vld: usize,
    i_sop: usize,
    i_byte: usize,
    i_ll: usize,
    i_done: usize,
    o_viol: usize,
    // state
    buf: Vec<u8>,
    pos: Pos,
    prev_vact: bool,
    prev_done: bool,
    in_blank: bool,
    seen_sync: bool,
    counts: [i64; 3],
    frame_t0: Option<u64>,
    frames: u64,
    vtems: u64,
    allm_changes: u64,
    last_allm: Option<bool>,
    ll_changes: u64,
    last_ll: bool,
    done: bool,
    /// FNV-1a hash of every packet byte and of every frame's front porch: two seeds give two hashes.
    hash: u64,
    edid_checked: bool,
    caps: HfVsdb,
    rev: Rev,
}

impl Foreign for Hdmi2ExtMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let rev = if param(init, "REV", 21) >= 21 { Rev::V21 } else if param(init, "REV", 21) >= 20 { Rev::V20 } else { Rev::V14 };
        let caps = HfVsdb {
            allm: arg(init, "ALLM", 1) != 0,
            fva: arg(init, "FVA", 1) != 0,
            vrrmin: arg(init, "VRRMIN", 40) as u8,
            vrrmax: arg(init, "VRRMAX", 0) as u16,
            cnmvrr: arg(init, "CNMVRR", 0) != 0,
            cinema_vrr: arg(init, "CINEMA", 0) != 0,
            mdelta: arg(init, "MDELTA", 0) != 0,
            fapa_start_location: arg(init, "FAPA", 0) != 0,
            ..HfVsdb::scdc()
        };
        let base = Base {
            htotal: param(init, "H", 32) as u32,
            vactive: param(init, "VA", 8) as u32,
            vfront: param(init, "VF", 6) as u32,
            vsync: param(init, "VS", 2) as u32,
            vback: param(init, "VB", 4) as u32,
            pclk_hz: param(init, "PCLK_HZ", 1_000_000) as u64,
            rb: false,
        };
        let mut chk = ExtChecker::new(rev, &caps, base);
        chk.vic = arg(init, "VIC", 16) as u8;
        let oui = param(init, "VENDOR_OUI", 0x010203) as u32;
        chk.emp.vendor_ouis = vec![[(oui >> 16) as u8, (oui >> 8) as u8, oui as u8]];
        // a CTA-861-G (Organization_ID 2) data set the sink supports
        chk.emp.supported = vec![(2, 0x0105)];
        let bps = arg(init, "BPS", 0);
        if bps > 0 {
            chk.vrr.bps_available = Some(bps as u128);
        }
        let tp = arg(init, "TARGET_PS", 0);
        if tp > 0 {
            chk.vrr.target_ps = Some(tp as u64);
        }
        Hdmi2ExtMon {
            chk,
            rep: Reporter::new(init),
            tb: TimeBase::new(init),
            base,
            frames_min: (arg(init, "FRAMES", 40) - 2).max(1) as u64,
            i_clk: idx_in(init, "clk"),
            i_vact: idx_in(init, "vact"),
            i_vs: idx_in(init, "vs"),
            i_tick: idx_in(init, "line_tick"),
            i_l2a: idx_in(init, "l2a"),
            i_vld: idx_in(init, "pkt_vld"),
            i_sop: idx_in(init, "pkt_sop"),
            i_byte: idx_in(init, "pkt_byte"),
            i_ll: idx_in(init, "ll"),
            i_done: idx_in(init, "done"),
            o_viol: idx_out(init, "viol"),
            buf: Vec::new(),
            pos: Pos { in_active: false, lines_to_next_active: 0 },
            prev_vact: false,
            prev_done: false,
            in_blank: false,
            seen_sync: false,
            counts: [0; 3],
            frame_t0: None,
            frames: 0,
            vtems: 0,
            allm_changes: 0,
            last_allm: None,
            ll_changes: 0,
            last_ll: false,
            done: false,
            hash: 0xcbf2_9ce4_8422_2325,
            edid_checked: false,
            caps,
            rev,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let _ = self.i_clk;
        let t = self.tb.ps(io);
        if !self.edid_checked {
            self.edid_checked = true;
            for v in check_edid(&self.caps, self.rev) {
                self.rep.violation(io, "EXT", v.rule.id(), &format!("{v}"));
            }
        }
        if self.done {
            return;
        }
        let vact = bit(io, self.i_vact, false);
        let vs = bit(io, self.i_vs, false);
        let tick = bit(io, self.i_tick, false);
        let ll = bit(io, self.i_ll, false);
        if ll != self.last_ll {
            self.ll_changes += 1;
            self.last_ll = ll;
        }
        self.chk.allm.sink_state(t, ll);
        if tick {
            if vact {
                if self.in_blank {
                    // the first active line: the previous MTW and frame are complete
                    let (f, s, b) = (self.counts[0], self.counts[1], self.counts[2]);
                    if let Some(t0) = self.frame_t0 {
                        let fr = Frame { vfront: f, vsync: s as u32, vback: b as u32, period_ps: t - t0 };
                        let fo = if self.base.vsync > 0 && (s as u32).is_multiple_of(self.base.vsync) { (s as u32 / self.base.vsync).max(1) } else { 1 };
                        self.hash = (self.hash ^ f as u64).wrapping_mul(0x100_0000_01b3);
                        self.chk.end_mtw(t, &fr);
                        self.chk.emp.set_fapa(self.base.vblank(), fo);
                        self.frames += 1;
                    }
                    self.frame_t0 = Some(t);
                    self.counts = [0; 3];
                    self.seen_sync = false;
                    self.in_blank = false;
                } else if self.frame_t0.is_none() {
                    self.frame_t0 = Some(t);
                }
            } else {
                self.in_blank = true;
                if vs {
                    self.counts[1] += 1;
                    self.seen_sync = true;
                } else if self.seen_sync {
                    self.counts[2] += 1;
                } else {
                    self.counts[0] += 1;
                }
            }
        }
        self.prev_vact = vact;
        // packets
        if bit(io, self.i_vld, false) {
            if bit(io, self.i_sop, false) {
                self.buf.clear();
                self.pos = Pos { in_active: vact, lines_to_next_active: io.input_u64(self.i_l2a) as u32 };
            }
            let by = io.input_u64(self.i_byte) as u8;
            self.hash = (self.hash ^ u64::from(by)).wrapping_mul(0x100_0000_01b3);
            self.buf.push(by);
            if self.buf.len() == 31 {
                let p = Packet::from_body([self.buf[0], self.buf[1], self.buf[2]], &self.buf[3..]);
                if p.hb[0] == hdmi::packet::ty::IF_VENDOR {
                    // the HF-VSIF carries ALLM_Mode (PB5 bit 1)
                    let a = p.body()[5] & 2 != 0;
                    if self.last_allm != Some(a) {
                        self.allm_changes += 1;
                        self.last_allm = Some(a);
                    }
                }
                if p.hb[0] == hdmi::ext::emp::EMP_TYPE && p.body()[4] == 0x01 && p.body()[3] == 0x00 && p.body()[2] == 1 && p.hb[1] & 0x80 != 0 {
                    self.vtems += 1;
                }
                self.chk.packet(t, self.pos, &p);
                self.buf.clear();
            }
        }
        for (id, tv, msg) in self.chk.drain() {
            self.rep.violation(io, "EXT", id, &format!("{id} t={tv} ps: {msg}"));
        }
        let end = bit(io, self.i_done, false);
        if end && !self.prev_done {
            self.done = true;
            let counters = format!("frames={} emps={} vsifs={} vtems={} allm_changes={} ll_changes={} hash={:016x}", self.frames, self.chk.emps, self.chk.vsifs, self.vtems, self.allm_changes, self.ll_changes, self.hash);
            let mut why = Vec::new();
            if self.frames < self.frames_min {
                why.push(format!("only {} frames measured (need {})", self.frames, self.frames_min));
            }
            let name = self.rep.name.clone();
            let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
            finish(io, "HDMI", &name, res);
        }
        self.prev_done = end;
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
    }
}
