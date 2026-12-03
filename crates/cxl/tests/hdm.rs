// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! HDM decoders: interleave arithmetic (every way count and granularity), the commit flow, a clean programming sequence, the 10 ms commit limit as a pair, and the
//! mailbox Identify command.

mod common;

use common::hdmneg::*;
use cxl::hdm::*;

#[test]
fn interleave_is_a_bijection_for_every_way_count_and_granularity() {
    for ways in [1u64, 2, 3, 4, 6, 8, 12, 16] {
        for ig in 0..=6u32 {
            let gran = 256u64 << ig;
            let base = 0x1000_0000u64;
            // 64 chunks per way, every HPA byte of a window is owned by exactly one set position, DPAs of one position are dense and increasing
            let total = ways * 64 * gran;
            let mut next = vec![0u64; ways as usize];
            let mut hpa = base;
            while hpa < base + total {
                let mut owners = 0;
                for isp in 0..ways {
                    if let Some(dpa) = hpa_to_dpa(hpa, base, ig, ways, isp, 0) {
                        owners += 1;
                        assert_eq!(dpa, next[isp as usize], "ways {ways} ig {ig} hpa {hpa:#x} isp {isp}");
                        next[isp as usize] += 1;
                    }
                }
                assert_eq!(owners, 1);
                hpa += 1;
                if hpa - base > 4 * gran * ways {
                    break;
                }
            }
        }
    }
    // a worked example: 4-way at 1 KB (IG 2), HPA 16 TB + 5 KB + 0x34: chunk 5 -> position 1, DPA chunk 1
    let base = 16u64 << 40;
    assert_eq!(hpa_to_dpa(base + 5 * 1024 + 0x34, base, 2, 4, 1, 0), Some(1024 + 0x34));
    assert_eq!(hpa_to_dpa(base + 5 * 1024 + 0x34, base, 2, 4, 0, 0), None);
    // 3-way
    assert_eq!(hpa_to_dpa(base + 7 * 256 + 9, base, 0, 3, 1, 0), Some(2 * 256 + 9));
}

#[test]
fn clean_programming_and_decode() {
    let mut h = H::new(HdmFaults::default());
    h.walk(true);
    h.enable();
    // decoder 0: 4-way at 1 KB, position 2; decoder 1: 3-way at 512 B, position 0, behind it; Lock On Commit for both
    h.program(0, 0x1000_0000, 0x4000_0000, 2, 2, 2, true);
    h.t += MS;
    let c0 = h.read_back(0);
    assert!(c0 & C_COMMITTED != 0 && c0 & C_ERR == 0);
    h.program(1, 0x5000_0000, 0x3000_0000, 1, 8, 0, true);
    h.t += MS;
    let c1 = h.read_back(1);
    assert!(c1 & C_COMMITTED != 0);
    for hpa in [0x1000_0000u64 + 2 * 1024 + 7, 0x1000_0000 + 6 * 1024, 0x5000_0000 + 3 * 512 + 1, 0x1000_0000, 0x9000_0000, 0x5000_0000 + 512] {
        h.access(hpa, false, Some((true, false, true)));
    }
    // a decoder of size 0 committed does not decode
    h.program(2, 0x8000_0000, 0, 0, 0, 0, true);
    h.t += MS;
    h.read_back(2);
    h.access(0x8000_0000, true, Some((true, false, true)));
    // Poison On Decode Error Enable: reads of undecoded addresses are poisoned
    h.wr(HDM_BASE + 4, 3);
    h.access(0x9000_0000, false, Some((false, true, true)));
    assert!(h.chk.r.is_clean(), "{:?}", h.chk.r.v);
    // a failing consistency check: decoder 3 below decoder 2's limit with Lock On Commit: Error Not Committed
    h.program(3, 0x2000_0000, 0x1000_0000, 0, 0, 0, true);
    h.t += MS;
    let c3 = h.read_back(3);
    assert!(c3 & C_COMMITTED == 0 && c3 & C_ERR != 0);
    assert!(h.chk.r.is_clean(), "{:?}", h.chk.r.v);
}

#[test]
fn legal_flows_reach_every_check() {
    // CXL-DV5: a decoder committed with Lock On Commit reads back unchanged on every read
    let mut h = H::new(HdmFaults::default());
    h.walk(true);
    h.enable();
    h.program(0, 0x1000_0000, 0x1000_0000, 0, 0, 0, true);
    h.t += MS;
    let a = h.read_back(0);
    let b = h.read_back(0);
    assert_eq!(a, b);
    // a write to a locked decoder is ignored: the next read is unchanged
    h.wr(H::dec_off(0, 0x00), 0x4000_0000);
    assert_eq!(h.read_back(0), a);
    // CXL-DV9: an illegal Interleave Ways encoding is not committed (Error Not Committed)
    h.program(1, 0x2000_0000, 0x1000_0000, 0, 5, 0, false);
    h.t += MS;
    let c = h.read_back(1);
    assert!(c & C_COMMITTED == 0 && c & C_ERR != 0);
    // CXL-DV16: the mailbox reports the memory device command set
    let v = h.regs.dev_read32(MBOX_BASE);
    h.chk.feed(HdmEv::DevRd(MBOX_BASE, v));
    assert!(h.chk.r.is_clean(), "{:?}", h.chk.r.v);
}

#[test]
fn commit_time_limit_pair() {
    // the device completes the commit exactly 12 ms after the write (late fault): a read at 10 ms passes, one ps later fails
    for (dt, want) in [(10 * MS, vec![]), (10 * MS + 1, vec!["CXL-DV4"])] {
        let mut h = H::new(HdmFaults { commit_late: true, ..HdmFaults::default() });
        h.walk(true);
        let t0 = h.t;
        h.program(0, 0x1000_0000, 0x1000_0000, 0, 0, 0, false);
        h.t = t0 + dt;
        h.read_back(0);
        assert_eq!(h.chk.r.ids(), want, "read {dt} ps after the Commit write");
    }
}

#[test]
fn mailbox_identify_memory_device() {
    let mut regs = CompRegs::new(4, HdmFaults::default());
    let cap = regs.dev_read32(MBOX_BASE);
    assert_eq!((cap >> 19) & 7, 1);
    regs.dev_write32(MBOX_BASE + 8, 0x4000);
    regs.dev_write32(MBOX_BASE + 4, 1);
    assert_eq!(regs.dev_read32(MBOX_BASE + 4) & 1, 0, "doorbell cleared");
    assert_eq!(regs.dev_read32(MBOX_BASE + 0x14), 0, "return code Success");
    let lo = regs.dev_read32(MBOX_PAYLOAD + 16);
    assert_eq!(lo as u64, regs.capacity / (256 << 20));
    regs.dev_write32(MBOX_BASE + 8, 0x1234);
    regs.dev_write32(MBOX_BASE + 4, 1);
    assert_eq!(regs.dev_read32(MBOX_BASE + 0x14), 3, "Unsupported");
}

#[test]
fn device_types_clean() {
    use cxl::msg::Kind::*;
    for (ty, ok_kinds, hdm) in [(1u8, vec![D2hReq, H2dRsp], false), (2, vec![D2hReq, M2sReq, S2mDrs], true), (3, vec![M2sRwd, S2mNdr, S2mBisnp], true)] {
        let mut h = H::new(HdmFaults { no_hdm_capability: !hdm, ..HdmFaults::default() });
        h.chk.dev_type = ty;
        h.walk(false);
        for k in ok_kinds {
            h.chk.feed(HdmEv::Proto(k));
        }
        assert!(h.chk.r.is_clean(), "type {ty}: {:?}", h.chk.r.v);
    }
}
