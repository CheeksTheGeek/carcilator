// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Storage accesses at place granularity, and sorted interval sets over them.
//!
//! Every variable is addressed in a flat *bit space*: a `Bits` variable occupies `width` bits,
//! an unpacked array `len * size(elem)`, an unpacked struct the sum of its members, and every
//! other type (real aside) one opaque unit (see [`crate::layout`]). A place with only constant
//! selects maps to one exact half-open interval `[lo, hi)` of that space. A place with a
//! non-constant select maps to the interval of the longest static prefix (LRM 11.5.3) and is
//! marked inexact.

use carc_ir::define_id;

define_id!(
    /// A storage root inside one Definition's analysis: a variable, a hierarchical variable, a
    /// package variable or the class heap.
    SlotId,
    "s"
);

/// One access to the half-open bit interval `[lo, hi)` of a slot.
///
/// `exact` is true when the interval is exactly the touched bits (all selects constant), and
/// false when it is the longest static prefix of a dynamic select: some bits within it are touched.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Access {
    /// The storage root.
    pub slot: SlotId,
    /// First bit.
    pub lo: u64,
    /// One past the last bit.
    pub hi: u64,
    /// See the type docs.
    pub exact: bool,
}

impl Access {
    /// True if the two accesses are on the same slot and their intervals intersect.
    #[inline]
    pub fn overlaps(&self, o: &Access) -> bool {
        self.slot == o.slot && self.lo < o.hi && o.lo < self.hi
    }
}

/// A set of accesses, sorted by `(slot, lo)` and coalesced so that no two intervals of one slot
/// overlap or touch. The union of exact intervals stays exact; merging with an inexact interval
/// gives an inexact one.
#[derive(Clone, PartialEq, Eq, Hash, Default, Debug)]
pub struct AccessSet {
    v: Vec<Access>,
}

impl AccessSet {
    /// The empty set.
    pub const fn new() -> Self {
        AccessSet { v: Vec::new() }
    }

    /// Normalise an arbitrary list of accesses (sort and coalesce).
    pub fn from_raw(mut raw: Vec<Access>) -> Self {
        raw.retain(|a| a.lo < a.hi);
        raw.sort_unstable_by_key(|a| (a.slot, a.lo, a.hi));
        let mut out: Vec<Access> = Vec::with_capacity(raw.len());
        for a in raw {
            match out.last_mut() {
                Some(c) if c.slot == a.slot && a.lo <= c.hi => {
                    c.hi = c.hi.max(a.hi);
                    c.exact &= a.exact;
                }
                _ => out.push(a),
            }
        }
        AccessSet { v: out }
    }

    /// Number of intervals.
    pub fn len(&self) -> usize {
        self.v.len()
    }
    /// True if empty.
    pub fn is_empty(&self) -> bool {
        self.v.is_empty()
    }
    /// The intervals in `(slot, lo)` order.
    pub fn as_slice(&self) -> &[Access] {
        &self.v
    }
    /// Iterate.
    pub fn iter(&self) -> std::slice::Iter<'_, Access> {
        self.v.iter()
    }
    /// The intervals of one slot.
    pub fn for_slot(&self, slot: SlotId) -> &[Access] {
        let s = self.v.partition_point(|a| a.slot < slot);
        let e = self.v.partition_point(|a| a.slot <= slot);
        &self.v[s..e]
    }
    /// True if any interval touches `slot`.
    pub fn touches(&self, slot: SlotId) -> bool {
        !self.for_slot(slot).is_empty()
    }

    /// The same intervals on other slots (`f` renames a slot; two slots may become one).
    pub fn map_slots(&self, f: impl Fn(SlotId) -> SlotId) -> AccessSet {
        AccessSet::from_raw(
            self.v
                .iter()
                .map(|a| Access {
                    slot: f(a.slot),
                    ..*a
                })
                .collect(),
        )
    }

    /// Union of two sets.
    pub fn union(&self, o: &AccessSet) -> AccessSet {
        if o.is_empty() {
            return self.clone();
        }
        if self.is_empty() {
            return o.clone();
        }
        let mut raw = Vec::with_capacity(self.v.len() + o.v.len());
        raw.extend_from_slice(&self.v);
        raw.extend_from_slice(&o.v);
        AccessSet::from_raw(raw)
    }

    /// True if some interval of `self` intersects some interval of `o`.
    pub fn overlaps(&self, o: &AccessSet) -> bool {
        let (mut i, mut j) = (0, 0);
        while i < self.v.len() && j < o.v.len() {
            let (a, b) = (&self.v[i], &o.v[j]);
            if a.slot < b.slot {
                i += 1;
            } else if b.slot < a.slot {
                j += 1;
            } else if a.hi <= b.lo {
                i += 1;
            } else if b.hi <= a.lo {
                j += 1;
            } else {
                return true;
            }
        }
        false
    }

    /// True if `a` intersects some interval of the set.
    pub fn overlaps_access(&self, a: &Access) -> bool {
        self.for_slot(a.slot)
            .iter()
            .any(|b| b.lo < a.hi && a.lo < b.hi)
    }

    /// `self` minus the bits of `o`. Pieces keep the exactness of the interval they came from.
    pub fn subtract(&self, o: &AccessSet) -> AccessSet {
        if o.is_empty() || self.is_empty() {
            return self.clone();
        }
        let mut out = Vec::with_capacity(self.v.len());
        let mut j = 0;
        for a in &self.v {
            while j < o.v.len() && o.v[j].slot < a.slot {
                j += 1;
            }
            let mut cur = a.lo;
            let mut k = j;
            while k < o.v.len() && o.v[k].slot == a.slot && o.v[k].lo < a.hi {
                let b = &o.v[k];
                if b.hi > cur {
                    if b.lo > cur {
                        out.push(Access {
                            lo: cur,
                            hi: b.lo,
                            ..*a
                        });
                    }
                    cur = cur.max(b.hi);
                }
                k += 1;
            }
            if cur < a.hi {
                out.push(Access { lo: cur, ..*a });
            }
        }
        AccessSet { v: out }
    }
}

impl<'a> IntoIterator for &'a AccessSet {
    type Item = &'a Access;
    type IntoIter = std::slice::Iter<'a, Access>;
    fn into_iter(self) -> Self::IntoIter {
        self.v.iter()
    }
}

/// Accumulates accesses before normalisation.
#[derive(Clone, Default, Debug)]
pub struct AccessBuf {
    pub(crate) v: Vec<Access>,
}

impl AccessBuf {
    /// Append one access.
    #[inline]
    pub fn push(&mut self, a: Access) {
        self.v.push(a);
    }
    /// Append all accesses of a set.
    pub fn extend_set(&mut self, s: &AccessSet) {
        self.v.extend_from_slice(s.as_slice());
    }
    /// Normalise.
    pub fn finish(self) -> AccessSet {
        AccessSet::from_raw(self.v)
    }
    /// True if nothing was added.
    pub fn is_empty(&self) -> bool {
        self.v.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use carc_ir::Idx;

    fn a(slot: usize, lo: u64, hi: u64, exact: bool) -> Access {
        Access {
            slot: SlotId::new(slot),
            lo,
            hi,
            exact,
        }
    }

    #[test]
    fn coalesce_and_exactness() {
        let s = AccessSet::from_raw(vec![
            a(1, 8, 12, true),
            a(0, 0, 4, true),
            a(0, 4, 6, true),
            a(1, 10, 20, false),
        ]);
        assert_eq!(s.as_slice(), &[a(0, 0, 6, true), a(1, 8, 20, false)]);
    }

    #[test]
    fn subtract_splits() {
        let r = AccessSet::from_raw(vec![a(0, 0, 16, true)]);
        let w = AccessSet::from_raw(vec![a(0, 4, 8, true), a(0, 12, 14, false)]);
        assert_eq!(
            r.subtract(&w).as_slice(),
            &[a(0, 0, 4, true), a(0, 8, 12, true), a(0, 14, 16, true)]
        );
        assert!(r.overlaps(&w));
        assert!(!r.subtract(&r).overlaps(&r));
    }
}
