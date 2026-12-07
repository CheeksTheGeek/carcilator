// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenario `usercode` (Gen1 baseline): `verilog/test/usercode/VUserMain0.cpp` (root complex, node 0) and `VUserMain1.c`
//! (endpoint, node 1). The template every other scenario port follows: one `async fn` per C main, the C++ wrapper calls with
//! every argument as the C++ call resolved it (defaults spelled out), `tag++` as a post-increment at the same place.

use crate::common::{Scoreboard, configure_type0_pcie_cfg, rand, register_reset_irq, RST_DEASSERT_INT};
use crate::model::PcieModel;
use pcievhost::bus::addr;
use pcievhost::consts::*;
use pcievhost::exec::Port;
use pcievhost::types::{DLLP_SEQ_ID, PktData};
use pcievhost::vprint;
use std::cell::RefCell;
use std::rc::Rc;

/// `SEND` / `QUEUE` / `DIGEST` (pcie.h).
const SEND: bool = false;
const DIGEST: bool = true;

/// `post(&mut tag)`: C `tag++`.
fn post(t: &mut i32) -> i32 {
    let v = *t;
    *t += 1;
    v
}

/// `VUserMain0`: the root complex.
pub async fn host(port: Port, node: u32) {
    let mut buff: Vec<PktData> = vec![0; 4096];
    let rid = node + 1;
    let mut tag = 0i32;
    let gen_ecrc = DIGEST;
    let sb = Rc::new(RefCell::new(Scoreboard::default()));

    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_0: completions to the scoreboard, every packet freed
    let sb_cb = sb.clone();
    pcie.initialise_pcie(Some(Box::new(move |pkt, status| {
        if pkt.seq != DLLP_SEQ_ID {
            sb_cb.borrow_mut().completion(&pkt, status);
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

    // Send out idles until we receive an interrupt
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

    for _ in 0..10 {
        pcie.send_pm(DL_PM_ENTER_L1 as i32, SEND).await;
        pcie.send_pm(DL_PM_ENTER_L23 as i32, SEND).await;
        pcie.send_pm(DL_PM_REQ_L1 as i32, SEND).await;
        pcie.send_pm(DL_PM_REQ_L1 as i32, SEND).await;
        pcie.send_pm(DL_PM_REQ_ACK as i32, SEND).await;
        pcie.send_vendor(SEND).await;

        buff[..3].copy_from_slice(&[0x76, 0xa5, 0x70]);
        pcie.mem_write(0x1234_5679, &buff, 3, 0, rid, SEND, gen_ecrc).await;
        sb.borrow_mut().expect_read(tag, 0x1234_5679, &buff, 1);
        pcie.mem_read(0x1234_5679, 1, post(&mut tag), rid, SEND, gen_ecrc, false).await;

        for b in buff.iter_mut().take(256) {
            *b = (rand() & 0xff) as PktData;
        }
        pcie.mem_write(0xa000_0001, &buff, 256, 0, rid, SEND, gen_ecrc).await;
        sb.borrow_mut().expect_read(tag, 0xa000_0083, &buff[(0xa000_0083u64 - 0xa000_0001u64) as usize..], 128);
        pcie.mem_read(0xa000_0083, 128, post(&mut tag), rid, SEND, gen_ecrc, false).await;

        buff[..4].copy_from_slice(&[0x00, 0xf0, 0xaa, 0x55]);
        pcie.cfg_write(0x30, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
        pcie.cfg_read(0x31, 1, post(&mut tag), rid, SEND, gen_ecrc).await;

        buff[0] = 0x69;
        pcie.io_write(0x9265_8659, &buff, 1, post(&mut tag), rid, SEND, gen_ecrc).await;
        pcie.io_read(0x9265_8659, 2, post(&mut tag), rid, SEND, gen_ecrc).await;

        // C++ message(code, NULL, 0, 0, rid, SEND, gen_ecrc): SEND fills vend_data, gen_ecrc fills queue
        for code in [
            MSG_ASSERT_INTA,
            MSG_ASSERT_INTB,
            MSG_ASSERT_INTC,
            MSG_ASSERT_INTD,
            MSG_DEASSERT_INTA,
            MSG_DEASSERT_INTB,
            MSG_DEASSERT_INTC,
            MSG_DEASSERT_INTD,
            MSG_PM_ACTIVE_NAK,
            MSG_PM_PME,
            MSG_PME_OFF,
            MSG_PME_TO_ACK,
            MSG_ERR_COR,
            MSG_ERR_NONFATAL,
            MSG_ERR_FATAL,
            MSG_UNLOCK,
        ] {
            pcie.message(code as i32, &[], 0, 0, rid, u64::from(SEND), gen_ecrc, false).await;
        }
        buff[..4].copy_from_slice(&[0x71, 0x07, 0x73, 0x45]);
        pcie.message(MSG_SET_PWR_LIMIT as i32, &buff, 4, post(&mut tag), rid, u64::from(SEND), gen_ecrc, false).await;

        pcie.mem_read(0x1234_5679, 1, post(&mut tag), rid, SEND, gen_ecrc, true).await;
    }

    pcie.send_idle(100).await;
    sb.borrow_mut().summary("Gen1 baseline");
    port.stop(addr::PVH_FINISH);
}

/// `VUserMain1`: the endpoint.
pub async fn endpoint(port: Port, node: u32) {
    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_1: every packet freed
    pcie.initialise_pcie(Some(Box::new(|_pkt, _status| {})));
    // Make sure the link is out of electrical idle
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
