// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Generated per-kind payload structs (`<Kind>Data`) and the placeholder value
//! types they use. The placeholders (`VVarType`, `V3Number`, `FileLineRef`, ...)
//! are opaque newtypes until the owning tasks supply real definitions.
#![allow(clippy::all, missing_docs)]

pub use crate::attr::{VBasicDTypeKwd, VBasicTypeKey, VNumRange, VSelfPointerText, VTimescale};
pub use crate::number::V3Number;
use crate::{Ast, NodeId, NodeKind};
use std::collections::{BTreeMap, BTreeSet};

include!(concat!(env!("OUT_DIR"), "/data_gen.rs"));
