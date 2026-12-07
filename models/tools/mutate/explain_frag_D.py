# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# group D of the coherent-model survivor triage: crates/amba/src/{ace_sys,ace,chi}.rs. Loaded by explain_gen.py (`e` is its registrar).

# ---- ace_sys.rs: the `j.wake = self.now + 1` family
_WAKE = r"lit:1->0@\d+|arith:\+->-@\d+|delete:delete"
for _ln in (528, 588, 596, 612, 681, 684, 702, 794, 965):
    e("amba/src/ace_sys.rs", r"j\.wake = self\.now \+ 1;", "EQUIV",
      "`step` increments `now` first and then calls `advance` once per job; `advance` returns while `now < j.wake`. Every `wake` value <= `now + 1` therefore makes the job runnable "
      "in the next step and in no other: `now + 0`, `now - 1` and the deleted assignment (which leaves the value that `advance` has just passed, <= now) all give `wake <= now + 1`. "
      "No other code reads `wake`, and no job's `wake` is written by another job's `advance`.", _WAKE, line=_ln)
e("amba/src/ace_sys.rs", r"wake: 0,", "EQUIV", "the first `advance` of a job runs in the `step` that has incremented `now` to >= 1 (`step` is the only caller), so the initial wake 0 or 1 never delays it", r"lit:0->1@18", line=418)
e("amba/src/ace_sys.rs", r"next_job: 0,", "EQUIV", "job ids are only compared for equality (`lock`, `queue`) and as `BTreeMap` keys, whose order is preserved by an offset of the counter", r"lit:0->1@22", line=177)
e("amba/src/ace_sys.rs", r"self\.next_job \+= 1;", "EQUIV", "an increment of 2 instead of 1 keeps the job ids distinct and increasing: ids are used for equality and `BTreeMap` order only", r"lit:1->2@25", line=442)
e("amba/src/ace_sys.rs", r"self\.next_job \+= 1;", "EQUIV", "an increment of 2 instead of 1 keeps the job ids distinct and increasing: ids are used for equality and `BTreeMap` order only", r"lit:1->2@25", line=457)
e("amba/src/ace_sys.rs", r"let mut mem = vec!\[\[0u64; WORDS\]; cfg\.n_lines\];", "EQUIV", "the next loop assigns every word of every line (`for (l, line) ... for (w, x)`), so the filler is never read", r"lit:0->1@28", line=159)
e("amba/src/ace_sys.rs", r"\.map\(\|m\| Mgr \{ cached: m < cfg\.n_cached, st: vec!\[St::I; cfg\.n_lines\], data: vec", "EQUIV",
  "`data[line]` of a manager is read (load hit, `snoop_answer`, `start_write_type`, `apply_store`, `check_touched`) only after the manager held the line: `install` assigns `data[line]` "
  "before any state other than I is set (MakeUnique / read arms) or requires `cur.valid()` (CleanUnique); a manager is snooped only if its snoop-filter bit is set, which `install` sets "
  "only for a valid end state; `check_touched` reads the data only for `s.valid()`. The initial words of an I line are never observed", r"lit:0->1@95", line=166)
e("amba/src/ace_sys.rs", r"let mut v = \[0u64; WORDS\];", "EQUIV",
  "`tokens(mask)` words outside `mask` are read by no one: `apply_store` and the Write arms of `respond` index `vals[w]` only under `mask >> w & 1`, MakeUnique is chosen only with "
  "`full` (mask 0xFF, line 342) and WriteLineUnique is issued only with mask 0xFF (line 402)", r"lit:0->1@21", line=288)
e("amba/src/ace_sys.rs", r"\(92\.\.=96, St::I \| St::UC \| St::SC\) => self\.start_job", "EQUIV", "`issue_cached` returns for every `r < 92` at line 347, so `r == 91` never reaches this match", r"lit:92->91@13", line=371)
e("amba/src/ace_sys.rs", r"beats: 0,", "EQUIV", "`beats` is read in two places: `& 0x8000_0000` in `snoop_step` (bit 31 only) and as a count in `r_beat`, after `respond` has assigned `j.beats = n`; bit 0 of the initial value is never looked at", r"lit:0->1@19", line=431)
e("amba/src/ace_sys.rs", r"j\.start = self\.mgrs\[m\]\.st\[line\];", "EQUIV", "`start` is read only by `wb_b` (line 944) and by `start_write_type` for its own job: a job made by `start_job` never reaches `wb_b` (its stages are Queued .. WaitAck), so the assignment is write-only there", r"delete:delete", line=445)
e("amba/src/ace_sys.rs", r"let ac_done = self\.jobs\[&id\]\.beats & 0x8000_0000 != 0;", "EQUIV", "during the Snoop stage `beats` is 0 or 0x8000_0000 (`|=` / `&= !` of bit 31 only; `respond` overwrites it after the last snoop), so bit 0 is never set", r"lit:0x8000_0000->2147483649@45", line=592)
e("amba/src/ace_sys.rs", r"j\.beats \|= 0x8000_0000;", "EQUIV", "bit 0 set along with bit 31 is read by nobody: `ac_done` tests bit 31 only and `respond` assigns `beats = n` before it is used as a count", r"lit:0x8000_0000->2147483649@23", line=604)
e("amba/src/ace_sys.rs", r"j\.beats &= !0x8000_0000;", "EQUIV", "clearing bit 0 as well changes nothing: bit 0 of `beats` is never set during the Snoop stage (see line 592)", r"lit:0x8000_0000->2147483649@20", line=672)
e("amba/src/ace_sys.rs", r"pd = false;", "EQUIV", "`pd` is already false when `!dt`: initially `pd = dirty && !to_dirty` and `dt` is true whenever `dirty` (line 643); the MakeInvalid branch sets `pd = dt && ..`", r"delete:delete", line=650)
e("amba/src/ace_sys.rs", r"j\.stage = Stage::Snoop;", "EQUIV", "`snoop_answer` is called only from `snoop_step`, which runs only for stage Snoop, and nothing between changes the stage on this path", r"delete:delete", line=683)
e("amba/src/ace_sys.rs", r"let mut base = if kind == WriteUnique \{ pd_data\.unwrap_or\(self\.mem\[line\]\) \} else", "EQUIV", "for WriteLineUnique `base` is overwritten word by word under `mask`, and the mask of a WriteLineUnique is always 0xFF (`issue_lite`, line 402)", r"lit:0->1@100", line=743)
e("amba/src/ace_sys.rs", r"out = base;", "EQUIV", "`out_data` of a write kind is never read: `r_beat` emits B and `install` for the Lite managers (the only issuers of WriteUnique / WriteLineUnique) checks `out` only for ReadOnce", r"delete:delete", line=751)
e("amba/src/ace_sys.rs", r"j\.snap = snap;", "EQUIV", "`snap` was read from `j.snap` at the top of `respond` (`let (.., snap, mem) = ..j.snap..`) and is assigned back: a self-assignment", r"delete:delete", line=756)
e("amba/src/ace_sys.rs", r"self\.sf\[line\] &= !bit\(m\);", "EQUIV",
  "the snoop-filter bit of a manager is set iff its state is valid (set at 894 for a valid end state, cleared at 662 when a snoop leaves it invalid and at 958 when a write-back makes it I); "
  "this branch runs when the end state is I, which only a CleanUnique lost to a snoop or a CleanInvalid from I produces, and in both the bit is already clear", r"delete:delete", line=896)
e("amba/src/ace_sys.rs", r"if busmut::off\(file!\(\), &format_args!", "DEAD",
  "inside `#[cfg(feature = \"mutation\")]`: `logic.py` never passes `--features mutation`, so the mutated line is not compiled", r"invert:.*", line=205)

# ---- ace.rs
e("amba/src/ace.rs", r"if busmut::off\(file!\(\), &rule, std::panic::Location::caller\(\)\) \{", "DEAD",
  "inside `#[cfg(feature = \"mutation\")]` (`viol`): `logic.py` never passes `--features mutation`, so the mutated line is not compiled", r"invert:.*", line=848)
e("amba/src/ace.rs", r"Checker \{ cfg, cycle: 0, m: vec!\[Mgr::default\(\); n\]", "EQUIV", "`cycle` is assigned at the top of `event`; `viol` is reached only from event handlers, and `finish` on a checker without events has nothing outstanding (every list is empty), so the initial value is never stored in a violation", r"lit:0->1@30", line=834)
e("amba/src/ace.rs", r"Checker \{ cfg, cycle: 0, m: vec!\[Mgr::default\(\); n\]", "EQUIV", "`seq` is only incremented and copied into `done_seq` (see line 1212): an initial 1 shifts every value equally", r"lit:0->1@120", line=834)
e("amba/src/ace.rs", r"Checker \{ cfg, cycle: 0, m: vec!\[Mgr::default\(\); n\]", "EQUIV", "`dvm_seq` is the identifier of a DVM record, compared for equality (`r.seq == sq`) and tested `> 0` after its increment: starting at 1 only shifts the identifiers", r"lit:0->1@263", line=834)
e("amba/src/ace.rs", r"self\.dvm_seq \+= 1;", "EQUIV", "an increment of 2 keeps the identifiers distinct (they are compared for equality only) and positive", r"lit:1->2@32", line=936)
e("amba/src/ace.rs", r"if let Some\(s\) = self\.dvm_syncs\.iter_mut\(\)\.find", "EQUIV", "`id` is `dvm[i].seq`, assigned after `dvm_seq += 1` (line 932), so `id >= 1` always and `id > 0` equals `id >= 0 .. 1`: `>=` makes no difference. (`id > 1` is killed by `the_first_dvm_message_may_be_a_sync_with_several_recipients`)", r"cmp:>->>=@139", line=972)
e("amba/src/ace.rs", r"let dom_ok = if matches!\(kind, Kind::CleanShared", "EQUIV", "CleanShared / CleanInvalid / MakeInvalid / WriteEvict decode only with `domain != 3` (`decode_read` / `decode_write`: `0b1000 if domain != 3`, ..), so `r.domain <= 2` and `<= 3` agree on every request that gets here (domain is 2 bits)", r"lit:2->3@136", line=1078)
e("amba/src/ace.rs", r"&& r\.domain != 3", "EQUIV", "WriteBack / WriteClean decode only with `domain != 3` (`decode_write`: `0b010` / `0b011 if domain != 3`), so the conjunct is always true here (dead-code candidate)", r"lit:3->4@31", line=1097)
e("amba/src/ace.rs", r"if r\.lock \|\| r\.bar & 1 != 0 \{", "EQUIV", "`check_dvm_fields` runs for DvmMessage / DvmComplete, which `decode_read` returns only when `bar0` (= `r.bar & 1`) is false: the second operand is always false (dead-code candidate)", r"lit:1->0@29", line=899)
e("amba/src/ace.rs", r"let ack = Ack \{ line, coherent: kind\.coherent_or_cmo\(\), done_cycle: None, done_s", "EQUIV", "`done_seq` of an entry without `done_cycle` is never read: `on_ack` takes `min_by_key(done_seq)` over the entries with `done_cycle.is_some()` only, and `finish_response` assigns `done_seq` together with `done_cycle`", r"lit:0->1@96", line=1217)
for _m in (r"lit:1->0@20", r"lit:1->2@20", r"delete:delete"):
    e("amba/src/ace.rs", r"self\.seq \+= 1;", "EQUIV",
      "`done_seq` orders the completed entries of an ack list, but they complete in list order: `finish_response` marks the first entry without `done_cycle`, `on_ack` removes the entry with the smallest "
      "`done_seq` (= the first completed one, `min_by_key` returns the first minimum), so the completed entries always form a prefix of the list and the first completed entry is the one chosen with or without `seq`", _m, line=1227)
e("amba/src/ace.rs", r"a\.done_seq = seq;", "EQUIV", "same as `self.seq += 1`: with all `done_seq` equal `min_by_key` returns the first completed entry, which is the entry of the smallest sequence", r"delete:delete", line=1233)
e("amba/src/ace.rs", r"let done = list\.remove\(i\)\.done_cycle\.unwrap_or\(0\);", "EQUIV", "`i` indexes an entry with `done_cycle.is_some()` (the filter of `best`), so `unwrap_or` never takes its default", r"lit:0->1@59", line=1347)
e("amba/src/ace.rs", r"self\.m\[mgr\]\.rd\[pos\]\.done = true;", "EQUIV", "the entry is removed (`rd.remove(pos)`) at the end of the same `if last` block and nothing in between scans `rd`; the only reader of `rd[..].done` is the `position` at the top of `on_r` (dead field: dead-code candidate)", r"delete:delete|bool:true->false@39", line=1278)
e("amba/src/ace.rs", r"s\.cd_done = true;", "EQUIV", "for a snoop answered without DataTransfer (`!dt`, CRRESP[0] = 0) the two readers of `cd_done` (`maybe_pop_snoop`: `cr & 1 == 0` disjunct; `on_cd`: `s.cr.is_none_or(|r| r & 1 != 0)` conjunct) already ignore it, so setting it changes nothing", r"delete:delete|bool:true->false@24", line=1437)
e("amba/src/ace.rs", r"while self\.m\[mgr\]\.snoops\.front\(\)\.is_some_and", "EQUIV", "the `cr & 1 == 0` disjunct is redundant with line 1422: a snoop answered with CRRESP[0] = 0 has `cd_done` set by `on_cr` before `maybe_pop_snoop`", r"arith:&->\|@111", line=1443)
e("amba/src/ace.rs", r"let Some\(pos\) = self\.m\[mgr\]\.snoops\.iter\(\)\.position\(\|s\| !s\.cd_done", "EQUIV", "the `cr & 1 != 0` conjunct is redundant with line 1422: a snoop answered with CRRESP[0] = 0 has `cd_done` set by `on_cr`", r"arith:&->\|@98", line=1450)

# ---- chi.rs
e("amba/src/chi.rs", r"if busmut::off\(file!\(\), &rule, std::panic::Location::caller\(\)\) \{", "DEAD",
  "inside `#[cfg(feature = \"mutation\")]` (`viol`): `logic.py` never passes `--features mutation`, so the mutated line is not compiled", r"invert:.*", line=846)
e("amba/src/chi.rs", r"0x08\.\.=0x0D \| 0x13 \| 0x27 => Dataless,", "EQUIV", "0x07 is matched by the Read arm above it", r"lit:0x08->7@8", line=258)
e("amba/src/chi.rs", r"0x28\.\.=0x39 => Atomic,", "EQUIV", "0x27 is matched by the Dataless arm above it", r"lit:0x28->39@8", line=260)
e("amba/src/chi.rs", r"0x20\.\.=0x23 => Ext,", "EQUIV", "0x24 is matched by the Read arm above it", r"lit:0x23->36@15", line=262)
e("amba/src/chi.rs", r"0x30\.\.=0x37 => \"AtomicLoad\",", "EQUIV", "0x2F is matched by the `0x28..=0x2F` arm above it", r"lit:0x30->47@8", line=316)
e("amba/src/chi.rs", r"matches!\(opc, 0x0\.\.=0xE \| 0x10 \| 0x11 \| 0x14\) && opc != 0xF", "EQUIV", "`&& opc != 0xF` excludes 0xF, which the `0xE -> 0xF` mutant would admit; and opcode 0 is a link flit that `Checker::flit` returns on at line 925 before any validity test", r"lit:0xE->15@24|lit:0x0->1@18", line=345)
e("amba/src/chi.rs", r"matches!\(opc, 0x00\.\.=0x0D \| 0x10\.\.=0x17\)", "EQUIV", "opcode 0 is a link flit that `Checker::flit` returns on at line 925 before `snp_valid` is called", r"lit:0x00->1@18", line=348)
e("amba/src/chi.rs", r"matches!\(opc, 0x0\.\.=0x7 \| 0xB \| 0xC\)", "EQUIV", "opcode 0 is a link flit that `Checker::flit` returns on at line 925 before `dat_valid` is called", r"lit:0x0->1@18", line=351)
e("amba/src/chi.rs", r"_ => 5, // stash, SnpQuery, DVM", "EQUIV", "group 5 is only matched by the `_` arms of `snoop_row_ok` (`_ => to == I`) and of `on_snp_resp` (`_ => {}`): any other number selects the same arms", r"lit:5->6@13", line=461)
for _ln in (478, 482):
    e("amba/src/chi.rs", r"\(\d, UCE\) \| \(\d, UDP\) => to == I,", "EQUIV", "the arm gives `to == I`, the same as the wildcard arm `_ => to == I` below it for every group not matched above; moving it to another group number or to none leaves each result unchanged (group 0 is matched by the earlier arms)", r"lit:[0-9]+->[0-9]+@(9|20)", line=_ln)
e("amba/src/chi.rs", r"cycle: 0,", "EQUIV", "`cycle` is assigned at the top of `event`; every use (`viol`, FLITPEND) follows an event, and `finish` on a checker without events has nothing to report", r"lit:0->1@19", line=812)
e("amba/src/chi.rs", r"let bit = 1u8 << \(f\.data_id >> 1\)\.min\(7\);", "EQUIV", "`bit` is used only when `id_ok`, which implies `data_id >> 1 <= 3` (one-beat transfers: DataID <= 3; several beats: `data_id >> 1 < nbeats <= 4` for a 16-byte channel and a line); the clamp 6, 7 or 8 never applies there", r"lit:7->8@46|lit:7->6@46", line=1383)
e("amba/src/chi.rs", r"Some\(a\) => usize::from\(f\.data_id\) == \(\(a as usize >> 4\) & 3\)", "EQUIV", "`data_bytes / 16 - 1` is 0, 1, 3 for the channel widths 16, 32, 64 bytes (E.b 2.10.4: 128, 256, 512 bit) with either divisor 15 or 16", r"lit:16->15@103", line=1378)
e("amba/src/chi.rs", r"let beat_mask = if self\.cfg\.data_bytes >= 64", "EQUIV", "the widths of a CHI data channel are 16, 32 and 64 bytes: `>= 63` and `>= 64` select the same branch for each", r"lit:64->63@50", line=1578)
e("amba/src/chi.rs", r"let bad = \(0\.\.db\.min\(64\)\)", "EQUIV", "`db` is at most 64 (the widest CHI data channel), so `min(65)` equals `min(64)`", r"lit:64->65@33", line=1594)
e("amba/src/chi.rs", r"_ => false,", "EQUIV", "`settle` is called only with transactions taken from `active`; `on_req` returns before inserting a PCrdReturn (line 957), Prefetch (965) or Ext (1013) request, so the classes of the `_` arm are never in `active` (the `tx.class != RClass::Ext` tests at 1210 / 1219 are therefore always true: dead-code candidates)", r"bool:false->true@17", line=1625)
for _m, _why in ((r"lit:0->1@97", "data_mask"), (r"lit:0->1@163", "fdata_mask"), (r"bool:false->true@196", "fdata_done"), (r"bool:false->true@214", "resp_done")):
    e("amba/src/chi.rs", r"let mut s = self\.snoops\.remove\(&\(link, f\.txn\)\)\.unwrap_or\(Snp", "EQUIV",
      f"the default `Snp` is used only when no entry exists, i.e. for the snoop that is a SnpDVMOp; `{_why}` of such an entry is read by nobody: `on_snp_resp` hands a DVM snoop to `on_dvm_snoop_resp` (which reads `dvm_mask` and `dvm_key`) and `on_fwd_data` stops at `s.fwd` = None for it", _m, line=1651)
e("amba/src/chi.rs", r"self\.data_beat\(link, &mut mask, &mut resp, &f, 6, None\)", "EQUIV", "`data_beat` clamps its size argument with `size.min(6)`, so 7 equals 6", r"lit:6->7@7[05]", line=1763)
e("amba/src/chi.rs", r"let done = self\.data_beat\(link, &mut mask, &mut resp, &f, 6, None\);", "EQUIV", "`data_beat` clamps its size argument with `size.min(6)`, so 7 equals 6", r"lit:6->7@70", line=1819)
e("amba/src/ace_sys.rs", r"ack\.snoop_filter = true;", "EQUIV", "`AceCfg::new` already sets `snoop_filter: true` (ace.rs), so the assignment writes the value the field has", r"delete:delete", line=158)
e("amba/src/chi.rs", r"return false;", "DEAD", "`from == UDP && !dat` cannot be true here: UDP is Dirty (`St::dirty`), so `dirty_from && !dat` returned false just above, and `SnpMakeInvalid` returned `!dat` before that (dead-code candidate: the three lines `if from == UDP && !dat { return false; }`)", r"bool:false->true@15", line=503)
