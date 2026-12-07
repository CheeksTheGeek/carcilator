// SPDX-License-Identifier: GPL-3.0-or-later
//! Scenario `usercodeEnum`: `verilog/test/usercodeEnum/VUserMain0.cpp` (node 0, host) and `VUserMain1.c` (node 1, endpoint).
//! The host enumerates the endpoint: reads the common header, sizes and programs the BARs, then walks the capability list.

use crate::common::{configure_type0_pcie_cfg_bars, register_reset_irq, tlp_payload_idx, RST_DEASSERT_INT};
use crate::model::PcieModel;
use pcievhost::bus::addr;
use pcievhost::consts::*;
use pcievhost::exec::Port;
use pcievhost::types::{DLLP_SEQ_ID, PktData};
use pcievhost::vprint;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const SEND: bool = false;

/// `GetNextTag`: increment tag modulo 32.
fn next_tag(t: &mut i32) {
    *t = (*t + 1) % 32;
}

/// `WordToBuf`: little-endian 32-bit word into `buff[0..4]`.
fn word_to_buf(buff: &mut [PktData], w: u32) {
    for i in 0..4 {
        buff[i] = ((w >> (8 * i)) & 0xff) as PktData;
    }
}

/// Input buffer shared with the input callback (`ipbuf` / `ip_byte_count`).
struct Ip {
    buf: RefCell<Vec<u8>>,
    count: Cell<i32>,
}

impl Ip {
    fn u8_at(&self, i: usize) -> u8 {
        self.buf.borrow()[i]
    }
    fn u16_at(&self, i: usize) -> u16 {
        let b = self.buf.borrow();
        u16::from_le_bytes([b[2 * i], b[2 * i + 1]])
    }
    fn u32_at(&self, i: usize) -> u32 {
        let b = self.buf.borrow();
        u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]])
    }
}

/// `WaitForInput`: idle until `ip_byte_count` is non-zero, then clear it.
async fn wait_for_input(pcie: &mut PcieModel, ip: &Ip) {
    while ip.count.get() == 0 {
        pcie.send_idle(1).await;
    }
    ip.count.set(0);
}

/// `VUserMain0`.
pub async fn host(port: Port, node: u32) {
    let mut buff: Vec<PktData> = vec![0; 4096];
    let rid = node + 1;
    let mut tag = 0i32;
    let mut baraddr = [0u32; 6];
    let mut errors = 0i32;

    let ip = Rc::new(Ip { buf: RefCell::new(vec![0u8; 4096]), count: Cell::new(0) });

    let mut pcie = PcieModel::new(port.clone());
    // VUserInput_0: copy completion payload to ipbuf, set ip_byte_count
    let ip_cb = ip.clone();
    pcie.initialise_pcie(Some(Box::new(move |pkt, _status| {
        if pkt.seq == DLLP_SEQ_ID {
            return;
        }
        if pkt.byte_count != 0 {
            let p = tlp_payload_idx(&pkt.data);
            let mut b = ip_cb.buf.borrow_mut();
            for idx in 0..pkt.byte_count as usize {
                b[idx] = (pkt.at(p + idx) & 0xff) as u8;
            }
            ip_cb.count.set(pkt.byte_count as i32);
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

    // ---- Inspect Common space and configure BARs ----
    pcie.cfg_read(CFG_VENDOR_ID_OFFSET as u64, 2, tag, rid, SEND, false).await;
    next_tag(&mut tag);
    wait_for_input(&mut pcie, &ip).await;
    vprint!("===> Vendor ID read back 0x{:04x}\n", ip.u16_at(0));

    pcie.cfg_read(CFG_DEVICE_ID_OFFSET as u64, 2, tag, rid, SEND, false).await;
    next_tag(&mut tag);
    wait_for_input(&mut pcie, &ip).await;
    vprint!("===> Device ID read back 0x{:04x}\n", ip.u16_at(1));

    pcie.cfg_read(CFG_REVISION_ID_OFFSET as u64, 1, tag, rid, SEND, false).await;
    next_tag(&mut tag);
    wait_for_input(&mut pcie, &ip).await;
    vprint!("===> Revision ID read back 0x{:02x}\n", ip.u8_at(0));
    vprint!(
        "===> Class code read back class=0x{:02x} subclass=0x{:02x} progif=0x{:02x}\n",
        ip.u8_at(3),
        ip.u8_at(2),
        ip.u8_at(1)
    );

    pcie.cfg_read(CFG_HEADER_TYPE_OFFSET as u64, 1, tag, rid, SEND, false).await;
    next_tag(&mut tag);
    wait_for_input(&mut pcie, &ip).await;
    vprint!("===> Revision ID read back 0x{:02x}\n", ip.u8_at(2));

    pcie.cfg_read(CFG_STATUS_OFFSET as u64, 2, tag, rid, SEND, false).await;
    next_tag(&mut tag);
    wait_for_input(&mut pcie, &ip).await;
    vprint!("===> Status read back 0x{:04x}\n", ip.u16_at(1));

    pcie.cfg_read(CFG_HEADER_TYPE_OFFSET as u64, 2, tag, rid, SEND, false).await;
    next_tag(&mut tag);
    wait_for_input(&mut pcie, &ip).await;
    vprint!("===> Header type read back 0x{:02x}\n", ip.u8_at(2));

    // Inspect BARs
    word_to_buf(&mut buff, 0xffff_ffff);
    let mut bidx = 0usize;
    while bidx < 6 {
        vprint!("===> BAR{} writing 0x{:08x}\n", bidx, 0xffff_ffffu32);
        pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + (bidx as u64) * 4, &buff, 4, tag, rid, SEND, false).await;
        next_tag(&mut tag);
        pcie.cfg_read(CFG_BAR_HDR_OFFSET as u64 + (bidx as u64) * 4, 4, tag, rid, SEND, false).await;
        next_tag(&mut tag);

        wait_for_input(&mut pcie, &ip).await;
        baraddr[bidx] = ip.u32_at(0);

        // If a 64-bit address, write and read back next BAR
        if ((baraddr[bidx] & CFG_BAR_LOCATABLE_MASK as u32) >> CFG_BAR_LOCATABLE_BIT_POS) == CFG_BAR_LOCATABLE_64_BIT as u32 {
            bidx += 1;
            vprint!("===> BAR{} writing 0x{:08x}\n", bidx, 0xffff_ffffu32);
            pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + (bidx as u64) * 4, &buff, 4, tag, rid, SEND, false).await;
            next_tag(&mut tag);
            pcie.cfg_read(CFG_BAR_HDR_OFFSET as u64 + (bidx as u64) * 4, 4, tag, rid, SEND, false).await;
            next_tag(&mut tag);

            wait_for_input(&mut pcie, &ip).await;
            baraddr[bidx] = ip.u32_at(0);

            let bar64 = u64::from(baraddr[bidx - 1]) | (u64::from(baraddr[bidx]) << 32);
            vprint!(
                "===> BAR{} read back 0x{:016x} = {} Mbytes\n",
                bidx - 1,
                bar64,
                (!(bar64 & !0xfu64)).wrapping_add(1) >> 20
            );
        } else {
            vprint!(
                "===> BAR{} read back 0x{:08x} = {} bytes\n",
                bidx,
                baraddr[bidx],
                (!(baraddr[bidx] & !0xfu32)).wrapping_add(1) as i32
            );
        }
        bidx += 1;
    }

    // BAR0
    baraddr[0] = 0x2a78_4000;
    word_to_buf(&mut buff, baraddr[0]);
    vprint!("===> BAR0 writing 0x{:08x}\n", baraddr[0]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64, &buff, 4, tag, rid, SEND, false).await;
    next_tag(&mut tag);

    // BAR1
    baraddr[1] = 0x7e09_ac00;
    word_to_buf(&mut buff, baraddr[1]);
    vprint!("===> BAR1 writing 0x{:08x}\n", baraddr[1]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 4, &buff, 4, tag, rid, SEND, false).await;
    next_tag(&mut tag);

    // BAR2/3
    let bar64: u64 = 0x07ff_f8a6_0000_0000; // C: 0x7fff8a600000000ULL
    baraddr[2] = (bar64 & 0xffff_ffff) as u32;
    baraddr[3] = ((bar64 >> 32) & 0xffff_ffff) as u32;

    word_to_buf(&mut buff, baraddr[2]);
    vprint!("===> BAR2 writing 0x{:08x}\n", baraddr[2]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 8, &buff, 4, tag, rid, SEND, false).await;
    next_tag(&mut tag);
    word_to_buf(&mut buff, baraddr[3]);
    vprint!("===> BAR3 writing 0x{:08x}\n", baraddr[3]);
    pcie.cfg_write(CFG_BAR_HDR_OFFSET as u64 + 12, &buff, 4, tag, rid, SEND, false).await;
    next_tag(&mut tag);

    // Check BAR0..BAR3
    for (n, off) in [(0usize, 0u64), (1, 4), (2, 8), (3, 12)] {
        pcie.cfg_read(CFG_BAR_HDR_OFFSET as u64 + off, 4, tag, rid, SEND, false).await;
        next_tag(&mut tag);
        wait_for_input(&mut pcie, &ip).await;
        let got = ip.u32_at(0);
        // BAR3 is compared unmasked in C
        let cmp = if n == 3 { got } else { got & !0xfu32 };
        if cmp == baraddr[n] {
            vprint!("===> BAR{} read back 0x{:08x}\n", n, got);
        } else {
            vprint!("**** ERROR: unexpected BAR{} value. Got 0x{:08x}, expected 0x{:08x}\n", n, cmp, baraddr[n]);
            errors += 1;
        }
    }

    // ---- Walk through the capabilities ----
    pcie.cfg_read(CFG_CAPABILITIES_PTR_OFFSET as u64, 4, tag, rid, SEND, false).await;
    next_tag(&mut tag);
    wait_for_input(&mut pcie, &ip).await;
    let mut next_cap_ptr = u32::from(ip.u8_at(0));

    loop {
        if next_cap_ptr != 0 {
            let this_cap = next_cap_ptr;

            pcie.cfg_read(u64::from(this_cap), 4, tag, rid, SEND, false).await;
            next_tag(&mut tag);
            wait_for_input(&mut pcie, &ip).await;
            let cap_id = u32::from(ip.u8_at(0));
            next_cap_ptr = u32::from(ip.u8_at(1));

            let (name, size) = match cap_id {
                x if x == PWRMGMTCAPTYPE as u32 => ("Power Mangement", CFG_PWR_MGMT_CAPS_SIZE_BYTES as u32),
                x if x == MSICAPTYPE as u32 => ("MSI", CFG_MSI_CAPS_SIZE_BYTES as u32),
                x if x == PCIECAPTYPE as u32 => ("PCIe", CFG_PCIE_CAPS_SIZE_BYTES as u32),
                _ => ("", 0),
            };
            if size != 0 {
                vprint!("===> Found {} capability\n", name);
                vprint!("    0x{:08x}\n", ip.u32_at(0));
                let mut idx = 4u32;
                while idx < size {
                    pcie.cfg_read(u64::from(this_cap + idx), 4, tag, rid, SEND, false).await;
                    next_tag(&mut tag);
                    wait_for_input(&mut pcie, &ip).await;
                    vprint!("    0x{:08x}\n", ip.u32_at(0));
                    idx += 4;
                }
            } else {
                vprint!("****ERROR: Unknown/unsupported capability\n");
                errors += 1;
            }
        }
        if next_cap_ptr == 0 {
            break;
        }
    }

    if errors != 0 {
        vprint!("\nSCOREBOARD: FAIL (usercodeEnum: {} enumeration error(s))\n\n", errors);
    } else {
        vprint!("\nSCOREBOARD: PASS (usercodeEnum: BAR readback + capability walk verified)\n\n");
    }

    pcie.send_idle(100).await;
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
    configure_type0_pcie_cfg_bars(&mut pcie.e, true);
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
