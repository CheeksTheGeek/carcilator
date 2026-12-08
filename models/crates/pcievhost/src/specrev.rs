// SPDX-License-Identifier: GPL-3.0-or-later
//! The PCI Express Base Specification revision a checker applies (`spec_rev`).
//!
//! The per-rule version history lives in the `pcie-rev` crate (`docs/ref/pcie-versions.md`); this crate cannot depend on it (licence), so a
//! checker takes a [`RevFilter`]: the revision and a function that says whether a rule ID exists at it (`pcie_rev::applies_index` is that
//! function over the history table); the default filter is revision 6.0 and keeps every rule, so a checker without the setting behaves
//! exactly as it did before.
//!
//! The few limits that differ between revisions and that a checker of this crate needs are methods of [`SpecRev`]; the `pcie-rev` test
//! `pcievhost_limits_agree` pins them to `pcie_rev::Limits`.

/// A Base Specification revision (Base 1.1 is not modelled: no text of it was read).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum SpecRev {
    V1_0,
    V2_0,
    V3_0,
    V4_0,
    V5_0,
    #[default]
    V6_0,
}

impl SpecRev {
    pub const ALL: [SpecRev; 6] = [SpecRev::V1_0, SpecRev::V2_0, SpecRev::V3_0, SpecRev::V4_0, SpecRev::V5_0, SpecRev::V6_0];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        ["1.0", "2.0", "3.0", "4.0", "5.0", "6.0"][self.index()]
    }

    pub fn parse(s: &str) -> Option<SpecRev> {
        SpecRev::ALL.into_iter().find(|r| r.label() == s.trim())
    }

    /// Is the data rate (0.1 GT/s: 25, 50, 80, 160, 320, 640) defined by this revision?
    pub fn rate_defined(self, gts_x10: u32) -> bool {
        let first = match gts_x10 {
            25 => SpecRev::V1_0,
            50 => SpecRev::V2_0,
            80 => SpecRev::V3_0,
            160 => SpecRev::V4_0,
            320 => SpecRev::V5_0,
            640 => SpecRev::V6_0,
            _ => return false,
        };
        self >= first
    }

    /// Detect.Quiet timeout in ms: 64 in Base 1.0 ("Next state is Detect.Active after a 64 ms timeout"), 12 from 2.0.
    pub fn detect_quiet_ms(self) -> u64 {
        if self >= SpecRev::V2_0 { 12 } else { 64 }
    }

    /// Polling.Active timeout in ms: none in Base 1.0, 24 from 2.0 ("Otherwise, after a 24 ms timeout the next state is ...").
    pub fn polling_active_ms(self) -> Option<u64> {
        if self >= SpecRev::V2_0 { Some(24) } else { None }
    }

    /// The Completion Timeout bounds `(lower, upper)` in microseconds for the Completion Timeout Value `value` of Device Control 2 (bits 3:0).
    /// Base 1.0 has no Device Control 2 ("must not expire in less than 10 ms", "must expire if a Request is not completed in 50 ms"): every
    /// value is the one range 10 ms to 50 ms. From 2.0: 0000b the default range 50 us to 50 ms; Range A 0001b 50 us to 100 us, 0010b 1 ms to
    /// 10 ms; Range B 0101b 16 ms to 55 ms, 0110b 65 ms to 210 ms; Range C 1001b 260 ms to 900 ms, 1010b 1 s to 3.5 s; Range D 1101b 4 s to
    /// 13 s, 1110b 17 s to 64 s; every other value is reserved (`None`). (`pcie_rev::Limits::cto_bounds_us` is the same table; the pcie-rev test
    /// `pcievhost_limits_agree` compares all sixteen values at all six revisions.)
    pub fn cto_bounds_us(self, value: u8) -> Option<(u64, u64)> {
        if self < SpecRev::V2_0 {
            return Some((10_000, 50_000));
        }
        Some(match value & 0xF {
            0b0000 => (50, 50_000),
            0b0001 => (50, 100),
            0b0010 => (1_000, 10_000),
            0b0101 => (16_000, 55_000),
            0b0110 => (65_000, 210_000),
            0b1001 => (260_000, 900_000),
            0b1010 => (1_000_000, 3_500_000),
            0b1101 => (4_000_000, 13_000_000),
            0b1110 => (17_000_000, 64_000_000),
            _ => return None,
        })
    }

    /// x12 and x32 are Link widths (Base 1.0 to 5.0; 6.0 lists x1, x2, x4, x8, x16).
    pub fn x12_x32_widths(self) -> bool {
        self < SpecRev::V6_0
    }
}

/// Does rule `id` exist at the revision?
/// (the revision is passed as `SpecRev::index()`, so that the table can live in a crate that does not depend on this one)
pub type Applies = fn(&str, usize) -> bool;

/// The revision a checker applies and the rule table that goes with it.
#[derive(Clone, Copy)]
pub struct RevFilter {
    pub rev: SpecRev,
    pub applies: Applies,
}

impl Default for RevFilter {
    fn default() -> Self {
        RevFilter { rev: SpecRev::V6_0, applies: |_, _| true }
    }
}

impl std::fmt::Debug for RevFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RevFilter({})", self.rev.label())
    }
}

impl RevFilter {
    /// Is a violation of rule `id` reported at this revision?
    pub fn keeps(&self, id: &str) -> bool {
        self.rev == SpecRev::V6_0 || (self.applies)(id, self.rev.index())
    }

    /// The findings of a pure checking function (`retfwd::check_*`, `retltssm::check`, `l0plink::check*`: `(rule id, text)` pairs) that exist at
    /// this revision.
    pub fn keep_found<T>(&self, found: Vec<(&'static str, T)>) -> Vec<(&'static str, T)> {
        found.into_iter().filter(|(id, _)| self.keeps(id)).collect()
    }

    /// The same table at another revision.
    pub fn at(self, rev: SpecRev) -> RevFilter {
        RevFilter { rev, applies: self.applies }
    }
}

/// A stand-in rule table for the tests of this crate (which depends on no revision table): whether rule `id` "exists" at revision index `rev` is a fixed, arbitrary function of both, so
/// that a test can tell a filter that consults the table (and the revision) from one that keeps everything or nothing. The real table (`pcie_rev::applies_index`) is judged against its
/// independent oracle, for every rule ID of this crate, by `crates/pcie-rev/tests/rule_tables_pcievhost.rs`.
#[cfg(test)]
pub(crate) fn test_applies(id: &str, rev: usize) -> bool {
    !(id.len() + rev + usize::from(id.as_bytes()[id.len() - 1])).is_multiple_of(3)
}
