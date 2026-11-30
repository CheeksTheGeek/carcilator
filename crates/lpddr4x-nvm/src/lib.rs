// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD326-4A LPDDR4X-NVM device model at the pins (docs/design/lpddr4x-nvm.md). A dual-port non-volatile memory: a read-only LPDDR4X
//! port (four alternative read transactions, MRR/MRW, training, power-down) and a QSPI port that programs and erases, with the Bank
//! Allocation Register, interrupt output and device / interface resets. See README.md for the API, the `eval` contract and the rules.

mod cbt;
pub mod command;
pub mod config;
pub mod device;
mod exec;
#[rustfmt::skip]
pub mod generated;
pub mod memory;
pub mod mr;
#[cfg(feature = "mutation")]
pub mod mutation;
pub mod nvm;
mod out;
pub mod pins;
pub mod report;
pub mod rules;
pub mod spec;
pub mod spi;
pub mod timing;

pub use config::{BlSupport, CheckMode, Config, ConfigError, MsvCfg, NvmCfg, Options, ReadProto, Uninit};
pub use device::Device;
pub use memory::{Array, B4};
pub use pins::{Bits, OdtState, PinsIn, PinsOut};
pub use rules::{Owner, Rule, Violation};
pub use timing::{Limit, Timings};

/// The limit a check of `rule` uses (identity unless built with the `mutation` feature and `LP4NVM_MUTATE` names the rule).
#[inline(always)]
pub(crate) fn lim(rule: Rule, l: Limit) -> Limit {
    #[cfg(feature = "mutation")]
    {
        mutation::limit(rule, l)
    }
    #[cfg(not(feature = "mutation"))]
    {
        let _ = rule;
        l
    }
}

/// Offset of a literal limit of the checker (0 unless mutated).
#[inline(always)]
pub(crate) fn lit(key: &str) -> i64 {
    #[cfg(feature = "mutation")]
    {
        mutation::lit(key)
    }
    #[cfg(not(feature = "mutation"))]
    {
        let _ = key;
        0
    }
}
