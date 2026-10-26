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
and re-run the continuous assignments that read them. A unit that calls an import runs on the dynamic kernel (`DynReason::Dpi`). In the one test with
an export and a continuous assignment (`t_rs_clocked_export`) every process, including the
assignment, is a kernel thread, so the interaction of an export's stores with a statically scheduled group is not exercised by any test.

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

Supported in native code: imports (function, task, pure, context) with the classes above;
exports of functions and tasks defined in the top module with the classes `int`, `bit`, `logic`,
packed vectors, `real`, `shortreal`; scopes of the top instance; both C and Rust implementations.

Not supported (the generator reports the reason and the driver falls back to the hybrid
generator, which links the interpreter; these designs do not count as native):

* `chandle` arguments and `string` outputs of imports; exports with `string` or `chandle`
  arguments or results; any other class of argument (unpacked structs, arrays, classes);
* exports defined in packages or in child instances, and any design with several instances that
  use DPI (`svSetScope` to another instance, `$unit` scopes, `svGetScopeFromName` for child
  scopes): native dynamic code handles only the top definition;

## Cases and tests

`test_regress_rs/dpi/<case>/` has a `design.v`, a C implementation `dpi.c`, and the same
implementation as a Rust DPI module `dpi.rs`. A case with a `driver` file has a design with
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
