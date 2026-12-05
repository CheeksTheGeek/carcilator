# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# cohmut group B: proofs for the survivors of chi_sys.rs / chi_link.rs / chi_pin.rs that no input of the interface can tell from the original (see docs/ref/bridges/wip/B-result.tsv)

e('amba/src/chi_link.rs', r'if inp\.rxlinkactivereq \&\& !self\.rx_run \{', 'EQUIV',
  '`rx_run` implies `o.rxlinkactiveack` (= the previous `rxlinkactiveack`): `rx_run` is set to true only at line 187, under `inp.rxlinkactivereq && prev.rxlinkactiveack && !self.rx_run`, so the previous acknowledge is true then, and `o.rxlinkactiveack` starts every cycle at the previous value (`let mut o = LinkOut { txlinkactivereq: prev.txlinkactivereq, rxlinkactiveack: prev.rxlinkactiveack, .. }` at the top of `clock`); the acknowledge and `rx_run` are cleared together at the `!inp.rxlinkactivereq` branch that follows, and nothing else writes either. `rxlinkactivereq || !rx_run` differs from `rxlinkactivereq && !rx_run` only for (req, rx_run) = (1, 1), where the original keeps the previous acknowledge, which is true by the invariant (same value as the mutant), and (0, 0), where both variants end with the acknowledge forced to false by the `!inp.rxlinkactivereq` branch two statements later (only the last write counts, `o` is read nowhere in between)',
  r'logic:&&->\|\|@31', line=184)
e('amba/src/chi_pin.rs', r'Bits \{ w: vec!\[0; width\.div_ceil\(64\)\], pos: 0 \}', 'EQUIV',
  '`Bits::new` is called only from `pack` with `flit_width(ch)` in {135, 65, 96, 370}; `div_ceil(63)` of these is 3, 2, 2, 6, the same as `div_ceil(64)` (3, 2, 2, 6), so the word vector has the same length',
  r'lit:64->63@41', line=40)
e('amba/src/chi_pin.rs', r'b\.put\(ADDR_BITS as usize, f\.addr \& \(\(1 << ADDR_BITS\) \- 1\)\);', 'EQUIV',
  'the mask becomes 2^49 - 1 instead of 2^48 - 1: the address passed to `put(48, v)` can then have bit 48 set, but `put` writes only the bits `i` in `0..width` (48), so bit 48 is discarded; the packed vector is identical (the `debug_assert!` on `v >> width == 0` is not compiled in the release profile used by the mutation driver and the tests; in a debug build the mutant panics for addresses with bit 48 set)',
  r'lit:1->2@49', line=96)
e('amba/src/chi_pin.rs', r'b\.put\(45, \(f\.addr \& \(\(1 << ADDR_BITS\) \- 1\)\) >> 3\);', 'EQUIV',
  'the mask becomes 2^49 - 1: bit 48 of the address survives the mask, becomes bit 45 after `>> 3`, and `put(45, v)` writes only the bits `0..45`, so it is discarded (release profile, see the REQ line)',
  r'lit:1->2@34', line=129)
e('amba/src/chi_pin.rs', r'b\.put\(45, \(f\.addr \& \(\(1 << ADDR_BITS\) \- 1\)\) >> 3\);', 'EQUIV',
  '`- 1` -> `- 2` clears bit 0 of the masked address only, and the `>> 3` that follows discards bits 2:0',
  r'lit:1->2@52', line=129)
e('amba/src/chi_sys.rs', r'let mut mem = vec!\[\[0u64; WORDS\]; total_lines\];', 'EQUIV',
  'every word of every line of `mem` is assigned by the loop of lines 258-262 (`*x = 0x1000_0000 + ..` for all `l`, `w`), so the filler of the `vec!` is never read',
  r'lit:0->1@28', line=257)
e('amba/src/chi_sys.rs', r'cks\.truncate\(n_rn \+ 1\);', 'EQUIV',
  '`cks` has exactly `n_rn + 1` elements (`(0..=n_rn)`, line 277), so `truncate(n_rn + 1)` and `truncate(n_rn + 2)` are both no-ops',
  r'lit:1->2@28', line=278)
e('amba/src/chi_sys.rs', r'if busmut::off\(file!\(\), \&format_args!\("error"\), std::panic::Location::', 'DEAD',
  'the statement is inside `#[cfg(feature = "mutation")]`: it is not compiled into the test builds the mutation driver judges (no `mutation` feature)',
  r'invert:.*', line=330)
e('amba/src/chi_sys.rs', r'let mut v = \[0u64; WORDS\];', 'EQUIV',
  'the words of `tokens(mask)` outside `mask` are only ever read through `mask`: `apply_store`, `rn_read_done` (`store`), `rn_write_data` (`payload[w] = vals[w]` only `if mask >> w & 1 != 0`) and `rn_dataless_done` CLEAN_UNIQUE use `mask`; `MAKE_UNIQUE` (which copies all of `vals`) is started only with the full mask 0xFF (`rn_issue_f`: `(_, true) => MAKE_UNIQUE` where `full` means `mask = 0xFF`), for which every word is a fresh token',
  r'lit:0->1@21', line=360)
e('amba/src/chi_sys.rs', r'for c in 0\.\.4 \{', 'EQUIV',
  '`ext_out[Req]` is never filled: it receives only flits that `pump_ext` pops from `links[l].ch[1][Req].q`, and the Home sends nothing on REQ toward an RN (`send_rn`, the only producer of Home-to-RN flits, is called only with RSP, SNP and DAT flits; `deactivate`, which also puts REQ link flits, skips the pin link); `ext_flit_out` therefore returns `None` for channel 0 whether or not it is popped',
  r'lit:0->1@17', line=482)
e('amba/src/chi_sys.rs', r'left \|= b\.credits > 0 \|\| !b\.q\.is_empty\(\) \|\| b\.newc > 0 \|\| !self\.ext_ou', 'EQUIV',
  'the term `b.credits > 0` of `left` only decides when nothing else is pending, but whenever `b.credits > 0` either the `if` of line 540 has just pushed a link flit into `b.q` (credits > 0, `q` empty, `ext_out` empty), or `b.q` or `ext_out` was already non-empty: in all three cases the terms `!b.q.is_empty()` / `!self.ext_out[cc].is_empty()` are true, so `credits > 1` and `credits > 0` give the same `left`',
  r'lit:0->1@32', line=544)
e('amba/src/chi_sys.rs', r'self\.links\[l\]\.run = false;', 'EQUIV',
  'after the 200-cycle return loop above every channel of every internal link holds zero credits (every credit went back as a link flit, which the receiver drops without returning anything), and nothing is in flight, queued for credits to be sent, or owed (`flight`, `rx`, `to_issue`, `newc` are empty / zero): `pump` has nothing to act on whether `run` is set or not, and no flit can be sent without a credit; the next `activate` sets `run` and `to_issue` itself',
  r'bool:false->true@32|delete:delete', line=657)
e('amba/src/chi_sys.rs', r'self\.rns\.iter\(\)\.all\(\|r\| r\.tx\.is_none\(\) \&\& r\.follow\.is_none\(\) \&\& r\.snp_', 'EQUIV',
  "the terms `follow.is_none()` and `snp_q.is_empty()` are implied by the other terms of `idle()` whenever `tx` is `None`: `follow` is set only by `rn_dataless_done` (CleanUnique that found its line empty) together with a CompAck that is in flight on the RSP link (pumped in that very step) or, if `MissingCompAck` swallowed it, with the Home's tracker still in WaitAck (`exp_ack`), and it is taken at the start of the next `rn_step`; a snoop stays in `snp_q` past a step only while the RN's REQ queue is non-empty (link not idle) or behind other queued snoops, and every snoop sent has a Home tracker waiting for its response (`snp_out > 0`), so `htx` is non-empty; `tx.is_none() || (follow.is_none() && snp_q.is_empty())` therefore equals the original in every state that satisfies the remaining conjuncts",
  r'logic:&&->\|\|@47', line=714)
e('amba/src/chi_sys.rs', r'self\.rns\.iter\(\)\.all\(\|r\| r\.tx\.is_none\(\) \&\& r\.follow\.is_none\(\) \&\& r\.snp_', 'EQUIV',
  '`tx` is `Some` only while the transaction is in flight: from `rn_start` (request flit in `links[i].ch[0][Req]`) until the step that completes it (`stage = Done` -> `tx = None` at the end of that `rn_step`); in between, at every step boundary at least one of the other conjuncts is false: a request / response / data flit is queued, in flight or unread in some link, or the Home holds a tracker (`htx`) for it, or the request waits for a `PCrdGrant` (`waiters` / `reserved`, Request Retry), or a Subordinate transaction is open (`sn_tx`); `(tx.is_none() && follow.is_none()) || snp_q.is_empty()` therefore equals the original whenever the remaining conjuncts hold',
  r'logic:&&->\|\|@69', line=714)
e('amba/src/chi_sys.rs', r'beats: 0,', 'EQUIV',
  '`RTx.beats` is the set of data beats received (`t.beats |= 1 << (data_id >> 1)`, completion at `== 0b11`); the Home sends the two beats in the order `data_id` 0 then 2 (`hn_reply`) on a FIFO channel (the `flight` queue is popped from the front only), so with the initial bit 0 already set the completion happens at the same (second) beat as with 0',
  r'lit:0->1@19', line=777)
e('amba/src/chi_sys.rs', r'resp: 0,', 'EQUIV',
  '`RTx.resp` is read only by `rn_read_done` (`t.resp & 7`), which is reached only from `rn_dat`, and `rn_dat` assigns `t.resp = f.resp` before it calls it',
  r'lit:0->1@18', line=779)
e('amba/src/chi_sys.rs', r'self\.rns\[i\]\.tx\.as_mut\(\)\.unwrap\(\)\.resp = f\.resp;', 'DEAD',
  '`RTx.resp` is written here for COMP / COMP_DBID_RESP, but its only reader is `rn_read_done`, reached only from `rn_dat` after `rn_dat` has overwritten `resp`; a COMP is never the response of a read (reads complete with CompData), so this write is never read (write-only for the transactions that receive it)',
  r'delete:delete', line=975)
e('amba/src/chi_sys.rs', r'\(92\.\.=96, St::I \| St::UC \| St::SC\) => self\.rn_start\(i, CLEAN_SHARED, l', 'EQUIV',
  'the match is reached only for `r >= 92`: the branch `if r < 92 { .. }` above returns on every path (`return self.rn_load(..)` / `return self.rn_start(..)`), so the arm `91..=96` and `92..=96` select the same `r`',
  r'lit:92->91@13', line=862)
e('amba/src/chi_sys.rs', r't\.stage = RS::Wait;', 'EQUIV',
  "`stage` is `Retry(p)` only until the request is resent here; leaving it `Retry(p)` changes nothing: it is read only by `rn_step`'s retry block (`grants[p] > 0`, one grant is created per `RetryAck` and a resent request carries `AllowRetry` = 0 so it is never retried again, hence `grants[p]` is 0 in the next cycle) and by the `== RS::Done` test, and every completion path assigns `stage = Done`",
  r'delete:delete', line=934)
e('amba/src/chi_sys.rs', r'self\.rn_send_ack\(i, t\.dbid\.unwrap_or\(0\)\);', 'EQUIV',
  '`t.dbid` is `Some` on this path: `rn_read_done` is called only from `rn_dat` (line 998), which assigns `t.dbid = Some(f.dbid)` immediately before, so the `unwrap_or` default is never used',
  r'lit:0->1@53', line=1030)
e('amba/src/chi_sys.rs', r'self\.rn_send_ack\(i, t\.dbid\.unwrap_or\(0\)\);', 'EQUIV',
  '`t.dbid` is `Some` on this path: `rn_read_done` is called only from `rn_dat`, which assigns `t.dbid = Some(f.dbid)` immediately before, so the `unwrap_or` default is never used',
  r'lit:0->1@45', line=1057)
e('amba/src/chi_sys.rs', r'let resp = f\.resp \& 7;', 'EQUIV',
  "`resp` of this function feeds only the `Why::Req` events; the Home's `Comp` of a dataless request carries `resp` 0b010 (CleanUnique), 0b110 (MakeUnique) or 0 (`hn_reply`), all with bit 0 clear, so `& 7` and `& 6` agree",
  r'lit:7->6@28', line=1065)
e('amba/src/chi_sys.rs', r'self\.rns\[i\]\.data\[line\] = \[0; WORDS\];', 'EQUIV',
  'the data of a line in state UCE (Unique Clean Empty, no valid data) is never read: `rn_load` excludes UCE, `check_touched` skips `s != St::UCE`, `rn_snoop` sends data only for dirty / UC / SC states, `rn_copyback` sends zero for any state it does not know, and every path leaving UCE overwrites all words (a store of the full mask here, a ReadUnique follow-up whose `rn_read_done` assigns `data[line] = t.data`)',
  r'lit:0->1@46', line=1070)
e('amba/src/chi_sys.rs', r'self\.rns\[i\]\.data\[line\] = \[0; WORDS\];', 'EQUIV',
  'this branch is reached only with the full mask 0xFF (the partial-mask UCE case returned above), and `apply_store` that follows writes all eight words, so the filler is never read',
  r'lit:0->1@46', line=1082)
e('amba/src/chi_sys.rs', r'let mut data = \[0u64; 4\];', 'EQUIV',
  '`data.copy_from_slice(&line[h..h + 4])` overwrites all four words of the buffer before it is used',
  r'lit:0->1@28', line=1115)
e('amba/src/chi_sys.rs', r'if t\.wdata_sent \&\& t\.comp \{', 'EQUIV',
  '`rn_write_data` is called only on COMP / COMP_DBID_RESP / DBID_RESP, and the Home sends DBIDResp before Comp (`hn_data_ready` before `hn_write_done`) or a combined CompDBIDResp: when `wdata_sent` is true the call is for the Comp (which sets `comp = true` first, `rn_rsp` lines 973-976), and `dbid.is_none()` with `comp` true cannot happen (a Comp never precedes the DBID); `wdata_sent || comp` and `wdata_sent && comp` are therefore equal at every call that enters the branch',
  r'logic:&&->\|\|@28', line=1155)
e('amba/src/chi_sys.rs', r'if mask >> w \& 1 != 0 \{', 'EQUIV',
  '`payload[w] = vals[w]` for a word outside `mask` copies `vals[w]`, which is 0 there (`tokens(mask)` leaves unmasked words 0) = the initial `payload[w]`; and the `be` bits of those words are 0 so the Home ignores them',
  r'arith:&->\|@24', line=1166)
e('amba/src/chi_sys.rs', r'for w in 0\.\.4 \{', 'EQUIV',
  '`be_words` has at most four bits (`mask >> 4` of an 8-bit mask, or `mask & 0xF`): bit 4 is 0, so the extra iteration adds nothing',
  r'lit:4->5@24', line=1175)
e('amba/src/chi_sys.rs', r'let mut dd = \[0u64; 4\];', 'EQUIV',
  '`dd.copy_from_slice(&data[h..h + 4])` overwrites all four words before use',
  r'lit:0->1@30', line=1242)
e('amba/src/chi_sys.rs', r'mem_beats: 0,', 'EQUIV',
  "`mem_beats` collects the beats of the Subordinate's CompData (`|= 1 << (data_id >> 1)`, completion at `== 0b11`), which arrive in the order 0 then 2 on a FIFO channel (`sn_step` sends [0, 2]): an initial bit 0 completes at the same beat",
  r'lit:0->1@23', line=1350)
e('amba/src/chi_sys.rs', r'let \(so, dngsd\) = snoop\.unwrap_or\(\(0, false\)\);', 'EQUIV',
  '`(so, dngsd)` is used only inside `for &r in &targets`, and `targets` is non-empty only when `snoop.is_some()`, so the `unwrap_or` default is never used',
  r'lit:0->1@43|bool:false->true@46', line=1413)
e('amba/src/chi_sys.rs', r't\.targets = targets;', 'DEAD',
  '`HTx.targets` is written (here and in the constructor) and never read: the snoop count is `snp_out`, the owners are `dir`',
  r'delete:delete', line=1427)
e('amba/src/chi_sys.rs', r't\.pending_pd_write = true;', 'DEAD',
  'this block (lines 1538-1545) is not reached: `pd` is `Some` only if `t.pd` was set (line 1671, `t.pd = Some(data)`) under `f.resp & 4 != 0 && !write_now`, and `write_now` is `f.resp & 4 != 0 && matches!(op, READ_ONCE | READ_CLEAN | CLEAN_UNIQUE | CLEAN_SHARED | CLEAN_INVALID)`, which is true for every dirty response to CLEAN_UNIQUE / CLEAN_SHARED / CLEAN_INVALID; the dirty data of those requests is written back at once and kept in `any`, never in `pd`',
  r'bool:true->false@41|delete:delete', line=1541)
e('amba/src/chi_sys.rs', r't\.phase = Ph::SnWr;', 'DEAD',
  'same block as line 1541: `pd` is `None` for CLEAN_UNIQUE / CLEAN_SHARED / CLEAN_INVALID (line 1671 / `write_now`), the branch is not reached',
  r'delete:delete', line=1542)
e('amba/src/chi_sys.rs', r'self\.hn_reply\(id, false\);', 'EQUIV',
  '`pass` is read by `hn_reply` only in the response of READ_NOT_SHARED_DIRTY / READ_SHARED / READ_UNIQUE; for CLEAN_UNIQUE / CLEAN_SHARED / CLEAN_INVALID the response is a Comp with a `resp` that does not depend on it',
  r'bool:false->true@34', line=1546)
e('amba/src/chi_sys.rs', r'MAKE_UNIQUE \| MAKE_INVALID => self\.hn_reply\(id, false\),', 'EQUIV',
  '`pass` is read by `hn_reply` only for READ_NOT_SHARED_DIRTY / READ_SHARED / READ_UNIQUE; MAKE_UNIQUE / MAKE_INVALID answer with a Comp that does not depend on it',
  r'bool:false->true@60', line=1548)
e('amba/src/chi_sys.rs', r't\.sent_dbid = true;', 'EQUIV',
  "`sent_dbid` guards `hn_data_ready` against a second call for a write tracker, but there is none: the callers are `hn_after_snoops` (called once: from `hn_snoops_done` or from `hn_step` while `phase == WaitWb`, and the same call sets the phase to WaitData at line 1556, or SnRd at line 1485) and `hn_sn_dat` (once, after the Subordinate's read of a WriteUniquePtl)",
  r'delete:delete|bool:true->false@34', line=1552)
e('amba/src/chi_sys.rs', r'let mut dd = \[0u64; 4\];', 'EQUIV',
  '`dd.copy_from_slice(&data[h..h + 4])` overwrites all four words before use',
  r'lit:0->1@30', line=1620)
e('amba/src/chi_sys.rs', r'let e = t\.snp_partial\.entry\(key\)\.or_insert\(\(0, \[0; WORDS\]\)\);', 'EQUIV',
  '`snp_partial` collects the two beats of a SnpRespData (`e.0 |= 1 << (data_id >> 1)`, complete at `== 0b11`; `e.1` is overwritten in both halves): the beats arrive in the order 0 then 2 on a FIFO channel, so an initial bit 0 completes at the same beat, and the filler data is overwritten by both beats before it is read',
  r'lit:0->1@60|lit:0->1@64', line=1660)
e('amba/src/chi_sys.rs', r't\.wbeats \|= 1 << \(f\.data_id >> 1\);', 'EQUIV',
  '`wbeats` is only used through `count_ones()` (line 1692); `2 << (data_id >> 1)` is `1 << (data_id >> 1)` shifted one place up (the bits stay distinct for the two halves, DataID 0 / 1 and 2 / 3 map to the same bit exactly as before; `wbeats` is a `u8` and the highest bit used is bit 2), so the number of distinct halves counted is identical for every DataID',
  r'lit:1->2@28', line=1689)
e('amba/src/chi_sys.rs', r't\.wmask \|= \(0\.\.4\)\.fold\(0u8, \|m, w\| if f\.be >> \(w \* 8\) \& 0xFF != 0 \{ m ', 'EQUIV',
  '`m | 1 << (w - h)` for h = 4 wraps the `usize` subtraction to 2^64 - 4 + w, and `<<` on `u8` takes its shift amount modulo 8 (overflow checks are off in the release profile of the tests): (w - 4) mod 8 = (w + 4) mod 8, the same bit as `w + h`; for h = 0 both are `w` (in a debug build the subtraction would panic)',
  r'arith:\+->-@95', line=1690)
e('amba/src/chi_sys.rs', r't\.wmask \|= \(0\.\.4\)\.fold\(0u8, \|m, w\| if f\.be >> \(w \* 8\) \& 0xFF != 0 \{ m ', 'EQUIV',
  '`f.be` is the 32-bit byte-enable field of a 256-bit data beat (E.b 13.10, `BE` = 32 bits), so the fifth byte lane of the fold (`be >> 32`) is 0 and adds no word',
  r'lit:4->5@31', line=1690)
e('amba/src/chi_sys.rs', r'if resp == 0 \{', 'EQUIV',
  'after the early return the only remaining action is `if resp & 4 != 0 { write }`, so `resp == 0` and `resp == 1` select the same behaviour: a response with bit 2 clear writes nothing either way',
  r'lit:0->1@19', line=1711)
e('amba/src/chi_sys.rs', r'tm\.pending_pd_write = false;', 'EQUIV',
  '`pending_pd_write` is true only for the READ / CLEAN trackers that wrote dirty snoop data (lines 1531, 1541); a write tracker (this function) never has it set, so assigning false is a no-op',
  r'delete:delete', line=1755)
e('amba/src/chi_sys.rs', r'self\.htx\[id\]\.as_mut\(\)\.unwrap\(\)\.pending_pd_write = false;', 'EQUIV',
  "`pending_pd_write` is read only at line 1778 for the response to this tracker's own Subordinate write; each tracker issues at most one such write and `sn_map` forgets the transaction before the flag is read (line 1772), so no later response reads the flag",
  r'bool:false->true@62|delete:delete', line=1781)
e('amba/src/chi_sys.rs', r'self\.htx\[id\]\.as_mut\(\)\.unwrap\(\)\.pd = None;', 'EQUIV',
  '`pd` is not read after the Subordinate write is on its way: `hn_reply_after_write` -> `hn_reply` uses `t.mem` / `t.snap` only, and the tracker is freed (or waits for CompAck) afterwards',
  r'delete:delete', line=1782)
e('amba/src/chi_sys.rs', r'let mut dd = \[0u64; 4\];', 'EQUIV',
  '`dd.copy_from_slice(&data[h..h + 4])` overwrites all four words before use',
  r'lit:0->1@26', line=1796)
e('amba/src/chi_sys.rs', r'let mem = t\.mem\.get_or_insert\(\[0; WORDS\]\);', 'EQUIV',
  '`t.mem` is `None` here (a read of the Subordinate is issued only when `have` is `None`, `hn_after_snoops`), and both halves are overwritten by the two beats before `hn_data_ready` reads `mem` (at `mem_beats == 0b11`)',
  r'lit:0->1@39', line=1808)
e('amba/src/chi_sys.rs', r't\.mem_beats = 0;', 'EQUIV',
  '`mem_beats` is not read after the second beat: a tracker receives one CompData pair from the Subordinate (one `sn_read` per request), and `sn_map` forgets the transaction at the next line',
  r'lit:0->1@26|delete:delete', line=1813)
e('amba/src/chi_sys.rs', r'self\.sn_tx\[slot\] = Some\(SnTx \{ kind, line, src_txn: f\.txn, beats: 0, d', 'EQUIV',
  '`SnTx.beats` collects the write data beats from the Home (`|= 1 << (data_id >> 1)`, complete at `== 0b11`), sent in the order 0 then 2 on a FIFO channel (`sn_send_data`), so an initial bit 0 completes at the same beat; `data` is overwritten in both halves before it is stored in `mem`',
  r'lit:0->1@78|lit:0->1@88', line=1835)
e('amba/src/chi_sys.rs', r'let mut dd = \[0u64; 4\];', 'EQUIV',
  '`dd.copy_from_slice(&data[h..h + 4])` overwrites all four words before use',
  r'lit:0->1@34', line=1858)
