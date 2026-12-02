// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The receive side of the TMDS link: a period tracker that classifies every character triple by its context (control, video guard, video, island
//! guard, island, trailing guard), decodes it, and reports what it saw as [`Ev`] events and malformed structure as [`Fault`]s. The sink model and the rule
//! checker are both built on it. A character is never classified in isolation (the video guard band of channels 0 and 2 equals TERC4 value 8).
//!
//! After a fault the tracker resynchronises as stated at each fault (a fault repeats at most once per character and never produces a different fault for the
//! same defect).

use crate::mutation::lim;
use crate::packet::{Packet, Raw};
use crate::stream::Triple;
use crate::tmds::{self, VideoEnc};

/// Malformed link structure (mapped to rules by the checker).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A character triple outside any period that is neither a control triple nor the start of a guard band.
    BadControl,
    BadVideoChar,
    VideoBalance,
    BadTerc4,
    /// A control period of `len` characters between two other periods.
    ControlShort { len: u32 },
    /// A guard band whose preamble is not 8 identical characters of the matching CTL code (`island`: the guard is an island's); `code` is the CTL of the run.
    PreambleBad { island: bool },
    StrayPreamble,
    EncEn,
    VideoGuardBad,
    IslandLeadGuardBad,
    IslandTrailGuardBad,
    IslandEmpty,
    IslandTooLong,
    IslandPartial,
    PacketStart,
    /// A video period started without a guard band.
    VideoNoGuard,
}

/// What the tracker saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ev {
    /// A control character triple (CTL bits 0..3, hsync, vsync).
    Control { ctl: u8, hs: bool, vs: bool },
    /// A control period ended with a guard band: its length in characters and whether it was bounded by a period on both sides.
    ControlEnd { len: u32, known: bool, island: bool },
    VideoGuardEnd,
    /// One video character triple decoded.
    Pixel([u8; 3]),
    /// The video period ended (after `chars` characters).
    VideoEnd { chars: u32 },
    IslandGuardEnd,
    /// A complete packet with the sync levels of its last character.
    Packet { raw: Raw, hs: bool, vs: bool, first_hs: bool, first_vs: bool },
    IslandEnd { packets: u32 },
    Fault(Fault),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Ctrl,
    VGuard,
    Video,
    IGuardLead,
    Island,
    IGuardTrail { n: u8 },
}

#[derive(Clone, Debug)]
pub struct Rx {
    st: St,
    ctl_len: u32,
    known: bool,
    run_code: u8,
    run_len: u32,
    run_used: bool,
    enc: [VideoEnc; 3],
    /// Per channel: is the disparity count still known (cleared by a non-video character until the period ends)?
    bal_ok: [bool; 3],
    vid_chars: u32,
    isl_pos: u32,
    isl_pk: u32,
    isl_buf: [[u8; 3]; 32],
    first_sync: (bool, bool),
    after_island: bool,
    pub out: Vec<Ev>,
}

fn is_guard(t: Triple) -> bool {
    t[1] == tmds::ISLAND_GUARD && t[2] == tmds::ISLAND_GUARD && tmds::is_island_guard_ch0(t[0])
}

impl Default for Rx {
    fn default() -> Rx {
        Rx::new()
    }
}

impl Rx {
    pub fn new() -> Rx {
        Rx {
            st: St::Ctrl,
            ctl_len: 0,
            known: false,
            run_code: 0,
            run_len: 0,
            run_used: false,
            enc: [VideoEnc::new(); 3],
            bal_ok: [true; 3],
            vid_chars: 0,
            isl_pos: 0,
            isl_pk: 0,
            isl_buf: [[0; 3]; 32],
            first_sync: (false, false),
            after_island: false,
            out: Vec::new(),
        }
    }

    /// Is the tracker inside a video data period (video characters, not the guard band)?
    pub fn in_video(&self) -> bool {
        self.st == St::Video
    }

    /// Process one clock. The events are in `self.out` (cleared at the start of the call).
    pub fn step(&mut self, t: Triple) {
        self.out.clear();
        match self.st {
            St::Ctrl => self.ctrl(t),
            St::VGuard => {
                if t == tmds::VIDEO_GUARD {
                    self.st = St::Video;
                    self.enc = [VideoEnc::new(); 3];
                    self.bal_ok = [true; 3];
                    self.vid_chars = 0;
                    self.out.push(Ev::VideoGuardEnd);
                } else {
                    self.out.push(Ev::Fault(Fault::VideoGuardBad));
                    self.st = St::Video;
                    self.enc = [VideoEnc::new(); 3];
                    self.bal_ok = [true; 3];
                    self.vid_chars = 0;
                    self.video(t);
                }
            }
            St::Video => self.video(t),
            St::IGuardLead => {
                if is_guard(t) {
                    self.st = St::Island;
                    self.isl_pos = 0;
                    self.isl_pk = 0;
                    self.out.push(Ev::IslandGuardEnd);
                } else {
                    self.out.push(Ev::Fault(Fault::IslandLeadGuardBad));
                    self.st = St::Island;
                    self.isl_pos = 0;
                    self.isl_pk = 0;
                    self.island(t);
                }
            }
            St::Island => self.island(t),
            St::IGuardTrail { n } => {
                if is_guard(t) {
                    self.st = St::IGuardTrail { n: n + 1 };
                    if n + 1 == 2 {
                        self.end_island();
                        self.after_island = true;
                    }
                } else {
                    self.out.push(Ev::Fault(Fault::IslandTrailGuardBad));
                    self.end_island();
                    self.ctrl(t);
                }
            }
        }
    }

    fn end_island(&mut self) {
        self.out.push(Ev::IslandEnd { packets: self.isl_pk });
        self.st = St::Ctrl;
        self.ctl_len = 0;
        self.known = true;
        self.run_code = 0;
        self.run_len = 0;
        self.run_used = false;
    }

    fn close_run(&mut self) {
        if self.run_len > 0 && !self.run_used && self.run_code == tmds::CTL_ISLAND {
            self.out.push(Ev::Fault(Fault::StrayPreamble));
        }
        self.run_len = 0;
    }

    /// Leave the control state at a guard band: judge the preamble and the control period length.
    fn leave_ctrl(&mut self, island: bool) {
        let want = if island { tmds::CTL_ISLAND } else { tmds::CTL_VIDEO };
        if self.run_code != want || self.run_len != lim("P2.preamble_len", 8) as u32 {
            self.out.push(Ev::Fault(Fault::PreambleBad { island }));
        }
        self.run_used = true;
        self.out.push(Ev::ControlEnd { len: self.ctl_len, known: self.known, island });
        if self.known && (self.ctl_len as i64) < lim("P1.min_ctrl", 12) {
            self.out.push(Ev::Fault(Fault::ControlShort { len: self.ctl_len }));
        }
    }

    fn ctrl(&mut self, t: Triple) {
        let after = std::mem::take(&mut self.after_island);
        if after && is_guard(t) {
            // a third trailing guard band character
            self.out.push(Ev::Fault(Fault::IslandTrailGuardBad));
            return;
        }
        if let Some((ctl, hs, vs)) = tmds::decode_control_triple(t) {
            if self.run_len > 0 && ctl == self.run_code {
                self.run_len += 1;
            } else {
                self.close_run();
                self.run_code = ctl;
                self.run_len = 1;
                self.run_used = false;
                if ctl == tmds::CTL_ENC_EN {
                    self.out.push(Ev::Fault(Fault::EncEn));
                }
            }
            self.ctl_len += 1;
            self.out.push(Ev::Control { ctl, hs, vs });
        } else if t == tmds::VIDEO_GUARD {
            self.leave_ctrl(false);
            self.st = St::VGuard;
        } else if is_guard(t) {
            self.leave_ctrl(true);
            self.st = St::IGuardLead;
        } else if t.iter().all(|&c| tmds::is_video_char(c)) {
            // video without a guard band (DVI): no preamble either
            self.close_run();
            self.out.push(Ev::Fault(Fault::VideoNoGuard));
            self.st = St::Video;
            self.enc = [VideoEnc::new(); 3];
                    self.bal_ok = [true; 3];
            self.vid_chars = 0;
            self.video(t);
        } else {
            self.out.push(Ev::Fault(Fault::BadControl));
            self.close_run();
            self.ctl_len += 1;
        }
    }

    fn video(&mut self, t: Triple) {
        if let Some((ctl, hs, vs)) = tmds::decode_control_triple(t) {
            self.out.push(Ev::VideoEnd { chars: self.vid_chars });
            self.st = St::Ctrl;
            self.known = true;
            self.ctl_len = 1;
            self.run_code = ctl;
            self.run_len = 1;
            self.run_used = false;
            if ctl == tmds::CTL_ENC_EN {
                self.out.push(Ev::Fault(Fault::EncEn));
            }
            self.out.push(Ev::Control { ctl, hs, vs });
            return;
        }
        let mut px = [0u8; 3];
        let mut bad = false;
        let mut bal = false;
        for i in 0..3 {
            let c = t[i];
            let prev = self.enc[i].cnt;
            if tmds::is_video_char(c) {
                let d = tmds::decode_video(c);
                px[i] = d;
                let e = self.enc[i].encode(d);
                if self.bal_ok[i] && e != c {
                    bal = true;
                }
                if e != c {
                    self.enc[i].cnt = prev + tmds::disparity(c);
                }
            } else {
                // the disparity of what should have been sent is unknown: the balance check of this channel is off until the period ends
                bad = true;
                self.bal_ok[i] = false;
            }
        }
        if bad {
            self.out.push(Ev::Fault(Fault::BadVideoChar));
        } else if bal {
            self.out.push(Ev::Fault(Fault::VideoBalance));
        }
        self.vid_chars += 1;
        self.out.push(Ev::Pixel(px));
    }

    fn island(&mut self, t: Triple) {
        if tmds::decode_control_triple(t).is_some() {
            // the island ended without a trailing guard band
            self.out.push(Ev::Fault(Fault::IslandTrailGuardBad));
            if !self.isl_pos.is_multiple_of(32) {
                self.out.push(Ev::Fault(Fault::IslandPartial));
            }
            self.end_island();
            self.ctrl(t);
            return;
        }
        let pos = self.isl_pos;
        if is_guard(t) {
            if pos == 0 {
                self.out.push(Ev::Fault(Fault::IslandEmpty));
            } else if !pos.is_multiple_of(32) {
                self.out.push(Ev::Fault(Fault::IslandPartial));
            }
            self.st = St::IGuardTrail { n: 1 };
            return;
        }
        let mut n = [0u8; 3];
        let mut bad = false;
        for i in 0..3 {
            match tmds::decode_terc4(t[i]) {
                Some(v) => n[i] = v,
                None => bad = true,
            }
        }
        if bad {
            self.out.push(Ev::Fault(Fault::BadTerc4));
        }
        let k = (pos % 32) as usize;
        let hs = n[0] & 1 != 0;
        let vs = n[0] & 2 != 0;
        if k == 0 {
            self.first_sync = (hs, vs);
        }
        if !bad && ((n[0] >> 3) & 1 != 0) != (k != 0) {
            self.out.push(Ev::Fault(Fault::PacketStart));
        }
        self.isl_buf[k] = n;
        if k == 31 {
            let raw = Packet::from_nibbles(&self.isl_buf);
            self.isl_pk += 1;
            self.out.push(Ev::Packet { raw, hs, vs, first_hs: self.first_sync.0, first_vs: self.first_sync.1 });
            if self.isl_pk as i64 == lim("I1.max_packets", 18) + 1 {
                self.out.push(Ev::Fault(Fault::IslandTooLong));
            }
        }
        self.isl_pos += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::Stream;

    fn run(s: &Stream) -> Vec<Ev> {
        let mut rx = Rx::new();
        let mut all = Vec::new();
        for t in &s.v {
            rx.step(*t);
            all.extend(rx.out.iter().cloned());
        }
        all
    }

    fn clean() -> Stream {
        let mut s = Stream::new();
        s.control(20, 0, true, false);
        s.control(4, 0, true, false);
        s.preamble(true, true, false);
        s.island(&[Packet::null(), Packet::acr(6144, 25200)], true, false);
        s.control(4, 0, true, false);
        s.preamble(false, true, false);
        s.video_guard();
        s.video(&[[1, 2, 3], [4, 5, 6], [250, 251, 252]]);
        s.control(14, 0, false, false);
        s
    }

    #[test]
    fn a_clean_stream_has_no_faults() {
        let ev = run(&clean());
        assert!(!ev.iter().any(|e| matches!(e, Ev::Fault(_))), "{ev:?}");
        assert_eq!(ev.iter().filter(|e| matches!(e, Ev::Packet { .. })).count(), 2);
        let px: Vec<[u8; 3]> = ev.iter().filter_map(|e| if let Ev::Pixel(p) = e { Some(*p) } else { None }).collect();
        assert_eq!(px, vec![[1, 2, 3], [4, 5, 6], [250, 251, 252]]);
        assert!(ev.contains(&Ev::IslandEnd { packets: 2 }));
        assert!(ev.contains(&Ev::VideoEnd { chars: 3 }));
    }

    #[test]
    fn video_guard_equals_terc4_8_but_is_classified_by_context() {
        // the same triple inside an island body is a data character, not a guard band
        assert_eq!(tmds::VIDEO_GUARD[0], tmds::terc4(8));
        let ev = run(&clean());
        assert!(!ev.iter().any(|e| matches!(e, Ev::Fault(Fault::BadTerc4))));
    }
}
