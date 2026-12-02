// SPDX-License-Identifier: GPL-3.0-or-later
//! pcieVhost (Simon Southwell, GPL-3.0-or-later) in Rust, built for Carcilator: the PCIe link-partner model of the fork at
//! `/root/lab/pcievhost` (gen6-si). See `PLAN.md` (why, gates) and `PORTING.md` (rules every module follows).
//! Module per C file; `// C: <file>:<function>` marks the C function each Rust function ports.
#![allow(clippy::too_many_arguments)]
// The port keeps the C's shape (PORTING.md section 3): indexed loops and explicit range comparisons stay as the C wrote them.
#![allow(clippy::needless_range_loop, clippy::manual_range_contains)]

pub mod consts;
/// The Base Specification revision a checker applies (`spec_rev`).
pub mod specrev;
/// Completion Timeout observer of the requester (`CHK-TL:CplTimeout`): engine bookkeeping + the harness side.
pub mod cto;
pub mod types;
pub mod bus;
pub mod exec;
pub mod libm;

/// `VPrint`: the model's log output (stdout, as the C model's `printf`). Formats follow the C format strings exactly where a
/// gate compares the log.
#[macro_export]
macro_rules! vprint {
    ($($a:tt)*) => {{
        // (muted after the node stopped the simulation: in C that code never ran)
        if $crate::exec::PRINT_ENABLED.with(|e| e.get()) {
            use std::io::Write as _;
            let _ = write!(std::io::stdout().lock(), $($a)*);
        }
    }};
}

/// C: pcicrc32.c (PciCrc, CRC helpers) (A1)
pub mod pcicrc32;
/// C: codec.c, codec.h (8b/10b, scrambler, Encode/Decode dispatch) (A1)
pub mod codec;
/// C: codec_gen3.c/.h (128b/130b, 23-bit scrambler, precoding) (A1)
pub mod codec_gen3;
/// C: framing_gen3.c/.h (Gen3+ token framing) (A1)
pub mod framing_gen3;
/// C: fec.c/.h (Reed-Solomon FEC) (A2)
pub mod fec;
/// C: flit6_codec.c/.h (Gen6 flit CRC + ECC) (A2)
pub mod flit6_codec;
/// C: flit.c/.h (A2)
pub mod flit;
/// C: flit_stream.c/.h (flit-mode TL byte stream) (A2)
pub mod flit_stream;
/// C: flit_dlp.h (flit DLP bytes, header-only C) (A2)
pub mod flit_dlp;
/// C: tlp_prefix.h (header-only C) (A2)
pub mod tlp_prefix;
/// C: gen6_flit.c/.h (A2)
pub mod gen6_flit;
/// C: gen6_nego.c/.h (Gen6 width/alt-protocol negotiation) (A3)
pub mod gen6_nego;
/// C: mod_ts.h (Modified TS1/TS2, header-only C) (A3)
pub mod mod_ts;
/// C: ts_retimer.h (header-only C) (A3)
pub mod ts_retimer;
/// C: skp_sched.h (header-only C) (A3)
pub mod skp_sched;
/// C: ltssm_rate.h (header-only C) (A3)
pub mod ltssm_rate;
/// C: pcie_utils.h PcieModelState_t + every per-node static of pcie.c/ltssm.c/codec.c/mem.c/displink.c: the Engine (E0)
pub mod node;
/// C: pcie_utils.c (flow control, Ack/Nak, replay, input processing, CRCs) (E0)
pub mod utils;
/// C: pcie.c (the user API, send paths, flit stream carrier) (E1)
pub mod pcie;
/// C: ltssm.c/.h (E2)
pub mod ltssm;
/// C: displink.c/.h (link display) (E3)
pub mod displink;
/// C: mem.c/.h (memory and config space) (E3)
pub mod mem;
/// The signal-integrity sublayer (behavioural Gen6/Gen7 PHY).
pub mod si;
/// PCIe Gen8 (256 GT/s) constants; no C counterpart (docs/design/pcie-gen8.md).
pub mod gen8;
/// Opt-in link-model options (downward speed change, width negotiation); no C counterpart.
pub mod link_opts;
/// Transaction-layer pass-through for the PCIe transaction-level shell (TL4); no C counterpart.
pub mod tl;
/// Spec-correct 128b/130b and 1b/1b flit physical layer (opt-in; docs/ref/pcie-phy).
pub mod specphy;
