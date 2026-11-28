// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-lane controls and per-lane message buses (Rev 7.1 section 10, Table 10-1): PowerDown, receiver detect, TxElecIdle and RxPolarity
//! belong to the lane that drives them, and every lane has its own message bus and register file. Each test drives different values on
//! different lanes of a x4 PHY and asserts that the other lanes did not follow.
use pcie_pipe::mbus::{Dec, Decoder, Msg, Sender};
use pcie_pipe::partner;
use pcie_pipe::phy::{Phy, PhyCfg};
use pcie_pipe::pipe::*;

const LANES: usize = 4;

struct Rig {
    phy: Phy,
    mac: Vec<MacSigs>,
    out: Vec<PhySigs>,
    /// PhyStatus pulses seen per lane (rising edges) since `clear_counts`.
    pulses: [u32; LANES],
    status: [bool; LANES],
    /// Last RxStatus seen at a PhyStatus pulse, per lane.
    pulse_rx_status: [Option<u8>; LANES],
    mb_tx: Vec<Sender>,
    mb_rx: Vec<Decoder>,
    mb_seen: Vec<Vec<Msg>>,
}

impl Rig {
    fn new(rx_present: u32) -> Rig {
        let mut cfg = PhyCfg::new(LANES, 500);
        cfg.rx_present = rx_present;
        let phy = Phy::new(cfg, partner::endpoint(1, LANES as u32, true));
        let mut r = Rig {
            phy,
            mac: vec![MacSigs::default(); LANES],
            out: vec![PhySigs { phy_status: true, rx_elec_idle: true, rx_standby_status: true, ..Default::default() }; LANES],
            pulses: [0; LANES],
            status: [true; LANES],
            pulse_rx_status: [None; LANES],
            mb_tx: (0..LANES).map(|_| Sender::default()).collect(),
            mb_rx: (0..LANES).map(|_| Decoder::default()).collect(),
            mb_seen: vec![Vec::new(); LANES],
        };
        r.ticks(10);
        r.mac.iter_mut().for_each(|m| m.reset_n = true);
        r.ticks(30);
        assert!(r.out.iter().all(|o| !o.phy_status), "PhyStatus still high after reset");
        r.clear_counts();
        r
    }

    fn tick(&mut self) {
        for l in 0..LANES {
            self.mac[l].m2p = self.mb_tx[l].next();
        }
        self.out = self.phy.tick(&self.mac);
        for l in 0..LANES {
            if self.out[l].phy_status && !self.status[l] {
                self.pulses[l] += 1;
                self.pulse_rx_status[l] = Some(self.out[l].rx_status);
            }
            self.status[l] = self.out[l].phy_status;
            if let Dec::Msg(m) = self.mb_rx[l].push(self.out[l].p2m) {
                self.mb_seen[l].push(m);
            }
        }
    }

    fn ticks(&mut self, n: u32) {
        for _ in 0..n {
            self.tick();
        }
    }

    fn clear_counts(&mut self) {
        self.pulses = [0; LANES];
        self.pulse_rx_status = [None; LANES];
        self.mb_seen.iter_mut().for_each(Vec::clear);
    }
}

#[test]
fn power_down_is_served_per_lane() {
    let mut r = Rig::new(0xf);
    // lane 2 alone goes to P0
    r.mac[2].power_down = pd::P0;
    r.ticks(40);
    assert_eq!(r.pulses, [0, 0, 1, 0], "PhyStatus pulses per lane");
    assert_eq!((0..LANES).map(|l| r.phy.lane_power(l)).collect::<Vec<_>>(), vec![pd::P1, pd::P1, pd::P0, pd::P1]);
    // lane 0 and lane 3 go to P2 (from P1), lane 2 back to P1
    r.clear_counts();
    r.mac[0].power_down = pd::P2;
    r.mac[3].power_down = pd::P2;
    r.mac[2].power_down = pd::P1;
    r.ticks(40);
    assert_eq!(r.pulses, [1, 0, 1, 1]);
    assert_eq!((0..LANES).map(|l| r.phy.lane_power(l)).collect::<Vec<_>>(), vec![pd::P2, pd::P1, pd::P1, pd::P2]);
}

#[test]
fn receiver_detect_is_served_per_lane() {
    // receivers on lanes 0 and 2 only
    let mut r = Rig::new(0b0101);
    for l in [0usize, 1, 2] {
        r.mac[l].tx_detect_rx = l != 1;
    }
    // lane 1 and lane 3 do not ask
    r.ticks(40);
    assert_eq!(r.pulses, [1, 0, 1, 0], "only the lanes that asked get a PhyStatus");
    assert_eq!(r.pulse_rx_status[0], Some(rxs::DETECTED));
    assert_eq!(r.pulse_rx_status[2], Some(rxs::DETECTED));
    r.mac.iter_mut().for_each(|m| m.tx_detect_rx = false);
    r.ticks(4);
    // now lane 1 (no receiver) and lane 3 (no receiver) ask: PhyStatus without the detected code
    r.clear_counts();
    r.mac[1].tx_detect_rx = true;
    r.mac[3].tx_detect_rx = true;
    r.ticks(40);
    assert_eq!(r.pulses, [0, 1, 0, 1]);
    assert_eq!((r.pulse_rx_status[1], r.pulse_rx_status[3]), (Some(0), Some(0)), "no receiver: RxStatus 000");
}

fn run_msg(r: &mut Rig, lane: usize, m: Msg, wait: u32) {
    r.mb_tx[lane].send(m);
    r.ticks(wait);
}

#[test]
fn every_lane_has_its_own_message_bus_and_register_file() {
    let mut r = Rig::new(0xf);
    // the same address on four lanes, four different values
    for l in 0..LANES {
        run_msg(&mut r, l, Msg::WriteC { addr: 0x402, data: 0x10 + l as u8 }, 12);
    }
    for l in 0..LANES {
        assert_eq!(r.phy.lane_reg(l, 0x402), Some(0x10 + l as u8), "lane {l} register file");
        assert_eq!(r.mb_seen[l], vec![Msg::WriteAck], "lane {l}: exactly its own write_ack");
    }
    // reads come back on the lane that asked, with that lane's value; the others' buses stay quiet
    for l in (0..LANES).rev() {
        r.clear_counts();
        run_msg(&mut r, l, Msg::Read { addr: 0x402 }, 12);
        assert_eq!(r.mb_seen[l], vec![Msg::ReadCpl { data: 0x10 + l as u8 }], "lane {l}");
        for o in (0..LANES).filter(|&o| o != l) {
            assert!(r.mb_seen[o].is_empty(), "lane {o} saw {:?} that lane {l} asked for", r.mb_seen[o]);
        }
    }
    // an address only lane 1 wrote reads 0 on lane 0
    run_msg(&mut r, 1, Msg::WriteC { addr: 0x555, data: 0x77 }, 12);
    r.clear_counts();
    run_msg(&mut r, 0, Msg::Read { addr: 0x555 }, 12);
    assert_eq!(r.mb_seen[0], vec![Msg::ReadCpl { data: 0 }]);
    r.clear_counts();
    run_msg(&mut r, 1, Msg::Read { addr: 0x555 }, 12);
    assert_eq!(r.mb_seen[1], vec![Msg::ReadCpl { data: 0x77 }]);
}

#[test]
fn rx_polarity_is_set_through_the_lane_s_own_message_bus() {
    let mut r = Rig::new(0xf);
    run_msg(&mut r, 3, Msg::WriteC { addr: 0x3, data: 0x2 }, 12);
    assert_eq!((0..LANES).map(|l| r.phy.lane_polarity(l)).collect::<Vec<_>>(), vec![false, false, false, true]);
    run_msg(&mut r, 1, Msg::WriteC { addr: 0x3, data: 0x2 }, 12);
    run_msg(&mut r, 3, Msg::WriteC { addr: 0x3, data: 0x0 }, 12);
    assert_eq!((0..LANES).map(|l| r.phy.lane_polarity(l)).collect::<Vec<_>>(), vec![false, true, false, false]);
}

#[test]
fn tx_elec_idle_is_per_lane_on_the_line() {
    let mut r = Rig::new(0xf);
    // P0, TxElecIdle low on lanes 1 and 3 only, every lane sends a symbol each word
    r.mac.iter_mut().for_each(|m| m.power_down = pd::P0);
    r.ticks(40);
    r.mac[1].tx_elec_idle = false;
    r.mac[3].tx_elec_idle = false;
    for m in r.mac.iter_mut() {
        m.tx_data = 0xbc;
        m.tx_data_k = 1;
        m.tx_data_valid = true;
    }
    r.ticks(30);
    let idle: Vec<bool> = r.phy.link_tx.iter().map(|x| x.1).collect();
    assert_eq!(idle, vec![true, false, true, false], "lanes 1 and 3 transmit, lanes 0 and 2 are electrically idle");
    // and back: lane 1 idle, lane 0 and 2 active
    r.mac[0].tx_elec_idle = false;
    r.mac[2].tx_elec_idle = false;
    r.mac[1].tx_elec_idle = true;
    r.mac[3].tx_elec_idle = true;
    r.ticks(30);
    let idle: Vec<bool> = r.phy.link_tx.iter().map(|x| x.1).collect();
    assert_eq!(idle, vec![false, true, false, true]);
}

#[test]
fn rx_standby_and_its_status_are_per_lane() {
    let mut r = Rig::new(0xf);
    // the MAC releases RxStandby on lanes 1 and 2 only
    r.mac[1].rx_standby = false;
    r.mac[2].rx_standby = false;
    r.ticks(4);
    let st: Vec<bool> = r.out.iter().map(|o| o.rx_standby_status).collect();
    assert_eq!(st, vec![true, false, false, true], "RxStandbyStatus follows each lane's RxStandby");
    r.mac[1].rx_standby = true;
    r.mac[3].rx_standby = false;
    r.ticks(4);
    let st: Vec<bool> = r.out.iter().map(|o| o.rx_standby_status).collect();
    assert_eq!(st, vec![true, true, false, false]);
}
