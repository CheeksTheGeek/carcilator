#!/bin/bash
# Opt-in two-pass build of a generated model with rustc's profile-guided optimisation (docs/spikes/v8-xbody.md section 3).
# The model is the same source both times; only the block layout, inlining and hot/cold placement change, so the output is
# identical. Same profile + same generated code = same binary (deterministic).
#
#   tools/bench/pgo_rustc.sh gen   OUT_DIR  CARCILATOR_ARGS...   instrumented build (CARC_RUSTC_PGO_GEN)
#   tools/bench/pgo_rustc.sh merge OUT_DIR  RAW_DIR              merge RAW_DIR/*.profraw into OUT_DIR/model.profdata
#   tools/bench/pgo_rustc.sh use   OUT_DIR  CARCILATOR_ARGS...   build with OUT_DIR/model.profdata (CARC_RUSTC_PGO_USE)
#
# Steps: (1) `gen`; (2) run the instrumented binary on a short training workload with
# LLVM_PROFILE_FILE=RAW_DIR/p-%p.profraw; (3) `merge`; (4) `use` with the same arguments as (1). Env: CARCILATOR (binary),
# LLVM_BIN (directory of llvm-profdata; must be rustc's LLVM or newer, default /mnt/bulk/toolchains/llvm-22/bin).
set -euo pipefail
mode=$1
out=$2
shift 2
carc=${CARCILATOR:-carcilator}
llvm=${LLVM_BIN:-/mnt/bulk/toolchains/llvm-22/bin}
case $mode in
gen)
    mkdir -p "$out/raw"
    CARC_RUSTC_PGO_GEN="$out/raw" "$carc" "$@"
    ;;
merge)
    "$llvm/llvm-profdata" merge -o "$out/model.profdata" "$1"/*.profraw
    ;;
use)
    CARC_RUSTC_PGO_USE="$out/model.profdata" "$carc" "$@"
    ;;
*)
    echo "usage: $0 gen|merge|use OUT_DIR ..." >&2
    exit 2
    ;;
esac
