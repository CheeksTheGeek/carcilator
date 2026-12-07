// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenario `usercodeCrs`: `verilog/test/usercodeCrs/VUserMain0.cpp` (node 0, root complex) and `VUserMain1.c` (node 1,
//! endpoint). Request Retry Status (spec 2.3.1 p.214, 2.3.2 p.220): a config read inside the endpoint's self-init window
//! must be seen as RRS, the same read after the window must succeed, and normal traffic must be undisturbed.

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

/// Self-init window length of the endpoint (`CRS_WINDOW_CYCLES`).
const CRS_WINDOW_CYCLES: i32 = 4000;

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
    let rrs_seen = Rc::new(Cell::new(0i32));
    let good_seen = Rc::new(Cell::new(0i32));
    let unexpected_seen = Rc::new(Cell::new(0i32));

    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_0: classify each arriving completion by its status bits
    let (r, g, u) = (rrs_seen.clone(), good_seen.clone(), unexpected_seen.clone());
    pcie.initialise_pcie(Some(Box::new(move |pkt, status| {
        if pkt.seq == DLLP_SEQ_ID {
            return;
        }
        if i64::from(status) & PKT_STATUS_CPL_RRS != 0 {
            r.set(r.get() + 1);
            vprint!("---> CRS observed RRS Completion #{}\n", r.get());
        } else if i64::from(status) & PKT_STATUS_UNEXPECTED_CPL != 0 {
            u.set(u.get() + 1);
            vprint!("---> CRS observed Unexpected Completion #{}\n", u.get());
        } else if pkt.byte_count != 0 {
            g.set(g.get() + 1);
            vprint!("---> CRS observed good Completion #{} ({} bytes)\n", g.get(), pkt.byte_count);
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

    vprint!("---> CRS link up (Gen1)\n");

    pcie.set_rrs_sw_visibility(1);
    pcie.set_cpl_status_check(1);

    // (1) config read inside the self-init window -> RRS
    vprint!("---> CRS config read inside self-init window (expect RRS)\n");
    pcie.cfg_read(CFG_VENDOR_ID_OFFSET as u64, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    pcie.wait_for_completion(1).await;

    // (2) control: let the window expire, repeat the same read
    vprint!("---> CRS idling until the self-init window closes\n");
    pcie.send_idle(5000).await;

    vprint!("---> CRS config read AFTER the window (expect success, not RRS)\n");
    pcie.cfg_read(CFG_VENDOR_ID_OFFSET as u64, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    pcie.wait_for_completion(1).await;

    // (3) a normal claimed memory round-trip still works
    buff[..4].copy_from_slice(&[0x78, 0x56, 0x34, 0x12]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    pcie.wait_for_completion(1).await;

    buff[..3].copy_from_slice(&[0xa5, 0x5a, 0xc3]);
    pcie.mem_write(0x1234_5679, &buff, 3, 0, rid, SEND, gen_ecrc).await;
    pcie.mem_read(0x1234_5679, 1, post(&mut tag), rid, SEND, gen_ecrc, false).await;
    pcie.wait_for_completion(1).await;

    vprint!(
        "---> CRS done: rrs={} good={} unexpected={}\n",
        rrs_seen.get(),
        good_seen.get(),
        unexpected_seen.get()
    );

    port.stop(addr::PVH_FINISH);
}

/// `VUserMain1`.
pub async fn endpoint(port: Port, node: u32) {
    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_1: bad-LCRC report (DebugVPrint compiled out), every packet freed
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

    // arm the RRS self-initialization window on the completer
    pcie.configure_pcie(CONFIG_CRS_WINDOW as i32, CRS_WINDOW_CYCLES);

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
