// SPDX-License-Identifier: GPL-3.0-or-later
//! The scenario programs: what `VUserMain0`/`VUserMain1` of each `verilog/test/usercode*` directory do, as `async` Rust
//! programs of the Rust pcieVhost. `program(name, node)` is what the Carcilator glue calls at `pvh_init`.

// The scenario ports keep the C's shape (PORTING.md section 7): indexed loops, `x % n != 0`, explicit range comparisons.
#![allow(clippy::needless_range_loop, clippy::manual_is_multiple_of, clippy::manual_range_contains)]

use pcievhost::exec::Port;
use std::future::Future;
use std::pin::Pin;

/// A node's program.
pub type Program = Pin<Box<dyn Future<Output = ()>>>;
/// Builds a node's program from its port.
pub type Make = Box<dyn FnOnce(Port) -> Program>;

mod smoke;
pub mod b2b;
pub mod common;
mod usercode;
mod uc_1k;
mod uc_aspm_l1;
mod uc_cpl_delay;
mod uc_cpl_timeout;
mod uc_cto_fault;
mod uc_crc_err;
mod uc_crs;
mod uc_dyn_rate;
mod uc_ecrc_err;
mod uc_enum;
mod uc_err_sig;
mod uc_flit;
mod uc_flit_asym;
mod uc_flit_big;
mod uc_flit_err;
mod uc_flit_replay;
mod uc_flit_stream;
mod uc_gen2;
mod uc_gen3;
mod uc_gen3rev;
mod uc_gen4;
mod uc_gen5;
mod uc_gen5_asym;
mod uc_gen6;
mod uc_gen6_degrade;
mod uc_gen6_pam4;
mod uc_gen7;
mod uc_gen7_degrade;
mod uc_gen7_flit;
mod uc_gen7_pam4;
pub mod uc_genrate;
mod uc_hot_reset;
mod uc_l0s;
mod uc_l2;
mod uc_len_err;
mod uc_link_disable;
mod uc_loopback;
mod uc_mod_ts;
mod uc_nak_discard;
mod uc_nullify;
mod uc_poison;
mod uc_replay_timer;
mod uc_retrain;
mod uc_seq_stall;
mod uc_seq_wrap;
mod uc_si;
mod uc_si_eq;
mod uc_si_margin;
mod uc_si_noise;
mod uc_tc_echo;
pub mod model;
mod model_si;

/// Every scenario name.
pub fn names() -> &'static [&'static str] {
    &[
        "smoke",
        "usercode",
        "usercode1k",
        "usercodeAspmL1",
        "usercodeCplDelay",
        "usercodeCplTimeout",
        "usercodeCrcErr",
        "usercodeCrs",
        "usercodeDynRate",
        "usercodeEcrcErr",
        "usercodeEnum",
        "usercodeErrSig",
        "usercodeFlit",
        "usercodeFlitAsym",
        "usercodeFlitBig",
        "usercodeFlitErr",
        "usercodeFlitReplay",
        "usercodeFlitStream",
        "usercodeGen2",
        "usercodeGen3",
        "usercodeGen3rev",
        "usercodeGen4",
        "usercodeGen5",
        "usercodeGen5Asym",
        "usercodeGen6",
        "usercodeGen6Degrade",
        "usercodeGen6Pam4",
        "usercodeGen7",
        "usercodeGen7Degrade",
        "usercodeGen7Flit",
        "usercodeGen7Pam4",
        "usercodeGen8",
        "usercodeGen8Degrade",
        "usercodeGen8DynRate",
        "usercodeGen8Mixed",
        "usercodeGen8Pam4",
        "usercodeHotReset",
        "usercodeL0s",
        "usercodeL2",
        "usercodeLenErr",
        "usercodeLinkDisable",
        "usercodeLoopback",
        "usercodeModTs",
        "usercodeNakDiscard",
        "usercodeNullify",
        "usercodePoison",
        "usercodeReplayTimer",
        "usercodeRetrain",
        "usercodeSeqStall",
        "usercodeSeqWrap",
        "usercodeSi",
        "usercodeSiEq",
        "usercodeSiMargin",
        "usercodeSiNoise",
        "usercodeTcEcho",
    ]
}

/// Node 0 runs `host` (`VUserMain0`), node 1 `endpoint` (`VUserMain1`).
fn two<H, E, HF, EF>(node: u32, host: H, endpoint: E) -> Make
where
    H: FnOnce(Port, u32) -> HF + 'static,
    E: FnOnce(Port, u32) -> EF + 'static,
    HF: Future<Output = ()> + 'static,
    EF: Future<Output = ()> + 'static,
{
    if node == 0 {
        Box::new(move |port| Box::pin(host(port, node)))
    } else {
        Box::new(move |port| Box::pin(endpoint(port, node)))
    }
}

/// The program of node `node` of a rate-parameterised closed loop (`uc_genrate`), with the options given (tests attach a
/// recorder through `Opts::rec`).
pub fn closed_loop(o: uc_genrate::Opts, node: u32) -> Make {
    if node == 0 {
        Box::new(move |port| Box::pin(uc_genrate::host(port, node, o)))
    } else {
        Box::new(move |port| Box::pin(uc_genrate::endpoint(port, node, o)))
    }
}

/// The program of node `node` in scenario `name`.
pub fn program(name: &str, node: u32) -> Option<Make> {
    if let Some(o) = uc_genrate::opts_for(name) {
        return Some(closed_loop(o, node));
    }
    match name {
        "smoke" => Some(Box::new(move |port| Box::pin(smoke::main(port, node)))),
        "usercode" => Some(two(node, usercode::host, usercode::endpoint)),
        "usercode1k" => Some(two(node, uc_1k::host, uc_1k::endpoint)),
        "usercodeAspmL1" => Some(two(node, uc_aspm_l1::host, uc_aspm_l1::endpoint)),
        "usercodeCplDelay" => Some(two(node, uc_cpl_delay::host, uc_cpl_delay::endpoint)),
        "usercodeCplTimeout" => Some(two(node, uc_cpl_timeout::host, uc_cpl_timeout::endpoint)),
        // model-defined (no C oracle, not in `names()`): the fault run of the Completion Timeout observer
        "usercodeCtoFault" => Some(two(node, uc_cto_fault::host, uc_cto_fault::endpoint)),
        "usercodeCrcErr" => Some(two(node, uc_crc_err::host, uc_crc_err::endpoint)),
        "usercodeCrs" => Some(two(node, uc_crs::host, uc_crs::endpoint)),
        "usercodeDynRate" => Some(two(node, uc_dyn_rate::host, uc_dyn_rate::endpoint)),
        "usercodeEcrcErr" => Some(two(node, uc_ecrc_err::host, uc_ecrc_err::endpoint)),
        "usercodeEnum" => Some(two(node, uc_enum::host, uc_enum::endpoint)),
        "usercodeErrSig" => Some(two(node, uc_err_sig::host, uc_err_sig::endpoint)),
        "usercodeFlit" => Some(two(node, uc_flit::host, uc_flit::endpoint)),
        "usercodeFlitAsym" => Some(two(node, uc_flit_asym::host, uc_flit_asym::endpoint)),
        "usercodeFlitBig" => Some(two(node, uc_flit_big::host, uc_flit_big::endpoint)),
        "usercodeFlitErr" => Some(two(node, uc_flit_err::host, uc_flit_err::endpoint)),
        "usercodeFlitReplay" => Some(two(node, uc_flit_replay::host, uc_flit_replay::endpoint)),
        "usercodeFlitStream" => Some(two(node, uc_flit_stream::host, uc_flit_stream::endpoint)),
        "usercodeGen2" => Some(two(node, uc_gen2::host, uc_gen2::endpoint)),
        "usercodeGen3" => Some(two(node, uc_gen3::host, uc_gen3::endpoint)),
        "usercodeGen3rev" => Some(two(node, uc_gen3rev::host, uc_gen3rev::endpoint)),
        "usercodeGen4" => Some(two(node, uc_gen4::host, uc_gen4::endpoint)),
        "usercodeGen5" => Some(two(node, uc_gen5::host, uc_gen5::endpoint)),
        "usercodeGen5Asym" => Some(two(node, uc_gen5_asym::host, uc_gen5_asym::endpoint)),
        "usercodeGen6" => Some(two(node, uc_gen6::host, uc_gen6::endpoint)),
        "usercodeGen6Degrade" => Some(two(node, uc_gen6_degrade::host, uc_gen6_degrade::endpoint)),
        "usercodeGen6Pam4" => Some(two(node, uc_gen6_pam4::host, uc_gen6_pam4::endpoint)),
        "usercodeGen7" => Some(two(node, uc_gen7::host, uc_gen7::endpoint)),
        "usercodeGen7Degrade" => Some(two(node, uc_gen7_degrade::host, uc_gen7_degrade::endpoint)),
        "usercodeGen7Flit" => Some(two(node, uc_gen7_flit::host, uc_gen7_flit::endpoint)),
        "usercodeGen7Pam4" => Some(two(node, uc_gen7_pam4::host, uc_gen7_pam4::endpoint)),
        "usercodeHotReset" => Some(two(node, uc_hot_reset::host, uc_hot_reset::endpoint)),
        "usercodeL0s" => Some(two(node, uc_l0s::host, uc_l0s::endpoint)),
        "usercodeL2" => Some(two(node, uc_l2::host, uc_l2::endpoint)),
        "usercodeLenErr" => Some(two(node, uc_len_err::host, uc_len_err::endpoint)),
        "usercodeLinkDisable" => Some(two(node, uc_link_disable::host, uc_link_disable::endpoint)),
        "usercodeLoopback" => Some(two(node, uc_loopback::host, uc_loopback::endpoint)),
        "usercodeModTs" => Some(two(node, uc_mod_ts::host, uc_mod_ts::endpoint)),
        "usercodeNakDiscard" => Some(two(node, uc_nak_discard::host, uc_nak_discard::endpoint)),
        "usercodeNullify" => Some(two(node, uc_nullify::host, uc_nullify::endpoint)),
        "usercodePoison" => Some(two(node, uc_poison::host, uc_poison::endpoint)),
        "usercodeReplayTimer" => Some(two(node, uc_replay_timer::host, uc_replay_timer::endpoint)),
        "usercodeRetrain" => Some(two(node, uc_retrain::host, uc_retrain::endpoint)),
        "usercodeSeqStall" => Some(two(node, uc_seq_stall::host, uc_seq_stall::endpoint)),
        "usercodeSeqWrap" => Some(two(node, uc_seq_wrap::host, uc_seq_wrap::endpoint)),
        "usercodeSi" => Some(two(node, uc_si::host, uc_si::endpoint)),
        "usercodeSiEq" => Some(two(node, uc_si_eq::host, uc_si_eq::endpoint)),
        "usercodeSiMargin" => Some(two(node, uc_si_margin::host, uc_si_margin::endpoint)),
        "usercodeSiNoise" => Some(two(node, uc_si_noise::host, uc_si_noise::endpoint)),
        "usercodeTcEcho" => Some(two(node, uc_tc_echo::host, uc_tc_echo::endpoint)),
        _ => None,
    }
}
