// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CXL models written from the Compute Express Link Specification (revisions 1.0 to 4.0; rules are based on 3.2 / 4.0 and carry the revision they first appeared in,
//! see `docs/ref/cxl/history.md`). Pure Rust, simulator independent. Source text is licensed and is not committed; citations are short.

#![allow(
    clippy::collapsible_if,
    clippy::collapsible_match,
    clippy::question_mark,
    clippy::unnecessary_cast,
    clippy::too_many_arguments,
    clippy::needless_range_loop,
    clippy::manual_is_multiple_of,
    clippy::new_without_default,
    clippy::type_complexity,
    clippy::field_reassign_with_default,
    clippy::identity_op,
    clippy::manual_range_contains,
    clippy::result_unit_err,
    clippy::len_without_is_empty
)]

pub mod mutation;
#[macro_use]
pub mod rules;
pub mod flex;
pub mod report;

pub use report::Reporter;
pub use rules::Rule;
pub mod msg;
pub mod slots;
pub mod slots_data;
pub mod iodll;
pub mod dllchk;
pub mod retry256;
pub mod chkretry;
pub mod aesgcm;
pub mod ide;
pub mod flit68;
pub mod ll;
pub mod llchk;
pub mod link68;
pub mod armux;
pub mod amlink;
pub mod flit256;
pub mod phy256;
pub mod chk256;
pub mod link256;
pub mod hist_data;
pub mod rev;
pub mod mon;
pub mod port;
pub mod cfg;
pub mod iochk;
pub mod tl;
pub mod hdm;
pub mod faults;
pub mod switch;
pub mod swcfg;
pub mod swacs;
pub mod swref;
pub mod mfd;
