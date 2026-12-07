// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A TSN end station as Talker (IEEE Std 802.1Q-2022 34.4, 34.6.1.1, Figure 34-1, and 8.6.8.4 for scheduled traffic): per-stream queues shaped by the credit-based shaper at the
//! stream's bandwidth, feeding the per-class queue; "from this point of view, a Talker can be thought of as if it is a single-port Bridge" (34.6.1.1), so its transmit side is a
//! [`PortChecker`]. [`TalkerChecker`] judges the Tspec and the shaping per stream (`TSN-E*`).

use crate::cbs::Cbs;
use crate::mutation::lim;
use crate::rules::{EndRule, Log};
use periph::Ps;

/// A stream's traffic specification (SRP TSpec, 34.4): at most `max_interval_frames` frames of at most `max_frame_size` octets of MSDU in each class measurement interval.
#[derive(Clone, Copy, Debug)]
pub struct StreamSpec {
    pub id: u32,
    pub prio: u8,
    pub max_frame_size: u32,
    pub max_interval_frames: u32,
    /// classMeasurementInterval of the SR class in ps (125 us for class A, 250 us for class B, 34.5)
    pub interval: Ps,
    /// per-frame overhead in octets (tags, MAC framing, preamble, gap: 34.4)
    pub overhead: u32,
}

impl StreamSpec {
    /// Equations (34-1) .. (34-3): the bandwidth in bits per second the stream needs on the port: (perFrameOverhead + assumedPayloadSize) x maxFrameRate x 8.
    pub fn bandwidth_bps(&self) -> u64 {
        let bits_per_interval = u128::from(self.overhead + self.max_frame_size) * 8 * u128::from(self.max_interval_frames);
        (bits_per_interval * 1_000_000_000_000 / u128::from(self.interval)) as u64
    }
}

/// `TSN-E4` on a class: the class idleSlope is the sum of the idleSlope of the streams using that priority (34.6.1.1).
pub fn check_class_slope(streams: &[StreamSpec], prio: u8, class_idle_bps: u64, log: &mut Log<EndRule>) {
    let sum: u64 = streams.iter().filter(|s| s.prio == prio).map(StreamSpec::bandwidth_bps).sum();
    if i128::from(class_idle_bps) != i128::from(sum) + i128::from(lim("E4.slope", 0)) {
        log.report(EndRule::ClassSlope, 0, format!("class idleSlope {class_idle_bps} is not the sum {sum} of the streams of priority {prio}"));
    }
}

struct PerStream {
    spec: StreamSpec,
    shaper: Cbs,
}

/// Judges the frames a Talker releases: the stream id, the MSDU size and the time the frame is placed in the class queue.
pub struct TalkerChecker {
    streams: Vec<PerStream>,
    sr_prios: Vec<u8>,
    pub log: Log<EndRule>,
}

impl TalkerChecker {
    pub fn new(specs: &[StreamSpec], sr_prios: &[u8]) -> TalkerChecker {
        let streams = specs
            .iter()
            .map(|s| {
                // the per-stream queue: credit-based shaper with idleSlope = the stream's bandwidth on a port of 10 Gb/s
                let mut c = Cbs::new(10_000_000_000, s.bandwidth_bps(), 1, 1);
                c.nonempty = true;
                PerStream { spec: *s, shaper: c }
            })
            .collect();
        TalkerChecker { streams, sr_prios: sr_prios.to_vec(), log: Log::default() }
    }

    /// A frame of `stream` (None: not part of a registered stream) of priority `prio` and `msdu` octets leaves the per-stream queue at `t`.
    pub fn frame(&mut self, t: Ps, stream: Option<u32>, prio: u8, msdu: u32) {
        let Some(sid) = stream else {
            if self.sr_prios.contains(&prio) {
                self.log.report(EndRule::SrExclusive, t, format!("a frame that is not part of a stream uses the SR class priority {prio}"));
            }
            return;
        };
        let Some(s) = self.streams.iter_mut().find(|s| s.spec.id == sid) else { return };
        if !self.sr_prios.contains(&prio) || prio != s.spec.prio {
            self.log.report(EndRule::SrExclusive, t, format!("stream {sid} frame with priority {prio}, the stream's SR class priority is {}", s.spec.prio));
        }
        if i64::from(msdu) > lim("E2.size", i64::from(s.spec.max_frame_size)) {
            self.log.report(EndRule::Tspec, t, format!("stream {sid}: frame of {msdu} octets exceeds MaxFrameSize {}", s.spec.max_frame_size));
        }
        // the per-stream shaper (34.6.1.1): the frame is released only while its credit is not negative
        s.shaper.advance(t);
        s.shaper.set(t, Some(false), None, Some(true));
        if !s.shaper.allowed() {
            self.log.report(EndRule::StreamShaper, t, format!("stream {sid}: the frame is released with negative credit of the per-stream queue"));
        }
        // the frame occupies (overhead + payload) octets at the stream's idleSlope rate: transmit TRUE for its wire time at the port rate
        let wire = u64::from(s.spec.overhead + msdu) * 800;
        s.shaper.set(t, Some(true), None, None);
        s.shaper.advance(t + wire);
        s.shaper.set(t + wire, Some(false), None, None);
    }
}
