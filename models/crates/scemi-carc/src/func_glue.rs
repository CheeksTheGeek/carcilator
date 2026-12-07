// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The plain Rust functions behind the DPI imports of the function-based example (`rtl/scemi/func_xactor.sv`): scope registration,
//! the poll that runs the host's calls of the exported functions, and the handlers of the imported functions. The DPI module of a
//! design (rtl/scemi/func_dpi.rs) supplies the [`Exports`] of the scope the import runs in.

use crate::glue;
use scemi::funcbus::{Exports, FuncBus, Val};

fn trace() -> bool {
    std::env::args().any(|a| a == "+SCEMI_FUNC_TRACE")
}

/// `svc_register`: the scope of the calling instance exists (elaboration).
pub fn register(scope: &str, _id: i32) {
    FuncBus::global().define_scope(&glue::path_of_scope(scope));
}

/// `svc_poll`: run the queued host calls of `scope`.
pub fn poll(scope: &str, t_ps: u64, ex: &mut dyn Exports) {
    let bus = FuncBus::global();
    if trace() && bus.pending() > 0 {
        println!("SCEMI FUNC TRACE poll {scope} t={t_ps} pending={}", bus.pending());
    }
    bus.poll(&glue::path_of_scope(scope), t_ps, ex);
    glue::add_violations(bus.take_violations());
}

/// An imported function was called in `scope`: run its handler.
pub fn import_call(scope: &str, name: &str, args: &[Val], ex: &mut dyn Exports) -> Option<Val> {
    let bus = FuncBus::global();
    if trace() {
        println!("SCEMI FUNC TRACE import {name} in {scope} args={args:?}");
    }
    let r = bus.import_call(&glue::path_of_scope(scope), name, args, ex);
    glue::add_violations(bus.take_violations());
    r
}
