// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Generated per-kind payload structs (`<Kind>Data`) and the placeholder value
//! types they use. The placeholders (`VVarType`, `V3Number`, `FileLineRef`, ...)
//! are opaque newtypes until the owning tasks supply real definitions.
#![allow(clippy::all, missing_docs)]

use crate::NodeId;
use std::collections::{BTreeMap, BTreeSet};

include!(concat!(env!("OUT_DIR"), "/data_gen.rs"));
