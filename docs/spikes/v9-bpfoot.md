# v9-bpfoot: BlackParrot / Vortex are fetch-bound; three static footprint cuts, all negative (nothing lands)

Base adc920b5. Fixtures: BlackParrot 1x1 cmark `+init_mem=prog.mem +iterations=2` (gen via `tools/bench/v9hot/gen.py BP`, ~135 s) and Vortex mini saxpy `+iterations=1`
(`gen.py VX`, ~85 s), LRM default, `perf stat -e cycles:u,instructions:u,branch-misses:u,l2_cache_req_stat.ic_fill_miss:u`, one run each on CPU 6/7 (the
differences below are 4-10 %, far over the run-to-run noise of these counts; no min/median set was taken because nothing is proposed for landing).

## 1. Baselines reproduce the integrator's numbers

| build | cycles G | instr G | branch misses M | ic_fill_miss G |
|---|---:|---:|---:|---:|
| BP1x1 cmark 2 it, base | 42.35 | 84.12 | 205 | 1.044 |
| Vortex saxpy 1 it, base | 58.76 | 104.93 | 436 | 2.185 |

## 2. Where the beyond-L2 instruction fills are (sampled `l2_cache_req_stat.ic_fill_miss:u`, by symbol class, % of samples)

| class | BP1x1 | Vortex |
|---|---:|---:|
| `dw<w>` (dirty walks with clusters inlined) | 35.7 | 21.7 |
| `crun` | 14.7 | 6.3 |
| `dc<N>_x` (guarded slow sequences) | 13.6 | 17.7 |
| `shs` (shared four-state bodies) | 6.5 | 7.0 |
| `u_s` (unshared four-state bodies) | 6.2 | 22.7 |
| `xflip` (402 bytes; the fill is the line after its return) | 4.1 | 3.8 |
| `dc` (not inlined) | 5.9 | 2.4 |
| `cra`/`ccm` | 5.4 | 10.5 |
| `u_f`, other | 7.8 | 7.6 |

The slow path (`dc_x` + `shs` + `u_s` + `xflip`) is 30 % of the BP fills and 51 % of the Vortex fills; the fast `dw`/`crun` code is the other half on BP.
The "duplicate fast body in `dc_x`" of the brief is partly gone already: plane-closed units (`xq.rs`) run their inline four-state copy in `dc_x`, not `_f`.
The crun arms of BP are the same shape as two-state's (0.77 MB against 0.58 MB), so the crun share is not four-state excess.

## 3. Experiments (generation-time switches that already exist; no generator change is committed)

| variant | BP cycles G | BP instr G | BP ic_fill G | Vortex cycles G | Vortex instr G | Vortex ic_fill G | verdict |
|---|---:|---:|---:|---:|---:|---:|---|
| base | 42.35 | 84.12 | 1.044 | 58.76 | 104.93 | 2.185 | |
| `CARC_SSHARE_F_MIN=300` (share every `_f` body of 300+ bytes, so `dc_x` calls one copy) | 45.03 (+6.3 %) | 88.49 | 1.304 (+25 %) | | | | negative |
| `CARC_NO_XINLINE=1` (`_f` and the unit wrappers not `inline(always)`: the compiler may outline big fast bodies; text +8.5 %) | 43.94 (+3.8 %) | 83.87 | 1.088 | | | | negative |
| `CARC_SHS_UNSHARE_K=0` (share every four-state class, 0 left unshared; Vortex `u_s` is its top fill class) | | | | 63.10 (+7.4 %) | 120.60 | 2.381 (+9 %) | negative |
| (`CARC_SSHARE_S_MIN=100` turns the whole pass off: it moves the decision quantity below the threshold; not a usable knob) | | | | 73.73 | 83.89 | 4.259 | |

Reading: sharing or outlining more code lowers the text but not the fills; the calls, table loads and the moved code cost fills of their own, and the extra
instructions (+5 % to +15 %) cost more than anything gained. The fills follow the whole hot sweep (782 KB executed per window in BP, v9-bphot), not one class.

## 4. Why nothing landed, and what is left

* The static cuts that remain (one epilogue for the fast and slow arms of a clocked arm; a smaller `xflip`/slow-branch call frame) are each a few percent of the executed bytes: far from
  the 2x that two-state's 450 KB footprint is (two-state: 0.02 G fills; the cliff of v9-xfoot section 1.1 is between 450 and 870 KB).
* Both fixtures are slow-path heavy because the X is real state (v9-bpx section 2): the slow sequences run in 30-50 % of the work, so "cold" placement cannot help; only a
  smaller slow-path code shape (a loop over plane limbs instead of inlined plane arithmetic, v9-xfoot section 5 item 3) can, and that costs instructions in the 30-50 % of runs
  that execute it.
* Stopped after three negative experiments (brief rule). The measurement script is trivial (`perf stat` / `perf record -e l2_cache_req_stat.ic_fill_miss:u -c N` + `perf report --sort sym`).
