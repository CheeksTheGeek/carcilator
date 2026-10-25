// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Bit sizes of types, the address space accesses are expressed in (see [`crate::access`]).

use carc_ir::{Idx, Type, TypeId, TypeTable};

/// Size in bits of every type of a design, computed once.
///
/// `Bits` is its width, `Unpacked` is `len * elem`, `Struct` the sum of its members, `Union` the
/// widest member, `Real` 64 (32 for `shortreal`). Strings, handles, events, queues, dynamic and
/// associative arrays and classes are opaque and occupy one unit: a select into them cannot be
/// narrowed, so any access covers the whole unit.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    sizes: Vec<u64>,
}

impl Layout {
    /// Compute the size of every type in `types`.
    pub fn new(types: &TypeTable) -> Self {
        let n = types.len();
        let mut memo: Vec<Option<u64>> = vec![None; n];
        let mut sizes = Vec::with_capacity(n);
        for i in 0..n {
            sizes.push(Self::size_of(types, TypeId::new(i), &mut memo, 0));
        }
        Layout { sizes }
    }

    fn size_of(types: &TypeTable, id: TypeId, memo: &mut Vec<Option<u64>>, depth: u32) -> u64 {
        if let Some(s) = memo[id.index()] {
            return s;
        }
        if depth > 64 {
            return 1;
        }
        let s = match types.get(id) {
            Type::Bits { width, .. } => u64::from(*width).max(1),
            Type::Real(k) => match k {
                carc_ir::RealKind::ShortReal => 32,
                _ => 64,
            },
            Type::Unpacked { elem, range } => {
                u64::from(range.len()) * Self::size_of(types, *elem, memo, depth + 1)
            }
            Type::Struct { fields } => fields
                .iter()
                .map(|(_, t)| Self::size_of(types, *t, memo, depth + 1))
                .sum::<u64>()
                .max(1),
            Type::Union { fields } => fields
                .iter()
                .map(|(_, t)| Self::size_of(types, *t, memo, depth + 1))
                .max()
                .unwrap_or(1)
                .max(1),
            Type::Enum { base, .. } => Self::size_of(types, *base, memo, depth + 1),
            _ => 1,
        };
        memo[id.index()] = Some(s);
        s
    }

    /// Size in bits (at least 1).
    #[inline]
    pub fn bits(&self, ty: TypeId) -> u64 {
        self.sizes.get(ty.index()).copied().unwrap_or(1)
    }

    /// Bit offset of member `idx` of an unpacked struct.
    pub fn field_offset(&self, types: &TypeTable, ty: TypeId, idx: u32) -> Option<(u64, TypeId)> {
        match types.get(ty) {
            Type::Struct { fields } => {
                let f = fields.get(idx as usize)?;
                let off = fields[..idx as usize]
                    .iter()
                    .map(|(_, t)| self.bits(*t))
                    .sum();
                Some((off, f.1))
            }
            Type::Union { fields } => fields.get(idx as usize).map(|f| (0, f.1)),
            _ => None,
        }
    }
}

