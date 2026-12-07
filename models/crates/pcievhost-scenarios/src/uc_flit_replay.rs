// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenario `usercodeFlitReplay` (Gen1 flit stream with a dropped flit, Nak and replay):
//! `verilog/test/usercodeFlitReplay/VUserMain0.cpp` (node 0) and `VUserMain1.c` (node 1).

use crate::common::{configure_type0_pcie_cfg, register_reset_irq, RST_DEASSERT_INT};
use crate::model::PcieModel;
use pcievhost::bus::addr;
use pcievhost::consts::*;
use pcievhost::exec::Port;
use pcievhost::types::DLLP_SEQ_ID;
use pcievhost::vprint;
use std::cell::Cell;
use std::rc::Rc;

/// `hdr_dw0`: Flit-mode TLP header DW0.
fn hdr_dw0(p: &mut [u8], type_: u8, len10: i32) {
    p[0] = type_;
    p[1] = 0;
    p[2] = ((len10 >> 8) & 3) as u8;
    p[3] = (len10 & 0xFF) as u8;
}

/// `VUserMain0`.
pub async fn host(port: Port, node: u32) {
    let mut pcie = PcieModel::new(port.clone());
    let rr = Rc::new(Cell::new(0i32));
    let gc = Rc::new(Cell::new(0i32));
    let un = Rc::new(Cell::new(0i32));
    let (rr2, gc2, un2) = (rr.clone(), gc.clone(), un.clone());
    pcie.initialise_pcie(Some(Box::new(move |pkt, status| {
        if pkt.seq == DLLP_SEQ_ID {
            return;
        }
        if status as i64 & PKT_STATUS_CPL_RRS != 0 {
            rr2.set(rr2.get() + 1);
            vprint!("---> CRS observed RRS Completion #{}\n", rr2.get());
        } else if status as i64 & PKT_STATUS_UNEXPECTED_CPL != 0 {
            un2.set(un2.get() + 1);
            vprint!("---> CRS observed Unexpected Completion #{}\n", un2.get());
        } else if pkt.byte_count != 0 {
            gc2.set(gc2.get() + 1);
            vprint!("---> CRS observed good Completion #{} ({} bytes)\n", gc2.get(), pkt.byte_count as i32);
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

    vprint!("---> FLITSTREAM link up (Gen1). Enabling flit-mode continuous stream.\n");
    pcie.configure_pcie(CONFIG_FLIT_STREAM as i32, 1);

    let mut t1 = [0u8; 64];
    let mut t2 = [0u8; 120];
    let mut t3 = [0u8; 400];
    hdr_dw0(&mut t1, 64, (64 - 12) / 4);
    for i in 12..64usize {
        t1[i] = 0xA0u8.wrapping_add(i as u8);
    }
    hdr_dw0(&mut t2, 64, (120 - 12) / 4);
    for i in 12..120usize {
        t2[i] = 0x37u32.wrapping_mul(i as u32 + 1) as u8;
    }
    hdr_dw0(&mut t3, 64, (400 - 12) / 4);
    for i in 12..400usize {
        t3[i] = (i as u32).wrapping_mul(7).wrapping_add(3) as u8;
    }

    vprint!("---> FLITSTREAM sending TLP #1 ({} bytes)\n", 64);
    pcie.flit_stream_send_tlp(&t1, 64).await;

    vprint!("---> FLITREPLAY arming drop of TLP #2's flit (expect gap -> Nak -> replay)\n");
    pcie.flit_drop_one();
    vprint!("---> FLITSTREAM sending TLP #2 ({} bytes)\n", 120);
    pcie.flit_stream_send_tlp(&t2, 120).await;

    vprint!("---> FLITSTREAM sending TLP #3 ({} bytes -- spans flits)\n", 400);
    pcie.flit_stream_send_tlp(&t3, 400).await;

    pcie.send_idle(1200).await;
    vprint!("---> FLITSTREAM done\n");
    port.stop(addr::PVH_FINISH);
}

/// `fs_expected`: rebuild the TLP the master sent as #idx.
fn fs_expected(idx: i32) -> Vec<u8> {
    let n: usize = match idx {
        1 => 64,
        2 => 120,
        3 => 400,
        _ => return Vec::new(),
    };
    let mut buf = vec![0u8; n];
    hdr_dw0(&mut buf, 64, (n as i32 - 12) / 4);
    for i in 12..n {
        buf[i] = match idx {
            1 => 0xA0u8.wrapping_add(i as u8),
            2 => 0x37u32.wrapping_mul(i as u32 + 1) as u8,
            _ => (i as u32).wrapping_mul(7).wrapping_add(3) as u8,
        };
    }
    buf
}

/// `VUserMain1`.
pub async fn endpoint(port: Port, node: u32) {
    let mut pcie = PcieModel::new(port.clone());
    pcie.initialise_pcie(Some(Box::new(|_pkt, _status| {})));
    port.vwrite(addr::LINK_STATE, 0, false).await;
    let interrupt = register_reset_irq(&port);
    pcie.pcie_seed(node);
    configure_type0_pcie_cfg(&mut pcie.e);

    pcie.configure_pcie(CONFIG_FLIT_STREAM as i32, 1);
    let count = Rc::new(Cell::new(0i32));
    pcie.register_flit_callback(Some(Box::new(move |tlp: &[u8]| {
        let len = tlp.len() as i32;
        count.set(count.get() + 1);
        let c = count.get();
        if c > 32 {
            if c == 33 {
                vprint!("---> FLITRX node 1 ***Error --- runaway recovery (>32 TLPs); deframer desync\n");
            }
            return;
        }
        let exp = fs_expected(c);
        if exp.len() as i32 == len && exp[..] == tlp[..] {
            vprint!("---> FLITRX node 1 TLP #{} BYTE-EXACT (len={})\n", c, len);
        } else {
            vprint!("---> FLITRX node 1 TLP #{} ***Error --- MISMATCH (got len={} exp len={})\n", c, len, exp.len() as i32);
        }
    })));
    pcie.configure_pcie(CONFIG_FLIT_DUP_NAK as i32, 1);

    loop {
        pcie.send_os(IDL as i32).await;
        if interrupt.get() != 0 {
            break;
        }
    }
    interrupt.set(interrupt.get() & !RST_DEASSERT_INT);

    pcie.e.init_link(16).await;
    pcie.e.init_fc().await;
    loop {
        pcie.send_idle(100).await;
    }
}
