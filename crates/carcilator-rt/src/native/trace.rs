// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Waveform tracing of natively generated models.
//!
//! The generator (`carc-codegen-native/src/trace.rs`) emits one [`Table`] per design: the
//! scopes, signal declarations and a typed getter per signal, all decided at generation time
//! (`--trace-depth`, `--trace-max-width`, ... are applied there). The table is used twice:
//! [`Table::declare`] registers every scope and signal with a [`Tracer`] once (the
//! `V3TraceDecl` / `traceInit` half of Verilator), and [`Table::dump`] reads every traced
//! signal and hands it to the tracer, which emits only the changes (the `chg*` half).
//!
//! A model built without tracing has no table and pays nothing: `trace_dump` is the trait's
//! empty default.
//!
//! Departure: Verilator generates per-signal `chg` code over the C++ model layout; here the
//! getters are plain function pointers over the generated `World`.

use crate::native::bitvec::BitVec;
pub use carcilator_trace::{
    Backend, EnumDecl, Form, PrefixType, SigDecl, SigDirection, SigKind, SigType, Tracer,
};

/// Fill `out` (little-endian 32-bit words) with the two-state value of `b`: unknown bits read
/// as 0, as Verilator's two-state model does.
pub fn put_bits(b: &BitVec, out: &mut [u32]) {
    let (val, unk) = (b.val_plane(), b.unk_plane());
    for (i, o) in out.iter_mut().enumerate() {
        let limb = i / 2;
        let v = val.get(limb).copied().unwrap_or(0) & !unk.get(limb).copied().unwrap_or(0);
        *o = (v >> (32 * (i % 2))) as u32;
    }
}

/// Fill `out` with bits `lsb..lsb+width` of `b` (a member of a packed struct), unknown bits as 0.
pub fn put_slice(b: &BitVec, lsb: u32, width: u32, out: &mut [u32]) {
    let (val, unk) = (b.val_plane(), b.unk_plane());
    let bit = |i: u32| -> u32 {
        let (l, o) = ((i / 64) as usize, i % 64);
        let v = val.get(l).copied().unwrap_or(0) & !unk.get(l).copied().unwrap_or(0);
        ((v >> o) & 1) as u32
    };
    for (w, o) in out.iter_mut().enumerate() {
        let mut x = 0u32;
        for k in 0..32u32 {
            let i = w as u32 * 32 + k;
            if i < width {
                x |= bit(lsb + i) << k;
            }
        }
        *o = x;
    }
}

/// Fill `out` with the bit pattern of a real.
pub fn put_real(r: &f64, out: &mut [u32]) {
    let b = r.to_bits();
    out[0] = b as u32;
    if let Some(o) = out.get_mut(1) {
        *o = (b >> 32) as u32;
    }
}

/// One entry of the declaration walk.
pub enum Item<W> {
    /// `pushPrefix`.
    Push {
        name: String,
        ty: PrefixType,
        left: i32,
        right: i32,
    },
    /// `popPrefix`.
    Pop,
    /// `declDTypeEnum`.
    Enum(EnumDecl),
    /// A signal. `get` is `None` for an alias of a code declared (and read) elsewhere.
    Sig {
        decl: SigDecl,
        get: Option<fn(&W, &mut [u32])>,
    },
}

/// The traced signals of one model over world type `W`.
pub struct Table<W> {
    pub items: Vec<Item<W>>,
}

impl<W> Default for Table<W> {
    fn default() -> Self {
        Table { items: Vec::new() }
    }
}

impl<W> Table<W> {
    /// `pushPrefix` (a scope).
    pub fn push(&mut self, name: &str, ty: PrefixType, left: i32, right: i32) {
        self.items.push(Item::Push {
            name: name.to_string(),
            ty,
            left,
            right,
        });
    }

    /// `popPrefix`.
    pub fn pop(&mut self) {
        self.items.push(Item::Pop);
    }

    /// A signal declaration; `get` reads it (`None`: alias of an already read code).
    #[allow(clippy::too_many_arguments)]
    pub fn sig(
        &mut self,
        code: u32,
        name: &str,
        form: Form,
        msb: i32,
        lsb: i32,
        kind: SigKind,
        dir: SigDirection,
        ty: SigType,
        array: Option<i32>,
        get: Option<fn(&W, &mut [u32])>,
    ) {
        let mut decl = SigDecl::new(code, name, form, msb, lsb);
        decl.kind = kind;
        decl.dir = dir;
        decl.ty = ty;
        decl.array = array;
        self.items.push(Item::Sig { decl, get });
    }

    /// Declare every scope and signal (the tracer must be `open`).
    pub fn declare<B: Backend>(&self, tracer: &mut Tracer<B>) {
        for it in &self.items {
            match it {
                Item::Push {
                    name,
                    ty,
                    left,
                    right,
                } => tracer.push_prefix_lr(name, *ty, *left, *right),
                Item::Pop => tracer.pop_prefix(),
                Item::Enum(e) => tracer.declare_enum(e),
                Item::Sig { decl, .. } => {
                    tracer.declare(decl);
                }
            }
        }
        tracer.end_decls();
    }

    /// Hand the current value of every signal to the tracer (inside a `set_time` step).
    pub fn dump<B: Backend>(&self, tracer: &mut Tracer<B>, w: &W) {
        let mut buf = [0u32; 8];
        let mut big: Vec<u32> = Vec::new();
        for it in &self.items {
            let Item::Sig {
                decl,
                get: Some(get),
            } = it
            else {
                continue;
            };
            let n = decl.code_span() as usize;
            let out: &mut [u32] = if n <= buf.len() {
                &mut buf[..n]
            } else {
                big.clear();
                big.resize(n, 0);
                &mut big
            };
            get(w, out);
            tracer.change(decl.code, out);
        }
    }
}
