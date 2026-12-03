// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The negatives of the MST 128b/132b rules (DP-T16 .. DP-T19), the DP++ dual-mode rules (DP-E1 .. DP-E7) and the revision gate (DP-Y1).

use dp::Rule;
use dp::aux::Req;
use dp::dual::*;
use dp::link::Link;
use dp::ml::SstCfg;
use dp::mst128::*;
use dp::rev::Rev;
use dp::sink::SinkCfg;
use dp::v128::{C, Cfg, ctl};
use std::collections::BTreeSet;

const MS: u64 = 1_000_000_000;

fn rules(c: &DmChk) -> BTreeSet<Rule> {
    c.viol.iter().map(|v| v.0).collect()
}

fn mrules(m: &Mst128) -> BTreeSet<Rule> {
    m.viol.iter().map(|v| v.0).collect()
}

pub fn neg(r: Rule) -> BTreeSet<Rule> {
    match r {
        Rule::AllocTable128 => {
            let mut m = Mst128::new();
            m.table_write(1, 0, 5);
            m.table_write(2, 4, 3);
            mrules(&m)
        }
        Rule::ActLlcp128 => {
            let mut m = Mst128::new();
            m.table_write(1, 0, 5);
            m.table_write(2, 5, 3);
            let t = table_of(&[(1, 0, 5), (2, 5, 3)]);
            let cfgs = vec![Cfg::default(); 2];
            m.frame(&link_frame(&t, true, &cfgs), 148_500_000, 48_000);
            m.frame(&link_frame(&t, true, &cfgs), 148_500_000, 48_000);
            mrules(&m)
        }
        Rule::VcpfFill128 => {
            let mut m = Mst128::new();
            m.table_write(1, 0, 5);
            m.table_write(2, 5, 3);
            let t = table_of(&[(1, 0, 5), (2, 5, 3)]);
            let cfgs = vec![Cfg::default(); 2];
            let mut f = link_frame(&t, true, &cfgs);
            let n = dp::v128::frame_cycles(&Cfg { shift: 8, ..Default::default() }).len();
            let mut k = 0;
            for (i, c) in f.iter_mut().enumerate().skip(4) {
                if t[(i - 4) % 64] == 2 {
                    if k >= n {
                        *c = C::Ctl(ctl::AVF);
                    }
                    k += 1;
                }
            }
            m.frame(&f, 148_500_000, 48_000);
            mrules(&m)
        }
        Rule::PbnSlots128 => {
            let mut m = Mst128::new();
            m.rate = 1;
            m.lanes = 4;
            m.alloc_pbn(400, 4);
            mrules(&m)
        }
        Rule::DmAdaptorId => {
            let mut c = DmChk::new(Some(Adaptor::Hdmi));
            let mut d = ID;
            d[3] ^= 1;
            c.id_read(0, true, &d);
            rules(&c)
        }
        Rule::DmRouting => {
            let mut c = DmChk::new(None);
            c.enables(1, true, true);
            rules(&c)
        }
        Rule::DmSinkHpd => {
            let mut c = DmChk::new(None);
            c.sink_hpd(1, true);
            rules(&c)
        }
        Rule::DmHdmiId => {
            let mut c = DmChk::new(Some(Adaptor::Hdmi));
            c.ca_det(0, ca_det_mv(true));
            c.mode(1, Mode::Hdmi);
            rules(&c)
        }
        Rule::DmSupply => {
            let mut c = DmChk::new(None);
            c.supply(0, Supply::DpPwr, 2969);
            rules(&c)
        }
        Rule::DmPinMap => {
            let mut c = DmChk::new(None);
            c.pin_map(0, [0, 1, 2, 3], [0, 1]);
            rules(&c)
        }
        Rule::DmTmdsClock => {
            let mut c = DmChk::new(Some(Adaptor::Hdmi));
            c.tmds_clock(0, 165_001);
            rules(&c)
        }
        Rule::DmPwrUser => {
            let mut c = DmChk::new(None);
            c.pwr_user(0, true, true, true);
            rules(&c)
        }
        Rule::FeatureNotInRevision => {
            let mut l = Link::new(SinkCfg::default(), SstCfg::default());
            l.chk.set_spec_rev(Rev::V11a);
            l.plug(100 * MS);
            l.aux(&Req::native_read(0, 16));
            l.aux(&Req::native_write(0x100, &[0x14]));
            l.finish();
            l.chk.rules()
        }
        _ => unreachable!("{r:?} is not a rule of this module"),
    }
}
