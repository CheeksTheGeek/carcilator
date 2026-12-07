// SPDX-License-Identifier: GPL-3.0-or-later
//! The receive elastic buffer (Rev 7.1 sections 8.14, 8.15): SKP add / remove at every width with the COM of the SKP ordered set at any
//! byte of the word, a clock offset between the recovered clock and PCLK (`EbCfg::ppm`) kept in bounds by the add / remove, overflow and
//! underflow when the buffer cannot follow the offset (RxStatus 101 / 110 with the EDB), and the decode error with its EDB (RxStatus 100).
use pcie_pipe::harness::Bench;
use pcie_pipe::mac::MacCfg;
use pcie_pipe::phy::{EbCfg, PhyCfg, PhyFaults};
use pcie_pipe::pipe::{rxs, width_bytes};

const CONFIGS: [(u8, u32); 5] = [(0, 500), (1, 500), (1, 250), (2, 500), (2, 125)];

fn bench(rate: u8, lanes: usize, width: u8, pclk: u32, f: impl FnOnce(&mut MacCfg, &mut PhyCfg)) -> Bench {
    let mut mc = MacCfg::new(lanes, rate).with_width(width, pclk);
    let mut pc = PhyCfg::new(lanes, pclk);
    f(&mut mc, &mut pc);
    Bench::with_cfg(mc, pc)
}

fn assert_ok(b: &Bench, tag: &str) {
    let v: Vec<String> = b.violations().iter().take(4).map(ToString::to_string).collect();
    assert!(v.is_empty(), "{tag}: {v:?}");
    let c = b.mac.completions.last().unwrap_or_else(|| panic!("{tag}: no completion"));
    assert_eq!(&c[c.len() - 4..], &[0xde, 0xad, 0xbe, 0xef], "{tag}");
}

/// The byte positions of COM in the words that carried an SKP added / removed status.
fn com_positions(b: &Bench, w: usize) -> Vec<usize> {
    b.status_log
        .iter()
        .filter(|(_, _, s)| s.rx_status == rxs::SKP_ADDED || s.rx_status == rxs::SKP_REMOVED)
        .filter_map(|(_, _, s)| (0..w).find(|&i| (s.rx_data >> (8 * i)) as u8 == 0xbc && s.rx_data_k >> i & 1 != 0))
        .collect()
}

#[test]
fn skp_add_and_remove_at_every_width_with_com_at_any_byte_of_the_word() {
    for (width, pclk) in CONFIGS {
        for (adj, status) in [(-1i8, rxs::SKP_REMOVED), (1, rxs::SKP_ADDED)] {
            for rate in [0u8, 1] {
                let tag = format!("w{width} pclk {pclk} gen{} adjust {adj}", rate + 1);
                let mut b = bench(rate, 1, width, pclk, |mc, pc| {
                    pc.skp_adjust = adj;
                    mc.skp_interval = 211; // many SKP ordered sets within the run (a stress knob, not the specified interval)
                });
                assert!(b.run(3_000_000), "{tag}: no memory round trip {:?}", b.mac.st);
                b.run_more(12_000);
                assert_ok(&b, &tag);
                let seen = b.status_log.iter().filter(|(_, _, s)| s.rx_status == status).count();
                assert!(seen >= 3, "{tag}: only {seen} status {status} words");
            }
        }
    }
}

#[test]
fn clock_offset_within_the_skp_budget_is_absorbed_by_add_and_remove() {
    for ppm in [300i32, -300, 600, -600] {
        for (width, pclk) in [CONFIGS[0], CONFIGS[2], CONFIGS[3]] {
            let tag = format!("w{width} pclk {pclk} {ppm:+} ppm");
            let mut b = bench(1, 1, width, pclk, |_, pc| {
                pc.eb = EbCfg { ppm, ..Default::default() };
            });
            assert!(b.run(3_000_000), "{tag}: no memory round trip {:?}", b.mac.st);
            b.run_more(150_000);
            assert_ok(&b, &tag);
            let (more, less, add, rem) = (b.phy.drift_more, b.phy.drift_less, b.phy.eb_added, b.phy.eb_removed);
            assert_eq!((b.phy.eb_overflow, b.phy.eb_underflow), (0, 0), "{tag}");
            // the SKP ordered sets slide through the word as symbols are added and removed: COM of an adjusted ordered set shows at
            // other bytes than 0 (the SKP is inside the word)
            let w = width_bytes(width).unwrap() as usize;
            if w > 1 {
                let pos = com_positions(&b, w);
                assert!(pos.iter().any(|&p| p > 0) && pos.contains(&0), "{tag}: COM at bytes {pos:?}");
            }
            if ppm > 0 {
                assert!(more >= 5 && rem >= 3 && add <= 1 && less == 0, "{tag}: more {more} less {less} added {add} removed {rem}");
            } else {
                assert!(less >= 5 && add >= 3 && rem <= 1 && more == 0, "{tag}: more {more} less {less} added {add} removed {rem}");
            }
        }
    }
}

#[test]
fn offset_with_the_specified_skp_interval_over_a_long_run() {
    // 300 ppm and the SKP interval of the base specification: 1180 symbol times; the buffer keeps its fill for a long link-up in L0
    let mut b = bench(1, 4, 1, 500, |mc, pc| {
        pc.eb = EbCfg { ppm: 300, ..Default::default() };
        mc.mem_test = false;
    });
    b.run(400_000);
    assert!(b.violations().is_empty());
    assert!(b.phy.drift_more >= 15 && b.phy.eb_removed >= 10, "more {} removed {}", b.phy.drift_more, b.phy.eb_removed);
    assert_eq!((b.phy.eb_overflow, b.phy.eb_underflow), (0, 0));
}

#[test]
fn an_offset_the_buffer_cannot_follow_overflows_and_underflows_with_their_status_codes() {
    // no SKP removal / insertion possible (threshold out of reach): the fill walks until the buffer overflows (+) or underflows (-)
    for (ppm, status) in [(20_000i32, rxs::EB_OVERFLOW), (-20_000, rxs::EB_UNDERFLOW)] {
        let mut b = bench(0, 1, 0, 500, |mc, pc| {
            pc.eb = EbCfg { ppm, thresh: 1000, ..Default::default() };
            mc.skp_interval = 100;
            mc.mem_test = false;
        });
        b.run(60_000);
        let n = b.status_log.iter().filter(|(_, _, s)| s.rx_status == status).count();
        assert!(n >= 1, "{ppm} ppm: no RxStatus {status}");
        if status == rxs::EB_UNDERFLOW {
            // section 8.15.3: the symbol that stands in is EDB (K30.7)
            assert!(b.status_log.iter().any(|(_, _, s)| s.rx_status == status && s.rx_data as u8 == 0xfe && s.rx_data_k & 1 != 0));
            assert!(b.phy.eb_underflow >= 1);
        } else {
            assert!(b.phy.eb_overflow >= 1);
        }
        // the status values are events of the PHY, not rule violations
        assert!(b.violations().is_empty(), "{:?}", b.violations().iter().take(3).map(ToString::to_string).collect::<Vec<_>>());
    }
}

#[test]
fn a_decode_error_puts_an_edb_in_the_data_and_status_100() {
    for (width, pclk) in CONFIGS {
        let tag = format!("w{width} pclk {pclk}");
        let mut b = bench(1, 1, width, pclk, |_, pc| pc.line_error_skp = Some((0, 3)));
        assert!(b.run(3_000_000), "{tag}: {:?}", b.mac.st);
        assert_ok(&b, &tag);
        let w = width_bytes(width).unwrap() as usize;
        let hit = b
            .status_log
            .iter()
            .find(|(_, _, s)| s.rx_status == rxs::DECODE_ERR)
            .unwrap_or_else(|| panic!("{tag}: no RxStatus 100"));
        assert!((0..w).any(|i| (hit.2.rx_data >> (8 * i)) as u8 == 0xfe && hit.2.rx_data_k >> i & 1 != 0), "{tag}: no EDB in the word");
    }
}

#[test]
fn status_priority_is_decode_error_then_overflow_then_underflow_then_disparity_then_skp() {
    // section 8.15: the errors have precedence over each other in this order and over SKP add / remove
    let ranks = [rxs::DECODE_ERR, rxs::EB_OVERFLOW, rxs::EB_UNDERFLOW, rxs::DISP_ERR, rxs::SKP_ADDED, rxs::SKP_REMOVED];
    assert_eq!(pcie_pipe::phy::status_rank(rxs::OK), 5);
    for w in ranks.windows(2) {
        assert!(pcie_pipe::phy::status_rank(w[0]) <= pcie_pipe::phy::status_rank(w[1]), "{w:?}");
    }
    assert!(pcie_pipe::phy::status_rank(rxs::DECODE_ERR) < pcie_pipe::phy::status_rank(rxs::EB_OVERFLOW));
    assert!(pcie_pipe::phy::status_rank(rxs::DISP_ERR) < pcie_pipe::phy::status_rank(rxs::SKP_REMOVED));
}

#[test]
fn eb_faults_are_caught_by_their_rules() {
    for (rule, f) in [
        ("PIPE-EB-02", PhyFaults { skp_status_off_com: true, ..Default::default() }),
        ("PIPE-EB-04", PhyFaults { error_status_without_rxvalid: true, ..Default::default() }),
    ] {
        let mut b = bench(0, 1, 1, 500, |mc, pc| {
            pc.faults = f;
            mc.mem_test = false;
        });
        b.run(40_000);
        assert!(b.rules().contains(&rule), "{rule}: {:?}", b.rules());
    }
    let mut b = bench(0, 1, 1, 500, |mc, pc| {
        pc.faults.decode_err_no_edb = true;
        pc.line_error_skp = Some((0, 2));
        mc.mem_test = false;
    });
    b.run(40_000);
    assert!(b.rules().contains(&"PIPE-EB-03"), "{:?}", b.rules());
}
