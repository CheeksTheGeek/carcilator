// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CXL.io: configuration-space model and checker. Clean enumeration of Type 1, 2 and 3 devices; the timed limits of Memory_Info_Valid (1 s) and PM initialisation
//! (100 ms) as at-limit pairs; register attribute behaviour.

mod common;

use common::ioneg::*;
use cxl::cfg::*;
use cxl::iochk::IoEv;

#[test]
fn clean_enumeration_of_every_device_type() {
    for ty in [DevType::Type1, DevType::Type2, DevType::Type3] {
        let mut h = Host::new(ty, CfgFaults::default());
        h.advance(10 * MS);
        h.enumerate();
        // exercise the register attributes too
        h.wr(OFF_DEV_DVSEC + dev::CTRL, (dev::CTL_CACHE_EN | dev::CTL_MEM_EN) as u32, 0x3);
        let c = h.rd(OFF_DEV_DVSEC + dev::CTRL) as u16;
        assert_eq!(c & (dev::CTL_CACHE_EN | dev::CTL_MEM_EN | dev::CTL_IO_EN), dev::CTL_CACHE_EN | dev::CTL_MEM_EN | dev::CTL_IO_EN);
        h.wr(OFF_DEV_DVSEC + dev::LOCK, 1, 0x3);
        h.wr(OFF_DEV_DVSEC + dev::CTRL, 0, 0x3);
        assert_eq!(h.rd(OFF_DEV_DVSEC + dev::CTRL) as u16 & (dev::CTL_CACHE_EN | dev::CTL_MEM_EN), dev::CTL_CACHE_EN | dev::CTL_MEM_EN, "locked");
        h.rd(OFF_DEV_DVSEC + dev::LOCK);
        h.wr(OFF_DEV_DVSEC + dev::CTRL2, (dev::C2_RESET | dev::C2_WB_INV) as u32, 0x3);
        let c2 = h.rd(OFF_DEV_DVSEC + dev::CTRL2) as u16;
        assert_eq!(c2 & (dev::C2_RESET | dev::C2_WB_INV), 0, "strobes read 0");
        h.cfg.cxl_reset_done();
        h.rd(OFF_DEV_DVSEC + dev::CTRL2);
        h.rd(OFF_DEV_DVSEC + dev::LOCK); // CXL Reset leaves CONFIG_LOCK set
        h.reset();
        assert_eq!(h.rd(OFF_DEV_DVSEC + dev::LOCK) & 1, 0, "Conventional Reset clears CONFIG_LOCK");
        h.cfg.set_negotiated(ty != DevType::Type3, true, ty != DevType::Type1, true);
        h.chk.feed(IoEv::Negotiated { cache: ty != DevType::Type3, io: true, mem: ty != DevType::Type1, vh68: true });
        h.rd(OFF_FLEX_DVSEC + flex::CTRL);
        assert!(h.chk.r.is_clean(), "{ty:?}: {:?}", h.chk.r.v);
        // BAR0 sizing
        h.wr(0x10, 0xFFFF_FFFF, 0xF);
        h.wr(0x14, 0xFFFF_FFFF, 0xF);
        assert_eq!(h.rd(0x10) & !0xF, !(0x2_0000u32 - 1));
        assert_eq!(h.rd(0x14), 0xFFFF_FFFF);
    }
}

#[test]
fn memory_info_valid_limit_pair() {
    // Memory_Info_Valid appears 1.0 s after reset deassertion (a model with the late fault shifted by the test): at exactly 1 s a clear bit passes, one ps later it does not
    for (dt, want) in [(1_000 * MS, vec![]), (1_000 * MS + 1, vec!["CXL-IO12"])] {
        // the device sets the bit 2 s after reset
        let mut h = Host::new(DevType::Type3, CfgFaults { info_valid_late: true, ..CfgFaults::default() });
        h.t = T0 + dt;
        h.enumerate();
        assert_eq!(ids(&h), want, "read at {dt} ps");
    }
}

#[test]
fn pm_init_limit_pair() {
    for (dt, want) in [(100 * MS, vec![]), (100 * MS + 1, vec!["CXL-IO13"])] {
        let mut h = Host::new(DevType::Type2, CfgFaults { pm_init_late: true, ..CfgFaults::default() });
        h.advance(MS);
        h.enumerate();
        h.cfg.link_up(h.t);
        h.chk.feed(IoEv::LinkUp);
        h.advance(dt);
        h.rd(OFF_DEV_DVSEC + dev::CTRL2);
        assert_eq!(ids(&h), want, "read {dt} ps after link-up");
    }
}
