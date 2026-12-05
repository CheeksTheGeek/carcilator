// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UFS models written from JESD220 (UFS 3.1 and 4.0), JESD223 (UFSHCI 2.1 and 5.0) and the UniPro service boundary: UPIU codec, device,
//! host controller, driver and a rule checker with cited rule IDs (docs: `docs/ref/ufs/README.md`, catalogue `docs/ref/ufs/rules.md`).
//! M-PHY and UniPro are separate MIPI specifications that are not part of the licensed texts used here: the link is modelled at the
//! UniPro T_CO_SAP (a message per UPIU with EOM), everything below that boundary is "defined here".

#![allow(
    clippy::collapsible_if,
    clippy::collapsible_match,
    clippy::manual_is_multiple_of,
    clippy::unnecessary_cast,
    clippy::too_many_arguments,
    clippy::field_reassign_with_default,
    clippy::needless_range_loop,
    clippy::type_complexity,
    clippy::new_without_default,
    clippy::identity_op,
    clippy::manual_range_contains,
    clippy::result_large_err,
    clippy::large_enum_variant,
    clippy::overly_complex_bool_expr,
    clippy::nonminimal_bool
)]

pub mod chk;
pub mod desc;
pub mod dev;
pub mod drv;
pub mod hchk;
pub mod hci;
pub mod mcq;
pub mod mem;
pub mod rev;
pub mod rpmb;
pub mod rpmb_adv;
pub mod rules;
pub mod scen;
pub mod scsi;
pub mod sha;
pub mod sys;
pub mod upiu;

pub use periph::{Ps, Violation};

/// The defect of `all` whose `Debug` name is `name` (the Carcilator plusargs name defects).
pub fn find_fault<T: Copy + std::fmt::Debug>(all: &[T], name: &str) -> Option<T> {
    all.iter().copied().find(|f| format!("{f:?}") == name)
}
