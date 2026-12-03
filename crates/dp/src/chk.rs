// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DisplayPort rule checker: it watches the AUX_CH (bursts), HPD and the main link (raw symbol cycles per lane) and reports every violation with its rule (`Rule`).
//! It does not know the DUT: a rule is checked on what is on the wires. Events are delivered in time order, times in ps.

use crate::aux::{self, Burst, Rep, Req, Side};
use crate::mutation::{limu, off};
use crate::c128::{Rx128, W};
use crate::rx::LinkRx;
use crate::rules::Rule;
use crate::sink::Pat;
use crate::sym::Sym;
use periph::rules::Violation;
use std::collections::BTreeSet;

const US: u64 = 1_000_000;
const MS: u64 = 1_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Cr,
    Eq,
}

pub struct Checker {
    pub viol: Vec<Violation<Rule>>,
    pub rx: LinkRx,
    pub rx128: Rx128,
    /// The link layer receiver of the 128b/132b main link (frames of video, LLCP, link symbol cycles).
    pub link128: crate::link128::Link128Rx,
    /// Set by the harness that sends 128b/132b video: the stream's allocation and the expected VFREQ / AFREQ; every complete Link Layer frame is then judged by `v128::check_frame` and kept in `v128_frames`.
    pub v128: Option<crate::v128::Cfg>,
    pub v128_frames: Vec<Vec<crate::v128::C>>,
    pub mst: crate::mst::MstChk,
    pub fec: crate::fecchk::FecChk,
    /// The RS(198,194) FEC receiver of a 128b/132b link (`enable_fec128`): the serial lane bits after link training.
    pub fec128: Option<crate::fec128::Rx>,
    pub lttpr: crate::lttprchk::LttprChk,
    /// Power states and the wake from SLEEP (rules DP-W1 .. DP-W5, DP-R11).
    pub pwr: crate::pwr::PwrChk,
    /// Panel Replay (rules DP-P1 .. DP-P8).
    pub pr: crate::pr::PrChk,
    /// MST sideband message transactions (rules DP-B1 .. DP-B12).
    pub sb: crate::sbchk::SbChk,
    /// Audio_Stream payloads and InfoFrame bodies (rules DP-Q6 .. DP-Q11).
    pub audio: crate::audio::AudioChk,
    /// MST over 128b/132b (rules DP-T16 .. DP-T19, and the video of its streams).
    pub mst128: crate::mst128::Mst128,
    /// The DisplayPort revision the DUT is checked against (default: the latest, which leaves every trace as it was) and the features that revision lacks that were used.
    pub spec_rev: crate::rev::Rev,
    used_feats: std::collections::BTreeSet<&'static str>,
    /// A request to a PHY_REPEATERx register is being judged by the link training rules in the place of the DPRX's (Non-transparent mode): the per-hop reading of `hop_txn`.
    in_hop: bool,
    /// The source transports an audio stream: every frame has to carry an Audio_TimeStamp and an audio INFOFRAME SDP of the same packet ID in the vertical blanking (DP-Q3).
    pub sdp_audio: bool,
    /// Frames whose SDP schedule was judged, and the last one's first active line and the lines of its SDPs.
    pub sched_frames: u64,
    pub sched_last: Option<(u32, Vec<u32>)>,
    pub dsc: crate::dsc::DscChk,
    pub lanes: usize,
    /// The DUT is a DPRX tested with a reference source that injects illegal requests (CTS-LL 5.2.1.9): the DPTX line / syntax rules are not reported on the source's bursts.
    pub dut_is_sink: bool,
    t: u64,
    // AUX
    last: Option<(Side, u64, u64)>,
    pending: Option<(Req, u64, u64)>,
    expect_no_reply: bool,
    unanswered: Option<(u64, bool)>,
    after_hpd: bool,
    defers: u32,
    i2c_status_ok: Option<u8>,
    // HPD
    hpd_high: bool,
    fall: u64,
    last_irq_rise: Option<u64>,
    /// Link maintenance (CTS-LL 4.3.2): the rising edge of the last IRQ_HPD still waiting for its status read, the time of a status read that showed a lost lock (a re-training is due), and the end of the
    /// 10 ms in which a link whose locks are all set must not be re-trained.
    irq_wait: Option<u64>,
    /// HPD edges seen on the DFP side of the LTTPR chain (time, level) that did not reach the DPTX yet (DP-R12).
    hpd_dfp: std::collections::VecDeque<(u64, bool)>,
    retrain_due: Option<u64>,
    quiet_until: u64,
    need_caps: bool,
    need_status: bool,
    // DPCD view
    caps: [u8; 256],
    caps_known: bool,
    bw: u8,
    nlanes: usize,
    enh: bool,
    coding: u8,
    tps: u8,
    scr_dis: bool,
    lane_set: [u8; 4],
    lane_mask: u8,
    // training
    phase: Phase,
    t_write: u64,
    cr_reads: u32,
    same_cnt: u32,
    last_adj: Option<[u8; 2]>,
    eq_reads: u32,
    cr_must_exit: bool,
    eq_must_exit: bool,
    pending_adj: Option<[(u8, u8); 4]>,
    check_start: bool,
    train_ok: bool,
    failed: Option<(Phase, u8, usize, u8)>,
    pat_checked: bool,
    pub txns: u64,
    pub trainings_ok: u64,
    post_cnt: u64,
    post_rep: bool,
    cleared_ok: bool,
    ever_tps: u32,
}

fn rate_idx(b: u8) -> i32 {
    match b {
        0x06 => 0,
        0x0a => 1,
        0x14 => 2,
        0x1e => 3,
        _ => -1,
    }
}

impl Checker {
    pub fn new(lanes: usize) -> Checker {
        let mut rx128 = Rx128::new(lanes);
        rx128.collect = true;
        Checker {
            viol: vec![],
            rx: LinkRx::new(lanes),
            rx128,
            link128: crate::link128::Link128Rx::new(lanes),
            v128: None,
            v128_frames: vec![],
            mst: crate::mst::MstChk::new(),
            fec: crate::fecchk::FecChk::new(lanes),
            fec128: None,
            lttpr: crate::lttprchk::LttprChk::new(),
            pwr: crate::pwr::PwrChk::new(),
            pr: crate::pr::PrChk::new(),
            sb: crate::sbchk::SbChk::new(),
            audio: crate::audio::AudioChk::new(),
            mst128: crate::mst128::Mst128::new(),
            spec_rev: crate::rev::Rev::V20,
            used_feats: Default::default(),
            in_hop: false,
            sdp_audio: false,
            sched_frames: 0,
            sched_last: None,
            dsc: Default::default(),
            lanes,
            dut_is_sink: false,
            t: 0,
            last: None,
            pending: None,
            expect_no_reply: false,
            unanswered: None,
            after_hpd: false,
            defers: 0,
            i2c_status_ok: None,
            hpd_high: false,
            fall: 0,
            last_irq_rise: None,
            irq_wait: None,
            hpd_dfp: Default::default(),
            retrain_due: None,
            quiet_until: 0,
            need_caps: true,
            need_status: false,
            caps: [0; 256],
            caps_known: false,
            bw: 0,
            nlanes: 0,
            enh: false,
            coding: 1,
            tps: 0,
            scr_dis: false,
            lane_set: [0; 4],
            lane_mask: 0,
            phase: Phase::Idle,
            t_write: 0,
            cr_reads: 0,
            same_cnt: 0,
            last_adj: None,
            eq_reads: 0,
            cr_must_exit: false,
            eq_must_exit: false,
            pending_adj: None,
            check_start: false,
            train_ok: false,
            failed: None,
            pat_checked: false,
            txns: 0,
            trainings_ok: 0,
            post_cnt: 0,
            post_rep: false,
            cleared_ok: false,
            ever_tps: 0,
        }
    }

    pub fn rules(&self) -> BTreeSet<Rule> {
        self.viol.iter().map(|v| v.rule).collect()
    }

    /// Check against an older DisplayPort revision (the rules of features it does not have are not applied; the features used are reported as DP-Y1).
    pub fn set_spec_rev(&mut self, r: crate::rev::Rev) {
        self.spec_rev = r;
        // GET_MESSAGE_TRANSACTION_VERSION: 01h is the version of DP v1.2a, 02h from DP v1.3
        self.sb.min_version = if r >= crate::rev::Rev::V14 { 2 } else { 1 };
    }

    /// The DUT used a feature that first appears in the specification text of `key`'s revision: DP-Y1 when that is newer than `spec_rev` (once per feature).
    fn uses(&mut self, key: &'static str, what: &str) {
        if let Some(since) = crate::rev::feature_since(key)
            && since > self.spec_rev
            && self.used_feats.insert(key)
        {
            self.v(Rule::FeatureNotInRevision, format!("{what}: a feature of DP {} used under DP {}", since.name(), self.spec_rev.name()));
        }
    }

    fn feature_writes(&mut self, addr: u32, data: &[u8]) {
        for (i, &b) in data.iter().enumerate() {
            match addr + i as u32 {
                0x100 if b == 0x14 => self.uses("rate_hbr2", "LINK_BW_SET 14h (HBR2)"),
                0x100 if b == 0x1e => self.uses("rate_hbr3", "LINK_BW_SET 1Eh (HBR3)"),
                0x102 if b & 15 == 3 => self.uses("lt_tps3", "TPS3 selected"),
                0x102 if b & 15 == 7 => self.uses("lt_tps4", "TPS4 selected"),
                0x108 if b == 2 => self.uses("g128", "MAIN_LINK_CHANNEL_CODING_SET 02h (128b/132b)"),
                0x111 if b & 1 != 0 => self.uses("mst", "MSTM_CTRL MST_EN"),
                0x119 if b & 1 != 0 => self.uses("ext_wake", "the extended wake timeout granted (00119h)"),
                0x120 if b & 1 != 0 => self.uses("fec", "FEC_READY"),
                0x160 if b & 1 != 0 => self.uses("dsc", "DSC_ENABLE"),
                0x1b0 if b & 1 != 0 => self.uses("panel_replay", "Panel Replay enabled"),
                0xf0000..=0xf00ff => self.uses("lttpr", "a write to the LTTPR field F0000h"),
                _ => {}
            }
        }
    }

    fn v(&mut self, rule: Rule, msg: impl Into<String>) {
        if off(rule.id()) {
            return;
        }
        // the feature of the rule does not exist in the revision the DUT is checked against
        if rule != Rule::FeatureNotInRevision && crate::rev::since(rule) > self.spec_rev {
            return;
        }
        self.viol.push(Violation { rule, t: self.t, msg: msg.into() });
    }

    // ---- main link -----------------------------------------------------------------------------------------------------

    /// One raw main-link symbol cycle (lane `l` = `c[l]`) at time `t`.
    pub fn ml(&mut self, t: u64, c: [Sym; 4]) {
        self.t = t;
        self.retrain_deadline(t);
        self.rx.now_ps = t;
        self.rx.push(c);
        self.drain_rx();
        self.drain_bw();
        if self.pwr.awaiting_train {
            let (normal, trained) = (matches!(self.rx.pattern(0), Pat::Normal), self.trainings_ok > self.pwr.trainings_at_wake);
            self.pwr.link_cycle(normal, trained);
            self.drain_pwr();
        }
        if self.cleared_ok && self.tps == 0 {
            self.post_cnt += 1;
            if self.post_cnt > 4096 && !self.post_rep && matches!(self.rx.pattern(0), Pat::Tps2 | Pat::Tps3 | Pat::Tps4) {
                self.post_rep = true;
                self.v(Rule::EndOfTraining, "a training pattern is still on the link after TRAINING_PATTERN_SET was cleared");
            }
        }
    }

    /// One 128b/132b symbol cycle (a 32-bit symbol per lane).
    pub fn ml128(&mut self, t: u64, c: [W; 4]) {
        self.t = t;
        self.rx128.push(c);
        for (rule, m) in self.rx128.take_viol() {
            self.v(rule, m);
        }
        if self.pwr.awaiting_train {
            let (normal, trained) = (matches!(self.rx128.pat, Pat::Normal | Pat::N128), self.trainings_ok > self.pwr.trainings_at_wake);
            self.pwr.link_cycle(normal, trained);
            self.drain_pwr();
        }
        for so in self.rx128.take_out() {
            self.link128.push(&so);
        }
        for (rule, m) in std::mem::take(&mut self.link128.viol) {
            self.v(rule, m);
        }
        if self.mst128.used {
            for f in std::mem::take(&mut self.link128.frames) {
                self.mst128.frame(&f, 148_500_000, 48_000);
                self.v128_frames.push(f);
            }
            for (rule, m) in std::mem::take(&mut self.mst128.viol) {
                self.v(rule, m);
            }
        } else if let Some(cfg) = self.v128 {
            for f in std::mem::take(&mut self.link128.frames) {
                for (rule, m) in crate::v128::check_frame(&f, cfg.slots, cfg.pixel_rate_hz, cfg.audio_fs_hz) {
                    self.v(rule, m);
                }
                self.v128_frames.push(f);
            }
        }
    }

    /// The 128b/132b link carries the RS(198,194) FEC after link training (DP2 3.5.2.11): from now on `fec128_cycle` takes the serial bits.
    pub fn enable_fec128(&mut self) {
        self.fec128 = Some(crate::fec128::Rx::new(self.lanes));
    }

    /// 32 serial bits of every lane of the FEC stream (pre-coded). The block aligner, the parity (DP-F12) and structure (DP-F13) rules run on it, and the link symbols that come out
    /// of it go through `ml128` like the symbols of a link without the FEC.
    pub fn fec128_cycle(&mut self, t: u64, w: [u32; 4]) {
        self.t = t;
        let Some(rx) = self.fec128.as_mut() else { return };
        rx.push(w);
        let words: Vec<[W; 4]> = rx.words.drain(..).collect();
        let viol = std::mem::take(&mut rx.viol);
        for (rule, m) in viol {
            self.v(rule, m);
        }
        for c in words {
            self.ml128(t, c);
        }
    }

    /// One 8b/10b symbol clock cycle as 10-bit code groups (one per lane, lane skew removed) for the FEC rules (`fecchk`).
    pub fn fec_cycle(&mut self, t: u64, codes: &[u16]) {
        self.t = t;
        let before = self.fec.ll_n;
        self.fec.push(t, codes);
        if self.fec.ll_n == before {
            // an FEC code group (parity, FEC_PM, EN / DIS) is a link cycle that carries no Link Layer symbol
            self.rx.bw.other();
        }
        self.drain_fec();
        self.drain_bw();
    }

    /// Judge the complete 97.6 % windows of the stream (DP-F14) once the DPTX set FEC_READY.
    fn drain_bw(&mut self) {
        for (counted, total) in std::mem::take(&mut self.rx.bw.closed) {
            if self.fec.ready()
                && let Some(m) = crate::fecbw::judge(counted, total)
            {
                self.v(Rule::FecBandwidth, m);
            }
        }
    }

    /// The context the Panel Replay rules judge an event in.
    fn pr_ctx(&self) -> crate::pr::Ctx {
        let (hw, vh) = self.rx.msa.map_or((0, 0), |m| (m.hw, m.vh));
        crate::pr::Ctx { fec_on: self.fec.enables > self.fec.disables || self.fec128.is_some(), trainings: self.trainings_ok, hw, vh }
    }

    /// One stream event for the Panel Replay rules (the receiver's own, or injected by a harness).
    pub fn pr_event(&mut self, e: &crate::rx::PrEv) {
        let c = self.pr_ctx();
        self.pr.ev(e, c);
        self.drain_pr();
    }

    fn drain_pr(&mut self) {
        let vs = std::mem::take(&mut self.pr.viol);
        for (rule, m) in vs {
            self.v(rule, m);
        }
    }

    fn drain_pwr(&mut self) {
        let vs = std::mem::take(&mut self.pwr.viol);
        for (rule, m) in vs {
            self.v(rule, m);
        }
    }

    fn drain_fec(&mut self) {
        let vs = std::mem::take(&mut self.fec.viol);
        for (rule, m) in vs {
            self.v(rule, m);
        }
    }

    /// One MTP of an 8b/10b MST link.
    pub fn mtp(&mut self, t: u64, m: &[crate::mst::Slot; 64]) {
        self.t = t;
        self.mst.mtp(m);
        self.drain_mst();
    }

    /// A sideband message packet written to DOWN_REQ / UP_REP or read from DOWN_REP / UP_REQ.
    /// Violations of the MST video mapping (`mstvid::StreamRx`) found by the receiver of a stream.
    pub fn mst_video(&mut self, t: u64, v: Vec<(Rule, String)>) {
        self.t = t;
        for (rule, m) in v {
            self.v(rule, m);
        }
    }

    pub fn sideband(&mut self, t: u64, p: &[u8]) {
        self.t = t;
        self.mst.viol.extend(crate::mst::check(p));
        self.drain_mst();
    }

    /// A VC payload allocation of `slots` time slots for `pbn` on the current link.
    pub fn alloc(&mut self, t: u64, pbn: u32, slots: u32, rate_mbps: u32, lanes: u32) {
        self.t = t;
        if self.coding == 2 {
            self.mst128.rate = self.bw;
            self.mst128.lanes = lanes;
            self.mst128.alloc_pbn(pbn, slots);
            for (rule, m) in std::mem::take(&mut self.mst128.viol) {
                self.v(rule, m);
            }
        } else {
            self.mst.viol.extend(crate::mst::check_alloc(pbn, slots, rate_mbps, lanes));
        }
        self.drain_mst();
    }

    fn drain_mst(&mut self) {
        let vs = std::mem::take(&mut self.mst.viol);
        for (rule, m) in vs {
            self.v(rule, m);
        }
    }

    fn drain_rx(&mut self) {
        let vs = self.rx.take_viol();
        for (rule, m) in vs {
            self.v(rule, m);
        }
        for e in std::mem::take(&mut self.rx.pr_ev) {
            self.pr_event(&e);
        }
        // the SDP schedule of every complete frame (DP-Q3), with the line numbers of the live stream
        for (active_start, sdps) in std::mem::take(&mut self.rx.frame_sdps) {
            self.sched_frames += 1;
            self.sched_last = Some((active_start, sdps.iter().map(|x| x.0).collect()));
            if self.sdp_audio || self.dsc.enabled {
                for (rule, m) in crate::sdps::check_frame(active_start, &sdps, self.dsc.enabled, self.sdp_audio) {
                    self.v(rule, m);
                }
            }
        }
    }

    /// The Audio_TimeStamp SDP `p` of an audio stream of `fs_hz` on a link of symbol clock `ls_hz` (DP-Q2).
    pub fn sdp_audio_ts(&mut self, t: u64, p: &crate::sdp::Sdp, fs_hz: u64, ls_hz: u64) {
        self.t = t;
        for (rule, m) in crate::sdps::check_audio_ts(p, fs_hz, ls_hz) {
            self.v(rule, m);
        }
    }

    // ---- HPD -----------------------------------------------------------------------------------------------------------

    /// An HPD edge on the DFP side of the LTTPR chain (the DPRX's HPD): it must reach the DPTX (`hpd`) within 200 us per repeater (DP-R12).
    pub fn hpd_dfp(&mut self, t: u64, level: bool) {
        self.hpd_dfp.push_back((t, level));
    }

    pub fn hpd(&mut self, t: u64, level: bool) {
        self.t = t;
        if let Some(&(t0, l0)) = self.hpd_dfp.front()
            && l0 == level
        {
            self.hpd_dfp.pop_front();
            if let Some(n) = self.lttpr.count() {
                let lim = n as u64 * limu("R_hpd_us", 200) * US;
                if t.saturating_sub(t0) > lim {
                    self.v(Rule::LttprHpdDelay, format!("HPD edge passed {} us after it arrived on the DFP of the {n} LTTPRs (at most {} us)", (t - t0) / US, lim / US));
                }
            }
        }
        if level == self.hpd_high {
            return;
        }
        if !level {
            self.fall = t;
            self.hpd_high = false;
            return;
        }
        let w = t - self.fall;
        self.hpd_high = true;
        if self.fall == 0 && self.last_irq_rise.is_none() && self.need_caps && w == t {
            // the first assertion after reset: a plug
            self.after_hpd = true;
            return;
        }
        if (limu("H_irq_min", MS / 2)..=limu("H_irq_max", MS)).contains(&w) {
            if let Some(p) = self.last_irq_rise
                && self.fall - p < limu("H_irq_space", 2 * MS)
            {
                self.v(Rule::IrqSpacing, format!("IRQ_HPD {} us after the previous one", (self.fall - p) / US));
            }
            self.last_irq_rise = Some(t);
            self.need_status = true;
            self.irq_wait = Some(t);
        } else if w > limu("H_disc", 2 * MS) {
            self.need_caps = true;
            self.after_hpd = true;
            self.lttpr.reset();
            self.pwr.reset();
            self.pr.reset();
            self.tps = 0;
            self.phase = Phase::Idle;
        } else {
            self.v(Rule::HpdPulse, format!("HPD low for {} us (IRQ_HPD 500..1000 us, disconnect > 2000 us)", w / US));
        }
    }

    // ---- AUX -----------------------------------------------------------------------------------------------------------

    fn retrain_deadline(&mut self, t: u64) {
        if let Some(d) = self.retrain_due
            && t > d + limu("H_retrain_ms", 100) * MS
        {
            self.retrain_due = None;
            self.v(Rule::LinkMaintenance, "the link was not re-trained within 100 ms of the status read that showed a lost lock");
        }
    }

    pub fn burst(&mut self, b: &Burst) {
        self.t = b.start;
        self.retrain_deadline(b.start);
        let d = aux::decode(b);
        // TRAINING_PATTERN_SET written to 00h: the source switches to the idle pattern as soon as the reply arrives, which is before the reply burst reaches this checker, so the receiver
        // learns that the training pattern is over (default framing, `LinkRx::train_over`) from the request
        if b.side == Side::Source
            && d.sync_end
            && d.stop
            && d.bits.is_multiple_of(8)
            && let Some(req) = Req::parse(&d.body)
            && req.is_native()
            && req.is_write()
            && req.addr == 0x102
            && let Some(&v) = req.data.first()
        {
            self.rx.train_over = v & 0xf == 0;
        }
        let quiet = self.dut_is_sink && b.side == Side::Source;
        if quiet {
            self.last = Some((b.side, b.start, b.end));
            self.pending = None;
            self.unanswered = None;
            self.expect_no_reply = !(d.sync_end && d.stop && d.bits.is_multiple_of(8)) || Req::parse(&d.body).is_none();
            if !self.expect_no_reply {
                self.pending = Req::parse(&d.body).map(|r| (r, b.start, b.end));
            }
            return;
        }
        if d.ui_bad {
            self.v(Rule::UiBounds, "a Manchester bit time outside 0.4..0.6 us");
        }
        if !(limu("A_zeros_min", 26) as usize..=limu("A_zeros_max", 32) as usize).contains(&d.zeros) {
            self.v(Rule::PreSync, format!("{} zeros before the sync end (26..32)", d.zeros));
        }
        let ok = d.sync_end && d.stop && d.bits.is_multiple_of(8);
        if !d.sync_end {
            self.v(Rule::SyncEnd, "no sync end pattern");
        } else if !d.stop {
            self.v(Rule::StopPattern, "no STOP condition");
        } else if !d.bits.is_multiple_of(8) {
            self.v(Rule::ByteAligned, format!("{} body bits", d.bits));
        }
        if let Some((_, _, e)) = self.last
            && b.start < e + limu("A_park", 10_000)
        {
            self.v(Rule::BusPark, format!("bus parked {} ps", b.start.saturating_sub(e)));
        }
        self.last = Some((b.side, b.start, b.end));
        match b.side {
            Side::Source => {
                if let Some((e, hot)) = self.unanswered.take() {
                    // the reduced 400 us timeout is allowed only when no LTTPR is present (DP2 2.11.2)
                    let lttpr = self.lttpr.count().is_some_and(|n| n > 0);
                    let lim = if (hot || lttpr) && self.spec_rev >= crate::rev::Rev::V14 { limu("A_spacing_hot", 3200 * US) } else { limu("A_spacing", 400 * US) };
                    if b.start - e < lim {
                        self.v(Rule::RequestSpacing, format!("request {} us after an unanswered one (>= {} us)", (b.start - e) / US, lim / US));
                    }
                }
                self.pending = None;
                self.expect_no_reply = false;
                match if ok { Req::parse(&d.body) } else { None } {
                    None => self.expect_no_reply = true,
                    Some(req) => {
                        self.check_req(&req);
                        self.pwr.request(&req, b.start);
                        self.drain_pwr();
                        self.pending = Some((req, b.start, b.end));
                        self.unanswered = Some((b.end, self.after_hpd));
                    }
                }
            }
            Side::Sink => {
                if self.expect_no_reply {
                    self.expect_no_reply = false;
                    self.v(Rule::MalformedRequest, "reply to a request without STOP / with bad syntax");
                    return;
                }
                let Some((req, rs, re)) = self.pending.take() else {
                    return;
                };
                // the DPRX replies within 300 us; every LTTPR on the way adds its AUX request and response delays, together at most 350 us (DP2 3.6.5.3)
                // (a request to the LTTPR field F0000h .. F02FFh is answered by an LTTPR, which may be the first sign of one: one delay is allowed there, defined here)
                let in_field = req.addr >= crate::lttpr::CAP && req.addr < crate::lttpr::END;
                let n_lttpr = if self.spec_rev >= crate::rev::Rev::V14 { self.lttpr.count().unwrap_or(0).max(usize::from(in_field)) as u64 } else { 0 };
                let lim = limu("A_reply", 300 * US) + n_lttpr * limu("A_lttpr", 350 * US);
                if b.start - re > lim {
                    self.v(Rule::ReplyLatency, format!("reply {} us after the request (limit {} us)", (b.start - re) / US, lim / US));
                }
                let rep = if ok { Rep::parse(&d.body) } else { None };
                let Some(rep) = rep else {
                    // an invalid reply: the DPTX retries after at least 400 us
                    self.unanswered = Some((re, self.after_hpd));
                    return;
                };
                self.unanswered = None;
                self.after_hpd = false;
                self.check_rep(&req, &rep);
                self.txns += 1;
                self.txn(&req, &rep, rs, b.end);
            }
        }
    }

    fn check_req(&mut self, req: &Req) {
        if !req.comm_defined() {
            self.v(Rule::RequestCommand, format!("request command {:04b}", req.comm));
        }
        match req.len {
            None => {
                if req.is_native() {
                    self.v(Rule::AddressOnly, "address-only native request");
                }
            }
            Some(l) => {
                if l > 15 {
                    self.v(Rule::RequestLength, format!("LEN byte {l}"));
                } else if req.is_write() && req.data.len() != req.count() {
                    self.v(Rule::RequestBody, format!("write of {} bytes with LEN {l}", req.data.len()));
                } else if !req.is_write() && !req.data.is_empty() {
                    self.v(Rule::RequestBody, "data bytes in a read / status request");
                }
            }
        }
        if req.is_status() {
            let a7 = req.addr as u8 & 0x7f;
            if self.i2c_status_ok != Some(a7) {
                self.v(Rule::StatusUpdate, "Write_Status_Update_Request without a deferred I2C write");
            }
        }
    }

    fn check_rep(&mut self, req: &Req, rep: &Rep) {
        let mut bad = vec![];
        if rep.low != 0 {
            bad.push("low nibble not zero");
        }
        if rep.native == 3 {
            bad.push("reserved native reply");
        }
        if rep.i2c == 3 {
            bad.push("reserved I2C reply");
        }
        if rep.native != 0 && rep.i2c != 0 {
            bad.push("I2C reply field set without native ACK");
        }
        if !bad.is_empty() {
            self.v(Rule::ReplyCommand, bad.join(", "));
            return;
        }
        let n = req.count();
        if req.is_native() && req.is_write() {
            let ok = match rep.native {
                0 => rep.data.is_empty(),
                1 => rep.data.len() == 1 && usize::from(rep.data[0]) < n,
                _ => rep.data.is_empty(),
            };
            if !ok {
                self.v(Rule::ReplyKind, format!("write reply {:?}", rep));
            }
            if rep.native == 0 && req.addr <= 0xff {
                self.v(Rule::ReadOnlyWrite, format!("write to read-only DPCD {:05x} acknowledged", req.addr));
            }
            if rep.native == 1 && req.addr <= 0xff && rep.data.first() != Some(&0) {
                self.v(Rule::UnsupportedAccess, "NACK of a read-only write with M != 0");
            }
            if rep.native == 2 {
                self.defers += 1;
                if self.tps != 0 && self.defers > limu("X_defers", 7) as u32 {
                    self.v(Rule::DeferLimit, format!("{} AUX_DEFERs in a row", self.defers));
                }
            } else {
                self.defers = 0;
            }
        } else if req.is_native() && req.is_read() {
            match rep.native {
                0 => {
                    if rep.data.is_empty() || rep.data.len() > n || rep.data.len() > 16 {
                        self.v(Rule::ReadReplyLength, format!("read ACK with {} bytes for {n} requested", rep.data.len()));
                    }
                }
                1 => self.v(Rule::UnsupportedAccess, "NACK of a native read (an unsupported address is ACKed with zero data)"),
                _ => {
                    if !rep.data.is_empty() {
                        self.v(Rule::ReadReplyLength, "data in a DEFER");
                    }
                    self.defers += 1;
                    if self.tps != 0 && self.defers > limu("X_defers", 7) as u32 {
                        self.v(Rule::DeferLimit, format!("{} AUX_DEFERs in a row", self.defers));
                    }
                }
            }
            if rep.native == 0 {
                self.defers = 0;
            }
        } else if !req.is_native() {
            let a7 = req.addr as u8 & 0x7f;
            let mut ok = true;
            if req.is_write() {
                ok = match (rep.native, rep.i2c) {
                    (0, 0) => rep.data.is_empty() || (rep.data.len() == 1 && usize::from(rep.data[0]) < n),
                    (0, 1) => rep.data.len() <= 1,
                    (0, 2) => rep.data.is_empty(),
                    _ => rep.data.is_empty(),
                };
                self.i2c_status_ok = if rep.native == 0 && (rep.i2c == 2 || (rep.i2c == 0 && !rep.data.is_empty())) { Some(a7) } else { None };
            } else if req.is_read() {
                ok = rep.data.len() <= n && (rep.i2c == 0 || rep.data.is_empty());
            }
            if !ok {
                self.v(Rule::I2cReply, format!("I2C reply {:?} to {} request", rep, if req.is_write() { "write" } else { "read" }));
            }
        }
    }

    // ---- DPCD / link training --------------------------------------------------------------------------------------------

    fn txn(&mut self, req: &Req, rep: &Rep, t_req: u64, t_end: u64) {
        self.dsc.txn(req, rep);
        let ds = std::mem::take(&mut self.dsc.viol);
        for (rule, m) in ds {
            self.v(rule, m);
        }
        self.lttpr.txn(req, rep, t_req, t_end, self.nlanes, self.coding);
        let vs = std::mem::take(&mut self.lttpr.viol);
        for (rule, m) in vs {
            self.v(rule, m);
        }
        if req.is_native() && rep.native == 0 {
            if req.is_write() {
                self.sb.write(t_req, req.addr, &req.data);
            } else if req.is_read() {
                self.sb.read(t_end, req.addr, &rep.data);
            }
            for (rule, m) in std::mem::take(&mut self.sb.viol) {
                self.v(rule, m);
            }
        }
        self.pwr.set_lttprs(self.lttpr.count().unwrap_or(0));
        let w0 = self.pwr.wakes;
        self.pwr.reply(req, rep);
        if self.pwr.wakes > w0 {
            self.pwr.trainings_at_wake = self.trainings_ok;
        }
        self.drain_pwr();
        if !req.is_native() || rep.native != 0 {
            return;
        }
        let n = req.count();
        if self.lttpr.nontransparent() && req.addr >= crate::lttpr::rep_reg(1, 0) && req.addr < crate::lttpr::END {
            self.hop_txn(req, rep, t_req, t_end);
            return;
        }
        if req.is_read() && rep.data.len() == n {
            self.fec.aux_read(req.addr, &rep.data, t_req);
            self.drain_fec();
            self.pr.aux_read(req.addr, &rep.data);
            if req.addr <= crate::pr::CAP && req.addr + n as u32 > crate::pr::CAP && rep.data[(crate::pr::CAP - req.addr) as usize] & 1 != 0 {
                self.rx.record_ev = true;
            }
            self.drain_pr();
            self.on_read(req.addr, &rep.data, t_req);
        } else if req.is_write() {
            self.fec.aux_write(req.addr, &req.data);
            self.pr.aux_write(req.addr, &req.data, self.tps != 0 || self.trainings_ok > 0 || self.ever_tps > 0, self.trainings_ok);
            self.drain_pr();
            self.on_write(req.addr, &req.data, t_req, t_end);
        }
    }

    /// Link training of an LTTPR link (DP2 3.6.6): in Non-transparent mode the PHY_REPEATERx fields stand in for the DPRX's registers of the link into repeater x
    /// (TRAINING_PATTERN_SET_PHY_REPEATERx F0010h.. for 00102h, TRAINING_LANEx_SET for 00103h.., the status at F0030h.. for 00202h.., ADJUST_REQUEST at F0033h for 00206h), so the
    /// training rules (pattern, lane settings, waits, loop limits, adjust requests, drive levels, main-link pattern) are applied to every hop. The read interval is the repeater's
    /// (rule DP-R8 judges it: `EqWait` is not applied to a hop).
    fn hop_txn(&mut self, req: &Req, rep: &Rep, t_req: u64, t_end: u64) {
        let rel = req.addr - crate::lttpr::rep_reg(1, 0);
        let off = rel % 0x50;
        let n = req.count();
        self.in_hop = true;
        if req.is_write() && off + n as u32 <= 5 && req.data.len() == n {
            self.on_write(0x102 + off, &req.data, t_req, t_end);
        } else if req.is_read() && rep.data.len() == n && (0x20..=0x24).contains(&off) {
            // the status bytes F0030h .. F0032h read like 00202h .. 00204h, the adjust requests F0033h / F0034h like 00206h / 00207h (00205h, SINK_STATUS, has no repeater counterpart)
            let mut v = vec![];
            for (i, &b) in rep.data.iter().enumerate() {
                if off + i as u32 == 0x23 {
                    v.push(0);
                }
                v.push(b);
            }
            if off < 0x23 {
                self.on_read(0x202 + (off - 0x20), &v, t_req);
            } else {
                self.on_read(0x206 + (off - 0x23), &rep.data, t_req);
            }
        }
        self.in_hop = false;
    }

    fn on_read(&mut self, addr: u32, data: &[u8], t_req: u64) {
        if (0x2200..0x2300).contains(&addr) {
            self.uses("dpcd_ext_caps", "a read of the extended receiver capability field (02200h)");
        }
        if (crate::lttpr::CAP..crate::lttpr::END).contains(&addr) {
            self.uses("lttpr", "a read of the LTTPR capability field (F0000h)");
        }
        let mut st = [None::<u8>; 8]; // 0x200..0x207
        let mut esi = [None::<u8>; 4]; // 0x200c..0x200f
        for (i, &b) in data.iter().enumerate() {
            let a = addr + i as u32;
            if a <= 0xff {
                self.caps[a as usize] = b;
            }
            if (0x200..0x208).contains(&a) {
                st[(a - 0x200) as usize] = Some(b);
            }
            if (0x200c..0x2010).contains(&a) {
                esi[(a - 0x200c) as usize] = Some(b);
            }
        }
        if addr == 0 || addr == 0x2200 {
            self.need_caps = false;
            self.caps_known = true;
            self.check_caps();
        }
        if addr == 0x200 || addr == 0x2002 {
            self.need_status = false;
        }
        let ls = [st[2].or(esi[0]), st[3].or(esi[1]), st[4].or(esi[2])];
        if (addr == 0x200 || addr == 0x2002) && let Some(t_irq) = self.irq_wait.take() {
            self.irq_status(t_irq, t_req, ls);
        }
        let adj = [st[6], st[7]];
        if ls[0].is_some() || adj[0].is_some() {
            self.status_read(ls, adj, t_req);
        }
    }

    /// The first status read after an IRQ_HPD (CTS-LL 4.3.2): within 100 ms of the HPD rising edge (DP-H5); a lost lock on a trained link starts the re-training deadline, set locks
    /// start the 10 ms in which no re-training may follow (DP-H6).
    fn irq_status(&mut self, t_irq: u64, t_req: u64, ls: [Option<u8>; 3]) {
        if t_req.saturating_sub(t_irq) > limu("H_status_ms", 100) * MS {
            self.v(Rule::StatusReadTime, format!("status read {} ms after the IRQ_HPD (100 ms)", (t_req - t_irq) / MS));
        }
        if self.trainings_ok == 0 || self.tps != 0 {
            return;
        }
        let n = self.nlanes.clamp(1, 4);
        let lane = |l: usize| ls[l / 2].map(|b| (b >> (4 * (l % 2))) & 7);
        let lost = (0..n).any(|l| lane(l).is_some_and(|b| b != 7)) || ls[2].is_some_and(|a| a & 1 == 0);
        if lost {
            self.retrain_due = Some(t_req);
        } else {
            self.quiet_until = t_req + limu("H_quiet_ms", 10) * MS;
        }
    }

    fn check_caps(&mut self) {
        let rev = self.caps[0];
        let ml = self.caps[2] & 0x1f;
        let rate = self.caps[1];
        if rev < 0x10 || !matches!(ml, 1 | 2 | 4) || !matches!(rate, 0x06 | 0x0a | 0x14 | 0x1e) {
            self.v(Rule::CapabilityValues, format!("DPCD_REV {rev:02x}, MAX_LANE_COUNT {ml}, MAX_LINK_RATE {rate:02x}"));
        }
    }

    fn adj_lane(adj: [Option<u8>; 2], l: usize) -> Option<(u8, u8)> {
        let b = adj[l / 2]?;
        let sh = 4 * (l % 2);
        Some(((b >> sh) & 3, (b >> (sh + 2)) & 3))
    }

    /// The drive setting the DPRX asks for (an illegal request is clamped as the DPTX does: the requested pre-emphasis and the highest swing it allows), `None` when it is the current one.
    fn want_adj(adj: [Option<u8>; 2], cur: &[(u8, u8)]) -> Option<[(u8, u8); 4]> {
        let mut want = [(0, 0); 4];
        let mut differs = false;
        for (l, c) in cur.iter().enumerate() {
            if let Some(mut x) = Self::adj_lane(adj, l) {
                if x.0 + x.1 > 3 {
                    x.0 = 3 - x.1;
                }
                want[l] = x;
                differs |= x != *c;
            }
        }
        differs.then_some(want)
    }

    fn status_read(&mut self, ls: [Option<u8>; 3], adj: [Option<u8>; 2], t_req: u64) {
        let n = self.nlanes.min(4);
        // D2 reserved bits, D6 consistency
        for (i, b) in ls.iter().take(2).enumerate() {
            if let Some(b) = *b
                && b & 0x88 != 0
            {
                self.v(Rule::ReservedBits, format!("LANE{}_{}_STATUS = {b:02x}", 2 * i, 2 * i + 1));
            }
        }
        if let Some(b) = ls[2]
            && b & 0x3c != 0
        {
            self.v(Rule::ReservedBits, format!("LANE_ALIGN_STATUS_UPDATED = {b:02x}"));
        }
        let lane_bits = |l: usize| -> Option<u8> { ls[l / 2].map(|b| (b >> (4 * (l % 2))) & 7) };
        self.check_start = false;
        if ls[0].is_some() && n > 0 {
            let mut all = true;
            let mut bad = false;
            for l in 0..4 {
                let Some(bits) = lane_bits(l) else { continue };
                if l >= n {
                    if bits != 0 {
                        bad = true;
                    }
                    continue;
                }
                if (bits & 6 != 0) && bits & 1 == 0 {
                    bad = true;
                }
                if bits != 7 {
                    all = false;
                }
            }
            if let Some(a) = ls[2]
                && a & 1 != 0
                && !all
            {
                bad = true;
            }
            if bad {
                self.v(Rule::StatusConsistency, format!("status {:02x?}", ls));
            }
        }
        if self.tps == 0 && !self.train_ok && self.phase == Phase::Idle && self.trainings_ok == 0 && self.ever_tps == 0 && (0..4).any(|l| lane_bits(l).is_some_and(|b| b & 1 != 0)) {
            self.v(Rule::SinkCrDone, "CR_DONE reported before any training pattern was selected");
        }
        for l in 0..4 {
            if self.coding != 2
                && let Some((vs, pe)) = Self::adj_lane(adj, l)
                && vs + pe > 3
            {
                self.v(Rule::AdjustRequestLimits, format!("ADJUST_REQUEST lane {l}: VS {vs} PE {pe}"));
            }
        }
        if self.tps == 0 || n == 0 {
            return;
        }
        // L1: lane registers written
        let want = (1u8 << n) - 1;
        if self.lane_mask & want != want {
            self.v(Rule::LaneSetWithPattern, "status read before the TRAINING_LANEx_SET of every enabled lane was written");
            self.lane_mask = want;
        }
        // L14: the pattern on the main link
        let exp = match (self.coding == 2, self.tps) {
            (true, 1) => Pat::T128_1,
            (true, _) => Pat::T128_2,
            (_, 1) => Pat::Tps1,
            (_, 2) => Pat::Tps2,
            (_, 3) => Pat::Tps3,
            _ => Pat::Tps4,
        };
        for l in 0..n {
            let got = if self.coding == 2 { self.rx128.pat } else { self.rx.pattern(l) };
            if got != exp {
                self.v(Rule::MainLinkPattern, format!("lane {l} carries {got:?} while TRAINING_PATTERN_SET selects {exp:?}"));
                break;
            }
        }
        // waits
        let wait = t_req.saturating_sub(self.t_write);
        if self.phase == Phase::Cr {
            if wait < limu("L_cr_wait", 100 * US) {
                self.v(Rule::CrWait, format!("status read {} us after the pattern / lane write", wait / US));
            }
        } else if self.phase == Phase::Eq && !self.in_hop && self.spec_rev >= crate::rev::Rev::V12 {
            let iv = self.caps[0x0e] & 0x7f;
            let need = if iv == 0 { limu("L_eq_base", 400 * US) } else { u64::from(iv) * limu("L_eq_unit", 4 * MS) };
            if wait < need {
                self.v(Rule::EqWait, format!("status read {} us after the pattern / lane write (interval {} us)", wait / US, need / US));
            }
        }
        let all_cr = (0..n).all(|l| lane_bits(l).is_some_and(|b| b & 1 != 0));
        let all_ok = (0..n).all(|l| lane_bits(l) == Some(7)) && ls[2].is_some_and(|a| a & 1 != 0);
        let cur: Vec<(u8, u8)> = (0..n).map(|l| (self.lane_set[l] & 3, (self.lane_set[l] >> 3) & 3)).collect();
        match self.phase {
            Phase::Cr => {
                if all_cr {
                    self.pending_adj = None;
                    return;
                }
                self.cr_reads += 1;
                let a: [u8; 2] = [adj[0].unwrap_or(0), adj[1].unwrap_or(0)];
                if self.last_adj == Some(a) {
                    self.same_cnt += 1;
                } else {
                    self.same_cnt = 1;
                }
                self.last_adj = Some(a);
                let max_vs = self.coding != 2 && (0..n).any(|l| self.lane_set[l] & 3 == 3);
                if self.same_cnt >= limu("L_cr_same", 5) as u32 || max_vs || self.cr_reads >= limu("L_cr_reads", 10) as u32 {
                    self.cr_must_exit = true;
                    let locked = (0..n).take_while(|&l| lane_bits(l).is_some_and(|b| b & 1 != 0)).count();
                    self.failed = Some((Phase::Cr, self.bw, self.nlanes, locked as u8));
                }
                self.pending_adj = if self.coding == 2 { None } else { Self::want_adj(adj, &cur) };
            }
            Phase::Eq => {
                if all_ok {
                    self.train_ok = true;
                    self.trainings_ok += 1;
                    self.failed = None;
                    self.pending_adj = None;
                    return;
                }
                self.eq_reads += 1;
                if self.eq_reads >= limu("L_eq_reads", 6) as u32 {
                    self.eq_must_exit = true;
                    self.failed = Some((Phase::Eq, self.bw, self.nlanes, 0));
                }
                self.pending_adj = if self.coding == 2 { None } else { Self::want_adj(adj, &cur) };
            }
            Phase::Idle => {}
        }
    }

    fn on_write(&mut self, addr: u32, data: &[u8], t_req: u64, t_end: u64) {
        let _ = t_req;
        self.feature_writes(addr, data);
        if addr == 0x1c0 && data.len() >= 3 && self.coding == 2 {
            self.mst128.table_write(data[0], data[1], data[2]);
        }
        if addr == 0x1c0 && data.len() >= 3 {
            self.mst.table_write(data[0], data[1], data[2]);
        }
        let cfg_write = (0x100..=0x108).contains(&addr) || (addr..addr + data.len() as u32).any(|a| (0x100..=0x108).contains(&a));
        if cfg_write {
            if self.need_caps {
                self.v(Rule::CapsAfterPlug, "link configuration written before the receiver capability field was read");
                self.need_caps = false;
            }
            if self.need_status {
                self.v(Rule::StatusAfterIrq, "link configuration written before the status was read after IRQ_HPD");
                self.need_status = false;
            }
        }
        let mut lane_written = false;
        let mut tps_written: Option<u8> = None;
        let mut burst_lanes: Vec<(usize, u8)> = vec![];
        for (i, &b) in data.iter().enumerate() {
            let a = addr + i as u32;
            match a {
                0x100 => {
                    if self.tps != 0 && b != self.bw {
                        self.v(Rule::ConfigBeforeTraining, "LINK_BW_SET changed while a training pattern is selected");
                    }
                    let (is8, is128) = (matches!(b, 0x06 | 0x0a | 0x14 | 0x1e), matches!(b, 1 | 2 | 4));
                    let max = self.caps[1];
                    if (!is8 && !is128) || (is8 && self.coding != 2 && self.caps_known && rate_idx(b) > rate_idx(max)) {
                        self.v(Rule::LinkConfigValues, format!("LINK_BW_SET {b:02x}"));
                    } else if (is128 && self.coding != 2) || (is8 && self.coding == 2) {
                        self.v(Rule::CodingSelect, format!("LINK_BW_SET {b:02x} written with MAIN_LINK_CHANNEL_CODING_SET {:02x}", self.coding));
                    }
                    self.bw = b;
                }
                0x101 => {
                    let n = (b & 0x1f) as usize;
                    if self.tps != 0 && n != self.nlanes {
                        self.v(Rule::ConfigBeforeTraining, "LANE_COUNT_SET changed while a training pattern is selected");
                    }
                    if !matches!(n, 1 | 2 | 4) || (self.caps_known && n > (self.caps[2] & 0x1f) as usize) {
                        self.v(Rule::LinkConfigValues, format!("LANE_COUNT_SET {n}"));
                    }
                    if self.coding != 2 && self.caps_known && self.caps[2] & 0x80 != 0 && b & 0x80 == 0 && self.spec_rev >= crate::rev::Rev::V12 {
                        self.v(Rule::EnhancedFraming, "ENHANCED_FRAME_EN not set");
                    }
                    self.nlanes = n;
                    self.enh = b & 0x80 != 0;
                    // the framing mode of the stream that follows (DP 1.1 2.2.1.1 / 2.2.1.2): ENHANCED_FRAME_EN clear = single-symbol BS / SR
                    self.rx.enhanced = self.enh;
                }
                0x102 => tps_written = Some(b),
                0x103..=0x106 => {
                    let l = (a - 0x103) as usize;
                    burst_lanes.push((l, b));
                    lane_written = true;
                }
                0x108 => self.coding = b,
                _ => {}
            }
        }
        if let Some(b) = tps_written
            && b & 0xf != 0
            && self.retrain_due.take().is_none()
            && t_req < self.quiet_until
        {
            self.v(Rule::LinkMaintenance, "link training restarted although every lock was set after the IRQ_HPD");
        }
        if let Some(b) = tps_written {
            self.write_tps(b, &burst_lanes, t_end);
        }
        if lane_written {
            for &(l, b) in &burst_lanes {
                self.lane_write(l, b);
            }
            if tps_written.is_none() && self.tps != 0 {
                self.t_write = t_end;
                if self.cr_must_exit && self.phase == Phase::Cr {
                    self.v(Rule::CrLoopLimit, "another clock recovery iteration after the loop limit");
                    self.cr_must_exit = false;
                }
                if self.eq_must_exit && self.phase == Phase::Eq {
                    self.v(Rule::EqLoopLimit, "a seventh equalization read cycle (the sixth failed)");
                    self.eq_must_exit = false;
                }
                if let Some(want) = self.pending_adj.take() {
                    let n = self.nlanes.min(4);
                    for (l, wl) in want.iter().enumerate().take(n) {
                        let w = (self.lane_set[l] & 3, (self.lane_set[l] >> 3) & 3);
                        if w != *wl {
                            self.v(Rule::HonourAdjust, format!("lane {l}: wrote VS {} PE {}, the sink asked for VS {} PE {}", w.0, w.1, wl.0, wl.1));
                            break;
                        }
                    }
                }
            }
        }
    }

    fn lane_write(&mut self, l: usize, b: u8) {
        self.lane_set[l] = b;
        self.lane_mask |= 1 << l;
        if l >= self.nlanes.max(1) && l >= 4 {
            return;
        }
        if self.coding == 2 {
            return;
        }
        let (vs, pe) = (b & 3, (b >> 3) & 3);
        let max_sw = b & 4 != 0;
        let max_pe = b & 0x20 != 0;
        if l < self.nlanes && (vs + pe > 3 || max_sw != (vs == 3) || max_pe != (pe == 3) || b & 0xc0 != 0) {
            self.v(Rule::DriveCombination, format!("TRAINING_LANE{l}_SET {b:02x}"));
        }
        if self.check_start && l < self.nlanes && (vs != 0 || pe != 0) {
            self.v(Rule::StartLevel, format!("training starts at VS {vs} PE {pe} on lane {l}"));
        }
        if self.check_start && l + 1 >= self.nlanes {
            self.check_start = false;
        }
    }

    fn write_tps(&mut self, b: u8, lanes: &[(usize, u8)], t_end: u64) {
        let p = b & 0xf;
        let scr_dis = b & 0x20 != 0;
        self.rx.train_over = p == 0;
        if p == 0 {
            if self.tps != 0 {
                self.fec.train_end();
                // the end of training: a successful one leaves the Idle Pattern on the link
                if self.train_ok {
                    self.failed = None;
                    self.cleared_ok = true;
                    self.post_cnt = 0;
                    self.post_rep = false;
                }
            }
            self.tps = 0;
            self.phase = Phase::Idle;
            self.cr_must_exit = false;
            self.eq_must_exit = false;
            self.pending_adj = None;
            self.train_ok = false;
            self.pat_checked = false;
            return;
        }
        if self.train_ok {
            self.v(Rule::EndOfTraining, "training succeeded but TRAINING_PATTERN_SET was not cleared");
            self.train_ok = false;
        }
        if self.coding == 2 {
            if p > 2 {
                self.v(Rule::CodingSelect, format!("TRAINING_PATTERN_SET {b:02x} during a 128b/132b training"));
            }
        } else if matches!(p, 1..=3) && !scr_dis || p == 7 && scr_dis {
            self.v(Rule::ScramblingBit, format!("TRAINING_PATTERN_SET {b:02x}"));
        }
        self.ever_tps += 1;
        let start = self.tps == 0;
        if start {
            self.fec.train_start();
        }
        if p != 1 && self.coding != 2 && !self.in_hop {
            let best = if self.caps[3] & 0x80 != 0 { 7 } else if self.caps[2] & 0x40 != 0 { 3 } else { 2 };
            if p != best && self.caps_known {
                self.v(Rule::PatternSelect, format!("equalization with pattern {p}, {best} expected"));
            }
        }
        if start {
            self.cr_reads = 0;
            self.same_cnt = 0;
            self.last_adj = None;
            self.eq_reads = 0;
            self.lane_mask = 0;
            self.check_start = p == 1;
            if let Some((ph, bw, n, locked)) = self.failed.take() {
                self.check_fallback(ph, bw, n, locked);
            }
        }
        if p == 1 {
            self.phase = Phase::Cr;
            self.eq_reads = 0;
        } else {
            if self.phase != Phase::Eq {
                self.eq_reads = 0;
                self.cr_must_exit = false;
            }
            self.phase = Phase::Eq;
        }
        self.tps = p;
        self.scr_dis = scr_dis;
        self.t_write = t_end;
        let _ = lanes;
    }

    fn check_fallback(&mut self, ph: Phase, bw: u8, n: usize, locked: u8) {
        let (nbw, nn) = (self.bw, self.nlanes);
        let coding = self.coding;
        let rate_idx = |b: u8| -> i32 {
            if coding == 2 {
                match b {
                    1 => 0,
                    4 => 1,
                    2 => 2,
                    _ => -1,
                }
            } else {
                rate_idx(b)
            }
        };
        let ok = match ph {
            Phase::Cr => {
                if rate_idx(bw) > 0 {
                    nbw != bw && rate_idx(nbw) == rate_idx(bw) - 1 && nn == n
                } else {
                    nbw != 0 && nn <= (locked as usize).max(1) && nn < n
                }
            }
            _ => {
                if n > 1 {
                    nbw == bw && nn < n
                } else {
                    rate_idx(nbw) < rate_idx(bw)
                }
            }
        };
        if !ok {
            self.v(Rule::FallbackOrder, format!("after a {ph:?} failure at {bw:02x} x{n} (locked {locked}) training restarted at {nbw:02x} x{nn}"));
        }
    }

    /// A secondary data packet (header / payload with their ECC parity).
    pub fn sdp(&mut self, t: u64, p: &crate::sdp::Sdp) {
        self.t = t;
        for (rule, m) in crate::sdps::check_header(p.header) {
            self.v(rule, m);
        }
        match p.header[1] {
            0x05 => self.uses("sdp_acm", "an Audio_CopyManagement SDP"),
            0x06 => self.uses("sdp_isrc", "an ISRC SDP"),
            0x07 => self.uses("sdp_vsc", "a Video_Stream_Configuration SDP"),
            0x10 => self.uses("sdp_pps", "a PPS SDP"),
            h if h >= 0x80 => self.uses("sdp_infoframe", "an INFOFRAME SDP"),
            _ => {}
        }
        self.audio.stream(p);
        let mut av = std::mem::take(&mut self.audio.viol);
        av.extend(crate::audio::check_infoframe(p));
        if let Some(c) = self.audio.last_coding {
            av.extend(crate::audio::check_audio_pair(c, p));
        }
        for (rule, m) in av {
            self.v(rule, m);
        }
        for i in 0..4 {
            if p.hpar[i] != crate::sdp::parity_byte(&p.header[i..i + 1]) {
                self.v(Rule::EccHeader, format!("header byte {i} parity {:02x}", p.hpar[i]));
                break;
            }
        }
        let good = p.payload.chunks(4).map(crate::sdp::parity_byte).collect::<Vec<_>>();
        if p.ppar != good || !p.payload.len().is_multiple_of(8) {
            self.v(Rule::EccPayload, format!("payload parity {:02x?} (expected {:02x?})", p.ppar, good));
        }
    }

    /// End of a run that was cut short at `t` (a fault run that stopped after its settle time): as `end`, but a sideband message that was read and whose ready bit the DPTX had not
    /// cleared yet is not reported (DP-B12 judges a run that completed).
    pub fn end_cut(&mut self, t: u64) {
        self.sb.cut = true;
        self.end(t);
    }

    /// End of the run (time `t`).
    pub fn end(&mut self, t: u64) {
        self.t = t;
        for (rule, m) in self.rx.flush_viol() {
            self.v(rule, m);
        }
        if self.tps != 0 && self.train_ok {
            self.v(Rule::EndOfTraining, "training succeeded but TRAINING_PATTERN_SET was never cleared");
        }
        self.retrain_deadline(t);
        self.pwr.end();
        self.drain_pwr();
        self.sb.end(t);
        for (rule, m) in std::mem::take(&mut self.sb.viol) {
            self.v(rule, m);
        }
        self.drain_rx();
        self.drain_fec();
    }
}
