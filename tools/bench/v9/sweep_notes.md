
## Method and bounds

* Driver `tools/bench/v9/sweep.py` (aggregator `sweep_agg.py`): per config one `rtlmeter_carc.py` run (`NATIVE_ONLY=1 RTLMETER_COMPAT=0`, so the LRM defaults; the harness's own per-design switches stay: `--legacy-change-init` OpenPiton, `--legacy-random-stream` + `--no-lrm-strict` Caliptra, `--comb-nba-blocking` BlackParrot; VeeR EL2/EH1/EH2 use the TRST-pulse testbench copies in `tools/bench/v9/`). Status, `ours_cpu_s` and `ver_cpu_s` are the harness's (user+sys of one run). Then `perf stat -e instructions:u,cycles:u,branch-misses:u,task-clock` of Verilator's `Vsim` and ours on the same run command, each once, pinned to one CPU (0). "stdout" in the table = ours vs Verilator stdout of those two perf runs (lines starting `- ` dropped).
* Host load: other lanes were running on the same machine (loadavg 3-25 at the start of each config, per row in the tsv). Instruction counts are load independent; cycle counts and CPU seconds are single noisy runs.
* Bounds (so a config cannot run for days): per-test run limit = max(120 s, M x Verilator elapsed) with M = 10 up to BlackParrot:4x4 and M = 5 from XiangShan:mini-chisel3 on; build limit 5400 s up to HammerBlade:16x8, 2700 s after. A test over the limit is `timeout`; its Verilator counts are still measured. `ours_*` are empty for `timeout`, `skipped` (no model) and `output-mismatch` rows without a perf run.
* One model at a time, memory scope 40 GB, CPUs 0-3,16-19. Built models were deleted after each config.

## Not run (and why)

* OpenTitan: owned by lane v9-otrun; only the shortest test (`hello`) ran here before the config was stopped (it timed out at the bound; the other four tests were not run).
* XiangShan mini-chisel3/6: the 2000-2150 s `linux` test was not run (hello/cmark/dhry/microbench only for chisel6; hello/cmark for chisel3).
* XiangShan default-chisel3: not attempted (default-chisel6, same size class, did not build within 2700 s). OpenPiton 16x16: not attempted (8x8 did not build in 2700 s; Vsim 232 MB). OpenPiton 32x32 has no Verilator baseline in `work/`.

## Findings on failures (one look each; none debugged)

* **XiangShan mini-chisel3/6 (all tests timeout, even `hello`)**: at the LRM default the core never leaves the X-reset loop; known (v8-xthru: needs `--x-initial 0`). Fixed on the harness side by v9-xsr (`design_defines()` in `rtlmeter_carc.py`: the design's own `RANDOMIZE_*_INIT` macros with `RANDOM=32'h0`): chisel6 hello/cmark/dhry/microbench and chisel3 hello/cmark then pass at the LRM default (docs/spikes/v9-xsr.md).
* **XuanTie-C910 (3/3 output-mismatch, run stage)**: one rebuild + rerun of `memcpy` shows the testbench watchdog firing (`Error: There is no instructions retired in the last 50000 cycles!`, `TEST FAILED` at 1 ms; Verilator prints `TEST PASSED` at 2 ms): the core stalls at the LRM default. Suspected cause: X on the retire/fetch path (undriven or never-reset state that Verilator's two-state init hides); not investigated.
* **Servant serv/qerv `phil`, VeeR-EH1 default/asic `cmark_iccm`** (timeout at 10x Verilator): same pattern as v9-bench section 3 item 7 (pathological at the LRM default, cause not investigated). Other tests of those configs pass.
* **OpenTitan `hello`**: timeout; v9-bench section 3 item 5 (383 units with no four-state body).
* **Caliptra (build, generator)**: `carc-native: static unit u0_88669 ... cannot be emitted: unsupported by the native generator: variable tb_services_i.mldsa_test_vector is not a native field (four-state, 98464 bits, not in the two-plane set)`, then `cargo build of the generated crates failed`.
* **NVDLA (build, crash rc=134 after 34 s)**: `fatal runtime error: stack overflow, aborting` in the carcilator process (generation/front end, before any rustc); the old note (v9-bench: build killed after the generator) is a different failure.
* **HammerBlade 16x8 (build timeout 5400 s)**, **OpenPiton 8x8** and **XiangShan default-chisel6** (build timeout 2700 s): the first log line shown in the table is the first `cannot be emitted` note in the generator log, not a proven cause; the builds were simply not finished.
* **Vortex huge (build rc=137 after 31 min)**: SIGKILL, presumably the 40 GB memory scope (OOM policy `continue`).
* Vortex mini/sane and HammerBlade 2x1 pass the post-hook but stdout differs from Verilator by construction (reset-time X assertion messages; v9-bench section 3 item 3). Vortex sane `hello` retires 0.30x of Verilator's instructions, so it is not a like-for-like run.
* Concurrent-assertion lowering no longer shows in E203 nodelay (1.4-1.8x here against 15.7x in v9-bench); OpenPiton 1x1/2x2 and Vortex sane, which did not build in v9-bench, now build and run.
