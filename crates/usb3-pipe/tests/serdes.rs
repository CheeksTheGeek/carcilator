// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SerDes architecture of the USB PHY (PIPE 7.1 4.2, USB mode, 5 GT/s, 10-bit words): the PHY serialises what the MAC encoded, deserialises what arrives, reports
//! RxValid as "recovered clock stable", does no decoding, no polarity inversion and reports no RxStatus except the receiver-detect result.
use usb3::checker::LineItem;
use usb3::code::{encode, Rd};
use usb3_pipe::phy::{Phy, PhyTiming};
use usb3_pipe::pipe::{pd, rxs, MacSigs};

fn up() -> (Phy, MacSigs) {
    let mut p = Phy::new(PhyTiming::default());
    let mut m = MacSigs { reset_n: false, serdes_arch: true, rx_termination: true, ..Default::default() };
    for _ in 0..4 {
        p.tick(&m, LineItem::Idle, true);
    }
    m.reset_n = true;
    for _ in 0..PhyTiming::default().reset_cycles + 4 {
        p.tick(&m, LineItem::Idle, true);
    }
    m.power_down = pd::P0;
    for _ in 0..40 {
        p.tick(&m, LineItem::Idle, true);
    }
    (p, m)
}

#[test]
fn transmit_passes_the_mac_encoded_groups_to_the_line() {
    let (mut p, mut m) = up();
    m.tx_elec_idle = false;
    let mut rd = Rd::Minus;
    let mut sent = vec![];
    let mut seen = vec![];
    for i in 0..60u32 {
        let (g, r) = encode((i * 5) as u8, false, rd).unwrap();
        rd = r;
        sent.push(g);
        m.tx_data10 = g;
        // a deliberately different 8-bit value: the PHY must ignore TxData in the SerDes architecture
        m.tx_data = 0xff;
        let (_, line) = p.tick(&m, LineItem::Idle, true);
        if let LineItem::Code(c) = line {
            seen.push(c);
        }
    }
    assert!(seen.len() >= 40, "{} groups on the line", seen.len());
    // the groups arrive in order, delayed by the PHY's transmit latency
    let first = sent.iter().position(|g| *g == seen[0]).unwrap();
    assert_eq!(&seen[..], &sent[first..first + seen.len()]);
}

#[test]
fn receive_delivers_raw_groups_and_rxvalid_means_the_clock_is_stable() {
    let (mut p, mut m) = up();
    m.rx_polarity = true; // the SerDes PHY must not invert: the MAC does
    let mut rd = Rd::Minus;
    let mut valid_at = None;
    let mut got = vec![];
    for i in 0..40u32 {
        let (g, r) = encode((i * 3) as u8, false, rd).unwrap();
        rd = r;
        let (o, _) = p.tick(&m, LineItem::Code(g), true);
        if o.rx_valid && valid_at.is_none() {
            valid_at = Some(i);
        }
        if o.rx_valid {
            got.push((o.rx_data10, g));
        }
        assert_eq!(o.rx_data, 0, "no decoded byte on the SerDes architecture");
        assert!(o.rx_status == rxs::OK || o.phy_status);
    }
    assert!(valid_at.unwrap() >= 8, "RxValid after the clock settled, not at the first group");
    assert!(!got.is_empty());
    // the groups come out in order and unmodified (the PHY's receive latency delays them)
    let sent: Vec<u16> = got.iter().map(|x| x.1).collect();
    let recv: Vec<u16> = got.iter().map(|x| x.0).collect();
    let lag = (0..sent.len()).find(|l| recv[*l..].iter().zip(sent.iter()).all(|(a, b)| a == b)).or_else(|| (0..sent.len()).find(|l| sent[*l..].iter().zip(recv.iter()).all(|(a, b)| a == b)));
    assert!(lag.is_some(), "recv {recv:x?} vs sent {sent:x?}");
}

#[test]
fn rx_valid_falls_with_the_line_and_the_only_rx_status_is_the_detect_result() {
    let (mut p, mut m) = up();
    for i in 0..30u32 {
        let (g, _) = encode((i * 3) as u8, false, Rd::Minus).unwrap();
        p.tick(&m, LineItem::Code(g), true);
    }
    for _ in 0..40 {
        let (o, _) = p.tick(&m, LineItem::Idle, true);
        assert_eq!(o.rx_status, rxs::OK);
    }
    let (o, _) = p.tick(&m, LineItem::Idle, true);
    assert!(!o.rx_valid, "RxValid deasserts once the line is idle");
    // receiver detect in P2
    m.tx_elec_idle = true;
    m.power_down = pd::P2;
    for _ in 0..40 {
        p.tick(&m, LineItem::Idle, true);
    }
    m.tx_detect_rx = true;
    let mut result = None;
    for _ in 0..60 {
        let (o, _) = p.tick(&m, LineItem::Idle, true);
        if o.phy_status {
            result = Some(o.rx_status);
        }
    }
    assert_eq!(result, Some(rxs::DETECTED));
}
