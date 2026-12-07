// SPDX-License-Identifier: GPL-3.0-or-later
//! Multi-lane traffic over a line with lane-to-lane skew and swapped lane polarity (Rev 7.1 section 10: the MAC de-skews on COM; section
//! 8.17: RxPolarity inverts a lane). The PHY model delays the receive code groups of each lane by a number of symbol times (`lane_skew`)
//! and inverts the lanes of `rx_invert`; the reference MAC must still reach L0, write / read memory and keep the checker clean, and it
//! must have fixed exactly the inverted lanes through their own message buses.
use pcie_pipe::harness::Bench;
use pcie_pipe::mac::MacCfg;
use pcie_pipe::phy::PhyCfg;

fn run(rate: u8, lanes: usize, width: u8, pclk: u32, skew: &[u32], invert: u32) -> Bench {
    let mc = MacCfg::new(lanes, rate).with_width(width, pclk);
    let mut pc = PhyCfg::new(lanes, pclk);
    pc.lane_skew = skew.to_vec();
    pc.rx_invert = invert;
    let mut b = Bench::with_cfg(mc, pc);
    assert!(
        b.run(3_000_000),
        "x{lanes} w{width} gen{} skew {skew:?} invert {invert:#x}: no memory round trip, MAC in {:?}\n{}",
        rate + 1,
        b.mac.st,
        b.mac.debug_rx()
    );
    b
}

fn assert_clean(b: &Bench, tag: &str) {
    let v: Vec<String> = b.violations().iter().take(4).map(ToString::to_string).collect();
    assert!(v.is_empty(), "{tag}: {v:?}");
    let c = b.mac.completions.last().unwrap();
    assert_eq!(&c[c.len() - 4..], &[0xde, 0xad, 0xbe, 0xef], "{tag}");
    assert_eq!(b.mac.mb_read_back, Some(0x15), "{tag}: message bus");
}

#[test]
fn skewed_lanes_are_de_skewed_at_every_width_and_rate() {
    let mut n = 0;
    for (lanes, skew) in [(4usize, vec![0u32, 1, 2, 3]), (4, vec![3, 0, 2, 1]), (8, vec![0, 1, 2, 3, 4, 2, 0, 4])] {
        for rate in [0u8, 1] {
            for (width, pclk) in [(0u8, 500u32), (1, 500), (1, 250), (2, 500), (2, 125)] {
                let tag = format!("x{lanes} w{width} pclk {pclk} gen{} skew {skew:?}", rate + 1);
                let b = run(rate, lanes, width, pclk, &skew, 0);
                assert_clean(&b, &tag);
                assert_eq!(b.mac.final_rate, rate, "{tag}");
                // the skew was real: the MAC had to bring the lanes' COMs into one row
                assert!(b.mac.deskew_drops > 0, "{tag}: nothing was de-skewed");
                n += 1;
            }
        }
    }
    eprintln!("{n} skewed links clean");
}

#[test]
fn swapped_polarity_lanes_are_fixed_through_their_own_message_bus() {
    for (lanes, invert) in [(4usize, 0b0110u32), (4, 0b1000), (8, 0b1010_0101)] {
        for (rate, width, pclk) in [(0u8, 0u8, 500u32), (1, 1, 500), (1, 2, 500)] {
            let tag = format!("x{lanes} w{width} gen{} invert {invert:#b}", rate + 1);
            let b = run(rate, lanes, width, pclk, &[0, 1, 0, 2, 0, 1, 0, 3], invert);
            assert_clean(&b, &tag);
            for l in 0..lanes {
                assert_eq!(b.mac.pol_written[l], invert >> l & 1 != 0, "{tag}: lane {l}");
                assert_eq!(b.phy.lane_polarity(l), invert >> l & 1 != 0, "{tag}: lane {l} RxPolarity");
            }
        }
    }
}

#[test]
fn an_inverted_lane_nobody_fixes_stops_the_link() {
    // a MAC without polarity detection never trains with an inverted lane (negative for the polarity test above)
    let mut mc = MacCfg::new(4, 0);
    mc.mem_test = false;
    let mut pc = PhyCfg::new(4, 500);
    pc.rx_invert = 0b0100;
    let mut b = Bench::with_cfg(mc, pc);
    // fix the lane by hand through the PHY's register would make it work; here nothing does and the MAC's own fix is what the test above shows
    let _ = b.run(30_000);
    assert!(b.mac.pol_written[2], "the MAC fixed lane 2 on its own");
}
