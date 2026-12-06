# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Group F: survivors of the code of the 2026-12 coherent model fixes (docs/ref/bridges/mutation-report.md, "Model bugs fixed"). Loaded by explain_gen.py (`e` is its registrar).
# Every entry is a written proof that no input can tell the mutants it lists from the original. Where a proof needs the CHI data widths (16, 32 or 64 bytes: E.b Table
# 2-15, 128 / 256 / 512 bit) it says so: the other widths are not CHI widths.
F = "amba/src/chi.rs"

# ---- snp_dvm_parts (E.b Table 8-8): a field range that is widened by one bit reaches a bit position that the neighbouring range already ORs in
e(F, r"let common_p1 = \(r\(10, 4\) << 1\) \| \(r\(40, 11\) << 8\);", "EQUIV",
  "`r(11, 4) << 1` adds Req.Addr[11] at snoop bit 1 + 7 = 8, the position at which `r(40, 11) << 8` already puts Req.Addr[11]: the same bit ORed twice", r"lit:10->11@23", 296)
e(F, r"let p1 = common_p1 \| \(d\(44, 44\) << 38\) \| \(d\(45, 45\) << 39\)", "EQUIV",
  "`d(45, 44) << 38` adds Data[45] at snoop bit 39 (= where `d(45, 45) << 39` puts it) and `d(46, 45) << 39` adds Data[46] at bit 40 (= where `d(46, 46) << 40` puts it): the same bits ORed twice", r"lit:44->45@28|lit:45->46@48", 298)
e(F, r"let \(b41, b42\) = if pici \{ \(d\(44, 44\), d\(45, 45\)\) \}", "EQUIV",
  "the physical-address arm: `b41 = d(45, 44)` has Data[45] as its bit 1, which `b41 << 41` puts at snoop bit 42, where `b42 << 42` puts Data[45] (PA[47]) already; `b42 = d(46, 45)` has Data[46] as its bit 1, put at bit 43, where `d(48, 46) << 43` "
  "puts Data[46] already: the same bits ORed twice", r"lit:44->45@34|lit:45->46@45", 303)
e(F, r"let p2 = 1 \| \(d\(10, 4\) << 1\) \| \(d\(40, 11\) << 8\) \| \(d\(43, 41\) << 38\)", "EQUIV",
  "`d(41, 11) << 8` adds Data[41] at bit 8 + 30 = 38 (= where `d(43, 41) << 38` puts it), `d(11, 4) << 1` adds Data[11] at bit 8 (= where `d(40, 11) << 8` puts it) and `d(49, 46) << 43` adds Data[49] at bit 46 (= where `d(49, 49) << 46` puts it): "
  "the same bits ORed twice", r"lit:40->41@38|lit:10->11@20|lit:48->49@105", 304)
e(F, r"let keep = \|s: u64\| \(s << 3\) & \(\(1u64 << addr_bits\) - 1\);", "EQUIV",
  "`- 2` clears bit 0 of the address mask; bit 0 of `s << 3` is always 0", r"lit:1->2@58", 305)
e(F, r"\[\(keep\(p1\), range, d\(63, 56\) as u8\), \(keep\(p2\), num, 0\)\]", "EQUIV",
  "`d(64, 56)` masks nine bits of `data >> 56`, which has eight (a `u64`): bit 8 does not exist, and the conversion to `u8` keeps eight bits in any case", r"lit:63->64@25", 308)

# ---- atomic_packet_be, data_beat (E.b Table 2-15, 2.10.4)
e(F, r"let be = \(0\.\.db\.min\(64\)\)\.fold\(0u64, \|m, k\|", "EQUIV",
  "`min(65)` differs from `min(64)` only for a data channel wider than 64 bytes, which is no CHI width (128, 256, 512 bit)", r"lit:64->65@28", 1403)
e(F, r"\(be, id < 4 && usize::from\(id\) % \(db / 16\)\.max\(1\) == 0 && be != 0\)", "EQUIV",
  "`id < 4` is implied by `be != 0`: the window `[lo, lo + n)` of an atomic lies in the 64-byte line (its Size-aligned window, `atomic_geom`), a packet of DataID >= 4 starts at byte 64 or above, so `be` is 0 for it: "
  "`id <= 3`, `id < 5` and `id <= 4` give the same verdict", r"lit:4->5@18|cmp:<-><=@15", 1404)
e(F, r"\(be, id < 4 && usize::from\(id\) % \(db / 16\)\.max\(1\) == 0 && be != 0\)", "EQUIV",
  "`db / 16` is 1, 2 or 4 for the CHI widths 16, 32, 64 bytes and `(db / 15)` is the same (16 / 15 = 1, 32 / 15 = 2, 64 / 15 = 4); `.max(0)` and `.max(1)` agree for `db >= 16`", r"lit:16->15@47|lit:1->0@55", 1404)
e(F, r"let step = \(db / 16\)\.max\(1\);", "EQUIV",
  "`db / 15` = `db / 16` for the CHI widths 16, 32, 64 bytes (1, 2, 4), and `.max(0)` = `.max(1)` for `db >= 16`", r"lit:16->15@25|lit:1->0@33", 1414)
e(F, r"let lo = \(\(a as usize & 63\) & !\(span - 1\)\) >> 4;", "EQUIV",
  "`& 62` and `!(span - 2)` change bit 0 of the operand only; `!(span - 1)` clears the low four bits (span >= 16) and `>> 4` drops them: bit 0 never reaches the result", r"lit:63->62@44|lit:1->2@59", 1422)
e(F, r"\(lo\.\.lo \+ span / 16\)\.contains\(&id\)", "EQUIV",
  "`span / 15` = `span / 16` for span 16, 32, 64 (`span` = the larger of the transfer's bytes, a power of two, and the channel width, 16, 32 or 64): 1, 2, 4", r"lit:16->15@37", 1423)
e(F, r"let bit = 1u8 << \(id / step\)\.min\(7\);", "EQUIV",
  "release profile: `id / step` is at most 3 when the DataID is legal (the only case that uses `bit`: `!id_ok ||` decides before `*mask & bit`), and the `min` only keeps the shift amount of an illegal DataID below the width of "
  "`u8`; a shift by 8 or more is masked in the release build (no overflow check), a shift by 6 is never reached with `id / step` > 3", r"lit:7->6@41|lit:7->8@41", 1427)
F = "amba/src/chi_nodes.rs"
e(F, r"\(0\.\.8\)\.fold\(0u64, \|m, b\| if be >> b & 1 != 0 \{ m \| 0xFF << \(b \* 8\) \} else \{ m \}\)", "EQUIV",
  "release profile: `(0..9)` adds `b` = 8, where `be >> 8` on a `u8` and `0xFF << 64` on a `u64` are shifts by the full width, masked to 0 in the release build (no overflow check): the extra term is `m | 0xFF` when bit 0 of `be` is set, "
  "and byte 0 is then already in `m`", r"lit:8->9@8", 82)
F = "amba/src/chi_sys.rs"
e(F, r"let m = \(0\.\.8\)\.fold\(0u64, \|m, b\| if be >> b & 1 != 0 \{ m \| 0xFF << \(b \* 8\) \}", "EQUIV",
  "release profile: `(0..9)` adds `b` = 8, where `be >> 8` on a `u8` and `0xFF << 64` on a `u64` are shifts by the full width, masked to 0 in the release build (no overflow check): the extra term is `m | 0xFF` when bit 0 of `be` is set, "
  "and byte 0 is then already in `m`", r"lit:8->9@24", 1757)
F = "amba/src/chi_nodes.rs"
e(F, r"^0x28\.\.=0x39 => \{$", "EQUIV",
  "`0x27..=0x39` adds opcode 0x27 (CleanSharedPersist) to the atomics arm of `hn_data_ready`, but the arm `CLEAN_UNIQUE | CLEAN_SHARED | CLEAN_SHARED_PERSIST | CLEAN_INVALID` above it matches 0x27 first: the added case is never reached",
  r"lit:0x28->39@12", 1932)
e(F, r"let mut merged = if ptl \{ base\.unwrap_or\(\[0; WORDS\]\) \} else \{ \[0; WORDS\] \};", "EQUIV",
  "`hn_write_done` runs for WriteUniquePtl / WriteNoSnpPtl (`ptl`) and the two Full writes. A Ptl write has a base: `t.mem` is set before the Home answers (`needs_sn_read` reads the Subordinate unless the snoops returned the line, which becomes `t.mem` in `hn_after_snoops`), "
  "so the default of `unwrap_or` is never used; a Full write enables every byte of every word (`be` = 0xFF in the loop below), so the zero base of the `else` arm is replaced entirely", r"lit:0->1@50", 2352)
e(F, r"let mut merged_x = if ptl \{ t\.mem_x \} else \{ \[0; WORDS\] \};", "EQUIV",
  "the `else` arm is the base of a Full write, which enables every byte of every word (`be` = 0xFF in the loop below): the unknown plane of the base is replaced entirely", r"lit:0->1@54", 2353)
F = "amba/src/ace_pin.rs"
e(F, r"if j\.kind == Kind::DvmMessage && !j\.dvm_second && \(j\.dvm_addr >> 12\) & 7 == 4 \{", "EQUIV",
  "`(dvm_addr >> 12) & 6 == 4` also holds for the DVMOp type 5, a Reserved type (E.b / H Table D13-2: types 0 .. 4 are defined) that no manager model issues (`issue_dvm`: `ty = below(5)`, 0 .. 4) and that the "
  "interconnect model never creates (`dvm_addr` is the manager's payload, changed by `DvmBadPayload` in bit 5 only): for every DVM message of the system `& 7 == 4` and `& 6 == 4` agree", r"lit:7->6@91", 1746)
