# Documentation

## Design

- [`design-v2.md`](design-v2.md): the current architecture (CIR, reference interpreter, native code generation).
- [`design.md`](design.md): the original Verilator-port design, kept for reference.
- [`cir-spec.md`](cir-spec.md): the CIR intermediate representation.
- [`fourstate.md`](fourstate.md): four-state values in generated code (planes, X-present tracking, fast and slow paths)
  and every rule that makes the X-free case cheap.
- [`gate.md`](gate.md), [`perf-dynamic.md`](perf-dynamic.md), [`perf-profile.md`](perf-profile.md): scheduling and performance notes.
- [`sva-multiclock.md`](sva-multiclock.md): multi-clock concurrent assertions.

## Interfaces

- [`rust-api.md`](rust-api.md), [`model-api.md`](model-api.md): driving a model from Rust.
- [`dpi.md`](dpi.md), [`vpi.md`](vpi.md): DPI-C and VPI.
- [`cxx-shim.md`](cxx-shim.md): the test-only C++ compatibility layer for Verilator testbenches.

## Compliance and testing

- [`lrm/`](lrm/): IEEE 1800-2023 clause map, one TSV per chapter, with interpreter and native verdicts.
- [`divergences.md`](divergences.md): where Carcilator follows the standard and Verilator does not.
- [`svtests.md`](svtests.md), `regress-status*.tsv`, `native-verdicts-*.tsv`: regression status.
- [`skipping.md`](skipping.md), [`native-gaps.md`](native-gaps.md): known gaps.

## Measurements

- [`bench/`](bench/): RTLMeter results.
- [`spikes/`](spikes/): one note per work item (attribution, the rule, before/after numbers, negative experiments).
- [`recon/`](recon/): the survey of Verilator's pipeline that the design started from.
- [`superpowers/`](superpowers/): implementation plans.
