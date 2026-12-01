// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Router Operations (USB4 8.3.1): the Opcode in ROUTER_CS_26, Metadata in ROUTER_CS_25, Data in ROUTER_CS_9..24; the Router executes when Operation Valid goes 0 -> 1,
//! writes completion Metadata / Data, sets Operation Not Supported and Status, clears Operation Valid and sends a ROP_CMPLT Notification (8.3.1). The ECNs "Converting NVM
//! Router Operation to Optional" (a Router without NVM answers Operation Not Supported) and "Reset Router Operation Index" (the Get PCIe Downstream Entry Mapping and Get Connectors
//! Information index restarts at 0 on every transition to Enumerated) are implemented here.

use crate::cfg::*;
use crate::ctrl::ev;
use crate::router::{Rstate, Router};

pub const OP_QUERY_DP: u16 = 0x10;
pub const OP_ALLOC_DP: u16 = 0x11;
pub const OP_DEALLOC_DP: u16 = 0x12;
pub const OP_CONNECT_DPOUT: u16 = 0x13;
pub const OP_NVM_WRITE: u16 = 0x20;
pub const OP_NVM_AUTH: u16 = 0x21;
pub const OP_NVM_READ: u16 = 0x22;
pub const OP_NVM_SET_OFFSET: u16 = 0x23;
pub const OP_DROM_READ: u16 = 0x24;
pub const OP_NVM_SECTOR: u16 = 0x25;
pub const OP_PCIE_DS_ENTRY: u16 = 0x30;
pub const OP_GET_CAPS: u16 = 0x31;
pub const OP_SET_CAPS: u16 = 0x32;
pub const OP_BUF_ALLOC: u16 = 0x33;
pub const OP_BLOCK_SB: u16 = 0x34;
pub const OP_UNBLOCK_SB: u16 = 0x35;
pub const OP_CONTAINER_ID: u16 = 0x36;
pub const OP_CONNECTORS: u16 = 0x37;

/// Capability indices of Get / Set Capabilities (Table 8-51 with the Notification Retry Limit ECN).
pub const CAP_HOT_PLUG_FAILURE: u8 = 1;
pub const CAP_SEQ_BIT: u8 = 2;
pub const CAP_BUF_PER_PORT: u8 = 3;
pub const CAP_RETRY_LIMIT: u8 = 4;
pub const CAP_CLX_TOLERANCE: u8 = 5;
/// Highest capability index this model reports (Max Capability Index).
pub const MAX_CAP_INDEX: u8 = 5;

/// Status values (the Status field, bits 29:24 of ROUTER_CS_26).
pub const ST_OK: u32 = 0;
pub const ST_FAIL: u32 = 1;

/// NVM sector size in bytes this model reports (Get NVM Sector Size, "defined here").
pub const NVM_SECTOR: u32 = 0x1000;

impl Router {
    /// The Opcode field.
    pub fn opcode(&self) -> u16 {
        (self.cs.peek(rtr::OPCODE) & 0xffff) as u16
    }

    fn data(&self, i: usize) -> u32 {
        self.cs.peek(rtr::DATA0 + i)
    }

    fn set_data(&mut self, i: usize, v: u32) {
        self.cs.regs[rtr::DATA0 + i] = v;
    }

    fn set_meta(&mut self, v: u32) {
        self.cs.regs[rtr::METADATA] = v;
    }

    fn meta(&self) -> u32 {
        self.cs.peek(rtr::METADATA)
    }

    fn finish_op(&mut self, supported: bool, status: u32) {
        let mut v = self.cs.regs[rtr::OPCODE] & 0xffff;
        if !supported {
            v |= rtr::ONS;
        } else {
            v |= (status & 0x3f) << 24;
        }
        // Operation Valid back to 0 (8.3.1 step 5), then ROP_CMPLT with Event Info 00h (step 6)
        self.cs.regs[rtr::OPCODE] = v & !rtr::OV;
        self.notify(ev::ROP_CMPLT, 0);
    }

    /// Execute the Router Operation in ROUTER_CS_26.
    pub(crate) fn exec_op(&mut self) {
        let op = self.opcode();
        // Router Operation fields restart: ONS and Status are rewritten by the Router
        self.cs.regs[rtr::OPCODE] &= 0xffff | rtr::OV;
        let host = self.spec.host;
        match op {
            OP_QUERY_DP | OP_ALLOC_DP | OP_DEALLOC_DP => {
                if self.spec.dp_in == 0 {
                    return self.finish_op(false, 0);
                }
                let n = (self.meta() & 0x3f) as u8;
                let is_in = self.adapters.get(n as usize).is_some_and(|a| a.kind == Kind::DpIn);
                let st = match op {
                    OP_QUERY_DP => {
                        // available: a DP IN Adapter that has no resource allocated and a DP source plugged (adapter link_up models the source)
                        if is_in && self.dp_alloc[n as usize] == 0 && self.adapters[n as usize].link_up { ST_OK } else { ST_FAIL }
                    }
                    OP_ALLOC_DP => {
                        if is_in && (self.dp_alloc[n as usize] == 1 || self.adapters[n as usize].link_up) {
                            self.dp_alloc[n as usize] = 1;
                            ST_OK
                        } else {
                            ST_FAIL
                        }
                    }
                    _ => {
                        if is_in {
                            self.dp_alloc[n as usize] = 0;
                            ST_OK
                        } else {
                            ST_FAIL
                        }
                    }
                };
                self.finish_op(true, st);
            }
            OP_CONNECT_DPOUT => {
                if host || self.spec.dp_out == 0 {
                    return self.finish_op(false, 0);
                }
                let m = self.meta();
                let (n, connect, conn) = ((m & 0x3f) as u8, (m >> 7) & 1 == 1, ((m >> 8) & 0xf) as u8);
                let ok = self.adapters.get(n as usize).is_some_and(|a| matches!(a.kind, Kind::DpOut | Kind::DpOutAux)) && conn < self.spec.dp_out.max(1);
                if ok {
                    self.dp_conn.retain(|(a, _)| *a != n);
                    if connect {
                        self.dp_conn.push((n, conn));
                    }
                }
                self.finish_op(true, if ok { ST_OK } else { ST_FAIL });
            }
            OP_NVM_SET_OFFSET | OP_NVM_WRITE | OP_NVM_AUTH | OP_NVM_READ | OP_NVM_SECTOR => self.nvm_op(op),
            OP_DROM_READ => {
                if self.drom.is_empty() {
                    return self.finish_op(false, 0);
                }
                let m = self.meta();
                let (addr, n) = (((m >> 2) & 0x1fff) as usize, ((m >> 15) & 0x1f) as usize);
                // a read that starts inside the DROM and runs past its end returns zeros for the missing bytes ("defined here"); one that starts beyond it fails
                if n == 0 || n > 16 || addr * 4 >= self.drom.len() {
                    return self.finish_op(true, ST_FAIL);
                }
                for i in 0..n {
                    let o = (addr + i) * 4;
                    let mut b = [0u8; 4];
                    for (k, x) in b.iter_mut().enumerate() {
                        *x = self.drom.get(o + k).copied().unwrap_or(0);
                    }
                    self.set_data(i, u32::from_le_bytes(b));
                }
                self.finish_op(true, ST_OK);
            }
            OP_PCIE_DS_ENTRY => {
                if !self.spec.pcie {
                    return self.finish_op(false, 0);
                }
                let downs: Vec<u8> = self.adapters.iter().filter(|a| a.kind == Kind::PcieDown).map(|a| a.number).collect();
                if downs.is_empty() {
                    return self.finish_op(true, ST_FAIL);
                }
                // ECN "Reset Router Operation Index": the index restarts at 0 after the transition to Enumerated and wraps after the last entry
                let idx = self.op_idx_pcie % downs.len();
                self.op_idx_pcie = (idx + 1) % downs.len();
                self.set_meta(downs.len() as u32 | ((idx as u32) << 8));
                self.set_data(0, (downs[idx] as u32) << 1);
                self.set_data(1, 0);
                self.finish_op(true, ST_OK);
            }
            OP_GET_CAPS => {
                let idx = (self.meta() & 0xff) as u8;
                if idx > MAX_CAP_INDEX {
                    return self.finish_op(true, ST_FAIL);
                }
                let sup = |i: u8| i >= 1 && i <= CAP_RETRY_LIMIT;
                if idx == 0 {
                    for dw in 0..16 {
                        self.set_data(dw, 0);
                    }
                    for i in 1..=MAX_CAP_INDEX {
                        let (dw, bit) = ((i / 16) as usize, 2 * (i % 16) as u32);
                        let v = (sup(i) as u32) | ((self.caps_enabled[i as usize] as u32) << 1);
                        let cur = self.data(dw);
                        self.set_data(dw, cur | (v << bit));
                    }
                    self.set_meta(MAX_CAP_INDEX as u32);
                } else {
                    let s = sup(idx) as u32;
                    let e = (self.caps_enabled[idx as usize] && sup(idx)) as u32;
                    self.set_meta(MAX_CAP_INDEX as u32 | ((idx as u32) << 8) | (s << 30) | (e << 31));
                    if idx == CAP_RETRY_LIMIT {
                        self.set_data(0, self.retry_limit as u32);
                    }
                }
                self.finish_op(true, ST_OK);
            }
            OP_SET_CAPS => {
                let m = self.meta();
                let (idx, en) = ((m & 0xff) as u8, (m >> 8) & 1 == 1);
                if idx == 0 || idx > CAP_RETRY_LIMIT {
                    return self.finish_op(true, ST_FAIL);
                }
                self.caps_enabled[idx as usize] = en;
                if idx == CAP_RETRY_LIMIT {
                    self.retry_limit = (self.data(0) & 0xff) as u8;
                }
                self.finish_op(true, ST_OK);
            }
            OP_BUF_ALLOC => {
                // Table 8-58: Parameter Index in 15:0, Requested Buffer Allocation in 31:16
                let mut params: Vec<(u16, u16)> = vec![];
                if self.spec.usb3 {
                    params.push((1, 8));
                }
                if self.spec.dp_in > 0 || self.spec.dp_out > 0 || self.spec.dfp > 0 {
                    params.push((2, 1));
                    params.push((3, 4));
                }
                if self.spec.pcie {
                    params.push((4, 8));
                }
                if host {
                    params.push((5, 8));
                }
                for (i, (p, n)) in params.iter().enumerate() {
                    self.set_data(i, *p as u32 | ((*n as u32) << 16));
                }
                let lane = if self.caps_enabled[CAP_BUF_PER_PORT as usize] { (self.meta() & 0x3f) as u32 } else { 0 };
                self.set_meta(params.len() as u32 | (lane << 8));
                self.finish_op(true, ST_OK);
            }
            OP_BLOCK_SB | OP_UNBLOCK_SB => {
                self.block_sb = op == OP_BLOCK_SB;
                self.finish_op(true, ST_OK);
            }
            OP_CONTAINER_ID => {
                if host {
                    return self.finish_op(false, 0);
                }
                let u = self.spec.uuid;
                self.set_data(0, u as u32);
                self.set_data(1, (u >> 32) as u32);
                self.set_data(2, !(u as u32));
                self.set_data(3, !((u >> 32) as u32));
                self.finish_op(true, ST_OK);
            }
            OP_CONNECTORS => {
                if host || self.spec.dp_out == 0 {
                    return self.finish_op(false, 0);
                }
                let n = self.spec.dp_out as usize;
                let idx = self.op_idx_conn % n;
                self.op_idx_conn = (idx + 1) % n;
                let conn = self.dp_conn.iter().find(|(_, c)| *c as usize == idx).map(|(a, _)| *a);
                self.set_meta(n as u32 | ((idx as u32) << 8));
                self.set_data(0, (idx as u32 & 0xf) | ((conn.is_some() as u32) << 6) | (1 << 8) | ((conn.unwrap_or(0) as u32) << 16));
                self.set_data(1, !0);
                self.set_data(2, 0);
                self.finish_op(true, ST_OK);
            }
            _ => self.finish_op(false, 0),
        }
    }

    fn nvm_op(&mut self, op: u16) {
        // ECN "Converting NVM Router Operation to Optional": a Router without NVM does not support the operation
        if self.nvm.is_empty() {
            return self.finish_op(false, 0);
        }
        match op {
            OP_NVM_SET_OFFSET => {
                self.nvm_off = ((self.meta() >> 2) & 0x3f_ffff) as usize;
                self.finish_op(true, ST_OK);
            }
            OP_NVM_WRITE => {
                if self.nvm_off + 16 > self.nvm.len() {
                    return self.finish_op(true, ST_FAIL);
                }
                for i in 0..16 {
                    self.nvm[self.nvm_off + i] = self.data(i);
                }
                self.nvm_off += 16;
                self.finish_op(true, ST_OK);
            }
            OP_NVM_AUTH => self.finish_op(true, ST_OK),
            OP_NVM_READ => {
                let m = self.meta();
                let off = ((m >> 2) & 0x3f_ffff) as usize;
                let n = match (m >> 24) & 0xf {
                    0 => 16,
                    x => x as usize,
                };
                if off + n > self.nvm.len() {
                    return self.finish_op(true, ST_FAIL);
                }
                for i in 0..n {
                    self.set_data(i, self.nvm[off + i]);
                }
                self.finish_op(true, ST_OK);
            }
            _ => {
                self.set_meta(NVM_SECTOR);
                self.finish_op(true, ST_OK);
            }
        }
    }

    pub fn is_enumerated(&self) -> bool {
        self.state == Rstate::Enumerated
    }
}
