// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenario `usercodeCplDelay`: `verilog/test/usercodeCplDelay/VUserMain0.cpp` (node 0, root complex) and `VUserMain1.c`
//! (node 1, endpoint). Gen3 link with randomised delayed completions (CONFIG_CPL_DELAY_RATE 60 / SPREAD 40) while later
//! TLPs transmit first; the scoreboard checks the round trips.

use crate::common::{Scoreboard, configure_type0_pcie_cfg, register_reset_irq, tlp_payload_idx, RST_DEASSERT_INT};
use crate::model::PcieModel;
use pcievhost::bus::addr;
use pcievhost::consts::*;
use pcievhost::exec::Port;
use pcievhost::types::{DLLP_SEQ_ID, PktData};
use pcievhost::vprint;
use std::cell::RefCell;
use std::rc::Rc;

const SEND: bool = false;
const DIGEST: bool = true;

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
    let sb = Rc::new(RefCell::new(Scoreboard::default()));

    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_0: scoreboard check, then dump the completion payload
    let sb_cb = sb.clone();
    pcie.initialise_pcie(Some(Box::new(move |pkt, status| {
        if pkt.seq == DLLP_SEQ_ID {
            return;
        }
        sb_cb.borrow_mut().completion(&pkt, status);
        if pkt.byte_count != 0 {
            let p = tlp_payload_idx(&pkt.data);
            vprint!("---> GEN3 completion payload ({} bytes):\n---> ", pkt.byte_count);
            let mut idx = 0usize;
            while idx < pkt.byte_count as usize {
                vprint!("{:02x} ", pkt.at(p + idx) & 0xff);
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
    pcie.configure_pcie(CONFIG_DATA_RATE_GEN3 as i32, 0);

    let interrupt = register_reset_irq(&port);
    pcie.pcie_seed(node);

    loop {
        pcie.send_os(IDL as i32).await;
        if interrupt.get() != 0 {
            break;
        }
    }
    interrupt.set(interrupt.get() & !RST_DEASSERT_INT);

    pcie.init_link(16, TS_DATA_RATE_GEN3 as i32).await;
    pcie.init_fc().await;

    vprint!("---> GEN3 link up: starting transactions (128b/130b)\n");

    buff[..4].copy_from_slice(&[0x78, 0x56, 0x34, 0x12]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    buff[..4].copy_from_slice(&[0x00, 0x00, 0x00, 0xa0]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 4, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;

    let addr_ = 0x1234_5679u64;
    buff[..3].copy_from_slice(&[0x76, 0xa5, 0x70]);
    pcie.mem_write(addr_, &buff, 3, 0, rid, SEND, gen_ecrc).await;
    vprint!("---> GEN3 sent mem write {{76 a5 70}} to 0x{:08x}\n", addr_);

    sb.borrow_mut().expect_read(tag, addr_, &buff, 1);
    pcie.mem_read(addr_, 1, post(&mut tag), rid, SEND, gen_ecrc, false).await;
    vprint!("---> GEN3 sent mem read of 0x{:08x} (expect completion {{76}})\n", addr_);

    for idx in 0..64 {
        buff[idx] = (0x40 + idx) as PktData;
    }
    pcie.mem_write(0xa000_0001, &buff, 64, 0, rid, SEND, gen_ecrc).await;
    pcie.mem_read(0xa000_0001, 16, post(&mut tag), rid, SEND, gen_ecrc, false).await;

    buff[..4].copy_from_slice(&[0x00, 0xf0, 0xaa, 0x55]);
    pcie.cfg_write(0x30, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    pcie.cfg_read(0x30, 4, post(&mut tag), rid, SEND, gen_ecrc).await;

    // Go quiet for a while so completions drain, before finishing
    pcie.send_idle(800).await;

    sb.borrow_mut().summary("usercodeCplDelay");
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

    pcie.configure_pcie(CONFIG_DATA_RATE_GEN3 as i32, 0);
    // delayed completions: randomised spread while later TLPs transmit first
    pcie.configure_pcie(CONFIG_CPL_DELAY_RATE as i32, 60);
    pcie.configure_pcie(CONFIG_CPL_DELAY_SPREAD as i32, 40);

    loop {
        pcie.send_os(IDL as i32).await;
        if interrupt.get() != 0 {
            break;
        }
    }
    interrupt.set(interrupt.get() & !RST_DEASSERT_INT);
    pcie.init_link(16, TS_DATA_RATE_GEN3 as i32).await;
    pcie.init_fc().await;
    loop {
        pcie.send_idle(100).await;
    }
}
