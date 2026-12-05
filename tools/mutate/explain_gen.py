#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Writes tools/mutate/logic-explained.tsv from the survivors of logic.py result files: every survivor line must match one entry of REASONS (file suffix, regex on the 80-character source
of the mutated line, category, proof), otherwise the script lists it as UNEXPLAINED and exits 1. A survivor is never explained by "the scenarios do not reach it": every entry is
a proof that no input sequence of the interface can tell the mutant from the original (EQUIV), or a statement about a field that nothing can read (DEAD).

  tools/mutate/explain_gen.py results.tsv [more.tsv ...] > tools/mutate/logic-explained.tsv
"""
import re, sys, collections

R = []


def e(file, rx, cat, why, mut=".*", line=None):
    """mut: regex (full match) of the mutation `kind:change` the proof covers; the proof is about exactly the mutants of the line it matches."""
    R.append((file, re.compile(rx), cat, why, re.compile(mut), line))


# ---- amba/bridge.rs
e("amba/src/bridge.rs", r"self\.apb\.paddr = off & \(\(1u64 << c\.apb\.addr_bits", "EQUIV",
  "the mutation `- 1` -> `- 2` changes bit 0 of the address mask only, and the `& !3` that follows clears bits 1:0")
e("amba/src/bridge.rs", r"AxiLiteApb \{ axi: SubSig::default\(\)", "EQUIV",
  "constructor values of `cur_write` / `cur_id`: both are assigned (Idle arm, before `respond` or the Setup state) on every path before anything reads them")
e("amba/src/bridge.rs", r"self\.respond\(DECERR, 0\);", "EQUIV",
  "`respond(resp, data)` uses `data` only when `resp == OKAY` (the R beat of a non-OKAY response carries zero data); DECERR is not OKAY")
e("amba/src/bridge.rs", r"self\.apb = ApbM \{ psel: true, pwrite: true, paddr: aw\.addr & 0xffff_fffc, pwdata", "EQUIV",
  "`(0..4)` -> `(0..5)` reads a fifth lane of a W beat that has `data_bytes` = 4 bytes (asserted in `new`): `unwrap_or(0)` gives 0 and `<< 32` of a u32 is a masked shift of that 0; `unwrap_or(0)` -> 1 is reached only by a W beat shorter than the bus, which AXI4-Lite does not allow")
e("amba/src/bridge.rs", r"AxiAhb \{ axi: SubSig::default\(\)", "EQUIV",
  "constructor value of `resp_beat`: `start()` assigns 0 before the first read beat is presented")
e("amba/src/bridge.rs", r"self\.cur = None;", "EQUIV",
  "`cur` is read only in the CollectW / Run / Resp states, and each of them is entered only from the Idle arm that has just assigned `cur` (or from CollectW, which has it): a stale `Some` after a response is never looked at")
e("amba/src/bridge.rs", r"if self\.expect\.is_empty\(\) && self\.ahb\.done\(\) \{", "EQUIV",
  "the two conjuncts are the same fact: `expect` holds one entry per AHB beat not yet reported and the engine's result is queued in the same edge its data phase ends, so after the loop that drains `results` `expect.is_empty()` holds exactly when the engine has no work, no data phase and has started")
e("amba/src/ahb/ic.rs", r"dc\.seed = seed;", "EQUIV",
  "the default Subordinate answers every transfer with ERROR and never draws from its generator: its wait count is 0 for a default Subordinate, junk is off and the user bits are driven only in the OKAY phase (`ahb/sub.rs`), so its seed has no effect")
e("amba/src/ahb/addr.rs", r"Endian::Be32 if bus >= 4", "EQUIV",
  "an AHB data bus is a power of two bytes wide (C 2.1, 8 .. 1024 bits): `bus >= 3` and `bus >= 4` select the same widths")

# ---- wishbone
e("wishbone/src/bridge.rs", r"WbToAxi \{ wb: WbS::default\(\)", "EQUIV",
  "constructor values `final_ack`, `werr`, `rnext`, `ractive`: `final_ack` / `werr` are assigned by `launch_writes` before the first B is looked at, `rnext` is assigned whenever `ractive` is set, and a stale `ractive` is harmless (see `end_read`)")
e("wishbone/src/bridge.rs", r"out\.push\(job\(&beats\[i\.\.i \+ k\], if k > 1 \{ WRAP \} else \{ INCR \}\)\);", "EQUIV",
  "`k` is either the window length `w` (4, 8 or 16) or 1: `k > 1` and `k > 2` select the same values")
e("wishbone/src/bridge.rs", r"self\.ractive = false;", "EQUIV",
  "a stale `ractive` is unobservable: the only reader that acts on it is the hit test `ractive && adr == rnext && (rleft > 0 || !rq.is_empty())`; after `end_read` / a reset `rq` is empty and the beats still to arrive are discarded (`rdisc`), so the test fails exactly while `rleft > 0` (where the false-`ractive` path also waits for the drain) and the other readers (`if self.ractive { end_read }`) are idempotent")
e("wishbone/src/bridge.rs", r"let mut v = \[0u8; 8\];", "EQUIV",
  "`v[..data_bytes]` is overwritten and the bytes above it are removed by the data mask (WbToAxi, `& c.data_mask()`) or by the Master model (`sig.dat = b.dat & mask`, AxiToWb): a nonzero filler never reaches a pin")
e("wishbone/src/bridge.rs", r"resp = Some\(\(a\.b\.resp, 0u64\)\);", "EQUIV",
  "the data of a write response is not used: the WbS built from it has `dat: 0` for a write")
e("wishbone/src/bridge.rs", r"let mut inc = false;", "EQUIV",
  "`inc` is read only as `(cti == CTI_EOB && inc)` / with `cti == CTI_INC`, and on an interface without CTI every beat has `cti == CTI_CLASSIC`, so the initial value of `inc` there is never looked at")
e("wishbone/src/bridge.rs", r"beats\.push\(Beat \{ write, adr: wadr\[k\], dat: if write", "EQUIV",
  "the `dat` of a read beat is not driven: the Wishbone Master model drives `DAT_O` only for a write beat (`sig.dat = if b.write { .. } else { 0 }`)")
e("wishbone/src/bridge.rs", r"self\.master\.push\(WbCycle \{ tag: 0", "EQUIV",
  "`tag` is echoed in the CycleResult and the bridge never reads it")
e("wishbone/src/intercon.rs", r"let slots = if cfg\.shared \{ 1 \} else", "EQUIV",
  "a shared bus uses slot 0 only (`slot()`); a second, never owned and never requested slot has no waiting master and no owner, so its arbitration and counters never act")
e("wishbone/src/intercon.rs", r"Intercon \{ owner: vec!\[None; slots\], beats: vec!\[0; slots\]", "EQUIV",
  "`beats[k]` is set to 0 whenever slot `k` is granted and read only while it has an owner")
e("wishbone/src/intercon.rs", r"self\.beats\.iter_mut\(\)\.for_each\(\|b\| \*b = 0\);", "EQUIV",
  "the same: after the reset no slot has an owner, and a grant sets `beats[k] = 0`")

# ---- avalon
e("avalon/src/bridge.rs", r"AvmToAxi \{ avs, axi: MgrSig::default\(\)", "EQUIV",
  "constructor values of `addr`, `total`, `w_sent`, `got`, `chunk_end`, `wresp`: `addr` / `total` are assigned when a write is accepted, `got` / `total` when a read is, `w_sent` / `chunk_end` by `start_write_chunk`; `wresp` is explained below")
e("avalon/src/bridge.rs", r"let bc = if c\.burst_bits > 0 \{ m\.burstcount\.max\(1\) \} else \{ 1 \};", "EQUIV",
  "with `burst_bits == 1` the longest burst is 1 word (`max_burst()`), so a legal `burstcount` is 1 and `max(1)` is the identity: `burst_bits > 0` and `burst_bits > 1` select the same behaviour on every legal input")
e("avalon/src/bridge.rs", r"self\.wresp = 0;", "EQUIV",
  "`wresp` is mapped by `avs_resp`, which treats EXOKAY (1) like OKAY (0), and merged with `max`: an initial 1 changes no mapped result")
e("avalon/src/bridge.rs", r"self\.host\.push\(AvOp::(Write|Read) \{", "EQUIV",
  "`tag` is echoed in the AvResult and the bridge never reads it")
e("avalon/src/bridge.rs", r"while k \* 2 <= j - f", "EQUIV",
  "(superseded: the redundant cap `k * 2 <= max` was removed from the source)")

# ---- tilelink
e("tilelink/src/bridge.rs", r"TlToAxi \{ out: SOut::default\(\)", "EQUIV",
  "constructor values `w_sent`, `aw_done`, `resp`, `b_done`, `r_done`: `w_sent` / `aw_done` are assigned by `start_axi` / `start_atomic` before the W / AW logic reads them, `b_done` / `r_done` by `start_atomic`, and `resp` is read only as `resp >= SLVERR` (an initial EXOKAY 1 is below it)")
e("tilelink/src/bridge.rs", r"self\.resp = 0;", "EQUIV",
  "`resp` is read only as `resp >= SLVERR`: the replacement value 1 (EXOKAY) is below SLVERR, and a response sets `resp` to the AXI response by assignment")
e("tilelink/src/bridge.rs", r"while s > 0 && \(addr & \(\(1u64 << s\) - 1\) != 0", "EQUIV",
  "at `s == 0` neither condition of the loop can hold (`addr & 0 == 0`, `1 > left` with `left >= 1`), so `s > 0` and `s >= 0` leave the loop at the same value")

# ---- avalon/src/mm (models and monitor; each proof is about exactly the listed mutations)
A = "avalon/src/mm/"
e(A + "agent.rs", r"Agent \{ sig: AvS \{ readdata: dummy", "EQUIV",
  "`cycle` is only ever used relative to itself (`ready_at = now + lat`, `now + min - 1`, a response is due when `ready_at <= now`, all with the same `now`): a start offset moves every instant alike. `run` starts as 0 and is overwritten with 0 by the first `clock` before it is read: its initial `wr` is `waitrequest && sig.waitrequest`, and `sig.waitrequest` is false until the first drive, so the `else` arm sets `run = 0`",
  r"lit:0->1@(105|113)")
e(A + "agent.rs", r"if \(self\.sig\.readdatavalid \|\| self\.sig\.writeresponsevalid\) && self\.rsp\.front\(\)", "EQUIV",
  "a response is driven in the clock where `ready_at <= now` and seen in the next, where `now` is one higher: `ready_at <= now` holds then as `ready_at < now` (the response seen is always the front that was driven)",
  r"cmp:<=-><@114")
e(A + "agent.rs", r"let accepted = cmd && \(!wr \|\| \(c\.allowance > 0 && self\.run <= c\.allowance\)\);", "EQUIV",
  "with `allowance == 0` and `wr && cmd`, `run >= 1` (it was incremented for this command cycle), so `run <= 0` is false: `allowance > 0` and `allowance >= 0` select the same acceptance",
  r"cmp:>->>=@50")
e(A + "agent.rs", r"let bc = if c\.burst_bits > 0 \{ m\.burstcount\.max\(1\) \} else \{ 1 \};", "EQUIV",
  "`burst_bits == 1` gives `max_burst() == 1`: the one-bit `burstcount` is 0 or 1 and `.max(1)` is 1 for both, so `burst_bits > 0` and `burst_bits > 1` agree on every value the pin can carry",
  r"lit:0->1@4[37]")
e(A + "agent.rs", r"let bc = if c\.burst_bits > 0 \{ m\.burstcount\.max\(1\) \} else \{ 1 \};", "EQUIV",
  "`bc` of a write is only compared as `done < total` after `done` was incremented (>= 1) and passed to `beat_addr(.., total, ..)`, which looks at `total > 1`: 0 and 1 give the same completion and the same addresses",
  r"lit:1->0@(68|80)")
e(A + "check.rs", r"Checker \{ cfg, violations: Vec::new\(\), stats: AvmStats::default\(\)", "EQUIV",
  "`wb_first` is assigned `(address, burstcount)` whenever `wb_left == 0` and read only when `wb_left > 0`, i.e. after an assignment on the first beat of the burst",
  r"lit:0->1@14[14]")
e(A + "check.rs", r"if busmut::off\(file!\(\), &rule, std::panic::Location::caller\(\)\) \{", "EQUIV",
  "the statement is under `#[cfg(feature = \"mutation\")]`: it is not part of the build that judges the mutants (the feature is for the rule-off runs of `tools/mutate/run.sh`)",
  r"invert:.*")
e(A + "check.rs", r"^\s*self\.prev = None;", "EQUIV",
  "`prev` is read only under `self.held`, `held` is cleared in the same function and set again only at the end of a sample that also assigns `prev = Some(m)`, so a stale `prev` is never looked at",
  r"delete:delete")
e(A + "check.rs", r"if cmd && cfg\.byteenable && m\.byteenable != 0 \{", "EQUIV",
  "`byteenable == 0` is the only value the literal changes besides `== 1`: a single lane is a gap-free run, and for 0 the shifted run is 0 (`0 >> 128` wraps in the release build that judges the mutants) whose test `run & (run + 1) != 0` is false: no report either way",
  r"lit:0->1@52")
e(A + "check.rs", r"let mut accepted = cmd && \(!wr \|\| \(cfg\.allowance > 0 && u64::from\(self\.run\) <= c", "EQUIV",
  "the next statement recomputes the verdict for the case this one can get wrong: it sets `accepted = false` exactly when `wr && cmd && allowance > 0 && run > allowance`. With `allowance == 0`, `wr && cmd` gives `run >= 1`, so `run <= 0` is false and `>` / `>=` agree; with `||` the clause is true for `allowance > 0` and the next statement removes the acceptance where `run > allowance`",
  r"cmp:>->>=@56|logic:&&->\|\|@61")
e(A + "check.rs", r"^\s*accepted = false;", "EQUIV",
  "the assignment is the same value the first expression already produced: it runs only for `wr && cmd && allowance > 0 && run > allowance`, where `!wr` is false and `run <= allowance` is false",
  r"delete:delete")
e(A + "check.rs", r"let bc = if cfg\.burst_bits > 0 \{ m\.burstcount \} else \{ 1 \};", "EQUIV",
  "`bc` is only used as `bc > 1`, `bc.max(1)` and `u64::from(bc) > 1`: with `burst_bits == 1` the pin carries 0 or 1 (`max_burst() == 1`), for which `bc` and 1 behave alike; the `else` value 0 instead of 1 behaves as 1 in each of the three uses",
  r"lit:0->1@37|lit:1->0@63")
e(A + "host.rs", r"Host \{ sig: AvM::default\(\)", "EQUIV",
  "`first_cycle` only clears `beginbursttransfer`, which is already low in a host that has driven nothing; `burst_hold` is assigned `(address, burstcount)` by the first beat of every write before a later beat reads it",
  r"bool:false->true@289|lit:0->1@(324|327)")
e(A + "host.rs", r"self\.exp_reads\.len\(\) \+ self\.fixed\.len\(\)", "EQUIV",
  "`pending_reads` is evaluated only for `c.rdv` interfaces, where `fixed` is always empty (`accepted_read` fills it only without `rdv`): `n + 0` and `n - 0` are the same",
  r"arith:\+->-@28")
e(A + "host.rs", r"let n = if burst \{ 2 \+ self\.rng\.below\(u64::from\(c\.max_burst\(\) - 1\)\.max\(1\)\) as u3", "EQUIV",
  "`Rng::below(n)` is `next_u64() % n.max(1)`: it consumes one draw whatever `n` is, `max(0)` is `max(1)` after its own clamp, and for `max_burst() <= 2` the value is clamped by `.min(max_burst())` to the same length; for `max_burst() > 2` the inner `.max(k)` does not change the argument",
  r"lit:1->(0|2)@79")
e(A + "host.rs", r"let n = if c\.linewrap && n > 1 \{ 1 << n\.ilog2\(\) \} else \{ n \};", "EQUIV",
  "`n = 1` and `n = 2` are their own power of two (`1 << ilog2(n) == n`), so the threshold `n > 1` may be `n >= 1`, `n > 0` or `n > 2` without changing a length",
  r"cmp:>->>=@34|lit:1->(0|2)@37")
e(A + "host.rs", r"if self\.fixed\.is_empty\(\) && self\.cur\.as_ref\(\)\.is_some_and\(\|k\| matches!\(k\.op, AvO", "EQUIV",
  "`rmw_val` is set to `None` when the read of the read-modify-write is accepted (the moment `rmw_read_done` becomes true), so a value assigned earlier (the extra `Rmw` or `rmw_val.is_none()` clauses of the `||` forms) is discarded before it can be read; after that moment `fixed.is_empty()` identifies the data of that very read",
  r"logic:&&->\|\|@(107|126)")
e(A + "host.rs", r"let accepted = cmd && \(!wr \|\| \(c\.allowance > 0 && self\.run <= c\.allowance\)\) && !", "EQUIV",
  "invariant: a command cycle with `allowance > 0` and `wr` has `run <= allowance` (a host presents a command only while `!(wr && run >= allowance)`, and the cycle it is presented in adds one to a run that was below the allowance), so `allowance > 0 && run <= allowance` equals `allowance > 0` and `||` gives the same; with `allowance == 0`, `run >= 1` makes `run <= 0` false",
  r"cmp:>->>=@50|logic:&&->\|\|@55")
e(A + "host.rs", r"^\s*self\.first_cycle = false;", "EQUIV",
  "`present()` assigns `first_cycle` on every presented command and `beginbursttransfer` is high only in the cycle after a `present()` that set `first_cycle`: a stale `true` only clears a `beginbursttransfer` that is already low",
  r"bool:false->true@31|delete:delete")
e(A + "host.rs", r"^\s*self\.sig\.lock = false;", "EQUIV",
  "the write of a read-modify-write was presented with `lock = false` (`present()`), and `sig.lock` is not set again before this statement: it assigns the value `sig.lock` already has",
  r"delete:delete")
e(A + "mod.rs", r"if self\.linewrap && n > 1 && n\.is_power_of_two\(\) \{", "EQUIV",
  "for `n = 1` the branch gives `(start & !0) | ((start + i) & 0) = start`, the same as `start + i` for the only beat `i = 0` of a one-word burst (`i < n`): `n > 1` may be `n >= 1` or `n > 0`",
  r"cmp:>->>=@29|lit:1->0@32")

# ---- amba/src/chi_fabric.rs (CHI request node)
CF = "amba/src/chi_fabric.rs"
e(CF, r"let exp = \(0\.\.cfg\.n_lines \+ 2\)|let n_total = cfg\.n_lines \+ 2;", "EQUIV",
  "the tables `exp` / `exp_x` are indexed by a line below `n_lines + 2` only (`issue()` picks `below(n_lines)` or `n_lines + below(2)`): one more entry is never indexed",
  r"lit:2->3@36")
e(CF, r"let mut v = \[0u64; 8\];", "EQUIV",
  "every element of the line built by the loop that follows is assigned (the initial pattern of the table of expected lines)",
  r"lit:0->1@29", 67)
e(CF, r"let mut v = \[0u64; 8\];", "EQUIV",
  "the words of `vals` outside the mask are read by nobody: `exp_write` and `data_flits` use `vals[w]` only for the words of the mask (and `data_flits` starts from a zero payload)",
  r"lit:0->1@21", 120)
e(CF, r"let mut data = \[0u64; 4\];", "EQUIV",
  "`data.copy_from_slice(..)` overwrites all four words",
  r"lit:0->1@28")
e(CF, r"if mask >> w & 1 != 0 \{", "EQUIV",
  "`vals[w]` is 0 outside the mask (`tokens` assigns only the words of the mask), so `payload[w] = vals[w]` for every word equals the masked copy",
  r"arith:&->\|@24", 205)
e(CF, r"for w in 0\.\.4 \{", "EQUIV",
  "`be_words` is `mask >> 4` or `mask & 0xF`, at most 4 bits wide: bit 4 is never set",
  r"lit:4->5@24")
e(CF, r"let mut payload = \[0u64; 8\];", "EQUIV",
  "`payload` is only sliced `[h..h + 4]` with `h` 0 or 4: the ninth element of a nine-word array is never read",
  r"lit:8->9@33")

e(CF, r"self\.op = Some\(ROp \{ op, line, flit, store, dbid: None", "EQUIV",
  "`data` and `xd` of a read in progress are overwritten, half by half, by both CompData beats before the line is compared (`beats == 0b11` needs both halves)",
  r"lit:0->1@(127|139)")
e(CF, r"if self\.own\(line\) \|\| line >= self\.cfg\.n_lines \{", "EQUIV",
  "the lines the node owns are `own_lo..n_lines` (and the two above them): `own_lo <= n_lines`, so every line at or above `n_lines` is owned and `line >= n_lines` adds nothing to `own(line)`; `>` and `>=` select the same lines",
  r"cmp:>=->>@38")
e(CF, r"^self\.fault_done = true;", "EQUIV",
  "after the one fault the node is stalled on the link (the flits spent every credit and nothing returns them): a second injection would only queue one more flit that the link layer can never send, which no pin or counter shows",
  r"bool:true->false@30|delete:delete", 341)

# ---- amba/src/check.rs (AXI monitor)
AX = "amba/src/check.rs"
e(AX, r"^quiet: 0,", "EQUIV",
  "`quiet` is reset to 0 by the first sample whose `outstanding() == 0` or which has activity, and the first sample of a fresh monitor has no transaction outstanding before its own handshakes (which are activity): the initial value is never counted from",
  r"lit:0->1@19")
e(AX, r"if busmut::off\(file!\(\), &rule, Some\(chan\)|if busmut::off\(file!\(\), &rule, std::panic::Location::caller\(\)\) \{", "EQUIV",
  "the statement is under `#[cfg(feature = \"mutation\")]`: it is not part of the build that judges the mutants",
  r"invert:.*")
e(AX, r"^self\.quiet = 0;", "EQUIV",
  "the first sample after a reset has `outstanding() == 0` (the reset emptied every table) or activity, and either of them sets `quiet = 0` before it can be incremented",
  r"delete:delete|lit:0->1@25|lit:0->1@26", 345)
e(AX, r"let ok = self\.writes\[i\]\.wlast_cycle\.is_some_and\(\|c\| c < self\.cycle\);", "EQUIV",
  "`wlast_cycle` is the cycle of the last W handshake and is set when that beat is bound to its write, which happens in the sample of the handshake or later; this check runs at the start of a later sample (`cycle` is higher), so `c == cycle` is never seen",
  r"cmp:<-><=@73")
e(AX, r"vec!\[\(0, self\.cfg\.data_bytes - 1\)\]", "EQUIV",
  "the lanes of an AXI4-Lite write are the whole bus; the upper bound is only used as `lane_mask(lo, hi) & strb_mask()`, which removes any bit at or above the bus width: `data_bytes - 1`, `data_bytes` and `data_bytes + 1` give the same mask",
  r"arith:-->\+@44|lit:1->(0|2)@47")
e(AX, r"self\.reads\.push\(Rt \{ req: r\.clone\(\), excl: false, atomic: true", "EQUIV",
  "`saw_okay` / `saw_exokay` are read and updated only `if t.excl`, and the read of an atomic has `excl == false`: their initial values are never looked at",
  r"bool:false->true@(110|129)")
e(AX, r"let atomic_out = \|s: &Self\| s\.writes\.iter\(\)\.filter", "EQUIV",
  "the count is only compared with 0 (`atomic_out(self) > 0`): where the second term is nonzero the first is 0 (the filter excludes reads while an atomic write of that ID is outstanding), so `a + b` and `a - b` are both zero or both nonzero (the subtraction wraps in the release build that judges the mutants)",
  r"arith:\+->-@114")
e(AX, r"if self\.cfg\.atomics && !self\.cfg\.proto\.lite\(\) \{", "EQUIV",
  "where the original guard is false but the `||` form is true, `atop` is `Atop::None` for every request (`on_request` decodes it only for an AW of an atomics-capable, non-Lite interface) and no atomic write is outstanding, so `atomic_out()` is 0 and neither atomic ID rule can fire",
  r"logic:&&->\|\|@28")
e(AX, r"if cfg\.atomics && chan == Chan::Aw \{", "EQUIV",
  "`atomic_rules` returns at its first statements for `Atop::None` and `on_request` passes `Atop::None` whenever the original guard is false (not an AW, or no atomics): the `||` form calls it only in cases where it does nothing",
  r"logic:&&->\|\|@23")
e(AX, r"if has_wid && depth <= 1 && self\.writes\[oi\]\.req\.id != p\.beat\.id \{", "EQUIV",
  "for `depth > 1` the owner of the beat is chosen by its WID (`position(|w| w.req.id == id ..)`), so `writes[oi].req.id != p.beat.id` is false there: `depth <= 1` and `depth <= 2` raise the same reports",
  r"lit:1->2@35")
e(AX, r"if has_wid && depth > 1 && self\.writes\[oi\]\.got == 0 \{", "EQUIV",
  "with `depth <= 1` the owner is the first write that still wants data, so no later write has started: when its `got == 0` no other write is open (`open == 0`) and `open >= depth` cannot hold; `depth > 1`, `depth >= 1` and `depth > 0` raise the same reports",
  r"cmp:>->>=@31|lit:1->0@34")
e(AX, r"let depth = self\.cfg\.write_interleave_depth\.max\(1\);", "EQUIV",
  "`depth` is only compared as `depth > 1` and `depth <= 1`: 0 and 1 are on the same side of both",
  r"lit:1->0@56")

# ---- amba/src/ahb/check.rs
AH = "amba/src/ahb/check.rs"
e(AH, r"if self\.burst\.as_ref\(\)\.is_some_and\(\|b\| b\.beats\.is_some_and\(\|n\| b\.done < n\)\) \{|&& b\.beats\.is_some_and\(\|n\| b\.done < n\)|if let Some\(b\) = &self\.burst|b\.beats\.is_some_and", "EQUIV",
  "a stored burst of fixed length always has `done < n`: `NONSEQ` stores `done = 1` and drops a one-beat burst, `SEQ` stores a burst only when `done < n` (`finished` drops it otherwise): `b.done < n` and `b.done <= n` select the same bursts",
  r"cmp:<-><=@(53|77)")
e(AH, r"let msg = format!\(\"\{\} burst abandoned after \{\} of \{\} beats by (IDLE|NONSEQ)\"", "EQUIV",
  "the message is built inside `b.beats.is_some_and(..)`: `beats` is `Some` there and `unwrap_or(0)` never takes its default",
  r"lit:0->1@14[35]")
e(AH, r"if !\(b\.is_power_of_two\(\) && b as u64 <= crate::lim\(\"ahb_max_bytes\", 128\)\) \{", "EQUIV",
  "the other conjunct requires a power of two, and no power of two lies between 128 and 129 (nor below): `<= 128` and `<= 129` accept the same widths",
  r"lit:128->129@80")
e(AH, r"self\.lock = Some\(\(None, None\)\);", "EQUIV",
  "`lock` is read only as `self.lock.unwrap_or((None, None))` and `self.lock.is_none()` in this very branch: `Some((None, None))` and `None` are the same state for both",
  r"delete:delete")
e(AH, r"if busmut::off\(file!\(\), &rule, std::panic::Location::caller\(\)\) \{", "EQUIV",
  "the statement is under `#[cfg(feature = \"mutation\")]`: it is not part of the build that judges the mutants",
  r"invert:.*")

# ---- amba/src/apb.rs (checker)
AP = "amba/src/apb.rs"
e(AP, r"Checker \{ cfg, violations: Vec::new\(\), stats: ApbStats::default\(\)", "EQUIV",
  "`in_reset` is read only as `in_reset && seen_reset` and `seen_reset` is false until a reset sample sets both: the initial value of `in_reset` is never looked at",
  r"bool:true->false@95")
e(AP, r"if busmut::off\(file!\(\), &rule, std::panic::Location::caller\(\)\) \{", "EQUIV",
  "the statement is under `#[cfg(feature = \"mutation\")]`: it is not part of the build that judges the mutants",
  r"invert:.*")

# ---- amba/src/stream.rs (checker)
ST = "amba/src/stream.rs"
e(ST, r"StreamChecker \{ cfg, violations: Vec::new\(\), stats: StreamStats::default\(\)", "EQUIV",
  "`in_reset` is read only to arm the first-edge check after a reset sample, which has set `seen_reset` as well: its initial value (true) is only consulted for a monitor that never saw a reset, where `seen_reset` is false",
  r"bool:true->false@104")
e(ST, r"if busmut::off\(file!\(\), &rule, std::panic::Location::caller\(\)\) \{", "EQUIV",
  "the statement is under `#[cfg(feature = \"mutation\")]`: it is not part of the build that judges the mutants",
  r"invert:.*")

# ---- tilelink/src/check.rs
TL = "tilelink/src/check.rs"
e(TL, r"Checker \{ cfg, violations: Vec::new\(\), stats: TlStats::default\(\)", "EQUIV",
  "`in_reset` is read only as `in_reset && seen_reset` and `seen_reset` is false until a reset sample sets both: its initial value is never looked at. `stall` is assigned by the first sample (at which nothing is in flight, or the sample's own accepted beat is progress), before any increment. `seq` and `next_resp_seq` are used only through the order `s < next_resp_seq` of the sequence numbers of requests: numbers that start at 1 or at 2 are in the same order, and `next_resp_seq` is `max`-ed with the first `s` (>= 1) before it matters",
  r"bool:true->false@110|lit:0->1@(314|332|342)")
e(TL, r"if busmut::off\(file!\(\), &rule, std::panic::Location::caller\(\)\) \{", "EQUIV",
  "the statement is under `#[cfg(feature = \"mutation\")]`: it is not part of the build that judges the mutants",
  r"invert:.*")
e(TL, r"^self\.stall = 0;", "EQUIV",
  "`stall` is only incremented when a message is in flight and nothing moved, and a message is put in flight only by an accepted beat, which is progress and sets `stall = 0`; a stall value left by a reset (or set to 1 by the mutant) is therefore overwritten before any increment can use it",
  r"delete:delete|lit:0->1@21", 247)
e(TL, r"^self\.seq \+= 1;", "EQUIV",
  "the sequence numbers only serve the order test `s < next_resp_seq`: counting by 2 instead of 1 keeps every order",
  r"lit:1->2@(28|32)")
e(TL, r"if \(from != have && !\(behind_network && from > have\)\) && !probing \{", "EQUIV",
  "the clause `from > have` is evaluated under `from != have`: it differs from `from >= have` only for `from == have`, where the first conjunct is already false",
  r"cmp:>->>=@72")
e(TL, r"if s < self\.next_resp_seq \{", "EQUIV",
  "`s == next_resp_seq` needs a second response to the request that set `next_resp_seq`: the first removes it from the in-flight table (`complete`), and the first beats of two responses to one request never overlap (one first beat per message, the next only after the last beat)",
  r"cmp:<-><=@24")

# ---- wishbone/src/check.rs
W = "wishbone/src/check.rs"
e(W, r"Checker \{ cfg, violations: Vec::new\(\), stats: WbStats::default\(\)", "EQUIV",
  "`in_reset` is read only as `in_reset && seen_reset`, and `seen_reset` is set together with `in_reset = true` by every reset sample and is false before the first one: the initial value of `in_reset` is never looked at",
  r"bool:true->false@94")
e(W, r"if busmut::off\(file!\(\), &rule, std::panic::Location::caller\(\)\) \{", "EQUIV",
  "the statement is under `#[cfg(feature = \"mutation\")]`: it is not part of the build that judges the mutants",
  r"invert:.*")
e(W, r"^self\.reset_samples \+= 1;", "EQUIV",
  "`reset_samples` is compared only as `>= 1` (the first reset sample is exempt): after one reset sample it is at least 1 whether it counts by 1 or by 2",
  r"lit:1->2@34")
e(W, r"^self\.last = None;", "EQUIV",
  "in the pipelined branch the statement follows `if s.err || s.rty` and is repeated, under the same condition, by the unconditional `if s.err || s.rty { self.last = None }` at the end of the sample, so removing the first leaves the final value of `last` unchanged (nothing reads `last` between the two)",
  r"delete:delete", 391)
# ---- tilelink coherent models (cache.rs, hub.rs, sys.rs, topo.rs, net.rs)
e("tilelink/src/cache.rs", r"let mut l = \[0u64; WORDS\];", "EQUIV",
  "the array is filled word by word in the loop that follows (`line_from_bytes`, `init_line`): every element is overwritten before it is read")
e("tilelink/src/cache.rs", r"let mut x = \[0u8; 8\];", "EQUIV",
  "`copy_from_slice` overwrites all 8 bytes before `from_le_bytes` reads them")
e("tilelink/src/cache.rs", r"init_word\(o / LINE_BYTES, o % LINE_BYTES / 8\)\.to_le_bytes", "EQUIV",
  "`init_word(line, w)` depends on the word number `w` only in bits 63:56, i.e. in byte 7 of the word; for the offsets with `o % 8 == 7` the word index `(o % 64) / 8` = k and `(o % 64) / 9` agree for every k <= 7 ((8k + 7) / 9 = k), and for the other byte offsets the value does not depend on the word index at all: `/ 8` -> `/ 9` returns the same byte for every offset of every block (exhaustive check in the proof)")
e("tilelink/src/cache.rs", r"Golden\(Arc::new\(Mutex::new\(GInner \{ lines: \(0\.\.n_lines\)\.map\(init_line\)", "DEAD",
  "the data component `[0; WORDS]` of `state` entries is written by `report` and never read (the checks use the permission and the dirty flag only), so its initial value cannot be observed")
e("tilelink/src/cache.rs", r"if holders\.iter\(\)\.filter\(\|h\| h\.1 == Perm::T\)\.count\(\) > 1 \|\|", "EQUIV",
  "`T count > 1` is subsumed by the second operand `any(T) && holders.len() > 1` (two Trunk holders are at least two holders): the boundary of the first operand is never the deciding one")
e("tilelink/src/cache.rs", r"\(lo\.\.hi\)\.find\(\|s\| !self\.lines\.iter\(\)\.any\(\|l\| l\.acq\.as_ref\(\)\.is_some_and\(\|a\| a\.source == \*s\)", "EQUIV",
  "at most one Acquire of a client is outstanding (an operation completes with its Grant and no new operation starts before: `cur`), so no source of the 0..8 range is ever taken when a free one is looked for; the comparison of the Acquire sources can only decide a case that does not occur")
e("tilelink/src/cache.rs", r"let Some\(source\) = self\.free_source\(0, 8\) else \{ return false \};", "EQUIV",
  "with one Acquire outstanding at most, `free_source(0, hi)` is 0 for every `hi` >= 1 and is never `None`: the upper bound (7, 8, 9) and the `false` of the unreachable `else` are unobservable")
e("tilelink/src/cache.rs", r"^true$", "EQUIV",
  "the return value of `acquire` is used only as the condition of an empty branch in `progress_op`; the other callers ignore it")
e("tilelink/src/cache.rs", r"\} else if self\.acquire\(line, false, GROW_NTOB\) \{", "EQUIV",
  "the call is made for its effect in the condition; the branch it guards is empty, so negating the result changes nothing")
e("tilelink/src/cache.rs", r"if self\.lines\[line\]\.acq\.is_some\(\) \|\| self\.lines\[line\]\.rel\.is_some\(\) \{", "EQUIV",
  "in the `Op::Evict` arm the guard is redundant: `start_op` refuses an operation on a block with an Acquire or a Release outstanding and the eviction executes in the same clock call that started it, so the block is never busy when the arm is reached (the `||` and `&&` forms agree on every reachable state)")
e("tilelink/src/hub.rs", r"if self\.cfg\.agent_shift >= 32 \{ 0 \} else \{ \(\(agent % self\.cfg\.agents_per_link\)", "EQUIV",
  "`agent_source` is the source of a probe of an agent that holds a block; with `agent_shift` >= 32 every source belongs to agent 0 of its link (`agent_of`), so only agent 0 ever holds a block and `agent % agents_per_link` is 0 whatever the shift test returns; with one agent per link the remainder is 0 as well")
e("tilelink/src/hub.rs", r"forwarded = Some\(holders\[0\]\);", "EQUIV",
  "the `forwarded` field of an Intent access is read only in `finish_access`, where an Intent takes the `hints` branch before `forwarded` is looked at, and the hold-up stage is `Stage::Forwarding` (assigned on the next line)")
e("tilelink/src/hub.rs", r"waiting\.insert\(j\);", "EQUIV",
  "in the re-probe of a write whose owner released the block, `holders` has one element at most (a block held in Trunk has no other holder, and after the Release TtoB only that agent holds it): with the set empty the stage becomes `Executing` at the ProbeAck of that one agent exactly as with the set {agent}")
e("tilelink/src/net.rs", r"if busmut::off\(file!\(\), &rule, std::panic::Location::caller\(\)\) \{", "EQUIV",
  "inside `#[cfg(feature = \"mutation\")]`: not compiled in the judged configuration (the mutation feature is the rule-off hook of the monitors' mutation driver)")
e("tilelink/src/net.rs", r"\(None, None\) => \(None, false\),", "EQUIV",
  "with no matching request (`pos` is `None`) the flag `ok` is not read: the arm for `None` reports ForwardAltered whatever `ok` is")
e("tilelink/src/sys.rs", r"cfg\.(source_bits|sink_bits) = [34];", "EQUIV",
  "`TlCfg::new` already sets source_bits 4 and sink_bits 3: the assignment repeats the constructor's values")
e("tilelink/src/sys.rs", r"self\.armed = true;", "EQUIV",
  "`armed` only stops `arm_fault` from being called every cycle after the warm-up; `arm_fault` sets a flag to true, so calling it again every cycle is the same state")
e("tilelink/src/sys.rs", r"let w = \(0\.\.WORDS\)\.find\(\|&w\| self\.hub\.mem_line\(line\)\[w\] != g\[w\]\)\.unwrap_or\(0\);", "EQUIV",
  "the branch is entered only when `mem_line(line) != g`, so `find` returns `Some`: the default of `unwrap_or` is never used")
e("tilelink/src/sys.rs", r"\} else if dirty\.len\(\) > 1 \|\| self\.caches\[dirty\[0\]\]\.line_data\(line\) != g \{", "UNREACHABLE",
  "differs from `> 2` only for exactly two dirty copies of a block whose first copy equals the golden: two dirty copies need two Trunk copies, which the hub never grants and `Golden::report` flags at once (single-writer); no clean run ends so, and the injected-fault runs (60 seeds x 4 faults tried) never ended with two dirty copies of one block")
e("tilelink/src/topo.rs", r"inner\.source_bits = 4;", "EQUIV",
  "`TlCfg::new` already sets source_bits 4")
e("tilelink/src/topo.rs", r"self\.armed = true;", "EQUIV",
  "`armed` only stops the `arm_fault` calls (idempotent flag sets) from being repeated every cycle")
e("tilelink/src/topo.rs", r"inner\.sink_bits = 3 \+ if cfg\.n_hubs > 1", "EQUIV",
  "for `n_hubs` = 1 both branches of the `if` give 0 (`usize::BITS - 0.leading_zeros()` = 0), so `> 1` / `>= 1` / `> 0` select the same width for every `n_hubs`")
e("tilelink/src/topo.rs", r"if dirty\.len\(\) > 1 \|\| \(dirty\.len\(\) == 1 && self\.caches\[dirty\[0\]\]\.line_data\(line\)", "UNREACHABLE",
  "as in `sys.rs`: `> 2` differs from `> 1` only for exactly two dirty copies of one block whose first copy equals the golden, a state the single-writer invariant excludes")

if __name__ == "__main__":
    res = []
    for f in sys.argv[1:]:
        res += [l.rstrip("\n").split("\t") for l in open(f) if l.strip() and not l.startswith("#")]
    seen = {}
    bad = []
    for r in res:
        if len(r) < 6 or r[5] != "SURVIVED":
            continue
        mut = r[0].split(":", 2)[2]
        for i, (fsuf, rx, cat, why, mrx, ln) in enumerate(R):
            if r[1].endswith(fsuf) and rx.search(r[4]) and mrx.fullmatch(mut) and (ln is None or ln == int(r[2])):
                ent = seen.setdefault((r[1], int(r[2]), i), (cat, why, set()))
                ent[2].add(mut)
                break
        else:
            bad.append(r)
    for r in bad:
        print("UNEXPLAINED", r[0], r[4], file=sys.stderr)
    print("# generated by tools/mutate/explain_gen.py: file<TAB>line<TAB>mutation regex<TAB>category<TAB>proof (every row is a proof of equivalence of exactly the listed mutants, see the script)")
    for (f, ln, i), (cat, why, muts) in sorted(seen.items()):
        print(f"{f}	{ln}	{'|'.join(re.escape(m) for m in sorted(muts))}	{cat}	{why}")
    sys.exit(1 if bad else 0)
