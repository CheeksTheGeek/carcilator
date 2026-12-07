// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenario `usercodeLinkDisable`: Gen1 x16, round trip, linkDisable() (Disabled -> Detect), re-initLink, second round trip.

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

fn post(t: &mut i32) -> i32 {
    let v = *t;
    *t += 1;
    v
}

/// `roundTrip()`.
#[allow(clippy::too_many_arguments)]
async fn round_trip(pcie: &mut PcieModel, stage: &str, addr: u64, b: [PktData; 4], tag: &mut i32, rid: u32, gen_ecrc: bool) {
    let buff = b;
    pcie.mem_write(addr, &buff, 4, 0, rid, SEND, gen_ecrc).await;
    vprint!(
        "---> {} sent mem write {{{:02x} {:02x} {:02x} {:02x}}} to 0x{:08x}\n",
        stage, b[0], b[1], b[2], b[3], addr
    );
    pcie.mem_read(addr, 4, post(tag), rid, SEND, gen_ecrc, false).await;
    vprint!(
        "---> {} sent mem read of 0x{:08x} (expect completion {{{:02x} {:02x} {:02x} {:02x}}})\n",
        stage, addr, b[0], b[1], b[2], b[3]
    );
    pcie.send_idle(400).await;
}

/// `VUserMain0`.
pub async fn host(port: Port, node: u32) {
    let mut buff: Vec<PktData> = vec![0; 4096];
    let rid = node + 1;
    let mut tag = 0i32;
    let addr_v: u64 = 0x1234_5679;
    let gen_ecrc = DIGEST;

    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_0
    pcie.initialise_pcie(Some(Box::new(move |pkt, _status| {
        if pkt.seq != DLLP_SEQ_ID && pkt.byte_count != 0 {
            let p = tlp_payload_idx(&pkt.data);
            vprint!("---> LINKDISABLE completion payload ({} bytes):\n---> ", pkt.byte_count);
            let n = pkt.byte_count as usize;
            let mut idx = 0usize;
            while idx < n {
                vprint!("{:02x} ", pkt.at(p + idx));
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

    vprint!("---> LINKDISABLE link up at GEN1 (8b/10b): starting transactions\n");

    buff[..4].copy_from_slice(&[0x78, 0x56, 0x34, 0x12]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    buff[..4].copy_from_slice(&[0x00, 0x00, 0x00, 0xa0]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 4, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;

    round_trip(&mut pcie, "PRE-LINKDISABLE", addr_v, [0x11, 0x22, 0x33, 0x44], &mut tag, rid, gen_ecrc).await;

    vprint!("---> LINKDISABLE linkDisable() (link will go down to Detect)\n");
    pcie.link_disable().await;

    vprint!("---> LINKDISABLE re-initLink() to recover the link\n");
    pcie.init_link(16, TS_DATA_RATE_GEN1 as i32).await;
    pcie.init_fc().await;

    round_trip(&mut pcie, "POST-LINKDISABLE", addr_v, [0xaa, 0xbb, 0xcc, 0xdd], &mut tag, rid, gen_ecrc).await;

    pcie.send_idle(200).await;
    port.stop(addr::PVH_FINISH);
}

/// `VUserMain1`.
pub async fn endpoint(port: Port, node: u32) {
    let mut pcie = PcieModel::new(port.clone());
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
    pcie.e.ltssm_link_disable().await;
    pcie.init_link(16, TS_DATA_RATE_GEN1 as i32).await;
    pcie.init_fc().await;
    loop {
        pcie.send_idle(100).await;
    }
}
