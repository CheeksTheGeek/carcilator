// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenario `usercodeDynRate`: `verilog/test/usercodeDynRate/VUserMain0.cpp` (node 0, root complex doing dynamic
//! Gen1 -> Gen3 -> Gen5 `changeLinkRate`) and `VUserMain1.c` (node 1, endpoint mirroring the rate changes).

use crate::common::{configure_type0_pcie_cfg, register_reset_irq, tlp_payload_idx, RST_DEASSERT_INT};
use crate::model::PcieModel;
use pcievhost::bus::addr;
use pcievhost::consts::*;
use pcievhost::exec::Port;
use pcievhost::types::{DLLP_SEQ_ID, PktData};
use pcievhost::vprint;

/// `SEND` / `DIGEST` (pcie.h).
const SEND: bool = false;
const DIGEST: bool = true;

/// C `tag++`.
fn post(t: &mut i32) -> i32 {
    let v = *t;
    *t += 1;
    v
}

/// C++ `roundTrip()`: one mem-write -> mem-read round-trip to a fixed address.
#[allow(clippy::too_many_arguments)]
async fn round_trip(pcie: &mut PcieModel, stage: &str, addr_: u64, b: [PktData; 4], tag: &mut i32, rid: u32, gen_ecrc: bool) {
    let buff: [PktData; 4] = b;
    pcie.mem_write(addr_, &buff, 4, 0, rid, SEND, gen_ecrc).await;
    vprint!(
        "---> {} sent mem write {{{:02x} {:02x} {:02x} {:02x}}} to 0x{:08x}\n",
        stage, b[0] as u32, b[1] as u32, b[2] as u32, b[3] as u32, addr_
    );
    pcie.mem_read(addr_, 4, post(tag), rid, SEND, gen_ecrc, false).await;
    vprint!(
        "---> {} sent mem read of 0x{:08x} (expect completion {{{:02x} {:02x} {:02x} {:02x}}})\n",
        stage, addr_, b[0] as u32, b[1] as u32, b[2] as u32, b[3] as u32
    );
    pcie.send_idle(400).await;
}

/// `VUserMain0`.
pub async fn host(port: Port, node: u32) {
    let mut buff: Vec<PktData> = vec![0; 4096];
    let rid = node + 1;
    let mut tag = 0i32;
    let addr_ = 0x1234_5679u64;
    let gen_ecrc = DIGEST;

    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_0: dump returned completion payloads
    pcie.initialise_pcie(Some(Box::new(move |pkt, _status| {
        if pkt.seq != DLLP_SEQ_ID && pkt.byte_count != 0 {
            let p = tlp_payload_idx(&pkt.data);
            vprint!("---> DYNRATE completion payload ({} bytes):\n---> ", pkt.byte_count as i32);
            let n = pkt.byte_count as i32;
            let mut idx = 0;
            while idx < n {
                vprint!("{:02x} ", pkt.at(p + idx as usize) & 0xff);
                if idx % 16 == 15 {
                    vprint!("\n---> ");
                }
                idx += 1;
            }
            if idx % 16 != 0 {
                vprint!("\n");
            }
        }
    })));

    let mut sbuf = String::new();
    pcie.get_pcie_version_str(&mut sbuf, 128);
    vprint!("  {}\n", sbuf);

    // Make sure the link is out of electrical idle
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

    // Train the link for 16 lanes at Gen1 (2.5 GT/s, 8b/10b).
    pcie.init_link(16, TS_DATA_RATE_GEN1 as i32).await;
    pcie.init_fc().await;

    vprint!("---> DYNRATE link up at GEN1 (8b/10b): starting transactions\n");

    buff[..4].copy_from_slice(&[0x78, 0x56, 0x34, 0x12]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    buff[..4].copy_from_slice(&[0x00, 0x00, 0x00, 0xa0]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 4, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;

    round_trip(&mut pcie, "GEN1", addr_, [0x11, 0x22, 0x33, 0x44], &mut tag, rid, gen_ecrc).await;

    vprint!("---> DYNRATE changeLinkRate -> GEN3\n");
    pcie.change_link_rate(TS_DATA_RATE_GEN3 as i32).await;
    round_trip(&mut pcie, "GEN3", addr_, [0xaa, 0xbb, 0xcc, 0xdd], &mut tag, rid, gen_ecrc).await;

    vprint!("---> DYNRATE changeLinkRate -> GEN5\n");
    pcie.change_link_rate(TS_DATA_RATE_GEN5 as i32).await;
    round_trip(&mut pcie, "GEN5", addr_, [0x5a, 0x6b, 0x7c, 0x8d], &mut tag, rid, gen_ecrc).await;

    pcie.send_idle(200).await;
    port.stop(addr::PVH_FINISH);
}

/// `VUserMain1`.
pub async fn endpoint(port: Port, node: u32) {
    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_1: every packet freed
    pcie.initialise_pcie(Some(Box::new(|_pkt, _status| {})));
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

    pcie.send_idle(3000).await;
    pcie.change_link_rate(TS_DATA_RATE_GEN3 as i32).await;
    pcie.send_idle(3000).await;
    pcie.change_link_rate(TS_DATA_RATE_GEN5 as i32).await;
    loop {
        pcie.send_idle(100).await;
    }
}
