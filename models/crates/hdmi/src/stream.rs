// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A builder for streams of TMDS character triples: one `[Ch; 3]` per TMDS clock (channel 0, 1, 2). Used by the source model and by the tests that build
//! (and then damage) streams for the checker.

use crate::packet::Packet;
use crate::tmds::{self, Ch, VideoEnc};

pub type Triple = [Ch; 3];

#[derive(Clone, Debug, Default)]
pub struct Stream {
    pub v: Vec<Triple>,
}

impl Stream {
    pub fn new() -> Stream {
        Stream { v: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.v.len()
    }

    pub fn is_empty(&self) -> bool {
        self.v.is_empty()
    }

    /// `n` control characters with CTL value `ctl` (bits 0..3 = CTL0..CTL3) and the sync levels.
    pub fn control(&mut self, n: usize, ctl: u8, hs: bool, vs: bool) {
        for _ in 0..n {
            self.v.push(tmds::control_triple(hs, vs, ctl));
        }
    }

    /// One control character triple.
    pub fn ctl1(&mut self, ctl: u8, hs: bool, vs: bool) {
        self.control(1, ctl, hs, vs);
    }

    /// The 8-character preamble of a video period (`island` false) or a data island.
    pub fn preamble(&mut self, island: bool, hs: bool, vs: bool) {
        self.control(8, if island { tmds::CTL_ISLAND } else { tmds::CTL_VIDEO }, hs, vs);
    }

    /// The two video leading guard band characters.
    pub fn video_guard(&mut self) {
        self.v.push(tmds::VIDEO_GUARD);
        self.v.push(tmds::VIDEO_GUARD);
    }

    /// Video data characters of one period (the encoders start from a zero disparity).
    pub fn video(&mut self, px: &[[u8; 3]]) {
        let mut e = [VideoEnc::new(); 3];
        for p in px {
            self.v.push([e[0].encode(p[0]), e[1].encode(p[1]), e[2].encode(p[2])]);
        }
    }

    pub fn island_guard(&mut self, hs: bool, vs: bool) {
        let t = [tmds::island_guard_ch0(hs, vs), tmds::ISLAND_GUARD, tmds::ISLAND_GUARD];
        self.v.push(t);
        self.v.push(t);
    }

    /// The 32 characters of a packet (no guard bands).
    pub fn packet(&mut self, p: &Packet, hs: bool, vs: bool) {
        self.packet_nibbles(&p.nibbles(), hs, vs);
    }

    pub fn packet_nibbles(&mut self, n: &[[u8; 3]; 32], hs: bool, vs: bool) {
        for c in n {
            self.v.push([tmds::terc4(c[0] | u8::from(hs) | u8::from(vs) << 1), tmds::terc4(c[1]), tmds::terc4(c[2])]);
        }
    }

    /// A data island: leading guard band, the packets, trailing guard band (no preamble).
    pub fn island(&mut self, pk: &[Packet], hs: bool, vs: bool) {
        self.island_sync(pk, |_| (hs, vs));
    }

    /// Like [`Stream::island`] with the sync levels given per character (index 0 = first leading guard character).
    pub fn island_sync(&mut self, pk: &[Packet], sync: impl Fn(usize) -> (bool, bool)) {
        let mut i = 0usize;
        for _ in 0..2 {
            let (hs, vs) = sync(i);
            self.v.push([tmds::island_guard_ch0(hs, vs), tmds::ISLAND_GUARD, tmds::ISLAND_GUARD]);
            i += 1;
        }
        for p in pk {
            for c in p.nibbles() {
                let (hs, vs) = sync(i);
                self.v.push([tmds::terc4(c[0] | u8::from(hs) | u8::from(vs) << 1), tmds::terc4(c[1]), tmds::terc4(c[2])]);
                i += 1;
            }
        }
        for _ in 0..2 {
            let (hs, vs) = sync(i);
            self.v.push([tmds::island_guard_ch0(hs, vs), tmds::ISLAND_GUARD, tmds::ISLAND_GUARD]);
            i += 1;
        }
    }

    /// One video guard band character triple.
    pub fn video_guard_one(&mut self) {
        self.v.push(tmds::VIDEO_GUARD);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn island_has_the_documented_length() {
        let mut s = Stream::new();
        s.island(&[Packet::null(), Packet::null()], false, false);
        assert_eq!(s.len(), 2 + 64 + 2);
    }
}
