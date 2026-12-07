// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenario `usercodeTcEcho`: `verilog/test/usercodeTcEcho/VUserMain0.cpp` (node 0, root complex) and `VUserMain1.c`
//! (node 1, endpoint). A Gen1 link; the root complex writes memory, then reads it back with request TC=3 and records the
//! Traffic Class the completion echoes (spec 2.2.9).

use crate::common::{configure_type0_pcie_cfg, register_reset_irq, RST_DEASSERT_INT};
use crate::model::PcieModel;
use pcievhost::bus::addr;
use pcievhost::consts::*;
use pcievhost::exec::Port;
use pcievhost::types::{DLLP_SEQ_ID, PktData};
use pcievhost::vprint;
use std::cell::Cell;
use std::rc::Rc;

const SEND: bool = false;
const DIGEST: bool = true;

/// `VUserMain0`.
pub async fn host(port: Port, node: u32) {
    let rid = node + 1;
    let g_cpl_tc = Rc::new(Cell::new(-1i32));

    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_0: record the TC of every completion that carries data bytes
    let tc_cb = g_cpl_tc.clone();
    pcie.initialise_pcie(Some(Box::new(move |pkt, _status| {
        if pkt.seq == DLLP_SEQ_ID {
            return;
        }
        if pkt.byte_count != 0 {
            let tc = i32::from((pkt.data[TLP_TC_BYTE_OFFSET as usize] >> 4) & 0x7);
            tc_cb.set(tc);
            vprint!("---> TCECHO completion received with TC={}\n", tc);
        }
    })));

    let mut sbuf = String::new();
    pcie.get_pcie_version_str(&mut sbuf, 128);
    vprint!("  {}\n", sbuf);

    port.vwrite(addr::LINK_STATE, 0, false).await;
    pcie.configure_pcie(CONFIG_ENABLE_SKIPS as i32, 20000);

    let interrupt = register_reset_irq(&port);
    pcie.pcie_seed(node);

    loop {
        pcie.send_os(IDL as i32).await;
        if interrupt.get() != 0 {
            break;
        }
    }
    interrupt.set(interrupt.get() & !RST_DEASSERT_INT);

    pcie.init_link(16, TS_DATA_RATE_GEN1 as i32).await;
    pcie.init_fc().await;

    vprint!("---> TCECHO link up (Gen1)\n");

    // BAR0 so the endpoint decodes the region.
    {
        let mut b: [PktData; 4] = [0x78, 0x56, 0x34, 0x12];
        let mut t = 0i32;
        pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64, &b, 4, t, rid, SEND, DIGEST).await;
        t += 1;
        b = [0x00, 0x00, 0x00, 0x00];
        pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 4, &b, 4, t, rid, SEND, DIGEST).await;
        pcie.wait_for_completion_n(2).await;
    }

    // Write a value, then read it back with the request Traffic Class set to 3.
    {
        let b: [PktData; 4] = [0xAA, 0xBB, 0xCC, 0];
        pcie.mem_write(0x1234_5679, &b, 3, 0, rid, SEND, DIGEST).await;
    }
    vprint!("---> TCECHO issuing mem read with request TC=3\n");
    pcie.set_tx_tc(3);
    pcie.mem_read(0x1234_5679, 1, 5, rid, SEND, DIGEST, false).await;
    pcie.wait_for_completion(1).await;

    vprint!("---> TCECHO done: completion TC={} (expect 3)\n", g_cpl_tc.get());

    port.stop(addr::PVH_FINISH);
}

/// `VUserMain1`.
pub async fn endpoint(port: Port, node: u32) {
    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_1: report packets received with a bad LCRC
    pcie.initialise_pcie(Some(Box::new(|pkt, status| {
        if pkt.seq != DLLP_SEQ_ID && (i64::from(status) & PKT_STATUS_BAD_LCRC) != 0 {
            vprint!(
                "---> ERRSIG node 1 RECEIVED BAD-LCRC TLP seq {} (status=0x{:x}): corruption detected\n",
                pkt.seq,
                status
            );
        }
    })));
    port.vwrite(addr::LINK_STATE, 0, false).await;
    let interrupt = register_reset_irq(&port);
    pcie.pcie_seed(node);
    configure_type0_pcie_cfg(&mut pcie.e);
    loop {
        pcie.send_os(IDL as i32).await;
        if interrupt.get() != 0 {
            break;
        }
    }
    interrupt.set(interrupt.get() & !RST_DEASSERT_INT);
    pcie.init_link(16, TS_DATA_RATE_GEN1 as i32).await;
    pcie.init_fc().await;
    loop {
        pcie.send_idle(100).await;
    }
}
