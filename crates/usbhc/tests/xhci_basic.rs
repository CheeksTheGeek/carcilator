// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The driver against the behavioural controller: initialisation, enumeration, transfers of every type, error recovery.

use usbhc::mem::block_on;
use usbhc::xhci::backend::Plug;
use usbhc::xhci::driver::XhciDriver;
use usbhc::xhci::regs::XhciCfg;
use usbhc::xhci::sim::Sim;
use usbhc::xhci::trb::cc;

fn pat(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(7).wrapping_add(seed)).collect()
}

#[test]
fn init_enumerate_loopback_fs() {
    let sim = Sim::new(XhciCfg::default(), &[(1, Plug::Fs)]);
    let mut d = XhciDriver::new(sim, 0x10_0000);
    block_on(async {
        d.init().await.unwrap();
        let ports = d.connected_ports().await.unwrap();
        assert_eq!(ports, vec![1]);
        let (slot, dev, cfg) = d.enumerate(1).await.unwrap();
        assert_eq!(dev.len(), 18);
        assert!(cfg.len() > 9);
        let data = pat(300, 3);
        let r = d.bulk_out(slot, 1, &data).await.unwrap();
        assert_eq!(r.code, cc::SUCCESS);
        let r = d.bulk_in(slot, 1, 400).await.unwrap();
        assert_eq!(r.data, data);
    });
}
