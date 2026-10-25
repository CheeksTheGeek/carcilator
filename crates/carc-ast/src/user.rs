// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `user1()..user4()` scratch values (V3Ast.h `VNUser`, `VNUser1InUse`...).
//!
//! Verilator stores four `VNUser` words in every node, guarded by a global "in use" flag
//! per slot and a global generation (`s_user1Cntgbl`) so that `clear()` is O(1): stale
//! values read back as zero. Here a [`UserGuard`] *owns* the values of one slot for the
//! lifetime of the guard; it does not borrow the [`Ast`], so a visitor can hold it while
//! editing the tree. Acquiring a slot that is live panics (Verilator's
//! `UASSERT(!s_userBusy, "Conflicting use of user1p")`), and the slot's generation
//! counter is bumped on acquisition and on [`UserGuard::clear`].

use crate::{Ast, NodeId};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Shared state of one `userN` slot.
#[derive(Debug, Default)]
pub struct UserSlot {
    in_use: AtomicBool,
    generation: AtomicU64,
}

/// Scoped ownership of slot `N` (1..=4) holding a `T` per node. Default `T` is "unset".
#[derive(Debug)]
pub struct UserGuard<const N: usize, T: Copy + Default> {
    slot: Arc<UserSlot>,
    vals: Vec<T>,
}

impl Ast {
    /// `VNUserNInUse`: claim slot `N` for the guard's lifetime.
    ///
    /// # Panics
    /// If slot `N` is already claimed.
    pub fn user_in_use<const N: usize, T: Copy + Default>(&self) -> UserGuard<N, T> {
        assert!((1..=4).contains(&N), "user slot must be 1..=4");
        let slot = Arc::clone(&self.user[N - 1]);
        let was = slot.in_use.swap(true, Ordering::AcqRel);
        assert!(!was, "Conflicting use of user{N}: slot already in use");
        slot.generation.fetch_add(1, Ordering::AcqRel);
        UserGuard {
            slot,
            vals: Vec::new(),
        }
    }

    /// Generation counter of slot `n` (`s_userNCntGbl`): bumped by every acquisition and
    /// every [`UserGuard::clear`].
    pub fn user_generation(&self, n: usize) -> u64 {
        self.user[n - 1].generation.load(Ordering::Acquire)
    }
}

impl<const N: usize, T: Copy + Default> UserGuard<N, T> {
    /// `userNu()`: the value for `id`, `T::default()` if unset since the last clear.
    pub fn get(&self, id: NodeId) -> T {
        self.vals.get(id.index()).copied().unwrap_or_default()
    }

    /// Mutable access to the value for `id` (`userNu(v)` writes).
    pub fn get_mut(&mut self, id: NodeId) -> &mut T {
        let i = id.index();
        if i >= self.vals.len() {
            self.vals.resize(i + 1, T::default());
        }
        &mut self.vals[i]
    }

    /// Set the value for `id`.
    pub fn set(&mut self, id: NodeId, v: T) {
        *self.get_mut(id) = v;
    }

    /// `VNUserNInUse::clear()`: O(1) in Verilator (generation bump); every value reads as
    /// default afterwards.
    pub fn clear(&mut self) {
        self.slot.generation.fetch_add(1, Ordering::AcqRel);
        self.vals.clear();
    }
}

impl<const N: usize, T: Copy + Default> Drop for UserGuard<N, T> {
    fn drop(&mut self) {
        self.slot.in_use.store(false, Ordering::Release);
    }
}
