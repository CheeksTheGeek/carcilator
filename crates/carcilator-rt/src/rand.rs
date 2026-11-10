// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Random number generation.
//!
//! Ports `VlRNG` (`verilated_types.h:283`, `verilated.cpp:451-541`: SplitMix64 seeding and
//! xoroshiro128** stepping) and the `VL_RANDOM*` / `VL_RAND_RESET*` / `VL_SCOPED_RAND_RESET*`
//! helpers (`verilated.cpp:547-672`, `verilated_funcs.h:91-103`). The thread RNG lives in the
//! [`Context`] and is lazily reseeded after [`Context::set_rand_seed`], which is the eager
//! equivalent of Verilator's `s_randSeedEpoch` check in `VlRNG::vl_thread_rng`.

use crate::context::Context;
use std::ffi::c_long;

unsafe extern "C" {
    fn lrand48() -> c_long;
}

/// SplitMix64 step (`vl_splitmix64`, `verilated.cpp:451`): returns `(new_x, output)`.
#[inline]
fn splitmix64(x: u64) -> (u64, u64) {
    let x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (x, z ^ (z >> 31))
}

/// `vl_rng_state_from_seed` (`verilated.cpp:470`).
#[inline]
fn state_from_seed(seed: u64) -> [u64; 2] {
    let (x1, o1) = splitmix64(seed);
    let (_, o2) = splitmix64(x1);
    [o1, o2]
}

/// `vl_rng_result` (`verilated.cpp:475`): `rotl(s0 * 5, 7) * 9`.
#[inline]
fn result(state: &[u64; 2]) -> u64 {
    state[0].wrapping_mul(5).rotate_left(7).wrapping_mul(9)
}

/// `vl_rng_compute_new_state` (`verilated.cpp:480`).
#[inline]
fn next_state(state: &[u64; 2]) -> [u64; 2] {
    let s0 = state[0];
    let s1 = state[1] ^ s0;
    [s0.rotate_left(24) ^ s1 ^ (s1 << 16), s1.rotate_left(37)]
}

/// Verilator's `VlRNG`: a xoroshiro128** generator with SplitMix64 seeding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VlRng {
    state: [u64; 2],
}

impl VlRng {
    /// `VlRNG(uint64_t seed)`.
    #[inline]
    pub fn new(seed: u64) -> Self {
        Self {
            state: state_from_seed(seed),
        }
    }

    /// `VlRNG()`: seed from two draws of `parent` (the current process or thread RNG,
    /// IEEE 1800-2023 18.14.1).
    pub fn from_parent(parent: &mut VlRng) -> Self {
        let s0 = parent.rand64();
        let s1 = parent.rand64();
        Self { state: [s0, s1] }
    }

    /// `srandom`.
    #[inline]
    pub fn srandom(&mut self, seed: u64) {
        self.state = state_from_seed(seed);
    }

    /// `rand64`.
    #[inline]
    pub fn rand64(&mut self) -> u64 {
        let r = result(&self.state);
        self.state = next_state(&self.state);
        r
    }

    /// `get_randstate`: `R` followed by 32 letters `a..p`, one per nibble of the state
    /// in memory (little-endian) order.
    pub fn get_randstate(&self) -> String {
        let mut out = String::from("R");
        for w in &self.state {
            for b in w.to_le_bytes() {
                out.push(char::from(b'a' + (b >> 4)));
                out.push(char::from(b'a' + (b & 15)));
            }
        }
        out
    }

    /// `set_randstate`. Returns false (state unchanged) for a string not produced by
    /// [`get_randstate`](Self::get_randstate); the caller prints Verilator's warning
    /// `%Warning: set_randstate ignored as state string not from get_randstate`.
    pub fn set_randstate(&mut self, state: &str) -> bool {
        let s = state.as_bytes();
        if s.len() != 33 || s[0] != b'R' {
            return false;
        }
        let mut bytes = [0u8; 16];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = (((s[1 + i * 2].wrapping_sub(b'a')) & 15) << 4)
                | ((s[1 + i * 2 + 1].wrapping_sub(b'a')) & 15);
        }
        self.state = [
            u64::from_le_bytes(bytes[0..8].try_into().unwrap()),
            u64::from_le_bytes(bytes[8..16].try_into().unwrap()),
        ];
        true
    }
}

/// `vl_sys_rand32` (`verilated.cpp:547`): `(lrand48() << 16) ^ lrand48()`, truncated.
fn sys_rand32() -> u32 {
    // SAFETY: lrand48 has no preconditions; the mutex in the C++ only guards its global state.
    let a = unsafe { lrand48() };
    let b = unsafe { lrand48() };
    ((a << 16) ^ b) as u32
}

/// `VerilatedContextImp::randSeedDefault64` (`verilated.cpp:3776`).
fn seed_default64(seed: i32) -> u64 {
    if seed != 0 {
        // static_cast<uint64_t>(int) sign-extends
        let s = i64::from(seed) as u64;
        (s << 32) ^ s
    } else {
        (u64::from(sys_rand32()) << 32) ^ u64::from(sys_rand32())
    }
}

/// `pickRandomSeed` (`verilated.cpp:3635`): used for `+verilator+seed+0`.
pub(crate) fn pick_random_seed() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    // Verilator mixes steady_clock and system_clock; std has no steady-clock epoch, so the
    // process id stands in for it.
    let t1 = u64::from(std::process::id()) << 20;
    let t2 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(1);
    let seed = splitmix64(t1 ^ t2).1 & 0x7fff_ffff;
    if seed == 0 { 1 } else { seed }
}

/// The RNG of one process (IEEE 1800-2023 18.14.1). A static process has only a `key` (its
/// instance and process index) and is seeded from it on first use; a dynamic child (a `fork`
/// branch) is seeded from its parent's RNG when it is created.
#[derive(Clone, Debug, Default)]
pub struct ProcRng {
    pub(crate) rng: Option<VlRng>,
    pub(crate) key: u64,
}

/// Slots at or above this are static units that draw numbers (see `Context::rng_scope_unit`).
const UNIT_SLOT: u32 = 0x8000_0000;

/// Puts the previous process's RNG slot back when a static unit that drew numbers ends.
pub struct RngScope(*mut Context, u32);

impl Drop for RngScope {
    fn drop(&mut self) {
        // SAFETY: the guard lives inside the call of the unit that borrowed the context.
        unsafe { (*self.0).cur_rng = self.1 };
    }
}

impl Context {
    /// Use one global random stream for every process (`--legacy-random-stream`: Verilator's
    /// single `vl_thread_rng`) instead of the per-process RNGs of 18.14.
    pub fn set_legacy_random_stream(&mut self, on: bool) {
        self.rng_legacy = on;
        self.cur_rng = 0;
    }

    /// The scheduler resumes the process in `slot` (thread id + 1; 0: no process).
    #[inline(always)]
    pub fn rng_enter(&mut self, slot: u32) -> u32 {
        std::mem::replace(&mut self.cur_rng, if self.rng_legacy { 0 } else { slot })
    }

    /// Run as the static process with `key` (a unit of the static schedule that draws numbers;
    /// `idx` numbers such units): its RNG is the one the process of that key owns (the
    /// event-driven thread with the same key, when it has one). The guard puts the previous
    /// process back.
    #[inline]
    pub fn rng_scope_unit(&mut self, idx: u32, key: u64) -> RngScope {
        let prev = self.cur_rng;
        if !self.rng_legacy {
            let slot = match self.unit_slots.get(idx as usize) {
                Some(&s) if s != 0 => s,
                _ => self.unit_slot_slow(idx, key),
            };
            self.cur_rng = slot;
        }
        RngScope(self, prev)
    }

    /// The RNG slot of the static initializer with `key` (18.14.1: an object created by a
    /// variable initializer is seeded from the initialization RNG of its instance). 0 with
    /// `--legacy-random-stream`.
    pub fn rng_init_slot(&mut self, key: u64) -> u32 {
        if self.rng_legacy {
            return 0;
        }
        let key = key | (1 << 63);
        if let Some(&s) = self.rng_keys.get(&key) {
            return s;
        }
        let s = UNIT_SLOT | self.unit_rngs.len() as u32;
        self.rng_keys.insert(key, s);
        *self.slot_mut(s) = ProcRng { rng: None, key };
        s
    }

    /// Run a variable initializer as the static initializer with `key`; the guard puts the
    /// previous process back.
    pub fn rng_init_scope(&mut self, key: u64) -> RngScope {
        let prev = self.cur_rng;
        if !self.rng_legacy {
            self.cur_rng = self.rng_init_slot(key);
        }
        RngScope(self, prev)
    }

    #[cold]
    #[inline(never)]
    fn unit_slot_slow(&mut self, idx: u32, key: u64) -> u32 {
        let key = key | (1 << 63);
        let slot = match self.rng_keys.get(&key) {
            Some(&s) => s,
            None => {
                let s = UNIT_SLOT | self.unit_rngs.len() as u32;
                self.rng_keys.insert(key, s);
                *self.slot_mut(s) = ProcRng { rng: None, key };
                s
            }
        };
        if self.unit_slots.len() <= idx as usize {
            self.unit_slots.resize(idx as usize + 1, 0);
        }
        self.unit_slots[idx as usize] = slot;
        slot
    }

    /// The state of a slot: threads (`thread id + 1`) are dense; static units that draw get
    /// slots above [`UNIT_SLOT`].
    #[inline]
    fn slot_mut(&mut self, slot: u32) -> &mut ProcRng {
        let (v, i) = if slot & UNIT_SLOT != 0 {
            (&mut self.unit_rngs, (slot & !UNIT_SLOT) as usize)
        } else {
            (&mut self.proc_rngs, slot as usize)
        };
        if v.len() <= i {
            v.resize_with(i + 1, ProcRng::default);
        }
        &mut v[i]
    }

    /// Give the static process in `slot` its stable key (any value; engines derive it from the
    /// process's source location so both draw the same numbers).
    pub fn rng_set_key(&mut self, slot: u32, key: u64) {
        if self.rng_legacy {
            return;
        }
        let key = key | (1 << 63);
        // a static unit of the same process may have drawn already: its stream goes on
        let old = self.rng_keys.insert(key, slot);
        let carried = match old {
            Some(o) if o != slot => self.slot_mut(o).rng.take(),
            _ => None,
        };
        *self.slot_mut(slot) = ProcRng { rng: carried, key };
        // the unit that drew keeps using the thread's slot from now on
        for s in &mut self.unit_slots {
            if old == Some(*s) {
                *s = slot;
            }
        }
    }

    /// A process is created by the running one (`fork`): its RNG is seeded from the creating
    /// process's RNG (18.14.1), which advances it.
    pub fn rng_fork(&mut self, child: u32) {
        if self.rng_legacy {
            return;
        }
        let r = VlRng::from_parent(self.thread_rng());
        *self.slot_mut(child) = ProcRng {
            rng: Some(r),
            key: 0,
        };
    }

    /// The slot's RNG, seeded on first use from its key and the default seed.
    #[cold]
    #[inline(never)]
    fn proc_rng(&mut self, slot: u32) -> &mut VlRng {
        if self.slot_mut(slot).rng.is_none() {
            let base = match self.rng_base {
                Some(b) => b,
                None => {
                    let b = seed_default64(self.rand_seed);
                    self.rng_base = Some(b);
                    b
                }
            };
            let key = match self.slot_mut(slot).key {
                0 => u64::from(slot),
                k => k,
            };
            let seed = splitmix64(base ^ key.wrapping_mul(0x9e37_79b9_7f4a_7c15)).1;
            self.slot_mut(slot).rng = Some(VlRng::new(seed));
        }
        self.slot_mut(slot).rng.as_mut().expect("seeded")
    }

    /// The RNG of an object created now (18.14.3): seeded from the creating process's RNG. Empty
    /// (not seeded yet; the first use does it) with `--legacy-random-stream`.
    pub fn rng_new(&mut self) -> Vec<u8> {
        if self.rng_legacy {
            return Vec::new();
        }
        VlRng::from_parent(self.thread_rng())
            .get_randstate()
            .into_bytes()
    }

    /// The running process's RNG (18.14.1), or `VlRNG::vl_thread_rng` (the one global stream).
    #[inline]
    pub fn thread_rng(&mut self) -> &mut VlRng {
        if self.cur_rng != 0 {
            let slot = self.cur_rng;
            return self.proc_rng(slot);
        }
        if !self.rng_valid {
            self.reseed_thread_rng();
        }
        &mut self.rng
    }

    #[cold]
    #[inline(never)]
    fn reseed_thread_rng(&mut self) {
        self.rng = VlRng::new(seed_default64(self.rand_seed));
        self.rng_valid = true;
    }

    /// `vl_rand64()`.
    #[inline]
    pub fn rand64(&mut self) -> u64 {
        self.thread_rng().rand64()
    }

    /// The per-object RNG of a class instance (IEEE 1800-2023 18.14.3), kept in the object as
    /// its `get_randstate` string; the empty string is "not seeded yet". Verilator seeds it
    /// from the creating thread's RNG at construction (`VlRNG()`); here the first use does it
    /// (two draws of the thread RNG), which only moves where those draws fall.
    pub fn rng_ensure(&mut self, state: &[u8]) -> Vec<u8> {
        if !state.is_empty() {
            return state.to_vec();
        }
        let r = VlRng::from_parent(self.thread_rng());
        r.get_randstate().into_bytes()
    }

    /// `process::get_randstate`: the thread RNG's state string.
    pub fn proc_randstate(&mut self) -> Vec<u8> {
        self.thread_rng().get_randstate().into_bytes()
    }

    /// `process::set_randstate`: replaces the thread RNG's state (a warning, no change, for a
    /// string that did not come from `get_randstate`).
    pub fn proc_set_randstate(&mut self, new: &[u8]) {
        if !std::str::from_utf8(new).is_ok_and(|t| self.thread_rng().set_randstate(t)) {
            self.print(b"%Warning: set_randstate ignored as state string not from get_randstate\n");
        }
    }

    /// `process::srandom(seed)` (a signed `int`, sign-extended to 64 bits).
    pub fn proc_srandom(&mut self, seed: i32) {
        self.thread_rng().srandom(i64::from(seed) as u64);
    }

    /// `obj.srandom(seed)`: the state string of `VlRNG::srandom` (the seed is a signed `int`,
    /// sign-extended to 64 bits).
    pub fn rng_seed(seed: i32) -> Vec<u8> {
        VlRng::new(i64::from(seed) as u64)
            .get_randstate()
            .into_bytes()
    }

    /// `obj.set_randstate(new)` on an object whose state string is `old`: the canonical form of
    /// `new`, or `old` (and Verilator's warning) when `new` did not come from `get_randstate`.
    pub fn rng_set(&mut self, old: &[u8], new: &[u8]) -> Vec<u8> {
        let mut r = VlRng::new(0);
        let ok = std::str::from_utf8(new).is_ok_and(|t| r.set_randstate(t));
        if ok {
            r.get_randstate().into_bytes()
        } else {
            self.print(b"%Warning: set_randstate ignored as state string not from get_randstate\n");
            old.to_vec()
        }
    }

    /// `VL_RANDOM_I`: low 32 bits of `vl_rand64()`.
    #[inline]
    pub fn random_i(&mut self) -> u32 {
        self.rand64() as u32
    }

    /// `VL_RANDOM_Q`.
    #[inline]
    pub fn random_q(&mut self) -> u64 {
        self.rand64()
    }

    /// `VL_RANDOM_W`: fills `out` with `rand64` low halves, one per 32-bit word is
    /// Verilator's behaviour; here words are 64-bit so one draw per word.
    pub fn random_w(&mut self, out: &mut [u64]) {
        for w in out {
            *w = self.rand64();
        }
    }

    /// `VL_RANDOM_SEEDED_II` (`$random(seed)`): apply `*seed` as the new seed, store a new
    /// seed value back and return the following value.
    pub fn random_seeded_ii(&mut self, seed: &mut u32) -> u32 {
        self.set_rand_seed(*seed as i32);
        *seed = self.random_i();
        self.random_i()
    }

    /// `VL_URANDOM_SEEDED_II` (`$urandom(seed)`).
    pub fn urandom_seeded_ii(&mut self, seed: u32) -> u32 {
        self.set_rand_seed(seed as i32);
        self.random_i()
    }

    /// `VL_URANDOM_RANGE_I` (`verilated_funcs.h:91`).
    #[inline]
    pub fn urandom_range_i(&mut self, hi: u32, lo: u32) -> u32 {
        let rnd = self.rand64();
        let (a, b) = if hi > lo { (hi, lo) } else { (lo, hi) };
        let span = a.wrapping_sub(b).wrapping_add(1);
        if span == 0 {
            return rnd as u32;
        }
        ((rnd % u64::from(span)) as u32).wrapping_add(b)
    }

    /// `VL_RAND_RESET_I` (`verilated.cpp:661`): initial value of a variable of `obits` bits
    /// according to `+verilator+rand+reset+` (0 zeros, 1 ones, 2 random).
    pub fn rand_reset_i(&mut self, obits: u32) -> u32 {
        if self.rand_reset == 0 {
            return 0;
        }
        let mut data = !0u32;
        if self.rand_reset != 1 {
            data = self.random_i();
        }
        data & mask_u32(obits)
    }

    /// `VL_RAND_RESET_Q`: 64-bit variant (`verilated_funcs.h`), one `vl_rand64` draw.
    pub fn rand_reset_q(&mut self, obits: u32) -> u64 {
        if self.rand_reset == 0 {
            return 0;
        }
        let mut data = !0u64;
        if self.rand_reset != 1 {
            data = self.rand64();
        }
        data & mask_u64(obits)
    }

    /// `VL_SCOPED_RAND_RESET_I` (`verilated.cpp:599`).
    pub fn scoped_rand_reset_i(&self, obits: u32, scope_hash: u64, salt: u64) -> u32 {
        if self.rand_reset == 0 {
            return 0;
        }
        let mut data = !0u32;
        if self.rand_reset != 1 {
            data = VlRng::new(self.seed_xor(scope_hash, salt)).rand64() as u32;
        }
        data & mask_u32(obits)
    }

    /// `VL_SCOPED_RAND_RESET_Q`.
    pub fn scoped_rand_reset_q(&self, obits: u32, scope_hash: u64, salt: u64) -> u64 {
        if self.rand_reset == 0 {
            return 0;
        }
        let mut data = !0u64;
        if self.rand_reset != 1 {
            data = VlRng::new(self.seed_xor(scope_hash, salt)).rand64();
        }
        data & mask_u64(obits)
    }

    /// `VL_SCOPED_RAND_RESET_ASSIGN_I`: always random, regardless of `rand_reset`.
    pub fn scoped_rand_reset_assign_i(&self, obits: u32, scope_hash: u64, salt: u64) -> u32 {
        (VlRng::new(self.seed_xor(scope_hash, salt)).rand64() as u32) & mask_u32(obits)
    }

    /// `VL_SCOPED_RAND_RESET_ASSIGN_Q`.
    pub fn scoped_rand_reset_assign_q(&self, obits: u32, scope_hash: u64, salt: u64) -> u64 {
        VlRng::new(self.seed_xor(scope_hash, salt)).rand64() & mask_u64(obits)
    }

    /// `VL_SCOPED_RAND_RESET_W` (`verilated.cpp:610`): fills `out` (`VL_WORDS_I(obits)` words).
    pub fn scoped_rand_reset_w(&self, obits: u32, out: &mut [u32], scope_hash: u64, salt: u64) {
        let words = obits.div_ceil(32) as usize;
        if self.rand_reset == 0 {
            out[..words].fill(0);
        } else if self.rand_reset == 1 {
            out[..words].fill(!0);
        } else {
            let mut rng = VlRng::new(self.seed_xor(scope_hash, salt));
            for w in &mut out[..words] {
                *w = rng.rand64() as u32;
            }
        }
        out[words - 1] &= mask_e(obits);
    }

    /// `VL_SCOPED_RAND_RESET_ASSIGN_W`.
    pub fn scoped_rand_reset_assign_w(
        &self,
        obits: u32,
        out: &mut [u32],
        scope_hash: u64,
        salt: u64,
    ) {
        let words = obits.div_ceil(32) as usize;
        let mut rng = VlRng::new(self.seed_xor(scope_hash, salt));
        for w in &mut out[..words - 1] {
            *w = rng.rand64() as u32;
        }
        out[words - 1] = (rng.rand64() as u32) & mask_e(obits);
    }

    /// The value `VL_SCOPED_RAND_RESET_{I,Q,W}` (`assign` false) or `VL_SCOPED_RAND_RESET_ASSIGN_*`
    /// (`assign` true: random whatever `+verilator+rand+reset+` says) gives a variable of `width`
    /// bits, as little-endian 64-bit words. Up to 32 bits is the `_I` form and up to 64 the `_Q`
    /// form (one `rand64` draw each); wider values are the `_W` form: `VL_WORDS_I(width)` 32-bit
    /// words, each the low half of one draw (`verilated.cpp:610-660`).
    pub fn scoped_rand_bits(
        &self,
        width: u32,
        scope_hash: u64,
        salt: u64,
        assign: bool,
    ) -> Vec<u64> {
        let width = width.max(1);
        if width <= 64 {
            let v = if width <= 32 {
                if assign {
                    u64::from(self.scoped_rand_reset_assign_i(width, scope_hash, salt))
                } else {
                    u64::from(self.scoped_rand_reset_i(width, scope_hash, salt))
                }
            } else if assign {
                self.scoped_rand_reset_assign_q(width, scope_hash, salt)
            } else {
                self.scoped_rand_reset_q(width, scope_hash, salt)
            };
            return vec![v];
        }
        let mut w32 = vec![0u32; width.div_ceil(32) as usize];
        if assign {
            self.scoped_rand_reset_assign_w(width, &mut w32, scope_hash, salt);
        } else {
            self.scoped_rand_reset_w(width, &mut w32, scope_hash, salt);
        }
        w32.chunks(2)
            .map(|c| u64::from(c[0]) | (c.get(1).map_or(0, |&h| u64::from(h)) << 32))
            .collect()
    }

    /// `randSeed() ^ scopeHash ^ salt` with the C++ int-to-uint64 sign extension.
    #[inline]
    fn seed_xor(&self, scope_hash: u64, salt: u64) -> u64 {
        (i64::from(self.rand_seed) as u64) ^ scope_hash ^ salt
    }
}

#[inline]
fn mask_u32(bits: u32) -> u32 {
    if bits >= 32 { !0 } else { (1u32 << bits) - 1 }
}

#[inline]
fn mask_u64(bits: u32) -> u64 {
    if bits >= 64 { !0 } else { (1u64 << bits) - 1 }
}

/// `VL_MASK_E`: mask of the valid bits in the most significant word of an `obits` value.
#[inline]
fn mask_e(obits: u32) -> u32 {
    let rem = obits & 31;
    if rem == 0 { !0 } else { (1u32 << rem) - 1 }
}

/// `VL_MURMUR64_HASH` (`verilated.cpp:2234`): MurmurHash64A with seed 0. Used for
/// `__VscopeHash` and the per-variable `--x-initial` salts (`VString::hashMurmur`).
pub fn murmur64_hash(key: &str) -> u64 {
    const M: u64 = 0xc6a4_a793_5bd1_e995;
    const R: u32 = 47;
    let bytes = key.as_bytes();
    let len = bytes.len();
    let mut h: u64 = (len as u64).wrapping_mul(M);
    let mut chunks = bytes.chunks_exact(8);
    for c in &mut chunks {
        let mut k = u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
        k = k.wrapping_mul(M);
        k ^= k >> R;
        k = k.wrapping_mul(M);
        h ^= k;
        h = h.wrapping_mul(M);
    }
    let rest = chunks.remainder();
    if !rest.is_empty() {
        for (i, b) in rest.iter().enumerate() {
            h ^= u64::from(*b) << (8 * i);
        }
        h = h.wrapping_mul(M);
    }
    h ^= h >> R;
    h = h.wrapping_mul(M);
    h ^= h >> R;
    h
}

#[cfg(test)]
mod murmur_tests {
    use super::murmur64_hash;

    #[test]
    fn matches_reference_salt() {
        // Reference Verilator emitted `VL_SCOPED_RAND_RESET_Q(64, ..., 6593275025263168747ULL)`
        // for `alu.lfsr`.
        assert_eq!(murmur64_hash("alu.lfsr"), 6593275025263168747);
    }

    #[test]
    fn empty_string() {
        assert_eq!(murmur64_hash(""), 0);
    }
}

#[cfg(test)]
mod scoped_bits_tests {
    use super::murmur64_hash as h;
    use crate::Context;

    /// Values printed by the reference Verilator (`--x-initial unique --x-assign unique`,
    /// `+verilator+rand+reset+2`, seed 1, model name `top`) for `t_x_rand_stability`.
    #[test]
    fn matches_reference_stability_values() {
        let mut c = Context::for_test();
        c.rand_reset = 2;
        let root = h("top");
        assert_eq!(
            c.scoped_rand_bits(32, root, h("t.uninitialized"), false),
            vec![0x0bb6_90d6]
        );
        assert_eq!(
            c.scoped_rand_bits(32, root, h("t.uninitialized2"), false),
            vec![0xdf57_68de]
        );
        assert_eq!(
            c.scoped_rand_bits(32, root, h("t.__Vxrand___1"), true),
            vec![0x0850_7ff6]
        );
        assert_eq!(
            c.scoped_rand_bits(64, root, h("t.the_sub_yes_inline_2.no_init"), false),
            vec![0xa36c_6545_9f4b_9f46]
        );
        assert_eq!(
            c.scoped_rand_bits(64, h("top.t.the_sub_no_inline_1"), h("no_init"), false),
            vec![0x42d5_5205_d10c_58f8]
        );
        let big = c.scoped_rand_bits(256, root, h("t.big"), false);
        assert_eq!(
            big,
            vec![
                0xa2d0_40cb_e101_a665,
                0xeae3_4b33_6b9d_be44,
                0x3e65_805d_b585_c43b,
                0x355d_7571_1c3b_f0ca,
            ]
        );
    }
}
