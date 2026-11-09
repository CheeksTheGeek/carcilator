# Build ideas borrowed from blaze's methodology (2026-11-08)

blaze (github.com/indexable-inc/blaze) is an incremental Rust edit-rebuild daemon. It is not usable
directly: our builds are cold, our generated names are positional, and the simulator needs fully
optimised code. These are the ideas its approach suggested for simulation-model builds, with their
status. None is implemented.

## 1. Tiered build with live handover + profile-guided opt-levels — measured, DON'T BUILD

Start simulating on a quick (opt-level 0/1) model, build the optimised one in the background from
the same generated source, and hand over at a clock-edge boundary by pointing the optimised code at
the same state struct. Second half: the quick tier's per-unit fire counts pick which functions get
full optimisation and which stay at O0.

Verdict from lane v8-tier (`docs/spikes/v8-tier.md` on branch lane/v8-tier, f108e8eb):
- Builds are rustc front-end bound (OpenTitan: `cargo check` 69.7 s of 89 s), so O0 builds are only
  3-32 % faster while running 12-22x slower. Handover saves under 1 s end-to-end on OpenTitan,
  VeeR-EL2 and Vortex; only sub-second runs gain (VeeR hello -26 %).
- Hot code is concentrated (99 % of instructions in 5-20 % of generated text), but a mixed build
  saves at most 13 % build time and costs 1-10 % more run instructions.
- Handover is feasible (most scheduler state uses indices; handover point near `Kernel::run_inner`),
  just not worth it.
- It pointed at the real lever: give rustc less source for run-once code. That is lane v8-cold
  (initial values as a data table), in progress.

Revisit only if the front end stops dominating build time.

## 2. Stable, content-hashed unit and crate naming — QUEUED, not started

Today generated units, functions and split crates are named by position, so a one-line RTL edit
renames most of them and every crate rebuilds. Name each unit/crate by a hash of its own content
(and of the interface it uses) instead, so that after a small edit most crates are byte-identical
and hit the compiler cache (kache / cargo incremental). Goal: edit-RTL-to-rerun time on big designs
(XiangShan, NVDLA, OpenTitan) proportional to the size of the edit, not of the design.

Open questions: what the state-struct layout does on an edit (field offsets shift; crates must refer
to fields through something stable), how dispatch tables are kept out of the hashed crates, and how
to measure (edit one module in XiangShan mini, rebuild, count rebuilt crates and wall time).

## 3. Checkpoint, edit RTL, transplant state by hierarchical name, continue — not started

Save the running simulation's state keyed by hierarchical signal name, rebuild after an RTL edit,
load the matching state into the new model (new or changed signals take their initial values) and
continue from that time instead of re-running from reset. Useful for long boots (XiangShan, OpenTitan)
when debugging late failures. Depends on a state dump/restore keyed by name, and on rules for
unmatched/resized signals and in-flight events; correctness caveat: the transplanted state may be
unreachable under the new RTL, so it is a debugging aid, not a verification result.
