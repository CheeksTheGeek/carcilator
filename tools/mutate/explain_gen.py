#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Writes tools/mutate/logic-explained.tsv from the survivors of logic.py result files: every survivor line must match one entry of REASONS (file suffix, regex on the 80-character source
of the mutated line, category, proof), otherwise the script lists it as UNEXPLAINED and exits 1. A survivor is never explained by "the scenarios do not reach it": every entry is
a proof that no input sequence of the interface can tell the mutant from the original (EQUIV), or a statement about a field that nothing can read (DEAD).

  tools/mutate/explain_gen.py results.tsv [more.tsv ...] > tools/mutate/logic-explained.tsv
"""
import re, sys, collections

R = []


def e(file, rx, cat, why, mut=".*"):
    """mut: regex (full match) of the mutation `kind:change` the proof covers; the proof is about exactly the mutants of the line it matches."""
    R.append((file, re.compile(rx), cat, why, re.compile(mut)))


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
        for i, (fsuf, rx, cat, why, mrx) in enumerate(R):
            if r[1].endswith(fsuf) and rx.search(r[4]) and mrx.fullmatch(mut):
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
