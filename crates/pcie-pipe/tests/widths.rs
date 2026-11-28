// SPDX-License-Identifier: GPL-3.0-or-later
//! The 8-, 16- and 32-bit data paths of the PHY with a MAC that really uses them: every width x PCLK x rate (Gen1, Gen2) x lane count
//! (x1, x4) trains to L0, writes and reads memory behind the PHY and does the message-bus round trip with the PIPE checker clean on every
//! lane; the number of symbols and K characters carried on each byte position of the word is asserted (a width that only ever carries
//! symbols in byte 0 proves nothing), and the memory write / read-back payloads equal the 8-bit run's.
use pcie_pipe::harness::Bench;
use pcie_pipe::mac::MacCfg;
use pcie_pipe::phy::PhyCfg;
use pcie_pipe::pipe::width_bytes;

/// (width encoding, PCLK in MHz): the 500 MHz row of Table 3-1 for every width, and the slowest PCLK at which Gen2 is "every PCLK".
const CONFIGS: [(u8, u32); 5] = [(0, 500), (1, 500), (1, 250), (2, 500), (2, 125)];

fn link(max_rate: u8, lanes: usize, width: u8, pclk: u32) -> Bench {
    let mc = MacCfg::new(lanes, max_rate).with_width(width, pclk);
    let pc = PhyCfg::new(lanes, pclk);
    let mut b = Bench::with_cfg(mc, pc);
    assert!(b.run(3_000_000), "w{width} pclk {pclk} x{lanes} gen{}: no memory round trip, MAC in {:?}\n{}", max_rate + 1, b.mac.st, b.mac.debug_rx());
    b
}

fn tlps(b: &Bench) -> Vec<Vec<u8>> {
    b.mac.dll.tlps.clone()
}

#[test]
fn every_width_rate_and_lane_count_links_up_and_carries_symbols_on_every_byte_lane() {
    let mut n = 0;
    for rate in [0u8, 1] {
        for lanes in [1usize, 4] {
            let base = link(rate, lanes, 0, 500);
            assert!(base.violations().is_empty(), "{:?}", base.violations().iter().take(3).map(ToString::to_string).collect::<Vec<_>>());
            for (width, pclk) in CONFIGS {
                let b = link(rate, lanes, width, pclk);
                let tag = format!("w{width} pclk {pclk} x{lanes} gen{}", rate + 1);
                let v: Vec<String> = b.violations().iter().take(4).map(ToString::to_string).collect();
                assert!(v.is_empty(), "{tag}: {v:?}");
                assert_eq!(b.mac.final_rate, rate, "{tag}");
                assert_eq!(b.mac.mb_read_back, Some(0x15), "{tag}: message bus");
                // the partner's electrical idle ordered set before the speed change reaches the MAC whole, wherever it falls in a word
                if rate == 1 {
                    assert!(b.mac.eios_seen >= 1, "{tag}: no electrical idle ordered set reached the MAC");
                }
                // the memory write that reached the endpoint and the completion that came back carry the same bytes at every width
                assert_eq!(tlps(&b), tlps(&base), "{tag}: TLP payloads differ from the 8-bit run");
                assert_eq!(b.mac.completions.last(), base.mac.completions.last(), "{tag}");
                let c = b.mac.completions.last().unwrap();
                assert_eq!(&c[c.len() - 4..], &[0xde, 0xad, 0xbe, 0xef], "{tag}");
                // every byte position of the word carried transmitted and received symbols, and K characters (framing, ordered sets)
                let w = width_bytes(width).unwrap() as usize;
                for p in 0..w {
                    assert!(b.phy.tx_sym[p] > 100 && b.phy.rx_sym[p] > 100, "{tag}: byte {p} carried tx {} rx {} symbols", b.phy.tx_sym[p], b.phy.rx_sym[p]);
                    assert!(b.phy.tx_k[p] > 0 && b.phy.rx_k[p] > 0, "{tag}: byte {p} carried no K character (tx {} rx {})", b.phy.tx_k[p], b.phy.rx_k[p]);
                }
                for p in w..4 {
                    assert_eq!((b.phy.tx_sym[p], b.phy.rx_sym[p]), (0, 0), "{tag}: byte {p} is outside the word");
                }
                n += 1;
            }
        }
    }
    eprintln!("{n} width / PCLK / rate / lane-count links, all clean, every byte lane used");
}

#[test]
fn x8_at_every_width_and_both_rates() {
    // more lanes than the x4 matrix: the same traffic, one byte-lane check
    for (rate, width, pclk) in [(0u8, 1u8, 250u32), (0, 2, 125), (1, 0, 500), (1, 1, 250), (1, 2, 125)] {
        let b = link(rate, 8, width, pclk);
        assert!(b.violations().is_empty());
        assert!(b.phy.tx_sym[(width as usize * 2).max(1) - 1] > 0 && b.phy.rx_sym[(width as usize * 2).max(1) - 1] > 0);
    }
}
