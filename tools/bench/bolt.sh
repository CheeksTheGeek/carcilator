#!/bin/bash
# Profile-guided post-link layout of a generated model (llvm-bolt). Opt-in; nothing in the default
# flow runs it (docs/spikes/v8-bpperf.md: -6.5 % cycles on BlackParrot 1x1 from block layout alone).
#
#   tools/bench/bolt.sh MODEL OUT [PLUSARGS...]
#
# MODEL is the executable `carcilator --binary` made. Build it with CARC_EMIT_RELOCS=1 to let BOLT
# also reorder whole functions; without relocations only the basic blocks inside each function move.
# The training run is MODEL with PLUSARGS (a short run of the real workload is enough: 3 s of
# BlackParrot dhrystone gave 1.3 M branch samples). Env: CPU (taskset, default 0), BOLT_BIN
# (directory of llvm-bolt and perf2bolt), TMPDIR for the profile.
set -euo pipefail
exe=$1
out=$2
shift 2
bolt_bin=${BOLT_BIN:-/mnt/bulk/toolchains/llvm-22/bin}
cpu=${CPU:-0}
work=$(mktemp -d "${TMPDIR:-/tmp}/bolt.XXXXXX")
trap 'rm -rf "$work"' EXIT

# last-branch-record samples of user code (AMD Zen 4: amd_lbr_v2; Intel: -j any,u as well)
perf record -o "$work/perf.data" -j any,u -e cycles:u -c 100003 -- taskset -c "$cpu" "$exe" "$@" >/dev/null 2>&1
"$bolt_bin/perf2bolt" -p "$work/perf.data" -o "$work/prof.fdata" "$exe" >/dev/null 2>&1

flags=(-reorder-blocks=ext-tsp -split-functions)
if readelf -S "$exe" | grep -q '\.rela\.text'; then
    flags+=(-reorder-functions=cdsort -split-all-cold)
else
    echo "bolt.sh: $exe has no relocations (build with CARC_EMIT_RELOCS=1): blocks only" >&2
fi
"$bolt_bin/llvm-bolt" "$exe" -o "$out" -data="$work/prof.fdata" "${flags[@]}" >/dev/null 2>&1
echo "bolt.sh: wrote $out"
