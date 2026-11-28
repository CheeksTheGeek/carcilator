// SPDX-License-Identifier: GPL-3.0-or-later
//! The link partner behind the PHY: a pcieVhost node (the Rust pcieVhost engine) running an endpoint program.

use pcievhost::consts::*;
use pcievhost::exec::Port;
use pcievhost::bus::addr;
use pcievhost_scenarios::common::{configure_type0_pcie_cfg, register_reset_irq, RST_DEASSERT_INT};
use pcievhost_scenarios::model::PcieModel;
use std::future::Future;
use std::pin::Pin;

pub type Program = Pin<Box<dyn Future<Output = ()>>>;
pub type Make = Box<dyn FnOnce(Port) -> Program>;

/// The default partner: an endpoint (node 1) that trains the link at 2.5 GT/s and, when `gen2`, changes to 5.0 GT/s in Recovery, then idles, serving memory requests from its engine's RAM.
pub fn endpoint(node: u32, lanes: u32, gen2: bool) -> Make {
    endpoint_to(node, lanes, if gen2 { Some(TS_DATA_RATE_GEN2 as i32) } else { None })
}

/// Like [`endpoint`], with the target rate given as a TS data rate (the link trains at 2.5 GT/s and speed-changes once up).
pub fn endpoint_to(node: u32, lanes: u32, change_to: Option<i32>) -> Make {
    Box::new(move |port: Port| -> Program {
        Box::pin(async move {
            let mut pcie = PcieModel::new(port.clone());
            pcie.initialise_pcie(Some(Box::new(|_pkt, _status| {})));
            port.vwrite(addr::LINK_STATE, 0, false).await;
            let interrupt = register_reset_irq(&port);
            pcie.pcie_seed(node);
            configure_type0_pcie_cfg(&mut pcie.e);
            // a speed change through electrical idle, as the PIPE rate change needs it (Rev 7.1 section 8.4.1)
            pcie.configure_pcie(pcievhost::link_opts::CONFIG_TL_SPEED_EI, 1);
            // a spec-asymmetric peer (the MAC) moves to Configuration.Complete on its own schedule: the partner must leave
            // Lanenum.Accept on the TS2s of a peer that is already ahead (link_opts.rs CONFIG_TL_LANE_REVERSAL)
            pcie.configure_pcie(pcievhost::link_opts::CONFIG_TL_NEGOTIATE_WIDTH, 1);
            pcie.configure_pcie(pcievhost::link_opts::CONFIG_TL_LANE_REVERSAL, 1);
            pcie.configure_pcie(CONFIG_ENABLE_SKIPS as i32, 1500);
            loop {
                pcie.send_os(IDL as i32).await;
                if interrupt.get() != 0 {
                    break;
                }
            }
            interrupt.set(interrupt.get() & !RST_DEASSERT_INT);
            pcie.init_link(lanes as i32, TS_DATA_RATE_GEN1 as i32).await;
            pcie.init_fc().await;
            if let Some(r) = change_to {
                pcie.send_idle(3000).await;
                pcie.change_link_rate(r).await;
            }
            loop {
                pcie.send_idle(100).await;
            }
        })
    })
}
