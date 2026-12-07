#!/bin/bash
# Build the pcieVhost testbench (verilog/test/test.v of the fork, unchanged) with the Rust pcieVhost under Carcilator.
# Usage: carc/build.sh <out dir> [extra carcilator args...]
# Env: CARC (carcilator binary), PVH_V (the fork's verilog dir), CPUS (taskset list).
set -eu
HERE=$(cd "$(dirname "$0")/.." && pwd)
OUT=$1; shift
CARC=${CARC:-/mnt/bulk/carc-target/models-bin/release/carcilator}
PVH_V=${PVH_V:-/root/lab/pcievhost-oracle/verilog}
CPUS=${CPUS:-1-3}
mkdir -p "$OUT"
export PATH=/root/.cargo/bin:$PATH CARCILATOR_CODEGEN=native CARCILATOR_TARGET_DIR=${CARCILATOR_TARGET_DIR:-/mnt/bulk/carc-target/carc-models-tb}
export TMPDIR=${TMPDIR:-/mnt/ssd/carc-ia/x1/tmp}
cd "$OUT"
exec taskset -c "$CPUS" "$CARC" --binary --build -Mdir obj --top-module test \
  +define+VPROC_SV +define+DISP_LINK_WIDE +define+VERILATOR -Wno-WIDTH "$@" \
  +incdir+"$PVH_V/headers" +incdir+"$PVH_V/test" \
  "$PVH_V/lib/Serialiser.v" "$PVH_V/lib/clkmux.v" "$PVH_V/PcieSwDispLink/PcieSwDispLink.v" \
  "$HERE/carc/pcieVHost.v" "$PVH_V/test/test.v" "$HERE/carc/dpi.rs" \
  --rust-dep pcievhost="$HERE/crates/pcievhost" --rust-dep pcievhost-scenarios="$HERE/crates/pcievhost-scenarios"
