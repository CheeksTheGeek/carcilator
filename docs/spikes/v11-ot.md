# v11-ot (T9): OpenTitan is NOT slow; the plan's "0.17-0.30x Verilator" is ours/Verilator, so we are 3.3-5.7x FASTER. Nothing to fix; no code changed

Lane v11-ot (2026-11-19), worktree base d958b40f. No builds were run: the data needed already exists (sweep14, below), and the premise of the lane is inverted.

## 1. The premise is a sign error

`docs/design/beat-verilator.md` O5 / T9 reads "OpenTitan 0.17-0.30x" as a deficit. Every ratio in the sweep tables is **ours / Verilator** (rtlmeter-2026-11-14.md: "Every ratio is ours/Verilator"; v9-bench: "cyc ts/Ver 0.15").
Lower is better, so 0.17-0.30 means OpenTitan is already the biggest win of all twelve designs (default `--binary` flow = self-PGO, LRM four-state, stdout identical to Verilator on all five tests).

Source: `/mnt/ssd/carc-lanes/v10-sweep14/rows.jsonl` (sweep_m4.py, `perf stat`, one run each on a pinned CPU, host load 15-17, so cycles are +-10 %), binary carcilator.v0475, build 1124 s wall (instrumented 512 s + profile 495 s). Verilator two-state `Vsim` from the same sweep.

| test | sim cycles | ours cycles G | Ver cycles G | cyc ours/Ver | instr ours/Ver | IPC ours / Ver | ours CPU s | Ver CPU s | branch-miss M ours / Ver |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| hello | 102 709 | 7.49 | 43.0 | **0.174** | 0.284 | 2.97 / 1.82 | 2.1 | 11.2 | 11.5 / 361.7 |
| aes | 665 044 | 60.0 | 285.1 | **0.210** | 0.267 | 2.29 / 1.81 | 16.3 | 75.8 | 184.6 / 2550.4 |
| sha | 679 627 | 60.6 | 288.4 | **0.210** | 0.270 | 2.34 / 1.83 | 16.8 | 78.6 | 159.4 / 2583.4 |
| rsa | 700 037 | 90.7 | 298.8 | **0.303** | 0.319 | 1.91 / 1.81 | 25.1 | 79.5 | 391.3 / 2717.4 |
| cmark | 865 439 | 73.6 | 364.8 | **0.202** | 0.248 | 2.25 / 1.83 | 19.7 | 98.0 | 220.7 / 3226.2 |

(sim cycles = Verilator's `ver_cycles` from `/mnt/bulk/carc-bench/v9-otrun/results.jsonl`.)

## 2. Numbers asked for in step 1

Instructions and cycles per simulated cycle (`instructions:u` / sim cycles), ours vs Verilator:

| test | instr/simcycle ours | Verilator | cycles/simcycle ours | Verilator |
|---|---:|---:|---:|---:|
| hello | 216 671 | 761 707 | 72 910 | 418 709 |
| aes | 206 674 | 774 085 | 90 207 | 428 647 |
| sha | 209 078 | 774 627 | 89 186 | 424 421 |
| rsa | 247 207 | 774 230 | 129 506 | 426 828 |
| cmark | 191 542 | 772 169 | 84 986 | 421 537 |

Verilator spends ~770 k instructions per OpenTitan clock; we spend 190-250 k. We also have 5-14x fewer branch misses and a higher IPC (2.0-3.0 vs 1.8).
Why (the design is huge but very low activity: most of the 188 865 static units do not change in a given cycle, and our event-driven walk skips them; Verilator evaluates every combinational partition each eval, which is exactly what T7 proposes to copy).

Profile of the slowest-ratio test (rsa, `perf record -F 999 -e instructions:u`, 9 490 samples, `cls/OpenTitan_default.json`; classes of `cls2.py`):

| class | % of instructions |
|---|---:|
| `dc` cluster bodies (dispatch) | 53.2 |
| other (unclassified `n_cNN::m..` units) | 14.8 |
| `static_eval` (trigger sampling, evaluation driver) | 9.1 |
| `crun`/`ccm` clocked wrappers | 7.5 |
| `dw` dirty walk (+inlined) | 5.3 |
| `_f` fast clusters | 3.4 |
| libc/sys | 2.3 |
| event kernel / runtime | 1.5 |
| `dc_x` (four-state dispatch) | 1.2 |
| std/alloc | 0.8 |
| BitVec/mem helpers | 0.5 |
| `_s` slow units | 0.4 |
| X tests (`xl`/`xflip`) | 0.2 |

So: four-state plane work 1.8 % (`dc_x` + `_s` + X tests), dynamic scheduler/event queue ~1.5 %, DPI/system tasks/trace/memory models inside "other"+libc (<= 15 % together, mostly unclassified generated code), duplicated per-instance code (T1) is not visible as a cost here (ours has fewer cycles than Verilator everywhere, IPC 2-3). The scheduler is the static one: 188 865 static units, 10 of 228 280 dynamic, 0 forced dynamic (v9-otrun).
Not measured (not needed): `perf stat -M PipelineL2`, `CARC_PROF_CL`, the scheduler counters; they answer "why slow", and it is not slow.

## 3. Where the old numbers came from (so nobody chases them again)

* v9-bench (11-12) printed OpenTitan hello as unmeasurable at the LRM default (383 units with no four-state body, 8.2 T instructions). Fixed by v9-otdyn / v9-otfast.
* v9-otrun (11-13, no PGO): all five pass, but 0.70-3.08x time against Verilator (hello 445 G instructions: the boot phase was four-state dynamic work).
* sweep14 (11-19, default flow with self-PGO, carcilator.v0475): the table above. The boot-phase cost is gone (hello 22.3 G instructions, was 445 G).

## 4. Verdict and what remains (T-numbers of the plan)

* T9: closed as "no gap". No fix is justified: any change would be speculative for a design that is already 3.3-5.7x faster than Verilator.
* Step 3 (tiered auto flow on OpenTitan) was not run: tiers (T-flow `CARC_TIERS=auto`) cost 1.0-2.4x build CPU (v10-m4) and OpenTitan's default build already takes 1124 s wall; the expected gain is nil where X is not the cost (X work is 1.8 % of the profile, so tier S can remove at most that).
* The real OpenTitan issue is build time (O6): 1124 s wall, 5 GB; T1/T10 apply. Runtime remaining: 15 % unclassified generated code and 9 % `static_eval` (T7 would shrink both).
* Fix the plan: beat-verilator.md O5 row and T9 text should say OpenTitan is 0.17-0.30x (ours/Verilator, a win); the real O5 candidates are the designs above 1.0x in `docs/bench/rtlmeter-2026-11-14.md` (EH1/Servant/EH2-default/OpenPiton 1x1, E203 assertions).
