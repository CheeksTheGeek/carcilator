# v9-xsched2: the clock-network wire folding that v9-xsched turned off, and the z-free identity copies

Base 38a69675 (= v9-xsched). VeeR-EH1 asic dhry `+iterations=1500` on the TRST-fixed testbench, VeeR-EH2 asic dhry `+iterations=300` (same TRST fix: `tb_top.sv` drives `trstn` with a 1-time-unit pulse, the stock
testbench holds it low and our model never leaves reset), E902 cmark `+iterations=2`, EL2 dhry `+iterations=1000`. `instructions:u` is exact; cycles and branch misses are min of 5 interleaved runs on CPU 1 with other lanes
running (noisy), Verilator two-state re-measured in the same set. stdout md5 is identical to the base's in every build.

## 1. Results

| change | EH1 default | EH1 `--x-initial 0` | EH2 default | E902 / EL2 |
|---|---:|---:|---:|---|
| base (v9-xsched) | 58.851 G instr, 23.693 G cycles, 86.1 M branch misses | 51.491 G, 17.493 G, 28.8 M | 32.709 G, 24.989 G, 185.2 M | 33.825 G / 30.130 G |
| **wire folding kept, the shared clock network's variables exempted** (default for X initial values) | **56.822 G (-3.4 %), 21.499 G (-9.3 %), 69.6 M (-19 %)** | pass stays off: unchanged | **29.450 G (-10.0 %), 19.809 G (-20.7 %), 122.1 M (-34 %)** | not engaged (EH2/EH1 only): 33.825 G / 30.113 G |
| same, `--x-initial 0` (rejected) | | 53.697 G (+4.3 %), 17.618 G (+0.7 %) | | |
| z-free identity copies (`CARC_ZFREE=1`, opt-in) | no copy of the shape | 51.817 G (+0.6 %), 17.529 G (+0.2 %) | | unchanged |
| seqconst K constants with X initial values (not landed) | 58.127 G (+2.3 % against the exemption), 22.577 G (+2.2 %) | | | |
| Verilator | 39.069 G, 11.823 G, 5.5 M | | 44.889 G, 18.557 G, 62.5 M | 30.209 G / 29.796 G |

EH1 default is now 1.45x Verilator in instructions (1.51x) and 1.82x in cycles (2.00x). **EH2 default is 0.66x Verilator in instructions and 1.07x in cycles** (it was 0.73x and 1.35x).

## 2. The exemption (landed, default for X initial values)

v9-xsched turned the wire-folding pass (`gate.rs`, `Mode::Big`) off for a design whose four-state clock network the planner shares, because the pass folds the gate outputs into their bank copies and the plan after it samples
879 triggers again. That cost the pass's own gain: 31 % of the schedule (8 857 static units against 12 828 on EH1) and, at the default, its branch misses: the unfolded schedule has more dispatch words (`dw*` is 38.7 % of
the default's branch misses on the base, 31.5 % now) and the default's branch misses went from 63 M to 91 M with that change (answer to the brief's question: it is the larger schedule, not a layout artefact; there is no
hot site).

Now the planner hands the variables of every aliased chain (the copies, the gate output) to the pass (`gate::note_xclock_aliased`), and `gate::apply` marks them observed, so they keep their storage and their copy units
while every other single-driver wire is folded as before. EH1: 484 triggers stay aliased, 5 034 wires are substituted, 8 959 units are static. EH2: 1 158 aliased triggers, 1 234 chain variables kept, 28 146 units static.
`CARC_GATE_XCLOCK=off`: the v9-xsched rule (pass off); `=1`: the network folded too (as before v9-xsched); `CARC_GATE` set decides the mode by itself and the exemption stays.

With `--x-initial 0` the pass stays off by default (`CARC_GATE_XCLOCK` unset): the sequential constant pass has already removed the constant wires there, and the pass costs +4.3 % instructions for flat cycles (EH1).
BlackParrot 1x1 shares no four-state clock network (0 aliased triggers): its plan is unchanged; XuanTie-C906 has a 477 KB state, mode Off.

Reducer: `tests/xspec.rs::wire_folding_keeps_the_shared_four_state_clock_network` (design `xclknet`: two gate outputs replicated onto a bus, triggers on the bits, a clock through 0, 1, X, Z): native equals the interpreter with
`CARC_XB_CHECK=1` with the exemption and with `CARC_GATE_XCLOCK=1`; the exemption has fewer `let xg =` samples than the network folded (red with the switch). Keeping variables is always sound: there is no unsafe variant.

## 3. Z-freedom (`carc_schedule::zfree`, opt-in `CARC_ZFREE=1`)

`en | scan_mode` with a constant-0 operand is a copy only for an `en` that is never z (`z | 0` is X). `zfree::z_free` proves cells Z-free as a greatest fixed point over the units (a variable or a `wire` net of the top
instance with no external driver; a net needs a unit that stores all of it; every store is a z-free value: numbers, reads of z-free cells, results of operations that never give z, shifts and selections of z-free operands; any
unit body it does not understand, a DPI export, a top port, `public`/`forceable` makes the cell not Z-free). `fwd::copy_forwards` accepts `b = a | 0`, `a ^ 0`, `a & 1..1` (constant of the full width, no unknown bit) for a Z-free `a`.
In EH1 `--x-initial 0` it forwards 394 more clock-gate `enable` copies (476 against 74): the generated code is 0.5 % smaller, dc code 4 % smaller, but instructions +0.6 % (layout noise is +-1 G between bisect
variants of the same change) and cycles flat: those copies are comb units in clusters that skip while their input is unchanged, so removing them saves nothing the run-time sees. At the default the pattern does not occur
(the `scan_mode` wire stays a variable: its initial value is X, not constant 0). Opt-in, therefore.
Reducers: `identity_copies_of_z_free_sources_are_forwarded` (design `xzfree`: z-free and z-holding sources of the three identities; native == interpreter with `CARC_XB_CHECK=1` with and without the rule; fewer unit
calls with it) and `declaring_a_z_source_free_fails_the_z_free_reducer` (`CARC_ZFREE_UNSAFE=1` declares every cell z-free: the readers see z where the copy gave x).

## 4. Negative experiments

* Z-free forwarding in x0 (section 3): neutral to +0.6 % instructions, cycles flat.
* Sequential constant pass with X initial values: variables whose initial value is X were never candidates (`x/z 10655` in the census at the default). Allowing them as K candidates (the settled constant of a comb
  driver; `edge_fires` made X-aware: X/Z to 1 is a positive edge) found 614 constants and removed 614 processes (`TE`, `scan_mode`) but EH1 default got +2.3 % instructions and +2.2 % cycles against the exemption alone
  (with the z-free forwarding of the 479 resulting identity copies; the interplay was not separated). Reverted.
* Wire folding with the exemption at `--x-initial 0`: +4.3 % instructions (section 2).

## 5. Not done

* Lead 3 (chunk-level X test over packed X-present bits for the trigger samples) and lead 4 (`crun` arm output tests in one guard): the measured conversion of instructions to cycles on this design is weak (v9-xsched:
  X-bitmap samples -35 % L1d misses, cycles flat; here 22 % fewer instructions and 9 % fewer cycles at the default), and the remaining default cost is branch misses (69.6 M against 5.5 M; `crun` 35 %, `dw` 32 %) and
  L1d misses, which a per-sample instruction count does not touch.

## 6. Verification

stdout of EH1 (default, x0), EH2, E902 and EL2 equal to the base's (md5). Builds: 1 carcilator binary (+8 incremental); generated crates (free): EH1 20, EH2 2, E902 2, EL2 2.
