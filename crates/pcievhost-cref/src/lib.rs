//! The C leaf modules of pcieVhost, linked for differential tests. Each module's `extern "C"` declarations live in
//! `src/<module>.rs` (one file per Rust module of the port).
#![allow(non_snake_case, non_camel_case_types, clippy::all)]
//! Thread-safety of the oracle. The C leaf modules keep process-wide statics and initialise some of them lazily and without
//! synchronisation (`if (!ready) init()`). Two different cures, the C sources staying byte-identical to upstream:
//!  * pure constant tables (`fec.c` GF tables, `codec_gen3.c` seed table, `flit6_codec.c` GF fields) are built once, before `main`, by the
//!    constructor in `c/init.c` (linked whole-archive); the lazily built content is a constant, so building it early is unobservable;
//!  * the per-node lazy state of the SI family (`codec_si.c` `SiNodeInited`, `si_pam4.c` `SiP4Node[].inited`; the first call after
//!    `SiConfigure` / EQ setters re-runs a node init that resets lane state) must NOT be hoisted (the Rust port mirrors "initialise on
//!    first use"), so every entry point of the SI modules runs under one process-wide lock, [`si_guard`]. Calls are then atomic and a
//!    cold node is initialised exactly once, by whichever caller gets in first.
use std::sync::{Mutex, MutexGuard};

static SI_LOCK: Mutex<()> = Mutex::new(());

/// The lock every SI-family C entry point runs under (not re-entrant: the C functions never call back into Rust).
pub fn si_guard() -> MutexGuard<'static, ()> {
    SI_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Declares C functions like `unsafe extern "C" { pub fn f(a: T) -> R; }` but exports same-named `unsafe fn`s that hold [`si_guard`]
/// around the call.
macro_rules! locked_externs {
    ($( $(#[$m:meta])* pub fn $name:ident( $($arg:ident : $ty:ty),* $(,)? ) $(-> $ret:ty)? ; )*) => {
        mod raw {
            #[allow(unused_imports)]
            use super::*;
            unsafe extern "C" { $( pub fn $name( $($arg : $ty),* ) $(-> $ret)? ; )* }
        }
        $(
            $(#[$m])*
            /// # Safety
            /// As for the C function of the same name; the call runs under [`crate::si_guard`].
            pub unsafe fn $name( $($arg : $ty),* ) $(-> $ret)? {
                let _g = $crate::si_guard();
                // SAFETY: forwarded under the caller's contract.
                unsafe { raw::$name( $($arg),* ) }
            }
        )*
    };
}

pub mod pcicrc32;
pub mod codec;
pub mod codec_gen3;
pub mod framing_gen3;
pub mod fec;
pub mod flit6_codec;
pub mod flit;
pub mod flit_stream;
pub mod flit_dlp;
pub mod tlp_prefix;
pub mod gen6_flit;
pub mod gen6_nego;
pub mod mod_ts;
pub mod ts_retimer;
pub mod skp_sched;
pub mod ltssm_rate;
pub mod si_codec_si;
pub mod si_channel;
pub mod si_eq;
pub mod si_noise;
pub mod si_margin;
pub mod si_com;
pub mod si_pam4;
pub mod si_stateye;
pub mod si_compliance;
pub mod si_gen7;
pub mod si_ssc;
