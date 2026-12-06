# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Group C of the coherent-model mutation triage: crates/amba/src/ace_pin.rs. Plain `e(file, source regex, category, proof, mutation regex, line)` calls (see explain_gen.py).
# The mutants that survived the tests of crates/amba/tests/ace_cohx_c.rs and the earlier binaries, each with the written proof that no input of the interface can tell it from the original.
import re

F = "amba/src/ace_pin.rs"


def q(s):
    # the survivor rows carry the first 80 characters of the source line
    return re.escape(s[:80])


# ---- helpers: constants and buffers that are overwritten before they are read
e(F, q("let mut b = [0u8; LINE_BYTES];"), "EQUIV",
  "`line_to_bytes`: the loop at 35-37 writes `b[8w..8w+8]` for every word w of WORDS (8) words, i.e. every byte of the LINE_BYTES (64 = 8 * 8) bytes; the initial fill is never read", r"lit:0->1@17", 34)
e(F, q("let mut l = [0u64; WORDS];"), "EQUIV",
  "`bytes_to_line`: the loop at 43-45 assigns every word `*x = ..` through `iter_mut`; the initial fill is never read", r"lit:0->1@17", 42)
e(F, q("let mut v = [0u64; WORDS];"), "EQUIV",
  "`init_line`: the loop at 52-54 assigns every word of `v`; the initial fill is never read", r"lit:0->1@17", 51)
e(F, q("if busmut::off(file!(), &format_args!("), "EQUIV",
  "the `if` of 219 sits in a block that carries `#[cfg(feature = \"mutation\")]` (218): it is not compiled in the build of `logic.py`, so the mutated text is not part of any test binary (it belongs to the site-level driver tools/mutate/run.sh)", r"invert:.*", 223)

# ---- AceMgr::drive: AxBAR of the manager's own requests
e(F, q("m.arbar = u8::from(bar0);"), "EQUIV",
  "`bar0` is the first component of `encode_read(op.kind)`, true only for `ReadBarrier` (ace.rs 367-382); the caching manager never issues a barrier (its read kinds are ReadShared / ReadClean / ReadNotSharedDirty / ReadUnique / CleanUnique / MakeUnique / CleanShared / CleanInvalid / DvmMessage / DvmComplete, lines 692, 728-733, 741-763, 784, 397, 435), so `arbar` is 0 whether or not the statement runs", r"delete:delete", 468)
e(F, q("m.awbar = u8::from(bar0);"), "EQUIV",
  "`bar0` of `encode_write` is true only for `WriteBarrier` (ace.rs 386-400); the caching manager's write kinds are WriteClean / WriteBack / Evict / WriteEvict (lines 741-757), so `awbar` stays 0 without the statement", r"delete:delete", 488)
e(F, q("m.arid = op.id;"), "EQUIV",
  "the line repeats `m.arid = op.id` of 456 in the same match arm (the DVM branch of `(Ph::Addr, false)`): the second assignment stores the value that is already there", r"delete:delete", 475)

# ---- AceMgr::op_clock
e(F, q("op.beat = 0;"), "EQUIV",
  "`op.beat` is 0 from `start` (648: `beat: 0`) and nothing changes it in the Addr phase (only the WData / Resp arms of `op_clock` increment it), so the reset on the AW / AR handshake stores the value that is already there", r"delete:delete", 533)
e(F, q("let n = if op.kind.single_beat() { 1 } else { BEATS };"), "EQUIV",
  "mutation `1 -> 0`: `n` is read only in `s.rlast || op.beat >= n` (548) after `op.beat += 1` (547), so `op.beat >= 1` and `op.beat >= 0` are the same condition (the other mutation of this line, `1 -> 2`, is killed by reads_end_by_count_when_rlast_is_missing)", r"lit:1->0@55", 546)
e(F, q("if op.beat < BEATS {"), "EQUIV",
  "the arm is left as soon as `s.rlast || op.beat >= n` (548) with n <= BEATS (542), so at 543 `op.beat` is at most n - 1 < BEATS and `<` and `<=` select the same beats (the copy of a beat number BEATS would index past the buffer; no input reaches it)", r"cmp:<-><=@30", 547)
e(F, q("if (!write && prev.rack) || (write && prev.wack) {"), "EQUIV",
  "the arm `Ph::Ack` is reached only in a clock after the clock that set `op.ph = Ph::Ack` (556 / 569), and that clock ended with `drive`, which drives `rack = !op.acked` for a read and `wack = true` for a write in the Ack phase (497-498): `prev.rack` (read) / `prev.wack` (write) is true whenever the arm runs (a read with `acked` finished at 557-560 and never reaches the arm). So `&&` and `||` both give true for every op", r"logic:&&->\|\|@(27|51)", 576)
e(F, q("self.op = None;"), "EQUIV",
  "`finish_op` is called only at 559 and 573 of `op_clock`, which took the operation out of `self.op` at 523 and put it back only at 578, after both returns: `self.op` is already None", r"delete:delete", 586)
e(F, q("let mut v = [0u64; WORDS];"), "EQUIV",
  "`tokens(mask)`: the words whose mask bit is clear keep the filler, and no reader looks at them: `apply_store` writes only the words with the mask bit set (595), `MakeUnique` is started only with a full mask (`(_, true)` at 732 needs `full`, the retry at 884 needs `mask == 0xFF`) and then every word is a token, and `store` is read nowhere else", r"lit:0->1@21", 615)
e(F, q("self.op = Some(Op { kind, line, id, store, ph: Ph::Addr, beat: 0,"), "EQUIV",
  "mutations of the initial values of the operation: `beat: 0 -> 1` is reset by 529 before the WData / Resp arms read it; `is`, `pd`, `exok` `false -> true` are assigned in 549-551 before `install` reads them (a write never reads them: `write_done` uses `start` and `kind`; a DVM operation returns at the top of `install`)", r"(lit:0->1@71|bool:false->true@(124|135|198))", 652)

# ---- AceMgr::issue
e(F, q("(92..=96, St::I | St::UC | St::SC) => self.start(Kind::CleanShared, line, None),"), "EQUIV",
  "mutation `92 -> 91`: the match is reached only with `r >= 92` (every path of the `if r < 92` block at 737-759 returns), so the extra value 91 of the range is never matched", r"lit:92->91@13", 765)

# ---- AceMgr::snoop_clock / snoop_answer
e(F, q("let line = if dvm { 0 } else { addr_line(s.acaddr) };"), "EQUIV",
  "`Snp::line` of a DVM snoop is never read: the Hold arm for `sp.dvm` (952) and the first branch of the Cr arm (977, `sp.dvm`) do not use it, and the Cd arm is never entered for a DVM snoop (no data)", r"lit:0->1@36", 949)
e(F, q("self.snp = Some(Snp { line, kind, ph: SnpPh::Hold, to: St::I, resp: 0, data: None, xdata: [0; WORDS]"), "EQUIV",
  "`xdata` is assigned at 972 before the Cd phase reads it (the only reader, drive 512, runs only in `SnpPh::Cd`, entered from the Cr arm of a non-DVM snoop that went through the Hold arm 955-974); `beat` is assigned 0 at 997 before the Cd phase reads it (drive 510-513, 1005-1006)", r"lit:0->1@(107|124)", 950)
e(F, q("self.stats[2] += 0;"), "EQUIV",
  "adding zero", r"delete:delete", 978)
e(F, q("sp.beat = 0;"), "EQUIV",
  "`Snp::beat` is 0 from the constructor (946) and only the Cd arm increments it (1005), which runs after this transition and once per snoop: the reset stores the value that is already there", r"delete:delete", 1001)
e(F, q("pd = false;"), "EQUIV",
  "`if !dt { pd = false; }` (1042): pd is true only when `dirty && !to_dirty` (1036) or in the `MakeInvalid` dirty branch, which sets `pd = dt && ..` (1040); a dirty line has `dt` true (1037: `dt = dirty || ..`) except in that branch, where pd already implies dt; so `!dt` implies `pd == false` before the statement", r"delete:delete", 1047)
e(F, q("pd = false;"), "EQUIV",
  "`if st == St::I { dt = false; pd = false; }` (1045): `dirty` is false for St::I, so `pd = dirty && !to_dirty` (1036) is already false, and the MakeInvalid branch needs `dirty`; the statement stores the value that is already there", r"delete:delete", 1052)

# ---- AceLiteMgr
e(F, q("if (!op.write && prev.arvalid && prev.arbar & 1 == 0 && s.arready) || (op.write && prev.awvalid && prev.awbar & 1 == 0 && s.awready) {"), "EQUIV",
  "while an operation is in its Addr phase it owns its address channel: `fin` (1234-1255) drives the operation's own AR / AW first and a barrier half only `if !b.ar_sent && !m.arvalid` / `!m.awvalid` (1269, 1281), and the operation is created after the operation section of the clock that created it, so `prev.arvalid` (read) / `prev.awvalid` (write) is always the operation's own request with AxBAR = 0: the AxBAR test is true whenever the valid is, and `& 1 == 0`, `& 2 == 0`, `& 0 == 0` give the same result", r"lit:1->(0|2)@(66|132)", 1169)
e(F, q("op.beat = 0;"), "EQUIV",
  "`LOp::beat` is 0 from `issue` (1315) and nothing changes it in the Addr phase (only the WData / Resp arms increment it): the reset stores the value that is already there", r"delete:delete", 1171)
e(F, q("self.op = None;"), "EQUIV",
  "the operation was taken out of `self.op` by `self.op.take()` at 1162 and is put back only at 1200, after both returns: `self.op` is already None", r"delete:delete", 1189)
e(F, q("self.op = None;"), "EQUIV",
  "the operation was taken out of `self.op` by `self.op.take()` at 1162 and is put back only at 1200, after both returns: `self.op` is already None", r"delete:delete", 1197)
e(F, q("let mut op = LOp { write, kind, line, id, ph: Ph::Addr, beat: 0,"), "EQUIV",
  "`beat: 0 -> 1`: reset by 1167 on the address handshake before any arm reads it (the buffers `buf` / `buf_x` of the same line are killed by unreceived_beats_of_a_short_read_response_read_as_zero)", r"lit:0->1@70", 1319)
e(F, q("ex[i] = 0;"), "EQUIV",
  "`exp_x` is zero everywhere except byte 16 in a run with `cfg.xdata` (the only place that sets a mask is 1339-1341, which assigns byte 16 after this loop whenever xdata is on): `ex[i]` is zero already for every i != 16, and for i == 16 it is overwritten at 1341 (xdata) or already zero (no xdata)", r"delete:delete", 1330)
e(F, q("ex[0] = 0;"), "EQUIV",
  "`exp_x` is zero everywhere except byte 16 (see 1326): `ex[0]` is zero already", r"delete:delete", 1337)

# ---- the interconnect
e(F, q("next_job: 0,"), "EQUIV",
  "job numbers are keys of a BTreeMap and are only compared with each other (`*jid < id` at 1793, `Some(id)` equality at 1686 / 1709 / 2131): a different start value keeps every order and every equality", r"lit:0->1@22", 1500)
e(F, q("self.next_job += 1;"), "EQUIV",
  "job numbers are only compared with each other (see 1488): a step of 2 keeps their order and equality", r"lit:1->2@29", 1567)
e(F, q("self.next_job += 1;"), "EQUIV",
  "job numbers are only compared with each other (see 1488): a step of 2 keeps their order and equality", r"lit:1->2@25", 1616)
e(F, q("self.next_job += 1;"), "EQUIV",
  "the job number of the second, spurious DVM Complete of the lone-manager fault (`DvmEarlyComplete`): job numbers are only compared with each other (see 1488): a step of 2 keeps their order and equality", r"lit:1->2@33", 1597)
e(F, q("n_beats: 0,"), "EQUIV",
  "`n_beats` is assigned before every entry into `Stage::RBeat` (1800 barrier, 1979 DVM, 2082 respond) and read only in the RBeat arm (1809) and `drive`", r"lit:0->1@21", 1639)
e(F, q("if b < BEATS {"), "EQUIV",
  "the beat is stored only on a handshake of the W channel: `prev[p].wready` was true when the last `drive` computed it from `j.wgot < BEATS` (2123), and `wgot` changes only by this handshake, so `b = wgot < BEATS` whenever the line runs: `<` and `<=` select the same beats", r"cmp:<-><=@20", 1548)
e(F, q("j.port = origin;"), "EQUIV",
  "the template job is a clone of the Sync's job (on_read_done 2101), whose port is the initiator `origin` (2103): the assignment stores the value that is already there", r"delete:delete", 1573)
e(F, q("j.wake = self.cyc + 1;"), "EQUIV",
  "the new job is inserted (1578) after the loop that advances the jobs of this clock (1546-1549): its first `advance` is in clock cyc + 1, where `self.cyc < wake` is false for every wake <= cyc + 1 (`cyc + 1`, `cyc + 0`, `cyc - 1`, or the old wake of the template, which is in the past)", r"(arith:\+->-@29|lit:1->0@32|delete:delete)", 1593)
e(F, q("j.wake = self.cyc + 1;"), "EQUIV",
  "`next_snoop` runs inside `advance(id)` of clock cyc and the job is advanced once per clock, so its next `advance` is in clock cyc + 1, where `self.cyc < wake` is false for every wake <= cyc + 1 (`cyc + 1`, `cyc + 0`, `cyc - 1`, or the old wake, which was already passed when this clock advanced the job)", r"(arith:\+->-@29|lit:1->0@32|delete:delete)", 1903)
e(F, q("j.wake = self.cyc + 1;"), "EQUIV",
  "`try_begin` runs inside `advance(id)` of clock cyc and the job is advanced once per clock: its next `advance` is in clock cyc + 1, where `self.cyc < wake` is false for every wake <= cyc + 1 (`cyc + 1`, `cyc + 0`, `cyc - 1`, or the old wake, already passed in this clock)", r"(arith:\+->-@25|lit:1->0@28|delete:delete)", 1942)
e(F, q("j.locked = false;"), "DEAD",
  "`Job::locked` is written (1577, 1634, 1911) and read nowhere (grep of `locked` in ace_pin.rs): a write-only field (dead-code candidate for the source, line numbers shift)", r"(bool:false->true@23|delete:delete)", 1594)
e(F, q("j.locked = true;"), "DEAD",
  "`Job::locked` is write-only (see 1577)", r"(bool:true->false@19|delete:delete)", 1937)
e(F, q("j.cr_dt = dt;"), "DEAD",
  "`Job::cr_dt` is written (1632, 1753) and read nowhere (the data phase uses the local `dt` of 1734 and `cr_pd`): a write-only field (dead-code candidate)", r"delete:delete", 1779)
e(F, q("if self.jobs[&id].dvm && !self.jobs[&id].synthetic && self.jobs[&id].targets.len() > 1 && self.fault(PinFault::DvmShortRound) {"), "EQUIV",
  "fault injection `DvmShortRound`: with a single recipient `j.ti = len - 1` is `0`, the value `ti` already has (it is the first CR of the round), so `> 1`, `>= 1`, `> 0` differ only in whether the one-shot `armed` flag is spent, and `fault(DvmShortRound)` is the only reader of `armed` for this fault kind (1738): spending it on a single-recipient round changes nothing a later round could observe, since such a system never has a round with two recipients", r"(cmp:>->>=@102|lit:1->0@105)", 1764)
e(F, q("j.ti = j.targets.len().saturating_sub(1);"), "EQUIV",
  "fault injection `DvmShortRound`: the following `j.ti += 1` (1758) gives `len` (original) or `len + 1` (mutant), both >= `targets.len()`, so `next_snoop` ends the round in both; the target index of a DVM snoop is read again only in SnAc / SnCr / SnCd, which a finished round never enters, and a DVM CR carries no data (CRRESP[0] = 0 from every conforming manager, H D13.2.2), so the SnCd stage (the only reader of `targets[ti]` after the increment) is not entered", r"lit:1->0@62", 1767)
e(F, q("j.port = w;"), "EQUIV",
  "fault injection `DvmEarlyComplete`: the port of the synthetic job is read only by `busy` (1565, evaluated only while the fault is armed, i.e. before this line has ever run) and by the older-job scan of `Stage::Barrier` (1793), which can delay a later DvmComplete job of that port by the few cycles the synthetic job lives (no rule of the family fixes that latency, H D13.2.2); the AC address of the Complete is `targets[0]` (1573), which is assigned `w` in either case", r"delete:delete", 1583)
e(F, q("out = self.mem[line];"), "EQUIV",
  "`j.out` (2078) is read only in the RBeat arm of `drive` (2146), which a write job never enters (a write goes to BDrive, 2085): the data of a write response is not driven", r"delete:delete", 2086)
e(F, q("out_x = self.mem_x[line];"), "EQUIV",
  "`j.out_x` is read only in the RBeat arm of `drive` (2148): a write job never enters it (see 2060)", r"delete:delete", 2087)
e(F, q("let n = if kind.single_beat() { 1 } else if kind.is_write() { 0 } else { BEATS };"), "EQUIV",
  "`n_beats` of a write job is never read: it is read in the RBeat arm (1809) and `drive` (2143), and a write job goes to BDrive (2085)", r"lit:0->1@70", 2096)
e(F, q(".map(|i| AceLiteMgr::new(LiteCfg { idx: n_cached + i, n_lines, own_lo: store_lines"), "EQUIV",
  "`LiteCfg::bar_fault` is read only in `start_barrier` (1216, 1221), which runs only if `barrier_pct > 0` (1205); `AceBench::new` builds `barrier_pct: 0` and the only function that changes `barrier_pct` of a built bench, `with_barriers`, assigns `bar_fault` together with it (2346-2347); the lite `cfg` is private", r"lit:0->1@215", 2334)

e(F, q("c.snoop_filter = true;"), "EQUIV",
  "`AceCfg::new` (ace.rs 485) already builds `snoop_filter: true` and `c` is not touched between its construction (2184) and this line", r"delete:delete", 2220)
e(F, q("m.arsnoop = sn;"), "EQUIV",
  "the ACE-Lite manager's read is always `Kind::ReadOnce` (issue, 1307 / 1309) and `encode_read(ReadOnce)` is `(false, 0)` (ace.rs 370): `sn` is 0, the value `m.arsnoop` has in the fresh `AceM::default()` (1230)", r"delete:delete", 1247)
for ln, txt in [(1276, "m.araddr = 0;"), (1277, "m.arlen = 0;"), (1282, "m.arsnoop = 0;"), (1288, "m.awaddr = 0;"), (1289, "m.awlen = 0;"), (1294, "m.awsnoop = 0;")]:
    e(F, q(txt), "EQUIV",
      "the barrier half is driven only `if !b.ar_sent && !m.arvalid` / `!m.awvalid` (1269 / 1281), i.e. when the operation drives nothing on that channel, so the field is still 0 from `AceM::default()` (1230): the assignment of 0 stores the value that is already there", r"delete:delete", ln)
e(F, q("j.retained |= is;"), "EQUIV",
  "`retained` is read once, in `respond` (1985 / 2004) for `ReadNotSharedDirty`: `takes_pd = !others && !retained`. A snooped holder that answers IsShared keeps its snoop-filter bit (1736 clears it only for `!is`), so `others` (1991) is already true and `retained` adds nothing; the two differ only if that holder's own Evict / WriteBack completes (BDrive 1855 clears its bit) between its CR and the response, with the holder having passed dirty data and no other copy left: then the original keeps the data shared (memory is updated with the dirty line, 2008-2015) and the mutant hands PassDirty to the requester. Both outcomes are legal ACE responses (the holder no longer has a copy), so no oracle independent of the model prescribes one of them (not killed: needs four ports and an Evict inside a snoop round)", r"delete:delete", 1777)
e(F, q("Some(d) if kind == WriteUnique => (line_to_bytes(&d), line_to_bytes(&self.jobs[&id"), "EQUIV",
  "the arm picks the dirty data a snooped holder passed as the base of the merge of a WriteUnique, but the block 2008-2015 has already stored exactly that data (and its unknown mask) in `self.mem[line]` / `self.mem_x[line]` for every kind that neither takes the dirty data nor discards it (`!takes_pd`: false for WriteUnique, `!discards`: WriteUnique is not MakeUnique / MakeInvalid / WriteLineUnique, `!stale`: the StaleData fault applies to ReadUnique / ReadShared only), so the `_` arm reads the same base for WriteUnique; for WriteLineUnique the merge replaces every byte of the line (IHI0022H: \"WriteLineUnique and WriteEvict transactions are required to have every write data strobe asserted ... sparse write data strobes are not permitted\"), so its base is not read", r"(cmp:==->!=@32|invert:arm !\(kind == WriteUnique\))", 2063)

# ---- the RNG-dead fallback of AceLiteMgr::issue (1329-1334): "no strobe was drawn" needs 64 consecutive `pct(40)` failures
for ln, rx, what in [
    (1333, q("if op.strb.iter().all(|s| *s == 0) {"), "the guard `all strb == 0` -> `== 1`"),
    (1334, q("op.strb[0] = 1;"), "the strobe of the fallback"),
    (1335, q("op.data[0] = 0x5a;"), "the data byte of the fallback"),
    (1336, q("e[0] = 0x5a;"), "the expected byte of the fallback"),
    (1337, q("ex[0] = 0;"), "the expected unknown mask of the fallback"),
]:
    e(F, rx, "EQUIV",
      "the fallback block 1329-1334 (" + what + ") runs only when none of the 64 byte draws `self.rng.pct(40)` of the write (1320) selected a byte (a WriteUnique; a WriteLineUnique selects all): probability 0.6^64 = 6.3e-15 per write; the generator is xorshift64* with the state `seed * 0x9E3779B97F4A7C15 | 1` (types.rs 237-243), so seeds that do it exist in principle (about 2^63 * 6.3e-15 = 5.8e4 of the 2^63) but none can be found by search (a SAT search of the 64-bit state for 32 such draws did not finish in 500 s, and each further draw multiplies the work by 1/0.6) and `AceLiteMgr::rng` is private; reported to the parent as a source-level dead-code candidate (lift the fallback into a function that a test can call)",
      r"(lit:.*|delete:delete)", ln)
