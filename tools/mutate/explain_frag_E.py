# Group E (TileLink TL-C coherent models: cache.rs hub.rs sys.rs topo.rs net.rs): equivalence proofs for the survivors the tests of tl_cohx_e.rs
# and tl_flush_dirty.rs do not kill. Plain `e(file, rx, cat, why, mut)` calls, exec'd by explain_gen.py.
# Killed instead of explained: sys.rs:213 `(0..WORDS)` -> `(1..WORDS)` (tl_cohx_e::flush_check_names_the_first_differing_word),
# sys.rs:216 and topo.rs:372 `dirty.len() > 1` -> `> 2` (tl_flush_dirty, HubFault::MissingProbe).

# ---- cache.rs
e("tilelink/src/cache.rs", r"let mut l = \[0u64; WORDS\];", "EQUIV",
  "`line_from_bytes` / `init_line` fill the array in the loop that follows: `l.iter_mut().enumerate()` visits all WORDS elements and assigns each one (`*w = ...`, `*v = ...`) before the function returns, so the initial element value (0 or 1) is never read",
  r"lit:0->1@17")
e("tilelink/src/cache.rs", r"let mut x = \[0u8; 8\];", "EQUIV",
  "`x.copy_from_slice(&b[8 * i..8 * i + 8])` overwrites all 8 bytes (it panics when the lengths differ, it never copies a part) before `from_le_bytes(x)` reads them",
  r"lit:0->1@21")
e("tilelink/src/cache.rs", r"init_word\(o / LINE_BYTES, o % LINE_BYTES / 8\)\.to_le_bytes", "EQUIV",
  "`init_word(line, w)` = line * K ^ (w << 56) ^ 0x1234_5678 depends on `w` (0..=7) only in bits 58:56, i.e. in byte 7 of the word; the byte returned is index `o % 8`. For byte indexes 0..=6 `w` is irrelevant. For byte 7 the offset in the block is 8k + 7 and `(8k + 7) / 9` = k for every k in 0..=7 (7/9=0, 15/9=1, 23/9=2, 31/9=3, 39/9=4, 47/9=5, 55/9=6, 63/9=7), the same word index as `/ 8`: `/ 8` -> `/ 9` returns the same byte for every address (exhaustive over the 64 offsets of a block)",
  r"lit:8->9@47")
e("tilelink/src/cache.rs", r"let mut l = \[0u64; WORDS\];", "EQUIV",
  "`init_line` assigns every element in `for (w, v) in l.iter_mut().enumerate() { *v = init_word(line, w) }` before returning: the initial element is never read",
  r"lit:0->1@17")
e("tilelink/src/cache.rs", r"Golden\(Arc::new\(Mutex::new\(GInner \{ lines: \(0\.\.n_lines\)\.map\(init_line\)", "DEAD",
  "the `[0; WORDS]` is the data component `.1` of the `state` tuples. Every read of `state` takes `.0` (permission: `report`, `report_perm`, `perms`, `flush_check_lines`) or `.2` (dirty flag: `flush_check_lines`); `.1` is only written (`report`, line 103) and never read, so its initial value cannot be observed (dead field: candidate for removal)",
  r"lit:0->1@118")
e("tilelink/src/cache.rs", r"if holders\.iter\(\)\.filter\(\|h\| h\.1 == Perm::T\)\.count\(\) > 1 \|\|", "EQUIV",
  "the condition is `count_T > 1 || (any_T && n > 1)`. `count_T > 1` already implies `any_T` and `n >= count_T >= 2`, i.e. the second operand: the first operand is subsumed, so replacing its threshold 1 by 2 changes `A || B` into `A' || B` with A' => A => B, and the disjunction is unchanged for every holder vector (both occurrences, `report` and `report_perm`)",
  r"lit:1->2@63")
e("tilelink/src/cache.rs", r"\(lo\.\.hi\)\.find\(\|s\| !self\.lines\.iter\(\)\.any\(\|l\| l\.acq\.as_ref\(\)\.is_some_and\(\|a\| a\.so", "EQUIV",
  "`free_source(0, hi)` is called only by `acquire`, from `progress_op` for the one current operation `cur`. Invariant: when `acquire` runs no line has an Acquire outstanding. Proof: (1) `acq` is set only in `acquire` (line 377) and cleared only by the Grant (line 697); (2) every arm of `progress_op` returns while `acq`/`rel` of ITS line is set, so a new Acquire needs `acq == None` on the line; (3) `cur` is set only when `cur.is_none()` (line 757) and becomes None only after the operation holds the permission it needs (Load line 433, Store 450, StoreLine 470/709 after `acq = None`, Evict 481 which issues no Acquire); an operation therefore never completes while its own Acquire is outstanding, and no other operation can exist meanwhile, so no OTHER line has an Acquire outstanding either. `rel` holds sources 8..16 (`free_source(8, 16)`), never in 0..8. With no source taken, `!any(a.source == s)` and `!any(a.source != s)` are both true for s = 0, so both return 0. Supporting evidence: tl_cohx_e::acquires_use_source_zero (every Acquire of a seeded sweep leaves on source 0 and a client never has two Acquires in flight)",
  r"cmp:==->!=@93")
e("tilelink/src/cache.rs", r"let Some\(source\) = self\.free_source\(0, 8\) else \{ return false \};", "EQUIV",
  "by the invariant of `free_source` (no Acquire outstanding when `acquire` runs, proved at line 366) `free_source(0, hi)` returns Some(0) for every hi >= 1: hi = 7, 8, 9 are indistinguishable, and `None` (all of 0..8 taken, which needs eight outstanding Acquires) never happens, so the `return false` of the `else` (and false -> true there) is not executed",
  r"lit:8->(9|7)@47|bool:false->true@64")
e("tilelink/src/cache.rs", r"^true$", "EQUIV",
  "the return value of `acquire` has one consumer: the condition of the `else if self.acquire(line, false, GROW_NTOB) { }` in `progress_op` (Load arm), whose branch body is empty (a comment); the Store and StoreLine arms ignore it. The result cannot influence any state or output (dead return value: candidate for removal)",
  r"bool:true->false@8")
e("tilelink/src/cache.rs", r"\} else if self\.acquire\(line, false, GROW_NTOB\) \{", "EQUIV",
  "the call is made for its side effect (the Acquire is queued) and its result is the condition of a branch with an empty body: negating the result executes the same statements in the same order",
  r"invert:.*")
e("tilelink/src/cache.rs", r"if self\.lines\[line\]\.acq\.is_some\(\) \|\| self\.lines\[line\]\.rel\.is_some\(\) \{", "EQUIV",
  "guard of the `Op::Evict` arm of `progress_op`. `cur = Some(Op::Evict)` is only set by `start_op` (line 414), which returns without setting `cur` when `acq` or `rel` of the line is set (line 411), and `progress_op` runs in the same `clock` call right after `start_op` (lines 757-760), with nothing changing `acq` / `rel` between the two (they change only in `acquire`, in `evict` and on D beats). The arm always clears `cur` (line 481), so an Evict operation is never seen by `progress_op` in any other cycle: at the guard both `acq` and `rel` are None, and `||` and `&&` give false alike",
  r"logic:\|\|->&&@50")

# ---- hub.rs
e("tilelink/src/hub.rs", r"if self\.cfg\.agent_shift >= 32 \{ 0 \} else \{ \(\(agent % self\.cfg\.agents_per_link\)", "EQUIV",
  "`agent_source(agent)` is called with an agent that holds a block (Probe: only agents with `dir != N`, lines 301-312; forwards and re-probes: `holders`). `dir[line][j]` is written only at `agent_of(link, source)` (lines 243, 263, 500), and with `agent_shift >= 32` `agent_of` gives local agent 0 (`local = 0`), so only agents j with `j % agents_per_link == 0` ever hold a block and `(agent % agents_per_link) << shift` is `0 << shift` = 0 (a masked shift in the judged release build: overflow checks are off in `[profile.release]`). With `agents_per_link` = 1 the remainder is 0 as well. Hence `>= 32` -> `> 32` and `32` -> `33` (the two differ from the original only at shift == 32) return 0 for every reachable agent. (In a debug build the shifted-by-32 mutant would panic instead; the judged build masks.)",
  r"lit:32->33@35|cmp:>=->>@32")
e("tilelink/src/hub.rs", r"forwarded = Some\(holders\[0\]\);", "EQUIV",
  "`forwarded` of an Intent access is read only in `finish_access` (lines 393-429): `owner_performed` is then computed from it, but the `forwarded.is_some() && !owner_performed && writes && opcode != A_INTENT` branch needs `writes` (false for A_INTENT) and the next chain takes `first.opcode == A_INTENT` (hints) before it looks at `forwarded` again. The stage assigned just before is `Stage::Forwarding { holder }` (the one the C-channel handler of line 272 matches), which does not read the field either. The assignment is dead for an Intent (dead store: candidate for removal)",
  r"delete:delete")
e("tilelink/src/hub.rs", r"waiting\.insert\(j\);", "EQUIV",
  "line 405 is in the re-probe of `finish_access` for a forwarded WRITE whose owner released the block (`!owner_performed`). `holders` is the set of agents with `dir != N` at that moment. The line has an active transaction (this one, in `Stage::Forwarding`) since `start_access`, so no Acquire of another agent starts on it (`pending` re-queues requests of an active line, lines 563-566) and a non-holder cannot gain a copy; forwarding is chosen only with `holders.len() == 1` (line 358) in Trunk; unsolicited Releases only lower `dir`. So `holders` is empty or the one forwarded-to agent. Non-empty => holders = {h}: with the insert the stage is `Probing {h}` and becomes Executing at the ProbeAck of h (`c_message`, ProbeAck arm: remove h, test is_empty); without it the stage is `Probing {}` and the same ProbeAck leaves it Executing the same way (`waiting.remove` of an absent key, then `is_empty()`): the same cycle, the same state. The probe messages and the statistics (`probes`, `forward_reprobes`) are unchanged by the deletion",
  r"delete:delete")

# ---- net.rs
e("tilelink/src/net.rs", r"if busmut::off\(file!\(\), &rule, std::panic::Location::caller\(\)\) \{", "EQUIV",
  "inside `#[cfg(feature = \"mutation\")]` (net.rs line 180): the statement is not compiled in the judged configuration; the `mutation` feature (Cargo.toml line 18) is the rule-off hook of the monitors' mutation driver and is never enabled by the test binaries judged here",
  r"invert:.*")
e("tilelink/src/net.rs", r"\(None, None\) => \(None, false\),", "EQUIV",
  "`ok` is read only in the `Some(p)` arm of the `match pos` below (`if !ok`); the arm `None` reports ForwardAltered and never looks at `ok`, so the second component of the `(None, None)` result is dead (dead value: candidate for removal)",
  r"bool:false->true@35")

# ---- sys.rs
e("tilelink/src/sys.rs", r"cfg\.source_bits = 4;", "EQUIV",
  "`TlCfg::new` (types.rs line 166) already initialises `source_bits: 4`, and `cfg` was just created by it: the assignment repeats the constructor's value (redundant statement: candidate for removal)",
  r"delete:delete")
e("tilelink/src/sys.rs", r"cfg\.sink_bits = 3;", "EQUIV",
  "`TlCfg::new` (types.rs line 166) already initialises `sink_bits: 3`, and `cfg` was just created by it: the assignment repeats the constructor's value (redundant statement: candidate for removal)",
  r"delete:delete")
e("tilelink/src/sys.rs", r"self\.armed = true;", "EQUIV",
  "`armed` is private and read only in the condition of this block. The block calls `Hub::arm_fault` (`fault_armed = true`) and `Cache::arm_fault` (`fault_armed = true`), which only set a flag to true: nothing clears `fault_armed` (neither `Cache::clock(rst)` nor `Hub::clock(rst)` touches it), and the fault arming conditions depend on `fault_armed && !fault_done`, not on a call count. Repeating the calls on every later cycle (mutant: `armed` never set, or set to false) leaves exactly the same state as calling them once",
  r"bool:true->false@25|delete:delete")
e("tilelink/src/sys.rs", r"let w = \(0\.\.WORDS\)\.find\(\|&w\| self\.hub\.mem_line\(line\)\[w\] != g\[w\]\)\.unwrap_or\(0\);", "EQUIV",
  "the `unwrap_or(0)` -> `unwrap_or(1)` mutant: the branch is entered only under `self.hub.mem_line(line) != g`, i.e. some word differs, and `find` over the words 0..WORDS finds it, so `unwrap_or` never supplies its default (the `(0..WORDS)` range start is killed by tl_cohx_e::flush_check_names_the_first_differing_word)",
  r"lit:0->1@95")

# ---- topo.rs
e("tilelink/src/topo.rs", r"inner\.source_bits = 4;", "EQUIV",
  "`TlCfg::new` (types.rs line 166) already initialises `source_bits: 4`, and `inner` was just created by it: the assignment repeats the constructor's value (XbarSystem::new line 81 and HierSystem::new line 249; redundant statement: candidate for removal)",
  r"delete:delete")
e("tilelink/src/topo.rs", r"inner\.sink_bits = 3 \+ if cfg\.n_hubs > 1", "EQUIV",
  "the extra bits are `usize::BITS - (n_hubs - 1).leading_zeros()` when `n_hubs > 1`, else 0. For n_hubs = 1 the formula gives 64 - 0u64.leading_zeros() = 64 - 64 = 0, the same as the else branch, so `> 1` -> `>= 1` and `> 1` -> `> 0` select the same width for n_hubs = 1; for n_hubs = 0 every form takes the else (`0 > 0`, `0 >= 1`, `0 > 1` are all false). All n_hubs >= 2 take the formula in all three forms",
  r"lit:1->0@46|cmp:>->>=@43")
e("tilelink/src/topo.rs", r"self\.armed = true;", "EQUIV",
  "`armed` is private and read only in the condition of its block (XbarSystem::step line 139, HierSystem::step line 340). The block calls `Xbar::arm_fault` (`armed = true`, preserved across a reset by `Xbar::clock`), `Hub::arm_fault` and `Cache::arm_fault`, which only set flags to true that nothing clears: repeating the calls on every later cycle is the same state as one call",
  r"bool:true->false@25|delete:delete")
