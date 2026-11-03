// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Runtime support for generated CIR models.
//!
//! A generated top crate embeds the (optimised) design as a `postcard` blob and links the group
//! crates that hold the compiled segments. [`run`] is the whole of its `main`: decode the design,
//! install the compiled code into the interpreter's scheduler, run, and map the result to the exit
//! status exactly as `carcilator --interp` does (0 for `$finish`/quiescence, 1 for `$stop` and
//! errors). See `carc_interp::native` for how compiled segments plug in.

pub mod nat;
pub use carc_interp::native::{BodyOwner, CodeBody, Exec, SegExit, SegFn};
use carc_interp::{ExitStatus, Interp, RtOptions, XInitial};
use carcilator_rt::context::Context;

/// Compiled code of one body: `(owner, body index, code)`.
pub type CodeEntry = (BodyOwner, usize, &'static CodeBody);

/// Encode a design for embedding.
///
/// # Errors
/// If serialisation fails (it cannot for a well-formed design).
pub fn encode(d: &carc_ir::Design) -> Result<Vec<u8>, String> {
    postcard::to_stdvec(d).map_err(|e| e.to_string())
}

/// Decode an embedded design.
///
/// # Errors
/// If the blob is corrupt.
pub fn decode(blob: &[u8]) -> Result<carc_ir::Design, String> {
    postcard::from_bytes(blob).map_err(|e| e.to_string())
}

/// Run the design with the interpreter configuration `carcilator --interp` uses; returns the
/// process exit status. Command-line arguments starting with `+` are plusargs.
pub fn run(blob: &[u8], code: &[&[CodeEntry]]) -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let design = match decode(blob) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("%Error-CARC-INTERNAL: embedded design is corrupt: {e}");
            return 1;
        }
    };
    let design: &'static carc_ir::Design = Box::leak(Box::new(design));
    let code: Vec<CodeEntry> = code.iter().flat_map(|c| c.iter().copied()).collect();
    let opts = RtOptions {
        x_initial: if design.x_initial {
            XInitial::X
        } else {
            XInitial::Zero
        },
        plusargs: args
            .iter()
            .filter(|a| a.starts_with('+'))
            .cloned()
            .collect(),
        wake_verilator_order: true,
        ..RtOptions::default()
    };
    let mut ctx = Context::new();
    ctx.command_args(&args);
    // Deep recursion in user functions needs more than the main thread's default stack.
    let h = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let mut it = Interp::new(design, opts, ctx);
            it.install_code(&code);
            let st = it.run();
            it.ctx.stats_print_summary();
            it.ctx.flush();
            st
        })
        .expect("spawn simulation thread");
    match h.join() {
        Ok(ExitStatus::Finish | ExitStatus::Quiescent) => 0,
        Ok(ExitStatus::Stop) => 1,
        Ok(ExitStatus::Error(e)) => {
            eprintln!("%Error-CARC-INTERP: {e}");
            1
        }
        Err(_) => {
            eprintln!("%Error-CARC-INTERNAL: the simulation thread panicked");
            1
        }
    }
}
