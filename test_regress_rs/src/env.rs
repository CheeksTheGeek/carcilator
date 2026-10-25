// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The environment a ported `main` runs in: what the C++ gets from `argv`, the compiler's `-D`
//! flags, and the `Verilated::` statics (default context).

use carcilator_rt::context::FileLine;
use carcilator_rt::{ContextRef, PortAccess, VerilatedModel};
use std::cell::RefCell;
use std::collections::BTreeMap;

/// A model a port can drive.
pub trait Dut: VerilatedModel + PortAccess {}
impl<T: VerilatedModel + PortAccess> Dut for T {}

/// A ported `main`.
pub type PortFn = fn(&Env) -> i32;

/// `argv`, the `-D` macros the C++ was compiled with, and the default context.
pub struct Env {
    /// `main`'s `argv[1..]` (plusargs).
    pub args: Vec<String>,
    /// `-DNAME[=VALUE]` of the C++ compilation: `-CFLAGS -D...`, and the test's own
    /// `-D<TEST_NAME>` that `Makefile_obj` adds as `CPPFLAGS_DRIVER`.
    pub defines: BTreeMap<String, String>,
    /// `TEST_VERBOSE`.
    pub verbose: bool,
    /// Directory the test's files are in (`TEST_OBJ_DIR`).
    pub obj_dir: String,
    ctx: RefCell<Option<ContextRef>>,
    all: RefCell<Vec<ContextRef>>,
}

impl Env {
    /// Environment for a run.
    pub fn new(args: Vec<String>, defines: BTreeMap<String, String>, obj_dir: &str) -> Env {
        Env {
            args,
            defines,
            verbose: false,
            obj_dir: obj_dir.to_owned(),
            ctx: RefCell::new(None),
            all: RefCell::new(Vec::new()),
        }
    }

    /// `#ifdef NAME`.
    pub fn defined(&self, name: &str) -> bool {
        self.defines.contains_key(name)
    }

    /// `Verilated::threadContextp()`: the default context, created on first use.
    pub fn default_ctx(&self) -> ContextRef {
        let mut slot = self.ctx.borrow_mut();
        if slot.is_none() {
            let c = ContextRef::new();
            self.all.borrow_mut().push(c.clone());
            *slot = Some(c);
        }
        slot.clone().expect("just set")
    }

    /// `new VerilatedContext` with the command line applied.
    pub fn new_ctx(&self) -> ContextRef {
        let c = ContextRef::new();
        c.command_args(&self.args);
        self.all.borrow_mut().push(c.clone());
        c
    }

    /// Flush the output of every context handed out (the process exit does it in C++).
    pub fn flush_all(&self) {
        for c in self.all.borrow().iter() {
            c.flush();
        }
    }

    /// `new Vtop` in the default context (name `TOP`).
    pub fn top<M: Dut>(&self) -> M {
        M::new(&self.default_ctx())
    }

    /// `printf`/`VL_PRINTF`/`std::cout`: text through the context's output.
    pub fn print(&self, ctx: &ContextRef, s: &str) {
        ctx.with(|c| c.print(s.as_bytes()));
    }

    /// `vl_fatal(file, line, hier, msg)`: prints `%Error: ...` and exits.
    pub fn fatal(&self, ctx: &ContextRef, file: &str, line: i32, msg: &str) -> ! {
        ctx.with(|c| c.fatal(FileLine::new(file, line), msg));
        std::process::exit(1)
    }
}
