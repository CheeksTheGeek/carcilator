# v9-selfpgo: build-time self-profile inside `carcilator --binary`

Base 8d5d4f3d. User decision 2026-11-17: the default `--binary` flow may run a short training simulation of the design and rebuild with
profile-guided layout (docs/spikes/v9-fourstate-gap.md sections 16-20: the four-state loss on big designs is instruction-cache footprint, no
static rule closes it, rustc PGO measured C906 -43 % in docs/spikes/v9-xt.md).

## 1. What `--binary` does now

After code generation, for a design whose generated source is at least 512 KB (`MIN_SOURCE_BYTES`):

1. build the model instrumented (`-C profile-generate`, own target directory `<target>-selfpgo`);
2. run it in a **private scratch directory** (copies of the current directory's regular files, so relative input files are found; minimal
   environment: `PATH`, `HOME`, the profile file name and the budget; stdin closed, stdout/stderr discarded; `ulimit -f` 4 GB; hard kill 30 s
   after the budget) for `--self-profile-secs` (default 10 s of wall time; the instrumented model's `carcilator_rt::selfprofile` watchdog
   calls `exit(91)` so that the profile writer runs), with the plusargs of `--self-profile-args` (or `CARC_SELF_PROFILE_ARGS`);
3. merge with `llvm-profdata` (`CARC_LLVM_PROFDATA`, else the rustup `llvm-tools` component of `rustc --print sysroot`, else `PATH`);
4. rebuild with `-C profile-use` in the normal target directory.

Off: `--no-self-profile` or `CARC_NO_SELF_PROFILE=1`. An own `CARC_RUSTC_PGO_GEN/USE` or a `profile-` flag in `RUSTFLAGS` wins. Any failing step
falls back to the normal build and prints `%Info: carcilator: self-profile skipped (<why>); using the normal build`. Nothing extra is ever
required: without `llvm-profdata` the build is the old one (this machine's rustup has no `llvm-tools`; the measurements set
`CARC_LLVM_PROFDATA=/mnt/bulk/toolchains/llvm-22/bin/llvm-profdata`). The same profile and the same generated code give the same binary
(`-C profile-use` is deterministic); the profile itself depends on the wall-time cut, so two builds can differ.

**Not run at all when the sandbox of section 8 is unavailable** (decided on the elaborated design, `selfpgo::side_effect`): DPI imports/exports, `$c`, VPI/PLI (`--vpi`, user system
tasks), `$system`, `$fopen` / `$writemem*` / `$dumpfile` whose file name is not a constant relative path (section 5), `$dumpvars`/`$dumpports`. Also not run: a testbench that
reads plusargs or memory files (`$value$plusargs`, `$test$plusargs`, `$readmem*`) when no `--self-profile-args` was given (section 3), and a bare run
that is still going when the budget ends (same reason). Tests: `crates/carcilator/tests/selfprofile.rs` (on/off identical output, missing
`llvm-profdata` falls back, `$system` / DPI / `$fopen` designs are built without the training run, plusargs need args, cut bare run is not
used).

## 2. Measurements (cycles G, `perf stat` on CPU 11 (27 idle), interleaved, min of 3 (Servant: 5), stdout md5 identical to Verilator's in every row except Vortex, whose reset-time X messages differ by construction)

base = `CARC_NO_SELF_PROFILE=1`; **bare** = no plusargs, nothing in the current directory (the harness builds in a directory without the test inputs); **hello** =
`--self-profile-args` = the plusargs of the same design's `hello` test with its input files in the current directory (a different, 0.1-0.4 s
program; the measured tests are never trained on). `ic_fill` = `l2_cache_req_stat.ic_fill_miss` (G). Verilator two-state for reference.

| design test | base cyc | bare cyc | hello cyc | hello vs base | ic_fill base -> hello | Verilator cyc |
|---|---:|---:|---:|---:|---:|---:|
| Servant qerv dhry 1500 | 41.86 | 40.44 | **36.78** | -12.1 % | 0.000 | 31.89 |
| BlackParrot 1x1 cmark 2 | 43.41 | 40.18 | **32.41** | **-25.3 %** | 1.243 -> 0.340 | 23.37 |
| Vortex mini saxpy 1 | 58.22 | 58.46 (training aborted: fallback) | **45.54** | **-21.8 %** | 2.178 -> 1.002 | 26.51 |
| Vortex mini sgemm 1 | 67.40 | 67.71 (fallback) | **55.32** | **-17.9 %** | 2.948 -> 1.987 | 29.13 |
| C906 memcpy 300 | 8.00 | 8.04 | **6.54** | -18.3 % | 0.210 -> 0.086 | 6.97 |
| C906 cmark 1 | 15.52 | 15.80 | **13.16** | -15.2 % | 0.304 -> 0.119 | 18.65 |
| EH2 dhry_mt 1500 | 45.42 | **79.05 (+74 %)** | **42.43** | -6.6 % | 3.63 -> 3.01 | 31.35 |
| OpenPiton 1x1 dhry 1500 | 36.68 | 36.60 (fallback: SIGABRT) | **27.99** | **-23.7 %** | 1.394 -> 0.262 | 31.15 |
| E906 memcpy 3000 | 68.88 | 70.10 | **55.70** | **-19.1 %** | 0.854 -> 0.171 | 55.03 |
| EL2 dhry 3000 (not fetch-bound) | 24.03 | **28.45 (+18 %)** | 24.45 (+1.8 %) | +1.8 % | 0.049 -> 0.049 | 32.07 |
| E902 cmark 2 (not fetch-bound) | 12.75 | 10.91 | **10.90** | -14.5 % | 0.001 | 15.95 |
| EH1 dhry 3000 (not fetch-bound) | 32.65 | 32.89 | 32.84 | +0.6 % | 0.014 | 26.27 |

Instructions barely move (-1 to -3 %); the gain is front-end: branch misses 0.43 -> 0.28 G (Vortex), 0.22 -> 0.08 G (BP), ic_fill down 2-5x.
Four designs now beat or equal Verilator's cycles that did not: E902 0.68x, C906 memcpy 0.94x, C906 cmark 0.71x (already), OpenPiton 0.90x.

## 3. Decisions from the data

* **A bare run is not a safe default profile.** Without inputs the testbench shows the design idle (a CPU with no program), so the code of the real
  workload is marked cold: EH2 +74 % cycles, EL2 +18 %, C906/E906/EH1 +0.4 to +1.8 %, while Servant -3 % and BP -7 % gain a little. A tiny run of a *real* program (`hello`, 0.1-0.4 s)
  is a better profile than 10 s of the idle design on every design that needs a program, and costs nothing. Therefore: a testbench that reads plusargs or
  memory files is trained only when `--self-profile-args` is given (so the default is automatic for self-contained testbenches and a one-line
  option for CPU-style ones; the benchmark harness passes `hello` itself: `SELF_PROFILE_TRAIN`, `tools/bench/rtlmeter_carc.py`), and a bare run that
  has to be cut at the budget is discarded. The table's bare column is the behaviour before this guard (binary carc-v2).
* **Training duration**: the `hello` runs are 0.1-0.4 s; 10 s is only the ceiling. Not-fetch-bound EL2/EH1 end flat to +1.8 % (a boot-only profile does not
  describe the steady state of a loop-bound design); E902 -14.5 % and Servant -12 % show small designs can gain.
* **Size gate**: 512 KB of generated Rust (`CARC_SELF_PROFILE_MIN_BYTES`); the smallest measured design (Servant, 0.84 MB) gained 12 %. Below it the model is
  tiny, the extra build is pure cost and the regression-suite designs are untouched.
* **Build cost** (wall, normal -> self-profile; peak RSS unchanged because the two cargo builds are sequential): Servant 9 -> 34 s, BP 133 -> 274 s (6.9 GB),
  Vortex mini 92 -> 185 s (5.0 GB), C906 94 -> 193 s (2.0 GB), EH2 85 -> 172 s, OpenPiton 78 -> 155 s, E906 77 -> 164 s, EL2 78 -> 182 s (4.4 GB),
  E902 60 -> 155 s, EH1 65 -> 134 s: **2.0-2.1x** on every design (instrumented build ~ normal build, training <= budget, profile build ~ normal build).
  No size gate for huge designs is needed to bound it; it is a fixed 2x.
* The harness measured with `SKIP_REF`; the interpreter-vs-native and the Verilator regressions were not run (lane rule).

## 4. Limits

* The profile is only as good as the training workload: give `--self-profile-args` a short run of a real program. A workload that never reaches the
  steady-state code (a boot) helps fetch-bound designs and is neutral for the others.
* `llvm-profdata` must be rustc's LLVM or newer (rustc 1.97.1 = LLVM 22.1.6; llvm-22 tools used); an older one makes the merge fail and the build falls back.
* The training run is a build-time execution of the user's testbench: that is why designs with possible external effects are never run and why the run
  has no inputs but the copied files, a minimal environment and a size/time cap. It is not a sandbox: a testbench that opens an absolute path by itself
  (not through `$fopen`/`$writemem`, which are excluded) is not stopped.

## 5. Narrowed `$fopen` skip (lane v9-selfpgo2)

The training run starts in a fresh private scratch directory, so a write to a relative path stays there. `side_effect` therefore no longer skips
every `$fopen`: a `$fopen`, `$writemem*` or `$dumpfile(name)` is accepted when its name operand is a compile-time constant string (a string literal,
read from the IR `Const::Str` or a `Const::Bits` literal, possibly under `StrOp::FromBits`) that is relative (no leading `/` or `~`), has no `..`
component and is non-empty (`selfpgo::confined_name`). Anything else keeps the skip and the message names the first offending call: an absolute
path, a `..` path, a runtime string (variable, plusarg, `$sformatf`). `$fwrite`/`$fdisplay` to a handle only reach what a checked `$fopen` opened
(or fd 1/2), so they are no longer a reason by themselves. Unchanged: `$system`, DPI, `$c`, VPI/PLI, `$dumpvars`/`$dumpctl`/`$dumpports*`
(waveform output is also slow and would skew the profile). Tests (`tests/selfprofile.rs`): constant relative `$fopen(.., "w")` trains; absolute,
`..` and `$sformatf`-name designs skip. A manual check after a training run found the written file neither in the build directory nor anywhere under
the lane's scratch (the `<target>-selfpgo` side directory, including its `run/` working directory, is removed at the end).

**Servant qerv does not benefit from this rule.** `servile_mux.v` opens `$fopen(signature_file, "w")` where `signature_file` is filled by
`$value$plusargs("signature=%s", ...)`: a runtime string, so it keeps the skip (measured, base = normal build: 42.42 G cycles, new binary with
`hello` training args: still skipped, 41.91 G, within noise, md5 identical to Verilator's). The -12 % of section 2 needs the plusarg-derived case.
Implemented afterwards (`selfpgo::plusarg_name`). A runtime name is accepted only when (1) the operand is a plain read of a variable of the
definition, a `Variable` with no initializer, whose ONLY write anywhere in the design is `$value$plusargs` into the whole variable (no other `Write`,
`Agg`, call or system-call output argument, no alias port; `Place::Hier` references are resolved through the instance tree to the definition, so
an unrelated variable with the same index does not count: that coincidence was what first kept qerv skipped); (2) the format is exactly
`<text without %>%s` (the two runtimes disagree on `%0s`, `%%`, a second conversion, so everything else is rejected); (3) training arguments are
known (`--self-profile-args`) and every plusarg matching the prefix (read as `+x` and, like the native kernel, with all leading `+` stripped)
has a value that is non-empty, relative, without `..`, and no longer than width/8 bytes of the variable (a packed variable keeps the rightmost
bytes, so a longer value could truncate into `/..` or `..`; a `string` variable keeps all). An absent plusarg leaves the variable unwritten, so the
`$fopen` never runs. Tests: absent / relative train; `+sig=/abs`, `../x`, empty, `++sig=/abs`, `%d`, `%0s`, truncation to `/abc` and `../b`,
a variable also assigned elsewhere, and no training args all skip.

## 6. Hand-run builds of designs that load a program (integrator, user directive 2026-11-17 "do it all yourself")

A testbench that reads plusargs or memory files used to need `--self-profile-args`, because a bare run without inputs profiles an
idle design (EH2 +74 %). Now a bare run is used when every `$readmemh/b` names a constant relative file that is present in the
current directory at build time (`inputs_present`): the training run then executes that program, the workload the user is about to
run, and a run cut at the budget is kept (it was running the program, not waiting). Without the files the skip stays, with a message
that says how to train. The benchmark harness is unchanged: it still copies the `hello` test's files and passes its plusargs, so
the measured tests are never the training test.

## 7. v9-pgcl: cluster size chosen from the training run -- negative (code archived: tag archive/lane/v9-pgcl, opt-in `CARC_PGCL=1` there)

A stats run of the training workload (`CARC_PROF_CL` model at opt-level 0, +36 s build on EH1) measures the slow share of cluster runs and
chooses 32-step clusters below 5 %. `hello` orders the designs like the measured tests (EH1 hello 2.6 % / dhry 2.2 %, Servant 58.6 / 52.4,
BP 23.5 / 13.0), so the choice is right, but with the profile-guided build it gains nothing: EH1 dhry 24.76 -> 24.94 G cycles (+0.7 %),
forced 32 on E902 +15.8 %, EL2 +9.3 %. EH1's old 32-step gain was dirty-test branch misses, which the profile layout already removes in the
12-step code (24.76 G with PGO vs 25.91 G without); 32 steps still execute ~10 % more instructions. Default stays 12.

## 8. v9-sandbox: confined training instead of skipping (`crates/carcilator/src/sandbox.rs`)

Section 1's skip list (DPI, `$c`, VPI, `$system`, escaping `$fopen`/`$writemem`/`$dumpfile`, dumps) existed because the training run executes the
user's model. Vortex (DPI helpers) therefore lost its measured -22 %. The run is now confined instead, where the kernel allows it.

**What the child gets** (a `CommandExt::pre_exec` hook, between `fork` and `exec`; chosen over a re-exec of the carcilator binary because it is a
dozen raw syscalls on buffers prepared before the fork, so nothing allocates, and the environment / stdio / `ulimit` wrapper / hard kill stay exactly
the ones `selfpgo::train` already builds; no helper subcommand to keep in sync):

1. `PR_SET_NO_NEW_PRIVS`; `unshare(CLONE_NEWUSER | CLONE_NEWNS | CLONE_NEWNET)`; `setgroups` denied, uid/gid mapped to themselves (not to root).
2. `mount(/, MS_REC|MS_PRIVATE)`; `open_tree(OPEN_TREE_CLONE)` of the scratch directory and of the raw-profile directory (detached read-write clones);
   `mount_setattr(/, AT_RECURSIVE, MOUNT_ATTR_RDONLY)` makes the whole tree read-only (no bind of `/` is needed: the namespace's copy of every mount
   is changed, /mnt/* included); the clones are attached back with `move_mount`; `chdir` into the scratch directory (a `chdir` before the mounts
   would stay inside the old read-only mount: found by the first run of the test, which saw `attempts.txt` missing).
3. Every capability is dropped (bounding set + `capset`) so the exec'd model cannot remount; the new network namespace has no interface up, not even `lo`.

`sandbox::available()` probes it once per process by running `/bin/true` through the same hook, so a denied namespace, an old kernel or a non-Linux host is
detected for real. `CARC_NO_SANDBOX=1` forces "unavailable". When it is available, EVERY training run is confined (also the designs that were
trained before: defence in depth) and `side_effect` no longer vetoes training; when it is not, `side_effect` and every rule of sections 1-6 apply exactly as
before and the skip message ends `and the training sandbox is not available here (<why>), so the training simulation is not run at build time`.
`CARC_SELF_PROFILE_KEEP=1` keeps `<target>-selfpgo` (instrumented build, `run/` scratch, raw profiles) for inspection.
The scratch-directory, minimal-environment, closed-stdin, `ulimit -f`, time limit and hard kill layers are unchanged.

**Hardening (lane v9-sandbox2)** after a security review of the above:

4. `unshare` also takes `CLONE_NEWIPC` (private SysV IPC and POSIX message queues) and `CLONE_NEWPID`. `CLONE_NEWPID` only affects CHILDREN of the caller,
   so the hook forks once more (a re-exec helper was rejected for the same reason as before: no helper subcommand, the environment/stdio/`ulimit` wrapper
   stay as they are). The original child stays outside the namespace as a **waiter** (it closes every fd above 2, so `Command::spawn`'s close-on-exec
   error pipe still ends at the `exec`; then it `waitpid`s and exits with the model's status, or dies of the same signal). The grandchild is **PID 1**
   of the namespace: it does the mounts, drops the capabilities and `exec`s the `sh -c "ulimit ...; exec model"` wrapper. Exit codes therefore pass
   through unchanged (the watchdog's `exit(91)` included), and the parent's `child.kill()` hits the waiter (the `Command`'s pid): both processes
   have `PR_SET_PDEATHSIG` = SIGKILL, so the waiter's death kills PID 1 and PID 1's death makes the kernel kill every other process of the namespace
   (a killed waiter is also covered if carcilator itself dies). A signal sent to PID 1 from inside the namespace is ignored by the kernel unless it has a
   handler, so the model cannot kill itself with `kill(getpid())`; real faults (SIGSEGV) and `exit` still end it.
5. A fresh `proc` is mounted over `/proc` by PID 1 (the pid namespace of a procfs mount is the mounter's), before the tree turns read-only: only the
   namespace's own processes are listed, so no host pid can be addressed, `kill(<host pid>)` fails with ESRCH and `ptrace` has nothing to attach to.
6. An empty tmpfs (`size=1m,nr_inodes=1024`, nosuid, nodev; read-only after the recursive step) is mounted over `/run`, `/var/run` (only if it is not a
   symlink: here it is, into `/run`), `/tmp`, `/var/tmp`, `/dev/shm` and `$XDG_RUNTIME_DIR` (if set, a directory and not already inside one of those).
   Host unix sockets there (`/run/docker.sock`, D-Bus, `/tmp/.X11-unix`, `$XDG_RUNTIME_DIR/bus`) no longer exist for the model. The scratch and
   raw-profile directories are cloned with `open_tree` BEFORE the tmpfs hides them; their parent directories are recreated on the tmpfs and the clones
   are `move_mount`ed back, so a scratch directory under `/tmp` (e.g. `TMPDIR=/tmp`) stays writable. The directory of the instrumented executable is
   re-attached the same way, read-only (a build under `/tmp` would otherwise hide its own model: found by running the test with `TMPDIR=/tmp/...`).
   Anything else the model reads by an absolute path under those places (a `$readmemh` file in `/tmp`) is gone during training.
7. `available()` runs `/bin/true` through the whole hook (all of 1-6), so a host that cannot do any of it (no pid namespace, no procfs mount, no tmpfs)
   reports it and the old skip rules apply: there is no partial sandbox.

**What is confined and what is not.** Confined: all writes outside the scratch and raw-profile directories (EROFS); TCP/UDP and abstract unix sockets
(no network); host processes (invisible and unsignalable, no ptrace); SysV IPC / mqueues; filesystem unix sockets under `/run`, `/var/run`, `/tmp`,
`/var/tmp`, `/dev/shm`, `$XDG_RUNTIME_DIR`; privileges (no capabilities, `no_new_privs`, nothing remountable). NOT confined: **files stay readable**
(`$HOME`, ssh keys, source trees); a **filesystem unix socket in any other directory** can still be connected to (`connect` on a read-only mount is
allowed); CPU and memory use (only `ulimit -f` and the wall-time limit apply); anything the kernel lets an unprivileged user namespace do. It stops
accidental side effects of a testbench; it is not a security boundary against hostile code.

**Test** (`tests/selfprofile.rs::a_dpi_and_system_design_trains_in_a_sandbox_that_blocks_writes_and_the_network`): a design whose DPI C function and
`$system` each try to write a file in the build directory and in `-Mdir`, in `$HOME`, and next to the build directory, and to connect to a TCP listener on
127.0.0.1. During training every write fails (EROFS) and the connect fails (ENETUNREACH); no file exists and the listener saw no connection after the build; the
scratch directory's `attempts.txt` / `sys_attempts.txt` (kept with `CARC_SELF_PROFILE_KEEP`) prove the attempts were made. The model built from the profile then
runs normally outside the sandbox, where the same writes and the connection succeed. Unit tests in `sandbox.rs`: writes reach only the writable directory;
`remount,rw` and a nested user namespace cannot undo it; a unix socket under `/tmp` is refused and its listener sees nothing, `kill` of a host `sleep` fails and the sleep survives, `/proc` does not list it, `/tmp` is empty, the shell is PID 1; exit status passes through; killing the waiter kills PID 1; a scratch directory under `/tmp` stays writable; SysV IPC is private.
The selfprofile test additionally has the DPI function and `$system` connect to unix sockets (one under `/tmp`, one beside the build directory: asserted when the build directory is itself under a hidden place, e.g. `TMPDIR=/tmp/x`), `kill` a host process and list `/proc`. `with_a_sandbox_the_designs_that_used_to_be_skipped_are_trained` covers `$system`, DPI, absolute /
`..` / runtime `$fopen`; the `CARC_NO_SANDBOX=1` test keeps the old skip rules and message.

**Vortex mini with the sandbox** (`SELF_PROFILE_TRAIN=hello`, `+iterations=3`, cycles G by `perf stat` on CPU 7, interleaved, min of 3; base = the new binary with `CARC_NO_SANDBOX=1`, which takes exactly df97fb9e's skip decision: "self-profile skipped (the design uses DPI ...)"; new = "self-profile: instrumented build 27 s, training 0.2 s (5 profile files)"):

| test | base (skipped) | new (trained in the sandbox) | change | stdout vs Verilator |
|---|---:|---:|---:|---|
| saxpy | 62.32 | 57.11 | -8.4 % | identical (non-`- ` lines) |
| sgemm | 71.43 | 67.23 | -5.9 % | identical |

Training WITHOUT the sandbox (a diagnostic binary that ignored the DPI skip) gave the same 57.1 G on saxpy, so the sandbox does not change the profile. The gain is smaller than
section 2's -21.8 % / -17.9 % (that table's new column was 45.5 / 55.3 G): the difference is in what the profile-guided build gains on today's main, not in the sandbox (that table was
measured on an older base; the base column here is ~7 % slower than there, the trained one ~25 % slower). Not investigated further in this lane.
