// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The scoped handle of `$c` with Rust text (`--inline-rust`, `docs/rust-api.md`).
//!
//! The generated wrapper of a `$c` call owns `&mut World` and `&mut Kernel<World>`; it re-borrows
//! both into an [`InlineCx`] and passes `&mut InlineCx` to the user's body. The handle therefore
//! cannot outlive the call, nothing else can reach the model while the body runs, and the body
//! needs no `unsafe` and no thread-local pointer.
//!
//! Variables are reached by name through the table the generator registered for the model
//! ([`crate::native::vpi::Table`]: the design's public variables with typed accessors), so what a
//! body may touch is what VPI may touch, and a write wakes the same waiters a `vpi_put_value`
//! does.
//!
//! Departure from Verilator: `$c` text there can name any member of the generated C++ class;
//! the layout of the generated Rust model is not an API, so only public variables are offered.

use crate::context::{Context, FileLine};
use crate::native::bitvec::BitVec;
use crate::native::kernel::Kernel;
use crate::native::vpi::{self, Table, VarInfo};
use std::rc::Rc;

/// A variable resolved by [`InlineCx::var`]: an index into the model's table. It is only
/// meaningful for the handle's model, and an out-of-range index reads as absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Var(usize);

/// The running model and its context, as seen by the body of a `$c`. See the module docs.
pub struct InlineCx<'a, W> {
    w: &'a mut W,
    k: &'a mut Kernel<W>,
    table: Rc<Table>,
    scope: usize,
    file: &'static str,
    line: i32,
}

impl<'a, W> InlineCx<'a, W> {
    /// The handle of one `$c` call (generated code only).
    ///
    /// `scope` is the index in the registered table of the scope the `$c` sits in (`usize::MAX`
    /// when that scope has no table entry), `file`/`line` its source location.
    ///
    /// # Safety
    /// The registered table must have been generated for `W` (its accessors cast the world
    /// pointer back to the generated `World`). The generated model registers exactly one table.
    pub unsafe fn new(
        w: &'a mut W,
        k: &'a mut Kernel<W>,
        scope: usize,
        file: &'static str,
        line: i32,
    ) -> Self {
        let table = vpi::table().unwrap_or_default();
        InlineCx {
            w,
            k,
            table,
            scope,
            file,
            line,
        }
    }

    /// The simulation context: time, output, `$finish`/error state, plusargs, randomness.
    pub fn ctx(&mut self) -> &mut Context {
        &mut self.k.ctx
    }

    /// Current simulation time in units of the time precision.
    pub fn time(&self) -> u64 {
        self.k.ctx.time
    }

    /// Has `$finish` run (`VerilatedContext::gotFinish`)?
    pub fn got_finish(&self) -> bool {
        self.k.ctx.got_finish
    }

    /// `VerilatedContext::gotFinish(flag)`: end the simulation without a message.
    pub fn set_got_finish(&mut self, flag: bool) {
        self.k.ctx.got_finish = flag;
    }

    /// `$finish` at the `$c`'s own `file:line` (prints the usual message).
    pub fn finish(&mut self) {
        let fl = FileLine::new(self.file, self.line);
        self.k.ctx.finish(fl);
    }

    /// Print through the context (`VL_PRINTF`).
    pub fn print(&mut self, text: &str) {
        self.k.ctx.print(text.as_bytes());
    }

    /// Source file of the `$c`.
    pub fn file(&self) -> &'static str {
        self.file
    }

    /// Source line of the `$c`.
    pub fn line(&self) -> i32 {
        self.line
    }

    /// Hierarchical name of the scope the `$c` sits in (empty when it has no table entry).
    pub fn scope(&self) -> &str {
        self.table
            .scopes
            .get(self.scope)
            .map_or("", |s| s.name.as_str())
    }

    /// Names of every scope of the model.
    pub fn scopes(&self) -> impl Iterator<Item = &str> {
        self.table.scopes.iter().map(|s| s.name.as_str())
    }

    /// Resolve public variable `name` of the enclosing scope.
    pub fn var(&self, name: &str) -> Option<Var> {
        self.find(self.scope, name)
    }

    /// Resolve public variable `name` of the scope with hierarchical name `scope`.
    pub fn var_in(&self, scope: &str, name: &str) -> Option<Var> {
        let s = self.table.scopes.iter().position(|s| s.name == scope)?;
        self.find(s, name)
    }

    fn find(&self, scope: usize, name: &str) -> Option<Var> {
        self.table
            .vars
            .iter()
            .position(|v| v.scope == scope && v.name == name)
            .map(Var)
    }

    /// The public variables of the enclosing scope.
    pub fn vars(&self) -> impl Iterator<Item = Var> + '_ {
        let scope = self.scope;
        self.table
            .vars
            .iter()
            .enumerate()
            .filter(move |(_, v)| v.scope == scope)
            .map(|(i, _)| Var(i))
    }

    fn info(&self, v: Var) -> Option<&VarInfo> {
        self.table.vars.get(v.0)
    }

    /// Name of `v`.
    pub fn name(&self, v: Var) -> Option<&str> {
        self.info(v).map(|i| i.name.as_str())
    }

    /// Width in bits of one element of `v`.
    pub fn width(&self, v: Var) -> Option<u32> {
        self.info(v).map(|i| i.width)
    }

    /// Is `v` signed?
    pub fn is_signed(&self, v: Var) -> Option<bool> {
        self.info(v).map(|i| i.signed)
    }

    /// Value of (the first element of) `v`.
    pub fn read(&self, v: Var) -> Option<BitVec> {
        let info = self.info(v)?;
        let wp: *const W = &*self.w;
        // SAFETY: `new` requires the table to belong to `W`; the pointer is a live borrow.
        Some(unsafe { (info.get)(wp.cast(), 0) })
    }

    /// Value of `v` as an unsigned integer (the low 64 bits).
    pub fn read_u64(&self, v: Var) -> Option<u64> {
        self.read(v).map(|b| b.low_u64())
    }

    /// Store `value` in `v`; processes waiting on it and logic reading it are woken. `false`
    /// when `v` does not exist or is read-only (`public_flat_rd`, a parameter).
    pub fn write(&mut self, v: Var, value: &BitVec) -> bool {
        let Some(info) = self.table.vars.get(v.0) else {
            return false;
        };
        if info.readonly || info.param {
            return false;
        }
        let put = info.put;
        let wp: *mut W = &mut *self.w;
        let kp: *mut Kernel<W> = &mut *self.k;
        // SAFETY: as `read`; the two pointers are the handle's own exclusive borrows.
        unsafe { put(wp.cast(), kp.cast(), 0, value) };
        true
    }

    /// Store an integer in `v`, truncated or zero-extended to its width.
    pub fn write_u64(&mut self, v: Var, x: u64) -> bool {
        let Some(w) = self.width(v) else {
            return false;
        };
        self.write(v, &BitVec::from_u64(w, x))
    }

    /// [`read`](Self::read) by name, in the enclosing scope.
    pub fn get(&self, name: &str) -> Option<BitVec> {
        self.var(name).and_then(|v| self.read(v))
    }

    /// [`read_u64`](Self::read_u64) by name, in the enclosing scope.
    pub fn get_u64(&self, name: &str) -> Option<u64> {
        self.var(name).and_then(|v| self.read_u64(v))
    }

    /// [`write`](Self::write) by name, in the enclosing scope.
    pub fn put(&mut self, name: &str, value: &BitVec) -> bool {
        match self.var(name) {
            Some(v) => self.write(v, value),
            None => false,
        }
    }

    /// [`write_u64`](Self::write_u64) by name, in the enclosing scope.
    pub fn put_u64(&mut self, name: &str, x: u64) -> bool {
        match self.var(name) {
            Some(v) => self.write_u64(v, x),
            None => false,
        }
    }
}
