// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenario `usercodeCplTimeout`: `verilog/test/usercodeCplTimeout/VUserMain0.cpp` (node 0, root complex) and `VUserMain1.c`
//! (node 1, endpoint). Gen1 link; a claimed read completes, then a wait on more completions than can arrive must hit
//! the Completion Timeout (spec 2.8) and abort, after which the link is still usable.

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
const CPL_TIMEOUT_CYCLES: i32 = 3000;

/// `post(&mut tag)`: C `tag++`.
fn post(t: &mut i32) -> i32 {
    let v = *t;
    *t += 1;
    v
}

/// `VUserMain0`.
pub async fn host(port: Port, node: u32) {
    let mut buff: Vec<PktData> = vec![0; 4096];
    let rid = node + 1;
    let mut tag = 0i32;
    let gen_ecrc = DIGEST;
    let completion_cnt = Rc::new(Cell::new(0i32));

    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_0
    let cnt = completion_cnt.clone();
    pcie.initialise_pcie(Some(Box::new(move |pkt, _status| {
        if pkt.seq == DLLP_SEQ_ID {
            return;
        }
        if pkt.byte_count != 0 {
            cnt.set(cnt.get() + 1);
            vprint!("---> CPLTO completion #{} arrived ({} bytes)\n", cnt.get(), pkt.byte_count);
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

    vprint!("---> CPLTO link up (Gen1); completion timeout set to {} cycles\n", CPL_TIMEOUT_CYCLES);
    pcie.set_cpl_timeout(CPL_TIMEOUT_CYCLES);

    buff[..4].copy_from_slice(&[0x78, 0x56, 0x34, 0x12]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    buff[..4].copy_from_slice(&[0x00, 0x00, 0x00, 0xa0]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 4, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;

    vprint!("---> CPLTO draining the 2 config-write completions\n");
    pcie.wait_for_completion_n(2).await;

    // (1) positive control
    buff[..3].copy_from_slice(&[0x5a, 0xa5, 0x3c]);
    pcie.mem_write(0x1234_5679, &buff, 3, 0, rid, SEND, gen_ecrc).await;
    pcie.mem_read(0x1234_5679, 1, post(&mut tag), rid, SEND, gen_ecrc, false).await;

    vprint!("---> CPLTO (claimed) waiting for a completion that WILL arrive\n");
    pcie.wait_for_completion(1).await;
    vprint!("---> CPLTO (claimed) wait returned; completions={}\n", completion_cnt.get());

    // (2) the actual test
    vprint!("---> CPLTO (unclaimed) reading 0xdead0000, then waiting for TWO completions\n");
    vprint!("---> CPLTO only the UR completion can arrive; the 2nd must hit COMPLETION TIMEOUT\n");
    pcie.mem_read(0xdead_0000u64, 1, post(&mut tag), rid, SEND, gen_ecrc, false).await;

    pcie.wait_for_completion_n(2).await;

    vprint!("---> CPLTO survived the un-completed wait (no hang): completions={}\n", completion_cnt.get());

    // (3) link still usable
    buff[..3].copy_from_slice(&[0x11, 0x22, 0x33]);
    pcie.mem_write(0x1234_5679, &buff, 3, 0, rid, SEND, gen_ecrc).await;
    pcie.mem_read(0x1234_5679, 1, post(&mut tag), rid, SEND, gen_ecrc, false).await;
    pcie.wait_for_completion(1).await;

    vprint!("---> CPLTO done: completions={} (expect 2: one before the timeout, one after)\n", completion_cnt.get());

    port.stop(addr::PVH_FINISH);
}

/// `VUserMain1`.
pub async fn endpoint(port: Port, node: u32) {
    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_1: BAD-LCRC report, every packet freed
    pcie.initialise_pcie(Some(Box::new(|pkt, status| {
        if pkt.seq != DLLP_SEQ_ID && (status & PKT_STATUS_BAD_LCRC as i32) != 0 {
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
