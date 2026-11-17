// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The training-run watchdog of the build-time self-profile (lane v9-selfpgo, `docs/spikes/v9-selfpgo.md`).
//!
//! `carcilator --binary` builds an instrumented model, runs it for a few seconds and rebuilds with the profile. The
//! instrumented model writes its profile only when the process exits normally, so a run that is stopped by a signal
//! leaves nothing. With `CARC_SELF_PROFILE_SECS=<seconds>` in the environment the generated `main` starts a thread that
//! sleeps that long and then calls `exit(`[`CUT_EXIT`]`)`, which runs the profile writer (and flushes stdout). A testbench that
//! finishes earlier ends the run first. Without the variable (every normal run) [`arm`] returns at once.

/// Exit status of a run that the watchdog stopped (a testbench that finished by itself exits with its own status).
pub const CUT_EXIT: i32 = 91;

/// Start the watchdog when `CARC_SELF_PROFILE_SECS` names a positive number of seconds; true when it was started.
pub fn arm() -> bool {
    let Some(secs) = std::env::var("CARC_SELF_PROFILE_SECS")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s > 0.0)
    else {
        return false;
    };
    std::thread::Builder::new()
        .name("carc-self-profile".into())
        .spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs_f64(secs));
            // SAFETY: `exit` runs the atexit handlers (the profile writer); this is the end of a training run.
            unsafe { libc::exit(CUT_EXIT) }
        })
        .is_ok()
}
