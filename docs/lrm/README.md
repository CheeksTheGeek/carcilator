## Clauses 20-40 (lane v8-lrmC)

Maps: `ch20.tsv` ... `ch40.tsv` (one row per rule, 892 rows). Probes: `tests/lrm/c<NN>/` (157 files: self-checking
`.sv` + golden `.exp` written from the LRM, `diag/` designs with a `.expect` of `error`, `ok` or `ok:<text>`). Rows are
rebuilt from the measured results by `tests/lrm/mkmap.py` out of the rule tables in `tests/lrm/rules/`. Run a probe with
`tests/lrm/run.sh <interp|native> <probe.sv>` and judge it with `tests/lrm/judge.sh`. All probes run with
`--four-state -Wno-fatal` (see gap 12). `untested` rows are rules with no probe yet (listed, not hidden); `n/a` rows are
descriptive clauses or tool-defined behaviour (reason in the note). A probe that fails to compile has its single `CHK`
line dropped and re-run, so one unsupported call does not mask the others (verdict `fail`, note `unsupported: ...`).

| clause | topic | rules | interp pass/partial/fail/untested/n-a | native pass/partial/fail/untested/n-a |
|---|---|---|---|---|
| 20 | Utility system tasks and functions | 160 | 131/0/15/9/5 | 125/0/21/9/5 |
| 21 | I/O system tasks | 124 | 85/0/29/9/1 | 92/0/22/9/1 |
| 22 | Compiler directives | 54 | 48/1/3/1/1 | 48/1/3/1/1 |
| 23 | Modules and hierarchy | 56 | 51/1/1/2/1 | 51/1/1/2/1 |
| 24 | Programs | 14 | 2/0/6/4/2 | 1/0/7/4/2 |
| 25 | Interfaces | 23 | 18/0/2/1/2 | 18/0/2/1/2 |
| 26 | Packages | 37 | 32/1/2/1/1 | 32/1/2/1/1 |
| 27 | Generate constructs | 29 | 25/0/1/1/2 | 25/0/1/1/2 |
| 28 | Gate- and switch-level modeling | 65 | 45/0/10/8/2 | 45/0/10/8/2 |
| 29 | User-defined primitives | 40 | 34/0/0/4/2 | 34/0/0/4/2 |
| 30 | Specify blocks | 24 | 1/0/17/4/2 | 1/0/17/4/2 |
| 31 | Timing checks | 20 | 10/0/2/6/2 | 10/0/2/6/2 |
| 32 | SDF back-annotation | 10 | 0/0/2/6/2 | 0/0/2/6/2 |
| 33 | Configurations and libraries | 14 | 5/0/0/7/2 | 5/0/0/7/2 |
| 34 | Protected envelopes | 9 | 4/1/0/1/3 | 4/1/0/1/3 |
| 35 | DPI | 38 | 25/0/3/7/3 | 25/0/3/7/3 |
| 36 | PLI/VPI overview | 15 | 2/0/7/2/4 | 4/0/5/2/4 |
| 37 | VPI object model | 85 | 0/0/5/49/31 | 5/0/0/49/31 |
| 38 | VPI routines | 57 | 2/0/38/16/1 | 26/0/14/16/1 |
| 39 | VPI assertion API | 5 | 0/0/0/3/2 | 0/0/0/3/2 |
| 40 | Coverage control and API | 13 | 8/0/0/2/3 | 8/0/0/2/3 |
| **all** | | **892** | **528/4/143/143/74** | **559/4/112/143/74** |

Notes on the counts: the VPI chapters (36-39) are native-only by design (`--vpi`; the interpreter links no VPI), so their
interp column is `fail` where a probe exists. Chapters 37 and 39 are mostly `untested`/`n/a`: the object model is probed
only through module/reg/real/iterate/callback handles. `pass` for 20-26 includes rules carried by passing sv-tests
(all of chapters 20-26 pass there, see `docs/svtests.md`); those rows say so in the note.

### Ranked gaps (by how much real-world SV they hit), smallest failing probe for each

1. **Specify blocks, specparam, timing checks, SDF (30, 31, 32)**: every design with a `specify` block, even an empty one,
   is rejected: `module t; specify endspecify endmodule` gives `Unsupported ... module item SpecifyBlock`; `specparam p = 3;`
   in a module body gives `module item Specparam`. Vendor cells, gate-level netlists and SDF flows all hit this. Parsing
   works (`--lint-only` passes every c31 design). Probes: `c30/spec.sv`, `c31/tchk.sv`, `c32/sdf.sv`. Both engines.
2. **Programs (24)**: no Reactive region (a program sampling a signal at a clock edge sees the pre-NBA value:
   `c24/prog.sv`), the simulation does not end when the last program `initial` finishes (`c24/prog_exit.sv`, native hangs to
   the probe timeout), `$exit` is unsupported (`c24/prog_exitcall.sv`). Hits every classic program-block testbench.
3. **Gate/switch level (28)**: `highz0/highz1` strengths unsupported (`c28/highz.sv`); `#(a:b:c)` min:typ:max delays
   unsupported (`c28/delay_mtm.sv`); two strength-specified drivers on a vector unsupported (`c28/strength_vec.sv`);
   rise/fall/turn-off gate delays collapse to one delay (`c28/delay.sv`); `buf` of z gives z, LRM says x (`c28/gates.sv`);
   `%v` prints `St1 ` for every strength (`c28/strength.sv`, `c21/display.sv`). tran/rtran/resistive reduction untested.
4. **User system tasks and VPI gaps (36, 38)**: `vpi_register_systf` is a stub, so `$my_task` from a PLI library is an error
   (`c36/vpi_systf.sv`); stubs also for `vpi_get64`, `vpi_get_cb_info`, `vpi_get_delays/put_delays`, `vpi_get/put_userdata`,
   `vpi_compare_objects`, `vpi_mcd_name`, `vpi_get/put_data`; `vpi_handle_multi` is absent. A 4-state `reg [3:0]` with x/z
   reads back wrong through `vpiBinStrVal` (`c36/vpi1.sv`, `38.15.get-value-x-binstr`).
5. **File I/O descriptors (21.3)**: `$fopen(name,"w")` returns small integers (3,4...) instead of values with bit 31 set;
   `32'h8000_0001/2` (stdout/stderr) write nothing; an mcd has two bits set (bit 0 stdout included) and `mcd|1` does not print
   to stdout; `$ferror` with no error leaves "Success" instead of clearing the string; `$sscanf("xyz","%d",a)` returns 1 and
   `$sscanf("1x","%d",a)` stores 82. Probes `c21/files.sv`, `c21/files_b.sv`. Native additionally rejects `$fread` into an
   unpacked array (`c21/fread_arr.sv`).
6. **`$monitor` arguments** are evaluated once: `$monitor("%0t", $time)` prints 0 at every later print, and
   `$monitoroff/$monitoron` is therefore wrong (`c21/strobe.sv`).
7. **Seeded random (20.14)**: `$random(seed)` does not update `seed`, equal seeds give different values, `$urandom(seed)`
   ignores the seed (`c20/random_seed.sv`); native rejects any inout seed (`place argument of a system task`), so all of
   `$random(seed)` and every `$dist_*(seed,..)` fail to build natively.
8. **VCD (21.7)**: the interpreter writes no VCD at all (`$dumpfile` ignored). Native writes a Verilator-style file:
   no `$date`, `reg` variables declared `wire`, no `$dumpvars ... $end` initial block, `$dumpoff/$dumpon/$dumpall/$dumpflush`
   ignored, vectors keep leading zeros, 4-state x not dumped (`c21/vcd.sv`).
9. **Query functions (20.5-20.7)**: `$shortrealtobits` unsupported (`c20/conv.sv`); `$bits` of a dynamic array or queue
   unsupported (`c20/query.sv`); `$left/$size/$low` with a non-constant dimension unsupported (`c20/query_oob.sv`);
   `$assertoff(0, scope)` is not selective and `$assertkill` does not stop later attempts (`c20/assertctl.sv`);
   `$printtimescale` omits the parentheses of the LRM format.
10. **Directive details (22)**: `` `line n "f" 0`` does not change `` `__FILE__`` (`c22/pp.sv`); an unknown `` `pragma`` name is
    an error (LRM: no effect) (`c22/diag/pragma_unknown.sv`); `` `timescale 10ns/1ns`` module b of `c22/ts.sv` (delay `#1.24` expected to round to 1.2 units) fails; cause not investigated
    (`c22/ts.sv`).
11. **Naming/scope**: DPI `svGetNameFromScope` returns `top.t` for module `t` (`c35/dpi1.sv`); DPI open arrays
    (`input int a []`) abort the interpreter (`c35/dpi_open.sv`); `%m` in an unnamed generate block (`c27/gen.sv`).
12. **Default is two-state**: without `--four-state` x/z literals and uninitialised 4-state variables read as 0
    (`$display("%h", 8'bxz01_x10z)` prints `14`). Every probe here sets `--four-state`; the LRM default is four-state.
13. **Diagnostics too lenient**: duplicate module and duplicate package are warnings, `inout` connected to a variable and
    `import` after use of the name are accepted, `default_nettype none` implicit net is only a warning, genvar reuse in a
    nested loop accepted, `interface` with `specify` rejected although 25.6 allows it, `export task` modport implemented in a
    module not working (`c23/diag`, `c26/diag`, `c27/diag`, `c25/diag`, `c22/diag`).

Not covered by a probe (counted `untested`): tran/rtran switches, charge-decay strengths, `$q_*`/PLA tasks, `$assertcontrol`,
global-clocking sampled functions, library map files and multi-library configs, most of the VPI object model (37), VPI
assertion API (39), coverage counts (40), protected-envelope decryption.
