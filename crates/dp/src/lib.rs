// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Simulator-independent DisplayPort models (VESA DisplayPort Standard 2.0; `docs/ref/dp/README.md`).

pub mod audio;
pub mod aux;
pub mod branch;
pub mod c128;
pub mod c8b10b;
pub mod chk;
pub mod connoff;
pub mod dpcd_table;
pub mod dsc;
pub mod fec;
pub mod fec128;
pub mod fecbw;
pub mod fecchk;
pub mod link;
pub mod link128;
pub mod dual;
pub mod lt;
pub mod lttpr;
pub mod lttprchk;
pub mod ml;
pub mod pr;
pub mod pwr;
pub mod mdp;
pub mod mst128;
pub mod mutation;
pub mod mst;
pub mod mstvid;
pub mod rev;
pub mod rules;
pub mod rx;
pub mod sbchk;
pub mod sbdev;
pub mod sbmsg;
pub mod sdp;
pub mod sdps;
pub mod sink;
pub mod v128;
pub mod sym;

pub use chk::Checker;
pub use rules::Rule;
