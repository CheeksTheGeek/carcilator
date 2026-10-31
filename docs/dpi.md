# DPI in the native generator

Native code (`CARCILATOR_CODEGEN=native`, the `carc-codegen-native` crate) calls DPI imports with
no interpreter in the binary. There are two ways to supply an import:

* a **Rust DPI module** (the primary way), and
* **C or C++** source (a compatibility layer, so existing Verilator DPI code keeps working).

The SystemVerilog side is the same for both: `import "DPI-C"` / `export "DPI-C"` as in the LRM.
`--interp` runs only C DPI; it is the reference the native output is compared against.

## Rust DPI module

A `.rs` file on the carcilator command line that does not contain `fn main(` is the design's DPI
module (the check is textual: the words `fn main` followed by `(`). A `.rs` file with `fn main`
is still the `--exe` testbench. The first such file is the design's DPI module; there is one per design.

The file is copied to `src/dpi_user.rs` of the generated crate (`mod dpi_user;`). Every import
`name` is a call to `pub fn name(...)` of that file. The generated wrapper has a doc comment with
the signature it expects, so a missing or mistyped function is a rustc error that names the
import.

```rust
// dpi.rs for: import "DPI-C" function int add(input int a, input int b);
pub fn add(a: i32, b: i32) -> i32 { a.wrapping_add(b) }
```

`carcilator_rt` is available to the module (`use carcilator_rt::native::bitvec::{Bit, BitVec};`).

### Type mapping

| SystemVerilog | Rust (input) | Rust (output / inout) |
|---|---|---|
| `byte`, `shortint`, `int`, `longint` | `i8`, `i16`, `i32`, `i64` | `&mut` of the same |
| `byte unsigned` ... `longint unsigned` | `u8`, `u16`, `u32`, `u64` | `&mut` of the same |
| `bit` (scalar) | `bool` | `&mut bool` |
| `logic` (scalar) | `carcilator_rt::native::bitvec::Bit` (`Zero`, `One`, `X`, `Z`) | `&mut Bit` |
| `bit [N:0]` (N >= 1, or not 8/16/32/64 signed) | `&BitVec` | `&mut BitVec` |
| `logic [N:0]` | `&BitVec` (value and unknown planes) | `&mut BitVec` |
| `real` | `f64` | `&mut f64` |
| `shortreal` | `f32` | `&mut f32` |
| `string` (input) | `&str` | not supported |
| `chandle` | not supported yet | not supported yet |
| `void` return, tasks | `()` | |

A task import returns `int` in C (the disable status); in Rust the function returns `i32` and
the wrapper ignores it, matching `carc-interp`.
Integer arguments follow the declared SystemVerilog type, not only the CIR width, so `int unsigned`
is `u32`.

### Context imports and exports

An import declared `context` takes a first parameter `cx: &mut crate::DpiCx<'_>`:

```rust
// import "DPI-C" context function int call_back(input int x);
// export "DPI-C" function sv_add;
pub fn call_back(cx: &mut crate::DpiCx<'_>, x: i32) -> i32 {
    println!("scope {}", cx.scope());
    cx.sv_add(x, 100)
}
```

`cx.scope()` is the hierarchical name of the calling scope (`top.<instance>`), and `cx` has one
method per export, named by the export's C name, with the export's argument types (outputs and
inouts are `&mut`). An export called from a context import runs the SystemVerilog function with
the model's state, exactly as in the interpreter: its stores wake the processes that wait on them
and re-run the continuous assignments that read them. Whether the call runs on the static schedule is described in the next section.

### DPI calls on the static schedule (lane v2-dpifast)

A DPI call is an ordinary call in a static unit when `carc-analyze` can see everything it
touches. Verilator does the same (V3Task.cpp `makeDpiImportWrapper` produces a plain C call; a
`context` import only sets `svScope`/`dpiContext` first).

* **Non-`context` import** (LRM 35.5.3: it cannot read or write SystemVerilog state). The call
  touches no model state and is a side-effecting call like `$display`: it keeps its order against
  other effects, and a combinational unit that calls one is dynamic (`SideEffectsInComb`, the
  call would repeat on glitches). A `pure` import (LRM 35.5.2, no side effects) is an expression
  and can sit in continuous assignments and `always_comb`.
* **`context` import.** Any export may run inside it, so its footprint is the union of the
  reads and writes of every export of the design (and what they call). The call is then a function
  call of the unit. The export runs as a static function (`f<def>_<n>(s, ...)`): the import wrapper
  sets a thread-local state pointer (C) or `DpiCx.sp` (Rust), and the export's `extern "C"` body or
  `DpiCx` method dispatches to the static function when that pointer is set, otherwise to the
  dynamic kernel path. Stores of an export are inline stores of the unit that called the import, so
  they wake comb logic and clocked processes exactly like inline stores. An export that writes a
  variable read by another unit gets the same treatment as an inline blocking write in a clocked
  process: the schedule makes both sides dynamic (`BlockingRace`). Tests with that shape
  (`t_rs_static_comb`, `t_rs_static_comb3`, `t_rs_static_clocked`) check output equality only.
* **Marshalling** is the dynamic path's, on native integers: `dpi_stat.rs` generates one
  `dpis<n>` wrapper per import, calling `dpi_c::<name>` (`extern "C"`) or `crate::dpi_user::<name>`
  (direct Rust call, inlinable) with no kernel, `Context` or `World`.
* **Still dynamic** (`DynReason::Dpi`): tasks (imports or exports; they can suspend); imports or
  exports with `real`, `shortreal`, `string`, `chandle`, 4-state or wider than 128 bit values or
  `ref` arguments; exports that contain system calls or DPI calls, or non-fresh static locals;
  `context` imports when an export is not in the top definition (packages, child instances) or the
  call is in another definition. A static plan with DPI is not split into group crates.

Measured numbers are in the lane report and in `docs/divergences.md`.

Imports that are not `context` take no `cx`. In C mode, calling an export from one aborts.

## C and C++ DPI (compatibility)

`.c`, `.cc`, `.cpp` files without `main` are compiled by the existing driver into a static archive
and linked into the generated crate through a generated `build.rs` (`+whole-archive`, plus
`-lstdc++` when any file is C++). Carcilator contains no C source of its own.

* Each import is declared `extern "C"` with the types of the `V<prefix>__Dpi.h` header.
* Each export is a `#[unsafe(no_mangle)] pub extern "C" fn <c_name>` that finds the model through
  thread-local pointers set around the import call. Calling an export from outside an import call
  prints an error and aborts the process.
* The `svdpi.h` functions (`svGetScope`, `svGetNameFromScope`, `svPutUserData`, the open-array
  accessors ...) come from `crates/carcilator-dpi`, linked into the generated crate and kept alive
  by `carcilator_dpi::force_link()` in the generated `make()`.
* Standard output is made line buffered when a design uses DPI, so `printf` from C and the
  simulator's `$display` appear in call order even when stdout is a file or a pipe.

## What is supported, what is not

Supported in native code: imports (function, task, pure, context) with the classes above, and
`chandle` results and arguments; exports of functions and tasks defined in any instance, in a
package or in the top module, with the classes `int`, `bit`, `logic`, packed vectors, `real`,
`shortreal`; open array arguments of imports (C implementations only); both C and Rust
implementations otherwise.

**Hierarchies** (`hier.rs`, the event-kernel emitter; the static plan still only takes the top
Definition's imports). Every instance is a DPI scope named `top.<path>` (`dpi_register`, one
`register_scope` per instance, in instance order as `carc-interp`'s `dpi_scopes`). A `context`
import runs in the scope of the instance that contains the call (`dpiw<i>` takes the calling
instance after the line number), and `DPI_CALLER` remembers it for exports called from a
non-`context` import. An export called from C runs in the nearest enclosing instance (starting at
the scope `svSetScope` selected, else the import's) of the module that defines it; when the name
is exported by one module only and there is one instance of it, it is called directly (Verilator's
flat export). All exports of one C name share one entry point that picks the export, hence the
definition (a parameterised module is a Definition per parameter set), from the instance.
Calling an export from a scope that has no instance of its module aborts with Verilator's
`Testbench C called '<name>' but this DPI export function exists only in other scopes` message
(exit status 1). Verilator code read: `V3EmitCSyms.cpp` (scope table), `verilated_dpi.cpp`
(`svGetScope`, `svSetScope`), `V3Task.cpp` (`makeDpiExportWrapper`, which picks the scope).

**Open arrays** (`input int i []`, `output bit [3:0] o [][]`, `input bit [] v`): the elaborator
lowers the formal to a `Dynamic` per open dimension (`carc-elab` `lower_open`), class
`DpiC::Open`; the header declares `const svOpenArrayHandle`. The call passes the actual array's
`Value` and its static bounds (`OpenSpec`); `carcilator_dpi::native::OpenBuf` copies it into the
C layout `verilated_dpi.cpp` uses (elements of 8/16/32/64 bits as `u8`..`u64`, wider as 32-bit
words, row-major from the lowest index of each dimension) behind an `OpenArray` descriptor, and
copies it back after the call for `output`/`inout`. `real` elements get `ElemType::Real`
(every element accessor reports "unsupported datatype (8)", as Verilator does). Not done: the
interpreter does not marshal open arrays (it reports a runtime error), packed-open arguments that
a slang check rejects (`t_dpi_open`), `ref` open arrays, four-state element values.

Not supported (the generator reports the reason and the driver falls back to the hybrid
generator, which links the interpreter; these designs do not count as native):

* `string` outputs of imports; exports with `string` or `chandle` arguments or results; any
  other class of argument (unpacked structs, fixed-size unpacked arrays by pointer, classes);
* a Rust DPI module (`dpi_rust`) in a design that has open arrays.

## Cases and tests

`test_regress_rs/dpi/<case>/` has a `design.v`, a C implementation `dpi.c`, and the same
implementation as a Rust DPI module `dpi.rs`. A case with a `static` file lists a string the DPI schedule report (`CARC_SCHED_DPI_REPORT`) must contain (for example `dynamic=0`). A case with a `driver` file has a design with
an `input clk` and is built with the `--cc --exe` form and `driver_clk_main.cpp`; a case with a
`top` file names the top module. `crates/carcilator/tests/dpi_rust_ports.rs` builds each case
three ways (native C, native Rust, `--interp` C), requires identical output, requires that the
native builds did not use the hybrid generator, and runs `nm` on both native binaries to check
that no `carc_interp` symbol is present.

The `t_dpi_*` / `t_order_dpi_export_8` cases are Verilator's own designs
(`test_regress/t/*.v`) with a Rust port of the matching `.cpp`. Where the original has an
`input clk` driven by a C++ main the case uses the same design with the driver. The cases named
`t_rs_*` are original tests written for this port.

## Verilator code read

* `V3Task.cpp` `makeDpiImportWrapper`: argument conversion around the C call, `dpiContext`
  (`Verilated::dpiContext(scope, file, line)`) for context imports.
* `V3EmitCSyms.cpp` `emitDpiHdr`: C prototypes and scope registration.
* `V3AstNodes.cpp` `dpiArgType` / `dpiPrimitiveType`: argument C types.
* `include/verilated_dpi.cpp`: the `sv*` functions that `carcilator-dpi` re-implements.
