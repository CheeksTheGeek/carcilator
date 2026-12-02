// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenario `usercodeCtoFault` (no C oracle: a model-defined scenario for the Completion Timeout observer, `pcievhost::cto`, rule
//! `CHK-TL:CplTimeout`). Gen1 link; node 0 (root complex, the requester) reads a claimed address (completed within microseconds), then, after node 1
//! (endpoint) stopped serving memory requests, issues a second Memory Read that is never completed and idles for 12 ms of simulated time (3,000,000
//! Gen1 symbol times) before it finishes the simulation. The engine's own Completion Timeout is not involved (no wait on the completion).
//! `b2b --cto V` watches the outstanding request against the Completion Timeout range of the revision (Base 1.0: 50 ms; from 2.0 the range
//! of the Completion Timeout Value V).

use crate::common::{configure_type0_pcie_cfg, register_reset_irq, RST_DEASSERT_INT};
use crate::model::PcieModel;
use pcievhost::bus::addr;
use pcievhost::consts::*;
use pcievhost::exec::Port;
use pcievhost::types::{DLLP_SEQ_ID, PktData};
use pcievhost::vprint;

const SEND: bool = false;
const DIGEST: bool = true;
/// 12 ms of Gen1 symbol times (4 ns).
const UNCOMPLETED_TICKS: i32 = 3_000_000;
/// The endpoint stops serving memory requests this many symbol times after its link is up (the host reads once before, once after).
const EP_SERVES_TICKS: i32 = 30_000;
const HOST_WAITS_TICKS: i32 = 60_000;

/// `post(&mut tag)`: C `tag++`.
fn post(t: &mut i32) -> i32 {
    let v = *t;
    *t += 1;
    v
}

/// Node 0.
pub async fn host(port: Port, node: u32) {
    let mut buff: Vec<PktData> = vec![0; 4096];
    let rid = node + 1;
    let mut tag = 0i32;
    let gen_ecrc = DIGEST;

    let mut pcie = PcieModel::new(port.clone());
    pcie.initialise_pcie(Some(Box::new(move |pkt, _status| {
        if pkt.seq == DLLP_SEQ_ID {
            return;
        }
        if pkt.byte_count != 0 {
            vprint!("---> CTO completion arrived ({} bytes)\n", pkt.byte_count);
        }
    })));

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

    buff[..4].copy_from_slice(&[0x78, 0x56, 0x34, 0x12]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    buff[..4].copy_from_slice(&[0x00, 0x00, 0x00, 0xa0]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 4, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    pcie.wait_for_completion_n(2).await;

    // (1) a read the endpoint serves
    buff[..3].copy_from_slice(&[0x5a, 0xa5, 0x3c]);
    pcie.mem_write(0x1234_5679, &buff, 3, 0, rid, SEND, gen_ecrc).await;
    pcie.mem_read(0x1234_5679, 1, post(&mut tag), rid, SEND, gen_ecrc, false).await;
    pcie.wait_for_completion(1).await;
    vprint!("---> CTO the served read completed\n");

    // (2) the endpoint no longer serves: this read is never completed; do not wait for it, idle for 12 ms
    pcie.send_idle(HOST_WAITS_TICKS).await;
    pcie.mem_read(0x1234_5679, 1, post(&mut tag), rid, SEND, gen_ecrc, false).await;
    vprint!("---> CTO the uncompleted read is out; idling for {} symbol times\n", UNCOMPLETED_TICKS);
    pcie.send_idle(UNCOMPLETED_TICKS).await;

    port.stop(addr::PVH_FINISH);
}

/// Node 1.
pub async fn endpoint(port: Port, node: u32) {
    let mut pcie = PcieModel::new(port.clone());
    pcie.initialise_pcie(None);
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
    pcie.send_idle(EP_SERVES_TICKS).await;
    // from here on no Memory Request is serviced, so no Completion is sent
    pcie.e.configure_pcie(CONFIG_DISABLE_MEM as i32, 0);
    loop {
        pcie.send_idle(100).await;
    }
}
