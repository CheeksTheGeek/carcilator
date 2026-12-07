// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenario `usercodeFlitErr` (Gen3 with flit mode): `verilog/test/usercodeFlitErr/VUserMain0.cpp` (node 0, root complex)
//! and `VUserMain1.c` (node 1, endpoint).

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
    // VUserInput_0: DLLPs freed; TLPs checked, payload dumped, freed
    let sb_cb = sb.clone();
    pcie.initialise_pcie(Some(Box::new(move |pkt, status| {
        if pkt.seq != DLLP_SEQ_ID {
            sb_cb.borrow_mut().completion(&pkt, status);
            if pkt.byte_count != 0 {
                let p = tlp_payload_idx(&pkt.data);
                vprint!("---> GEN3 completion payload ({} bytes):\n---> ", pkt.byte_count as i32);
                let n = pkt.byte_count as usize;
                let mut idx = 0usize;
                while idx < n {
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

    pcie.enable_flit_mode();
    pcie.init_link(16, TS_DATA_RATE_GEN3 as i32).await;
    pcie.init_fc().await;

    vprint!("---> GEN3 link up: starting transactions (128b/130b)\n");

    buff[..4].copy_from_slice(&[0x78, 0x56, 0x34, 0x12]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    buff[..4].copy_from_slice(&[0x00, 0x00, 0x00, 0xa0]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 4, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;

    let a: u64 = 0x1234_5679;
    buff[..3].copy_from_slice(&[0x76, 0xa5, 0x70]);
    // case A: correctable flit error
    pcie.inject_flit_errors(3);
    pcie.mem_write(a, &buff, 3, 0, rid, SEND, gen_ecrc).await;
    vprint!("---> GEN3 sent mem write {{76 a5 70}} (3-byte FEC-correctable error injected)\n");

    sb.borrow_mut().expect_read(tag, a, &buff, 1);
    pcie.mem_read(a, 1, post(&mut tag), rid, SEND, gen_ecrc, false).await;
    vprint!("---> GEN3 sent mem read of 0x{:08x} (expect completion {{76}})\n", a);

    for idx in 0..64usize {
        buff[idx] = (0x40 + idx) as PktData;
    }
    pcie.mem_write(0xa000_0001, &buff, 64, 0, rid, SEND, gen_ecrc).await;
    pcie.mem_read(0xa000_0001, 16, post(&mut tag), rid, SEND, gen_ecrc, false).await;

    buff[..4].copy_from_slice(&[0x00, 0xf0, 0xaa, 0x55]);
    pcie.cfg_write(0x30, &buff, 4, post(&mut tag), rid, SEND, gen_ecrc).await;
    pcie.cfg_read(0x30, 4, post(&mut tag), rid, SEND, gen_ecrc).await;

    // case B: uncorrectable flit error -> NAK -> replay
    pcie.inject_flit_errors(12);
    pcie.mem_write(0xa000_0041, &buff, 4, 0, rid, SEND, gen_ecrc).await;
    vprint!("---> GEN3 sent mem write (12-byte UNCORRECTABLE error -> expect NAK + replay)\n");

    pcie.send_idle(200).await;
    sb.borrow_mut().summary("usercodeFlitErr");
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
    pcie.configure_pcie(CONFIG_DATA_RATE_GEN3 as i32, 0);
    loop {
        pcie.send_os(IDL as i32).await;
        if interrupt.get() != 0 {
            break;
        }
    }
    interrupt.set(interrupt.get() & !RST_DEASSERT_INT);
    pcie.configure_pcie(CONFIG_ENABLE_FLIT_MODE as i32, 1);
    pcie.init_link(16, TS_DATA_RATE_GEN3 as i32).await;
    pcie.init_fc().await;
    loop {
        pcie.send_idle(100).await;
    }
}
