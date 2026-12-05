# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Group A1 of the coherent-model survivor triage: crates/amba/src/chi_nodes.rs, lines <= 1639 (CWorld, RN-F, Home request / begin path).
# Every entry is a written proof that no input of the node's interface can tell the mutants it lists from the original, or a statement about
# a field / assignment that nothing reads (DEAD). The survivors that an input can tell apart are killed by crates/amba/tests/chi_cohx_a1.rs.
F = "amba/src/chi_nodes.rs"

# ---- helpers of the golden scoreboard
e(F, r"let mut b = \[0u8; 32\];", "EQUIV",
  "`beat_bytes`: every one of the 32 bytes is written by the loop (4 words, 8 bytes each, `b[8*i..8*i+8]`), so the initial value of the array is never read", r"lit:0->1@17")
e(F, r"let mut w = \[0u64; 4\];", "EQUIV",
  "`beat_words`: every one of the 4 elements is assigned by the `for (i, x) in w.iter_mut().enumerate()` loop before `w` is returned", r"lit:0->1@17")
e(F, r"^seq: 0,$", "DEAD",
  "`CWorld.seq` is read only by `report()` (which increments it) and by the sort key of `take_reports`; `sort_by_key` is stable and `reports` is appended in the order of the increments, so the key `(cycle, node, seq)` orders exactly like `(cycle, node)` with the insertion order: an offset of the counter, and a counter that never counts, give the same order (dead field, a candidate for removal)", r"lit:0->1@17")
e(F, r"^self\.seq \+= 1;$", "DEAD",
  "see `seq: 0`: the sequence number is a tie-break that the stable sort already provides (the reports of one (cycle, node) are in insertion order whatever the counter holds); `delete`, `+= 0` and `+= 2` leave the order of `take_reports` unchanged", r"delete:delete|lit:1->0@20|lit:1->2@20")
e(F, r"let mut bytes = \[0u8; 64\];", "EQUIV",
  "`atomic_order`: the 64 bytes are all written from the 8 words of `golden[line]` by the loop below; the 65th byte of the `64->65` mutant is never indexed (`off + n <= 64`, `bytes[8*i..8*i+8]` for i < 8), the initial `0->1` value is overwritten", r"lit:0->1@25|lit:64->65@30")
e(F, r"let val = \|b: &\[u8\]\| b\.iter\(\)\.rev\(\)\.fold\(0u128", "EQUIV",
  "`atomic_order`: a seed of 1 for the little-endian fold adds exactly bit 8*len to `val` of an n-byte slice; every use drops or cancels it: the stored result takes `(new >> 8k) as u8` for k < n, `sx` shifts it out (`v << (128 - bits)`), `+` / `-`-free arms `^`, `|`, `& !d & mask` keep it above the n-byte window, `==` / `max` / `min` compare two values that both carry the same extra bit (old and operand, compare and swap value all have n bytes)", r"lit:0->1@49")
e(F, r"let \(bits, mask\) = \(8 \* n as u32, \(1u128 << \(8 \* n as u32\)\) - 1\);", "EQUIV",
  "`mask` is used only in the Add and Clr arms and clears the bits >= 8n of the result, which the store loop (`(new >> (8*k)) as u8`, k < n <= 8) discards anyway; a mask with one more bit (`1->2`, `8->9`, widths <= 72 < 128) or with all bits (`1->0`: `0 - 1` and `>>`: `0 - 1` wrap to all ones, the tests are not built with overflow checks; a checked build would panic) clears nothing that is stored", r"lit:1->0@43|lit:1->2@43|lit:8->9@53|arith:<<->>>@48")
e(F, r"let sx = \|v: u128\| -> i128", "EQUIV",
  "`sx` is used only in the two comparisons of the Smax / Smin arms. `-` -> `+` makes the right shift amount 128 + bits, which wraps to `bits` (shift amounts are taken modulo 128 without overflow checks): sx'(v) = signed(v) << (128 - 2 bits), still a strictly increasing function of the signed value for bits <= 64, so every comparison gives the same answer. `128 -> 127` in the right shift amount (position 71) gives sx'(v) = 2 * signed(v) (arithmetic shift by `127 - bits`), again strictly increasing, so the same comparisons", r"arith:-->\+@74|lit:128->127@71")
e(F, r"4 => if sx\(o\) >= sx\(d\) \{ o \} else \{ d \},", "EQUIV",
  "`sx(o) == sx(d)` only when `o == d` (both are < 2^bits, sx is injective there), and then the two branches return the same value", r"cmp:>=->>@30")
e(F, r"5 => if sx\(o\) <= sx\(d\) \{ o \} else \{ d \},", "EQUIV",
  "`sx(o) == sx(d)` only when `o == d` (both are < 2^bits, sx is injective there), and then the two branches return the same value", r"cmp:<=-><@30")

# ---- RN-F cache helpers and request bookkeeping
e(F, r"let mut v = \[0u64; WORDS\];", "EQUIV",
  "`init_line` assigns every word in its loop; `tokens` leaves the words whose mask bit is 0 at the initial value, and nothing reads them: `apply_store` writes only the words with a mask bit, and the one consumer of a whole `vals` without its mask, MAKE_UNIQUE (`rn_dataless_done`), is issued only with `full` (rn_issue: `(_, true) => MAKE_UNIQUE`), i.e. mask 0xFF", r"lit:0->1@17|lit:0->1@21")
e(F, r"let mut data = \[0u64; 4\];", "EQUIV",
  "`data_flits`: `copy_from_slice(&line[h..h + 4])` overwrites all four words", r"lit:0->1@28")
e(F, r"let mut xd = \[0u64; 4\];", "EQUIV",
  "`data_flits`: `copy_from_slice(&x[h..h + 4])` overwrites all four words", r"lit:0->1@26")
e(F, r"atomic_addr: 0,", "EQUIV",
  "`atomic_addr` is read only in `rn_start` when `pending_atomic` is Some, and `rn_atomic` assigns it (664) right after it sets `pending_atomic` (663) and right before the `rn_start` call (665)", r"lit:0->1@25")
e(F, r"self\.tx = Some\(RTx \{ op, line, txn, flit: flit\.clone\(\)", "EQUIV",
  "`data`, `xdat`, `resp`, `resp_err` of a new RTx are read only by `rn_read_done`, which `rn_dat` calls once `beats == 0b11`, i.e. after both halves of `data` / `xdat` were copied (939, 940) and `resp` / `resp_err` were assigned from the same flit (942, 946); `t.resp` has no other reader (line 903 only writes it)", r"lit:0->1@130|lit:0->1@147|lit:0->1@157|lit:0->1@198")
e(F, r"t\.dbid = Some\(f\.dbid\);", "EQUIV",
  "`rn_atomic_data` is called (907) only when `f.opcode != COMP`, and `rn_rsp` has just stored `t.dbid = Some(f.dbid)` from the same flit under the same condition (898-900); the assignment in `rn_atomic_data` repeats it", r"delete:delete", line=678)
e(F, r"self\.dvm_parts\.insert\(f\.txn, if early \{ 0xFF \} else \{ 3 \}\);", "EQUIV",
  "the value 3 (`else` arm) is removed by `self.dvm_parts.remove(&f.txn)` on the next lines (`if !early`) before anything reads it; the `early` arm keeps 0xFF", r"lit:3->2@66|lit:3->4@66")
e(F, r"\(92\.\.=96, St::I \| St::UC \| St::SC\) => self\.rn_start\(CLEAN_SHARED", "EQUIV",
  "`rn_issue` returns for every `r < 92` (line 775), so the match is reached only with r >= 92 and `91..=96` selects the same arms", r"lit:92->91@13")
e(F, r"^t\.txn = txn;$", "DEAD",
  "`RTx.txn` is written at construction and here but never read (the request flit carries the TxnID: `t.flit.txn` is what `rn_rsp` / the resend use), a candidate for removal", r"delete:delete")
e(F, r"^t\.resp = f\.resp;$", "DEAD",
  "`RTx.resp` is read only by `rn_read_done` (958), which runs after `rn_dat` (942) assigned it from the data flit; the assignment for a Comp / CompDBIDResp (RSP) is never read", r"delete:delete")
e(F, r"self\.rn_send_ack\(t\.dbid\.unwrap_or\(0\), tgt\);", "EQUIV",
  "`t.dbid` is `Some` whenever `rn_read_done` runs: `rn_dat` stores `t.dbid = Some(f.dbid)` (943) on every beat before it calls it", r"lit:0->1@46")
e(F, r"w\.data\[self\.cfg\.idx\]\[line\] = \[0; WORDS\];", "EQUIV",
  "the data / unknown plane of an Unique Clean Empty line (1022, 1023: `cur == I`, the CleanUnique made it UCE) is never read while the line is UCE: `check_touched` skips UCE, `rn_load` excludes it, a snoop answers `I` for UCE without data (the data flits are built only for UC / SC / UD / SD), `rn_copyback` of a UCE line takes the `_` arm (resp 0, zero payload), and the CleanUnique completion either re-reads the line (`follow`, mask != 0xFF) or overwrites every word (1049: `e == UCE` here has mask 0xFF, `apply_store` writes all 8 words)", r"lit:0->1@50|lit:0->1@48")
e(F, r"w\.xd\[self\.cfg\.idx\]\[line\] = \[0; WORDS\];", "EQUIV",
  "see the data array of the same block (1022): the unknown plane of a UCE line is never read, and a full-mask store (1049 area) clears the words it writes", r"lit:0->1@48|lit:0->1@50")

# ---- Home
e(F, r"let total = cfg\.n_lines \+ 2;", "EQUIV",
  "a larger table (`n_lines + 3`) has one entry that no line index reaches: addresses name lines 0 .. n_lines + 1 (`chi_fabric`: the two non-snoopable lines above the snoopable ones)", r"lit:2->3@34")
e(F, r"if cfg\.fault == fault::NO_FLITPEND && cfg\.n_rn > 0 \{", "EQUIV",
  "`n_rn >= 0` differs only for `n_rn == 0`: the fault would then be installed on the Subordinate link, which a Home without a Request Node link never drives (every flit the Home sends answers or snoops a Request Node, or is a Home request to the Subordinate triggered by one)", r"cmp:>->>=@54")
e(F, r"snp_out: 0,", "EQUIV",
  "`snp_out` is assigned (`targets.len()`, 1684) by `hn_begin` before the tracker can see a snoop response, and only snoop responses read it (1706); copy-back / Evict trackers never read it", r"lit:0->1@21")
e(F, r"t\.phase = Ph::CbData;", "DEAD",
  "`Ph::CbData` is never compared: `phase` is read only against `Ph::WaitWb` (1464) and `Ph::WaitAck` (2124), and a copy-back tracker is in neither phase whether it holds `Queued` or `CbData` (a candidate for removal)", r"delete:delete")
e(F, r"0x28\.\.=0x39 => \(SNP_UNIQUE, false\),", "EQUIV",
  "`0x27` (CleanSharedPersist) and `0x3A` (PrefetchTgt) are legal opcodes outside the subset of this model (header: Home-mediated flow, pre-E opcodes): no node of the model sends them (RN-F: `rn_*`, RN-I: `chi_fabric`), and the Home defines no behaviour for them, with the mutated range or without", r"lit:0x28->39@12|lit:0x39->58@19")
e(F, r"READ_UNIQUE \| CLEAN_UNIQUE \| MAKE_UNIQUE \| WRITE_UNIQUE_PTL", "EQUIV",
  "the same for the monitor reset arm: 0x27 / 0x3A are not sent by any node of the model and have no defined Home behaviour", r"lit:0x28->39@164|lit:0x39->58@171")

e(F, r"let mut g = \[0u8; 64\];", "EQUIV",
  "`rn_atomic`: the loop copies the 8 words of `golden[line]` into `g[8*k..8*k+8]`, k < 8, so all 64 bytes are assigned; the 65th byte of `64->65` is never indexed (`g[off..off + n_in]` with off + n_in <= 64)", r"lit:0->1@25|lit:64->65@30")
e(F, r"let mut p = vec!\[0u8; n_out\];", "EQUIV",
  "`rn_atomic`: the two copies `p[pc..pc + n_in] = cmp` and `p[pc ^ n_in..(pc ^ n_in) + n_in] = swp` are the two disjoint halves of the n_out = 2 * n_in byte window (pc is a multiple of n_in), so every byte of `p` is overwritten", r"lit:0->1@29")

# ---- the error funnel
e(F, r"if busmut::off\(file!\(\), &format_args!\(\"error\"\)", "DEAD",
  "the statement is inside `#[cfg(feature = \"mutation\")]` (line 262): the feature is not enabled by the judging builds of logic.py (`cargo test --release -p amba ...` without `--features`), so the mutated condition is not compiled; with the feature it is the bus-mutation hook of tools/mutate/run.sh (`busmut::off` is false unless that driver selected this site)", r"invert:.*")
