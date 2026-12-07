// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenario `usercodeErrSig` (autonomous ERR_* signaling): `verilog/test/usercodeErrSig/VUserMain0.cpp` (node 0) and
//! `VUserMain1.c` (node 1).

use crate::common::{configure_type0_pcie_cfg, register_reset_irq, tlp_payload_idx, RST_DEASSERT_INT};
use crate::model::PcieModel;
use pcievhost::bus::addr;
use pcievhost::consts::*;
use pcievhost::exec::Port;
use pcievhost::types::{DLLP_SEQ_ID, PktData};
use pcievhost::vprint;
use std::cell::Cell;
use std::rc::Rc;

/// `SEND` / `DIGEST` (pcie.h).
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
    let cpl_cnt = Rc::new(Cell::new(0i32));
    let cor_cnt = Rc::new(Cell::new(0i32));
    let nf_cnt = Rc::new(Cell::new(0i32));

    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_0
    let (cnt, cor, nf) = (cpl_cnt.clone(), cor_cnt.clone(), nf_cnt.clone());
    pcie.initialise_pcie(Some(Box::new(move |pkt, _status| {
        if pkt.seq == DLLP_SEQ_ID {
            return;
        }
        // GET_TLP_TYPE == (TL_MSG | MSG_ROUTE_ROOT)
        if i64::from(pkt.at(3)) & 0xff == (TL_MSG | MSG_ROUTE_ROOT) {
            let msg_code = i64::from(pkt.at(MSG_CODE_OFFSET as usize)) & 0xff;
            let r = ((u32::from(pkt.at(7)) & 0xff) << 8) | (u32::from(pkt.at(8)) & 0xff);
            if msg_code == MSG_ERR_COR {
                cor.set(cor.get() + 1);
                vprint!("---> ERRSIG node 0 observed ERR_COR message #{} (RID={:04x})\n", cor.get(), r);
            } else if msg_code == MSG_ERR_NONFATAL {
                nf.set(nf.get() + 1);
                vprint!("---> ERRSIG node 0 observed ERR_NONFATAL message #{} (RID={:04x})\n", nf.get(), r);
            }
        }
        if pkt.byte_count != 0 {
            let p = tlp_payload_idx(&pkt.data);
            cnt.set(cnt.get() + 1);
            vprint!("---> ERRSIG completion #{} payload ({} bytes):\n---> ", cnt.get(), pkt.byte_count as i32);
            let mut idx = 0usize;
            while idx < pkt.byte_count as usize {
                vprint!("{:02x} ", pkt.at(p + idx) as u32);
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

    vprint!("---> ERRSIG link up: starting transactions (Gen1, 8b/10b)\n");

    buff[..4].copy_from_slice(&[0x78, 0x56, 0x34, 0x12]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    buff[..4].copy_from_slice(&[0x00, 0x00, 0x00, 0xa0]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 4, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;

    // (1) clean baseline
    let a: u64 = 0x1234_5679;
    buff[..3].copy_from_slice(&[0x76, 0xa5, 0x70]);
    pcie.mem_write(a, &buff, 3, 0, rid, SEND, gen_ecrc).await;
    vprint!("---> ERRSIG (clean) sent mem write {{76 a5 70}} to 0x{:08x}\n", a);
    pcie.mem_read(a, 1, post(&mut tag), rid, SEND, gen_ecrc, false).await;
    vprint!("---> ERRSIG (clean) sent mem read of 0x{:08x} (expect completion {{76}})\n", a);

    pcie.send_idle(200).await;

    // (2) LCRC corruption
    vprint!("---> ERRSIG arming one-shot LCRC corruption for next TLP (expect NAK + ERR_COR)\n");
    pcie.inject_next_tlp_lcrc_error();

    buff[..4].copy_from_slice(&[0xde, 0xad, 0xbe, 0xef]);
    pcie.mem_write(0xa000_0001, &buff, 4, 0, rid, SEND, gen_ecrc).await;
    vprint!("---> ERRSIG (corrupt) sent mem write with bad LCRC to 0xa0000001\n");

    pcie.send_idle(400).await;

    // (3) ECRC corruption
    vprint!("---> ERRSIG arming one-shot ECRC corruption for next TLP (expect ERR_NONFATAL, no NAK)\n");
    pcie.inject_next_tlp_ecrc_error();

    buff[..4].copy_from_slice(&[0xca, 0xfe, 0xba, 0xbe]);
    pcie.mem_write(0xa000_0010, &buff, 4, 0, rid, SEND, gen_ecrc).await;
    vprint!("---> ERRSIG (corrupt) sent mem write with bad ECRC to 0xa0000010\n");

    pcie.send_idle(400).await;

    // (4) post-error clean
    vprint!("---> ERRSIG post-error clean mem write/read (hooks disarmed)\n");
    buff[..3].copy_from_slice(&[0x11, 0x22, 0x33]);
    pcie.mem_write(a, &buff, 3, 0, rid, SEND, gen_ecrc).await;
    pcie.mem_read(a, 1, post(&mut tag), rid, SEND, gen_ecrc, false).await;

    pcie.send_idle(400).await;

    // (5) TX-side replay timer expiry
    vprint!("---> ERRSIG arming short REPLAY_TIMER on node 0 (expect TX-side ERR_COR)\n");
    pcie.enable_err_msgs();
    pcie.set_replay_timer(2);

    buff[..2].copy_from_slice(&[0x5a, 0xa5]);
    pcie.mem_write(0xa000_0020, &buff, 2, 0, rid, SEND, gen_ecrc).await;
    pcie.send_idle(400).await;

    pcie.set_replay_timer(0);
    pcie.disable_err_msgs();
    pcie.send_idle(200).await;

    vprint!("---> ERRSIG done: completions={} ERR_COR={} ERR_NONFATAL={}\n", cpl_cnt.get(), cor_cnt.get(), nf_cnt.get());

    port.stop(addr::PVH_FINISH);
}

/// `VUserMain1`.
pub async fn endpoint(port: Port, node: u32) {
    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_1
    pcie.initialise_pcie(Some(Box::new(move |pkt, status| {
        if pkt.seq != DLLP_SEQ_ID && i64::from(status) & PKT_STATUS_BAD_LCRC != 0 {
            vprint!("---> ERRSIG node 1 RECEIVED BAD-LCRC TLP seq {} (status=0x{:x}): corruption detected\n", pkt.seq, status);
        }
    })));
    port.vwrite(addr::LINK_STATE, 0, false).await;
    let interrupt = register_reset_irq(&port);
    pcie.pcie_seed(node);
    configure_type0_pcie_cfg(&mut pcie.e);
    pcie.configure_pcie(CONFIG_ENABLE_ERR_MSGS as i32, 1);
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
