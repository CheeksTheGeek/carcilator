//! Waveform trace runtime: VCD, FST and SAIF writers behind one backend-neutral API.
//!
//! Ports of Verilator 5.053's `verilated_vcd_c`, `fstcpp` + `verilated_fst_c` and
//! `verilated_saif_c`.  Declare scopes and signals up front, then per step call
//! [`Tracer::set_time`] and [`Tracer::change`].

pub mod cfmt;
pub mod fst;
pub mod lrm;
pub mod ports;
pub mod prefix;
pub mod saif;
pub mod tracer;
pub mod types;
pub mod vcd;
pub mod vcdparse;

pub use tracer::{Backend, EnumDecl, TraceConfig, Tracer};
pub use types::*;
