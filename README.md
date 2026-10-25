# Carcilator

A Verilator-style transpile-then-compile SystemVerilog simulator written in Rust. It uses [slang](https://sv-lang.com)
(through the `sv-lang` Rust bindings) as its front end, ports Verilator's elaboration, optimisation and scheduling
passes, and emits Rust instead of C++.

Design: [`docs/design.md`](docs/design.md). Plan: [`docs/superpowers/plans/`](docs/superpowers/plans/).

Licensed under LGPL-3.0-only OR Artistic-2.0, like Verilator, from which its passes are ported.
