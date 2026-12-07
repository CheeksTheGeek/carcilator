# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# cohmut group A2: crates/amba/src/chi_nodes.rs above line 1639 (Home node, Subordinate node, monitor / run controller).
# Plain `e(file suffix, source-line regex, "EQUIV" | "DEAD", proof, mutation regex, line)` calls, read by explain_gen.py.
F = "amba/src/chi_nodes.rs"

# ---- HnF::hn_begin
e(F, r"let \(mut so, dngsd\) = snoop\.unwrap_or\(\(0, false\)\);", "EQUIV",
  "`so` / `dngsd` are read only by the snoop loop `for &r in &targets` (line 1666) and by the `dct` override (`so = ..` under `if dct`, `dct` needs `snoop.is_some()`); `targets` is filled only inside `if snoop.is_some()` (line 1636), so with `snoop == None` the loop never runs and the replacement defaults (1, true) are never sent",
  r"lit:0->1@\d+|bool:false->true@\d+")
e(F, r"t\.targets = targets;", "DEAD",
  "`HTx::targets` is write-only: no line of the file reads `.targets` of a tracker (the local `targets` vector of `hn_begin` is what the loop and `dct` use)", "delete:delete")
e(F, r"t\.phase = Ph::Snoop;", "EQUIV",
  "`HTx::phase` is read only as `phase == Ph::WaitWb` (step(), line 1464) and `phase == Ph::WaitAck` (line 2124); the previous value here is `Queued` and the next write is `WaitWb` (hn_snoops_done) or `Snoop` is replaced by it before any reader runs (the only caller `hn_snoops_done` is reached from `hn_begin` itself or from `hn_snoop_resp`, with the phase `Queued` / `Snoop` neither of which is WaitWb / WaitAck)", "delete:delete")

# ---- DCT
e(F, r"if fs & 3 != 0 && link < self\.cfg\.n_rnf \{", "EQUIV",
  "`hn_dct_done` is entered only from `hn_after_snoops` when `fwded` is `Some`, which is set only by a SnpRespFwded / SnpRespDataFwded answering a Forwarding snoop, and a Forwarding snoop is sent only when `dct` holds, whose conjunct `link < self.cfg.n_rnf` (line 1654, killed by `no_forwarding_snoop_for_a_request_node_without_cache`) already makes the Requester an RN-F: `link <= n_rnf` differs only for link == n_rnf, a Requester that never got a Forwarding snoop",
  r"cmp:<-><=@\d+")

# ---- Direct Write-data Transfer: sent_dbid is redundant with the phase
e(F, r"t\.sent_dbid = true;", "EQUIV",
  "`sent_dbid` is read only by `hn_data_ready` (lines 1889 `!t.sent_dbid`, 1895 `if !t.sent_dbid`, 1906 `if sent_dbid { return }`). This assignment is followed on the next line by an assignment of `phase` away from `WaitWb` (1837 SnWr, 1900 WaitData, 1917 WaitData, 1935 SnWr), and a tracker not in `WaitWb` is never sent through `hn_after_snoops` / `hn_data_ready` again (the only re-entry is the loop of step() at line 1464, `phase == WaitWb`; the other caller of `hn_data_ready`, `hn_sn_dat`, runs once per tracker because `sn_map.remove(&f.txn)` precedes it and `needs_sn_read` issues one Subordinate read per tracker): so the flag is never looked at after it is set, and removing / inverting it changes nothing", "bool:true->false@\\d+|delete:delete", 1862)
e(F, r"t\.sent_dbid = true;", "EQUIV",
  "same proof as line 1835: the following `t.phase = Ph::WaitData;` (line 1900) takes the tracker out of `WaitWb`, `hn_data_ready` is not re-entered, `sent_dbid` is never read again", "bool:true->false@\\d+|delete:delete", 1923)
e(F, r"t\.sent_dbid = true;", "EQUIV",
  "the two guards of the near-atomic branch are redundant with each other and the mutant removes one: this line (flag, read at 1906) and `t.phase = Ph::WaitData;` (1917, which stops the step() loop re-entering the tracker); with the flag unset the phase guard still holds, and nothing re-enters `hn_data_ready` otherwise", "bool:true->false@\\d+|delete:delete", 1942)
e(F, r"t\.sent_dbid = true;", "EQUIV",
  "same as 1915 for the far atomic: this flag (read at 1906) and `t.phase = Ph::SnWr;` (1935) both end the re-entry; the mutant removes the flag, the phase guard remains", "bool:true->false@\\d+|delete:delete", 1961)
e(F, r"t\.phase = Ph::WaitData;", "EQUIV",
  "the phase write is redundant with `t.sent_dbid = true;` (line 1915) for this atomic branch: if the tracker stays in `WaitWb` (snoop data present, `have` is `Some`) the loop at line 1464 calls `hn_after_snoops` again, which for an atomic (`needs_sn_read` false: `!t.far && have.is_none()` is false with `have` Some) runs `t.mem = have`, `t.mem_x = t.snp_x` with unchanged values and reaches `hn_data_ready`, which returns at line 1906 (`sent_dbid`) before any rng draw or send; when `have` is `None` the tracker left `WaitWb` for `SnRd` (line 1747) before this call. `hn_atomic_data` (1996) takes it out of `WaitWb` when the operand arrives", "delete:delete", 1944)
e(F, r"t\.phase = Ph::SnWr;", "EQUIV",
  "far-atomic branch: redundant with `t.sent_dbid = true;` (line 1934) exactly as line 1917: a re-entry through the step() loop reaches `hn_data_ready` and returns at `sent_dbid` (line 1906) before any draw or send, and `hn_sn_rsp` (2351) / `hn_atomic_data` move the phase on", "delete:delete", 1962)
e(F, r"tm\.phase = Ph::SnWr;", "EQUIV",
  "the previous phase here is `WaitData` (set at 1917 / 2351 before the operand can arrive: `hn_atomic_data` is entered by the operand flit of the DBID the Home handed out after that assignment), neither `WaitWb` nor `WaitAck`, and the only readers of `phase` test those two values", "delete:delete", 2023)
e(F, r"tm\.phase = Ph::SnWr;", "EQUIV",
  "the previous phase is `WaitData` (line 1900, set when the DBIDResp / CompDBIDResp is sent, before the write data can arrive), neither `WaitWb` nor `WaitAck`; `phase` is read only by `== WaitWb` (1464) and `== WaitAck` (2124)", "delete:delete", 2374)
e(F, r"t\.phase = Ph::WaitData;", "EQUIV",
  "the previous phase is `SnWr` (1935, set before the request reaches the Subordinate that answers with the DBIDResp), neither `WaitWb` nor `WaitAck`; `phase` is read only by `== WaitWb` (1464) and `== WaitAck` (2124)", "delete:delete", 2390)

# ---- CleanUnique / CleanShared / CleanInvalid with dirty snoop data: unreachable branch
e(F, r"t\.pending_pd_write = true;", "DEAD",
  "the `if let Some(d) = pd` block of the CLEAN_UNIQUE | CLEAN_SHARED | CLEAN_INVALID arm (lines 1876-1883) is dead: `HTx::pd` is assigned only at line 2251 under `f.resp & 4 != 0 && !write_now`, and `write_now` (line 2248) is true for exactly these three opcodes whenever `f.resp & 4 != 0`, so a tracker of one of them never holds `pd`", "bool:true->false@\\d+|delete:delete", 1905)
e(F, r"t\.phase = Ph::SnWr;", "DEAD", "same dead block as line 1878 (`pd` is `None` for CLEAN_UNIQUE | CLEAN_SHARED | CLEAN_INVALID)", "delete:delete", 1906)
e(F, r"self\.hn_reply\(w, id, false\);", "EQUIV",
  "`pass` is read by `hn_reply` only in the READ_NOT_SHARED_DIRTY / READ_SHARED / READ_UNIQUE arms of the `resp` match; this call is the CLEAN_UNIQUE | CLEAN_SHARED | CLEAN_INVALID arm, whose `resp` is `0b010` / `0b000` whatever `pass` is, and `pass` is used nowhere else",
  "bool:false->true@\\d+", 1911)
e(F, r"MAKE_UNIQUE \| MAKE_INVALID => self\.hn_reply\(w, id, false\),", "EQUIV",
  "`pass` is read by `hn_reply` only in the READ_NOT_SHARED_DIRTY / READ_SHARED / READ_UNIQUE arms; MAKE_UNIQUE gets `0b110` and MAKE_INVALID `0b000` whatever `pass` is", "bool:false->true@\\d+")

# ---- values that are overwritten or never used
e(F, r"\(t\.mem\.unwrap_or\(\[0; WORDS\]\), t\.mem_x\)", "EQUIV",
  "the fallback is never taken where the value is used: at 1968 the tracker is a near atomic whose `mem` is `have` or the Subordinate's data (`needs_sn_read` = `!t.far && have.is_none()`) before the operand arrives; at 2035 `data` is used only for the read opcodes, whose `mem` is likewise `Some` (`needs_sn_read` for READ_ONCE .. READ_UNIQUE is `have.is_none()`, READ_NO_SNP always), and a dataless response ignores `data`",
  r"lit:0->1@\d+")
e(F, r"tm\.pending_pd_write = false;", "EQUIV",
  "`pending_pd_write` is set only at 1867 (READ_ONCE .. READ_NO_SNP arm) and in the dead block at 1878, so it is already false for an atomic tracker (1997) and for a write tracker (2336); both are false-to-false", "delete:delete", 2024)
e(F, r"tm\.pending_pd_write = false;", "EQUIV", "see line 1997 (a WriteUnique / WriteNoSnp tracker never has `pending_pd_write`)", "delete:delete", 2375)
e(F, r"self\.htx\[id\]\.as_mut\(\)\.unwrap\(\)\.pending_pd_write = false;", "EQUIV",
  "the flag is read once per tracker, at the line above (2401), by the CompDBIDResp of the tracker's only Subordinate write; afterwards the tracker only runs `hn_reply`, which ends it (`hn_done`) or waits for the CompAck, and no later code reads `pending_pd_write`", "bool:false->true@\\d+|delete:delete")
e(F, r"self\.htx\[id\]\.as_mut\(\)\.unwrap\(\)\.pd = None;", "EQUIV",
  "after this write the tracker is only answered by `hn_reply` (reads `mem`, `snap`, `dir`, never `pd`) and finished; `pd` is read at 1739 / 1859 / 2313 before the Subordinate write and `hn_data_ready` / `hn_write_done` are not re-entered for a tracker whose phase is SnWr / WaitAck", "delete:delete")

# ---- DVM
e(F, r"self\.dvm\.insert\(dbid, DvmOp \{ link: l, txn: f\.txn, addr: f\.addr, sync, pending:", "DEAD",
  "`DvmOp::data` is write-only (assigned at 2141 and 2150, read nowhere)", r"bool:false->true@\d+")
e(F, r"op\.data = true;", "DEAD", "`DvmOp::data` is write-only (assigned at 2141 and 2150, read nowhere)", r"bool:true->false@\d+|delete:delete")

# ---- Direct Cache Transfer data
e(F, r"let e = t\.snp_partial\.entry\(key\)\.or_insert\(\(0, \[0; WORDS\], \[0; WORDS\]\)\);", "EQUIV",
  "the two arrays are filled by the copies `e.1[h..h + 4]` / `e.2[h..h + 4]` of both halves (`h` = 0 and 4 cover all 8 words) before `e.0 == 0b11` lets them be used, so their initial words never reach a flit",
  r"lit:0->1@(64|76)")
e(F, r"let write_now = f\.resp & 4 != 0 && matches!\(t\.op, READ_ONCE \| READ_CLEAN", "EQUIV",
  "the range edges 0x27 and 0x3A are opcodes the Home never snoops for (`snoop_for` returns `None` for them), and a SnpRespData is looked up in `snp_map`, which holds only snoops the Home sent, so `t.op` of the tracker found is never 0x27 / 0x3A here",
  r"lit:0x28->39@\d+|lit:0x39->58@\d+")
e(F, r"t\.wbeats \|= 1 << \(f\.data_id >> 1\);", "EQUIV",
  "`wbeats` is read only through `count_ones()` against `need` (1 for a partial write, 2 otherwise); a transfer of two beats has two distinct DataIDs, 0 and 2 on this 256-bit channel (RSP-14, E.b 2.10.4 Table 2-15), which every variant maps to two distinct bits (`2 <<`, `>> 0`, `<< 1`), and a one-packet transfer sets one bit whatever its DataID",
  r"lit:1->2@\d+|lit:1->0@\d+|arith:>>-><<@\d+")
e(F, r"t\.wmask \|= \(0\.\.4\)\.fold\(0u8", "EQUIV",
  "`(0..5)` tests lane 4 of a beat, i.e. `f.be >> 32`: BE is 32 bits wide on the 256-bit channel (`chi_pin::pack` masks it with 0xFFFF_FFFF), so bits above 31 never occur on the pins", r"lit:4->5@\d+")
e(F, r"if resp == 0 \{", "EQUIV",
  "the next statement is `if resp & 4 != 0 { write }`: for resp 0 and for resp 1 it is false, so returning for `resp == 0` or for `resp == 1` leaves the same effect (nothing), and the directory update above the guard is not affected",
  r"lit:0->1@\d+")
e(F, r"WRITE_UNIQUE_PTL => base\.unwrap_or\(\[0; WORDS\]\),", "EQUIV",
  "`base` is `t.mem.or(t.pd).or(t.any)`, and a WriteUniquePtl tracker always has `mem` (`needs_sn_read` for WRITE_UNIQUE_PTL is `have.is_none()`, otherwise `t.mem = have`), so the fallback is not taken", r"lit:0->1@\d+")
e(F, r"t\.wmask \|= \(0\.\.4\)\.fold\(0u8", "EQUIV",
  "`m | 1 << (k - h)` instead of `(k + h)`: `h` is 0 or 4 (`(data_id >> 1) * 4`, DataID 0 / 2 on a 256-bit channel); for h = 0 the two are equal, and for h = 4 the shift amount of a u8 shift is taken modulo 8 in the release profile the mutation runs in (no overflow checks): `k - 4` wraps to 2^64 - 4 + k, which is k + 4 modulo 8, the same bit; a debug build panics on the subtraction (`k < h`), so the mutant is a release-profile equivalent only", r"arith:\+->-@\d+")
e(F, r"if l < self\.cfg\.n_rn \{", "EQUIV",
  "with `l == n_rn` (the DBIDResp / CompDBIDResp of the Subordinate addressed to the id after the last RN) no tracker has `link == n_rn`, and `send_rn(n_rn, f)` queues a RSP flit on the Subordinate-link end, which transmits REQ and DAT only: `Ep::send` queues it (its `debug_assert!` on the transmit channel is compiled out of a release build, the profile mutation runs in) and the transmit loop skips a channel it does not transmit, so nothing is ever driven and `quiet` / `idle` ignore it; a debug build panics there (`the_subordinate_data_for_a_missing...` also sends this DBIDResp)",
  r"cmp:<-><=@\d+", 2401)
e(F, r"mem\.copy_from_slice|let mem = t\.mem\.get_or_insert\(\[0; WORDS\]\);", "EQUIV",
  "both halves are written by `mem[h..h + 4].copy_from_slice` before `mem_beats == 0b11` lets `t.mem` be used (h = 0 and 4 cover all 8 words)", r"lit:0->1@\d+")
e(F, r"t\.mem_beats = 0;", "EQUIV",
  "a tracker reads the Subordinate once (`sn_read` / `hn_dmt_read` are called only from `needs_sn_read` in `hn_after_snoops`, which runs once per tracker: it leaves `WaitWb` for `SnRd` there), so `mem_beats` is never examined after it reaches 0b11", r"lit:0->1@\d+|delete:delete")

# ---- SnF
e(F, r"let total = cfg\.n_lines \+ 2;", "EQUIV",
  "the Home indexes `lock` / `queue` / `dir` with the same `n_lines + 2` bound, so a request with line index >= n_lines + 2 panics in the Home before it can reach the Subordinate, whose arrays (one element longer in the mutant) are then never indexed beyond the original bound", r"lit:2->3@\d+")
e(F, r"self\.tx\[slot\] = Some\(SnTx \{ kind, line, src_txn: f\.txn, beats: 0, data: \[0; WORD", "EQUIV",
  "`data` / `x` of a Subordinate transaction are filled by both beats (`t.data[h..h + 4]`, h = 0 and 4) before `beats == 0b11` lets them be written to memory", r"lit:0->1@(85|100)")

# ---- AtomicCompare operand window
e(F, r"\[&payload\[pc\.\.pc \+ n_in\], &payload\[pc \^ n_in\.\.\(pc \^ n_in\) \+ n_in\]\]\.concat\(\)", "EQUIV",
  "the mutant `(pc | n_in) + n_in` moves only the END of the swap slice (`pc ^ n_in..end`): for pc = 0 both ends are 2 * n_in, for pc = n_in the slice grows by n_in trailing bytes; the operand vector is read only as `operand[..n]` (compare) and `operand[n..2 * n]` (swap) by `atomic_order` (line 211-ff of `CWorld::atomic_order`, `val(&operand[..n])`, `operand[n..2 * n]`) and by `atomic_exec` (lines 55 / 56), so the extra trailing bytes are never read; the swap bytes start at `pc ^ n_in` in both versions (`atomic_compare_swaps_the_data_of_the_other_half_at_home_and_subordinate` checks the placement)",
  r"arith:\^->\|@\d+")

# ---- ChiMon
e(F, r"let got: Vec<u8> = \(0\.\.32\)\.filter\(\|k\| d\.flit\.be >> k & 1 != 0\)", "EQUIV",
  "`(0..33)` tests byte lane 32 of a 32-byte beat: BE is 32 bits wide on the 256-bit channel (`chi_pin::pack` masks it with 0xFFFF_FFFF, line 150), so `be >> 32 & 1` is 0 for every flit that crosses the pins",
  r"lit:32->33@\d+")
e(F, r"let e = self\.reads\.entry\(\(l, d\.flit\.txn\)\)\.or_insert\(\(0, \[0; WORDS\]\)\);", "EQUIV",
  "the words of the entry are filled by both beats (`e.1[half..half + 4]`, half = 0 and 4) before `e.0 == 0b11` lets them be compared with the snapshot; the mutation of the beat mask (`or_insert((1, ..))`, first operand) is killed by `the_data_scoreboard_is_per_request_link_and_per_beat`",
  r"lit:0->1@73")
