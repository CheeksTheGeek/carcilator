// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Carcilator attachment of the `scemi` crate.
//!
//! Carcilator reaches Rust through DPI: a `.rs` file without `fn main` on the command line is the design's DPI module and each
//! `import "DPI-C"` of the design is a `pub fn` of it. The SV side of SCE-MI is `rtl/scemi/*.sv` (the interfaces, the macro
//! modules, the host service module); its imports are served by the functions of [`glue`], which are plain Rust (no Carcilator
//! types, so they are unit tested here). The DPI module of a testbench is a few lines: it names the host program and expands the
//! macros of this crate, which generate the `pub fn` wrappers (BitVec <-> bytes, `cx.<export>()` calls):
//!
//! ```ignore
//! fn setup(cosim: &mut scemi::host::Cosim) { cosim.spawn("producer", |ctx| { /* host test */ }); }
//! scemi_carc::scemi_dpi_core!(setup);
//! scemi_carc::scemi_dpi_in_pipe!();
//! scemi_carc::scemi_dpi_out_pipe!();
//! ```
//!
//! (`--rust-dep scemi-carc=crates/scemi-carc` makes the crate visible to the DPI module; see `tools/scemi/build.sh`.)
//!
//! Single exceptions to "a plain function per import": the export calls that deliver a C-side notify to an interface
//! (`scemi_pipe_hdl_notify_ok_to_receive` / `..._ok_to_send`) are made by the macro-generated wrappers, because Carcilator offers
//! exports as methods of the context handle `cx` of the import that runs in the interface's scope.

pub mod glue;
pub mod hosts;

/// Bytes of one payload on the DPI wire (`SCEMI_PAYLOAD_MAX_BYTES`, default 512, in `rtl/scemi/scemi_pipes.sv`).
pub const WIRE_BYTES: usize = 512;
/// Bits of one payload on the DPI wire.
pub const WIRE_BITS: u32 = (WIRE_BYTES * 8) as u32;

/// Little endian bytes of a value plane (`bit [N:0]` as Carcilator hands it over): byte `i` is bits `8i+7:8i` (5.8.4.1.1).
pub fn bytes_from_plane(val: &[u64], unk: &[u64], nbytes: usize) -> (Vec<u8>, bool) {
    let mut out = vec![0u8; nbytes];
    let mut had_unknown = false;
    for (i, b) in out.iter_mut().enumerate() {
        let w = i / 8;
        let sh = (i % 8) * 8;
        let v = val.get(w).copied().unwrap_or(0);
        let u = unk.get(w).copied().unwrap_or(0);
        if (u >> sh) & 0xff != 0 {
            had_unknown = true;
        }
        // an unknown bit reads as 0 (2-state coercion, 5.6.1.3.1 gives X to 1 and Z to 0 only for 2-state HDL engines)
        *b = (((v & !u) >> sh) & 0xff) as u8;
    }
    (out, had_unknown)
}

/// The value plane of `bytes` (little endian), `WIRE_BITS` wide.
pub fn plane_from_bytes(bytes: &[u8]) -> Vec<u64> {
    let mut v = vec![0u64; (WIRE_BYTES).div_ceil(8)];
    for (i, b) in bytes.iter().take(WIRE_BYTES).enumerate() {
        v[i / 8] |= u64::from(*b) << ((i % 8) * 8);
    }
    v
}

/// Generate the DPI wrappers every design needs: `scemi_hdl_init`, `scemi_hdl_service`, `scemi_hdl_finish` and
/// `scemi_hdl_pipe_register`. `$setup` is `fn(&mut scemi::host::Cosim)`, called once at the start of the run: it spawns the
/// host threads and registers notify callbacks.
#[macro_export]
#[allow(clippy::crate_in_macro_def)] // `crate::DpiCx` is the generated model crate's context type: the call site's crate is meant
macro_rules! scemi_dpi_core {
    ($setup:path) => {
        pub fn scemi_hdl_init() {
            $crate::glue::init($setup);
        }
        pub fn scemi_hdl_service(t: u64) {
            $crate::glue::service(t);
        }
        pub fn scemi_hdl_finish(t: u64) {
            $crate::glue::finish(t);
        }
        pub fn scemi_hdl_poll_done() -> i32 {
            $crate::glue::poll_done()
        }
        #[allow(clippy::too_many_arguments)]
        pub fn scemi_hdl_pipe_register(cx: &mut crate::DpiCx<'_>, dir: i32, bpe: i32, pmax: i32, bmax: i32, vis: i32, thr: i32, clocked: i32) -> i32 {
            $crate::glue::pipe_register(cx.scope(), dir, bpe, pmax, bmax, vis, thr, clocked)
        }
    };
}

/// The DPI wrappers of `scemi_input_pipe` (needs the export `scemi_pipe_hdl_notify_ok_to_receive`, i.e. an instance of it).
#[macro_export]
#[allow(clippy::crate_in_macro_def)]
macro_rules! scemi_dpi_in_pipe {
    () => {
        #[allow(clippy::too_many_arguments)]
        pub fn scemi_hdl_try_receive(
            _cx: &mut crate::DpiCx<'_>,
            pid: i32,
            t: u64,
            byte_offset: i32,
            num_elements: i32,
            data: &mut carcilator_rt::native::bitvec::BitVec,
            eom: &mut bool,
            was_flush: &mut bool,
        ) -> i32 {
            let (r, bytes, e, wf) = $crate::glue::hdl_try_receive(pid, t, byte_offset, num_elements);
            let plane = $crate::plane_from_bytes(&bytes);
            *data = carcilator_rt::native::bitvec::BitVec::from_planes($crate::WIRE_BITS, &plane, &vec![0u64; plane.len()]);
            *eom = e;
            *was_flush = wf;
            r
        }
        pub fn scemi_hdl_can_receive(_cx: &mut crate::DpiCx<'_>, pid: i32, t: u64) -> i32 {
            $crate::glue::hdl_can_receive(pid, t)
        }
        pub fn scemi_hdl_check_in(_cx: &mut crate::DpiCx<'_>, pid: i32, t: u64, n: i32, sync_control: i32) -> i32 {
            $crate::glue::hdl_check(pid, t, n, sync_control)
        }
        pub fn scemi_hdl_dispatch_in(_cx: &mut crate::DpiCx<'_>, pid: i32, t: u64) {
            $crate::glue::dispatch(pid, t);
        }
        pub fn scemi_hdl_sync_in(cx: &mut crate::DpiCx<'_>, pid: i32) {
            if $crate::glue::sync(pid) {
                cx.scemi_pipe_hdl_notify_ok_to_receive();
            }
        }
    };
}

/// The DPI wrappers of `scemi_output_pipe` (needs the export `scemi_pipe_hdl_notify_ok_to_send`).
#[macro_export]
#[allow(clippy::crate_in_macro_def)]
macro_rules! scemi_dpi_out_pipe {
    () => {
        pub fn scemi_hdl_try_send(
            _cx: &mut crate::DpiCx<'_>,
            pid: i32,
            t: u64,
            byte_offset: i32,
            num_elements: i32,
            data: &carcilator_rt::native::bitvec::BitVec,
            eom: bool,
        ) -> i32 {
            let (bytes, _unk) = $crate::bytes_from_plane(data.val_plane(), data.unk_plane(), $crate::WIRE_BYTES);
            $crate::glue::hdl_try_send(pid, t, byte_offset, num_elements, &bytes, eom)
        }
        pub fn scemi_hdl_try_flush(_cx: &mut crate::DpiCx<'_>, pid: i32, t: u64) -> i32 {
            $crate::glue::hdl_try_flush(pid, t)
        }
        pub fn scemi_hdl_can_send(_cx: &mut crate::DpiCx<'_>, pid: i32, t: u64) -> i32 {
            $crate::glue::hdl_can_send(pid, t)
        }
        pub fn scemi_hdl_autoflush(_cx: &mut crate::DpiCx<'_>, pid: i32) -> i32 {
            $crate::glue::autoflush(pid)
        }
        pub fn scemi_hdl_check_out(_cx: &mut crate::DpiCx<'_>, pid: i32, t: u64, n: i32, sync_control: i32) -> i32 {
            $crate::glue::hdl_check(pid, t, n, sync_control)
        }
        pub fn scemi_hdl_dispatch_out(_cx: &mut crate::DpiCx<'_>, pid: i32, t: u64) {
            $crate::glue::dispatch(pid, t);
        }
        pub fn scemi_hdl_sync_out(cx: &mut crate::DpiCx<'_>, pid: i32) {
            if $crate::glue::sync(pid) {
                cx.scemi_pipe_hdl_notify_ok_to_send();
            }
        }
    };
}
