// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A correct driver, controller and device raise nothing in any configuration of the session (every step group switched off in turn, the reduced
//! session of the SystemVerilog reference, both revisions, Normal and Advanced RPMB, several seeds): the configurations execute the polling, no
//! interrupt, no aggregation, no reset, no power and no queue paths of the driver and the controller, which the default session does not reach. The
//! oracle is the specification's own: a conforming model raises no rule (rule catalogue, `docs/ref/ufs/rules.md`).
mod common;
use common::*;
use ufs::desc::Rev;
use ufs::dev::{DevCfg, DevFault};
use ufs::drv::DrvFault;
use ufs::hci::HciFault;
use ufs::scen::Opts;

fn variants() -> Vec<(&'static str, Opts)> {
    let d = Opts::default();
    let bare = Opts { irq: false, ia: false, resets: false, tm: false, power: false, rpmb_ext: false, ah8: false, mcq: false, ..d.clone() };
    vec![
        ("default", d.clone()),
        ("no irq", Opts { irq: false, ..d.clone() }),
        ("no ia", Opts { ia: false, ..d.clone() }),
        ("no resets", Opts { resets: false, ..d.clone() }),
        ("no tm", Opts { tm: false, ..d.clone() }),
        ("no power", Opts { power: false, ..d.clone() }),
        ("no rpmb_ext", Opts { rpmb_ext: false, ..d.clone() }),
        ("no ah8", Opts { ah8: false, ..d.clone() }),
        ("no mcq", Opts { mcq: false, ..d.clone() }),
        ("min", Opts { min: true, ..d.clone() }),
        ("sv", Opts { sv: true, ..d.clone() }),
        ("sv min", Opts { sv: true, min: true, ..d.clone() }),
        ("bare", bare.clone()),
        ("bare irq", Opts { irq: true, ..bare.clone() }),
        ("only tm", Opts { tm: true, ..bare.clone() }),
        ("only power", Opts { power: true, ..bare.clone() }),
        ("only resets", Opts { resets: true, ..bare.clone() }),
        ("only mcq", Opts { mcq: true, ..bare.clone() }),
        ("only ah8", Opts { ah8: true, ..bare.clone() }),
        ("only ia", Opts { ia: true, ..bare.clone() }),
        ("only rpmb_ext", Opts { rpmb_ext: true, ..bare.clone() }),
        ("adv", Opts { rpmb_adv: true, ..d.clone() }),
        ("adv no ext", Opts { rpmb_adv: true, rpmb_ext: false, ..d.clone() }),
        ("adv bare", Opts { rpmb_adv: true, ..bare.clone() }),
    ]
}

#[test]
fn a_correct_session_raises_nothing_in_every_configuration() {
    for (name, o) in variants() {
        for rev in [Rev::V40, Rev::V31] {
            if rev == Rev::V31 && o.rpmb_adv {
                continue; // Advanced RPMB (EHS) is a UFS 4.0 feature: the 3.1 text has no EHS (UFS-U4)
            }
            for seed in [1u64, 2, 3] {
                let o = Opts { seed, ..o.clone() };
                let cfg = DevCfg { rev, rpmb_adv: o.rpmb_adv, ..DevCfg::default() };
                let r = run_cfg(cfg, DrvFault::None, DevFault::None, HciFault::None, &o);
                assert!(r.res.is_ok() && r.rules.is_empty(), "{name} {rev:?} seed {seed}: {}", dump(&r));
            }
        }
    }
}
