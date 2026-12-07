// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Accellera SCE-MI 2.4 (November 2016): the standard co-emulation modeling interface, host side and checkers.
//! Written from the public standard text; the sections it implements and every "defined here" choice are in
//! `docs/ref/scemi/README.md`, the rule catalogue in `docs/ref/scemi/rules.md`.
//!
//! * [`pipe`], [`fig511`], [`check`], [`world`], [`host`], [`capi`]: the pipes-based interface (transaction pipes, section 5.8):
//!   the Figure 5.11 engine, its checker, the registry with the C-side API, the thread-aware blocking layer and the C functions.
//! * [`func`]: the function-based interface (section 5.6): the DPI subset, scope/user-data utilities, call nesting and the
//!   SV-Connect pairing rules.
//! * [`mi`]: the macro-based interface (sections 5.2 to 5.5): message ports with the dual-ready protocol, clock ports and
//!   clock controls (controlled and uncontrolled time), the C++ style software API and the C API names.
//! * [`rules`]: the named, cited rules of all three.
//!
//! Everything is pure Rust and simulator independent; `crates/scemi-carc` attaches it to Carcilator.

pub mod capi;
pub mod check;
pub mod fig511;
pub mod func;
pub mod funcbus;
pub mod host;
pub mod mi;
pub mod mutation;
pub mod pipe;
pub mod rules;
pub mod world;

pub use pipe::{Dir, Pipe, PipeCfg, Vis};
pub use rules::{FuncRule, MacroRule, PipeRule, Rule, Violation};
pub use world::{CallbackHandle, PipeHandle, World};

/// Simulation time in picoseconds.
pub type Ps = u64;
