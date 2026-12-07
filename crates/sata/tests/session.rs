// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The full stack at the pins: host and device endpoints, OOB, speed negotiation, link, FISes and commands, with the rule checker on the cable.

use sata::checker::CheckCfg;
use sata::device::*;
use sata::endpoint::*;
use sata::host::*;
use sata::link::LinkCfg;
use sata::oob::*;
use sata::phy::PhyCfg;

fn session(h: Speed, d: Speed, stall: bool) -> Session {
    let mut hl = LinkCfg::new(true);
    let mut dc = DevCfg::new();
    dc.max_speed = d;
    dc.link.host = false;
    if stall {
        hl.tx_stall = 30;
        hl.rx_stall = 30;
        hl.fifo_busy = 40;
        hl.cont = true;
        dc.link.tx_stall = 30;
        dc.link.rx_stall = 30;
        dc.link.fifo_busy = 40;
        dc.link.cont = true;
        hl.seed = 7;
        dc.link.seed = 9;
    }
    let mut he = Endpoint::host(PhyCfg::new(h), Host::new(hl));
    let mut de = Endpoint::device(PhyCfg::new(d), Device::new(dc));
    he.reset_until = 0;
    de.reset_until = 4_000_000;
    Session::new(he, de, CheckCfg::default())
}

fn run_commands(s: &mut Session) {
    let data: Vec<u8> = (0..2048u32).map(|i| (i * 13 + 1) as u8).collect();
    s.host.host_mut().unwrap().mem[0x1000..0x1000 + 2048].copy_from_slice(&data);
    {
        let h = s.host.host_mut().unwrap();
        h.issue(Cmd::Identify);
        h.issue(Cmd::SetFeatures { feat: 0x10, code: 2 });
        h.issue(Cmd::WriteDma { lba: 64, n: 4, addr: 0x1000 });
        h.issue(Cmd::ReadDma { lba: 64, n: 4, addr: 0x4000 });
        for t in 0..4u8 {
            h.issue(Cmd::ReadNcq { tag: t, lba: 64 + u64::from(t), n: 1, addr: 0x8000 + 0x1000 * u64::from(t) });
        }
        h.issue(Cmd::Flush);
    }
    // enough time: negotiation takes up to 1 ms, the commands some 100 us
    let end = s.now + 4_000_000_000;
    s.run_until(end);
}

#[test]
fn golden_session_every_speed_pair_is_clean() {
    use Speed::*;
    for (h, d, want) in [(G3, G3, G3), (G2, G3, G2), (G1, G3, G1), (G3, G1, G1), (G2, G2, G2)] {
        for stall in [false, true] {
            let mut s = session(h, d, stall);
            s.run_until(6_000_000_000);
            assert!(s.host.phyrdy() && s.dev.phyrdy(), "{h:?} {d:?}: host {:?} dev {:?}", s.host.phy_state(), s.dev.phy_state());
            assert_eq!(s.host.negotiated(), Some(want));
            assert_eq!(s.dev.negotiated(), Some(want));
            run_commands(&mut s);
            s.finish();
            let hh = s.host.host_mut().unwrap();
            assert_eq!(hh.stats.completed, 5, "{h:?} {d:?} stall {stall}: {}", hh.debug_state());
            assert_eq!(&hh.mem[0x4000..0x4000 + 2048], &(0..2048u32).map(|i| (i * 13 + 1) as u8).collect::<Vec<_>>()[..], "{h:?} {d:?}");
            assert_eq!(hh.stats.ncq_completed, 4);
            assert!(s.tap.chk.violations.is_empty(), "{h:?} {d:?} stall {stall}: {:#?}", &s.tap.chk.violations[..s.tap.chk.violations.len().min(6)]);
            assert!(s.tap.chk.frames > 20, "{} frames", s.tap.chk.frames);
        }
    }
}
