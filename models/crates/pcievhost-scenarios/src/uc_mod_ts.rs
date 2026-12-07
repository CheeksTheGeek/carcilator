// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenario `usercodeModTs`: `verilog/test/usercodeModTs/VUserMain0.cpp` (node 0, Modified TS alt-protocol negotiation root complex) and
//! `VUserMain1.c` (node 1, endpoint).

use crate::common::{Scoreboard, configure_type0_pcie_cfg, register_reset_irq, tlp_payload_idx, RST_DEASSERT_INT};
use crate::model::PcieModel;
use pcievhost::bus::addr;
use pcievhost::consts::*;
use pcievhost::exec::Port;
use pcievhost::types::{DLLP_SEQ_ID, PktData};
use pcievhost::vprint;
use std::cell::RefCell;
use std::rc::Rc;

/// `SEND` / `DIGEST` (pcie.h).
const SEND: bool = false;
const DIGEST: bool = true;

/// `gen6_nego.h` ALTP_* bitmap.
const ALTP_PCIE: i32 = 0x01;
const ALTP_CXL_ALL: i32 = 0x02 | 0x04 | 0x08;
/// VUserMain1.c MODTS_TEST_VENDOR_ID.
const MODTS_TEST_VENDOR_ID: i32 = 0x1E98;

/// C `tag++`.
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
    let sb = Rc::new(RefCell::new(Scoreboard::default()));

    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_0: scoreboard check, then dump of the completion payload
    let sb_cb = sb.clone();
    pcie.initialise_pcie(Some(Box::new(move |pkt, status| {
        if pkt.seq != DLLP_SEQ_ID {
            sb_cb.borrow_mut().completion(&pkt, status);
            if pkt.byte_count != 0 {
                let p = tlp_payload_idx(&pkt.data);
                vprint!("---> GEN6 completion payload ({} bytes):\n---> ", pkt.byte_count as i32);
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
        }
    })));
    let mut sbuf = String::new();
    pcie.get_pcie_version_str(&mut sbuf, 128);
    vprint!("  {}\n", sbuf);

    // Make sure the link is out of electrical idle
    port.vwrite(addr::LINK_STATE, 0, false).await;
    pcie.configure_pcie(CONFIG_ENABLE_SKIPS as i32, 20000);
    // Gen6 (32 GT/s) target rate
    pcie.configure_pcie(CONFIG_DATA_RATE_GEN6 as i32, 0);
    // Spec-true Modified TS alternate-protocol negotiation; node 0 is the Downstream Port
    pcie.configure_pcie(CONFIG_MOD_TS_ALT_PROTO as i32, 1);
    pcie.configure_pcie(CONFIG_MOD_TS_VENDOR_ID as i32, 0x1E98);
    pcie.configure_pcie(CONFIG_GEN6_ALTPROTO_ADV as i32, ALTP_PCIE | ALTP_CXL_ALL);
    let interrupt = register_reset_irq(&port);
    pcie.pcie_seed(node);

    // Send out idles until we receive an interrupt
    loop {
        pcie.send_os(IDL as i32).await;
        if interrupt.get() != 0 {
            break;
        }
    }
    interrupt.set(interrupt.get() & !RST_DEASSERT_INT);

    pcie.init_link(16, TS_DATA_RATE_GEN6 as i32).await;
    pcie.init_fc().await;

    vprint!("---> GEN6 link up: starting transactions (128b/130b + precoding)\n");

    buff[..4].copy_from_slice(&[0x78, 0x56, 0x34, 0x12]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    buff[..4].copy_from_slice(&[0x00, 0x00, 0x00, 0xa0]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 4, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;

    // Headline round-trip: memory write then memory read to the same address
    let addr_ = 0x1234_5679u64;
    buff[..3].copy_from_slice(&[0x76, 0xa5, 0x70]);
    pcie.mem_write(addr_, &buff, 3, 0, rid, SEND, gen_ecrc).await;
    vprint!("---> GEN6 sent mem write {{76 a5 70}} to 0x{:08x}\n", addr_);

    sb.borrow_mut().expect_read(tag, addr_, &buff, 1);

    pcie.mem_read(addr_, 1, post(&mut tag), rid, SEND, gen_ecrc, false).await;
    vprint!("---> GEN6 sent mem read of 0x{:08x} (expect completion {{76}})\n", addr_);

    // A larger block write/read round-trip into the BAR1 region
    for idx in 0..64 {
        buff[idx] = (0x40 + idx) as PktData;
    }
    pcie.mem_write(0xa000_0001, &buff, 64, 0, rid, SEND, gen_ecrc).await;
    pcie.mem_read(0xa000_0001, 16, post(&mut tag), rid, SEND, gen_ecrc, false).await;

    // Config write/read round-trip
    buff[..4].copy_from_slice(&[0x00, 0xf0, 0xaa, 0x55]);
    pcie.cfg_write(0x30, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    pcie.cfg_read(0x30, 4, post(&mut tag), rid, SEND, gen_ecrc).await;

    pcie.send_idle(200).await;
    sb.borrow_mut().summary("usercodeGen6");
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
    pcie.configure_pcie(CONFIG_DATA_RATE_GEN6 as i32, 0);
    pcie.configure_pcie(CONFIG_MOD_TS_ALT_PROTO as i32, 1);
    pcie.configure_pcie(CONFIG_MOD_TS_VENDOR_ID as i32, MODTS_TEST_VENDOR_ID);
    pcie.configure_pcie(CONFIG_GEN6_ALTPROTO_ADV as i32, ALTP_PCIE | ALTP_CXL_ALL);
    loop {
        pcie.send_os(IDL as i32).await;
        if interrupt.get() != 0 {
            break;
        }
    }
    interrupt.set(interrupt.get() & !RST_DEASSERT_INT);
    pcie.init_link(16, TS_DATA_RATE_GEN6 as i32).await;
    pcie.init_fc().await;
    loop {
        pcie.send_idle(100).await;
    }
}
