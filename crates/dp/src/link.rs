// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! An in-memory DisplayPort link for tests and negative scenarios: a DPTX (link training source, main-link encoder), a DPRX (`sink`) and the rule checker watching the AUX_CH, HPD and
//! the main link. Time is in ps; the main-link symbol clock is scaled (`sym_ps`, 1 us by default: only ordering and counts matter, the AUX timing is real).

use crate::aux::{Burst, Rep, Req, Side, UI_PS};
use crate::c128::{Enc128, Mode128, Rx128};
use crate::chk::Checker;
use crate::lt::{Io, LtResult, SourceLt, SrcCfg};
use crate::ml::{Mode, SstCfg, SstEnc};
use crate::rx::LinkRx;
use crate::sink::{LaneObs, Sink, SinkCfg};

pub struct Link {
    pub now: u64,
    pub enc: SstEnc,
    pub chk: Checker,
    pub sink: Sink,
    pub sink_rx: LinkRx,
    ml_t: u64,
    pub sym_ps: u64,
    pub reply_delay: u64,
    last_end: u64,
    vs: [u8; 4],
    pe: [u8; 4],
    pub zeros: usize,
    pub ui: u64,
    /// Drop the STOP of the next request (a malformed request).
    pub bad_stop: bool,
    /// The sink does not answer the next request (the reply is dropped).
    pub drop_reply: bool,
    pub lanes: usize,
    /// 128b/132b link: the encoder, the sink's receiver.
    pub use128: bool,
    pub enc128: Enc128,
    pub sink_rx128: Rx128,
    /// LT-tunable PHY repeaters between the DPTX and the DPRX (`lttpr.rs`): the chain answers its own DPCD field and snoops the link configuration.
    pub lttpr: Option<crate::lttpr::Lttpr>,
    /// The main-link transmitter is off (power-saving state, DP2 5.1.5): `run_to` advances time without symbols.
    pub ml_off: bool,
}

impl Link {
    pub fn new(scfg: SinkCfg, sst: SstCfg) -> Link {
        let lanes = sst.lanes;
        Link {
            now: 0,
            enc: SstEnc::new(sst),
            chk: Checker::new(lanes),
            sink: Sink::new(scfg),
            sink_rx: LinkRx::new(lanes),
            ml_t: 0,
            sym_ps: 1_000_000,
            reply_delay: 60_000_000,
            last_end: 0,
            vs: [0; 4],
            pe: [0; 4],
            zeros: 28,
            ui: UI_PS,
            bad_stop: false,
            drop_reply: false,
            lanes,
            use128: false,
            enc128: Enc128::new(lanes),
            sink_rx128: Rx128::new(lanes),
            lttpr: None,
            ml_off: false,
        }
    }

    /// A 128b/132b link of `lanes` lanes.
    pub fn new128(scfg: SinkCfg, lanes: usize) -> Link {
        let mut l = Link::new(scfg, SstCfg { lanes, ..Default::default() });
        l.use128 = true;
        l.sym_ps = 100_000;
        l
    }

    /// Run the main link up to time `t`.
    pub fn run_to(&mut self, t: u64) {
        while self.ml_t < t {
            if self.ml_off {
                self.ml_t = t;
                break;
            }
            if self.use128 {
                let c = self.enc128.next();
                self.chk.ml128(self.ml_t, c);
                self.sink_rx128.push(c);
            } else {
                // the source frames the stream as the link configuration it wrote says (ENHANCED_FRAME_EN, DP 1.1 2.2.1)
                self.enc.set_enhanced(self.chk.rx.enhanced);
                let c = self.enc.next();
                self.chk.ml(self.ml_t, c);
                // the sink's receiver knows the framing mode and the end of the training pattern from the DPCD (00101h bit 7, 00102h)
                self.sink_rx.enhanced = self.sink.reg(0x101) & 0x80 != 0 || self.sink.reg(0x101) == 0 && self.chk.rx.enhanced;
                self.sink_rx.train_over = self.sink.reg(0x102) & 0xf == 0;
                self.sink_rx.push(c);
            }
            self.ml_t += self.sym_ps;
        }
        if self.now < t {
            self.now = t;
        }
    }

    fn sink_obs(&mut self) {
        // the sink knows the framing mode and the end of the training pattern from its own DPCD (00101h bit 7, 00102h)
        for l in 0..4 {
            let pat = if self.use128 { self.sink_rx128.pat } else { self.sink_rx.pattern(l) };
            self.sink.obs.lanes[l] = LaneObs { pat, vs: self.vs[l], pe: self.pe[l] };
        }
        self.sink.obs.aligned = if self.use128 { self.sink_rx128.aligned } else { self.sink_rx.aligned && self.sink_rx.align_ok };
    }

    /// HPD: low at time 0, high at `t` (a plug).
    pub fn plug(&mut self, t: u64) {
        self.chk.hpd(0, false);
        self.run_to(t);
        self.chk.hpd(t, true);
    }

    /// An IRQ_HPD pulse of `w` ps starting at `t`.
    pub fn irq(&mut self, t: u64, w: u64) {
        self.run_to(t);
        self.chk.hpd(t, false);
        self.chk.hpd(t + w, true);
        self.run_to(t + w);
    }

    /// One AUX transaction: the request burst, the sink's reply burst. `body_override` replaces the request bytes (malformed syntax tests).
    pub fn aux(&mut self, req: &Req) -> Option<Rep> {
        self.run_to(self.now);
        let start = self.now.max(self.last_end + 10_000_000);
        let bytes = req.to_bytes();
        let mut b = Burst::new(Side::Source, start, &bytes, self.zeros, self.ui);
        if self.bad_stop {
            self.bad_stop = false;
            // cut the STOP: the burst ends after the last body bit
            let n = b.runs.len();
            b.runs.truncate(n - 2);
            b.end = start + b.runs.iter().map(|r| r.1).sum::<u64>();
        }
        let malformed = b.runs.len() < 3 || decode_malformed(&b);
        self.chk.burst(&b);
        self.now = b.end;
        self.last_end = b.end;
        self.run_to(self.now);
        self.sink_obs();
        self.sink.now = self.now;
        let rep = match self.lttpr.as_mut() {
            Some(t) => t.aux(req, malformed, &mut self.sink)?,
            None => self.sink.aux(req, malformed)?,
        };
        if self.drop_reply {
            self.drop_reply = false;
            return None;
        }
        let rs = self.now + self.reply_delay;
        let rb = Burst::new(Side::Sink, rs, &rep.to_bytes(), self.zeros, self.ui);
        self.chk.burst(&rb);
        self.now = rb.end;
        self.last_end = rb.end;
        self.run_to(self.now);
        Some(rep)
    }

    /// Run an FEC-protected stretch of the 8b/10b main link (per-lane 10-bit code groups, `fec::build_stream`): every cycle goes to the FEC rule checker, the main-link
    /// encoder is not clocked meanwhile. The sink is told when its FEC_DECODE_EN / FEC_DECODE_DIS sequence (the first K28.1 of it) is complete.
    pub fn fec_stream(&mut self, s: &[Vec<u16>], en_len: Option<usize>, dis_at: Option<usize>) {
        let n = s[0].len();
        let mut t = self.ml_t.max(self.now);
        for i in 0..n {
            let col: Vec<u16> = s.iter().map(|l| l[i]).collect();
            self.chk.fec_cycle(t, &col);
            t += self.sym_ps;
            if en_len == Some(i + 1) {
                self.sink.fec_enable(t);
            }
            if dis_at.is_some_and(|d| i + 1 == d) {
                self.sink.fec_disable();
            }
        }
        self.ml_t = t;
        self.now = t;
    }

    /// Link training with the given source configuration.
    pub fn train(&mut self, cfg: SrcCfg) -> LtResult {
        let lt = SourceLt::new(cfg);
        if self.use128 { lt.run128(self) } else { lt.run(self) }
    }

    pub fn finish(&mut self) {
        self.chk.end(self.now);
    }
}

fn decode_malformed(b: &Burst) -> bool {
    let d = crate::aux::decode(b);
    !(d.sync_end && d.stop && d.bits.is_multiple_of(8))
}

impl Io for Link {
    fn xfer(&mut self, req: &Req) -> Option<Rep> {
        self.aux(req)
    }

    fn wait_us(&mut self, us: u64) {
        let t = self.now + us * 1_000_000;
        self.run_to(t);
    }

    fn pattern(&mut self, p: Option<u8>) {
        // a pattern is driven: the transmitter is on
        self.ml_off = false;
        if self.use128 {
            if p.is_none() && self.enc128.mode() == Mode128::Tps1 {
                // a failed clock recovery leaves 128b/132b_TPS1 on the link until the next attempt
                return;
            }
            self.enc128.set_mode(match p {
                Some(1) => Mode128::Tps1,
                Some(_) => Mode128::Tps2,
                None => Mode128::Idle,
            });
            return;
        }
        self.enc.set_mode(match p {
            Some(p) => Mode::Tps(p),
            None => Mode::Idle,
        });
    }

    fn drive(&mut self, vs: [u8; 4], pe: [u8; 4]) {
        self.vs = vs;
        self.pe = pe;
    }

    fn config(&mut self, _bw: u8, _lanes: usize) {}
}
