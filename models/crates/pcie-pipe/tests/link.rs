// SPDX-License-Identifier: GPL-3.0-or-later
use pcie_pipe::mac::*;
use pcie_pipe::partner;
use pcie_pipe::phy::*;
use pcie_pipe::pipe::*;

pub fn run(max_rate: u8, lanes: usize, cycles: u64) -> (RefMac, Phy) {
    let mut mac = RefMac::new(MacCfg::new(lanes, max_rate));
    let mut phy = Phy::new(PhyCfg::new(lanes, 500), partner::endpoint(1, lanes as u32, max_rate >= 1));
    let mut ph = vec![PhySigs { phy_status: true, rx_elec_idle: true, ..Default::default() }; lanes];
    for _ in 0..cycles {
        let m = mac.step(&ph);
        ph = phy.tick(&m);
        if mac.finished() {
            break;
        }
    }
    (mac, phy)
}

fn check(mac: &RefMac, rate: u8) {
    for l in &mac.log {
        println!("{l}");
    }
    println!("{:?}\n{}", mac.dll, mac.debug_rx());
    assert!(mac.l0_cycle.is_some(), "no L0");
    assert!(mac.finished(), "no memory round trip: {:?}", mac.st);
    assert_eq!(mac.final_rate, rate);
    let c = mac.completions.last().unwrap();
    assert_eq!(c[0], 0x4a, "CplD expected: {c:02x?}");
    assert_eq!(&c[c.len() - 4..], &[0xde, 0xad, 0xbe, 0xef], "read-back data");
}

#[test]
fn gen1_x1_trains_and_does_memory_round_trip() {
    let (mac, _phy) = run(0, 1, 400_000);
    check(&mac, 0);
}

#[test]
fn gen2_x1_speed_change_and_round_trip() {
    let (mac, _phy) = run(1, 1, 800_000);
    check(&mac, 1);
}

#[test]
fn gen1_x4() {
    let (mac, _phy) = run(0, 4, 400_000);
    check(&mac, 0);
}
