// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Contiguous output blocks of a combinational cluster (change tracking by vector compare).
//!
//! The cross-cluster outputs of a cluster are moved to the front of the state struct, one block
//! per at most 64 bytes, each sorted by descending size (so no padding inside) and padded with an
//! explicit array to a multiple of 16 bytes. The struct becomes `#[repr(C)]` so the order is the
//! declared one. The cluster function copies a block before it runs and compares it after
//! (`carcilator_rt::native::track`), then maps the changed bytes to the mark groups.

/// One block: the variables in layout order with their size in bytes.
#[derive(Clone, Debug)]
pub(crate) struct Block {
    pub vars: Vec<(usize, u32)>,
}

impl Block {
    /// Bytes of the variables.
    pub fn used(&self) -> u32 {
        self.vars.iter().map(|v| v.1).sum()
    }
    /// Bytes read and compared: the used bytes rounded up to 16.
    pub fn size(&self) -> u32 {
        self.used().div_ceil(16) * 16
    }
    /// Byte offset of each variable.
    pub fn offsets(&self) -> Vec<(usize, u32, u32)> {
        let mut at = 0;
        self.vars
            .iter()
            .map(|&(v, n)| {
                let o = at;
                at += n;
                (v, o, n)
            })
            .collect()
    }
}

/// Lane v9-dwsf: store-to-load forwarding. A cluster (or a clocked unit) stores each output of a block with a
/// store of the variable's own width and the snapshot / compare then loaded 16 bytes spanning several of those
/// stores: the load cannot be forwarded from the store buffer (`ls_bad_status2.stli_other`, 61 % of 811 M events
/// per BlackParrot cmark run in the dirty walk) and waits for the stores to commit. With this on, a block is
/// snapshotted and compared variable by variable with loads of the variable's own width, which the stores forward
/// to. The byte mask `rm` keeps its meaning at the granularity every consumer tests (whole variables).
/// `CARC_NO_BLKSCALAR=1` (generation time) restores the 16-byte vector snapshot and compare.
pub(crate) fn scalar_on() -> bool {
    std::env::var_os("CARC_NO_BLKSCALAR").is_none()
}

/// Largest block (in variables) given the scalar form: above it the extra instructions cost more than the
/// forwarding failures (E902 cmark: 3 / 4 / 6 / 16 variables = -2.9 / -5.2 / -2.9 / +5 % cycles, EL2 dhry -6.0 / -4.8 / -4.6 / +2 %).
fn scalar_max() -> usize {
    std::env::var("CARC_BLKSCALAR_MAX")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4)
}

impl Block {
    /// Is this block snapshotted and compared per variable?
    pub fn scalar(&self) -> bool {
        scalar_on() && self.vars.len() <= scalar_max()
    }
    /// The entry snapshot: one local `<pre><k>_<v>` per variable, read with the variable's own width.
    pub fn snap_scalar(&self, k: usize, pre: &str) -> String {
        let mut t = String::new();
        for (v, _, _) in self.offsets() {
            t.push_str(&format!(
                "let {pre}{k}_{v} = {}; ",
                crate::fast::plane_val(v)
            ));
        }
        t
    }
    /// The byte mask (a `u64`) of the variables that differ from the snapshot `<pre><k>_<v>`: all the bytes of a
    /// variable when it changed.
    pub fn mask_scalar(&self, k: usize, pre: &str) -> String {
        let terms: Vec<String> = self
            .offsets()
            .into_iter()
            .map(|(v, off, n)| {
                let m = ((1u64 << n) - 1) << off;
                format!(
                    "(((({pre}{k}_{v}) != ({})) as u64) * {m:#x}u64)",
                    crate::fast::plane_val(v)
                )
            })
            .collect();
        format!("({})", terms.join(" | "))
    }
}

/// Alignment of a variable of `bytes` bytes in the generated struct: a scalar of 1, 2, 4, 8 or 16
/// bytes aligns to its size, the `[u64; N]` words of wide values to 8, everything else (`[u8; N]`)
/// to 1.
fn align_of_bytes(bytes: u32) -> u32 {
    match bytes {
        1 | 2 | 4 | 8 | 16 => bytes,
        n if n > 16 => 8,
        _ => 1,
    }
}

/// `CARC_REGION_PAD=1` (generation time) restores the old layout: every block padded with an
/// explicit array to a multiple of 16 bytes (half of BlackParrot's 32 KB region was that padding).
pub(crate) fn old_padding() -> bool {
    std::env::var("CARC_REGION_PAD").is_ok_and(|v| v != "0" && !v.is_empty())
}

/// Explicit padding bytes after each block. A block is snapshotted and compared as `size()` bytes
/// (the used bytes rounded up to 16) starting at its first field; the bytes beyond its own fields
/// belong to the next block (or whatever follows), no cluster writes them while this one runs and
/// the changed-byte mask is only read at the bits of this cluster's own fields, so reading them is
/// harmless. The only padding that stays is what the next block's alignment needs (an explicit
/// array rather than a compiler-inserted gap, so every byte a snapshot reads is a declared field).
/// The last block is padded to its full size so its snapshot stays inside the struct.
pub(crate) fn pads(blocks: &[Block]) -> Vec<u32> {
    if old_padding() {
        return blocks.iter().map(|b| b.size() - b.used()).collect();
    }
    let mut at = 0u32;
    let mut out = Vec::with_capacity(blocks.len());
    for (k, b) in blocks.iter().enumerate() {
        let al = |b: &Block| {
            b.vars
                .iter()
                .map(|v| align_of_bytes(v.1))
                .max()
                .unwrap_or(1)
        };
        at = at.next_multiple_of(al(b));
        at += b.used();
        let pad = match blocks.get(k + 1) {
            Some(n) => at.next_multiple_of(al(n)) - at,
            // the last block keeps the old padding: nothing of the region follows it
            None => b.size() - b.used(),
        };
        at += pad;
        out.push(pad);
    }
    out
}

/// Cut the candidate variables `(var, bytes)` of one cluster into blocks of at most 64 bytes.
pub(crate) fn blocks_of(mut cand: Vec<(usize, u32)>) -> Vec<Block> {
    cand.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut out: Vec<Block> = Vec::new();
    for c in cand {
        match out.last_mut() {
            Some(b) if b.used() + c.1 <= 64 => b.vars.push(c),
            _ => out.push(Block { vars: vec![c] }),
        }
    }
    out
}

/// `src` (the state struct `D<di>` and its `new()` literal in the format `stat.rs` writes) with the
/// blocks' fields moved to the front, `rs<k>`/`re<k>` marker fields around each, and `#[repr(C)]`.
/// `first_id` numbers the blocks. `None` when the struct or a field is not found.
pub(crate) fn reorder(src: &str, di: usize, blocks: &[Block]) -> Option<String> {
    let head = format!("pub struct D{di} {{\n");
    let h = src.find(&head)?;
    let body_start = h + head.len();
    let body_end = body_start + src[body_start..].find("\n}\n")? + 1;
    let body = &src[body_start..body_end];
    let mut want: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (k, b) in blocks.iter().enumerate() {
        for (v, _) in &b.vars {
            want.insert(format!("v{v}"), k);
            // a split two-plane variable: its value plane
            want.insert(format!("qv{v}"), k);
        }
    }
    let mut lines_of: Vec<std::collections::HashMap<String, &str>> =
        vec![Default::default(); blocks.len()];
    let mut rest = String::with_capacity(body.len());
    for l in body.lines() {
        let name = l
            .trim()
            .strip_prefix("pub ")
            .and_then(|f| f.split(':').next());
        match name.and_then(|n| want.get(n).map(|k| (n, *k))) {
            Some((n, k)) => {
                lines_of[k].insert(n.to_string(), l);
            }
            None => {
                rest.push_str(l);
                rest.push('\n');
            }
        }
    }
    let pad_of = pads(blocks);
    let mut new_body = String::with_capacity(body.len() + 64 * blocks.len());
    for (k, b) in blocks.iter().enumerate() {
        new_body.push_str(&format!("    pub rs{k}: [u8; 0],\n"));
        for (v, _) in &b.vars {
            let l = lines_of[k]
                .get(&format!("v{v}"))
                .or_else(|| lines_of[k].get(&format!("qv{v}")))?;
            new_body.push_str(l);
            new_body.push('\n');
        }
        let pad = pad_of[k];
        new_body.push_str(&format!("    pub re{k}: [u8; {pad}],\n"));
    }
    new_body.push_str(&rest);
    // the literal in `impl D<di>`
    let imp = format!("impl D{di} {{\n    pub fn new() -> Self {{\n        D{di} {{\n");
    let ls = src.find(&imp)? + imp.len();
    let mut lit = String::new();
    for (k, pad) in pad_of.iter().enumerate() {
        lit.push_str(&format!(
            "            rs{k}: [0; 0],\n            re{k}: [0; {pad}],\n"
        ));
    }
    let mut out = String::with_capacity(src.len() + new_body.len());
    let derive = "#[derive(Clone)]\n";
    let at = if src[..h].ends_with(derive) {
        h
    } else {
        return None;
    };
    out.push_str(&src[..at]);
    out.push_str("#[repr(C)]\n");
    out.push_str(&src[at..body_start]);
    out.push_str(&new_body);
    if ls < body_end {
        return None;
    }
    out.push_str(&src[body_end..ls]);
    out.push_str(&lit);
    out.push_str(&src[ls..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_sort_by_size_and_cut_at_64_bytes() {
        let cand: Vec<(usize, u32)> = (0..10)
            .map(|i| (i, if i % 2 == 0 { 8 } else { 1 }))
            .collect();
        let b = blocks_of(cand);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].vars[0].1, 8);
        assert_eq!(b[0].used(), 45);
        assert_eq!(b[0].size(), 48);
        let big: Vec<(usize, u32)> = (0..9).map(|i| (i, 16)).collect();
        let b = blocks_of(big);
        assert_eq!(b.len(), 3);
        assert_eq!(b[0].used(), 64);
        assert_eq!(b[1].used(), 64);
        assert_eq!(b[0].offsets()[1], (1, 16, 16));
    }

    #[test]
    fn only_the_alignment_of_the_next_block_is_padded() {
        // 7 bytes, then a block led by a 16-byte scalar, then a block of bytes, then the last one
        let blocks = vec![
            Block {
                vars: (0..7).map(|i| (i, 1)).collect(),
            },
            Block {
                vars: vec![(10, 16), (11, 1)],
            },
            Block {
                vars: vec![(20, 1), (21, 1), (22, 1)],
            },
            Block {
                vars: vec![(30, 8), (31, 1)],
            },
        ];
        // block 0 ends at 7, the u128 needs 16: 9 bytes; block 1 ends at 16 + 17 = 33, bytes follow: 0;
        // block 2 ends at 36, a u64 follows: 4; the last keeps the full padding (9 used -> 16)
        assert_eq!(pads(&blocks), [9, 0, 4, 7]);
    }

    #[test]
    fn reorder_moves_fields_and_the_literal_gets_markers() {
        let src = "#[derive(Clone)]\npub struct D0 {\n    pub v1: u8,\n    pub v2: u32,\n    pub v3: u8,\n    pub init_done: bool,\n}\n\nimpl D0 {\n    pub fn new() -> Self {\n        D0 {\n            v1: 0,\n            v2: 0,\n            v3: 0,\n            init_done: false,\n        }\n    }\n}\n";
        let blocks = blocks_of(vec![(1, 1), (2, 4), (3, 1)]);
        let out = reorder(src, 0, &blocks).expect("reorder");
        assert!(out.contains("#[repr(C)]\npub struct D0 {\n    pub rs0: [u8; 0],\n    pub v2: u32,\n    pub v1: u8,\n    pub v3: u8,\n    pub re0: [u8; 10],\n    pub init_done: bool,\n}"), "{out}");
        assert!(
            out.contains(
                "D0 {\n            rs0: [0; 0],\n            re0: [0; 10],\n            v1: 0,"
            ),
            "{out}"
        );
    }
}
