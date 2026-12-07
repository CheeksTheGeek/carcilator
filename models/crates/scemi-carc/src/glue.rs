// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The plain Rust functions behind the `import "DPI-C"` declarations of `rtl/scemi/scemi_pipes.sv`: pipe registration, the
//! HDL-side transfers, notify dispatch and the host service. State is process wide (one simulation per process).
//!
//! Output lines (the run scripts match on them):
//! * `SCEMI VIOLATION [<path>] <rule id> t=<ps> ps: <message>` for each violation (the first 40 are printed, all are counted);
//! * `SCEMI VIOLATIONS: <n>` once at the end of the run;
//! * `SCEMI HOST FAIL: <thread>: <message>` for a host thread that panicked, `SCEMI HOST BLOCKED: <threads>` for host threads
//!   still blocked at the end (a deadlock of the test);
//! * the host programs print their own `... E2E PASS ...` / `... E2E FAIL ...` lines.

use crate::WIRE_BYTES;
use scemi::host::Cosim;
use scemi::pipe::{Dir, PipeCfg};
use scemi::{PipeHandle, World};
use std::sync::{Arc, Mutex, MutexGuard};

/// Most violations printed per run.
pub const PRINT_LIMIT: u64 = 40;

struct Glue {
    world: Arc<World>,
    cosim: Option<Cosim>,
    pipes: Vec<PipeHandle>,
    started: bool,
    total: u64,
    printed: u64,
    finished: bool,
    expected: usize,
    done: usize,
    start_hooks: Vec<StartHook>,
}

/// A host program part that starts at the first service.
type StartHook = Box<dyn FnOnce(&mut Cosim) + Send>;

/// Register something to run once, at the first service of the run: after every `initial` block of the design has run (so the
/// pipes are registered) and before the first C-side notifies are delivered.
pub fn at_start(f: impl FnOnce(&mut Cosim) + Send + 'static) {
    with(|g| g.start_hooks.push(Box::new(f)));
}

static GLUE: Mutex<Option<Glue>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Glue>> {
    GLUE.lock().unwrap_or_else(|e| e.into_inner())
}

fn with<R>(f: impl FnOnce(&mut Glue) -> R) -> R {
    let mut g = lock();
    let glue = g.get_or_insert_with(|| Glue {
        world: Arc::clone(World::global()),
        cosim: None,
        pipes: Vec::new(),
        started: false,
        total: 0,
        printed: 0,
        finished: false,
        expected: 0,
        done: 0,
        start_hooks: Vec::new(),
    });
    f(glue)
}

/// A host program announces how many completion reports ([`host_done`]) the run waits for before `scemi_host` ends it.
pub fn expect_hosts(n: usize) {
    with(|g| g.expected = n);
}

/// A host program (a thread or a callback driven one) reports that it is complete.
pub fn host_done() {
    with(|g| g.done += 1);
}

/// `scemi_hdl_poll_done`: 1 when every expected host program has reported, or a host thread failed.
pub fn poll_done() -> i32 {
    with(|g| {
        let failed = g.cosim.as_ref().is_some_and(|c| c.failed());
        i32::from((g.expected > 0 && g.done >= g.expected) || failed)
    })
}

/// The engine fault named by `+SCEMI_ENGINE_FAULT=<name>:<path>` (the checker self test of a real run; see `scemi::pipe::Fault`).
fn engine_fault_for(path: &str) -> Option<scemi::pipe::Fault> {
    use scemi::pipe::Fault as F;
    for a in std::env::args() {
        if let Some(v) = a.strip_prefix("+SCEMI_ENGINE_FAULT=")
            && let Some((name, p)) = v.split_once(':')
            && p == path
        {
            return Some(match name {
                "drop" => F::DropElement,
                "swap" => F::SwapOrder,
                "loseeom" => F::LoseEom,
                "eomearly" => F::EomEarly,
                "leak" => F::LeakDeferred,
                "nonotify" => F::NoNotify,
                "extranotify" => F::ExtraNotify,
                "wrongflush" => F::WrongFlushState,
                "flushearly" => F::FlushEarly,
                "noautoflush" => F::NoAutoFlush,
                "overcap" => F::OverCapacity,
                "hide" => F::HideImmediate,
                "ignoreeom" => F::IgnoreEomStop,
                _ => return None,
            });
        }
    }
    None
}

/// Print the violations the world collected since the last call.
fn report(g: &mut Glue) {
    for v in g.world.take_violations() {
        g.total += 1;
        if g.printed < PRINT_LIMIT {
            g.printed += 1;
            println!("SCEMI VIOLATION {v}");
        }
    }
}

/// The path of an HDL scope as a C host writes it: Carcilator names scopes `top.<instance path>`; the standard's path starts at the
/// top module (`tb.dut.p0`).
pub fn path_of_scope(scope: &str) -> String {
    scope.strip_prefix("top.").unwrap_or(scope).to_string()
}

/// `scemi_hdl_init` (module `scemi_host`, an `initial`): run the testbench's setup, which spawns the host threads.
pub fn init(setup: impl FnOnce(&mut Cosim)) {
    // the setup function calls back into this module (`expect_hosts`, `at_start`): run it with the lock released
    let world = with(|g| Arc::clone(&g.world));
    let mut cosim = Cosim::new(&world);
    setup(&mut cosim);
    with(|g| g.cosim = Some(cosim));
}

/// `scemi_hdl_pipe_register`: the `initial` of every pipe interface. `dir` 1 = input pipe, 0 = output pipe; `bmax` and `thr` are 0
/// for the defaults. Returns the pipe id used by every later call.
#[allow(clippy::too_many_arguments)]
pub fn pipe_register(scope: &str, dir: i32, bpe: i32, pmax: i32, bmax: i32, vis: i32, thr: i32, clocked: i32) -> i32 {
    with(|g| {
        let mut cfg = PipeCfg::new(if dir == 1 { Dir::Input } else { Dir::Output });
        cfg.bytes_per_element = bpe.max(0) as usize;
        cfg.payload_max_elements = pmax.max(0) as usize;
        cfg.buffer_max_elements = (bmax > 0).then_some(bmax as usize);
        cfg.visibility_mode = vis.max(0) as u32;
        cfg.notification_threshold = (thr > 0).then_some(thr as usize);
        cfg.clocked = clocked != 0;
        let path = path_of_scope(scope);
        let h = g.world.hdl_register(&path, &cfg);
        if let Some(f) = engine_fault_for(&path) {
            g.world.set_fault(h, Some(f));
        }
        if !g.pipes.contains(&h) {
            g.pipes.push(h);
        }
        report(g);
        h.0 as i32
    })
}

fn handle(pid: i32) -> PipeHandle {
    PipeHandle(pid.max(0) as usize)
}

/// `scemi_hdl_check_in` / `scemi_hdl_check_out`: the argument rules of an HDL-side call; 1 when the call may proceed.
pub fn hdl_check(pid: i32, t: u64, n: i32, sync_control: i32) -> i32 {
    with(|g| {
        g.world.set_time(t);
        let sc = (sync_control >= 0).then_some(sync_control);
        let ok = g.world.hdl_check_call(handle(pid), n.max(0) as usize, sc);
        report(g);
        i32::from(ok)
    })
}

/// HDL-side `try_receive` on an input pipe: `(elements, data on the wire with the elements at byte_offset, eom, was in the
/// Flush state when the call began)`.
pub fn hdl_try_receive(pid: i32, t: u64, byte_offset: i32, n: i32) -> (i32, Vec<u8>, bool, bool) {
    with(|g| {
        let h = handle(pid);
        g.world.set_time(t);
        let mut out = vec![0u8; WIRE_BYTES];
        let was_flush = g.world.hdl_in_flush_state(h);
        let (got, eom) = g.world.hdl_try_receive(h, byte_offset.max(0) as usize, n.max(0) as usize, &mut out);
        report(g);
        (got as i32, out, eom, was_flush)
    })
}

/// HDL-side `try_send` on an output pipe (`data` is the wire vector, the elements start at its byte 0 and are read from
/// `byte_offset`).
pub fn hdl_try_send(pid: i32, t: u64, byte_offset: i32, n: i32, data: &[u8], eom: bool) -> i32 {
    with(|g| {
        g.world.set_time(t);
        let r = g.world.hdl_try_send(handle(pid), byte_offset.max(0) as usize, n.max(0) as usize, data, eom);
        report(g);
        r as i32
    })
}

pub fn hdl_try_flush(pid: i32, t: u64) -> i32 {
    with(|g| {
        g.world.set_time(t);
        let r = g.world.hdl_try_flush(handle(pid));
        report(g);
        i32::from(r)
    })
}

pub fn hdl_can_receive(pid: i32, t: u64) -> i32 {
    with(|g| {
        g.world.set_time(t);
        let r = g.world.hdl_can_receive(handle(pid));
        report(g);
        r as i32
    })
}

pub fn hdl_can_send(pid: i32, t: u64) -> i32 {
    with(|g| {
        g.world.set_time(t);
        let r = g.world.hdl_can_send(handle(pid));
        report(g);
        r as i32
    })
}

/// The pipe's eom autoflush setting.
pub fn autoflush(pid: i32) -> i32 {
    with(|g| i32::from(g.world.eom_auto_flush(handle(pid))))
}

/// Run the C-side callbacks of pipe `pid` and then every host thread that can proceed (5.8.5.1.2: "from a separate process" for
/// an unclocked pipe, inside the call chain of the HDL call for a clocked one).
pub fn dispatch(pid: i32, t: u64) {
    // the world and the cosim are used with the glue lock released: callbacks and host threads call back into the world
    let (world, cosim) = with(|g| {
        g.world.set_time(t);
        (Arc::clone(&g.world), g.cosim.take())
    });
    world.dispatch_c(handle(pid));
    let mut cosim = cosim;
    if let Some(c) = cosim.as_mut() {
        c.run();
    }
    with(|g| {
        g.cosim = cosim;
        report(g);
    });
}

/// Did the C side raise a notify for this pipe since the last call? (The macro wrapper then calls the export.)
pub fn sync(pid: i32) -> bool {
    with(|g| g.world.take_hdl_notify(handle(pid)))
}

/// `scemi_hdl_service`: one host service at simulation time `t` (ps): the first call starts the pipes (the initial notify of an
/// input pipe), then the C-side callbacks of every pipe run and the host threads proceed as far as they can.
pub fn service(t: u64) {
    if t == 0 {
        return;
    }
    let (world, pipes, cosim, first, hooks) = with(|g| {
        g.world.set_time(t);
        let first = !g.started;
        g.started = true;
        let hooks = if first { std::mem::take(&mut g.start_hooks) } else { Vec::new() };
        (Arc::clone(&g.world), g.pipes.clone(), g.cosim.take(), first, hooks)
    });
    let mut cosim = cosim;
    if first {
        for h in hooks {
            if let Some(c) = cosim.as_mut() {
                h(c);
            }
        }
        world.start();
    }
    for h in pipes {
        world.dispatch_c(h);
    }
    if let Some(c) = cosim.as_mut() {
        c.run();
    }
    with(|g| {
        g.cosim = cosim;
        report(g);
    });
}

/// Account for and print violations found outside the pipe registry (the macro-based infrastructure).
pub fn add_violations(vs: Vec<scemi::Violation>) {
    with(|g| {
        for v in vs {
            g.total += 1;
            if g.printed < PRINT_LIMIT {
                g.printed += 1;
                println!("SCEMI VIOLATION {v}");
            }
        }
    });
}

/// `scemi_hdl_finish`: the end of the run: the final checks, the host threads are joined, the summary lines are printed.
pub fn finish(t: u64) {
    let (world, cosim) = with(|g| {
        if g.finished {
            return (None, None);
        }
        g.finished = true;
        g.world.set_time(t);
        (Some(Arc::clone(&g.world)), g.cosim.take())
    });
    let Some(world) = world else { return };
    world.finish();
    scemi::mi::Infra::global().flush();
    add_violations(scemi::mi::Infra::global().take_violations());
    if let Some(mut c) = cosim {
        let blocked = c.blocked();
        if !blocked.is_empty() {
            println!("SCEMI HOST BLOCKED: {}", blocked.join(","));
        }
        for (name, msg) in c.shutdown() {
            println!("SCEMI HOST FAIL: {name}: {msg}");
        }
    }
    with(|g| {
        report(g);
        println!("SCEMI VIOLATIONS: {}", g.total);
    });
}

/// Total violations so far (for tests of this crate).
pub fn violation_total() -> u64 {
    with(|g| g.total)
}
