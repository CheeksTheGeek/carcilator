// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The hybrid backend's `codegen` suite run against the native generator (`common` selects it).
mod common;
#[path = "../../carc-codegen-rust/tests/suites/codegen.rs"]
mod suite;
