# v9-winl: fold width-changing copies and selects into their readers ("selection forwarding")

Base 116dde1d (main + v9-e203d + v9-serv). CPU 13 for every cycle figure (min / median of 11 interleaved runs with Verilator 5.053 two-state in the
same set), `instructions:u` exact, LRM default (four-state). Models: one harness-style build per design and variant (`CARC_NO_SELFWD=1` is the base,
same binary; the final sources of serv, qerv and EL2 are byte-identical to the measured ones, E902's is byte-identical to the base). Short workloads as
in v9-serv (dhry `+iterations=20`, cmark `+iterations=1 +max_cycles=12000000`, EL2 `EL2_tb_top.sv` dhry 300, E902 cmark 2).

## 1. What was built

`crates/carc-schedule/src/fwd.rs` (`copy_forwards`, new section "selection forwarding"): a combinational unit `U` whose body is a pure expression
(constants, reads, gates, `Extract` with a constant offset, `ZExt`, `Trunc`, `Cast`, `Concat`, `Replicate`) and writes a whole variable `b`
(single writer, not observable, plain net / variable, <= 64 bits) is decomposed into pieces, most significant first: `Src{var, lo, len}` (bits of
another plain variable of the same state-ness) or `Hole` (a constant, a gate, anything that is not a bit of a variable). The `Src` pieces become
segments `b[lo +: len] == src[src_lo +: len]` (adjacent pieces of one source merge). Whole equal-type copies stay with the old rule.
`b` is forwarded when every other reader is a plain comb or clocked unit (or an `always` latch promoted from level, the old class test) that does not
write, blockingly, any variable a read of `b` can end at (transitive through whole-copy and selection forwards; NBA stores are fine: they take effect
after every read of the step).

`crates/carc-codegen-native/src/fast.rs` (`Fast::fwd_loc`): after the emitter resolved a read place to a location (root, constant bit offset, width),
a read that lies wholly inside one segment of a forwarded `b` is re-rooted at the source: `root = src`, `off = off - seg.lo + seg.src_lo`, `root_w =
width(src)`, repeated through chains (the whole-copy map is applied between steps). Dynamic offsets, reads that span two segments or touch a hole, and
sources of another representation (two-plane vs native) are left reading `b`. The planes compose exactly: the four-state body reads the same bit
span of the same two planes (`xread` span, `xq_select_ok`: a constant in-range select), so X/Z of the source bits propagate as the stored copy would;
a select outside `b` is never forwarded (its read stays X as before).
`stat.rs` hands the map to every emitter of the top Definition and prints it in `CARC_NATIVE_LOG`; the existing dead-copy rule (no emitted read,
trigger, event-driven reference left) drops `U` only when every read was forwarded, so anything that observes `b` by name (dynamic process, `$display`,
VPI/public/force, hierarchical reference, trigger, change term, assertion) keeps it stored and updated: the pass never forwards `b` at all when a
dynamic / level / suspending unit reads it, and the text-level liveness test covers the rest. The guarded-wake analysis (`guard.rs`) is off whenever a
selection forward exists.

Off switch `CARC_NO_SELFWD=1` (grep: unused before this lane). Knobs: `CARC_SELFWD_MAX_GROUPS=N` (default 64, see section 4), `CARC_SELFWD_FANOUT=N`
(forward only the selects of sources with at most N forwarded selects; default unlimited, see section 4), bisect `CARC_SEL_LIMIT` / `CARC_SEL_FROM`,
log `CARC_FWD_LOG=sel`, census `CARC_FWD_CENSUS=1` (`=2` also prints the unit bodies that have no variable bits).

Reducer `crates/carc-codegen-native/tests/sv/xselfwd.sv` + test `selection_forwarding_reads_the_source_bits_and_keeps_the_x` in `tests/xspec.rs`: a
part select, a bit select, a truncation, a zero extension and a concatenation of four-state variables whose source starts X, takes known bytes and X
bytes again, read by static comb and clocked units, plus one select read by a testbench `initial` (must stay stored). Native == interpreter with
`CARC_XB_CHECK=1`, output equal with the off switch, and the number of static unit calls in the generated source is smaller with the rule on than with
`CARC_NO_SELFWD=1` (the structural check is red with the switch).

## 2. Census (comb units that write one variable; `CARC_FWD_CENSUS=1`, counted before the reader checks)

| reason the old rule keeps the copy / what the unit is | Servant serv | EL2 | E902 |
|---|---:|---:|---:|
| whole copy of equal type: forwarded by the old rule | 37 | 186 | 671 |
| whole copy of unequal type (e.g. `bit` vs `logic`), left to the old rule | 2 | 5 | 6 |
| **part select / bit select / truncation / extension of one variable** | 27 | 1271 | 393 |
| **concatenation of variables only** | 3 | 3 + 31 | 3 |
| concatenation / expression mixing variable bits and gates (the variable pieces forward) | 3 | 15 | 0 |
| -> candidates | 33 | 1320 | 396 |
| -> rejected: read by a dynamic / level / suspending unit | 0 | 0 | 2 |
| -> forwarded | 33 | 1320 | 394 |
| partial write of the target: the vector has several drivers (per-bit or per-field `assign`s) | 15 | 4744 | 6803 |
| body not a pure expression (a function call, control flow, a latch...) | 5 | 941 | 1288 |
| no variable bits at all (a gate or a constant, not a copy) | 125 | 6833 | 2837 |
| target wide (> 64 bits) or not a plain bit vector | 0 | 68 | 2 |
| observable (port / public / init / forceable), four-state vs two-state mismatch of the stored value | 0 | 0 | 0 |

(A four-state source feeding a two-state `b`, or the reverse, is not a counted reason: that piece is a hole and never forwards.) Run-time effect:
Servant 64 of the 70 forwarded copy units (37 old + 33 new) are dead (6 live), EL2 1457 of 1506; the survivors are copies that are
read whole through a concatenation or zero extension (`wb_dbus_adr = {a[31:2], 2'b0}`, EL2's `.din` concatenations: 6 and 49) and the reads
through a dynamic offset.

## 3. Per-change table against Verilator (cycles min (median) of 11, CPU 13; instructions exact; stdout md5 equal in every row)

| design / test | Verilator instr / cycles min (med) | base instr | new instr | change | base cycles min (med) | new cycles min (med) | cycles change min (med) | base / Ver (instr, cycles min) | new / Ver (instr, cycles min) |
|---|---|---:|---:|---:|---|---|---|---|---|
| serv hello | 0.2617 G / 0.0783 G (0.0794) | 0.3807 G | 0.3434 G | -9.8 % | 0.1181 (0.1185) | 0.1050 (0.1057) | -11.1 % (-10.8 %) | 1.45, 1.51 | 1.31, 1.34 |
| serv dhry +iterations=20 | 42.721 G / 12.436 G (12.661) | 60.939 G | 55.754 G | -8.5 % | 18.668 (18.721) | 16.896 (16.941) | -9.5 % (-9.5 %) | 1.43, 1.50 | 1.31, 1.36 |
| serv cmark +iterations=1 +max_cycles=12M | 57.616 G / 16.668 G (17.006) | 77.051 G | 72.805 G | -5.5 % | 23.390 (23.504) | 22.007 (22.235) | -5.9 % (-5.4 %) | 1.34, 1.40 | 1.26, 1.32 |
| qerv hello | 0.0825 G / 0.0255 G (0.0259) | 0.1397 G | 0.1260 G | -9.8 % | 0.0460 (0.0462) | 0.0410 (0.0413) | -10.9 % (-10.6 %) | 1.69, 1.80 | 1.53, 1.61 |
| qerv dhry +iterations=20 | 13.140 G / 3.918 G (3.979) | 22.577 G | 20.645 G | -8.6 % | 7.295 (7.318) | 6.600 (6.651) | -9.5 % (-9.1 %) | 1.72, 1.86 | 1.57, 1.68 |
| qerv cmark +iterations=1 +max_cycles=12M | 57.722 G / 16.995 G (17.168) | 96.764 G | 89.991 G | -7.0 % | 31.108 (31.298) | 28.333 (28.431) | -8.9 % (-9.2 %) | 1.68, 1.83 | 1.56, 1.67 |
| EL2 dhry +iterations=300 (`EL2_tb_top.sv`) | 9.928 G / 3.621 G (3.687) | 8.984 G | 9.011 G | +0.3 % | 3.484 (3.505) | 3.304 (3.373) | -5.2 % (-3.8 %) | 0.90, 0.96 | 0.91, 0.91 |
| E902 cmark +iterations=2 | 30.209 G / 10.732 G (10.863) | 28.504 G | 28.504 G (source byte-identical) | 0 | 10.632 (10.675) | same program | 0 | 0.94, 0.99 | 0.94, 0.99 |

stdout md5: serv hello `a89eba97`, dhry `88e63e64`, qerv dhry `aeaf9006` equal to Verilator's; the `max_cycles`-truncated cmark prints the two start-up lines
of the two `initial` blocks in the other order than Verilator in both builds (`008185a7` vs `60929f6c`), as in v9-serv; EL2 `fcc54e85` and E902
`2a2c198b` equal to Verilator's. EL2 executes 0.3 % more instructions and 5 % fewer cycles (fewer branch mispredicts: 7.7 M -> 5.7 M).

The four-state price in numbers: nothing was added to the X branch; Servant's persistent X (`rf_ram.rdata`, `mstatus_mie`...) is read through the same
bit spans of the same planes, only from the source variable.

## 4. Negative experiments (E902, 95 clocked groups of gated clocks) and what landed

1. Forwarding everywhere: E902 +2.2 % instructions (28.504 -> 29.121 G), cycles +0.7 % (min) / +1.2 % (median). Diffuse (quarters of the 394 forwards +0.06,
   +0.25, +0.29, +0.22 G), activity counters identical (`CARC_RT_STATS`: same activations, notifications, static evaluations); the whole increase is in the
   clusters, none in the kernel work counted.
2. A fan-out cap (`CARC_SELFWD_FANOUT`: a bus whose bits feed one flop each wakes all of them): K=8 +1.5 %, K=32 +2.5 %: not the cause (E902's 136 CLIC selects
   of `busif_kid_wdata` are a net gain), left as an off-by-default knob.
3. Forward only into comb readers (no clocked reader): E902 instructions equal to the base (+0.07 %), but cycles +1.7..1.9 % (two runs of 11; branch misses
   17.4 M -> 18.8 M). Serv dhry then keeps -3.4 G of its -5.2 G (the clocked readers give the other 1.8 G; Servant's groups run every cycle), EL2 keeps -4.0 % cycles.

Reading: a reader of a forwarded select is woken on any change of the whole source, not of its own bits (the copy unit used to compare the bits and mark the
reader only when they changed). Where the clocked groups run every cycle that costs nothing and the dropped units are a pure win; in a design of many
gated clock domains whose units skip, the lost precision and the reshuffled dirty words cost more than the dropped units save. The landed rule is a
design-size guard: **selection forwarding is on when the schedule has at most 64 clocked groups** (`CARC_SELFWD_MAX_GROUPS`; Servant 2, EL2 44, E902 95).
It is a measured heuristic, not a proof: the cause of the E902 cycles at equal instructions was not isolated.

## 5. Not done

* Whole reads of a forwarded wire that span segments or touch a constant hole (zero extension read whole, `{a[31:2], 2'b0}`, a concatenation feeding a
  flop's `din`): they still read the stored wire, so its unit stays (6 of 70 in Servant, 49 of 1506 in EL2). Needs the composed expression in
  `read_place` for the two-state, fast and `Q` bodies.
* Dynamic offsets (`b[i]` of a forwarded `b`), sign extension (`SExt`), wires with several per-bit/per-field drivers (15 Servant units, 4744 in EL2):
  a segment per driver would do it for the last.
* Bit-granular dirty marks for the forwarded reads (the slice-mark machinery is keyed by the analysis' read sets, which still say `b`): that would
  restore the wake precision and probably let E902 benefit too.
