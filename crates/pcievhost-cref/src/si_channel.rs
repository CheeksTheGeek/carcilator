//! `extern "C"` declarations of the C functions of the `si_channel` module (for differential tests).
use std::ffi::{c_double, c_int};

locked_externs! {
    pub fn SiChannelInit(node: c_int, loss_at_nyquist_db: c_double, samples_per_ui: c_int);
    pub fn SiChannelApply(tx_wave: *const c_double, nsamples: c_int, rx_wave: *mut c_double, lane: c_int, node: c_int);
    pub fn SiChannelResetLane(lane: c_int, node: c_int);
    pub fn SiChannelActive(node: c_int) -> c_int;
    pub fn SiChannelDelaySamples(node: c_int) -> c_int;
    pub fn SiChannelTaps(node: c_int) -> c_int;
    pub fn SiChannelTap(node: c_int, idx: c_int) -> c_double;
    pub fn SiChannelDcGain(node: c_int) -> c_double;
}
